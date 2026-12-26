//! Zeit. Nur `eink-app` liest die echte Uhr, alles andere bekommt sie gereicht.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
    /// Läuft gleichmäßig weiter, auch wenn die Uhr gestellt wird.
    fn mono(&self) -> Duration;
    /// Ob die Zeit bekannt ist, per NTP oder vom Handy. Der Pi Zero hat keine
    /// Batterieuhr.
    fn synced(&self) -> bool;
    /// Stellt die Uhr nach dem Handy, solange NTP sie nicht führt.
    fn set_from_phone(&self, _now: Timestamp) -> Result<(), ClockRefused> {
        Err(ClockRefused::Synced)
    }
    /// Die Zeit stammt gerade vom Handy.
    #[allow(clippy::wrong_self_convention)]
    fn from_phone(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockRefused {
    /// NTP stellt die Uhr, das ist genauer als jedes Handy.
    Synced,
    /// Vor dieser Fassung des Programms oder nach 2100.
    Implausible,
}

/// 26.12.2026 und 01.01.2100, jeweils 0 Uhr UTC. Fest statt Baudatum, sonst
/// ergäbe derselbe Quelltext jeden Tag ein anderes Programm.
const PLAUSIBLE: std::ops::Range<i64> = 1_798_243_200..4_102_444_800;

pub(crate) fn plausible(t: Timestamp) -> bool {
    PLAUSIBLE.contains(&t.as_second())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ntp {
    Never,
    /// Hat seit dem Einschalten gestellt, führt die Uhr aber nicht mehr.
    Once,
    /// Der Kernel hält die Uhr für genau; ohne neue Abfrage gut 8 Stunden lang.
    Leading,
}

/// Was die Uhr vom Rechner braucht, für Tests austauschbar.
trait Machine: Send + Sync {
    fn wall(&self) -> Timestamp;
    /// Seit dem Einschalten, gemeinsam für alle Programme.
    fn up(&self) -> Duration;
    fn ntp(&self) -> Ntp;
    /// Kennung dieses Einschaltens; leer = unbekannt.
    fn boot(&self) -> String;
}

/// Zeit vom Handy und wann sie galt. Gerechnet wird ab dem Einschalten, nicht
/// ab der Systemuhr: Springt die durch NTP, zählt nichts doppelt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Phone {
    boot: String,
    at_ms: i64,
    up_ms: u64,
}

/// Mit `EINK_ASSUME_CLOCK=1` und außerhalb von Linux gilt die Uhr als gestellt,
/// mit `EINK_ASSUME_CLOCK=0` stellt sie nur das Handy. `EINK_CLOCK_OFFSET_S`
/// stellt sie für Tests falsch.
pub struct SystemClock {
    start: Instant,
    /// Einmal gestellt bleibt gestellt, auch wenn das Netz später fehlt.
    synced: AtomicBool,
    assume: bool,
    never: bool,
    offset: SignedDuration,
    machine: Box<dyn Machine>,
    phone: Mutex<Option<Phone>>,
    /// Übersteht einen Neustart des Dienstes, nicht den des Geräts.
    file: PathBuf,
}

impl SystemClock {
    pub fn new() -> Self {
        let var = |name| std::env::var(name).unwrap_or_default();
        let set = var("EINK_ASSUME_CLOCK");
        let run = std::env::var_os("RUNTIME_DIRECTORY").map_or_else(|| "/run/eink".into(), PathBuf::from);
        let mut c = Self::on(Box::new(Host), run.join("uhr.json"));
        c.assume = set != "0" && (!cfg!(target_os = "linux") || set == "1");
        c.never = set == "0";
        c.offset = SignedDuration::from_secs(var("EINK_CLOCK_OFFSET_S").parse::<i32>().unwrap_or(0).into());
        c
    }

    fn on(machine: Box<dyn Machine>, file: PathBuf) -> Self {
        let boot = machine.boot();
        let phone = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Phone>(&b).ok())
            .filter(|p| !boot.is_empty() && p.boot == boot && p.up_ms <= machine.up().as_millis() as u64);
        SystemClock {
            start: Instant::now(),
            synced: AtomicBool::new(false),
            assume: false,
            never: false,
            offset: SignedDuration::ZERO,
            machine,
            phone: Mutex::new(phone),
            file,
        }
    }

    fn ntp(&self) -> Ntp {
        match () {
            _ if self.never => Ntp::Never,
            _ if self.assume => Ntp::Leading,
            _ => self.machine.ntp(),
        }
    }

    /// Zeit vom Handy, bis NTP übernimmt.
    fn phone(&self) -> Option<Timestamp> {
        let mut phone = self.phone.lock().unwrap_or_else(PoisonError::into_inner);
        let p = phone.as_ref()?;
        if self.ntp() == Ntp::Leading {
            *phone = None;
            self.synced.store(true, Ordering::Relaxed);
            let _ = std::fs::remove_file(&self.file);
            return None;
        }
        let since = (self.machine.up().as_millis() as u64).saturating_sub(p.up_ms);
        Timestamp::from_millisecond(p.at_ms.saturating_add(since as i64)).ok()
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        self.phone().unwrap_or_else(|| self.machine.wall() + self.offset)
    }

    fn mono(&self) -> Duration {
        self.start.elapsed()
    }

    fn synced(&self) -> bool {
        if self.synced.load(Ordering::Relaxed) || self.from_phone() {
            return true;
        }
        let ok = self.ntp() != Ntp::Never;
        if ok {
            self.synced.store(true, Ordering::Relaxed);
        }
        ok
    }

    fn set_from_phone(&self, now: Timestamp) -> Result<(), ClockRefused> {
        if self.ntp() == Ntp::Leading {
            return Err(ClockRefused::Synced);
        }
        if !plausible(now) {
            return Err(ClockRefused::Implausible);
        }
        let new = Phone {
            boot: self.machine.boot(),
            at_ms: now.as_millisecond(),
            up_ms: self.machine.up().as_millis() as u64,
        };
        // Gelingt das Schreiben nicht, gilt die Zeit bis zum Neustart des Dienstes.
        if let Err(e) = serde_json::to_vec(&new).map_err(Into::into).and_then(|b| std::fs::write(&self.file, b)) {
            log::warn!("Uhrzeit nicht gemerkt: {e}");
        }
        *self.phone.lock().unwrap_or_else(PoisonError::into_inner) = Some(new);
        Ok(())
    }

    #[allow(clippy::wrong_self_convention)]
    fn from_phone(&self) -> bool {
        self.phone().is_some()
    }
}

struct Host;

impl Machine for Host {
    fn wall(&self) -> Timestamp {
        Timestamp::now()
    }

    fn up(&self) -> Duration {
        #[cfg(target_os = "linux")]
        const ID: libc::clockid_t = libc::CLOCK_BOOTTIME;
        #[cfg(not(target_os = "linux"))]
        const ID: libc::clockid_t = libc::CLOCK_MONOTONIC;
        // SAFETY: `timespec` besteht nur aus Zahlen und wird vom Aufruf gefüllt.
        let t = unsafe {
            let mut t: libc::timespec = std::mem::zeroed();
            libc::clock_gettime(ID, &mut t);
            t
        };
        Duration::new(t.tv_sec.max(0) as u64, t.tv_nsec.clamp(0, 999_999_999) as u32)
    }

    fn ntp(&self) -> Ntp {
        if kernel_synced() {
            Ntp::Leading
        } else if std::path::Path::new("/run/systemd/timesync/synchronized").exists() {
            Ntp::Once
        } else {
            Ntp::Never
        }
    }

    fn boot(&self) -> String {
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().into()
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    struct Fake {
        wall: Mutex<Timestamp>,
        up: Mutex<Duration>,
        ntp: Mutex<Ntp>,
        boot: &'static str,
    }

    impl Fake {
        fn pass(&self, s: u64) {
            *self.wall.lock().unwrap() += SignedDuration::from_secs(s as i64);
            *self.up.lock().unwrap() += Duration::from_secs(s);
        }
    }

    impl Machine for Arc<Fake> {
        fn wall(&self) -> Timestamp {
            *self.wall.lock().unwrap()
        }
        fn up(&self) -> Duration {
            *self.up.lock().unwrap()
        }
        fn ntp(&self) -> Ntp {
            *self.ntp.lock().unwrap()
        }
        fn boot(&self) -> String {
            self.boot.into()
        }
    }

    fn t(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn fake(boot: &'static str) -> Arc<Fake> {
        Arc::new(Fake {
            wall: Mutex::new(t("2027-01-05T10:00:00Z")),
            up: Mutex::new(Duration::from_secs(100)),
            ntp: Mutex::new(Ntp::Never),
            boot,
        })
    }

    fn file(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("eink-uhr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    const REAL: &str = "2027-03-01T18:00:00Z";

    #[test]
    fn the_phone_sets_the_time_until_ntp_does() {
        let (m, f) = (fake("a"), file("ntp"));
        let c = SystemClock::on(Box::new(m.clone()), f.clone());
        assert!(!c.synced() && !c.from_phone());
        assert_eq!(c.now(), t("2027-01-05T10:00:00Z"));
        c.set_from_phone(t(REAL)).unwrap();
        m.pass(60);
        assert!(c.synced() && c.from_phone());
        assert_eq!(c.now(), t("2027-03-01T18:01:00Z"));
        // Ein zweites Handy darf berichtigen.
        c.set_from_phone(t("2027-03-01T18:02:00Z")).unwrap();
        assert_eq!(c.now(), t("2027-03-01T18:02:00Z"));
        // Erst springt die Systemuhr, dann meldet der Kernel sie als genau.
        *m.wall.lock().unwrap() = t("2027-03-01T18:03:00Z");
        assert_eq!(c.now(), t("2027-03-01T18:02:00Z"), "nichts zählt doppelt");
        *m.ntp.lock().unwrap() = Ntp::Leading;
        assert_eq!(c.now(), t("2027-03-01T18:03:00Z"));
        assert!(c.synced() && !c.from_phone() && !f.exists());
        assert_eq!(c.set_from_phone(t(REAL)), Err(ClockRefused::Synced));
    }

    #[test]
    fn a_long_time_without_network_lets_the_phone_correct() {
        let (m, f) = (fake("a"), file("alt"));
        let c = SystemClock::on(Box::new(m.clone()), f.clone());
        *m.ntp.lock().unwrap() = Ntp::Once;
        assert!(c.synced());
        c.set_from_phone(t(REAL)).unwrap();
        assert_eq!(c.now(), t(REAL));
        let _ = std::fs::remove_file(f);
    }

    #[test]
    fn a_restart_of_the_service_keeps_it_a_power_cut_does_not() {
        let (m, f) = (fake("a"), file("boot"));
        SystemClock::on(Box::new(m.clone()), f.clone()).set_from_phone(t(REAL)).unwrap();
        m.pass(30);
        let c = SystemClock::on(Box::new(m), f.clone());
        assert!(c.synced());
        assert_eq!(c.now(), t("2027-03-01T18:00:30Z"));
        assert!(!SystemClock::on(Box::new(fake("b")), f.clone()).synced());
        assert!(!SystemClock::on(Box::new(fake("")), f.clone()).synced());
        std::fs::write(&f, b"{kaputt").unwrap();
        assert!(!SystemClock::on(Box::new(fake("a")), f.clone()).synced());
        let _ = std::fs::remove_file(f);
    }

    #[test]
    fn nonsense_is_refused() {
        let c = SystemClock::on(Box::new(fake("a")), file("unsinn"));
        for bad in ["1970-01-01T00:00:00Z", "2026-12-25T23:59:59Z", "2100-01-01T00:00:00Z"] {
            assert_eq!(c.set_from_phone(t(bad)), Err(ClockRefused::Implausible), "{bad}");
        }
        assert!(!c.synced());
        assert_eq!(t("2026-12-26T00:00:00Z").as_second(), PLAUSIBLE.start);
        assert_eq!(t("2100-01-01T00:00:00Z").as_second(), PLAUSIBLE.end);
    }
}
