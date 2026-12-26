//! Misst Zeit und Speicher auf dem Zielgerät, Dauer etwa eine Minute.
//!
//! `render-bench [Foto.jpg]`. Mit Foto wird bei jedem Zugriff neu dekodiert,
//! wie im Betrieb; ohne kommt ein fertiges Bild gleicher Größe zum Einsatz.
//! „kalt“ heißt: Foto nicht im Zwischenspeicher.

#[path = "../tests/common/mod.rs"]
mod common;

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use eink_core::*;
use eink_image::{prepare_gray, quantize_gray, Adjust, Panel, RgbImage};
use jiff::ToSpan;
use serde_json::{json, Value};

const TEMPLATES: [(&str, &str); 7] = [
    ("foto-datum", include_str!("../../eink-web/assets/templates/foto-datum.json")),
    ("foto-kalender", include_str!("../../eink-web/assets/templates/foto-kalender.json")),
    ("tagesuebersicht", include_str!("../../eink-web/assets/templates/tagesuebersicht.json")),
    ("woche", include_str!("../../eink-web/assets/templates/woche.json")),
    ("countdown", include_str!("../../eink-web/assets/templates/countdown.json")),
    ("fotowand", include_str!("../../eink-web/assets/templates/fotowand.json")),
    ("unsere-pinnwand", include_str!("../../eink-web/assets/templates/familie/unsere-pinnwand.json")),
];

/// Ein Foto unter drei Namen.
struct Photos {
    file: Option<Vec<u8>>,
    ready: Arc<Decoded>,
    /// Hochladezeit; eine neue macht den Zwischenspeicher ungültig.
    stamp: Cell<i64>,
}

impl MediaView for Photos {
    fn image(&self, name: &str) -> Option<Arc<Decoded>> {
        if !name.ends_with(".jpg") {
            return None;
        }
        match &self.file {
            Some(bytes) => decode_image(bytes).ok().map(Arc::new),
            None => Some(self.ready.clone()),
        }
    }
    fn photo(&self, _: &str) -> PhotoExtra {
        PhotoExtra::default()
    }
    fn font(&self, _: &str) -> Option<Arc<Vec<u8>>> {
        None
    }
    fn album(&self, _: &str) -> Vec<PhotoKey> {
        let uploaded_at = jiff::Timestamp::from_second(self.stamp.get()).unwrap();
        ["a.jpg", "b.jpg", "c.jpg"]
            .map(|n| PhotoKey { name: n.into(), taken_at: None, uploaded_at })
            .into()
    }
}

/// Wert aus `/proc/self/status` in MB; 0, wo es das nicht gibt.
fn status(field: &str) -> f32 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = text.lines().find_map(|l| l.strip_prefix(field));
    let kb = line.and_then(|l| l.trim_start_matches(':').split_whitespace().next()?.parse().ok());
    kb.unwrap_or(0.0f32) / 1024.0
}

/// Kleinster und mittlerer Wert, dazu der Spitzenspeicher während der Läufe.
fn measure(name: &str, mut run: impl FnMut()) {
    // 5 setzt die Spitze (VmHWM) zurück.
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    let before = status("VmRSS");
    let (start, mut times) = (Instant::now(), Vec::new());
    while times.len() < 2 || (times.len() < 5 && start.elapsed() < Duration::from_millis(900)) {
        let t = Instant::now();
        run();
        times.push(t.elapsed().as_secs_f32() * 1000.0);
    }
    times.sort_by(f32::total_cmp);
    println!(
        "{name:<34} min {:>7.1} ms  mitte {:>7.1} ms  n={}  RSS vorher {before:>5.1}  Spitze {:>5.1} MB",
        times[0],
        times[times.len() / 2],
        times.len(),
        status("VmHWM"),
    );
}

fn main() {
    let all = Instant::now();
    println!("Start: RSS {:.1} MB", status("VmRSS"));
    let file = std::env::args().nth(1).map(|p| std::fs::read(p).expect("Foto nicht lesbar"));
    let mut photos = Photos {
        ready: Arc::new(landscape(if file.is_some() { 16 } else { 1600 }, 960, 0.6)),
        file,
        stamp: Cell::new(1_700_000_000),
    };

    // Einzelschritte
    if let Some(bytes) = photos.file.take() {
        let d = decode_image(&bytes).expect("Foto nicht lesbar");
        println!("Foto {}x{}, {} KB", d.width, d.height, bytes.len() / 1024);
        drop(d);
        measure("Foto dekodieren", || drop(decode_image(&bytes)));
        photos.file = Some(bytes);
    }
    let d = photos.image("a.jpg").unwrap();
    let src = RgbImage::from_raw(d.width as usize, d.height as usize, d.rgb.clone()).unwrap();
    drop(d);
    let gray4 = Panel::gray(&[0, 40, 146, 255]).unwrap();
    for (name, panel) in [("S/W", Panel::mono()), ("Grau", gray4)] {
        let adjust = Adjust::default();
        measure(&format!("Foto aufbereiten {name}"), || {
            prepare_gray(&src, 800, 480, &adjust, &panel).unwrap();
        });
        let ready = prepare_gray(&src, 800, 480, &adjust, &panel).unwrap();
        let mask = vec![1; 800 * 480];
        measure(&format!("Foto rastern {name}"), || {
            quantize_gray(&ready, &mask, &panel, Default::default()).unwrap();
        });
    }
    drop(src);

    // Ganze Seiten
    let line = "Schrift in mehreren Zeilen, wie auf einem Notizzettel. ";
    let words = page(vec![
        el("widget_clock", [20.0, 10.0, 360.0, 150.0], json!({"fontSize": 130})),
        el("text", [20.0, 170.0, 360.0, 290.0], json!({"text": line.repeat(4), "fontSize": 24})),
        el("widget_calendar", [400.0, 10.0, 390.0, 300.0], json!({"layout": "agenda",
            "icalUrl": CALENDAR, "fontSize": 20, "daysAhead": 30, "maxEvents": 6})),
        el("widget_forecast", [400.0, 320.0, 390.0, 150.0], json!({"layout": "detailed_list",
            "days": 5, "fontSize": 20, "latitude": 52.52, "longitude": 13.41})),
    ]);
    // Hier wählt der Renderer zwischen vielen Anordnungen.
    let flat = |kind: &str, y: f64, p: Value| page(vec![el(kind, [10.0, y, 395.0, 50.0], p)]);
    let choices = [
        ("Uhr mit Datum", flat("widget_clock", 10.0,
            json!({"layout": "digital_with_date", "fontSize": 31, "textAlign": "center"}))),
        ("Vorhersage", flat("widget_forecast", 80.0, json!({"days": 4, "fontSize": 20}))),
        ("Kalender", flat("widget_calendar", 150.0,
            json!({"icalUrl": CALENDAR, "daysAhead": 30, "fontSize": 20}))),
    ];
    let photo = Page::Photo("a.jpg".into());
    for (suffix, mode) in [("S/W", PanelMode::Mono), ("Grau", PanelMode::Gray4)] {
        let mut scene = Scene::new(mode);
        measure(&format!("Textseite {suffix}"), || drop(scene.render_with(&words, &photos)));
        for (name, page) in &choices {
            measure(&format!("  Anordnung {name} {suffix}"), || drop(scene.render_with(page, &photos)));
        }
        measure(&format!("  leere Seite {suffix}"), || drop(scene.render_with(&page(vec![]), &photos)));
        measure(&format!("Foto ganze Seite, kalt {suffix}"), || {
            photos.stamp.set(photos.stamp.get() + 1);
            scene.render_with(&photo, &photos);
        });
        measure(&format!("Foto ganze Seite, warm {suffix}"), || {
            scene.render_with(&photo, &photos);
        });
        for (name, text) in TEMPLATES {
            let page = template(text);
            measure(&format!("{name}, kalt {suffix}"), || {
                photos.stamp.set(photos.stamp.get() + 1);
                scene.render_with(&page, &photos);
            });
            if name == "foto-datum" {
                measure("  nächste Minute", || {
                    scene.at = scene.at.checked_add(1.minute()).unwrap();
                    scene.render_with(&page, &photos);
                });
            }
        }
        let frame = scene.render_with(&photo, &photos).frame;
        measure(&format!("PNG {suffix}"), || drop(frame.to_png(Look::Panel)));
    }
    println!("Ende: RSS {:.1} MB, gesamt {:.0} s", status("VmRSS"), all.elapsed().as_secs_f32());
}

/// Vorlage, ausgefüllt wie nach dem Anlegen.
fn template(text: &str) -> Page {
    let mut v: Value = serde_json::from_str(text).unwrap();
    for e in v["elements"].as_array_mut().unwrap() {
        let weather = matches!(e["type"].as_str(), Some("widget_weather" | "widget_forecast"));
        let p = &mut e["properties"];
        if weather {
            p["latitude"] = json!(52.52);
            p["longitude"] = json!(13.41);
        }
        if p.get("icalUrl").is_some() {
            p["icalUrl"] = json!(CALENDAR);
        }
    }
    let d = Design::from_json(v.to_string().as_bytes(), "vorlage").unwrap();
    Page::Design(Arc::new(d))
}
