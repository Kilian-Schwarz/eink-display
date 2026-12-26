//! Der Faden `device`: führt die Zustandsmaschine aus und beantwortet die
//! Weboberfläche ([`DevicePort`]).

use std::collections::VecDeque;
use std::io::Read;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eink_core::ports::{DevicePort, PortError, RestoreReport, SetupProgress, UpdateStatus};
use eink_core::{Credentials, NetEvent, NetMode, NetStatus, Screen, UpdateInfo};

use crate::identity::{hostname, Identity};
use crate::{step, Action, Facts, Input, Machine, NetControl, SetupState, System, Waker};

/// So lange muss der Rahmen laufen, damit ein Start nicht als kurz zählt.
const SETTLED: Duration = Duration::from_secs(120);

/// Was der Rahmen auf dem Display tun soll; setzt `eink-app` um. Beide Rufe
/// dürfen nicht blockieren.
pub trait Host: Send + Sync {
    /// Sofort zeigen, bis `resume_plan` kommt. Kein Planwechsel dazwischen.
    fn show(&self, screen: Screen);
    fn resume_plan(&self);
    /// Vorlage, die bei der Einrichtung gewählt wurde.
    fn use_template(&self, _name: &str) {}
}

/// Sicherung und Einspielen (P10). Läuft im Faden des Aufrufers.
pub trait Archive: Send + Sync {
    fn backup(&self) -> Result<Box<dyn Read + Send>, PortError>;
    fn restore(&self, tar: &mut dyn Read) -> Result<RestoreReport, PortError>;
}

pub struct Options {
    pub version: String,
    pub port: u16,
    /// Passwort des Rahmens ist gesetzt.
    pub ready: bool,
    /// Der Hotspot wurde mit dem Stecker angefordert ([`Identity::note_start`]).
    pub rescue: bool,
    /// Hostname, den das System gerade hat.
    pub hostname: String,
    /// Pause, bevor das WLAN wechselt: Die Antwort muss noch beim Handy ankommen.
    pub grace: Duration,
}

enum Job {
    Net(Input),
    Connect(Credentials, Option<String>),
    Status(mpsc::Sender<NetStatus>),
    CheckUpdate(mpsc::Sender<Result<(), String>>),
    InstallUpdate(UpdateInfo),
    Reboot,
    PowerOff,
    FactoryReset(bool),
    Powersave(bool),
    Rename(String),
    Stop,
}

struct Shared {
    /// Hotspot sendet; wird bei jeder Web-Anfrage gelesen.
    hotspot: AtomicBool,
    /// Ein Verbindungsversuch ist angenommen und noch nicht fertig.
    connecting: AtomicBool,
    activity: AtomicBool,
    view: Mutex<View>,
}

struct View {
    state: SetupState,
    problem: Option<eink_core::ConnectError>,
    networks: Vec<eink_core::Wifi>,
    net: NetStatus,
    update: UpdateStatus,
    found: Option<UpdateInfo>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Uhr, die nie zurückspringt; im Test die des Drehbuchs.
pub type Mono = Arc<dyn Fn() -> Duration + Send + Sync>;

/// Der ausführende Teil. Läuft im eigenen Faden oder Zug um Zug im Test.
pub struct Runner {
    net: Box<dyn NetControl>,
    system: Box<dyn System>,
    host: Arc<dyn Host>,
    identity: Identity,
    options: Options,
    mono: Mono,
    machine: Machine,
    rx: mpsc::Receiver<Job>,
    shared: Arc<Shared>,
    deadline: Duration,
    /// Es liefen Netzbefehle, deren eigene Ereignisse noch anstehen.
    dirty: bool,
    settled: bool,
    stop: bool,
    /// Lebenszeichen: `true` vor der Arbeit, `false` vor dem Warten.
    pub beat: Box<dyn Fn(bool) + Send>,
}

/// Griff der übrigen Fäden auf das Gerät.
#[derive(Clone)]
pub struct Device {
    tx: mpsc::Sender<Job>,
    wake: Waker,
    shared: Arc<Shared>,
    archive: Option<Arc<dyn Archive>>,
}

impl Device {
    pub fn new(
        net: Box<dyn NetControl>,
        system: Box<dyn System>,
        host: Arc<dyn Host>,
        archive: Option<Arc<dyn Archive>>,
        identity: Identity,
        options: Options,
    ) -> (Device, Runner) {
        let begin = Instant::now();
        Self::with_clock(net, system, host, archive, identity, options, Arc::new(move || begin.elapsed()))
    }

    pub fn with_clock(
        net: Box<dyn NetControl>,
        system: Box<dyn System>,
        host: Arc<dyn Host>,
        archive: Option<Arc<dyn Archive>>,
        identity: Identity,
        options: Options,
        mono: Mono,
    ) -> (Device, Runner) {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            hotspot: AtomicBool::new(false),
            connecting: AtomicBool::new(false),
            activity: AtomicBool::new(false),
            view: Mutex::new(View {
                state: SetupState::Boot,
                problem: None,
                networks: Vec::new(),
                net: NetStatus {
                    mode: NetMode::Offline,
                    ssid: None,
                    ip: None,
                    signal: None,
                    name: identity.name().into(),
                },
                update: UpdateStatus {
                    current: options.version.clone(),
                    state: "idle".into(),
                    ..UpdateStatus::default()
                },
                found: None,
            }),
        });
        let facts = Facts {
            ssid: identity.ssid(),
            password: identity.password().into(),
            name: identity.name().into(),
            port: options.port,
        };
        let device = Device { tx, wake: net.waker(), shared: shared.clone(), archive };
        let runner = Runner {
            net,
            system,
            host,
            identity,
            options,
            mono,
            machine: Machine::new(facts),
            rx,
            shared,
            deadline: Duration::ZERO,
            dirty: false,
            settled: false,
            stop: false,
            beat: Box::new(|_| {}),
        };
        (device, runner)
    }

    fn send(&self, job: Job) -> Result<(), PortError> {
        self.tx.send(job).map_err(|_| PortError::unavailable())?;
        (self.wake)();
        Ok(())
    }

    /// `fast_wifi` aus den Einstellungen; kann das WLAN kurz unterbrechen.
    pub fn set_fast_wifi(&self, fast: bool) -> Result<(), PortError> {
        self.send(Job::Powersave(!fast))
    }

    /// Anzeigename aus den Einstellungen; daraus entsteht der Netzwerkname.
    pub fn rename(&self, name: &str) -> Result<(), PortError> {
        match hostname(name) {
            Some(name) => self.send(Job::Rename(name)),
            None => Err(PortError::new(400, "invalid", "Der Name braucht mindestens einen Buchstaben.")),
        }
    }

    pub fn stop(&self) {
        let _ = self.send(Job::Stop);
    }
}

impl Runner {
    pub fn spawn(mut self) -> std::io::Result<JoinHandle<()>> {
        std::thread::Builder::new().name("device".into()).stack_size(256 * 1024).spawn(move || {
            (self.beat)(true);
            self.start();
            while !self.stop {
                self.turn(Duration::MAX);
            }
            (self.beat)(false);
        })
    }

    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    fn now(&self) -> Duration {
        (self.mono)()
    }

    pub fn start(&mut self) {
        if let Err(e) = self.net.prepare() {
            log::warn!("{e}");
        }
        let name = self.identity.name().to_string();
        if self.options.hostname != name {
            if let Err(e) = self.net.set_name(&name) {
                log::warn!("{e}");
            }
        }
        // Im Zweifel gibt es eins: Der Hotspot kommt dann nach fünf Minuten.
        let known = self.net.has_known().unwrap_or_else(|e| {
            log::warn!("{e}");
            true
        });
        let started = Input::Started {
            known,
            ready: self.options.ready,
            rescue: self.options.rescue,
            address: self.identity.address(),
        };
        self.dirty = true;
        self.feed(started);
        if matches!(self.machine.state(), SetupState::Boot) {
            if let Some(ip) = self.online_address() {
                self.feed(Input::Net(NetEvent::AddressChanged(ip)));
            }
        }
    }

    fn online_address(&mut self) -> Option<IpAddr> {
        match self.net.status() {
            Ok(s) => {
                let ip = s.ip.filter(|_| s.mode == NetMode::Online);
                lock(&self.shared.view).net = s;
                ip
            }
            Err(e) => {
                log::warn!("{e}");
                None
            }
        }
    }

    /// Ein Auftrag, ein Ereignis oder ein Termin; wartet höchstens `max`.
    pub fn turn(&mut self, max: Duration) {
        match self.rx.try_recv() {
            Ok(job) => return self.job(job),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.stop = true;
                return;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let now = self.now();
        if !self.settled && now >= SETTLED {
            self.settled = true;
            self.identity.settled();
        }
        if now >= self.deadline {
            if self.machine.hotspot_up() {
                // Zuerst der Mensch: Jeder Schritt wertet auch die Termine aus.
                if self.shared.activity.swap(false, Ordering::SeqCst) {
                    self.feed(Input::Activity);
                }
                let n = self.net.hotspot_clients();
                self.feed(Input::HotspotClients(n));
            }
            return self.feed(Input::Tick);
        }
        let mut until = self.deadline;
        if !self.settled {
            until = until.min(SETTLED);
        }
        (self.beat)(false);
        let event = self.net.wait((until - now).min(max));
        (self.beat)(true);
        if let Some(e) = event {
            self.feed(Input::Net(e));
        }
    }

    fn feed(&mut self, first: Input) {
        let mut queue = VecDeque::from([first]);
        loop {
            while let Some(input) = queue.pop_front() {
                let now = self.now();
                let (machine, actions) = step(self.machine.clone(), input, now);
                if machine.state() != self.machine.state() {
                    log::info!("Netz: {}", label(&machine.state()));
                }
                self.machine = machine;
                self.publish();
                for action in actions {
                    queue.extend(self.act(action, now));
                }
            }
            if !std::mem::take(&mut self.dirty) {
                break;
            }
            // Eigene Schaltvorgänge melden sich als Ereignisse. Sie sagen
            // nichts Neues, also verwerfen und den Zustand selbst ansehen.
            while self.net.wait(Duration::ZERO).is_some() {}
            queue.extend(self.verify());
        }
    }

    fn act(&mut self, action: Action, now: Duration) -> Option<Input> {
        match action {
            Action::Scan => {
                self.dirty = true;
                let found = self.net.scan().unwrap_or_else(|e| {
                    log::warn!("{e}");
                    Vec::new()
                });
                return Some(Input::Scanned(found));
            }
            Action::StartHotspot => {
                self.dirty = true;
                let ssid = self.identity.ssid();
                let done = self.net.hotspot_start(&ssid, self.identity.password());
                if let Err(e) = &done {
                    log::error!("{e}");
                }
                return Some(Input::HotspotResult(done.is_ok()));
            }
            Action::StopHotspot => {
                self.dirty = true;
                if let Err(e) = self.net.hotspot_stop() {
                    log::warn!("{e}");
                }
            }
            Action::Connect(c) => {
                self.dirty = true;
                return Some(Input::ConnectResult(self.net.connect(&c)));
            }
            Action::RetryKnown => {
                self.dirty = true;
                let ip = self.net.retry_known().unwrap_or_else(|e| {
                    log::warn!("{e}");
                    None
                });
                return Some(Input::KnownResult(ip));
            }
            Action::Show(screen) => self.host.show(screen),
            Action::ResumePlan => self.host.resume_plan(),
            Action::SaveAddress(ip) => {
                if let Err(e) = self.identity.set_address(ip) {
                    log::warn!("Adresse nicht gemerkt: {e}");
                }
            }
            Action::Check => return self.verify(),
            Action::WakeIn(d) => self.deadline = now + d,
        }
        None
    }

    /// Stimmt noch, was die Zustandsmaschine glaubt?
    fn verify(&mut self) -> Option<Input> {
        let status = match self.net.status() {
            Ok(s) => s,
            Err(e) => {
                log::warn!("{e}");
                return None;
            }
        };
        let (mode, ip) = (status.mode, status.ip);
        lock(&self.shared.view).net = status;
        if self.machine.online() {
            return match ip {
                Some(ip) if mode == NetMode::Online => (self.machine.address() != Some(ip))
                    .then_some(Input::Net(NetEvent::AddressChanged(ip))),
                _ => Some(Input::Net(NetEvent::LinkDown)),
            };
        }
        if self.machine.hotspot_up() && mode != NetMode::Hotspot {
            log::warn!("Der Hotspot ist nicht mehr da");
            return Some(Input::HotspotResult(false));
        }
        None
    }

    fn publish(&mut self) {
        let up = self.machine.hotspot_up();
        self.shared.hotspot.store(up, Ordering::SeqCst);
        let state = self.machine.state();
        if !matches!(state, SetupState::Connecting { .. }) {
            self.shared.connecting.store(false, Ordering::SeqCst);
        }
        let mut view = lock(&self.shared.view);
        view.state = state;
        view.problem = self.machine.problem().cloned();
        view.networks = self.machine.networks().to_vec();
    }

    /// Fehler eines Auftrags, dessen Anfrage schon beantwortet ist.
    fn report(what: &str, r: Result<(), String>) {
        if let Err(e) = r {
            log::error!("{what}: {e}");
        }
    }

    fn job(&mut self, job: Job) {
        match job {
            Job::Net(input) => {
                if matches!(input, Input::OpenHotspot | Input::Rescan) {
                    std::thread::sleep(self.options.grace);
                }
                self.feed(input);
            }
            Job::Connect(c, template) => {
                std::thread::sleep(self.options.grace);
                if let Some(t) = template {
                    self.host.use_template(&t);
                }
                self.feed(Input::Connect(c));
                // Auch wenn der Auftrag nicht mehr passte: Der nächste darf kommen.
                self.shared.connecting.store(false, Ordering::SeqCst);
            }
            Job::Status(reply) => {
                if self.machine.online() {
                    self.feed(Input::Activity);
                }
                let _ = self.online_address();
                let _ = reply.send(lock(&self.shared.view).net.clone());
            }
            Job::CheckUpdate(reply) => {
                let found = self.system.check_update();
                let mut view = lock(&self.shared.view);
                let result = match found {
                    Ok(found) => {
                        view.update.available = found.as_ref().map(|u| u.version.clone());
                        view.update.notes = found.as_ref().map(|u| u.notes.clone()).unwrap_or_default();
                        view.found = found;
                        Ok(())
                    }
                    Err(e) => Err(e),
                };
                view.update.state = "idle".into();
                drop(view);
                let _ = reply.send(result);
            }
            Job::InstallUpdate(info) => {
                let done = self.system.install_update(&info);
                lock(&self.shared.view).update.state = if done.is_ok() { "idle" } else { "failed" }.into();
                Self::report("Update", done);
            }
            Job::Reboot => {
                std::thread::sleep(self.options.grace);
                Self::report("Neustart", self.system.reboot());
            }
            Job::PowerOff => {
                std::thread::sleep(self.options.grace);
                Self::report("Ausschalten", self.system.power_off());
            }
            Job::FactoryReset(keep_photos) => {
                std::thread::sleep(self.options.grace);
                // Zuerst das WLAN: Bricht der Strom danach ab, bleibt das
                // Passwort gültig und der Hotspot öffnet sich. Umgekehrt stünde
                // der Rahmen ohne Passwort gesperrt im Heimnetz.
                Self::report("WLAN vergessen", self.net.forget_known().map_err(|e| e.0));
                Self::report("Zurücksetzen", self.system.factory_reset(keep_photos));
            }
            Job::Powersave(on) => {
                Self::report("WLAN-Stromsparen", self.net.powersave(on).map_err(|e| e.0));
                self.dirty = true;
                self.feed(Input::HotspotClients(0));
            }
            Job::Rename(name) => {
                let r = self.net.set_name(&name).map_err(|e| e.0);
                if r.is_ok() {
                    Self::report("Name", self.identity.set_name(&name).map_err(|e| e.to_string()));
                    self.machine.rename(name);
                }
                Self::report("Name", r);
            }
            Job::Stop => self.stop = true,
        }
    }
}

fn label(s: &SetupState) -> String {
    match s {
        SetupState::Boot => "Start".into(),
        SetupState::Hotspot { why, problem, .. } => format!("Hotspot ({why:?}, {problem:?})"),
        SetupState::Connecting { ssid } => format!("verbindet mit {ssid:?}"),
        SetupState::Online => "verbunden".into(),
        SetupState::Lost { .. } => "WLAN weg".into(),
    }
}

impl DevicePort for Device {
    fn hotspot_active(&self) -> bool {
        self.shared.hotspot.load(Ordering::SeqCst)
    }

    fn status(&self) -> Result<NetStatus, PortError> {
        let (tx, rx) = mpsc::channel();
        self.send(Job::Status(tx))?;
        // Verbindet der Rahmen gerade, gilt der letzte bekannte Stand.
        Ok(rx.recv_timeout(Duration::from_secs(3)).unwrap_or_else(|_| lock(&self.shared.view).net.clone()))
    }

    fn setup_progress(&self) -> Result<SetupProgress, PortError> {
        self.shared.activity.store(true, Ordering::SeqCst);
        let connecting = self.shared.connecting.load(Ordering::SeqCst);
        let view = lock(&self.shared.view);
        Ok(SetupProgress {
            state: match &view.state {
                _ if connecting => "connecting",
                SetupState::Hotspot { .. } => "hotspot",
                SetupState::Online => "online",
                _ => "connecting",
            },
            networks: view.networks.clone(),
            problem: if connecting { None } else { view.problem.clone() },
        })
    }

    fn rescan(&self) -> Result<(), PortError> {
        self.send(Job::Net(Input::Rescan))
    }

    fn connect(&self, wifi: Credentials, template: Option<String>) -> Result<(), PortError> {
        if self.shared.connecting.swap(true, Ordering::SeqCst) {
            return Err(PortError::new(409, "busy", "Der Rahmen verbindet sich schon. Schau auf das Display."));
        }
        self.send(Job::Connect(wifi, template))
            .inspect_err(|_| self.shared.connecting.store(false, Ordering::SeqCst))
    }

    fn open_hotspot(&self) -> Result<(), PortError> {
        self.send(Job::Net(Input::OpenHotspot))
    }

    fn check_update(&self) -> Result<UpdateStatus, PortError> {
        let (tx, rx) = mpsc::channel();
        {
            let mut view = lock(&self.shared.view);
            if view.update.state == "installing" || view.update.state == "checking" {
                return Ok(view.update.clone());
            }
            view.update.state = "checking".into();
        }
        self.send(Job::CheckUpdate(tx))?;
        match rx.recv_timeout(Duration::from_secs(20)) {
            Ok(Err(e)) => {
                log::warn!("Update: {e}");
                Err(PortError::new(502, "update_check", "Die Suche nach Updates hat nicht geklappt. Bitte später noch einmal."))
            }
            // Dauert es länger, meldet `state` weiter "checking".
            _ => Ok(lock(&self.shared.view).update.clone()),
        }
    }

    fn install_update(&self) -> Result<(), PortError> {
        let mut view = lock(&self.shared.view);
        if view.update.state == "installing" {
            return Err(PortError::new(409, "busy", "Das Update läuft schon."));
        }
        let Some(info) = view.found.clone() else {
            return Err(PortError::new(409, "no_update", "Es gibt gerade kein Update."));
        };
        view.update.state = "installing".into();
        drop(view);
        self.send(Job::InstallUpdate(info))
    }

    fn reboot(&self) -> Result<(), PortError> {
        self.send(Job::Reboot)
    }

    fn power_off(&self) -> Result<(), PortError> {
        self.send(Job::PowerOff)
    }

    fn factory_reset(&self, keep_photos: bool) -> Result<(), PortError> {
        self.send(Job::FactoryReset(keep_photos))
    }

    fn backup(&self) -> Result<Box<dyn Read + Send>, PortError> {
        self.archive.as_ref().ok_or_else(PortError::unavailable)?.backup()
    }

    fn restore(&self, tar: &mut dyn Read) -> Result<RestoreReport, PortError> {
        self.archive.as_ref().ok_or_else(PortError::unavailable)?.restore(tar)
    }
}
