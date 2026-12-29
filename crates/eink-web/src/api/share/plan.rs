//! Alben und Plan für verbundene Rahmen: nur was sie sehen dürfen, und wohin
//! ein übernommener Eintrag im eigenen Plan gehört.

use std::collections::BTreeMap;

use eink_core::{
    valid_page_id, Entry, Memories, Order, Plan, ShelfEntry, ShelfPart, ShelfPhoto, Show, Store, When, ALBUM_ALL, MAX_SHELF_ENTRIES,
    MAX_SHELF_PARTS,
};
use jiff::civil::Date;

use super::{is_address, is_wifi, list};

/// Ein Name oder Bildtext, der selbst ein Zugang ist, geht nicht mit.
pub fn harmless(name: &str) -> String {
    if is_wifi(name) || is_address(name) { String::new() } else { name.chars().filter(|c| !c.is_control()).take(300).collect() }
}

/// Die Alben, die andere Rahmen sehen dürfen.
pub fn albums(store: &Store) -> Vec<ShelfPhoto> {
    let mut all = store.shelf_albums();
    all.iter_mut().for_each(|a| a.title = harmless(&a.title));
    all
}

struct Shown {
    pages: BTreeMap<String, ShelfPhoto>,
    photos: BTreeMap<String, ShelfPhoto>,
    albums: BTreeMap<String, ShelfPhoto>,
    known: Vec<String>,
}

impl Shown {
    fn part(&self, store: &Store, show: &Show) -> ShelfPart {
        let missing = |kind: &str, title: String, why: &str| ShelfPart { kind: kind.into(), title, lacks: Some(why.into()), ..ShelfPart::default() };
        let there = |kind: &str, p: &ShelfPhoto| ShelfPart { kind: kind.into(), id: p.id.clone(), title: harmless(&p.title), size: p.size, count: p.count, gaps: p.gaps.clone(), ..ShelfPart::default() };
        match show {
            Show::Design { id } => self.pages.get(id).map_or_else(|| missing("page", String::new(), "gone"), |p| there("page", p)),
            Show::Photo { name } => match self.photos.get(name) {
                Some(p) => there("photo", p),
                None if store.image_path(name).is_ok_and(|p| p.is_file()) && !eink_core::is_bundled(name) => missing("photo", String::new(), "hidden"),
                None => missing("photo", String::new(), "gone"),
            },
            Show::Album { id } => {
                let memory = Memories::of(id);
                let base = memory.map_or(id.as_str(), |m| m.spare);
                let part = if base == ALBUM_ALL {
                    ShelfPart { kind: "all".into(), ..ShelfPart::default() }
                } else if let Some(a) = self.albums.get(base) {
                    there("album", a)
                } else {
                    missing("album", String::new(), if self.known.iter().any(|k| k == base) { "hidden" } else { "gone" })
                };
                ShelfPart { memory: memory.map(|m| m.line), ..part }
            }
            Show::Playlist { .. } => missing("page", String::new(), "gone"),
        }
    }
}

/// Der Plan zum Ansehen. Die Ruhezeit steht nicht darin, sie gehört zum Gerät.
pub fn plan(store: &Store) -> Vec<ShelfEntry> {
    let (plan, _) = store.plan();
    let by_id = |l: Vec<ShelfPhoto>| l.into_iter().map(|p| (p.id.clone(), p)).collect();
    let shown = Shown { pages: by_id(list(store)), photos: by_id(store.shelf_photos()), albums: by_id(store.shelf_albums()), known: store.photos().albums.into_iter().map(|a| a.id).collect() };
    let one = |id: &str, name: &str, enabled: bool, when: &When, show: &Show| {
        let (every_minutes, order, parts) = match show {
            Show::Playlist { id } => match plan.playlists.iter().find(|p| &p.id == id) {
                Some(p) => (Some(p.every_minutes), p.order, p.items.iter().take(MAX_SHELF_PARTS).map(|i| shown.part(store, i)).collect()),
                None => (None, Order::default(), vec![shown.part(store, show)]),
            },
            show => (None, Order::default(), vec![shown.part(store, show)]),
        };
        ShelfEntry { id: id.into(), name: harmless(name), enabled, when: when.clone(), every_minutes, order, parts }
    };
    let mut out: Vec<ShelfEntry> = plan.entries.iter().take(MAX_SHELF_ENTRIES - 1).filter(|e| valid_page_id(&e.id)).map(|e| one(&e.id, &e.name, e.enabled, &e.when, &e.show)).collect();
    if let Some(show) = plan.default.clone().or_else(|| store.active_id().map(|id| Show::Design { id })) {
        out.push(one("", "", true, &When::default(), &show));
    }
    out
}

/// Wie viel Zeit ein Eintrag belegt. Gleiche Rechnung wie `size` in `plan/model.js`.
fn size(when: &When) -> f64 {
    let minutes = |s: &str| s.split_once(':').map_or(0, |(h, m)| h.parse().unwrap_or(0) * 60 + m.parse().unwrap_or(0));
    let share = when.time.as_ref().map_or(1.0, |t| {
        let (a, b) = (minutes(&t.from), minutes(&t.to));
        f64::from(if a < b { b - a } else { b + 1440 - a }) / 1440.0
    });
    let Some(d) = &when.dates else {
        let days = if when.weekdays.is_empty() { 7 } else { when.weekdays.len() };
        return days as f64 * share;
    };
    let at = |s: &str| if d.yearly { format!("2000-{s}") } else { s.into() }.parse::<Date>().unwrap_or_default();
    let days = at(&d.from).until(at(&d.to)).map_or(0, |s| s.get_days()) + 1;
    f64::from(if days <= 0 { days + 366 } else { days }) * share
}

/// Setzt einen neuen Eintrag vor den ersten weiter gefassten, mit dem er sich
/// überschneidet. Gleiche Regel wie `insertEntry` in `plan/model.js`.
pub fn insert(entries: &mut Vec<Entry>, entry: Entry) {
    let at = entries.iter().position(|e| {
        let both = || Plan { entries: vec![e.clone(), Entry { enabled: true, ..entry.clone() }], ..Plan::default() };
        e.enabled && e.when.dates.is_some() == entry.when.dates.is_some() && size(&e.when) > size(&entry.when) && !eink_schedule::overlaps(&both()).is_empty()
    });
    entries.insert(at.unwrap_or(entries.len()), entry);
}
