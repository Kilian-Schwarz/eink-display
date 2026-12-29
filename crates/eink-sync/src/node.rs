//! Ein Rahmen im Gleichlauf: Nachrichten beantworten, abgleichen, übernehmen.
//!
//! Wer sich meldet, gleicht in einem Zug beide Richtungen ab. Es genügt also,
//! wenn einer den anderen erreicht. Eine Sperre schützt den Stand; über einen
//! Netzaufruf wird sie nie gehalten, zwei Rahmen können sich nicht verklemmen.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eink_core::*;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::blob::{valid_sha, Blobs};
use crate::crypto::{
    base64, hex, open, random, renewed, reply_aad, request_aad, seal, unbase64, unhex, Once, NONCE,
};
use crate::mirror::MirrorFile;
use crate::model::{Entry, *};
use crate::pair::{valid_card, Asking, Guest};
use crate::wire::*;

/// Unter so viel freiem Platz werden keine Dateien mehr geholt.
pub(crate) const RESERVE: u64 = 200 << 20;
const RETRY: [u64; 5] = [10, 60, 300, 900, 3600];
/// So lange nach der letzten Änderung wird gewartet.
const SETTLE: Duration = Duration::from_secs(2);
/// Lebenszeichen, wenn sonst nichts zu sagen ist.
const IDLE: Duration = Duration::from_secs(6 * 3600);
pub(crate) const CALL: Duration = Duration::from_secs(30);
const ROUNDS: usize = 8;
/// So oft holt ein Start ein unterbrochenes Übernehmen nach.
const MAX_TRIES: u8 = 3;
/// So viele Nachrichten gelten unter einer Kennung, danach kommt eine neue.
const PER_RUN: usize = 1024;
/// So lange gilt eine Kennung: Auch eine abgefangene, nie zugestellte
/// Nachricht verfällt.
const RUN: Duration = Duration::from_secs(600);
/// So oft fragt der Vorgebende nach, wenn der andere beendet hat oder ihn selbst
/// nicht erreicht: „Wieder folgen“ könnte sonst niemand melden.
const ASK: Duration = Duration::from_secs(300);

/// Was der Gleichlauf vom übrigen Programm braucht.
pub trait Host: Send + Sync {
    fn clock(&self) -> Arc<dyn Clock>;
    /// Eigene Karte, mit Adresse.
    fn card(&self) -> FrameCard;
    fn showing(&self) -> Option<String>;
    /// Sprache des Rahmens, für Namen, die als Inhalt gespeichert werden.
    fn lang(&self) -> eink_core::Lang {
        eink_core::Lang::De
    }
    /// Ob gerade Ruhezeit ist: keine Nachricht ohne menschlichen Anlass.
    fn quiet(&self) -> bool;
    /// Takt der Abrufe.
    fn interval(&self) -> Duration;

    fn items(&self) -> Result<BTreeMap<ItemKey, Local>, StoreError>;
    fn apply(&self, puts: &[Put]) -> Vec<Result<Option<Doc>, StoreError>>;
    /// Einmal je Übernahme, danach.
    fn changed(&self, keys: &[ItemKey]);

    fn load(&self) -> Option<Vec<u8>>;
    fn save(&self, bytes: &[u8]) -> Result<(), StoreError>;
    /// Schreibauftrag, der einen Stromausfall übersteht.
    fn journal(&self) -> Option<Vec<u8>>;
    fn set_journal(&self, bytes: Option<&[u8]>) -> Result<(), StoreError>;
    /// Ordner für angefangene Dateien, auf derselben Karte wie die Bilder.
    fn part_dir(&self) -> PathBuf;
    fn free_bytes(&self) -> u64;
    /// Kennzeichen des letzten Rückfalls auf eine ältere Programmversion.
    fn rollback(&self) -> Option<String>;

    /// Platz, den [`Host::backup`] braucht.
    fn backup_bytes(&self) -> u64;
    /// Schreibt `before-sync.tar`.
    fn backup(&self) -> Result<(), StoreError>;
    /// Kopplung steht: wirksame Zeitzone festschreiben.
    fn paired(&self);
    /// Code und Name des Anfragenden groß zeigen; `None` = zurück zum Bild.
    fn show_code(&self, code: Option<(&str, &str)>);
    /// So viele Sekunden steht das Display noch still, bevor es den Code zeichnen
    /// kann: Zwischen zwei Bildern liegt ein Mindestabstand.
    fn code_wait_s(&self) -> u32 {
        0
    }
    fn sources(&self, keys: &[SourceKey], fresh_since: Timestamp) -> Vec<(SourceKey, Fetched)>;
    /// Enthält Zugangsdaten (Home Assistant, WLAN-Code, Adresse eines Kalenders).
    /// Geht nie über das Internet, auch nicht verschlüsselt.
    fn home_only(&self, key: &str, doc: &Doc) -> bool;
    /// `spiegel.json`: Partner mit „Nur das Gezeigte“.
    fn mirror_load(&self) -> Option<Vec<u8>>;
    fn mirror_save(&self, bytes: Option<&[u8]>) -> Result<(), StoreError>;
    /// Was dieser Rahmen vorgibt. `None`: nichts oder nichts, was hinaus darf.
    fn given(&self) -> Option<Shown>;
    /// Grund, aus dem [`Host::given`] gerade nichts liefert.
    fn kept(&self) -> Option<String> {
        None
    }
    /// Der Vorgebende hat sich gemeldet, auch ohne neues Bild.
    fn heard(&self, _from: &str) {}
    /// Datei zu [`Host::given`].
    fn given_file(&self, sha: &str) -> Option<PathBuf>;
    /// Kennung des Stands, der von diesem Partner da ist.
    fn mirrored(&self, from: &str) -> Option<String>;
    fn mirror_has(&self, sha: &str) -> bool;
    /// Neuer Stand samt Dateien, die dafür angekommen sind; sie werden verschoben.
    fn mirror(&self, from: &str, shown: &Shown, files: &[(String, PathBuf)]) -> Result<(), StoreError>;
    fn mirror_mode(&self, id: &str, mode: PeerMode);
    /// Es gibt Arbeit für [`Node::work`]. Darf nicht blockieren.
    fn wake(&self);
    /// Schalter „Andere Rahmen dürfen meine Fotos und Seiten sehen“; leer: nicht gefragt.
    fn may_look(&self) -> Option<bool> {
        None
    }
    /// Alle Fotos, die andere sehen dürfen, das neueste zuerst.
    fn shelf(&self) -> Vec<ShelfPhoto> {
        Vec::new()
    }
    /// Datei und Angaben eines Fotos, wenn es jetzt noch zu sehen ist.
    fn shelf_photo(&self, _id: &str) -> Option<(PathBuf, Doc)> {
        None
    }
    /// Sein Vorschaubild. `make`: fehlt es, darf es gerechnet werden.
    fn shelf_thumb(&self, _id: &str, _make: bool) -> Option<Vec<u8>> {
        None
    }
    /// Alben, die andere sehen dürfen, und die Fotos eines davon.
    fn shelf_albums(&self) -> Vec<ShelfPhoto> {
        Vec::new()
    }
    fn shelf_album(&self, _id: &str) -> Vec<ShelfPhoto> {
        Vec::new()
    }
    /// Der Plan, ohne Ausgeblendetes.
    fn shelf_plan(&self) -> Vec<eink_core::ShelfEntry> {
        Vec::new()
    }
    /// Seiten und eigene Vorlagen, die andere sehen dürfen.
    fn shelf_pages(&self) -> Vec<ShelfPhoto> {
        Vec::new()
    }
    /// Eine davon als Datei, ohne Zugangsdaten und Ausgeblendetes. Bei jedem
    /// Aufruf neu geprüft; hat sich etwas geändert, entsteht eine neue Datei.
    fn shelf_page(&self, _id: &str) -> Option<PathBuf> {
        None
    }
    fn page_thumb(&self, _id: &str) -> Option<Vec<u8>> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    Unreachable,
    Status(u16),
}

pub trait PeerLink: Send {
    fn post(
        &mut self,
        addr: &str,
        path: &str,
        from: Option<&str>,
        body: &[u8],
        limit: Duration,
    ) -> Result<Vec<u8>, LinkError>;
    /// `GET /api/peer/hello`
    fn hello(&mut self, addr: &str) -> Result<FrameCard, LinkError>;
    /// Ob die nächste Nachricht an `id` über das Internet geht. Direkt geht vor:
    /// erst wahr, wenn der direkte Weg gerade gescheitert ist.
    fn far(&self, _id: &str) -> bool {
        false
    }
    fn post_far(&mut self, _id: &str, _body: &[u8], _limit: Duration) -> Result<Vec<u8>, LinkError> {
        Err(LinkError::Unreachable)
    }
    /// Unter der direkten Adresse antwortet jemand anders.
    fn stranger(&mut self, _id: &str) {}
    /// Der andere hat eine neue Adresse: wieder direkt versuchen.
    fn near(&mut self, _id: &str) {}
}

pub trait Finder: Send {
    fn find(&mut self, max: Duration) -> Vec<SocketAddr>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Same,
    /// Nicht erreichbar oder unterbrochen.
    Broken,
    /// Der andere kennt uns nicht mehr.
    Unknown,
    NeedsUpdate,
    /// Beide sind gleich bis auf Dateien, für die der Platz fehlt.
    LowSpace,
    /// Der andere ist gerade selbst dabei.
    Busy,
    /// Einzelne Inhalte lassen sich nicht übernehmen.
    Stuck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fail {
    /// Der andere steht schon auf dieser Art.
    Mode(PeerMode),
    Unreachable,
    Unknown,
    NeedsUpdate,
    NoSpace,
    Busy,
    /// Gibt es dort nicht (mehr).
    Gone,
    /// Hat die eigenen Inhalte schon übernommen.
    Late,
    /// Kannte die Kennung nicht, etwa nach einem Neustart.
    Again,
    Chain,
    /// Der andere zeigt seine Fotos nicht.
    Closed,
    Io,
}

impl From<StoreError> for Fail {
    fn from(e: StoreError) -> Self {
        log::error!("Gleichlauf: {e}");
        Fail::Io
    }
}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        log::error!("Gleichlauf: {e}");
        Fail::Io
    }
}

pub(crate) struct Link {
    pub state: LinkState,
    pub last_ok: Option<Timestamp>,
    /// Wann sich der andere zuletzt von sich aus gemeldet hat.
    pub heard: Option<Duration>,
    pub failures: usize,
    pub next_at: Duration,
    showing: Option<String>,
    done: u32,
    total: u32,
    low: bool,
    /// Die Kennung, die der andere in Anfragen erwartet.
    run: String,
    /// Zuletzt gemeldeter Stand bei „Nur das Gezeigte“.
    pub sent: Option<String>,
    /// Grund des Vorgebenden, warum sein Bild nicht mitkommt.
    pub kept: Option<String>,
    /// Der andere hat das Folgen beendet.
    pub ended: bool,
    /// Der andere erreicht diesen Rahmen nicht von sich aus.
    blocked: bool,
    /// Auf welchem Weg der letzte Kontakt lief.
    way: Option<Way>,
    /// So viel wartet auf das gemeinsame WLAN, siehe [`Host::home_only`].
    held: u32,
    /// Was der andere zum Stöbern sagt.
    pub shelf: Option<ShelfState>,
    /// Über das Internet gilt jede Kennung nur einmal: eine Anfrage nach der anderen.
    turn: Arc<Mutex<()>>,
    /// Gilt über das Internet für genau eine Anfrage: So kann der Server auch
    /// nichts zurückhalten und später nach Neuerem abliefern.
    far_run: String,
}

impl Default for Link {
    fn default() -> Self {
        Link {
            state: LinkState::Unreachable,
            last_ok: None,
            heard: None,
            failures: 0,
            next_at: Duration::ZERO,
            showing: None,
            done: 0,
            total: 0,
            low: false,
            run: String::new(),
            sent: None,
            kept: None,
            ended: false,
            blocked: false,
            way: None,
            held: 0,
            shelf: None,
            turn: Arc::default(),
            far_run: new_run(),
        }
    }
}

pub(crate) struct State {
    pub file: SyncFile,
    /// Neuere `sync.json`: nichts anfassen.
    frozen: bool,
    /// Schlüssel, die es in diesem Prozess schon gab.
    pub seen: BTreeSet<ItemKey>,
    /// Der Datenordner steht auf einem älteren Stand als `sync.json`.
    rolled_back: bool,
    /// Schreiben gescheitert: Was hier steht, ist keine Änderung von Hand.
    suspect: BTreeSet<ItemKey>,
    pub dirty: bool,
    paths: HashMap<String, PathBuf>,
    /// Dateien, die der Vorgebende bringen darf.
    pub expect: HashSet<String>,
    /// `spiegel.json`, wie sie auf der Karte steht.
    mirrors: Option<Vec<u8>>,
    pub links: HashMap<DeviceId, Link>,
    pub guest: Option<Guest>,
    pub asking: Option<Asking>,
    /// Wann zuletzt Codes gezeigt wurden.
    pub codes: Vec<Duration>,
    pub theirs: Option<Amount>,
    pub failed: Option<eink_core::Say>,
    pub join: (u32, u32),
    pub join_at: Duration,
    pub join_failures: usize,
    /// Dateien, die der Übernehmende schon geholt hat, und seit wann.
    pub served: BTreeSet<String>,
    pub given_at: Option<Duration>,
    change_at: Option<Duration>,
    journal_seq: u64,
    /// Nur Anfragen mit dieser Kennung gelten, und jede nur einmal.
    run: String,
    run_since: Duration,
    used: HashSet<[u8; NONCE]>,
}

impl State {
    pub fn change_now(&mut self, mono: Duration) {
        self.change_at = Some(mono);
    }

    /// Ob eine Anfrage neu ist und nicht noch einmal gesendet.
    fn fresh(&mut self, run: &str, nonce: [u8; NONCE], mono: Duration) -> bool {
        let renew = |st: &mut Self| {
            st.used.clear();
            (st.run, st.run_since) = (new_run(), mono);
        };
        if mono.saturating_sub(self.run_since) >= RUN {
            renew(self);
        }
        if run != self.run || !self.used.insert(nonce) {
            return false;
        }
        if self.used.len() >= PER_RUN {
            renew(self);
        }
        true
    }
}

/// `cache/sync/apply.json`: macht das Übernehmen mehrerer Dateien unteilbar.
#[derive(Serialize, Deserialize)]
struct Journal {
    seq: u64,
    steps: Vec<Step>,
    /// Beitritt: Alles Eigene weicht. Gelöscht wird erst, wenn alles da ist.
    #[serde(default)]
    join: bool,
    #[serde(default)]
    remove: Vec<ItemKey>,
    /// So oft hat ihn ein Start schon nachgeholt.
    #[serde(default)]
    tries: u8,
}

#[derive(Clone, Serialize, Deserialize)]
struct Step {
    key: ItemKey,
    doc: Option<Doc>,
    blob: Option<BlobRef>,
    /// Fehlt bei eigenen Inhalten; die bekommen ihren Stempel beim Vergleich.
    entry: Option<(Stamp, Past)>,
    #[serde(default)]
    keep: bool,
}

pub struct Node {
    pub(crate) host: Arc<dyn Host>,
    pub(crate) me: DeviceId,
    pub(crate) state: Mutex<State>,
    pub(crate) blobs: Blobs,
}

impl Node {
    /// Holt einen unterbrochenen Schreibauftrag nach und merkt sich den
    /// Bestand. Vor der Weboberfläche aufrufen, damit keine Änderung
    /// dazwischenkommt.
    pub fn new(host: Arc<dyn Host>) -> Node {
        let me = host.card().id;
        let (file, frozen) = match host.load().map(|b| serde_json::from_slice::<SyncFile>(&b)) {
            None => (SyncFile::new(&me), false),
            Some(Ok(f)) if f.version > 1 => (SyncFile::new(&me), true),
            // Kopierte Karte in einem anderen Gerät: Inhalte ja, Kopplung nein.
            Some(Ok(f)) if f.me != me => (SyncFile { last_ms: f.last_ms, ..SyncFile::new(&me) }, false),
            Some(Ok(f)) => (f, false),
            Some(Err(e)) => {
                log::error!("sync.json ist beschädigt, die Kopplung ist verloren: {e}");
                (SyncFile::new(&me), false)
            }
        };
        let mut file = file;
        let mirrors = host.mirror_load().filter(|_| !frozen);
        let side = mirrors.as_deref().and_then(|b| serde_json::from_slice::<MirrorFile>(b).ok());
        for m in side.filter(|s| s.me == me).into_iter().flat_map(|s| s.peers) {
            match file.peers.iter().position(|p| p.id == m.id) {
                // Inzwischen neu gekoppelt; sonst starb das Programm beim Umstellen.
                Some(at) if file.peers[at].key != m.key => {}
                Some(at) => file.peers[at] = m,
                None => file.peers.push(m),
            }
        }
        let blobs = Blobs::new(host.part_dir());
        let marker = host.rollback();
        let rolled_back = marker.is_some() && marker != file.rollback;
        let node = Node {
            state: Mutex::new(State {
                journal_seq: file.applied,
                dirty: rolled_back && !file.peers.is_empty(),
                file: SyncFile { rollback: marker, ..file },
                frozen,
                seen: BTreeSet::new(),
                rolled_back,
                suspect: BTreeSet::new(),
                paths: HashMap::new(),
                expect: HashSet::new(),
                mirrors,
                links: HashMap::new(),
                guest: None,
                asking: None,
                codes: Vec::new(),
                theirs: None,
                failed: None,
                join: (0, 0),
                join_at: Duration::ZERO,
                join_failures: 0,
                served: BTreeSet::new(),
                given_at: None,
                change_at: None,
                run: new_run(),
                run_since: Duration::ZERO,
                used: HashSet::new(),
            }),
            me,
            host,
            blobs,
        };
        if !frozen {
            node.recover();
        }
        node.blobs.clean();
        node
    }

    fn recover(&self) {
        let mut st = self.lock();
        let journal = self.host.journal().and_then(|b| serde_json::from_slice::<Journal>(&b).ok());
        let due = journal.filter(|j| j.seq > st.file.applied && !st.file.peers.is_empty());
        if let Some(mut j) = due.filter(|j| {
            let go = j.tries < MAX_TRIES;
            if !go {
                log::error!("ein Übernehmen ist {MAX_TRIES}-mal gescheitert und entfällt");
            }
            go
        }) {
            log::info!("hole ein unterbrochenes Übernehmen nach ({} Inhalte)", j.steps.len());
            // Erst zählen: Stirbt das Programm daran, soll es nicht ewig so weitergehen.
            j.tries += 1;
            let counted = serde_json::to_vec(&j).is_ok_and(|b| self.host.set_journal(Some(&b)).is_ok());
            if !counted {
                log::error!("Schreibauftrag: Versuch nicht gezählt");
            }
            self.run(&mut st, j, None);
        } else {
            self.clear_journal();
        }
        if Self::sharing(&st) {
            if let Err(e) = self.refresh(&mut st) {
                log::error!("Gleichlauf: {e}");
            }
            self.save(&mut st);
        }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn mono(&self) -> Duration {
        self.host.clock().mono()
    }

    pub(crate) fn synced_now(&self) -> Option<Timestamp> {
        let c = self.host.clock();
        c.synced().then(|| c.now())
    }

    /// Schreibt `sync.json`, wenn sich etwas geändert hat.
    pub(crate) fn save(&self, st: &mut State) -> bool {
        if !st.dirty || st.frozen {
            return true;
        }
        let (full, mirrors): (Vec<Peer>, Vec<Peer>) = std::mem::take(&mut st.file.peers).into_iter().partition(|p| p.mode.is_all());
        st.file.peers = full;
        let main = serde_json::to_vec(&st.file);
        let side = MirrorFile { me: self.me.clone(), peers: mirrors };
        let bytes = if side.peers.is_empty() { Ok(None) } else { serde_json::to_vec(&side).map(Some) };
        st.file.peers.extend(side.peers);
        let saved = main.and_then(|m| Ok((m, bytes?))).map_err(|e| StoreError::Io(e.to_string())).and_then(|(main, side)| {
            // Vor `sync.json`, damit beim Umstellen kein Partner verloren geht.
            if side.is_some() && side != st.mirrors {
                self.host.mirror_save(side.as_deref())?;
                st.mirrors.clone_from(&side);
            }
            self.host.save(&main)?;
            if side != st.mirrors {
                self.host.mirror_save(None)?;
                st.mirrors = None;
            }
            Ok(())
        });
        match saved {
            Ok(()) => st.dirty = false,
            Err(e) => log::error!("sync.json: {e}"),
        }
        !st.dirty
    }

    fn clear_journal(&self) {
        if let Err(e) = self.host.set_journal(None) {
            log::error!("Schreibauftrag: {e}");
        }
    }

    pub fn coupled(&self) -> bool {
        !self.lock().file.peers.is_empty()
    }

    /// Wem dieser Rahmen gerade folgt.
    pub fn leader(&self) -> Option<DeviceId> {
        self.lock().file.peers.iter().find(|p| p.mode == PeerMode::Follow && !p.paused).map(|p| p.id.clone())
    }

    pub fn digest(&self) -> String {
        digest(&self.lock().file.entries, crate::PROTO)
    }

    /// Kleinste Kennung unter allen Partnern und diesem Rahmen; ohne Partner
    /// `None`. Bestimmt den gemeinsamen Abruftakt.
    pub fn smallest(&self) -> Option<DeviceId> {
        let st = self.lock();
        let ready = st.file.peers.iter().filter(|p| p.ready && p.mode.is_all()).map(|p| &p.id);
        ready.min().map(|id| id.min(&self.me).clone())
    }

    // --- Bestand ---

    /// Vergleicht den Bestand mit `sync.json`. Jede Auskunft an andere beginnt
    /// damit, Stempel und Inhalt gehören deshalb immer zusammen.
    pub(crate) fn refresh(&self, st: &mut State) -> Result<(BTreeMap<ItemKey, Local>, Scan), StoreError> {
        let items = self.host.items()?;
        let mut blobs = BTreeMap::new();
        st.paths.clear();
        for (key, local) in &items {
            let Some(b) = &local.blob else { continue };
            let known = st.file.entries.get(key).filter(|e| e.blob_modified == Some(b.modified));
            let r = match known.and_then(|e| e.blob.clone()).filter(|r| r.size == b.size) {
                Some(r) => r,
                None => {
                    let sha256 = self.blobs.sum(&b.path).map_err(|e| StoreError::Io(e.to_string()))?;
                    BlobRef { sha256, size: b.size }
                }
            };
            st.paths.insert(r.sha256.clone(), b.path.clone());
            blobs.insert(key.clone(), r);
        }
        let now = self.synced_now();
        let suspect = std::mem::take(&mut st.suspect);
        let distrust = |k: &str| st.rolled_back || suspect.contains(k);
        let out = scan(&mut st.file, &items, &blobs, &st.seen, now, &distrust);
        st.rolled_back = false;
        st.seen = items.keys().cloned().collect();
        st.dirty |= !out.changed.is_empty() || !out.damaged.is_empty();
        for (key, local) in &items {
            let modified = local.blob.as_ref().map(|b| b.modified);
            if let Some(e) = st.file.entries.get_mut(key).filter(|e| e.blob_modified != modified) {
                e.blob_modified = modified;
                st.dirty = true;
            }
        }
        // Ein Stempel geht erst hinaus, wenn er auf der Karte steht: Nach einem
        // Stromausfall bekäme dieselbe Änderung sonst einen zweiten, womöglich
        // kleineren, und spätere Änderungen verlören dagegen ohne Hinweis. Auch
        // eine vergessene Löschung käme wieder.
        if !out.changed.is_empty() && !self.save(st) {
            return Err(StoreError::Io("Stempel nicht gesichert".into()));
        }
        Ok((items, out))
    }

    fn item(st: &State, key: &str, items: &BTreeMap<ItemKey, Local>) -> Option<Item> {
        let e = st.file.entries.get(key)?;
        let doc = if e.deleted { None } else { Some(items.get(key)?.doc.clone()).filter(|d| !d.is_null()).map(Some)? };
        Some(Item { key: key.into(), stamp: e.stamp.clone(), past: e.past.clone(), doc, blob: e.blob.clone() })
    }

    pub(crate) fn amount(items: &BTreeMap<ItemKey, Local>) -> Amount {
        let photo = |(k, l): &(&String, &Local)| k.starts_with("photo/") && l.doc["trashed"].is_null();
        Amount {
            pages: items.keys().filter(|k| k.starts_with("design/")).count() as u32,
            photos: items.iter().filter(photo).count() as u32,
        }
    }

    // --- Übernehmen ---

    /// Führt fremde Fassungen mit dem Bestand zusammen.
    fn take(&self, st: &mut State, mut theirs: Vec<Item>) -> Result<(), StoreError> {
        let (items, _) = self.refresh(st)?;
        theirs.retain(|i| {
            rank(&i.key).is_some()
                && (0..=MAX_MS).contains(&i.stamp.ms)
                && i.past.len() <= MAX_PAST
                && i.blob.as_ref().is_none_or(|b| valid_sha(&b.sha256) && b.size <= MAX_BLOB)
        });
        theirs.sort_by_key(|i| rank(&i.key));
        let (mut steps, mut lost) = (Vec::new(), Vec::new());
        let mut done = false;
        for t in theirs {
            let mine = st.file.entries.get(&t.key).cloned();
            let Merge::Take { lost: conflict } = merge(mine.as_ref(), &t) else { continue };
            let local = items.get(&t.key);
            let mine_sha = mine.as_ref().and_then(|e| e.blob.as_ref()).map(|b| &b.sha256);
            let conflict = conflict && local.is_some_and(|l| Some(&l.doc) != t.doc.as_ref());

            let Some(doc) = &t.doc else {
                if single(&t.key) {
                    continue;
                }
                st.file.note(&t.stamp);
                let revivable = t.key.starts_with("font/")
                    || (t.key.starts_with("photo/") && local.is_some_and(|l| l.doc["trashed"].is_null()));
                if let (true, true, Some(l)) = (conflict, revivable, local) {
                    // Dort gelöscht, hier inzwischen geändert: Das Bild kommt
                    // auf beiden in den Papierkorb statt zu verschwinden.
                    let mut doc = l.doc.clone();
                    if t.key.starts_with("photo/") {
                        let at = self.host.clock().now();
                        doc["trashed"] = serde_json::json!({ "deleted_at": at, "albums": [] });
                    }
                    let now = self.synced_now();
                    steps.push(Step {
                        entry: Some((st.file.stamp(now), after(&t.stamp, &t.past))),
                        key: t.key,
                        doc: Some(doc),
                        blob: mine.and_then(|e| e.blob),
                        keep: false,
                    });
                    continue;
                }
                if local.is_none() {
                    st.file.entries.insert(t.key, Entry {
                        stamp: t.stamp,
                        past: t.past,
                        seen: String::new(),
                        blob: None,
                        blob_modified: None,
                        deleted: true,
                        pending: false,
                    });
                    (st.dirty, done) = (true, true);
                    continue;
                }
                if conflict {
                    lost.push((t.key.clone(), t.stamp.by.clone()));
                }
                steps.push(Step { entry: Some((t.stamp, t.past)), key: t.key, doc: None, blob: None, keep: false });
                continue;
            };
            if let Some(b) = &t.blob {
                if mine_sha != Some(&b.sha256) {
                    if !self.blobs.complete(&b.sha256, b.size) {
                        continue;
                    }
                    if let Some(step) = self.rescue(&t.key, local, mine.as_ref())? {
                        steps.push(step);
                    }
                }
            } else if t.key.starts_with("photo/") || t.key.starts_with("font/") {
                continue;
            }
            st.file.note(&t.stamp);
            if conflict && t.key != "override" {
                lost.push((t.key.clone(), t.stamp.by.clone()));
            }
            steps.push(Step {
                entry: Some((t.stamp, t.past)),
                doc: Some(doc.clone()),
                key: t.key,
                blob: t.blob,
                keep: conflict,
            });
        }
        if steps.is_empty() {
            if done {
                self.save(st);
            }
            return Ok(());
        }
        // Vor dem Überschreiben, damit auch ein Stromausfall nichts verliert.
        let conflicts = !lost.is_empty();
        for (key, by) in lost {
            if let Some(l) = items.get(&key) {
                self.lose(st, &key, &l.doc, &by);
            }
        }
        if conflicts && !self.save(st) {
            return Err(StoreError::Io("Fassungen nicht gesichert".into()));
        }
        st.journal_seq += 1;
        let j = Journal { seq: st.journal_seq, steps, join: false, remove: Vec::new(), tries: 0 };
        // Alles andere steht in einer einzigen Datei und ist schon unteilbar.
        if j.steps.iter().any(|s| s.blob.is_some() || s.key == "settings") {
            let bytes = serde_json::to_vec(&j).map_err(|e| StoreError::Io(e.to_string()))?;
            self.host.set_journal(Some(&bytes))?;
        }
        // Unter neuem Namen Gerettetes braucht gleich seinen Stempel, sonst
        // gälten beide Rahmen als gleich, bis hier wieder jemand etwas ändert.
        let rescued = j.steps.iter().any(|s| s.entry.is_none());
        self.run(st, j, Some(&items));
        if rescued || !st.suspect.is_empty() {
            self.refresh(st)?;
            self.save(st);
        }
        Ok(())
    }

    /// Gleicher Name, anderes Bild: Das eigene bleibt unter neuem Namen.
    fn rescue(&self, key: &str, local: Option<&Local>, mine: Option<&Entry>) -> Result<Option<Step>, StoreError> {
        let (Some(l), Some(r)) = (local, mine.and_then(|e| e.blob.clone())) else { return Ok(None) };
        let Some(b) = &l.blob else { return Ok(None) };
        let (kind, name) = key.split_once('/').unwrap_or((key, ""));
        let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "jpg"));
        let stem: String = stem.chars().take(150).collect();
        let name = format!("{stem}-{}.{ext}", &r.sha256[..8]);
        let mut doc = l.doc.clone();
        let place = if kind == "photo" { &mut doc["meta"]["filename"] } else { &mut doc["filename"] };
        *place = name.clone().into();
        self.blobs.adopt(&b.path, &r.sha256).map_err(|e| StoreError::Io(e.to_string()))?;
        Ok(Some(Step { key: format!("{kind}/{name}"), doc: Some(doc), blob: Some(r), entry: None, keep: false }))
    }

    fn lose(&self, st: &mut State, key: &str, doc: &Doc, by: &str) {
        let won_by = st.file.peers.iter().find(|p| p.id == by).map(|p| p.name.clone());
        let id = st.file.next_lost;
        st.file.next_lost = id.wrapping_add(1);
        st.file.lost.push(Lost {
            id,
            key: key.into(),
            label: label(key, doc).de,
            at: self.host.clock().now(),
            won_by: won_by.unwrap_or_else(|| "einem anderen Rahmen".into()),
            doc: Some(doc.clone()),
        });
        let extra = st.file.lost.len().saturating_sub(MAX_LOST);
        st.file.lost.drain(..extra);
        st.dirty = true;
    }

    /// Schreibt die Inhalte, danach `sync.json`, danach verfällt der Auftrag.
    /// `items`: erwarteter Bestand; `None` nach einem Neustart.
    fn run(&self, st: &mut State, j: Journal, items: Option<&BTreeMap<ItemKey, Local>>) {
        if j.join {
            st.file.entries.clear();
            st.seen.clear();
        }
        // Dasselbe Bild unter mehreren Namen: Jeder Auftrag verschiebt seine
        // Datei, braucht also eine eigene.
        let mut uses: HashMap<&str, usize> = HashMap::new();
        let files: Vec<Option<PathBuf>> = j
            .steps
            .iter()
            .map(|s| {
                let sha = s.blob.as_ref()?.sha256.as_str();
                let n = uses.entry(sha).or_default();
                *n += 1;
                self.blobs.nth(sha, *n - 1)
            })
            .collect();
        let puts: Vec<Put> = j
            .steps
            .iter()
            .zip(files)
            .map(|(s, blob)| Put {
                key: s.key.clone(),
                doc: s.doc.clone(),
                blob,
                was: items
                    .filter(|_| s.entry.is_some())
                    .map(|i| i.get(&s.key).map(|l| l.doc.clone())),
                keep: s.keep,
            })
            .collect();
        let results = self.host.apply(&puts);
        let mut done = BTreeSet::new();
        for (s, r) in j.steps.iter().zip(results) {
            let own = match r {
                Ok(own) => own,
                // Inzwischen von Hand geändert: beim nächsten Vergleich.
                Err(StoreError::Conflict) => continue,
                Err(e) => {
                    let kind = s.key.split('/').next().unwrap_or_default();
                    log::warn!("Gleichlauf: {kind} nicht übernommen: {e}");
                    st.suspect.insert(s.key.clone());
                    continue;
                }
            };
            done.insert(s.key.clone());
            if let Some(b) = &s.blob {
                self.blobs.forget(&b.sha256);
            }
            let Some((stamp, past)) = &s.entry else { continue };
            st.file.note(stamp);
            let entry = Entry {
                seen: own.as_ref().map_or_else(String::new, |d| content_hash(d, s.blob.as_ref())),
                stamp: stamp.clone(),
                past: past.clone(),
                blob: s.blob.clone(),
                blob_modified: None,
                deleted: own.is_none(),
                pending: stamp.by == self.me && !j.join,
            };
            if own.is_some() {
                st.seen.insert(s.key.clone());
            }
            st.file.entries.insert(s.key.clone(), entry);
        }
        // Beim Beitritt weicht Eigenes erst, wenn wirklich alles da ist.
        if j.join && done.len() == j.steps.iter().map(|s| &s.key).collect::<BTreeSet<_>>().len() {
            let puts: Vec<Put> = j
                .remove
                .iter()
                .map(|k| Put { key: k.clone(), doc: None, blob: None, was: None, keep: false })
                .collect();
            for r in self.host.apply(&puts) {
                if let Err(e) = r {
                    log::warn!("Gleichlauf: alter Inhalt bleibt: {e}");
                }
            }
        }
        if j.join {
            let from = st.file.joining.take();
            for p in st.file.peers.iter_mut().filter(|p| Some(&p.id) == from.as_ref()) {
                p.ready = true;
            }
        }
        st.file.applied = j.seq;
        st.journal_seq = st.journal_seq.max(j.seq);
        st.dirty = true;
        self.save(st);
        self.clear_journal();
        let keys: Vec<ItemKey> = done.iter().cloned().collect();
        if !keys.is_empty() {
            self.host.changed(&keys);
        }
    }

    /// "Meine Fassung nehmen".
    pub fn restore_lost(&self, id: u32) -> Result<(), PeerError> {
        let mut st = self.lock();
        let at = st.file.lost.iter().position(|l| l.id == id).ok_or(PeerError::NotFound)?;
        let lost = st.file.lost[at].clone();
        self.refresh(&mut st).map_err(|_| PeerError::Io)?;
        let put = Put { key: lost.key.clone(), doc: lost.doc, blob: None, was: None, keep: true };
        match self.host.apply(&[put]).pop() {
            Some(Ok(_)) => {}
            Some(Err(StoreError::NotFound)) => return Err(PeerError::NotFound),
            _ => return Err(PeerError::Io),
        }
        st.file.lost.remove(at);
        st.dirty = true;
        self.refresh(&mut st).map_err(|_| PeerError::Io)?;
        self.save(&mut st);
        self.contact_all(&mut st);
        drop(st);
        self.host.changed(&[lost.key]);
        self.host.wake();
        Ok(())
    }

    pub fn dismiss_lost(&self, id: u32) -> Result<(), PeerError> {
        let mut st = self.lock();
        let at = st.file.lost.iter().position(|l| l.id == id).ok_or(PeerError::NotFound)?;
        st.file.lost.remove(at);
        st.dirty = true;
        self.save(&mut st);
        Ok(())
    }

    // --- Antworten ---

    pub fn knows(&self, id: &str) -> bool {
        self.lock().file.peers.iter().any(|p| p.id == id)
    }

    pub fn on_message(&self, from: &str, sealed: &[u8]) -> Result<Vec<u8>, PeerError> {
        self.on_message_by(from, sealed, Way::Wifi)
    }

    /// Wie [`Node::on_message`], über den Server gekommen.
    pub fn on_message_far(&self, from: &str, sealed: &[u8]) -> Result<Vec<u8>, PeerError> {
        self.on_message_by(from, sealed, Way::Internet)
    }

    fn on_message_by(&self, from: &str, sealed: &[u8], way: Way) -> Result<Vec<u8>, PeerError> {
        let (old, pending) = self.keys_of(from).ok_or(PeerError::Unknown)?;
        let aad = request_aad(from, &self.me);
        let (key, plain) = match (open(&old, &aad, sealed), pending) {
            (Some(p), _) => (old, p),
            (None, Some(new)) => {
                let p = open(&new, &aad, sealed).ok_or(PeerError::Unknown)?;
                self.promote(from, &new);
                (new, p)
            }
            (None, None) => return Err(PeerError::Unknown),
        };
        let nonce = sealed.get(..NONCE).and_then(|n| n.try_into().ok()).ok_or(PeerError::Unknown)?;
        let (reply, proto) = self.answer(from, &plain, nonce, way);
        let mut st = self.lock();
        let blocked = st.links.get(from).is_some_and(|l| l.failures > 0);
        let digest = digest(&st.file.entries, proto);
        let run = match way {
            Way::Wifi => st.run.clone(),
            Way::Internet => st.links.entry(from.into()).or_default().far_run.clone(),
        };
        let all = st.file.peers.iter().all(|p| p.id != from || p.mode.is_all());
        let (paused, apart) = st.file.peers.iter().find(|p| p.id == from).map_or((false, false), |p| (p.paused, p.apart));
        drop(st);
        let showing = self.host.showing().filter(|_| all);
        let env = ReplyEnvelope { proto, can: crate::PROTO, card: Some(self.own_card()), digest, showing, blocked, paused, apart, run, shelf: Some(self.may_look()), reply };
        let bytes = serde_json::to_vec(&env).map_err(|_| PeerError::Io)?;
        Ok(seal(&key, &reply_aad(&self.me, from, sealed), &bytes))
    }

    /// Der geltende Schlüssel und, während eines Wechsels, der neue.
    fn keys_of(&self, id: &str) -> Option<([u8; 32], Option<[u8; 32]>)> {
        let st = self.lock();
        let p = st.file.peers.iter().find(|p| p.id == id)?;
        Some((unhex(&p.key)?, p.pending.as_deref().and_then(unhex)))
    }

    /// Der andere hat den neuen Schlüssel benutzt: Der alte gilt nicht mehr.
    fn promote(&self, id: &str, new: &[u8; 32]) {
        let mut st = self.lock();
        let new = hex(new);
        if let Some(p) = st.file.peers.iter_mut().find(|p| p.id == id && p.pending.as_deref() == Some(new.as_str())) {
            p.promote();
            st.dirty = true;
            self.save(&mut st);
        }
    }

    /// Handelt einen neuen Schlüssel aus, wenn einer fällig ist.
    pub(crate) fn rekey(&self, id: &str, link: &mut dyn PeerLink) -> Result<(), Fail> {
        let old = {
            let st = self.lock();
            let due = st.file.peers.iter().find(|p| p.id == id && p.renew && p.ready && p.pending.is_none());
            let Some(p) = due else { return Ok(()) };
            unhex::<32>(&p.key).ok_or(Fail::Unknown)?
        };
        let once = Once::new().ok_or(Fail::Io)?;
        let reply = match self.call(id, PeerMsg::Rekey { pk: hex(&once.public) }, link, CALL) {
            // Eine ältere Fassung kennt das nicht. Nach ihrem Update klappt es.
            Err(Fail::Io) => return Ok(()),
            r => r?.reply,
        };
        let PeerReply::Rekeyed { pk } = reply else { return Err(Fail::Io) };
        let fresh = unhex(&pk).and_then(|pk| once.agree(&pk)).ok_or(Fail::Io)?;
        let mut st = self.lock();
        for p in st.file.peers.iter_mut().filter(|p| p.id == id) {
            (p.pending, p.mine, p.renew) = (Some(hex(&renewed(&old, &fresh, &self.me, id))), true, false);
        }
        st.dirty = true;
        self.save(&mut st);
        Ok(())
    }

    /// Lässt mit allen Partnern neue Schlüssel entstehen und nimmt einen gezeigten Code weg.
    pub fn renew(&self) {
        let mut st = self.lock();
        let shown = st.guest.take().is_some();
        self.renew_all(&mut st);
        self.save(&mut st);
        drop(st);
        if shown {
            self.host.show_code(None);
        }
        self.host.wake();
    }

    fn renew_all(&self, st: &mut State) {
        st.file.peers.iter_mut().for_each(|p| p.renew = true);
        st.dirty = true;
        self.contact_all(st);
    }

    fn own_card(&self) -> FrameCard {
        FrameCard { addr: String::new(), ..self.host.card() }
    }

    /// Was der andere über sich sagt: Name, Display und Protokollfassung. Beides
    /// ändert sich auch nach dem Koppeln.
    fn learn(&self, st: &mut State, id: &str, proto: u32, can: u32, card: Option<&FrameCard>) {
        let Some(p) = st.file.peers.iter_mut().find(|p| p.id == id) else { return };
        let proto = can.max(proto).clamp(1, crate::PROTO);
        let mut new = p.proto != proto;
        p.proto = proto;
        if let Some(c) = card.filter(|c| c.id == id && valid_card(c) && (p.name != c.name || p.panel != c.panel)) {
            p.name.clone_from(&c.name);
            p.panel.clone_from(&c.panel);
            new = true;
        }
        st.dirty |= new;
    }

    /// Dass jeder seins zeigt, weiß zuerst nur, wer es umgestellt hat.
    fn learn_apart(st: &mut State, id: &str, apart: bool) {
        if let Some(p) = st.file.peers.iter_mut().find(|p| p.id == id && p.mode == PeerMode::Lead && p.apart != apart) {
            p.apart = apart;
            st.dirty = true;
        }
    }

    /// Die Antwort und die Fassung, in der sie gilt.
    fn answer(&self, from: &str, plain: &[u8], nonce: [u8; NONCE], way: Way) -> (PeerReply, u32) {
        let (mut reply, proto) = self.answer_in(from, plain, nonce, way);
        if let (Way::Internet, PeerReply::Items { items }) = (way, &mut reply) {
            items.retain(|i| !self.stays_home(i));
        }
        (reply, common_proto(proto).unwrap_or(crate::PROTO))
    }

    fn answer_in(&self, from: &str, plain: &[u8], nonce: [u8; NONCE], way: Way) -> (PeerReply, u32) {
        #[derive(Deserialize)]
        struct Version {
            proto: u32,
            #[serde(default)]
            run: String,
        }
        let (proto, run) = serde_json::from_slice::<Version>(plain).map_or((0, String::new()), |v| (v.proto, v.run));
        let no = |code: &str| (PeerReply::Refused { code: code.into() }, proto);
        let mono = self.mono();
        let fresh = match way {
            Way::Wifi => self.lock().fresh(&run, nonce, mono),
            Way::Internet => self.link(from, |l| {
                let fresh = l.far_run == run;
                if fresh {
                    l.far_run = new_run();
                }
                fresh
            }),
        };
        if common_proto(proto).is_none() {
            if fresh {
                self.link(from, |l| l.state = LinkState::NeedsUpdate { who: outdated(proto, from, &self.me) });
            }
            return no("needs_update");
        }
        if !fresh {
            // Vor allem anderen: Auch Adresse und „zuletzt gehört“ bleiben, wie sie sind.
            return no("again");
        }
        let Ok(env) = serde_json::from_slice::<Envelope>(plain) else { return no("bad_message") };
        let mut st = self.lock();
        let joining = st.file.joining.is_some();
        let Some(peer) = st.file.peers.iter_mut().find(|p| p.id == from) else { return no("bad_message") };
        let ready = peer.ready;
        if !peer.fixed_addr && !env.addr.is_empty() && env.addr.len() < 256 && peer.addr != env.addr {
            peer.addr.clone_from(&env.addr);
            st.dirty = true;
        }
        self.learn(&mut st, from, env.proto, env.can, env.card.as_ref());
        Self::learn_apart(&mut st, from, env.apart);
        let l = st.links.entry(from.into()).or_default();
        l.heard = Some(mono);
        l.way = Some(way);
        l.last_ok = Some(self.host.clock().now());
        l.showing.clone_from(&env.showing);
        l.shelf = Some(crate::shelf::state(env.shelf));
        (l.ended, l.blocked) = (env.paused, env.blocked);
        if l.failures > 0 {
            // Er ist wieder da: gleich versuchen statt in einer Stunde.
            l.next_at = mono;
            self.host.wake();
        }
        let again = matches!(env.msg, PeerMsg::Adopt) && st.file.joining.as_deref() == Some(from);
        if joining && !again && !matches!(env.msg, PeerMsg::Bye | PeerMsg::Sources { .. }) {
            return no("busy");
        }
        let mode = st.file.peers.iter().find(|p| p.id == from).map_or(PeerMode::All, |p| p.mode);
        if env.msg.browses() {
            self.save(&mut st);
            drop(st);
            return (self.answer_shelf(ready, env.msg), proto);
        }
        // Mit „Nur das Gezeigte“ bleiben Sammlung und Plan für den anderen zu.
        let open = match &env.msg {
            PeerMsg::Mode { .. } | PeerMsg::Rekey { .. } | PeerMsg::Bye => true,
            PeerMsg::Shown { .. } => mode == PeerMode::Follow,
            PeerMsg::Given { .. } => mode == PeerMode::Lead,
            PeerMsg::Push { sha256, .. } => mode.is_all() || mode == PeerMode::Follow && st.expect.contains(sha256),
            PeerMsg::Blob { .. } => mode != PeerMode::Follow,
            _ => mode.is_all(),
        };
        if !open {
            // Meine Art steht dabei: Ging beim Umstellen die Antwort verloren, zieht der andere nach.
            return no(match mode {
                PeerMode::All => "mode",
                PeerMode::Lead => "mode_lead",
                PeerMode::Follow => "mode_follow",
            });
        }
        let failed = |e: StoreError| {
            log::error!("Gleichlauf: {e}");
            no("io")
        };
        match env.msg {
            PeerMsg::Changed { items } => {
                let Some(peer) = st.file.peers.iter_mut().find(|p| p.id == from) else { return no("bad_message") };
                if peer.choose {
                    return no("busy");
                }
                if !ready {
                    // Der andere hat alles übernommen.
                    peer.ready = true;
                    st.given_at = None;
                    st.served.clear();
                    st.dirty = true;
                    st.links.entry(from.into()).or_default().next_at = mono;
                    self.host.wake();
                }
                // Ohne Anlass kein Blick auf die Karte.
                if items.is_empty() && env.digest == digest(&st.file.entries, env.proto) {
                    self.save(&mut st);
                    return (PeerReply::Ok, proto);
                }
                let known = env.digest.clone();
                if let Err(e) = self.take(&mut st, items) {
                    return failed(e);
                }
                if known == digest(&st.file.entries, env.proto) {
                    self.confirm(&mut st, from);
                }
                self.save(&mut st);
                (PeerReply::Ok, proto)
            }
            PeerMsg::Index => match self.refresh(&mut st) {
                Ok((items, _)) => {
                    let far = way == Way::Internet;
                    let home = |k: &ItemKey| far && Self::item(&st, k, &items).is_some_and(|i| self.stays_home(&i));
                    let heads = current(&st.file.entries, env.proto).map(|(k, e)| Head { home: home(k), ..e.head(k) }).collect();
                    (PeerReply::Index { heads, amount: Self::amount(&items) }, proto)
                }
                Err(e) => failed(e),
            },
            PeerMsg::Get { keys } => match self.refresh(&mut st) {
                Ok((items, _)) => {
                    let found = keys.iter().take(1000).filter_map(|k| Self::item(&st, k, &items));
                    (PeerReply::Items { items: batch(found) }, proto)
                }
                Err(e) => failed(e),
            },
            PeerMsg::Mode { lead } => match self.on_mode(&mut st, from, &lead) {
                Ok(mode) => {
                    drop(st);
                    self.host.mirror_mode(from, mode);
                    self.host.wake();
                    (PeerReply::Ok, proto)
                }
                Err(code) => no(code),
            },
            PeerMsg::Shown { shown, kept } => {
                self.save(&mut st);
                drop(st);
                self.on_shown(from, shown, kept).map_or_else(no, |r| (r, proto))
            }
            PeerMsg::Given { rev } => {
                self.save(&mut st);
                drop(st);
                let shown = self.host.given().filter(|s| !env.paused && Some(&s.rev) != rev.as_ref());
                (PeerReply::Shown { shown, kept: self.host.kept() }, proto)
            }
            PeerMsg::Blob { sha256, offset } if mode == PeerMode::Lead => {
                drop(st);
                match self.given_blob(&sha256, offset) {
                    Some((data, end)) => (PeerReply::Blob { data: base64(&data), end }, proto),
                    None => no("gone"),
                }
            }
            PeerMsg::Blob { sha256, offset } => {
                let read = |st: &State| Blobs::read(st.paths.get(&sha256)?, offset).ok();
                let mut got = read(&st);
                if got.is_none() {
                    // Inzwischen verschoben, etwa in den Papierkorb?
                    let _ = self.refresh(&mut st);
                    got = read(&st);
                }
                let Some((data, end)) = got else { return no("gone") };
                if end && !ready {
                    st.served.insert(sha256);
                }
                drop(st);
                (PeerReply::Blob { data: base64(&data), end }, proto)
            }
            PeerMsg::Push { sha256, size, offset, data } => {
                drop(st);
                if !valid_sha(&sha256) || size > MAX_BLOB {
                    return no("bad_message");
                }
                if self.host.free_bytes() < RESERVE + size {
                    self.link(from, |l| l.low = true);
                    return no("no_space");
                }
                let Some(data) = unbase64(&data) else { return no("bad_message") };
                if data.is_empty() && self.blobs.have(&sha256, size).is_ok_and(|n| n < size) {
                    // Dasselbe Bild liegt hier schon unter anderem Namen.
                    let own = self.lock().paths.get(&sha256).cloned();
                    if let Some(p) = own {
                        let _ = self.blobs.adopt(&p, &sha256);
                    }
                }
                match self.blobs.append(&sha256, size, offset, &data) {
                    Ok(size) => (PeerReply::Have { size }, proto),
                    Err(e) => failed(StoreError::Io(e.to_string())),
                }
            }
            PeerMsg::Look { .. } | PeerMsg::Peek { .. } | PeerMsg::Open { .. } | PeerMsg::Piece { .. } => no("bad_message"),
            // Die Fragen nennen Adressen, die Antworten Termine.
            PeerMsg::Sources { .. } if way == Way::Internet => no("home"),
            PeerMsg::Sources { keys, fresh_since } => {
                drop(st);
                let mut size = 0;
                let mut found = self.host.sources(&keys[..keys.len().min(64)], fresh_since);
                found.retain(|(_, f)| {
                    size += serde_json::to_vec(f).map_or(usize::MAX / 4, |b| b.len());
                    size <= BATCH
                });
                (PeerReply::Sources { found }, proto)
            }
            PeerMsg::Adopt => {
                if ready {
                    return no("late");
                }
                if joining {
                    // Der andere hat unser Ja nicht mehr mitbekommen.
                    return (PeerReply::Ok, proto);
                }
                if self.host.free_bytes() < RESERVE + self.host.backup_bytes() {
                    return no("no_space");
                }
                st.file.joining = Some(from.into());
                st.join = (0, 0);
                st.join_at = Duration::ZERO;
                st.join_failures = 0;
                st.dirty = true;
                self.save(&mut st);
                self.host.wake();
                (PeerReply::Ok, proto)
            }
            PeerMsg::Rekey { pk } => {
                let made = Once::new().and_then(|o| {
                    let public = hex(&o.public);
                    Some((public, o.agree(&unhex(&pk)?)?))
                });
                let peer = st.file.peers.iter_mut().find(|p| p.id == from && p.ready);
                let (Some((public, fresh)), Some(peer)) = (made, peer) else { return no("busy") };
                let Some(old) = unhex(&peer.key) else { return no("busy") };
                (peer.pending, peer.mine, peer.renew) = (Some(hex(&renewed(&old, &fresh, from, &self.me))), false, false);
                st.dirty = true;
                // Erst gespeichert, dann zugesagt: Der andere benutzt ihn gleich.
                if !self.save(&mut st) {
                    return no("busy");
                }
                (PeerReply::Rekeyed { pk: public }, proto)
            }
            PeerMsg::Bye => {
                self.drop_peer(&mut st, from);
                (PeerReply::Ok, proto)
            }
        }
    }

    pub(crate) fn link<R>(&self, id: &str, f: impl FnOnce(&mut Link) -> R) -> R {
        f(self.lock().links.entry(id.into()).or_default())
    }

    /// Beide haben denselben Stand.
    fn confirm(&self, st: &mut State, id: &str) {
        for e in st.file.entries.values_mut().filter(|e| e.pending) {
            e.pending = false;
            st.dirty = true;
        }
        let last = st.file.last_ms;
        if let Some(p) = st.file.peers.iter_mut().find(|p| p.id == id && p.same_ms != Some(last)) {
            p.same_ms = Some(last);
            st.dirty = true;
        }
        let l = st.links.entry(id.into()).or_default();
        (l.state, l.low, l.done, l.total, l.held) = (LinkState::Same, false, 0, 0, 0);
    }

    pub(crate) fn drop_peer(&self, st: &mut State, id: &str) {
        st.file.peers.retain(|p| p.id != id);
        st.links.remove(id);
        if st.file.joining.as_deref() == Some(id) {
            st.file.joining = None;
        }
        if !Self::sharing(st) {
            // Der letzte Stempel bleibt, damit spätere nie älter sind.
            st.file.entries.clear();
            st.seen.clear();
        }
        self.renew_all(st);
        self.save(st);
        self.host.mirror_mode(id, PeerMode::All);
        self.host.wake();
    }

    // --- Fragen ---

    pub(crate) fn call(
        &self,
        id: &str,
        msg: PeerMsg,
        link: &mut dyn PeerLink,
        limit: Duration,
    ) -> Result<ReplyEnvelope, Fail> {
        // Nach einem Neustart des anderen fehlt dessen Kennung; seine Antwort
        // nennt sie, dann gilt der nächste Versuch.
        for _ in 0..3 {
            let far = link.far(id);
            match self.call_once(id, &msg, link, limit) {
                Err(Fail::Again) => {}
                // Direkt ging es nicht, über das Internet schon.
                Err(Fail::Unreachable) if !far && link.far(id) => {}
                other => return other,
            }
        }
        self.call_once(id, &msg, link, limit)
    }

    fn call_once(
        &self,
        id: &str,
        msg: &PeerMsg,
        link: &mut dyn PeerLink,
        limit: Duration,
    ) -> Result<ReplyEnvelope, Fail> {
        #[derive(Serialize)]
        struct Outgoing<'a> {
            proto: u32,
            can: u32,
            card: FrameCard,
            digest: String,
            showing: Option<String>,
            addr: String,
            blocked: bool,
            paused: bool,
            apart: bool,
            run: String,
            shelf: Option<bool>,
            msg: &'a PeerMsg,
        }
        let far = link.far(id);
        let open_part = match msg {
            PeerMsg::Sources { .. } if far => return Err(Fail::Unreachable),
            PeerMsg::Changed { items } if far => {
                Some(PeerMsg::Changed { items: items.iter().filter(|i| !self.stays_home(i)).cloned().collect() })
            }
            _ => None,
        };
        let msg = open_part.as_ref().unwrap_or(msg);
        let turn = self.link(id, |l| l.turn.clone());
        let _turn = far.then(|| turn.lock().unwrap_or_else(PoisonError::into_inner));
        let card = self.host.card();
        let (key, new, addr, env) = {
            let st = self.lock();
            let peer = st.file.peers.iter().find(|p| p.id == id).ok_or(Fail::Unknown)?;
            let env = Outgoing {
                proto: peer.proto,
                can: crate::PROTO,
                card: FrameCard { addr: String::new(), ..card.clone() },
                digest: digest(&st.file.entries, peer.proto),
                showing: self.host.showing().filter(|_| peer.mode.is_all()),
                addr: card.addr,
                blocked: st.links.get(id).is_some_and(|l| l.failures > 0),
                paused: peer.paused,
                apart: peer.apart,
                run: st.links.get(id).map(|l| l.run.clone()).unwrap_or_default(),
                shelf: Some(self.may_look()),
                msg,
            };
            let new = peer.pending.as_deref().filter(|_| peer.mine).and_then(unhex);
            let key = new.or_else(|| unhex(&peer.key)).ok_or(Fail::Unknown)?;
            (key, new.is_some(), peer.addr.clone(), env)
        };
        let plain = serde_json::to_vec(&env).map_err(|_| Fail::Io)?;
        let sealed = seal(&key, &request_aad(&self.me, id), &plain);
        let sent = if far {
            link.post_far(id, &sealed, limit)
        } else {
            link.post(&addr, "/api/peer/x", Some(&self.me), &sealed, limit)
        };
        let bytes = sent.map_err(|e| match e {
            // Zwei Wechsel haben sich gekreuzt: mit dem alten Schlüssel noch einmal.
            LinkError::Status(401) if new => {
                let mut st = self.lock();
                for p in st.file.peers.iter_mut().filter(|p| p.id == id && p.mine) {
                    (p.pending, p.mine, p.renew) = (None, false, true);
                }
                st.dirty = true;
                Fail::Again
            }
            LinkError::Status(401) => Fail::Unknown,
            _ => Fail::Unreachable,
        })?;
        // Unter der alten Adresse kann inzwischen jemand anders antworten.
        let Some(plain) = open(&key, &reply_aad(id, &self.me, &sealed), &bytes) else {
            if !far {
                link.stranger(id);
            }
            return Err(Fail::Unreachable);
        };
        if new {
            self.promote(id, &key);
        }
        #[derive(Deserialize)]
        struct Version {
            proto: u32,
        }
        let proto = serde_json::from_slice::<Version>(&plain).map_or(0, |v| v.proto);
        if common_proto(proto).is_none() {
            let who = outdated(proto, id, &self.me);
            self.link(id, |l| l.state = LinkState::NeedsUpdate { who });
            return Err(Fail::NeedsUpdate);
        }
        let reply: ReplyEnvelope = serde_json::from_slice(&plain).map_err(|_| Fail::Io)?;
        self.learn(&mut self.lock(), id, reply.proto, reply.can, reply.card.as_ref());
        let now = self.host.clock().now();
        self.link(id, |l| {
            l.last_ok = Some(now);
            l.showing.clone_from(&reply.showing);
            l.shelf = Some(crate::shelf::state(reply.shelf));
            (l.ended, l.blocked) = (reply.paused, reply.blocked);
            l.way = Some(if far { Way::Internet } else { Way::Wifi });
            l.run.clone_from(&reply.run);
        });
        match &reply.reply {
            PeerReply::Refused { code } => Err(match code.as_str() {
                "needs_update" => Fail::NeedsUpdate,
                "no_space" => Fail::NoSpace,
                "busy" => Fail::Busy,
                "gone" => Fail::Gone,
                "late" => Fail::Late,
                "again" => Fail::Again,
                "chain" => Fail::Chain,
                "closed" => Fail::Closed,
                // So antwortet, wer die Nachricht nicht kennt.
                "bad_message" if msg.browses() => Fail::NeedsUpdate,
                "mode_lead" => Fail::Mode(PeerMode::Lead),
                "mode_follow" => Fail::Mode(PeerMode::Follow),
                _ => Fail::Io,
            }),
            _ => Ok(reply),
        }
    }

    /// Gleicht mit einem Partner ab, bis beide denselben Stand haben.
    pub fn exchange(&self, id: &str, link: &mut dyn PeerLink) -> Outcome {
        let mode = self.lock().file.peers.iter().find(|p| p.id == id).map_or(PeerMode::All, |p| p.mode);
        let r = if mode.is_all() { self.try_exchange(id, link) } else { self.mirror_turn(id, mode, link) };
        let healed = self.settle(id, mode, &r);
        let mut st = self.lock();
        let l = st.links.entry(id.into()).or_default();
        (l.done, l.total) = (0, 0);
        let outcome = match r {
            Ok(o) => o,
            Err(Fail::Mode(_)) if healed => Outcome::Same,
            Err(Fail::Unknown) => Outcome::Unknown,
            Err(Fail::NeedsUpdate) => Outcome::NeedsUpdate,
            Err(Fail::NoSpace) => Outcome::LowSpace,
            Err(Fail::Busy) => Outcome::Busy,
            Err(_) => Outcome::Broken,
        };
        match outcome {
            Outcome::Same | Outcome::Busy => l.state = LinkState::Same,
            Outcome::Stuck => {}
            Outcome::Broken => (l.state, l.way) = (LinkState::Unreachable, None),
            Outcome::Unknown => l.state = LinkState::Unknown,
            Outcome::LowSpace => l.state = LinkState::LowSpace,
            Outcome::NeedsUpdate => {
                if !matches!(l.state, LinkState::NeedsUpdate { .. }) {
                    l.state = LinkState::NeedsUpdate { who: id.into() };
                }
            }
        }
        self.save(&mut st);
        outcome
    }

    fn try_exchange(&self, id: &str, link: &mut dyn PeerLink) -> Result<Outcome, Fail> {
        self.rekey(id, link)?;
        let inline = {
            let mut st = self.lock();
            let (items, _) = self.refresh(&mut st)?;
            let proto = Self::proto(&st, id);
            let own = st.file.entries.iter().filter(|(k, e)| e.pending && spoken(k, proto)).map(|(k, _)| k.clone());
            let mut size = 0;
            own.collect::<Vec<_>>()
                .iter()
                .filter_map(|k| Self::item(&st, k, &items))
                .take_while(|i| {
                    size += weight(i);
                    size <= INLINE
                })
                .collect()
        };
        let mut reply = self.call(id, PeerMsg::Changed { items: inline }, link, CALL)?;
        if reply.proto < Self::proto(&self.lock(), id) {
            // Beide können mehr, als sie voneinander wussten.
            reply = self.call(id, PeerMsg::Changed { items: Vec::new() }, link, CALL)?;
        }
        let (mut theirs, mut proto) = (reply.digest, reply.proto);
        let mut before = None;
        for _ in 0..ROUNDS {
            {
                let mut st = self.lock();
                if theirs == digest(&st.file.entries, proto) {
                    self.confirm(&mut st, id);
                    return Ok(Outcome::Same);
                }
                // Beide zugleich: Einer lässt dem anderen den Vortritt.
                let mono = self.mono();
                let l = st.links.entry(id.into()).or_default();
                let active = l.heard.is_some_and(|h| mono.saturating_sub(h) < Duration::from_secs(3));
                if active && self.me.as_str() > id && before.is_none() {
                    return Ok(Outcome::Busy);
                }
                l.state = LinkState::Transferring;
                self.refresh(&mut st)?;
            }
            let reply = self.call(id, PeerMsg::Index, link, CALL)?;
            (theirs, proto) = (reply.digest, reply.proto);
            let PeerReply::Index { heads, .. } = reply.reply else { return Err(Fail::Io) };
            let (mut want, mut give) = self.compare(&heads, proto);
            if link.far(id) {
                let all = want.len() + give.len();
                let items = self.host.items()?;
                let st = self.lock();
                want.retain(|h| !h.home);
                give.retain(|h| Self::item(&st, &h.key, &items).is_none_or(|i| !self.stays_home(&i)));
                drop(st);
                let held = (all - want.len() - give.len()) as u32;
                self.link(id, |l| l.held = held);
                if held > 0 && want.is_empty() && give.is_empty() {
                    // Der Rest wartet auf das gemeinsame WLAN und bleibt vorgemerkt.
                    return Ok(Outcome::Same);
                }
            } else {
                self.link(id, |l| l.held = 0);
            }
            if before.as_ref() == Some(&(want.clone(), give.clone())) {
                // Die Standardseite wartet mit, wenn sie zu den zurückgehaltenen gehört.
                if self.link(id, |l| l.held) > 0 && want.iter().chain(&give).all(|h| h.key == "active") {
                    return Ok(Outcome::Same);
                }
                // Was sich nicht übernehmen lässt, stammt von einer neueren Version.
                let who = if want.is_empty() { id.into() } else { self.me.clone() };
                return Ok(self.link(id, |l| {
                    if l.low {
                        return Outcome::LowSpace;
                    }
                    l.state = LinkState::NeedsUpdate { who };
                    Outcome::Stuck
                }));
            }
            self.pull(id, &want, link)?;
            if let Some(d) = self.push(id, &give, &heads, link)? {
                (theirs, proto) = d;
            }
            before = Some((want, give));
        }
        Ok(Outcome::Stuck)
    }

    /// Schlüssel, bei denen der andere bzw. dieser Rahmen die neuere Fassung hat.
    fn compare(&self, heads: &[Head], proto: u32) -> (Vec<Head>, Vec<Head>) {
        let st = self.lock();
        let mine: BTreeMap<&ItemKey, &Entry> = current(&st.file.entries, proto).collect();
        let theirs: BTreeMap<&ItemKey, &Head> = heads.iter().map(|h| (&h.key, h)).collect();
        let newer = |h: &&Head| mine.get(&h.key).is_none_or(|e| e.stamp < h.stamp);
        let mut want: Vec<Head> =
            heads.iter().filter(|h| rank(&h.key).is_some()).filter(newer).cloned().collect();
        let mut give: Vec<Head> = mine
            .iter()
            .filter(|(k, e)| theirs.get(**k).is_none_or(|h| h.stamp < e.stamp))
            .map(|(k, e)| e.head(k))
            .collect();
        want.sort_by_key(|h| rank(&h.key));
        give.sort_by_key(|h| rank(&h.key));
        (want, give)
    }

    fn progress(&self, id: &str, total: usize) {
        self.link(id, |l| (l.done, l.total) = (0, total as u32));
    }

    fn pull(&self, id: &str, want: &[Head], link: &mut dyn PeerLink) -> Result<(), Fail> {
        let missing: Vec<&BlobRef> = {
            let st = self.lock();
            want.iter().filter_map(|h| h.blob.as_ref()).filter(|b| !st.paths.contains_key(&b.sha256)).collect()
        };
        self.progress(id, missing.len());
        let missing: BTreeSet<&str> = missing.iter().map(|b| b.sha256.as_str()).collect();
        let mut waiting = Vec::new();
        for item in self.fetch_docs(id, want, link)? {
            if let Some(b) = item.blob.as_ref().filter(|_| item.doc.is_some()) {
                if !valid_sha(&b.sha256) || b.size > MAX_BLOB {
                    continue;
                }
                if missing.contains(b.sha256.as_str()) || !self.lock().paths.contains_key(&b.sha256) {
                    if self.host.free_bytes() < RESERVE + b.size {
                        self.link(id, |l| l.low = true);
                        continue;
                    }
                    match self.pull_blob(id, b, link) {
                        Ok(()) => self.link(id, |l| l.done += 1),
                        // Dort inzwischen gelöscht, die nächste Runde weiß mehr.
                        Err(Fail::Gone) => continue,
                        Err(e) => {
                            // Schon Fertiges nicht noch einmal warten lassen.
                            let _ = self.take(&mut self.lock(), waiting);
                            return Err(e);
                        }
                    }
                } else if !self.has_copy(&item.key, b)? {
                    continue;
                }
            }
            waiting.push(item);
            if waiting.len() >= BATCH_ITEMS {
                self.take(&mut self.lock(), std::mem::take(&mut waiting))?;
            }
        }
        self.take(&mut self.lock(), waiting)?;
        Ok(())
    }

    /// Dieselbe Datei liegt hier unter anderem Namen: kopieren statt laden.
    fn has_copy(&self, key: &str, b: &BlobRef) -> Result<bool, Fail> {
        let path = {
            let st = self.lock();
            if st.file.entries.get(key).and_then(|e| e.blob.as_ref()).is_some_and(|m| m.sha256 == b.sha256) {
                return Ok(true);
            }
            st.paths.get(&b.sha256).cloned()
        };
        Ok(path.is_some_and(|p| self.blobs.adopt(&p, &b.sha256).is_ok()))
    }

    pub(crate) fn fetch_docs(&self, id: &str, want: &[Head], link: &mut dyn PeerLink) -> Result<Vec<Item>, Fail> {
        let mut out: Vec<Item> = Vec::new();
        for part in want.chunks(200) {
            let mut left: Vec<ItemKey> = part.iter().map(|h| h.key.clone()).collect();
            while !left.is_empty() {
                let reply = self.call(id, PeerMsg::Get { keys: left.clone() }, link, CALL)?;
                let PeerReply::Items { items } = reply.reply else { return Err(Fail::Io) };
                if items.is_empty() {
                    break;
                }
                left.retain(|k| !items.iter().any(|i| &i.key == k));
                out.extend(items);
            }
        }
        Ok(out)
    }

    pub(crate) fn pull_blob(&self, id: &str, b: &BlobRef, link: &mut dyn PeerLink) -> Result<(), Fail> {
        let mut have = self.blobs.have(&b.sha256, b.size)?;
        // Eine falsche Prüfsumme beginnt von vorn, aber nicht endlos.
        let mut calls = 2 * (b.size / CHUNK as u64 + 2);
        while have < b.size {
            calls = calls.checked_sub(1).ok_or(Fail::Io)?;
            let ask = PeerMsg::Blob { sha256: b.sha256.clone(), offset: have };
            let PeerReply::Blob { data, .. } = self.call(id, ask, link, CALL)?.reply else { return Err(Fail::Io) };
            let data = unbase64(&data).filter(|d| !d.is_empty()).ok_or(Fail::Gone)?;
            have = self.blobs.append(&b.sha256, b.size, have, &data)?;
        }
        Ok(())
    }

    fn push(&self, id: &str, give: &[Head], heads: &[Head], link: &mut dyn PeerLink) -> Result<Option<(String, u32)>, Fail> {
        let theirs: BTreeSet<&str> = heads.iter().filter_map(|h| Some(h.blob.as_ref()?.sha256.as_str())).collect();
        let lacks = |h: &Head| h.blob.as_ref().is_some_and(|b| !theirs.contains(b.sha256.as_str()));
        if give.iter().any(lacks) {
            self.progress(id, give.iter().filter(|h| lacks(h)).count());
        }
        let mut digest = None;
        let mut send = |keys: &mut Vec<ItemKey>, link: &mut dyn PeerLink| -> Result<(), Fail> {
            while !keys.is_empty() {
                let items = {
                    let mut st = self.lock();
                    let (items, _) = self.refresh(&mut st)?;
                    batch(keys.iter().filter_map(|k| Self::item(&st, k, &items)))
                };
                if items.is_empty() {
                    keys.clear();
                    break;
                }
                keys.retain(|k| !items.iter().any(|i| &i.key == k));
                let r = self.call(id, PeerMsg::Changed { items }, link, CALL)?;
                digest = Some((r.digest, r.proto));
            }
            Ok(())
        };
        let mut keys = Vec::new();
        for h in give {
            // Auch wenn er die Datei unter anderem Namen hat, braucht er sie
            // hier noch einmal; `Have` beantwortet das ohne Übertragung.
            if let Some(b) = &h.blob {
                let same = heads.iter().any(|t| t.key == h.key && t.blob.as_ref() == Some(b));
                if !same {
                    match self.push_blob(id, b, link) {
                        Ok(()) => self.link(id, |l| l.done += 1),
                        Err(Fail::Gone) => continue,
                        Err(Fail::NoSpace) => {
                            self.link(id, |l| l.low = true);
                            continue;
                        }
                        Err(e) => {
                            let _ = send(&mut keys, link);
                            return Err(e);
                        }
                    }
                }
            }
            keys.push(h.key.clone());
            if keys.len() >= BATCH_ITEMS {
                send(&mut keys, link)?;
            }
        }
        send(&mut keys, link)?;
        Ok(digest)
    }

    fn push_blob(&self, id: &str, b: &BlobRef, link: &mut dyn PeerLink) -> Result<(), Fail> {
        let path = self.lock().paths.get(&b.sha256).cloned().ok_or(Fail::Gone)?;
        self.push_file(id, b, &path, link)
    }

    pub(crate) fn push_file(&self, id: &str, b: &BlobRef, path: &Path, link: &mut dyn PeerLink) -> Result<(), Fail> {
        let mut data = String::new();
        let mut offset = 0;
        let mut calls = 2 * (b.size / CHUNK as u64 + 3);
        loop {
            calls = calls.checked_sub(1).ok_or(Fail::Io)?;
            let msg = PeerMsg::Push { sha256: b.sha256.clone(), size: b.size, offset, data };
            let PeerReply::Have { size } = self.call(id, msg, link, CALL)?.reply else { return Err(Fail::Io) };
            if size >= b.size {
                return Ok(());
            }
            offset = size;
            let (bytes, _) = Blobs::read(path, offset).map_err(|_| Fail::Gone)?;
            if bytes.is_empty() {
                return Err(Fail::Gone);
            }
            data = base64(&bytes);
        }
    }

    // --- Beitreten ---

    /// Übernimmt alle Inhalte des anderen. Bis alles da ist, ändert sich hier
    /// nichts.
    pub(crate) fn join(&self, id: &str, link: &mut dyn PeerLink) -> Result<(), Fail> {
        // Hier weicht alles Eigene. Das geht nur mit allem vom anderen, also im WLAN.
        if link.far(id) {
            return Err(Fail::Unreachable);
        }
        let PeerReply::Index { heads, .. } = self.call(id, PeerMsg::Index, link, CALL)?.reply else {
            return Err(Fail::Io);
        };
        let have: BTreeSet<String> = {
            let mut st = self.lock();
            let (_, _) = self.refresh(&mut st)?;
            st.paths.keys().cloned().collect()
        };
        let blobs: BTreeMap<&str, &BlobRef> = heads
            .iter()
            .filter(|h| rank(&h.key).is_some())
            .filter_map(|h| h.blob.as_ref())
            .filter(|b| valid_sha(&b.sha256) && b.size <= MAX_BLOB && !have.contains(&b.sha256))
            .map(|b| (b.sha256.as_str(), b))
            .collect();
        let missing: u64 =
            blobs.values().map(|b| b.size - self.blobs.have(&b.sha256, b.size).unwrap_or(0).min(b.size)).sum();
        if self.host.free_bytes() < RESERVE + missing + self.host.backup_bytes() {
            return Err(Fail::NoSpace);
        }
        self.lock().join = (0, blobs.len() as u32);
        for b in blobs.values() {
            self.pull_blob(id, b, link)?;
            self.lock().join.0 += 1;
        }
        let want: Vec<Head> = heads.into_iter().filter(|h| rank(&h.key).is_some()).collect();
        let theirs = self.fetch_docs(id, &want, link)?;
        let arrived = |k: &str| single(k) || theirs.iter().any(|i| i.key == k);
        if !want.iter().all(|h| arrived(&h.key)) && self.lock().join_failures < 5 {
            // Dort hat gerade jemand etwas geändert: neu beginnen.
            return Err(Fail::Busy);
        }
        self.adopt(theirs)
    }

    /// Ab hier ohne Netz: sichern, dann alles auf einmal tauschen.
    fn adopt(&self, mut theirs: Vec<Item>) -> Result<(), Fail> {
        for _ in 0..3 {
            let before = {
                let mut st = self.lock();
                self.refresh(&mut st)?;
                digest(&st.file.entries, crate::PROTO)
            };
            self.host.backup()?;
            let mut st = self.lock();
            let (items, _) = self.refresh(&mut st)?;
            if before != digest(&st.file.entries, crate::PROTO) {
                // Während der Sicherung wurde etwas geändert: noch einmal.
                continue;
            }
            if st.file.joining.is_none() {
                return Err(Fail::Unknown);
            }
            theirs.sort_by_key(|i| rank(&i.key));
            let j = self.join_plan(&mut st, &items, std::mem::take(&mut theirs))?;
            let bytes = serde_json::to_vec(&j).map_err(|_| Fail::Io)?;
            self.host.set_journal(Some(&bytes))?;
            self.run(&mut st, j, None);
            self.refresh(&mut st)?;
            self.save(&mut st);
            return Ok(());
        }
        Err(Fail::Busy)
    }

    fn join_plan(&self, st: &mut State, items: &BTreeMap<ItemKey, Local>, theirs: Vec<Item>) -> Result<Journal, Fail> {
        let from = st.file.joining.clone().unwrap_or_default();
        let others = st.file.peers.iter().any(|p| p.ready && p.id != from);
        for t in &theirs {
            st.file.note(&t.stamp);
        }
        let now = self.synced_now();
        let mut steps = Vec::new();
        // Gleicher Name, anderes Bild: Das eigene bleibt unter neuem Namen.
        let mut mine: BTreeSet<ItemKey> = items.keys().filter(|k| k.starts_with("photo/")).cloned().collect();
        for t in theirs.iter().filter(|t| t.doc.is_some()) {
            let Some(b) = &t.blob else { continue };
            mine.remove(&t.key);
            let entry = st.file.entries.get(&t.key).filter(|e| e.blob.as_ref() != Some(b) && !e.deleted);
            if let Some(step) = self.rescue(&t.key, items.get(&t.key), entry)? {
                if step.key.starts_with("photo/") {
                    mine.insert(step.key.clone());
                }
                steps.push(step);
            }
            let same = st.file.entries.get(&t.key).is_some_and(|e| e.blob.as_ref() == Some(b) && !e.deleted);
            if !same && !self.blobs.complete(&b.sha256, b.size) {
                let own = st.paths.get(&b.sha256).ok_or(Fail::Busy)?;
                self.blobs.adopt(own, &b.sha256)?;
            }
        }
        let keep: BTreeSet<ItemKey> = theirs.iter().filter(|t| t.doc.is_some()).map(|t| t.key.clone()).collect();
        for t in theirs {
            // Eigene Bilder bleiben, auch wenn sie dort einmal gelöscht wurden.
            if t.doc.is_none() && (single(&t.key) || items.contains_key(&t.key)) {
                continue;
            }
            let mut entry = (t.stamp, t.past);
            let mut doc = t.doc;
            match t.key.as_str() {
                // Beide sollen gleich den Plan zeigen, keine alte Pause.
                "override" => continue,
                "hass" if !configured(doc.as_ref()) && configured(items.get("hass").map(|l| &l.doc)) => {
                    // Der Zugang steht in keiner Sicherung.
                    doc = items.get("hass").map(|l| l.doc.clone());
                    entry = (st.file.stamp(now), after(&entry.0, &entry.1));
                }
                // Mit weiteren Partnern muss die Wahl auch deren Stand schlagen.
                key if others && single(key) => entry = (st.file.stamp(now), after(&entry.0, &entry.1)),
                _ => {}
            }
            steps.push(Step { key: t.key, doc, blob: t.blob, entry: Some(entry), keep: false });
        }
        let photos: Vec<&str> = mine
            .iter()
            .filter(|k| items.get(*k).is_none_or(|l| l.doc["trashed"].is_null()))
            .filter_map(|k| k.strip_prefix("photo/"))
            .collect();
        if !photos.is_empty() {
            let name = eink_core::say!(de: "Von {}", en: "From {}"; self.host.card().name).get(self.host.lang()).to_string();
            steps.push(Step {
                key: format!("album/von-{}", self.me),
                doc: Some(serde_json::json!({ "name": name, "photos": photos })),
                blob: None,
                entry: None,
                keep: false,
            });
        }
        steps.push(Step {
            key: "override".into(),
            doc: Some(serde_json::json!({ "over": null, "set_at": null })),
            blob: None,
            entry: Some((st.file.stamp(now), Past::new())),
            keep: false,
        });
        let remove = items
            .keys()
            .filter(|k| k.starts_with("design/") || k.starts_with("album/"))
            .filter(|k| !keep.contains(*k) && !steps.iter().any(|s| &s.key == *k))
            .cloned()
            .collect();
        st.journal_seq += 1;
        Ok(Journal { seq: st.journal_seq, steps, join: true, remove, tries: 0 })
    }

    // --- Zeitplan ---

    /// Etwas könnte sich geändert haben. `now`: sofort, sonst nach 2 s Ruhe.
    pub fn local_change(&self, now: bool) {
        let mono = self.mono();
        let mut st = self.lock();
        if st.file.peers.is_empty() {
            return;
        }
        let at = if now { mono } else { mono + SETTLE };
        // Ein sofortiger Auftrag wird durch spätere nicht verschoben.
        st.change_at = Some(match st.change_at {
            Some(old) if old <= mono => old,
            _ => at,
        });
        drop(st);
        self.host.wake();
    }

    pub(crate) fn contact_all(&self, st: &mut State) {
        let ready: Vec<DeviceId> = st.file.peers.iter().filter(|p| p.ready).map(|p| p.id.clone()).collect();
        for id in ready {
            let l = st.links.entry(id).or_default();
            (l.next_at, l.failures) = (Duration::ZERO, 0);
        }
    }

    pub fn addr_of(&self, id: &str) -> Option<String> {
        self.lock().file.peers.iter().find(|p| p.id == id).map(|p| p.addr.clone())
    }

    /// Unter diesen Namen treffen sich zwei gekoppelte Rahmen am Server. Nur wer
    /// den gemeinsamen Schlüssel hat, kennt sie; wer trennt, nennt sie nicht mehr.
    pub fn places(&self) -> Vec<(DeviceId, [u8; 16])> {
        let st = self.lock();
        let ready = st.file.peers.iter().filter(|p| p.ready);
        ready
            .flat_map(|p| [Some(&p.key), p.pending.as_ref()].into_iter().flatten().map(|k| (p.id.clone(), unhex(k))))
            .filter_map(|(id, k)| Some((id, crate::crypto::place(&k?))))
            .collect()
    }

    /// Der andere ist über das Internet erreichbar geworden.
    pub fn reachable(&self, id: &str) {
        let waits = self.link(id, |l| {
            let waits = l.failures > 0 || l.state == LinkState::Unreachable;
            if waits {
                (l.next_at, l.failures) = (Duration::ZERO, 0);
            }
            waits
        });
        if waits {
            self.host.wake();
        }
    }

    fn stays_home(&self, i: &Item) -> bool {
        i.doc.as_ref().is_some_and(|d| self.host.home_only(&i.key, d))
    }

    /// Alle Partner jetzt fragen.
    pub fn contact(&self) {
        self.contact_all(&mut self.lock());
        self.host.wake();
    }

    /// Erledigt, was ansteht, und sagt, wie lange geschlafen werden darf.
    /// `None` = nicht gekoppelt, der Faden kann enden.
    pub fn work(&self, link: &mut dyn PeerLink, finder: &mut dyn Finder) -> Option<Duration> {
        self.expire(link);
        let mono = self.mono();
        let (joining, due) = {
            let mut st = self.lock();
            if st.change_at.is_some_and(|t| t <= mono) {
                st.change_at = None;
                if Self::sharing(&st) {
                match self.refresh(&mut st) {
                    Ok((_, s)) if !s.changed.is_empty() || !s.damaged.is_empty() => self.contact_all(&mut st),
                    Ok(_) => {}
                    Err(e) => log::error!("Gleichlauf: {e}"),
                }
                }
            }
            let quiet = self.host.quiet() && !self.owes(&st);
            let ready: Vec<DeviceId> = st.file.peers.iter().filter(|p| p.ready).map(|p| p.id.clone()).collect();
            let due: Vec<DeviceId> = ready
                .into_iter()
                .filter(|id| {
                    let l = st.links.entry(id.clone()).or_default();
                    // Null = eben gekoppelt, gestartet oder von Hand verlangt.
                    l.next_at <= mono && (!quiet || l.next_at.is_zero())
                })
                .collect();
            let joining = st.file.joining.clone().filter(|_| st.join_at <= mono);
            (joining, due)
        };
        if let Some(id) = joining {
            self.join_turn(&id, link);
        } else if !self.lock().file.joining.is_some() {
            for id in due {
                self.meet(&id, link, finder);
            }
        }
        self.next()
    }

    fn meet(&self, id: &str, link: &mut dyn PeerLink, finder: &mut dyn Finder) {
        let far = link.far(id);
        // Verlangt während des Kontakts jemand den nächsten, steht hier danach etwas anderes.
        self.link(id, |l| l.next_at = Duration::MAX);
        let mut outcome = self.exchange(id, link);
        if !far && link.far(id) && self.search_for(id, link, finder) {
            // Im selben Netz, nur unter anderer Adresse.
            link.near(id);
            outcome = self.exchange(id, link);
        }
        if outcome == Outcome::Broken && self.link(id, |l| l.failures) > 0 && self.search_for(id, link, finder) {
            outcome = self.exchange(id, link);
        }
        let mono = self.mono();
        let leads = self.lock().file.peers.iter().any(|p| p.id == id && p.mode == PeerMode::Lead);
        let takt = self.host.interval().max(Duration::from_secs(60));
        self.link(id, |l| match outcome {
            Outcome::Same if l.next_at != Duration::MAX => l.failures = 0,
            Outcome::Same | Outcome::Stuck | Outcome::LowSpace => {
                l.failures = 0;
                // Meldet er sich nie von selbst, erreicht er uns wohl nicht;
                // dann holen wir seine Änderungen im Takt.
                let silent = !leads && l.heard.is_none_or(|h| mono.saturating_sub(h) > 2 * IDLE);
                l.next_at = mono + if leads && (l.ended || l.blocked) {
                    ASK
                } else if silent || outcome != Outcome::Same {
                    takt.min(IDLE)
                } else {
                    IDLE
                };
            }
            Outcome::Busy => l.next_at = mono + Duration::from_secs(3),
            _ => {
                l.next_at = mono + RETRY.get(l.failures).map_or(takt.max(Duration::from_secs(3600)), |s| Duration::from_secs(*s));
                l.failures += 1;
            }
        });
    }

    /// Neue Adresse nach einem IP-Wechsel. Ob es wirklich der Partner ist,
    /// zeigt erst der Umschlag.
    fn search_for(&self, id: &str, link: &mut dyn PeerLink, finder: &mut dyn Finder) -> bool {
        let old = {
            let st = self.lock();
            match st.file.peers.iter().find(|p| p.id == id) {
                Some(p) if !p.fixed_addr => p.addr.clone(),
                _ => return false,
            }
        };
        for addr in finder.find(Duration::from_secs(3)) {
            let addr = addr.to_string();
            if addr != old && link.hello(&addr).is_ok_and(|c| c.id == id) {
                let mut st = self.lock();
                if let Some(p) = st.file.peers.iter_mut().find(|p| p.id == id) {
                    p.addr = addr;
                    st.dirty = true;
                }
                return true;
            }
        }
        false
    }

    fn next(&self) -> Option<Duration> {
        let mono = self.mono();
        let quiet = self.host.quiet();
        let mut st = self.lock();
        if st.file.peers.is_empty() && st.guest.is_none() {
            return None;
        }
        let quiet = quiet && !self.owes(&st);
        let mut at = vec![mono + Duration::from_secs(3600)];
        at.extend(st.change_at);
        at.extend(st.guest.as_ref().map(|g| g.until));
        at.extend(st.given_at.map(|t| t + crate::pair::GIVE_UP));
        if st.file.joining.is_some() {
            at.push(st.join_at);
        } else {
            let ready: Vec<DeviceId> = st.file.peers.iter().filter(|p| p.ready).map(|p| p.id.clone()).collect();
            at.extend(ready.into_iter().map(|id| st.links.entry(id).or_default().next_at).filter(|t| !quiet || t.is_zero()));
        }
        at.into_iter().min().map(|t| t.saturating_sub(mono))
    }

    // --- Quellen ---

    /// Fragt den Rahmen mit der kleinsten Kennung nach Wetter und Terminen.
    /// Leer, wenn dieser Rahmen selbst dran ist oder der andere fehlt.
    pub fn ask_sources(
        &self,
        keys: &[SourceKey],
        fresh_since: Timestamp,
        link: &mut dyn PeerLink,
    ) -> Vec<(SourceKey, Fetched)> {
        let mono = self.mono();
        let first = {
            let mut st = self.lock();
            let ready = st.file.peers.iter().filter(|p| p.ready && p.mode.is_all()).map(|p| p.id.clone()).min();
            let Some(id) = ready.filter(|id| *id < self.me) else { return Vec::new() };
            let l = st.links.entry(id.clone()).or_default();
            // Eben erst vergeblich versucht: nicht noch einmal warten.
            if l.failures > 0 && l.next_at > mono {
                return Vec::new();
            }
            id
        };
        if link.far(&first) {
            return Vec::new();
        }
        let keys: Vec<SourceKey> = keys.iter().filter(|k| **k != SourceKey::System).cloned().collect();
        if keys.is_empty() {
            return Vec::new();
        }
        match self.call(&first, PeerMsg::Sources { keys: keys.clone(), fresh_since }, link, Duration::from_secs(25)) {
            Ok(r) => {
                let same = r.digest == digest(&self.lock().file.entries, r.proto);
                self.link(&first, |l| {
                    l.failures = 0;
                    l.next_at = if same { mono + IDLE } else { Duration::ZERO };
                });
                if !same {
                    self.host.wake();
                }
                let PeerReply::Sources { found } = r.reply else { return Vec::new() };
                found.into_iter().filter(|(k, _)| keys.contains(k)).collect()
            }
            Err(_) => Vec::new(),
        }
    }

    fn proto(st: &State, id: &str) -> u32 {
        st.file.peers.iter().find(|p| p.id == id).map_or(1, |p| p.proto)
    }

    /// Eigene Änderungen, die dieser Partner noch nicht hat.
    fn waiting(&self, st: &State, p: &Peer) -> u32 {
        let owed = |e: &Entry| match p.same_ms {
            Some(ms) => e.stamp.by == self.me && e.stamp.ms > ms,
            None => e.pending,
        };
        st.file.entries.iter().filter(|(k, e)| spoken(k, p.proto) && owed(e)).count() as u32
    }

    /// Ob irgendein Partner noch auf eine Änderung von hier wartet.
    fn owes(&self, st: &State) -> bool {
        st.file.peers.iter().any(|p| p.ready && p.mode.is_all() && self.waiting(st, p) > 0)
    }

    // --- Auskunft ---

    pub fn frames(&self) -> Frames {
        let me = self.host.card();
        let st = self.lock();
        let peers = st
            .file
            .peers
            .iter()
            .filter(|p| p.ready)
            .map(|p| {
                let l = st.links.get(&p.id);
                let state = l.map_or(LinkState::Transferring, |l| match l.state {
                    // Eben gestartet und noch nichts versucht.
                    LinkState::Unreachable if l.failures == 0 => LinkState::Transferring,
                    LinkState::Same if l.low => LinkState::LowSpace,
                    ref s => s.clone(),
                });
                PeerStatus {
                    card: FrameCard {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        panel: p.panel.clone(),
                        addr: p.addr.clone(),
                        version: String::new(),
                        paired: true,
                    },
                    mode: p.mode,
                    paused: p.paused && !p.apart,
                    ended: p.mode == PeerMode::Lead && l.is_some_and(|l| l.ended) && !p.apart,
                    apart: p.apart,
                    switching: p.wish,
                    kept: match p.mode {
                        PeerMode::All => None,
                        PeerMode::Lead => self.host.kept(),
                        PeerMode::Follow => l.and_then(|l| l.kept.clone()),
                    },
                    waiting: if state == LinkState::Same || !p.mode.is_all() { 0 } else { self.waiting(&st, p) },
                    state,
                    last_ok: l.and_then(|l| l.last_ok),
                    done: l.map_or(0, |l| l.done),
                    total: l.map_or(0, |l| l.total),
                    showing: l.and_then(|l| l.showing.clone()),
                    way: l.and_then(|l| l.way),
                    held: l.filter(|_| p.mode.is_all()).map_or(0, |l| l.held),
                    shelf: l.and_then(|l| l.shelf),
                }
            })
            .collect();
        // Gespeichert ist der deutsche Satz; hier entsteht er neu in der Sprache der Anfrage.
        let spoken = eink_core::text::spoken();
        let lost = st.file.lost.iter().rev().cloned().map(|mut l| {
            if let Some(doc) = &l.doc {
                l.label = label(&l.key, doc).get(spoken).to_string();
            }
            l
        });
        let lost = lost.collect();
        let pairing = self.pairing(&st);
        let may_look = self.host.may_look();
        // Bei „Alles gleich“ hat der andere ohnehin alles, da gibt es nichts zu fragen.
        let ask_look = may_look.is_none() && st.file.peers.iter().any(|p| p.ready && !p.mode.is_all());
        Frames { me, peers, lost, pairing, may_look, ask_look }
    }
}

/// Wer von beiden ein Update braucht.
/// Zufällig je Lauf, damit sie sich nie wiederholt.
fn new_run() -> String {
    hex(&random::<16>())
}

fn outdated(theirs: u32, peer: &str, me: &str) -> DeviceId {
    if theirs < crate::PROTO { peer.into() } else { me.into() }
}

fn configured(hass: Option<&Doc>) -> bool {
    let set = |k: &str| hass.and_then(|h| h.get(k)?.as_str()).is_some_and(|s| !s.is_empty());
    set("base_url") && set("token")
}

fn weight(i: &Item) -> usize {
    i.doc.as_ref().map_or(0, |d| serde_json::to_vec(d).map_or(0, |b| b.len())) + 300
}

/// So viele, wie in eine Nachricht passen; mindestens einer.
fn batch(items: impl Iterator<Item = Item>) -> Vec<Item> {
    let (mut out, mut size) = (Vec::new(), 0);
    for i in items {
        let w = weight(&i);
        if w > MAX_DOC {
            log::warn!("Gleichlauf: ein Inhalt ist zu groß zum Übertragen");
            continue;
        }
        if !out.is_empty() && size + w > BATCH {
            break;
        }
        size += w;
        out.push(i);
    }
    out
}

/// Für Menschen, passt vor „wurde auch an ‚Küche‘ geändert“.
fn label(key: &str, doc: &Doc) -> Say {
    let named = |what: Say, name: &Doc| match name.as_str().filter(|n| !n.is_empty()) {
        Some(n) => Say { de: format!("{} „{n}“", what.de), en: format!("{} “{n}”", what.en) },
        None => what,
    };
    match key.split_once('/').map_or(key, |(k, _)| k) {
        "design" => named(say!(de: "Die Seite", en: "The page"), &doc["name"]),
        "photo" => named(say!(de: "Das Foto", en: "The photo"), &doc["meta"]["original_name"]),
        "album" => named(say!(de: "Das Album", en: "The album"), &doc["name"]),
        "template" => named(say!(de: "Die Vorlage", en: "The template"), &doc["name"]),
        "font" => named(say!(de: "Die Schrift", en: "The font"), &doc["original_name"]),
        "active" => say!(de: "Die Standardseite", en: "The default page"),
        "plan" => say!(de: "Der Plan", en: "The schedule"),
        "pages" => say!(de: "Die Ordner der Seiten", en: "The page folders"),
        "hass" => say!(de: "Der Zugang zu Home Assistant", en: "The Home Assistant access"),
        _ => say!(de: "Die Einstellungen", en: "The settings"),
    }
}
