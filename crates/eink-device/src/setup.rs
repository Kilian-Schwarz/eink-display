//! Zustandsmaschine der Einrichtung. Rein: Sie kennt keine Umsetzung von
//! `NetControl` und liest keine Uhr.
//!
//! Zwei Zusagen halten die Tests fest: Der Rahmen ist nach spätestens
//! [`OUTAGE`] (plus laufendem Versuch) wieder erreichbar, im WLAN oder über
//! den Hotspot. Und er zeichnet dabei nur wenige Bilder.
//!
//! Im eigenen Betrieb gibt es kein Heim-WLAN: Der Rahmen sendet selbst und
//! versucht bekannte Netze nie von allein. Außerhalb der gewählten Zeiten ruht
//! der Funk ([`Radio::Rest`]); Einstecken hilft dann immer. Eine Umstellung gilt
//! erst, wenn sich jemand über den neuen Hotspot angemeldet hat ([`Trial`]).

use std::net::IpAddr;
use std::time::Duration;

use eink_core::{say, Say};
use eink_core::ports::{HotspotConfig, HotspotTimes};
use eink_core::{ConnectError, Credentials, NetEvent, Screen, Why, Wifi};

const fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}
const fn mins(m: u64) -> Duration {
    Duration::from_secs(m * 60)
}

/// So lange ohne Netz, dann öffnet der Rahmen den Hotspot. Ein Router braucht
/// nach einem Stromausfall mehrere Minuten.
pub const OUTAGE: Duration = mins(5);
/// Bekannte Netze erneut versuchen, solange der Hotspot noch nicht läuft.
const RETRY: Duration = secs(60);
/// Danach noch einmal, während der Hotspot läuft und ihn niemand benutzt.
const RETRY_HOTSPOT: Duration = mins(3);
const RETRY_HOTSPOT_LATER: Duration = mins(10);
/// Hotspot auf Wunsch geöffnet, aber niemand kommt: zurück ins alte WLAN.
const UNUSED: Duration = mins(10);
/// So lange nach dem letzten Seitenaufruf gilt jemand als anwesend.
const PRESENT: Duration = mins(5);
/// Ein verbundenes Handy ohne Seitenaufruf hält den Hotspot höchstens so lange.
const HOLD_IDLE: Duration = mins(15);
const HOLD_ACTIVE: Duration = mins(30);
/// Adresse oder Hinweis bleibt stehen, dann kommt das Bild zurück.
pub const NOTICE: Duration = mins(10);
const NOTICE_MIN: Duration = mins(3);
/// Hotspot-Bilder je Einrichtung ohne Wartezeit. Mit „Verbunden“ sind es drei.
const FREE_SHOWS: u32 = 2;
const SHOW_GAP: Duration = mins(10);
/// Bei wackeligem WLAN höchstens einmal je Stunde „WLAN weg“ zeigen.
const LOST_GAP: Duration = mins(60);
const ADDRESS_GAP: Duration = mins(24 * 60);
/// Kein Ergebnis nach dieser Zeit gilt als gescheitert.
const STUCK: Duration = mins(4);
const CHECK_ONLINE: Duration = mins(30);
const CHECK_HOTSPOT: Duration = mins(5);
const POLL_CLIENTS: Duration = secs(60);
/// So oft darf der Hotspot nicht starten, bis das Display es sagt.
const DEFECT_AFTER: u32 = 3;

/// Nach dem Einstecken sendet der eigene Hotspot in jedem Fall so lange.
pub const PLUGGED: Duration = mins(30);
/// So lange hat man Zeit, sich über den neuen Hotspot anzumelden.
pub const TRIAL: Duration = mins(10);
/// So oft darf der neue Hotspot nicht starten.
const TRIAL_FAILURES: u32 = 3;
/// Name und Passwort auf Wunsch zeigen.
const SHOWN: Duration = mins(10);
/// Hinweis beim zweiten kurzen Start, danach wieder das Bild.
pub const HINT: Duration = mins(2);
/// So lange gilt der Code nach dreimaligem Einstecken.
pub const CODE_VALID: Duration = mins(15);
/// In der Ruhe nachsehen, ob sich die Uhrzeit verschoben hat (Sommerzeit).
const REST_CHECK: Duration = mins(10);
const DAY: u16 = 24 * 60;

/// Warum eine Umstellung zurückgenommen wurde.
pub const UNUSED_TRIAL: &str = "unused";
pub const START_FAILED: &str = "start_failed";
pub const STORAGE: &str = "storage";

/// Das frühere WLAN war beim Rückweg nicht erreichbar.
pub const HOME_GONE: &str = "home_unreachable";
/// `ConnectError::Other` mit einem dieser Werte bekommt einen eigenen Text.
pub const WPA3_ONLY: &str = "wpa3_only";
pub const NEEDS_USER: &str = "needs_user";
pub const WEP_ONLY: &str = "wep_only";

/// Was auf dem Display steht und sich im Betrieb nicht ändert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub ssid: String,
    pub password: String,
    pub name: String,
    pub port: u16,
}

impl Facts {
    fn port(&self) -> String {
        if self.port == 80 {
            String::new()
        } else {
            format!(":{}", self.port)
        }
    }

    pub fn hotspot(&self, problem: Option<Say>) -> Screen {
        Screen::Hotspot {
            ssid: self.ssid.clone(),
            password: self.password.clone(),
            url: format!("http://{}{}", crate::HOTSPOT_IP, self.port()),
            problem,
            own: false,
            code: None,
            // The engine knows whether a language was chosen.
            both: false,
        }
    }

    pub fn connected(&self, ip: IpAddr) -> Screen {
        Screen::Connected { url_ip: self.url(ip), url_name: format!("http://{}.local{}", self.name, self.port()), start: None }
    }

    fn url(&self, ip: IpAddr) -> String {
        match ip {
            IpAddr::V4(v) => format!("http://{v}{}", self.port()),
            IpAddr::V6(v) => format!("http://[{v}]{}", self.port()),
        }
    }
}

/// Zustand, wie ihn die Weboberfläche und das Protokoll sehen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupState {
    Boot,
    Hotspot { why: Why, networks: Vec<Wifi>, problem: Option<ConnectError> },
    Connecting { ssid: String },
    Online,
    Lost { since: Duration },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Started {
        /// Es gibt ein gespeichertes WLAN.
        known: bool,
        /// Das Passwort des Rahmens ist gesetzt. Ohne ist die Oberfläche im
        /// Heimnetz gesperrt, dann hilft nur die Einrichtung.
        ready: bool,
        /// Der Mensch hat den Hotspot mit dem Stecker angefordert.
        rescue: bool,
        /// Zweiter kurzer Start hintereinander: Einer fehlt noch.
        hint: bool,
        /// Zuletzt gezeigte Adresse.
        address: Option<IpAddr>,
    },
    Net(NetEvent),
    /// WLAN wechseln (`POST /api/device/wifi/change`).
    OpenHotspot,
    Connect(Credentials),
    /// Geheimnis für die erste Anmeldung, steht nach dem Verbinden im QR-Code.
    SignIn(String),
    Rescan,
    Scanned(Vec<Wifi>),
    HotspotResult(bool),
    ConnectResult(Result<IpAddr, ConnectError>),
    KnownResult(Option<IpAddr>),
    Tick,
    HotspotClients(u32),
    /// Jemand benutzt die Seite.
    Activity,
    /// Minute des Tages; `None`: Uhrzeit unbekannt.
    Wall(Option<u16>),
    /// Dauerbetrieb mit eigenem Hotspot beginnen oder ändern.
    SetOwn(HotspotConfig),
    /// Zurück ins frühere WLAN, ohne neues Passwort.
    Leave,
    /// Name und Passwort auf das Display.
    ShowHotspot,
    /// Jemand hat sich über den Hotspot mit dem Passwort des Rahmens angemeldet.
    Used,
    /// Der Code gilt nicht mehr: benutzt (`true`) oder zu oft falsch.
    CodeGone(bool),
    /// Antwort auf `SaveOwn` und `SaveHome`.
    Saved(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Antwort: `Scanned`.
    Scan,
    /// Antwort: `HotspotResult`.
    StartHotspot,
    StopHotspot,
    /// Antwort: `ConnectResult`.
    Connect(Credentials),
    /// Antwort: `KnownResult`.
    RetryKnown,
    Show(Screen),
    ResumePlan,
    /// Adresse merken, damit ein Wechsel nach einem Neustart auffällt.
    SaveAddress(IpAddr),
    /// Betriebsart speichern. Antwort: `Saved`.
    SaveOwn(HotspotConfig),
    SaveHome,
    /// Bekannte WLANs stilllegen (`true`) oder wieder freigeben.
    Park(bool),
    RadioOff,
    /// Tatsächlichen Zustand mit dem erwarteten vergleichen.
    Check,
    /// Steht genau einmal am Ende jeder Antwort.
    WakeIn(Duration),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Radio {
    Starting,
    Up,
    /// Hotspot aus, bekannte Netze werden versucht.
    Trying,
    /// Start gescheitert, wartet auf den nächsten Versuch.
    Down,
    /// Gewollte Ruhe außerhalb der Zeiten.
    Rest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Boot,
    Lost,
    Hotspot(Radio),
    Connecting,
    /// WLAN-Wechsel gescheitert, zurück ins alte Netz.
    Returning,
    Online,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Shown {
    Plan,
    Hotspot(Screen),
    Address(IpAddr),
    Notice,
    Defect,
    /// „Noch einmal einstecken“, bis zu diesem Zeitpunkt.
    Hint(Duration),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Came {
    New,
    AfterFailedChange,
    Back,
}

/// Neuer Hotspot auf Probe. Steht nur im Speicher: Nach einem Stromausfall
/// gilt der alte Zustand.
#[derive(Clone, Debug)]
struct Trial {
    wanted: HotspotConfig,
    until: Duration,
    /// Hat schon gesendet, die Frist läuft.
    sent: bool,
}

/// Was nach dem Speichern der Betriebsart geschieht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saving {
    Trial,
    Times(HotspotTimes),
    Home(IpAddr),
}

#[derive(Clone, Debug)]
pub struct Machine {
    facts: Facts,
    phase: Phase,
    /// Beginn der Phase.
    since: Duration,
    why: Why,
    ready: bool,
    known: bool,
    networks: Vec<Wifi>,
    ssid: String,
    problem: Option<ConnectError>,
    /// `RetryKnown` läuft (Boot, Lost).
    trying: bool,
    /// Beginn der laufenden Aktion.
    asked: Duration,
    retry_at: Duration,
    retries: u32,
    failures: u32,
    clients: u32,
    active_at: Option<Duration>,
    busy_since: Option<Duration>,
    shown: Shown,
    shows: u32,
    last_show: Duration,
    lost_shown: Option<Duration>,
    defect_shown: Option<Duration>,
    resume_at: Option<Duration>,
    address: Option<IpAddr>,
    address_shown: Option<Duration>,
    announce: bool,
    check_at: Duration,
    /// Dauerbetrieb nur mit eigenem Hotspot, gespeichert.
    own: bool,
    /// Name des Hotspots ab der nächsten Einrichtung.
    next_ssid: Option<String>,
    times: HotspotTimes,
    trial: Option<Trial>,
    saving: Option<Saving>,
    /// Einrichtung für ein neues WLAN aus dem eigenen Betrieb: Beginn.
    detour: Option<Duration>,
    /// Warum die letzte Umstellung zurückgenommen wurde.
    rejected: Option<&'static str>,
    /// Bis dahin sendet der eigene Hotspot unabhängig von den Zeiten.
    hold_until: Duration,
    /// Bis dahin steht er auf dem Display.
    show_until: Duration,
    code: Option<(String, Duration)>,
    /// Geheimnis für die erste Anmeldung; wird einmal gezeigt.
    sign_in: Option<String>,
    /// Minute des Tages und wann sie galt.
    wall: Option<(u16, Duration)>,
}

pub fn step(mut m: Machine, input: Input, mono: Duration) -> (Machine, Vec<Action>) {
    let mut out = Vec::new();
    m.handle(input, mono, &mut out);
    m.due(mono, &mut out);
    let wake = m.next(mono).saturating_sub(mono).max(secs(1));
    out.push(Action::WakeIn(wake));
    (m, out)
}

impl Machine {
    pub fn new(facts: Facts) -> Self {
        Machine {
            facts,
            phase: Phase::Boot,
            since: Duration::ZERO,
            why: Why::FirstRun,
            ready: false,
            known: false,
            networks: Vec::new(),
            ssid: String::new(),
            problem: None,
            trying: false,
            asked: Duration::ZERO,
            retry_at: Duration::ZERO,
            retries: 0,
            failures: 0,
            clients: 0,
            active_at: None,
            busy_since: None,
            shown: Shown::Plan,
            shows: 0,
            last_show: Duration::ZERO,
            lost_shown: None,
            defect_shown: None,
            resume_at: None,
            address: None,
            address_shown: None,
            announce: false,
            check_at: Duration::ZERO,
            own: false,
            next_ssid: None,
            times: HotspotTimes::default(),
            trial: None,
            saving: None,
            detour: None,
            rejected: None,
            hold_until: Duration::ZERO,
            show_until: Duration::ZERO,
            code: None,
            sign_in: None,
            wall: None,
        }
    }

    /// Betriebsart, wie sie gespeichert ist. Vor `Started` zu rufen.
    pub fn with_mode(mut self, own: bool, times: HotspotTimes) -> Self {
        (self.own, self.times) = (own, times);
        self
    }

    /// Code für ein neues Passwort des Rahmens, gilt ab `now`.
    pub fn with_code(mut self, code: Option<String>, now: Duration) -> Self {
        self.code = code.map(|c| (c, now + CODE_VALID));
        self
    }

    pub fn with_wall(mut self, at: Option<u16>, now: Duration) -> Self {
        self.wall = at.map(|m| (m % DAY, now));
        self
    }

    /// Dauerbetrieb gilt (gespeichert).
    pub fn own(&self) -> bool {
        self.own
    }

    /// Der Hotspot, der sendet oder senden soll, ist der eigene, nicht der zur
    /// Einrichtung. Auch auf Probe.
    pub fn own_mode(&self) -> bool {
        (self.own || self.trial.is_some()) && self.detour.is_none()
    }

    /// Was der Hotspot senden soll; auf Probe schon das Neue.
    pub fn hotspot(&self) -> HotspotConfig {
        match &self.trial {
            Some(t) => t.wanted.clone(),
            None => HotspotConfig {
                ssid: self.facts.ssid.clone(),
                password: self.facts.password.clone(),
                times: self.times,
            },
        }
    }

    pub fn trial_until(&self) -> Option<Duration> {
        self.trial.as_ref().map(|t| t.until)
    }

    pub fn rejected(&self) -> Option<&'static str> {
        self.rejected
    }

    /// Eine Anmeldung ändert jetzt etwas: Probe bestätigt oder Passwort gesetzt.
    pub fn awaits_login(&self) -> bool {
        self.hotspot_up() && (self.trial.is_some() || (self.own && !self.ready))
    }

    pub fn known(&self) -> bool {
        self.known
    }

    /// Eine Änderung nur der Zeiten braucht keine Probe.
    pub fn needs_trial(&self, c: &HotspotConfig) -> bool {
        !self.own || self.trial.is_some() || c.ssid != self.facts.ssid || c.password != self.facts.password
    }

    pub fn state(&self) -> SetupState {
        match self.phase {
            Phase::Boot => SetupState::Boot,
            Phase::Lost => SetupState::Lost { since: self.since },
            Phase::Hotspot(_) => SetupState::Hotspot {
                why: self.why,
                networks: self.networks.clone(),
                problem: self.problem.clone(),
            },
            Phase::Connecting | Phase::Returning => SetupState::Connecting { ssid: self.ssid.clone() },
            Phase::Online => SetupState::Online,
        }
    }

    pub fn networks(&self) -> &[Wifi] {
        &self.networks
    }

    pub fn problem(&self) -> Option<&ConnectError> {
        self.problem.as_ref()
    }

    /// Hotspot sendet.
    pub fn hotspot_up(&self) -> bool {
        self.phase == Phase::Hotspot(Radio::Up)
    }

    pub fn online(&self) -> bool {
        self.phase == Phase::Online
    }

    pub fn address(&self) -> Option<IpAddr> {
        self.address
    }

    /// Neuer Netzwerkname. Der Hotspot heißt erst bei der nächsten Einrichtung
    /// `ssid`: Mittendrin fände das Handy ihn nicht wieder.
    pub fn rename(&mut self, name: String, ssid: String) {
        self.facts.name = name;
        self.next_ssid = Some(ssid);
    }

    /// Ohne Passwort des Rahmens wäre er im Heimnetz gesperrt. Im eigenen
    /// Betrieb und auf Probe geht er nie von selbst.
    fn can_retry(&self) -> bool {
        self.ready && self.known && !self.own && self.trial.is_none()
    }

    /// Minute des Tages jetzt, aus der letzten Angabe fortgeschrieben.
    fn minute(&self, now: Duration) -> Option<u16> {
        let (at, since) = self.wall?;
        let passed = now.saturating_sub(since).as_secs() / 60;
        Some(((u64::from(at) + passed) % u64::from(DAY)) as u16)
    }

    /// Bis wann der eigene Hotspot senden soll; `None`: ohne Ende. Liegt es
    /// nicht in der Zukunft, ist Ruhe.
    fn sends_until(&self, now: Duration) -> Option<Duration> {
        if !self.own || self.trial.is_some() || self.detour.is_some() || !self.ready || self.saving.is_some() {
            return None;
        }
        let window = match self.times {
            HotspotTimes::Always => return None,
            HotspotTimes::AfterPower => Duration::ZERO,
            HotspotTimes::Daily { from, to } => {
                // Ohne Uhrzeit durchgehend, sonst brächte sie nie jemand mit.
                let at = self.minute(now)?;
                if in_window(from, to, at) {
                    now + ahead(at, to)
                } else {
                    Duration::ZERO
                }
            }
        };
        let present = self.active_at.map_or(Duration::ZERO, |t| t + PRESENT);
        let code = self.code.as_ref().map_or(Duration::ZERO, |c| c.1);
        Some(window.max(present).max(code).max(self.hold_until).max(self.show_until))
    }

    fn rests(&self, now: Duration) -> bool {
        self.sends_until(now).is_some_and(|t| t <= now)
    }

    /// Der Hotspot soll jetzt auf dem Display stehen. Im eigenen Betrieb bleibt
    /// sonst das Bild.
    fn wants_screen(&self, now: Duration) -> bool {
        !self.own || self.trial.is_some() || self.detour.is_some() || !self.ready || now < self.show_until
    }

    fn hotspot_screen(&self) -> Screen {
        let mut screen = self.facts.hotspot(self.trouble());
        let c = self.hotspot();
        if let Screen::Hotspot { ssid, password, own, code, .. } = &mut screen {
            (*ssid, *password, *own) = (c.ssid, c.password, self.own_mode());
            // Solange er gilt, führt jede Adresse des Hotspots zu seiner Eingabe.
            *code = self.code.as_ref().map(|c| c.0.clone());
        }
        screen
    }

    fn enter(&mut self, phase: Phase, now: Duration) {
        self.phase = phase;
        self.since = now;
        self.asked = now;
        self.trying = false;
    }

    fn handle(&mut self, input: Input, now: Duration, out: &mut Vec<Action>) {
        match (input, self.phase) {
            (Input::Started { known, ready, rescue, hint, address }, _) => {
                (self.known, self.ready, self.address) = (known, ready, address);
                if self.own {
                    self.hold_until = now + PLUGGED;
                    if rescue {
                        self.show_until = now + CODE_VALID;
                    } else if hint && ready {
                        self.show(once_more(), Shown::Hint(now + HINT), now, out);
                    }
                    out.push(Action::Park(true));
                    self.open(Why::UserRequest, now, out);
                } else if !known || !ready {
                    self.open(Why::FirstRun, now, out);
                } else if rescue {
                    self.open(Why::UserRequest, now, out);
                } else {
                    self.enter(Phase::Boot, now);
                    // NetworkManager verbindet sich beim Start selbst.
                    self.retry_at = now + secs(45);
                }
            }

            (Input::Net(NetEvent::AddressChanged(ip)), Phase::Boot | Phase::Lost) => {
                self.arrive(ip, Came::Back, now, out);
            }
            (Input::Net(NetEvent::AddressChanged(ip)), Phase::Online) if self.address != Some(ip) => {
                self.arrive(ip, Came::Back, now, out);
            }
            (Input::Net(NetEvent::LinkDown), Phase::Online) => {
                self.enter(Phase::Lost, now);
                self.retry_at = now + secs(20);
            }
            (Input::Net(NetEvent::LinkUp), Phase::Lost | Phase::Boot) => {
                self.retry_at = self.retry_at.min(now + secs(15));
            }
            (Input::Net(NetEvent::LinkUp), Phase::Online)
            | (Input::Net(NetEvent::LinkDown), Phase::Hotspot(Radio::Up)) => out.push(Action::Check),

            (Input::Wall(at), _) => *self = self.clone().with_wall(at, now),
            (Input::CodeGone(used), _) => {
                self.code = None;
                if used {
                    self.show_until = Duration::ZERO;
                }
            }
            (Input::SignIn(start), _) => self.sign_in = Some(start),
            (Input::Saved(ok), _) => self.saved(ok, now, out),
            (Input::ShowHotspot, Phase::Hotspot(_)) if self.own && self.trial.is_none() => {
                self.problem = None;
                self.rejected = None;
                self.shows = 0;
                self.show_until = self.show_until.max(now + SHOWN);
            }
            // Mitten im Verbinden ist der nächste Schritt noch offen.
            (Input::SetOwn(_), Phase::Connecting | Phase::Returning) => {}
            (Input::SetOwn(c), _) if self.saving.is_none() => {
                self.rejected = None;
                if self.needs_trial(&c) {
                    self.trial = Some(Trial { wanted: c, until: now + TRIAL, sent: false });
                    self.detour = None;
                    out.push(Action::StopHotspot);
                    self.open(Why::UserRequest, now, out);
                } else if c.times != self.times {
                    self.saving = Some(Saving::Times(self.times));
                    self.asked = now;
                    self.times = c.times;
                    out.push(Action::SaveOwn(c));
                }
            }
            (Input::Used, Phase::Hotspot(radio)) => {
                self.touch(now);
                self.ready = true;
                if let Some(t) = self.trial.as_ref().filter(|_| radio == Radio::Up && self.saving.is_none()) {
                    out.push(Action::SaveOwn(t.wanted.clone()));
                    self.saving = Some(Saving::Trial);
                    self.asked = now;
                }
            }
            (Input::Leave, Phase::Hotspot(_)) if self.own && self.known && self.saving.is_none() => {
                self.leaving(String::new(), Phase::Returning, now, out);
                out.push(Action::RetryKnown);
            }
            (Input::OpenHotspot, Phase::Hotspot(_)) if self.own && self.trial.is_none() => {
                if self.detour.is_none() && self.saving.is_none() {
                    self.detour = Some(now);
                    out.push(Action::StopHotspot);
                    self.open(Why::UserRequest, now, out);
                }
            }

            (Input::OpenHotspot, Phase::Boot | Phase::Lost | Phase::Online) => {
                self.open(Why::UserRequest, now, out);
            }
            (Input::OpenHotspot, Phase::Hotspot(_)) if self.why == Why::WifiLost => {
                self.why = Why::UserRequest;
            }

            (Input::Connect(c), Phase::Hotspot(_)) if self.saving.is_none() => {
                self.leaving(c.ssid.clone(), Phase::Connecting, now, out);
                out.push(Action::Connect(c));
            }
            (Input::ConnectResult(Ok(ip)) | Input::KnownResult(Some(ip)), Phase::Connecting | Phase::Returning)
                if self.own =>
            {
                // Erst jetzt gilt die neue Betriebsart; vorher käme er nach einem
                // Stromausfall mit eigenem Hotspot wieder.
                if self.saving.is_none() {
                    self.known = true;
                    self.saving = Some(Saving::Home(ip));
                    self.asked = now;
                    out.push(Action::SaveHome);
                }
            }
            (Input::KnownResult(None), Phase::Returning) if self.own => {
                self.problem = Some(ConnectError::Other(HOME_GONE.into()));
                self.back_to_own(now, out);
            }
            (Input::ConnectResult(Ok(ip)), Phase::Connecting) => {
                (self.known, self.ready) = (true, true);
                self.arrive(ip, Came::New, now, out);
            }
            (Input::ConnectResult(Err(e)), Phase::Connecting) => self.refused(e, now, out),

            (Input::KnownResult(Some(ip)), Phase::Returning) => {
                let came = if self.problem.is_some() { Came::AfterFailedChange } else { Came::Back };
                self.arrive(ip, came, now, out);
            }
            (Input::KnownResult(None), Phase::Returning) => self.restart(now, out),
            (Input::KnownResult(Some(ip)), Phase::Boot | Phase::Lost | Phase::Hotspot(Radio::Trying)) => {
                self.arrive(ip, Came::Back, now, out);
            }
            (Input::KnownResult(None), Phase::Boot | Phase::Lost) => {
                self.trying = false;
                self.retry_at = now + RETRY;
            }
            (Input::KnownResult(None), Phase::Hotspot(Radio::Trying)) => {
                self.retries += 1;
                self.restart(now, out);
            }

            (Input::Rescan, Phase::Hotspot(Radio::Up)) => {
                self.touch(now);
                self.enter(Phase::Hotspot(Radio::Starting), now);
                out.extend([Action::StopHotspot, Action::Scan, Action::StartHotspot]);
            }
            // Eine leere Suche sagt nichts: Das Funkmodul war beschäftigt.
            (Input::Scanned(list), _) => {
                if !list.is_empty() {
                    self.networks = list;
                }
            }
            (Input::HotspotResult(true), Phase::Hotspot(Radio::Starting)) => {
                self.phase = Phase::Hotspot(Radio::Up);
                self.failures = 0;
                if let Some(t) = self.trial.as_mut().filter(|t| !t.sent) {
                    (t.sent, t.until) = (true, now + TRIAL);
                }
                self.check_at = now + CHECK_HOTSPOT;
                self.retry_at = now
                    + match (self.why, self.retries) {
                        (Why::UserRequest, 0) => UNUSED,
                        (_, 0..=2) => RETRY_HOTSPOT,
                        _ => RETRY_HOTSPOT_LATER,
                    };
            }
            (Input::HotspotResult(false), Phase::Hotspot(Radio::Starting | Radio::Up)) => {
                self.phase = Phase::Hotspot(Radio::Down);
                self.failures += 1;
                self.retry_at = now + if self.failures <= 5 { secs(20) } else { mins(2) };
            }

            (Input::HotspotClients(n), Phase::Hotspot(_)) => self.clients = n,
            (Input::Activity, Phase::Hotspot(_)) => self.touch(now),
            // Wer die Seite offen hat, braucht die Adresse nicht mehr.
            (Input::Activity, Phase::Online) => {
                let soon = now.max(self.last_show + NOTICE_MIN);
                self.resume_at = self.resume_at.map(|at| at.min(soon));
            }
            _ => {}
        }
    }

    /// Hotspot aus, um ein WLAN zu versuchen. Eine Probe ist damit hinfällig.
    fn leaving(&mut self, ssid: String, phase: Phase, now: Duration, out: &mut Vec<Action>) {
        self.ssid = ssid;
        self.problem = None;
        self.rejected = None;
        self.trial = None;
        self.enter(phase, now);
        out.push(Action::StopHotspot);
    }

    fn saved(&mut self, ok: bool, now: Duration, out: &mut Vec<Action>) {
        match self.saving.take() {
            Some(Saving::Trial) if ok => {
                let Some(t) = self.trial.take() else { return };
                self.own = true;
                self.times = t.wanted.times;
                (self.facts.ssid, self.facts.password) = (t.wanted.ssid, t.wanted.password);
                self.next_ssid = None;
                // Wer gerade umgestellt hat, soll nicht gleich vor der Tür stehen.
                self.hold_until = now + PLUGGED;
                self.show_until = Duration::ZERO;
                out.push(Action::Park(true));
            }
            Some(Saving::Trial) => self.revoke(STORAGE, now, out),
            Some(Saving::Times(old)) if !ok => {
                self.times = old;
                self.rejected = Some(STORAGE);
            }
            Some(Saving::Home(ip)) if ok => {
                self.own = false;
                self.ready = true;
                self.detour = None;
                self.show_until = Duration::ZERO;
                out.push(Action::Park(false));
                self.arrive(ip, Came::New, now, out);
            }
            Some(Saving::Home(_)) => {
                self.rejected = Some(STORAGE);
                // Das eben gelernte WLAN verbindet sich sonst von selbst.
                out.push(Action::Park(true));
                self.back_to_own(now, out);
            }
            _ => {}
        }
    }

    /// Umstellung zurücknehmen: Es gilt der Zustand davor.
    fn revoke(&mut self, why: &'static str, now: Duration, out: &mut Vec<Action>) {
        self.trial = None;
        self.saving = None;
        self.rejected = Some(why);
        self.problem = None;
        out.push(Action::StopHotspot);
        if self.own {
            self.back_to_own(now, out);
        } else if self.can_retry() {
            self.open_state(Why::WifiLost);
            self.enter(Phase::Returning, now);
            out.push(Action::RetryKnown);
        } else {
            self.open(Why::FirstRun, now, out);
        }
    }

    /// Eigener Hotspot nach einem Versuch wieder da, lang genug zum Nachsehen.
    fn back_to_own(&mut self, now: Duration, out: &mut Vec<Action>) {
        self.detour = None;
        self.hold_until = self.hold_until.max(now + PLUGGED);
        self.open_state(Why::UserRequest);
        self.restart(now, out);
    }

    fn touch(&mut self, now: Duration) {
        self.active_at = Some(now);
        self.busy_since.get_or_insert(now);
    }

    /// Neue Einrichtung über den Hotspot.
    fn open(&mut self, why: Why, now: Duration, out: &mut Vec<Action>) {
        self.problem = None;
        if !self.own && self.trial.is_none() {
            self.facts.ssid = self.next_ssid.take().unwrap_or(std::mem::take(&mut self.facts.ssid));
        }
        self.open_state(why);
        self.restart(now, out);
    }

    fn open_state(&mut self, why: Why) {
        self.why = why;
        self.shows = 0;
        self.retries = 0;
        self.failures = 0;
        self.active_at = None;
    }

    /// Hotspot wieder starten; die Gelegenheit zum Suchen gleich nutzen.
    fn restart(&mut self, now: Duration, out: &mut Vec<Action>) {
        self.clients = 0;
        self.busy_since = None;
        self.enter(Phase::Hotspot(Radio::Starting), now);
        out.extend([Action::Scan, Action::StartHotspot]);
    }

    fn refused(&mut self, e: ConnectError, now: Duration, out: &mut Vec<Action>) {
        self.problem = Some(e);
        self.active_at = Some(now);
        if self.own {
            // In der Einrichtung bleiben: Der nächste Versuch folgt meist gleich.
            self.hold_until = self.hold_until.max(now + PLUGGED);
            if self.detour.is_some() {
                self.detour = Some(now);
            }
            self.restart(now, out);
        } else if self.why == Why::UserRequest && self.can_retry() {
            self.enter(Phase::Returning, now);
            out.push(Action::RetryKnown);
        } else {
            self.restart(now, out);
        }
    }

    fn arrive(&mut self, ip: IpAddr, came: Came, now: Duration, out: &mut Vec<Action>) {
        let moved = self.address.is_some_and(|old| old != ip);
        if self.address != Some(ip) {
            self.address = Some(ip);
            out.push(Action::SaveAddress(ip));
        }
        self.enter(Phase::Online, now);
        self.check_at = now + CHECK_ONLINE;
        self.announce = false;
        match came {
            Came::New => {
                self.problem = None;
                self.show_address(ip, now, out);
            }
            Came::AfterFailedChange => {
                let screen = self.change_failed(ip);
                self.show(screen, Shown::Notice, now, out);
                self.resume_at = Some(now + NOTICE);
            }
            Came::Back => {
                self.problem = None;
                let wrong_on_display = matches!(self.shown, Shown::Address(a) if a != ip);
                let rested = self.address_shown.is_none_or(|t| now >= t + ADDRESS_GAP);
                self.announce = wrong_on_display || (moved && rested);
                let stale = matches!(self.shown, Shown::Hotspot(_) | Shown::Defect);
                if stale && !self.announce {
                    self.resume(out);
                }
            }
        }
    }

    fn show(&mut self, screen: Screen, what: Shown, now: Duration, out: &mut Vec<Action>) {
        self.shown = what;
        self.last_show = now;
        self.resume_at = None;
        out.push(Action::Show(screen));
    }

    fn show_address(&mut self, ip: IpAddr, now: Duration, out: &mut Vec<Action>) {
        let mut screen = self.facts.connected(ip);
        if let Screen::Connected { start, .. } = &mut screen {
            *start = self.sign_in.take();
        }
        self.show(screen, Shown::Address(ip), now, out);
        self.address_shown = Some(now);
        self.announce = false;
        self.resume_at = Some(now + NOTICE);
    }

    fn resume(&mut self, out: &mut Vec<Action>) {
        self.resume_at = None;
        if self.shown != Shown::Plan {
            self.shown = Shown::Plan;
            out.push(Action::ResumePlan);
        }
    }

    /// Frühester Zeitpunkt für das fällige Hotspot-Bild; `None` = steht schon da.
    fn hotspot_show_at(&self) -> Option<Duration> {
        let want = self.hotspot_screen();
        if let Shown::Hotspot(there) = &self.shown {
            if *there == want {
                return None;
            }
            // Falsche Zugangsdaten sofort ersetzen.
            if access(there) != access(&want) {
                return Some(Duration::ZERO);
            }
        }
        let mut at = Duration::ZERO;
        if self.shows >= FREE_SHOWS {
            at = self.last_show + SHOW_GAP;
        }
        if self.why == Why::WifiLost && self.problem.is_none() {
            at = at.max(self.lost_shown.map_or(Duration::ZERO, |t| t + LOST_GAP));
        }
        Some(at)
    }

    /// Wann der Hotspot für einen Versuch mit den bekannten Netzen weichen darf.
    fn leave_at(&self, now: Duration) -> Option<Duration> {
        if !self.can_retry() {
            return None;
        }
        let begun = self.busy_since.unwrap_or(now);
        let present = self.active_at.map_or(Duration::ZERO, |t| (t + PRESENT).min(begun + HOLD_ACTIVE));
        let joined = if self.clients > 0 { begun + HOLD_IDLE } else { Duration::ZERO };
        // „Passwort vergessen“ geht nur über den Hotspot.
        let code = self.code.as_ref().map_or(Duration::ZERO, |c| c.1);
        Some(self.retry_at.max(present).max(joined).max(code))
    }

    /// Alles, was die Uhr auslöst.
    fn due(&mut self, now: Duration, out: &mut Vec<Action>) {
        if self.code.as_ref().is_some_and(|c| now >= c.1) {
            self.code = None;
        }
        if self.saving.is_some() && now >= self.asked + STUCK {
            self.saved(false, now, out);
        }
        if matches!(self.phase, Phase::Hotspot(_)) && self.saving.is_none() {
            self.due_own(now, out);
        }
        let stuck = now >= self.asked + STUCK;
        match self.phase {
            Phase::Boot | Phase::Lost => {
                if self.trying && stuck {
                    self.trying = false;
                    self.retry_at = now + RETRY;
                }
                if !self.trying {
                    if now >= self.since + OUTAGE {
                        self.open(Why::WifiLost, now, out);
                    } else if now >= self.retry_at {
                        self.trying = true;
                        self.asked = now;
                        out.push(Action::RetryKnown);
                    }
                }
            }
            Phase::Connecting if stuck => self.refused(ConnectError::Timeout, now, out),
            Phase::Returning if stuck => self.handle(Input::KnownResult(None), now, out),
            Phase::Hotspot(Radio::Starting) if stuck => {
                self.handle(Input::HotspotResult(false), now, out);
            }
            Phase::Hotspot(Radio::Trying) if stuck => self.restart(now, out),
            Phase::Hotspot(Radio::Down) => {
                let quiet = self.defect_shown.is_some_and(|t| now < t + LOST_GAP);
                if self.failures >= DEFECT_AFTER && self.shown != Shown::Defect && !quiet {
                    self.defect_shown = Some(now);
                    self.show(defect(), Shown::Defect, now, out);
                }
                if now >= self.retry_at {
                    // Abwechselnd: Vielleicht ist das alte WLAN wieder da.
                    if self.can_retry() && self.failures.is_multiple_of(2) {
                        self.phase = Phase::Hotspot(Radio::Trying);
                        out.push(Action::RetryKnown);
                    } else {
                        self.phase = Phase::Hotspot(Radio::Starting);
                        out.push(Action::StartHotspot);
                    }
                    self.asked = now;
                }
            }
            Phase::Hotspot(Radio::Up) => self.due_hotspot(now, out),
            Phase::Online => {
                if self.announce && now >= self.last_show + NOTICE_MIN || self.announce && self.shown == Shown::Plan {
                    if let Some(ip) = self.address {
                        self.show_address(ip, now, out);
                    }
                }
                if now >= self.check_at {
                    self.check_at = now + CHECK_ONLINE;
                    out.push(Action::Check);
                }
            }
            _ => {}
        }
        if self.phase_shows_plan() && self.resume_at.is_some_and(|at| now >= at) {
            self.resume(out);
        }
    }

    /// Fristen des eigenen Betriebs: Probe, Ruhe, Bild auf dem Display.
    fn due_own(&mut self, now: Duration, out: &mut Vec<Action>) {
        if let Some(t) = &self.trial {
            let late = now >= t.until;
            match self.phase {
                Phase::Hotspot(Radio::Down) if late || self.failures >= TRIAL_FAILURES => {
                    return self.revoke(START_FAILED, now, out);
                }
                Phase::Hotspot(Radio::Up) if late => return self.revoke(UNUSED_TRIAL, now, out),
                _ => {}
            }
        }
        if let Some(end) = self.detour_until() {
            if now >= end && self.phase != Phase::Hotspot(Radio::Starting) {
                self.problem = None;
                out.push(Action::StopHotspot);
                self.back_to_own(now, out);
            }
        }
        match self.phase {
            Phase::Hotspot(Radio::Rest) if !self.rests(now) => self.restart(now, out),
            Phase::Hotspot(Radio::Up | Radio::Down) if self.rests(now) => {
                self.enter(Phase::Hotspot(Radio::Rest), now);
                self.active_at = None;
                self.failures = 0;
                out.extend([Action::StopHotspot, Action::RadioOff]);
            }
            _ => {}
        }
        // Ein Defekt-Hinweis bleibt, bis der Hotspot wieder sendet oder ruht.
        let done = match self.shown {
            Shown::Plan => false,
            Shown::Hint(until) => now >= until,
            Shown::Defect => matches!(self.phase, Phase::Hotspot(Radio::Up | Radio::Rest)),
            _ => true,
        };
        if done && !self.wants_screen(now) {
            self.resume(out);
        }
    }

    /// Ende der Einrichtung aus dem eigenen Betrieb, wenn niemand sie nutzt.
    fn detour_until(&self) -> Option<Duration> {
        let begun = self.detour?;
        let present = self.active_at.map_or(Duration::ZERO, |t| (t + PRESENT).min(begun + HOLD_ACTIVE));
        Some((begun + UNUSED).max(present))
    }

    fn due_hotspot(&mut self, now: Duration, out: &mut Vec<Action>) {
        let recent = self.active_at.is_some_and(|t| now < t + PRESENT);
        if self.clients > 0 || recent {
            self.busy_since.get_or_insert(now);
        } else {
            self.busy_since = None;
        }
        if self.leave_at(now).is_some_and(|at| now >= at) {
            self.active_at = None;
            self.busy_since = None;
            self.phase = Phase::Hotspot(Radio::Trying);
            self.asked = now;
            out.extend([Action::StopHotspot, Action::RetryKnown]);
            return;
        }
        if self.wants_screen(now) && self.hotspot_show_at().is_some_and(|at| now >= at) {
            self.shows += 1;
            if self.why == Why::WifiLost {
                self.lost_shown = Some(now);
            }
            let screen = self.hotspot_screen();
            self.show(screen.clone(), Shown::Hotspot(screen), now, out);
        }
        if now >= self.check_at {
            self.check_at = now + CHECK_HOTSPOT;
            out.push(Action::Check);
        }
    }

    fn phase_shows_plan(&self) -> bool {
        matches!(self.phase, Phase::Boot | Phase::Lost | Phase::Online)
    }

    /// Nächster eigener Termin.
    fn next(&self, now: Duration) -> Duration {
        let stuck = self.asked + STUCK;
        let own = match self.phase {
            Phase::Boot | Phase::Lost if self.trying => stuck,
            Phase::Boot | Phase::Lost => self.retry_at.min(self.since + OUTAGE),
            Phase::Connecting | Phase::Returning => stuck,
            Phase::Hotspot(Radio::Starting | Radio::Trying) => stuck,
            Phase::Hotspot(Radio::Down) => self.retry_at,
            Phase::Hotspot(Radio::Rest) => {
                let check = now + REST_CHECK;
                match (self.times, self.minute(now)) {
                    (HotspotTimes::Daily { from, .. }, Some(at)) => check.min(now + ahead(at, from)),
                    _ => check,
                }
            }
            Phase::Hotspot(Radio::Up) => {
                let mut at = self.check_at;
                if let Some(t) = self.leave_at(now) {
                    // Zwischendurch nachsehen, ob noch jemand da ist.
                    at = at.min(if t > self.retry_at { t.min(now + POLL_CLIENTS) } else { t });
                }
                if self.wants_screen(now) {
                    at = self.hotspot_show_at().map_or(at, |t| at.min(t));
                }
                if self.own && now < self.show_until {
                    at = at.min(self.show_until);
                }
                let ends = [self.trial_until(), self.detour_until(), self.sends_until(now)];
                let code = self.code.as_ref().map(|c| c.1);
                ends.into_iter().chain([code]).flatten().fold(at, Duration::min)
            }
            Phase::Online if self.announce => self.check_at.min(self.last_show + NOTICE_MIN),
            Phase::Online => self.check_at,
        };
        let own = if self.saving.is_some() { own.min(stuck) } else { own };
        let own = match self.shown {
            Shown::Hint(until) if matches!(self.phase, Phase::Hotspot(_)) => own.min(until),
            _ => own,
        };
        match self.resume_at {
            Some(at) if self.phase_shows_plan() => own.min(at),
            _ => own,
        }
    }

    /// Zeile über der Anleitung; das Display fasst etwa 100 Zeichen.
    fn trouble(&self) -> Option<Say> {
        match (&self.problem, self.why) {
            (Some(e), _) => Some(explain(e, &self.ssid)),
            (None, Why::FirstRun) if self.rejected.is_some() && !self.own && self.trial.is_none() => {
                Some(say!(de: "Die Umstellung hat nicht geklappt. Es gelten wieder dieser Name und dieses Passwort.", en: "The change didn’t work. This name and this password apply again."))
            }
            (None, Why::WifiLost) => {
                Some(say!(de: "WLAN nicht erreichbar. Kommt es zurück, verbindet sich der Rahmen von selbst.", en: "Wi-Fi is out of reach. When it returns, the frame reconnects by itself."))
            }
            _ => None,
        }
    }

    fn change_failed(&self, ip: IpAddr) -> Screen {
        let reason = self.problem.as_ref().map(|e| explain(e, &self.ssid)).unwrap_or_default();
        Screen::Notice {
            title: say!(de: "WLAN-Wechsel hat nicht geklappt", en: "Changing the Wi-Fi didn’t work"),
            lines: vec![
                reason,
                say!(de: "Der Rahmen ist wieder im bisherigen WLAN. Zum Wiederholen Code scannen, dann Gerät, WLAN.", en: "The frame is back on its previous Wi-Fi. To try again, scan the code, then go to Settings, Wi-Fi."),
            ],
            qr: Some(self.facts.url(ip)),
        }
    }
}

fn access(s: &Screen) -> Option<(&str, &str)> {
    match s {
        Screen::Hotspot { ssid, password, .. } => Some((ssid, password)),
        _ => None,
    }
}

/// Fenster von `from` bis `to`, auch über Mitternacht. Gleiche Werte: immer.
fn in_window(from: u16, to: u16, at: u16) -> bool {
    if from < to {
        (from..to).contains(&at)
    } else {
        at >= from || at < to
    }
}

/// Zeit von Minute `at` bis zur nächsten Minute `to`.
fn ahead(at: u16, to: u16) -> Duration {
    let left = (DAY + to % DAY - at % DAY) % DAY;
    mins(u64::from(if left == 0 { DAY } else { left }))
}

/// Was passiert ist und was hilft.
pub fn explain(e: &ConnectError, ssid: &str) -> Say {
    match e {
        ConnectError::WrongPassword => {
            say!(de: "„{ssid}“ hat das Passwort abgelehnt. Bitte noch einmal eingeben.", en: "“{ssid}” rejected the password. Please enter it again.")
        }
        ConnectError::NotFound => {
            say!(de: "„{ssid}“ ist hier nicht zu finden. Rahmen näher an den Router stellen.", en: "“{ssid}” can’t be found here. Move the frame closer to the router.")
        }
        ConnectError::NoAddress => {
            say!(de: "„{ssid}“ vergibt keine Adresse. Router neu starten, dann noch einmal.", en: "“{ssid}” gives out no address. Restart the router, then try again.")
        }
        ConnectError::Timeout => {
            say!(de: "„{ssid}“ antwortet nicht. Passwort prüfen, Rahmen näher an den Router.", en: "“{ssid}” isn’t answering. Check the password, move the frame closer to the router.")
        }
        ConnectError::Other(k) if k == WPA3_ONLY => {
            say!(de: "„{ssid}“ nutzt nur WPA3. Bitte im Router WPA2 + WPA3 einschalten.", en: "“{ssid}” only uses WPA3. Please turn on WPA2 + WPA3 in the router.")
        }
        ConnectError::Other(k) if k == NEEDS_USER => {
            say!(de: "„{ssid}“ verlangt einen Benutzernamen. Bitte ein anderes WLAN wählen.", en: "“{ssid}” asks for a user name. Please choose another Wi-Fi network.")
        }
        ConnectError::Other(k) if k == WEP_ONLY => {
            say!(de: "„{ssid}“ nutzt das veraltete WEP. Bitte im Router WPA2 einschalten.", en: "“{ssid}” uses outdated WEP. Please turn on WPA2 in the router.")
        }
        ConnectError::Other(k) if k == HOME_GONE => {
            say!(de: "Das frühere WLAN ist nicht erreichbar. Rahmen näher an den Router stellen.", en: "The previous Wi-Fi is out of reach. Move the frame closer to the router.")
        }
        ConnectError::Other(_) => {
            say!(de: "Verbindung mit „{ssid}“ hat nicht geklappt. Bitte noch einmal versuchen.", en: "Connecting to “{ssid}” didn’t work. Please try again.")
        }
    }
}

/// Beim zweiten kurzen Start im eigenen Betrieb. Wer das Passwort sucht, soll
/// den dritten finden; nach einem Stromausfall ist nichts zu tun.
fn once_more() -> Screen {
    Screen::Notice {
        title: say!(de: "Passwort vergessen?", en: "Forgot your password?"),
        lines: vec![
            say!(de: "Zieh den Stecker jetzt noch einmal und steck ihn wieder ein.", en: "Unplug the frame once more now and plug it back in."),
            say!(de: "Etwa 2 Minuten später stehen hier Name und Passwort für das WLAN.", en: "About 2 minutes later, the name and password of the Wi-Fi appear here."),
            say!(de: "Sonst nichts tun: In 2 Minuten kommt dein Bild zurück.", en: "Otherwise do nothing: your picture returns in 2 minutes."),
        ],
        qr: None,
    }
}

fn defect() -> Screen {
    Screen::Notice {
        title: say!(de: "Das WLAN des Rahmens startet nicht", en: "The frame’s Wi-Fi won’t start"),
        lines: vec![
            say!(de: "Bitte den Stecker ziehen, 10 Sekunden warten und wieder einstecken.", en: "Please unplug the frame, wait 10 seconds and plug it back in."),
            say!(de: "Der Rahmen versucht es auch von selbst weiter.", en: "The frame also keeps trying by itself."),
        ],
        qr: None,
    }
}
