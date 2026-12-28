//! Müllabfuhr: was wann dort steht, wie lange das gilt und dass alles hineinpasst.

mod common;

use common::*;
use eink_core::*;
use serde_json::{json, Value};

const FIELDS: [[f64; 4]; 5] = [
    [10.0, 10.0, 460.0, 120.0], [10.0, 10.0, 780.0, 60.0], [10.0, 10.0, 240.0, 200.0],
    [10.0, 10.0, 150.0, 90.0], [10.0, 10.0, 380.0, 300.0],
];
const LINK: &str = "https://entsorger.example/tonnen.ics";

fn days() -> Value {
    json!([
        { "day": "2027-01-04", "title": "Restmüll" }, { "day": "2027-01-04", "title": "Papier" },
        { "day": "2027-01-05", "title": "Biotonne 80 l" }, { "day": "2027-01-19", "title": "Schadstoffmobil" },
        { "day": "quatsch", "title": "kaputt" }, { "day": "2026-12-01", "title": "Glas" },
    ])
}

fn scene(at: &str) -> Scene {
    let mut s = Scene::new(PanelMode::Mono);
    s.at = zoned(&format!("{at}[Europe/Berlin]"));
    s
}

fn with(mut p: Value) -> Value {
    let o = p.as_object_mut().unwrap();
    if !o.contains_key("icalUrl") {
        o.entry("pickups").or_insert_with(days);
    }
    p
}

fn text(s: &Scene, p: Value) -> String {
    let e = el("widget_pickups", FIELDS[0], with(p));
    let input = RenderInput { lang: eink_core::Lang::De,
        page: &Page::Builtin, at: &s.at, clock_ok: s.clock_ok, quiet: false, seconds: None,
        panel: &s.panel, sources: &s.sources, media: &s.media,
    };
    eink_render::widget_text("widget_pickups", &e.properties, &input).unwrap()
}

fn says(at: &str, p: Value) -> String {
    text(&scene(at), p)
}

#[test]
fn the_day_before_from_noon_and_the_day_until_noon() {
    let p = || json!({});
    assert_eq!(says("2027-01-03T11:59", p()), "");
    assert_eq!(says("2027-01-03T12:00", p()), "Morgen: Restmüll und Papier rausstellen");
    assert_eq!(says("2027-01-04T00:00", p()), "Heute: Restmüll und Papier");
    assert_eq!(says("2027-01-04T11:59", p()), "Heute: Restmüll und Papier");
    // Ab 12 Uhr geht es um den nächsten Tag.
    assert_eq!(says("2027-01-04T12:00", p()), "Morgen: Bio rausstellen");
    assert_eq!(says("2027-01-05T12:00", p()), "");
    assert_eq!(says("2027-01-18T18:00", p()), "Morgen: Schadstoffmobil rausstellen");
    assert_eq!(says("2027-02-01T18:00", p()), "");
}

#[test]
fn the_hours_can_be_changed() {
    let p = || json!({ "fromHour": 18, "untilHour": 24 });
    assert_eq!(says("2027-01-03T17:59", p()), "");
    assert_eq!(says("2027-01-04T17:59", p()), "Heute: Restmüll und Papier");
    assert_eq!(says("2027-01-04T18:00", p()), "Heute: Restmüll und Papier\nMorgen: Bio rausstellen");
    assert_eq!(says("2027-01-05T23:59", p()), "Heute: Bio");
    // Unsinnige Werte machen nichts kaputt.
    assert_eq!(says("2027-01-04T10:00", json!({ "fromHour": -5, "untilHour": 900 })), "Heute: Restmüll und Papier\nMorgen: Bio rausstellen");
}

#[test]
fn the_list_shows_the_next_days() {
    let p = |count: i64| json!({ "layout": "list", "count": count });
    assert_eq!(says("2027-01-02T09:00", p(2)), "Mo  04.01.  Restmüll und Papier\nDi  05.01.  Bio");
    assert_eq!(says("2027-01-04T13:00", p(4)), "Di  05.01.  Bio\nDi  19.01.  Schadstoffmobil");
    assert_eq!(says("2027-02-01T09:00", p(4)), "");
}

#[test]
fn it_changes_on_time_and_reports_its_field() {
    for (at, next, state) in [
        ("2027-01-02T09:00", "2027-01-03T00:00", BoxState::Hidden), ("2027-01-03T09:00", "2027-01-03T12:00", BoxState::Hidden),
        ("2027-01-03T13:00", "2027-01-04T00:00", BoxState::Ok), ("2027-01-04T09:00", "2027-01-04T12:00", BoxState::Ok),
    ] {
        let r = scene(at).render(&page(vec![el("widget_pickups", FIELDS[0], with(json!({})))]));
        let next = zoned(&format!("{next}[Europe/Berlin]")).timestamp();
        assert_eq!((r.valid_until.map(|v| v.at), &r.boxes[0].state), (Some(next), &state), "{at}");
        assert_eq!(r.data.len(), 1, "{at}");
        assert_eq!(r.boxes[0].ends.unwrap().to_string(), "2027-01-19", "{at}");
        assert!(r.used.is_empty());
    }
}

#[test]
fn an_address_is_a_calendar_source_like_any_other() {
    let key = |url: &str| SourceKey::Calendar { url: url.into() };
    let used = |p: Value| eink_render::sources_of(&page(vec![el("widget_pickups", FIELDS[0], p)]), &testing::MapCatalog::default());
    assert_eq!(used(json!({ "icalUrl": "webcal://entsorger.example/tonnen.ics" })), [key(LINK)]);
    // Mit Datei wird nichts abgerufen.
    assert!(used(json!({ "icalUrl": LINK, "pickups": days() })).is_empty());
    assert!(used(json!({ "icalUrl": " " })).is_empty());

    let day = |d: i8| EventTime::AllDay { from: jiff::civil::date(2027, 1, d), to_incl: jiff::civil::date(2027, 1, d) };
    let event = |title: &str, d| Event { uid: title.into(), title: title.into(), location: String::new(), when: day(d) };
    let mut s = scene("2027-01-03T13:00");
    let p = || json!({ "icalUrl": LINK });
    assert_eq!(text(&s, p()), "");
    let events = vec![event("Leerung Papiertonne", 4), event("Restmüll 120 l", 4), event("Bio", 20)];
    s.sources = std::mem::take(&mut s.sources).with(key(LINK), SourceData::Calendar(events), s.at.timestamp());
    assert_eq!(text(&s, p()), "Morgen: Restmüll und Papier rausstellen");
    let r = s.render(&page(vec![el("widget_pickups", FIELDS[0], p())]));
    assert_eq!((r.used, r.boxes[0].ends.unwrap().to_string()), (vec![key(LINK)], "2027-01-20".to_string()));
}

#[test]
fn it_fits_every_field_in_pure_black_and_white() {
    for (at, layout) in [("2027-01-03T13:00", "notice"), ("2027-01-04T09:00", "notice"), ("2027-01-02T09:00", "list")] {
        for b in FIELDS {
            if layout == "list" && b[2] < 200.0 {
                continue;
            }
            let mut s = scene(at);
            s.panel.mode = PanelMode::Gray4;
            let r = s.render(&page(vec![el("widget_pickups", b, with(json!({ "layout": layout, "fontSize": 28 })))]));
            assert_ne!(r.boxes[0].state, BoxState::Truncated, "{at} {b:?}");
            let used: std::collections::BTreeSet<u8> = r.frame.pixels.iter().copied().collect();
            assert_eq!(used.into_iter().collect::<Vec<_>>(), [0, 3], "{at} {b:?}");
        }
    }
}
