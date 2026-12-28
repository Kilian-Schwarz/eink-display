//! Zähler „seit einem Datum“: Kalendertage, Wochen, Monate, Jahre und ihre Wörter.

use eink_core::Lang;
use jiff::civil::Date;
use jiff::ToSpan;

use crate::words::days_between;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Days,
    Weeks,
    Months,
    Years,
    /// „3 Jahre, 2 Monate“
    YearsMonths,
    /// „3 Jahre, 2 Monate, 5 Tage“
    Full,
}

impl Unit {
    pub fn parse(raw: &str) -> Unit {
        match raw.trim() {
            "weeks" => Unit::Weeks,
            "months" => Unit::Months,
            "years" => Unit::Years,
            "years_months" => Unit::YearsMonths,
            "full" => Unit::Full,
            _ => Unit::Days,
        }
    }

    /// So breit wird es in den nächsten Jahrzehnten höchstens.
    pub fn longest(self, l: Lang) -> &'static str {
        match self {
            Unit::Days => l.pick("00000\u{a0}Tage", "00000\u{a0}days"),
            Unit::Weeks => l.pick("0000\u{a0}Wochen", "0000\u{a0}weeks"),
            Unit::Months => l.pick("000\u{a0}Monate", "000\u{a0}months"),
            Unit::Years => l.pick("00\u{a0}Jahre", "00\u{a0}years"),
            Unit::YearsMonths => l.pick("00\u{a0}Jahre, 00\u{a0}Monate", "00\u{a0}years, 00\u{a0}months"),
            Unit::Full => l.pick(
                "00\u{a0}Jahre, 00\u{a0}Monate, 00\u{a0}Tage",
                "00\u{a0}years, 00\u{a0}months, 00\u{a0}days",
            ),
        }
    }
}

/// Einzahl, Mehrzahl und Mehrzahl nach „seit“, je Sprache.
type Noun = [[&'static str; 3]; 2];
const DAY: Noun = [["Tag", "Tage", "Tagen"], ["day", "days", "days"]];
const WEEK: Noun = [["Woche", "Wochen", "Wochen"], ["week", "weeks", "weeks"]];
const MONTH: Noun = [["Monat", "Monate", "Monaten"], ["month", "months", "months"]];
const YEAR: Noun = [["Jahr", "Jahre", "Jahren"], ["year", "years", "years"]];

fn counted(l: Lang, n: i64, noun: Noun, dative: bool) -> String {
    let noun = noun[l as usize];
    let word = match (n, dative) {
        (1, _) => noun[0],
        (_, false) => noun[1],
        (_, true) => noun[2],
    };
    format!("{n}\u{a0}{word}")
}

/// Vergangene Zeit; vor dem ersten Tag sind alle Werte 0 und `ahead` zählt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Elapsed {
    /// Tage bis zum ersten Tag, 0 ab dann.
    pub ahead: i64,
    pub days: i64,
    /// Ganze Monate seit dem Start.
    pub months: i64,
    /// Tage seit dem letzten ganzen Monat.
    pub rest: i64,
}

impl Elapsed {
    /// Ein Monat ist um, wenn der Tag des Monats wieder da ist. Gibt es ihn
    /// nicht (31., 29. Februar), gilt der letzte des Monats.
    pub fn new(start: Date, today: Date) -> Self {
        let days = days_between(start, today);
        if days < 0 {
            return Elapsed { ahead: -days, ..Default::default() };
        }
        let after = |n: i64| start.checked_add(n.months()).ok();
        let mut months = (i64::from(today.year()) - i64::from(start.year())) * 12
            + i64::from(today.month())
            - i64::from(start.month());
        if after(months).is_none_or(|d| d > today) {
            months -= 1;
        }
        let rest = after(months).map_or(0, |d| days_between(d, today));
        Elapsed { ahead: 0, days, months, rest }
    }

    pub fn years(&self) -> i64 {
        self.months / 12
    }

    /// Einzelne Zahl für Zählwerk und Strichliste.
    pub fn count(&self, unit: Unit) -> i64 {
        match unit {
            Unit::Weeks => self.days / 7,
            Unit::Months => self.months,
            Unit::Years => self.years(),
            _ => self.days,
        }
    }

    /// „1204 Tage“, mit `dative` „1204 Tagen“. Unter einer ganzen Einheit
    /// zählt die nächstkleinere. Am ersten Tag und davor: `None`.
    pub fn words(&self, l: Lang, unit: Unit, dative: bool) -> Option<String> {
        if self.days == 0 {
            return None;
        }
        let one = |n, noun| counted(l, n, noun, dative);
        Some(match unit {
            Unit::Weeks if self.days >= 7 => one(self.days / 7, WEEK),
            Unit::Years if self.months >= 12 => one(self.years(), YEAR),
            Unit::Months | Unit::Years if self.months > 0 => one(self.months, MONTH),
            Unit::YearsMonths | Unit::Full if self.months > 0 => {
                let mut parts = Vec::new();
                for (n, noun, wanted) in [
                    (self.years(), YEAR, true),
                    (self.months % 12, MONTH, true),
                    (self.rest, DAY, unit == Unit::Full),
                ] {
                    if n > 0 && wanted {
                        parts.push(one(n, noun));
                    }
                }
                parts.join(", ")
            }
            _ => one(self.days, DAY),
        })
    }

    /// Runde Zahl von heute: jeder Jahrestag, 100 Tage und alle 500 Tage.
    pub fn milestone(&self, l: Lang) -> Option<String> {
        if self.days == 100 || (self.days > 0 && self.days % 500 == 0) {
            Some(counted(l, self.days, DAY, false))
        } else if self.rest == 0 && self.months > 0 && self.months % 12 == 0 {
            Some(counted(l, self.years(), YEAR, false))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn at(start: Date, today: Date, unit: Unit) -> String {
        Elapsed::new(start, today).words(Lang::De, unit, false).unwrap_or_default().replace('\u{a0}', " ")
    }

    #[test]
    fn units_and_plurals() {
        let s = date(2024, 3, 10);
        for (today, unit, want) in [
            (date(2024, 3, 10), Unit::Days, ""),
            (date(2024, 3, 11), Unit::Days, "1 Tag"),
            (date(2024, 3, 12), Unit::Weeks, "2 Tage"),
            (date(2024, 3, 17), Unit::Weeks, "1 Woche"),
            (date(2024, 3, 30), Unit::Weeks, "2 Wochen"),
            (date(2024, 4, 9), Unit::Months, "30 Tage"),
            (date(2024, 4, 10), Unit::Months, "1 Monat"),
            (date(2025, 3, 9), Unit::Years, "11 Monate"),
            (date(2025, 3, 10), Unit::Years, "1 Jahr"),
            (date(2027, 5, 15), Unit::Years, "3 Jahre"),
            (date(2027, 5, 15), Unit::YearsMonths, "3 Jahre, 2 Monate"),
            (date(2027, 5, 15), Unit::Full, "3 Jahre, 2 Monate, 5 Tage"),
            (date(2025, 4, 11), Unit::Full, "1 Jahr, 1 Monat, 1 Tag"),
            (date(2027, 3, 12), Unit::Full, "3 Jahre, 2 Tage"),
            (date(2027, 3, 12), Unit::Days, "1097 Tage"),
        ] {
            assert_eq!(at(s, today, unit), want, "{today} {unit:?}");
        }
        let e = Elapsed::new(s, date(2027, 5, 15));
        assert_eq!(
            e.words(Lang::De, Unit::Full, true).unwrap().replace('\u{a0}', " "),
            "3 Jahren, 2 Monaten, 5 Tagen"
        );
        assert_eq!(Elapsed::new(s, date(2024, 3, 11)).words(Lang::De, Unit::Days, true).unwrap(), "1\u{a0}Tag");
        assert_eq!(Elapsed::new(s, date(2024, 3, 1)).ahead, 9);
    }

    #[test]
    fn leap_day_and_short_months() {
        let leap = date(2024, 2, 29);
        assert_eq!(at(leap, date(2025, 2, 27), Unit::Years), "11 Monate");
        assert_eq!(at(leap, date(2025, 2, 28), Unit::Years), "1 Jahr");
        assert_eq!(at(leap, date(2025, 3, 1), Unit::Full), "1 Jahr, 1 Tag");
        assert_eq!(at(leap, date(2028, 2, 28), Unit::Years), "3 Jahre");
        assert_eq!(at(leap, date(2028, 2, 29), Unit::Full), "4 Jahre");
        assert_eq!(Elapsed::new(leap, date(2025, 2, 28)).milestone(Lang::De).unwrap(), "1\u{a0}Jahr");
        assert_eq!(Elapsed::new(leap, date(2028, 2, 28)).milestone(Lang::De), None);
        assert_eq!(at(date(2026, 1, 31), date(2026, 2, 28), Unit::Months), "1 Monat");
        assert_eq!(at(date(2026, 1, 31), date(2026, 3, 30), Unit::Full), "1 Monat, 30 Tage");
    }

    #[test]
    fn every_day_counts_one_more() {
        for start in [date(2024, 2, 29), date(2023, 8, 31), date(2025, 1, 1)] {
            let (mut last, mut round) = (Elapsed::new(start, start), Vec::new());
            let mut day = start;
            for n in 1..=4000 {
                day = day.tomorrow().unwrap();
                let e = Elapsed::new(start, day);
                assert_eq!(e.days, n);
                assert!(e.months == last.months && e.rest == last.rest + 1
                    || e.months == last.months + 1 && e.rest == 0, "{start} {day} {e:?}");
                round.extend(e.milestone(Lang::De).map(|m| m.replace('\u{a0}', " ")));
                last = e;
            }
            assert_eq!(round[..5], ["100 Tage", "1 Jahr", "500 Tage", "2 Jahre", "1000 Tage"]);
            assert_eq!(round.len(), 1 + 8 + 10);
        }
    }

    #[test]
    fn english() {
        let e = Elapsed::new(date(2024, 3, 10), date(2027, 5, 11));
        assert_eq!(e.words(Lang::En, Unit::Full, true).unwrap(), "3\u{a0}years, 2\u{a0}months, 1\u{a0}day");
        let e = Elapsed::new(date(2024, 3, 10), date(2025, 3, 10));
        assert_eq!(e.milestone(Lang::En).unwrap(), "1\u{a0}year");
    }
}
