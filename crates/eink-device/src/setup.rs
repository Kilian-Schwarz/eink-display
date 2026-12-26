//! Zustandsmaschine der Einrichtung. Rein: Sie kennt keine Umsetzung von
//! `NetControl` und liest keine Uhr.
//!
//! Zwei Zusagen halten die Tests fest: Der Rahmen ist nach spätestens
//! [`OUTAGE`] (plus laufendem Versuch) wieder erreichbar, im WLAN oder über
//! den Hotspot. Und er zeichnet dabei nur wenige Bilder.

use std::net::IpAddr;
use std::time::Duration;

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

    pub fn hotspot(&self, problem: Option<String>) -> Screen {
        Screen::Hotspot {
            ssid: self.ssid.clone(),
            password: self.password.clone(),
            url: format!("http://{}{}", crate::HOTSPOT_IP, self.port()),
            problem,
        }
    }

    pub fn connected(&self, ip: IpAddr) -> Screen {
        Screen::Connected { url_ip: self.url(ip), url_name: format!("http://{}.local{}", self.name, self.port()) }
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
        /// Zuletzt gezeigte Adresse.
        address: Option<IpAddr>,
    },
    Net(NetEvent),
    /// WLAN wechseln (`POST /api/device/wifi/change`).
    OpenHotspot,
    Connect(Credentials),
    Rescan,
    Scanned(Vec<Wifi>),
    HotspotResult(bool),
    ConnectResult(Result<IpAddr, ConnectError>),
    KnownResult(Option<IpAddr>),
    Tick,
    HotspotClients(u32),
    /// Jemand benutzt die Seite.
    Activity,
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
    Hotspot(Option<String>),
    Address(IpAddr),
    Notice,
    Defect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Came {
    New,
    AfterFailedChange,
    Back,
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
        }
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

    pub fn rename(&mut self, name: String) {
        self.facts.name = name;
    }

    /// Ohne Passwort des Rahmens wäre er im Heimnetz gesperrt.
    fn can_retry(&self) -> bool {
        self.ready && self.known
    }

    fn enter(&mut self, phase: Phase, now: Duration) {
        self.phase = phase;
        self.since = now;
        self.asked = now;
        self.trying = false;
    }

    fn handle(&mut self, input: Input, now: Duration, out: &mut Vec<Action>) {
        match (input, self.phase) {
            (Input::Started { known, ready, rescue, address }, _) => {
                (self.known, self.ready, self.address) = (known, ready, address);
                if !known || !ready {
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

            (Input::OpenHotspot, Phase::Boot | Phase::Lost | Phase::Online) => {
                self.open(Why::UserRequest, now, out);
            }
            (Input::OpenHotspot, Phase::Hotspot(_)) if self.why == Why::WifiLost => {
                self.why = Why::UserRequest;
            }

            (Input::Connect(c), Phase::Hotspot(_)) => {
                self.ssid = c.ssid.clone();
                self.problem = None;
                self.enter(Phase::Connecting, now);
                out.push(Action::StopHotspot);
                out.push(Action::Connect(c));
            }
            (Input::ConnectResult(Ok(ip)), Phase::Connecting) => {
                (self.known, self.ready) = (true, true);
                self.arrive(ip, Came::New, now, out);
            }
            (Input::ConnectResult(Err(e)), Phase::Connecting) => self.refused(e, now, out),

            (Input::KnownResult(Some(ip)), Phase::Returning) => {
                self.arrive(ip, Came::AfterFailedChange, now, out);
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

    fn touch(&mut self, now: Duration) {
        self.active_at = Some(now);
        self.busy_since.get_or_insert(now);
    }

    /// Neue Einrichtung über den Hotspot.
    fn open(&mut self, why: Why, now: Duration, out: &mut Vec<Action>) {
        self.why = why;
        self.problem = None;
        self.shows = 0;
        self.retries = 0;
        self.failures = 0;
        self.active_at = None;
        self.restart(now, out);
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
        if self.why == Why::UserRequest && self.can_retry() {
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
        self.show(self.facts.connected(ip), Shown::Address(ip), now, out);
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
        let text = self.trouble();
        if matches!(&self.shown, Shown::Hotspot(t) if *t == text) {
            return None;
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
        Some(self.retry_at.max(present).max(joined))
    }

    /// Alles, was die Uhr auslöst.
    fn due(&mut self, now: Duration, out: &mut Vec<Action>) {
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
            Phase::Returning if stuck => self.restart(now, out),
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
        if self.hotspot_show_at().is_some_and(|at| now >= at) {
            let text = self.trouble();
            self.shows += 1;
            if self.why == Why::WifiLost {
                self.lost_shown = Some(now);
            }
            self.show(self.facts.hotspot(text.clone()), Shown::Hotspot(text), now, out);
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
            Phase::Hotspot(Radio::Up) => {
                let mut at = self.check_at;
                if let Some(t) = self.leave_at(now) {
                    // Zwischendurch nachsehen, ob noch jemand da ist.
                    at = at.min(if t > self.retry_at { t.min(now + POLL_CLIENTS) } else { t });
                }
                if let Some(t) = self.hotspot_show_at() {
                    at = at.min(t);
                }
                at
            }
            Phase::Online if self.announce => self.check_at.min(self.last_show + NOTICE_MIN),
            Phase::Online => self.check_at,
        };
        match self.resume_at {
            Some(at) if self.phase_shows_plan() => own.min(at),
            _ => own,
        }
    }

    /// Zeile über der Anleitung; das Display fasst etwa 100 Zeichen.
    fn trouble(&self) -> Option<String> {
        match (&self.problem, self.why) {
            (Some(e), _) => Some(explain(e, &self.ssid)),
            (None, Why::WifiLost) => {
                Some("WLAN nicht erreichbar. Kommt es zurück, verbindet sich der Rahmen von selbst.".into())
            }
            _ => None,
        }
    }

    fn change_failed(&self, ip: IpAddr) -> Screen {
        let reason = self.problem.as_ref().map(|e| explain(e, &self.ssid)).unwrap_or_default();
        Screen::Notice {
            title: "WLAN-Wechsel hat nicht geklappt".into(),
            lines: vec![
                reason,
                "Der Rahmen ist wieder im bisherigen WLAN. Zum Wiederholen Code scannen, dann Gerät, WLAN.".into(),
            ],
            qr: Some(self.facts.url(ip)),
        }
    }
}

/// Was passiert ist und was hilft.
pub fn explain(e: &ConnectError, ssid: &str) -> String {
    match e {
        ConnectError::WrongPassword => {
            format!("„{ssid}“ hat das Passwort abgelehnt. Bitte noch einmal eingeben.")
        }
        ConnectError::NotFound => {
            format!("„{ssid}“ ist hier nicht zu finden. Rahmen näher an den Router stellen.")
        }
        ConnectError::NoAddress => {
            format!("„{ssid}“ vergibt keine Adresse. Router neu starten, dann noch einmal.")
        }
        ConnectError::Timeout => {
            format!("„{ssid}“ antwortet nicht. Passwort prüfen, Rahmen näher an den Router.")
        }
        ConnectError::Other(k) if k == WPA3_ONLY => {
            format!("„{ssid}“ nutzt nur WPA3. Bitte im Router WPA2 + WPA3 einschalten.")
        }
        ConnectError::Other(k) if k == NEEDS_USER => {
            format!("„{ssid}“ verlangt einen Benutzernamen. Bitte ein anderes WLAN wählen.")
        }
        ConnectError::Other(k) if k == WEP_ONLY => {
            format!("„{ssid}“ nutzt das veraltete WEP. Bitte im Router WPA2 einschalten.")
        }
        ConnectError::Other(_) => {
            format!("Verbindung mit „{ssid}“ hat nicht geklappt. Bitte noch einmal versuchen.")
        }
    }
}

fn defect() -> Screen {
    Screen::Notice {
        title: "Das WLAN des Rahmens startet nicht".into(),
        lines: vec![
            "Bitte den Stecker ziehen, 10 Sekunden warten und wieder einstecken.".into(),
            "Der Rahmen versucht es auch von selbst weiter.".into(),
        ],
        qr: None,
    }
}
