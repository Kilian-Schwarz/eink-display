//! Uhr mit Sekunden: Zellen fester Breite, zehn Bilder setzen jede Uhrzeit.

mod common;

use common::Scene;
use eink_core::*;
use serde_json::{json, Value};

fn page(clock: Value) -> Page {
    let elements = json!([
        {"id":"g","type":"shape","x":0,"y":300,"width":800,"height":180,"rotation":0,"zIndex":1,
         "locked":false,"visible":true,"properties":{"fill":"#999999","shape":"rect"}},
        {"id":"u","type":"widget_clock","x":60,"y":40,"width":640,"height":220,"rotation":clock["rotation"].as_f64().unwrap_or(0.0),
         "zIndex":2,"locked":false,"visible":true,"properties":clock}
    ]);
    Page::Design(std::sync::Arc::new(
        serde_json::from_value(json!({
            "id":"d","name":"x","version":2,
            "canvas":{"width":800,"height":480,"background":"#FFFFFF"},"elements":elements
        }))
        .unwrap(),
    ))
}

fn draw(s: &Scene, page: &Page, seconds: Option<u8>) -> Rendered {
    eink_render::render(&RenderInput { lang: eink_core::Lang::De,
        page,
        at: &s.at,
        clock_ok: true,
        quiet: s.quiet,
        seconds,
        panel: &s.panel,
        sources: &s.sources,
        media: &s.media,
    })
}

#[test]
fn digits_stay_in_their_cells_in_every_layout() {
    for mode in [PanelMode::Mono, PanelMode::Gray4] {
        for (k, clock) in [
            json!({"layout":"digital_large","fontSize":140}),
            json!({"layout":"digital_large","fontSize":140,"italic":true,"verticalAlign":"bottom"}),
            json!({"layout":"digital_large","fontSize":400,"textAlign":"center","verticalAlign":"middle"}),
            json!({"layout":"digital_large","fontFill":true,"tickMinutes":0}),
            json!({"layout":"digital_with_date","fontSize":120}),
            json!({"layout":"full","fontSize":60,"dateFormat":"long"}),
            json!({"layout":"custom","customTemplate":"%WEEKDAY%\n%HH%:%MM% Uhr","fontSize":60}),
            json!({"layout":"custom","customTemplate":"%HH%.%MM%.%SS%","fontSize":60}),
            json!({"layout":"digital_large","fontSize":60,"rotation":90.0}),
        ]
        .into_iter()
        .enumerate()
        {
            let s = Scene::new(mode);
            let p = page(clock.clone());
            let all: Vec<_> = (0..10).map(|d| draw(&s, &p, Some(d))).collect();
            let units: Vec<u8> = all[0].cells.iter().map(|c| c.unit).collect();
            assert_eq!(units, [0, 1, 2, 3, 4, 5], "{clock}");
            for r in &all {
                assert_eq!(r.cells, all[0].cells);
                assert_eq!(r.boxes, all[0].boxes);
                assert_eq!(r.live, all[0].live);
                for d in r.frame.diff(&all[0].frame) {
                    assert!(r.live.iter().any(|l| l.contains(&d)));
                }
                for (i, (a, b)) in r.frame.pixels.iter().zip(&all[0].frame.pixels).enumerate() {
                    let (x, y) = (i as u32 % 800, i as u32 / 800);
                    let inside = all[0].cells.iter().any(|c| {
                        x >= c.rect.x && y >= c.rect.y && x < c.rect.x + c.rect.w && y < c.rect.y + c.rect.h
                    });
                    assert!(a == b || inside, "{clock}: {x},{y}");
                }
            }
            assert!(all[0].valid_until.is_none_or(|v| v.weight == Weight::Content), "{clock}");
            if let Ok(dir) = std::env::var("EINK_SECONDS_PNG") {
                std::fs::write(format!("{dir}/{mode:?}-{k}.png"), all[8].frame.to_png(Look::Panel)).unwrap();
            }
        }
    }
}

#[test]
fn clocks_without_plain_time_have_no_cells() {
    let mut s = Scene::new(PanelMode::Mono);
    for clock in [
        json!({"layout":"date_only"}),
        json!({"layout":"custom","customTemplate":"%hh%:%MM% %AMPM%"}),
        json!({"layout":"custom","customTemplate":"%HH% Uhr"}),
    ] {
        assert_eq!(draw(&s, &page(clock), Some(3)).cells, []);
    }
    let normal = page(json!({"layout":"digital_large"}));
    assert_eq!(draw(&s, &normal, None).cells, []);
    s.quiet = true;
    assert_eq!(draw(&s, &normal, Some(3)).cells, []);
    let color = Scene::new(PanelMode::Color6);
    assert_eq!(draw(&color, &normal, Some(3)).cells, []);
}
