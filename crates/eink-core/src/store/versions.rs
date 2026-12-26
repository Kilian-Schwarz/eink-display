//! Frühere Fassungen ohne Löschgrenze.
//!
//! Neue Stände liegen einzeln als `<zeit>.json`, bei Seiten wie bisher in
//! `designs/history/<id>/`, wo auch die Go-Version sie findet. Werden es mehr
//! als [`LOOSE`], wandern die ältesten [`BATCH`] zusammen in ein Paket
//! `versions/<strom>/<von>_<bis>_<anzahl>.pack`, außerhalb der Ordner, in denen
//! die Go-Version löscht. Ein Paket wird nie mehr geändert.
//!
//! Aufbau: Kennung, vier u32 LE (Länge und CRC von Kopf und Rumpf), Kopf,
//! Rumpf; beide mit deflate gepackt. Der Kopf reicht für Listen und für die
//! Frage, welche Bilder gebraucht werden, der Rumpf enthält die Inhalte.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{fs, safe_name, Store, StoreError};
use crate::photos::PhotoExtra;
use crate::plan::Plan;

pub(super) const VERSIONS: &str = "versions";
/// So viele Stände bleiben einzeln. Die Go-Version kürzt auf 50, nach einem
/// Rückweg gehen also erst nach 20 Änderungen je Seite Stände verloren.
const LOOSE: usize = 30;
const BATCH: usize = 21;
const MAGIC: &[u8; 8] = b"EINKVER1";
const MAX_HEAD: u64 = 4 << 20;
const MAX_BODY: u64 = 64 << 20;
/// Länge von `2027-02-27T18-20-00`.
const STAMP: usize = 19;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub timestamp: String,
    pub description: String,
    pub size: u64,
}

/// Ein Stück der Liste, neueste zuerst.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub items: Vec<HistoryEntry>,
    /// Als `before` für das nächste Stück; `None` am Ende.
    pub next: Option<String>,
    pub total: usize,
    /// Pakete, die sich nicht lesen lassen.
    pub damaged: usize,
}

/// Ein Stand im Kopf eines Pakets.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Head {
    pub t: String,
    #[serde(default)]
    pub d: String,
    s: u64,
    /// Bilddateien, die der Stand nennt.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub i: BTreeSet<String>,
    o: u64,
}

struct Pack {
    from: String,
    to: String,
    count: usize,
    path: PathBuf,
}

/// Alle Fassungen einer Sache.
pub(super) struct Stream {
    pub loose: PathBuf,
    pub packs: PathBuf,
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn is_stamp(t: &str) -> bool {
    t.len() == STAMP
        && t.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 | 13 | 16 => b == b'-',
            10 => b == b'T',
            _ => b.is_ascii_digit(),
        })
}

/// Alles im JSON, was wie der Name eines Bilds aussieht. Lieber einen zu viel
/// als ein Foto übersehen.
pub(super) fn image_names(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::String(s) => {
            let name = s.rsplit('/').next().unwrap_or(s);
            let low = name.to_ascii_lowercase();
            if [".png", ".jpg", ".jpeg"].iter().any(|e| low.ends_with(e)) && safe_name(name).is_ok() {
                out.insert(name.into());
            }
        }
        Value::Array(a) => a.iter().for_each(|v| image_names(v, out)),
        Value::Object(o) => {
            for (k, v) in o {
                // Fotoangaben haben den Namen als Schlüssel.
                image_names(&Value::String(k.clone()), out);
                image_names(v, out);
            }
        }
        _ => {}
    }
}

fn deflate(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::best());
    e.write_all(data)?;
    e.finish()
}

fn crc(data: &[u8]) -> u32 {
    let mut c = Crc::new();
    c.update(data);
    c.sum()
}

fn build(entries: &[(String, Vec<u8>)]) -> io::Result<Vec<u8>> {
    let (mut heads, mut body) = (Vec::new(), Vec::new());
    for (t, bytes) in entries {
        let v: Value = serde_json::from_slice(bytes)?;
        let mut i = BTreeSet::new();
        image_names(&v, &mut i);
        // Ohne Einrückung; die Felder bleiben alle erhalten.
        let text = serde_json::to_vec(&v)?;
        let d = v["description"].as_str().unwrap_or_default().to_string();
        heads.push(Head { t: t.clone(), d, s: text.len() as u64, i, o: body.len() as u64 });
        body.extend(text);
    }
    let (head, body) = (deflate(&serde_json::to_vec(&heads)?)?, deflate(&body)?);
    let mut out = MAGIC.to_vec();
    for n in [head.len() as u32, body.len() as u32, crc(&head), crc(&body)] {
        out.extend(n.to_le_bytes());
    }
    out.extend(head);
    out.extend(body);
    Ok(out)
}

impl Pack {
    fn parse(path: PathBuf) -> Option<Pack> {
        let name = path.file_name()?.to_str()?.strip_suffix(".pack")?;
        let mut parts = name.split('_');
        let (from, to, count) = (parts.next()?, parts.next()?, parts.next()?);
        if !is_stamp(from) || !is_stamp(to) || parts.next().is_some() {
            return None;
        }
        Some(Pack { from: from.into(), to: to.into(), count: count.parse().ok()?, path })
    }

    fn covers(&self, t: &str) -> bool {
        self.from.as_str() <= t && t <= self.to.as_str()
    }

    /// Kopf und die geöffnete Datei, die am Rumpf steht, samt dessen Länge und CRC.
    fn open(&self) -> io::Result<(Vec<Head>, std::fs::File, u32, u32)> {
        let mut f = std::fs::File::open(&self.path)?;
        let mut start = [0; 24];
        f.read_exact(&mut start)?;
        let n = |i: usize| u32::from_le_bytes([start[i], start[i + 1], start[i + 2], start[i + 3]]);
        if &start[..8] != MAGIC || u64::from(n(8)) > MAX_HEAD {
            return Err(bad("kein Paket"));
        }
        let mut head = vec![0; n(8) as usize];
        f.read_exact(&mut head)?;
        if crc(&head) != n(16) {
            return Err(bad("Prüfsumme des Kopfs"));
        }
        let mut json = Vec::new();
        DeflateDecoder::new(&head[..]).take(MAX_HEAD).read_to_end(&mut json)?;
        Ok((serde_json::from_slice(&json)?, f, n(12), n(20)))
    }

    fn heads(&self) -> io::Result<Vec<Head>> {
        Ok(self.open()?.0)
    }

    /// Die gesuchten Stände als JSON, geprüft gegen die Prüfsumme.
    fn read(&self, want: impl Fn(&str) -> bool) -> io::Result<Vec<(String, Vec<u8>)>> {
        let (heads, mut f, len, sum) = self.open()?;
        if u64::from(len) > MAX_BODY || f.metadata()?.len() < u64::from(len) {
            return Err(bad("Rumpf zu kurz"));
        }
        let mut body = vec![0; len as usize];
        f.read_exact(&mut body)?;
        if crc(&body) != sum {
            return Err(bad("Prüfsumme des Rumpfs"));
        }
        let mut text = DeflateDecoder::new(&body[..]).take(MAX_BODY);
        let (mut at, mut out) = (0, Vec::new());
        for h in heads {
            if h.o < at || h.s > MAX_BODY {
                return Err(bad("Reihenfolge"));
            }
            if !want(&h.t) {
                continue;
            }
            io::copy(&mut (&mut text).take(h.o - at), &mut io::sink())?;
            let mut one = Vec::new();
            (&mut text).take(h.s).read_to_end(&mut one)?;
            if one.len() as u64 != h.s {
                return Err(bad("Rumpf zu kurz"));
            }
            at = h.o + h.s;
            out.push((h.t, one));
        }
        Ok(out)
    }
}

impl Stream {
    fn names(&self) -> io::Result<Vec<String>> {
        super::designs::json_names(&self.loose)
    }

    fn list_packs(&self) -> io::Result<Vec<Pack>> {
        let entries = match std::fs::read_dir(&self.packs) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut packs: Vec<Pack> = entries.flatten().filter_map(|e| Pack::parse(e.path())).collect();
        packs.sort_by(|a, b| (&a.to, &a.from).cmp(&(&b.to, &b.from)));
        Ok(packs)
    }

    fn loose_path(&self, t: &str) -> PathBuf {
        self.loose.join(format!("{t}.json"))
    }

    pub fn is_empty(&self) -> bool {
        self.names().is_ok_and(|n| n.is_empty()) && self.list_packs().is_ok_and(|p| p.is_empty())
    }

    fn loose_head(&self, t: String) -> Option<Head> {
        let bytes = std::fs::read(self.loose_path(&t)).ok()?;
        let v: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let mut i = BTreeSet::new();
        image_names(&v, &mut i);
        let d = v["description"].as_str().unwrap_or_default().to_string();
        Some(Head { t, d, s: bytes.len() as u64, i, o: 0 })
    }

    /// Geht alle Stände durch, ohne je mehr als ein Paket im Speicher zu haben.
    pub fn each(&self, mut f: impl FnMut(Head)) {
        let mut loose = BTreeSet::new();
        for t in self.names().unwrap_or_default() {
            loose.insert(t.clone());
            self.loose_head(t).into_iter().for_each(&mut f);
        }
        for p in self.list_packs().unwrap_or_default() {
            match p.heads() {
                Ok(heads) => heads.into_iter().filter(|h| !loose.contains(&h.t)).for_each(&mut f),
                Err(e) => log::warn!("Fassungen {}: {e}", p.path.display()),
            }
        }
    }

    /// Höchstens `limit` Stände vor `before`. Liest nur die Pakete, die dafür
    /// nötig sind; auch 5000 Stände kosten so nur ein paar kleine Lesevorgänge.
    pub fn page(&self, before: Option<&str>, limit: usize) -> HistoryPage {
        let older = |t: &str| before.is_none_or(|b| t < b);
        let names = self.names().unwrap_or_default();
        let packs = self.list_packs().unwrap_or_default();
        let total = names.len() + packs.iter().map(|p| p.count).sum::<usize>();
        let mut damaged = 0;
        // Eins mehr als nötig sagt, ob es weitergeht.
        let need = limit.saturating_add(1);
        let mut found: BTreeMap<String, Head> = BTreeMap::new();
        for t in names.into_iter().rev().filter(|t| older(t)).take(need) {
            if let Some(h) = self.loose_head(t) {
                found.insert(h.t.clone(), h);
            }
        }
        for p in packs.iter().rev().filter(|p| older(&p.from)) {
            // Nach `to` absteigend: Reicht dieses nicht heran, reicht keins mehr.
            if found.len() >= need && found.keys().nth_back(need - 1).is_some_and(|t| p.to < *t) {
                break;
            }
            match p.heads() {
                Ok(heads) => {
                    for h in heads.into_iter().filter(|h| older(&h.t)) {
                        found.entry(h.t.clone()).or_insert(h);
                    }
                    while found.len() > need {
                        found.pop_first();
                    }
                }
                Err(e) => {
                    log::warn!("Fassungen {}: {e}", p.path.display());
                    damaged += 1;
                }
            }
        }
        let more = found.len() > limit;
        let items: Vec<HistoryEntry> = found
            .into_values()
            .rev()
            .take(limit)
            .map(|h| HistoryEntry { timestamp: h.t, description: h.d, size: h.s })
            .collect();
        let next = items.last().filter(|_| more).map(|e| e.timestamp.clone());
        HistoryPage { items, next, total, damaged }
    }

    pub fn load(&self, t: &str) -> Result<Vec<u8>, StoreError> {
        match std::fs::read(self.loose_path(safe_name(t)?)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            other => return Ok(other?),
        }
        for p in self.list_packs()?.iter().filter(|p| p.covers(t)) {
            let found = p
                .read(|x| x == t)
                .map_err(|e| StoreError::Io(format!("Fassung beschädigt: {e}")))?;
            if let Some((_, bytes)) = found.into_iter().next() {
                return Ok(bytes);
            }
        }
        Err(StoreError::NotFound)
    }

    fn exists(&self, t: &str, packs: &[Pack]) -> bool {
        self.loose_path(t).exists()
            || packs.iter().filter(|p| p.covers(t)).any(|p| {
                // Unlesbares gilt als belegt.
                p.heads().map_or(true, |h| h.iter().any(|h| h.t == t))
            })
    }

    /// Hebt einen Stand auf, außer er gleicht dem jüngsten. `same` vergleicht
    /// die abgelegten Inhalte.
    pub fn keep(
        &self,
        mut rest: Map<String, Value>,
        now: Timestamp,
        same: impl Fn(&Value, &Map<String, Value>) -> bool,
    ) -> Result<(), StoreError> {
        // Fotoangaben kommen aus zwei Richtungen: Oberfläche und Gleichlauf.
        static TURN: Mutex<()> = Mutex::new(());
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        make_dir(&self.loose)?;
        fs::clean_tmp(&self.loose);
        let newest = self.page(None, 1).items.into_iter().next();
        if let Some(old) = newest.and_then(|e| self.load(&e.timestamp).ok()) {
            if serde_json::from_slice(&old).is_ok_and(|old| same(&old, &rest)) {
                return Ok(());
            }
        }
        let packs = self.list_packs()?;
        // Zwei Stände in derselben Sekunde dürfen sich nicht überschreiben.
        let t = (0..)
            .map(|s| now + jiff::SignedDuration::from_secs(s))
            .map(|at| at.strftime("%Y-%m-%dT%H-%M-%S").to_string())
            .find(|t| !self.exists(t, &packs))
            .expect("die Suche endet beim ersten freien Namen");
        rest.insert("timestamp".into(), Value::String(t.clone()));
        rest.insert("saved_at".into(), Value::String(now.to_string()));
        fs::write_json(&self.loose_path(&t), &rest, fs::PUBLIC)?;
        // Packen spart nur Platz: Scheitert es, bleibt alles einzeln liegen.
        if let Err(e) = self.pack() {
            log::warn!("Fassungen nicht gepackt: {e}");
        }
        Ok(())
    }

    /// Packt die ältesten Stände. Einzelne Dateien verschwinden erst, wenn das
    /// Paket auf der Karte liegt und sich wieder lesen lässt.
    fn pack(&self) -> io::Result<()> {
        while self.names()?.len() > LOOSE {
            make_dir(&self.packs)?;
            fs::clean_tmp(&self.packs);
            let mut chosen = Vec::new();
            for t in self.names()?.into_iter().filter(|t| is_stamp(t)) {
                let bytes = std::fs::read(self.loose_path(&t))?;
                // Beschädigtes bleibt, wie es ist.
                if serde_json::from_slice::<Value>(&bytes).is_err() || self.finish(&t, &bytes)? {
                    continue;
                }
                chosen.push((t, bytes));
                if chosen.len() == BATCH {
                    break;
                }
            }
            if chosen.len() < BATCH {
                return Ok(());
            }
            let (from, to) = (&chosen[0].0, &chosen[BATCH - 1].0);
            let path = self.packs.join(format!("{from}_{to}_{BATCH}.pack"));
            let packed = build(&chosen)?;
            // Ohne die Reserve anzutasten.
            fs::write_new(&path, &packed, fs::PUBLIC)?;
            for (t, bytes) in &chosen {
                if !self.finish(t, bytes)? {
                    return Err(bad("Paket liest sich anders zurück"));
                }
            }
        }
        Ok(())
    }

    /// Löscht eine einzelne Datei, deren Stand schon in einem Paket liegt.
    fn finish(&self, t: &str, bytes: &[u8]) -> io::Result<bool> {
        let want: Value = serde_json::from_slice(bytes)?;
        for p in self.list_packs()?.iter().filter(|p| p.covers(t)) {
            let Ok(found) = p.read(|x| x == t) else { continue };
            if found.iter().any(|(_, b)| serde_json::from_slice::<Value>(b).is_ok_and(|v| v == want)) {
                fs::remove(&self.loose_path(t))?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Löscht alle Fassungen endgültig.
    pub fn erase(&self) -> io::Result<()> {
        for dir in [&self.loose, &self.packs] {
            match std::fs::remove_dir_all(dir) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => fs::sync_dir(dir),
            }
        }
        Ok(())
    }
}

/// Neue Ordner müssen selbst auf der Karte stehen, bevor etwas hineinkommt.
fn make_dir(dir: &Path) -> io::Result<()> {
    if !dir.is_dir() {
        std::fs::create_dir_all(dir)?;
        fs::sync_dir(dir);
        dir.parent().into_iter().for_each(fs::sync_dir);
    }
    Ok(())
}

fn differs_only_in_time(key: &'static str) -> impl Fn(&Value, &Map<String, Value>) -> bool {
    move |old, new| {
        let plain = |v: Option<&Value>| {
            let mut v = v.cloned().unwrap_or_default();
            if let Some(o) = v.as_object_mut() {
                o.remove("updated_at");
                o.remove("active");
            }
            v
        };
        plain(old.get(key)) == plain(new.get(key))
    }
}

impl Store {
    pub(super) fn design_versions(&self, id: &str) -> Result<Stream, StoreError> {
        let id = safe_name(id)?;
        Ok(Stream {
            loose: self.path("designs/history").join(id),
            packs: self.path(VERSIONS).join("design").join(id),
        })
    }

    pub(super) fn own_versions(&self, what: &str) -> Stream {
        let dir = self.path(VERSIONS).join(what);
        Stream { loose: dir.clone(), packs: dir }
    }

    pub(super) fn keep_design(&self, d: &crate::Design, now: Timestamp) -> Result<(), StoreError> {
        let mut rest = Map::new();
        rest.insert("description".into(), format!("{} - {} elements", d.name, d.elements.len()).into());
        rest.insert("design".into(), to_value(d)?);
        // Kennungen, die kein Dateiname sein können (sehr alte Dateien, andere
        // Rahmen): lieber ohne Verlauf als weder änderbar noch löschbar.
        let Ok(versions) = self.design_versions(&d.id) else { return Ok(()) };
        versions.keep(rest, now, differs_only_in_time("design"))
    }

    // --- Plan ---

    /// Hebt den Plan auf, bevor `new` ihn ersetzt.
    pub(super) fn keep_plan(&self, old: &Plan, new: &Plan) -> Result<(), StoreError> {
        if old == new || *old == Plan::default() {
            return Ok(());
        }
        let mut rest = Map::new();
        let n = old.entries.len();
        rest.insert("description".into(), format!("{n} entries").into());
        rest.insert("plan".into(), to_value(old)?);
        self.own_versions("plan").keep(rest, Timestamp::now(), differs_only_in_time("plan"))
    }

    /// Frühere Pläne, neueste zuerst.
    pub fn plan_history(&self, before: Option<&str>, limit: usize) -> HistoryPage {
        self.own_versions("plan").page(before, limit)
    }

    /// Zurückholen: diesen Plan mit [`Store::set_plan`] speichern, dann bleibt
    /// auch der jetzige erhalten.
    pub fn plan_version(&self, timestamp: &str) -> Result<Plan, StoreError> {
        self.version("plan", timestamp)
    }

    // --- Fotoangaben ---

    /// Hebt Ausschnitt, Drehung und Regler auf, bevor sie sich ändern.
    pub(super) fn keep_extras(
        &self,
        old: &BTreeMap<String, PhotoExtra>,
        new: &BTreeMap<String, PhotoExtra>,
    ) -> Result<(), StoreError> {
        let changed: BTreeMap<_, _> = old
            .iter()
            .filter(|(name, e)| **e != PhotoExtra::default() && new.get(*name).is_some_and(|n| n != *e))
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        let mut rest = Map::new();
        rest.insert("photos".into(), to_value(&changed)?);
        self.own_versions("photos").keep(rest, Timestamp::now(), |_, _| false)
    }

    /// Zeitpunkte, zu denen sich die Angaben dieses Fotos änderten, neueste
    /// zuerst.
    pub fn photo_history(&self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.own_versions("photos").each(|h| {
            if h.i.contains(name) {
                out.push(h.t);
            }
        });
        out.sort_by(|a, b| b.cmp(a));
        out
    }

    /// Die Angaben bis zu diesem Zeitpunkt.
    pub fn photo_version(&self, name: &str, timestamp: &str) -> Result<PhotoExtra, StoreError> {
        let mut all: BTreeMap<String, PhotoExtra> = self.version("photos", timestamp)?;
        all.remove(name).ok_or(StoreError::NotFound)
    }

    fn version<T: serde::de::DeserializeOwned>(&self, what: &str, t: &str) -> Result<T, StoreError> {
        let bytes = self.own_versions(what).load(t)?;
        let mut v: Value = serde_json::from_slice(&bytes).map_err(|e| StoreError::Io(e.to_string()))?;
        serde_json::from_value(v[what].take()).map_err(|e| StoreError::Io(e.to_string()))
    }
}

fn to_value<T: Serialize>(v: &T) -> Result<Value, StoreError> {
    serde_json::to_value(v).map_err(|e| StoreError::Io(e.to_string()))
}
