//! Geburtstage und Jahrestage: einmal gepflegt (`Prefs::people`), von Element,
//! Gruß und Plan gelesen.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

pub const MAX_PEOPLE: usize = 200;
const MAX_NAME: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonKind {
    #[default]
    Birthday,
    Anniversary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    /// `MM-TT`
    pub day: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i16>,
    #[serde(default)]
    pub kind: PersonKind,
}

impl Person {
    fn month_day(&self) -> Option<(i8, i8)> {
        let (m, d) = self.day.split_once('-')?;
        if m.len() != 2 || d.len() != 2 {
            return None;
        }
        let (m, d) = (m.parse().ok()?, d.parse().ok()?);
        // 2000 war ein Schaltjahr.
        Date::new(2000, m, d).ok().map(|_| (m, d))
    }

    /// Der Tag in diesem Jahr; der 29.02. ist sonst der 28.
    pub fn in_year(&self, year: i16) -> Option<Date> {
        let (m, d) = self.month_day()?;
        Date::new(year, m, d).or_else(|_| Date::new(year, m, 28)).ok()
    }

    /// Nächster Tag ab `today`, heute eingeschlossen.
    pub fn next(&self, today: Date) -> Option<Date> {
        let this = self.in_year(today.year())?;
        if this >= today { Some(this) } else { self.in_year(today.year().checked_add(1)?) }
    }

    /// Alter oder Jahre an diesem Tag; im ersten Jahr und davor keins.
    pub fn years(&self, on: Date) -> Option<i16> {
        Some(on.year().checked_sub(self.year?)?).filter(|n| *n > 0)
    }

    pub fn valid(&self) -> bool {
        let name = self.name.trim();
        let Some((m, d)) = self.month_day() else { return false };
        !name.is_empty()
            && name.chars().count() <= MAX_NAME
            && !name.chars().any(char::is_control)
            && self.year.is_none_or(|y| (1800..=2200).contains(&y) && Date::new(y, m, d).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn person(day: &str, year: Option<i16>) -> Person {
        Person { name: "Oma Erna".into(), day: day.into(), year, kind: PersonKind::Birthday }
    }

    #[test]
    fn people_next_day_and_age() {
        let p = person("01-02", Some(1947));
        assert_eq!(p.next(date(2026, 12, 30)), Some(date(2027, 1, 2)));
        assert_eq!(p.years(date(2027, 1, 2)), Some(80));
        assert_eq!(p.next(date(2027, 1, 2)), Some(date(2027, 1, 2)));
        assert_eq!(person("01-02", Some(2027)).years(date(2027, 1, 2)), None);
        let leap = person("02-29", Some(2000));
        assert_eq!(leap.next(date(2027, 2, 28)), Some(date(2027, 2, 28)));
        assert_eq!(leap.next(date(2028, 2, 28)), Some(date(2028, 2, 29)));
        assert_eq!(leap.next(date(2027, 3, 1)), Some(date(2028, 2, 29)));
    }

    #[test]
    fn people_reject_nonsense() {
        assert!(person("02-29", None).valid() && person("02-29", Some(2000)).valid());
        for (day, year) in [("02-30", None), ("2-3", None), ("", None), ("02-29", Some(2001)), ("05-01", Some(3))] {
            assert!(!person(day, year).valid(), "{day}");
        }
        assert!(!Person { name: " ".into(), ..person("05-01", None) }.valid());
    }
}
