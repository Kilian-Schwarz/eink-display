//! Gleichlauf: verbindet `eink-sync` mit Ablage, Engine, Netz und Quellen.
//!
//! Der Faden `sync` lebt nur, solange ein Rahmen gekoppelt ist oder ein Code
//! auf dem Display steht.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, UdpSocket};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use eink_core::*;
use eink_sync::{Finder, Host, LinkError, Node, PeerLink};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::engine::{lock, Msg, Shared};
use crate::own::Own;

/// So frisch müssen Daten sein, damit sie für beide Rahmen genügen.
const OWN_FRESH: SignedDuration = SignedDuration::from_secs(30);
const PEER_FRESH: SignedDuration = SignedDuration::from_secs(45);
/// "Jetzt anzeigen" vom anderen Rahmen gilt so lange als Handgriff.
const MANUAL: SignedDuration = SignedDuration::from_secs(600);
const MAX_REPLY: u64 = 4 << 20;
const BACKUP: &str = "before-sync.tar";

/// Befehl "Jetzt anzeigen", wie er in `state.json` steht.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Over {
    over: Option<Override>,
    #[serde(default)]
    set_at: Option<Timestamp>,
}

/// Ein Abruf für alle: Eigene Seiten und der Partner teilen sich Ergebnisse,
/// zwei Anfragen zugleich lösen nur einen Abruf aus.
struct Hub {
    fetcher: Mutex<Box<dyn Fetcher>>,
    recent: Mutex<HashMap<SourceKey, Fetched>>,
    own: Own,
}

impl Hub {
    fn get(&self, key: &SourceKey, fresh_since: Timestamp, clock: &dyn Clock) -> Result<Fetched, FetchError> {
        if self.own.offline() && *key != SourceKey::System {
            return Err(FetchError::Offline);
        }
        let ready = || lock(&self.recent).get(key).filter(|f| f.fetched_at >= fresh_since).cloned();
        if let Some(f) = ready() {
            return Ok(f);
        }
        let mut fetcher = lock(&self.fetcher);
        if let Some(f) = ready() {
            return Ok(f);
        }
        let data = fetcher.fetch(key, clock.now())?;
        let f = Fetched { data, fetched_at: clock.now(), failing_since: None, error: None };
        let mut recent = lock(&self.recent);
        let old = clock.now() - SignedDuration::from_mins(5);
        recent.retain(|_, f| f.fetched_at > old);
        recent.insert(key.clone(), f.clone());
        Ok(f)
    }
}

struct AppHost {
    store: Store,
    clock: Arc<dyn Clock>,
    tx: Sender<Msg>,
    shared: Arc<Shared>,
    id: DeviceId,
    port: u16,
    over: Mutex<Over>,
    hub: Hub,
    /// Zugang zu Home Assistant kommt aus der Umgebung und gilt nur hier.
    own_hass: bool,
    owner: OnceLock<Weak<Sync>>,
}

pub struct Sync {
    host: Arc<AppHost>,
    node: OnceLock<Node>,
    thread: Mutex<Thread>,
    signal: Condvar,
    found: Mutex<Vec<String>>,
    seed: u64,
}

#[derive(Default)]
struct Thread {
    running: bool,
    asked: bool,
    /// Abgeschlossene Durchgänge.
    rounds: u64,
    seed: Option<u64>,
}

impl Sync {
    /// Vor der Weboberfläche aufrufen: holt Unterbrochenes nach. `seed`:
    /// Versatz der Abrufe ohne Partner.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        store: Store,
        clock: Arc<dyn Clock>,
        tx: Sender<Msg>,
        shared: Arc<Shared>,
        fetcher: Box<dyn Fetcher>,
        port: u16,
        seed: u64,
        own: Own,
    ) -> Arc<Sync> {
        let state = store.state();
        let set = |name| std::env::var_os(name).is_some_and(|v: std::ffi::OsString| !v.is_empty());
        let host = Arc::new(AppHost {
            id: own_id(&store),
            over: Mutex::new(Over { over: state.over, set_at: state.over_set_at }),
            hub: Hub { fetcher: Mutex::new(fetcher), recent: Mutex::default(), own },
            own_hass: set("EINK_HASS_URL") && set("EINK_HASS_TOKEN"),
            owner: OnceLock::new(),
            store,
            clock,
            tx,
            shared,
            port,
        });
        let sync = Arc::new(Sync {
            host: host.clone(),
            node: OnceLock::new(),
            thread: Mutex::default(),
            signal: Condvar::new(),
            found: Mutex::default(),
            seed,
        });
        let _ = host.owner.set(Arc::downgrade(&sync));
        let _ = sync.node.set(Node::new(host));
        if sync.node().coupled() {
            sync.wake();
        }
        sync
    }

    fn own(&self) -> &Own {
        &self.host.hub.own
    }

    fn node(&self) -> &Node {
        self.node.get().expect("wird in new gesetzt")
    }

    /// Weckt den Faden oder startet ihn.
    fn wake(self: &Arc<Self>) {
        // `contact` holt es nach, sobald der Rahmen wieder im WLAN ist.
        if self.own().offline() {
            return;
        }
        let mut t = lock(&self.thread);
        t.asked = true;
        if t.running {
            self.signal.notify_all();
            return;
        }
        let me = self.clone();
        t.running = std::thread::Builder::new()
            .name("sync".into())
            .spawn(move || me.run())
            .map_err(|e| log::error!("Gleichlauf: {e}"))
            .is_ok();
    }

    fn run(self: Arc<Self>) {
        let (mut link, mut finder) = (HttpLink::new(), Network);
        // `wake` aus `Node::new` kommt, bevor der Knoten steht.
        while self.node.get().is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
        loop {
            if self.own().offline() {
                let mut t = lock(&self.thread);
                t.running = false;
                self.signal.notify_all();
                return;
            }
            lock(&self.thread).asked = false;
            let sleep = self.node().work(&mut link, &mut finder);
            self.follow_seed();
            let mut t = lock(&self.thread);
            t.rounds += 1;
            self.signal.notify_all();
            let Some(sleep) = sleep else {
                if t.asked {
                    continue;
                }
                t.running = false;
                return;
            };
            if !t.asked {
                let sleep = sleep.max(Duration::from_millis(10));
                drop(self.signal.wait_timeout_while(t, sleep, |t| !t.asked));
            }
        }
    }

    /// Gekoppelte Rahmen holen ihre Daten zur selben Zeit.
    fn follow_seed(&self) {
        let shared = self.node().smallest().and_then(|id| u64::from_str_radix(&id, 16).ok());
        let mut t = lock(&self.thread);
        if t.seed != shared {
            t.seed = shared;
            let _ = self.host.tx.send(Msg::Seed(shared.unwrap_or(self.seed)));
        }
    }

    /// "Jetzt anzeigen" an diesem Rahmen.
    pub fn show(&self, ov: Option<Override>) {
        let over = Over { over: ov, set_at: Some(self.host.clock.now()) };
        self.host.set_over(over, true);
        self.node().local_change(true);
    }

    /// Netz ist wieder da: sofort abgleichen statt nach der Wartezeit.
    pub fn contact(&self) {
        if self.node().coupled() {
            self.node().contact();
        }
    }

    pub fn changed(&self) {
        self.node().local_change(false);
    }

    /// Holt Quellen: beim Partner mit der kleineren Kennung, sonst selbst.
    pub fn fetch(&self, keys: &[SourceKey], mut done: impl FnMut(SourceKey, Result<Fetched, FetchError>)) {
        let clock = &*self.host.clock;
        let shared = if !self.own().offline() && self.node().smallest().is_some_and(|id| id < self.host.id) {
            self.node().ask_sources(keys, clock.now() - PEER_FRESH, &mut HttpLink::new())
        } else {
            Vec::new()
        };
        for key in keys {
            let theirs = shared.iter().find(|(k, f)| k == key && f.error.is_none());
            let r = match theirs {
                Some((_, f)) => Ok(f.clone()),
                None => self.host.hub.get(key, clock.now() - OWN_FRESH, clock),
            };
            done(key.clone(), r);
        }
    }
}

impl AppHost {
    /// Reihenfolge am Kanal und im Spiegel ist dieselbe.
    fn set_over(&self, new: Over, manual: bool) {
        let mut over = lock(&self.over);
        *over = new.clone();
        if manual {
            self.shared.waiting.fetch_add(1, Ordering::SeqCst);
        }
        let _ = self.tx.send(Msg::Over { over: new.over, set_at: new.set_at, manual });
    }

    fn put_over(&self, p: &Put) -> Result<Option<Doc>, StoreError> {
        let doc = p.doc.as_ref().ok_or(StoreError::BadName)?;
        let new = Over::deserialize(doc).map_err(|e| StoreError::Io(e.to_string()))?;
        let own = json!(new);
        let now = lock(&self.over).clone();
        if p.was.as_ref().is_some_and(|w| *w != Some(json!(now))) {
            return Err(StoreError::Conflict);
        }
        if new != now {
            let manual = new.set_at.is_none_or(|t| self.clock.now().duration_since(t) <= MANUAL);
            self.set_over(new, manual);
        }
        Ok(Some(own))
    }

    fn dir(&self) -> PathBuf {
        self.store.dir().join("cache/sync")
    }
}

/// Dieselbe Quelle, aber ohne Zugriff auf das Heimnetz.
fn outside(key: &SourceKey) -> SourceKey {
    let far = |url: &str| if url.trim().ends_with(VON_UNTERWEGS) { url.into() } else { format!("{}{VON_UNTERWEGS}", url.trim()) };
    match key {
        SourceKey::Calendar { url } => SourceKey::Calendar { url: far(url) },
        SourceKey::News { url } => SourceKey::News { url: far(url) },
        SourceKey::Json { url } => SourceKey::Json { url: far(url) },
        k => k.clone(),
    }
}

fn no_hass() -> Doc {
    json!(HassConfig::default())
}

impl Host for AppHost {
    fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }

    fn card(&self) -> FrameCard {
        let prefs = self.store.prefs();
        let kind = self
            .store
            .panel_record()
            .map_or_else(|| self.store.settings().display_type, |r| r.display_type);
        let display = DisplayProfile::get(&kind);
        let (mode, takes_s) = {
            let v = lock(&self.shared.view);
            (v.status.panel.mode, v.takes_s)
        };
        // Vor der Erkennung steht der Modus noch auf der Vorgabe.
        let mode = if display.base_mode() == PanelMode::Color6 { PanelMode::Color6 } else { mode };
        let name: String = prefs.device_name.chars().filter(|c| !c.is_control()).take(60).collect();
        let addr = std::env::var("EINK_PEER_ADDR").ok().filter(|a| !a.is_empty()).or_else(|| {
            crate::serve::local_ip().map(|ip| SocketAddr::new(ip, self.port).to_string())
        });
        FrameCard {
            id: self.id.clone(),
            name: if name.trim().is_empty() { "E-Ink Display".into() } else { name },
            panel: PanelInfo {
                model: display.kind.into(),
                width: display.width,
                height: display.height,
                mode,
                rotate180: prefs.rotate180,
                live: mode != PanelMode::Color6,
                takes_s,
            },
            addr: addr.unwrap_or_default(),
            version: env!("CARGO_PKG_VERSION").into(),
            paired: false,
        }
    }

    fn lang(&self) -> Lang {
        self.store.settings().lang()
    }

    // "Ein Foto" und "Datum" gehen so an den Partner; dessen Oberfläche übersetzt sie beim Lesen.
    fn showing(&self) -> Option<String> {
        let page = lock(&self.shared.view).status.shown.as_ref()?.page.clone();
        Some(match page {
            Target::Design(id) => self.store.design(&id).ok()?.name.clone(),
            Target::Photo(name) => {
                let extra = self.store.photos().photos.remove(&name).unwrap_or_default();
                let names = [extra.title, extra.caption];
                names.into_iter().find(|n| !n.is_empty()).unwrap_or_else(|| "Ein Foto".into())
            }
            Target::Builtin => "Datum".into(),
        })
    }

    fn quiet(&self) -> bool {
        let s = self.store.settings();
        let now = self.clock.now().to_zoned(crate::timezone(&self.store.prefs().timezone));
        !s.sleep_start.is_empty() && eink_schedule::in_quiet(&s.sleep_start, &s.sleep_end, &now)
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(self.store.settings().refresh_interval.clamp(60, 86_400) as u64)
    }

    fn items(&self) -> Result<BTreeMap<ItemKey, Local>, StoreError> {
        let mut items = self.store.sync_items()?;
        if self.own_hass {
            items.insert("hass".into(), Local { doc: no_hass(), blob: None, doubt: true });
        }
        let over = json!(*lock(&self.over));
        items.insert("override".into(), Local { doc: over, blob: None, doubt: false });
        Ok(items)
    }

    fn apply(&self, puts: &[Put]) -> Vec<Result<Option<Doc>, StoreError>> {
        let own = |p: &Put| p.key == "override" || (p.key == "hass" && self.own_hass);
        // Dieselbe Prüfung wie beim Hochladen. Ohne Datei liegt die Schrift schon da.
        let broken: Vec<bool> = puts
            .iter()
            .map(|p| {
                let blob = p.blob.as_deref().filter(|_| p.key.starts_with("font/")).and_then(|b| std::fs::read(b).ok());
                blob.is_some_and(|b| eink_render::check_font(Arc::new(b)).is_err())
            })
            .collect();
        let rest: Vec<Put> = puts.iter().zip(&broken).filter(|(p, broken)| !own(p) && !**broken).map(|(p, _)| p.clone()).collect();
        let mut done = self.store.sync_apply(&rest).into_iter();
        puts.iter()
            .zip(&broken)
            .map(|(p, broken)| match p.key.as_str() {
                _ if *broken => Err(StoreError::BadName),
                "override" => self.put_over(p),
                _ if own(p) => Ok(Some(no_hass())),
                _ => done.next().unwrap_or(Err(StoreError::NotFound)),
            })
            .collect()
    }

    fn changed(&self, keys: &[ItemKey]) {
        let mut what: Vec<Change> = Vec::new();
        for key in keys {
            let c = match key.split_once('/') {
                Some(("design", id)) => Change::Design(id.into()),
                Some(("font", _)) => Change::All,
                Some(("template", _)) => continue,
                Some(_) => Change::Photos,
                None => match key.as_str() {
                    "override" => continue,
                    "settings" => Change::Settings,
                    "hass" => Change::Hass,
                    _ => Change::Plan,
                },
            };
            if !what.contains(&c) {
                what.push(c);
            }
        }
        for c in if what.len() > 3 { vec![Change::All] } else { what } {
            lock(&self.shared.thumbs).doubt_change(&c);
            let _ = self.tx.send(Msg::Changed(c));
        }
    }

    fn load(&self) -> Option<Vec<u8>> {
        self.store.sync_file()
    }

    fn save(&self, bytes: &[u8]) -> Result<(), StoreError> {
        self.store.set_sync_file(Some(bytes))
    }

    fn journal(&self) -> Option<Vec<u8>> {
        std::fs::read(self.dir().join("apply.json")).ok()
    }

    fn set_journal(&self, bytes: Option<&[u8]>) -> Result<(), StoreError> {
        let path = self.dir().join("apply.json");
        match bytes {
            Some(b) => {
                std::fs::create_dir_all(self.dir())?;
                Ok(write_private(&path, &mut &b[..])?)
            }
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
        }
    }

    fn part_dir(&self) -> PathBuf {
        self.dir()
    }

    fn free_bytes(&self) -> u64 {
        eink_device::update::free_bytes(self.store.dir()).unwrap_or(0)
    }

    fn rollback(&self) -> Option<String> {
        // Legt `eink-launch` an, wenn es eine Version zurücknimmt.
        let path = self.store.dir().join("after-update/for");
        let at = std::fs::metadata(&path).ok()?.modified().ok()?;
        let at = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
        Some(format!("{} {at}", std::fs::read_to_string(&path).ok()?.trim()))
    }

    fn backup_bytes(&self) -> u64 {
        let dirs = ["designs", "uploaded_images", "fonts", "trash"];
        dirs.iter().map(|d| size(&self.store.dir().join(d), 4)).sum::<u64>() + (4 << 20)
    }

    fn backup(&self) -> Result<(), StoreError> {
        let mut tar = crate::backup::backup_stream(self.store.dir())?;
        Ok(write_private(&self.store.dir().join(BACKUP), &mut *tar)?)
    }

    fn paired(&self) {
        if self.store.prefs().timezone.is_empty() {
            let tz = crate::timezone("");
            let name = tz.iana_name().unwrap_or("Europe/Berlin").to_string();
            if let Err(e) = self.store.edit_prefs(|p| p.timezone = name) {
                log::warn!("Zeitzone: {e}");
            }
        }
    }

    fn show_code(&self, code: Option<(&str, &str)>) {
        // Ist das Display ein Ordner (Tests), liegt der Code dort auch als Text.
        if let Some(dir) = std::env::var("EINK_PANEL").ok().as_deref().and_then(|p| p.strip_prefix("png:")) {
            let _ = std::fs::write(Path::new(dir).join("code.txt"), code.map_or("", |c| c.0));
        }
        let screen = code.map(|(code, name)| Screen::Notice {
            title: code.into(),
            lines: vec![
                eink_core::say!(de: "„{name}“ möchte sich mit diesem Rahmen verbinden.", en: "“{name}” wants to connect to this frame."),
                eink_core::say!(de: "Gib den Code an „{name}“ ein. Er gilt 10 Minuten.", en: "Enter the code on “{name}”. It is valid for 10 minutes."),
                eink_core::say!(de: "Wolltest du das nicht? Dann musst du nichts tun.", en: "Didn’t want this? Then there is nothing to do."),
            ],
            qr: None,
        });
        let _ = self.tx.send(Msg::Screen(screen));
    }

    fn sources(&self, keys: &[SourceKey], fresh_since: Timestamp) -> Vec<(SourceKey, Fetched)> {
        // Der andere wartet 25 s; was bis dahin fehlt, holt er selbst.
        let end = Instant::now() + Duration::from_secs(20);
        let mut out = Vec::new();
        // Nur, was eigene Seiten zeigen: Der Partner nennt keine Adressen.
        let own: HashSet<SourceKey> = self
            .store
            .designs()
            .into_iter()
            .filter_map(|d| self.store.design(&d.id).ok())
            .flat_map(|d| eink_render::sources_of(&Page::Design(d), &self.store))
            .collect();
        for key in keys.iter().filter(|k| **k != SourceKey::System && own.contains(k)) {
            if Instant::now() > end {
                break;
            }
            // Seiten kommen auch vom Partner. Darum gilt für seine Fragen dieselbe
            // Regel wie für unterwegs Eingetragenes: nichts aus dem Heimnetz. Das
            // holt er sich selbst.
            if let Ok(f) = self.hub.get(&outside(key), fresh_since, &*self.clock) {
                out.push((key.clone(), f));
            }
        }
        out
    }

    fn wake(&self) {
        if let Some(s) = self.owner.get().and_then(Weak::upgrade) {
            s.wake();
        }
    }
}

impl Peers for Sync {
    fn hello(&self) -> FrameCard {
        FrameCard { addr: String::new(), ..self.host.card() }
    }

    fn frames(&self, ask: bool) -> Frames {
        if ask && self.node().coupled() {
            let before = lock(&self.thread).rounds;
            self.node().contact();
            let t = lock(&self.thread);
            // Der laufende Durchgang zählt nicht, er begann vorher.
            drop(self.signal.wait_timeout_while(t, Duration::from_secs(5), |t| t.running && t.rounds < before + 1));
        }
        self.node().frames()
    }

    fn search(&self) -> Vec<FrameCard> {
        if self.own().offline() {
            return Vec::new();
        }
        let cards = self.node().search(&mut HttpLink::new(), &mut Network);
        *lock(&self.found) = cards.iter().map(|c| c.addr.clone()).collect();
        cards
    }

    fn pair(&self, addr: &str) -> Result<Pairing, PeerError> {
        let typed = !lock(&self.found).iter().any(|a| a == addr);
        self.node().pair(addr, typed, &mut HttpLink::new())
    }

    fn pair_code(&self, code: &str) -> Result<Pairing, PeerError> {
        self.node().pair_code(code, &mut HttpLink::new())
    }

    fn pair_keep(&self, keep: Keep) -> Result<Pairing, PeerError> {
        self.node().pair_keep(keep, &mut HttpLink::new())
    }

    fn pair_cancel(&self) {
        self.node().pair_cancel(&mut HttpLink::new());
    }

    fn allow(&self, on: bool) -> u32 {
        self.node().allow(on)
    }

    fn renew(&self) {
        self.node().renew();
    }

    fn unpair(&self, id: &str) -> Result<(), PeerError> {
        if self.node().unpair(id, &mut HttpLink::new()) { Ok(()) } else { Err(PeerError::NotFound) }
    }

    fn restore_lost(&self, id: u32) -> Result<(), PeerError> {
        self.node().restore_lost(id)
    }

    fn dismiss_lost(&self, id: u32) -> Result<(), PeerError> {
        self.node().dismiss_lost(id)
    }

    fn leave(&self) {
        self.node().leave(&mut HttpLink::new());
    }

    fn knows(&self, id: &str) -> bool {
        self.node().knows(id)
    }

    fn on_pair(&self, body: PairRequest) -> Result<PairResponse, PeerError> {
        self.node().on_pair(body)
    }

    fn on_message(&self, from: &str, sealed: Vec<u8>) -> Result<Vec<u8>, PeerError> {
        self.node().on_message(from, &sealed)
    }
}

/// Seriennummer, sonst `EINK_DEVICE_ID`, sonst Kennung des Systems, sonst die
/// aus `sync.json` oder eine zufällige.
fn own_id(store: &Store) -> DeviceId {
    use eink_sync::crypto::{device_id, hex, random, valid_id};
    let fixed = std::env::var("EINK_DEVICE_ID").ok().filter(|s| !s.is_empty());
    if let Some(id) = fixed {
        return if valid_id(&id) { id } else { device_id(&id) };
    }
    let machine = || std::fs::read_to_string("/etc/machine-id").ok().map(|s| s.trim().to_string());
    if let Some(s) = eink_device::identity::serial().or_else(machine).filter(|s| !s.is_empty()) {
        return device_id(&s);
    }
    #[derive(Deserialize)]
    struct Me {
        me: DeviceId,
    }
    let kept = store.sync_file().and_then(|b| serde_json::from_slice::<Me>(&b).ok());
    kept.map(|m| m.me).filter(|id| valid_id(id)).unwrap_or_else(|| hex(&random::<8>()))
}

/// Nur für den Dienst lesbar, atomar.
fn write_private(path: &Path, from: &mut dyn Read) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let result = (|| {
        let mut f =
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        std::io::copy(from, &mut f)?;
        f.flush()?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        std::fs::File::open(path.parent().unwrap_or(Path::new(".")))?.sync_all()
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn size(dir: &Path, depth: u32) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() && depth > 0 => size(&e.path(), depth - 1),
            // Ein Archiv rundet jede Datei auf und stellt einen Kopf davor.
            Ok(m) => m.len() + 1536,
            Err(_) => 0,
        })
        .sum()
}

/// HTTP zu einem anderen Rahmen, ohne TLS: Der Umschlag schützt den Inhalt.
struct HttpLink(ureq::Agent);

impl HttpLink {
    fn new() -> Self {
        HttpLink(
            ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(5)))
                .max_redirects(0)
                .http_status_as_error(false)
                .proxy(None)
                .build()
                .new_agent(),
        )
    }

    fn read(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Vec<u8>, LinkError> {
        let mut r = r.map_err(|_| LinkError::Unreachable)?;
        if !r.status().is_success() {
            return Err(LinkError::Status(r.status().as_u16()));
        }
        r.body_mut().with_config().limit(MAX_REPLY).read_to_vec().map_err(|_| LinkError::Unreachable)
    }
}

impl PeerLink for HttpLink {
    fn post(
        &mut self,
        addr: &str,
        path: &str,
        from: Option<&str>,
        body: &[u8],
        limit: Duration,
    ) -> Result<Vec<u8>, LinkError> {
        let mut r = self
            .0
            .post(format!("http://{addr}{path}"))
            .config()
            .timeout_global(Some(limit))
            .timeout_connect(Some(limit.min(Duration::from_secs(5))))
            .build();
        if let Some(id) = from {
            r = r.header("X-Eink-Peer", id);
        }
        Self::read(r.send(body))
    }

    fn hello(&mut self, addr: &str) -> Result<FrameCard, LinkError> {
        let r = self
            .0
            .get(format!("http://{addr}/api/peer/hello"))
            .config()
            .timeout_global(Some(Duration::from_secs(3)))
            .build()
            .call();
        serde_json::from_slice(&Self::read(r)?).map_err(|_| LinkError::Unreachable)
    }
}

/// Sucht im WLAN; für Tests stattdessen die Liste aus `EINK_FIND`.
struct Network;

impl Finder for Network {
    fn find(&mut self, max: Duration) -> Vec<SocketAddr> {
        if let Ok(list) = std::env::var("EINK_FIND") {
            return list.split(',').filter_map(|a| a.trim().parse().ok()).collect();
        }
        search(max).unwrap_or_else(|e| {
            log::warn!("Suche nach Rahmen: {e}");
            Vec::new()
        })
    }
}

fn search(max: Duration) -> std::io::Result<Vec<SocketAddr>> {
    use eink_sync::mdns;
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    let query = mdns::query();
    let begin = Instant::now();
    let mut found: Vec<SocketAddr> = Vec::new();
    let mut buf = [0u8; 9000];
    for i in 0..3u32 {
        socket.send_to(&query, SocketAddr::from(mdns::GROUP))?;
        let end = max * (i + 1) / 3;
        while let Some(left) = end.checked_sub(begin.elapsed()).filter(|d| !d.is_zero()) {
            socket.set_read_timeout(Some(left))?;
            let Ok((n, from)) = socket.recv_from(&mut buf) else { break };
            for port in mdns::ports(&buf[..n]) {
                let addr = SocketAddr::new(from.ip(), port);
                if !found.contains(&addr) && found.len() < 32 {
                    found.push(addr);
                }
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod own_hotspot {
    use std::sync::atomic::{AtomicBool, AtomicU32};

    use super::*;

    struct Net(AtomicBool);
    impl ports::DevicePort for Net {
        fn own_hotspot(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
    }

    struct Count(Arc<AtomicU32>);
    impl Fetcher for Count {
        fn fetch(&mut self, _: &SourceKey, _: Timestamp) -> Result<SourceData, FetchError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(SourceData::None)
        }
    }

    #[test]
    fn no_source_is_asked_before_and_in_the_own_hotspot() {
        let n = Arc::new(AtomicU32::new(0));
        let own = Own::pending();
        let hub = Hub { fetcher: Mutex::new(Box::new(Count(n.clone()))), recent: Mutex::default(), own: own.clone() };
        let clock = SystemClock::new();
        let url = || "https://beispiel.invalid/x".to_string();
        let keys = [
            SourceKey::weather(50.0, 10.0).unwrap(),
            SourceKey::Calendar { url: url() },
            SourceKey::News { url: url() },
            SourceKey::Json { url: url() },
            SourceKey::Hass { entity: "sensor.x".into() },
        ];
        let ask = || keys.iter().filter(|k| hub.get(k, clock.now(), &clock).is_ok()).count();
        assert_eq!(ask(), 0, "Betrieb noch unbekannt");
        let net = Arc::new(Net(AtomicBool::new(true)));
        own.set(net.clone());
        assert_eq!((ask(), n.load(Ordering::SeqCst)), (0, 0));
        assert!(hub.get(&SourceKey::System, clock.now(), &clock).is_ok(), "das Gerät selbst geht");
        net.0.store(false, Ordering::SeqCst);
        assert_eq!((ask(), n.load(Ordering::SeqCst)), (5, 6));
    }

    /// Der Partner nennt Quellen, aber keine Adressen: nur, was eigene Seiten
    /// zeigen, und auch das nie aus dem Heimnetz.
    #[test]
    fn a_partner_cannot_make_this_frame_ask_around_at_home() {
        struct Note(Arc<Mutex<Vec<SourceKey>>>);
        impl Fetcher for Note {
            fn fetch(&mut self, k: &SourceKey, _: Timestamp) -> Result<SourceData, FetchError> {
                self.0.lock().unwrap().push(k.clone());
                Ok(SourceData::None)
            }
        }
        let dir = std::env::temp_dir().join(format!("eink-p1-quellen-{}", std::process::id()));
        let store = Store::open(&dir).unwrap();
        let json = |url: &str| SourceKey::Json { url: url.into() };
        let page = json!({ "name": "x", "elements": [{ "id": "w", "type": "widget_custom", "x": 0, "y": 0,
            "width": 100, "height": 50, "zIndex": 1, "properties": { "url": "http://192.168.1.1/eigen", "jsonPath": "a" } }] });
        let puts = [Put { key: "design/seite".into(), doc: Some(page), blob: None, was: None, keep: false }];
        assert!(store.sync_apply(&puts)[0].is_ok());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (tx, _rx) = std::sync::mpsc::channel();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let own = Own::pending();
        own.set(Arc::new(Net(AtomicBool::new(false))));
        let shared = crate::engine::Core::new(store.clone(), clock.clone(), 0).shared();
        let sync = Sync::new(store, clock.clone(), tx, shared, Box::new(Note(seen.clone())), 1, 1, own);
        let now = clock.now();
        assert!(sync.host.sources(&[json("http://192.168.1.1/admin")], now).is_empty());
        assert!(seen.lock().unwrap().is_empty(), "fremde Adresse wurde abgerufen");
        let own_key = json("http://192.168.1.1/eigen");
        let found = sync.host.sources(std::slice::from_ref(&own_key), now);
        assert_eq!(found[0].0, own_key, "die Antwort trägt den Namen aus der Frage");
        assert_eq!(*seen.lock().unwrap(), [json(&format!("http://192.168.1.1/eigen{VON_UNTERWEGS}"))]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Eine Schrift vom Partner durchläuft dieselbe Prüfung wie eine hochgeladene.
    #[test]
    fn a_broken_font_from_a_partner_is_not_kept() {
        struct Nobody;
        impl Fetcher for Nobody {
            fn fetch(&mut self, _: &SourceKey, _: Timestamp) -> Result<SourceData, FetchError> {
                Err(FetchError::Offline)
            }
        }
        let dir = std::env::temp_dir().join(format!("eink-schrift-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let clock: Arc<dyn Clock> = Arc::new(eink_core::testing::FakeClock::at("2027-03-01T10:00:00+01:00"));
        let shared = crate::engine::Core::new(store.clone(), clock.clone(), 0).shared();
        let (tx, _rx) = std::sync::mpsc::channel();
        let sync = Sync::new(store, clock, tx, shared, Box::new(Nobody), 80, 0, Own::never());
        let blob = dir.join("neu");
        std::fs::write(&blob, b"kein Font").unwrap();
        let doc = json!({ "filename": "a.ttf", "original_name": "A", "uploaded_at": "2027-03-01T10:00:00Z" });
        let put = Put { key: "font/a.ttf".into(), doc: Some(doc), blob: Some(blob.clone()), was: None, keep: false };
        assert!(matches!(sync.host.apply(&[put])[..], [Err(StoreError::BadName)]));
        assert!(blob.exists(), "nicht abgelegt");
        let _ = std::fs::remove_dir_all(dir);
    }
}
