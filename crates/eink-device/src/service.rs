//! Der Faden `device`: führt die Zustandsmaschine aus und beantwortet die
//! Weboberfläche ([`DevicePort`]).

use std::collections::VecDeque;
use std::io::Read;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eink_core::ports::{
    DevicePort, HotspotConfig, HotspotStatus, PortError, RestoreReport, SetupProgress, UpdateStatus,
};
use eink_core::{say, Credentials, NetEvent, NetMode, NetStatus, Say, Screen, UpdateInfo};

use crate::identity::{digits, good_password, good_ssid, good_times, hostname, Identity};
use crate::setup::CODE_VALID;
use crate::{step, Action, Facts, Input, Machine, NetControl, SetupState, System, Waker};

/// So lange muss das Programm laufen, damit ein Start nicht als kurz zählt.
/// Auf dem Zero W zählt ein Start erst rund 50 s nach dem Einstecken (Dienst
/// 41 bis 42 s nach dem Kernel, fünf Starte aus dem Journal). Wer zwischen 1,5
/// und 4 min wartet, trifft das Fenster also sicher.
const SETTLED: Duration = Duration::from_secs(240);
/// So oft darf man sich beim Code vertippen.
const CODE_TRIES: u8 = 5;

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
    /// Minute des Tages in der eingestellten Zeitzone, `None`: Uhrzeit
    /// unbekannt. Wird im Faden `device` gerufen und darf nicht blockieren.
    pub wall: Arc<dyn Fn() -> Option<u16> + Send + Sync>,
}

enum Job {
    Net(Input),
    Connect(Credentials, Option<String>),
    SetOwn(HotspotConfig),
    Leave,
    Clock,
    Status(mpsc::Sender<NetStatus>),
    CheckUpdate(mpsc::Sender<Result<(), Say>>),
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
    /// Ohne Internet: eigener Hotspot, auch auf Probe.
    own: AtomicBool,
    /// Eine Anmeldung über den Hotspot soll den Faden sofort wecken.
    awaits_login: AtomicBool,
    code: Mutex<Option<Code>>,
    view: Mutex<View>,
}

/// Steht auf dem Display. Bewusst ohne `Debug`.
struct Code {
    digits: String,
    until: Duration,
    tries: u8,
}

/// Dauert immer gleich lang, egal wie viele Stellen stimmen.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = u8::from(a.len() != b.len());
    for (i, x) in b.iter().enumerate() {
        diff |= std::hint::black_box(x ^ a.get(i).copied().unwrap_or(0));
    }
    std::hint::black_box(diff) == 0
}

struct View {
    state: SetupState,
    problem: Option<eink_core::ConnectError>,
    networks: Vec<eink_core::Wifi>,
    net: NetStatus,
    update: UpdateStatus,
    found: Option<UpdateInfo>,
    /// Nur bestätigter Dauerbetrieb.
    own: bool,
    hotspot: HotspotConfig,
    trial_until: Option<Duration>,
    home_known: bool,
    rejected: Option<&'static str>,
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
    /// Bekannte WLANs ließen sich noch nicht stilllegen.
    park_due: bool,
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
    mono: Mono,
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
            own: AtomicBool::new(identity.own_hotspot()),
            awaits_login: AtomicBool::new(false),
            code: Mutex::new(None),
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
                own: identity.own_hotspot(),
                hotspot: identity.hotspot(),
                trial_until: None,
                home_known: false,
                rejected: None,
            }),
        });
        let facts = Facts {
            ssid: identity.ssid(),
            password: identity.password().into(),
            name: identity.name().into(),
            port: options.port,
        };
        let device = Device { tx, wake: net.waker(), shared: shared.clone(), archive, mono: mono.clone() };
        let machine = Machine::new(facts).with_mode(identity.own_hotspot(), identity.hotspot().times);
        let runner = Runner {
            net,
            system,
            host,
            identity,
            options,
            mono,
            machine,
            rx,
            shared,
            deadline: Duration::ZERO,
            dirty: false,
            settled: false,
            park_due: false,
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
            None => Err(PortError::new(400, "invalid", say!(de: "Der Name braucht mindestens einen Buchstaben.", en: "The name needs at least one letter."))),
        }
    }

    fn idle(&self) -> Result<(), PortError> {
        if self.shared.connecting.load(Ordering::SeqCst) { Err(busy()) } else { Ok(()) }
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
        // Der Rückweg ins Heim-WLAN brach nach dem Speichern ab.
        if self.identity.parked() && !self.identity.own_hotspot() {
            self.park(false);
        }
        if self.options.rescue && self.options.ready {
            self.offer_code();
        }
        let now = self.now();
        self.machine = self.machine.clone().with_wall((self.options.wall)(), now);
        let hint = self.identity.second_start();
        let started = Input::Started {
            known,
            ready: self.options.ready,
            rescue: self.options.rescue,
            hint,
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

    /// Nur wer vor dem Rahmen steht, kann den Code lesen.
    fn offer_code(&mut self) {
        let digits = match digits() {
            Ok(d) => d,
            Err(e) => return log::error!("no code for a new password: {e}"),
        };
        let now = self.now();
        self.machine = self.machine.clone().with_code(Some(digits.clone()), now);
        *lock(&self.shared.code) = Some(Code { digits, until: now + CODE_VALID, tries: 0 });
    }

    fn park(&mut self, on: bool) {
        let done = self.net.park_known(on);
        self.park_due = on && done.is_err();
        match done {
            Err(e) => log::warn!("{e}"),
            Ok(()) if !on => {
                if let Err(e) = self.identity.released() {
                    log::warn!("approval not saved: {e}");
                }
            }
            Ok(()) => {}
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
            if self.machine.own() {
                self.feed(Input::Wall((self.options.wall)()));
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
                    log::info!("network: {}", label(&machine.state()));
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
                if self.park_due && self.machine.own() {
                    self.park(true);
                }
                let c = self.machine.hotspot();
                let done = self.net.hotspot_start(&c.ssid, &c.password, self.machine.own_mode());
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
                    log::warn!("address not saved: {e}");
                }
            }
            Action::SaveOwn(c) => {
                let done = self.identity.set_own(&c);
                if let Err(e) = &done {
                    log::warn!("mode not saved: {e}");
                }
                return Some(Input::Saved(done.is_ok()));
            }
            Action::SaveHome => {
                let done = self.identity.set_home();
                if let Err(e) = &done {
                    log::warn!("mode not saved: {e}");
                }
                return Some(Input::Saved(done.is_ok()));
            }
            Action::Park(on) => {
                self.dirty = true;
                self.park(on);
            }
            Action::RadioOff => {
                self.dirty = true;
                if let Err(e) = self.net.radio_off() {
                    log::warn!("{e}");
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
            log::warn!("the hotspot is gone");
            return Some(Input::HotspotResult(false));
        }
        None
    }

    fn publish(&mut self) {
        let up = self.machine.hotspot_up();
        self.shared.own.store(self.machine.own_mode(), Ordering::SeqCst);
        self.shared.hotspot.store(up, Ordering::SeqCst);
        self.shared.awaits_login.store(self.machine.awaits_login(), Ordering::SeqCst);
        let state = self.machine.state();
        if !matches!(state, SetupState::Connecting { .. }) {
            self.shared.connecting.store(false, Ordering::SeqCst);
        }
        let mut view = lock(&self.shared.view);
        view.state = state;
        view.problem = self.machine.problem().cloned();
        view.networks = self.machine.networks().to_vec();
        view.own = self.machine.own();
        view.hotspot = self.machine.hotspot();
        view.trial_until = self.machine.trial_until();
        view.home_known = self.machine.known();
        view.rejected = self.machine.rejected();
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
            Job::SetOwn(c) => {
                if self.machine.needs_trial(&c) {
                    std::thread::sleep(self.options.grace);
                }
                self.feed(Input::SetOwn(c));
            }
            Job::Leave => {
                std::thread::sleep(self.options.grace);
                self.feed(Input::Leave);
                self.shared.connecting.store(false, Ordering::SeqCst);
            }
            Job::Clock => self.feed(Input::Wall((self.options.wall)())),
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
                        view.update.notes = found.as_ref().map(|u| eink_core::Say::from(u.notes.clone())).unwrap_or_default();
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
                Self::report("update", done.map_err(|e| e.en));
            }
            Job::Reboot => {
                std::thread::sleep(self.options.grace);
                Self::report("restart", self.system.reboot());
            }
            Job::PowerOff => {
                std::thread::sleep(self.options.grace);
                Self::report("power off", self.system.power_off());
            }
            Job::FactoryReset(keep_photos) => {
                std::thread::sleep(self.options.grace);
                // Zuerst das WLAN: Bricht der Strom danach ab, bleibt das
                // Passwort gültig und der Hotspot öffnet sich. Umgekehrt stünde
                // der Rahmen ohne Passwort gesperrt im Heimnetz.
                Self::report("forget Wi-Fi", self.net.forget_known().map_err(|e| e.0));
                Self::report("factory reset", self.system.factory_reset(keep_photos));
            }
            Job::Powersave(on) => {
                Self::report("Wi-Fi power saving", self.net.powersave(on).map_err(|e| e.0));
                self.dirty = true;
                self.feed(Input::HotspotClients(0));
            }
            Job::Rename(name) => {
                let r = self.net.set_name(&name).map_err(|e| e.0);
                if r.is_ok() {
                    Self::report("name", self.identity.set_name(&name).map_err(|e| e.to_string()));
                    self.machine.rename(name, self.identity.ssid());
                }
                Self::report("name", r);
            }
            Job::Stop => self.stop = true,
        }
    }
}

fn label(s: &SetupState) -> String {
    match s {
        SetupState::Boot => "starting".into(),
        SetupState::Hotspot { why, problem, .. } => format!("Hotspot ({why:?}, {problem:?})"),
        SetupState::Connecting { ssid } => format!("connecting to {ssid:?}"),
        SetupState::Online => "connected".into(),
        SetupState::Lost { .. } => "Wi-Fi lost".into(),
    }
}

fn busy() -> PortError {
    PortError::new(409, "busy", say!(de: "Der Rahmen verbindet sich schon. Schau auf das Display.", en: "The frame is already connecting. Look at the display."))
}

fn not_own() -> PortError {
    PortError::new(409, "not_own", say!(de: "Der Rahmen läuft gerade nicht mit eigenem Hotspot.", en: "The frame isn’t running its own hotspot right now."))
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

    fn reset_code_shown(&self) -> bool {
        let now = (self.mono)();
        lock(&self.shared.code).as_ref().is_some_and(|c| now < c.until)
    }

    fn sign_in_with(&self, start: String) {
        let _ = self.send(Job::Net(Input::SignIn(start)));
    }

    fn connect(&self, wifi: Credentials, template: Option<String>) -> Result<(), PortError> {
        if self.shared.connecting.swap(true, Ordering::SeqCst) {
            return Err(busy());
        }
        self.send(Job::Connect(wifi, template))
            .inspect_err(|_| self.shared.connecting.store(false, Ordering::SeqCst))
    }

    fn open_hotspot(&self) -> Result<(), PortError> {
        self.send(Job::Net(Input::OpenHotspot))
    }

    fn own_hotspot(&self) -> bool {
        self.shared.own.load(Ordering::SeqCst)
    }

    fn hotspot_status(&self) -> Result<HotspotStatus, PortError> {
        let now = (self.mono)();
        let view = lock(&self.shared.view);
        Ok(HotspotStatus {
            own: view.own,
            config: view.hotspot.clone(),
            trial_s: view.trial_until.map(|t| t.saturating_sub(now).as_secs() as u32),
            home_known: view.home_known,
            problem: view.rejected,
            sending: self.hotspot_active(),
        })
    }

    fn set_hotspot(&self, wanted: HotspotConfig) -> Result<(), PortError> {
        let invalid = |m: Say| Err(PortError::new(400, "invalid", m));
        if !good_ssid(&wanted.ssid) {
            return invalid(say!(de: "Der Name des Hotspots braucht 1 bis 32 Zeichen. Umlaute zählen doppelt, Emojis vierfach.", en: "The hotspot name needs 1 to 32 characters. Accented letters count twice, emojis four times."));
        }
        if !good_password(&wanted.password) {
            return invalid(say!(de: "Das Passwort braucht 8 bis 63 Zeichen, ohne Umlaute und Emojis.", en: "The password needs 8 to 63 characters, without accented letters or emojis."));
        }
        if !good_times(&wanted.times) {
            return invalid(say!(de: "Beginn und Ende müssen verschiedene Uhrzeiten sein.", en: "Start and end need to be different times."));
        }
        self.idle()?;
        self.send(Job::SetOwn(wanted))
    }

    fn leave_hotspot(&self) -> Result<(), PortError> {
        {
            let view = lock(&self.shared.view);
            if !view.own {
                return Err(not_own());
            }
            if !view.home_known {
                return Err(PortError::new(409, "no_home", say!(de: "Der Rahmen kennt kein früheres WLAN. Bitte eins auswählen.", en: "The frame doesn’t know an earlier Wi-Fi network. Please choose one.")));
            }
        }
        if self.shared.connecting.swap(true, Ordering::SeqCst) {
            return Err(busy());
        }
        self.send(Job::Leave).inspect_err(|_| self.shared.connecting.store(false, Ordering::SeqCst))
    }

    fn show_hotspot(&self) -> Result<(), PortError> {
        if !self.own_hotspot() {
            return Err(not_own());
        }
        self.send(Job::Net(Input::ShowHotspot))
    }

    fn hotspot_used(&self) {
        self.shared.activity.store(true, Ordering::SeqCst);
        // Nur die erste Anmeldung stellt einen Auftrag ein, nicht jede Anfrage.
        if self.shared.awaits_login.swap(false, Ordering::SeqCst) {
            let _ = self.send(Job::Net(Input::Used));
        }
    }

    fn clock_changed(&self) {
        let _ = self.send(Job::Clock);
    }

    fn take_reset_code(&self, code: &str) -> Result<(), PortError> {
        let mut slot = lock(&self.shared.code);
        let gone = || {
            PortError::new(410, "no_code", say!(de: "Gerade gilt kein Code. Den Stecker dreimal kurz ziehen, dann steht ein neuer auf dem Display.", en: "There’s no valid code right now. Unplug the frame three times in quick succession and a new one appears on the display."))
        };
        let now = (self.mono)();
        let Some(known) = slot.as_mut().filter(|c| now < c.until) else {
            *slot = None;
            return Err(gone());
        };
        known.tries += 1;
        let right = same(code.trim(), &known.digits);
        let left = CODE_TRIES - known.tries;
        if right || left == 0 {
            *slot = None;
            let _ = self.send(Job::Net(Input::CodeGone(right)));
        }
        match (right, left) {
            (true, _) => Ok(()),
            (_, 0) => Err(gone()),
            (_, 1) => Err(PortError::new(403, "wrong_code", say!(de: "Der Code stimmt nicht. Noch ein Versuch.", en: "That code isn’t right. One more try."))),
            _ => Err(PortError::new(403, "wrong_code", say!(de: "Der Code stimmt nicht. Noch {left} Versuche.", en: "That code isn’t right. {left} tries left."))),
        }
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
                log::warn!("update: {}", e.en);
                Err(PortError::new(502, "update_check", say!(de: "Die Suche nach Updates hat nicht geklappt. Bitte später noch einmal.", en: "Checking for updates didn’t work. Please try again later.")))
            }
            // Dauert es länger, meldet `state` weiter "checking".
            _ => Ok(lock(&self.shared.view).update.clone()),
        }
    }

    fn install_update(&self) -> Result<(), PortError> {
        let mut view = lock(&self.shared.view);
        if view.update.state == "installing" {
            return Err(PortError::new(409, "busy", say!(de: "Das Update läuft schon.", en: "The update is already running.")));
        }
        let Some(info) = view.found.clone() else {
            return Err(PortError::new(409, "no_update", say!(de: "Es gibt gerade kein Update.", en: "There’s no update right now.")));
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
