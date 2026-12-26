//! Bogen je Element: 13 Feldformen mal kurzer und längster Inhalt, in jedem
//! Panelmodus. Unter jedem Feld steht nichts, die Angaben gehen nach stdout.
//!
//! `forms <Ordner> [Schriftdatei]`

#[path = "../tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use eink_core::*;
use serde_json::{json, Value};

const MODES: [(&str, PanelMode); 3] =
    [("sw", PanelMode::Mono), ("grau", PanelMode::Gray4), ("farbe", PanelMode::Color6)];

/// Sehr breit, flach, quadratisch, hoch, winzig.
const FORMS: [(u32, u32); 13] = [
    (780, 50), (780, 120), (780, 240), (395, 50), (380, 110), (380, 200), (240, 90),
    (240, 240), (150, 300), (120, 180), (200, 50), (100, 60), (60, 40),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = Path::new(args.first().expect("Zielordner fehlt"));
    std::fs::create_dir_all(out).unwrap();
    for (suffix, mode) in MODES {
        let mut scene = Scene::new(mode);
        if let Some(f) = args.get(1) {
            let font = std::fs::read(f).expect("Schrift nicht lesbar");
            scene.media.fonts.insert("Probe".into(), Arc::new(font));
        }
        long_data(&mut scene);
        for (name, kind, short, long) in cases() {
            let (sheet, notes) = sheet(&scene, kind, &[short, long], args.len() > 1);
            std::fs::write(out.join(format!("{name}-{suffix}.png")), sheet.to_png(Look::Panel))
                .unwrap();
            for n in notes {
                println!("{name}-{suffix} {n}");
            }
        }
    }
}

fn sheet(scene: &Scene, kind: &str, contents: &[Value; 2], font: bool) -> (Frame, Vec<String>) {
    const W: u32 = 1640;
    let paper = if scene.panel.mode == PanelMode::Gray4 { 3 } else { 1 };
    let (mut x, mut y, mut tall) = (8, 8, 0);
    let mut pixels = vec![paper; (W * 2400) as usize];
    let mut notes = Vec::new();
    for (i, p) in contents.iter().enumerate() {
        for (w, h) in FORMS {
            let mut p = p.clone();
            if font {
                p["fontFamily"] = json!("Probe");
            }
            let at = p["at"].as_str().unwrap_or(NOW).to_string();
            let mut s = Scene::new(scene.panel.mode);
            s.sources = scene.sources.clone();
            s.at = zoned(&at);
            let field = page(vec![el(kind, [10.0, 10.0, f64::from(w), f64::from(h)], p)]);
            let r = s.render_with(&field, &scene.media);
            if x + w + 12 > W {
                (x, y, tall) = (8, y + tall + 14, 0);
            }
            for cy in 0..h + 4 {
                for cx in 0..w + 4 {
                    let edge = cx == 1 || cy == 1 || cx == w + 2 || cy == h + 2;
                    let dotted = edge && (cx + cy) % 3 == 0;
                    let v = r.frame.pixels[((cy + 8) * r.frame.width + cx + 8) as usize];
                    let at = ((y + cy) * W + x + cx) as usize;
                    pixels[at] = if dotted { 0 } else { v };
                }
            }
            x += w + 14;
            tall = tall.max(h + 4);
            let mut b = serde_json::to_value(&r.boxes[0]).unwrap();
            for gone in ["id", "x", "y", "w", "h"] {
                b.as_object_mut().unwrap().remove(gone);
            }
            notes.push(format!("{} {w}x{h} {b}", ["kurz", "lang"][i]));
        }
        (x, y, tall) = (8, y + tall + 26, 0);
    }
    pixels.truncate((W * y) as usize);
    (Frame { width: W, height: y, mode: scene.panel.mode, pixels }, notes)
}

const LONG_CALENDAR: &str = "https://beispiel.invalid/voll.ics";
const LONG_WEATHER: (f64, f64) = (10.0, 10.0);

fn long_data(s: &mut Scene) {
    let t = zoned("2026-12-25T13:58:00[Europe/Berlin]").timestamp();
    let mut w = weather();
    (w.temp, w.code, w.feels_like, w.humidity) = (-10.4, 57, Some(-15.0), Some(100.0));
    for d in &mut w.daily {
        (d.min, d.max, d.code) = (-14.0, -10.0, 57);
    }
    let mut all = events();
    for (i, title) in ["Elternabend in der Aula", "Zahnarzt", "Probe Posaunenchor im Gemeindehaus",
        "Paket abholen", "Müllabfuhr: blaue Tonne", "Geburtstag Tante Hildegard",
        "Reifen wechseln", "Steuerunterlagen zur Beratung bringen"].iter().enumerate()
    {
        let day = jiff::civil::date(2026, 12, 26).saturating_add(jiff::Span::new().days(i as i64 / 2));
        let at = day.at(9 + i as i8, 30, 0, 0).in_tz("Europe/Berlin").unwrap().timestamp();
        let end = at + jiff::SignedDuration::from_hours(1);
        all.push(Event {
            uid: title.to_string(),
            title: title.to_string(),
            location: "Gemeindehaus, Saal 2".into(),
            when: EventTime::Timed { start: at, end },
        });
    }
    let sources = std::mem::take(&mut s.sources);
    let key = SourceKey::weather(LONG_WEATHER.0, LONG_WEATHER.1).unwrap();
    s.sources = sources
        .with(key, SourceData::Weather(w), t)
        .with(SourceKey::Calendar { url: LONG_CALENDAR.into() }, SourceData::Calendar(all), t);
}

/// Name, Art, kurzer und längster Inhalt.
fn cases() -> Vec<(&'static str, &'static str, Value, Value)> {
    let mid = |mut p: Value| {
        p["textAlign"] = json!("center");
        p["verticalAlign"] = json!("middle");
        p
    };
    let clock = |layout: &str, at: &str| {
        mid(json!({"layout": layout, "fontSize": 60, "at": at, "tickMinutes": 1}))
    };
    let (may, sep) = ("2027-05-02T01:11:00[Europe/Berlin]", "2026-09-24T20:58:00[Europe/Berlin]");
    let weather = |layout: &str, size: i32| {
        (json!({"layout": layout, "fontSize": size, "days": 4}),
         json!({"layout": layout, "fontSize": size, "days": 4, "latitude": LONG_WEATHER.0,
            "longitude": LONG_WEATHER.1}))
    };
    let cal = |layout: &str| {
        (json!({"layout": layout, "icalUrl": CALENDAR, "fontSize": 22, "maxEvents": 4}),
         json!({"layout": layout, "icalUrl": LONG_CALENDAR, "fontSize": 22, "maxEvents": 12,
            "daysAhead": 30, "title": "Termine"}))
    };
    let timer = |layout: &str| {
        (mid(json!({"layout": layout, "fontSize": 50, "label": "Ski", "targetDate": "2027-01-03"})),
         mid(json!({"layout": layout, "fontSize": 50, "label": "Sommerurlaub in Schweden",
            "targetDate": "2027-07-15T10:00"})))
    };
    let hold = |layout: &str| {
        (mid(json!({"layout": layout, "fontSize": 36, "count": 5, "at": "2026-12-31T10:00[Europe/Berlin]"})),
         mid(json!({"layout": layout, "fontSize": 36, "count": 5, "at": sep})))
    };
    let bar = |layout: &str| {
        (json!({"layout": layout, "fontSize": 36, "period": "week"}),
         json!({"layout": layout, "fontSize": 36, "period": "year"}))
    };
    let text = |s: &str| mid(json!({"text": s, "fontSize": 40}));
    let two = |n, k, (a, b): (Value, Value)| (n, k, a, b);
    vec![
        ("uhr-datum", "widget_clock", clock("digital_with_date", may), clock("digital_with_date", sep)),
        ("uhr-lang", "widget_clock", clock("full", may), clock("full", sep)),
        ("datum", "widget_clock", clock("date_only", may), clock("date_only", sep)),
        two("wetter-kurz", "widget_weather", weather("compact", 36)),
        two("wetter-voll", "widget_weather", weather("detailed", 30)),
        two("vorhersage", "widget_forecast", weather("vertical", 26)),
        two("vorhersage-text", "widget_forecast", weather("detailed_list", 26)),
        two("kalender", "widget_calendar", cal("list")),
        two("kalender-tage", "widget_calendar", cal("agenda")),
        two("countdown", "widget_timer", timer("days_only")),
        two("countdown-zeit", "widget_timer", timer("countdown_large")),
        two("feiertag", "widget_holidays", hold("next_countdown")),
        two("feiertage", "widget_holidays", hold("list")),
        two("fortschritt", "widget_progress", bar("full")),
        two("fortschritt-balken", "widget_progress", bar("bar_percent")),
        ("nachrichten", "widget_news", json!({"feedUrl": NEWS, "fontSize": 22, "maxItems": 2}),
            json!({"feedUrl": NEWS, "fontSize": 22, "maxItems": 5, "title": "Nachrichten"})),
        ("hass", "widget_hass", json!({"entityId": "sensor.garten", "label": "Garten", "fontSize": 36}),
            json!({"entityId": "sensor.garten,sensor.wohnzimmer,sensor.garten,sensor.wohnzimmer,sensor.garten",
                "fontSize": 30})),
        ("rahmen", "widget_system", json!({"layout": "horizontal", "fontSize": 24}),
            json!({"layout": "vertical", "fontSize": 24})),
        ("text", "text", text("Schönen Tag euch!"),
            text("Wer den Tag mit einem Lachen beginnt, hat ihn bereits gewonnen, sagt man hier")),
    ]
}
