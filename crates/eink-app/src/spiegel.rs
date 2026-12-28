//! „Nur das Gezeigte“: was hinausgeht und was der andere daraus zeigt.
//!
//! Adressen, Kennungen und Orte der Quellen bleiben hier. An ihrer Stelle stehen
//! Marken, und unter denselben Marken reist mit, was sie zuletzt geliefert haben.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use eink_core::store::Mirrored;
use eink_core::*;
use eink_sync::crypto::{sha256, sha256_file};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const FASSUNG: u32 = 1;
/// So viele Dateien nimmt der andere an.
const MOST_FILES: usize = 40;
/// Der Folgende hält Werte frisch, solange der Vorgebende sie frisch fand.
const NEVER_OLD: i64 = 24 * 400;
/// So weit reichen mitgegebene Termine.
const DAYS_BACK: i64 = 2;
const DAYS_AHEAD: i64 = 400;
/// Felder ohne Nutzen für das Bild.
const DROP: [&str; 9] = ["ssid", "ip", "base_url", "token", "key_label", "location", "host", "password", "wifi"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Age {
    Fresh,
    /// Am Element steht „Stand …“.
    Noted,
    /// Wird nicht mehr gezeigt.
    Old,
}

type Value1 = (SourceKey, Option<Arc<Fetched>>, Age);

/// Was gerade am Panel steht, mit allem, was es dafür brauchte.
pub struct Shot {
    page: Page,
    /// Zusatz im Foto, siehe [`Resolved::line`].
    line: String,
    title: String,
    /// Gezeichnete Fotos der Seite samt Einstellungen.
    photos: Vec<(DrawnPhoto, PhotoExtra)>,
    /// Je Element der Seite.
    values: Vec<Vec<Value1>>,
    tz: String,
    /// Ein Mensch hat es gerade verlangt.
    hand: bool,
}

impl Shot {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        store: &Store, page: &Page, line: &str, title: String, drawn: &[DrawnPhoto], sources: &dyn SourceView, tz: &str, hand: bool, now: Timestamp,
    ) -> Shot {
        let photos = match page {
            Page::Photo(name) => vec![(DrawnPhoto { element: 0, name: name.clone(), line: String::new() }, store.photo(name))],
            _ => drawn.iter().map(|d| (d.clone(), store.photo(&d.name))).collect(),
        };
        let values = match page {
            Page::Design(d) => d.elements.iter().map(|e| values(e, sources, now)).collect(),
            _ => Vec::new(),
        };
        Shot { page: page.clone(), line: line.into(), title, photos, values, tz: tz.into(), hand }
    }

    /// Ergibt für den anderen dasselbe Bild.
    pub fn same(&self, o: &Shot) -> bool {
        let value = |a: &Value1, b: &Value1| {
            let data = match (&a.1, &b.1) {
                (Some(x), Some(y)) => x.data == y.data && (a.2 != Age::Noted || x.fetched_at == y.fetched_at),
                (x, y) => x.is_none() && y.is_none(),
            };
            a.0 == b.0 && a.2 == b.2 && data
        };
        let all = |a: &Vec<Value1>, b: &Vec<Value1>| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| value(a, b));
        (&self.page, &self.line, &self.title, &self.photos, &self.tz, self.hand)
            == (&o.page, &o.line, &o.title, &o.photos, &o.tz, o.hand)
            && self.values.len() == o.values.len()
            && self.values.iter().zip(&o.values).all(|(a, b)| all(a, b))
    }
}

fn values(e: &Element, sources: &dyn SourceView, now: Timestamp) -> Vec<Value1> {
    if !e.is_visible() {
        return Vec::new();
    }
    let hours = |k: &SourceKey| e.properties.get("maxAgeHours").and_then(Value::as_i64).unwrap_or(k.max_age_hours()).clamp(1, NEVER_OLD);
    let one = |k: SourceKey| {
        let got = sources.get(&k);
        let age = got.as_ref().map_or(Age::Old, |f| {
            let end = f.fetched_at.saturating_add(SignedDuration::from_hours(hours(&k))).unwrap_or(Timestamp::MAX);
            let missed = f.failing_since.filter(|_| f.error.is_some()).and_then(|t| t.checked_add(eink_render::MISSED_TWICE).ok());
            match () {
                () if now >= end => Age::Old,
                () if missed.is_some_and(|t| now >= t) => Age::Noted,
                () => Age::Fresh,
            }
        });
        (k, got, age)
    };
    eink_render::keys_of(e).into_iter().map(one).collect()
}

#[derive(Serialize, Deserialize)]
struct Stand {
    v: u32,
    /// Name des vorgebenden Rahmens.
    name: String,
    title: String,
    tz: String,
    hand: bool,
    page: StandPage,
    /// Prüfsumme oder Name eines mitgelieferten Bilds.
    photos: BTreeMap<String, PhotoExtra>,
    /// Name der Schrift zu Prüfsumme.
    fonts: BTreeMap<String, String>,
    sources: Vec<(SourceKey, Fetched)>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
// Lebt nur beim Packen und Lesen, einmal.
#[allow(clippy::large_enum_variant)]
enum StandPage {
    Design(Design),
    Photo(String),
    Builtin,
}

/// Fertig für [`eink_sync::Host::given`].
pub struct Packed {
    pub shown: eink_core::Shown,
    pub files: HashMap<String, PathBuf>,
}

/// Prüfsummen großer Dateien, solange sie sich nicht ändern.
#[derive(Default)]
pub struct Sums(HashMap<PathBuf, (SystemTime, u64, String)>);

impl Sums {
    fn of(&mut self, path: &PathBuf) -> Option<(String, u64)> {
        let meta = std::fs::metadata(path).ok()?;
        let (at, len) = (meta.modified().ok()?, meta.len());
        if let Some((_, _, sum)) = self.0.get(path).filter(|(a, l, _)| (*a, *l) == (at, len)) {
            return Some((sum.clone(), len));
        }
        let sum = sha256_file(path).ok()?;
        self.0.insert(path.clone(), (at, len, sum.clone()));
        Some((sum, len))
    }
}

struct Packer<'a> {
    store: &'a Store,
    sums: &'a mut Sums,
    photos: BTreeMap<String, PhotoExtra>,
    fonts: BTreeMap<String, String>,
    files: HashMap<String, PathBuf>,
    blobs: Vec<BlobRef>,
}

impl Packer<'_> {
    fn file(&mut self, path: PathBuf) -> Option<String> {
        let (sha256, size) = self.sums.of(&path)?;
        if self.files.insert(sha256.clone(), path).is_none() {
            self.blobs.push(BlobRef { sha256: sha256.clone(), size });
        }
        Some(sha256)
    }

    /// Kennung, unter der der andere das Foto findet. `None`: Es bleibt hier.
    fn photo(&mut self, name: &str, extra: &PhotoExtra, line: &str) -> Option<String> {
        if extra.hidden {
            return None;
        }
        let id = if is_bundled(name) { name.to_string() } else { self.file(self.store.image_path(name).ok()?)? };
        let extra = PhotoExtra { title: String::new(), taken_at: None, no_memory: false, caption: with_line(line, &extra.caption), ..extra.clone() };
        self.photos.insert(id.clone(), extra);
        Some(id)
    }

    fn fonts(&mut self, v: &Value) {
        match v {
            Value::Object(o) => {
                if let Some(family) = o.get("fontFamily").and_then(Value::as_str).filter(|f| !f.is_empty()) {
                    for name in [family.to_string(), format!("{family}.ttf"), format!("{family}.otf")] {
                        let Ok(path) = self.store.font_path(&name) else { continue };
                        if let Some(sha) = self.file(path) {
                            self.fonts.insert(name, sha);
                        }
                        break;
                    }
                }
                o.values().for_each(|v| self.fonts(v));
            }
            Value::Array(a) => a.iter().for_each(|v| self.fonts(v)),
            _ => {}
        }
    }
}

/// Text unten links im Foto.
pub fn with_line(line: &str, caption: &str) -> String {
    match (line, caption.trim()) {
        ("", _) => caption.into(),
        (line, "") => line.into(),
        (line, own) => format!("{line}: {own}"),
    }
}

fn mark(raw: &str, element: usize, seen: &mut Vec<String>) -> String {
    let at = seen.iter().position(|s| s == raw).unwrap_or_else(|| {
        seen.push(raw.into());
        seen.len() - 1
    });
    format!("{element}-{at}")
}

/// Ersetzt, was nur hier gilt. Gleiches bekommt dieselbe Marke.
fn scrub(v: &mut Value, element: usize, seen: &mut Vec<String>) {
    match v {
        Value::Object(o) => scrub_all(o, element, seen),
        Value::Array(a) => a.iter_mut().for_each(|v| scrub(v, element, seen)),
        // Fängt, was jemand später an ein Feld anbaut, das hier niemand kennt.
        Value::String(s) if s.contains("://") || s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("webcal:")) => s.clear(),
        _ => {}
    }
}

fn scrub_all(o: &mut Props, element: usize, seen: &mut Vec<String>) {
    o.retain(|k, _| !DROP.contains(&k.as_str()));
    for k in ["usePlace", "useBirthdays"] {
        // Ort und Geburtstage sind schon eingesetzt.
        o.remove(k);
    }
    if o.contains_key("latitude") || o.contains_key("longitude") {
        o.insert("latitude".into(), (element as f64 / 100.0 % 90.0).into());
        o.insert("longitude".into(), 1.0.into());
    }
    for (k, v) in o.iter_mut() {
        match (k.as_str(), &*v) {
            ("icalUrl" | "icalurl" | "feedUrl" | "url", Value::String(s)) if !s.trim().is_empty() => {
                *v = format!("https://{}.invalid/", mark(s.trim(), element, seen)).into();
            }
            ("entityId", Value::String(s)) => {
                let all = s.split(',').map(str::trim).filter(|s| !s.is_empty());
                let all: Vec<String> = all.map(|s| format!("marke.{}", mark(s, element, seen))).collect();
                *v = all.join(",").into();
            }
            _ => scrub(v, element, seen),
        }
    }
}

/// Nur, was dieses Element zeigen kann.
fn trimmed(e: &Element, key: &SourceKey, several: bool, data: &SourceData, now: Timestamp) -> SourceData {
    let text = |k: &str| e.properties.get(k).and_then(Value::as_str).unwrap_or_default();
    let hours = |d: i64| SignedDuration::from_hours(24 * d);
    match data {
        SourceData::Calendar(events) => {
            let (from, to) = (now.saturating_sub(hours(DAYS_BACK)), now.saturating_add(hours(DAYS_AHEAD)));
            let (from, to) = (from.unwrap_or(Timestamp::MIN), to.unwrap_or(Timestamp::MAX));
            let day = |t: Timestamp| t.to_zoned(jiff::tz::TimeZone::UTC).date();
            let near = |e: &&Event| match e.when {
                EventTime::AllDay { from: a, to_incl: b } => b >= day(from) && a <= day(to),
                EventTime::Timed { start, end } => end >= from && start <= to,
            };
            let place = text("layout") == "detailed";
            let own = |e: &Event| Event {
                // Kennungen enthalten oft den Namen des Anbieters oder eine Adresse.
                uid: if e.uid.is_empty() { String::new() } else { sha256(e.uid.as_bytes())[..16].into() },
                location: if place { e.location.clone() } else { String::new() },
                ..e.clone()
            };
            SourceData::Calendar(events.iter().filter(near).map(own).collect())
        }
        SourceData::Json(json) => {
            let path = text("jsonPath").trim().split('.').filter(|s| !s.is_empty());
            let found = path.into_iter().try_fold(json, |v, key| match v {
                Value::Array(a) => key.parse::<usize>().ok().and_then(|i| a.get(i)),
                v => v.get(key),
            });
            let value = match found {
                Some(Value::String(s)) => s.chars().take(200).collect::<String>().into(),
                Some(v @ (Value::Array(_) | Value::Object(_))) => v.to_string().chars().take(200).collect::<String>().into(),
                Some(v) => v.clone(),
                None => Value::Null,
            };
            SourceData::Json(serde_json::json!({ "wert": value }))
        }
        SourceData::Hass(s) => {
            let named = several && text("hassMode") != "alarm";
            // Ohne Namen steht die Kennung selbst am Display.
            let name = if s.name.is_empty() { &s.entity } else { &s.name };
            let entity = if let SourceKey::Hass { entity } = key { entity.clone() } else { String::new() };
            SourceData::Hass(HassState { entity, name: if named { name.clone() } else { String::new() }, ..s.clone() })
        }
        SourceData::System(s) => {
            let named = text("layout") == "custom" && text("customTemplate").contains("%hostname%");
            SourceData::System(SystemInfo { hostname: if named { s.hostname.clone() } else { String::new() }, ..s.clone() })
        }
        other => other.clone(),
    }
}

/// `Err`: Der Grund, aus dem nichts hinausgeht.
pub fn pack(store: &Store, sums: &mut Sums, shot: &Shot, name: &str, now: Timestamp) -> Result<Packed, &'static str> {
    let mut p = Packer { store, sums, photos: BTreeMap::new(), fonts: BTreeMap::new(), files: HashMap::new(), blobs: Vec::new() };
    let mut sources: Vec<(SourceKey, Fetched)> = Vec::new();
    let page = match &shot.page {
        Page::Design(d) if d.has_wifi_code() => return Err("wifi"),
        Page::Design(d) => StandPage::Design(design(d, shot, &mut p, &mut sources, now)),
        Page::Photo(_) => {
            let (d, extra) = shot.photos.first().ok_or("missing")?;
            StandPage::Photo(p.photo(&d.name, extra, &shot.line).ok_or(if extra.hidden { "hidden" } else { "missing" })?)
        }
        Page::Builtin => StandPage::Builtin,
        Page::Screen(_) => return Err("screen"),
    };
    if p.blobs.len() > MOST_FILES {
        return Err("too_big");
    }
    let (photos, fonts, files, blobs) = (p.photos, p.fonts, p.files, p.blobs);
    let stand = Stand {
        v: FASSUNG,
        name: name.into(),
        title: shot.title.clone(),
        tz: shot.tz.clone(),
        hand: shot.hand,
        page,
        photos,
        fonts,
        sources,
    };
    let doc = serde_json::to_value(stand).map_err(|_| "missing")?;
    let rev = sha256(doc.to_string().as_bytes())[..32].to_string();
    Ok(Packed { shown: eink_core::Shown { rev, doc, blobs }, files })
}

fn design(d: &Design, shot: &Shot, p: &mut Packer<'_>, sources: &mut Vec<(SourceKey, Fetched)>, now: Timestamp) -> Design {
    let mut out = Design::new("", d.name.clone());
    out.canvas = Canvas { extra: Props::new(), ..d.canvas.clone() };
    out.timestamp = String::new();
    (out.created_at, out.updated_at) = (None, None);
    for (i, e) in d.elements.iter().enumerate().filter(|(_, e)| e.is_visible()) {
        let mut e = Element { extra: Props::new(), ..e.clone() };
        let was = eink_render::keys_of(&e);
        if e.kind == "image" {
            // Alben kennt nur dieser Rahmen: Es geht das Foto, das gerade zu sehen ist.
            let Some((drawn, extra)) = shot.photos.iter().find(|(d, _)| d.element == i) else { continue };
            let Some(id) = p.photo(&drawn.name, extra, "") else { continue };
            for k in ["source", "src"] {
                e.properties.remove(k);
            }
            e.properties.insert("image".into(), id.into());
            if !drawn.line.is_empty() {
                e.properties.insert(eink_render::SHOWN_LINE.into(), drawn.line.clone().into());
            }
        }
        // Text und Code zeigen ihren Inhalt, er ist kein Geheimnis.
        if matches!(e.kind.as_str(), "text" | "i-text" | "textbox" | "widget_qr") {
            e.properties.retain(|k, _| !DROP.contains(&k.as_str()));
        } else {
            scrub_all(&mut e.properties, i, &mut Vec::new());
        }
        let now_keys = eink_render::keys_of(&e);
        let clean = was.len() == now_keys.len() && now_keys.iter().all(|k| *k == SourceKey::System || !was.contains(k));
        let values = shot.values.get(i).filter(|v| v.len() == was.len());
        let Some(values) = values.filter(|_| clean) else {
            log::warn!("Element {} geht nicht mit hinaus", e.kind);
            continue;
        };
        for ((_, got, age), key) in values.iter().zip(now_keys) {
            let Some(f) = got.as_ref().filter(|_| *age != Age::Old) else { continue };
            let noted = *age == Age::Noted;
            let data = trimmed(&e, &key, was.len() > 1, &f.data, now);
            let one = Fetched {
                data,
                // `EPOCH`: frisch, siehe `Follow::read`. Sonst wäre jeder Abruf ein neuer Stand.
                fetched_at: if noted { f.fetched_at } else { Timestamp::UNIX_EPOCH },
                failing_since: f.failing_since.filter(|_| noted),
                error: f.error.filter(|_| noted),
            };
            match sources.iter_mut().find(|(k, _)| *k == key) {
                Some((_, Fetched { data: SourceData::System(old), .. })) => {
                    if let SourceData::System(new) = one.data {
                        if old.hostname.is_empty() {
                            *old = new;
                        }
                    }
                }
                Some(_) => {}
                None => sources.push((key, one)),
            }
        }
        if !was.is_empty() {
            e.properties.insert("maxAgeHours".into(), NEVER_OLD.into());
        }
        if e.properties.contains_key("jsonPath") {
            e.properties.insert("jsonPath".into(), "wert".into());
        }
        p.fonts(&Value::Object(e.properties.clone()));
        out.elements.push(e);
    }
    out
}

/// Der letzte angekommene Stand, fertig zum Zeichnen.
pub struct Follow {
    pub from: DeviceId,
    /// Name des vorgebenden Rahmens.
    pub name: String,
    pub title: String,
    pub rev: String,
    pub page: Page,
    pub tz: jiff::tz::TimeZone,
    pub hand: bool,
    pub at: Timestamp,
    store: Store,
    photos: BTreeMap<String, PhotoExtra>,
    fonts: BTreeMap<String, String>,
    sources: HashMap<SourceKey, Arc<Fetched>>,
}

impl Follow {
    /// `None`: Diese Fassung kann den Stand nicht zeigen.
    pub fn read(store: &Store, m: Mirrored) -> Option<Follow> {
        let s: Stand = serde_json::from_value(m.shown.doc).map_err(|e| log::warn!("Spiegel: {e}")).ok()?;
        if s.v != FASSUNG {
            return None;
        }
        let page = match s.page {
            StandPage::Design(d) if d.has_wifi_code() => return None,
            StandPage::Design(d) => Page::Design(Arc::new(d)),
            StandPage::Photo(id) => Page::Photo(id),
            StandPage::Builtin => Page::Builtin,
        };
        let fresh = |f: Fetched| if f.fetched_at == Timestamp::UNIX_EPOCH { Fetched { fetched_at: m.at, ..f } } else { f };
        let short = |s: String| s.chars().filter(|c| !c.is_control()).take(60).collect::<String>();
        Some(Follow {
            from: m.from,
            name: short(s.name),
            title: short(s.title),
            rev: m.shown.rev,
            page,
            tz: crate::timezone(&s.tz),
            hand: s.hand,
            at: m.at,
            store: store.clone(),
            photos: s.photos,
            fonts: s.fonts,
            sources: s.sources.into_iter().map(|(k, f)| (k, Arc::new(fresh(f)))).collect(),
        })
    }

    pub fn image(&self, id: &str) -> Option<Arc<Decoded>> {
        let file;
        let bytes: &[u8] = match bundled_bytes(id) {
            Some(b) => b,
            None => {
                file = std::fs::read(self.store.mirror_path(id)?).ok()?;
                &file
            }
        };
        decode_image(bytes).map(Arc::new).map_err(|e| log::warn!("Spiegel: {e}")).ok()
    }

    pub fn photo(&self, id: &str) -> PhotoExtra {
        self.photos.get(id).cloned().unwrap_or_default()
    }

    /// Nur, was als Schrift geprüft ankam.
    pub fn font(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        std::fs::read(self.store.mirror_path(self.fonts.get(name)?)?).ok().map(Arc::new)
    }
}

impl SourceView for Follow {
    fn get(&self, key: &SourceKey) -> Option<Arc<Fetched>> {
        self.sources.get(key).cloned()
    }
}
