//! Every template and every widget in many layouts, sizes and dates, in black
//! and white and four grays. Used to compare two builds pixel by pixel and to
//! look at a language.
//!
//! `EINK_LANG=en sheets <folder> <templates>`; the sums go to stdout.

#[path = "../tests/common/mod.rs"]
mod common;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use eink_core::*;
use serde_json::{json, Value};

const TIMES: [&str; 5] = [
    NOW, "2026-09-24T20:58:00[Europe/Berlin]", "2027-05-02T01:11:00[Europe/Berlin]",
    "2026-12-31T10:00:00[Europe/Berlin]", "2026-12-24T17:00:00[Europe/Berlin]",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, templates] = &args[..] else { panic!("sheets <folder> <templates>") };
    let out = Path::new(out);
    std::fs::create_dir_all(out).unwrap();
    let mut pages = Vec::new();
    let mut files = Vec::new();
    collect(Path::new(templates), &mut files);
    files.sort();
    for f in files {
        let v: Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        let v = v.get("design").cloned().unwrap_or(v);
        let Ok(mut d) = Design::from_json(&serde_json::to_vec(&v).unwrap(), "design") else { continue };
        for e in &mut d.elements {
            fill(e);
        }
        let name = format!("vorlage-{}", f.file_stem().unwrap().to_string_lossy());
        pages.push((name, 1, Page::Design(Arc::new(d))));
    }
    for (kind, variants) in variants() {
        for (n, chunk) in variants.chunks(9).enumerate() {
            let mut all = Vec::new();
            for (i, p) in chunk.iter().enumerate() {
                let (x, y) = ((i % 3) as f64 * 266.0 + 4.0, (i / 3) as f64 * 160.0 + 4.0);
                let mut p = p.clone();
                p.as_object_mut().unwrap().entry("fontSize").or_insert(json!(26));
                all.push(el("shape", [x, y, 258.0, 152.0], json!({"stroke": "#000000", "fill": "#FFFFFF", "strokeWidth": 1})));
                all.push(el(kind, [x + 4.0, y + 4.0, 250.0, 100.0], p.clone()));
                all.push(el(kind, [x + 4.0, y + 108.0, 160.0, 40.0], p));
            }
            pages.push((format!("{kind}-{n}"), TIMES.len(), page(all)));
        }
    }
    for (suffix, mode) in [("sw", PanelMode::Mono), ("grau", PanelMode::Gray4)] {
        let mut scene = Scene::new(mode);
        for (name, times, page) in &pages {
            for (i, at) in TIMES.iter().take(*times).enumerate() {
                scene.at = zoned(at);
                let r = scene.render(page);
                let mut h = DefaultHasher::new();
                r.frame.to_png(Look::Panel).hash(&mut h);
                (r.still, format!("{:?} {:?} {:?}", r.boxes, r.valid_until, r.data)).hash(&mut h);
                std::fs::write(out.join(format!("{name}-{i}-{suffix}.png")), r.frame.to_png(Look::Panel)).unwrap();
                println!("{name}-{i}-{suffix} {:016x}", h.finish());
            }
        }
    }
}

fn collect(dir: &Path, all: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            collect(&p, all);
        } else if p.extension().is_some_and(|e| e == "json") && p.file_name().is_some_and(|n| n != "index.json") {
            all.push(p);
        }
    }
}

/// Address, place and dates that a template leaves to its owner.
fn fill(e: &mut Element) {
    let p = &mut e.properties;
    let mut set = |k: &str, v: Value| {
        let empty = p.get(k).is_none_or(|v| v.is_null() || *v == json!("") || *v == json!(0) || *v == json!([]));
        if empty {
            p.insert(k.into(), v);
        }
    };
    match e.kind.as_str() {
        "widget_weather" | "widget_forecast" | "widget_umbrella" => {
            set("latitude", json!(52.52));
            set("longitude", json!(13.41));
        }
        "widget_calendar" => set("icalUrl", json!(CALENDAR)),
        "widget_news" => set("feedUrl", json!(NEWS)),
        "widget_timer" => set("targetDate", json!("2027-01-03")),
        "widget_birthdays" => set("people", people()),
        "widget_pickups" => set("pickups", pickups()),
        _ => {}
    }
}

fn people() -> Value {
    json!([
        {"name": "Oma Erna", "day": "12-28", "year": 1947, "kind": "birthday"},
        {"name": "Ben", "day": "12-25", "year": 2015, "kind": "birthday"},
        {"name": "Anna", "day": "12-26", "kind": "birthday"},
        {"name": "Hochzeitstag", "day": "12-31", "year": 2002, "kind": "anniversary"},
        {"name": "Mia", "day": "10-01", "year": 2018, "kind": "birthday"},
        {"name": "Papa", "day": "05-02", "year": 1980, "kind": "birthday"},
    ])
}

fn pickups() -> Value {
    json!([
        {"day": "2026-12-25", "title": "Restmüll"}, {"day": "2026-12-25", "title": "Papier"},
        {"day": "2026-12-26", "title": "Bio"}, {"day": "2026-12-31", "title": "Gelber Sack"},
        {"day": "2026-09-25", "title": "Restmüll"}, {"day": "2027-05-02", "title": "Glas"},
    ])
}

/// All values of the settings that change words.
fn variants() -> Vec<(&'static str, Vec<Value>)> {
    let each = |key: &str, values: &[&str], more: Value| -> Vec<Value> {
        values
            .iter()
            .map(|v| {
                let mut p = more.clone();
                p[key] = json!(v);
                p
            })
            .collect()
    };
    let mut clocks = Vec::new();
    for layout in ["digital_with_date", "date_only", "full", "digital_large"] {
        clocks.extend(each("dateFormat", &["auto", "long", "long_year", "short", "numeric", "day"],
            json!({"layout": layout, "tickMinutes": 1})));
    }
    clocks.extend(each("customTemplate", &["%WEEKDAY%, %dd%. %MONTH_NAME% %yyyy%", "%WEEKDAY_SHORT% %hh%:%MM% %AMPM%", "%HH%:%MM%\n%WEEKDAY%"],
        json!({"layout": "custom"})));
    let mut timers = Vec::new();
    for date in ["2027-01-03", "2026-12-26", "2026-12-25T18:30", "2027-07-15T10:00"] {
        for label in ["", "Ski"] {
            timers.extend(each("layout", &["days_only", "countdown_large", "countdown_compact", "label_above", "custom"],
                json!({"targetDate": date, "label": label})));
        }
    }
    let mut since = Vec::new();
    for unit in ["days", "weeks", "months", "years", "years_months", "full"] {
        for (date, praise) in [("2022-10-14", false), ("2026-12-24", false), ("2024-12-25", true), ("2026-12-30", false)] {
            since.extend(each("layout", &["days_only", "since_line", "label_above", "tally", "custom"],
                json!({"label": "zusammen", "milestones": praise, "target": {"kind": "since", "date": date, "unit": unit},
                    "customTemplate": if praise { "%digit_days% %digit_weeks%" } else { "" }})));
        }
    }
    let mut bars = Vec::new();
    for period in ["year", "month", "week", "day"] {
        bars.extend(each("layout", &["full", "bar_percent", "bar", "percent", "count", "custom"],
            json!({"period": period, "customTemplate": "%period% %bar% %percent% %remaining%"})));
    }
    let weather = json!({"days": 5});
    let cal = json!({"icalUrl": CALENDAR, "daysAhead": 30, "maxEvents": 6, "fontSize": 16});
    vec![
        ("widget_clock", clocks),
        ("widget_timer", timers),
        ("widget_timer", since),
        ("widget_progress", bars),
        ("widget_weather", each("layout", &["compact", "standard", "detailed", "minimal", "custom"], json!({"customTemplate": "%condition% %temperature%"}))),
        ("widget_forecast", each("layout", &["vertical", "detailed_list", "compact_row", "custom"], weather)),
        ("widget_umbrella", vec![json!({}), json!({"fromHour": 0, "toHour": 24}), json!({"fontSize": 14})]),
        ("widget_calendar", each("layout", &["list", "agenda", "detailed", "compact", "custom"], cal)),
        ("widget_news", each("layout", &["list", "summary", "single"], json!({"feedUrl": NEWS}))),
        ("widget_holidays", ["DE", "BY", "TH", "SL", "BE", "SN"].iter().flat_map(|s| each("layout",
            &["next", "next_countdown", "list"], json!({"state": s, "count": 14, "fontSize": 14}))).collect()),
        ("widget_birthdays", vec![json!({"people": people()}), json!({"people": people(), "showAge": false}), json!({"people": people(), "daysAhead": 1})]),
        ("widget_pickups", each("layout", &["notice", "list"], json!({"pickups": pickups()}))),
        ("widget_system", each("layout", &["vertical", "horizontal", "compact", "custom"], json!({"fontSize": 16}))),
        ("widget_hass", vec![
            json!({"entityId": "sensor.garten", "label": "Garten"}),
            json!({"entityId": "alarm_control_panel.haus", "hassMode": "alarm"}),
            json!({"entityId": "person.a,person.b", "hassMode": "presence"}),
            json!({"entityId": "person.b", "hassMode": "presence"}),
        ]),
        ("widget_custom", each("jsonPath", &["heute.kwh.0"], json!({"url": JSON}))),
        ("text", vec![
            json!({"text": "Hallo", "variants": [{"from": "00:00", "to": "23:59", "texts": ["Schönen {wochentag}"]}]}),
            json!({"text": "Hallo", "name": "Ben", "useBirthdays": true, "people": people(), "variants": [{"from": "06:00", "to": "22:00", "texts": ["Hallo {name}"]}]}),
            json!({"text": "Hallo", "useBirthdays": true, "people": people(), "variants": [{"from": "06:00", "to": "22:00", "texts": ["Hallo"]}]}),
        ]),
    ]
}
