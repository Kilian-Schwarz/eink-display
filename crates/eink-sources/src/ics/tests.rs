use super::*;
use eink_core::EventTime::{AllDay, Timed};

fn berlin() -> TimeZone {
    TimeZone::get("Europe/Berlin").unwrap()
}

fn at(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn read(bytes: &[u8], from: &str, to: &str) -> Vec<Event> {
    events(bytes, at(from), at(to), &berlin()).unwrap()
}

fn calendar(body: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\n{}\r\nEND:VCALENDAR\r\n",
        body.trim().replace('\n', "\r\n")
    )
}

fn event(body: &str) -> String {
    calendar(&format!(
        "BEGIN:VEVENT\nUID:a\nSUMMARY:T\n{}\nEND:VEVENT",
        body.trim()
    ))
}

/// Eine Zeile je Termin, Zeiten in Berlin.
fn show(events: &[Event]) -> Vec<String> {
    let local = |t: &Timestamp| t.to_zoned(berlin()).strftime("%Y-%m-%d %H:%M").to_string();
    events
        .iter()
        .map(|e| match &e.when {
            AllDay { from, to_incl } if from == to_incl => format!("{from} {}", e.title),
            AllDay { from, to_incl } => format!("{from}..{to_incl} {}", e.title),
            Timed { start, end } => {
                format!(
                    "{}+{} {}",
                    local(start),
                    (end.as_second() - start.as_second()) / 60,
                    e.title
                )
            }
        })
        .collect()
}

fn year(ics: &str) -> Vec<String> {
    show(&read(
        ics.as_bytes(),
        "2026-01-01T00:00:00+01:00",
        "2027-01-01T00:00:00+01:00",
    ))
}

/// Alle Termine einer Regel als `MM-TT` ab Beginn, höchstens `n`.
fn rule_days(start: &str, rule: &str, n: usize) -> Vec<String> {
    let ics = event(&format!("DTSTART:{start}\nRRULE:{rule}"));
    let all = read(
        ics.as_bytes(),
        "1990-01-01T00:00:00Z",
        "2040-01-01T00:00:00Z",
    );
    show(&all)
        .into_iter()
        .take(n)
        .map(|s| s[..10].to_owned())
        .collect()
}

#[test]
fn single_events_and_running_ones() {
    let ics = calendar(
        "BEGIN:VEVENT
UID:1
SUMMARY:Läuft noch
DTSTART;TZID=Europe/Berlin:20260601T080000
DTEND;TZID=Europe/Berlin:20260601T180000
END:VEVENT
BEGIN:VEVENT
UID:2
SUMMARY:Vorbei
DTSTART;TZID=Europe/Berlin:20260601T080000
DTEND;TZID=Europe/Berlin:20260601T120000
END:VEVENT
BEGIN:VEVENT
UID:3
SUMMARY:Heute ganztägig
DTSTART;VALUE=DATE:20260601
DTEND;VALUE=DATE:20260602
END:VEVENT
BEGIN:VEVENT
UID:4
SUMMARY:Urlaub
DTSTART;VALUE=DATE:20260525
DTEND;VALUE=DATE:20260606
END:VEVENT
BEGIN:VEVENT
UID:5
SUMMARY:Gestern
DTSTART;VALUE=DATE:20260531
END:VEVENT
BEGIN:VEVENT
UID:6
SUMMARY:Zu spät
DTSTART;VALUE=DATE:20260603
END:VEVENT",
    );
    let got = read(
        ics.as_bytes(),
        "2026-06-01T12:00:00+02:00",
        "2026-06-03T00:00:00+02:00",
    );
    assert_eq!(
        show(&got),
        [
            "2026-05-25..2026-06-05 Urlaub",
            "2026-06-01 Heute ganztägig",
            "2026-06-01 08:00+600 Läuft noch"
        ]
    );
}

#[test]
fn zones() {
    for (start, want) in [
        ("DTSTART:20261224T120000Z", "13:00"),
        ("DTSTART:20260724T120000Z", "14:00"),
        ("DTSTART:20261224T120000", "12:00"),
        ("DTSTART;TZID=America/New_York:20261224T120000", "18:00"),
        ("DTSTART;TZID=\"America/New_York\":20261224T120000", "18:00"),
        (
            "DTSTART;TZID=Eastern Standard Time:20261224T120000",
            "18:00",
        ),
        (
            "DTSTART;TZID=/example.org/20260101_1/America/New_York:20261224T120000",
            "18:00",
        ),
        (
            "DTSTART;TZID=tzone://Microsoft/Utc:20261224T120000",
            "13:00",
        ),
        (
            "DTSTART;TZID=(UTC+01:00) Amsterdam, Berlin:20260724T120000",
            "12:00",
        ),
        (
            "DTSTART;TZID=\"(UTC+05:30) Chennai\":20261224T120000",
            "07:30",
        ),
        ("DTSTART;TZID=GMT-0500:20261224T120000", "18:00"),
        ("DTSTART;TZID=Unbekannt:20261224T120000", "12:00"),
        ("DTSTART:2026-12-24T12:00:00+03:00", "10:00"),
        ("DTSTART;TZID=Europe/Berlin:20261224T1200", "12:00"),
    ] {
        let got = year(&event(start));
        assert_eq!(got.len(), 1, "{start}");
        assert_eq!(&got[0][11..16], want, "{start}");
    }
}

#[test]
fn zone_described_in_the_file() {
    let zone = "BEGIN:VTIMEZONE
TZID:Büro
BEGIN:STANDARD
DTSTART:16010101T030000
RRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10
TZOFFSETFROM:+0200
TZOFFSETTO:+0100
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:16010101T020000
RRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3
TZOFFSETFROM:+0100
TZOFFSETTO:+0200
END:DAYLIGHT
END:VTIMEZONE";
    // Winter, Sommer, fehlende Stunde, doppelte Stunde: alles wie in Berlin.
    let times = [
        "20260115T090000",
        "20260715T090000",
        "20260329T023000",
        "20261025T023000",
    ];
    let list = |tz: &str| -> String {
        times
            .iter()
            .map(|t| {
                format!("BEGIN:VEVENT\nUID:{t}\nSUMMARY:x\nDTSTART;TZID={tz}:{t}\nEND:VEVENT\n")
            })
            .collect()
    };
    let want = year(&calendar(&list("Europe/Berlin")));
    assert_eq!(want.len(), 4);
    // Die Beschreibung darf auch hinter den Terminen stehen.
    assert_eq!(year(&calendar(&format!("{zone}\n{}", list("Büro")))), want);
    assert_eq!(year(&calendar(&format!("{}{zone}", list("Büro")))), want);
}

#[test]
fn clock_changes() {
    // 09:00 bleibt 09:00, die Nachtschicht endet immer um 06:00.
    let ics = event("DTSTART;TZID=Europe/Berlin:20260328T220000\nDTEND;TZID=Europe/Berlin:20260329T060000\nRRULE:FREQ=DAILY;COUNT=2");
    assert_eq!(
        year(&ics),
        ["2026-03-28 22:00+420 T", "2026-03-29 22:00+480 T"]
    );
    // 02:30 gibt es am 29. März nicht: verschoben, aber gleich lang.
    let ics = event("DTSTART;TZID=Europe/Berlin:20260328T023000\nDTEND;TZID=Europe/Berlin:20260328T030000\nRRULE:FREQ=DAILY;COUNT=2");
    assert_eq!(
        year(&ics),
        ["2026-03-28 02:30+30 T", "2026-03-29 03:30+30 T"]
    );
    // Eine Dauer in Stunden bleibt dagegen gleich lang.
    let ics = event("DTSTART;TZID=Europe/Berlin:20260328T220000\nDURATION:PT8H");
    assert_eq!(year(&ics), ["2026-03-28 22:00+480 T"]);
}

#[test]
fn examples_from_rfc_5545() {
    for (start, rule, want) in [
        (
            "19970902T090000",
            "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO;UNTIL=19990101",
            "1997-09-02 1997-09-07 1997-09-16 1997-09-21",
        ),
        (
            "19970805T090000",
            "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO",
            "1997-08-05 1997-08-10 1997-08-19 1997-08-24",
        ),
        (
            "19970805T090000",
            "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU",
            "1997-08-05 1997-08-17 1997-08-19 1997-08-31",
        ),
        (
            "19970905T090000",
            "FREQ=MONTHLY;COUNT=4;BYDAY=1FR",
            "1997-09-05 1997-10-03 1997-11-07 1997-12-05",
        ),
        (
            "19970907T090000",
            "FREQ=MONTHLY;INTERVAL=2;COUNT=5;BYDAY=1SU,-1SU",
            "1997-09-07 1997-09-28 1997-11-02 1997-11-30 1998-01-04",
        ),
        (
            "19970928T090000",
            "FREQ=MONTHLY;BYMONTHDAY=-3",
            "1997-09-28 1997-10-29 1997-11-28 1997-12-29",
        ),
        (
            "19970101T090000",
            "FREQ=YEARLY;INTERVAL=3;COUNT=4;BYYEARDAY=1,100,200",
            "1997-01-01 1997-04-10 1997-07-19 2000-01-01",
        ),
        (
            "19970519T090000",
            "FREQ=YEARLY;BYDAY=20MO",
            "1997-05-19 1998-05-18 1999-05-17",
        ),
        (
            "19970512T090000",
            "FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO",
            "1997-05-12 1998-05-11 1999-05-17",
        ),
        (
            "19980213T090000",
            "FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13",
            "1998-02-13 1998-03-13 1998-11-13 1999-08-13",
        ),
        (
            "19961105T090000",
            "FREQ=YEARLY;INTERVAL=4;BYMONTH=11;BYDAY=TU;BYMONTHDAY=2,3,4,5,6,7,8",
            "1996-11-05 2000-11-07 2004-11-02",
        ),
        (
            "19970904T090000",
            "FREQ=MONTHLY;COUNT=3;BYDAY=TU,WE,TH;BYSETPOS=3",
            "1997-09-04 1997-10-07 1997-11-06",
        ),
        (
            "19970929T090000",
            "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-2",
            "1997-09-29 1997-10-30 1997-11-27 1997-12-30",
        ),
        (
            "20070115T090000",
            "FREQ=MONTHLY;BYMONTHDAY=15,30;COUNT=5",
            "2007-01-15 2007-01-30 2007-02-15 2007-03-15 2007-03-30",
        ),
        (
            "20240229T090000",
            "FREQ=YEARLY",
            "2024-02-29 2028-02-29 2032-02-29",
        ),
        // Ohne Tagesangabe gilt der Wochentag des ersten Termins.
        (
            "19970512T090000",
            "FREQ=YEARLY;BYWEEKNO=20",
            "1997-05-12 1998-05-11 1999-05-17",
        ),
        // Mit und ohne Nummer gemischt: beides gilt.
        (
            "20260105T090000",
            "FREQ=MONTHLY;BYDAY=MO,1FR;BYMONTHDAY=1,2,3,4,5,6,7",
            "2026-01-05 2026-02-02 2026-02-06 2026-03-02 2026-03-06",
        ),
    ] {
        let want: Vec<&str> = want.split(' ').collect();
        assert_eq!(rule_days(start, rule, want.len()), want, "{rule}");
    }
}

#[test]
fn first_event_always_counts() {
    // Der 1. Januar 2026 ist ein Donnerstag.
    assert_eq!(
        rule_days("20260101T090000", "FREQ=WEEKLY;BYDAY=MO;COUNT=3", 9),
        ["2026-01-01", "2026-01-05", "2026-01-12"]
    );
}

#[test]
fn end_of_series() {
    let count = |rule: &str| rule_days("20260101T200000", rule, 99).len();
    assert_eq!(count("FREQ=DAILY;UNTIL=20260103T190000Z"), 3);
    assert_eq!(count("FREQ=DAILY;UNTIL=20260103T185959Z"), 2);
    // Ohne Zone und als reines Datum, beides verbreitet.
    assert_eq!(count("FREQ=DAILY;UNTIL=20260103T200000"), 3);
    assert_eq!(count("FREQ=DAILY;UNTIL=20260103"), 3);
    assert_eq!(count("FREQ=DAILY;UNTIL=20260103Txx"), 3);
    assert_eq!(count("FREQ=DAILY;UNTIL=kaputt"), 1);
    assert_eq!(count("FREQ=NIE"), 1);

    let all_day = |until: &str| {
        year(&event(&format!(
            "DTSTART;VALUE=DATE:20260101\nRRULE:FREQ=DAILY;UNTIL={until}"
        )))
        .len()
    };
    assert_eq!(all_day("20260103"), 3);
    assert_eq!(all_day("20260102T230000Z"), 3);
    assert_eq!(all_day("20260103T000000Z"), 3);
}

#[test]
fn exceptions_and_additions() {
    let ics = event(
        "DTSTART;TZID=Europe/Berlin:20260105T090000
DTEND;TZID=Europe/Berlin:20260105T100000
RRULE:FREQ=DAILY;COUNT=8
EXDATE;TZID=Europe/Berlin:20260106T090000,20260107T090000
EXDATE:20260108T080000Z
EXDATE;VALUE=DATE:20260109
EXDATE:20260110T090000
RDATE:20260201T080000Z
RDATE;VALUE=PERIOD:20260202T080000Z/PT3H,20260203T080000Z/20260203T083000Z
RDATE;VALUE=DATE:20260204",
    );
    assert_eq!(
        year(&ics),
        [
            "2026-01-05 09:00+60 T",
            "2026-01-11 09:00+60 T",
            "2026-01-12 09:00+60 T",
            "2026-02-01 09:00+60 T",
            "2026-02-02 09:00+180 T",
            "2026-02-03 09:00+30 T",
            "2026-02-04 09:00+60 T"
        ]
    );
}

#[test]
fn changed_and_cancelled_instances() {
    let master = "BEGIN:VEVENT
UID:s
SUMMARY:Probe
DTSTART;TZID=Europe/Berlin:20260105T190000
DTEND;TZID=Europe/Berlin:20260105T200000
RRULE:FREQ=WEEKLY;COUNT=4
END:VEVENT";
    let moved = "BEGIN:VEVENT
UID:s
RECURRENCE-ID:20260112T180000Z
SUMMARY:Probe verlegt
DTSTART;TZID=Europe/Berlin:20260113T180000
DTEND;TZID=Europe/Berlin:20260113T190000
END:VEVENT";
    let cancelled = "BEGIN:VEVENT
UID:s
RECURRENCE-ID;TZID=Europe/Berlin:20260119T190000
STATUS:CANCELLED
SUMMARY:Probe
DTSTART;TZID=Europe/Berlin:20260119T190000
END:VEVENT";
    let want = [
        "2026-01-05 19:00+60 Probe",
        "2026-01-13 18:00+60 Probe verlegt",
        "2026-01-26 19:00+60 Probe",
    ];
    assert_eq!(
        year(&calendar(&format!("{master}\n{moved}\n{cancelled}"))),
        want
    );
    assert_eq!(
        year(&calendar(&format!("{cancelled}\n{moved}\n{master}"))),
        want
    );

    let following = moved.replace("RECURRENCE-ID:", "RECURRENCE-ID;RANGE=THISANDFUTURE:");
    assert_eq!(
        year(&calendar(&format!("{master}\n{following}"))),
        [
            "2026-01-05 19:00+60 Probe",
            "2026-01-13 18:00+60 Probe verlegt",
            "2026-01-20 18:00+60 Probe verlegt",
            "2026-01-27 18:00+60 Probe verlegt"
        ]
    );
}

#[test]
fn all_day_series_with_changes() {
    let ics = calendar(
        "BEGIN:VEVENT
UID:s
SUMMARY:Müll
DTSTART;VALUE=DATE:20260105
RRULE:FREQ=WEEKLY;COUNT=4
EXDATE:20260112T000000
END:VEVENT
BEGIN:VEVENT
UID:s
RECURRENCE-ID;VALUE=DATE:20260119
SUMMARY:Müll verschoben
DTSTART;VALUE=DATE:20260120
END:VEVENT",
    );
    assert_eq!(
        year(&ics),
        [
            "2026-01-05 Müll",
            "2026-01-20 Müll verschoben",
            "2026-01-26 Müll"
        ]
    );
}

#[test]
fn higher_sequence_wins() {
    let one = |seq: u32, day: u32| {
        format!("BEGIN:VEVENT\nUID:s\nSUMMARY:V{seq}\nSEQUENCE:{seq}\nDTSTART;VALUE=DATE:202601{day}\nEND:VEVENT")
    };
    let ics = calendar(&format!("{}\n{}\n{}", one(1, 11), one(3, 13), one(2, 12)));
    assert_eq!(year(&ics), ["2026-01-13 V3"]);
}

#[test]
fn texts() {
    let ics = "BEGIN:VCALENDAR
BEGIN:VEVENT
UID:a
SUMMARY;LANGUAGE=de;X-A=\"b:c\":Kuchen\\, Tee\\; und\\nmehr \\\\ L
 ä
\tnge
LOCATION:Musterweg 1\\n12345 Musterstadt\\n
DTSTART;TZID=\"Europe/
 Berlin\":20260110T100000
BEGIN:VALARM
SUMMARY:Erinnerung
DURATION:PT5M
END:VALARM
END:VEVENT
END:VCALENDAR
";
    for text in [
        ics.to_owned(),
        ics.replace('\n', "\r\n"),
        ics.replace('\n', "\r\r\n"),
        format!("\u{feff}{ics}"),
    ] {
        let got = read(
            text.as_bytes(),
            "2026-01-01T00:00:00Z",
            "2027-01-01T00:00:00Z",
        );
        assert_eq!(
            show(&got),
            ["2026-01-10 10:00+0 Kuchen, Tee; und mehr \\ Länge"]
        );
        assert_eq!(got[0].location, "Musterweg 1, 12345 Musterstadt");
    }
    assert_eq!(
        year(&calendar("BEGIN:VEVENT\nDTSTART:20260110\nEND:VEVENT")),
        ["2026-01-10 Ohne Titel"]
    );
}

#[test]
fn characters_split_by_folding_and_cp1252() {
    // Umbruch mitten im „ä“.
    let mut split =
        b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:20260110\r\nSUMMARY:B\xC3\r\n \xA4r".to_vec();
    split.extend(b"\r\nEND:VEVENT\r\nEND:VCALENDAR");
    let window = ("2026-01-01T00:00:00Z", "2027-01-01T00:00:00Z");
    assert_eq!(show(&read(&split, window.0, window.1)), ["2026-01-10 Bär"]);
    let old = b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20260110\nSUMMARY:B\xE4r 5 \x80 Caf\xE9\nEND:VEVENT\nEND:VCALENDAR";
    assert_eq!(
        show(&read(old, window.0, window.1)),
        ["2026-01-10 Bär 5 € Café"]
    );
}

#[test]
fn broken_files_keep_readable_events() {
    let ics = "BEGIN:VCALENDAR
Unsinn ohne Doppelpunkt
BEGIN:VEVENT
SUMMARY:Ohne Beginn
END:VEVENT
BEGIN:VEVENT
SUMMARY:Unmöglich
DTSTART:20260231T100000
END:VEVENT
BEGIN:VEVENT
SUMMARY:Ohne Ende-Zeile
DTSTART:20260201T100000
BEGIN:VEVENT
SUMMARY:Ende vor Beginn
DTSTART:20260202T100000
DTEND:20260202T090000
END:VEVENT
BEGIN:VEVENT
SUMMARY:Ende gleich Beginn
DTSTART;VALUE=DATE:20260203
DTEND;VALUE=DATE:20260203
END:VEVENT
BEGIN:VEVENT
SUMMARY:Regel mit Unsinn
DTSTART:20260204T100000
RRULE:FREQ=DAILY;COUNT=2;INTERVAL=0;BYMONTHDAY=99;BYDAY=XX;;FOO
END:VEVENT
BEGIN:VEVENT
SUMMARY:Abgeschnitten
DTSTART:20260206T100000
LOCATION:Mus";
    let got = read(
        ics.as_bytes(),
        "2026-01-01T00:00:00Z",
        "2027-01-01T00:00:00Z",
    );
    assert_eq!(
        show(&got),
        [
            "2026-02-01 10:00+0 Ohne Ende-Zeile",
            "2026-02-02 10:00+0 Ende vor Beginn",
            "2026-02-03 Ende gleich Beginn",
            "2026-02-04 10:00+0 Regel mit Unsinn",
            "2026-02-05 10:00+0 Regel mit Unsinn",
            "2026-02-06 10:00+0 Abgeschnitten"
        ]
    );
    assert_eq!(got[5].location, "");
}

#[test]
fn outlook_all_day() {
    for (start, end) in [
        (
            "DTSTART;TZID=W. Europe Standard Time:20260510T000000",
            "DTEND;TZID=W. Europe Standard Time:20260512T000000",
        ),
        ("DTSTART:20260509T220000Z", "DTEND:20260511T220000Z"),
    ] {
        let ics = event(&format!("{start}\n{end}\nX-MICROSOFT-CDO-ALLDAYEVENT:TRUE"));
        assert_eq!(year(&ics), ["2026-05-10..2026-05-11 T"]);
    }
}

#[test]
fn not_a_calendar() {
    let get = |b: &[u8]| {
        events(
            b,
            at("2026-01-01T00:00:00Z"),
            at("2027-01-01T00:00:00Z"),
            &berlin(),
        )
    };
    assert_eq!(get(b""), Err(FetchError::Invalid));
    assert_eq!(
        get(b"<!DOCTYPE html>\n<title>Anmelden: bitte</title>"),
        Err(FetchError::Invalid)
    );
    assert_eq!(get(b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n"), Ok(vec![]));
}

/// Absichtlich teure Regeln enden in vertretbarer Zeit und Größe.
#[test]
fn hostile_rules() {
    let started = std::time::Instant::now();
    let got = year(&event("DTSTART:20260101T000000\nRRULE:FREQ=SECONDLY"));
    assert_eq!(got.len(), MAX_EVENTS);
    for rule in [
        "FREQ=SECONDLY;COUNT=4000000000",
        "FREQ=SECONDLY;BYMONTH=2;BYMONTHDAY=30",
        "FREQ=YEARLY;INTERVAL=1000000000;COUNT=99999999999",
        "FREQ=DAILY;COUNT=99999999999999999999999",
        "FREQ=YEARLY;BYDAY=-9223372036854775808MO,MO;BYSETPOS=-1",
    ] {
        year(&event(&format!("DTSTART:19700101T000000\nRRULE:{rule}")));
    }
    let many = "BEGIN:VEVENT\nSUMMARY:x\nDTSTART:19700101T000000\nRRULE:FREQ=HOURLY;COUNT=900000\nEND:VEVENT\n";
    year(&calendar(&many.repeat(200)));
    // Entwicklungsbau auf ausgelasteter Maschine; gemeint ist „endet überhaupt“.
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

/// Zerstörte Dateien dürfen alles verlieren, aber nie abstürzen.
#[test]
fn damaged_bytes_never_panic() {
    let base = event(
        "DTSTART;TZID=\"(UTC+01:00) Büro\":20260105T090000
DTEND;TZID=Europe/Berlin:20260105T100000
RRULE:FREQ=MONTHLY;INTERVAL=2;BYDAY=2TU,-1FR;BYSETPOS=1,-1;UNTIL=20261231T000000Z
EXDATE;VALUE=DATE:20260109,20260110
RDATE;VALUE=PERIOD:20260202T080000Z/PT3H
RECURRENCE-ID;RANGE=THISANDFUTURE:20260112T180000Z
DURATION:P1DT2H",
    )
    .into_bytes();
    let mut seed = 1u32;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    for _ in 0..4_000 {
        let mut b = base.clone();
        for _ in 0..=random(6) {
            let i = random(b.len());
            match random(4) {
                0 => b.truncate(i.max(1)),
                1 => drop(b.remove(i)),
                2 => b[i] = random(256) as u8,
                _ => b[i] = b"0123456789;:,=\r\n -TZ"[random(20)],
            }
            if b.is_empty() {
                break;
            }
        }
        let _ = events(
            &b,
            at("2026-01-01T00:00:00Z"),
            at("2026-12-01T00:00:00Z"),
            &berlin(),
        );
    }
}

/// Ein Zusatztermin in UTC gehört trotzdem zur Zone der Serie: keine
/// Doppelten, und das Ende folgt der Wanduhr.
#[test]
fn additions_in_utc() {
    let ics = event(
        "DTSTART;TZID=Europe/Berlin:20260327T220000
DTEND;TZID=Europe/Berlin:20260328T060000
RRULE:FREQ=DAILY;COUNT=2
RDATE:20260328T210000Z",
    );
    let want = ["2026-03-27 22:00+480 T", "2026-03-28 22:00+420 T"];
    assert_eq!(year(&ics), want);
    assert_eq!(year(&ics.replace("COUNT=2", "COUNT=1")), want);
}
