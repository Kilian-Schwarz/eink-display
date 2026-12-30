//! Gleichlauf: verbindet `eink-sync` mit Ablage, Engine, Netz und Quellen.
//!
//! Der Faden `sync` lebt nur, solange ein Rahmen gekoppelt ist oder ein Code
//! auf dem Display steht.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, UdpSocket};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use eink_core::*;
use eink_tunnel::partner::{Ort, Partner};
use eink_sync::{Finder, Host, LinkError, Node, PeerLink};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ureq::config::Config;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use crate::engine::{lock, Lead, Msg, Shared};
use crate::own::Own;
use crate::spiegel::{pack, Follow, Packed, Sums};

/// So frisch müssen Daten sein, damit sie für beide Rahmen genügen.
const OWN_FRESH: SignedDuration = SignedDuration::from_secs(30);
const PEER_FRESH: SignedDuration = SignedDuration::from_secs(45);
/// "Jetzt anzeigen" vom anderen Rahmen gilt so lange als Handgriff.
const MANUAL: SignedDuration = SignedDuration::from_secs(600);
const MAX_REPLY: u64 = 4 << 20;
/// So lange geht nach einem Fehlschlag alles über das Internet.
const WIEDER_DIREKT: Duration = Duration::from_secs(600);
/// Ein Stück eines Fotos auf einer langsamen Leitung.
const FERN: Duration = Duration::from_secs(60);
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

/// Zum zuletzt gezeigten Bild, siehe [`Shared::shot`].
#[derive(Default)]
struct Given {
    of: u64,
    packed: Option<Result<Arc<Packed>, &'static str>>,
    sums: Sums,
}

struct AppHost {
    /// Zuletzt für andere gebaute Seiten: Kennung, Stand, Zeit, Datei.
    packs: Mutex<Vec<(String, u64, std::time::Instant, eink_core::TempUpload)>>,
    given: Mutex<Given>,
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
    /// Am Panel steht etwas Neues, das noch zu melden ist.
    new_shot: AtomicBool,
    found: Mutex<Vec<String>>,
    neighbours: Arc<crate::neighbours::Cache>,
    own_host: Mutex<Option<String>>,
    seed: u64,
    /// Beim laufenden Koppeln wurde „Alles gleich“ gewählt, sonst zeigt jeder seins.
    all: AtomicBool,
    /// Weg über den Server, siehe [`Sync::partner`].
    partner: OnceLock<Arc<Partner>>,
    /// Adressen, unter denen eben niemand direkt zu erreichen war, und seit wann.
    lost: Mutex<HashMap<String, Duration>>,
    /// Übernehmen vom anderen Rahmen, siehe `take.rs`.
    pub(crate) takes: crate::take::Takes,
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
            packs: Mutex::default(),
            given: Mutex::default(),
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
            new_shot: AtomicBool::new(false),
            found: Mutex::default(),
            neighbours: Arc::default(),
            own_host: Mutex::default(),
            seed,
            all: AtomicBool::new(false),
            partner: OnceLock::new(),
            lost: Mutex::default(),
            takes: Default::default(),
        });
        let _ = host.owner.set(Arc::downgrade(&sync));
        let _ = sync.node.set(Node::new(host.clone()));
        host.load_mirror(sync.node().leader().as_deref());
        let me = Arc::downgrade(&sync);
        let _ = host.shared.on_shot.set(Box::new(move || {
            if let Some(s) = me.upgrade() {
                s.shot();
            }
        }));
        if sync.node().coupled() {
            sync.wake();
        }
        sync
    }

    /// Für die Leitung zum Server: bringt, was andere Rahmen darüber sagen.
    pub fn partner(self: &Arc<Self>) -> Arc<Partner> {
        let (a, b) = (Arc::downgrade(self), Arc::downgrade(self));
        let id_of = |s: &Sync, ort: Ort| s.places().into_iter().find(|(_, o)| *o == ort).map(|(id, _)| id);
        let p = Partner::neu(
            Box::new(move |ort, sealed| {
                let s = a.upgrade()?;
                let r = s.node().on_message_far(&id_of(&s, ort)?, &sealed).ok();
                s.tell_places();
                r
            }),
            Box::new(move |ort| {
                if let Some(s) = b.upgrade() {
                    if let Some(id) = id_of(&s, ort) {
                        s.node().reachable(&id);
                    }
                }
            }),
        );
        let p = self.partner.get_or_init(|| p).clone();
        self.tell_places();
        p
    }

    fn places(&self) -> Vec<(DeviceId, Ort)> {
        self.node().places()
    }

    /// Neu gekoppelt, getrennt oder ein neuer Schlüssel.
    fn tell_places(&self) {
        if let Some(p) = self.partner.get() {
            p.orte(self.places().into_iter().map(|(_, o)| o).collect());
        }
    }

    pub(crate) fn link(&self) -> AppLink<'_> {
        AppLink { http: HttpLink::new(), sync: self }
    }

    /// Aus dem Faden der Engine: weckt nur, wenn überhaupt jemand gekoppelt ist.
    fn shot(&self) {
        self.new_shot.store(true, Ordering::SeqCst);
        let mut t = lock(&self.thread);
        if t.running {
            t.asked = true;
            self.signal.notify_all();
        }
    }

    pub(crate) fn own(&self) -> &Own {
        &self.host.hub.own
    }

    pub(crate) fn node(&self) -> &Node {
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
        let mut finder = Network;
        // `wake` aus `Node::new` kommt, bevor der Knoten steht.
        while self.node.get().is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut link = self.link();
        loop {
            self.tell_places();
            if self.own().offline() {
                let mut t = lock(&self.thread);
                t.running = false;
                self.signal.notify_all();
                return;
            }
            lock(&self.thread).asked = false;
            if self.new_shot.swap(false, Ordering::SeqCst) {
                self.node().given_changed();
            }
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

    pub(crate) fn me(&self) -> Option<Arc<Sync>> {
        self.host.owner.get()?.upgrade()
    }

    pub(crate) fn store(&self) -> &Store {
        &self.host.store
    }

    pub(crate) fn now(&self) -> Timestamp {
        self.host.clock.now()
    }

    /// Neue oder entfernte Fotos: für die Engine und für „Alles gleich“.
    pub(crate) fn photos_changed(&self) {
        lock(&self.host.shared.thumbs).doubt_change(&Change::Photos);
        let _ = self.host.tx.send(Msg::Changed(Change::Photos));
        self.changed();
    }

    /// Neue oder zurückgenommene Seite, samt ihrer Fotos und Schriften.
    pub(crate) fn pages_changed(&self, id: &str) {
        let page = if id.starts_with(eink_core::OWN_TEMPLATE) { Change::Templates } else { Change::Design(id.into()) };
        for c in [Change::Photos, page, Change::All] {
            lock(&self.host.shared.thumbs).doubt_change(&c);
            let _ = self.host.tx.send(Msg::Changed(c));
        }
        self.changed();
    }

    /// Neuer oder zurückgenommener Eintrag im Plan.
    pub(crate) fn plan_changed(&self) {
        let _ = self.host.tx.send(Msg::Changed(Change::Plan));
        self.changed();
    }

    pub(crate) fn shown_album(&self) -> Option<String> {
        match lock(&self.host.over).over.as_ref()?.show {
            OverrideShow::Show(Show::Album { ref id }) => Some(id.clone()),
            _ => None,
        }
    }

    pub(crate) fn shown_page(&self) -> Option<String> {
        match lock(&self.host.over).over.as_ref()?.show {
            OverrideShow::Show(Show::Design { ref id }) => Some(id.clone()),
            _ => None,
        }
    }

    /// Das mit „Jetzt anzeigen“ gewählte Foto.
    pub(crate) fn shown_photo(&self) -> Option<String> {
        match lock(&self.host.over).over.as_ref()?.show {
            OverrideShow::Show(Show::Photo { ref name }) => Some(name.clone()),
            _ => None,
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
            lock(&self.lost).clear();
            self.node().contact();
        }
    }

    /// Siehe [`Peers::own_host`]. Steht der Name zum ersten Mal oder nach einer
    /// Pause wieder fest, gleich einmal nach anderen Rahmen sehen: Sonst wüsste der
    /// erste Aufruf von `eink.local` nach dem Einschalten nichts von ihnen.
    pub fn set_own_host(&self, name: Option<String>) {
        if self.new_name(name) {
            self.neighbours();
        }
    }

    /// Ob vorher kein Name feststand.
    fn new_name(&self, name: Option<String>) -> bool {
        let known = name.is_some();
        let before = std::mem::replace(&mut *lock(&self.own_host), name);
        known && before.is_none()
    }

    pub fn changed(&self) {
        self.node().local_change(false);
    }

    /// Holt Quellen: beim Partner mit der kleineren Kennung, sonst selbst.
    pub fn fetch(&self, keys: &[SourceKey], mut done: impl FnMut(SourceKey, Result<Fetched, FetchError>)) {
        let clock = &*self.host.clock;
        let shared = if !self.own().offline() && self.node().smallest().is_some_and(|id| id < self.host.id) {
            self.node().ask_sources(keys, clock.now() - PEER_FRESH, &mut self.link())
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
    fn packed(&self) -> Option<Result<Arc<Packed>, &'static str>> {
        let (n, shot) = lock(&self.shared.shot).clone()?;
        let mut g = lock(&self.given);
        if g.of != n || g.packed.is_none() {
            let name = self.card().name;
            let made = pack(&self.store, &mut g.sums, &shot, &name, self.clock.now()).map(Arc::new);
            if let Err(why) = &made {
                log::info!("Bild wird nicht weitergegeben: {why}");
            }
            (g.of, g.packed) = (n, Some(made));
        }
        g.packed.clone()
    }

    /// Nach dem Start: `leader` ist, wem laut Kopplung gefolgt wird. Ein Stand
    /// von jemand anderem ist nur noch das letzte Bild.
    fn load_mirror(&self, leader: Option<&str>) {
        let Some(m) = self.store.mirrored() else { return };
        let ended = if leader == Some(m.from.as_str()) { None } else { Some(m.ended.unwrap_or(Ended { at: self.clock.now(), own: None })) };
        self.store.end_mirrored(ended);
        self.lead(&mut lock(&self.shared.follow));
    }

    /// Der gespeicherte Stand gilt ab jetzt für die Engine. Wer ihn auf der Karte
    /// ändert, hält dabei `follow`: Die Engine räumt ihn sonst gerade weg.
    fn lead(&self, follow: &mut Option<Lead>) {
        let Some(m) = self.store.mirrored() else { return };
        let ended = m.ended.clone();
        let Some(stand) = Follow::read(&self.store, m) else { return };
        *follow = Some(Lead { stand: Arc::new(stand), heard: self.clock.now(), ended });
        let _ = self.tx.send(Msg::Mirror);
    }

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

/// Zugangsdaten in Seiten: dieselben Felder, die auch der Browser unterwegs nie
/// sieht, nur Orte sind frei. Adressen (Kalender, Müll, Nachrichten, eigene
/// Werte) zählen alle dazu, denn der Schlüssel steckt oft im Pfad.
fn holds_secret(v: &serde_json::Value) -> bool {
    use serde_json::Value;
    const FREE: [&str; 3] = ["location", "latitude", "longitude"];
    let empty = |v: &Value| match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    };
    match v {
        Value::Object(o) => o.iter().any(|(k, v)| {
            let k = k.as_str();
            let secret = eink_web::SECRET_FIELDS.contains(&k) && !FREE.contains(&k) || k == "password";
            matches!(k, "qrOf" | "wifi") || secret && !empty(v) || holds_secret(v)
        }),
        Value::Array(a) => a.iter().any(holds_secret),
        // Auch als Text oder in einem QR-Code.
        Value::String(s) => {
            let s = s.to_ascii_lowercase();
            s.contains("wifi:") || s.contains("webcal:") || s.contains(".ics") || s.contains("/ical/")
        }
        _ => false,
    }
}

/// Ob in `spiegel.json` ein Partner mit „Nur das Gezeigte“ steht.
fn shows_only(v: &serde_json::Value) -> bool {
    use serde_json::Value;
    match v {
        Value::Object(o) if o.get("mode").is_some_and(|m| m == "lead" || m == "follow") => o.get("apart") != Some(&Value::Bool(true)),
        Value::Object(o) => o.values().any(shows_only),
        Value::Array(a) => a.iter().any(shows_only),
        _ => false,
    }
}

fn clean_titles(mut list: Vec<ShelfPhoto>) -> Vec<ShelfPhoto> {
    list.iter_mut().for_each(|p| p.title = eink_web::pages::harmless(&p.title));
    list
}

impl Host for AppHost {
    fn home_only(&self, key: &str, doc: &Doc) -> bool {
        key == "hass" || holds_secret(doc)
    }

    fn may_look(&self) -> Option<bool> {
        self.store.prefs().frames_may_look
    }

    fn shelf(&self) -> Vec<ShelfPhoto> {
        clean_titles(self.store.shelf_photos())
    }

    fn shelf_photo(&self, id: &str) -> Option<(PathBuf, Doc)> {
        let (path, mut extra) = self.store.shelf_photo(id)?;
        for s in [&mut extra.title, &mut extra.caption] {
            if eink_web::pages::harmless(s).is_empty() {
                s.clear();
            }
        }
        Some((path, serde_json::to_value(extra).ok()?))
    }

    fn shelf_thumb(&self, id: &str, make: bool) -> Option<Vec<u8>> {
        let path = if make { self.store.make_thumb(id) } else { self.store.thumb_path(id) };
        std::fs::read(path.ok()?).ok()
    }

    fn shelf_albums(&self) -> Vec<ShelfPhoto> {
        eink_web::pages::albums(&self.store)
    }

    fn shelf_album(&self, id: &str) -> Vec<ShelfPhoto> {
        clean_titles(self.store.shelf_album(id))
    }

    fn shelf_plan(&self) -> Vec<ShelfEntry> {
        eink_web::pages::plan(&self.store)
    }

    fn shelf_pages(&self) -> Vec<ShelfPhoto> {
        eink_web::pages::list(&self.store)
    }

    fn shelf_page(&self, id: &str) -> Option<PathBuf> {
        let now = eink_web::pages::state(&self.store, id);
        let mut packs = lock(&self.packs);
        packs.retain(|p| p.2.elapsed() < Duration::from_secs(600) && (p.0 != id || Some(p.1) == now));
        let now = now?;
        if let Some(p) = packs.iter_mut().find(|p| p.0 == id) {
            p.2 = std::time::Instant::now();
            return Some(p.3.path.clone());
        }
        let file = eink_web::pages::pack(&self.store, id).map_err(|e| log::warn!("Seite für einen anderen Rahmen: {e}")).ok()?;
        let path = file.path.clone();
        if packs.len() > 1 {
            packs.remove(0);
        }
        packs.push((id.into(), now, std::time::Instant::now(), file));
        Some(path)
    }

    fn page_thumb(&self, id: &str) -> Option<Vec<u8>> {
        if !eink_web::pages::may_preview(&self.store, id) {
            return None;
        }
        let page = format!("design:{id}");
        let (found, wanted) = {
            let mut t = lock(&self.shared.thumbs);
            let wanted = t.want(std::slice::from_ref(&page));
            (t.file(&page), wanted)
        };
        if wanted {
            let _ = self.tx.send(Msg::Wanted);
        }
        std::fs::read(found?.1).ok()
    }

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
            name: if name.trim().is_empty() { "Paper Pictures".into() } else { name },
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
            version: eink_core::VERSION.into(),
            paired: false,
        }
    }

    fn lang(&self) -> Lang {
        self.store.settings().lang()
    }

    // "Ein Foto" und "Datum" gehen so an den Partner; dessen Oberfläche übersetzt sie beim Lesen.
    fn showing(&self) -> Option<String> {
        let status = lock(&self.shared.view).status.clone();
        if let Some(f) = status.following {
            return Some(if f.title.is_empty() { "Ein Foto".into() } else { f.title });
        }
        let page = status.shown?.page;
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
        #[cfg(test)]
        if let Some(n) = crate::take::tests::little_space(self.store.dir()) {
            return n;
        }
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
        // Wer schon mit „Nur das Gezeigte“ verbunden ist, wird erst gefragt.
        let partly = self.mirror_load().and_then(|b| serde_json::from_slice(&b).ok()).is_some_and(|v| shows_only(&v));
        if self.store.prefs().frames_may_look.is_none() && !partly {
            if let Err(e) = self.store.edit_prefs(|p| p.frames_may_look = Some(true)) {
                log::warn!("Fotos für andere Rahmen: {e}");
            }
        }
    }

    fn code_wait_s(&self) -> u32 {
        let v = lock(&self.shared.view);
        match v.status.panel.state {
            // Nach dem laufenden Bild beginnt der Abstand von vorn.
            PanelState::Refreshing => v.takes_s + crate::decide::MANUAL_GAP.as_secs() as u32,
            _ => v.manual_allowed.saturating_sub(self.clock.mono()).as_secs_f32().ceil() as u32,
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
                eink_core::say!(de: "Gib diese Zahl bei „{name}“ ein.", en: "Enter this number on “{name}”."),
                eink_core::say!(de: "Das warst du nicht? Warte einfach 10 Minuten.", en: "Wasn’t you? Just wait 10 minutes."),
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

    fn mirror_load(&self) -> Option<Vec<u8>> {
        self.store.mirror_file()
    }

    fn mirror_save(&self, bytes: Option<&[u8]>) -> Result<(), StoreError> {
        self.store.set_mirror_file(bytes)
    }

    fn given(&self) -> Option<Shown> {
        self.packed()?.ok().map(|p| p.shown.clone())
    }

    fn given_file(&self, sha: &str) -> Option<PathBuf> {
        self.packed()?.ok()?.files.get(sha).cloned()
    }

    fn kept(&self) -> Option<String> {
        self.packed()?.err().map(String::from)
    }

    fn heard(&self, from: &str) {
        let now = self.clock.now();
        let mut follow = lock(&self.shared.follow);
        let Some(lead) = follow.as_mut().filter(|l| l.stand.from == from) else { return };
        let was = std::mem::replace(&mut lead.heard, now);
        drop(follow);
        // Nach langer Funkstille lief hier der eigene Plan.
        if now.duration_since(was) >= SignedDuration::from_hours(24) {
            let _ = self.tx.send(Msg::Mirror);
        }
    }

    fn mirrored(&self, from: &str) -> Option<String> {
        self.store.mirrored().filter(|m| m.from == from && m.ended.is_none()).map(|m| m.shown.rev)
    }

    fn mirror_has(&self, sha: &str) -> bool {
        self.store.mirror_path(sha).is_some()
    }

    fn mirror(&self, from: &str, shown: &Shown, files: &[(String, PathBuf)]) -> Result<(), StoreError> {
        // Dieselbe Prüfung wie beim Hochladen. `doc.fonts`: Name der Schrift zu
        // Prüfsumme; was hier nicht steht, wird nie als Schrift benutzt.
        for sha in shown.doc["fonts"].as_object().into_iter().flatten().filter_map(|(_, s)| s.as_str()) {
            let new = files.iter().find(|(s, _)| s == sha).map(|(_, p)| p.clone());
            let path = new.or_else(|| self.store.mirror_path(sha)).ok_or(StoreError::NotFound)?;
            if eink_render::check_font(Arc::new(std::fs::read(path)?)).is_err() {
                return Err(StoreError::BadName);
            }
        }
        let mut follow = lock(&self.shared.follow);
        self.store.set_mirrored(&Mirrored { from: from.into(), at: self.clock.now(), shown: shown.clone(), ended: None }, files)?;
        self.lead(&mut follow);
        Ok(())
    }

    fn mirror_mode(&self, id: &str, mode: PeerMode) {
        // Läuft auch, während der Knoten gesperrt ist: nie zurück in `Node`.
        let mut follow = lock(&self.shared.follow);
        let Some(m) = self.store.mirrored().filter(|m| m.from == id) else { return };
        if (mode == PeerMode::Follow) == m.ended.is_none() {
            return;
        }
        // Beendet bleibt das letzte Bild, bis die Engine ein eigenes zeigt.
        self.store.end_mirrored((mode != PeerMode::Follow).then(|| Ended { at: self.clock.now(), own: None }));
        self.lead(&mut follow);
    }

    fn wake(&self) {
        if let Some(s) = self.owner.get().and_then(Weak::upgrade) {
            s.wake();
        }
    }
}

impl Sync {
    /// Nach einem Neustart ist der Wunsch vergessen: Dann gilt „jeder seins“, dabei wird nichts ersetzt.
    fn wanted(&self, step: &mut Pairing) {
        if let Pairing::Choose { all, .. } = step {
            *all = self.all.load(Ordering::SeqCst);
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
            lock(&self.lost).clear();
            self.node().contact();
            let t = lock(&self.thread);
            // Der laufende Durchgang zählt nicht, er begann vorher.
            drop(self.signal.wait_timeout_while(t, Duration::from_secs(5), |t| t.running && t.rounds < before + 1));
        }
        let mut frames = self.node().frames();
        frames.pairing.iter_mut().for_each(|p| self.wanted(p));
        frames
    }

    fn search(&self) -> Vec<FrameCard> {
        if self.own().offline() {
            return Vec::new();
        }
        let cards = self.node().search(&mut self.link(), &mut Network);
        *lock(&self.found) = cards.iter().map(|c| c.addr.clone()).collect();
        cards
    }

    fn own_host(&self) -> Option<String> {
        lock(&self.own_host).clone()
    }

    fn neighbours(&self) -> Neighbours {
        if self.own().offline() {
            return Neighbours::default();
        }
        let me = self.host.id.clone();
        self.neighbours.ask(self.host.clock.mono(), move || {
            crate::neighbours::look(&me, &mut Network, &mut HttpLink::home())
        })
    }

    fn pair(&self, addr: &str, apart: bool) -> Result<Pairing, PeerError> {
        self.all.store(!apart, Ordering::SeqCst);
        let typed = !lock(&self.found).iter().any(|a| a == addr);
        let mut link = HttpLink::home();
        self.node().pair(addr, typed, &mut link).map_err(|e| match e {
            PeerError::Unreachable if link.refused() => PeerError::NotHome,
            e => e,
        })
    }

    fn pair_code(&self, code: &str) -> Result<Pairing, PeerError> {
        let mut step = self.node().pair_code(code, &mut HttpLink::home())?;
        self.wanted(&mut step);
        let Pairing::Choose { id, name, all, .. } = &step else { return Ok(step) };
        if *all {
            return Ok(step);
        }
        match self.node().set_apart(id, &mut HttpLink::home()) {
            Ok(()) => Ok(Pairing::Done { id: id.clone(), name: name.clone() }),
            // Der Code hat gestimmt, nur das Umstellen fehlt noch: Die Oberfläche
            // versucht es mit `MirrorWish::Apart` noch einmal.
            Err(e) => {
                log::warn!("Koppeln: {e:?}");
                Ok(step)
            }
        }
    }

    fn pair_keep(&self, keep: Keep) -> Result<Pairing, PeerError> {
        self.node().pair_keep(keep, &mut HttpLink::home())
    }

    fn pair_cancel(&self) {
        self.node().pair_cancel(&mut HttpLink::home());
    }

    fn renew(&self) {
        self.node().renew();
    }

    fn mirror(&self, id: &str, wish: MirrorWish) -> Result<(), PeerError> {
        let paused = self.node().frames().peers.iter().any(|p| p.card.id == id && p.mode == PeerMode::Follow && (p.paused || p.apart));
        match wish {
            MirrorWish::Apart => self.node().set_apart(id, &mut self.link()),
            MirrorWish::Off => self.node().set_paused(id, true),
            MirrorWish::Follow if paused => self.node().set_paused(id, false),
            _ => self.node().set_mirror(id, wish == MirrorWish::Follow, &mut self.link()),
        }
    }

    fn unpair(&self, id: &str) -> Result<(), PeerError> {
        if self.node().unpair(id, &mut self.link()) { Ok(()) } else { Err(PeerError::NotFound) }
    }

    fn restore_lost(&self, id: u32) -> Result<(), PeerError> {
        self.node().restore_lost(id)
    }

    fn dismiss_lost(&self, id: u32) -> Result<(), PeerError> {
        self.node().dismiss_lost(id)
    }

    fn leave(&self) {
        self.node().leave(&mut self.link());
    }

    fn let_look(&self, on: bool) -> Result<(), PeerError> {
        self.host.store.edit_prefs(|p| p.frames_may_look = Some(on)).map_err(|_| PeerError::Io)?;
        // Die anderen sollen es gleich wissen, nicht erst nach Stunden.
        self.contact();
        Ok(())
    }

    fn shelf(&self, id: &str, what: &str, page: u32) -> Result<Shelf, PeerError> {
        self.look(id, what, page)
    }

    fn shelf_images(&self, id: &str, what: &str, ids: &[String]) -> Result<Vec<(String, Vec<u8>)>, PeerError> {
        self.peek(id, what, ids)
    }

    fn take(&self, id: &str, what: &str, ids: &[String], show: bool) -> Result<Take, PeerError> {
        self.take_start(id, what, ids, show)
    }

    fn take_state(&self) -> Take {
        self.takes.state()
    }

    fn take_resume(&self) -> Result<Take, PeerError> {
        self.take_again()
    }

    fn take_stop(&self) -> Take {
        self.takes.stop()
    }

    fn take_undo(&self) -> Result<Take, PeerError> {
        self.take_back()
    }

    fn knows(&self, id: &str) -> bool {
        self.node().knows(id)
    }

    fn on_pair(&self, body: PairRequest) -> Result<PairResponse, PeerError> {
        self.node().on_pair(body)
    }

    fn on_message(&self, from: &str, sealed: Vec<u8>) -> Result<Vec<u8>, PeerError> {
        let r = self.node().on_message(from, &sealed);
        if r.is_ok() {
            // Er ist im selben Netz: ab jetzt auch von hier wieder direkt.
            lock(&self.lost).clear();
        }
        r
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
    // In Tests laufen zwei Rahmen auf einem Rechner.
    let machine = || std::fs::read_to_string("/etc/machine-id").ok().filter(|_| !cfg!(test)).map(|s| s.trim().to_string());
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
struct HttpLink(ureq::Agent, Arc<AtomicBool>);

/// Direkt, solange es geht, sonst über den Server. Ein gescheiterter direkter
/// Weg wird erst nach [`WIEDER_DIREKT`] erneut versucht, und nur, wenn ohnehin
/// etwas zu sagen ist: Dafür wacht niemand auf.
pub(crate) struct AppLink<'a> {
    http: HttpLink,
    sync: &'a Sync,
}

impl AppLink<'_> {
    fn place(&self, id: &str) -> Option<Ort> {
        let partner = self.sync.partner.get()?;
        self.sync.places().into_iter().find(|(p, o)| p == id && partner.da(o)).map(|(_, o)| o)
    }

    fn lost(&self) -> std::sync::MutexGuard<'_, HashMap<String, Duration>> {
        lock(&self.sync.lost)
    }
}

impl PeerLink for AppLink<'_> {
    fn post(&mut self, addr: &str, path: &str, from: Option<&str>, body: &[u8], limit: Duration) -> Result<Vec<u8>, LinkError> {
        let r = self.http.post(addr, path, from, body, limit);
        let mono = self.sync.host.clock.mono();
        match &r {
            // Unter der alten Adresse kann im fremden Netz auch etwas anderes antworten.
            Err(LinkError::Unreachable | LinkError::Status(300..=400 | 402..=499)) if from.is_some() => {
                self.lost().insert(addr.into(), mono);
            }
            Ok(_) => _ = self.lost().remove(addr),
            Err(_) => {}
        }
        r
    }

    fn hello(&mut self, addr: &str) -> Result<FrameCard, LinkError> {
        self.http.hello(addr)
    }

    fn far(&self, id: &str) -> bool {
        let Some(addr) = self.sync.node().addr_of(id) else { return false };
        let mono = self.sync.host.clock.mono();
        let lost = self.lost().get(&addr).is_some_and(|t| mono.saturating_sub(*t) < WIEDER_DIREKT);
        lost && self.place(id).is_some()
    }

    fn post_far(&mut self, id: &str, body: &[u8], limit: Duration) -> Result<Vec<u8>, LinkError> {
        let place = self.place(id).ok_or(LinkError::Unreachable)?;
        let partner = self.sync.partner.get().ok_or(LinkError::Unreachable)?;
        partner.fragen(place, body, limit.max(FERN)).ok_or(LinkError::Unreachable)
    }

    fn stranger(&mut self, id: &str) {
        if let Some(addr) = self.sync.node().addr_of(id) {
            let mono = self.sync.host.clock.mono();
            self.lost().insert(addr, mono);
        }
    }

    fn near(&mut self, id: &str) {
        if let Some(addr) = self.sync.node().addr_of(id) {
            self.lost().remove(&addr);
        }
    }
}

/// Lässt beim Koppeln nur Adressen im Heimnetz übrig. Geprüft wird, was gleich
/// benutzt wird: Ein Name kann beim nächsten Nachschlagen woanders hinzeigen.
#[derive(Debug)]
struct AtHome<R>(R, Arc<AtomicBool>);

impl<R: Resolver> Resolver for AtHome<R> {
    fn resolve(&self, uri: &ureq::http::Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.0.resolve(uri, config, timeout)?;
        // Die Fritz!Box nennt zu einem Namen beides, privat und weltweit.
        let mut home = self.0.empty();
        found.iter().filter(|a| peer::home_ip(a.ip())).for_each(|a| home.push(*a));
        self.1.store(home.is_empty(), Ordering::SeqCst);
        if home.is_empty() { Err(ureq::Error::HostNotFound) } else { Ok(home) }
    }
}

impl HttpLink {
    fn config() -> Config {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .max_redirects(0)
            .http_status_as_error(false)
            .proxy(None)
            .build()
    }

    fn new() -> Self {
        HttpLink(Self::config().new_agent(), Arc::default())
    }

    /// Zum Koppeln.
    fn home() -> Self {
        let refused = Arc::new(AtomicBool::new(false));
        let guard = AtHome(DefaultResolver::default(), refused.clone());
        HttpLink(ureq::Agent::with_parts(Self::config(), DefaultConnector::default(), guard), refused)
    }

    /// Die letzte Adresse lag nicht im Heimnetz.
    fn refused(&self) -> bool {
        self.1.load(Ordering::SeqCst)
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
        // Bei jedem Takt derselbe Name: nur beim ersten Mal nach anderen Rahmen sehen.
        let name = || Some("kueche.local".to_string());
        assert_eq!([name(), name(), None, name()].map(|n| sync.new_name(n)), [true, false, false, true]);
        let own_key = json("http://192.168.1.1/eigen");
        let found = sync.host.sources(std::slice::from_ref(&own_key), now);
        assert_eq!(found[0].0, own_key, "die Antwort trägt den Namen aus der Frage");
        assert_eq!(*seen.lock().unwrap(), [json(&format!("http://192.168.1.1/eigen{VON_UNTERWEGS}"))]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Echte Namensauflösung und echte Verbindung, nur ohne Internet.
    #[test]
    fn pairing_stays_in_the_home_network() {
        #[derive(Debug)]
        struct Fixed(Vec<SocketAddr>);
        impl Resolver for Fixed {
            fn resolve(&self, _: &ureq::http::Uri, _: &Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
                let mut out = self.empty();
                self.0.iter().for_each(|a| out.push(*a));
                Ok(out)
            }
        }
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let at = |ip: &str| SocketAddr::new(ip.parse().unwrap(), port);
        let try_name = |found: Vec<SocketAddr>| {
            let refused = Arc::new(AtomicBool::new(false));
            let agent = ureq::Agent::with_parts(HttpLink::config(), DefaultConnector::default(), AtHome(Fixed(found), refused.clone()));
            let mut link = HttpLink(agent, refused);
            let r = link.post(&format!("rahmen.example:{port}"), "/api/peer/pair", None, b"{}", Duration::from_millis(300));
            assert!(r.is_err());
            link.refused()
        };
        assert!(try_name(vec![at("203.0.113.9")]), "Name zeigt ins Internet");
        assert!(try_name(vec![at("2001:db8::9")]));
        assert!(!try_name(vec![at("203.0.113.9"), at("127.0.0.1")]), "die private Adresse bleibt");
        server.set_nonblocking(true).unwrap();
        assert!(server.accept().is_ok(), "nur dorthin wurde verbunden");

        let mut link = HttpLink::home();
        for a in ["203.0.113.9:80", "[2001:db8::9]:80", "[::ffff:8.8.8.8]:80"] {
            assert!(link.post(a, "/api/peer/pair", None, b"{}", Duration::from_millis(300)).is_err() && link.refused(), "{a}");
        }
        for a in [format!("127.0.0.1:{port}"), format!("localhost:{port}")] {
            let _ = link.post(&a, "/api/peer/pair", None, b"{}", Duration::from_millis(300));
            assert!(!link.refused(), "{a}");
        }
    }

    /// Beenden, wieder folgen und trennen, wie `Node` es ruft.
    #[test]
    fn the_end_keeps_the_last_picture_and_a_new_start_takes_it_back() {
        struct Nobody;
        impl Fetcher for Nobody {
            fn fetch(&mut self, _: &SourceKey, _: Timestamp) -> Result<SourceData, FetchError> {
                Err(FetchError::Offline)
            }
        }
        let dir = std::env::temp_dir().join(format!("eink-peers-ende-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let clock: Arc<dyn Clock> = Arc::new(eink_core::testing::FakeClock::at("2027-03-01T10:00:00+01:00"));
        let shared = crate::engine::Core::new(store.clone(), clock.clone(), 0).shared();
        let (tx, _rx) = std::sync::mpsc::channel();
        let sync = Sync::new(store, clock, tx, shared, Box::new(Nobody), 80, 0, Own::never());
        let (a, b) = ("00000000000000aa", "00000000000000bb");
        let host = &sync.host;
        let state = || (host.store.mirrored().map(|m| m.ended.is_some()), lock(&host.shared.follow).as_ref().map(|l| l.ended.is_some()));
        let doc = json!({ "v": 1, "name": "Flur", "title": "", "page": "builtin", "tz": "UTC", "hand": false });
        assert_eq!(host.mirror(a, &Shown { rev: "1".into(), doc, blobs: vec![] }, &[]), Ok(()));
        assert_eq!(state().0, Some(false));
        let known = state().1.is_some();
        host.mirror_mode(b, PeerMode::All);
        assert_eq!(state().0, Some(false), "ein anderer Partner zählt nicht");
        host.mirror_mode(a, PeerMode::All);
        let first = host.store.mirrored().unwrap().ended;
        assert_eq!(state(), (Some(true), known.then_some(true)));
        assert_eq!(host.mirrored(a), None, "beim nächsten Mal neu holen");
        host.mirror_mode(a, PeerMode::All);
        assert_eq!(host.store.mirrored().unwrap().ended, first, "der Tag beginnt nicht neu");
        host.mirror_mode(a, PeerMode::Follow);
        assert_eq!(state(), (Some(false), known.then_some(false)));
        // Kopplung weg, aber das Ende nicht mehr vermerkt: der Start holt es nach.
        host.load_mirror(None);
        assert_eq!(state().0, Some(true));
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

        // Ebenso bei „Nur das Gezeigte“, auch wenn die Datei als Bild schon da ist.
        let sha = "ab".repeat(32);
        let stand = |doc| Shown { rev: "1".into(), doc, blobs: vec![BlobRef { sha256: sha.clone(), size: 10 }] };
        let files = [(sha.clone(), blob.clone())];
        let font = || stand(json!({ "fonts": { "a.ttf": sha } }));
        assert_eq!(sync.host.mirror("00000000000000aa", &font(), &files), Err(StoreError::BadName));
        assert!(sync.host.store.mirrored().is_none() && blob.exists());
        assert_eq!(sync.host.mirror("00000000000000aa", &stand(json!({})), &files), Ok(()));
        assert_eq!(sync.host.mirror("00000000000000aa", &font(), &[]), Err(StoreError::BadName));
        let _ = std::fs::remove_dir_all(dir);
    }
}
