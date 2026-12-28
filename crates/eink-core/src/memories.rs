//! Erinnerungen: Fotos vom selben Tag früherer Jahre. Die Oberfläche rechnet
//! in `diashow/erinnerungen.js` genauso.

use jiff::civil::Date;
use jiff::Zoned;

use crate::plan::{PhotoKey, ALBUM_ALL};
use crate::{say, Say};

/// So nah muss der Jahrestag liegen, wenn heute keiner ist.
const NEAR_DAYS: i64 = 3;

/// Quelle als Album-Kennung: `erinnerungen`, ohne Text im Bild
/// `erinnerungen-ohne`, mit Ersatzalbum `erinnerungen:album_x`. Als Kennung
/// überspringen ältere Fassungen sie wie ein leeres Album.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memories<'a> {
    /// Zeigt der Rahmen, wenn kein Foto passt.
    pub spare: &'a str,
    /// „Heute vor 3 Jahren“ ins Bild schreiben.
    pub line: bool,
}

impl<'a> Memories<'a> {
    pub fn of(album: &'a str) -> Option<Self> {
        let (head, spare) = album.split_once(':').unwrap_or((album, ALBUM_ALL));
        let line = match head {
            "erinnerungen" => true,
            "erinnerungen-ohne" => false,
            _ => return None,
        };
        // Ein Ersatz ist nie selbst eine Erinnerung.
        let spare = if spare.is_empty() || Memories::of(spare).is_some() { ALBUM_ALL } else { spare };
        Some(Memories { spare, line })
    }
}

/// Jahre seit der Aufnahme und Abstand des Jahrestags zu `today` in Tagen.
fn anniversary(taken: Date, today: Date) -> Option<(i16, i64)> {
    (-1..=1)
        .filter_map(|shift| {
            let year = today.year() + shift;
            let day = Date::new(year, taken.month(), taken.day())
                // Den 29.02. gibt es sonst nicht: dann gilt der 28.02.
                .or_else(|_| Date::new(year, 2, 28))
                .ok()?;
            let away = (day.duration_since(today).as_hours() / 24).abs();
            (year > taken.year() && away <= NEAR_DAYS).then_some((year - taken.year(), away))
        })
        .min_by_key(|(_, away)| *away)
}

/// Passende Fotos als Stelle und Text, in Reihenfolge der Liste. Genau heute
/// geht vor; sonst alle, deren Jahrestag höchstens drei Tage entfernt ist.
pub fn memories(photos: &[PhotoKey], now: &Zoned) -> Vec<(usize, Say)> {
    let found: Vec<(usize, i16, i64)> = photos
        .iter()
        .enumerate()
        .filter_map(|(i, k)| {
            let taken = k.taken_at?.to_zoned(now.time_zone().clone()).date();
            let (years, away) = anniversary(taken, now.date())?;
            Some((i, years, away))
        })
        .collect();
    let exact = found.iter().any(|(.., away)| *away == 0);
    found
        .into_iter()
        .filter(|(.., away)| !exact || *away == 0)
        .map(|(i, years, _)| {
            let text = match (exact, years) {
                (true, 1) => say!(de: "Heute vor einem Jahr", en: "One year ago today"),
                (true, _) => say!(de: "Heute vor {years} Jahren", en: "{years} years ago today"),
                (false, 1) => say!(de: "Diese Woche vor einem Jahr", en: "One year ago this week"),
                (false, _) => say!(de: "Diese Woche vor {years} Jahren", en: "{years} years ago this week"),
            };
            (i, text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(taken: &[&str], now: &str) -> Vec<(usize, String)> {
        let photos: Vec<PhotoKey> = taken
            .iter()
            .map(|t| PhotoKey {
                name: (*t).into(),
                taken_at: t.parse().ok(),
                uploaded_at: jiff::Timestamp::UNIX_EPOCH,
            })
            .collect();
        let found = memories(&photos, &format!("{now}[Europe/Berlin]").parse().unwrap());
        found.into_iter().map(|(i, l)| (i, l.de)).collect()
    }
    fn lines(taken: &[&str], now: &str) -> Vec<String> {
        found(taken, now).into_iter().map(|(_, l)| l).collect()
    }

    #[test]
    fn exact_day_goes_first_then_three_days_then_nothing() {
        let photos = ["2024-06-10T12:00:00Z", "2026-06-10T12:00:00Z", "2020-06-12T12:00:00Z", "kein Datum"];
        assert_eq!(found(&photos, "2027-06-10T08:00"), [(0, "Heute vor 3 Jahren".into()), (1, "Heute vor einem Jahr".into())]);
        assert_eq!(lines(&photos, "2027-06-13T08:00"), ["Diese Woche vor 3 Jahren", "Diese Woche vor einem Jahr", "Diese Woche vor 7 Jahren"]);
        assert_eq!(lines(&photos, "2027-06-14T08:00"), ["Diese Woche vor 7 Jahren"]);
        assert!(lines(&photos, "2027-06-17T08:00").is_empty());
        // Vom selben Jahr ist noch keine Erinnerung.
        assert!(lines(&["2027-06-10T06:00:00Z"], "2027-06-10T23:00").is_empty());
    }

    #[test]
    fn english_lines() {
        let at = |now: &str| {
            let photos: Vec<PhotoKey> = ["2024-06-10T12:00:00Z", "2026-06-10T12:00:00Z"]
                .iter()
                .map(|t| PhotoKey { name: (*t).into(), taken_at: t.parse().ok(), uploaded_at: jiff::Timestamp::UNIX_EPOCH })
                .collect();
            let found = memories(&photos, &format!("{now}[Europe/Berlin]").parse().unwrap());
            found.into_iter().map(|(_, l)| l.en).collect::<Vec<_>>()
        };
        assert_eq!(at("2027-06-10T08:00"), ["3 years ago today", "One year ago today"]);
        assert_eq!(at("2027-06-12T08:00"), ["3 years ago this week", "One year ago this week"]);
    }

    #[test]
    fn new_year_leap_day_and_time_zone() {
        assert_eq!(lines(&["2023-12-31T12:00:00Z"], "2027-01-02T08:00"), ["Diese Woche vor 3 Jahren"]);
        assert_eq!(lines(&["2024-01-01T12:00:00Z"], "2026-12-30T08:00"), ["Diese Woche vor 3 Jahren"]);
        assert_eq!(lines(&["2024-02-29T12:00:00Z"], "2027-02-28T08:00"), ["Heute vor 3 Jahren"]);
        assert_eq!(lines(&["2024-02-29T12:00:00Z"], "2028-02-29T08:00"), ["Heute vor 4 Jahren"]);
        // 23:30 Uhr in Berlin ist in UTC noch derselbe, 00:30 Uhr der vorige Tag.
        assert_eq!(lines(&["2024-06-09T22:30:00Z"], "2027-06-10T23:30"), ["Heute vor 3 Jahren"]);
    }

    #[test]
    fn the_source_is_an_album_id() {
        let of = |id| Memories::of(id).map(|m| (m.spare, m.line));
        assert_eq!(of("erinnerungen"), Some((ALBUM_ALL, true)));
        assert_eq!(of("erinnerungen-ohne:album_1"), Some(("album_1", false)));
        assert_eq!(of("erinnerungen:erinnerungen"), Some((ALBUM_ALL, true)));
        assert_eq!(of("alle"), None);
        assert_eq!(of("erinnerungen2"), None);
    }
}
