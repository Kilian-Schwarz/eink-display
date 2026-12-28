//! Erfundene Daten und Motive für Tests und Schaubogen.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Arc;

use eink_core::testing::MapSources;
use eink_core::*;
use jiff::civil::{date, Date};
use jiff::{Timestamp, ToSpan, Zoned};
use serde_json::{json, Value};

/// Bilder aus dem Speicher.
#[derive(Default)]
pub struct Media {
    pub images: BTreeMap<String, Arc<Decoded>>,
    pub extras: BTreeMap<String, PhotoExtra>,
    pub fonts: BTreeMap<String, Arc<Vec<u8>>>,
}

impl MediaView for Media {
    fn image(&self, name: &str) -> Option<Arc<Decoded>> {
        self.images.get(name).cloned()
    }
    fn photo(&self, name: &str) -> PhotoExtra {
        self.extras.get(name).cloned().unwrap_or_default()
    }
    fn font(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        self.fonts.get(name).cloned()
    }
    fn album(&self, _: &str) -> Vec<PhotoKey> {
        let uploaded_at = "2027-01-01T00:00:00Z".parse().unwrap();
        self.images
            .keys()
            .map(|n| PhotoKey { name: n.clone(), taken_at: None, uploaded_at })
            .collect()
    }
}

/// Bergsee: Himmel, Bergketten, Wasser, Tannen. `light` 0.2 ist Nacht.
pub fn landscape(w: u32, h: u32, light: f32) -> Decoded {
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let noise = |x: u32, y: u32| {
        let n = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263));
        ((n ^ (n >> 13)).wrapping_mul(1_274_126_177) >> 24) as f32 / 255.0 - 0.5
    };
    let ridge = |u: f32, base: f32, k: f32, a: f32, p: f32| {
        base - a * ((u * k + p).sin() * 0.6 + (u * k * 2.7 + p * 3.0).sin() * 0.3).abs()
    };
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let water = 0.68;
            let mirror = v > water;
            let vv = if mirror { water - (v - water) * 0.9 } else { v };
            let sun = ((u - 0.7).powi(2) * 2.6 + (vv - 0.22).powi(2)).sqrt();
            let mut c = [
                110.0 + 90.0 * vv + (90.0 * (1.0 - sun * 3.0)).max(0.0),
                150.0 + 60.0 * vv + (70.0 * (1.0 - sun * 3.0)).max(0.0),
                215.0 - 30.0 * vv,
            ];
            if sun < 0.055 {
                c = [255.0, 246.0, 214.0];
            }
            let far = ridge(u, 0.52, 7.0, 0.26, 0.4);
            if vv > far {
                c = if vv < far + 0.05 { [225.0, 230.0, 238.0] } else { [112.0, 122.0, 142.0] };
            }
            if vv > ridge(u, 0.62, 11.0, 0.13, 2.1) {
                c = [72.0, 98.0, 84.0];
            }
            if mirror {
                let wave = (v * 420.0 + (u * 18.0).sin()).sin() * 9.0;
                c = c.map(|v| v * 0.78 + 12.0 + wave);
            }
            // Tannen am Ufer.
            for (tx, th) in [(0.06f32, 0.42f32), (0.13, 0.5), (0.2, 0.36), (0.93, 0.46)] {
                let below_top = v - (0.94 - th);
                if below_top > 0.0 && v < 0.94 {
                    let saw = (below_top * 46.0).fract() * 0.012;
                    if (u - tx).abs() < below_top * 0.13 + saw {
                        c = [26.0, 44.0, 34.0];
                    }
                }
            }
            let grain = noise(x, y) * 7.0;
            rgb.extend(c.map(|v| ((v + grain) * light).clamp(0.0, 255.0) as u8));
        }
    }
    Decoded { width: w, height: h, rgb, graphic: false }
}

pub fn media() -> Media {
    let mut m = Media::default();
    m.images.insert("see.png".into(), Arc::new(landscape(1200, 720, 1.0)));
    m.images.insert("nacht.png".into(), Arc::new(landscape(960, 640, 0.22)));
    m.images.insert("hoch.png".into(), Arc::new(landscape(480, 800, 0.8)));
    let mut rgb = vec![255u8; 120 * 120 * 3];
    for y in 0..120i32 {
        for x in 0..120i32 {
            let r = (x - 60).pow(2) + (y - 60).pow(2);
            if (1600..3000).contains(&r) {
                rgb[((y * 120 + x) * 3) as usize..][..3].copy_from_slice(&[200, 30, 30]);
            }
        }
    }
    let logo = Decoded { width: 120, height: 120, rgb, graphic: true };
    m.images.insert("logo.png".into(), Arc::new(logo));
    m
}

pub fn zoned(t: &str) -> Zoned {
    t.parse().unwrap()
}

pub const NOW: &str = "2026-12-25T14:05:20[Europe/Berlin]";
pub const CALENDAR: &str = "https://beispiel.invalid/kalender.ics";
pub const NEWS: &str = "https://beispiel.invalid/news.xml";
pub const JSON: &str = "https://beispiel.invalid/strom.json";

fn at(day: Date, h: i8, m: i8) -> Timestamp {
    day.at(h, m, 0, 0).in_tz("Europe/Berlin").unwrap().timestamp()
}

fn event(title: &str, place: &str, when: EventTime) -> Event {
    Event { uid: title.into(), title: title.into(), location: place.into(), when }
}

pub fn events() -> Vec<Event> {
    let d = date(2026, 12, 25);
    let timed = |day: i32, h: i8, m: i8, hours: i64| {
        let start = at(d + day.days(), h, m);
        EventTime::Timed { start, end: start + hours.hours() }
    };
    let days = |from: i32, to: i32| EventTime::AllDay {
        from: d + from.days(),
        to_incl: d + to.days(),
    };
    vec![
        event("Weihnachten", "", days(0, 1)),
        event("Kaffee bei Oma Gerda", "Lindenweg 4", timed(0, 15, 30, 2)),
        event("Spaziergang um den Baggersee", "Parkplatz Süd", timed(0, 13, 0, 2)),
        event("Müllabfuhr: gelbe Säcke", "", timed(3, 7, 0, 1)),
        event("Zahnärztin", "Praxis am Markt", timed(4, 10, 15, 1)),
        event("Skiurlaub", "Berghütte", days(9, 16)),
        event("Schon vorbei", "", timed(0, 9, 0, 1)),
    ]
}

/// Menge der Stunde, die um `end` Uhr endet.
pub fn rain(end: i8, mm: f64) -> WeatherHour {
    WeatherHour { at: date(2026, 12, 25).at(end, 0, 0, 0), temp: 9.0, code: 61, rain_mm: mm }
}

pub fn weather() -> Weather {
    let d = date(2026, 12, 25);
    let day = |i: i32, min, max, code| WeatherDay {
        date: d + i.days(),
        min,
        max,
        code,
        rain_mm: None,
    };
    Weather {
        temp: 9.6,
        feels_like: Some(7.2),
        code: 3,
        humidity: Some(82.0),
        wind_kmh: Some(14.4),
        sunrise: None,
        sunset: None,
        daily: vec![
            day(0, 7.0, 10.4, 3),
            day(1, 5.1, 9.7, 61),
            day(2, -0.3, 6.8, 2),
            day(3, -4.0, 1.2, 73),
            day(4, -7.0, -1.0, 0),
            day(5, 1.0, 4.0, 45),
            day(6, 2.0, 8.0, 95),
        ],
        hourly: vec![rain(16, 1.2)],
    }
}

pub fn sources() -> MapSources {
    let t: Timestamp = "2026-12-25T12:58:00Z".parse().unwrap();
    let item = |title: &str, summary: &str| NewsItem {
        title: title.into(),
        summary: summary.into(),
        published: None,
    };
    let news = vec![
        item(
            "Stadtbücherei öffnet nach Umbau wieder ihre Türen",
            "Zwei Jahre lang wurde gebaut, jetzt gibt es mehr Platz zum Lesen und ein Café im \
             Erdgeschoss.",
        ),
        item("Neue Radbrücke über den Kanal fertig", "Freigabe am Montag."),
        item("Wochenmarkt zieht vorübergehend auf den Rathausplatz um", ""),
        item("Eisbahn bleibt bis Mitte Januar", ""),
    ];
    let system = SystemInfo {
        load: [0.42, 0.3, 0.2],
        mem_used_mb: 112,
        mem_total_mb: 427,
        temp_c: Some(41.6),
        uptime_s: 1_036_800,
        hostname: "bilderrahmen".into(),
    };
    let json = json!({"heute": {"kwh": [7.25, 3]}});
    let mut s = MapSources::default()
        .with(SourceKey::weather(52.52, 13.41).unwrap(), SourceData::Weather(weather()), t)
        .with(SourceKey::Calendar { url: CALENDAR.into() }, SourceData::Calendar(events()), t)
        .with(SourceKey::News { url: NEWS.into() }, SourceData::News(news), t)
        .with(SourceKey::Json { url: JSON.into() }, SourceData::Json(json), t)
        .with(SourceKey::System, SourceData::System(system), t);
    for (entity, state, name, unit) in [
        ("sensor.wohnzimmer", "21.5", "Wohnzimmer", "°C"),
        ("sensor.garten", "-3.2", "Garten", "°C"),
        ("alarm_control_panel.haus", "armed_home", "Haus", ""),
        ("person.a", "home", "Anna", ""),
        ("person.b", "not_home", "Ben", ""),
    ] {
        let data = HassState {
            entity: entity.into(),
            state: state.into(),
            name: name.into(),
            unit: unit.into(),
        };
        s = s.with(SourceKey::Hass { entity: entity.into() }, SourceData::Hass(data), t);
    }
    s
}

pub fn el(kind: &str, b: [f64; 4], mut props: Value) -> Element {
    if matches!(kind, "widget_weather" | "widget_forecast" | "widget_umbrella") {
        for (name, v) in [("latitude", 52.52), ("longitude", 13.41)] {
            props.as_object_mut().unwrap().entry(name).or_insert(json!(v));
        }
    }
    serde_json::from_value(json!({
        "id": format!("{kind}-{}-{}", b[0], b[1]), "type": kind,
        "x": b[0], "y": b[1], "width": b[2], "height": b[3], "properties": props
    }))
    .unwrap()
}

pub fn turned(mut e: Element, degrees: f64) -> Element {
    e.rotation = degrees;
    e
}

pub fn page(elements: Vec<Element>) -> Page {
    let mut d = Design::new("d-test", "Test");
    d.elements = elements;
    Page::Design(Arc::new(d))
}

pub struct Scene {
    pub lang: Lang,
    pub at: Zoned,
    pub clock_ok: bool,
    pub quiet: bool,
    pub panel: PanelProfile,
    pub sources: MapSources,
    pub media: Media,
}

impl Scene {
    pub fn new(mode: PanelMode) -> Self {
        Scene {
            lang: std::env::var("EINK_LANG").ok().and_then(|l| Lang::parse(&l)).unwrap_or_default(),
            at: zoned(NOW),
            clock_ok: true,
            quiet: false,
            panel: PanelProfile::new(mode),
            sources: sources(),
            media: Media::default(),
        }
    }

    pub fn render(&self, page: &Page) -> Rendered {
        self.render_with(page, &self.media)
    }

    pub fn render_with(&self, page: &Page, media: &dyn MediaView) -> Rendered {
        eink_render::render(&RenderInput {
            page,
            lang: self.lang,
            at: &self.at,
            clock_ok: self.clock_ok,
            quiet: self.quiet,
            seconds: None,
            panel: &self.panel,
            sources: &self.sources,
            media,
        })
    }
}
