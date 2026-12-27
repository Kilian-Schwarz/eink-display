//! Prüft die Wahl der Anordnung am fertigen Bild.

mod common;

use common::*;
use eink_core::*;
use jiff::ToSpan;
use serde_json::{json, Value};

const MODES: [PanelMode; 3] = [PanelMode::Mono, PanelMode::Gray4, PanelMode::Color6];

fn one(s: &Scene, kind: &str, size: (f64, f64), p: Value) -> Rendered {
    s.render(&page(vec![el(kind, [10.0, 10.0, size.0, size.1], p)]))
}

fn fitted(r: &Rendered) -> &Fitted {
    r.boxes[0].fitted.as_ref().expect("Angaben zur Anordnung")
}

/// Bemalte Fläche (x0, y0, x1, y1).
fn ink(f: &Frame) -> (i32, i32, i32, i32) {
    let paper = if f.mode == PanelMode::Gray4 { 3 } else { 1 };
    let mut b = (i32::MAX, i32::MAX, 0, 0);
    for (i, _) in f.pixels.iter().enumerate().filter(|(_, &p)| p != paper) {
        let (x, y) = ((i as u32 % f.width) as i32, (i as u32 / f.width) as i32);
        b = (b.0.min(x), b.1.min(y), b.2.max(x + 1), b.3.max(y + 1));
    }
    b
}

fn dated(size: i32) -> Value {
    json!({"layout": "digital_with_date", "fontSize": size, "fontFamily": "Georgia",
        "textAlign": "center", "verticalAlign": "middle", "tickMinutes": 1})
}

/// Rückmeldung vom 25.12.2026: flaches, breites Feld, Wunschgröße 31. Bisher
/// stand das Datum unter der Uhrzeit, kleiner als gewünscht, mit zwei leeren
/// Dritteln daneben.
#[test]
fn a_flat_clock_puts_the_date_beside_the_time() {
    for mode in MODES {
        let s = Scene::new(mode);
        let r = one(&s, "widget_clock", (395.0, 50.0), dated(31));
        let f = fitted(&r);
        assert!(["row", "beside"].contains(&f.arrange.as_str()), "{mode:?}: {f:?}");
        assert_eq!((r.boxes[0].font_size, r.boxes[0].state), (Some(31), BoxState::Ok), "{mode:?}");
        assert!(f.options.iter().any(|o| o == "row"), "{f:?}");
        let i = ink(&r.frame);
        let mut old = dated(31);
        old["arrange"] = json!("stacked");
        old["dateScale"] = json!(42);
        let old = one(&s, "widget_clock", (395.0, 50.0), old);
        let o = ink(&old.frame);
        assert!((i.2 - i.0) * 2 > (o.2 - o.0) * 3, "{mode:?}: {i:?} {o:?}");
        assert!(old.boxes[0].font_size < Some(31));
    }
}

const FIELDS: [(f64, f64); 7] = [
    (395.0, 50.0), (780.0, 60.0), (380.0, 120.0), (240.0, 240.0), (150.0, 300.0), (200.0, 60.0),
    (110.0, 70.0),
];

#[test]
fn no_day_and_no_minute_changes_the_arrangement() {
    let layouts = [("digital_with_date", "auto"), ("full", "auto"), ("date_only", "long")];
    for (n, size) in FIELDS.into_iter().enumerate() {
        for (layout, format) in layouts {
            let family = ["", "Georgia", "Courier New"][n % 3];
            let p = json!({"layout": layout, "dateFormat": format, "fontSize": 60,
                "fontFamily": family, "tickMinutes": 1});
            let mut s = Scene::new(PanelMode::Mono);
            let mut seen = None;
            let mut check = |s: &Scene| {
                let r = one(s, "widget_clock", size, p.clone());
                let now = (fitted(&r).arrange.clone(), r.boxes[0].font_size, r.live.clone());
                let old = seen.get_or_insert(now.clone());
                assert_eq!(*old, now, "{layout} {size:?} {}", s.at);
            };
            // Jeder Tag eines Jahres, die Uhrzeit wandert mit.
            for day in 0..366 {
                s.at = zoned("2027-01-01T00:00[Europe/Berlin]") + day.days();
                s.at = &s.at + ((day * 7) % 1440).minutes();
                check(&s);
            }
            // Jede Minute eines Tages, in jedem Feld ein anderer Rest.
            for minute in (n as i64..1440).step_by(FIELDS.len()) {
                s.at = zoned("2027-02-03T00:00[Europe/Berlin]") + minute.minutes();
                check(&s);
            }
        }
    }
}

fn kinds() -> Vec<(&'static str, Value)> {
    vec![
        ("widget_clock", json!({"layout": "digital_with_date", "fontSize": 40})),
        ("widget_clock", json!({"layout": "full", "fontSize": 40})),
        ("widget_weather", json!({"layout": "compact", "fontSize": 30})),
        ("widget_weather", json!({"layout": "detailed", "fontSize": 24})),
        ("widget_forecast", json!({"layout": "detailed_list", "days": 4, "fontSize": 20})),
        ("widget_umbrella", json!({"fontSize": 24})),
        ("widget_calendar", json!({"icalUrl": CALENDAR, "daysAhead": 30, "fontSize": 20})),
        ("widget_timer", json!({"targetDate": "2027-01-03T17:30", "label": "Ski", "fontSize": 40})),
        ("widget_holidays", json!({"fontSize": 30})),
        ("widget_progress", json!({"layout": "full", "fontSize": 30})),
        ("widget_news", json!({"feedUrl": NEWS, "fontSize": 20})),
        ("widget_hass", json!({"entityId": "sensor.garten", "label": "Garten", "fontSize": 40})),
    ]
}

#[test]
fn every_panel_gets_the_same_arrangement() {
    for (kind, p) in kinds() {
        for size in FIELDS {
            let of = |mode, quiet| {
                let mut s = Scene::new(mode);
                s.quiet = quiet;
                let mut p = p.clone();
                p["whenQuiet"] = json!("date");
                fitted(&one(&s, kind, size, p)).arrange.clone()
            };
            let mono = of(PanelMode::Mono, false);
            for (mode, quiet) in
                [(PanelMode::Gray4, false), (PanelMode::Color6, false), (PanelMode::Mono, true)]
            {
                assert_eq!(of(mode, quiet), mono, "{kind} {size:?} {mode:?} Ruhe {quiet}");
            }
        }
    }
}

#[test]
fn alignment_holds_in_every_arrangement() {
    let s = Scene::new(PanelMode::Mono);
    let (w, h) = (420.0, 260.0);
    for (kind, p) in kinds() {
        let options = fitted(&one(&s, kind, (w, h), p.clone())).options.clone();
        assert!(options.len() > 1, "{kind}: {options:?}");
        for name in options {
            let at = |align: &str, valign: &str| {
                let mut p = p.clone();
                (p["arrange"], p["textAlign"], p["verticalAlign"]) =
                    (json!(name), json!(align), json!(valign));
                let r = one(&s, kind, (w, h), p);
                assert_eq!(fitted(&r).arrange, name, "{kind}");
                ink(&r.frame)
            };
            let (a, b) = (at("left", "top"), at("right", "bottom"));
            let c = at("center", "middle");
            let what = format!("{kind} {name}: {a:?} {c:?} {b:?}");
            assert!(a.0 <= b.0 && a.2 <= b.2 + 1 && a.1 < b.1 && a.3 < b.3, "{what}");
            assert!((c.1 + c.3 - a.1 - b.3).abs() <= 24, "{what}: senkrecht mittig");
            // Karten, Spalten und Balken gehen über die ganze Breite.
            if a.2 - a.0 < 300 && !name.starts_with("cards") {
                assert!(a.0 <= 30 && b.2 >= 410, "{what}");
                assert!((c.0 + c.2 - a.0 - b.2).abs() <= 30, "{what}: mittig");
            }
        }
    }
}

#[test]
fn a_minute_stays_inside_the_live_field_in_every_arrangement() {
    for layout in ["digital_with_date", "full"] {
        for name in ["line", "stacked", "row", "beside", "narrow"] {
            for size in FIELDS {
                let mut s = Scene::new(PanelMode::Gray4);
                let p = json!({"layout": layout, "arrange": name, "fontSize": 50,
                    "tickMinutes": 1, "textAlign": "center"});
                s.at = zoned("2026-12-25T19:59:00[Europe/Berlin]");
                let a = one(&s, "widget_clock", size, p.clone());
                s.at = &s.at + 1.minute();
                let b = one(&s, "widget_clock", size, p);
                assert_eq!(a.live, b.live);
                for r in a.frame.diff(&b.frame) {
                    assert!(a.live.iter().any(|l| l.contains(&r)), "{layout} {name} {size:?} {r:?}");
                }
            }
        }
    }
}

#[test]
fn font_fills_the_field() {
    let s = Scene::new(PanelMode::Mono);
    for (kind, p) in kinds().into_iter().chain([("text", json!({"text": "Schönen Tag euch"}))]) {
        for (w, h) in [(780.0, 200.0), (395.0, 50.0), (240.0, 240.0)] {
            let mut full = p.clone();
            (full["fontFill"], full["fontSize"]) = (json!(true), json!(12));
            let r = one(&s, kind, (w, h), full);
            let i = ink(&r.frame);
            let b = &r.boxes[0];
            assert!(b.font_size > Some(9), "{kind} {w}x{h}: {b:?}");
            assert_ne!(b.state, BoxState::Shrunk, "{kind}: das ist gewollt");
            assert!(i.3 <= 10 + h as i32, "{kind} {w}x{h}: {i:?}");
            let far = (i.2 - i.0) * 10 >= w as i32 * 7 || (i.3 - i.1) * 10 >= h as i32 * 6;
            assert!(far || b.state == BoxState::Truncated, "{kind} {w}x{h}: {i:?} {b:?}");
        }
    }
}

#[test]
fn a_calendar_shows_more_in_two_columns() {
    let s = Scene::new(PanelMode::Mono);
    let p = json!({"icalUrl": CALENDAR, "daysAhead": 30, "maxEvents": 20, "fontSize": 20});
    // Zwei Spalten in 20 Punkten brauchen 121 Pixel, eine fast das Doppelte.
    let r = one(&s, "widget_calendar", (780.0, 124.0), p.clone());
    assert_eq!((fitted(&r).arrange.as_str(), r.boxes[0].state), ("two", BoxState::Ok), "{:?}", r.boxes);
    let mut single = p;
    single["arrange"] = json!("one");
    let r = one(&s, "widget_calendar", (780.0, 90.0), single);
    assert_ne!(fitted(&r).arrange, "one", "passt nicht, also wählt der Rahmen");
}

#[test]
fn the_field_says_what_it_needs() {
    let s = Scene::new(PanelMode::Mono);
    let p = json!({"layout": "digital_with_date", "arrange": "stacked", "fontSize": 60});
    let r = one(&s, "widget_clock", (200.0, 60.0), p.clone());
    assert_eq!(r.boxes[0].state, BoxState::Shrunk);
    let (w, h) = fitted(&r).need.expect("Bedarf");
    let r = one(&s, "widget_clock", (f64::from(w), f64::from(h)), p);
    assert_eq!((r.boxes[0].state, r.boxes[0].font_size), (BoxState::Ok, Some(60)));
    assert_eq!(fitted(&r).need, None);
}

#[test]
fn no_word_is_left_alone() {
    let s = Scene::new(PanelMode::Mono);
    let words = "Wer den Tag mit einem Lachen beginnt hat schon gewonnen";
    // Darunter passen die letzten beiden Wörter nicht nebeneinander.
    for w in (240..500).step_by(10) {
        let r = one(&s, "text", (f64::from(w), 300.0), json!({"text": words, "fontSize": 30}));
        let i = ink(&r.frame);
        // Letzte Zeile: die untersten 30 Pixel.
        let last = (0..800).rev().find(|x| {
            (i.3 - 24..i.3).any(|y| r.frame.pixels[(y * 800 + x) as usize] == 0)
        });
        let alone = 10 + 135; // „gewonnen“ in 30 Punkten
        assert!(last > Some(alone + 5), "{w}: letzte Zeile endet bei {last:?}");
    }
}
