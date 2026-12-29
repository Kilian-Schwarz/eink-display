//! Seiten und eigene Vorlagen für verbundene Rahmen: dieselbe Datei wie beim
//! Weitergeben, immer ohne private Angaben und ohne ausgeblendete Fotos.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::Path;

use eink_core::{say, Canvas, Design, Element, PhotoExtra, Props, ShelfPhoto, Store, StoreError, TempUpload, OWN_TEMPLATE};
use serde_json::{json, Value};

use super::{album_of, bundle, clean_image, gather, is_address, is_wifi, missing, missing_with, place, read, source, strings, unique, Added, Parts, MAX_ARCHIVE};
use crate::http::ApiError;

#[path = "plan.rs"]
mod plan_shelf;
pub use plan_shelf::{albums, harmless, insert, plan};

/// Kennung der Vorlage im Original, damit die Liste „Schon hier“ sagen kann.
const ORIGIN: &str = "uebernommen";
/// So viel an Fotos geht je Seite mit, der Rest eines großen Albums bleibt weg.
const ROOM: usize = MAX_ARCHIVE - (4 << 20);

fn hidden(store: &Store) -> BTreeSet<String> {
    store.photos().photos.iter().filter(|(_, e)| e.hidden).map(|(n, _)| n.clone()).collect()
}

/// Ein aus Flächen gemalter WLAN-Code wird wieder ein leeres Feld für einen Code.
fn codes_as_fields(d: &mut Design) {
    let mut areas: BTreeMap<String, [f64; 4]> = BTreeMap::new();
    let mut top = 0;
    for el in &d.elements {
        let Some(of) = el.properties.get("qrOf") else { continue };
        let a = areas.entry(of.as_str().unwrap_or_default().to_string()).or_insert([el.x, el.y, el.x, el.y]);
        *a = [a[0].min(el.x), a[1].min(el.y), a[2].max(el.x + el.width), a[3].max(el.y + el.height)];
        top = top.max(el.z_index);
    }
    for (n, (of, [x, y, right, bottom])) in areas.into_iter().take(10).enumerate() {
        if d.elements.iter().any(|e| e.id == of && !e.properties.contains_key("qrOf")) {
            continue;
        }
        let code = json!({ "id": format!("wlan-{n}"), "type": "widget_qr", "x": x, "y": y, "width": right - x, "height": bottom - y, "zIndex": top, "properties": {} });
        if let Ok(el) = serde_json::from_value::<Element>(code) {
            d.elements.push(el);
        }
    }
}

/// Alles, was mitginge: ohne Zugänge, Ausgeblendetes und Namen fehlender Fotos.
fn parts(store: &Store, id: &str) -> Result<Parts, StoreError> {
    let mut design = source(store, id)?;
    design.name = harmless(&design.name);
    if design.name.trim().is_empty() {
        // War der Name selbst ein Zugang: Ohne Namen nähme der andere Rahmen die Seite nicht an.
        design.name = eink_core::say!(de: "Seite", en: "Page").get(store.settings().lang()).to_string();
    }
    codes_as_fields(&mut design);
    let mut without = hidden(store);
    let mut out = gather(store, design.clone(), false, &without);
    // Zu groß, unlesbar oder zu eigenwillig zum Säubern: bleibt weg, die Seite geht trotzdem.
    let mut size = 0;
    let before = without.len();
    for name in &out.photos {
        let clean = store.image_path(name).ok().and_then(|p| std::fs::read(p).ok()).and_then(|b| clean_image(&b));
        match clean {
            Some(c) if size + c.len() <= ROOM => size += c.len(),
            _ => drop(without.insert(name.clone())),
        }
    }
    if without.len() > before {
        out = gather(store, design, false, &without);
    }
    for el in &mut out.design.elements {
        for key in ["src", "image"] {
            if let Some(v) = el.properties.get_mut(key) {
                if v.as_str().is_some_and(|s| !out.photos.iter().any(|p| p == s)) {
                    *v = json!("");
                }
            }
        }
    }
    Ok(out)
}

/// Ob ein Bild fehlt, das auf der Seite stehen sollte.
fn without_picture(el: &Element) -> bool {
    let empty = |k: &str| el.properties.get(k).and_then(Value::as_str).is_none_or(str::is_empty);
    el.kind == "image" && el.properties.get("source").is_none_or(Value::is_null) && empty("src") && empty("image")
}

/// Alle Seiten, die neueste zuerst, danach die eigenen Vorlagen.
pub fn list(store: &Store) -> Vec<ShelfPhoto> {
    let sizes: BTreeMap<String, u64> = store.images().into_iter().map(|m| (m.filename, m.size)).collect();
    let without = hidden(store);
    let book = store.photos();
    let one = |id: String, added: jiff::Timestamp, mut d: Design| {
        codes_as_fields(&mut d);
        let mut used = BTreeSet::new();
        let mut unseen = false;
        for el in &d.elements {
            let props = Value::Object(el.properties.clone());
            let mut all = Vec::new();
            strings(&props, &mut all);
            let album = album_of(el).and_then(|a| book.albums.iter().find(|x| x.id == a));
            all.extend(album.iter().flat_map(|a| a.photos.iter().map(String::as_str)));
            unseen |= album.is_none() && all.iter().any(|s| without.contains(*s));
            used.extend(all.into_iter().filter(|s| !without.contains(*s)).map(String::from));
        }
        let size: u64 = used.iter().filter_map(|n| sizes.get(n)).sum();
        super::strip_private(&mut d);
        let mut gaps: Vec<String> = missing_with(true, true, &d).into_iter().map(String::from).collect();
        if unseen {
            gaps.push("photo".into());
        }
        let title: String = harmless(&d.name).chars().take(80).collect();
        let template = id.starts_with(OWN_TEMPLATE);
        ShelfPhoto { id, title, width: d.canvas.width, height: d.canvas.height, size: (size + 4096).min(ROOM as u64), added, here: false, template, gaps, count: 0 }
    };
    let mut pages: Vec<_> = store
        .designs()
        .into_iter()
        .filter(|c| eink_core::valid_page_id(&c.id))
        .filter_map(|c| store.design(&c.id).ok())
        .map(|d| one(d.id.clone(), d.updated_at.or(d.created_at).unwrap_or_default(), Design::clone(&d)))
        .collect();
    pages.sort_by(|a, b| b.added.cmp(&a.added).then_with(|| a.id.cmp(&b.id)));
    let own = store.templates().unwrap_or_default();
    pages.extend(own.into_iter().map(|t| one(t.id.clone(), t.updated_at, crate::api::templates::as_page(t))));
    pages
}

/// Zeigt das fertige Bild der Seite nichts, was nicht mitgehen darf?
pub fn may_preview(store: &Store, id: &str) -> bool {
    let Ok(d) = source(store, id) else { return false };
    let without = hidden(store);
    let book = store.photos();
    d.elements.iter().all(|el| {
        let props = Value::Object(el.properties.clone());
        let mut all = Vec::new();
        strings(&props, &mut all);
        let fill = el.properties.get("fill").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
        let shown = ["text", "content", "variants", "texts", "label", "title", "prefix", "suffix"];
        let address = shown.iter().filter_map(|k| el.properties.get(*k)).any(|v| {
            let mut words = Vec::new();
            strings(v, &mut words);
            words.into_iter().any(is_address)
        });
        let album = album_of(el).and_then(|a| book.albums.iter().find(|x| x.id == a));
        !(el.kind == "widget_qr"
            || el.properties.contains_key("qrOf")
            || el.properties.contains_key("wifi")
            || matches!(fill.as_str(), "ssid" | "password")
            || address
            || all.iter().any(|s| is_wifi(s) || without.contains(*s))
            || album.is_some_and(|a| a.photos.iter().any(|p| without.contains(p))))
    })
}

/// Ändert sich mit allem, was in der Datei stünde. Billiger als sie zu bauen.
pub fn state(store: &Store, id: &str) -> Option<u64> {
    let d = source(store, id).ok()?;
    let mut h = std::hash::DefaultHasher::new();
    serde_json::to_vec(&d).ok()?.hash(&mut h);
    hidden(store).hash(&mut h);
    let book = store.photos();
    for el in &d.elements {
        let props = Value::Object(el.properties.clone());
        let mut all = Vec::new();
        strings(&props, &mut all);
        let album = album_of(el).and_then(|a| book.albums.iter().find(|x| x.id == a));
        all.extend(album.iter().flat_map(|a| a.photos.iter().map(String::as_str)));
        for s in all {
            if let Some(m) = store.image_path(s).ok().and_then(|p| std::fs::metadata(p).ok()) {
                (s, m.len(), m.modified().ok()).hash(&mut h);
            }
            if let Some(e) = book.photos.get(s) {
                let e = PhotoExtra { focus: e.focus, fit: e.fit, adjust: e.adjust, rotate: e.rotate, ..Default::default() };
                format!("{e:?}").hash(&mut h);
            }
        }
    }
    Some(h.finish())
}

/// Baut die Datei auf der Karte.
pub fn pack(store: &Store, id: &str) -> Result<TempUpload, StoreError> {
    let (_, bytes) = bundle(store, parts(store, id)?, false).map_err(|e| {
        log::warn!("Seite für einen anderen Rahmen: {}", e.body());
        StoreError::NotFound
    })?;
    let mut up = store.temp_upload()?;
    up.file.write_all(&bytes)?;
    up.file.flush()?;
    Ok(up)
}

/// Was beim Übernehmen neu entstand.
#[derive(Clone, Debug, Default)]
pub struct Taken {
    pub id: String,
    pub gaps: Vec<String>,
    photos: Vec<String>,
    fonts: Vec<String>,
    albums: Vec<String>,
}

impl Taken {
    /// Fotos und Alben, die ohne Seite neu entstanden.
    pub fn of(photos: Vec<String>, albums: Vec<String>) -> Self {
        Taken { photos, albums, ..Taken::default() }
    }
}

fn origin(of: &Canvas) -> Option<&str> {
    of.extra.get(ORIGIN)?.as_str()
}

/// Kennzeichen eines Originals in genau diesem Stand.
pub fn mark(peer: &str, id: &str, added: jiff::Timestamp) -> String {
    format!("{peer}/{id}/{}", added.as_millisecond())
}

/// Seiten und Vorlagen, die hier schon als Kopie liegen: Kennzeichen und eigene Kennung.
pub fn copies(store: &Store) -> BTreeMap<String, String> {
    let pages = store.designs().into_iter().filter_map(|c| store.design(&c.id).ok()).filter_map(|d| Some((origin(&d.canvas)?.to_string(), d.id.clone())));
    let own = store.templates().unwrap_or_default().into_iter().filter_map(|t| Some((origin(&t.canvas)?.to_string(), t.id.clone())));
    pages.chain(own).collect()
}

/// Legt die geholte Datei als eigene Kopie an. Nach einem Fehler ist nichts Neues da.
pub fn take(store: &Store, path: &Path, template: bool, mark: &str, now: jiff::Timestamp) -> Result<Taken, StoreError> {
    let mut added = Added::default();
    let made = lay_down(store, path, template, mark, now, &mut added);
    let mut taken = Taken { photos: added.photos, fonts: added.fonts, albums: added.albums, ..Taken::default() };
    match made {
        Ok((id, gaps)) => {
            (taken.id, taken.gaps) = (id, gaps);
            Ok(taken)
        }
        Err(e) => {
            undo(store, &taken, now)?;
            let full = e.status.as_u16() == 507;
            log::warn!("Seite vom anderen Rahmen: {}", e.body());
            Err(if full { StoreError::Full } else { StoreError::BadName })
        }
    }
}

fn lay_down(store: &Store, path: &Path, template: bool, mark: &str, now: jiff::Timestamp, added: &mut Added) -> Result<(String, Vec<String>), ApiError> {
    let upload = read(path)?;
    for entry in upload.fonts.values() {
        let bytes = super::part(path, entry).map_err(ApiError::internal)?;
        eink_render::check_font(std::sync::Arc::new(bytes)).map_err(|why| ApiError::new(axum::http::StatusCode::BAD_REQUEST, "bad_font", why))?;
    }
    let mut design = place(store, &upload, path, false, false, now, added)?;
    let mut gaps = BTreeSet::new();
    for el in &mut design.elements {
        let mut alone = Design::new("", "");
        alone.elements.push(el.clone());
        let mut lacks: Vec<&str> = missing(store, &alone);
        if without_picture(el) {
            lacks.push("photo");
        }
        if let Some(first) = lacks.first() {
            el.properties.insert("todo".into(), json!(first));
        }
        gaps.extend(lacks);
        // Ein gemalter Code hat daneben Felder für Namen und Passwort.
        if el.properties.get("fill").and_then(Value::as_str).is_some_and(|f| ["ssid", "password"].contains(&f.to_ascii_lowercase().as_str())) {
            gaps.insert("wifi");
        }
    }
    let gaps = gaps.into_iter().map(String::from).collect();
    let mut canvas = design.canvas;
    canvas.extra = Props::new();
    canvas.extra.insert(ORIGIN.into(), json!(mark));
    let name: String = design.name.chars().filter(|c| !c.is_control()).take(70).collect();
    let name = if name.trim().is_empty() { say!(de: "Seite", en: "Page").get(eink_core::text::spoken()).to_string() } else { name };
    if template {
        let taken: Vec<String> = store.templates()?.into_iter().map(|t| t.name).collect();
        return Ok((store.create_template(&unique(&name, &taken), "", canvas, design.elements, now)?.id, gaps));
    }
    let taken: Vec<String> = store.designs().into_iter().map(|d| d.name).collect();
    Ok((store.create_design(&unique(&name, &taken), design.elements, canvas, now)?.id, gaps))
}

/// Nimmt nur das neu Angelegte zurück. Fotos, Schriften und Alben, die
/// inzwischen auch etwas anderes benutzt, bleiben.
pub fn undo(store: &Store, taken: &Taken, now: jiff::Timestamp) -> Result<(), StoreError> {
    let gone = |r: Result<(), StoreError>| match r {
        Err(StoreError::NotFound) => Ok(()),
        r => r,
    };
    if taken.id.starts_with(OWN_TEMPLATE) {
        gone(store.delete_template(&taken.id, now))?;
    } else if !taken.id.is_empty() {
        gone(store.delete_design(&taken.id))?;
    }
    let mut used = String::new();
    for c in store.designs() {
        if let Ok(d) = store.design(&c.id) {
            used += &serde_json::to_string(&d.elements).unwrap_or_default();
        }
    }
    for t in store.templates()? {
        used += &serde_json::to_string(&t.elements).unwrap_or_default();
    }
    used += &serde_json::to_string(&store.plan().0).unwrap_or_default();
    let free = |n: &String| !used.contains(&json!(n).to_string());
    store.edit_photos(|book| book.albums.retain(|a| !(taken.albums.contains(&a.id) && free(&a.id))))?;
    let albums = store.photos();
    for name in taken.photos.iter().filter(|n| free(n) && !albums.albums.iter().any(|a| a.photos.contains(n))) {
        gone(store.trash_image(name, now))?;
    }
    for name in taken.fonts.iter().filter(|n| free(n)) {
        gone(store.delete_font(name))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "shelf_tests.rs"]
mod tests;
