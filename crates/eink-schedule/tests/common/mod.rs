#![allow(dead_code)]

use eink_core::testing::MapCatalog;
use eink_core::{
    DateSpan, Entry, Order, PhotoKey, Plan, Playlist, Resolved, Show, Target, TimeSpan, Weekday,
    When,
};
use jiff::{Timestamp, Zoned};

pub const BERLIN: &str = "Europe/Berlin";
pub const NEW_YORK: &str = "America/New_York";

pub fn at(text: &str, zone: &str) -> Zoned {
    text.parse::<jiff::civil::DateTime>()
        .unwrap()
        .in_tz(zone)
        .unwrap()
}

/// Zeitpunkt mit Offset, für die doppelte Stunde.
pub fn ts(text: &str) -> Timestamp {
    text.parse().unwrap()
}

pub fn key(name: &str, uploaded: i64, taken: Option<i64>) -> PhotoKey {
    PhotoKey {
        name: name.into(),
        uploaded_at: Timestamp::from_second(uploaded).unwrap(),
        taken_at: taken.map(|t| Timestamp::from_second(t).unwrap()),
    }
}

/// Seiten, ein Album `urlaub` (3 Fotos), `leer`, `alle` (5 Fotos).
pub fn catalog() -> MapCatalog {
    let mut c = MapCatalog::default();
    for d in ["std", "morgen", "abend", "fest", "nacht", "kalender"] {
        c.designs.insert(d.into());
    }
    let photos: Vec<PhotoKey> = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]
        .iter()
        .enumerate()
        .map(|(i, n)| key(n, 1000 + i as i64, None))
        .collect();
    c.albums.insert("urlaub".into(), photos[..3].to_vec());
    c.albums.insert("leer".into(), Vec::new());
    c.albums.insert("alle".into(), photos);
    c
}

pub fn design(id: &str) -> Show {
    Show::Design { id: id.into() }
}
pub fn album(id: &str) -> Show {
    Show::Album { id: id.into() }
}
pub fn photo(name: &str) -> Show {
    Show::Photo { name: name.into() }
}
pub fn list(id: &str) -> Show {
    Show::Playlist { id: id.into() }
}

pub fn playlist(id: &str, every: u32, order: Order, items: Vec<Show>) -> Playlist {
    Playlist {
        id: id.into(),
        name: id.into(),
        every_minutes: every,
        order,
        items,
    }
}

pub fn entry(id: &str, show: Show, when: When) -> Entry {
    Entry {
        id: id.into(),
        name: id.into(),
        enabled: true,
        show,
        when,
    }
}

pub fn dates(from: &str, to: &str, yearly: bool) -> Option<DateSpan> {
    Some(DateSpan {
        from: from.into(),
        to: to.into(),
        yearly,
    })
}

pub fn time(from: &str, to: &str) -> Option<TimeSpan> {
    Some(TimeSpan {
        from: from.into(),
        to: to.into(),
    })
}

pub fn when(dates: Option<DateSpan>, weekdays: &[Weekday], time: Option<TimeSpan>) -> When {
    When {
        dates,
        weekdays: weekdays.to_vec(),
        time,
    }
}

pub fn daily(from: &str, to: &str) -> When {
    when(None, &[], time(from, to))
}

pub fn plan(entries: Vec<Entry>) -> Plan {
    Plan {
        entries,
        ..Plan::default()
    }
}

pub fn shown(r: &Resolved) -> &str {
    match &r.target {
        Target::Design(s) | Target::Photo(s) => s,
        Target::Builtin => "builtin",
    }
}

/// Viele Ebenen, Nachtfenster, Fenster um die Umstellung und Wechsel in
/// verschiedenen Takten.
pub fn rich_plan() -> Plan {
    use Weekday::*;
    let mut p = plan(vec![
        entry(
            "silvester",
            design("fest"),
            when(dates("12-31", "01-01", true), &[], time("22:00", "02:00")),
        ),
        entry(
            "schalttag",
            design("fest"),
            when(dates("02-29", "02-29", true), &[], None),
        ),
        entry(
            "advent",
            list("mix"),
            when(dates("11-29", "12-26", true), &[], time("06:00", "21:00")),
        ),
        entry(
            "reise",
            album("urlaub"),
            when(
                dates("2028-03-20", "2028-04-02", false),
                &[Sa, Su, Mo],
                None,
            ),
        ),
        entry("leeres", album("leer"), daily("00:00", "23:59")),
        entry(
            "frueh",
            design("morgen"),
            when(None, &[Mo, Tu, We, Th, Fr], time("06:00", "09:00")),
        ),
        entry(
            "nacht",
            design("nacht"),
            when(None, &[Sa, Su], time("23:00", "03:00")),
        ),
        entry("luecke", design("kalender"), daily("02:15", "02:45")),
        entry("umstellung", list("kurz"), daily("01:30", "02:30")),
        entry("us", design("abend"), daily("01:00", "02:00")),
        entry("abend", list("kurz"), daily("18:00", "20:00")),
    ]);
    p.playlists = vec![
        playlist(
            "mix",
            60,
            Order::Shuffle,
            vec![
                design("fest"),
                album("urlaub"),
                photo("e.jpg"),
                design("fehlt"),
            ],
        ),
        playlist(
            "kurz",
            5,
            Order::Listed,
            vec![design("kalender"), album("alle")],
        ),
        playlist("alles", 30, Order::Shuffle, vec![album("alle")]),
    ];
    p.default = Some(list("alles"));
    p
}

/// Wenige, weit auseinanderliegende Wechsel.
pub fn sparse_plan() -> Plan {
    plan(vec![
        entry(
            "schalttag",
            design("fest"),
            when(dates("02-29", "02-29", true), &[], None),
        ),
        entry(
            "einmal",
            design("abend"),
            when(
                dates("2028-06-10", "2028-06-11", false),
                &[],
                time("02:30", "02:00"),
            ),
        ),
        entry(
            "fruehling",
            design("nacht"),
            when(dates("03-20", "03-31", true), &[], time("02:00", "03:00")),
        ),
        entry(
            "herbst",
            design("morgen"),
            when(dates("10-25", "11-08", true), &[], time("01:00", "02:30")),
        ),
    ])
}
