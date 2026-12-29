//! Was wann gilt: reine Funktionen über `sync.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use eink_core::{BlobRef, DeviceId, Doc, Item, ItemKey, Local, Lost, PanelInfo, Past, PeerMode, Stamp};
use jiff::Timestamp;
use ring::digest as sha;
use serde::{Deserialize, Serialize};

use crate::crypto::hex;
use crate::wire::Head;

/// So lange weiß jeder Rahmen noch, was gelöscht wurde.
const TOMBSTONE_MS: i64 = 2 * 365 * 24 * 3600 * 1000;
/// Jahr 9999. Größere Stempel sind Unsinn und ließen den Zähler überlaufen.
pub const MAX_MS: i64 = 253_402_300_799_000;
pub const MAX_LOST: usize = 20;
pub const MAX_PEERS: usize = 4;

/// `data/sync.json`
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncFile {
    pub version: u32,
    pub me: DeviceId,
    /// Größter je gesehener Stempel.
    #[serde(default)]
    pub last_ms: i64,
    #[serde(default)]
    pub peers: Vec<Peer>,
    #[serde(default)]
    pub entries: BTreeMap<ItemKey, Entry>,
    /// Von wem gerade alle Inhalte übernommen werden.
    #[serde(default)]
    pub joining: Option<DeviceId>,
    #[serde(default)]
    pub lost: Vec<Lost>,
    #[serde(default)]
    pub next_lost: u32,
    /// Letzter ganz übernommener Schreibauftrag, siehe `node::Journal`.
    #[serde(default)]
    pub applied: u64,
    /// Zuletzt berücksichtigter Rückfall auf eine ältere Programmversion.
    #[serde(default)]
    pub rollback: Option<String>,
}

impl SyncFile {
    pub fn new(me: &str) -> Self {
        SyncFile {
            version: 1,
            me: me.into(),
            last_ms: 0,
            peers: Vec::new(),
            entries: BTreeMap::new(),
            joining: None,
            lost: Vec::new(),
            next_lost: 1,
            applied: 0,
            rollback: None,
        }
    }

    pub fn note(&mut self, stamp: &Stamp) {
        self.last_ms = self.last_ms.max(stamp.ms);
    }

    pub fn stamp(&mut self, now: Option<Timestamp>) -> Stamp {
        let s = next_stamp(self.last_ms, now, &self.me);
        self.last_ms = s.ms;
        s
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Peer {
    pub id: DeviceId,
    pub name: String,
    pub addr: String,
    /// 32 Byte als Hexzeichen.
    pub key: String,
    pub panel: PanelInfo,
    /// Von Hand eingegebene Adresse, bleibt.
    #[serde(default)]
    pub fixed_addr: bool,
    /// Beide haben sich auf Inhalte geeinigt. Vorher wird nichts abgeglichen.
    #[serde(default)]
    pub ready: bool,
    /// Hier muss noch jemand wählen, wessen Inhalte gelten.
    #[serde(default)]
    pub choose: bool,
    /// Der Schlüssel soll bei nächster Gelegenheit neu entstehen.
    #[serde(default)]
    pub renew: bool,
    /// Neuer Schlüssel, bis ihn beide sicher haben. Bis dahin gilt auch `key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<String>,
    /// Dieser Rahmen hat ihn angestoßen und benutzt ihn als Erster.
    #[serde(default)]
    pub mine: bool,
    /// Die Protokollfassung, die beide beherrschen.
    #[serde(default = "first_proto")]
    pub proto: u32,
    /// Größter Stempel beim letzten gleichen Stand. Eigenes danach fehlt ihm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_ms: Option<i64>,
    /// Umstellen verlangt, aber keine Antwort: Der andere kann schon umgestellt
    /// haben. Der nächste Kontakt klärt es.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wish: Option<PeerMode>,
    /// Steht nur in `spiegel.json`; in `sync.json` sind alle [`PeerMode::All`].
    #[serde(default, skip_serializing_if = "PeerMode::is_all")]
    pub mode: PeerMode,
    /// Folgt gerade nicht, nur mit [`PeerMode::Follow`]. Weiß nur dieser Rahmen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// „Jeder Rahmen zeigt seins“: verbunden, aber keiner gibt vor. Technisch ein
    /// angehaltenes Folgen, damit ältere Rahmen es verstehen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
    /// Zu `wish`: Danach soll jeder seins zeigen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wish_apart: bool,
}

fn first_proto() -> u32 {
    1
}

impl Peer {
    pub(crate) fn promote(&mut self) {
        if let Some(k) = self.pending.take() {
            (self.key, self.mine) = (k, false);
        }
    }
}

impl fmt::Debug for Peer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Peer").field("id", &self.id).field("ready", &self.ready).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub stamp: Stamp,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub past: Past,
    /// Prüfsumme der **eigenen** Schreibweise dieser Fassung.
    pub seen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<BlobRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob_modified: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// Eigene Änderung, die noch kein anderer Rahmen hat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
}

impl Entry {
    pub fn head(&self, key: &str) -> Head {
        Head { key: key.into(), stamp: self.stamp.clone(), deleted: self.deleted, blob: self.blob.clone(), home: false }
    }
}

const SINGLE: [&str; 6] = ["active", "plan", "pages", "settings", "hass", "override"];

/// Gibt es genau einmal und kann nicht gelöscht werden.
pub fn single(key: &str) -> bool {
    SINGLE.contains(&key)
}

/// Reihenfolge beim Übernehmen: erst Bilder, dann, was darauf verweist.
/// `None` = diese Version kennt den Schlüssel nicht.
pub fn rank(key: &str) -> Option<usize> {
    match key.split_once('/') {
        // Mitgelieferte Bilder hat jeder selbst. Eine Fassung davor hielte sie für
        // eigene Fotos und schickte sie; löschen dürfen wir sie dort nicht.
        Some(("photo", name)) if eink_core::is_bundled(name) => None,
        Some(("album", eink_core::BUNDLED_ALBUM)) => None,
        Some((kind, name)) if !name.is_empty() => {
            ["font", "photo", "album", "design", "template"].iter().position(|k| *k == kind)
        }
        Some(_) => None,
        None => SINGLE.iter().position(|k| *k == key).map(|i| i + 5),
    }
}

/// Ob es diesen Schlüssel in der Protokollfassung gibt.
pub fn spoken(key: &str, proto: u32) -> bool {
    rank(key).is_some() && (proto >= 2 || !key.starts_with("template/"))
}

/// `now` nur bei gestellter Uhr. 0 und 1 bleiben Werten vorbehalten, die kein
/// Mensch gesetzt hat ([`scan`]); sonst verschwände die erste Änderung auf einem
/// Rahmen ohne gestellte Uhr ohne Hinweis.
pub fn next_stamp(last_ms: i64, now: Option<Timestamp>, me: &str) -> Stamp {
    let now = now.map_or(0, Timestamp::as_millisecond);
    Stamp { ms: last_ms.saturating_add(1).max(now).clamp(2, i64::MAX), by: me.into() }
}

pub fn content_hash(doc: &Doc, blob: Option<&BlobRef>) -> String {
    let mut h = sha::Context::new(&sha::SHA256);
    h.update(&serde_json::to_vec(doc).unwrap_or_default());
    h.update(blob.map_or("", |b| &b.sha256).as_bytes());
    hex(h.finish().as_ref())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// Von einem Menschen geändert oder gelöscht.
    pub changed: Vec<ItemKey>,
    /// Beschädigt: vom anderen Rahmen holen, nicht löschen.
    pub damaged: Vec<ItemKey>,
}

/// Was sich seit dem letzten Vergleich geändert hat.
///
/// `seen_before`: Schlüssel, die es in diesem Prozess schon gab; nur deren
/// Fehlen ist eine Löschung. `distrust`: Schlüssel, deren Abweichung keine
/// Änderung von Hand ist, etwa halb Geschriebenes oder ein Datenordner, der
/// auf einen alten Stand zurückgesetzt wurde.
pub fn scan(
    file: &mut SyncFile,
    items: &BTreeMap<ItemKey, Local>,
    blobs: &BTreeMap<ItemKey, BlobRef>,
    seen_before: &BTreeSet<ItemKey>,
    now: Option<Timestamp>,
    distrust: &dyn Fn(&str) -> bool,
) -> Scan {
    let mut out = Scan::default();
    let enrolling = file.entries.is_empty();

    let gone: Vec<ItemKey> = file
        .entries
        .iter()
        .filter(|(k, e)| !e.deleted && !single(k) && !items.contains_key(*k))
        .map(|(k, _)| k.clone())
        .collect();
    // Fehlt genau die Standardseite, springt die Ablage auf irgendeine andere.
    let active = file.entries.get("active").map(|e| e.seen.clone()).unwrap_or_default();
    let fallback = gone.iter().filter(|k| !seen_before.contains(*k) || distrust(k)).any(|k| {
        k.strip_prefix("design/").is_some_and(|id| content_hash(&Doc::String(id.into()), None) == active)
    });
    for key in gone {
        if seen_before.contains(&key) && !distrust(&key) {
            let stamp = file.stamp(now);
            if let Some(e) = file.entries.get_mut(&key) {
                *e = Entry {
                    past: after(&e.stamp, &e.past),
                    stamp,
                    seen: String::new(),
                    blob: None,
                    blob_modified: None,
                    deleted: true,
                    pending: true,
                };
            }
            out.changed.push(key);
        } else {
            file.entries.remove(&key);
            out.damaged.push(key);
        }
    }

    for (key, local) in items {
        // Da, aber nicht lesbar: weder geändert noch gelöscht.
        if local.doc.is_null() {
            continue;
        }
        let blob = blobs.get(key);
        let hash = content_hash(&local.doc, blob);
        let old = file.entries.get(key).cloned();
        let old = old.as_ref();
        if old.is_some_and(|e| !e.deleted && e.seen == hash) {
            continue;
        }
        let first = !seen_before.contains(key);
        // Kein Mensch hat das geändert: Es verliert gegen jede echte Fassung.
        let weak = distrust(key)
            || first
            && (local.doubt
                || (key == "active" && fallback)
                // Bei ausgeschaltetem Rahmen drückt niemand "Jetzt anzeigen".
                || (key == "override" && old.is_some()));
        let me = file.me.clone();
        let entry = |stamp, past, pending| Entry {
            stamp,
            past,
            seen: hash.clone(),
            blob: blob.cloned(),
            blob_modified: local.blob.as_ref().map(|b| b.modified),
            deleted: false,
            pending,
        };
        let new = if weak {
            entry(Stamp { ms: 0, by: me }, Past::new(), false)
        } else if single(key) && old.is_none() {
            // Beim ersten Koppeln gilt die Wahl des Menschen; später ist ein
            // Wert ohne Eintrag einer, den das Programm sich ausgedacht hat.
            entry(Stamp { ms: i64::from(enrolling), by: me }, Past::new(), false)
        } else {
            let past = old.map(|e| after(&e.stamp, &e.past)).unwrap_or_default();
            entry(file.stamp(now), past, true)
        };
        if weak && old.is_some() { &mut out.damaged } else { &mut out.changed }.push(key.clone());
        file.entries.insert(key.clone(), new);
    }
    out
}

/// So viele Verfasser merkt sich eine Fassung höchstens.
pub const MAX_PAST: usize = 16;

/// Vorgeschichte einer Fassung, die auf `stamp` samt `past` aufbaut.
pub fn after(stamp: &Stamp, past: &Past) -> Past {
    let mut out = past.clone();
    if stamp.ms > 1 {
        let ms = out.entry(stamp.by.clone()).or_default();
        *ms = stamp.ms.max(*ms);
    }
    while out.len() > MAX_PAST {
        // Lieber ein Hinweis zu viel als eine Fassung ohne Hinweis weg.
        let Some(oldest) = out.iter().min_by_key(|(_, ms)| **ms).map(|(id, _)| id.clone()) else { break };
        out.remove(&oldest);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merge {
    Same,
    Keep,
    /// `lost`: Der Verfasser kannte die eigene Fassung nicht.
    Take { lost: bool },
}

pub fn merge(mine: Option<&Entry>, theirs: &Item) -> Merge {
    let Some(mine) = mine else { return Merge::Take { lost: false } };
    match theirs.stamp.cmp(&mine.stamp) {
        std::cmp::Ordering::Equal => Merge::Same,
        std::cmp::Ordering::Less => Merge::Keep,
        std::cmp::Ordering::Greater => Merge::Take {
            lost: !mine.deleted
                && mine.stamp.ms > 1
                && match theirs.past.get(&mine.stamp.by) {
                    None => true,
                    // Größer heißt sonst: Er kennt eine spätere, die auf dieser
                    // aufbaut. Nicht bei einer, die noch niemand hat: Nach
                    // einer alten Speicherkarte zählt der Rahmen von vorn.
                    Some(ms) => *ms < mine.stamp.ms || (mine.pending && *ms != mine.stamp.ms),
                },
        },
    }
}

/// Alles davor (1.1.2026) stammt von einer Uhr, die nicht gestellt war. Wie alt
/// so ein Grabstein ist, weiß niemand, er verfällt daher nicht.
const REAL_MS: i64 = 1_767_225_600_000;

/// Alte Grabsteine zählen nicht mehr. Die Grenze hängt nur vom Bestand ab,
/// damit zwei Rahmen mit gleichem Stand auch dieselbe Summe haben.
pub fn current(entries: &BTreeMap<ItemKey, Entry>, proto: u32) -> impl Iterator<Item = (&ItemKey, &Entry)> {
    // Eine ältere Fassung hat die neueren Arten nicht, auch nicht für die Grenze.
    let newest = entries.iter().filter(|(k, _)| spoken(k, proto)).map(|(_, e)| e.stamp.ms).max().unwrap_or(0);
    entries
        .iter()
        .filter(move |(k, e)| spoken(k, proto) && (!e.deleted || e.stamp.ms < REAL_MS || e.stamp.ms > newest - TOMBSTONE_MS))
}

/// Fingerabdruck des ganzen Stands, soweit ihn die Protokollfassung kennt.
pub fn digest(entries: &BTreeMap<ItemKey, Entry>, proto: u32) -> String {
    let mut h = sha::Context::new(&sha::SHA256);
    for (key, e) in current(entries, proto) {
        for part in [key.as_str(), &e.stamp.ms.to_string(), &e.stamp.by] {
            h.update(&(part.len() as u32).to_be_bytes());
            h.update(part.as_bytes());
        }
    }
    hex(h.finish().as_ref())
}
