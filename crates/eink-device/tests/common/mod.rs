#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eink_core::{Credentials, Screen};
use eink_device::fake::{Ap, FakeNet, FakeSystem};
use eink_device::{Device, Host, Identity, Options, Runner};

pub const HOME: &str = "Heimnetz";
pub const PW: &str = "sonnenblume";
pub const IP: [u8; 4] = [192, 0, 2, 10];

pub fn min(m: u64) -> Duration {
    Duration::from_secs(m * 60)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Show(Screen),
    Resume,
}

pub struct Display {
    net: FakeNet,
    pub log: Mutex<Vec<(Duration, Seen)>>,
    pub template: Mutex<Option<String>>,
}

impl Host for Display {
    fn show(&self, screen: Screen) {
        self.log.lock().unwrap().push((self.net.now(), Seen::Show(screen)));
    }
    fn resume_plan(&self) {
        self.log.lock().unwrap().push((self.net.now(), Seen::Resume));
    }
    fn use_template(&self, name: &str) {
        *self.template.lock().unwrap() = Some(name.into());
    }
}

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("eink-device-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Rig {
    pub net: FakeNet,
    pub device: Device,
    pub runner: Runner,
    pub display: Arc<Display>,
    pub system: FakeSystem,
    pub dir: Arc<TempDir>,
    /// Minute des Tages beim Einschalten.
    pub clock: Arc<Mutex<Option<u64>>>,
}

pub fn home() -> Ap {
    Ap::new(HOME, PW, IP)
}

pub fn login(ssid: &str, password: &str) -> Credentials {
    Credentials { ssid: ssid.into(), password: Some(password.into()), hidden: false }
}

impl Rig {
    pub fn new(net: FakeNet, ready: bool, rescue: bool) -> Self {
        Self::with_dir(net, ready, rescue, Arc::new(TempDir::new()))
    }

    pub fn with_dir(net: FakeNet, ready: bool, rescue: bool, dir: Arc<TempDir>) -> Self {
        Self::with_clock(net, ready, rescue, dir, None)
    }

    /// `at`: Minute des Tages beim Einschalten, `None` = unbekannt.
    pub fn with_clock(net: FakeNet, ready: bool, rescue: bool, dir: Arc<TempDir>, at: Option<u64>) -> Self {
        Self::build(net, ready, |_| rescue, dir, at)
    }

    /// Wie nach dem Einstecken: Der Startzähler entscheidet.
    pub fn boot(net: FakeNet, dir: Arc<TempDir>, at: Option<u64>, id: &str) -> Self {
        Self::build(net, true, |i| i.note_start(id), dir, at)
    }

    fn build(net: FakeNet, ready: bool, rescue: impl FnOnce(&mut Identity) -> bool, dir: Arc<TempDir>, at: Option<u64>) -> Self {
        let clock = Arc::new(Mutex::new(at));
        let display =
            Arc::new(Display { net: net.clone(), log: Mutex::default(), template: Mutex::default() });
        let system = FakeSystem::default();
        let mut identity = Identity::load(&dir.0, Some("0000000012345678")).unwrap();
        let rescue = rescue(&mut identity);
        let options = Options {
            version: "2.0.0".into(),
            port: 80,
            ready,
            rescue,
            hostname: identity.name().into(),
            grace: Duration::ZERO,
            wall: {
                let (clock, net) = (clock.clone(), net.clone());
                Arc::new(move || clock.lock().unwrap().map(|at| ((at + net.now().as_secs() / 60) % 1440) as u16))
            },
        };
        let (device, mut runner) = Device::with_clock(
            Box::new(net.clone()),
            Box::new(system.clone()),
            display.clone(),
            None,
            identity,
            options,
            net.clock(),
        );
        runner.start();
        Rig { net, device, runner, display, system, dir, clock }
    }

    /// Fertig eingerichtet und verbunden.
    pub fn settled() -> Self {
        let net = FakeNet::default();
        {
            let mut w = net.world();
            w.add_ap(home());
            w.learn(HOME, PW);
        }
        let mut rig = Rig::new(net, true, false);
        rig.drive(min(3));
        assert!(rig.runner.machine().online());
        assert!(rig.seen().is_empty(), "ein normaler Start zeichnet nichts");
        rig
    }

    pub fn drive(&mut self, until: Duration) {
        while self.net.now() < until {
            let left = until - self.net.now();
            self.runner.turn(left);
        }
    }

    pub fn drive_for(&mut self, d: Duration) {
        self.drive(self.net.now() + d);
    }

    /// Arbeitet die wartenden Aufträge ab, ohne sonst Zeit vergehen zu lassen.
    pub fn work(&mut self) {
        self.runner.turn(Duration::ZERO);
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.display.log.lock().unwrap().iter().map(|e| e.1.clone()).collect()
    }

    pub fn shows(&self) -> usize {
        self.seen().iter().filter(|s| matches!(s, Seen::Show(_))).count()
    }

    pub fn last(&self) -> Seen {
        self.seen().pop().expect("noch nichts gezeigt")
    }

    /// Text über der Hotspot-Anleitung.
    pub fn problem(&self) -> Option<String> {
        match self.last() {
            Seen::Show(Screen::Hotspot { problem, .. }) => problem.map(|p| p.de),
            other => panic!("kein Hotspot-Bild: {other:?}"),
        }
    }
}
