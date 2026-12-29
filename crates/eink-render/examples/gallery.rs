//! Schaubogen zum Ansehen: alle Widgets, Fotos und festen Seiten in jedem
//! Panelmodus.
//!
//! `cargo run --release -p eink-render --example gallery -- <Ordner>
//! [<Design.json> <Bilderordner>]`

#[path = "../tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use common::*;
use eink_core::testing::DirMedia;
use eink_core::*;
use serde_json::{json, Value};

const MODES: [(&str, PanelMode); 3] =
    [("sw", PanelMode::Mono), ("grau", PanelMode::Gray4), ("farbe", PanelMode::Color6)];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = Path::new(args.first().expect("Zielordner fehlt"));
    std::fs::create_dir_all(out).unwrap();
    for (suffix, mode) in MODES {
        let mut scene = Scene::new(mode);
        scene.media = media();
        let save = |scene: &Scene, media: &dyn MediaView, name: &str, page: &Page| {
            let start = Instant::now();
            let r = scene.render_with(page, media);
            let ms = start.elapsed().as_secs_f32() * 1000.0;
            let file = out.join(format!("{name}-{suffix}.png"));
            std::fs::write(file, r.frame.to_png(Look::Panel)).unwrap();
            let notes: Vec<String> = r
                .boxes
                .iter()
                .filter(|b| b.state != BoxState::Ok)
                .map(|b| format!("{} {:?} {:?}", b.id, b.state, b.font_size))
                .collect();
            println!("{name}-{suffix}: {ms:.1} ms {notes:?}");
        };
        if let [_, file, dir] = &args[..] {
            let d = Design::from_json(&std::fs::read(file).unwrap(), "design").unwrap();
            save(&scene, &DirMedia::new(dir), "bestand", &Page::Design(Arc::new(d)));
            continue;
        }
        for (name, page) in pages() {
            save(&scene, &scene.media, name, &page);
        }
        let at = std::mem::replace(&mut scene.at, zoned("2026-12-25T15:10[Europe/Berlin]"));
        save(&scene, &scene.media, "schirm-jetzt", &umbrellas());
        scene.at = at;
        scene.clock_ok = false;
        save(&scene, &scene.media, "datum-ohne-uhr", &Page::Builtin);
    }
}

/// Schirm-Hinweis in vielen Feldern, jedes mit Rand.
fn umbrellas() -> Page {
    let fields = [
        [10.0, 10.0, 460.0, 56.0], [480.0, 10.0, 310.0, 110.0], [10.0, 76.0, 300.0, 60.0],
        [320.0, 76.0, 150.0, 60.0], [10.0, 146.0, 200.0, 200.0], [220.0, 146.0, 120.0, 290.0],
        [350.0, 146.0, 110.0, 70.0], [350.0, 226.0, 70.0, 60.0], [350.0, 296.0, 110.0, 30.0],
        [480.0, 130.0, 310.0, 160.0], [480.0, 300.0, 310.0, 40.0], [350.0, 350.0, 440.0, 86.0],
    ];
    let mut all = Vec::new();
    for (i, b) in fields.into_iter().enumerate() {
        let dark = i == 11;
        let fill = if dark { "#000000" } else { "#FFFFFF" };
        all.push(el("shape", b, json!({"fill": fill, "stroke": "#000000", "strokeWidth": 1})));
        let mut p = json!({"fontSize": 30, "verticalAlign": "middle"});
        if i == 9 {
            (p["fontFill"], p["textAlign"]) = (json!(true), json!("center"));
        }
        if dark {
            p["color"] = json!("#FFFFFF");
        }
        all.push(el("widget_umbrella", b, p));
    }
    page(all)
}

fn pages() -> Vec<(&'static str, Page)> {
    let clock = |b, layout: &str, size: i32, more: Value| {
        let mut p = json!({"layout": layout, "fontSize": size});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        el("widget_clock", b, p)
    };
    let list = json!({"kind": "list", "items": [
        {"title": "Alt", "date": "2026-01-01"}, {"title": "Skiurlaub", "date": "2027-01-03"}]});
    vec![
        ("uhren", page(vec![
            clock([20.0, 10.0, 360.0, 150.0], "digital_large", 130, json!({})),
            clock([400.0, 10.0, 380.0, 150.0], "digital_with_date", 90,
                json!({"textAlign": "center"})),
            clock([20.0, 180.0, 360.0, 70.0], "date_only", 56, json!({"fontWeight": "bold"})),
            clock([20.0, 260.0, 760.0, 40.0], "full", 26, json!({})),
            clock([20.0, 310.0, 760.0, 50.0], "custom", 32,
                json!({"customTemplate": "%WEEKDAY_SHORT% %dd%.%mm%. um %HH%:%MM%:%SS%"})),
            clock([400.0, 180.0, 380.0, 70.0], "digital_large", 56,
                json!({"fontFamily": "Georgia", "textAlign": "right"})),
            el("widget_timer", [20.0, 370.0, 370.0, 44.0], json!({"layout": "countdown_large",
                "targetDate": "2027-01-01T00:00:00", "label": "Silvester", "fontSize": 24})),
            el("widget_timer", [400.0, 370.0, 380.0, 44.0], json!({"layout": "days_only",
                "targetDate": "2027-07-15", "label": "Urlaub", "fontSize": 28,
                "textAlign": "right"})),
            el("widget_timer", [20.0, 420.0, 370.0, 60.0],
                json!({"layout": "label_above", "target": list, "fontSize": 30})),
            el("widget_timer", [400.0, 420.0, 380.0, 44.0], json!({"layout": "countdown_compact",
                "targetDate": "2026-12-26T18:30", "label": "Essen", "fontSize": 24,
                "textAlign": "right"})),
        ])),
        ("wetter", page(vec![
            el("widget_weather", [10.0, 10.0, 380.0, 50.0], json!({"fontSize": 26})),
            el("widget_weather", [10.0, 70.0, 380.0, 130.0],
                json!({"layout": "standard", "fontSize": 34})),
            el("widget_weather", [10.0, 210.0, 380.0, 190.0],
                json!({"layout": "detailed", "fontSize": 28})),
            el("widget_weather", [10.0, 410.0, 140.0, 70.0],
                json!({"layout": "minimal", "fontSize": 60})),
            el("widget_weather", [160.0, 410.0, 230.0, 60.0], json!({"layout": "custom",
                "fontSize": 20, "customTemplate":
                "%icon% %temp_min%° bis %temp_max%°\ngefühlt %feels_like%°"})),
            el("shape", [396.0, 16.0, 2.0, 440.0], json!({"fill": "#888888"})),
            el("widget_forecast", [404.0, 10.0, 390.0, 220.0],
                json!({"layout": "detailed_list", "days": 5, "fontSize": 20})),
            el("widget_forecast", [404.0, 240.0, 230.0, 230.0],
                json!({"layout": "vertical", "days": 7, "fontSize": 20})),
            el("widget_forecast", [644.0, 240.0, 150.0, 230.0],
                json!({"layout": "compact_row", "days": 7, "fontSize": 20})),
        ])),
        ("schirm", umbrellas()),
        ("kalender", page(vec![
            el("widget_calendar", [10.0, 5.0, 380.0, 235.0], json!({"icalUrl": CALENDAR,
                "title": "Termine", "fontSize": 20, "daysAhead": 30, "maxEvents": 6})),
            el("widget_calendar", [400.0, 5.0, 390.0, 300.0], json!({"layout": "agenda",
                "icalUrl": CALENDAR, "fontSize": 20, "daysAhead": 30, "maxEvents": 6})),
            el("widget_calendar", [10.0, 245.0, 380.0, 235.0], json!({"layout": "detailed",
                "icalUrl": CALENDAR, "fontSize": 18, "daysAhead": 30, "maxEvents": 6})),
            el("widget_calendar", [400.0, 310.0, 390.0, 80.0],
                json!({"layout": "compact", "icalUrl": CALENDAR, "fontSize": 18})),
            el("widget_calendar", [400.0, 400.0, 150.0, 76.0],
                json!({"icalUrl": CALENDAR, "fontSize": 14})),
            el("widget_calendar", [560.0, 400.0, 230.0, 76.0], json!({"layout": "custom",
                "icalUrl": CALENDAR, "fontSize": 18, "customTemplate":
                "%next_event%\n%next_date% %next_time% (%event_count%)"})),
        ])),
        ("vermischtes", page(vec![
            el("widget_news", [5.0, 5.0, 390.0, 210.0],
                json!({"feedUrl": NEWS, "title": "Nachrichten", "fontSize": 19})),
            el("widget_news", [5.0, 225.0, 390.0, 180.0],
                json!({"layout": "summary", "feedUrl": NEWS, "fontSize": 17})),
            el("widget_system", [5.0, 410.0, 200.0, 66.0], json!({"fontSize": 16})),
            el("widget_system", [205.0, 410.0, 190.0, 66.0],
                json!({"fontSize": 16, "layout": "horizontal"})),
            el("widget_progress", [405.0, 5.0, 390.0, 34.0], json!({"fontSize": 22})),
            el("widget_progress", [405.0, 45.0, 390.0, 60.0],
                json!({"fontSize": 20, "layout": "full", "period": "month"})),
            el("widget_progress", [405.0, 110.0, 390.0, 34.0], json!({"fontSize": 18,
                "layout": "custom", "period": "day",
                "customTemplate": "%period% %bar% noch %remaining% h"})),
            el("widget_holidays", [405.0, 150.0, 390.0, 60.0], json!({"fontSize": 22})),
            el("widget_holidays", [405.0, 215.0, 390.0, 100.0],
                json!({"fontSize": 18, "layout": "list", "state": "BY", "count": 4})),
            el("widget_hass", [405.0, 320.0, 390.0, 34.0], json!({"fontSize": 22,
                "entityId": "sensor.wohnzimmer", "label": "Wohnzimmer"})),
            el("widget_hass", [405.0, 355.0, 250.0, 60.0],
                json!({"fontSize": 18, "entityId": "sensor.wohnzimmer, sensor.garten"})),
            el("widget_hass", [660.0, 355.0, 135.0, 60.0], json!({"fontSize": 18,
                "hassMode": "presence", "entityId": "person.a,person.b"})),
            el("widget_custom", [405.0, 425.0, 390.0, 40.0], json!({"url": JSON,
                "jsonPath": "heute.kwh.0", "prefix": "Solar heute: ", "suffix": " kWh"})),
        ])),
        ("text", page(texts())),
        ("foto-uhr", page(vec![
            el("image", [0.0, 0.0, 800.0, 480.0],
                json!({"image": "see.png", "resizeMode": "cover"})),
            el("shape", [24.0, 340.0, 324.0, 116.0], json!({"fill": "#000000", "rx": 14})),
            clock([36.0, 346.0, 300.0, 72.0], "digital_large", 64,
                json!({"color": "#FFFFFF", "textAlign": "center"})),
            clock([36.0, 418.0, 300.0, 30.0], "date_only", 20,
                json!({"color": "#FFFFFF", "textAlign": "center"})),
            clock([590.0, 20.0, 190.0, 80.0], "digital_large", 64,
                json!({"textAlign": "center"})),
            el("text", [400.0, 430.0, 390.0, 40.0], json!({"text": "Schrift direkt auf dem Foto",
                "color": "#FFFFFF", "fontSize": 26})),
        ])),
        ("bilder", page(vec![
            el("image", [10.0, 10.0, 380.0, 225.0], json!({"image": "nacht.png"})),
            el("image", [10.0, 245.0, 180.0, 225.0],
                json!({"image": "hoch.png", "resizeMode": "contain"})),
            el("image", [200.0, 245.0, 190.0, 225.0], json!({"image": "see.png"})),
            el("image", [410.0, 10.0, 120.0, 120.0], json!({"image": "logo.png"})),
            el("image", [540.0, 10.0, 250.0, 150.0],
                json!({"image": "see.png", "opacity": 0.4})),
            turned(el("image", [500.0, 200.0, 260.0, 160.0], json!({"image": "see.png"})), 15.0),
            el("image", [410.0, 400.0, 100.0, 70.0], json!({"image": "fehlt.png"})),
        ])),
        ("foto", Page::Photo("nacht.png".into())),
        ("datum", Page::Builtin),
        ("hotspot", Page::Screen(hotspot(None))),
        ("hotspot-problem",
            Page::Screen(hotspot(Some("Das Passwort für „Heimnetz“ stimmt nicht.")))),
        ("hotspot-beide", Page::Screen(both(hotspot(None), None))),
        ("hotspot-beide-problem", Page::Screen(both(hotspot(None), Some(say!(
            de: "Das Passwort für „Heimnetz“ stimmt nicht.", en: "The password for “Heimnetz” is wrong."))))),
        ("hotspot-beide-lang", Page::Screen(both(own(LONG_NAME, LONG_PASSWORD, None, None), Some(say!(
            de: "Der neue Hotspot wurde nicht benutzt, es gilt wieder der alte.",
            en: "Nobody used the new hotspot, so the old one is back."))))),
        ("verbunden", Page::Screen(Screen::Connected {
            url_ip: "http://192.168.178.42".into(),
            url_name: "http://eink-display-7f3a.local".into(), start: Some("Zq3vN8xKfT0aLwR5uYb7HsJd2EoCgM9iPnXl4QzV1kA".into()),
        })),
        ("hotspot-eigen", Page::Screen(own("Paper-Pictures-7f3a", "sonne-4821", None, None))),
        ("hotspot-eigen-meldung", Page::Screen(own("Paper-Pictures-7f3a", "sonne-4821", None,
            Some("Der neue Hotspot wurde nicht benutzt, es gilt wieder der alte.")))),
        ("hotspot-eigen-lang", Page::Screen(own(LONG_NAME, LONG_PASSWORD, None, None))),
        ("hotspot-code", Page::Screen(own("Paper-Pictures-7f3a", "sonne-4821", Some("482 193"), None))),
        ("hotspot-code-lang", Page::Screen(own(LONG_NAME, LONG_PASSWORD, Some("482 193"),
            Some("Der Hotspot startet nicht, neuer Versuch in einer Minute.")))),
        ("kopplung", notice("4827 1935",
            &["Diesen Code am anderen Rahmen eingeben.", "Er gilt 10 Minuten."], None)),
        ("hinweis", notice("Update wird eingespielt",
            &["Das dauert etwa zwei Minuten.", "Bitte den Stecker nicht ziehen."], None)),
        ("hinweis-qr", notice("WLAN verloren",
            &["Der Rahmen sucht weiter nach „Heimnetz“."],
            Some("http://eink-display-7f3a.local/geraet"))),
    ]
}

/// 32 Byte mit Umlaut und 63 Zeichen samt allen, die im WLAN-Code maskiert werden.
const LONG_NAME: &str = "Küche; Flur, Büro: Rahmen Ä12";
const LONG_PASSWORD: &str = r#"Muster\Wort;mit,allen:Zeichen"und-noch-viel-mehr-Text-012345678"#;

fn own(ssid: &str, password: &str, code: Option<&str>, problem: Option<&str>) -> Screen {
    Screen::Hotspot {
        ssid: ssid.into(),
        password: password.into(),
        url: "http://10.42.0.1".into(),
        problem: problem.map(Say::name),
        own: true,
        code: code.map(Into::into),
        both: false,
    }
}

/// Before anybody has chosen a language.
fn both(mut s: Screen, say: Option<Say>) -> Screen {
    if let Screen::Hotspot { both, own, problem, .. } = &mut s {
        (*both, *own, *problem) = (true, false, say);
    }
    s
}

fn hotspot(problem: Option<&str>) -> Screen {
    Screen::Hotspot {
        ssid: "Paper-Pictures-7f3a".into(),
        password: "sonne-4821".into(),
        url: "http://10.42.0.1".into(),
        problem: problem.map(Say::name),
        own: false,
        code: None,
        both: false,
    }
}

fn notice(title: &str, lines: &[&str], qr: Option<&str>) -> Page {
    Page::Screen(Screen::Notice {
        title: title.into(),
        lines: lines.iter().map(|l| (*l).into()).collect(),
        qr: qr.map(Into::into),
    })
}

fn texts() -> Vec<Element> {
    let t = |b, s: &str, size: i32, more: Value| {
        let mut p = json!({"text": s, "fontSize": size});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        el("text", b, p)
    };
    let mid = |color: &str| json!({"color": color, "textAlign": "center",
        "verticalAlign": "middle"});
    vec![
        t([10.0, 5.0, 480.0, 22.0], "Tag für gejagte Quappen (24 px in 22 px)", 24, json!({})),
        t([10.0, 40.0, 380.0, 80.0], "Sehr langer Text, der in dieser niedrigen Box schrumpfen \
            muss, bis er vollständig hineinpasst, ohne dass etwas fehlt.", 30, json!({})),
        t([10.0, 130.0, 380.0, 60.0], "Sehr langer Text, der in dieser niedrigen Box mit drei \
            Punkten endet, weil er gekürzt wird.", 24, json!({"fit": "ellipsis"})),
        t([10.0, 200.0, 200.0, 40.0], "Donaudampfschifffahrtsgesellschaftskapitän", 26,
            json!({"minFontSize": 18})),
        t([10.0, 270.0, 380.0, 30.0], "Zehn Pixel: Ärger, Größe, ßüöä, 0123456789, fi fl & Co. \
            – „gut“ ☐ offen ☑ fertig → weiter", 10, json!({})),
        t([10.0, 300.0, 380.0, 60.0], "Fett kursiv durch", 30,
            json!({"bold": true, "italic": true, "strikethrough": true})),
        t([10.0, 350.0, 380.0, 40.0], "Kursiv in Sans", 28, json!({"fontStyle": "italic"})),
        t([200.0, 350.0, 190.0, 40.0], "Mono 1234", 28, json!({"fontFamily": "Courier New"})),
        el("shape", [500.0, 10.0, 290.0, 100.0], json!({"fill": "#000000", "rx": 20})),
        t([500.0, 10.0, 290.0, 50.0], "Weiß auf Schwarz", 30, mid("#FFFFFF")),
        t([500.0, 55.0, 290.0, 50.0], "Grau auf Schwarz", 30, mid("#AAAAAA")),
        el("shape", [500.0, 125.0, 140.0, 80.0], json!({"fill": "#FF0000", "rx": 12})),
        t([500.0, 125.0, 140.0, 80.0], "Rot", 40, mid("#FFFFFF")),
        el("shape", [650.0, 125.0, 140.0, 80.0],
            json!({"fill": "#FFFF00", "stroke": "#000000", "strokeWidth": 3})),
        t([650.0, 125.0, 140.0, 80.0], "Gelb", 40, mid("#000000")),
        el("shape", [500.0, 220.0, 140.0, 80.0], json!({"fill": "#BCBCBC"})),
        t([500.0, 220.0, 140.0, 80.0], "Grau", 26, mid("#000000")),
        el("shape", [650.0, 220.0, 140.0, 80.0],
            json!({"fill": "transparent", "stroke": "#0000FF", "strokeWidth": 2, "rx": 30})),
        turned(t([500.0, 330.0, 290.0, 50.0], "13 Grad gedreht", 34, json!({})), 13.0),
        turned(t([470.0, 230.0, 240.0, 40.0], "90 Grad gjpqy", 28, json!({})), 90.0),
        t([10.0, 390.0, 430.0, 85.0], "Groß 0147", 96, json!({"fontWeight": "bold"})),
    ]
}
