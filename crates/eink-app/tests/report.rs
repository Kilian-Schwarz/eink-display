//! When a frame reports without a decision: posed clock, recorded service.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eink_app::own::Own;
use eink_app::report::{Sent, CRASHES, STATS};
use eink_app::update::{Inbox, Updates};
use eink_core::ports::DevicePort;
use eink_core::testing::FakeClock;
use eink_core::{Clock, Store, UpdateInfo};
use eink_device::Updater;

const HOUR: u64 = 3600;
const START: i64 = 1_803_895_200; // 2027-03-01T10:00:00Z

struct Nothing;

impl Updater for Nothing {
    fn check(&mut self) -> Result<Option<UpdateInfo>, eink_core::Say> {
        Ok(None)
    }
    fn install(&mut self, _: &UpdateInfo) -> Result<(), eink_core::Say> {
        Ok(())
    }
}

#[derive(Default)]
struct Mail {
    sent: Vec<(String, String)>,
    /// Knows no `default` yet.
    old: bool,
}

#[derive(Clone, Default)]
struct Service(Arc<Mutex<Mail>>);

impl Inbox for Service {
    fn name(&self) -> String {
        "updates.example".into()
    }
    fn post(&self, path: &str, body: &str) -> Sent {
        let mut m = self.0.lock().unwrap();
        m.sent.push((path.into(), body.into()));
        if m.old && body.contains("\"default\"") { Sent::Refused } else { Sent::Done }
    }
}

struct AtHome;
impl DevicePort for AtHome {}

struct Rig {
    dir: PathBuf,
    store: Store,
    clock: Arc<FakeClock>,
    service: Service,
    /// The noted crashes lie in one folder for the whole process.
    _alone: MutexGuard<'static, ()>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new(name: &str) -> Rig {
        static ALONE: Mutex<()> = Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("eink-reports-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("opt")).unwrap();
        std::fs::create_dir_all(dir.join("run")).unwrap();
        std::env::set_var("RUNTIME_DIRECTORY", dir.join("run"));
        let store = Store::open(&dir.join("data")).unwrap();
        store.edit_settings(|s| s.setup_completed = true).unwrap();
        Rig { store, clock: Arc::new(FakeClock::at("2027-03-01T10:00:00Z")), service: Service::default(), _alone: alone, dir }
    }

    /// A freshly started program runs for so many hours.
    fn hours(&self, n: u64) {
        self.run(n, true);
    }

    fn run(&self, n: u64, enabled: bool) {
        let updates = Updates::with(self.dir.join("opt"), self.store.clone(), self.clock.clone(), 0, enabled, Box::new(|_, _, _| Box::new(Nothing)), Box::new(self.service.clone()), Own::of(Arc::new(AtHome)));
        let end = self.clock.mono() + Duration::from_secs(n * HOUR);
        let mut last = None;
        while self.clock.mono() < end {
            let sleep = updates.step(&mut last).min(end.checked_sub(self.clock.mono()).unwrap());
            self.clock.advance(sleep);
        }
    }

    fn crash(&self, place: &str) {
        std::fs::write(self.dir.join("run/panics"), format!("{place}\n")).unwrap();
    }

    fn sent(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.service.0.lock().unwrap().sent)
    }

    fn paths(&self) -> Vec<String> {
        self.sent().into_iter().map(|(p, _)| p).collect()
    }
}

#[test]
fn nothing_before_a_day_and_nothing_from_before() {
    let r = Rig::new("day");
    r.crash("eink-app/src/early.rs:1");
    r.hours(23);
    r.crash("eink-app/src/early.rs:2");
    // The restart changes nothing about the time.
    r.hours(1);
    assert_eq!(r.sent(), []);
    r.hours(24);
    let sent = r.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, STATS);
    r.crash("eink-app/src/x.rs:7");
    r.hours(24);
    let sent = r.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    let version = eink_core::VERSION;
    // Only the start of the day, in UTC.
    let day = START - START.rem_euclid(86_400);
    assert_ne!(day, START);
    let want = format!(r#"{{"app":"","component":"","default":{{"at":{day},"text_version":"2"}},"exception":"panic","platform":"linux","stack":"eink-app/src/x.rs:7","version":"{version}"}}"#);
    // A build with a real address names itself.
    let body = sent[1].1.replace(r#""app":"eink","component":"device""#, r#""app":"","component":"""#);
    assert_eq!((sent[1].0.as_str(), body), (CRASHES, want));
}

#[test]
fn off_without_setup_or_without_a_service_nothing_is_sent() {
    let r = Rig::new("off");
    r.store.edit_prefs(|p| p.usage_reports = Some(false)).unwrap();
    r.crash("a.rs:1");
    r.hours(24 * 5);
    assert_eq!(r.sent(), []);
    drop(r);

    let r = Rig::new("setup");
    r.store.edit_settings(|s| s.setup_completed = false).unwrap();
    r.hours(24 * 5);
    assert_eq!(r.sent(), []);
    // The day only begins once it is set up.
    r.store.edit_settings(|s| s.setup_completed = true).unwrap();
    r.hours(23);
    assert_eq!(r.sent(), []);
    r.hours(48);
    assert!(!r.sent().is_empty());
    drop(r);

    let r = Rig::new("plain");
    r.run(24 * 5, false);
    assert_eq!(r.sent(), []);
    assert!(!r.store.dir().join("usage-notice").exists());
}

#[test]
fn the_clock_of_a_phone_does_not_start_the_day() {
    let r = Rig::new("phone");
    r.clock.set_synced(false);
    r.clock.set_from_phone("2027-03-01T10:00:00Z".parse().unwrap()).unwrap();
    r.hours(24 * 3);
    assert_eq!(r.sent(), []);
}

#[test]
fn got_it_is_no_consent_and_a_no_ends_everything() {
    let r = Rig::new("seen");
    r.store.edit_prefs(|p| p.usage_notice_seen = true).unwrap();
    r.hours(48);
    r.crash("a.rs:1");
    r.hours(24);
    let sent = r.sent();
    assert!(sent.iter().any(|(_, b)| b.contains("\"default\"")) && !sent.iter().any(|(_, b)| b.contains("consent")), "{sent:?}");
    r.store.edit_prefs(|p| p.usage_reports = Some(false)).unwrap();
    r.crash("a.rs:2");
    r.hours(48);
    assert_eq!(r.sent(), []);
    assert!(!r.dir.join("opt/report.json").exists());
}

#[test]
fn an_older_service_is_asked_once_a_day() {
    let r = Rig::new("older");
    r.hours(48);
    r.sent();
    r.service.0.lock().unwrap().old = true;
    r.crash("a.rs:1");
    r.hours(24 * 3);
    assert_eq!(r.paths(), [STATS, CRASHES, STATS, CRASHES, STATS, CRASHES]);
    r.service.0.lock().unwrap().old = false;
    r.hours(24 * 2);
    assert_eq!(r.paths(), [STATS, CRASHES, STATS], "delivered once, then gone");
}

#[test]
fn unreadable_settings_send_nothing_even_after_a_restart() {
    let r = Rig::new("broken");
    let file = r.store.dir().join("eink.json");
    std::fs::write(&file, "{ \"usage_reports\": fal").unwrap();
    for _ in 0..2 {
        let store = Store::open(r.store.dir()).unwrap();
        assert_eq!(store.prefs().usage_reports, Some(false));
        let updates = Updates::with(r.dir.join("opt"), store, r.clock.clone(), 0, true, Box::new(|_, _, _| Box::new(Nothing)), Box::new(r.service.clone()), Own::of(Arc::new(AtHome)));
        let mut last = None;
        for _ in 0..72 {
            updates.step(&mut last);
            r.clock.advance(Duration::from_secs(HOUR));
        }
    }
    assert_eq!(r.sent(), []);
}
