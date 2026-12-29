//! Der Ablauf hinter dem Bild: Plan auflösen, Daten holen lassen, rendern,
//! entscheiden. [`Core`] kennt weder Fäden noch echte Zeit; `serve` treibt ihn
//! an, Tests ebenso.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use eink_core::ports::{FrameDownload, PortError};
use eink_core::store::neue_serie;
use eink_core::*;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, Zoned};

mod clockwork;
pub(crate) mod malen;
use clockwork::{clock_tick, Clockwork};

use crate::decide::{decide, patched, Decision, Shown, WearNow, MANUAL_GAP, MAX_HELD};
use crate::detect::swapped;
use crate::feeds::{shift, Cadence, Feeds};
use crate::own::Own;
use crate::panel::{self, How};
use crate::spiegel::{with_line, Follow, Shot};
use crate::seconds::{self, Atlas, Digits, Progress};
use crate::thumbs::{self, Prepared, Stamp, Thumbs};

/// Fängt Sprünge der Uhr ab.
pub const MAX_SLEEP: Duration = Duration::from_secs(15 * 60);
/// So lange wartet ein Seitenwechsel auf seine Daten.
const SOURCE_WAIT: Duration = Duration::from_secs(25);
/// So lange warten neue Daten höchstens auf den Takt der Uhr.
const DATA_WAIT: Duration = Duration::from_secs(300);
/// Jünger braucht ein Vollbild um Mitternacht keine Pflege.
const NIGHT_CARE: Duration = Duration::from_secs(3 * 3600);
/// Mehrere Speicherungen kurz nacheinander ergeben ein Bild.
const SETTLE: Duration = Duration::from_secs(20);
/// So lange ruht die Arbeit an Vorschaubildern nach einer Änderung.
const THUMB_SETTLE: Duration = Duration::from_millis(300);
/// Ab hier gilt die Uhr als gestellt statt nur nachgezogen.
const JUMP: SignedDuration = SignedDuration::from_secs(5);
const UNSYNCED_POLL: Duration = Duration::from_secs(30);
const WEAR_FLUSH: Duration = Duration::from_secs(6 * 3600);
/// Im Sekundentakt gingen bei einem Absturz sonst zu viele verloren.
const SECONDS_FLUSH: Duration = Duration::from_secs(600);
const RETRY: [Duration; 4] = [
    Duration::from_secs(60),
    Duration::from_secs(300),
    Duration::from_secs(1800),
    Duration::from_secs(3600),
];
/// Am Gerät gemessene Helligkeit der geladenen Graustufen (sRGB).
pub const GRAY_LEVELS: [u8; 4] = [0, 40, 146, 255];
/// So lange zeigt ein Folgender das letzte Bild, wenn der andere weg ist.
const GONE: SignedDuration = SignedDuration::from_hours(24);
/// Neue Bilder eines anderen auf einem Farbdisplay: nur neue Daten, sonst.
const FOLLOW_GAP: (Duration, Duration) = (Duration::from_secs(3600), Duration::from_secs(600));
/// Ruhezeit der Uhr, wenn keine allgemeine eingestellt ist.
const CLOCK_QUIET: (&str, &str) = ("23:00", "06:00");

pub enum Msg {
    Render(RenderRequest, Reply<RenderReply>),
    /// Bild des Plans für `eink client`.
    Frame(Option<PanelMode>, Reply<FrameDownload>),
    /// Text eines Elements für die Prüfung im Editor.
    Text(String, Props, Reply<Option<String>>),
    Show(Option<Override>),
    /// Dasselbe samt Zeitpunkt, von hier oder vom anderen Rahmen.
    Over { over: Option<Override>, set_at: Option<Timestamp>, manual: bool },
    /// Gemeinsamer Versatz der Abrufe gekoppelter Rahmen.
    Seed(u64),
    Changed(Change),
    /// In `Shared::follow` steht etwas Neues.
    Mirror,
    /// Im Briefkasten liegen neue Daten.
    Fetched,
    /// Jemand wartet auf Vorschaubilder (`Shared::thumbs`).
    Wanted,
    PanelDone(Result<Refreshed, PanelError>),
    /// Sekundentakt an (`Some`) oder aus.
    Seconds(Option<SecondsWish>, Reply<Result<ClockTicks, PortError>>),
    /// Live malen: anfangen, etwas nachsehen, Lauf am Display beendet.
    MalenAnfang(eink_core::malen::Grund, Reply<Result<eink_core::malen::Malstand, PortError>>),
    Malen,
    MalenDone(Result<(), PanelError>),
    /// Neues Display von Hand gemeldet oder das zurückgenommen.
    Getauscht { zurueck: bool, reply: Reply<Result<(), PortError>> },
    /// Zwischenstand im Sekundentakt, einmal je Minute.
    Ticked(Progress),
    TicksDone(Progress, Result<(), PanelError>),
    Found { found: PanelFound, real: bool },
    /// Einrichtung und Meldungen; `None` = zurück zum Plan.
    Screen(Option<Screen>),
    Stop,
}

impl Msg {
    /// Darauf wartet ein Mensch: Ein halbes Vorschaubild wird dafür verworfen.
    pub fn urgent(&self) -> bool {
        matches!(self, Msg::Render(..) | Msg::Text(..) | Msg::Show(_) | Msg::Screen(_) | Msg::Seconds(..) | Msg::MalenAnfang(..) | Msg::Getauscht { .. } | Msg::Stop)
            || matches!(self, Msg::Over { manual: true, .. })
    }
}

pub enum Job {
    Fetch(Vec<SourceKey>),
    Show { frame: Arc<Frame>, how: How, manual: bool },
    Ticks(seconds::Plan),
    Malen(Arc<crate::malen::Brett>),
    Halt,
    Detect,
}

/// Der Zeitpunkt gehört dem Rahmen, der abgerufen hat; `None` = jetzt.
pub type FetchResult = (SourceKey, Result<SourceData, FetchError>, Option<Timestamp>);

/// Was andere Fäden ohne Umweg über die Engine lesen.
pub struct Shared {
    pub view: Mutex<View>,
    /// Fertige Abrufe. Der `fetch`-Faden meldet sich erst nach dem ganzen
    /// Stapel, eine hängende Quelle hält die übrigen trotzdem nicht auf.
    pub mailbox: Mutex<Vec<FetchResult>>,
    pub thumbs: Mutex<Thumbs>,
    /// Dringende Nachrichten, die noch in der Leitung stecken.
    pub waiting: AtomicU32,
    /// Was am Panel steht, mit laufender Nummer: Stoff für folgende Rahmen.
    pub shot: Mutex<Option<(u64, Arc<Shot>)>>,
    /// Nach jedem neuen `shot`. Darf nicht blockieren.
    pub on_shot: OnceLock<Box<dyn Fn() + Send + Sync>>,
    pub follow: Mutex<Option<Lead>>,
    pub malen: Arc<crate::malen::Brett>,
}

/// Stand des Rahmens, dem dieser folgt.
#[derive(Clone)]
pub struct Lead {
    pub stand: Arc<Follow>,
    /// Letzter Kontakt, auch ohne neues Bild.
    pub heard: Timestamp,
    /// Beendet: Es bleibt nur das letzte Bild, siehe [`Core::ending`].
    pub ended: Option<Ended>,
}

impl Lead {
    /// So lange gilt der Stand ohne den anderen.
    fn until(&self) -> Timestamp {
        self.ended.as_ref().map_or(self.heard, |e| e.at).saturating_add(GONE).unwrap_or(Timestamp::MAX)
    }
}

pub struct View {
    pub status: Status,
    pub shown: Option<Arc<Frame>>,
    /// `shown` ist nur zu Hause zu sehen.
    pub private: bool,
    pub found: PanelFound,
    /// `Clock::mono`, ab dem ein automatischer Vollrefresh erlaubt ist.
    pub full_allowed: Duration,
    pub manual_allowed: Duration,
    pub takes_s: u32,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Zeitpunkt, der auch vor dem Start des Programms liegen kann.
#[derive(Clone, Copy)]
struct Since {
    mono: Duration,
    before: Duration,
}

impl Since {
    fn elapsed(self, mono: Duration) -> Duration {
        mono.saturating_sub(self.mono) + self.before
    }
}

struct Setup {
    model: eink_panel::Model,
    record: PanelRecord,
    real: bool,
}

struct Busy {
    frame: Arc<Frame>,
    page: Option<Resolved>,
    private: bool,
    save: bool,
    still: Option<u64>,
    data: Vec<Rect>,
    /// `None`: Das hat ein anderer Rahmen vorgegeben oder das Gerät selbst.
    shot: Option<Shot>,
    /// Etwas über Grau fehlt in `frame` noch.
    rest: bool,
    /// Nur bei einer Uhr mit Sekunden.
    atlas: Option<(Arc<Atlas>, Digits)>,
}

struct Preview {
    req: RenderRequest,
    reply: Reply<RenderReply>,
    deadline: Option<Duration>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Quiet {
    /// Eingestellte Ruhezeit: nichts geschieht von selbst.
    all: bool,
    /// Uhren zeigen keine Uhrzeit.
    clocks: bool,
}

pub struct Core {
    store: Store,
    clock: Arc<dyn Clock>,
    shared: Arc<Shared>,
    pub jobs: Vec<Job>,
    feeds: Feeds,
    seed: u64,
    own: Own,
    /// Nullpunkt von `Clock::mono` auf der jetzigen Uhr und ob sie bekannt ist.
    base: (Timestamp, bool),
    /// Was ab hier einen Zeitstempel bekam, bekam ihn in diesem Lauf.
    born: Timestamp,

    setup: Option<Setup>,
    screen: Option<Screen>,
    state: State,
    wear: Wear,
    wear_unsaved: bool,
    wear_saved: Duration,

    /// Bild am Panel; `known` = in diesem Prozess gezeigt.
    shown: Option<Arc<Frame>>,
    known: bool,
    /// Das gespeicherte Bild könnte eine alte Uhrzeit enthalten.
    crashed: bool,
    page: Option<Resolved>,
    since: Option<Timestamp>,
    last_full: Option<Since>,
    last_partial: Option<Since>,
    last_partial_at: Option<Timestamp>,
    /// Aufträge seit dem letzten Vollbild; jeder treibt eine Fläche höchstens einmal.
    partials: u32,
    /// `shown` ist nur zu Hause zu sehen; nach einem Update zunächst unbekannt.
    private: bool,
    /// Zu `shown`: [`Rendered::still`] und [`Rendered::data`].
    shown_still: Option<u64>,
    shown_data: Vec<Rect>,
    /// Seit wann eine Änderung über Grau auf das nächste Vollbild wartet.
    held: Option<Duration>,
    /// Neue Daten warten bis hierhin auf den nächsten Takt der Uhr.
    data_at: Option<Duration>,
    /// Beim letzten Zeichnen fehlten noch Daten.
    sparse: bool,
    /// Am Panel steht etwas anderes als in `last_frame.bin`.
    unsaved: bool,
    /// Beim Start fehlten womöglich Zählungen.
    lossy: bool,

    /// Zuletzt gezeichneter Stand eines anderen.
    mirror: Option<Arc<Follow>>,
    target: Option<(Option<Resolved>, Quiet, bool)>,
    keys: Vec<SourceKey>,
    dirty: bool,
    manual: bool,
    /// Ruhezeit und Pause: das eine Bild zu Beginn ist erledigt.
    rested: bool,
    /// Eine Uhr läuft auf der Seite. Wetter und Termine zählen nicht.
    has_live: bool,
    valid: Option<Validity>,
    change_at: Option<Duration>,
    hold_until: Option<Duration>,
    /// Das nächste Bild ist das erste nach dem Start oder der Ruhezeit. Es
    /// wartet kurz auf seine Quellen, nach dem Start auch in der Ruhezeit.
    first: bool,
    /// In der Ruhezeit ohne Daten gezeichnet: einmal nachholen.
    owed: bool,
    wait_until: Option<Duration>,
    next: Option<(Timestamp, Option<Resolved>)>,
    busy: Option<Busy>,
    clockwork: Clockwork,
    malen: malen::Malen,
    failures: u32,
    error: Option<Say>,
    previews: VecDeque<Preview>,
    texts: Vec<TextWish>,
    client_night: Option<FrameDownload>,
    stopping: bool,

    prepared: Prepared,
    /// Seiten, deren Vorschaubild noch zu prüfen ist.
    thumb_todo: VecDeque<String>,
    thumb_day: u32,
    thumbs_at: Duration,
    /// Letzte Vorschau des Editors, klein: Wird sie gespeichert, ist das
    /// Vorschaubild schon fertig.
    last_small: Option<(Stamp, Vec<u8>)>,
}

impl Core {
    pub fn new(store: Store, clock: Arc<dyn Clock>, seed: u64) -> Self {
        let state = store.state();
        let wear = store.wear();
        let lossy = !wear.clean || wear.before > 0;
        let mono = clock.mono();
        let shown = store.last_frame().map(Arc::new);
        let shared = Arc::new(Shared {
            view: Mutex::new(View {
                status: empty_status(&wear),
                shown: shown.clone(),
                private: state.private != Some(false),
                found: PanelFound::Checking,
                full_allowed: Duration::ZERO,
                manual_allowed: Duration::ZERO,
                takes_s: 5,
            }),
            mailbox: Mutex::new(Vec::new()),
            thumbs: Mutex::new(Thumbs::open(&store.dir().join("cache"))),
            waiting: AtomicU32::new(0),
            shot: Mutex::default(),
            on_shot: OnceLock::new(),
            follow: Mutex::default(),
            malen: Arc::default(),
        });
        let born = clock.now();
        let base = (born - SignedDuration::try_from(mono).unwrap_or_default(), clock.synced());
        // Ohne gestellte Uhr ist der Abstand unbekannt, dann gilt er als neu.
        let last_full = state.last_full.map(|t| Since {
            mono,
            before: Duration::try_from(clock.now().duration_since(t)).unwrap_or_default(),
        });
        Core {
            feeds: Feeds::new(store.clone()),
            prepared: Prepared::open(&store.dir().join("cache")),
            crashed: !wear.clean,
            store,
            clock,
            shared,
            mirror: None,
            jobs: Vec::new(),
            seed,
            own: Own::never(),
            base,
            born,
            setup: None,
            screen: None,
            private: state.private != Some(false),
            since: state.last_full,
            state,
            wear,
            wear_unsaved: false,
            wear_saved: mono,
            shown,
            known: false,
            page: None,
            last_full,
            last_partial: None,
            last_partial_at: None,
            partials: 0,
            shown_still: None,
            shown_data: Vec::new(),
            held: None,
            data_at: None,
            sparse: true,
            unsaved: false,
            lossy,
            target: None,
            keys: Vec::new(),
            dirty: true,
            manual: false,
            rested: false,
            has_live: true,
            valid: None,
            change_at: None,
            hold_until: None,
            first: true,
            owed: false,
            wait_until: None,
            next: None,
            busy: None,
            clockwork: Clockwork::new(),
            malen: malen::Malen::default(),
            failures: 0,
            error: None,
            previews: VecDeque::new(),
            texts: Vec::new(),
            client_night: None,
            stopping: false,
            thumb_todo: VecDeque::new(),
            thumb_day: 0,
            thumbs_at: Duration::ZERO,
            last_small: None,
        }
    }

    /// Woran die Engine den Betrieb mit eigenem Hotspot erkennt.
    pub fn with_own(mut self, own: Own) -> Self {
        self.feeds.set_offline(own.offline());
        self.own = own;
        self
    }

    pub fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    pub fn wear(&self) -> &Wear {
        &self.wear
    }

    /// Fertig, sobald kein Bild mehr läuft.
    pub fn stopped(&self) -> bool {
        self.stopping && self.busy.is_none() && self.clockwork.running.is_none() && self.malen.lauf.is_none()
    }

    /// Letzte Schreibvorgänge vor dem Ende.
    pub fn shutdown(&mut self) {
        // Der Entwurf kommt beim nächsten Start ins Album.
        self.malen_sichern(true);
        if let (true, Some(f)) = (self.unsaved && self.known, self.shown.clone()) {
            self.save_state(Some(&f));
        }
        self.save_wear(true);
        self.store.flush_leben();
    }

    pub fn handle(&mut self, msg: Msg) {
        self.follow_clock();
        let mono = self.clock.mono();
        if msg.urgent() {
            // Nur dieser Faden zieht ab, also bleibt es bis dahin über null.
            if self.shared.waiting.load(Ordering::SeqCst) > 0 {
                self.shared.waiting.fetch_sub(1, Ordering::SeqCst);
            }
        }
        match msg {
            Msg::Render(req, reply) => {
                self.previews.retain(|p| p.req.client_id != req.client_id);
                self.previews.push_back(Preview { req, reply, deadline: None });
            }
            Msg::Text(kind, props, reply) => {
                let until = self.clock.mono() + SOURCE_WAIT;
                self.texts.push(TextWish { page: self.text_page(&kind, props), kind, reply, until });
            }
            Msg::Frame(mode, reply) => {
                if let Some(f) = self.client_frame(mode) {
                    reply.send(f);
                }
            }
            Msg::Show(ov) => {
                let at = ov.as_ref().map(|_| self.clock.now());
                self.set_over(ov, at, true);
            }
            Msg::Over { over, set_at, manual } => self.set_over(over, set_at, manual),
            Msg::Seed(seed) => {
                self.seed = seed;
                self.dirty = true;
            }
            Msg::Changed(what) => {
                self.thumbs_changed(&what);
                self.thumbs_at = mono + THUMB_SETTLE;
                if matches!(what, Change::Hass | Change::All) {
                    self.feeds.forget_hass();
                }
                let choice = self.store.prefs().panel_type.display_type();
                if let (Some(want), Some(s)) = (choice, &self.setup) {
                    if s.real && want != s.record.display_type {
                        self.jobs.push(Job::Detect);
                    }
                }
                if matches!(what, Change::Settings | Change::Hass | Change::All) {
                    // Entwürfe und Fotos stecken im Fingerabdruck, das hier nicht.
                    self.shown_still = None;
                }
                self.clockwork.refused = None;
                self.next = None;
                self.change_at = Some(mono + SETTLE);
            }
            Msg::Fetched => {
                self.news();
                // Seiten, die ohne ihre Daten gezeichnet wurden, sind jetzt überholt.
                self.queue_thumbs();
            }
            Msg::Wanted | Msg::Mirror => {}
            Msg::PanelDone(r) => {
                self.panel_done(r);
                self.malen_voll();
            }
            Msg::MalenAnfang(auf, reply) => reply.send(self.malen_anfangen(auf)),
            Msg::Malen => {}
            Msg::MalenDone(r) => self.malen_done(r),
            Msg::Seconds(wish, reply) => {
                let r = self.set_seconds(wish);
                self.publish();
                reply.send(r);
            }
            Msg::Getauscht { zurueck, reply } => {
                let r = self.getauscht(zurueck);
                self.publish();
                reply.send(r);
            }
            Msg::Ticked(p) => self.ticked(p),
            Msg::TicksDone(p, r) => self.ticks_done(p, r),
            Msg::Found { found, real } => self.found(found, real),
            Msg::Screen(s) => {
                // Ein Handgriff am Gerät, das Display soll gleich antworten.
                // Auch beim Wegnehmen: Sonst bliebe etwa ein Kopplungscode bis zu 180 s stehen.
                self.manual |= s.is_some() || self.screen.is_some();
                self.screen = s;
                self.dirty = true;
            }
            Msg::Stop => self.stopping = true,
        }
    }

    fn set_over(&mut self, over: Option<Override>, set_at: Option<Timestamp>, manual: bool) {
        self.state.over_set_at = set_at;
        self.state.over = over;
        self.save_state(None);
        self.manual |= manual;
        self.dirty = true;
        self.next = None;
        self.rested = false;
    }

    /// Language of the display.
    fn lang(&self) -> eink_core::Lang {
        self.store.settings().lang()
    }

    fn tz(&self) -> TimeZone {
        crate::timezone(&self.store.prefs().timezone)
    }

    /// Wechselt die Uhr, gilt der Plan neu; was sie vorher vergeben hat, wird
    /// umgerechnet. Ohne gestellte Uhr sind das falsche Zeiten, bei Tests und
    /// NTP-Sprüngen ebenso.
    fn follow_clock(&mut self) {
        let (now, mono, known) = (self.clock.now(), self.clock.mono(), self.clock.synced());
        let zero = now - SignedDuration::try_from(mono).unwrap_or_default();
        let (old, was_known) = std::mem::replace(&mut self.base, (zero, known));
        let by = zero.duration_since(old);
        // NTP zieht Kleinigkeiten nach, das ist kein Sprung.
        if by.abs() < JUMP {
            self.base.0 = old;
            if known == was_known {
                return;
            }
        } else {
            log::info!("clock set, {} s difference", by.as_secs());
            let from = self.born;
            self.born = from.saturating_add(by).unwrap_or(from);
            shift(&mut self.since, from, by);
            shift(&mut self.last_partial_at, from, by);
            shift(&mut self.state.last_full, from, by);
            let mine = self.state.over_set_at.is_some_and(|t| t >= from);
            shift(&mut self.state.over_set_at, from, by);
            if let Some(o) = self.state.over.as_mut().filter(|_| mine && !was_known) {
                // Ein Ende nach der neuen Uhr hat das Handy schon richtig ausgerechnet.
                if o.until.is_some_and(|u| u <= now) {
                    shift(&mut o.until, from, by);
                }
            }
            self.feeds.shift(from, by);
            self.clockwork.shift(by);
        }
        self.next = None;
        self.valid = None;
        self.client_night = None;
        self.rested = false;
        self.dirty = true;
        // Der Mensch mit dem Handy steht daneben.
        self.manual |= known && !was_known && self.clock.from_phone();
    }

    /// Ohne bekannte Uhrzeit gilt nur, was immer gilt; der Rest wäre geraten.
    fn plan(&self, known: bool) -> Plan {
        let (mut plan, _) = self.store.plan();
        if !known {
            plan.entries.retain(|e| e.when == When::default());
        }
        plan
    }

    fn collect(&mut self) -> bool {
        let done = std::mem::take(&mut *lock(&self.shared.mailbox));
        let (now, mono) = (self.clock.now(), self.clock.mono());
        let mut mine = false;
        for (key, r, at) in done {
            mine |= self.keys.contains(&key);
            self.feeds.done(key, r, at, now, mono);
        }
        mine
    }

    /// Neue Daten: Läuft eine Uhr, gehen sie mit ihrem nächsten Takt hinaus.
    fn news(&mut self) {
        if !self.collect() {
            return;
        }
        let waits = self.has_live
            && !self.sparse
            && self.shown.is_some()
            && self.clockwork.atlas.is_none()
            && self.limits().max_partials.is_some();
        if waits {
            let at = self.clock.mono() + DATA_WAIT;
            self.data_at.get_or_insert(at);
        } else {
            self.dirty = true;
        }
    }

    fn found(&mut self, found: PanelFound, real: bool) {
        self.setup = None;
        if let PanelFound::Ready(record) = &found {
            let old = self.store.panel_record();
            if real {
                if swapped(old.as_ref(), record) {
                    log::warn!("different display detected, counters start over");
                    warn(self.neue_akte());
                    self.new_panel();
                }
                let same = old.is_some_and(|o| PanelRecord { checked: record.checked, ..o } == *record);
                if !same {
                    // Davor kann ein Testbild gelaufen sein.
                    self.known = false;
                    self.crashed = true;
                    warn(self.store.set_panel_record(record));
                }
                if self.store.raw_settings().display_type != record.display_type {
                    let kind = record.display_type.clone();
                    warn(self.store.edit_settings(|s| s.display_type = kind));
                }
            }
            self.setup = panel::model(&record.display_type)
                .map(|model| Setup { model, record: record.clone(), real });
            self.failures = 0;
            self.wait_until = None;
            self.dirty = true;
        }
        self.error = match &found {
            PanelFound::NoHardware => Some(say!(de: "Kein Display gefunden, Kabel prüfen", en: "No display found, check the cable")),
            PanelFound::Unsupported { name } => Some(say!(de: "Display {name} wird nicht unterstützt", en: "Display {name} isn’t supported")),
            PanelFound::Confirm { .. } | PanelFound::Choose { .. } => {
                Some(say!(de: "Bitte das angeschlossene Display auswählen", en: "Please choose the connected display"))
            }
            PanelFound::Ready(_) | PanelFound::Checking => None,
        };
        lock(&self.shared.view).found = found;
    }

    /// Display getauscht: Was über das alte bekannt war, gilt nicht mehr.
    fn new_panel(&mut self) {
        if self.wear.totals != Counts::default() {
            let name = format!("wear-{}.json", self.clock.now().as_second());
            if let Ok(old) = serde_json::to_vec(&self.wear) {
                warn(std::fs::write(self.store.dir().join(name), old));
            }
        }
        self.wear = Wear::default();
        self.wear_unsaved = true;
        self.lossy = false;
        self.shown = None;
        self.known = false;
        self.clockwork.show(None);
        self.last_full = None;
        self.partials = 0;
        self.state.frame = None;
        self.state.last_full = None;
        self.save_state(None);
        self.save_wear(false);
        self.dirty = true;
    }

    /// Neue Zählung in `leben.json`, immer vor [`Core::new_panel`]: Bricht der
    /// Strom dazwischen ab, stehen die alten Zahlen noch da und ein zweites
    /// Tippen holt es nach.
    fn neue_akte(&mut self) -> std::result::Result<(), StoreError> {
        let (serie, now) = (neue_serie()?, self.clock.now().as_second());
        self.store.edit_leben(|l| {
            l.getauscht(&self.wear, serie, now);
            Ok(())
        })
    }

    fn getauscht(&mut self, zurueck: bool) -> std::result::Result<(), PortError> {
        let nicht = |e: StoreError| {
            log::error!("leben.json not saved: {e:?}");
            PortError::new(500, "internal", say!(de: "Das ließ sich nicht speichern.", en: "That couldn’t be saved."))
        };
        if !self.clock.synced() {
            return Err(PortError::new(409, "no_time", say!(de: "Der Rahmen kennt die Uhrzeit noch nicht. Versuche es in einer Minute noch einmal.", en: "The frame doesn’t know the time yet. Try again in a minute.")));
        }
        if !zurueck {
            self.neue_akte().map_err(nicht)?;
            self.new_panel();
            self.manual = true;
            return Ok(());
        }
        let now = self.clock.now().as_second();
        let wear = self.store.edit_leben(|l| Ok(l.zurueck(&self.wear, now))).map_err(nicht)?;
        let Some(wear) = wear else {
            return Err(PortError::new(410, "vorbei", say!(de: "Das lässt sich nicht mehr rückgängig machen.", en: "That can’t be undone anymore.")));
        };
        self.lossy |= wear.before > 0;
        self.wear = Wear { clean: false, ..wear };
        self.wear_unsaved = false;
        self.store.restore_wear(&self.wear).map_err(nicht)
    }

    fn panel_done(&mut self, r: Result<Refreshed, PanelError>) {
        let Some(job) = self.busy.take() else { return };
        let (now, mono) = (self.clock.now(), self.clock.mono());
        let here = Some(Since { mono, before: Duration::ZERO });
        let refreshed = match r {
            Ok(r) => r,
            Err(PanelError::TooSoon(wait)) => {
                self.wait_until = Some(mono + wait.max(Duration::from_secs(1)));
                return;
            }
            Err(e) => {
                let wait = RETRY[(self.failures as usize).min(RETRY.len() - 1)];
                log::error!("{e}, trying again in {} min", wait.as_secs() / 60);
                self.store.count("panel_failed", 1);
                self.failures += 1;
                self.error = Some(e.say());
                self.shown = None;
                self.known = false;
                self.clockwork.show(None);
                self.wait_until = Some(mono + wait);
                return;
            }
        };
        self.failures = 0;
        self.error = None;
        self.known = true;
        self.crashed = false;
        if self.page != job.page || self.since.is_none() {
            self.since = Some(now);
        }
        self.page = job.page;
        self.clockwork.show(job.atlas);
        self.shown = Some(job.frame.clone());
        self.shown_still = job.still;
        self.shown_data = job.data;
        self.private = job.private;
        if let Some(shot) = job.shot {
            self.publish_shot(shot);
        }
        {
            let mut v = lock(&self.shared.view);
            (v.private, v.shown) = (job.private, Some(job.frame.clone()));
        }
        // Ab jetzt gilt das Ende als unsauber, bis `shutdown` alles sichert.
        if self.wear.clean {
            self.save_wear(false);
        }
        let wears = self.setup.as_ref().is_some_and(|s| s.real);
        let zoned = now.to_zoned(self.tz());
        let mut count = |kind, n| {
            if wears {
                self.wear.record(kind, n, &zoned);
                self.wear_unsaved = true;
            }
        };
        self.unsaved = !job.save;
        match refreshed {
            Refreshed::Partial(n) => {
                count(RefreshKind::Partial, n);
                self.partials += 1;
                self.last_partial = here;
                self.last_partial_at = Some(now);
                if job.save {
                    self.save_state(Some(&job.frame));
                    self.save_wear(false);
                }
            }
            Refreshed::Full => {
                count(
                    if job.frame.mode == PanelMode::Gray4 { RefreshKind::Gray } else { RefreshKind::Full },
                    1,
                );
                self.partials = 0;
                if !job.rest {
                    self.held = None;
                }
                self.last_full = here;
                self.state.last_full = Some(now);
                self.state.mode = Some(job.frame.mode);
                // Das Auffrischen der Uhr schont die Karte: Das Bild kommt erst
                // beim Beenden wieder in die Datei.
                if job.save {
                    self.state.frame = Some(job.frame.hash().to_string());
                    self.save_state(Some(&job.frame));
                    self.save_wear(false);
                    let at = now.to_string();
                    warn(self.store.edit_settings(|s| s.last_client_refresh = at));
                } else {
                    self.save_state(None);
                }
            }
        }
    }

    fn set_private(&mut self, private: bool) {
        self.private = private;
        lock(&self.shared.view).private = private;
    }

    fn save_state(&mut self, frame: Option<&Frame>) {
        if let Some(f) = frame {
            self.state.private = Some(self.private);
            self.state.frame = Some(f.hash().to_string());
        }
        warn(self.store.set_state(&self.state, frame));
    }

    fn save_wear(&mut self, clean: bool) {
        if self.wear_unsaved || self.wear.clean != clean {
            self.wear.clean = clean;
            self.store.count(eink_core::energy::SECOND_TICKS, std::mem::take(&mut self.clockwork.uncounted));
            warn(self.store.set_wear(&self.wear));
            self.wear_unsaved = false;
        }
        self.wear_saved = self.clock.mono();
    }

    /// Profil des eigenen Panels, bei anderem Modus das des Gegenstücks.
    fn profile(&self, wanted: Option<PanelMode>) -> PanelProfile {
        let (prefs, settings) = (self.store.prefs(), self.store.settings());
        let loaded = self
            .setup
            .as_ref()
            .is_some_and(|s| s.record.gray4 == Some(Gray4Source::Registers));
        let color = match &self.setup {
            Some(s) => s.model == eink_panel::Model::Epd7in3e,
            None => settings.display().base_mode() == PanelMode::Color6,
        };
        let own = match prefs.panel_mode {
            _ if color => PanelMode::Color6,
            PanelChoice::Mono => PanelMode::Mono,
            PanelChoice::Gray4 => PanelMode::Gray4,
            PanelChoice::Auto if loaded => PanelMode::Gray4,
            PanelChoice::Auto => PanelMode::Mono,
        };
        PanelProfile {
            gray_levels: prefs.gray_levels.or(Some(GRAY_LEVELS)),
            rotate180: prefs.rotate180,
            atkinson: settings.dither_algorithm == "atkinson",
            ..PanelProfile::new(wanted.unwrap_or(own))
        }
    }

    fn quiet(&self, z: &Zoned, known: bool) -> Quiet {
        if !known {
            return Quiet { all: false, clocks: false };
        }
        let s = self.store.settings();
        if !s.sleep_start.is_empty() && !s.sleep_end.is_empty() {
            let all = eink_schedule::in_quiet(&s.sleep_start, &s.sleep_end, z);
            return Quiet { all, clocks: all };
        }
        let clocks = self.store.prefs().clock_quiet
            && eink_schedule::in_quiet(CLOCK_QUIET.0, CLOCK_QUIET.1, z);
        Quiet { all: false, clocks }
    }

    /// "Jetzt anzeigen" mit festem Ende, solange es gilt.
    fn active_override(&self, plan: &Plan, active: Option<&str>, z: &Zoned, known: bool) -> Option<Override> {
        let mut ov = self.state.over.clone()?;
        // Von vor dem Stromausfall: Ob es noch gilt, weiß ohne Uhr niemand.
        if !known && self.state.over_set_at.is_none_or(|t| t < self.born) {
            return None;
        }
        let until = ov.until.or_else(|| {
            let set = self.state.over_set_at?.to_zoned(z.time_zone().clone());
            Some(eink_schedule::override_until(plan, &set, active, &self.store))
        })?;
        ov.until = Some(until);
        (z.timestamp() < until).then_some(ov)
    }

    /// Wem gerade gefolgt wird. Vorrang haben Hinweise des Geräts, „Jetzt
    /// anzeigen“, Pause und ein eigener Anlass.
    fn follows(&self, resolved: Option<&Resolved>, paused: bool, now: Timestamp, known: bool) -> Option<Arc<Follow>> {
        let resolved = resolved?;
        if paused {
            // Die Pause hält auch ein Bild des anderen fest.
            return self.mirror.clone().filter(|m| self.page.as_ref() == Some(&mirrored(m)));
        }
        if matches!(resolved.reason, Reason::Override | Reason::Occasion { .. }) {
            return None;
        }
        let lead = lock(&self.shared.follow).clone()?;
        let gone = known && lead.until() <= now;
        (!gone).then_some(lead.stand)
    }

    /// Nach dem Beenden steht das letzte Bild, bis dieser Rahmen selbst etwas
    /// Neues zeigen will, höchstens einen Tag. Danach ist der Spiegel leer.
    fn ending(&self, resolved: Option<&Resolved>, paused: bool, now: Timestamp, known: bool) {
        let mut follow = lock(&self.shared.follow);
        let Some(lead) = follow.as_mut() else { return };
        let until = lead.until();
        let Some(end) = &mut lead.ended else { return };
        // Ohne Uhr oder in der Pause sagt der eigene Plan nichts.
        let Some(own) = resolved.filter(|_| known && !paused) else { return };
        // Stand schon etwas Eigenes am Panel, gibt es nichts zu behalten.
        let mine = self.page.as_ref().is_some_and(|p| !p.line.de.starts_with(MIRROR));
        let wanted = matches!(own.reason, Reason::Override | Reason::Occasion { .. }) || end.own.as_ref().is_some_and(|t| *t != own.target);
        if mine || wanted || until <= now || now.saturating_add(JUMP).is_ok_and(|t| t < end.at) {
            *follow = None;
            self.store.clear_mirrored();
        } else if end.own.is_none() {
            end.own = Some(own.target.clone());
            self.store.end_mirrored(Some(end.clone()));
        }
    }

    fn shot(&self, page: &Page, r: Option<&Resolved>, drawn: &[DrawnPhoto], now: Timestamp) -> Option<Shot> {
        let r = r.filter(|_| !matches!(page, Page::Screen(_)))?;
        let title = match page {
            Page::Design(d) => d.name.clone(),
            _ => String::new(),
        };
        let tz = self.store.prefs().timezone;
        let tz = if tz.is_empty() { self.tz().iana_name().unwrap_or_default().into() } else { tz };
        Some(Shot::new(&self.store, page, r.line.get(self.lang()), title, drawn, &self.feeds, &tz, r.reason == Reason::Override, now))
    }

    fn publish_shot(&self, shot: Shot) {
        {
            let mut s = lock(&self.shared.shot);
            if s.as_ref().is_some_and(|(_, old)| old.same(&shot)) {
                return;
            }
            let n = s.as_ref().map_or(1, |(n, _)| n + 1);
            *s = Some((n, Arc::new(shot)));
        }
        if let Some(tell) = self.shared.on_shot.get() {
            tell();
        }
    }

    fn page_of(&self, target: &Target) -> Page {
        match target {
            Target::Design(id) => match self.store.design(id) {
                Ok(d) => Page::Design(at_place(d, &self.store.prefs())),
                Err(_) => Page::Builtin,
            },
            Target::Photo(name) => Page::Photo(name.clone()),
            Target::Builtin => Page::Builtin,
        }
    }

    fn cadence(&self) -> Cadence {
        Cadence::new(&self.store.settings(), self.seed)
    }

    /// Erledigt alles, was jetzt ansteht, und sagt, wie lange geschlafen
    /// werden darf. Aufträge stehen danach in `jobs`.
    pub fn turn(&mut self) -> Duration {
        self.follow_clock();
        if self.feeds.set_offline(self.own.offline()) {
            self.dirty = true;
            self.rested = false;
            self.queue_thumbs();
        }
        self.news();
        let mut malt = None;
        let sleep = if self.stopping {
            self.malen_halt();
            self.halt()
        } else {
            malt = self.malen_turn();
            malt.unwrap_or_else(|| self.ticking_turn())
        };
        let sleep = sleep.min(self.preview_turn()).min(self.text_turn());
        // Beim Malen gehört der eine Kern den Strichen.
        let sleep = if self.stopping || malt.is_some() { sleep } else { sleep.min(self.thumb_turn()) };
        self.publish();
        sleep.min(MAX_SLEEP)
    }

    fn panel_turn(&mut self) -> Duration {
        let mono = self.clock.mono();
        if self.busy.is_some() {
            return MAX_SLEEP;
        }
        let synced = self.clock.synced();
        // Am Netz kommt die Uhrzeit gleich, bis dahin bleibt das alte Bild. Mit
        // eigenem Hotspot kommt sie erst mit dem nächsten Handy.
        if !synced && !self.manual && self.screen.is_none() && !self.own.sure() {
            return UNSYNCED_POLL;
        }
        let z = self.clock.now().to_zoned(self.tz());
        let now = z.timestamp();
        let until = |t: Timestamp| Duration::try_from(t.duration_since(now)).unwrap_or_default();

        if let Some(at) = self.change_at {
            if mono < at && !self.manual {
                return at - mono;
            }
            self.change_at = None;
            self.dirty = true;
            self.rested = false;
        }

        // A new frame gets its pictures when it first has time to show them.
        if self.screen.is_none() {
            if let Err(err) = self.store.place_bundled_if_waiting(now) {
                log::debug!("included pictures not stored: {err:?}");
            }
        }

        // Was soll gezeigt werden?
        let plan = self.plan(synced);
        let active = self.store.active_id();
        let ov = self.active_override(&plan, active.as_deref(), &z, synced);
        let paused = ov.as_ref().is_some_and(|o| matches!(o.show, OverrideShow::Hold { hold: true }));
        let resolved = if self.screen.is_some() {
            None
        } else if let (true, Some(page)) = (paused, &self.page) {
            Some(page.clone())
        } else {
            Some(eink_schedule::resolve(&plan, ov.as_ref(), &z, active.as_deref(), &self.store))
        };
        self.ending(resolved.as_ref(), paused, now, synced);
        let follow = self.follows(resolved.as_ref(), paused, now, synced);
        let resolved = match &follow {
            Some(f) => Some(mirrored(f)),
            None => resolved,
        };
        self.mirror.clone_from(&follow);
        let next_stale = self.next.as_ref().is_none_or(|(at, _)| *at <= now);
        if next_stale {
            let at = eink_schedule::next_change(&plan, ov.as_ref(), &z, active.as_deref(), &self.store, 48);
            self.next = Some(match at {
                Some(at) => {
                    let later = at.to_zoned(z.time_zone().clone());
                    let ov = ov.as_ref().filter(|o| o.until.is_some_and(|u| at < u));
                    (at, Some(eink_schedule::resolve(&plan, ov, &later, active.as_deref(), &self.store)))
                }
                None => (now + jiff::SignedDuration::from_hours(24), None),
            });
        }

        let quiet = self.quiet(&z, synced);
        let still = (quiet.all || paused) && self.screen.is_none();
        let quiet = Quiet { all: quiet.all, clocks: quiet.clocks || paused };
        let target = (resolved.clone(), quiet, paused);
        let before = self.target.take();
        let new_page = before.as_ref().is_none_or(|(p, ..)| {
            p.as_ref().map(|r| (&r.target, &r.line)) != resolved.as_ref().map(|r| (&r.target, &r.line))
        });
        if before.as_ref().is_some_and(|(_, q, p)| (*q, *p) != (quiet, paused)) {
            self.dirty = true;
            self.rested = false;
        }
        self.first |= before.as_ref().is_some_and(|(_, q, _)| q.all && !quiet.all);
        self.dirty |= new_page;
        self.target = Some(target);

        let page = match (&self.screen, &resolved) {
            (Some(s), _) => {
                let mut s = s.clone();
                if let Screen::Hotspot { both, .. } = &mut s {
                    // Frames in use keep their German screen.
                    *both = self.store.raw_settings().undecided() && self.store.auth_hash().is_none();
                }
                Page::Screen(s)
            }
            _ if follow.is_some() => follow.as_ref().map_or(Page::Builtin, |f| f.page.clone()),
            (None, Some(r)) => self.page_of(&r.target),
            (None, None) => Page::Builtin,
        };
        let private = match &page {
            Page::Screen(_) => true,
            Page::Design(d) => d.has_wifi_code(),
            Page::Photo(_) | Page::Builtin => false,
        };
        // Wer folgt, ruft für dieses Bild nichts selbst ab.
        self.keys = if follow.is_some() { Vec::new() } else { eink_render::sources_of(&page, &self.store) };
        self.feeds.touch(&self.keys);
        let drawn_at = follow.as_ref().map_or_else(|| z.clone(), |f| now.to_zoned(f.tz.clone()));

        // Schlaf bis zum Ende der Ruhezeit bzw. Pause; nur ein Mensch weckt.
        let edge = if synced { self.quiet_edge(&z) } else { Timestamp::MAX };
        let mut sleep = until(edge);
        if let Some((at, _)) = &self.next {
            if !quiet.all {
                sleep = sleep.min(until(*at));
            }
        }
        if let Some(end) = lock(&self.shared.follow).as_ref().filter(|_| follow.is_some()).map(Lead::until) {
            sleep = sleep.min(until(end));
        }
        if self.wear_unsaved {
            let every = if self.clockwork.atlas.is_some() { SECONDS_FLUSH } else { WEAR_FLUSH };
            let left = every.saturating_sub(mono.saturating_sub(self.wear_saved));
            if left.is_zero() {
                self.save_wear(false);
            } else {
                sleep = sleep.min(left);
            }
        }
        if self.setup.is_none() {
            return sleep;
        }
        let late = self.owed && !self.feeds.in_flight(&self.keys);
        if late {
            self.dirty = true;
            self.rested = false;
        }
        if still && !self.manual && !late && (self.rested || !(self.has_live || self.shown.is_none())) {
            self.dirty = false;
            return sleep;
        }

        let cadence = self.cadence();
        if !still || self.manual || self.first {
            let due = self.feeds.start_due(&self.keys, &cadence, &z, mono);
            if !due.is_empty() {
                self.hold_until = Some(mono + SOURCE_WAIT);
                self.jobs.push(Job::Fetch(due));
            }
            if let Some(at) = self.feeds.next_due(&self.keys, &cadence, &z, mono).filter(|_| !still || self.manual) {
                sleep = sleep.min(until(at));
            }
        }

        // Auslöser durch Zeitablauf.
        if self.valid.is_some_and(|v| v.at <= now) {
            self.dirty = true;
        }
        if let Some(at) = self.data_at {
            if at <= mono {
                self.dirty = true;
            } else {
                sleep = sleep.min(at - mono);
            }
        }
        if let Some(left) = self.held.map(|t| MAX_HELD.saturating_sub(mono - t)) {
            if left.is_zero() {
                self.dirty |= self.wait_until.is_none();
            } else {
                sleep = sleep.min(left);
            }
        }
        if self.clockwork.atlas.is_some() {
            // Ende des Sekundentakts und sein regelmäßiges Vollbild.
            let ends = self.clockwork.ends().into_iter().chain(self.seconds_full());
            for at in ends {
                if at <= now {
                    self.dirty |= self.wait_until.is_none();
                } else {
                    sleep = sleep.min(until(at));
                }
            }
        }
        let care = self.limits().max_untouched;
        let rest = self.last_full.map(|t| care.saturating_sub(t.elapsed(mono)));
        match rest {
            Some(left) if left.is_zero() => self.dirty |= self.wait_until.is_none(),
            Some(left) => sleep = sleep.min(left),
            None => {}
        }

        if let Some(at) = self.wait_until {
            // Nach einem Fehler des Panels zählt nur die Wartezeit, außer ein
            // Mensch fragt.
            if mono < at && (self.failures > 0 || !self.dirty) && !self.manual_retry() {
                let sleep = sleep.min(at - mono);
                // Ein Takt der Uhr weckt nicht, solange das Panel streikt.
                return if self.failures > 0 { sleep } else { self.sleep_valid(sleep, still, now) };
            }
            self.dirty = true;
            self.wait_until = None;
        }
        if !self.dirty {
            return self.sleep_valid(sleep, still, now);
        }

        // Ein Seitenwechsel wartet kurz auf seine Daten, sonst flackert das
        // Panel zweimal. Die Uhr wartet nicht.
        let need = new_page || self.first || self.page.as_ref().map(|p| &p.target) != resolved.as_ref().map(|r| &r.target);
        if let Some(at) = self.hold_until {
            let missing = self.feeds.loading(&self.keys, now);
            if need && self.feeds.in_flight(&self.keys) && mono < at && (missing || !self.manual) {
                return sleep.min(at - mono);
            }
            self.hold_until = self.hold_until.filter(|_| self.feeds.in_flight(&self.keys));
        }

        self.owed = still && self.first && self.feeds.loading(&self.keys, now);
        self.first = false;

        let profile = self.profile(None);
        self.clockwork.tick_s = clock_tick(&page, profile.mode);
        if synced && !quiet.clocks && follow.is_none() && self.clockwork.wants(resolved.as_ref(), &page, profile.mode, now) {
            let zero = self.draw_seconds(&page, &z, 0);
            let gap = if self.manual { MANUAL_GAP } else { self.limits().min_full_gap };
            let left = self.last_full.map_or(Duration::ZERO, |t| gap.saturating_sub(t.elapsed(mono)));
            let same = self.clockwork.atlas.clone().filter(|a| a.matches(&zero));
            let (valid, saves) = (zero.valid_until.filter(|v| v.at > now), same.is_none());
            let due = self.seconds_full().is_none_or(|at| at <= now);
            // Neue Daten kommen mit dem nächsten Vollbild, spätestens nach 15 Minuten.
            let data = !due && !self.manual && self.clockwork.atlas.is_some() && self.page == resolved;
            if data && same.is_none() && zero.still.is_some() && zero.still == self.shown_still {
                self.valid = valid;
                self.dirty = false;
                self.data_at = None;
                return self.sleep_valid(sleep, still, now);
            }
            let zero_shot = self.shot(&page, resolved.as_ref(), &zero.photos, now);
            let (zero_still, zero_data) = (zero.still, zero.data.clone());
            let atlas = match same {
                Some(_) if !due => Ok(None),
                _ if !left.is_zero() => Ok(None),
                Some(a) => Ok(Some(a)),
                None => Atlas::of(&page, zero, |p, d| self.draw_seconds(p, &z, d)).map(|a| Some(Arc::new(a))),
            };
            match atlas {
                Ok(atlas) => {
                    self.valid = valid;
                    self.has_live = true;
                    self.dirty = false;
                    let Some(atlas) = atlas else {
                        if saves || due {
                            self.wait_until = Some(mono + left);
                            return sleep.min(left);
                        }
                        self.page = resolved;
                        self.manual = false;
                        self.rested = true;
                        return self.sleep_valid(sleep, still, now);
                    };
                    // Vor dem Vollbild gelesen: Die Zeit am Panel geht nie vor.
                    let digits = seconds::digits(self.clock.now(), z.time_zone());
                    let frame = Arc::new(atlas.frame(&digits));
                    let atlas = Some((atlas, digits));
                    self.jobs.push(Job::Show { frame: frame.clone(), how: How::Full, manual: self.manual });
                    self.busy = Some(Busy { frame, shot: zero_shot, page: resolved, private, save: saves, still: zero_still, data: zero_data, rest: false, atlas });
                    self.manual = false;
                    self.rested = true;
                    return MAX_SLEEP;
                }
                Err(why) => {
                    log::info!("seconds: {}", why.en);
                    self.clockwork.refuse(resolved.as_ref(), why);
                }
            }
        }
        let new = eink_render::render(&RenderInput {
            lang: self.lang(),
            page: &page,
            at: &drawn_at,
            clock_ok: synced,
            quiet: quiet.clocks,
            seconds: None,
            panel: &profile,
            sources: match &follow {
                Some(f) => &**f,
                None => &self.feeds,
            },
            media: &Media {
                line: resolved.as_ref().filter(|_| follow.is_none()).map_or("", |r| r.line.get(self.lang())),
                follow: follow.as_deref(),
                keep: true,
                ..Media::new(&self.store, &self.prepared)
            },
        });
        let mut shot = follow.is_none().then(|| self.shot(&page, resolved.as_ref(), &new.photos, now)).flatten();
        self.valid = new.valid_until.filter(|v| v.at > now);
        let color_clock = profile.mode == PanelMode::Color6 && ticks_on_color(&page);
        // Stehen noch Sekunden am Panel, müssen sie auch in der Ruhezeit weg.
        self.has_live = !new.live.is_empty() || color_clock || self.clockwork.atlas.is_some();
        self.dirty = false;
        self.data_at = None;
        self.sparse = self.feeds.loading(&self.keys, now);
        // Drüben hat jemand „Jetzt anzeigen“ gedrückt: Es gilt derselbe kurze
        // Abstand wie hier von Hand.
        let hand = follow.as_ref().is_some_and(|f| {
            let same = new.still.is_some() && new.still == self.shown_still;
            f.hand && !same && self.page.as_ref() != Some(&mirrored(f)) && self.shown.as_deref() != Some(&new.frame)
        });
        let manual = self.manual || hand;
        let decision = match self.decide(&new, &z, mono, manual) {
            d @ (Decision::Partial { .. } | Decision::Full(_)) => {
                let same = new.still.is_some() && new.still == self.shown_still;
                match follow.as_ref().map_or(Duration::ZERO, |f| self.follow_wait(f, same, color_clock, mono)) {
                    Duration::ZERO => d,
                    left => Decision::Wait(left),
                }
            }
            d => d,
        };
        let rest = matches!(decision, Decision::Hold | Decision::Partial { rest: true, .. });
        match decision {
            Decision::Nothing | Decision::Hold => {
                if rest {
                    let since = *self.held.get_or_insert(mono);
                    sleep = sleep.min(MAX_HELD.saturating_sub(mono - since));
                } else if self.shown.as_deref() == Some(&new.frame) {
                    self.held = None;
                    self.set_private(private);
                    self.shown_still = new.still;
                    self.shown_data = new.data;
                    if let Some(shot) = shot.take() {
                        self.publish_shot(shot);
                    }
                }
                if self.shown.is_some() && resolved.is_some() && self.page != resolved {
                    self.page = resolved;
                    self.since = self.since.or(Some(now));
                }
                self.manual = false;
                self.rested = true;
            }
            Decision::Wait(d) => {
                self.owed |= late;
                self.wait_until = Some(mono + d);
                sleep = sleep.min(d);
            }
            Decision::Partial { .. } | Decision::Full(_) => {
                let mut frame = new.frame;
                let (how, save) = match decision {
                    // Ohne Uhr sind es wenige am Tag. Gespeichert weiß der
                    // Rahmen auch nach einem Stromausfall, was dasteht.
                    Decision::Partial { rects, .. } => {
                        if rest {
                            self.held.get_or_insert(mono);
                            if let Some(old) = &self.shown {
                                frame = patched(old, &frame, &rects);
                            }
                        } else {
                            self.held = None;
                        }
                        (How::Partial(rects), !self.has_live)
                    }
                    Decision::Full(why) => {
                        log::info!("new picture: {why:?}");
                        let clock = why == FullReason::PartialLimit && self.has_live;
                        (How::Full, !clock && !color_clock)
                    }
                    _ => unreachable!(),
                };
                let frame = Arc::new(frame);
                self.jobs.push(Job::Show { frame: frame.clone(), how, manual });
                self.busy = Some(Busy { frame, shot, page: resolved, private: private || rest && self.private, save, still: new.still, data: new.data, rest, atlas: None });
                self.manual = false;
                self.rested = true;
                return MAX_SLEEP;
            }
        }
        self.sleep_valid(sleep, still, now)
    }

    /// So lange wartet ein neuer Stand des anderen auf einem Farbdisplay noch.
    fn follow_wait(&self, f: &Follow, same: bool, clock: bool, mono: Duration) -> Duration {
        let before = self.page.as_ref().is_some_and(|p| p.line.de.starts_with(MIRROR));
        let new = self.page.as_ref() != Some(&mirrored(f));
        if self.manual || clock || !before || !new || f.hand && !same || self.profile(None).mode != PanelMode::Color6 {
            return Duration::ZERO;
        }
        let gap = if same { FOLLOW_GAP.0 } else { FOLLOW_GAP.1 };
        self.last_full.map_or(Duration::ZERO, |t| gap.saturating_sub(t.elapsed(mono)))
    }

    /// Seite mit Sekunden, alle Stellen zeigen `digit`. Immer in reinem
    /// Schwarz-Weiß: Nur so schafft das Display Sekunden, und so geht es auch
    /// auf Seiten mit Fotos.
    fn draw_seconds(&self, page: &Page, at: &Zoned, digit: u8) -> Rendered {
        eink_render::render(&RenderInput {
            lang: self.lang(),
            page,
            at,
            clock_ok: true,
            quiet: false,
            seconds: Some(digit),
            panel: &self.profile(Some(PanelMode::Mono)),
            sources: &self.feeds,
            media: &Media { keep: true, ..Media::new(&self.store, &self.prepared) },
        })
    }

    /// Seite in reinem Schwarz-Weiß als Grund zum Malen.
    fn draw_mono(&self, page: &Page, at: &Zoned) -> Rendered {
        eink_render::render(&RenderInput {
            lang: self.lang(),
            page,
            at,
            clock_ok: self.clock.synced(),
            quiet: false,
            seconds: None,
            panel: &self.profile(Some(PanelMode::Mono)),
            sources: &self.feeds,
            media: &Media { keep: true, ..Media::new(&self.store, &self.prepared) },
        })
    }

    /// Ein Mensch drückt nach einem Fehler auf "Jetzt anzeigen": einmal sofort.
    fn manual_retry(&self) -> bool {
        self.failures > 0 && self.manual
    }

    fn sleep_valid(&self, sleep: Duration, still: bool, now: Timestamp) -> Duration {
        match self.valid {
            Some(v) if !still => {
                sleep.min(Duration::try_from(v.at.duration_since(now)).unwrap_or_default())
            }
            _ => sleep,
        }
    }

    fn limits(&self) -> PanelLimits {
        let model = self.setup.as_ref().map_or(eink_panel::Model::Epd7in5V2, |s| s.model);
        panel::limits(model, self.profile(None).mode)
    }

    fn decide(&self, new: &Rendered, z: &Zoned, mono: Duration, manual: bool) -> Decision {
        let mut limits = self.limits();
        if self.clockwork.tick_s == 60 {
            limits.max_partials = limits.max_partials.map(|_| panel::MINUTE_PARTIALS);
        }
        let mut wear = WearNow {
            partials_since_full: self.partials,
            since_full: self.last_full.map(|t| t.elapsed(mono)),
            since_partial: self.last_partial.map(|t| t.elapsed(mono)),
        };
        // Nach einem Absturz kann statt des gespeicherten Bilds eine spätere
        // Uhrzeit am Panel stehen.
        // Nach dem Sekundentakt immer das ganze Bild: Die Ziffern werfen Schatten.
        let shown = self.shown.as_deref().filter(|_| self.clockwork.atlas.is_none()).filter(|_| self.known || !(self.crashed && self.has_live));
        let shown = shown.map(|frame| Shown {
            frame,
            same: new.still.is_some() && new.still == self.shown_still,
            data: &self.shown_data,
            held: self.held.map(|t| mono - t),
        });
        // Fester Rhythmus für den Vollrefresh: bei 5 Minuten zur vollen Stunde.
        // Kurz nach einem frischen Bild fällt er aus, sonst blitzt das Panel
        // schon nach der ersten Uhrzeit wieder ganz auf.
        if let Some(max) = limits.max_partials.filter(|m| self.partials * 2 >= *m) {
            if self.valid.is_some_and(|v| v.weight == Weight::Tick && on_beat(z, v.at, max)) {
                wear.partials_since_full = max;
            }
        }
        let d = decide(shown, new, &wear, &limits, manual);
        if matches!(d, Decision::Partial { .. } | Decision::Hold) && !self.known {
            return decide(None, new, &wear, &limits, manual);
        }
        // Ohne Uhr fehlt der Rhythmus. Die tägliche Pflege kommt deshalb mit
        // dem neuen Datum um Mitternacht, nicht als eigenes Aufblitzen am Tag.
        let fresh = wear.since_full.is_none_or(|d| d < NIGHT_CARE);
        if matches!(d, Decision::Partial { .. }) && new.live.is_empty() && day_begins(z) && !fresh {
            return Decision::Full(FullReason::Care);
        }
        d
    }

    /// Nächster Beginn oder nächstes Ende einer Ruhezeit.
    fn quiet_edge(&self, z: &Zoned) -> Timestamp {
        let s = self.store.settings();
        let set = !s.sleep_start.is_empty() && !s.sleep_end.is_empty();
        let edges = if set {
            [s.sleep_start.as_str(), s.sleep_end.as_str()]
        } else if self.store.prefs().clock_quiet && (self.has_live || self.quiet(z, true).clocks) {
            // In der Ruhe läuft keine Uhr, ihr Ende muss trotzdem wecken.
            [CLOCK_QUIET.0, CLOCK_QUIET.1]
        } else {
            return Timestamp::MAX;
        };
        edges
            .iter()
            .filter_map(|t| next_time(t, z))
            .min()
            .unwrap_or(Timestamp::MAX)
    }

    fn preview_turn(&mut self) -> Duration {
        let mono = self.clock.mono();
        let mut sleep = MAX_SLEEP;
        self.previews.retain(|p| !p.reply.is_abandoned());
        for i in 0..self.previews.len() {
            let (page, resolved, z) = self.preview_page(&self.previews[i].req);
            let known = self.previews[i].req.at.is_some() || self.clock.synced();
            let keys = eink_render::sources_of(&page, &self.store);
            self.feeds.touch(&keys);
            let started = {
                let c = self.cadence();
                let now = self.clock.now().to_zoned(self.tz());
                self.feeds.start_due(&keys, &c, &now, mono)
            };
            if !started.is_empty() {
                self.jobs.push(Job::Fetch(started));
            }
            let p = &mut self.previews[i];
            if p.req.wait_sources && self.feeds.in_flight(&keys) {
                let at = *p.deadline.get_or_insert(mono + SOURCE_WAIT);
                if mono < at {
                    sleep = sleep.min(at - mono);
                    continue;
                }
            }
            let Some(p) = self.previews.remove(i) else { break };
            let profile = self.profile(p.req.mode);
            let plan = matches!(p.req.page, PageRef::PlanAt);
            let edited = match &p.req.page {
                PageRef::Photo { name, extra: Some(e) } => Some((name.as_str(), e)),
                _ => None,
            };
            let out = eink_render::render(&RenderInput {
                lang: self.lang(),
                page: &page,
                at: &z,
                clock_ok: known,
                quiet: plan && self.quiet(&z, known).clocks,
                seconds: None,
                panel: &profile,
                sources: &self.feeds,
                media: &Media {
                    line: resolved.as_ref().map_or("", |r| r.line.get(self.lang())),
                    photo: edited,
                    // Jede Zwischengröße beim Ziehen zu behalten kostete die Karte.
                    keep: matches!(p.req.page, PageRef::Design(_)) || plan,
                    ..Media::new(&self.store, &self.prepared)
                },
            });
            if let (PageRef::Inline(_), Page::Design(d)) = (&p.req.page, &page) {
                let key = self.thumb_key(d, &profile, &keys);
                let day = if changes(&out) { day_of(&z) } else { 0 };
                self.last_small = Some((Stamp { key, day }, out.frame.to_small_png()));
            }
            p.reply.send(RenderReply {
                frame: out.frame,
                boxes: out.boxes,
                resolved,
                loading: self.feeds.loading(&keys, self.clock.now()),
            });
            // Zwischen zwei Vorschauen kommt das Panel wieder dran.
            return if self.previews.is_empty() { sleep } else { Duration::ZERO };
        }
        sleep
    }

    /// Seite aus dem einen Element, damit Ort und Quellen wie sonst gelten.
    fn text_page(&self, kind: &str, props: Props) -> Option<Arc<Design>> {
        let d = serde_json::from_value(serde_json::json!({
            "name": "", "version": 2,
            "elements": [{ "id": "e", "type": kind, "x": 0, "y": 0, "width": 800, "height": 480,
                "rotation": 0, "zIndex": 1, "locked": false, "visible": true, "properties": props }],
        }));
        Some(at_place(Arc::new(d.ok()?), &self.store.prefs()))
    }

    /// Beantwortet Textwünsche, sobald ihre Quellen da sind.
    fn text_turn(&mut self) -> Duration {
        let mut sleep = MAX_SLEEP;
        if self.texts.is_empty() {
            return sleep;
        }
        let (mono, cadence) = (self.clock.mono(), self.cadence());
        let z = self.clock.now().to_zoned(self.tz());
        for wish in std::mem::take(&mut self.texts) {
            let Some(d) = wish.page.clone() else {
                wish.reply.send(None);
                continue;
            };
            let page = Page::Design(d.clone());
            let keys = eink_render::sources_of(&page, &self.store);
            self.feeds.touch(&keys);
            let due = self.feeds.start_due(&keys, &cadence, &z, mono);
            if !due.is_empty() {
                self.jobs.push(Job::Fetch(due));
            }
            if self.feeds.in_flight(&keys) && self.feeds.loading(&keys, self.clock.now()) && mono < wish.until {
                sleep = sleep.min(wish.until - mono);
                self.texts.push(wish);
                continue;
            }
            let profile = self.profile(None);
            let input = RenderInput {
                lang: self.lang(),
                page: &page,
                at: &z,
                clock_ok: self.clock.synced(),
                quiet: false,
                seconds: None,
                panel: &profile,
                sources: &self.feeds,
                media: &Media::new(&self.store, &self.prepared),
            };
            let text = d.elements.first().and_then(|e| eink_render::widget_text(&wish.kind, &e.properties, &input));
            wish.reply.send(text);
        }
        sleep
    }

    fn preview_page(&self, req: &RenderRequest) -> (Page, Option<Resolved>, Zoned) {
        let z = req.at.unwrap_or_else(|| self.clock.now()).to_zoned(self.tz());
        match &req.page {
            PageRef::Inline(d) => {
                let d = at_place(Arc::new(d.clone()), &self.store.prefs());
                (Page::Design(d), None, z)
            }
            PageRef::Design(id) => (self.page_of(&Target::Design(id.clone())), None, z),
            PageRef::Photo { name, .. } => (Page::Photo(name.clone()), None, z),
            PageRef::PlanAt => {
                let r = self.resolve_at(&z, req.at.is_some() || self.clock.synced());
                (self.page_of(&r.target), Some(r), z)
            }
        }
    }

    fn thumbs_changed(&mut self, what: &Change) {
        match what {
            Change::Plan => {}
            Change::Design(id) if self.store.design_exists(id) => {
                self.thumb_todo.push_front(format!("design:{id}"));
            }
            _ => self.queue_thumbs(),
        }
    }

    /// Alle Seiten prüfen, solche ganz ohne Bild zuerst.
    fn queue_thumbs(&mut self) {
        let ids: Vec<String> = self.store.designs().into_iter().map(|d| d.id).collect();
        let mut t = lock(&self.shared.thumbs);
        t.retain_designs(&ids);
        let (none, some): (Vec<_>, Vec<_>) = ids
            .iter()
            .map(|id| format!("design:{id}"))
            .partition(|p| t.stamp(p).is_none());
        self.thumb_todo = none.into_iter().chain(some).collect();
    }

    /// Alles, wovon das Bild einer Seite abhängt, außer Tag und Datenstand.
    fn thumb_key(&self, d: &Design, profile: &PanelProfile, keys: &[SourceKey]) -> u64 {
        let mut photos = String::new();
        let all = MediaView::album(&self.store, ALBUM_ALL);
        for v in d.elements.iter().flat_map(|e| e.properties.values()) {
            if let Some(k) = v.as_str().and_then(|s| all.iter().find(|k| k.name == s)) {
                photos += &format!("{k:?}{:?}", self.store.photo(&k.name));
            }
            if let Some(id) = v.get("album").and_then(|a| a.as_str()) {
                let spare = Memories::of(id).map(|m| MediaView::album(&self.store, m.spare));
                for k in MediaView::album(&self.store, id).into_iter().chain(spare.into_iter().flatten()) {
                    photos += &format!("{k:?}{:?}", self.store.photo(&k.name));
                }
            }
        }
        let missing = keys.iter().any(|k| self.feeds.get(k).is_none());
        let body = serde_json::to_vec(&(&d.canvas, &d.elements)).unwrap_or_default();
        self.photo_key(&photos, profile, &body, missing)
    }

    fn photo_key(&self, photos: &str, profile: &PanelProfile, body: &[u8], missing: bool) -> u64 {
        let mut how = format!("{} {profile:?} {missing}", thumbs::build());
        // Only for English: German keys stay what they were.
        if self.lang() == eink_core::Lang::En {
            how += " en";
        }
        thumbs::fnv(&[how.as_bytes(), photos.as_bytes(), body])
    }

    /// Seite zu einem Namen aus `Shared::thumbs`; `None` = gibt es nicht mehr.
    fn thumb_page(&self, name: &str) -> Option<Page> {
        match name.split_once(':') {
            Some(("design", id)) => {
                self.store.design_exists(id).then(|| self.page_of(&Target::Design(id.into())))
            }
            Some(("photo", n)) => {
                let there = self.store.image_path(n).is_ok_and(|p| p.is_file());
                there.then(|| Page::Photo(n.into()))
            }
            Some(("version", v)) => {
                let (id, ts) = v.split_once('/')?;
                let old = self.store.snapshot(id, ts).ok()?.design;
                Some(Page::Design(at_place(Arc::new(old), &self.store.prefs())))
            }
            _ => (name == "builtin").then_some(Page::Builtin),
        }
    }

    /// Höchstens ein Vorschaubild, und nur, wenn sonst nichts ansteht.
    fn thumb_turn(&mut self) -> Duration {
        let mono = self.clock.mono();
        let z = self.clock.now().to_zoned(self.tz());
        let synced = self.clock.synced();
        let ready = lock(&self.shared.view).found != PanelFound::Checking;
        if !ready || self.busy.is_some() || !self.previews.is_empty() {
            return MAX_SLEEP;
        }
        if mono < self.thumbs_at {
            return self.thumbs_at - mono;
        }
        let today = day_of(&z);
        if self.thumb_day == 0 || (synced && self.thumb_day != today) {
            self.thumb_day = if synced { today } else { 1 };
            lock(&self.shared.thumbs).doubt(None);
            self.queue_thumbs();
        }
        loop {
            // Erst, was gerade jemand ansieht.
            let wanted = lock(&self.shared.thumbs).next_wanted();
            let asked = wanted.is_some();
            let Some(name) = wanted.or_else(|| self.thumb_todo.pop_front()) else {
                return MAX_SLEEP;
            };
            let Some(page) = self.thumb_page(&name) else {
                lock(&self.shared.thumbs).remove(&name);
                continue;
            };
            let old = lock(&self.shared.thumbs).stamp(&name);
            // Ohne gestellte Uhr wäre gleich alles noch einmal fällig.
            if !synced && old.is_some() {
                continue;
            }
            let profile = self.profile(None);
            let keys = eink_render::sources_of(&page, &self.store);
            self.feeds.touch(&keys);
            // Fehlende Daten holen, aber nie auf sie warten.
            let missing: Vec<_> =
                keys.iter().filter(|k| self.feeds.get(k).is_none()).cloned().collect();
            if !missing.is_empty() && (asked || old.is_none()) {
                let cadence = self.cadence();
                let due = self.feeds.start_due(&missing, &cadence, &z, mono);
                if !due.is_empty() {
                    self.jobs.push(Job::Fetch(due));
                }
            }
            let key = match &page {
                Page::Design(d) => self.thumb_key(d, &profile, &keys),
                Page::Photo(n) => {
                    let all = MediaView::album(&self.store, ALBUM_ALL);
                    let known = all.iter().find(|k| &k.name == n);
                    let photo = format!("{known:?}{:?}", self.store.photo(n));
                    self.photo_key(&photo, &profile, n.as_bytes(), false)
                }
                _ => self.photo_key("", &profile, b"builtin", false),
            };
            if old.is_some_and(|s| s.matches(key, today)) {
                lock(&self.shared.thumbs).set_fresh(&name, true);
                continue;
            }
            if let Some((stamp, png)) = self.last_small.as_ref().filter(|(s, _)| s.matches(key, today)) {
                lock(&self.shared.thumbs).store(&name, *stamp, png);
                continue;
            }
            let media = Media {
                keep: true,
                waiting: Some(&self.shared.waiting),
                ..Media::new(&self.store, &self.prepared)
            };
            let out = eink_render::render(&RenderInput {
                lang: self.lang(),
                page: &page,
                at: &z,
                clock_ok: synced,
                quiet: false,
                seconds: None,
                panel: &profile,
                sources: &self.feeds,
                media: &media,
            });
            if media.stopped.get() {
                self.thumb_todo.push_front(name);
                return Duration::ZERO;
            }
            let day = if changes(&out) { today } else { 0 };
            let png = out.frame.to_small_png();
            lock(&self.shared.thumbs).store(&name, Stamp { key, day }, &png);
            return Duration::ZERO;
        }
    }

    fn resolve_at(&self, z: &Zoned, known: bool) -> Resolved {
        let plan = self.plan(known);
        let active = self.store.active_id();
        let ov = self.active_override(&plan, active.as_deref(), z, known);
        eink_schedule::resolve(&plan, ov.as_ref(), z, active.as_deref(), &self.store)
    }

    fn client_frame(&mut self, mode: Option<PanelMode>) -> Option<FrameDownload> {
        let z = self.clock.now().to_zoned(self.tz());
        let known = self.clock.synced();
        let quiet = self.quiet(&z, known);
        let profile = self.profile(mode);
        // In der Ruhezeit bleibt das Bild vom Anfang stehen.
        if let Some(f) = self.client_night.as_ref().filter(|f| quiet.all && f.mode == profile.mode) {
            return Some(f.clone());
        }
        let resolved = self.resolve_at(&z, known);
        let follow = self.follows(Some(&resolved), false, z.timestamp(), known);
        let page = follow.as_ref().map_or_else(|| self.page_of(&resolved.target), |f| f.page.clone());
        let keys = if follow.is_some() { Vec::new() } else { eink_render::sources_of(&page, &self.store) };
        let drawn_at = follow.as_ref().map_or_else(|| z.clone(), |f| z.with_time_zone(f.tz.clone()));
        self.feeds.touch(&keys);
        let out = eink_render::render(&RenderInput {
            lang: self.lang(),
            page: &page,
            at: &drawn_at,
            clock_ok: known,
            quiet: quiet.clocks,
            seconds: None,
            panel: &profile,
            sources: match &follow {
                Some(f) => &**f,
                None => &self.feeds,
            },
            media: &Media { line: if follow.is_some() { "" } else { resolved.line.get(self.lang()) }, follow: follow.as_deref(), keep: true, ..Media::new(&self.store, &self.prepared) },
        });
        let next = [
            out.valid_until.map(|v| v.at),
            self.next.as_ref().map(|n| n.0),
            known.then(|| self.quiet_edge(&z)),
        ];
        let next = next.into_iter().flatten().min().unwrap_or(Timestamp::MAX);
        let f = FrameDownload {
            hash: out.frame.hash(),
            mode: out.frame.mode,
            bytes: panel::pack(&out.frame),
            live: [out.live, out.data].concat(),
            next_s: next.duration_since(z.timestamp()).as_secs().clamp(60, 900) as u32,
        };
        self.client_night = quiet.all.then(|| f.clone());
        Some(f)
    }

    fn publish(&mut self) {
        let limits = self.limits();
        let mode = self.profile(None).mode;
        let (now, mono) = (self.clock.now(), self.clock.mono());
        let tz = self.tz();
        let left = |gap: Duration| {
            self.last_full.map_or(Duration::ZERO, |t| gap.saturating_sub(t.elapsed(mono)))
        };
        let shown = self.shown.as_ref().zip(self.page.as_ref()).map(|(f, p)| ShownPage {
            hash: f.hash(),
            page: p.target.clone(),
            reason: p.reason.clone(),
            since: self.since.unwrap_or(now),
        });
        let ended = lock(&self.shared.follow).as_ref().is_some_and(|l| l.ended.is_some());
        let following = self.mirror.as_ref().filter(|_| self.screen.is_none()).map(|m| Following {
            ended,
            id: m.from.clone(),
            name: m.name.clone(),
            title: m.title.clone(),
            since: m.at,
            waits: self.page.as_ref() != Some(&mirrored(m)),
        });
        let next = self.next.as_ref().and_then(|(at, r)| {
            let r = r.as_ref()?;
            // Der eigene Plan ruht, nur Anlässe kommen dazwischen.
            if following.is_some() && !ended && !matches!(r.reason, Reason::Occasion { .. }) {
                return None;
            }
            Some(NextPage { at: *at, page: r.target.clone(), reason: r.reason.clone() })
        });
        let ticks = self.clock_ticks(&limits, now);
        let frueher = self.store.frueher();
        let forecast = forecast_with(&self.wear, &frueher, &limits, now.to_zoned(tz.clone()).date());
        let mut v = lock(&self.shared.view);
        v.full_allowed = mono + left(limits.min_full_gap);
        v.manual_allowed = mono + left(MANUAL_GAP);
        v.takes_s = match mode {
            PanelMode::Mono => 5,
            PanelMode::Gray4 => 7,
            PanelMode::Color6 => 30,
        };
        v.status = Status {
            shown,
            next,
            following,
            // Abgelaufenes bleibt in der Datei, gehört aber nicht in die Anzeige.
            override_: self
                .state
                .over
                .clone()
                .filter(|o| o.until.is_none_or(|u| now < u) && self.override_visible(now)),
            panel: PanelStatus {
                mode,
                state: if self.busy.is_some() {
                    PanelState::Refreshing
                } else if self.error.is_some() {
                    PanelState::Error
                } else {
                    PanelState::Idle
                },
                last_full: self.state.last_full,
                last_partial: self.last_partial_at,
                error: self.error.clone(),
                next_full_allowed_s: 0,
            },
            wear: WearStatus {
                full: self.wear.before + self.wear.totals.whole() + frueher.zaehler.whole(),
                partial: self.wear.totals.partial + frueher.zaehler.partial,
                at_least: self.lossy,
                forecast,
            },
            clock: ClockStatus {
                synced: self.clock.synced(),
                time: now,
                timezone: tz.iana_name().unwrap_or("UTC").into(),
                ticks,
            },
            sources: self.feeds.status(&self.keys),
            ..empty_status(&self.wear)
        };
    }

    /// Ohne Ende gilt "Jetzt anzeigen" höchstens 24 h.
    fn override_visible(&self, now: Timestamp) -> bool {
        let Some(over) = &self.state.over else { return false };
        if over.until.is_some() && self.clock.synced() {
            return true;
        }
        let z = now.to_zoned(self.tz());
        self.active_override(&self.store.plan().0, self.store.active_id().as_deref(), &z, self.clock.synced()).is_some()
    }
}

/// Bilder aus dem Bestand samt aufbereiteter Fotos auf der Karte.
struct Media<'a> {
    store: &'a Store,
    prepared: &'a Prepared,
    /// Zusatz im Foto, siehe [`Resolved::line`].
    line: &'a str,
    /// Bilder und Schriften eines anderen statt der eigenen.
    follow: Option<&'a Follow>,
    /// Foto mit ungespeicherten Reglern.
    photo: Option<(&'a str, &'a PhotoExtra)>,
    /// Neu Aufbereitetes auf die Karte legen.
    keep: bool,
    /// Größer 0: Jemand wartet. Dann gibt es keine Fotos mehr, der Rest ist
    /// schnell gezeichnet und wird verworfen.
    waiting: Option<&'a AtomicU32>,
    stopped: Cell<bool>,
}

impl<'a> Media<'a> {
    fn new(store: &'a Store, prepared: &'a Prepared) -> Self {
        Media { store, prepared, line: "", follow: None, photo: None, keep: false, waiting: None, stopped: Cell::new(false) }
    }

    fn stop(&self) -> bool {
        if self.waiting.is_some_and(|w| w.load(Ordering::SeqCst) > 0) {
            self.stopped.set(true);
        }
        self.stopped.get()
    }
}

impl MediaView for Media<'_> {
    fn image(&self, name: &str) -> Option<Arc<Decoded>> {
        if self.stop() {
            return None;
        }
        let image = match self.follow {
            Some(f) => f.image(name),
            None => self.store.image(name),
        }?;
        // Nach dem Dekodieren kommt das Aufbereiten, noch einmal so lang.
        (!self.stop()).then_some(image)
    }
    fn stamp(&self, name: &str) -> Option<u64> {
        // Der Name ist die Prüfsumme.
        self.follow.map(|_| name.bytes().fold(0, |n, b| n * 31 % 0xffff_ffff_ffff + u64::from(b)))
    }
    fn photo(&self, name: &str) -> PhotoExtra {
        if let Some(f) = self.follow {
            return f.photo(name);
        }
        let mut extra = match self.photo {
            Some((n, e)) if n == name => e.clone(),
            _ => self.store.photo(name),
        };
        if !self.line.is_empty() {
            extra.caption = with_line(self.line, &extra.caption);
        }
        extra
    }
    fn font(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        match self.follow {
            Some(f) => f.font(name),
            None => self.store.font(name),
        }
    }
    fn album(&self, id: &str) -> Vec<PhotoKey> {
        if self.follow.is_some() {
            return Vec::new();
        }
        MediaView::album(self.store, id)
    }
    fn prepared(&self, key: &str) -> Option<Vec<u8>> {
        self.prepared.get(key)
    }
    fn keep_prepared(&self, key: &str, data: &[u8]) {
        if self.keep && self.photo.is_none() {
            self.prepared.put(key, data);
        }
    }
}

const MIRROR: &str = "\u{1}spiegel ";

/// Platz eines vorgegebenen Bilds im Ablauf. Die Zeile wird nie gezeichnet, sie
/// unterscheidet nur die Stände.
fn mirrored(f: &Follow) -> Resolved {
    Resolved { target: Target::Builtin, line: Say::name(format!("{MIRROR}{}", f.rev)), reason: Reason::Default }
}

fn day_of(z: &Zoned) -> u32 {
    (i32::from(z.year()) * 10_000 + i32::from(z.month()) * 100 + i32::from(z.day())) as u32
}

/// Sieht dieselbe Seite morgen anders aus?
fn changes(r: &Rendered) -> bool {
    r.valid_until.is_some() || !r.used.is_empty()
}

/// Elemente mit `usePlace` folgen dem Ort des Rahmens. Ohne Ort bleiben ihre
/// alten Koordinaten weg, statt das Wetter von woanders zu zeigen.
struct TextWish {
    kind: String,
    page: Option<Arc<Design>>,
    reply: Reply<Option<String>>,
    until: Duration,
}

/// Zeigt die Seite auf Farbe eine Uhrzeit (Entscheidung 25)? Dann ruht sie
/// nachts wie jede Uhr, obwohl sie keine Teilaktualisierung kennt.
fn ticks_on_color(page: &Page) -> bool {
    let Page::Design(d) = page else { return false };
    d.elements.iter().any(|e| {
        e.kind == "widget_clock"
            && e.is_visible()
            && e.properties.get("colorTickMinutes").and_then(|v| v.as_i64()).is_some_and(|t| t > 0)
    })
}

/// Setzt ein, was die Seite aus den Einstellungen nimmt: Ort und Geburtstage.
fn at_place(d: Arc<Design>, prefs: &Prefs) -> Arc<Design> {
    let on = |e: &Element, key: &str| e.properties.get(key).and_then(|v| v.as_bool()) == Some(true);
    let place = |e: &Element| on(e, "usePlace");
    let people = |e: &Element| e.kind == "widget_birthdays" || on(e, "useBirthdays");
    if !d.elements.iter().any(|e| place(e) || people(e)) {
        return d;
    }
    let mut d = Arc::unwrap_or_clone(d);
    for e in &mut d.elements {
        if place(e) {
            for key in ["latitude", "longitude", "locationName"] {
                e.properties.remove(key);
            }
            if let Some(p) = &prefs.place {
                e.properties.insert("latitude".into(), p.lat.into());
                e.properties.insert("longitude".into(), p.lon.into());
                e.properties.insert("locationName".into(), p.name.clone().into());
            }
        }
        if people(e) {
            e.properties.remove("people");
            if let Some(list) = prefs.people.as_ref().and_then(|l| serde_json::to_value(l).ok()) {
                e.properties.insert("people".into(), list);
            }
        }
    }
    Arc::new(d)
}

/// Die ersten Minuten eines Tages.
fn day_begins(z: &Zoned) -> bool {
    z.hour() == 0 && z.minute() < 5
}

/// Liegt `z` auf dem Rhythmus der Vollrefreshs? `next` ist der nächste Takt.
fn on_beat(z: &Zoned, next: Timestamp, max_partials: u32) -> bool {
    let second = z.timestamp().as_second();
    let tick = (next.as_second() - second.div_euclid(60) * 60) / 60;
    if !(1..=720).contains(&tick) {
        return false;
    }
    // Größter Abstand, der in den Tag passt und ohne eine Teilaktualisierung zu viel auskommt.
    let cycle = (1..=i64::from(max_partials) + 1)
        .rev()
        .map(|n| n * tick)
        .find(|c| 1440 % c == 0)
        .unwrap_or(tick);
    let minute = i64::from(z.hour()) * 60 + i64::from(z.minute());
    minute % cycle == 0
}

/// Nächster Zeitpunkt nach `z` mit der Uhrzeit `HH:MM`.
fn next_time(hhmm: &str, z: &Zoned) -> Option<Timestamp> {
    let (h, m) = hhmm.split_once(':')?;
    let t = jiff::civil::Time::new(h.parse().ok()?, m.parse().ok()?, 0, 0).ok()?;
    let today = z.date().to_datetime(t).to_zoned(z.time_zone().clone()).ok()?;
    if today > *z {
        return Some(today.timestamp());
    }
    let next = z.date().tomorrow().ok()?.to_datetime(t);
    Some(next.to_zoned(z.time_zone().clone()).ok()?.timestamp())
}

fn warn<T, E: std::fmt::Debug>(r: Result<T, E>) {
    if let Err(e) = r {
        log::error!("saving failed: {e:?}");
    }
}

fn empty_status(wear: &Wear) -> Status {
    Status {
        shown: None,
        next: None,
        following: None,
        override_: None,
        panel: PanelStatus {
            mode: PanelMode::Mono,
            state: PanelState::Idle,
            last_full: None,
            last_partial: None,
            error: None,
            next_full_allowed_s: 0,
        },
        wear: WearStatus {
            full: wear.before + wear.totals.whole(),
            partial: wear.totals.partial,
            at_least: !wear.clean || wear.before > 0,
            forecast: WearForecast {
                used_percent: None,
                age_percent: None,
                per_day_full: 0.0,
                per_day_partial: 0.0,
                years_left: None,
                limited_by: None,
                level: WearLevel::Ok,
            },
        },
        clock: ClockStatus {
            synced: false,
            time: Timestamp::UNIX_EPOCH,
            timezone: String::new(),
            ticks: ClockTicks::default(),
        },
        sources: Vec::new(),
        net: NetStatus { mode: NetMode::Unmanaged, ssid: None, ip: None, signal: None, name: String::new() },
        storage: StorageStatus { free_mb: 0 },
        version: eink_core::VERSION.into(),
        uptime_s: 0,
        rss_kb: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_follows_the_place_of_the_frame() {
        let d: Design = serde_json::from_value(serde_json::json!({
            "id":"d","name":"x","version":2,"canvas":{"width":800,"height":480,"background":"#FFFFFF"},"elements":[
            {"id":"a","type":"widget_weather","x":0,"y":0,"width":9,"height":9,"rotation":0,"zIndex":1,"locked":false,
             "visible":true,"properties":{"usePlace":true,"latitude":1.0,"longitude":2.0}},
            {"id":"b","type":"widget_weather","x":0,"y":0,"width":9,"height":9,"rotation":0,"zIndex":2,"locked":false,
             "visible":true,"properties":{"latitude":1.0,"longitude":2.0}}
        ]}))
        .unwrap();
        let place = Place { name: "Musterstadt".into(), lat: 50.0, lon: 10.0 };
        let lat = |d: &Design, i: usize| d.elements[i].properties.get("latitude").and_then(|v| v.as_f64());
        let with = at_place(Arc::new(d.clone()), &Prefs { place: Some(place), ..Prefs::default() });
        assert_eq!((lat(&with, 0), lat(&with, 1)), (Some(50.0), Some(1.0)));
        let without = at_place(Arc::new(d), &Prefs::default());
        assert_eq!((lat(&without, 0), lat(&without, 1)), (None, Some(1.0)));
    }

    #[test]
    fn birthdays_come_from_the_list_of_this_frame() {
        let d: Design = serde_json::from_value(serde_json::json!({ "name": "", "version": 2, "elements": [
            { "id": "a", "type": "widget_birthdays", "x": 0, "y": 0, "width": 9, "height": 9, "properties": { "people": [1] } },
            { "id": "b", "type": "text", "x": 0, "y": 0, "width": 9, "height": 9, "properties": { "useBirthdays": true } },
            { "id": "c", "type": "text", "x": 0, "y": 0, "width": 9, "height": 9, "properties": {} },
        ] }))
        .unwrap();
        let people = serde_json::json!([{ "name": "Mia", "day": "05-03", "kind": "birthday" }]);
        let prefs = Prefs { people: serde_json::from_value(people.clone()).unwrap(), ..Prefs::default() };
        let list = |d: &Design| d.elements.iter().map(|e| e.properties.get("people").cloned()).collect::<Vec<_>>();
        assert_eq!(list(&at_place(Arc::new(d.clone()), &prefs)), [Some(people.clone()), Some(people), None]);
        // Ein mitgebrachtes `people` gilt nie.
        assert_eq!(list(&at_place(Arc::new(d), &Prefs::default())), [None, None, None]);
    }
}
