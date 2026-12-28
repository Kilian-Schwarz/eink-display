//! Mischen, Prüfung, Überschneidungen und Ruhezeit.

mod common;

use common::*;
use eink_core::{Order, Plan, Weekday, When};
use eink_schedule::{in_quiet, overlaps, rotation_index, validate};

#[test]
fn every_round_shows_each_once_and_never_twice_in_a_row() {
    for n in 1..=40usize {
        for seed in ["a", "mix", "urlaub", "7f3a"] {
            let mut last = None;
            for round in -20i64..60 {
                let cycle: Vec<usize> = (0..n)
                    .map(|k| rotation_index(seed, round * n as i64 + k as i64, n, Order::Shuffle))
                    .collect();
                let mut sorted = cycle.clone();
                sorted.sort();
                assert!(
                    sorted.iter().copied().eq(0..n),
                    "n={n} Runde {round}: {cycle:?}"
                );
                for i in cycle {
                    assert!(n == 1 || last != Some(i), "n={n} {seed} Runde {round}");
                    last = Some(i);
                }
            }
        }
    }
}

#[test]
fn shuffle_really_shuffles_and_is_stable() {
    let round = |seed: &str, cycle: i64| -> Vec<usize> {
        (0..10)
            .map(|k| rotation_index(seed, cycle * 10 + k, 10, Order::Shuffle))
            .collect()
    };
    assert_eq!(round("a", 5), round("a", 5));
    assert_ne!(round("a", 5), round("a", 6));
    assert_ne!(round("a", 5), round("b", 5));
    assert_ne!(round("a", 5), (0..10).collect::<Vec<_>>());
}

#[test]
fn listed_counts_through() {
    let got: Vec<usize> = (-3..4)
        .map(|r| rotation_index("x", r, 3, Order::Listed))
        .collect();
    assert_eq!(got, [0, 1, 2, 0, 1, 2, 0]);
    assert_eq!(rotation_index("x", 7, 3, Order::Date), 1);
    assert_eq!(rotation_index("x", 7, 0, Order::Shuffle), 0);
}

#[test]
fn good_plans_pass() {
    assert_eq!(validate(&Plan::default()), Ok(()));
    let mut p = rich_plan();
    p.playlists[0].every_minutes = 2880;
    assert_eq!(validate(&p), Ok(()));
}

#[test]
fn problems_are_named_with_their_place() {
    let mut p = plan(vec![
        entry("a", list("fehlt"), daily("08:00", "08:00")),
        entry("a", design(""), daily("8 Uhr", "09:00")),
        entry(
            "",
            album("x"),
            when(dates("2027-02-30", "2027-03-01", false), &[], None),
        ),
        entry(
            "d",
            album("x"),
            when(dates("2027-03-02", "2027-03-01", false), &[], None),
        ),
        entry(
            "e",
            album("x"),
            when(dates("13-01", "01-01", true), &[], None),
        ),
    ]);
    p.version = 2;
    p.default = Some(photo(""));
    p.playlists = vec![
        playlist("l", 7, Order::Listed, vec![]),
        playlist("l", 0, Order::Listed, vec![list("l"), photo("")]),
    ];
    let paths: Vec<String> = validate(&p)
        .unwrap_err()
        .into_iter()
        .inspect(|x| assert!(x.message.de.ends_with('.'), "{:?}", x.message))
        .map(|x| x.path)
        .collect();
    assert_eq!(
        paths,
        [
            "version",
            "default",
            "playlists[0].every_minutes",
            "playlists[0].items",
            "playlists[1].id",
            "playlists[1].every_minutes",
            "playlists[1].items[0]",
            "playlists[1].items[1]",
            "entries[0].show",
            "entries[0].when.time",
            "entries[1].id",
            "entries[1].show",
            "entries[1].when.time",
            "entries[2].id",
            "entries[2].when.dates",
            "entries[3].when.dates",
            "entries[4].when.dates",
        ]
    );
    let problems = validate(&p).unwrap_err();
    assert_eq!(problems[15].message.de, "Das Ende liegt vor dem Anfang.");
    assert_eq!(problems[14].message.de, "Dieses Datum gibt es nicht.");
}

fn hit(a: When, b: When) -> bool {
    let p = plan(vec![entry("a", design("x"), a), entry("b", design("y"), b)]);
    let got = overlaps(&p);
    if !got.is_empty() {
        assert_eq!(got, [("a".to_owned(), "b".to_owned())]);
    }
    !got.is_empty()
}

#[test]
fn overlapping_times_and_days() {
    use Weekday::*;
    assert!(hit(daily("06:00", "09:00"), daily("08:59", "10:00")));
    assert!(!hit(daily("06:00", "09:00"), daily("09:00", "10:00")));
    assert!(!hit(daily("09:00", "10:00"), daily("06:00", "09:00")));
    assert!(!hit(when(None, &[Mo], None), when(None, &[Tu], None)));
    // Nachtfenster reicht in den Folgetag.
    assert!(hit(
        when(None, &[Sa], time("23:00", "03:00")),
        when(None, &[Su], time("02:00", "04:00"))
    ));
    assert!(hit(
        when(None, &[Su], time("02:00", "04:00")),
        when(None, &[Sa], time("23:00", "03:00"))
    ));
    assert!(!hit(
        when(None, &[Sa], time("23:00", "03:00")),
        when(None, &[Su], time("03:00", "04:00"))
    ));
    assert!(!hit(
        when(None, &[Sa], time("23:00", "03:00")),
        when(None, &[Sa], time("02:00", "04:00"))
    ));
}

#[test]
fn overlapping_dates() {
    use Weekday::*;
    let d = |f, t, y| when(dates(f, t, y), &[], None);
    assert!(hit(
        d("12-24", "12-26", true),
        d("2027-12-26", "2027-12-30", false)
    ));
    assert!(!hit(
        d("12-24", "12-26", true),
        d("2027-12-27", "2027-12-30", false)
    ));
    assert!(hit(d("12-30", "01-02", true), d("01-02", "01-05", true)));
    assert!(!hit(d("12-30", "01-02", true), d("01-03", "01-05", true)));
    assert!(hit(d("02-29", "02-29", true), d("02-28", "02-28", true)));
    // Der 24.12.2027 ist ein Freitag.
    assert!(hit(
        d("2027-12-24", "2027-12-24", false),
        when(dates("12-01", "12-31", true), &[Fr], None)
    ));
    assert!(!hit(
        d("2027-12-24", "2027-12-24", false),
        when(dates("12-01", "12-31", true), &[Mo], None)
    ));
}

#[test]
fn occasion_over_weekly_is_not_reported() {
    assert!(!hit(
        when(dates("12-24", "12-26", true), &[], None),
        daily("06:00", "09:00")
    ));
}

#[test]
fn disabled_entries_do_not_overlap() {
    let mut p = plan(vec![
        entry("a", design("x"), daily("06:00", "09:00")),
        entry("b", design("y"), daily("06:00", "09:00")),
    ]);
    p.entries[0].enabled = false;
    assert!(overlaps(&p).is_empty());
}

#[test]
fn quiet_hours() {
    let q = |s: &str, e: &str, t: &str| in_quiet(s, e, &at(&format!("2027-05-03T{t}"), BERLIN));
    assert!(!q("23:00", "06:00", "22:59"));
    assert!(q("23:00", "06:00", "23:00"));
    assert!(q("23:00", "06:00", "05:59"));
    assert!(!q("23:00", "06:00", "06:00"));
    assert!(!q("12:00", "14:00", "11:59"));
    assert!(q("12:00", "14:00", "12:00"));
    assert!(!q("12:00", "14:00", "14:00"));
    assert!(!q("", "", "03:00"));
    assert!(!q("06:00", "06:00", "06:00"));
    assert!(!q("06:00", "06:00", "07:00"));
    assert!(!q("24:00", "06:00", "03:00"));
}
