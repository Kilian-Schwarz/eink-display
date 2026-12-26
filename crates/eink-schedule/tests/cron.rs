//! Fälle aus der früheren Go-Fassung.

mod common;

use common::*;
use eink_schedule::cron_next;
use jiff::tz::{Offset, TimeZone};
use jiff::Zoned;

fn utc(text: &str) -> Zoned {
    at(text, "UTC")
}

fn check(spec: &str, from: Zoned, want: Zoned) {
    let got = cron_next(spec, &from).unwrap().unwrap();
    assert_eq!(
        got.timestamp(),
        want.timestamp(),
        "{spec} nach {from}: {got}"
    );
    assert_eq!(got.time_zone(), from.time_zone());
}

#[test]
fn invalid_specs() {
    for spec in [
        "",
        "* * * *",
        "* * * * * *",
        "60 * * * *",
        "* 24 * * *",
        "* * 0 * *",
        "* * 32 * *",
        "* * * 13 *",
        "* * * * 8",
        "*/0 * * * *",
        "5-1 * * * *",
        "a * * * *",
        "1-x * * * *",
        "1/b * * * *",
        "1, * * * *",
    ] {
        let err = cron_next(spec, &utc("2026-07-25T12:00")).expect_err(spec);
        assert!(err.starts_with("Zeitplan"), "{err}");
    }
}

#[test]
fn valid_specs() {
    for spec in [
        "* * * * *",
        "1 0 * * *",
        "*/5 * * * *",
        "0 0,12 * * *",
        "0 9-17 * * 1-5",
        "15 10 1,15 * *",
        "0 0 * * 7",
        "0 0-23/2 * * *",
    ] {
        assert!(
            cron_next(spec, &utc("2026-07-25T12:00")).unwrap().is_some(),
            "{spec}"
        );
    }
}

#[test]
fn daily_is_strictly_after() {
    let cet = TimeZone::fixed(Offset::constant(1));
    let z = |t: &str| {
        t.parse::<jiff::civil::DateTime>()
            .unwrap()
            .to_zoned(cet.clone())
            .unwrap()
    };
    check("1 0 * * *", z("2026-07-25T12:30"), z("2026-07-26T00:01"));
    check("1 0 * * *", z("2026-07-25T00:00:30"), z("2026-07-25T00:01"));
    check("1 0 * * *", z("2026-07-25T00:01"), z("2026-07-26T00:01"));
}

#[test]
fn simple_steps_and_rollover() {
    check(
        "*/5 * * * *",
        utc("2026-07-25T10:02"),
        utc("2026-07-25T10:05"),
    );
    check(
        "0 * * * *",
        utc("2026-07-25T10:30"),
        utc("2026-07-25T11:00"),
    );
    check(
        "0 0 1 * *",
        utc("2026-07-25T10:00"),
        utc("2026-08-01T00:00"),
    );
    check(
        "5/15 * * * *",
        utc("2026-07-25T10:06"),
        utc("2026-07-25T10:20"),
    );
    check(
        "5/15 * * * *",
        utc("2026-07-25T10:50"),
        utc("2026-07-25T11:05"),
    );
    check(
        "0 0 * 3 *",
        utc("2026-07-25T10:00"),
        utc("2027-03-01T00:00"),
    );
}

#[test]
fn weekdays() {
    check(
        "0 9 * * 1",
        utc("2026-07-25T12:00"),
        utc("2026-07-27T09:00"),
    );
    // Tag oder Wochentag, wenn beide angegeben sind.
    check(
        "0 0 1 * 1",
        utc("2026-07-25T12:00"),
        utc("2026-07-27T00:00"),
    );
    check(
        "0 0 1 * 1",
        utc("2026-07-27T12:00"),
        utc("2026-08-01T00:00"),
    );
    check(
        "0 0 * * 7",
        utc("2026-07-25T12:00"),
        utc("2026-07-26T00:00"),
    );
    check(
        "0 0 * * 0",
        utc("2026-07-25T12:00"),
        utc("2026-07-26T00:00"),
    );
}

#[test]
fn impossible_date_ends() {
    assert_eq!(cron_next("0 0 31 2 *", &utc("2026-01-01T00:00")), Ok(None));
    check(
        "0 0 29 2 *",
        utc("2026-01-01T00:00"),
        utc("2028-02-29T00:00"),
    );
}

#[test]
fn location_is_kept() {
    check(
        "1 0 * * *",
        at("2026-07-25T23:00", BERLIN),
        at("2026-07-26T00:01", BERLIN),
    );
}

#[test]
fn fall_back_terminates() {
    check(
        "1 0 * * *",
        at("2024-11-03T00:01", NEW_YORK),
        at("2024-11-04T00:01", NEW_YORK),
    );
}

#[test]
fn clock_changes_like_go() {
    // Die ausgefallene Uhrzeit entfällt an dem Tag.
    check(
        "30 2 * * *",
        at("2027-03-28T00:00", BERLIN),
        at("2027-03-29T02:30", BERLIN),
    );
    // Die doppelte löst zweimal aus.
    let first = cron_next("30 2 * * *", &at("2027-10-31T00:00", BERLIN))
        .unwrap()
        .unwrap();
    assert_eq!(first.timestamp(), ts("2027-10-31T02:30:00+02:00"));
    let second = cron_next("30 2 * * *", &first).unwrap().unwrap();
    assert_eq!(second.timestamp(), ts("2027-10-31T02:30:00+01:00"));
}

/// Feste Uhrzeiten aus der Oberfläche: mehrere Ausdrücke mit `;`.
#[test]
fn several_times() {
    let spec = "1 0 * * *;30 18 * * 1,2,3,4,5";
    // Der 25.12.2026 ist ein Freitag.
    check(spec, utc("2026-12-25T00:01"), utc("2026-12-25T18:30"));
    check(spec, utc("2026-12-25T18:30"), utc("2026-12-26T00:01"));
    check(spec, utc("2026-12-26T00:01"), utc("2026-12-27T00:01"));
    assert!(cron_next("1 0 * * *;", &utc("2026-12-25T00:00")).is_err());
    assert!(cron_next("1 0 * * *;x", &utc("2026-12-25T00:00")).is_err());
}

/// Umstellungstage in Berlin (28.03. und 31.10.2027).
#[test]
fn fixed_times_across_dst() {
    let berlin = |t: &str| at(t, "Europe/Berlin");
    // Uhrzeiten außerhalb der fehlenden Stunde bleiben Wanduhrzeit.
    for day in ["2027-03-28", "2027-10-31"] {
        check("1 0 * * *;30 7 * * *", berlin(&format!("{day}T00:01")), berlin(&format!("{day}T07:30")));
    }
    check("1 0 * * *", berlin("2027-03-28T00:01"), berlin("2027-03-29T00:01"));
    check("1 0 * * *", berlin("2027-10-31T00:01"), berlin("2027-11-01T00:01"));
    // 02:30 gibt es im Frühjahr nicht: an dem Tag fällt der Termin aus.
    check("30 2 * * *", berlin("2027-03-27T02:30"), berlin("2027-03-29T02:30"));
    // Im Herbst kommt sie zweimal, eine Stunde auseinander.
    let first = cron_next("30 2 * * *", &berlin("2027-10-31T00:00")).unwrap().unwrap();
    let second = cron_next("30 2 * * *", &first).unwrap().unwrap();
    assert_eq!(second.timestamp().as_second() - first.timestamp().as_second(), 3600);
    check("30 2 * * *", second, berlin("2027-11-01T02:30"));
}
