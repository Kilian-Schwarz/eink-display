//! [`FakeNet`] spielt Drehbücher ab: Funknetze, die kommen und gehen, in
//! gedehnter Zeit. Mit [`FakeNet::live`] läuft er in echter Zeit und dient dem
//! Entwicklungsserver der Einrichtungsseite.

use std::collections::{BTreeMap, VecDeque};
use std::net::IpAddr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eink_core::{ConnectError, Credentials, NetError, NetEvent, NetMode, NetStatus, UpdateInfo, Wifi};

use crate::{NetControl, System, Waker, HOTSPOT_IP};

#[derive(Clone, Debug)]
pub struct Ap {
    pub ssid: String,
    pub password: Option<String>,
    pub signal: u8,
    /// `None`: vergibt keine Adresse.
    pub ip: Option<IpAddr>,
}

impl Ap {
    pub fn new(ssid: &str, password: &str, ip: [u8; 4]) -> Self {
        Ap { ssid: ssid.into(), password: Some(password.into()), signal: 70, ip: Some(ip.into()) }
    }
}

/// Was der Hotspot gerade sendet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Air {
    pub ssid: String,
    pub password: String,
    pub own: bool,
}

#[derive(Clone)]
struct Known {
    ssid: String,
    password: Option<String>,
    auto: bool,
}

/// Mit diesem Wert endet ein Faden beim nachgestellten Stromausfall.
pub struct PowerCut;

type Scene = Box<dyn FnOnce(&mut World) + Send>;

pub struct World {
    now: Duration,
    aps: Vec<Ap>,
    known: Vec<Known>,
    joined: Option<String>,
    hotspot: Option<Air>,
    radio: bool,
    /// Stromausfall nach so vielen halben Schritten: vor oder nach der Wirkung
    /// eines Aufrufs.
    pub fuse: Option<u32>,
    pub clients: u32,
    /// `false`: Der Hotspot startet nicht.
    pub hotspot_works: bool,
    pub name: String,
    pub calls: Vec<String>,
    events: VecDeque<NetEvent>,
    /// Nach Zeit, bei Gleichstand in der Reihenfolge der Anmeldung.
    script: BTreeMap<(Duration, usize), Scene>,
    scenes: usize,
    dark_since: Option<Duration>,
    /// Längste Zeit ohne WLAN und ohne Hotspot.
    pub longest_dark: Duration,
    woken: bool,
}

impl World {
    fn ap(&self, ssid: &str) -> Option<&Ap> {
        self.aps.iter().find(|a| a.ssid == ssid)
    }

    /// Was von selbst passiert: Verbindung reißt ab, NetworkManager verbindet neu.
    fn settle(&mut self) {
        if let Some(j) = self.joined.clone() {
            if self.ap(&j).is_none() {
                self.joined = None;
                self.events.push_back(NetEvent::LinkDown);
            }
        }
        if self.joined.is_none() && self.hotspot.is_none() {
            self.join_known(false);
        }
        // Ausgeschalteter Funk ist gewollte Ruhe; die Tests prüfen sie eigens.
        let dark = self.radio && self.joined.is_none() && self.hotspot.is_none();
        match (dark, self.dark_since) {
            (true, None) => self.dark_since = Some(self.now),
            (true, Some(t)) => self.longest_dark = self.longest_dark.max(self.now - t),
            (false, _) => self.dark_since = None,
        }
    }

    fn join_known(&mut self, by_hand: bool) -> Option<IpAddr> {
        if !self.radio {
            return None;
        }
        let (ssid, ip) = self.known.iter().rev().filter(|k| k.auto || by_hand).find_map(|k| {
            let ap = self.ap(&k.ssid).filter(|a| a.password == k.password)?;
            Some((k.ssid.clone(), ap.ip?))
        })?;
        self.joined = Some(ssid);
        self.events.extend([NetEvent::LinkUp, NetEvent::AddressChanged(ip)]);
        Some(ip)
    }

    fn ip(&self) -> Option<IpAddr> {
        self.ap(self.joined.as_deref()?)?.ip
    }

    fn next_scene(&self) -> Option<Duration> {
        self.script.first_key_value().map(|(k, _)| k.0)
    }

    fn advance(&mut self, to: Duration) {
        while self.next_scene().is_some_and(|at| at <= to) {
            let Some(((at, _), scene)) = self.script.pop_first() else { break };
            self.now = self.now.max(at);
            self.settle();
            scene(self);
            self.settle();
        }
        self.now = to.max(self.now);
        self.settle();
    }

    pub fn add_ap(&mut self, ap: Ap) {
        self.aps.retain(|a| a.ssid != ap.ssid);
        self.aps.push(ap);
    }

    pub fn remove_ap(&mut self, ssid: &str) {
        self.aps.retain(|a| a.ssid != ssid);
    }

    pub fn learn(&mut self, ssid: &str, password: &str) {
        self.known.push(Known { ssid: ssid.into(), password: Some(password.into()), auto: true });
    }

    /// Verbindet sich eins der bekannten WLANs von selbst?
    pub fn any_auto(&self) -> bool {
        self.known.iter().any(|k| k.auto)
    }

    pub fn knows(&self, ssid: &str) -> bool {
        self.known.iter().any(|k| k.ssid == ssid)
    }

    pub fn radio(&self) -> bool {
        self.radio
    }

    pub fn air(&self) -> Option<&Air> {
        self.hotspot.as_ref()
    }

    fn burn(&mut self) {
        if let Some(n) = self.fuse.as_mut() {
            if *n == 0 {
                self.fuse = None;
                std::panic::resume_unwind(Box::new(PowerCut));
            }
            *n -= 1;
        }
    }

    /// Neue Adresse im selben WLAN.
    pub fn move_to(&mut self, ssid: &str, ip: [u8; 4]) {
        if let Some(a) = self.aps.iter_mut().find(|a| a.ssid == ssid) {
            a.ip = Some(ip.into());
        }
        if self.joined.as_deref() == Some(ssid) {
            self.events.push_back(NetEvent::AddressChanged(ip.into()));
        }
    }

    /// Hotspot von außen beendet.
    pub fn kill_hotspot(&mut self) {
        if self.hotspot.take().is_some() {
            self.events.push_back(NetEvent::LinkDown);
        }
    }

    pub fn joined(&self) -> Option<&str> {
        self.joined.as_deref()
    }

    pub fn hotspot_on(&self) -> bool {
        self.hotspot.is_some()
    }
}

struct Inner {
    world: Mutex<World>,
    wake: Condvar,
    live: Option<Instant>,
}

#[derive(Clone)]
pub struct FakeNet(Arc<Inner>);

impl Default for FakeNet {
    fn default() -> Self {
        Self::build(None)
    }
}

impl FakeNet {
    /// In echter Zeit, für den Entwicklungsserver.
    pub fn live() -> Self {
        Self::build(Some(Instant::now()))
    }

    fn build(live: Option<Instant>) -> Self {
        FakeNet(Arc::new(Inner {
            world: Mutex::new(World {
                now: Duration::ZERO,
                aps: Vec::new(),
                known: Vec::new(),
                joined: None,
                hotspot: None,
                radio: true,
                fuse: None,
                clients: 0,
                hotspot_works: true,
                name: "raspberrypi".into(),
                calls: Vec::new(),
                events: VecDeque::new(),
                script: BTreeMap::new(),
                scenes: 0,
                dark_since: Some(Duration::ZERO),
                longest_dark: Duration::ZERO,
                woken: false,
            }),
            wake: Condvar::new(),
            live,
        }))
    }

    /// Dieselbe Umgebung nach einem Stromausfall. Was NetworkManager auf der
    /// Karte hat, bleibt: Profile und der Funkschalter.
    pub fn power_cycle(&self) -> FakeNet {
        let new = FakeNet::default();
        {
            let (old, mut w) = (self.world(), new.world());
            w.aps = old.aps.clone();
            w.known = old.known.clone();
            w.radio = old.radio;
            w.hotspot_works = old.hotspot_works;
            w.name = old.name.clone();
        }
        new
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        self.0.world.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Szene zu einer festen Zeit seit dem Start.
    pub fn at(&self, when: Duration, scene: impl FnOnce(&mut World) + Send + 'static) {
        let mut w = self.world();
        w.scenes += 1;
        let key = (when, w.scenes);
        w.script.insert(key, Box::new(scene));
    }

    pub fn now(&self) -> Duration {
        match self.0.live {
            Some(begin) => begin.elapsed(),
            None => self.world().now,
        }
    }

    pub fn clock(&self) -> crate::service::Mono {
        let me = self.clone();
        Arc::new(move || me.now())
    }

    /// Lässt `d` vergehen und schreibt den Aufruf mit.
    fn spend(&self, d: u64, call: impl Into<String>) -> MutexGuard<'_, World> {
        let d = Duration::from_secs(d);
        {
            let mut w = self.world();
            w.burn();
            w.calls.push(call.into());
        }
        if self.0.live.is_some() {
            std::thread::sleep(d);
        }
        let to = match self.0.live {
            Some(begin) => begin.elapsed(),
            None => self.world().now + d,
        };
        let mut w = self.world();
        w.advance(to);
        w
    }
}

impl NetControl for FakeNet {
    fn prepare(&mut self) -> Result<(), NetError> {
        let mut w = self.world();
        w.radio = true;
        w.settle();
        Ok(())
    }

    fn status(&mut self) -> Result<NetStatus, NetError> {
        let w = self.world();
        let signal = w.joined.as_deref().and_then(|j| w.ap(j)).map(|a| a.signal);
        let (mode, ssid, ip) = match (&w.hotspot, w.ip()) {
            (Some(h), _) => (NetMode::Hotspot, Some(h.ssid.clone()), Some(HOTSPOT_IP.into())),
            (None, Some(ip)) => (NetMode::Online, w.joined.clone(), Some(ip)),
            _ => (NetMode::Offline, None, None),
        };
        Ok(NetStatus { mode, ssid, ip, signal, name: w.name.clone() })
    }

    fn scan(&mut self) -> Result<Vec<Wifi>, NetError> {
        self.world().radio = true;
        let w = self.spend(5, "scan");
        if w.hotspot.is_some() {
            return Err(NetError("Suche bei laufendem Hotspot".into()));
        }
        Ok(w.aps
            .iter()
            .map(|a| Wifi { ssid: a.ssid.clone(), signal: a.signal, secured: a.password.is_some() })
            .collect())
    }

    fn hotspot_start(&mut self, ssid: &str, password: &str, own: bool) -> Result<(), NetError> {
        self.world().radio = true;
        let mut w = self.spend(4, "hotspot_start");
        if !w.hotspot_works {
            return Err(NetError("Hotspot: absichtlich gescheitert".into()));
        }
        if w.joined.take().is_some() {
            w.events.push_back(NetEvent::LinkDown);
        }
        w.hotspot = Some(Air { ssid: ssid.into(), password: password.into(), own });
        w.settle();
        w.burn();
        Ok(())
    }

    fn hotspot_stop(&mut self) -> Result<(), NetError> {
        let mut w = self.spend(1, "hotspot_stop");
        // Das Ereignis des eigenen Abschaltens, wie es der Kernel meldet.
        w.kill_hotspot();
        w.clients = 0;
        // Kein `settle`: Bis zum nächsten Befehl vergeht keine Zeit.
        w.burn();
        Ok(())
    }

    fn radio_off(&mut self) -> Result<(), NetError> {
        let mut w = self.spend(1, "radio_off");
        w.radio = false;
        w.kill_hotspot();
        if w.joined.take().is_some() {
            w.events.push_back(NetEvent::LinkDown);
        }
        w.settle();
        w.burn();
        Ok(())
    }

    fn park_known(&mut self, park: bool) -> Result<(), NetError> {
        let mut w = self.spend(1, format!("park {park}"));
        for k in &mut w.known {
            k.auto = !park;
        }
        w.settle();
        w.burn();
        Ok(())
    }

    fn hotspot_clients(&mut self) -> u32 {
        self.world().clients
    }

    fn connect(&mut self, c: &Credentials) -> Result<IpAddr, ConnectError> {
        let call = format!("connect {}", c.ssid);
        self.world().radio = true;
        let ap = self.world().ap(&c.ssid).cloned();
        let fail = |secs, e| {
            let mut w = self.spend(secs, call.clone());
            w.settle();
            Err(e)
        };
        let Some(ap) = ap else { return fail(25, ConnectError::NotFound) };
        if ap.password != c.password.clone().filter(|p| !p.is_empty()) {
            return fail(20, ConnectError::WrongPassword);
        }
        let Some(ip) = ap.ip else { return fail(40, ConnectError::NoAddress) };
        let mut w = self.spend(12, call);
        if w.ap(&c.ssid).is_none() {
            return Err(ConnectError::Timeout);
        }
        w.known.retain(|k| k.ssid != c.ssid);
        w.known.push(Known { ssid: c.ssid.clone(), password: ap.password, auto: true });
        w.joined = Some(c.ssid.clone());
        w.settle();
        w.burn();
        Ok(ip)
    }

    fn retry_known(&mut self) -> Result<Option<IpAddr>, NetError> {
        self.world().radio = true;
        let mut w = self.spend(20, "retry_known");
        w.settle();
        if w.joined.is_none() && w.hotspot.is_none() {
            w.join_known(true);
            w.settle();
        }
        w.burn();
        Ok(w.ip())
    }

    fn has_known(&mut self) -> Result<bool, NetError> {
        Ok(!self.world().known.is_empty())
    }

    fn forget_known(&mut self) -> Result<(), NetError> {
        let mut w = self.spend(1, "forget_known");
        w.known.clear();
        if w.joined.take().is_some() {
            w.events.push_back(NetEvent::LinkDown);
        }
        Ok(())
    }

    fn powersave(&mut self, on: bool) -> Result<(), NetError> {
        drop(self.spend(1, format!("powersave {on}")));
        Ok(())
    }

    fn set_name(&mut self, name: &str) -> Result<(), NetError> {
        let mut w = self.spend(1, format!("set_name {name}"));
        w.name = name.into();
        Ok(())
    }

    fn wait(&mut self, max: Duration) -> Option<NetEvent> {
        if self.0.live.is_some() {
            let end = self.now().saturating_add(max);
            let mut w = self.world();
            loop {
                let now = self.0.live.map(|b| b.elapsed()).unwrap_or_default();
                w.advance(now);
                if let Some(e) = w.events.pop_front() {
                    return Some(e);
                }
                if std::mem::take(&mut w.woken) || now >= end {
                    return None;
                }
                let nap = (end - now).min(Duration::from_millis(500));
                w = self.0.wake.wait_timeout(w, nap).unwrap_or_else(PoisonError::into_inner).0;
            }
        }
        let mut w = self.world();
        w.settle();
        if let Some(e) = w.events.pop_front() {
            return Some(e);
        }
        if std::mem::take(&mut w.woken) || max.is_zero() {
            return None;
        }
        let end = w.now + max;
        while let Some(at) = w.next_scene().filter(|at| *at <= end) {
            w.advance(at);
            if let Some(e) = w.events.pop_front() {
                return Some(e);
            }
        }
        w.advance(end);
        w.events.pop_front()
    }

    fn waker(&self) -> Waker {
        let me = self.0.clone();
        Arc::new(move || {
            me.world.lock().unwrap_or_else(PoisonError::into_inner).woken = true;
            me.wake.notify_all();
        })
    }
}

/// Schreibt Aufrufe mit, tut nichts.
#[derive(Clone, Default)]
pub struct FakeSystem(pub Arc<Mutex<Vec<String>>>);

impl FakeSystem {
    pub fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn note(&self, what: String) -> Result<(), String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(what);
        Ok(())
    }
}

impl System for FakeSystem {
    fn reboot(&mut self) -> Result<(), String> {
        self.note("reboot".into())
    }
    fn power_off(&mut self) -> Result<(), String> {
        self.note("power_off".into())
    }
    fn check_update(&mut self) -> Result<Option<UpdateInfo>, eink_core::Say> {
        Ok(Some(UpdateInfo {
            version: "2.1.0".into(),
            notes: "Schnellere Vorschau.".into(),
            url: String::new(),
            signature: String::new(),
            size: 0,
            sha256: String::new(),
        }))
    }
    fn install_update(&mut self, v: &UpdateInfo) -> Result<(), eink_core::Say> {
        self.note(format!("install {}", v.version)).map_err(eink_core::Say::name)
    }
    fn factory_reset(&mut self, keep_photos: bool) -> Result<(), String> {
        self.note(format!("factory_reset {keep_photos}"))
    }
}
