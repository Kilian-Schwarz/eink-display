//! Eine einzelne Seite als Datei weitergeben und wieder einlesen.
//!
//! Die Datei ist ein unverpacktes `.tar` (keine Entpackbomben): zuerst
//! `seite.json`, dann `fotos/…` und `schriften/…`. Private Angaben bleiben
//! draußen, wenn man sie nicht ausdrücklich mitgibt. Beim Einlesen gilt die
//! Datei als fremd: Namen aus ihr werden nie zu Pfaden, alles bekommt neue
//! Namen, Vorhandenes wird nie überschrieben.

use eink_core::{say, Say};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use axum::extract::{Path as Url, Query, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use eink_core::decode::MAX_PIXELS;
use eink_core::{image_size, Album, Canvas, Change, Design, Element, PhotoExtra, Props, Store, StoreError};
use eink_device::update::tar;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::Ctx;
use allowed::{keep, rules};
use words::{is_address, is_home, is_wifi, Words};

mod allowed;
pub mod shelf;
mod words;

use crate::http::{blocking, file, multipart, next_field, ok, save_field, ApiError, ApiResult};

const MANIFEST: &str = "seite.json";
const FORMAT: &str = "rahmen-seite";
const MAX_MANIFEST: u64 = 512 << 10;
const MAX_PHOTO: u64 = 10 << 20;
const MAX_FONT: u64 = 5 << 20;
const MAX_PHOTOS: usize = 40;
const MAX_FONTS: usize = 6;
const MAX_ELEMENTS: usize = 400;
/// So groß darf die ganze Datei sein; sie wird beim Speichern im Speicher gebaut.
const MAX_ARCHIVE: usize = 32 << 20;

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    design: Value,
    #[serde(default)]
    photos: Vec<Photo>,
    #[serde(default)]
    fonts: Vec<Named>,
    #[serde(default)]
    albums: Vec<Album>,
}

#[derive(Serialize, Deserialize)]
struct Photo {
    file: String,
    #[serde(default)]
    extra: PhotoExtra,
}

#[derive(Serialize, Deserialize)]
struct Named {
    file: String,
}

// --- Private Angaben ---

/// Ob eine Adresse schon dem Namen nach ins Heimnetz führt.
pub(crate) fn leads_home(url: &str) -> bool {
    words::public_name(url).is_none()
}

/// Ältere Namen für Text, wie sie auch der Rahmen versteht.
fn kind_of(el: &Element) -> &str {
    match el.kind.as_str() {
        "i-text" | "textbox" => "text",
        kind => kind,
    }
}

/// Feste Feiertage. Jeder andere Tag, der jährlich wiederkehrt, ist
/// wahrscheinlich ein Geburtstag oder Jahrestag.
const FEASTS: [&str; 12] = [
    "01-01", "01-06", "02-14", "05-01", "10-03", "10-31", "11-01", "12-06", "12-24", "12-25", "12-26", "12-31",
];

fn set(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.trim().is_empty() && s != "false",
        Some(Value::Null) | None => false,
        Some(_) => true,
    }
}

fn is_birthday(title: &str) -> bool {
    let t = title.to_lowercase();
    ["geburtstag", "birthday", "jahrestag", "hochzeitstag"].iter().any(|w| t.contains(w))
}

/// Ein Tag aus dem Leben einer Person: Geburtstag, Jahrestag.
fn personal(day: &Value) -> bool {
    let text = |k: &str| day.get(k).and_then(Value::as_str).unwrap_or("");
    let yearly = set(day.get("yearly")) || text("kind") == "yearly";
    set(day.get("birthday"))
        || is_birthday(text("title"))
        || (text("kind") == "since" && !text("date").is_empty())
        || (yearly && !text("date").is_empty() && !FEASTS.contains(&text("date")))
}

/// Zählt ein Countdown auf einen persönlichen Tag?
fn personal_timer(el: &Element) -> bool {
    let text = |k: &str| el.properties.get(k).and_then(Value::as_str).unwrap_or("");
    el.kind == "widget_timer"
        && (["label", "finishedText", "customTemplate"].iter().any(|k| is_birthday(text(k)))
            || el.properties.get("target").is_some_and(personal))
}

/// WLAN-Name und Passwort, die irgendwo auf der Seite eingetragen sind.
fn wifi_words(design: &Design) -> Words {
    fn walk(v: &Value, w: &mut Words) {
        match v {
            Value::Object(map) => {
                if let Some(wifi) = map.get("wifi") {
                    let text = |k: &str| wifi.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                    w.ssids.extend(text("ssid").map(String::from));
                    // Kürzere Passwörter gibt es nicht, sie träfen nur gewöhnliche Wörter.
                    w.passwords.extend(text("password").filter(|p| p.chars().count() >= 8).map(String::from));
                }
                map.values().for_each(|v| walk(v, w));
            }
            Value::Array(list) => list.iter().for_each(|v| walk(v, w)),
            _ => {}
        }
    }
    let mut w = Words::default();
    design.elements.iter().for_each(|el| walk(&Value::Object(el.properties.clone()), &mut w));
    w
}

/// Was an Privatem auf einer Seite steht, in Worten für Menschen.
fn private_parts(design: &Design) -> Vec<Say> {
    #[derive(Default)]
    struct Found {
        calendars: BTreeSet<String>,
        devices: BTreeSet<String>,
        place: bool,
        addresses: BTreeSet<String>,
        wifi: bool,
        name: bool,
        days: bool,
        pickups: bool,
    }
    fn walk(key: &str, v: &Value, f: &mut Found) {
        match v {
            Value::Object(map) => {
                if key == "wifi" && map.get("ssid").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) {
                    f.wifi = true;
                }
                f.days |= personal(v);
                for (k, v) in map {
                    walk(k, v, f);
                }
            }
            Value::Array(list) => list.iter().for_each(|v| walk(key, v, f)),
            Value::String(s) if !s.trim().is_empty() => match key {
                "icalUrl" => drop(f.calendars.insert(s.clone())),
                "entityId" => f.devices.extend(s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from)),
                "locationName" => f.place = true,
                "feedUrl" | "url" => drop(f.addresses.insert(s.clone())),
                _ if is_wifi(s) => f.wifi = true,
                _ if is_address(s) && Words::default().clean(s) != *s => drop(f.addresses.insert(s.clone())),
                _ => {}
            },
            Value::Number(_) if key == "latitude" => f.place = true,
            _ => {}
        }
    }
    let mut f = Found::default();
    for el in &design.elements {
        walk("", &Value::Object(el.properties.clone()), &mut f);
        f.wifi |= el.properties.contains_key("qrOf");
        f.name |= kind_of(el) == "text" && set(el.properties.get("name"));
        f.days |= personal_timer(el);
        f.pickups |= el.properties.get("pickups").and_then(Value::as_array).is_some_and(|l| !l.is_empty());
    }
    let mut out = Vec::new();
    let mut count = |n: usize, one: Say, many: Say| match n {
        0 => {}
        1 => out.push(one),
        n => out.push(eink_core::Say::new(format!("{n} {}", many.de), format!("{n} {}", many.en))),
    };
    count(f.calendars.len(), say!(de: "die Adresse deines Kalenders", en: "your calendar address"), say!(de: "Kalenderadressen", en: "calendar addresses"));
    count(f.devices.len(), say!(de: "ein Gerät aus Home Assistant", en: "a device from Home Assistant"), say!(de: "Geräte aus Home Assistant", en: "devices from Home Assistant"));
    count(usize::from(f.place), say!(de: "der Ort", en: "the place"), say!(de: "Orte", en: "places"));
    count(f.addresses.len(), say!(de: "eine Internetadresse", en: "a web address"), say!(de: "Internetadressen", en: "web addresses"));
    count(usize::from(f.wifi), say!(de: "WLAN-Name und WLAN-Passwort", en: "Wi-Fi name and Wi-Fi password"), say!(de: "WLAN-Angaben", en: "Wi-Fi details"));
    count(usize::from(f.name), say!(de: "der Name im Gruß", en: "the name in the greeting"), say!(de: "Namen", en: "names"));
    count(usize::from(f.days), say!(de: "Geburtstage und Jahrestage", en: "birthdays and anniversaries"), say!(de: "Geburtstage", en: "birthdays"));
    count(usize::from(f.pickups), say!(de: "die Termine deiner Müllabfuhr", en: "your trash collection dates"), say!(de: "Abfuhrkalender", en: "trash calendars"));
    out
}

/// Lässt von der Seite nur, was in `allowed` steht. Unbekannte Elemente und
/// Einstellungen fallen weg, auch der WLAN-Code aus Rechtecken.
pub(super) fn strip_private(design: &mut Design) {
    let mut words = wifi_words(design);
    design.elements.retain(|el| !el.properties.contains_key("qrOf") && rules(kind_of(el)).is_some());
    for el in &mut design.elements {
        let mut props = std::mem::take(&mut el.properties);
        words.person.clear();
        if kind_of(el) == "text" {
            // Baukasten: Textfelder, die den WLAN-Namen oder das Passwort
            // zeigen. Dort steht dann wieder, was in der Vorlage stand.
            let fill = props.get("fill").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
            let sample = match fill.as_str() {
                "ssid" => Some(say!(de: "Name deines WLANs", en: "Your Wi-Fi name")),
                "password" => Some(say!(de: "Passwort", en: "Password")),
                _ => None,
            };
            if let Some(sample) = sample {
                for key in ["text", "content"] {
                    if let Some(v) = props.get_mut(key) {
                        *v = json!(sample);
                    }
                }
            }
            // Gruß: Name und Geburtstage gehören der Person, nicht der Seite.
            words.person = props.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            words.greeting = props.get("variants").and_then(Value::as_array).is_some_and(|v| !v.is_empty());
            if let Some(Value::Array(days)) = props.get_mut("occasions") {
                days.retain(|d| !set(d.get("birthday")));
            }
        }
        el.properties = props;
        if personal_timer(el) {
            let since = el.properties.get("target").is_some_and(|t| t["kind"] == "since");
            let labelled = el.properties.contains_key("label");
            // Das bloße Wort „Jahrestag“ nennt niemanden.
            let plain = |v: &Value| matches!(v.as_str(), Some("Geburtstag" | "Jahrestag" | "Hochzeitstag" | "Birthday" | "Anniversary" | "Wedding anniversary"));
            for key in ["label", "targetDate", "finishedText"] {
                if !el.properties.get(key).is_some_and(plain) {
                    el.properties.remove(key);
                }
            }
            // Zähler „seit einem Datum“: Der Text sagt, was damals begann. Die
            // leeren Felder bleiben, damit beim Ausfüllen wieder gefragt wird.
            if since {
                for (key, was) in [("label", labelled), ("milestoneText", el.properties.contains_key("milestoneText"))] {
                    if was {
                        el.properties.insert(key.into(), json!(""));
                    }
                }
            }
            if let Some(Value::Object(target)) = el.properties.get_mut("target") {
                target.remove("date");
            }
            if el.properties.get("customTemplate").and_then(Value::as_str).is_some_and(is_birthday) {
                el.properties.remove("customTemplate");
            }
        }
        if let Some(Value::Array(items)) = el.properties.get_mut("target").and_then(|t| t.get_mut("items")) {
            items.retain(|d| !personal(d));
        }
        let had_place = ["latitude", "longitude", "locationName"].iter().any(|k| el.properties.contains_key(*k));
        if let Some(rules) = rules(kind_of(el)) {
            el.properties = keep(std::mem::take(&mut el.properties), &rules, &words);
        }
        if had_place && matches!(el.kind.as_str(), "widget_weather" | "widget_forecast" | "widget_umbrella") {
            // Die Seite folgt dann dem Ort des anderen Rahmens.
            el.properties.insert("usePlace".into(), Value::Bool(true));
        }
        if let Some(m) = album_of(el).and_then(eink_core::Memories::of) {
            // Ein Ersatzalbum von hier kennt der andere Rahmen nicht.
            let id = if m.line { "erinnerungen" } else { "erinnerungen-ohne" };
            if let Some(Value::Object(source)) = el.properties.get_mut("source") {
                source.insert("album".into(), id.into());
            }
        }
        el.extra.clear();
    }
    design.extra.clear();
    design.canvas.extra.clear();
}

/// Adressen einer Seite, die ins eigene Heimnetz führen. Der Rahmen riefe sie
/// regelmäßig ab, darum fragt das Einlesen einer fremden Datei vorher.
fn home_addresses(design: &mut Design, clear: bool) -> BTreeSet<String> {
    fn walk(key: &str, v: &mut Value, clear: bool, out: &mut BTreeSet<String>) {
        match v {
            Value::Object(map) => map.iter_mut().for_each(|(k, v)| walk(k, v, clear, out)),
            Value::Array(list) => list.iter_mut().for_each(|v| walk(key, v, clear, out)),
            Value::String(s) if matches!(key, "icalUrl" | "feedUrl" | "url") && !s.trim().is_empty() && is_home(s) => {
                out.insert(s.trim().chars().take(200).collect());
                if clear {
                    s.clear();
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    for el in &mut design.elements {
        el.properties.iter_mut().for_each(|(k, v)| walk(k, v, clear, &mut out));
    }
    out
}

/// Jede Zeichenkette in den Eigenschaften, auch verschachtelt.
fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(list) => list.iter().for_each(|v| strings(v, out)),
        Value::Object(map) => map.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

fn rename(v: &mut Value, names: &HashMap<String, String>) {
    match v {
        Value::String(s) => {
            if let Some(new) = names.get(s.as_str()) {
                s.clone_from(new);
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|v| rename(v, names)),
        Value::Object(map) => map.values_mut().for_each(|v| rename(v, names)),
        _ => {}
    }
}

fn album_of(el: &Element) -> Option<&str> {
    let source = el.properties.get("source")?.as_object()?;
    (source.get("kind")?.as_str()? == "album").then(|| source.get("album")?.as_str())?
}

// --- Angaben aus Bilddateien entfernen ---

/// Ohne Aufnahmeort, Kamera und Kommentare. Die Drehung bleibt erhalten.
/// `None`: Die Datei ist zu eigenwillig, um sie sicher zu säubern.
fn clean_image(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        clean_png(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        clean_jpeg(bytes)
    } else {
        None
    }
}

fn clean_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = bytes[..8].to_vec();
    let mut at = 8;
    loop {
        let len = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        let chunk = bytes.get(at..at.checked_add(len)?.checked_add(12)?)?;
        let kind = &chunk[4..8];
        if !matches!(kind, b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf" | b"tIME") {
            out.extend_from_slice(chunk);
        }
        if kind == b"IEND" {
            return Some(out);
        }
        at += chunk.len();
    }
}

/// Die Ausrichtung aus einem Exif-Block, 1 bis 8.
fn orientation(exif: &[u8]) -> Option<u8> {
    let tiff = exif.strip_prefix(b"Exif\0\0")?;
    let little = tiff.starts_with(b"II");
    let u16_at = |at: usize| {
        let b: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let u32_at = |at: usize| {
        let b: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize)
    };
    let ifd = u32_at(4)?;
    let count = u16_at(ifd)?;
    (0..usize::from(count))
        .map(|i| ifd + 2 + i * 12)
        .find(|&at| u16_at(at) == Some(0x0112))
        .and_then(|at| u16_at(at + 8))
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| (1..=8).contains(v))
}

fn clean_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut turned = None;
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            0xff => at += 1,
            0xd9 => {
                out.extend_from_slice(&[0xff, 0xd9]);
                break;
            }
            0x01 | 0xd0..=0xd7 => {
                out.extend_from_slice(&bytes[at..at + 2]);
                at += 2;
            }
            _ => {
                let len = usize::from(u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]));
                if len < 2 {
                    return None;
                }
                let segment = bytes.get(at..at + 2 + len)?;
                if marker == 0xe1 {
                    turned = turned.or_else(|| orientation(&segment[4..]));
                } else if !matches!(marker, 0xed | 0xfe) {
                    out.extend_from_slice(segment);
                }
                at += 2 + len;
                if marker == 0xda {
                    // Bilddaten bis zum nächsten echten Zeichen.
                    let start = at;
                    while !(*bytes.get(at)? == 0xff && !matches!(*bytes.get(at + 1)?, 0 | 0xd0..=0xd7 | 0xff)) {
                        at += 1;
                    }
                    out.extend_from_slice(&bytes[start..at]);
                }
            }
        }
    }
    let mut head = vec![0xff, 0xd8];
    if let Some(o) = turned.filter(|&o| o != 1) {
        head.extend_from_slice(&[0xff, 0xe1, 0, 34]);
        head.extend_from_slice(b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0");
        head.extend_from_slice(&[o, 0, 0, 0, 0, 0, 0]);
    }
    head.extend(out);
    Some(head)
}

// --- Speichern ---

/// Was zu einer Seite gehört.
struct Parts {
    design: Design,
    photos: Vec<String>,
    fonts: Vec<(String, String)>,
    albums: Vec<Album>,
    notes: Vec<Say>,
}

/// Eine Seite oder eine eigene Vorlage.
fn source(store: &Store, id: &str) -> Result<Design, StoreError> {
    if id.starts_with(eink_core::OWN_TEMPLATE) {
        return store.template(id).map(super::templates::as_page);
    }
    store.design(id).map(|d| Design::clone(&d))
}

fn collect(store: &Store, id: &str, private: bool) -> Result<Parts, StoreError> {
    Ok(gather(store, source(store, id)?, private, &BTreeSet::new()))
}

/// `without`: Fotos, die nicht mitgehen dürfen.
fn gather(store: &Store, mut design: Design, private: bool, without: &BTreeSet<String>) -> Parts {
    if !private {
        strip_private(&mut design);
    }
    for el in &mut design.elements {
        // Merkzettel des Editors für den Wechsel zwischen Foto und Diashow.
        el.properties.remove("slides");
        el.properties.remove("single");
    }
    design.active = false;
    design.keep_alive = false;
    design.id.clear();

    let images: BTreeSet<String> = store.images().into_iter().map(|m| m.filename).filter(|n| !without.contains(n)).collect();
    let fonts: BTreeMap<String, String> =
        store.fonts().into_iter().map(|f| (f.filename, f.original_name)).collect();
    let book = store.photos();
    let mut notes = Vec::new();
    let mut wanted = Vec::new();
    let mut used_fonts = Vec::new();
    let mut albums: Vec<Album> = Vec::new();
    for el in &design.elements {
        let props = Value::Object(el.properties.clone());
        let mut all = Vec::new();
        strings(&props, &mut all);
        for s in all {
            if images.contains(s) && !wanted.iter().any(|w| w == s) {
                wanted.push(s.to_string());
            }
            if let Some(original) = fonts.get(s) {
                if !used_fonts.iter().any(|(f, _)| f == s) {
                    used_fonts.push((s.to_string(), original.clone()));
                }
            }
        }
        match album_of(el) {
            Some("alle") => notes.push(say!(de: "Die Diashow zeigt alle Fotos. Deine Fotosammlung wird nicht mitgegeben; der andere Rahmen zeigt seine eigenen.", en: "The slideshow shows all photos. Your photo collection is not included; the other frame shows its own.")),
            Some(a) if eink_core::Memories::of(a).is_some() => notes.push(say!(de: "Die Diashow zeigt Erinnerungen. Deine Fotos werden nicht mitgegeben; der andere Rahmen zeigt seine eigenen.", en: "The slideshow shows memories. Your photos are not included; the other frame shows its own.")),
            Some(a) => {
                if let Some(album) = book.albums.iter().find(|x| x.id == a) {
                    if !albums.iter().any(|x| x.id == album.id) {
                        let mut album = album.clone();
                        if !private {
                            album.name = "Fotos".into();
                        }
                        album.photos.retain(|p| images.contains(p));
                        for p in &album.photos {
                            if !wanted.contains(p) {
                                wanted.push(p.clone());
                            }
                        }
                        albums.push(album);
                    }
                }
            }
            None => {}
        }
    }
    notes.dedup();
    if wanted.len() > MAX_PHOTOS {
        let more = wanted.len() - MAX_PHOTOS;
        notes.push(if more == 1 {
            say!(de: "Es passen {MAX_PHOTOS} Fotos in eine Datei, 1 bleibt weg.", en: "A file holds {MAX_PHOTOS} photos, 1 is left out.")
        } else {
            say!(de: "Es passen {MAX_PHOTOS} Fotos in eine Datei, {more} bleiben weg.", en: "A file holds {MAX_PHOTOS} photos, {more} are left out.")
        });
        wanted.truncate(MAX_PHOTOS);
    }
    used_fonts.truncate(MAX_FONTS);
    for album in &mut albums {
        album.photos.retain(|p| wanted.contains(p));
    }
    Parts { design, photos: wanted, fonts: used_fonts, albums, notes }
}

fn too_big() -> ApiError {
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", say!(de: "Die Fotos dieser Seite sind zusammen zu groß für eine Datei. Nimm ein kleineres Album.", en: "The photos on this page are too large for one file. Use a smaller album."))
}

fn build(store: &Store, id: &str, private: bool) -> ApiResult<(String, Vec<u8>)> {
    bundle(store, collect(store, id, private)?, private)
}

fn bundle(store: &Store, mut parts: Parts, private: bool) -> ApiResult<(String, Vec<u8>)> {
    let book = store.photos();
    // Auch ein Dateiname kann einen Menschen nennen.
    let shown: HashMap<String, String> = parts
        .photos
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let end = if name.ends_with(".png") { "png" } else { "jpg" };
            (name.clone(), if private { name.clone() } else { format!("foto-{}.{end}", i + 1) })
        })
        .collect();
    for el in &mut parts.design.elements {
        el.properties.values_mut().for_each(|v| rename(v, &shown));
    }
    for name in parts.albums.iter_mut().flat_map(|a| &mut a.photos) {
        name.clone_from(&shown[name.as_str()]);
    }
    let manifest = Manifest {
        format: FORMAT.into(),
        version: 1,
        design: json!(parts.design),
        photos: parts
            .photos
            .iter()
            .map(|name| {
                let e = book.photos.get(name).cloned().unwrap_or_default();
                // Bildunterschrift und Aufnahmedatum gehen nie mit.
                let extra = PhotoExtra { focus: e.focus, fit: e.fit, adjust: e.adjust, rotate: e.rotate, ..Default::default() };
                Photo { file: shown[name].clone(), extra }
            })
            .collect(),
        fonts: parts.fonts.iter().map(|(f, _)| Named { file: f.clone() }).collect(),
        albums: parts.albums,
    };
    let json = serde_json::to_vec(&manifest).map_err(ApiError::internal)?;
    let mut out = Vec::new();
    let io_error = |e: io::Error| ApiError::internal(e);
    tar::append(&mut out, MANIFEST, &json).map_err(io_error)?;
    for name in &parts.photos {
        let bytes = std::fs::read(store.image_path(name)?).map_err(io_error)?;
        let clean = clean_image(&bytes).ok_or_else(|| {
            ApiError::new(StatusCode::CONFLICT, "bad_file", say!(de: "Das Foto „{name}“ lässt sich nicht weitergeben. Lade es noch einmal hoch.", en: "The photo “{name}” can’t be shared. Upload it again."))
        })?;
        if out.len() + clean.len() > MAX_ARCHIVE {
            return Err(too_big());
        }
        tar::append(&mut out, &format!("fotos/{}", shown[name]), &clean).map_err(io_error)?;
    }
    for (name, _) in &parts.fonts {
        let bytes = std::fs::read(store.font_path(name)?).map_err(io_error)?;
        if out.len() + bytes.len() > MAX_ARCHIVE {
            return Err(too_big());
        }
        tar::append(&mut out, &format!("schriften/{name}"), &bytes).map_err(io_error)?;
    }
    io::Write::write_all(&mut out, &tar::END).map_err(io_error)?;
    Ok((manifest.design["name"].as_str().map_or_else(|| say!(de: "Seite", en: "Page").get(eink_core::text::spoken()).to_string(), str::to_string), out))
}

#[derive(Deserialize)]
pub struct Options {
    #[serde(default)]
    private: u8,
    /// Auch Adressen übernehmen, die ins Heimnetz führen.
    #[serde(default)]
    home: u8,
}

fn gone(e: StoreError) -> ApiError {
    match e {
        StoreError::NotFound => ApiError::missing(say!(de: "Diese Seite gibt es nicht mehr.", en: "This page no longer exists.")),
        other => other.into(),
    }
}

/// Was die Datei enthalten würde, bevor man sie speichert.
pub async fn info(State(ctx): State<Ctx>, Url(id): Url<String>, Query(q): Query<Options>) -> ApiResult {
    let store = ctx.app.store.clone();
    let body = blocking(move || {
        let original = source(&store, &id).map_err(gone)?;
        let parts = collect(&store, &id, q.private == 1).map_err(gone)?;
        let text = parts.design.elements.iter().any(|e| {
            kind_of(e) == "text" || ["label", "title", "prefix", "suffix", "customTemplate", "target"].iter().any(|k| e.properties.get(*k).is_some_and(|v| *v != ""))
        });
        Ok::<_, ApiError>(json!({
            "name": original.name,
            "photos": parts.photos.len(),
            "fonts": parts.fonts.iter().map(|(_, n)| n).collect::<Vec<_>>(),
            "private": private_parts(&original),
            "text": text,
            "notes": parts.notes,
        }))
    })
    .await??;
    ok(&body)
}

/// Dateiname für den Download: nur Unbedenkliches.
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            'ä' => "ae".to_string(),
            'ö' => "oe".to_string(),
            'ü' => "ue".to_string(),
            'ß' => "ss".to_string(),
            c if c.is_ascii_alphanumeric() => c.to_string(),
            _ => "-".to_string(),
        })
        .collect();
    let clean = clean.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    let clean: String = clean.chars().take(60).collect();
    let fallback = say!(de: "Seite", en: "Page");
    format!("{}.rahmenseite", if clean.is_empty() { fallback.get(eink_core::text::spoken()) } else { &clean })
}

pub async fn download(State(ctx): State<Ctx>, Url(id): Url<String>, Query(q): Query<Options>) -> ApiResult {
    let store = ctx.app.store.clone();
    let _turn = ctx.uploads.acquire().await.map_err(ApiError::internal)?;
    let (name, bytes) = blocking(move || build(&store, &id, q.private == 1)).await??;
    let mut response = file("application/x-tar", bytes);
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", file_name(&name))) {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(response)
}

// --- Einlesen ---

fn unreadable() -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "bad_file", say!(de: "Diese Datei ist keine Seite eines Rahmens, oder sie ist beschädigt. Es wurde nichts geändert.", en: "This file is not a frame page, or it is damaged. Nothing was changed."))
}

/// Zählt mit, damit die Oberfläche die Fotos selbst aus der Datei zeigen kann.
struct Counting<R>(R, u64);

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(buf)?;
        self.1 += n as u64;
        Ok(n)
    }
}

struct Entry {
    offset: u64,
    size: u64,
}

struct Upload {
    manifest: Manifest,
    design: Design,
    photos: BTreeMap<String, Entry>,
    fonts: BTreeMap<String, Entry>,
}

/// Ein Teil des Archivs, so wie er in der Datei steht.
fn part(path: &Path, e: &Entry) -> io::Result<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(e.offset))?;
    let mut out = vec![0; usize::try_from(e.size).map_err(io::Error::other)?];
    f.read_exact(&mut out)?;
    Ok(out)
}

fn plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 120 && !name.contains(['/', '\\']) && !name.starts_with('.') && !name.chars().any(char::is_control)
}

/// Ob eine Seite in vernünftigen Grenzen liegt.
fn sane(d: &Design) -> bool {
    let near = |v: f64| v.is_finite() && v.abs() <= 5000.0;
    let side = |v: u32| (100..=2000).contains(&v);
    !d.name.trim().is_empty()
        && d.name.chars().count() <= 200
        && side(d.canvas.width)
        && side(d.canvas.height)
        && d.elements.len() <= MAX_ELEMENTS
        && d.elements.iter().all(|e| {
            [e.x, e.y, e.width, e.height, e.rotation].into_iter().all(near)
                && e.id.len() <= 100
                && e.kind.len() <= 40
                && ["fontSize", "minFontSize", "strokeWidth"].iter().all(|k| {
                    e.properties.get(*k).and_then(Value::as_f64).is_none_or(|v| (0.0..=600.0).contains(&v))
                })
        })
}

/// Liest und prüft die ganze Datei, ohne etwas zu ändern.
fn read(path: &Path) -> ApiResult<Upload> {
    let bad = |_: io::Error| unreadable();
    let mut reader = tar::Reader::new(Counting(io::BufReader::new(File::open(path).map_err(bad)?), 0));
    let first = reader.next().map_err(bad)?.ok_or_else(unreadable)?;
    if first.name != MANIFEST || first.size > MAX_MANIFEST {
        return Err(unreadable());
    }
    let mut json = Vec::new();
    reader.read_to_end(&mut json).map_err(bad)?;
    let manifest: Manifest = serde_json::from_slice(&json).map_err(|_| unreadable())?;
    if manifest.format != FORMAT {
        return Err(unreadable());
    }
    if manifest.version > 1 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "newer", say!(de: "Diese Seite stammt von einem neueren Rahmen. Aktualisiere diesen Rahmen und lies sie dann ein.", en: "This page comes from a newer frame. Update this frame and then open it.")));
    }
    let raw = serde_json::to_vec(&manifest.design).map_err(|_| unreadable())?;
    let design = Design::from_json(&raw, "neu").map_err(|_| unreadable())?;
    if !sane(&design) || manifest.albums.len() > 10 || manifest.photos.len() > MAX_PHOTOS || manifest.fonts.len() > MAX_FONTS {
        return Err(unreadable());
    }

    let mut photos = BTreeMap::new();
    let mut fonts = BTreeMap::new();
    while let Some(entry) = reader.next().map_err(bad)? {
        let (dir, name) = entry.name.split_once('/').ok_or_else(unreadable)?;
        let (list, max, count) = match dir {
            "fotos" => (&mut photos, MAX_PHOTO, MAX_PHOTOS),
            "schriften" => (&mut fonts, MAX_FONT, MAX_FONTS),
            _ => return Err(unreadable()),
        };
        let at = entry_offset(&reader);
        if !plain(name) || entry.size > max || list.len() >= count {
            return Err(unreadable());
        }
        let mut bytes = Vec::new();
        (&mut reader).take(max).read_to_end(&mut bytes).map_err(bad)?;
        if bytes.len() as u64 != entry.size {
            return Err(unreadable());
        }
        let good = if dir == "fotos" {
            image_size(&bytes).is_ok_and(|(w, h, _)| w > 0 && h > 0 && u64::from(w) * u64::from(h) <= MAX_PIXELS)
        } else {
            [&b"\0\x01\0\0"[..], b"OTTO", b"true"].iter().any(|m| bytes.starts_with(m))
        };
        if !good || list.insert(name.to_string(), Entry { offset: at, size: entry.size }).is_some() {
            return Err(unreadable());
        }
    }
    let complete = manifest.photos.iter().all(|p| photos.contains_key(&p.file))
        && manifest.fonts.iter().all(|f| fonts.contains_key(&f.file))
        && photos.len() == manifest.photos.len()
        && fonts.len() == manifest.fonts.len();
    if !complete {
        return Err(unreadable());
    }
    Ok(Upload { manifest, design, photos, fonts })
}

fn entry_offset<R: Read>(reader: &tar::Reader<Counting<R>>) -> u64 {
    reader.inner().1
}

/// Fotos, die der Rahmen schon hat: gleicher Inhalt, auch wenn dort noch
/// Angaben zur Aufnahme in der Datei stehen.
fn known_photos(store: &Store, path: &Path, upload: &Upload) -> ApiResult<HashMap<String, String>> {
    let images = store.images();
    let mut out = HashMap::new();
    for (name, entry) in &upload.photos {
        let bytes = part(path, entry).map_err(ApiError::internal)?;
        let clean = clean_image(&bytes).unwrap_or_else(|| bytes.clone());
        let found = images
            .iter()
            .filter(|m| m.size + 64 >= clean.len() as u64 && m.size <= clean.len() as u64 + (512 << 10))
            .find(|m| {
                store.image_path(&m.filename).ok().and_then(|p| std::fs::read(p).ok()).is_some_and(|have| {
                    have == bytes || clean_image(&have).is_some_and(|h| h == clean)
                })
            });
        if let Some(m) = found {
            out.insert(name.clone(), m.filename.clone());
        }
    }
    Ok(out)
}

fn known_fonts(store: &Store, path: &Path, upload: &Upload) -> ApiResult<HashMap<String, String>> {
    let fonts = store.fonts();
    let mut out = HashMap::new();
    for (name, entry) in &upload.fonts {
        let bytes = part(path, entry).map_err(ApiError::internal)?;
        let found = fonts
            .iter()
            .filter(|f| f.size == entry.size)
            .find(|f| store.font_path(&f.filename).ok().and_then(|p| std::fs::read(p).ok()).is_some_and(|have| have == bytes));
        if let Some(f) = found {
            out.insert(name.clone(), f.filename.clone());
        }
    }
    Ok(out)
}

/// Ein Countdown ohne Tag, weil der Tag privat war.
fn personal_gap(p: &Props) -> bool {
    let kind = p.get("target").and_then(|t| t["kind"].as_str()).unwrap_or("date");
    match kind {
        "yearly" | "since" => p["target"].get("date").is_none(),
        "list" => p["target"]["items"].as_array().is_none_or(Vec::is_empty),
        "calendar" => false,
        _ => !p.contains_key("targetDate"),
    }
}

/// Was nach dem Einlesen noch fehlt, damit alles zu sehen ist.
fn missing(store: &Store, design: &Design) -> Vec<&'static str> {
    missing_with(store.hass().is_some_and(|h| h.configured()), store.prefs().place.is_some(), design)
}

fn missing_with(hass: bool, place: bool, design: &Design) -> Vec<&'static str> {
    let empty = |p: &Props, k: &str| p.get(k).and_then(Value::as_str).is_none_or(|s| s.trim().is_empty());
    let mut out = BTreeSet::new();
    for el in &design.elements {
        let p = &el.properties;
        let calendar = el.kind == "widget_calendar"
            || (el.kind == "widget_timer" && p.get("target").and_then(|t| t["kind"].as_str()) == Some("calendar"));
        let link = empty(p, "icalUrl") && p.get("target").and_then(|t| t["icalUrl"].as_str()).is_none_or(str::is_empty);
        let more = p.get("calendars").and_then(Value::as_array).is_some_and(|l| {
            l.iter().skip(1).any(|c| c.as_object().is_none_or(|c| empty(c, "icalUrl")))
        });
        let bins = el.kind == "widget_pickups" && p.get("pickups").and_then(Value::as_array).is_none_or(Vec::is_empty);
        if (calendar && (link || more)) || (bins && link) {
            out.insert("calendar");
        }
        match el.kind.as_str() {
            "widget_hass" => {
                if !hass {
                    out.insert("hass");
                }
                if empty(p, "entityId") {
                    out.insert("devices");
                }
            }
            "widget_weather" | "widget_forecast" | "widget_umbrella" if !place && p.get("latitude").is_none() => drop(out.insert("place")),
            "widget_news" if empty(p, "feedUrl") => drop(out.insert("feed")),
            "widget_custom" if empty(p, "url") => drop(out.insert("url")),
            "widget_timer" if personal_gap(p) => drop(out.insert("date")),
            "widget_qr" if !p.contains_key("wifi") => drop(out.insert("wifi")),
            _ => {}
        }
    }
    out.into_iter().collect()
}

/// Die Seite, wie sie hier ankommt: ohne Privates, wenn nicht gewünscht.
/// Adressen ins Heimnetz kommen nur mit, wenn das eigens bestätigt ist.
fn prepared(upload: &Upload, private: bool, home: bool) -> Design {
    let mut design = upload.design.clone();
    if !private {
        strip_private(&mut design);
    }
    if !home {
        home_addresses(&mut design, true);
    }
    design.active = false;
    design.keep_alive = false;
    design
}

fn check(store: &Store, path: &Path, private: bool) -> ApiResult<Value> {
    let upload = read(path)?;
    let photos = known_photos(store, path, &upload)?;
    let fonts = known_fonts(store, path, &upload)?;
    let mut design = prepared(&upload, private, false);
    let names: HashMap<String, String> = photos.iter().chain(&fonts).map(|(a, b)| (a.clone(), b.clone())).collect();
    for el in &mut design.elements {
        for v in el.properties.values_mut() {
            rename(v, &names);
        }
    }
    let gaps = missing(store, &design);
    Ok(json!({
        "name": upload.design.name,
        "design": { "id": "", "name": design.name, "version": 2, "canvas": design.canvas, "elements": design.elements },
        "photos": upload.photos.iter().map(|(n, e)| json!({ "existing": photos.contains_key(n), "offset": e.offset, "size": e.size, "png": n.ends_with(".png") })).collect::<Vec<_>>(),
        "fonts": upload.fonts.keys().map(|n| json!({ "name": n, "existing": fonts.contains_key(n) })).collect::<Vec<_>>(),
        "private": private_parts(&upload.design),
        "home": home_addresses(&mut upload.design.clone(), false),
        "missing": gaps,
    }))
}

/// Was beim Einlesen neu dazukam, damit ein Fehler nichts zurücklässt.
#[derive(Default)]
struct Added {
    photos: Vec<String>,
    fonts: Vec<String>,
    albums: Vec<String>,
}

fn unique(name: &str, taken: &[String]) -> String {
    let base: String = name.trim().chars().take(80).collect();
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base} ({n})")))
        .find(|n| !taken.contains(n))
        .unwrap_or(base)
}

fn apply(store: &Store, path: &Path, private: bool, home: bool, now: jiff::Timestamp, added: &mut Added) -> ApiResult<Value> {
    let design = place(store, &read(path)?, path, private, home, now, added)?;
    let taken: Vec<String> = store.designs().into_iter().map(|d| d.name).collect();
    let name = unique(&design.name, &taken);
    let gaps = missing(store, &design);
    let canvas: Canvas = design.canvas;
    let made = store.create_design(&name, design.elements, canvas, now)?;
    Ok(json!({ "id": made.id, "name": made.name, "missing": gaps, "photos": added.photos.len() }))
}

/// Legt Fotos, Schriften und Alben ab und liefert die Seite, die sie benutzt.
fn place(store: &Store, upload: &Upload, path: &Path, private: bool, home: bool, now: jiff::Timestamp, added: &mut Added) -> ApiResult<Design> {
    let mut photos = known_photos(store, path, upload)?;
    let mut fonts = known_fonts(store, path, upload)?;
    let broken = |e: io::Error| ApiError::internal(e);
    for (name, entry) in &upload.fonts {
        if !fonts.contains_key(name) {
            let meta = store.add_font(name, &part(path, entry).map_err(broken)?, now)?;
            added.fonts.push(meta.filename.clone());
            fonts.insert(name.clone(), meta.filename);
        }
    }
    let mut extras = Vec::new();
    for photo in &upload.manifest.photos {
        if photos.contains_key(&photo.file) {
            continue;
        }
        let bytes = part(path, &upload.photos[&photo.file]).map_err(broken)?;
        let meta = store.add_image(&photo.file, &bytes, now)?;
        added.photos.push(meta.filename.clone());
        let e = &photo.extra;
        let rotate = if [0, 90, 180, 270].contains(&e.rotate) { e.rotate } else { 0 };
        extras.push((meta.filename.clone(), PhotoExtra { focus: e.focus, fit: e.fit, adjust: e.adjust, rotate, ..Default::default() }));
        photos.insert(photo.file.clone(), meta.filename);
    }

    let mut design = prepared(upload, private, home);
    let mut albums = HashMap::new();
    let book = store.edit_photos(|book| {
        for (name, extra) in extras {
            book.photos.insert(name, extra);
        }
        for album in &upload.manifest.albums {
            let members: Vec<String> = album.photos.iter().filter_map(|p| photos.get(p).cloned()).collect();
            let name = if album.name.trim().is_empty() { say!(de: "Fotos", en: "Photos").get(eink_core::text::spoken()).to_string() } else { album.name.chars().take(60).collect() };
            let id = match book.albums.iter().find(|a| a.name == name && a.photos == members) {
                Some(a) => a.id.clone(),
                None => {
                    let id = (0..)
                        .map(|n| format!("a-{:x}-{n}", now.as_millisecond()))
                        .find(|id| book.albums.iter().all(|a| &a.id != id))
                        .unwrap_or_default();
                    let taken: Vec<String> = book.albums.iter().map(|a| a.name.clone()).collect();
                    book.albums.push(Album { id: id.clone(), name: unique(&name, &taken), photos: members });
                    added.albums.push(id.clone());
                    id
                }
            };
            albums.insert(album.id.clone(), id);
        }
    })?;
    let _ = book;

    let names: HashMap<String, String> = photos.into_iter().chain(fonts).collect();
    for el in &mut design.elements {
        for (key, v) in el.properties.iter_mut() {
            if key == "source" {
                if let Some(a) = v.get_mut("album") {
                    if let Some(new) = a.as_str().and_then(|id| albums.get(id)) {
                        *a = json!(new);
                    }
                }
                continue;
            }
            rename(v, &names);
        }
    }
    Ok(design)
}

/// Nimmt die Datei aus dem Formular auf die Karte.
async fn receive(ctx: &Ctx, request: Request) -> ApiResult<eink_core::TempUpload> {
    let too_large = || ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", say!(de: "Diese Datei ist zu groß für eine einzelne Seite.", en: "This file is too large for a single page."));
    let mut form = multipart(request).await?;
    let mut others = 0;
    while let Some(mut field) = next_field(&mut form).await? {
        if field.name() == Some("file") {
            return save_field(&ctx.app.store, &mut field, MAX_ARCHIVE + (1 << 20))
                .await
                .map_err(|e| if e.status == StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { e });
        }
        others += 1;
        if others > 4 {
            break;
        }
        crate::http::read_field(&mut field, 1024).await?;
    }
    Err(unreadable())
}

pub async fn inspect(State(ctx): State<Ctx>, Query(q): Query<Options>, request: Request) -> ApiResult {
    let _slot = ctx.uploads.acquire().await.map_err(ApiError::internal)?;
    let upload = receive(&ctx, request).await?;
    let _turn = ctx.decoding.acquire().await.map_err(ApiError::internal)?;
    let store = ctx.app.store.clone();
    ok(&blocking(move || check(&store, &upload.path, q.private == 1)).await??)
}

pub async fn import(State(ctx): State<Ctx>, Query(q): Query<Options>, request: Request) -> ApiResult {
    let _slot = ctx.uploads.acquire().await.map_err(ApiError::internal)?;
    let upload = receive(&ctx, request).await?;
    let _turn = ctx.decoding.acquire().await.map_err(ApiError::internal)?;
    let store = ctx.app.store.clone();
    let now = ctx.now();
    let (result, with_fonts) = blocking(move || {
        let mut added = Added::default();
        let result = apply(&store, &upload.path, q.private == 1, q.home == 1, now, &mut added);
        if result.is_err() {
            for name in &added.photos {
                if let Err(e) = store.trash_image(name, now) {
                    log::warn!("Rest eines abgebrochenen Einlesens: {e}");
                }
            }
            for name in &added.fonts {
                if let Err(e) = store.delete_font(name) {
                    log::warn!("Rest eines abgebrochenen Einlesens: {e}");
                }
            }
        }
        (result, !added.fonts.is_empty())
    })
    .await?;
    let result = result?;
    ctx.changed(Change::Photos);
    ctx.changed(Change::Design(result["id"].as_str().unwrap_or_default().to_string()));
    if with_fonts {
        ctx.changed(Change::All);
    }
    ok(&result)
}

#[cfg(test)]
mod tests;
