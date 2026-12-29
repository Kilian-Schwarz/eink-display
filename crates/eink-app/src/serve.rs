//! `eink serve`: Fäden starten, verbinden und ordentlich beenden.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use eink_core::ports::{DevicePort, DisplayPort, FrameDownload, HassEntity, LookupPort, PortError};
use eink_core::pickups::Pickup;
use eink_core::*;
use eink_sources::{HassDirectory, HttpFetcher, PlaceSearch};
use eink_web::{AppState, Config};
use serde_json::Value;

use eink_panel::Unknown;

use crate::backup::{Backups, Unmanaged};
use crate::engine::{lock, Core, Job, Msg, Shared};
use crate::engine::malen::base64;
use eink_core::malen::{Auftrag, Malstand};
use crate::line::{self, Answer, Ask, PanelJob};
use crate::own::Own;
use crate::oldport::{self, OLD_PORT};
use crate::panel::{self, NoPanel, PanelPort, PngFile};
use crate::update::{Updates, WithUpdates};
use crate::watchdog::{self, Beat};
use crate::peers::Sync;
use crate::zentrale::{self, Zentrale};

/// Längstes Bild (Farbe) samt Reserve; `TimeoutStopSec` liegt darüber.
const STOP_WAIT: Duration = Duration::from_secs(50);

/// Ein laufendes Farbbild, die Pause danach und das Testbild; die Oberfläche
/// wartet 90 s.
const ASK_WAIT: Duration = Duration::from_secs(88);

/// Untergrenze, damit ein Rechenfehler nie zur Dauerlast wird.
const MIN_SLEEP: Duration = Duration::from_millis(10);

/// So lange darf die Engine an einem Auftrag rechnen.
const ENGINE_BUSY: Duration = Duration::from_secs(180);
#[cfg(target_os = "linux")]
const DEVICE_BUSY: Duration = Duration::from_secs(180);

/// Was am Ende der Leitung hängt (`EINK_PANEL`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Hardware,
    Png(PathBuf),
    /// PNG, aber das Display gibt sich nicht zu erkennen: `png-wahl:` fragt
    /// einen Menschen, `png-stumm:` verhält sich wie das Farbdisplay.
    PngAsk(PathBuf, Unknown),
    None,
}

impl Output {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "" if cfg!(target_os = "linux") => Ok(Output::Hardware),
            "auto" | "hardware" => Ok(Output::Hardware),
            "" | "none" => Ok(Output::None),
            _ => match s.strip_prefix("png:") {
                Some(dir) if !dir.is_empty() => Ok(Output::Png(dir.into())),
                None if s.starts_with("png-wahl:") => Ok(Output::PngAsk(s["png-wahl:".len()..].into(), Unknown::Incomplete)),
                None if s.starts_with("png-stumm:") => Ok(Output::PngAsk(s["png-stumm:".len()..].into(), Unknown::NoAnswer)),
                _ => Err(format!("EINK_PANEL: \"{s}\" is unknown (auto, none, png:FOLDER)")),
            },
        }
    }
}

pub struct Options {
    pub data: PathBuf,
    pub port: u16,
    pub output: Output,
}

/// Zugang der übrigen Fäden zur Engine.
pub struct Handle {
    tx: Sender<Msg>,
    panel: Sender<PanelJob>,
    shared: Arc<Shared>,
    store: Store,
    clock: Arc<dyn Clock>,
    places: PlaceSearch,
    hass: HassDirectory,
    device: OnceLock<Arc<dyn DevicePort>>,
    /// Nur mit Geräteverwaltung, samt zuletzt gesetztem Namen und WLAN-Sparen.
    upkeep: OnceLock<Arc<dyn eink_core::ports::UpkeepPort>>,
    managed: OnceLock<(eink_device::Device, Mutex<(String, bool)>)>,
    hostname: String,
    own: Own,
    sync: OnceLock<Arc<Sync>>,
    /// Für den Anstoß, wenn das WLAN wieder da ist.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    zentrale: Arc<Zentrale>,
}

impl Handle {
    fn send(&self, m: Msg) {
        if m.urgent() {
            self.shared.waiting.fetch_add(1, Ordering::SeqCst);
        }
        // Nur beim Beenden ist die Engine schon weg.
        let _ = self.tx.send(m);
    }

    fn exists(&self, show: &Show) -> bool {
        match show {
            Show::Design { id } => self.store.design_exists(id),
            Show::Album { id } => {
                let id = if Memories::of(id).is_some() { ALBUM_ALL } else { id };
                !Catalog::album(&self.store, id).is_empty()
            }
            Show::Photo { name } => self.store.image_path(name).is_ok_and(|p| p.is_file()),
            Show::Playlist { id } => self.store.plan().0.playlists.iter().any(|p| &p.id == id),
        }
    }

    fn ask(&self, ask: Ask) -> Answer {
        let (tx, rx) = mpsc::channel();
        let _ = self.panel.send(PanelJob::Ask(ask, Some(tx)));
        let found = rx.recv_timeout(ASK_WAIT).map_err(|_| {
            PortError::new(503, "busy", say!(de: "Das Display ist noch beschäftigt. Versuch es gleich noch einmal.", en: "The display is still busy. Try again in a moment."))
        })??;
        // Die Engine erfährt es auch, aber wer jetzt nachsieht, soll es schon wissen.
        lock(&self.shared.view).found = found.clone();
        Ok(found)
    }
}

impl DisplayPort for Handle {
    fn found(&self) -> PanelFound {
        lock(&self.shared.view).found.clone()
    }

    fn detect(&self) -> Answer {
        self.ask(Ask::Detect)
    }

    fn choose(&self, display_type: &str) -> Answer {
        let model = panel::model(display_type)
            .ok_or_else(|| PortError::new(400, "invalid", say!(de: "Dieses Display kennt der Rahmen nicht.", en: "The frame doesn’t know this display.")))?;
        self.ask(Ask::Choose(panel::display_type(model)))
    }

    fn confirm(&self, ok: bool) -> Answer {
        self.ask(Ask::Confirm(ok))
    }
}

impl Engine for Handle {
    fn upkeep(&self) -> Option<Arc<dyn eink_core::ports::UpkeepPort>> {
        self.upkeep.get().cloned()
    }

    fn render(&self, req: RenderRequest, reply: Reply<RenderReply>) {
        self.send(Msg::Render(req, reply));
    }

    fn seconds(&self, wish: Option<SecondsWish>) -> Result<ClockTicks, PortError> {
        let (reply, rx) = Reply::channel();
        self.send(Msg::Seconds(wish, reply));
        rx.wait(Duration::from_secs(60)).ok_or_else(PortError::unavailable)?
    }

    fn malen(&self, auftrag: Option<Auftrag>, sitzung: Option<&str>) -> Result<Malstand, PortError> {
        let (now, brett) = (self.clock.mono(), &self.shared.malen);
        let mode = lock(&self.shared.view).status.panel.mode;
        let id = match auftrag {
            Some(Auftrag::Anfangen { auf }) => {
                let (reply, rx) = Reply::channel();
                self.send(Msg::MalenAnfang(auf, reply));
                return rx.wait(Duration::from_secs(60)).ok_or_else(PortError::unavailable)?;
            }
            Some(Auftrag::Schritte { sitzung, nr, schritte }) => {
                brett.innen().meine(&sitzung)?.schritte(nr, &schritte, now)?;
                let _ = self.panel.send(PanelJob::Weiter);
                self.send(Msg::Malen);
                sitzung
            }
            Some(Auftrag::Laden { sitzung }) => {
                let mut innen = brett.innen();
                let bild = innen.meine(&sitzung)?.laden();
                innen.gehoert(&sitzung, now);
                return Ok(Malstand { bild: Some(base64(&bild)), ..innen.stand(Some(&sitzung), mode, now) });
            }
            Some(Auftrag::Zeigen { sitzung }) => {
                brett.innen().zeigen(&sitzung, now)?;
                self.send(Msg::Malen);
                sitzung
            }
            Some(Auftrag::Ende { sitzung, behalten }) => {
                brett.innen().meine(&sitzung)?.ende = Some(behalten);
                self.send(Msg::Malen);
                // Das Ablegen dauert einen Augenblick, danach steht der Name des Fotos fest.
                for _ in 0..500 {
                    if brett.innen().sitzung.is_none() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                sitzung
            }
            None => sitzung.unwrap_or_default().to_string(),
        };
        let mut innen = brett.innen();
        innen.gehoert(&id, now);
        Ok(innen.stand(Some(&id), mode, now))
    }

    fn display_getauscht(&self, zurueck: bool) -> Result<(), PortError> {
        let (reply, rx) = Reply::channel();
        self.send(Msg::Getauscht { zurueck, reply });
        rx.wait(Duration::from_secs(60)).ok_or_else(PortError::unavailable)?
    }

    fn show_now(&self, ov: Option<Override>) -> ShowAck {
        if let Some(Override { show: OverrideShow::Show(s), .. }) = &ov {
            if !self.exists(s) {
                return ShowAck { accepted: false, starts_in_s: 0, takes_s: 0 };
            }
        }
        let (busy, free, takes_s) = {
            let v = lock(&self.shared.view);
            (v.status.panel.state == PanelState::Refreshing, v.manual_allowed, v.takes_s)
        };
        let left = free.saturating_sub(self.clock.mono()).as_secs_f32().ceil() as u32;
        // Nach einem laufenden Bild beginnt der Abstand von vorn.
        let starts_in_s = if busy { takes_s + 30 } else { left };
        match self.sync.get() {
            Some(s) => s.show(ov),
            None => self.send(Msg::Show(ov)),
        }
        ShowAck { accepted: true, starts_in_s, takes_s }
    }

    fn changed(&self, what: Change) {
        if let (Change::Settings | Change::All, Some((device, last))) = (&what, self.managed.get()) {
            let p = self.store.prefs();
            let mut last = lock(last);
            if last.0 != p.device_name && device.rename(&p.device_name).is_ok() {
                last.0 = p.device_name;
            }
            if last.1 != p.fast_wifi && device.set_fast_wifi(p.fast_wifi).is_ok() {
                last.1 = p.fast_wifi;
            }
        }
        // Sofort, sonst hielte die Liste ein altes Bild für das neue.
        if what == Change::Templates {
            if let Some(s) = self.sync.get() {
                s.changed();
            }
            return;
        }
        lock(&self.shared.thumbs).doubt_change(&what);
        // Zeitzone oder Uhrzeit können neu sein, danach richten sich die Hotspot-Zeiten.
        if let (Change::Settings | Change::All, Some(d)) = (&what, self.device.get()) {
            d.clock_changed();
        }
        self.send(Msg::Changed(what));
        if let Some(s) = self.sync.get() {
            s.changed();
        }
    }

    fn thumbs(&self, want: &[String]) -> BTreeMap<String, Thumb> {
        let (new, list) = {
            let mut t = lock(&self.shared.thumbs);
            (t.want(want), t.list())
        };
        if new {
            self.send(Msg::Wanted);
        }
        list
    }

    fn thumb(&self, page: &str) -> Option<(String, PathBuf)> {
        lock(&self.shared.thumbs).file(page)
    }

    fn status(&self) -> Status {
        let (mut s, full) = {
            let v = lock(&self.shared.view);
            (v.status.clone(), v.full_allowed)
        };
        let mono = self.clock.mono();
        s.panel.next_full_allowed_s = full.saturating_sub(mono).as_secs_f32().ceil() as u32;
        s.clock.synced = self.clock.synced();
        s.clock.time = self.clock.now();
        s.uptime_s = mono.as_secs();
        s.rss_kb = rss_kb();
        s.storage.free_mb = free_mb(self.store.dir());
        s.net = match self.device.get().map(|d| d.status()) {
            Some(Ok(n)) if n.mode != NetMode::Unmanaged => n,
            _ => NetStatus {
                mode: NetMode::Unmanaged,
                ssid: None,
                ip: local_ip(),
                signal: None,
                name: self.hostname.clone(),
            },
        };
        s
    }

    fn shown(&self) -> Option<Arc<Frame>> {
        lock(&self.shared.view).shown.clone()
    }

    fn shown_private(&self) -> bool {
        lock(&self.shared.view).private
    }
}

impl LookupPort for Handle {
    fn search_places(&self, query: &str) -> Vec<Value> {
        if self.own.offline() {
            return Vec::new();
        }
        self.places.search(query, &self.store.prefs().timezone)
    }

    fn widget_content(&self, kind: &str, properties: &Props) -> Option<String> {
        let (reply, rx) = Reply::channel();
        self.send(Msg::Text(kind.into(), properties.clone(), reply));
        rx.wait(Duration::from_secs(30)).flatten()
    }

    fn read_pickups(&self, file: &[u8]) -> Result<Vec<Pickup>, PortError> {
        let bad = |code, message: Say| PortError::new(400, code, message);
        if !self.clock.synced() {
            return Err(PortError::new(409, "no_clock", say!(de: "Der Rahmen kennt die Uhrzeit noch nicht. Versuch es gleich noch einmal.", en: "The frame doesn’t know the time yet. Try again in a moment.")));
        }
        let tz = crate::timezone(&self.store.prefs().timezone);
        match eink_sources::read_pickups(file, self.clock.now(), &tz) {
            Ok(all) if all.is_empty() => {
                Err(bad("no_dates", say!(de: "In dieser Datei steht kein Termin, der noch kommt. Lade beim Entsorger den neuen Kalender.", en: "This file has no upcoming dates. Download the new calendar from your waste collection service.")))
            }
            Ok(all) => Ok(all),
            Err(FetchError::TooLarge) => Err(PortError::new(413, "too_large", say!(de: "Die Datei ist zu groß für einen Müllkalender.", en: "The file is too large for a trash calendar."))),
            Err(_) => Err(bad("no_calendar", say!(de: "Das ist keine Kalenderdatei. Sie endet auf .ics. Lade sie beim Entsorger noch einmal herunter.", en: "That isn’t a calendar file. It ends in .ics. Download it again from your waste collection service."))),
        }
    }

    fn hass_entities(&self, kind: &str) -> Result<Vec<HassEntity>, PortError> {
        if self.own.offline() {
            return Err(crate::own::refused());
        }
        self.hass.list(kind)
    }

    fn frame(&self, mode: Option<PanelMode>) -> Result<FrameDownload, PortError> {
        let (reply, rx) = Reply::channel();
        self.send(Msg::Frame(mode, reply));
        rx.wait(Duration::from_secs(60)).ok_or_else(PortError::unavailable)
    }
}

/// Minute des Tages am Ort des Rahmens, solange die Zeit bekannt ist.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn wall(clock: &dyn Clock, store: &Store) -> Option<u16> {
    clock.synced().then(|| {
        let z = clock.now().to_zoned(crate::timezone(&store.prefs().timezone));
        z.hour() as u16 * 60 + z.minute() as u16
    })
}

/// Heißt im WLAN schon ein Rahmen so, bekommt dieser eine Nummer.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn free_name<'a>(own: &str, others: impl Iterator<Item = &'a str>) -> Option<String> {
    let taken: Vec<String> = others.map(str::to_lowercase).collect();
    let free = |n: &String| !taken.contains(&n.to_lowercase());
    if free(&own.to_string()) {
        return None;
    }
    (2..100).map(|i| format!("{own}-{i}")).find(free)
}

/// Wünsche der Einrichtung an das Display.
#[cfg(target_os = "linux")]
struct Host(Arc<Handle>);

#[cfg(target_os = "linux")]
impl eink_device::Host for Host {
    fn show(&self, mut screen: Screen) {
        // Nur nach der ersten Einrichtung: Da hat niemand den Namen gewählt.
        if let Screen::Connected { url_name, start: Some(_), .. } = &mut screen {
            let h = &self.0;
            let own = h.store.prefs().device_name;
            let others = h.sync.get().map(|s| eink_core::peer::Peers::search(&**s)).unwrap_or_default();
            if let Some(name) = free_name(&own, others.iter().map(|c| c.name.as_str())) {
                *url_name = url_name.replacen(&format!("//{}.", own.to_lowercase()), &format!("//{}.", name.to_lowercase()), 1);
                if let Err(e) = h.store.edit_prefs(|p| p.device_name = name) {
                    log::warn!("name: {e}");
                }
                Engine::changed(&**h, Change::Settings);
            }
        }
        self.0.send(Msg::Screen(Some(screen)));
    }
    fn resume_plan(&self) {
        self.0.send(Msg::Screen(None));
        if let Some(s) = self.0.sync.get() {
            s.contact();
        }
        self.0.zentrale.kick();
    }
    fn use_template(&self, name: &str) {
        let h = &self.0;
        if let Err(e) = crate::templates::activate(&h.store, name, h.clock.now()) {
            log::error!("template {name}: {e}");
        }
        Engine::changed(&**h, Change::All);
    }
}

/// Adresse der Schnittstelle, über die es ins Netz geht.
/// Es wird nichts gesendet.
pub(crate) fn local_ip() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip())
}

pub fn hostname() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: Puffer und Länge gehören zusammen, das letzte Byte bleibt 0.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) } == 0;
    let end = buf.iter().position(|&b| b == 0).unwrap_or(0);
    let name = if ok { String::from_utf8_lossy(&buf[..end]).into_owned() } else { String::new() };
    if name.is_empty() { "eink".into() } else { name }
}

pub(crate) fn free_mb(dir: &Path) -> u64 {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return 0 };
    // SAFETY: statvfs besteht nur aus Zahlen und wird vom Aufruf gefüllt.
    #[allow(clippy::unnecessary_cast)]
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut s) != 0 {
            return 0;
        }
        (s.f_bavail as u64).saturating_mul(s.f_frsize as u64) >> 20
    }
}

/// Belegter Arbeitsspeicher; außerhalb von Linux der Höchstwert.
pub fn rss_kb() -> u64 {
    if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
        let line = s.lines().find_map(|l| l.strip_prefix("VmRSS:"));
        return line
            .and_then(|l| l.trim().trim_end_matches("kB").trim().parse().ok())
            .unwrap_or(0);
    }
    // SAFETY: rusage besteht nur aus Zahlen und wird vom Aufruf gefüllt.
    let max = unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut u);
        u.ru_maxrss as u64
    };
    if cfg!(target_os = "macos") { max / 1024 } else { max }
}

/// Holt einen Stapel Quellen und meldet sich danach genau einmal.
fn fetch_loop(rx: Receiver<Vec<SourceKey>>, sync: Arc<Sync>, shared: Arc<Shared>, tx: Sender<Msg>) {
    while let Ok(keys) = rx.recv() {
        sync.fetch(&keys, |key, r| {
            let at = r.as_ref().ok().map(|f| f.fetched_at);
            lock(&shared.mailbox).push((key, r.map(|f| f.data), at));
        });
        if tx.send(Msg::Fetched).is_err() {
            return;
        }
    }
}

fn engine_loop(mut core: Core, rx: Receiver<Msg>, fetch: Sender<Vec<SourceKey>>, panel: Sender<PanelJob>, beat: Beat) {
    // Ein Kern: Wer zeichnet, lässt der Weboberfläche den Vortritt. Unter Linux
    // gilt der Wert nur für diesen Faden.
    #[cfg(target_os = "linux")]
    // SAFETY: reiner Systemaufruf ohne Zeiger.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
    let mut wakes = 0u64;
    loop {
        beat.busy(ENGINE_BUSY);
        let sleep = core.turn();
        for job in core.jobs.drain(..) {
            let _ = match job {
                Job::Fetch(keys) => fetch.send(keys).is_ok(),
                Job::Show { frame, how, manual } => {
                    panel.send(PanelJob::Show(frame, how, manual)).is_ok()
                }
                Job::Ticks(plan) => panel.send(PanelJob::Ticks(plan)).is_ok(),
                Job::Malen(brett) => panel.send(PanelJob::Malen(brett)).is_ok(),
                Job::Halt => panel.send(PanelJob::Halt).is_ok(),
                Job::Detect => panel.send(PanelJob::Ask(Ask::Detect, None)).is_ok(),
            };
        }
        if core.stopped() {
            break;
        }
        beat.idle();
        let m = rx.recv_timeout(sleep.max(MIN_SLEEP));
        beat.busy(ENGINE_BUSY);
        match m {
            Ok(m) => core.handle(m),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(m) = rx.try_recv() {
            core.handle(m);
        }
        wakes += 1;
        log::debug!("engine awake, wake-up {wakes}");
    }
    core.shutdown();
}

/// Bild ohne Display: sofort bereit, Typ aus den Einstellungen.
fn virtual_record(store: &Store, clock: &dyn Clock) -> PanelRecord {
    let kind = store.raw_settings().display_type;
    let kind = if panel::model(&kind).is_some() { kind } else { settings::DISPLAY_7IN5_V2.into() };
    let old = store.panel_record().filter(|r| r.display_type == kind);
    old.unwrap_or_else(|| PanelRecord {
        version: 1,
        gray4: (kind == settings::DISPLAY_7IN5_V2).then_some(Gray4Source::Registers),
        display_type: kind,
        source: PanelSource::Fixed,
        fingerprint: None,
        checked: clock.now(),
    })
}

fn virtual_loop(mut port: impl PanelPort, record: PanelRecord, rx: Receiver<PanelJob>, tx: Sender<Msg>, beat: Beat) {
    let ready = || Msg::Found { found: PanelFound::Ready(record.clone()), real: false };
    let _ = tx.send(ready());
    beat.idle();
    while let Ok(job) = rx.recv() {
        let m = match job {
            PanelJob::Show(f, how, manual) => Msg::PanelDone(port.show(&f, how, manual)),
            // Ohne echtes Display bietet die Engine keine Sekunden an.
            PanelJob::Ticks(_) | PanelJob::Halt | PanelJob::Weiter => continue,
            PanelJob::Malen(_) => Msg::MalenDone(Ok(())),
            PanelJob::Ask(_, reply) => {
                if let Some(reply) = reply {
                    let _ = reply.send(Ok(PanelFound::Ready(record.clone())));
                }
                ready()
            }
        };
        if tx.send(m).is_err() {
            return;
        }
    }
}

/// Verschiebt die Abruftermine je Gerät.
fn seed(name: &str) -> u64 {
    let id = std::fs::read_to_string("/etc/machine-id").unwrap_or_default();
    (id.trim().bytes().chain(name.bytes()))
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// SIGTERM und SIGINT kommen nur noch bei [`wait_for_stop`] an. Vor dem ersten
/// weiteren Faden aufrufen.
pub fn block_signals() -> libc::sigset_t {
    // SAFETY: sigset_t wird von sigemptyset gefüllt, alle Zeiger sind gültig.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    }
}

pub fn wait_for_stop(set: &libc::sigset_t) {
    let mut signal = 0;
    // SAFETY: `set` stammt aus block_signals.
    while unsafe { libc::sigwait(set, &mut signal) } != 0 {}
}

pub fn run(mut o: Options) -> Result<(), String> {
    let signals = block_signals();
    let mut config = Config { port: o.port, ..Config::from_env() };
    if config.manage_device {
        eink_device::apply_pending_reset(&o.data).map_err(|e| e.to_string())?;
    }
    if crate::backup::apply_pending_restore(&o.data).map_err(|e| format!("restoring the backup: {e}"))? {
        log::info!("backup restored");
    }
    let store = Store::open(&o.data).map_err(|e| format!("{}: {e:?}", o.data.display()))?;
    crate::logbook::attach(&store);
    if let Err(e) = store.mark_new_frame() {
        log::warn!("included pictures not scheduled: {e:?}");
    }
    for p in store.problems() {
        log::warn!("{}", p.en);
    }
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let hostname = hostname();
    let bind = |port: u16| {
        std::net::TcpListener::bind(("0.0.0.0", port)).map_err(|e| format!("Port {port}: {e}"))
    };
    let listener = match bind(o.port) {
        // Port 80 belegt oder verboten: lieber mit Portangabe als gar nicht.
        Err(e) if o.port == 80 => {
            log::error!("{e}, staying on port {OLD_PORT}");
            o.port = OLD_PORT;
            config.port = OLD_PORT;
            bind(OLD_PORT)?
        }
        l => l?,
    };
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;

    let own = Own::pending();
    let core = Core::new(store.clone(), clock.clone(), seed(&hostname)).with_own(own.clone());
    let shared = core.shared();
    let (tx, rx) = mpsc::channel();
    let (fetch_tx, fetch_rx) = mpsc::channel();
    let (panel_tx, panel_rx) = mpsc::channel();
    let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
        thread::Builder::new().name(name.into()).spawn(f).map_err(|e| e.to_string())
    };

    let (beat_panel, beat_engine) = (Beat::new("panel"), Beat::new("engine"));
    let had_display = store.panel_record().is_some();
    let (s, c, t, b) = (store.clone(), clock.clone(), tx.clone(), beat_panel.clone());
    match &o.output {
        #[cfg(target_os = "linux")]
        Output::Hardware => {
            spawn("panel", Box::new(move || line::run(line::Hardware, s, c, panel_rx, t, b)))?;
        }
        #[cfg(not(target_os = "linux"))]
        Output::Hardware => return Err("A real display only works on Linux.".into()),
        Output::PngAsk(dir, why) => {
            let bench = line::PngBench(dir.clone(), *why);
            spawn("panel", Box::new(move || line::run(bench, s, c, panel_rx, t, b)))?;
        }
        Output::Png(dir) => {
            let r = virtual_record(&s, &*c);
            let model = panel::model(&r.display_type).ok_or("unknown display")?;
            let port = PngFile::new(dir, model).map_err(|e| format!("{}: {e}", dir.display()))?;
            spawn("panel", Box::new(move || virtual_loop(port, r, panel_rx, t, b)))?;
        }
        Output::None => {
            let r = virtual_record(&s, &*c);
            let model = panel::model(&r.display_type).ok_or("unknown display")?;
            spawn("panel", Box::new(move || virtual_loop(NoPanel(model), r, panel_rx, t, b)))?;
        }
    }
    let fetcher = Box::new(HttpFetcher::new(store.clone()));
    let sync = Sync::new(store.clone(), clock.clone(), tx.clone(), shared.clone(), fetcher, o.port, seed(&hostname), own.clone());
    let partner = sync.partner();
    let (s, sh, t) = (sync.clone(), shared.clone(), tx.clone());
    spawn("fetch", Box::new(move || fetch_loop(fetch_rx, s, sh, t)))?;
    let (p, b) = (panel_tx.clone(), beat_engine.clone());
    let engine = spawn("engine", Box::new(move || engine_loop(core, rx, fetch_tx, p, b)))?;

    let zentrale = Zentrale::new(&o.data, zentrale::beat(&std::env::var("EINK_ZENTRALE_TAKT").unwrap_or_default()));
    let handle = Arc::new(Handle {
        tx,
        panel: panel_tx,
        shared,
        store: store.clone(),
        clock: clock.clone(),
        places: PlaceSearch::new(),
        hass: HassDirectory::new(store.clone()),
        device: OnceLock::new(),
        managed: OnceLock::new(),
        upkeep: OnceLock::new(),
        hostname: hostname.clone(),
        own: own.clone(),
        sync: OnceLock::new(),
        zentrale: zentrale.clone(),
    });
    let _ = handle.sync.set(sync.clone());
    let updates = std::env::var_os("EINK_ROOT").map(|_| Updates::system(store.clone(), clock.clone(), seed(&hostname), own.clone()));
    if let Some(u) = updates.clone() {
        spawn("update", Box::new(move || u.run()))?;
    }
    let beat_device = Beat::new("device");
    let device = device(&o, &config, &store, &handle, hostname, beat_device.clone())?;
    let device: Arc<dyn DevicePort> = Arc::new(WithUpdates { device, updates });
    let _ = handle.device.set(device.clone());
    own.set(device.clone());
    // Bis hierher hat niemand etwas abgerufen, jetzt darf es losgehen.
    handle.send(Msg::Wanted);
    sync.contact();
    let h = handle.clone();
    let (upkeep, worker) =
        crate::upkeep::Upkeep::new(store.clone(), clock.clone(), own.clone(), Box::new(move || h.changed(Change::Photos)));
    let _ = handle.upkeep.set(Arc::new(upkeep));
    spawn("pflege", Box::new(move || worker.run()))?;

    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let hotspot_ip = config.hotspot_ip;
    let named = sync.clone();
    let state = AppState {
        store,
        engine: handle.clone(),
        clock,
        config: Arc::new(config),
        device,
        lookup: handle.clone(),
        display: handle.clone(),
        remote: Arc::new(crate::own::Remote { inner: remote(), own }),
        zentrale: zentrale.clone(),
        peers: sync,
    };
    let web = spawn("web", Box::new(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(8)
            .build();
        let served = rt.and_then(|rt| {
            rt.block_on(async {
                let listener = tokio::net::TcpListener::from_std(listener)?;
                let stop = async { drop(stop_rx.await) };
                let router = eink_web::router(state);
                tokio::spawn(zentrale.run(router.clone(), partner));
                eink_web::serve(listener, router, stop).await
            })
        });
        if let Err(e) = served {
            log::error!("web interface: {e}");
            std::process::exit(1);
        }
    }))?;
    log::info!("eink {} on port {}, data in {}", eink_core::VERSION, o.port, o.data.display());

    if o.port == 80 && oldport::enabled(&std::env::var("EINK_OLD_PORT").unwrap_or_default()) {
        match bind(OLD_PORT) {
            Ok(l) => drop(spawn("umleitung", Box::new(move || oldport::run(l)))?),
            Err(e) => log::warn!("old address not available, {e}"),
        }
    }
    if crate::update::root().join("pending").exists() {
        let (h, port, beats) = (handle.clone(), o.port, [beat_engine.clone(), beat_panel.clone()]);
        spawn("gesund", Box::new(move || confirm_later(&h, port, &beats, had_display)))?;
    }
    if o.port == 80 && crate::homename::enabled(&std::env::var("EINK_HOME_NAME").unwrap_or_default()) {
        let device = handle.device.get().cloned();
        let hotspot = move || device.as_ref().is_some_and(|d| d.hotspot_active()).then_some(hotspot_ip);
        spawn("heimname", Box::new(move || crate::homename::run(move || hotspot().or_else(local_ip), move |own| named.set_own_host(own))))?;
    }
    let port = o.port;
    spawn("leben", Box::new(move || watchdog::run(vec![beat_engine, beat_panel, beat_device], || health(port))))?;
    wait_for_stop(&signals);
    log::info!("stopping, a picture in progress will be finished");
    let _ = stop_tx.send(());
    handle.send(Msg::Stop);
    let end = Instant::now() + STOP_WAIT;
    while !engine.is_finished() && Instant::now() < end {
        thread::sleep(Duration::from_millis(50));
    }
    // Offene Browser-Verbindungen halten das Ende nicht auf.
    drop(web);
    if let Some(u) = handle.upkeep.get() {
        u.energy_stop();
    }
    handle.store.flush_diary();
    Ok(())
}

fn backups(o: &Options) -> Backups {
    Backups::new(&o.data, Arc::new(crate::update::restart_soon))
}

/// Antwortet die Weboberfläche auf diesem Rechner?
pub fn health(port: u16) -> Result<(), String> {
    use std::io::{Read, Write};
    let go = || -> std::io::Result<String> {
        let to = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let mut s = std::net::TcpStream::connect_timeout(&to, Duration::from_secs(5))?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        write!(s, "GET /health HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n")?;
        let mut b = String::new();
        s.take(4096).read_to_string(&mut b)?;
        Ok(b)
    };
    match go() {
        Ok(r) if r.starts_with("HTTP/1.1 200") => Ok(()),
        Ok(r) => Err(r.lines().next().unwrap_or("no answer").into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Meldet eine frisch eingespielte Version gesund, sobald nach einer Minute
/// alles arbeitet. Der langsame Pi bekommt mehrere Versuche; danach nimmt
/// `eink-launch` sie zurück. Internet ist nie Bedingung.
fn confirm_later(handle: &Handle, port: u16, beats: &[Beat], had_display: bool) {
    let begin = Instant::now();
    thread::sleep(Duration::from_secs(60));
    loop {
        match works(handle, port, beats, had_display).and_then(|()| crate::update::confirm_healthy().map_err(|e| e.to_string())) {
            Ok(()) => return log::info!("new version confirmed"),
            Err(e) => log::warn!("new version not confirmed yet: {e}"),
        }
        if begin.elapsed() > Duration::from_secs(220) {
            return log::error!("new version is not working");
        }
        thread::sleep(Duration::from_secs(10));
    }
}

fn works(handle: &Handle, port: u16, beats: &[Beat], had_display: bool) -> Result<(), String> {
    health(port)?;
    handle.frame(None).map_err(|e| e.to_string())?;
    if let Some(b) = beats.iter().find(|b| !b.proven()) {
        return Err(format!("{} has not done anything yet or is stuck", b.name()));
    }
    // Das Display darf nicht schlechter erkannt werden als vorher.
    let found = lock(&handle.shared.view).found.clone();
    match found {
        PanelFound::NoHardware | PanelFound::Unsupported { .. } | PanelFound::Checking if had_display => {
            Err("the display is no longer detected".into())
        }
        _ => Ok(()),
    }
}

/// Auch ohne `EINK_MANAGE_DEVICE`: Ein von Hand eingerichtetes VPN soll
/// erkannt werden und den Schutz ohne Passwort auslösen.
fn remote() -> Arc<dyn eink_core::RemotePort> {
    let runtime = std::env::var_os("RUNTIME_DIRECTORY").map_or_else(|| "/run/eink".into(), PathBuf::from);
    Arc::new(eink_device::Remote::system(&runtime))
}

#[cfg(target_os = "linux")]
fn device(o: &Options, config: &Config, store: &Store, handle: &Arc<Handle>, hostname: String, beat: Beat) -> Result<Arc<dyn DevicePort>, String> {
    use eink_device::{Device, Identity, LinuxSystem, NmCli};
    if !config.manage_device {
        return Ok(Arc::new(Unmanaged(backups(o))));
    }
    let text = |e: std::io::Error| format!("device management: {e}");
    let mut identity = Identity::load(&o.data, eink_device::identity::serial().as_deref()).map_err(text)?;
    let rescue = identity.note_start(&eink_device::identity::boot_id());
    let runtime = std::env::var_os("RUNTIME_DIRECTORY").map_or_else(|| "/run/eink".into(), PathBuf::from);
    let net = NmCli::new("wlan0", &runtime).map_err(text)?;
    let (clock, zone) = (handle.clock.clone(), store.clone());
    let (device, mut runner) = Device::new(
        Box::new(net),
        Box::new(LinuxSystem::new(&o.data, None)),
        Arc::new(Host(handle.clone())),
        Some(Arc::new(backups(o))),
        identity,
        eink_device::Options {
            version: eink_core::VERSION.into(),
            port: o.port,
            ready: store.auth_hash().is_some() || !config.admin_password.is_empty(),
            rescue,
            hostname,
            grace: Duration::from_secs(3),
            wall: Arc::new(move || wall(&*clock, &zone)),
        },
    );
    runner.beat = Box::new(move |works| if works { beat.busy(DEVICE_BUSY) } else { beat.idle() });
    runner.spawn().map_err(text)?;
    let p = store.prefs();
    let _ = handle.managed.set((device.clone(), Mutex::new((p.device_name, p.fast_wifi))));
    Ok(Arc::new(device))
}

#[cfg(not(target_os = "linux"))]
fn device(o: &Options, _: &Config, _: &Store, _: &Arc<Handle>, _: String, _: Beat) -> Result<Arc<dyn DevicePort>, String> {
    Ok(Arc::new(Unmanaged(backups(o))))
}
