mod common;

use common::*;
use eink_core::{Order, Override, OverrideShow, Plan, Reason, Resolved, Show, Target, Weekday};
use eink_schedule::{next_change, override_until, resolve, timeline};
use jiff::Zoned;

fn run(plan: &Plan, ov: Option<&Override>, now: &Zoned) -> Resolved {
    resolve(plan, ov, now, Some("std"), &catalog())
}

/// Ziel zur Ortszeit in Berlin.
fn on(plan: &Plan, text: &str) -> String {
    shown(&run(plan, None, &at(text, BERLIN))).to_owned()
}

fn next(plan: &Plan, ov: Option<&Override>, now: &Zoned, horizon_h: u32) -> Option<String> {
    next_change(plan, ov, now, Some("std"), &catalog(), horizon_h)
        .map(|t| t.to_zoned(now.time_zone().clone()).to_string())
}

fn local(text: &str) -> String {
    at(text, BERLIN).to_string()
}

fn show_now(show: Show, until: Option<&str>) -> Override {
    Override {
        show: OverrideShow::Show(show),
        until: until.map(|t| at(t, BERLIN).timestamp()),
    }
}

#[test]
fn levels_in_order() {
    let mut p = plan(vec![
        entry("woche", design("morgen"), daily("06:00", "09:00")),
        entry(
            "anlass",
            design("fest"),
            when(dates("2027-12-24", "2027-12-26", false), &[], None),
        ),
    ]);
    p.default = Some(design("abend"));
    let now = at("2027-12-25T07:00", BERLIN);
    let ov = show_now(design("nacht"), Some("2027-12-25T08:00"));
    let r = run(&p, Some(&ov), &now);
    assert_eq!((shown(&r), r.reason.clone()), ("nacht", Reason::Override));
    // Anlass gewinnt, obwohl er weiter unten steht.
    let r = run(&p, None, &now);
    assert_eq!(
        r.reason,
        Reason::Occasion {
            entry: "anlass".into()
        }
    );
    let r = run(&p, None, &at("2027-12-27T07:00", BERLIN));
    assert_eq!(
        r.reason,
        Reason::Weekly {
            entry: "woche".into()
        }
    );
    let r = run(&p, None, &at("2027-12-27T09:00", BERLIN));
    assert_eq!((shown(&r), r.reason.clone()), ("abend", Reason::Default));
}

#[test]
fn order_within_a_level_and_disabled() {
    let mut p = plan(vec![
        entry("oben", design("morgen"), daily("06:00", "09:00")),
        entry("unten", design("abend"), daily("06:00", "12:00")),
    ]);
    assert_eq!(on(&p, "2027-05-03T07:00"), "morgen");
    assert_eq!(on(&p, "2027-05-03T09:00"), "abend");
    p.entries[0].enabled = false;
    assert_eq!(on(&p, "2027-05-03T07:00"), "abend");
}

#[test]
fn default_and_fallback() {
    let mut p = Plan::default();
    assert_eq!(on(&p, "2027-05-03T07:00"), "std");
    let r = resolve(&p, None, &at("2027-05-03T07:00", BERLIN), None, &catalog());
    assert_eq!((r.target, r.reason), (Target::Builtin, Reason::Fallback));
    let r = resolve(
        &p,
        None,
        &at("2027-05-03T07:00", BERLIN),
        Some("weg"),
        &catalog(),
    );
    assert_eq!(r.target, Target::Builtin);
    // Fehlendes Standardziel: das aktive Design.
    p.default = Some(design("weg"));
    let r = run(&p, None, &at("2027-05-03T07:00", BERLIN));
    assert_eq!((shown(&r), r.reason.clone()), ("std", Reason::Default));
}

#[test]
fn unavailable_targets_are_skipped() {
    let mut p = plan(vec![
        entry("a", design("weg"), when(None, &[], None)),
        entry("b", album("leer"), when(None, &[], None)),
        entry("c", album("gibtsnicht"), when(None, &[], None)),
        entry("d", photo("geloescht.jpg"), when(None, &[], None)),
        entry("e", list("fehlt"), when(None, &[], None)),
        entry("f", list("hohl"), when(None, &[], None)),
        entry("g", photo("e.jpg"), when(None, &[], None)),
    ]);
    p.playlists = vec![playlist(
        "hohl",
        5,
        Order::Listed,
        vec![design("weg"), album("leer"), list("hohl")],
    )];
    let r = run(&p, None, &at("2027-05-03T07:00", BERLIN));
    assert_eq!(
        (shown(&r), r.reason.clone()),
        ("e.jpg", Reason::Weekly { entry: "g".into() })
    );
    let ov = show_now(album("leer"), None);
    let r = run(&p, Some(&ov), &at("2027-05-03T07:00", BERLIN));
    assert_eq!(shown(&r), "e.jpg");
}

#[test]
fn unreadable_times_never_match() {
    let p = plan(vec![
        entry("gleich", design("fest"), daily("08:00", "08:00")),
        entry("kaputt", design("fest"), daily("8:00", "25:00")),
        entry(
            "datum",
            design("fest"),
            when(dates("2027-02-30", "2027-03-01", false), &[], None),
        ),
        entry(
            "rueckwaerts",
            design("fest"),
            when(dates("2027-03-02", "2027-03-01", false), &[], None),
        ),
    ]);
    for t in ["2027-03-01T08:00", "2027-03-02T12:00"] {
        assert_eq!(on(&p, t), "std");
    }
}

#[test]
fn time_window_is_half_open() {
    let p = plan(vec![entry("f", design("morgen"), daily("06:00", "09:00"))]);
    assert_eq!(on(&p, "2027-05-03T05:59:59"), "std");
    assert_eq!(on(&p, "2027-05-03T06:00"), "morgen");
    assert_eq!(on(&p, "2027-05-03T08:59:59"), "morgen");
    assert_eq!(on(&p, "2027-05-03T09:00"), "std");
}

#[test]
fn night_window_belongs_to_the_start_day() {
    use Weekday::*;
    let p = plan(vec![entry(
        "n",
        design("nacht"),
        when(None, &[Sa], time("23:00", "03:00")),
    )]);
    // 2027-05-08 ist ein Samstag.
    assert_eq!(on(&p, "2027-05-08T02:00"), "std");
    assert_eq!(on(&p, "2027-05-08T22:59"), "std");
    assert_eq!(on(&p, "2027-05-08T23:00"), "nacht");
    assert_eq!(on(&p, "2027-05-09T02:59"), "nacht");
    assert_eq!(on(&p, "2027-05-09T03:00"), "std");
    assert_eq!(on(&p, "2027-05-09T23:30"), "std");

    let p = plan(vec![entry(
        "n",
        design("nacht"),
        when(
            dates("2027-05-08", "2027-05-08", false),
            &[],
            time("23:00", "03:00"),
        ),
    )]);
    assert_eq!(on(&p, "2027-05-08T02:00"), "std");
    assert_eq!(on(&p, "2027-05-09T02:00"), "nacht");
    assert_eq!(on(&p, "2027-05-09T23:30"), "std");
}

#[test]
fn dates_include_both_ends() {
    let p = plan(vec![entry(
        "u",
        design("fest"),
        when(dates("2027-07-10", "2027-07-20", false), &[], None),
    )]);
    assert_eq!(on(&p, "2027-07-09T23:59"), "std");
    assert_eq!(on(&p, "2027-07-10T00:00"), "fest");
    assert_eq!(on(&p, "2027-07-20T23:59"), "fest");
    assert_eq!(on(&p, "2027-07-21T00:00"), "std");
    assert_eq!(on(&p, "2028-07-15T12:00"), "std");
}

#[test]
fn yearly_span_over_new_year() {
    let p = plan(vec![entry(
        "s",
        design("fest"),
        when(dates("12-30", "01-02", true), &[], None),
    )]);
    assert_eq!(on(&p, "2027-12-29T23:59"), "std");
    assert_eq!(on(&p, "2027-12-30T00:00"), "fest");
    assert_eq!(on(&p, "2028-01-02T23:59"), "fest");
    assert_eq!(on(&p, "2028-01-03T00:00"), "std");
    assert_eq!(
        next(&p, None, &at("2027-12-31T12:00", BERLIN), 100),
        Some(local("2028-01-03T00:00"))
    );
}

#[test]
fn leap_day() {
    let p = plan(vec![entry(
        "g",
        design("fest"),
        when(dates("02-29", "02-29", true), &[], None),
    )]);
    assert_eq!(on(&p, "2028-02-28T12:00"), "std");
    assert_eq!(on(&p, "2028-02-29T12:00"), "fest");
    assert_eq!(on(&p, "2028-03-01T12:00"), "std");
    assert_eq!(on(&p, "2027-02-28T12:00"), "fest");
    assert_eq!(on(&p, "2027-03-01T12:00"), "std");

    let bis = plan(vec![entry(
        "g",
        design("fest"),
        when(dates("02-01", "02-29", true), &[], None),
    )]);
    assert_eq!(on(&bis, "2027-02-28T12:00"), "fest");
    assert_eq!(on(&bis, "2027-03-01T00:00"), "std");
}

#[test]
fn spring_forward() {
    // 28.03.2027: 02:00 springt auf 03:00.
    let inside = plan(vec![entry("l", design("fest"), daily("02:15", "02:45"))]);
    let across = plan(vec![entry("l", design("fest"), daily("02:30", "04:00"))]);
    let now = at("2027-03-28T01:00", BERLIN);
    assert_eq!(next(&inside, None, &now, 24), None);
    assert_eq!(
        next(&inside, None, &now, 48),
        Some(local("2027-03-29T02:15"))
    );
    assert_eq!(
        next(&across, None, &now, 24),
        Some(local("2027-03-28T03:00"))
    );
    assert_eq!(on(&across, "2027-03-28T03:00"), "fest");
    assert_eq!(on(&across, "2027-03-28T01:59"), "std");
}

#[test]
fn fall_back_applies_twice() {
    // 31.10.2027: 03:00 springt auf 02:00.
    let p = plan(vec![entry("h", design("fest"), daily("02:15", "02:45"))]);
    let from = at("2027-10-31T00:00", BERLIN);
    let to = at("2027-11-01T00:00", BERLIN);
    let segments = timeline(&p, None, &from, &to, Some("std"), &catalog());
    let fest: Vec<_> = segments
        .iter()
        .filter(|s| shown(&s.resolved) == "fest")
        .map(|s| (s.from, s.to))
        .collect();
    assert_eq!(
        fest,
        [
            (
                ts("2027-10-31T02:15:00+02:00"),
                ts("2027-10-31T02:45:00+02:00")
            ),
            (
                ts("2027-10-31T02:15:00+01:00"),
                ts("2027-10-31T02:45:00+01:00")
            ),
        ]
    );
}

#[test]
fn fall_back_start_inside_repeated_hour() {
    // Fenster 02:00 bis 04:00: beim Zurückstellen ununterbrochen.
    let p = plan(vec![entry("h", design("fest"), daily("02:00", "04:00"))]);
    let now = at("2027-10-31T01:00", BERLIN);
    let c = catalog();
    let first = next_change(&p, None, &now, Some("std"), &c, 24).unwrap();
    assert_eq!(first, ts("2027-10-31T02:00:00+02:00"));
    let end = next_change(
        &p,
        None,
        &first.to_zoned(now.time_zone().clone()),
        Some("std"),
        &c,
        24,
    );
    assert_eq!(end, Some(ts("2027-10-31T04:00:00+01:00")));
}

#[test]
fn new_york_uses_its_own_wall_clock() {
    let p = plan(vec![entry("f", design("morgen"), daily("06:00", "09:00"))]);
    let now =
        at("2027-05-03T07:00", BERLIN).with_time_zone(jiff::tz::TimeZone::get(NEW_YORK).unwrap());
    assert_eq!(shown(&run(&p, None, &now)), "std");
    let got = next_change(&p, None, &now, Some("std"), &catalog(), 24);
    assert_eq!(got, Some(at("2027-05-03T06:00", NEW_YORK).timestamp()));
}

#[test]
fn horizon_is_inclusive() {
    let p = plan(vec![entry("f", design("morgen"), daily("06:00", "09:00"))]);
    let now = at("2027-05-03T05:00", BERLIN);
    assert_eq!(next(&p, None, &now, 1), Some(local("2027-05-03T06:00")));
    assert_eq!(next(&p, None, &at("2027-05-03T04:59", BERLIN), 1), None);
    assert_eq!(next(&p, None, &now, 0), None);
    // Von der Grenze aus zählt erst der folgende Wechsel.
    assert_eq!(
        next(&p, None, &at("2027-05-03T06:00", BERLIN), 24),
        Some(local("2027-05-03T09:00"))
    );
}

#[test]
fn override_ends_at_until() {
    let p = Plan::default();
    let ov = show_now(design("nacht"), Some("2027-05-03T07:00:30"));
    assert_eq!(
        shown(&run(&p, Some(&ov), &at("2027-05-03T07:00:29", BERLIN))),
        "nacht"
    );
    assert_eq!(
        shown(&run(&p, Some(&ov), &at("2027-05-03T07:00:30", BERLIN))),
        "std"
    );
    assert_eq!(
        next(&p, Some(&ov), &at("2027-05-03T06:00", BERLIN), 24),
        Some(local("2027-05-03T07:00:30"))
    );
}

#[test]
fn override_without_until() {
    let mut p = plan(vec![entry("f", design("morgen"), daily("06:00", "09:00"))]);
    p.playlists = vec![playlist(
        "x",
        5,
        Order::Listed,
        vec![design("std"), design("abend")],
    )];
    p.default = Some(list("x"));
    let c = catalog();
    let set = |t: &str| override_until(&p, &at(t, BERLIN), Some("std"), &c);
    // Der Wechsel innerhalb der Abfolge beendet es nicht.
    assert_eq!(
        set("2027-05-03T04:02"),
        at("2027-05-03T06:00", BERLIN).timestamp()
    );
    assert_eq!(
        set("2027-05-03T06:00"),
        at("2027-05-03T09:00", BERLIN).timestamp()
    );
    let empty = Plan::default();
    assert_eq!(
        override_until(&empty, &at("2027-05-03T06:00", BERLIN), Some("std"), &c),
        at("2027-05-04T06:00", BERLIN).timestamp()
    );
}

#[test]
fn override_with_rotating_album() {
    let p = Plan::default();
    let ov = show_now(album("urlaub"), Some("2027-05-03T23:00"));
    let now = at("2027-05-03T07:00", BERLIN);
    assert_eq!(
        next(&p, Some(&ov), &now, 24),
        Some(local("2027-05-03T09:00"))
    );
}

#[test]
fn pause_waits_for_its_end() {
    let p = plan(vec![entry("f", design("morgen"), daily("06:00", "09:00"))]);
    let mut ov = Override {
        show: OverrideShow::Hold { hold: true },
        until: Some(at("2027-05-03T12:00", BERLIN).timestamp()),
    };
    let now = at("2027-05-03T05:00", BERLIN);
    assert_eq!(shown(&run(&p, Some(&ov), &now)), "std");
    assert_eq!(
        next(&p, Some(&ov), &now, 24),
        Some(local("2027-05-03T12:00"))
    );
    assert_eq!(next(&p, Some(&ov), &now, 6), None);
    // Abgelaufen: wieder der Plan.
    let later = at("2027-05-03T12:00", BERLIN);
    assert_eq!(
        next(&p, Some(&ov), &later, 24),
        Some(local("2027-05-04T06:00"))
    );
    ov.until = None;
    assert_eq!(
        next(&p, Some(&ov), &now, 24),
        Some(local("2027-05-03T06:00"))
    );
}

#[test]
fn album_changes_every_three_hours() {
    let p = plan(vec![entry("a", album("urlaub"), when(None, &[], None))]);
    let seen: Vec<String> = ["00:00", "02:59", "03:00", "06:00", "09:00"]
        .iter()
        .map(|t| on(&p, &format!("2027-05-03T{t}")))
        .collect();
    assert_eq!(seen[0], seen[1]);
    let mut round = seen[1..4].to_vec();
    round.sort();
    assert_eq!(round, ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(seen[1], seen[4]);
}

#[test]
fn album_in_playlist_advances_each_time() {
    let mut p = Plan {
        default: Some(list("m")),
        ..Plan::default()
    };
    p.playlists = vec![playlist(
        "m",
        60,
        Order::Listed,
        vec![album("urlaub"), design("kalender")],
    )];
    let seen: Vec<String> = (0..12)
        .map(|h| on(&p, &format!("2027-05-03T{h:02}:00")))
        .collect();
    for pair in seen.chunks(2) {
        assert_eq!(pair[1], "kalender");
    }
    // Jeder Zug liefert das nächste Foto, keines wird übersprungen.
    let photos: Vec<&String> = seen.iter().step_by(2).collect();
    assert_eq!(photos[..3], photos[3..], "{seen:?}");
    let mut names = photos[..3].to_vec();
    names.sort();
    assert_eq!(names, ["a.jpg", "b.jpg", "c.jpg"]);
    p.playlists[0].items[0] = album("alle");
    let all: Vec<String> = (0..5)
        .map(|k| on(&p, &format!("2027-05-03T{:02}:00", k * 2)))
        .collect();
    let first = all[0].as_bytes()[0] - b'a';
    for (k, name) in all.iter().enumerate() {
        let letter = (b'a' + (first + k as u8) % 5) as char;
        assert_eq!(name, &format!("{letter}.jpg"), "{all:?}");
    }
}

#[test]
fn playlist_skips_missing_items() {
    let mut p = Plan {
        default: Some(list("m")),
        ..Plan::default()
    };
    p.playlists = vec![playlist(
        "m",
        60,
        Order::Listed,
        vec![design("morgen"), design("weg"), design("abend")],
    )];
    let seen: Vec<String> = (0..4)
        .map(|h| on(&p, &format!("2027-05-03T{h:02}:00")))
        .collect();
    assert_ne!(seen[0], seen[1]);
    assert_eq!(seen[0], seen[2]);
    assert_eq!(seen[1], seen[3]);
}

#[test]
fn date_order_sorts_by_capture_then_upload() {
    let mut c = catalog();
    c.albums.insert(
        "x".into(),
        vec![
            key("a", 300, None),
            key("b", 100, Some(400)),
            key("c", 500, Some(200)),
        ],
    );
    let mut p = Plan {
        default: Some(list("m")),
        ..Plan::default()
    };
    p.playlists = vec![playlist("m", 60, Order::Date, vec![album("x")])];
    let seen: Vec<String> = (0..3)
        .map(|h| {
            let now = at(&format!("2027-05-03T{h:02}:00"), BERLIN);
            shown(&resolve(&p, None, &now, None, &c)).to_owned()
        })
        .collect();
    let start = seen.iter().position(|s| s == "c").unwrap();
    assert_eq!(seen[(start + 1) % 3], "a", "{seen:?}");
    assert_eq!(seen[(start + 2) % 3], "b", "{seen:?}");
}

#[test]
fn daily_rotation_changes_at_midnight() {
    let mut p = Plan {
        default: Some(list("t")),
        ..Plan::default()
    };
    p.playlists = vec![playlist(
        "t",
        1440,
        Order::Listed,
        vec![design("morgen"), design("abend")],
    )];
    for start in ["2027-03-27T12:00", "2027-03-28T12:00", "2027-10-31T12:00"] {
        let now = at(start, BERLIN);
        let got = next_change(&p, None, &now, None, &catalog(), 48).unwrap();
        let day = now.date().tomorrow().unwrap();
        assert_eq!(got, at(&format!("{day}T00:00"), BERLIN).timestamp());
    }
}

#[test]
fn one_year_preview_is_fast() {
    let p = rich_plan();
    let c = catalog();
    let from = at("2027-01-01T00:00", BERLIN);
    let to = at("2028-01-01T00:00", BERLIN);
    let started = std::time::Instant::now();
    let segments = timeline(&p, None, &from, &to, Some("std"), &c);
    let took = started.elapsed();
    println!("{} Abschnitte in {took:?}", segments.len());
    assert!(segments.len() > 10_000);
    // Die Grenze gilt für den optimierten Bau; unoptimiert zählt nur, dass
    // nichts aus dem Ruder läuft.
    let limit = if cfg!(debug_assertions) { 30.0 } else { 1.0 };
    assert!(took.as_secs_f64() < limit, "{took:?}");
}

#[test]
fn rotation_of_the_default_alone_is_found() {
    let mut p = Plan {
        default: Some(list("t")),
        ..Plan::default()
    };
    p.playlists = vec![playlist(
        "t",
        30,
        Order::Listed,
        vec![design("morgen"), design("abend")],
    )];
    let now = at("2027-05-03T07:10", BERLIN);
    assert_eq!(next(&p, None, &now, 24), Some(local("2027-05-03T07:30")));
    p.default = Some(album("urlaub"));
    assert_eq!(next(&p, None, &now, 24), Some(local("2027-05-03T09:00")));
}

#[test]
fn pause_ending_exactly_at_the_horizon() {
    let ov = Override {
        show: OverrideShow::Hold { hold: true },
        until: Some(at("2027-05-03T08:00", BERLIN).timestamp()),
    };
    let now = at("2027-05-03T07:00", BERLIN);
    assert_eq!(
        next(&Plan::default(), Some(&ov), &now, 1),
        Some(local("2027-05-03T08:00"))
    );
}

/// Album `neu` mit `old` alten Fotos und den neuen zu ihrer Ortszeit, in
/// einer gemischten Playlist, die täglich wechselt.
fn mixed(old: usize, new: &[(&str, &str)], items: Vec<Show>) -> (Plan, eink_core::testing::MapCatalog) {
    let mut c = catalog();
    let mut photos: Vec<_> = (0..old).map(|i| key(&format!("alt{i:03}"), i as i64, None)).collect();
    photos.extend(new.iter().map(|(n, t)| key(n, at(t, BERLIN).timestamp().as_second(), None)));
    c.albums.insert("neu".into(), photos);
    let p = Plan { default: Some(list("m")), playlists: vec![playlist("m", 1440, Order::Shuffle, items)], ..Plan::default() };
    (p, c)
}

fn days(p: &Plan, c: &eink_core::testing::MapCatalog, from: &str, n: i64) -> Vec<String> {
    let start = at(from, BERLIN);
    (0..n).map(|i| shown(&resolve(p, None, &start.checked_add(jiff::Span::new().days(i)).unwrap(), None, c)).to_owned()).collect()
}

#[test]
fn a_new_photo_comes_with_the_next_change_and_only_once() {
    let (p, before) = mixed(200, &[], vec![album("neu")]);
    let (_, c) = mixed(200, &[("frisch", "2027-05-03T10:00")], vec![album("neu")]);
    // Am Tag selbst bleibt das Bild stehen.
    assert_eq!(days(&p, &c, "2027-05-03T10:01", 1), days(&p, &before, "2027-05-03T10:01", 1));
    let run = days(&p, &c, "2027-05-04T00:00", 60);
    assert_eq!(run[0], "frisch");
    assert!(!run[1..].contains(&"frisch".to_owned()));
    assert!(run.windows(2).all(|w| w[0] != w[1]));
    let late = at("2027-05-03T22:00", BERLIN);
    let next = next_change(&p, None, &late, None, &c, 48).unwrap();
    assert_eq!(next, at("2027-05-04T00:00", BERLIN).timestamp());
}

#[test]
fn an_import_of_200_shows_the_ten_newest_first() {
    let names: Vec<_> = (0..200).map(|i| (format!("n{i:03}"), format!("2027-05-03T10:{:02}:{:02}", i / 60, i % 60))).collect();
    let new: Vec<_> = names.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let (p, c) = mixed(50, &new, vec![album("neu")]);
    let run = days(&p, &c, "2027-05-04T12:00", 520);
    assert_eq!(run[..10], names[190..].iter().map(|n| n.0.clone()).collect::<Vec<_>>());
    let mut all = run;
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 250);
}

#[test]
fn between_other_pages_a_new_photo_waits_only_for_its_own_turn() {
    for order in [Order::Shuffle, Order::Listed] {
        let (mut p, c) = mixed(20, &[("frisch", "2027-05-03T10:00")], vec![design("morgen"), album("neu"), design("abend")]);
        p.playlists[0].order = order;
        let run = days(&p, &c, "2027-05-04T12:00", 30);
        let photos: Vec<_> = run.iter().filter(|n| *n != "morgen" && *n != "abend").collect();
        assert_eq!(photos.len(), 10);
        if order == Order::Shuffle {
            assert_eq!(photos[0], "frisch", "{run:?}");
        }
        assert!(photos.iter().filter(|n| **n == "frisch").count() <= 1);
    }
}

fn past(photos: &[(&str, &str)], source: &str) -> (Plan, eink_core::testing::MapCatalog) {
    let mut c = catalog();
    let keys = photos.iter().map(|(n, t)| key(n, 5, Some(at(t, BERLIN).timestamp().as_second()))).collect();
    c.albums.insert(source.into(), keys);
    (Plan { default: Some(album(source)), ..Plan::default() }, c)
}

#[test]
fn memories_change_at_midnight_and_fall_back_to_the_spare_album() {
    let seen = |p: &Plan, c: &_, t: &str| {
        let r = resolve(p, None, &at(t, BERLIN), None, c);
        (shown(&r).to_owned(), r.line.de)
    };
    let own = |n: &str, l: &str| (n.to_owned(), l.to_owned());
    let photos = [("juni", "2024-06-10T23:30"), ("elf", "2020-06-11T00:30")];
    let (p, c) = past(&photos, "erinnerungen:urlaub");
    assert_eq!(seen(&p, &c, "2027-06-10T23:59"), own("juni", "Heute vor 3 Jahren"));
    assert_eq!(seen(&p, &c, "2027-06-11T00:00"), own("elf", "Heute vor 7 Jahren"));
    let now = at("2027-06-10T22:00", BERLIN);
    assert_eq!(next_change(&p, None, &now, None, &c, 48), Some(at("2027-06-11T00:00", BERLIN).timestamp()));
    assert_eq!(seen(&p, &c, "2027-06-07T12:00"), own("juni", "Diese Woche vor 3 Jahren"));
    let (name, line) = seen(&p, &c, "2027-08-01T12:00");
    assert!(["a.jpg", "b.jpg", "c.jpg"].contains(&name.as_str()) && line.is_empty(), "{name} {line}");
    // Text aus, Ersatzalbum gelöscht: alle Fotos.
    let (p, c) = past(&photos, "erinnerungen-ohne:weg");
    assert_eq!(seen(&p, &c, "2027-06-10T12:00"), own("juni", ""));
    assert!(seen(&p, &c, "2027-08-01T12:00").0.ends_with(".jpg"));
}
