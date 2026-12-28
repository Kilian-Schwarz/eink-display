//! Erinnerungen und neue Fotos im Bild-Element.

mod common;

use std::sync::Arc;

use common::landscape;
use eink_core::testing::MapSources;
use eink_core::*;
use jiff::Zoned;
use serde_json::json;

/// Name, Aufnahme, hinzugefügt.
struct Album(Vec<(&'static str, Option<&'static str>, &'static str)>);

/// Merkt sich, welches Foto gezeichnet wird.
struct Asked<'a>(&'a [PhotoKey], std::cell::RefCell<Vec<String>>);

impl MediaView for Asked<'_> {
    fn image(&self, _: &str) -> Option<Arc<Decoded>> {
        Some(Arc::new(landscape(8, 6, 1.0)))
    }
    fn photo(&self, name: &str) -> PhotoExtra {
        self.1.borrow_mut().push(name.into());
        PhotoExtra::default()
    }
    fn font(&self, _: &str) -> Option<Arc<Vec<u8>>> {
        None
    }
    fn album(&self, id: &str) -> Vec<PhotoKey> {
        let past = Memories::of(id).is_some();
        self.0.iter().filter(|k| !past || k.taken_at.is_some()).cloned().collect()
    }
}

impl MediaView for Album {
    fn image(&self, name: &str) -> Option<Arc<Decoded>> {
        let light = if name == "ersatz" { 0.3 } else { 1.0 };
        Some(Arc::new(landscape(400, 240, light)))
    }
    fn photo(&self, _: &str) -> PhotoExtra {
        PhotoExtra::default()
    }
    fn font(&self, _: &str) -> Option<Arc<Vec<u8>>> {
        None
    }
    fn album(&self, id: &str) -> Vec<PhotoKey> {
        let past = Memories::of(id).is_some();
        let fits = |name: &str, taken: Option<&str>| match id {
            "ersatz" => name == "ersatz",
            _ => !past || taken.is_some(),
        };
        let all = self.0.iter().filter(|(n, t, _)| fits(n, *t));
        all.map(|(n, taken, added)| PhotoKey { name: (*n).into(), taken_at: taken.map(|t| t.parse().unwrap()), uploaded_at: added.parse().unwrap() }).collect()
    }
}

fn draw(album: &Album, source: &str, size: (i32, i32), at: &str, clock_ok: bool, mode: PanelMode) -> Rendered {
    let at: Zoned = format!("{at}[Europe/Berlin]").parse().unwrap();
    draw_with(album, source, 1440, size, &at, clock_ok, mode)
}

fn draw_with(media: &dyn MediaView, source: &str, every: i64, size: (i32, i32), at: &Zoned, clock_ok: bool, mode: PanelMode) -> Rendered {
    let design: Design = serde_json::from_value(json!({
        "id": "s", "name": "s", "version": 2, "created_at": "2027-01-01T00:00:00Z", "updated_at": "2027-01-01T00:00:00Z", "canvas": { "width": 800, "height": 480, "background": "#FFFFFF" },
        "elements": [{ "id": "f", "type": "image", "x": 0, "y": 0, "width": size.0, "height": size.1, "rotation": 0, "zIndex": 1, "locked": false, "visible": true, "properties": {
            "resizeMode": "cover", "source": { "kind": "album", "album": source, "everyMinutes": every, "order": "shuffle" } } }],
    }))
    .unwrap();
    let panel = PanelProfile::new(mode);
    eink_render::render(&RenderInput { lang: eink_core::Lang::De, page: &Page::Design(Arc::new(design)), at, clock_ok, quiet: false, seconds: None, panel: &panel, sources: &MapSources::default(), media })
}

const OLD: &str = "2026-01-01T00:00:00Z";
fn album() -> Album {
    Album(vec![("juni", Some("2024-06-10T12:00:00Z"), OLD), ("ersatz", None, OLD)])
}

#[test]
fn the_line_is_drawn_only_on_a_match_and_when_wanted() {
    let a = album();
    for mode in [PanelMode::Mono, PanelMode::Gray4, PanelMode::Color6] {
        let see = |source, at| draw(&a, source, (800, 480), at, true, mode).frame;
        let today = see("erinnerungen:ersatz", "2027-06-10T12:00");
        let plain = see("erinnerungen-ohne:ersatz", "2027-06-10T12:00");
        assert_ne!(today, plain);
        assert_ne!(today, see("erinnerungen:ersatz", "2027-06-11T12:00"), "Diese Woche statt Heute");
        assert_eq!(plain, see("erinnerungen-ohne:ersatz", "2027-06-11T12:00"));
        let spare = see("erinnerungen:ersatz", "2027-08-01T12:00");
        assert_eq!(spare, see("erinnerungen-ohne:ersatz", "2027-08-01T12:00"));
        assert_eq!(spare, see("ersatz", "2027-08-01T12:00"));
    }
}

#[test]
fn it_changes_at_midnight_and_needs_a_clock() {
    let a = album();
    let r = draw(&a, "erinnerungen:ersatz", (800, 480), "2027-06-10T12:00", true, PanelMode::Mono);
    let midnight: Zoned = "2027-06-11T00:00[Europe/Berlin]".parse().unwrap();
    assert_eq!(r.valid_until.unwrap().at, midnight.timestamp());
    let r = draw(&a, "erinnerungen:ersatz", (800, 480), "2027-06-10T12:00", false, PanelMode::Mono);
    assert_eq!(r.frame, draw(&a, "ersatz", (800, 480), "2027-06-10T12:00", false, PanelMode::Mono).frame);
    assert!(r.valid_until.is_none());
}

#[test]
fn small_and_narrow_fields_keep_the_line_inside() {
    let a = album();
    for size in [(200, 150), (90, 400), (60, 60), (800, 60)] {
        let with = draw(&a, "erinnerungen", size, "2027-06-10T12:00", true, PanelMode::Mono);
        let without = draw(&a, "erinnerungen-ohne", size, "2027-06-10T12:00", true, PanelMode::Mono);
        let outside = |r: &Rendered| {
            let p = &r.frame.pixels;
            (0..800 * 480).filter(|i| i % 800 >= size.0 as usize || i / 800 >= size.1 as usize).map(|i| p[i]).collect::<Vec<_>>()
        };
        assert_eq!(outside(&with), outside(&without), "{size:?}");
    }
}

#[test]
fn a_new_photo_is_next_and_the_running_one_stays() {
    let mut a = album();
    a.0.extend([("b", None, OLD), ("c", None, OLD), ("d", None, OLD)]);
    let at = |a: &Album, day: &str| draw(a, "alle", (800, 480), day, true, PanelMode::Mono).still;
    let before = at(&a, "2027-06-10T12:00");
    a.0.push(("frisch", None, "2027-06-10T09:00:00Z"));
    assert_eq!(at(&a, "2027-06-10T12:00"), before);
    let next = at(&a, "2027-06-11T12:00");
    a.0 = vec![("frisch", None, OLD)];
    assert_eq!(next, at(&a, "2027-06-11T12:00"));
}

/// Dieselben Werte prüft die Oberfläche in `rotation.test.mjs`. Neu schreiben
/// mit `EINK_WERTE=1`.
#[test]
fn the_browser_counts_the_same() {
    let start: jiff::Timestamp = "2027-06-08T07:13:00Z".parse().unwrap();
    let hours = |h: i64| start + jiff::SignedDuration::from_hours(h);
    let mut cases = Vec::new();
    for (old, new, every) in [(0, 3, 1440), (1, 1, 60), (2, 1, 180), (5, 4, 180), (12, 30, 60), (30, 2, 1440), (40, 0, 10080)] {
        let key = |i: i64| PhotoKey {
            name: format!("f{:02}", i * 7 % 53),
            uploaded_at: if i < old { hours(-3000 + i * 5) } else { hours((i - old) / 2) },
            taken_at: (i % 3 == 0).then(|| hours(-24 * 365 * (1 + i % 4) + 7 * i)),
        };
        let mut photos: Vec<_> = (0..old + new).map(key).collect();
        photos.sort_by(|a, b| a.name.cmp(&b.name));
        for source in ["alle", "erinnerungen"] {
            let shown: Vec<_> = (0..16)
                .map(|n| {
                    let at = hours(n * every.min(1440) / 60).to_zoned(jiff::tz::TimeZone::get("Europe/Berlin").unwrap());
                    let asked = Asked(&photos, Default::default());
                    draw_with(&asked, source, every, (80, 60), &at, true, PanelMode::Mono);
                    let name = asked.1.borrow()[0].clone();
                    let past: Vec<_> = photos.iter().filter(|k| k.taken_at.is_some()).cloned().collect();
                    let fits = if source == "alle" { Vec::new() } else { memories(&past, &at) };
                    let line = fits.iter().find(|(i, _)| past[*i].name == name).map_or_else(String::new, |f| f.1.de.clone());
                    json!([at.timestamp().to_string(), name, line])
                })
                .collect();
            let list: Vec<_> = photos.iter().map(|k| json!([k.name, k.uploaded_at.to_string(), k.taken_at.map(|t| t.to_string())])).collect();
            cases.push(json!({ "every": every, "album": source, "photos": list, "shown": shown }));
        }
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../eink-web/assets/js/diashow/.test/werte.json");
    if std::env::var_os("EINK_WERTE").is_some() {
        std::fs::write(path, serde_json::to_string(&cases).unwrap() + "\n").unwrap();
    }
    let saved: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(saved, cases);
}
