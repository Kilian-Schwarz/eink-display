//! Geburtstage: was dort steht, wie lange das gilt und dass alles hineinpasst.

mod common;

use common::*;
use eink_core::*;
use serde_json::{json, Value};

const FIELDS: [[f64; 4]; 5] = [
    [10.0, 10.0, 460.0, 120.0], [10.0, 10.0, 780.0, 60.0], [10.0, 10.0, 240.0, 200.0],
    [10.0, 10.0, 150.0, 60.0], [10.0, 10.0, 380.0, 300.0],
];

fn people() -> Value {
    json!([
        { "name": "Mia", "day": "05-09", "kind": "birthday" },
        { "name": "Oma Erna", "day": "05-03", "year": 1947, "kind": "birthday" },
        { "name": "Hochzeitstag", "day": "05-04", "year": 2002, "kind": "anniversary" },
        { "name": "Ben", "day": "05-20", "year": 2020, "kind": "birthday" },
        { "name": "kaputt", "day": "13-40", "kind": "birthday" },
    ])
}

fn scene(at: &str) -> Scene {
    let mut s = Scene::new(PanelMode::Mono);
    s.at = zoned(&format!("{at}[Europe/Berlin]"));
    s
}

fn with(mut p: Value) -> Value {
    p.as_object_mut().unwrap().entry("people").or_insert_with(people);
    p
}

fn says(at: &str, p: Value) -> String {
    let s = scene(at);
    let e = el("widget_birthdays", FIELDS[0], with(p));
    let input = RenderInput { lang: eink_core::Lang::De,
        page: &Page::Builtin, at: &s.at, clock_ok: s.clock_ok, quiet: false, seconds: None,
        panel: &s.panel, sources: &s.sources, media: &s.media,
    };
    eink_render::widget_text("widget_birthdays", &e.properties, &input).unwrap()
}

#[test]
fn birthdays_say_who_and_when() {
    assert_eq!(
        says("2027-05-01T09:00", json!({})),
        "Oma Erna in 2 Tagen  wird 80\nHochzeitstag in 3 Tagen  25 Jahre\nMia in 8 Tagen"
    );
    assert_eq!(says("2027-05-03T09:00", json!({ "count": 2 })), "Heute: Oma Erna wird 80\nHochzeitstag morgen  25 Jahre");
    assert_eq!(says("2027-05-04T09:00", json!({ "count": 1 })), "Heute: Hochzeitstag, 25 Jahre");
    assert_eq!(says("2027-04-30T09:00", json!({ "count": 1 })), "Oma Erna in 3 Tagen\nwird 80 · Mo, 03.05.");
    assert_eq!(says("2027-05-03T09:00", json!({ "count": 1, "showAge": false })), "Heute: Oma Erna");
    // Vorgabe 14 Tage voraus: am 6. ist der 20. gerade noch dabei.
    assert!(says("2027-05-06T09:00", json!({})).contains("Ben in 14 Tagen"));
    assert!(!says("2027-05-05T09:00", json!({})).contains("Ben"));
    assert_eq!(says("2027-08-01T09:00", json!({})), "");
    assert_eq!(says("2027-05-01T09:00", json!({ "people": [] })), "");
}

#[test]
fn birthdays_change_at_midnight_and_report_their_field() {
    for (at, empty) in [("2027-05-02T09:00", false), ("2027-08-01T09:00", true)] {
        let s = scene(at);
        let r = s.render(&page(vec![el("widget_birthdays", FIELDS[0], with(json!({})))]));
        let midnight = s.at.tomorrow().unwrap().start_of_day().unwrap().timestamp();
        assert_eq!(r.valid_until.map(|v| v.at), Some(midnight), "{at}");
        assert_eq!(r.boxes[0].state == BoxState::Hidden, empty, "{at}");
        assert_eq!(r.data.len(), 1, "{at}");
    }
}

#[test]
fn birthdays_fit_every_field() {
    for at in ["2027-05-03T09:00", "2027-05-01T09:00"] {
        for b in FIELDS {
            // Drei Einträge brauchen mehr als 150 x 60.
            for count in if b[2] < 200.0 { vec![1] } else { vec![1, 3] } {
                let p = with(json!({ "count": count, "fontSize": 28 }));
                let r = scene(at).render(&page(vec![el("widget_birthdays", b, p)]));
                assert_ne!(r.boxes[0].state, BoxState::Truncated, "{at} {b:?} {count}");
            }
        }
    }
}

/// Der Tageswechsel zeichnet nur dieses Feld neu. Grau ginge dabei nicht, darum rein Schwarz und Weiß.
#[test]
fn birthdays_are_pure_black_and_white_in_four_grays() {
    for b in FIELDS {
        for (at, count) in [("2027-05-03T09:00", 1), ("2027-05-01T09:00", 1), ("2027-05-01T09:00", 3)] {
            let mut s = scene(at);
            s.panel.mode = PanelMode::Gray4;
            let f = s.render(&page(vec![el("widget_birthdays", b, with(json!({ "count": count })))])).frame;
            assert_eq!(f.mode, PanelMode::Gray4);
            let used: std::collections::BTreeSet<u8> = f.pixels.iter().copied().collect();
            assert_eq!(used.into_iter().collect::<Vec<_>>(), [0, 3], "{at} {b:?} {count}");
        }
    }
}
