//! Misst auf dem Zielgerät, was die Uhr mit Sekunden kostet: Vorauszeichnen
//! der Ziffern, ein Takt, Speicher. Dauer etwa eine Minute, ohne Display.
//!
//! `seconds_bench`. Während des Vorauszeichnens fragt ein zweiter Faden alle
//! 50 ms die Zeit ab, wie es die Oberfläche täte: „Stocken“ ist seine längste
//! Verspätung.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eink_app::seconds::Atlas;
use eink_core::testing::MapSources;
use eink_core::*;
use serde_json::json;

struct Photo(Arc<Decoded>);

impl MediaView for Photo {
    fn image(&self, _: &str) -> Option<Arc<Decoded>> {
        Some(self.0.clone())
    }
    fn photo(&self, _: &str) -> PhotoExtra {
        PhotoExtra::default()
    }
    fn font(&self, _: &str) -> Option<Arc<Vec<u8>>> {
        None
    }
    fn album(&self, _: &str) -> Vec<PhotoKey> {
        Vec::new()
    }
}

fn memory(field: &str) -> f32 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = text.lines().find_map(|l| l.strip_prefix(field));
    let kb = line.and_then(|l| l.trim_start_matches(':').split_whitespace().next()?.parse().ok());
    kb.unwrap_or(0.0f32) / 1024.0
}

/// Längste Verspätung eines Fadens, der alle 50 ms aufwachen will.
fn stall<T>(run: impl FnOnce() -> T) -> (T, Duration, Duration) {
    let done = Arc::new(AtomicBool::new(false));
    let stop = done.clone();
    let other = std::thread::spawn(move || {
        let mut worst = Duration::ZERO;
        while !stop.load(Ordering::Relaxed) {
            let t = Instant::now();
            std::thread::sleep(Duration::from_millis(50));
            worst = worst.max(t.elapsed().saturating_sub(Duration::from_millis(50)));
        }
        worst
    });
    let t = Instant::now();
    let out = run();
    let took = t.elapsed();
    done.store(true, Ordering::Relaxed);
    (out, took, other.join().unwrap())
}

fn main() {
    let rgb = (0..1600 * 960).flat_map(|i| [(i % 1600 / 8) as u8, (i / 1600 / 4) as u8, 120]).collect();
    let media = Photo(Arc::new(Decoded { width: 1600, height: 960, rgb, graphic: false }));
    let sources = MapSources::default();
    let at: jiff::Zoned = "2027-03-01T10:07:00+01:00[Europe/Berlin]".parse().unwrap();
    let el = |id: &str, kind: &str, b: [i32; 4], z: i32, p: serde_json::Value| {
        json!({"id": id, "type": kind, "x": b[0], "y": b[1], "width": b[2], "height": b[3], "zIndex": z, "properties": p})
    };
    let clock = el("u", "widget_clock", [40, 20, 720, 200], 2, json!({"layout": "digital_large", "fontSize": 130}));
    let photo = |b| el("f", "image", b, 1, json!({"image": "a.jpg", "resizeMode": "cover"}));
    let text = el("t", "text", [40, 240, 300, 200], 1, json!({"text": "Schrift in mehreren Zeilen. ".repeat(4), "fontSize": 24}));
    for (name, elements) in [
        ("Uhr allein", vec![clock.clone()]),
        ("Uhr neben Foto und Text", vec![clock.clone(), text, photo([360, 240, 400, 220])]),
        ("Uhr über ganzem Foto", vec![clock, photo([0, 0, 800, 480])]),
    ] {
        let d: Design = serde_json::from_value(json!({"id": "d", "name": name, "version": 2, "elements": elements})).unwrap();
        let page = Page::Design(Arc::new(d));
        let draw = |page: &Page, digit| {
            eink_render::render(&RenderInput { lang: eink_core::Lang::De,
                page,
                at: &at,
                clock_ok: true,
                quiet: false,
                seconds: Some(digit),
                panel: &PanelProfile::new(PanelMode::Mono),
                sources: &sources,
                media: &media,
            })
        };
        // 5 setzt die Spitze (VmHWM) zurück.
        let _ = std::fs::write("/proc/self/clear_refs", "5");
        let (zero, first, _) = stall(|| draw(&page, 0));
        let (atlas, took, late) = stall(|| Atlas::of(&page, zero, draw).expect("keine Sekunden"));
        println!("{name}: Seite {first:.1?}, danach Ziffern {took:.1?}, Stocken {late:.1?}, Spitze {:.1} MB", memory("VmHWM"));
        let t = Instant::now();
        let mut n = 0;
        for i in 0..100u8 {
            n += usize::from(atlas.tick(&[1, 0, 0, 7, i / 10 % 6, i % 10], &[1, 0, 0, 7, (i + 1) / 10 % 6, (i + 1) % 10]).is_some());
        }
        println!("{:>4} Takte vorbereiten: je {:.2?}", n, t.elapsed() / 100);
    }
    println!("RSS am Ende {:.1} MB", memory("VmRSS"));
}
