//! Gesetzliche Feiertage, örtlich gerechnet. Rechtsstand 01.01.2026.
//!
//! Feiertage einzelner Gemeinden fehlen bewusst (Augsburger Friedensfest,
//! Mariä Himmelfahrt in Bayern, Fronleichnam in Sachsen und Thüringen), ebenso
//! Oster- und Pfingstsonntag.

use eink_core::Lang;
use jiff::civil::{date, Date, Weekday};
use jiff::ToSpan;

/// German and English.
type Name = [&'static str; 2];

const STATES: [(&str, Name); 17] = [
    ("DE", ["Deutschland", "Germany"]),
    ("BW", ["Baden-Württemberg", "Baden-Württemberg"]),
    ("BY", ["Bayern", "Bavaria"]),
    ("BE", ["Berlin", "Berlin"]),
    ("BB", ["Brandenburg", "Brandenburg"]),
    ("HB", ["Bremen", "Bremen"]),
    ("HH", ["Hamburg", "Hamburg"]),
    ("HE", ["Hessen", "Hesse"]),
    ("MV", ["Mecklenburg-Vorpommern", "Mecklenburg-Vorpommern"]),
    ("NI", ["Niedersachsen", "Lower Saxony"]),
    ("NW", ["Nordrhein-Westfalen", "North Rhine-Westphalia"]),
    ("RP", ["Rheinland-Pfalz", "Rhineland-Palatinate"]),
    ("SL", ["Saarland", "Saarland"]),
    ("SN", ["Sachsen", "Saxony"]),
    ("ST", ["Sachsen-Anhalt", "Saxony-Anhalt"]),
    ("SH", ["Schleswig-Holstein", "Schleswig-Holstein"]),
    ("TH", ["Thüringen", "Thuringia"]),
];

/// Monat, Tag, Name, Länder (leer = bundesweit).
const FIXED: [(i8, i8, Name, &str); 11] = [
    (1, 1, ["Neujahr", "New Year’s Day"], ""),
    (1, 6, ["Heilige Drei Könige", "Epiphany"], "BW BY ST"),
    (3, 8, ["Internationaler Frauentag", "International Women’s Day"], "BE MV"),
    (5, 1, ["Tag der Arbeit", "Labor Day"], ""),
    (8, 15, ["Mariä Himmelfahrt", "Assumption Day"], "SL"),
    (9, 20, ["Weltkindertag", "World Children’s Day"], "TH"),
    (10, 3, ["Tag der Deutschen Einheit", "Day of German Unity"], ""),
    (10, 31, ["Reformationstag", "Reformation Day"], "BB HB HH MV NI SH SN ST TH"),
    (11, 1, ["Allerheiligen", "All Saints’ Day"], "BW BY NW RP SL"),
    (12, 25, ["1. Weihnachtstag", "Christmas Day"], ""),
    (12, 26, ["2. Weihnachtstag", "Boxing Day"], ""),
];

/// Tage nach Ostersonntag, Name, Länder.
const EASTER: [(i32, Name, &str); 5] = [
    (-2, ["Karfreitag", "Good Friday"], ""),
    (1, ["Ostermontag", "Easter Monday"], ""),
    (39, ["Christi Himmelfahrt", "Ascension Day"], ""),
    (50, ["Pfingstmontag", "Whit Monday"], ""),
    (60, ["Fronleichnam", "Corpus Christi"], "BW BY HE NW RP SL"),
];

/// Name des Landes; Unbekanntes gilt als bundesweit.
pub fn state(l: Lang, code: &str) -> (&'static str, &'static str) {
    let (code, name) = STATES.into_iter().find(|s| s.0 == code).unwrap_or(STATES[0]);
    (code, name[l as usize])
}

/// Die nächsten Feiertage ab `today` (einschließlich).
pub fn upcoming(l: Lang, today: Date, state: &str, count: usize) -> Vec<(Date, &'static str)> {
    let mut all: Vec<_> = (0..3)
        .flat_map(|i| in_year(today.year() + i, state))
        .filter(|h| h.0 >= today)
        .collect();
    all.sort();
    all.truncate(count);
    all.into_iter().map(|(day, name)| (day, name[l as usize])).collect()
}

fn in_year(year: i16, state: &str) -> Vec<(Date, Name)> {
    let valid = |states: &str| states.is_empty() || states.split(' ').any(|s| s == state);
    let mut out: Vec<_> = FIXED
        .iter()
        .filter(|h| valid(h.3))
        .map(|&(m, d, name, _)| (date(year, m, d), name))
        .collect();
    let easter = easter_sunday(year);
    out.extend(
        EASTER
            .iter()
            .filter(|h| valid(h.2))
            .map(|&(offset, name, _)| (easter.saturating_add(offset.days()), name)),
    );
    if state == "SN" {
        out.push((repentance_day(year), ["Buß- und Bettag", "Day of Repentance and Prayer"]));
    }
    out
}

/// Gregorianischer Kalender nach Meeus/Jones/Butcher.
pub fn easter_sunday(year: i16) -> Date {
    let y = i32::from(year);
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let (d, e) = (b / 4, b % 4);
    let g = (b - (b + 8) / 25 + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let l = (32 + 2 * e + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    date(year, (n / 31) as i8, (n % 31 + 1) as i8)
}

/// Mittwoch vor dem 23. November.
fn repentance_day(year: i16) -> Date {
    let mut d = date(year, 11, 22);
    while d.weekday() != Weekday::Wednesday {
        d = d.saturating_sub(1.day());
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(easter_sunday(2026), date(2026, 4, 5));
        assert_eq!(easter_sunday(2027), date(2027, 3, 28));
        assert_eq!(easter_sunday(2038), date(2038, 4, 25));
        assert_eq!(repentance_day(2022), date(2022, 11, 16));
        assert_eq!(repentance_day(2026), date(2026, 11, 18));
    }

    #[test]
    fn count_per_state_2026() {
        let count = |s| in_year(2026, s).len();
        assert_eq!((count("DE"), count("BY"), count("SN"), count("BE")), (9, 12, 11, 10));
        assert_eq!(state(Lang::De, "XX").0, "DE");
    }

    #[test]
    fn list_crosses_the_year() {
        let next = upcoming(Lang::De, date(2026, 12, 26), "DE", 3);
        let names: Vec<_> = next.iter().map(|h| h.1).collect();
        assert_eq!(names, ["2. Weihnachtstag", "Neujahr", "Karfreitag"]);
    }
}
