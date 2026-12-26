//! Zeit. Nur `eink-app` liest die echte Uhr, alles andere bekommt sie gereicht.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub trait Clock: Send + Sync {
    fn now(&self) -> jiff::Timestamp;
    /// Läuft gleichmäßig weiter, auch wenn die Uhr gestellt wird.
    fn mono(&self) -> Duration;
    /// Ob die Uhr per NTP gestellt ist. Der Pi Zero hat keine Batterieuhr.
    fn synced(&self) -> bool;
}

/// Mit `EINK_ASSUME_CLOCK=1` und außerhalb von Linux gilt die Uhr als gestellt,
/// mit `EINK_ASSUME_CLOCK=0` nie. `EINK_CLOCK_OFFSET_S` stellt sie für Tests falsch.
pub struct SystemClock {
    start: Instant,
    /// Einmal gestellt bleibt gestellt, auch wenn das Netz später fehlt.
    synced: AtomicBool,
    never: bool,
    offset: jiff::SignedDuration,
}

impl SystemClock {
    pub fn new() -> Self {
        let var = |name| std::env::var(name).unwrap_or_default();
        let set = var("EINK_ASSUME_CLOCK");
        let assume = set != "0" && (!cfg!(target_os = "linux") || set == "1");
        SystemClock {
            start: Instant::now(),
            synced: AtomicBool::new(assume),
            never: set == "0",
            offset: jiff::SignedDuration::from_secs(var("EINK_CLOCK_OFFSET_S").parse::<i32>().unwrap_or(0).into()),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> jiff::Timestamp {
        jiff::Timestamp::now() + self.offset
    }

    fn mono(&self) -> Duration {
        self.start.elapsed()
    }

    fn synced(&self) -> bool {
        if self.never {
            return false;
        }
        if self.synced.load(Ordering::Relaxed) {
            return true;
        }
        let ok =
            std::path::Path::new("/run/systemd/timesync/synchronized").exists() || kernel_synced();
        if ok {
            self.synced.store(true, Ordering::Relaxed);
        }
        ok
    }
}

#[cfg(target_os = "linux")]
fn kernel_synced() -> bool {
    // SAFETY: `timex` besteht nur aus Zahlen, Null ist gültig; mit modes = 0
    // liest adjtimex nur und braucht keine Rechte.
    let (state, status) = unsafe {
        let mut t: libc::timex = std::mem::zeroed();
        let state = libc::adjtimex(&mut t);
        (state, t.status)
    };
    state >= 0 && state != libc::TIME_ERROR && status & libc::STA_UNSYNC == 0
}

#[cfg(not(target_os = "linux"))]
fn kernel_synced() -> bool {
    false
}
