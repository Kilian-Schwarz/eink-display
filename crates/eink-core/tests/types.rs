use std::future::Future;
use std::time::Duration;

use eink_core::testing::*;
use eink_core::*;
use serde_json::json;

#[test]
fn frame_png_is_exact() {
    for mode in [PanelMode::Mono, PanelMode::Gray4, PanelMode::Color6] {
        // Breite 13 prüft angebrochene Bytes.
        let mut f = Frame::filled(13, 7, mode, 0);
        for (i, p) in f.pixels.iter_mut().enumerate() {
            *p = (i * 5 % usize::from(mode.levels())) as u8;
        }
        for look in [Look::Panel, Look::Nominal] {
            let back = Frame::from_png(&f.to_png(look)).unwrap();
            assert_eq!(back, f);
            assert_eq!(back.hash(), f.hash());
        }
    }
    // Reihenfolge des Treibers: 2 = Gelb, 3 = Rot.
    let f = Frame {
        width: 2,
        height: 1,
        mode: PanelMode::Color6,
        pixels: vec![2, 3],
    };
    let d = decode_image(&f.to_png(Look::Nominal)).unwrap();
    assert_eq!(d.rgb, [255, 255, 0, 255, 0, 0]);
}

#[test]
fn hash_depends_on_mode_and_shape() {
    let a = Frame::filled(8, 4, PanelMode::Mono, 1).hash();
    assert_ne!(a, Frame::filled(4, 8, PanelMode::Mono, 1).hash());
    assert_ne!(a, Frame::filled(8, 4, PanelMode::Gray4, 1).hash());
    let text = serde_json::to_string(&a).unwrap();
    assert_eq!(text.len(), 34);
    assert_eq!(serde_json::from_str::<FrameHash>(&text).unwrap(), a);
    assert!("+".repeat(32).parse::<FrameHash>().is_err());
}

fn paint(f: &mut Frame, r: Rect) {
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            f.pixels[(y * f.width + x) as usize] ^= 1;
        }
    }
}

#[test]
fn diff_finds_clock_and_merges_neighbours() {
    let old = Frame::filled(800, 480, PanelMode::Mono, 1);
    assert_eq!(old.diff(&old), []);

    let mut new = old.clone();
    paint(
        &mut new,
        Rect {
            x: 101,
            y: 33,
            w: 20,
            h: 30,
        },
    );
    paint(
        &mut new,
        Rect {
            x: 130,
            y: 35,
            w: 20,
            h: 30,
        },
    );
    paint(
        &mut new,
        Rect {
            x: 700,
            y: 400,
            w: 1,
            h: 1,
        },
    );
    assert_eq!(
        new.diff(&old),
        [
            Rect {
                x: 96,
                y: 33,
                w: 56,
                h: 32
            },
            Rect {
                x: 696,
                y: 400,
                w: 8,
                h: 1
            }
        ]
    );

    let gray = Frame::filled(800, 480, PanelMode::Gray4, 1);
    assert_eq!(
        gray.diff(&old),
        [Rect {
            x: 0,
            y: 0,
            w: 800,
            h: 480
        }]
    );
}

#[test]
fn diff_covers_every_change() {
    // Einfacher Zufall mit festem Startwert.
    let mut seed = 7u32;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    for _ in 0..200 {
        let old = Frame::filled(203, 101, PanelMode::Mono, 0);
        let mut new = old.clone();
        for _ in 0..next(12) {
            let (x, y) = (next(203), next(101));
            paint(
                &mut new,
                Rect {
                    x,
                    y,
                    w: 1 + next(203 - x).min(30),
                    h: 1 + next(101 - y).min(9),
                },
            );
        }
        let rects = new.diff(&old);
        for (i, (a, b)) in new.pixels.iter().zip(&old.pixels).enumerate() {
            let p = Rect {
                x: i as u32 % 203,
                y: i as u32 / 203,
                w: 1,
                h: 1,
            };
            assert!(
                a == b || rects.iter().any(|r| r.contains(&p)),
                "{p:?} fehlt in {rects:?}"
            );
        }
        for r in &rects {
            assert!(r.x % 8 == 0 && (r.w % 8 == 0 || r.x + r.w == 203), "{r:?}");
        }
    }
}

fn limits() -> PanelLimits {
    PanelLimits {
        min_full_gap: Duration::from_secs(180),
        min_partial_gap: None,
        max_partials: None,
        max_partial_area: None,
        partial_over_gray: false,
        max_untouched: Duration::from_secs(86_400),
        rated_full: None,
        rated_partial: None,
        rated_years: None,
    }
}

/// Zählt `full` und `partial` an jedem von `days` Tagen ab dem 1.1.2027 und
/// gibt den Tag danach zurück.
fn worn(days: i64, full: u32, partial: u32) -> (Wear, jiff::civil::Date) {
    let mut wear = Wear::default();
    let start: jiff::Zoned = "2027-01-01T23:30[Europe/Berlin]".parse().unwrap();
    let day = |n| start.checked_add(jiff::Span::new().days(n)).unwrap();
    for n in 0..days {
        wear.record(RefreshKind::Full, full, &day(n));
        wear.record(RefreshKind::Partial, partial, &day(n));
    }
    assert_eq!(wear.since, start.timestamp());
    (wear, day(days).date())
}

/// Nennwerte des 7,5-Zoll-Panels.
fn rated() -> PanelLimits {
    PanelLimits {
        rated_full: Some(1_000_000),
        rated_years: Some(5),
        ..limits()
    }
}

#[test]
fn wear_is_counted_per_local_day() {
    let (mut wear, today) = worn(100, 4, 100);
    assert_eq!(today.to_string(), "2027-04-11");
    assert_eq!(
        (wear.totals.full, wear.totals.partial, wear.days.len()),
        (400, 10_000, 60)
    );
    let f = forecast(&wear, &limits(), today);
    assert_eq!((f.per_day_full, f.per_day_partial), (4.0, 100.0));
    assert_eq!(
        (f.used_percent, f.years_left, f.limited_by),
        (None, None, None)
    );

    // Ging die Uhr anfangs vor, rückt der Beginn zurück.
    let early = "2026-12-01T00:00[UTC]".parse::<jiff::Zoned>().unwrap();
    wear.record(RefreshKind::Gray, 1, &early);
    assert_eq!(wear.since, early.timestamp());
    assert_eq!(wear.totals.whole(), 401);
}

#[test]
fn forecast_matches_the_panel_figures() {
    let (wear, today) = worn(31, 0, 288);
    let f = forecast(&wear, &rated(), today);
    assert_eq!(
        (f.level, f.limited_by.as_deref()),
        (WearLevel::Ok, Some("age"))
    );

    let (wear, today) = worn(31, 0, 1440);
    let f = forecast(&wear, &rated(), today);
    assert_eq!(
        (f.level, f.limited_by.as_deref()),
        (WearLevel::Pace, Some("refreshes"))
    );
    let years = (1_000_000.0 - 31.0 * 1440.0) / 1440.0 / 365.25;
    assert!((f.years_left.unwrap() - years as f32).abs() < 0.01, "{f:?}");

    // Die Grenze liegt bei 547 am Tag.
    let level = |n| {
        let (wear, today) = worn(31, 0, n);
        forecast(&wear, &rated(), today).level
    };
    assert_eq!((level(547), level(548)), (WearLevel::Ok, WearLevel::Pace));

    let mut old = Wear {
        before: 800_000,
        ..Wear::default()
    };
    let f = forecast(&old, &rated(), today);
    assert_eq!((f.used_percent, f.level), (Some(80.0), WearLevel::Near));
    old.before = 1_200_000;
    assert_eq!(forecast(&old, &rated(), today).level, WearLevel::Reached);

    let own = PanelLimits {
        rated_partial: Some(10_000_000),
        ..rated()
    };
    let (wear, today) = worn(31, 0, 1440);
    assert_eq!(forecast(&wear, &own, today).level, WearLevel::Ok);
}

#[test]
fn forecast_needs_whole_days_and_counts_idle_ones() {
    let (wear, today) = worn(1, 7, 0);
    let first = wear.days[0].date;
    assert_eq!(
        forecast(&wear, &rated(), first).per_day_full,
        0.0,
        "angebrochener Tag"
    );
    assert_eq!(
        forecast(&wear, &rated(), today).per_day_full,
        0.0,
        "Tag des Zählbeginns"
    );

    let (wear, today) = worn(3, 6, 0);
    assert_eq!(forecast(&wear, &rated(), today).per_day_full, 6.0);
    let later = today.checked_add(jiff::Span::new().days(4)).unwrap();
    assert_eq!(
        forecast(&wear, &rated(), later).per_day_full,
        2.0,
        "12 in 6 Tagen"
    );
}

#[test]
fn json_forms_of_the_api() {
    let show = |v| serde_json::from_value::<Override>(v).unwrap().show;
    assert_eq!(
        show(json!({"show": {"hold": true}})),
        OverrideShow::Hold { hold: true }
    );
    assert_eq!(
        show(json!({"show": {"type": "photo", "name": "a.jpg"}, "until": null})),
        OverrideShow::Show(Show::Photo {
            name: "a.jpg".into()
        })
    );
    let page = |v| serde_json::from_value::<PageRef>(v).unwrap();
    assert_eq!(page(json!("plan_at")), PageRef::PlanAt);
    assert_eq!(page(json!({"design": "x"})), PageRef::Design("x".into()));
    assert_eq!(
        serde_json::to_value(Reason::Weekly { entry: "e".into() }).unwrap(),
        json!({"kind": "weekly", "entry": "e"})
    );
    assert_eq!(
        SourceKey::weather(52.37591, 9.7),
        Some(SourceKey::Weather {
            lat: "52.3759".into(),
            lon: "9.7000".into()
        })
    );
}

#[test]
fn reply_reaches_waiting_and_async_receivers() {
    let (tx, rx) = Reply::channel();
    let t = std::thread::spawn(move || tx.send(5));
    assert_eq!(rx.wait(Duration::from_secs(10)), Some(5));
    t.join().unwrap();

    let (tx, rx) = Reply::<u8>::channel();
    assert!(!tx.is_abandoned());
    drop(rx);
    assert!(tx.is_abandoned());

    let (tx, rx) = Reply::<u8>::channel();
    drop(tx);
    assert_eq!(
        rx.wait(Duration::from_secs(10)),
        None,
        "verworfen, nicht abgelaufen"
    );

    struct Flag(std::sync::atomic::AtomicBool);
    impl std::task::Wake for Flag {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let flag = std::sync::Arc::new(Flag(false.into()));
    let waker = flag.clone().into();
    let mut cx = std::task::Context::from_waker(&waker);
    let (tx, rx) = Reply::channel();
    let mut rx = std::pin::pin!(rx);
    assert!(rx.as_mut().poll(&mut cx).is_pending());
    tx.send(9);
    assert!(flag.0.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(rx.as_mut().poll(&mut cx), std::task::Poll::Ready(Some(9)));
}

#[test]
fn only_the_color_panel_has_no_live_areas() {
    let live = |mode| PanelProfile::new(mode).live;
    assert_eq!(
        [
            live(PanelMode::Mono),
            live(PanelMode::Gray4),
            live(PanelMode::Color6)
        ],
        [true, true, false]
    );
}

#[test]
fn fakes_behave() {
    let clock = FakeClock::at("2027-03-28T00:30[Europe/Berlin]");
    clock.advance(Duration::from_secs(3600 * 2));
    assert_eq!(clock.now().to_string(), "2027-03-28T01:30:00Z");
    clock.jump_to("2030-01-01T00:00:00Z".parse().unwrap());
    assert_eq!(clock.mono(), Duration::from_secs(7200));

    let engine = FakeEngine::new();
    let request = RenderRequest {
        page: PageRef::PlanAt,
        at: None,
        mode: Some(PanelMode::Gray4),
        client_id: "a".into(),
        wait_sources: false,
    };
    let (tx, rx) = Reply::channel();
    engine.render(request.clone(), tx);
    let reply = rx.wait(Duration::from_secs(10)).unwrap();
    assert_eq!(
        (reply.frame.mode, reply.resolved.is_some()),
        (PanelMode::Gray4, true)
    );
    engine.drop_renders(true);
    let (tx, rx) = Reply::channel();
    engine.render(request, tx);
    assert!(rx.wait(Duration::from_secs(10)).is_none());
    assert_eq!(engine.renders().len(), 2);
}

#[test]
fn gray_preview_uses_the_measured_levels() {
    let frame = Frame { width: 4, height: 1, mode: PanelMode::Gray4, pixels: vec![0, 1, 2, 3] };
    for (look, want) in [(Look::Panel, [0, 75, 188, 255]), (Look::Nominal, [0, 85, 170, 255])] {
        let png = frame.to_png(look);
        let seen: Vec<u8> =
            decode_image(&png).unwrap().rgb.chunks(3).map(|p| p[0]).collect();
        assert_eq!(seen, want, "{look:?}");
        assert_eq!(Frame::from_png(&png).as_ref(), Some(&frame));
    }
}
