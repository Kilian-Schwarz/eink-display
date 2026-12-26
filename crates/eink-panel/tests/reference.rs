//! Compares the event stream with Waveshare's Python driver.
//!
//! The hashes of the reference traces are checked always. If the trace script
//! (kept outside the repository, together with the reference driver) exists,
//! it is run and compared line by line as well.

use std::path::PathBuf;
use std::process::Command;

use eink_panel::*;

const WINDOW: Window = Window {
    x0: 80,
    y0: 40,
    x1: 400,
    y1: 200,
};

/// FNV-1a 64 over the traces of the Python reference.
const HASHES: &[(&str, u64)] = &[
    ("display/pattern", 0x88c13cebbff968ab),
    ("display/random", 0x76febbafc0659994),
    ("fast/pattern", 0x3445f01ca0af2d88),
    ("fast/random", 0xfbb23a1cde313de3),
    ("partial/pattern", 0x6fa254281fce4df9),
    ("partial/random", 0x38eeba5e4c69bcef),
    ("window/pattern", 0x70571c83e06b745c),
    ("window/random", 0xfbfb6f27106e8534),
    ("gray4/pattern", 0xbede1e33e88e787d),
    ("gray4/random", 0xecbea2c3841c2627),
    ("clear/pattern", 0xe4d9441041ee25bb),
    ("clear/random", 0xe4d9441041ee25bb),
    ("7in3e_display/pattern", 0x624c3d6daafa17bc),
    ("7in3e_display/random", 0x4e7f580c8ca5fa4e),
    ("7in3e_clear/pattern", 0x04ba5257df59d0af),
    ("7in3e_clear/random", 0x04ba5257df59d0af),
];

fn fnv(lines: &[String]) -> u64 {
    lines
        .iter()
        .flat_map(|l| l.bytes().chain(*b"\n"))
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

fn pattern(levels: u8) -> Vec<u8> {
    (0..PIXELS)
        .map(|i| ((i % WIDTH / 37 + i / WIDTH / 23 + i % 3 / 2) % levels as usize) as u8)
        .collect()
}

fn random(levels: u8) -> Vec<u8> {
    let mut s: u64 = 0x2545_F491_4F6C_DD1D;
    (0..PIXELS)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % u64::from(levels)) as u8
        })
        .collect()
}

/// The part of the packed mono buffer covered by `WINDOW`.
fn crop(buf: &[u8]) -> Vec<u8> {
    (WINDOW.y0..WINDOW.y1)
        .flat_map(|y| buf[y * 100 + WINDOW.x0 / 8..y * 100 + WINDOW.x1 / 8].to_vec())
        .collect()
}

fn trace(job: &str, px: &[u8]) -> Vec<String> {
    let mut r = Recorder::default();
    if let Some(job) = job.strip_prefix("7in3e_") {
        let mut e = Epd7in3e(&mut r);
        e.init().unwrap();
        match job {
            "display" => e.display(&pack_color6(px)).unwrap(),
            _ => e.clear().unwrap(),
        }
        e.sleep().unwrap();
    } else {
        let mut e = Epd7in5V2(&mut r);
        match job {
            "display" => {
                e.init().unwrap();
                e.display(&pack_mono(px)).unwrap();
            }
            "fast" => {
                e.init_fast().unwrap();
                e.display(&pack_mono(px)).unwrap();
            }
            "partial" => {
                e.init_part().unwrap();
                e.display_partial(&pack_mono(px), Window::FULL).unwrap();
            }
            "window" => {
                e.init_part().unwrap();
                e.display_partial(&crop(&pack_mono(px)), WINDOW).unwrap();
            }
            "gray4" => {
                e.init_4gray().unwrap();
                e.display_4gray(&pack_gray4(px)).unwrap();
            }
            _ => {
                e.init().unwrap();
                e.clear().unwrap();
            }
        }
        e.sleep().unwrap();
    }
    r.lines()
}

#[test]
fn matches_python_reference() {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../progress/panel/ref_trace.py");
    let tmp = std::env::temp_dir().join(format!("eink-panel-ref-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let live = script.exists();
    let print = std::env::var_os("PRINT_HASHES").is_some();

    let jobs = [
        ("display", 2),
        ("fast", 2),
        ("partial", 2),
        ("window", 2),
        ("gray4", 4),
        ("clear", 2),
        ("7in3e_display", 6),
        ("7in3e_clear", 6),
    ];
    let mut compared = 0;
    for (job, levels) in jobs {
        for (kind, px) in [("pattern", pattern(levels)), ("random", random(levels))] {
            let name = format!("{job}/{kind}");
            let ours = trace(job, &px);
            if live {
                let input = tmp.join("pixels.bin");
                std::fs::write(&input, &px).unwrap();
                let out = Command::new("python3")
                    .arg("-I")
                    .arg(&script)
                    .arg(job)
                    .arg(&input)
                    .output()
                    .expect("python3");
                assert!(
                    out.status.success(),
                    "{name}: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
                let theirs: Vec<String> = String::from_utf8(out.stdout)
                    .unwrap()
                    .lines()
                    .map(String::from)
                    .collect();
                for (i, (a, b)) in theirs.iter().zip(&ours).enumerate() {
                    assert!(a == b, "{name}: line {i} differs: {a:.60} / {b:.60}");
                }
                assert_eq!(theirs.len(), ours.len(), "{name}: length");
                compared += 1;
                if print {
                    println!("    (\"{name}\", {:#018x}),", fnv(&theirs));
                }
            }
            if !print {
                let want = HASHES.iter().find(|h| h.0 == name).expect("hash").1;
                assert_eq!(fnv(&ours), want, "{name}: hash");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    println!("compared live with the Python reference: {compared}");
}
