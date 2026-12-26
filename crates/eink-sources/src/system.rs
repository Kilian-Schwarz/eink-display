//! Werte des Geräts aus `/proc` und `/sys`. Was fehlt, ist 0 bzw. unbekannt.

use std::fs;
use std::path::Path;

use eink_core::SystemInfo;

pub(crate) fn read(root: &Path) -> SystemInfo {
    let file = |path: &str| fs::read_to_string(root.join(path)).unwrap_or_default();
    let first = |text: &str| text.split_whitespace().next().unwrap_or("").to_string();

    let mut load = [0.0; 3];
    for (slot, value) in load.iter_mut().zip(file("proc/loadavg").split_whitespace()) {
        *slot = value.parse().unwrap_or(0.0);
    }

    let meminfo = file("proc/meminfo");
    let kb = |name: &str| {
        meminfo
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|v| first(v).parse::<u64>().ok())
            .unwrap_or(0)
    };
    let (total, available) = (kb("MemTotal"), kb("MemAvailable"));

    let hostname = file("proc/sys/kernel/hostname").trim().to_string();
    SystemInfo {
        load,
        mem_used_mb: (total.saturating_sub(available) / 1024) as u32,
        mem_total_mb: (total / 1024) as u32,
        temp_c: file("sys/class/thermal/thermal_zone0/temp")
            .trim()
            .parse::<f32>()
            .ok()
            .map(|milli| milli / 1000.0),
        uptime_s: first(&file("proc/uptime"))
            .parse::<f64>()
            .map_or(0, |s| s as u64),
        hostname: if hostname.is_empty() {
            gethostname()
        } else {
            hostname
        },
    }
}

fn gethostname() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: Zeiger und Länge gehören zu `buf`, das letzte Byte bleibt 0.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) } == 0;
    let end = buf.iter().position(|&b| b == 0).unwrap_or(0);
    if ok {
        String::from_utf8_lossy(&buf[..end]).into_owned()
    } else {
        String::new()
    }
}
