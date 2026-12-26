//! `next_change` und `timeline` gegen Durchprobieren jeder Minute, 400 Tage in
//! zwei Zeitzonen. Jeder Test nimmt einen Abschnitt, damit sie nebeneinander
//! laufen.

mod common;

use common::*;
use eink_core::{Override, OverrideShow, Plan, Resolved};
use eink_schedule::{next_change, resolve, timeline};
use jiff::tz::TimeZone;
use jiff::Timestamp;

const DAYS: i64 = 400;
const CHUNKS: i64 = 8;
/// Minuten hinter dem Abschnitt, damit auch dessen letzter Wechsel bekannt ist.
const AHEAD: i64 = 21 * 1440;

fn start() -> i64 {
    ts("2027-10-15T00:00:00Z").as_second()
}

/// Prüft jede Minute von Abschnitt `chunk` (50 Tage).
fn compare(plan: &Plan, ov: Option<&Override>, zone: &str, chunk: i64, horizon_h: u32) {
    let cat = catalog();
    let tz = TimeZone::get(zone).unwrap();
    let len = DAYS / CHUNKS * 1440;
    let first = start() + chunk * len * 60;
    let at = |i: i64| Timestamp::from_second(first + i * 60).unwrap();

    let all: Vec<Resolved> = (0..len + AHEAD)
        .map(|i| resolve(plan, ov, &at(i).to_zoned(tz.clone()), Some("std"), &cat))
        .collect();
    // Nächste Minute mit anderem Ergebnis, von hinten.
    let mut next = vec![None; all.len()];
    for i in (0..all.len() - 1).rev() {
        next[i] = if all[i + 1] != all[i] {
            Some(i as i64 + 1)
        } else {
            next[i + 1]
        };
    }

    let horizon = i64::from(horizon_h) * 60;
    assert!(horizon <= AHEAD);
    let mut found = 0;
    for i in 0..len {
        let expected = next[i as usize].filter(|n| n - i <= horizon).map(at);
        found += i64::from(expected.is_some());
        let now = at(i).to_zoned(tz.clone());
        let got = next_change(plan, ov, &now, Some("std"), &cat, horizon_h);
        assert_eq!(got, expected, "next_change ab {now}");
    }
    // Der weitmaschige Plan hat Abschnitte ganz ohne Wechsel.
    assert!(found > 0 || horizon_h > 48);

    let (from, to) = (at(0).to_zoned(tz.clone()), at(len).to_zoned(tz.clone()));
    let segments = timeline(plan, ov, &from, &to, Some("std"), &cat);
    assert_eq!(segments.first().unwrap().from, at(0));
    assert_eq!(segments.last().unwrap().to, at(len));
    let mut i = 0;
    for (k, s) in segments.iter().enumerate() {
        assert!(s.from < s.to, "leerer Abschnitt ab {}", s.from);
        if k > 0 {
            assert_eq!(segments[k - 1].to, s.from, "Lücke");
            assert_ne!(segments[k - 1].resolved, s.resolved, "unnötig geteilt");
        }
        while i < len && at(i) < s.to {
            assert_eq!(all[i as usize], s.resolved, "timeline bei {}", at(i));
            i += 1;
        }
    }
    assert_eq!(i, len);
}

macro_rules! chunks {
    ($($name:ident: $plan:ident, $zone:ident, $chunk:literal, $horizon:literal;)*) => {$(
        #[test]
        fn $name() {
            compare(&$plan(), None, $zone, $chunk, $horizon);
        }
    )*};
}

chunks! {
    rich_berlin_0: rich_plan, BERLIN, 0, 48;
    rich_berlin_1: rich_plan, BERLIN, 1, 48;
    rich_berlin_2: rich_plan, BERLIN, 2, 48;
    rich_berlin_3: rich_plan, BERLIN, 3, 48;
    rich_berlin_4: rich_plan, BERLIN, 4, 48;
    rich_berlin_5: rich_plan, BERLIN, 5, 48;
    rich_berlin_6: rich_plan, BERLIN, 6, 48;
    rich_berlin_7: rich_plan, BERLIN, 7, 48;
    rich_new_york_0: rich_plan, NEW_YORK, 0, 48;
    rich_new_york_1: rich_plan, NEW_YORK, 1, 48;
    rich_new_york_2: rich_plan, NEW_YORK, 2, 48;
    rich_new_york_3: rich_plan, NEW_YORK, 3, 48;
    rich_new_york_4: rich_plan, NEW_YORK, 4, 48;
    rich_new_york_5: rich_plan, NEW_YORK, 5, 48;
    rich_new_york_6: rich_plan, NEW_YORK, 6, 48;
    rich_new_york_7: rich_plan, NEW_YORK, 7, 48;
    sparse_berlin_0: sparse_plan, BERLIN, 0, 480;
    sparse_berlin_1: sparse_plan, BERLIN, 1, 480;
    sparse_berlin_2: sparse_plan, BERLIN, 2, 480;
    sparse_berlin_3: sparse_plan, BERLIN, 3, 480;
    sparse_berlin_4: sparse_plan, BERLIN, 4, 480;
    sparse_berlin_5: sparse_plan, BERLIN, 5, 480;
    sparse_berlin_6: sparse_plan, BERLIN, 6, 480;
    sparse_berlin_7: sparse_plan, BERLIN, 7, 480;
    sparse_new_york_0: sparse_plan, NEW_YORK, 0, 480;
    sparse_new_york_1: sparse_plan, NEW_YORK, 1, 480;
    sparse_new_york_2: sparse_plan, NEW_YORK, 2, 480;
    sparse_new_york_3: sparse_plan, NEW_YORK, 3, 480;
    sparse_new_york_4: sparse_plan, NEW_YORK, 4, 480;
    sparse_new_york_5: sparse_plan, NEW_YORK, 5, 480;
    sparse_new_york_6: sparse_plan, NEW_YORK, 6, 480;
    sparse_new_york_7: sparse_plan, NEW_YORK, 7, 480;
}

/// "Jetzt anzeigen" mit rotierendem Album, das mitten in einem Abschnitt endet.
fn until_mid_range() -> Override {
    Override {
        show: OverrideShow::Show(album("urlaub")),
        until: Some(ts("2027-11-07T06:07:00Z")),
    }
}

#[test]
fn override_until_berlin() {
    compare(&rich_plan(), Some(&until_mid_range()), BERLIN, 0, 48);
}

#[test]
fn override_until_new_york() {
    compare(&sparse_plan(), Some(&until_mid_range()), NEW_YORK, 0, 480);
}
