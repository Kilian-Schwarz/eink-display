//! Mehrere Rahmen in einem Prozess: Karte, Netz, Uhr und Stromausfall nachgebaut.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use eink_core::*;
use eink_sync::*;
use jiff::Timestamp;
use serde_json::{json, Value};

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
    pub fn one_in(&mut self, n: u64) -> bool {
        self.next(n) == 0
    }
}

pub struct TestClock {
    pub ms: AtomicI64,
    pub offset: AtomicI64,
    pub synced: AtomicBool,
}

impl Clock for TestClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_millisecond(self.ms.load(SeqCst) + self.offset.load(SeqCst)).unwrap()
    }
    fn mono(&self) -> Duration {
        Duration::from_millis((self.ms.load(SeqCst) - START) as u64)
    }
    fn synced(&self) -> bool {
        self.synced.load(SeqCst)
    }
}

pub const START: i64 = 1_800_000_000_000;

/// Marke eines Stromausfalls beim Schreiben.
pub struct PowerCut;

/// Was auf der Karte liegt.
#[derive(Clone, Default)]
pub struct Disk {
    pub mirrors: Option<Vec<u8>>,
    pub mirrored: Option<(String, Shown)>,
    pub docs: BTreeMap<String, Value>,
    pub files: BTreeMap<String, Vec<u8>>,
    pub sync: Option<Vec<u8>>,
    pub journal: Option<Vec<u8>>,
    /// Beim Start fehlende oder kaputte Dateien.
    pub doubt: BTreeSet<String>,
    pub backup: Option<BTreeMap<String, Value>>,
}

pub struct FakeHost {
    pub id: String,
    pub name: String,
    pub renamed: Mutex<Option<String>>,
    pub dir: PathBuf,
    pub disk: Mutex<Disk>,
    pub clock: Arc<TestClock>,
    /// So viele Schreibvorgänge noch bis zum Stromausfall; negativ = keiner.
    pub fuse: AtomicI64,
    pub writes: AtomicU64,
    pub saves: AtomicU64,
    pub free: AtomicU64,
    pub code: Mutex<Option<String>>,
    pub marker: Mutex<Option<String>>,
    pub changes: AtomicU32,
    pub full: AtomicBool,
    pub given: Mutex<Option<Shown>>,
    pub look: Mutex<Option<bool>>,
    store: std::sync::OnceLock<Store>,
}

pub fn sha(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

impl FakeHost {
    pub fn new(i: usize, clock: Arc<TestClock>) -> FakeHost {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, SeqCst);
        let dir = std::env::temp_dir().join(format!("eink-sync-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        FakeHost {
            id: format!("{:016x}", 0xa0 + i),
            name: format!("Rahmen {i}"),
            renamed: Mutex::new(None),
            dir,
            disk: Mutex::new(Disk::default()),
            clock,
            fuse: AtomicI64::new(-1),
            writes: AtomicU64::new(0),
            saves: AtomicU64::new(0),
            free: AtomicU64::new(10 << 30),
            code: Mutex::new(None),
            marker: Mutex::new(None),
            changes: AtomicU32::new(0),
            full: AtomicBool::new(false),
            given: Mutex::new(None),
            look: Mutex::new(None),
            store: std::sync::OnceLock::new(),
        }
    }

    /// Eine echte Sammlung, erst beim ersten Stöbern angelegt.
    pub fn store(&self) -> &Store {
        self.store.get_or_init(|| Store::open(&self.dir.join("karte")).unwrap())
    }

    /// Das steht jetzt am Display.
    pub fn give(&self, rev: &str, files: &[&[u8]]) {
        std::fs::create_dir_all(self.dir.join("vor")).unwrap();
        let blobs = files.iter().map(|f| {
            std::fs::write(self.dir.join("vor").join(sha(f)), f).unwrap();
            BlobRef { sha256: sha(f), size: f.len() as u64 }
        });
        *self.given.lock().unwrap() = Some(Shown { rev: rev.into(), doc: serde_json::json!({}), blobs: blobs.collect() });
    }

    pub fn mirror_bytes(&self, like: &[u8]) -> Option<Vec<u8>> {
        std::fs::read(self.dir.join("nach").join(sha(like))).ok()
    }

    pub fn disk(&self) -> std::sync::MutexGuard<'_, Disk> {
        self.disk.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Vor jedem Schreiben. Danach ist der Vorgang entweder ganz oder gar nicht da.
    fn write(&self) {
        self.writes.fetch_add(1, SeqCst);
        let left = self.fuse.load(SeqCst);
        if left == 0 {
            std::panic::panic_any(PowerCut);
        }
        if left > 0 {
            self.fuse.store(left - 1, SeqCst);
        }
    }

    pub fn put(&self, key: &str, doc: Value) {
        let mut d = self.disk();
        d.doubt.remove(key);
        d.docs.insert(key.into(), doc);
    }

    pub fn put_photo(&self, name: &str, bytes: &[u8], v: Value) {
        let key = format!("photo/{name}");
        self.put(&key, photo(name, v));
        self.disk().files.insert(key, bytes.to_vec());
    }

    pub fn remove(&self, key: &str) {
        let mut d = self.disk();
        d.docs.remove(key);
        d.files.remove(key);
    }

    fn live(&self, key: &str) -> PathBuf {
        self.dir.join(format!("live-{}", key.replace('/', "_")))
    }

    fn apply_one(&self, p: &Put) -> Result<Option<Doc>, StoreError> {
        let now = self.disk().docs.get(&p.key).cloned();
        if p.was.as_ref().is_some_and(|w| *w != now) {
            return Err(StoreError::Conflict);
        }
        if self.full.load(SeqCst) {
            return Err(StoreError::Io("voll".into()));
        }
        let Some(doc) = &p.doc else {
            // Die Ablage listet Bilder nach ihren Dateien: Ist die Datei weg,
            // gibt es den Inhalt nicht mehr, auch wenn Angaben übrig sind.
            self.write();
            let mut d = self.disk();
            d.files.remove(&p.key);
            d.docs.remove(&p.key);
            return Ok(None);
        };
        if p.key == "active" {
            let id = format!("design/{}", doc["v"]);
            let _ = id;
        }
        if p.key == "settings" {
            // Zwei Dateien: dazwischen kann der Strom ausfallen.
            for half in ["a", "b"] {
                self.write();
                let mut d = self.disk();
                d.doubt.remove("settings");
                d.docs.entry(p.key.clone()).or_insert_with(settings_default)[half] = doc[half].clone();
            }
            return Ok(Some(doc.clone()));
        }
        if p.key.starts_with("photo/") {
            match &p.blob {
                Some(path) => {
                    let bytes = std::fs::read(path).unwrap();
                    self.write();
                    {
                        let mut d = self.disk();
                        d.files.insert(p.key.clone(), bytes);
                        // Datei da, Angaben noch nicht: So sieht sie die Ablage.
                        d.docs.entry(p.key.clone()).or_insert_with(|| photo("?", json!({ "v": 0, "hist": [] })));
                    }
                    std::fs::remove_file(path).unwrap();
                }
                None if self.disk().files.contains_key(&p.key) => {}
                None => return Err(StoreError::NotFound),
            }
        }
        self.write();
        let mut d = self.disk();
        d.doubt.remove(&p.key);
        d.docs.insert(p.key.clone(), doc.clone());
        Ok(Some(doc.clone()))
    }
}

impl Drop for FakeHost {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub fn settings_default() -> Value {
    json!({ "a": { "v": 0, "hist": [] }, "b": { "v": 0, "hist": [] } })
}

pub fn photo(name: &str, v: Value) -> Value {
    json!({ "meta": { "filename": name }, "extra": v, "trashed": null })
}

impl Host for FakeHost {
    fn home_only(&self, key: &str, doc: &Doc) -> bool {
        key == "hass" || serde_json::to_string(doc).is_ok_and(|s| s.contains("geheim"))
    }
    fn may_look(&self) -> Option<bool> {
        *self.look.lock().unwrap()
    }
    fn shelf(&self) -> Vec<ShelfPhoto> {
        self.store().shelf_photos()
    }
    fn shelf_photo(&self, id: &str) -> Option<(PathBuf, Doc)> {
        self.store().shelf_photo(id).map(|(p, e)| (p, serde_json::to_value(e).unwrap()))
    }
    fn shelf_thumb(&self, id: &str, _: bool) -> Option<Vec<u8>> {
        self.store().thumb_path(id).ok().and_then(|p| std::fs::read(p).ok())
    }
    fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }
    fn card(&self) -> FrameCard {
        FrameCard {
            id: self.id.clone(),
            name: self.renamed.lock().unwrap().clone().unwrap_or_else(|| self.name.clone()),
            panel: PanelInfo {
                model: "waveshare_7in5_v2".into(),
                width: 800,
                height: 480,
                mode: PanelMode::Mono,
                rotate180: false,
                live: true,
                takes_s: 5,
            },
            addr: self.id.clone(),
            version: "1".into(),
            paired: false,
        }
    }
    fn showing(&self) -> Option<String> {
        None
    }
    fn quiet(&self) -> bool {
        false
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(3600)
    }
    fn items(&self) -> Result<BTreeMap<ItemKey, Local>, StoreError> {
        let mut out = BTreeMap::new();
        let d = self.disk();
        for (key, doc) in &d.docs {
            let blob = d.files.get(key).map(|bytes| {
                let path = self.live(key);
                std::fs::create_dir_all(&self.dir).unwrap();
                if std::fs::read(&path).ok().as_ref() != Some(bytes) {
                    let _ = std::fs::remove_file(&path);
                    std::fs::write(&path, bytes).unwrap();
                }
                let m = std::fs::metadata(&path).unwrap();
                LocalBlob { path, size: m.len(), modified: m.modified().unwrap().try_into().unwrap() }
            });
            out.insert(key.clone(), Local { doc: doc.clone(), blob, doubt: d.doubt.contains(key) });
        }
        Ok(out)
    }
    fn apply(&self, puts: &[Put]) -> Vec<Result<Option<Doc>, StoreError>> {
        puts.iter().map(|p| self.apply_one(p)).collect()
    }
    fn changed(&self, _: &[ItemKey]) {
        self.changes.fetch_add(1, SeqCst);
    }
    fn load(&self) -> Option<Vec<u8>> {
        self.disk().sync.clone()
    }
    fn save(&self, bytes: &[u8]) -> Result<(), StoreError> {
        self.write();
        self.saves.fetch_add(1, SeqCst);
        self.disk().sync = Some(bytes.to_vec());
        Ok(())
    }
    fn journal(&self) -> Option<Vec<u8>> {
        self.disk().journal.clone()
    }
    fn set_journal(&self, bytes: Option<&[u8]>) -> Result<(), StoreError> {
        if bytes.is_none() && self.disk().journal.is_none() {
            return Ok(());
        }
        self.write();
        self.disk().journal = bytes.map(<[u8]>::to_vec);
        Ok(())
    }
    fn part_dir(&self) -> PathBuf {
        self.dir.join("parts")
    }
    fn free_bytes(&self) -> u64 {
        self.free.load(SeqCst)
    }
    fn rollback(&self) -> Option<String> {
        self.marker.lock().unwrap().clone()
    }
    fn backup_bytes(&self) -> u64 {
        1000
    }
    fn backup(&self) -> Result<(), StoreError> {
        self.write();
        let mut d = self.disk();
        d.backup = Some(d.docs.clone());
        Ok(())
    }
    fn paired(&self) {}
    fn show_code(&self, code: Option<(&str, &str)>) {
        *self.code.lock().unwrap() = code.map(|c| c.0.to_string());
    }
    fn sources(&self, _: &[SourceKey], _: Timestamp) -> Vec<(SourceKey, Fetched)> {
        Vec::new()
    }
    fn wake(&self) {}
    fn mirror_load(&self) -> Option<Vec<u8>> {
        self.disk().mirrors.clone()
    }
    fn mirror_save(&self, bytes: Option<&[u8]>) -> Result<(), StoreError> {
        self.write();
        self.disk().mirrors = bytes.map(<[u8]>::to_vec);
        Ok(())
    }
    fn given(&self) -> Option<Shown> {
        self.given.lock().unwrap().clone()
    }
    fn given_file(&self, sha: &str) -> Option<PathBuf> {
        Some(self.dir.join("vor").join(sha)).filter(|p| p.exists())
    }
    fn mirrored(&self, from: &str) -> Option<String> {
        self.disk().mirrored.clone().filter(|(f, _)| f == from).map(|(_, s)| s.rev)
    }
    fn mirror_has(&self, sha: &str) -> bool {
        self.dir.join("nach").join(sha).exists()
    }
    fn mirror(&self, from: &str, shown: &Shown, files: &[(String, PathBuf)]) -> Result<(), StoreError> {
        std::fs::create_dir_all(self.dir.join("nach"))?;
        for (sha, path) in files {
            std::fs::rename(path, self.dir.join("nach").join(sha))?;
        }
        self.disk().mirrored = Some((from.into(), shown.clone()));
        Ok(())
    }
    fn mirror_mode(&self, _: &str, _: PeerMode) {}
}

/// Ein Gerät: Die Karte überlebt, das Programm startet neu.
pub struct Device {
    pub host: Arc<FakeHost>,
    pub node: Mutex<Option<Arc<Node>>>,
}

pub struct Net {
    pub devices: Vec<Device>,
    pub clock: Arc<TestClock>,
    pub up: Mutex<BTreeSet<(usize, usize)>>,
    /// Jede wievielte Nachricht verloren geht, 0 = keine.
    pub loss: AtomicU64,
    pub rng: Mutex<Rng>,
    pub bytes: AtomicU64,
    pub posts: AtomicU64,
    /// Trennt nach so vielen Bytes; 0 = nie.
    pub cut_every: AtomicU64,
}

fn silence() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let old = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !info.payload().is::<PowerCut>() {
                old(info);
            }
        }));
    });
}

impl Net {
    pub fn new(n: usize, seed: u64) -> Arc<Net> {
        silence();
        let shared = AtomicI64::new(START);
        let clock = || {
            Arc::new(TestClock {
                ms: AtomicI64::new(shared.load(SeqCst)),
                offset: AtomicI64::new(0),
                synced: AtomicBool::new(true),
            })
        };
        let devices = (0..n)
            .map(|i| Device { host: Arc::new(FakeHost::new(i, clock())), node: Mutex::new(None) })
            .collect();
        Arc::new(Net {
            devices,
            clock: clock(),
            up: Mutex::new((0..n).flat_map(|a| (0..n).map(move |b| (a, b))).collect()),
            loss: AtomicU64::new(0),
            rng: Mutex::new(Rng(seed | 1)),
            bytes: AtomicU64::new(0),
            posts: AtomicU64::new(0),
            cut_every: AtomicU64::new(0),
        })
    }

    /// Koppelt `a` und `b` ohne Code, beide leer.
    pub fn couple(&self, a: usize, b: usize) {
        let key = "11".repeat(32);
        for (x, y) in [(a, b), (b, a)] {
            let host = &self.devices[x].host;
            let mut f = host
                .load()
                .map_or_else(|| SyncFile::new(&host.id), |b| serde_json::from_slice(&b).unwrap());
            let card = self.devices[y].host.card();
            f.peers.push(Peer {
                id: card.id.clone(),
                name: card.name,
                addr: card.addr,
                key: key.clone(),
                panel: card.panel,
                fixed_addr: false,
                ready: true,
                choose: false,
                renew: false,
                pending: None,
                mine: false,
                proto: 1,
                same_ms: None,
                wish: None,
                mode: PeerMode::All,
                paused: false,
                apart: false,
                wish_apart: false,
            });
            host.disk().sync = Some(serde_json::to_vec(&f).unwrap());
        }
    }

    pub fn advance(&self, ms: i64) {
        self.clock.ms.fetch_add(ms, SeqCst);
        for d in &self.devices {
            d.host.clock.ms.fetch_add(ms, SeqCst);
        }
    }

    pub fn node(&self, i: usize) -> Option<Arc<Node>> {
        self.devices[i].node.lock().unwrap().clone()
    }

    pub fn start(&self, i: usize) -> bool {
        let host = self.devices[i].host.clone();
        let started = self.guard(i, || Arc::new(Node::new(host)));
        let ok = started.is_some();
        *self.devices[i].node.lock().unwrap() = started;
        ok
    }

    pub fn stop(&self, i: usize) {
        *self.devices[i].node.lock().unwrap() = None;
    }

    /// Führt etwas auf Gerät `i` aus; `None` = Strom weg.
    pub fn guard<R>(&self, i: usize, f: impl FnOnce() -> R) -> Option<R> {
        match catch_unwind(AssertUnwindSafe(f)) {
            Ok(r) => Some(r),
            Err(e) if e.is::<PowerCut>() => {
                self.devices[i].host.fuse.store(-1, SeqCst);
                self.stop(i);
                None
            }
            Err(e) => resume_unwind(e),
        }
    }

    pub fn link(self: &Arc<Self>, from: usize) -> TestLink {
        TestLink { net: self.clone(), from }
    }

    pub fn work(self: &Arc<Self>, i: usize) -> Option<Duration> {
        let node = self.node(i)?;
        self.guard(i, || node.work(&mut self.link(i), &mut NoFinder)).flatten()
    }

    /// Von Hand geändert: sofort vergleichen und melden.
    pub fn touch(self: &Arc<Self>, i: usize) {
        if let Some(n) = self.node(i) {
            n.local_change(true);
            self.work(i);
        }
    }

    pub fn exchange(self: &Arc<Self>, a: usize, b: usize) -> Option<Outcome> {
        let node = self.node(a)?;
        let id = self.devices[b].host.id.clone();
        self.guard(a, || node.exchange(&id, &mut self.link(a)))
    }

    /// Eine einzelne Nachricht mit gültigem Schlüssel, an der Oberfläche vorbei.
    pub fn ask(self: &Arc<Self>, from: usize, to: usize, msg: PeerMsg) -> PeerReply {
        use eink_sync::crypto::{reply_aad, request_aad};
        let (me, id) = (&self.devices[from].host.id, &self.devices[to].host.id);
        let key = [0x11; 32];
        let (mut run, msg) = (String::new(), serde_json::to_value(msg).unwrap());
        loop {
            let first = run.is_empty();
            let env = serde_json::json!({ "proto": PROTO, "digest": "", "run": run, "msg": msg });
            let aad = request_aad(me, id);
            let sealed = seal(&key, &aad, &serde_json::to_vec(&env).unwrap());
            let back = self.node(to).unwrap().on_message(me, &sealed).unwrap();
            let plain = open(&key, &reply_aad(id, me, &sealed), &back).unwrap();
            let r: ReplyEnvelope = serde_json::from_slice(&plain).unwrap();
            if !first {
                return r.reply;
            }
            run = r.run;
        }
    }

    pub fn index(&self, addr: &str) -> Option<usize> {
        self.devices.iter().position(|d| d.host.id == addr)
    }
}

pub struct NoFinder;
impl Finder for NoFinder {
    fn find(&mut self, _: Duration) -> Vec<SocketAddr> {
        Vec::new()
    }
}

pub struct TestLink {
    pub net: Arc<Net>,
    pub from: usize,
}

impl PeerLink for TestLink {
    fn post(
        &mut self,
        addr: &str,
        path: &str,
        from: Option<&str>,
        body: &[u8],
        _: Duration,
    ) -> Result<Vec<u8>, LinkError> {
        let net = &self.net;
        let to = net.index(addr).ok_or(LinkError::Unreachable)?;
        if !net.up.lock().unwrap().contains(&(self.from, to)) {
            return Err(LinkError::Unreachable);
        }
        let node = net.node(to).ok_or(LinkError::Unreachable)?;
        net.posts.fetch_add(1, SeqCst);
        let before = net.bytes.fetch_add(body.len() as u64, SeqCst);
        let every = net.cut_every.load(SeqCst);
        if every > 0 && before / every != (before + body.len() as u64) / every {
            return Err(LinkError::Unreachable);
        }
        let loss = net.loss.load(SeqCst);
        let dice = if loss > 0 { net.rng.lock().unwrap().next(2 * loss) } else { 99 };
        if dice == 0 {
            return Err(LinkError::Unreachable);
        }
        let r = net
            .guard(to, || match path {
                "/api/peer/x" => node.on_message(from.unwrap(), body),
                _ => node.on_pair(serde_json::from_slice(body).unwrap()).map(|r| serde_json::to_vec(&r).unwrap()),
            })
            .ok_or(LinkError::Unreachable)?;
        let r = r.map_err(|e| {
            LinkError::Status(match e {
                PeerError::Unknown | PeerError::WrongCode { .. } => 401,
                PeerError::Expired => 410,
                PeerError::TooMany => 429,
                PeerError::NeedsUpdate => 409,
                PeerError::Busy => 503,
                _ => 500,
            })
        })?;
        let before = net.bytes.fetch_add(r.len() as u64, SeqCst);
        if every > 0 && before / every != (before + r.len() as u64) / every {
            return Err(LinkError::Unreachable);
        }
        if dice == 1 {
            return Err(LinkError::Unreachable);
        }
        Ok(r)
    }

    fn hello(&mut self, addr: &str) -> Result<FrameCard, LinkError> {
        let to = self.net.index(addr).ok_or(LinkError::Unreachable)?;
        Ok(self.net.devices[to].host.card())
    }
}
