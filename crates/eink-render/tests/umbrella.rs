//! Schirm-Hinweis: wann er erscheint, was er sagt und wie lange das gilt.

mod common;

use common::*;
use eink_core::*;
use jiff::Timestamp;
use serde_json::{json, Value};

const FIELDS: [[f64; 4]; 11] = [
    [10.0, 10.0, 460.0, 56.0], [10.0, 10.0, 780.0, 60.0], [10.0, 10.0, 380.0, 120.0],
    [10.0, 10.0, 240.0, 240.0], [10.0, 10.0, 150.0, 300.0], [10.0, 10.0, 200.0, 60.0],
    [10.0, 10.0, 110.0, 70.0], [10.0, 10.0, 300.0, 26.0], [10.0, 10.0, 70.0, 60.0],
    [10.0, 10.0, 150.0, 60.0], [10.0, 10.0, 110.0, 30.0],
];

fn when(t: &str) -> Timestamp {
    zoned(&format!("{t}[Europe/Berlin]")).timestamp()
}

/// 25.12., `now` Uhr, geladen um `loaded` Uhr.
fn scene(now: &str, loaded: &str, hourly: Vec<WeatherHour>) -> Scene {
    let mut s = Scene::new(PanelMode::Mono);
    s.at = zoned(&format!("2026-12-25T{now}[Europe/Berlin]"));
    let data = SourceData::Weather(Weather { hourly, ..weather() });
    s.sources = std::mem::take(&mut s.sources).with(
        SourceKey::weather(52.52, 13.41).unwrap(),
        data,
        when(&format!("2026-12-25T{loaded}")),
    );
    s
}

fn draw(s: &Scene, b: [f64; 4], p: Value) -> Rendered {
    s.render(&page(vec![el("widget_umbrella", b, p)]))
}

fn says(s: &Scene, p: Value) -> String {
    let e = el("widget_umbrella", FIELDS[0], p);
    let input = RenderInput { lang: eink_core::Lang::De,
        page: &Page::Builtin,
        at: &s.at,
        clock_ok: s.clock_ok,
        quiet: false,
        seconds: None,
        panel: &s.panel,
        sources: &s.sources,
        media: &s.media,
    };
    eink_render::widget_text("widget_umbrella", &e.properties, &input).unwrap()
}

fn blank(r: &Rendered) -> bool {
    r.frame.pixels.iter().all(|p| *p == r.frame.pixels[0])
}

#[test]
fn it_names_the_first_wet_hour_of_today() {
    let day = vec![rain(3, 4.0), rain(15, 0.29), rain(16, 0.3), rain(18, 2.0), rain(23, 5.0)];
    let at = |now: &str| says(&scene(now, now, day.clone()), json!({}));
    assert_eq!(at("08:10"), "Schirm mitnehmen, Regen ab 15 Uhr");
    assert_eq!(at("14:59"), "Schirm mitnehmen, Regen ab 15 Uhr");
    assert_eq!(at("15:00"), "Schirm mitnehmen, jetzt Regen");
    assert_eq!(at("16:00"), "Schirm mitnehmen, Regen ab 17 Uhr");
    assert_eq!(at("18:00"), "", "der Rest fällt nach 20 Uhr");
    assert_eq!(at("22:30"), "", "nach dem Fenster");
    let late = json!({"fromHour": 12, "toHour": 24});
    assert_eq!(says(&scene("20:00", "20:00", day.clone()), late), "Schirm mitnehmen, Regen ab 22 Uhr");
    let early = json!({"fromHour": 2, "toHour": 13});
    assert_eq!(says(&scene("01:00", "01:00", day), early), "Schirm mitnehmen, Regen ab 2 Uhr");
}

#[test]
fn no_rain_in_the_window_means_nothing_at_all() {
    let tomorrow = WeatherHour { at: "2026-12-26T10:00".parse().unwrap(), ..rain(1, 9.0) };
    let snow = WeatherHour { code: 73, ..rain(12, 2.0) };
    let nights = vec![rain(3, 4.0), rain(7, 4.0), rain(21, 4.0), rain(23, 4.0)];
    for hours in [vec![], vec![rain(12, 0.29)], nights, vec![tomorrow], vec![snow]] {
        let s = scene("06:00", "06:00", hours.clone());
        let r = draw(&s, FIELDS[0], json!({}));
        assert!(blank(&r) && r.boxes[0].state == BoxState::Hidden, "{hours:?}");
    }
}

#[test]
fn old_or_missing_data_means_nothing_at_all() {
    let wet = || vec![rain(16, 2.0)];
    // Eine längere Grenze aus einer fremden Datei zählt hier nicht.
    let p = json!({"maxAgeHours": 48});
    assert!(!blank(&draw(&scene("12:59", "07:00", wet()), FIELDS[0], p.clone())));
    let r = draw(&scene("13:00", "07:00", wet()), FIELDS[0], p.clone());
    assert!(blank(&r) && r.boxes[0].state == BoxState::Stale);
    let mut s = scene("12:00", "12:00", wet());
    s.clock_ok = false;
    assert!(blank(&draw(&s, FIELDS[0], json!({}))), "ohne Uhr kein Heute");
    s.clock_ok = true;
    s.sources.0.clear();
    let r = draw(&s, FIELDS[0], json!({}));
    assert!(blank(&r) && r.boxes[0].state == BoxState::Loading);
    let r = draw(&s, FIELDS[0], json!({"latitude": null}));
    assert!(blank(&r) && r.used.is_empty() && r.boxes[0].state == BoxState::Hidden);
}

#[test]
fn the_line_holds_until_the_next_full_hour_that_matters() {
    let until = |now: &str, hours| {
        let r = draw(&scene(now, now, hours), FIELDS[0], json!({}));
        r.valid_until.unwrap().at
    };
    let day = |h: &str| when(&format!("2026-12-25T{h}"));
    assert_eq!(until("12:20", vec![rain(16, 2.0)]), day("15:00"));
    assert_eq!(until("15:20", vec![rain(16, 2.0), rain(17, 2.0)]), day("17:00"));
    assert_eq!(until("19:20", vec![rain(20, 2.0), rain(21, 2.0)]), day("20:00"));
    assert_eq!(until("22:00", vec![]), when("2026-12-26T00:00"));
}

#[test]
fn it_reports_its_field_even_when_empty_and_stays_black_and_white() {
    for mode in [PanelMode::Mono, PanelMode::Gray4] {
        let of = |hours| {
            let mut s = scene("12:00", "12:00", hours);
            s.panel = PanelProfile::new(mode);
            draw(&s, FIELDS[0], json!({"color": "#777777"}))
        };
        let (dry, wet) = (of(vec![]), of(vec![rain(16, 2.0)]));
        assert!(blank(&dry) && !blank(&wet));
        assert_eq!((dry.data.len(), &dry.data), (1, &wet.data), "{mode:?}");
        assert_eq!(dry.still, wet.still);
        let white = dry.frame.pixels[0];
        assert!(wet.frame.pixels.iter().all(|p| [0, white].contains(p)), "{mode:?}");
        let a = wet.data[0];
        for (i, _) in wet.frame.pixels.iter().enumerate().filter(|(_, p)| **p != white) {
            let (x, y) = (i as u32 % 800, i as u32 / 800);
            assert!(x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h, "{x} {y}");
        }
    }
}

#[test]
fn nothing_is_cut_off_and_the_size_never_jumps() {
    for mode in [PanelMode::Mono, PanelMode::Gray4, PanelMode::Color6] {
        for (b, full) in FIELDS.into_iter().flat_map(|b| [(b, false), (b, true)]) {
            let mut seen = None;
            for (now, end) in [("06:00", 10), ("06:00", 16), ("15:10", 16)] {
                let mut s = scene(now, now, vec![rain(end, 2.0)]);
                s.panel = PanelProfile::new(mode);
                let r = draw(&s, b, json!({"fontSize": 24, "fontFill": full}));
                let e = &r.boxes[0];
                assert!(matches!(e.state, BoxState::Ok | BoxState::Shrunk), "{b:?} {e:?}");
                let paper = r.frame.pixels[r.frame.pixels.len() - 1];
                for (i, _) in r.frame.pixels.iter().enumerate().filter(|(_, p)| **p != paper) {
                    let (x, y) = ((i % 800) as f64, (i / 800) as f64);
                    let inside = x >= b[0] && x < b[0] + b[2] && y >= b[1] && y < b[1] + b[3];
                    assert!(inside, "{b:?} {full} {x} {y}");
                }
                let look = (e.font_size, e.fitted.as_ref().unwrap().arrange.clone());
                assert_eq!(*seen.get_or_insert(look.clone()), look, "{b:?} {now} {end}");
            }
        }
    }
}
