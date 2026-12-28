//! Prüft fertige Bilder: Was darf sich wann wo ändern, was ist zu sehen.

mod common;

use std::sync::Arc;

use common::*;
use eink_core::testing::MapCatalog;
use eink_core::*;
use jiff::{Timestamp, ToSpan};
use serde_json::{json, Value};

const MODES: [PanelMode; 3] = [PanelMode::Mono, PanelMode::Gray4, PanelMode::Color6];

fn white(mode: PanelMode) -> u8 {
    if mode == PanelMode::Gray4 {
        3
    } else {
        1
    }
}

/// Bemalte Fläche (x0, y0, x1, y1), Enden ausgeschlossen.
fn ink(f: &Frame) -> Option<(u32, u32, u32, u32)> {
    let paper = white(f.mode);
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for (i, &p) in f.pixels.iter().enumerate() {
        if p != paper {
            let (x, y) = (i as u32 % f.width, i as u32 / f.width);
            let o = b.unwrap_or((x, y, x + 1, y + 1));
            b = Some((o.0.min(x), o.1.min(y), o.2.max(x + 1), o.3.max(y + 1)));
        }
    }
    b
}

fn one(scene: &Scene, kind: &str, b: [f64; 4], p: Value) -> Rendered {
    scene.render(&page(vec![el(kind, b, p)]))
}

fn mono() -> Scene {
    Scene::new(PanelMode::Mono)
}

fn when(t: &str) -> Timestamp {
    zoned(t).timestamp()
}

// Schrift

#[test]
fn descenders_survive_a_low_box() {
    let s = mono();
    let free = one(&s, "text", [10.0, 100.0, 300.0, 60.0], json!({"text": "Tag gjpqy", "fontSize": 24}));
    let low = one(&s, "text", [10.0, 100.0, 300.0, 28.0], json!({"text": "Tag gjpqy", "fontSize": 24}));
    assert_eq!(low.boxes[0].state, BoxState::Ok);
    assert_eq!(low.boxes[0].font_size, Some(24));
    let (a, b) = (ink(&free.frame).unwrap(), ink(&low.frame).unwrap());
    assert_eq!((a.2 - a.0, a.3 - a.1), (b.2 - b.0, b.3 - b.1), "nichts abgeschnitten");
    assert!(b.3 <= 128, "innerhalb der Box: {b:?}");
}

#[test]
fn shrink_ellipsis_and_grow() {
    let s = mono();
    let long = "Ein ziemlich langer Satz, der in diese kleine Box in dieser Größe nicht passt.";
    let b = [10.0, 10.0, 240.0, 60.0];
    let shrunk = one(&s, "text", b, json!({"text": long, "fontSize": 30}));
    assert_eq!(shrunk.boxes[0].state, BoxState::Shrunk);
    let i = ink(&shrunk.frame).unwrap();
    assert!(i.0 >= 10 && i.1 >= 10 && i.2 <= 250 && i.3 <= 70, "{i:?}");

    let cut = one(&s, "text", b, json!({"text": long, "fontSize": 24, "fit": "ellipsis"}));
    assert_eq!((cut.boxes[0].state, cut.boxes[0].font_size), (BoxState::Truncated, Some(24)));
    assert!(ink(&cut.frame).unwrap().3 <= 70);

    let grown = one(&s, "text", b, json!({"text": long, "fontSize": 24, "fit": "grow"}));
    assert_eq!((grown.boxes[0].state, grown.boxes[0].font_size), (BoxState::Grown, Some(24)));
    let g = &grown.boxes[0];
    assert!(g.h > 60 && ink(&grown.frame).unwrap().3 <= (g.y + g.h) as u32);
}

#[test]
fn a_word_wider_than_the_box_is_split() {
    let p = json!({"text": "Donaudampfschifffahrtsgesellschaft", "fontSize": 24, "minFontSize": 24});
    let r = one(&mono(), "text", [100.0, 10.0, 120.0, 200.0], p);
    let i = ink(&r.frame).unwrap();
    assert!(i.0 >= 99 && i.2 <= 221 && i.3 > 80, "{i:?}");
}

#[test]
fn unknown_characters_leave_no_box() {
    let s = mono();
    let b = [10.0, 10.0, 300.0, 40.0];
    let a = one(&s, "text", b, json!({"text": "Hallo🦕"}));
    let c = one(&s, "text", b, json!({"text": "Hallo"}));
    assert_eq!(a.frame.hash(), c.frame.hash());
    let nothing = one(&s, "text", b, json!({"text": "🦕"}));
    assert_eq!(ink(&nothing.frame), None);
    // Ein Schriftzeichen dagegen fehlt nie, ohne dass man es sieht.
    let sign = one(&s, "text", b, json!({"text": "漢"}));
    assert!(ink(&sign.frame).is_some());
    // Zerlegte Umlaute vom Mac sehen aus wie zusammengesetzte.
    let split = one(&s, "text", b, json!({"text": "Gru\u{308}n"}));
    let whole = one(&s, "text", b, json!({"text": "Grün"}));
    assert_eq!(split.frame.hash(), whole.frame.hash());
}

#[test]
fn quarter_turns_only_move_pixels() {
    let s = mono();
    let e = || el("text", [400.0, 240.0, 200.0, 40.0], json!({"text": "gjpqy Ärger", "fontSize": 24}));
    let count = |f: &Frame| f.pixels.iter().filter(|&&p| p == 0).count();
    let plain = count(&s.render(&page(vec![e()])).frame);
    for d in [90.0, 180.0, 270.0] {
        assert_eq!(count(&s.render(&page(vec![turned(e(), d)])).frame), plain, "{d} Grad");
    }
}

// Tickende Elemente

fn clock_pages() -> Vec<(&'static str, Page)> {
    let photo = || el("image", [0.0, 0.0, 800.0, 480.0], json!({"image": "see.png", "resizeMode": "cover"}));
    let gray = || el("shape", [0.0, 0.0, 800.0, 480.0], json!({"fill": "#999999"}));
    let clock = |b, layout: &str, size: i32, color: &str| {
        el("widget_clock", b, json!({"layout": layout, "fontSize": size, "color": color,
            "tickMinutes": 1, "textAlign": "center",
            "customTemplate": "%WEEKDAY% %hh%:%MM% %AMPM%"}))
    };
    let timer = |b, layout: &str| {
        el("widget_timer", b, json!({"layout": layout, "targetDate": "2027-01-03T17:30",
            "label": "Skiurlaub", "tickMinutes": 1, "fontSize": 30}))
    };
    vec![
        ("weiß", page(vec![clock([101.0, 50.0, 285.0, 75.0], "digital_large", 48, "#000000")])),
        ("foto", page(vec![photo(), clock([101.0, 50.0, 285.0, 75.0], "digital_large", 48, "#000000")])),
        ("foto, hell", page(vec![photo(), clock([5.0, 300.0, 333.0, 91.0], "digital_with_date", 60, "#FFFFFF")])),
        ("muster", page(vec![gray(), clock([100.0, 50.0, 300.0, 80.0], "custom", 30, "#000000")])),
        ("zu klein", page(vec![photo(), clock([103.0, 53.0, 40.0, 12.0], "digital_large", 48, "#000000")])),
        ("gedreht", page(vec![photo(), turned(clock([300.0, 50.0, 200.0, 60.0], "digital_large", 48, "#000000"), 90.0)])),
        ("schräg", page(vec![photo(), turned(clock([300.0, 50.0, 200.0, 60.0], "digital_large", 48, "#000000"), 20.0)])),
        ("countdown", page(vec![photo(), timer([20.0, 20.0, 400.0, 50.0], "countdown_large"), timer([20.0, 100.0, 400.0, 90.0], "label_above")])),
        ("text darüber", page(vec![
            photo(),
            clock([100.0, 50.0, 300.0, 80.0], "digital_large", 48, "#000000"),
            el("text", [90.0, 100.0, 300.0, 40.0], json!({"text": "Grau darüber", "color": "#777777"})),
        ])),
    ]
}

#[test]
fn a_minute_changes_only_live_pixels() {
    for mode in MODES {
        for upside_down in [false, true] {
            if upside_down && mode != PanelMode::Mono {
                continue;
            }
            for (name, page) in clock_pages() {
                let mut s = Scene::new(mode);
                s.panel.live = true;
                s.panel.rotate180 = upside_down;
                s.media = media();
                for start in ["2026-12-25T14:05", "2026-12-25T09:59", "2026-12-25T19:19"] {
                    s.at = zoned(&format!("{start}[Europe/Berlin]"));
                    let a = s.render(&page);
                    s.at = s.at.checked_add(1.minute()).unwrap();
                    let b = s.render(&page);
                    let what = format!("{name}, {mode:?}, {start}");
                    assert!(!a.live.is_empty(), "{what}: keine Fläche");
                    assert_eq!(a.live, b.live, "{what}");
                    assert_ne!(a.frame.hash(), b.frame.hash(), "{what}: Uhr steht");
                    for r in a.frame.diff(&b.frame) {
                        assert!(a.live.iter().any(|l| l.contains(&r)), "{what}: {r:?} {:?}", a.live);
                    }
                    let mut inside = vec![false; a.frame.pixels.len()];
                    for l in &a.live {
                        assert_eq!((l.x % 8, l.w % 8), (0, 0), "{what}");
                        for y in l.y..l.y + l.h {
                            for x in l.x..l.x + l.w {
                                inside[(y * 800 + x) as usize] = true;
                            }
                        }
                    }
                    for f in [&a.frame, &b.frame] {
                        for (p, &live) in f.pixels.iter().zip(&inside) {
                            assert!(!live || *p == 0 || *p == white(mode), "{what}: Stufe {p}");
                        }
                    }
                    for (i, (x, y)) in a.frame.pixels.iter().zip(&b.frame.pixels).enumerate() {
                        assert!(x == y || inside[i], "{what}: Pixel {i} außerhalb");
                    }
                }
            }
        }
    }
}

#[test]
fn a_clock_keeps_the_frame_around_it() {
    let s = mono();
    let frame = || el("shape", [68.0, 5.0, 351.0, 68.0], json!({"fill": "#FFFFFF", "stroke": "#000000", "strokeWidth": 1}));
    let clock = el("widget_clock", [101.0, 7.0, 285.0, 75.0], json!({"textAlign": "center"}));
    let with = s.render(&page(vec![frame(), clock]));
    let alone = s.render(&page(vec![frame()]));
    for x in 68..419 {
        let at = 73 * 800 + x;
        assert_eq!(with.frame.pixels[at], alone.frame.pixels[at], "Linie bei {x}");
    }
}

#[test]
fn ticks_wake_at_full_steps() {
    let mut s = mono();
    let p = |every: i32| json!({"tickMinutes": every});
    let b = [10.0, 10.0, 300.0, 60.0];
    for (every, next) in [(1, "14:06"), (5, "14:10"), (10, "14:10")] {
        let v = one(&s, "widget_clock", b, p(every)).valid_until.unwrap();
        let next = when(&format!("2026-12-25T{next}[Europe/Berlin]"));
        assert_eq!((v.at, v.weight), (next, Weight::Tick), "Takt {every}");
    }
    let still = one(&s, "widget_clock", b, p(0));
    assert!(still.live.is_empty());
    assert_eq!(still.valid_until.unwrap().weight, Weight::Content);
    s.at = zoned("2026-12-25T23:57:00[Europe/Berlin]");
    let v = one(&s, "widget_clock", b, p(5)).valid_until.unwrap();
    assert_eq!((v.at, v.weight), (when("2026-12-26T00:00[Europe/Berlin]"), Weight::Content));
}

#[test]
fn quiet_time_and_slow_panels_show_the_date() {
    let b = [10.0, 10.0, 400.0, 60.0];
    let clock = json!({"layout": "digital_large"});
    let countdown = json!({"targetDate": "2027-01-03T17:30", "label": "Ski"});
    let days = json!({"targetDate": "2027-01-03T17:30", "label": "Ski", "layout": "days_only"});
    for mode in MODES {
        let mut s = Scene::new(mode);
        s.panel.live = false;
        let r = one(&s, "widget_clock", b, clock.clone());
        let date = one(&s, "widget_clock", b, json!({"layout": "custom", "customTemplate": "%dd%.%mm%."}));
        assert_eq!(r.frame.hash(), date.frame.hash(), "{mode:?}: Datum statt Uhrzeit");
        assert!(r.live.is_empty() && r.valid_until.unwrap().weight == Weight::Content);
        let r = one(&s, "widget_timer", b, countdown.clone());
        assert_eq!(r.frame.hash(), one(&s, "widget_timer", b, days.clone()).frame.hash());
        assert!(r.live.is_empty() && r.valid_until.unwrap().weight == Weight::Content);
    }
    let mut s = mono();
    s.quiet = true;
    let r = one(&s, "widget_clock", b, clock);
    assert!(r.live.is_empty() && ink(&r.frame).is_some());
    let hidden = one(&s, "widget_clock", b, json!({"whenQuiet": "hide"}));
    assert_eq!((ink(&hidden.frame), hidden.boxes[0].state), (None, BoxState::Hidden));
    assert_eq!(ink(&one(&s, "widget_timer", b, countdown).frame), None);
}

#[test]
fn seconds_never_show() {
    let s = mono();
    let b = [10.0, 10.0, 400.0, 60.0];
    let plain = one(&s, "widget_clock", b, json!({})).frame.hash();
    for p in [
        json!({"layout": "digital_with_seconds"}),
        json!({"layout": "custom", "customTemplate": "%HH%:%MM%:%SS%"}),
        json!({"format": "HH:mm:ss"}),
    ] {
        assert_eq!(one(&s, "widget_clock", b, p.clone()).frame.hash(), plain, "{p}");
    }
    let old = one(&s, "widget_clock", b, json!({"format": "DD.MM.YYYY HH:mm"}));
    let new = one(&s, "widget_clock", b, json!({"layout": "custom",
        "customTemplate": "%dd%.%mm%.%yyyy% %HH%:%MM%"}));
    assert_eq!(old.frame.hash(), new.frame.hash());
}

#[test]
fn without_a_clock_nothing_dated_is_drawn() {
    let mut s = mono();
    s.clock_ok = false;
    for kind in ["widget_clock", "widget_timer", "widget_calendar", "widget_progress", "widget_holidays"] {
        let r = one(&s, kind, [10.0, 10.0, 400.0, 100.0],
            json!({"icalUrl": CALENDAR, "targetDate": "2027-03-01"}));
        assert_eq!((ink(&r.frame), r.valid_until), (None, None), "{kind}");
    }
}

// Inhalte

#[test]
fn countdowns_heal_themselves() {
    let s = mono();
    let b = [10.0, 10.0, 500.0, 60.0];
    let past = json!({"targetDate": "2026-09-06T12:00:00", "finishedText": "Time's up!", "label": "Urlaub"});
    let r = one(&s, "widget_timer", b, past);
    assert_eq!((ink(&r.frame), r.boxes[0].state), (None, BoxState::Hidden));
    let r = one(&s, "widget_timer", b, json!({"targetDate": "2026-09-06", "finishedText": "Geschafft"}));
    assert!(ink(&r.frame).is_some());

    let shown = |p: Value| one(&s, "widget_timer", b, p).frame.hash();
    let fixed = |date: &str, label: &str| {
        shown(json!({"targetDate": date, "label": label, "layout": "days_only"}))
    };
    let target = |t: Value, label: &str| {
        shown(json!({"target": t, "label": label, "layout": "days_only"}))
    };
    assert_eq!(target(json!({"kind": "yearly", "date": "12-24"}), "Fest"), fixed("2027-12-24", "Fest"));
    assert_eq!(
        target(json!({"kind": "list", "items": [
            {"title": "Vorbei", "date": "2026-07-15"},
            {"title": "Weihnachten", "date": "12-24", "yearly": true},
            {"title": "Ostern", "date": "2027-03-28"}]}), ""),
        fixed("28.03.2027", "Ostern"),
    );
    assert_eq!(
        target(json!({"kind": "calendar", "icalUrl": CALENDAR, "match": "urlaub"}), ""),
        fixed("2027-01-03", "Skiurlaub"),
    );
    let none = one(&s, "widget_timer", b, json!({"target": {"kind": "calendar", "icalUrl": CALENDAR, "match": "Mond"}}));
    assert_eq!(ink(&none.frame), None);
    let bad = one(&s, "widget_timer", b, json!({"targetDate": "bald"}));
    assert_eq!(bad.boxes[0].state, BoxState::Failed);
}

#[test]
fn countdown_day_switches_to_today() {
    let mut s = mono();
    let b = [10.0, 10.0, 500.0, 60.0];
    let p = json!({"targetDate": "2026-12-25T14:06", "label": "Fest", "tickMinutes": 1});
    let r = one(&s, "widget_timer", b, p.clone());
    assert_eq!(r.valid_until.unwrap(), Validity {
        at: when("2026-12-25T14:06[Europe/Berlin]"),
        weight: Weight::Content,
    });
    s.at = zoned("2026-12-25T18:00[Europe/Berlin]");
    let today = one(&s, "widget_timer", b, p.clone());
    assert!(today.live.is_empty() && ink(&today.frame).is_some());
    s.at = zoned("2026-12-26T00:00[Europe/Berlin]");
    assert_eq!(ink(&one(&s, "widget_timer", b, p).frame), None);
}

/// Dasselbe Element mit festem Text.
fn literal(s: &Scene, b: [f64; 4], t: &str, size: u32) -> FrameHash {
    one(s, "widget_timer", b, json!({"targetDate": "2099-01-01", "layout": "custom",
        "customTemplate": t, "fontSize": size})).frame.hash()
}

#[test]
fn counts_since_a_day() {
    let mut s = mono();
    let b = [10.0, 10.0, 700.0, 80.0];
    let since = |date: &str, unit: &str, more: Value| {
        let mut p = json!({"target": {"kind": "since", "date": date, "unit": unit}, "layout": "custom",
            "customTemplate": "Seit %since% %label%", "label": "zusammen", "fontSize": 30});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let words = |s: &Scene, t: &str| literal(s, b, t, 30);
    let mut shows = |at: &str, p: &Value, want: &str| {
        s.at = zoned(&format!("{at}[Europe/Berlin]"));
        let r = one(&s, "widget_timer", b, p.clone());
        assert_eq!(r.frame.hash(), words(&s, want), "{at}: {want}");
        assert!(r.live.is_empty(), "tickt nicht");
        r.valid_until.map(|v| (v.at, v.weight))
    };
    let next = |t: &str| Some((when(&format!("{t}[Europe/Berlin]")), Weight::Content));

    // Sommerzeit: Der Wechsel bleibt um Mitternacht, jeder Tag zählt einmal.
    let days = since("2026-03-27", "days", json!({}));
    assert_eq!(shows("2026-03-28T23:59", &days, "Seit 1\u{a0}Tag zusammen"), next("2026-03-29T00:00"));
    assert_eq!(shows("2026-03-29T12:00", &days, "Seit 2\u{a0}Tagen zusammen"), next("2026-03-30T00:00"));
    assert_eq!(shows("2026-10-25T02:30", &days, "Seit 212\u{a0}Tagen zusammen"), next("2026-10-26T00:00"));
    // Monate und Jahre ändern sich nur, wenn einer voll ist.
    let months = since("2024-02-29", "years", json!({}));
    assert_eq!(shows("2026-03-28T08:00", &months, "Seit 2\u{a0}Jahren zusammen"), next("2027-02-28T00:00"));
    let full = since("2024-02-29", "full", json!({}));
    assert_eq!(shows("2026-04-01T08:00", &full, "Seit 2\u{a0}Jahren, 1\u{a0}Monat, 3\u{a0}Tagen zusammen"), next("2026-04-02T00:00"));

    // Ziffern, eigene Formate und Reste eines Countdowns.
    let own = |t: &str| since("2023-01-01", "days", json!({"customTemplate": t}));
    shows("2026-04-19T08:00", &own("%digit_5%%digit_4%%digit_3%%digit_2%%digit_1%"), "01204");
    shows("2026-04-19T08:00", &own("%years% Jahre und %months_left% Monate, seit %start%"), "3 Jahre und 3 Monate, seit 01.01.2023");
    shows("2024-02-02T08:00", &own("%years% Jahre, %months_left% Monate, %days_left% Tagen"), "1 Jahr, 1 Monat, 1 Tag");
    shows("2026-04-19T08:00", &own("%days% Tage %hours%:%minutes%"), "Seit 1204\u{a0}Tagen zusammen");
}

#[test]
fn counting_starts_rounds_and_looks_ahead() {
    let mut s = mono();
    let b = [10.0, 10.0, 700.0, 160.0];
    let day = |s: &mut Scene, at: &str, more: Value| {
        s.at = zoned(&format!("{at}T09:00[Europe/Berlin]"));
        let mut p = json!({"target": {"kind": "since", "date": "2026-05-10"}, "layout": "days_only", "fontSize": 40});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        one(s, "widget_timer", b, p)
    };
    let plain = |s: &Scene, t: &str| literal(s, b, t, 40);
    for (at, want) in [
        ("2026-04-28", "In 12\u{a0}Tagen"), ("2026-05-09", "Morgen"), ("2026-05-10", "Erster Tag"),
        ("2026-05-11", "1\u{a0}Tag"), ("2026-08-18", "100\u{a0}Tage"),
    ] {
        assert_eq!(day(&mut s, at, json!({})).frame.hash(), plain(&s, want), "{at}");
    }
    let round = json!({"milestones": true});
    assert_eq!(day(&mut s, "2026-08-18", round.clone()).frame.hash(), plain(&s, "100\u{a0}Tage!"));
    assert_eq!(day(&mut s, "2027-05-10", round.clone()).frame.hash(), plain(&s, "1\u{a0}Jahr!"));
    assert_eq!(day(&mut s, "2026-08-19", round).frame.hash(), plain(&s, "101\u{a0}Tage"));
    // Mit Beschriftung: Der eigene Satz ersetzt sie für diesen einen Tag.
    let party = json!({"milestones": true, "milestoneText": "Kuchen!", "label": "zusammen"});
    let a = day(&mut s, "2026-08-18", party.clone());
    let other = day(&mut s, "2026-08-18", json!({"milestones": true, "label": "zusammen"}));
    assert_ne!(a.frame.hash(), other.frame.hash());
    assert_eq!(a.valid_until.unwrap().at, when("2026-08-19T00:00[Europe/Berlin]"));

    // Strichliste: ein Strich mehr je Jahr, sonst nur Wörter.
    let tally = |s: &mut Scene, at: &str| day(s, at, json!({"layout": "tally",
        "target": {"kind": "since", "date": "2020-06-01", "unit": "years"}}));
    let wide = |r: &Rendered| { let i = ink(&r.frame).unwrap(); i.2 - i.0 };
    let (four, five, six) = (tally(&mut s, "2025-05-31"), tally(&mut s, "2025-06-01"), tally(&mut s, "2026-06-01"));
    assert!(wide(&four) < wide(&five) && wide(&five) < wide(&six));
    assert_eq!(four.valid_until.unwrap().at, when("2025-06-01T00:00[Europe/Berlin]"));

    // Kaputte Angaben zeigen nichts und stürzen nicht ab.
    for bad in ["", "bald", "2026-13-40", "05-10"] {
        let r = day(&mut s, "2026-08-18", json!({"target": {"kind": "since", "date": bad}}));
        assert_eq!((ink(&r.frame), r.boxes[0].state), (None, BoxState::Failed), "{bad}");
    }
    for far in ["0001-01-01", "9999-12-31"] {
        assert!(ink(&day(&mut s, "2026-08-18", json!({"target": {"kind": "since", "date": far, "unit": "full"}})).frame).is_some());
    }
}

#[test]
fn calendar_ends_and_empties() {
    let mut s = mono();
    let b = [10.0, 10.0, 500.0, 300.0];
    let p = json!({"icalUrl": CALENDAR, "daysAhead": 30, "maxEvents": 20});
    let r = one(&s, "widget_calendar", b, p.clone());
    // Der laufende Spaziergang endet zuerst.
    assert_eq!(r.valid_until.unwrap().at, when("2026-12-25T15:00[Europe/Berlin]"));
    assert_eq!(r.used, [SourceKey::Calendar { url: CALENDAR.into() }]);
    let webcal = json!({"icalUrl": CALENDAR.replace("https://", "webcal://"), "daysAhead": 30, "maxEvents": 20});
    assert_eq!(one(&s, "widget_calendar", b, webcal).frame.hash(), r.frame.hash());

    s.at = zoned("2026-12-28T10:00[Europe/Berlin]");
    s.sources = s.sources.clone().with(
        SourceKey::Calendar { url: CALENDAR.into() },
        SourceData::Calendar(Vec::new()),
        when("2026-12-28T09:00[Europe/Berlin]"),
    );
    let r = one(&s, "widget_calendar", b, p);
    assert_eq!((ink(&r.frame), r.boxes[0].state), (None, BoxState::Hidden));
    let r = one(&s, "widget_calendar", b, json!({"icalUrl": CALENDAR, "whenEmpty": "text", "emptyText": "Nichts vor"}));
    assert!(ink(&r.frame).is_some());
}

/// Kennung, Titel, Stunde.
type Short<'a> = (&'a str, &'a str, i8);

/// Kalender für die Mischung: Adresse und Termine.
fn mixed(feeds: &[(&str, &[Short])]) -> Scene {
    let mut s = mono();
    for (url, events) in feeds {
        let events = events.iter().map(|(uid, title, h)| {
            let start = when(&format!("2026-12-26T{h:02}:00[Europe/Berlin]"));
            Event { uid: uid.to_string(), title: title.to_string(), location: String::new(),
                when: EventTime::Timed { start, end: start + jiff::SignedDuration::from_hours(1) } }
        });
        let key = SourceKey::Calendar { url: url.to_string() };
        s.sources = s.sources.clone().with(key, SourceData::Calendar(events.collect()), s.at.timestamp());
    }
    s
}

fn words(s: &Scene, kind: &str, p: Value) -> String {
    let page = page(vec![]);
    let input = RenderInput { lang: eink_core::Lang::De,
        page: &page, at: &s.at, clock_ok: true, quiet: false, seconds: None, panel: &s.panel, sources: &s.sources, media: &s.media,
    };
    eink_render::widget_text(kind, p.as_object().unwrap(), &input).unwrap()
}

#[test]
fn several_calendars_become_one_list() {
    let (a, b) = ("https://a.invalid/a.ics", "https://b.invalid/b.ics");
    let s = mixed(&[
        (a, &[("1", "Zahnarzt", 9), ("2", "Elternabend", 19), ("3", "Kino", 20), ("3b", "Kino", 20)]),
        (b, &[("9", "Judo", 17), ("2", "Klasse 3a", 19), ("8", " kino ", 20), ("7", "Zahnarzt", 11)]),
    ]);
    let both = json!({"icalUrl": a, "maxEvents": 20, "calendars": [{"name": "Mama", "mark": "M"}, {"icalUrl": b, "name": "Kinder", "mark": "Kids"}]});
    let lines = words(&s, "widget_calendar", both.clone()).replace('\u{a0}', " ");
    let lines: Vec<_> = lines.lines().map(|l| l.trim().trim_start_matches("Morgen").trim()).collect();
    assert_eq!(lines, ["09:00  M  Zahnarzt", "11:00  Kid  Zahnarzt", "17:00  Kid  Judo", "19:00  M Kid  Elternabend", "20:00  M Kid  Kino", "20:00  M  Kino"]);

    // Ein Kalender sieht aus wie früher, ob mit Namen oder doppelt eingetragen.
    let area = [10.0, 10.0, 500.0, 300.0];
    let old = one(&s, "widget_calendar", area, json!({"icalUrl": a})).frame.hash();
    for list in [json!([]), json!([{"name": "Mama", "mark": "M"}]), json!([{"mark": "M"}, {"icalUrl": a, "mark": "X"}, {"icalUrl": " "}, 7])] {
        assert_eq!(one(&s, "widget_calendar", area, json!({"icalUrl": a, "calendars": list})).frame.hash(), old, "{list}");
    }
    // Der Countdown bleibt bei seinem einen Kalender.
    let count = json!({"target": {"kind": "calendar", "icalUrl": a, "match": "Judo", "calendars": both["calendars"]}});
    let r = one(&s, "widget_timer", area, count);
    assert_eq!(r.used, [SourceKey::Calendar { url: a.into() }]);
    // Mehr als fünf nie.
    let many: Vec<_> = (0..9).map(|i| json!({"icalUrl": format!("https://a.invalid/{i}")})).collect();
    assert_eq!(one(&s, "widget_calendar", area, json!({"calendars": many})).used.len(), 5);
    let custom = json!({"icalUrl": a, "calendars": both["calendars"], "layout": "custom", "customTemplate": "%next_event% %event_count%"});
    assert_eq!(words(&s, "widget_calendar", custom), "M Zahnarzt 6");
}

#[test]
fn one_missing_calendar_leaves_the_others() {
    let (a, b) = ("https://a.invalid/a.ics", "https://b.invalid/b.ics");
    let (area, key) = ([10.0, 10.0, 500.0, 300.0], |u: &str| SourceKey::Calendar { url: u.into() });
    let p = json!({"icalUrl": a, "calendars": [{"mark": "A"}, {"icalUrl": b, "name": "Verein", "mark": "V"}], "whenEmpty": "text", "emptyText": "Nichts vor"});
    let events: &[Short] = &[("1", "Zahnarzt", 9)];
    for (there, gone) in [(a, b), (b, a)] {
        let mut s = mixed(&[(there, events)]);
        let state = |s: &Scene| one(s, "widget_calendar", area, p.clone()).boxes[0].state;
        // Noch unterwegs: kein Hinweis, der gleich wieder verschwindet.
        assert_eq!(state(&s), BoxState::Loading);
        let text = words(&s, "widget_calendar", p.clone());
        assert!(text.contains("Zahnarzt") && !text.contains("fehlt"), "{text}");
        s.sources = s.sources.clone().with(key(gone), SourceData::None, s.at.timestamp());
        assert_eq!(state(&s), BoxState::Failed);
        let text = words(&s, "widget_calendar", p.clone());
        assert!(text.contains("Zahnarzt") && text.contains(if gone == b { "Verein fehlt gerade" } else { "A fehlt gerade" }), "{text}");
        s.sources = s.sources.clone().with(key(there), SourceData::None, s.at.timestamp());
        assert_eq!(state(&s), BoxState::Failed);
        assert_eq!(words(&s, "widget_calendar", p.clone()), "");
        assert!(ink(&one(&s, "widget_calendar", area, p.clone()).frame).is_some(), "der Ersatztext");
    }
}

#[test]
fn too_many_events_are_counted() {
    let s = mono();
    let r = one(&s, "widget_calendar", [10.0, 10.0, 400.0, 70.0],
        json!({"icalUrl": CALENDAR, "fontSize": 20, "daysAhead": 30, "maxEvents": 20}));
    assert_eq!((r.boxes[0].state, r.boxes[0].font_size), (BoxState::Truncated, Some(15)));
    assert!(ink(&r.frame).unwrap().3 <= 80);
}

#[test]
fn old_and_failing_data() {
    let key = SourceKey::weather(52.52, 13.41).unwrap();
    let b = [10.0, 10.0, 400.0, 100.0];
    let state = |fetched: &str, failing: Option<&str>| {
        let mut s = mono();
        s.sources.0.insert(key.clone(), Arc::new(Fetched {
            data: SourceData::Weather(weather()),
            fetched_at: when(fetched),
            failing_since: failing.map(when),
            error: failing.map(|_| FetchError::Offline),
        }));
        let r = one(&s, "widget_weather", b, json!({}));
        (r.boxes[0].state, ink(&r.frame).map(|i| i.3))
    };
    let fresh = state("2026-12-25T13:00[Europe/Berlin]", None);
    assert_eq!(fresh.0, BoxState::Ok);
    let once = state("2026-12-25T13:00[Europe/Berlin]", Some("2026-12-25T14:04[Europe/Berlin]"));
    assert_eq!(once, fresh, "ein Fehler ist noch keine Meldung wert");
    let twice = state("2026-12-25T13:00[Europe/Berlin]", Some("2026-12-25T14:00[Europe/Berlin]"));
    assert!(twice.0 == BoxState::Stale && twice.1 > fresh.1, "Stand steht darunter");
    assert_eq!(state("2026-12-25T08:00[Europe/Berlin]", None), (BoxState::Stale, None));

    let mut s = mono();
    s.sources.0.clear();
    assert_eq!(one(&s, "widget_weather", b, json!({})).boxes[0].state, BoxState::Loading);
}

#[test]
fn every_kind_and_layout_draws_something() {
    let cases: [(&str, &[&str], Value); 11] = [
        ("widget_clock", &["digital_large", "digital_with_seconds", "digital_with_date", "date_only", "full", "custom"], json!({})),
        ("widget_weather", &["compact", "standard", "detailed", "minimal", "custom"], json!({"latitude": "52.52", "longitude": 13.41})),
        ("widget_forecast", &["vertical", "compact_row", "detailed_list", "custom"], json!({})),
        ("widget_calendar", &["list", "agenda", "compact", "detailed", "custom"], json!({"icalUrl": CALENDAR})),
        ("widget_news", &["headlines", "summary", "single", "custom"], json!({"feedUrl": NEWS})),
        ("widget_timer", &["countdown_large", "countdown_compact", "label_above", "days_only", "custom"], json!({"targetDate": "2027-02-01T10:00"})),
        ("widget_custom", &[""], json!({"url": JSON, "jsonPath": "heute.kwh.0"})),
        ("widget_system", &["vertical", "horizontal", "compact", "custom"], json!({})),
        ("widget_hass", &[""], json!({"entityId": "sensor.garten"})),
        ("widget_progress", &["bar_percent", "bar", "percent", "count", "full", "custom"], json!({})),
        ("widget_holidays", &["next_countdown", "next", "list", "custom"], json!({})),
    ];
    let catalog = MapCatalog::default();
    for mode in MODES {
        let s = Scene::new(mode);
        for (kind, layouts, p) in &cases {
            for layout in *layouts {
                let mut p = p.clone();
                p["layout"] = json!(layout);
                let page = page(vec![el(kind, [10.0, 10.0, 420.0, 200.0], p)]);
                let r = s.render(&page);
                assert_eq!(r.boxes[0].state, BoxState::Ok, "{kind} {layout}");
                let i = ink(&r.frame).unwrap_or_else(|| panic!("{kind} {layout} leer"));
                assert!(i.0 >= 10 && i.2 <= 430 && i.3 <= 210, "{kind} {layout}: {i:?}");
                assert_eq!(r.frame.hash(), s.render(&page).frame.hash(), "{kind} {layout}");
                assert_eq!(eink_render::sources_of(&page, &catalog), r.used, "{kind}");
            }
        }
    }
}

// Bilder

#[test]
fn text_changes_leave_photos_alone() {
    for mode in MODES {
        let mut s = Scene::new(mode);
        s.media = media();
        let with = |t: &str| s.render(&page(vec![
            el("image", [300.0, 0.0, 500.0, 480.0], json!({"image": "nacht.png"})),
            el("text", [10.0, 10.0, 280.0, 60.0], json!({"text": t})),
        ])).frame;
        for r in with("Eins").diff(&with("Zwei und drei")) {
            assert!(r.x + r.w <= 300, "{r:?}");
        }
    }
}

#[test]
fn dark_photos_become_visible() {
    let mut s = mono();
    s.media = media();
    let f = s.render(&Page::Photo("nacht.png".into())).frame;
    let light = f.pixels.iter().filter(|&&p| p == 1).count() * 100 / f.pixels.len();
    assert!((20..80).contains(&light), "{light} % weiß");
}

#[test]
fn focus_moves_the_crop() {
    // Links dunkel, rechts hell, doppelt so breit wie die Box.
    let rgb = (0..400 * 100).flat_map(|i| [if i % 400 < 200 { 0u8 } else { 255 }; 3]).collect();
    let mut s = mono();
    s.media.images.insert("halb".into(), Arc::new(Decoded { width: 400, height: 100, rgb, graphic: true }));
    let share = |s: &Scene| {
        let f = one(s, "image", [0.0, 0.0, 200.0, 100.0], json!({"image": "halb", "resizeMode": "cover"})).frame;
        (0..100 * 200).filter(|i| f.pixels[i / 200 * 800 + i % 200] == 0).count()
    };
    assert_eq!(share(&s), 10_000);
    for (x, dark) in [(0.0, 20_000), (1.0, 0)] {
        let extra = PhotoExtra { focus: Some(Focus { x, y: 0.5 }), ..Default::default() };
        s.media.extras.insert("halb".into(), extra);
        assert_eq!(share(&s), dark, "Fokus {x}");
    }
}

#[test]
fn albums_rotate_without_state() {
    let mut s = mono();
    s.media = media();
    let e = |y: f64| el("image", [0.0, y, 200.0, 200.0], json!({"image": "", "source":
        {"kind": "album", "album": "a", "everyMinutes": 60, "order": "shuffle"}}));
    let r = s.render(&page(vec![e(0.0)]));
    assert_eq!(r.valid_until.unwrap(), Validity {
        at: when("2026-12-25T15:00[Europe/Berlin]"),
        weight: Weight::Content,
    });
    let mut last = r.frame.hash();
    for _ in 0..12 {
        s.at = s.at.checked_add(1.hour()).unwrap();
        let next = s.render(&page(vec![e(0.0)])).frame.hash();
        assert_ne!(next, last, "nie zweimal dasselbe Foto hintereinander");
        last = next;
    }
    s.media = Media::default();
    assert_eq!(s.render(&page(vec![e(0.0)])).boxes[0].state, BoxState::Hidden);
    let missing = one(&s, "image", [0.0, 0.0, 9.0, 9.0], json!({"image": "weg.png"}));
    assert_eq!(missing.boxes[0].state, BoxState::MissingImage);
}

#[test]
fn six_colors_use_the_order_of_the_driver() {
    let s = Scene::new(PanelMode::Color6);
    let colors = ["#000000", "#FFFFFF", "#FFFF00", "#FF0000", "#0000FF", "#00FF00"];
    for (level, color) in colors.iter().enumerate() {
        let r = one(&s, "shape", [0.0, 0.0, 100.0, 100.0], json!({"fill": color}));
        assert_eq!(usize::from(r.frame.pixels[50 * 800 + 50]), level, "{color}");
    }
}

// Fläche und Vorschau

#[test]
fn png_carries_exactly_the_frame() {
    for mode in MODES {
        let mut s = Scene::new(mode);
        s.media = media();
        let f = s.render(&Page::Photo("see.png".into())).frame;
        for look in [Look::Panel, Look::Nominal] {
            assert_eq!(Frame::from_png(&f.to_png(look)).unwrap().hash(), f.hash());
        }
    }
}

#[test]
fn other_panel_sizes_scale_and_center() {
    let mut s = mono();
    (s.panel.width, s.panel.height) = (1600, 1200);
    let r = one(&s, "shape", [0.0, 0.0, 800.0, 480.0], json!({"fill": "#000000"}));
    assert_eq!(ink(&r.frame), Some((0, 120, 1600, 1080)));
    let b = &r.boxes[0];
    assert_eq!((b.x, b.y, b.w, b.h), (0, 120, 1600, 960));
    (s.panel.width, s.panel.height) = (400, 300);
    for page in [Page::Builtin, Page::Screen(Screen::Connected {
        url_ip: "http://10.0.0.7".into(), url_name: "http://rahmen.local".into(), start: None })]
    {
        assert!(ink(&s.render(&page).frame).is_some());
    }
}

#[test]
fn upside_down_is_the_same_picture_turned() {
    let mut s = mono();
    let p = page(vec![el("text", [10.0, 20.0, 200.0, 40.0], json!({"text": "Oben"}))]);
    let up = s.render(&p);
    s.panel.rotate180 = true;
    let down = s.render(&p);
    let mut turned = up.frame.pixels.clone();
    turned.reverse();
    assert_eq!(turned, down.frame.pixels);
    let b = &down.boxes[0];
    assert_eq!((b.x, b.y, b.w, b.h), (590, 420, 200, 40));
}

#[test]
fn strange_designs_do_not_break() {
    let s = Scene::new(PanelMode::Gray4);
    let odd = [
        el("text", [-500.0, -500.0, 1.0, 1.0], json!({"text": "weg", "fontSize": 9000})),
        el("text", [0.0, 0.0, 0.0, 0.0], json!({"text": "ä\n\n ß  \t", "fontSize": -3})),
        el("text", [790.0, 470.0, 500.0, 500.0], json!({"text": 42, "color": "quatsch"})),
        el("shape", [0.0, 0.0, -20.0, 9e9], json!({"strokeWidth": 1e9, "stroke": "#123"})),
        el("shape", [5.0, 5.0, 3.0, 3.0], json!({"rx": 1e6, "ry": -4, "strokeWidth": 9, "stroke": "#000"})),
        el("image", [0.0, 0.0, 1e7, 3.0], json!({"image": "see.png", "cropX": -5, "cropW": 0})),
        el("widget_forecast", [0.0, 0.0, 20.0, 10.0], json!({"days": 99, "latitude": 999})),
        el("widget_timer", [0.0, 0.0, 90.0, 10.0], json!({"target": {"kind": "yearly", "date": "13-77"}})),
        el("widget_timer", [0.0, 0.0, 90.0, 10.0], json!({"target": [], "format": "%%"})),
        el("widget_clock", [0.0, 0.0, 90.0, 10.0], json!({"timezone": "Mars/Krater", "layout": "?"})),
        el("widget_zukunft", [0.0, 0.0, 90.0, 10.0], json!({})),
    ];
    for e in odd {
        for degrees in [0.0, 33.0, 270.0] {
            s.render(&page(vec![turned(e.clone(), degrees)]));
        }
    }
    s.render(&page(Vec::new()));
}

// QR

/// Liest die Module eines QR-Codes zurück und vergleicht sie mit dem Inhalt.
fn assert_qr(f: &Frame, x: std::ops::Range<u32>, content: &str) {
    assert_qr_from(f, x, content, 4);
}

/// `least`: kleinste erlaubte Kantenlänge eines Moduls in Pixeln.
fn assert_qr_from(f: &Frame, x: std::ops::Range<u32>, content: &str, least: u32) {
    let dark = |x: u32, y: u32| f.pixels[(y * f.width + x) as usize] == 0;
    let code = qrcodegen::QrCode::encode_text(content, qrcodegen::QrCodeEcc::Medium).unwrap();
    let n = code.size() as u32;
    // Suchmuster oben links: 7 dunkle Module am Stück und darunter ein Rahmen.
    for y in 0..f.height {
        for x0 in x.clone() {
            if !dark(x0, y) || (x0 > 0 && dark(x0 - 1, y)) || (y > 0 && dark(x0, y - 1)) {
                continue;
            }
            let run = (x0..f.width).take_while(|&x| dark(x, y)).count() as u32;
            let k = run / 7;
            if !run.is_multiple_of(7) || k < least || x0 + n * k > f.width || y + n * k > f.height {
                continue;
            }
            let hit = (0..n * n).all(|i| {
                let (mx, my) = (i % n, i / n);
                dark(x0 + mx * k + k / 2, y + my * k + k / 2)
                    == code.get_module(mx as i32, my as i32)
            });
            if hit {
                // Vier helle Module Rand.
                let quiet = (0..n * k).all(|d| (1..=4 * k).all(|q| !dark(x0 - q, y + d)));
                assert!(quiet, "Rand fehlt");
                return;
            }
        }
    }
    panic!("QR-Code mit {content} nicht gefunden");
}

#[test]
fn setup_screens_carry_readable_codes() {
    for mode in MODES {
        let s = Scene::new(mode);
        for problem in [None, Some(Say::name("Das Passwort stimmt nicht."))] {
            let f = s.render(&Page::Screen(Screen::Hotspot {
                ssid: "Rahmen;7F".into(),
                password: "a:b\\c".into(),
                url: "http://10.42.0.1".into(),
                problem,
                own: false,
                code: None,
                both: false,
            })).frame;
            assert_qr(&f, 0..380, "WIFI:T:WPA;S:Rahmen\\;7F;P:a\\:b\\\\c;;");
        }
        let f = s.render(&Page::Screen(Screen::Connected {
            url_ip: "http://192.168.0.5".into(),
            url_name: "http://rahmen.local".into(), start: Some("Zq3vN8xKfT0aLwR5uYb7HsJd2EoCgM9iPnXl4QzV1kA".into()),
        })).frame;
        assert_qr(&f, 400..800, "http://192.168.0.5/login#start=Zq3vN8xKfT0aLwR5uYb7HsJd2EoCgM9iPnXl4QzV1kA");
    }
}

#[test]
fn the_own_hotspot_shows_readable_codes_even_with_the_longest_names() {
    let password = r#"Muster\Wort;mit,allen:Zeichen"und-noch-viel-mehr-Text-012345678"#;
    let ssid = "Küche; Flur, Büro: Rahmen Ä12";
    assert!(password.len() == 63 && ssid.len() == 32);
    let wifi = r#"WIFI:T:WPA;S:Küche\; Flur\, Büro\: Rahmen Ä12;P:Muster\\Wort\;mit\,allen\:Zeichen\"und-noch-viel-mehr-Text-012345678;;"#;
    for mode in MODES {
        let s = Scene::new(mode);
        let draw = |ssid: &str, password: &str, own, code: Option<&str>, problem: Option<&str>| {
            s.render(&Page::Screen(Screen::Hotspot {
                ssid: ssid.into(),
                password: password.into(),
                url: "http://10.42.0.1".into(),
                problem: problem.map(Say::name),
                own,
                both: false,
                code: code.map(Into::into),
            })).frame
        };
        for problem in [None, Some("Der neue Hotspot wurde nicht benutzt.")] {
            for code in [None, Some("482 193")] {
                let f = draw("Rahmen", "sonne-4821", true, code, problem);
                assert_qr(&f, 0..380, "WIFI:T:WPA;S:Rahmen;P:sonne-4821;;");
                if code.is_none() {
                    assert_qr(&f, 400..800, "http://10.42.0.1");
                }
                let f = draw(ssid, password, true, code, problem);
                assert_qr_from(&f, 0..380, wifi, 3);
                if code.is_none() {
                    assert_qr(&f, 400..800, "http://10.42.0.1");
                }
            }
        }
        let setup = draw("Rahmen", "sonne-4821", false, None, None).hash();
        let own = draw("Rahmen", "sonne-4821", true, None, None).hash();
        let code = |c| draw("Rahmen", "sonne-4821", true, Some(c), None).hash();
        assert!(setup != own && own != code("482 193") && code("482 193") != code("482 194"));
    }
}

#[test]
fn values_of_unknown_age_are_not_shown() {
    let mut s = mono();
    let b = [10.0, 10.0, 500.0, 200.0];
    let p = json!({"latitude": 52.52, "longitude": 13.41, "feedUrl": NEWS});
    let kinds = ["widget_weather", "widget_forecast", "widget_news"];
    for kind in kinds {
        assert!(ink(&one(&s, kind, b, p.clone()).frame).is_some(), "{kind}");
    }
    s.clock_ok = false;
    for kind in kinds {
        let r = one(&s, kind, b, p.clone());
        assert_eq!((ink(&r.frame), r.boxes[0].state), (None, BoxState::Stale), "{kind}");
    }
}

#[test]
fn a_pairing_code_fills_the_screen() {
    for mode in MODES {
        let r = Scene::new(mode).render(&Page::Screen(Screen::Notice {
            title: Say::name("4827 1935"),
            lines: Vec::new(),
            qr: None,
        }));
        let i = ink(&r.frame).unwrap();
        assert!(i.2 - i.0 > 600 && i.3 - i.1 > 90, "{i:?}");
    }
}

#[test]
fn builtin_page_lasts_a_day() {
    let mut s = mono();
    let r = s.render(&Page::Builtin);
    assert_eq!(r.valid_until.unwrap(), Validity {
        at: when("2026-12-26T00:00[Europe/Berlin]"),
        weight: Weight::Content,
    });
    s.clock_ok = false;
    let r = s.render(&Page::Builtin);
    assert_eq!((r.valid_until, r.used), (None, vec![SourceKey::System]));
}

// Drehung, Ablage, Text

#[test]
fn a_turned_photo_equals_a_photo_stored_turned() {
    let turn = |d: &Decoded| {
        let (w, h) = (d.width as usize, d.height as usize);
        let mut rgb = Vec::with_capacity(d.rgb.len());
        for y in 0..w {
            for x in 0..h {
                rgb.extend_from_slice(&d.rgb[((h - 1 - x) * w + y) * 3..][..3]);
            }
        }
        Decoded { width: d.height, height: d.width, rgb, graphic: d.graphic }
    };
    for mode in MODES {
        let mut s = Scene::new(mode);
        let mut img = landscape(700, 500, 0.8);
        let focus = Some(Focus { x: 0.2, y: 0.9 });
        for rotate in [0u16, 90, 180, 270] {
            let (a, b) = (format!("a{rotate}.jpg"), format!("b{rotate}.jpg"));
            s.media.images.insert(a.clone(), Arc::new(landscape(700, 500, 0.8)));
            s.media.images.insert(b.clone(), Arc::new(img.clone()));
            s.media.extras.insert(a.clone(), PhotoExtra { rotate, focus, ..Default::default() });
            s.media.extras.insert(b.clone(), PhotoExtra { focus, ..Default::default() });
            let (a, b) = (s.render(&Page::Photo(a)).frame, s.render(&Page::Photo(b)).frame);
            // Rundung beim Skalieren darf einzelne Rasterpunkte verschieben.
            let blocks = |f: &Frame| -> Vec<i32> {
                let mut sums = vec![0; 100 * 60];
                for (i, &p) in f.pixels.iter().enumerate() {
                    sums[i / 800 / 8 * 100 + i % 800 / 8] += i32::from(p > 0);
                }
                sums
            };
            let gap: i32 = blocks(&a).iter().zip(blocks(&b)).map(|(x, y)| (x - y).abs()).sum();
            assert!(gap < 6000 * 3, "{mode:?} {rotate}: {gap}");
            img = turn(&img);
        }
    }
}

/// Hebt aufbereitete Fotos auf wie `eink-app` auf der Karte.
struct Keeping {
    inner: Media,
    stamp: u64,
    kept: std::cell::RefCell<std::collections::BTreeMap<String, Vec<u8>>>,
    decoded: std::cell::Cell<u32>,
}

impl MediaView for Keeping {
    fn image(&self, name: &str) -> Option<Arc<Decoded>> {
        self.decoded.set(self.decoded.get() + 1);
        self.inner.image(name)
    }
    fn photo(&self, name: &str) -> PhotoExtra {
        self.inner.photo(name)
    }
    fn stamp(&self, _: &str) -> Option<u64> {
        Some(self.stamp)
    }
    fn prepared(&self, key: &str) -> Option<Vec<u8>> {
        self.kept.borrow().get(key).cloned()
    }
    fn keep_prepared(&self, key: &str, data: &[u8]) {
        self.kept.borrow_mut().insert(key.into(), data.into());
    }
    fn font(&self, _: &str) -> Option<Arc<Vec<u8>>> {
        None
    }
    fn album(&self, _: &str) -> Vec<PhotoKey> {
        Vec::new()
    }
}

#[test]
fn a_kept_photo_gives_the_same_bytes_and_every_setting_a_new_one() {
    let mut m = Keeping {
        inner: Media::default(),
        stamp: 7_001,
        kept: Default::default(),
        decoded: Default::default(),
    };
    m.inner.images.insert("k.jpg".into(), Arc::new(landscape(600, 400, 0.7)));
    let photo = Page::Photo("k.jpg".into());
    for mode in MODES {
        let s = Scene::new(mode);
        m.stamp = 7_001;
        let fresh = s.render_with(&photo, &m).frame;
        // Neuer Stempel leert den Speicher im Programm, die Ablage bleibt.
        m.stamp = 7_002;
        let kept = m.kept.take();
        m.kept = kept
            .into_iter()
            .map(|(k, v)| (k.replace("7001", "7002"), v))
            .collect::<std::collections::BTreeMap<_, _>>()
            .into();
        let before = m.decoded.get();
        assert_eq!(s.render_with(&photo, &m).frame.hash(), fresh.hash(), "{mode:?}");
        assert_eq!(m.decoded.get(), before, "{mode:?}: aus der Ablage");
        // Beschädigte Ablage: neu rechnen.
        m.stamp = 7_003;
        let kept = m.kept.take();
        m.kept = kept
            .into_iter()
            .map(|(k, v)| (k.replace("7002", "7003"), v[..v.len() - 1].to_vec()))
            .collect::<std::collections::BTreeMap<_, _>>()
            .into();
        assert_eq!(s.render_with(&photo, &m).frame.hash(), fresh.hash(), "{mode:?}");
        assert_eq!(m.decoded.get(), before + 1);
    }

    // Jede Einstellung ergibt einen eigenen Schlüssel.
    m.kept.take();
    m.stamp = 7_010;
    let mut s = Scene::new(PanelMode::Gray4);
    let base = PhotoExtra::default();
    let adjust = Some(AdjustProps { contrast: 5, ..Default::default() });
    let extras = [
        base.clone(),
        PhotoExtra { rotate: 90, ..base.clone() },
        PhotoExtra { rotate: 180, ..base.clone() },
        PhotoExtra { focus: Some(Focus { x: 0.1, y: 0.1 }), ..base.clone() },
        PhotoExtra { fit: PhotoFit::Contain, ..base.clone() },
        PhotoExtra { adjust, ..base },
    ];
    let mut n = 0;
    for e in &extras {
        m.inner.extras.insert("k.jpg".into(), e.clone());
        s.render_with(&photo, &m);
        n += 1;
        assert_eq!(m.kept.borrow().len(), n, "{e:?}");
    }
    // Der Titel steht nur in der Galerie, der Text im Bild auf dem Display.
    let mut draw = |e: PhotoExtra| {
        m.inner.extras.insert("k.jpg".into(), e);
        s.render_with(&photo, &m).frame.hash()
    };
    let plain = draw(PhotoExtra::default());
    assert_eq!(draw(PhotoExtra { title: "See".into(), ..Default::default() }), plain);
    assert_ne!(draw(PhotoExtra { caption: "See".into(), ..Default::default() }), plain);
    m.inner.extras.insert("k.jpg".into(), extras[n - 1].clone());
    s.panel.gray_levels = Some([0, 90, 170, 255]);
    s.render_with(&photo, &m);
    s.panel = PanelProfile::new(PanelMode::Mono);
    s.render_with(&photo, &m);
    s.panel.width = 600;
    s.render_with(&photo, &m);
    m.stamp += 1;
    s.render_with(&photo, &m);
    assert_eq!(m.kept.borrow().len(), n + 4);
}

#[test]
fn widget_text_says_what_is_drawn() {
    let s = mono();
    let empty = page(vec![]);
    let text = |kind: &str, p: Value| {
        let p = p.as_object().unwrap().clone();
        eink_render::widget_text(
            kind,
            &p,
            &RenderInput { lang: eink_core::Lang::De,
                page: &empty,
                at: &s.at,
                clock_ok: true,
                quiet: false,
                seconds: None,
                panel: &s.panel,
                sources: &s.sources,
                media: &s.media,
            },
        )
    };
    let calendar = text("widget_calendar", json!({"icalUrl": CALENDAR, "daysAhead": 30})).unwrap();
    assert!(calendar.contains("Kaffee bei Oma Gerda") && calendar.contains("15:30"), "{calendar}");
    let place = json!({"latitude": 52.52, "longitude": 13.41});
    assert_eq!(text("widget_weather", place).as_deref(), Some("10 °C Bedeckt"));
    assert_eq!(text("widget_clock", json!({})).as_deref(), Some("14:05"));
    assert_eq!(text("i-text", json!({"text": "Hallo\nWelt"})).as_deref(), Some("Hallo\nWelt"));
    // Der Ersatztext ist kein Ergebnis.
    let waiting = json!({"icalUrl": "", "whenEmpty": "text", "emptyText": "Bald Termine"});
    assert_eq!(text("widget_calendar", waiting).as_deref(), Some(""));
    assert_eq!(text("image", json!({})), None);
    assert_eq!(text("quatsch", json!({})), None);
}

#[test]
fn weather_without_a_place_is_empty() {
    let s = mono();
    let b = [10.0, 10.0, 300.0, 100.0];
    for kind in ["widget_weather", "widget_forecast"] {
        let half = json!({"latitude": 52.52, "longitude": null});
        for p in [json!({"latitude": null, "longitude": null}), half] {
            let r = one(&s, kind, b, p.clone());
            assert_eq!((r.boxes[0].state, r.used.len()), (BoxState::Hidden, 0), "{kind}");
            assert_eq!(ink(&r.frame), None);
            let mut p = p;
            p["whenEmpty"] = json!("text");
            p["emptyText"] = json!("Ort fehlt");
            assert!(ink(&one(&s, kind, b, p).frame).is_some());
        }
    }
}

// Farbe

fn levels(f: &Frame) -> [usize; 6] {
    let mut n = [0; 6];
    f.pixels.iter().for_each(|&p| n[usize::from(p)] += 1);
    n
}

#[test]
fn on_color_changes_only_the_color_panel_and_only_the_look() {
    let b = [20.0, 20.0, 500.0, 200.0];
    let red = json!({"color": "#FF0000", "headerColor": "#0000FF", "accentColor": "#00FF00",
        "iconColors": {"sun": "#FF0000"}, "text": "anders", "fontSize": 90, "layout": "minimal",
        "daysAhead": 0, "period": "day"});
    let looks = [
        ("text", json!({"text": "Hallo", "fontSize": 40})),
        ("widget_calendar", json!({"icalUrl": CALENDAR, "layout": "agenda", "fontSize": 20})),
        ("widget_calendar", json!({"icalUrl": CALENDAR, "title": "Termine", "fontSize": 20})),
        ("widget_progress", json!({"layout": "full", "fontSize": 24})),
        ("widget_weather", json!({"layout": "detailed", "fontSize": 24})),
        ("shape", json!({"fill": "#000000"})),
    ];
    for (kind, plain) in looks {
        let mut with = plain.clone();
        with["onColor"] = red.clone();
        if kind == "shape" {
            with["onColor"] = json!({"fill": "#FF0000", "stroke": "#0000FF"});
        }
        for mode in MODES {
            let s = Scene::new(mode);
            let (a, b) = (one(&s, kind, b, plain.clone()), one(&s, kind, b, with.clone()));
            assert_eq!(a.boxes, b.boxes, "{kind} {mode:?}");
            assert_eq!(ink(&a.frame), ink(&b.frame), "{kind} {mode:?}: gleiche Fläche");
            let same = a.frame == b.frame;
            assert_eq!(same, mode != PanelMode::Color6, "{kind} {mode:?}");
            if mode == PanelMode::Color6 {
                assert!(levels(&b.frame)[3] > levels(&a.frame)[3], "{kind}: rot");
            }
        }
    }
    // Überschrift blau, Linie und Balken grün.
    let s = Scene::new(PanelMode::Color6);
    let agenda = json!({"icalUrl": CALENDAR, "layout": "agenda", "fontSize": 20, "onColor":
        {"headerColor": "#0000FF", "accentColor": "#00FF00"}});
    let n = levels(&one(&s, "widget_calendar", b, agenda).frame);
    assert!(n[4] > 100 && n[5] > 400 && n[0] > 100, "{n:?}");
    let bar = json!({"layout": "full", "fontSize": 24, "onColor": {"accentColor": "#00FF00"}});
    assert!(levels(&one(&s, "widget_progress", b, bar).frame)[5] > 1000);
}

#[test]
fn weather_icons_are_colored_unless_turned_off() {
    let mut s = Scene::new(PanelMode::Color6);
    let t = when(NOW);
    let mut draw = |code: i32, color: &str, icons: Value| {
        let mut w = weather();
        w.code = code as _;
        s.sources = std::mem::take(&mut s.sources)
            .with(SourceKey::weather(52.52, 13.41).unwrap(), SourceData::Weather(w), t);
        let p = json!({"layout": "standard", "fontSize": 40, "color": color, "iconColors": icons});
        let shape = json!({"fill": if color == "#FFFFFF" { "#000000" } else { "#FFFFFF" }});
        let b = [0.0, 0.0, 400.0, 200.0];
        let page = page(vec![el("shape", b, shape), el("widget_weather", b, p)]);
        levels(&s.render(&page).frame)
    };
    for color in ["#000000", "#FFFFFF"] {
        assert!(draw(0, color, Value::Null)[2] > 200, "Sonne auf {color}");
        assert!(draw(2, color, Value::Null)[2] > 50, "Sonne hinter Wolke auf {color}");
        assert_eq!(draw(3, color, Value::Null)[2], 0, "keine Sonne");
        assert_eq!(draw(0, color, json!(false))[2], 0, "abgeschaltet");
    }
    assert!(draw(63, "#000000", Value::Null)[4] > 50, "Regen blau");
    assert_eq!(draw(63, "#FFFFFF", Value::Null)[4], 0, "auf Schwarz bleibt er weiß");
}

#[test]
fn a_clock_on_the_color_panel_shows_the_date_in_the_same_place() {
    let b = [20.0, 20.0, 360.0, 160.0];
    for (layout, shape) in [
        ("digital_large", ""),
        ("digital_with_date", ""),
        ("full", ""),
        ("custom", "%HH%:%MM%\n%WEEKDAY%, %dd%.%mm%."),
    ] {
        let p = json!({"layout": layout, "customTemplate": shape, "fontSize": 90,
            "textAlign": "center", "verticalAlign": "middle", "whenQuiet": "date"});
        let mut mono = mono();
        let clock = one(&mono, "widget_clock", b, p.clone());
        mono.quiet = true;
        let quiet = one(&mono, "widget_clock", b, p.clone());
        let mut s = Scene::new(PanelMode::Color6);
        let r = one(&s, "widget_clock", b, p.clone());
        assert_eq!(r.boxes, quiet.boxes, "{layout}");
        assert_eq!(r.frame.pixels, quiet.frame.pixels, "{layout}");
        assert!(r.boxes[0].font_size <= clock.boxes[0].font_size, "{layout}");
        assert!(r.live.is_empty() && r.valid_until.unwrap().weight == Weight::Content);

        // Auf Wunsch die Uhrzeit, genau wie in S/W.
        let mut p = p;
        p["colorTickMinutes"] = json!(30);
        let r = one(&s, "widget_clock", b, p.clone());
        assert_eq!(r.frame.pixels, clock.frame.pixels, "{layout}");
        assert!(r.live.is_empty());
        let next = Validity { at: when("2026-12-25T14:30:00[Europe/Berlin]"), weight: Weight::Tick };
        assert_eq!(r.valid_until, Some(next));
        s.quiet = true;
        assert_eq!(one(&s, "widget_clock", b, p).frame.pixels, quiet.frame.pixels, "{layout}");
    }
}

/// Liest die Module zurück, `at`: linke obere Ecke und Kante des Felds.
fn reads(f: &Frame, content: &str, at: (i32, i32, i32), what: &str) {
    let code = qrcodegen::QrCode::encode_text(content, qrcodegen::QrCodeEcc::Medium).unwrap();
    let (n, k) = (code.size(), at.2 / (code.size() + 4));
    let from = (at.2 - n * k) / 2;
    for my in -2..n + 2 {
        for mx in -2..n + 2 {
            let (x, y) = (at.0 + from + mx * k + k / 2, at.1 + from + my * k + k / 2);
            let dark = f.pixels[(y * f.width as i32 + x) as usize] == 0;
            assert_eq!(dark, code.get_module(mx, my), "{what} {mx} {my}");
        }
    }
}

#[test]
fn a_qr_code_is_drawn_from_its_content() {
    let wifi = r"WIFI:T:WPA;S:Gast\;Netz;P:geheim\:1;;";
    let b = [100.0, 50.0, 300.0, 200.0];
    for mode in MODES {
        let s = Scene::new(mode);
        let ground = el("shape", [0.0, 0.0, 800.0, 480.0], json!({"fill": "#000000"}));
        for p in [
            json!({"content": wifi}),
            json!({"wifi": {"ssid": "Gast;Netz", "password": "geheim:1"}}),
        ] {
            let code = el("widget_qr", b, p);
            // Rechtecke aus älteren Seiten zählen nicht mehr.
            let old = json!({"fill": "#000000", "qrOf": code.id});
            let r = s.render(&page(vec![ground.clone(), code, el("shape", b, old)]));
            reads(&r.frame, wifi, (150, 50, 200), &format!("{mode:?}"));
            assert_eq!(r.boxes[1].state, BoxState::Ok);
        }
        let r = one(&s, "widget_qr", b, json!({}));
        assert_eq!((r.boxes[0].state, r.frame.pixels.contains(&0)), (BoxState::Hidden, false));
        let r = one(&s, "widget_qr", [0.0, 0.0, 20.0, 20.0], json!({"content": wifi}));
        assert_eq!(r.boxes[0].state, BoxState::Truncated);
    }
}

#[test]
fn a_calendar_never_tears_a_word_to_gain_a_column() {
    let s = mono();
    for layout in ["agenda", "list", "compact"] {
        for w in (180..=420).step_by(20) {
            let p = json!({"icalUrl": CALENDAR, "layout": layout, "fontSize": 24, "daysAhead": 30,
                "maxEvents": 12, "fontFamily": "Eink Handschrift"});
            let r = one(&s, "widget_calendar", [10.0, 10.0, f64::from(w), 150.0], p.clone());
            let got = r.boxes[0].fitted.as_ref().unwrap().arrange.clone();
            // Eine Spalte unter 160 Pixeln trägt „Elternabend“ samt Uhrzeit nicht.
            assert!(!got.starts_with("two") || w > 320, "{layout} {w}: {got}");
        }
    }
}

#[test]
fn numbers_in_a_narrow_list_shrink_instead_of_losing_digits() {
    let s = mono();
    let p = json!({"entityId": "sensor.garten,sensor.wohnzimmer", "fontSize": 30});
    for w in [150.0, 200.0, 240.0] {
        let r = one(&s, "widget_hass", [10.0, 10.0, w, 240.0], p.clone());
        assert_eq!(r.boxes[0].state, BoxState::Shrunk, "{w}: {:?}", r.boxes);
    }
}

// Tageszeit

fn greeting(name: &str) -> Value {
    json!({ "text": "Hallo", "fontSize": 60, "name": name, "variants": [
        { "from": "05:00", "to": "11:00", "texts": ["Guten Morgen, {name}"] },
        { "from": "11:00", "to": "22:00", "texts": ["Moin"] },
        { "from": "22:00", "to": "05:00", "texts": ["Gute Nacht, {name}"] },
    ] })
}

#[test]
fn a_greeting_changes_at_its_edges_and_keeps_its_size() {
    let b = [20.0, 20.0, 300.0, 200.0];
    for mode in MODES {
        let mut s = Scene::new(mode);
        let mut seen = Vec::new();
        for (at, until) in [("2026-12-28T07:00:00+01:00[Europe/Berlin]", "2026-12-28T11:00:00+01:00[Europe/Berlin]"), ("2026-12-28T12:00:00+01:00[Europe/Berlin]", "2026-12-28T22:00:00+01:00[Europe/Berlin]"), ("2026-12-29T01:00:00+01:00[Europe/Berlin]", "2026-12-29T05:00:00+01:00[Europe/Berlin]")] {
            s.at = zoned(at);
            let r = one(&s, "text", b, greeting("Maximiliane-Friederike von und zu Langenstein"));
            assert_eq!(r.valid_until.map(|v| (v.at, v.weight)), Some((when(until), Weight::Content)));
            assert_ne!(r.boxes[0].state, BoxState::Truncated, "{mode:?} {at}");
            seen.push((r.boxes[0].font_size, r.frame.hash()));
        }
        assert!(seen.iter().all(|x| x.0 == seen[0].0), "{seen:?}");
        assert!(seen[0].1 != seen[1].1 && seen[1].1 != seen[2].1);
        s.clock_ok = false;
        let r = one(&s, "text", b, greeting(""));
        assert_eq!(r.valid_until, None);
        assert!(ink(&r.frame).is_some());
    }
}

#[test]
fn elements_appear_only_in_their_hours() {
    let mut s = mono();
    let p = json!({ "fill": "#000000", "shown": { "from": "05:00", "to": "11:00" } });
    let b = [20.0, 20.0, 100.0, 100.0];
    s.at = zoned("2026-12-28T10:59:00+01:00[Europe/Berlin]");
    assert!(ink(&one(&s, "shape", b, p.clone()).frame).is_some());
    s.at = zoned("2026-12-28T11:00:00+01:00[Europe/Berlin]");
    let r = one(&s, "shape", b, p.clone());
    assert_eq!((ink(&r.frame), r.boxes[0].state), (None, BoxState::Hidden));
    assert_eq!(r.valid_until.unwrap().at, when("2026-12-29T05:00:00+01:00[Europe/Berlin]"));
}

/// Dieselbe Seite mit anderen Daten: heißer, ein Termin statt vieler.
fn other_data(s: &mut Scene) {
    let t = s.at.timestamp();
    let mut w = weather();
    (w.temp, w.code) = (-11.0, 61);
    s.sources = std::mem::take(&mut s.sources)
        .with(SourceKey::weather(52.52, 13.41).unwrap(), SourceData::Weather(w), t)
        .with(SourceKey::Calendar { url: CALENDAR.into() }, SourceData::Calendar(events()[2..3].to_vec()), t);
}

fn data_page(photo: bool) -> Page {
    let mut all = vec![
        el("widget_weather", [20.0, 20.0, 300.0, 90.0], json!({"layout": "standard", "fontSize": 24, "color": "#777777"})),
        el("widget_forecast", [20.0, 120.0, 360.0, 100.0], json!({"layout": "compact_row", "accentColor": "#999999"})),
        turned(el("widget_calendar", [400.0, 240.0, 380.0, 200.0], json!({"icalUrl": CALENDAR, "fontSize": 18, "fit": "grow"})), 3.0),
    ];
    if photo {
        all.insert(0, el("image", [0.0, 0.0, 800.0, 480.0], json!({"image": "see.png"})));
    }
    page(all)
}

#[test]
fn new_data_stays_in_its_fields_in_pure_black_and_white() {
    for upside_down in [false, true] {
        let mut s = Scene::new(PanelMode::Gray4);
        s.panel.rotate180 = upside_down;
        let a = s.render(&data_page(false));
        other_data(&mut s);
        let b = s.render(&data_page(false));
        assert!(a.live.is_empty() && a.still.is_some() && a.still == b.still);
        assert_eq!((a.data.len(), b.data.len()), (3, 3));
        let inside = |x: u32, y: u32| {
            let has = |r: &Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
            a.data.iter().chain(&b.data).any(has)
        };
        assert_ne!(a.frame.hash(), b.frame.hash());
        for (i, (p, q)) in a.frame.pixels.iter().zip(&b.frame.pixels).enumerate() {
            assert!([0, 3].contains(p) && [0, 3].contains(q), "Stufe {p} {q}");
            assert!(p == q || inside(i as u32 % 800, i as u32 / 800), "Pixel {i}");
        }
    }
}

#[test]
fn data_on_a_photo_gets_no_white_field() {
    let mut s = Scene::new(PanelMode::Gray4);
    s.media = media();
    let r = s.render(&data_page(true));
    let a = r.data[0];
    let gray = (a.y..a.y + a.h).flat_map(|y| (a.x..a.x + a.w).map(move |x| (y * 800 + x) as usize));
    let gray = gray.filter(|&i| [1, 2].contains(&r.frame.pixels[i])).count();
    assert!(gray * 4 > (a.w * a.h) as usize, "nur {gray} graue Pixel");
}

#[test]
fn the_fingerprint_knows_what_is_not_data() {
    let mut s = Scene::new(PanelMode::Gray4);
    s.media = media();
    let still = |s: &Scene, e: Vec<Element>| s.render(&page(e)).still.unwrap();
    let text = |t: &str| vec![el("text", [0.0, 0.0, 300.0, 50.0], json!({"text": t}))];
    let image = |n: &str| vec![el("image", [0.0, 0.0, 300.0, 200.0], json!({"image": n}))];
    let clock = || vec![el("widget_clock", [0.0, 0.0, 300.0, 50.0], json!({}))];
    assert_ne!(still(&s, text("a")), still(&s, text("b")));
    assert_ne!(still(&s, image("see.png")), still(&s, image("nacht.png")));
    let now = still(&s, clock());
    s.at = s.at.checked_add(10.minutes()).unwrap();
    assert_eq!(still(&s, clock()), now);
    s.quiet = true;
    assert_ne!(still(&s, clock()), now);
}

#[test]
fn data_waits_for_the_clock_on_its_page() {
    // Um 15:32 beginnt ein Termin.
    let mut s = mono();
    s.at = zoned("2026-12-25T15:30:10[Europe/Berlin]");
    let mut all = events();
    all[1].when = EventTime::Timed {
        start: when("2026-12-25T15:32[Europe/Berlin]"),
        end: when("2026-12-25T15:33[Europe/Berlin]"),
    };
    s.sources = std::mem::take(&mut s.sources).with(SourceKey::Calendar { url: CALENDAR.into() }, SourceData::Calendar(all), s.at.timestamp());
    let calendar = || el("widget_calendar", [20.0, 100.0, 380.0, 200.0], json!({"icalUrl": CALENDAR}));
    let alone = s.render(&page(vec![calendar()])).valid_until.unwrap();
    assert!(alone.at < when("2026-12-25T15:35[Europe/Berlin]") && alone.weight == Weight::Content, "{alone:?}");
    let clock = el("widget_clock", [20.0, 20.0, 300.0, 60.0], json!({"tickMinutes": 30}));
    let both = s.render(&page(vec![calendar(), clock])).valid_until.unwrap();
    assert_eq!((both.at, both.weight), (when("2026-12-25T15:35[Europe/Berlin]"), Weight::Tick));
}
