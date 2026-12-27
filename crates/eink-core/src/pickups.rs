//! Müllabfuhr: Tage und Tonnen, aus einem Kalender oder einer Datei.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::{Event, EventTime};

/// So viele Termine stehen höchstens in einem Element.
pub const MAX_PICKUPS: usize = 400;
const MAX_TITLE: usize = 80;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Pickup {
    pub day: Date,
    pub title: String,
}

/// Je Tag und Tonne ein Eintrag, nach Tag sortiert. Ein Termin über mehrere
/// Tage zählt am ersten.
pub fn pickups(events: &[Event], tz: &TimeZone) -> Vec<Pickup> {
    let days = events.iter().map(|e| {
        let day = match e.when {
            EventTime::AllDay { from, .. } => from,
            EventTime::Timed { start, .. } => start.to_zoned(tz.clone()).date(),
        };
        (day, e.title.as_str())
    });
    tidy(days)
}

/// Kürzt die Titel, sortiert und lässt Doppeltes und Leeres weg.
pub fn tidy<'a>(list: impl Iterator<Item = (Date, &'a str)>) -> Vec<Pickup> {
    let mut all: Vec<Pickup> = list
        .flat_map(|(day, title)| short(title).into_iter().map(move |title| Pickup { day, title }))
        .filter(|p| !p.title.is_empty())
        .collect();
    // Die üblichen Tonnen zuerst, Restmüll vorn.
    let rank = |p: &Pickup| KNOWN.iter().position(|k| *k == p.title).unwrap_or(KNOWN.len());
    all.sort_by_cached_key(|p| (p.day, rank(p), p.title.clone()));
    all.dedup();
    all
}

const KNOWN: [&str; 8] =
    ["Restmüll", "Papier", "Bio", "Gelber Sack", "Gelbe Tonne", "Glas", "Sperrmüll", "Weihnachtsbaum"];

/// Diese Wörter ändern den Sinn oder nennen noch etwas anderes. Dann bleibt
/// der Titel, wie er ist.
const KEEP: [&str; 30] = [
    "kein", "nicht", "entfäll", "entfall", "ausfall", "fällt", "verschob", "verleg", "statt", "anmeld", "schadstoff",
    "sonder", "problem", "elektro", "metall", "schrott", "wertstoff", "kleider", "textil", "windel", "grüngut",
    "grünschnitt", "grünabf", "gartenab", "gartenmü", "laubsa", "laubsä", "strauchg", "strauchs", "astsch",
];

/// „Abfuhr Restmülltonne 120 l“ -> „Restmüll“. Nennt der Titel mehrere Tonnen,
/// kommen alle zurück. Unbekanntes bleibt wie es ist.
pub fn short(title: &str) -> Vec<String> {
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(MAX_TITLE).collect();
    let title = title.trim().to_string();
    // Manche Programme schreiben Umlaute aus zwei Zeichen oder als „ue“.
    let mut low = title.to_lowercase();
    for (two, one) in [("a\u{308}", "ä"), ("o\u{308}", "ö"), ("u\u{308}", "ü"), ("muell", "müll"), ("saeck", "säck"), ("gruen", "grün"), ("faell", "fäll")] {
        low = low.replace(two, one);
    }
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let starts = |all: &[&str]| words.iter().any(|w| all.iter().any(|s| w.starts_with(s)));
    let is = |all: &[&str]| words.iter().any(|w| all.contains(w));
    if starts(&KEEP) {
        return vec![title];
    }
    let mut found = Vec::new();
    let mut add = |yes: bool, name: &str| {
        if yes {
            found.push(name.to_string());
        }
    };
    add(starts(&["restmüll", "restabf", "hausmüll"]) || is(&["rest"]), "Restmüll");
    add(starts(&["papierton", "papiermüll", "papierabf", "papiercont", "altpapier", "pappe"]) || is(&["papier"]), "Papier");
    add(starts(&["biomüll", "bioton", "bioabf", "biogut"]) || is(&["bio"]), "Bio");
    let yellow = starts(&["gelb"]);
    let sack = yellow && (is(&["sack", "säcke", "säcken"]) || starts(&["gelbersack", "gelbesäck"]));
    add(sack, "Gelber Sack");
    add(yellow && !sack && starts(&["tonne", "gelbetonne"]), "Gelbe Tonne");
    add(starts(&["altglas", "glaston", "glascont", "glassamm"]) || is(&["glas"]), "Glas");
    add(starts(&["sperrmüll", "sperrgut", "sperrabf"]), "Sperrmüll");
    add(starts(&["weihnachtsba", "weihnachtsbä", "tannenba", "tannenbä", "christba", "christbä"]), "Weihnachtsbaum");
    if found.is_empty() { vec![title] } else { found }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn titles_become_short() {
        for (long, want) in [
            ("Abfuhr Restmülltonne 120 l", "Restmüll"), ("Restmu\u{308}ll 14-täglich", "Restmüll"), ("RESTMUELL", "Restmüll"),
            ("Leerung Papiertonne (blau)", "Papier"), ("Altpapier/Pappe", "Papier"), ("Bioabfall", "Bio"), ("Bio-Tonne", "Bio"),
            ("Gelber Sack / Gelbe Tonne", "Gelber Sack"), ("Gelbe Säcke", "Gelber Sack"), ("Abholung gelbe Tonne", "Gelbe Tonne"),
            ("Altglas", "Glas"), ("Sperrmüllabfuhr", "Sperrmüll"), ("Tannenbaumabfuhr", "Weihnachtsbaum"),
            ("Weihnachtsbäume", "Weihnachtsbaum"), ("Bio, Gartenstraße 5", "Bio"), ("Restmüll Papiermühlenweg", "Restmüll"), ("Restmüll, Papier", "Restmüll+Papier"),
        ] {
            assert_eq!(short(long).join("+"), want, "{long}");
            // Noch einmal gekürzt ändert sich nichts.
            assert!(short(long).iter().all(|s| short(s) == [s.clone()]), "{long}");
        }
    }

    #[test]
    fn everything_else_stays() {
        for title in [
            "Schadstoffmobil", "Blaue Tonne", "Restaurant Krone", "Biologie-Arbeit", "Glasfaser wird verlegt", "Gelbe Seiten",
            "Keine Abfuhr Restmüll", "Restmüll verschoben auf Samstag", "Sperrmüll nur nach Anmeldung", "Bio- und Gartenabfall",
            "Restmüll und Schadstoffe", "Papierkram", "Tannenberg", "Leichtverpackungen",
        ] {
            assert_eq!(short(title), [title], "{title}");
        }
        assert_eq!(short("  Tonne \n am\tHaus "), ["Tonne am Haus"]);
        assert_eq!(short(&"x".repeat(500))[0].len(), 80);
    }

    #[test]
    fn one_entry_per_day_and_bin() {
        let (a, b) = (date(2027, 1, 4), date(2027, 1, 5));
        let got = tidy([(b, "Bio"), (a, "Astern"), (a, "Restmüll 60 l"), (a, "Restmüll 120 l"), (a, " "), (a, "Papier")].into_iter());
        let got: Vec<_> = got.iter().map(|p| (p.day, p.title.as_str())).collect();
        assert_eq!(got, [(a, "Restmüll"), (a, "Papier"), (a, "Astern"), (b, "Bio")]);
    }
}
