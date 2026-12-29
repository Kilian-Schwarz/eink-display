//! Suche, Wartezeit und Einspielen mit gestellter Uhr und gespieltem Server.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eink_app::own::Own;
use eink_app::report::Sent;
use eink_app::update::{Inbox, Updates};
use eink_core::ports::DevicePort;
use eink_core::testing::FakeClock;
use eink_core::{Clock, Store, UpdateInfo};
use eink_device::Updater;

#[derive(Default)]
struct Server {
    offer: Option<UpdateInfo>,
    offline: bool,
    broken: bool,
    checks: u32,
    installed: Vec<String>,
}

struct Fake(Arc<Mutex<Server>>, PathBuf);

impl Updater for Fake {
    fn check(&mut self) -> Result<Option<UpdateInfo>, eink_core::Say> {
        let mut s = self.0.lock().unwrap();
        s.checks += 1;
        if s.offline { Err("nicht erreichbar".into()) } else { Ok(s.offer.clone()) }
    }
    fn install(&mut self, v: &UpdateInfo) -> Result<(), eink_core::Say> {
        let mut s = self.0.lock().unwrap();
        s.installed.push(v.version.clone());
        if s.broken {
            return Err("kaputt".into());
        }
        // Wie der echte: Ab hier beginnt die Probezeit.
        std::fs::write(self.1.join("pending"), &v.version).unwrap();
        Ok(())
    }
}

struct Rig {
    dir: PathBuf,
    store: Store,
    clock: Arc<FakeClock>,
    server: Arc<Mutex<Server>>,
    updates: Arc<Updates>,
    net: Arc<Net>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn info(version: &str) -> UpdateInfo {
    UpdateInfo {
        version: version.into(),
        notes: "x".repeat(900),
        size: 1,
        ..UpdateInfo::default()
    }
}

/// Takes every report and tells nobody.
struct Quiet;

impl Inbox for Quiet {
    fn name(&self) -> String {
        "updates.example".into()
    }
    fn post(&self, _: &str, _: &str) -> Sent {
        Sent::Done
    }
}

/// Gerät, dessen Betriebsart der Test umstellt.
#[derive(Default)]
struct Net(AtomicBool);

impl DevicePort for Net {
    fn own_hotspot(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

fn rig(name: &str, enabled: bool) -> Rig {
    let dir = std::env::temp_dir().join(format!("eink-updates-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("opt");
    std::fs::create_dir_all(&root).unwrap();
    let store = Store::open(&dir.join("data")).unwrap();
    let clock = Arc::new(FakeClock::at("2027-03-01T10:00:00Z"));
    let server = Arc::new(Mutex::new(Server { offer: Some(info("99.0.0")), ..Server::default() }));
    let net = Arc::new(Net::default());
    let s = server.clone();
    let updates = Updates::with(root, store.clone(), clock.clone(), 0, enabled, Box::new(move |root, _, _| Box::new(Fake(s.clone(), root.into()))), Box::new(Quiet), Own::of(net.clone()));
    Rig { dir, store, clock, server, updates, net }
}

impl Rig {
    /// Lässt die Automatik so viele Tage laufen.
    fn days(&self, n: u64) {
        let end = self.clock.mono() + Duration::from_secs(n * 86400);
        let mut last = None;
        while self.clock.mono() < end {
            let sleep = self.updates.step(&mut last);
            assert!(sleep >= Duration::from_secs(60) && sleep <= Duration::from_secs(3600), "{sleep:?}");
            self.clock.advance(sleep);
        }
    }
}

#[test]
fn looks_once_a_night_and_installs_after_the_wait() {
    let r = rig("nacht", true);
    r.days(2);
    assert_eq!(r.server.lock().unwrap().checks, 2);
    assert!(r.server.lock().unwrap().installed.is_empty());
    let s = r.updates.status();
    assert_eq!(s.available.as_deref(), Some("99.0.0"));
    assert_eq!(s.notes.de.len(), s.notes.en.len());
    assert!(s.notes.de.len() > 500);
    let promised = s.next_try.unwrap();
    assert!(promised > r.clock.now());
    r.days(3);
    assert_eq!(r.server.lock().unwrap().installed, ["99.0.0"]);
    assert!(r.clock.now() >= promised);
    // In der Probezeit wird weder gesucht noch eingespielt.
    let checks = r.server.lock().unwrap().checks;
    r.days(3);
    let s = r.server.lock().unwrap();
    assert_eq!((s.checks, s.installed.len()), (checks, 1));
}

#[test]
fn withdrawn_offline_or_switched_off_installs_nothing() {
    let r = rig("weg", true);
    r.days(2);
    r.server.lock().unwrap().offer = None;
    r.days(5);
    assert!(r.server.lock().unwrap().installed.is_empty());
    assert_eq!(r.updates.status().available, None);

    let r = rig("aus", true);
    r.server.lock().unwrap().offline = true;
    r.days(5);
    assert_eq!(r.server.lock().unwrap().checks, 5);
    assert_eq!(r.updates.check().unwrap_err().status, 502);
    r.server.lock().unwrap().offline = false;
    r.store.edit_prefs(|p| p.auto_update = false).unwrap();
    r.days(6);
    assert_eq!(r.server.lock().unwrap().checks, 6);
}

#[test]
fn by_hand_skips_the_wait_but_not_the_lock() {
    let r = rig("hand", true);
    assert_eq!(r.updates.install().unwrap_err().code, "no_update");
    r.updates.check().unwrap();
    r.server.lock().unwrap().broken = true;
    r.updates.install().unwrap();
    for _ in 0..200 {
        if r.updates.status().state == "failed" { break }
        std::thread::sleep(Duration::from_millis(20));
    }
    let s = r.updates.status();
    assert_eq!((s.state.as_str(), s.error.as_ref().map(|e| e.de.as_str())), ("failed", Some("kaputt")));
    std::fs::write(r.dir.join("opt/failed"), "99.0.0\n0.0.1\nunsinn\n").unwrap();
    let s = r.updates.status();
    assert_eq!((s.available, s.failed), (None, vec!["99.0.0".to_string()]));
    assert_eq!(r.updates.install().unwrap_err().code, "no_update");
}

#[test]
fn without_a_key_nothing_is_asked() {
    let r = rig("ohne", false);
    let s = r.updates.check().unwrap();
    assert!(!s.enabled && s.auto && s.available.is_none());
    assert_eq!(r.server.lock().unwrap().checks, 0);
}

#[test]
fn with_its_own_hotspot_nothing_is_asked_until_it_is_back() {
    let r = rig("hotspot", true);
    r.net.0.store(true, Ordering::SeqCst);
    r.days(5);
    assert_eq!(r.updates.check().unwrap_err().code, "offline");
    assert_eq!(r.server.lock().unwrap().checks, 0);
    r.net.0.store(false, Ordering::SeqCst);
    r.days(2);
    assert_eq!(r.server.lock().unwrap().checks, 2);
    r.net.0.store(true, Ordering::SeqCst);
    assert_eq!(r.updates.install().unwrap_err().code, "offline");
    r.days(3);
    let s = r.server.lock().unwrap();
    assert_eq!((s.checks, s.installed.len()), (2, 0));
}

#[test]
fn notes_show_only_the_language_of_the_reader() {
    use eink_app::update::by_language;
    let n = by_language("Schneller.\nRuhiger.\n---\nFaster.\nCalmer.\n");
    assert_eq!((n.de.as_str(), n.en.as_str()), ("Schneller.\nRuhiger.", "Faster.\nCalmer."));
    for whole in ["Nur Deutsch", "---\nNur ein Teil", "Eins\n---\n"] {
        let n = by_language(whole);
        assert_eq!((n.de.as_str(), n.en.as_str()), (whole.trim(), whole.trim()));
    }
}
