//! Was eine Seite höchstens an Arbeit macht. Gezählt, nicht gestoppt: Das
//! Ergebnis hängt nicht am Rechner. Uhrzeiten dazu zeigt
//! `cargo test --release --test last -- --ignored --nocapture`.

mod common;

use common::*;
use eink_core::*;
use eink_render::{render_counted, WORK_ELEMENT, WORK_PAGE};
use serde_json::{json, Value};

fn counted(s: &Scene, page: &Page) -> (Rendered, u64) {
    render_counted(&RenderInput { lang: eink_core::Lang::De,
        page,
        at: &s.at,
        clock_ok: true,
        quiet: false,
        seconds: None,
        panel: &s.panel,
        sources: &s.sources,
        media: &s.media,
    })
}

fn txt(b: [f64; 4], text: &str, more: Value) -> Element {
    let mut p = json!({"text": text, "fontSize": 20});
    p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    el("text", b, p)
}

const ALL: [f64; 4] = [0.0, 0.0, 800.0, 480.0];
const WORDS: &str = "Der Kapitän fährt heute bei leichtem Wind und Regen über den See. ";

fn words(bytes: usize) -> String {
    WORDS.repeat(bytes / WORDS.len() + 1)
}

/// `n` Elemente, jedes ein Punkt weiter.
fn many(n: usize, make: impl Fn(usize) -> Element) -> Page {
    page((0..n).map(|i| { let mut e = make(i); e.id = format!("e{i}"); e }).collect())
}

/// Seiten bis etwa 1 MB, die den Zeichner aufhalten wollen.
fn heavy() -> Vec<(String, Page)> {
    let mut out: Vec<(String, Page)> = Vec::new();
    let mut add = |name: &str, p: Page| out.push((name.into(), p));
    let texts = [
        ("lang", words(1_000_000)),
        ("wort", "Wort".repeat(250_000)),
        ("umbruch", "a\n".repeat(500_000)),
        ("leer", " ".repeat(1_000_000)),
        ("kurz", "a ".repeat(500_000)),
        ("fremd", "漢字Ж☕−".repeat(70_000)),
        ("ziffern", "1234567890 ".repeat(90_000)),
        ("bunt", (0x20..0x17f).filter_map(char::from_u32).collect::<String>().repeat(2000)),
    ];
    for (name, t) in &texts {
        for (kind, more) in [
            ("shrink", json!({})),
            ("grow", json!({"fit": "grow"})),
            ("ellipsis", json!({"fit": "ellipsis"})),
            ("füllt", json!({"fontFill": true})),
            ("winzig", json!({"fontSize": 4, "minFontSize": 4})),
            ("riesig", json!({"fontSize": 1000, "minFontSize": 1000})),
            ("suche", json!({"fontSize": 1000, "minFontSize": 4, "bold": true, "fontFamily": "Eink Rund"})),
        ] {
            add(&format!("{name} {kind}"), page(vec![txt(ALL, t, more)]));
        }
        add(&format!("{name} schmal"), page(vec![txt([0.0, 0.0, 9.0, 480.0], t, json!({}))]));
        add(&format!("{name} riesige Box"), page(vec![txt([-9e5, -9e5, 1e6, 1e6], t, json!({"fontFill": true}))]));
        add(&format!("{name} gedreht"), page(vec![turned(txt(ALL, t, json!({"fontSize": 14})), 17.0)]));
        add(&format!("{name} daneben"), page(vec![txt([5e3, 5e3, 800.0, 480.0], t, json!({}))]));
        add(&format!("{name} 200 mal"), many(200, |_| txt(ALL, &t.chars().take(3000).collect::<String>(), json!({"fontFill": true}))));
    }
    let short = |i: usize, p: Value| txt([(i % 700) as f64, (i % 450) as f64, 90.0, 40.0], &format!("Nr {i}"), p);
    add("8000 Texte", many(8000, |i| short(i, json!({}))));
    add("8000 Größen", many(8000, |i| short(i, json!({"fontSize": 4 + i % 900}))));
    add("8000 gedreht", many(8000, |i| turned(short(i, json!({"fontSize": 60, "minFontSize": 60})), 0.05 * i as f64)));
    add("8000 daneben", many(8000, |i| txt([9e3, i as f64, 90.0, 40.0], WORDS, json!({}))));
    add("viele Punkte unter Schrift", many(4000, |i| match i % 2 {
        0 => el("shape", ALL, json!({"fill": "#888888"})),
        _ => txt(ALL, &words(900), json!({"fontFill": true})),
    }));
    for (name, b) in [("voll", ALL), ("riesig", [-2e3, -2e3, 4e3, 4e3]), ("maßlos", [-9e8, -9e8, 2e9, 2e9])] {
        for (turn, p) in [
            (0.0, json!({"fill": "#777"})),
            (31.0, json!({"fill": "#777", "stroke": "#000", "strokeWidth": 40, "rx": 90})),
        ] {
            add(&format!("5000 Formen {name} {turn}"), many(5000, |_| turned(el("shape", b, p.clone()), turn)));
        }
    }
    for (name, b) in [("voll", ALL), ("maßlos", [-5e5, -5e5, 1e6, 1e6])] {
        for turn in [0.0, 31.0] {
            let own = |i: usize| turned(el("image", b, json!({"image": "see.png", "cropX": i % 500, "cropW": 600})), turn);
            add(&format!("1 Bild {name} {turn}"), page(vec![own(0)]));
            add(&format!("2000 Bilder {name} {turn}"), many(2000, own));
        }
    }
    add("5000 QR", many(5000, |i| el("widget_qr", ALL, json!({"content": format!("{i}{}", "x".repeat(150))}))));
    add("400 lange QR", many(400, |i| turned(el("widget_qr", ALL, json!({"content": format!("{i}{}", "x".repeat(2300))})), 9.0)));
    add("QR-Verweise", many(9000, |i| el("widget_qr", [9e3, 0.0, 9.0, 9.0], json!({"content": "x", "qrOf": format!("n{i}")}))));
    let kinds = [
        "widget_clock", "widget_calendar", "widget_weather", "widget_forecast", "widget_news", "widget_timer",
        "widget_custom", "widget_system", "widget_umbrella", "widget_birthdays", "widget_holidays",
        "widget_pickups", "widget_progress",
    ];
    let own = json!({"icalUrl": CALENDAR, "url": JSON, "feedUrl": NEWS, "daysAhead": 3000, "jsonPath": "heute.kwh.0"});
    for kind in kinds {
        for (name, p) in [
            ("üblich", json!({})),
            ("groß", json!({"fontSize": 400, "bold": true})),
            ("füllt", json!({"fontFill": true})),
            ("winzig", json!({"fontSize": 4, "minFontSize": 4, "maxItems": 100_000, "maxEvents": 100_000, "days": 100_000})),
        ] {
            let mut p = p;
            p.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
            add(&format!("4000 {kind} {name}"), many(4000, |i| el(kind, [(i % 90) as f64, 0.0, 700.0, 470.0], p.clone())));
            add(&format!("4000 {kind} {name} gedreht"), many(4000, |_| turned(el(kind, ALL, p.clone()), 33.0)));
        }
    }
    add("Vorlage der Uhr", page(vec![el("widget_clock", ALL, json!({"format": "%H:%M:%S ".repeat(100_000), "fontFill": true}))]));
    out
}

/// Quellen, deren Anbieter es übertreibt.
fn flooded(mode: PanelMode) -> Scene {
    let mut s = Scene::new(mode);
    let mut all = Vec::new();
    for i in 0..5000 {
        for mut e in events() {
            e.title = format!("{i} {}", if i % 50 == 0 { words(20_000) } else { WORDS.into() });
            all.push(e);
        }
    }
    for f in s.sources.0.values_mut() {
        let mut one = (**f).clone();
        match &mut one.data {
            SourceData::Calendar(c) => *c = all.clone(),
            SourceData::News(n) => n.iter_mut().for_each(|i| i.title = words(200_000)),
            _ => {}
        }
        *f = std::sync::Arc::new(one);
    }
    s
}

#[test]
#[ignore = "Uhrzeiten, zum Ansehen"]
fn zeiten() {
    let pages = heavy();
    for (name, s) in [("S/W", Scene { media: media(), ..Scene::new(PanelMode::Mono) }), ("Farbe", Scene { media: media(), ..Scene::new(PanelMode::Color6) }), ("Flut", flooded(PanelMode::Mono))] {
        let mut all: Vec<_> = pages.iter().filter(|p| name != "Flut" || p.0.contains("widget_")).map(|(n, p)| {
            let t = std::time::Instant::now();
            let (_, work) = counted(&s, p);
            let mut ms = t.elapsed().as_millis();
            // Andere Läufe am Rechner stören: der beste von dreien zählt.
            for _ in 0..if ms > 120 { 2 } else { 0 } {
                let t = std::time::Instant::now();
                counted(&s, p);
                ms = ms.min(t.elapsed().as_millis());
            }
            (ms, work, n)
        }).collect();
        all.sort_by(|a, b| b.cmp(a));
        for a in all.iter().filter(|a| a.2.contains("Bild")) {
            println!("Bilder: {} ms {} {}", a.0, a.1, a.2);
        }
        println!("{name}: {} Seiten, {} über 200 ms", all.len(), all.iter().filter(|a| a.0 > 200).count());
        for (ms, work, n) in all.iter().take(14) {
            println!("{ms:6} ms {work:9} {n}");
        }
    }
}

/// Vorlagen und übliche Seiten bleiben weit unter der Grenze.
#[test]
fn templates_need_little_of_the_limit() {
    fn files(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            match p.is_dir() {
                true => files(&p, out),
                false => out.push(p),
            }
        }
    }
    let mut all = Vec::new();
    files(concat!(env!("CARGO_MANIFEST_DIR"), "/../eink-web/assets/templates").as_ref(), &mut all);
    let (mut most, mut seen) = ((0, String::new()), 0);
    for f in all.iter().filter(|f| f.extension().is_some_and(|x| x == "json")) {
        let mut v: Value = serde_json::from_slice(&std::fs::read(f).unwrap()).unwrap();
        if !v["elements"].is_array() {
            continue;
        }
        if v["id"].is_null() {
            v["id"] = json!("x");
        }
        let Ok(d) = serde_json::from_value::<Design>(v) else { continue };
        let page = Page::Design(d.into());
        for mode in [PanelMode::Mono, PanelMode::Gray4, PanelMode::Color6] {
            most = most.max((counted(&Scene::new(mode), &page).1, f.display().to_string()));
        }
        seen += 1;
    }
    println!("{seen} Vorlagen, höchstens {most:?} von {WORK_PAGE}");
    assert!(seen > 20 && most.0 < WORK_PAGE / 2, "{most:?}");
}

/// Mehr Text, als auf ein Display passt, kostet nichts dazu.
#[test]
fn longer_text_does_not_cost_more() {
    let s = Scene::new(PanelMode::Mono);
    for unit in [WORDS, "Wort", "a ", "a\n"] {
        let cost = |bytes: usize| {
            let t = unit.repeat(bytes / unit.len());
            counted(&s, &page(vec![txt(ALL, &t, json!({}))])).1
        };
        let (some, much) = (cost(40_000), cost(1_000_000));
        // Ein einziges Wort über das ganze Bild erreicht die Grenze.
        let most = if unit == "Wort" { WORK_ELEMENT } else { WORK_ELEMENT * 9 / 10 };
        assert!(much <= some + some / 10 && much <= most, "{unit:?}: {some} {much}");
    }
}

/// Ein maßloses Element nimmt den anderen nichts weg.
#[test]
fn one_costly_element_leaves_the_rest() {
    let s = Scene::new(PanelMode::Mono);
    let small = || txt([600.0, 440.0, 190.0, 30.0], "Müll rausbringen", json!({}));
    let bad = turned(el("widget_qr", [0.0, 0.0, 9.0, 9.0], json!({"content": "x".repeat(900_000)})), 0.0);
    let (r, work) = counted(&s, &page(vec![bad, small()]));
    assert!(work > WORK_ELEMENT && work < WORK_PAGE, "{work}");
    assert_eq!([r.boxes[0].state, r.boxes[1].state], [BoxState::Truncated, BoxState::Ok]);
    assert_eq!(r.frame, counted(&s, &page(vec![small()])).0.frame);
}

/// Rechts neben dem Bild stürzte der Zeichner in den letzten Zeilen ab.
#[test]
fn far_outside_draws_nothing_and_does_not_crash() {
    let s = Scene::new(PanelMode::Mono);
    let empty = counted(&s, &page(vec![])).0.frame;
    for (x, y) in [(9e3, 470.0), (810.0, 460.0), (-9e3, 0.0), (0.0, 9e3), (0.0, -9e3)] {
        for turn in [0.0, 90.0, 17.0] {
            let r = counted(&s, &page(vec![turned(txt([x, y, 300.0, 100.0], WORDS, json!({})), turn)])).0;
            assert!(r.frame == empty || (x == 810.0 && turn != 0.0), "{x} {y} {turn}");
        }
    }
}

/// Zeichen außerhalb werden weder umrissen noch gefüllt.
#[test]
fn signs_outside_are_not_drawn() {
    let s = Scene::new(PanelMode::Mono);
    let cost = |x: f64| {
        let p = json!({"fontSize": 40, "minFontSize": 40});
        counted(&s, &page(vec![turned(txt([x, 0.0, 700.0, 400.0], &words(300), p), 17.0)])).1
    };
    let (inside, outside) = (cost(100.0), cost(5000.0));
    assert!(outside * 4 < inside * 3, "{inside} {outside}");
}

/// Was sich beliebig oft wiederholen lässt, ist gezählt.
#[test]
fn repeated_work_ends() {
    let (plain, flood) = (Scene::new(PanelMode::Mono), flooded(PanelMode::Mono));
    let calendar = json!({"icalUrl": CALENDAR, "daysAhead": 30});
    let mixed = "漢字Ж☕−".repeat(100);
    let shown = Scene { media: media(), ..Scene::new(PanelMode::Mono) };
    for (name, s, n, least, e) in [
        ("Bild", &shown, 100, 50, el("image", ALL, json!({"image": "see.png"}))),
        ("Form", &plain, 400, 300, el("shape", ALL, json!({"fill": "#777"}))),
        ("Uhr", &plain, 400, 200, el("widget_clock", ALL, json!({}))),
        ("QR", &plain, 1000, 800, el("widget_qr", ALL, json!({"content": "x".repeat(200)}))),
        ("Kalender", &flood, 3, 3, el("widget_calendar", ALL, calendar)),
        ("Text", &plain, 1000, 900, txt(ALL, &mixed, json!({"fontFill": true}))),
        ("Elemente", &plain, 9000, 7000, el("shape", [9e3, 0.0, 1.0, 1.0], json!({}))),
    ] {
        let (r, work) = counted(s, &many(n, |_| e.clone()));
        let empty = r.boxes.iter().filter(|b| b.state == BoxState::Truncated).count();
        assert!(empty >= least && work <= WORK_PAGE, "{name}: {empty} {work}");
        assert_eq!(r.boxes.len(), n, "{name}");
    }
}

/// Ersatz zu suchen kostet mehrere Versuche, aber nur beim ersten Mal.
#[test]
fn missing_signs_are_counted_once() {
    let s = Scene::new(PanelMode::Mono);
    let cost = |t: &str| counted(&s, &page(vec![txt(ALL, t, json!({}))])).1;
    let many: String = (0x4e00..0x4e64).filter_map(char::from_u32).collect();
    let (own, same) = (cost(&"漢".repeat(100)), cost(&many));
    assert!(same > own + 10_000, "{same} {own}");
}
