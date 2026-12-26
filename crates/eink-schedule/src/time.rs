//! Uhrzeiten, Datumsspannen und Wochentage.

use eink_core::{DateSpan, TimeSpan, Weekday, When};
use jiff::civil::{Date, DateTime};
use jiff::Zoned;

pub(crate) const DAY_MIN: i64 = 24 * 60;
const EPOCH: Date = Date::constant(1970, 1, 1);

/// `HH:MM` als Minute des Tages.
pub(crate) fn hhmm(s: &str) -> Option<u16> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    let h = number(&b[..2])?;
    let m = number(&b[3..])?;
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn number(digits: &[u8]) -> Option<u16> {
    digits.iter().try_fold(0u16, |n, d| {
        d.is_ascii_digit().then(|| n * 10 + u16::from(d - b'0'))
    })
}

/// Gültige Spanne `[from, to)`; `to < from` läuft über Mitternacht.
pub(crate) fn span(t: &TimeSpan) -> Option<(u16, u16)> {
    let (from, to) = (hhmm(&t.from)?, hhmm(&t.to)?);
    (from != to).then_some((from, to))
}

pub(crate) fn minute_of_day(t: DateTime) -> u16 {
    t.hour() as u16 * 60 + t.minute() as u16
}

/// Minuten der Wanduhr seit dem 01.01.1970 00:00.
pub(crate) fn wall_minutes(t: DateTime) -> i64 {
    day_number(t.date()) * DAY_MIN + i64::from(minute_of_day(t))
}

pub(crate) fn day_number(d: Date) -> i64 {
    d.duration_since(EPOCH).as_hours() / 24
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Dates {
    Fixed(Date, Date),
    /// `(Monat, Tag)`.
    Yearly((i8, i8), (i8, i8)),
}

impl Dates {
    pub(crate) fn parse(s: &DateSpan) -> Option<Dates> {
        if s.yearly {
            Some(Dates::Yearly(month_day(&s.from)?, month_day(&s.to)?))
        } else {
            let (from, to) = (full_date(&s.from)?, full_date(&s.to)?);
            (from <= to).then_some(Dates::Fixed(from, to))
        }
    }

    /// Beide Tage gehören dazu.
    pub(crate) fn contains(&self, d: Date) -> bool {
        match *self {
            Dates::Fixed(from, to) => from <= d && d <= to,
            Dates::Yearly(from, to) => {
                // Den 29.02. gibt es sonst nicht: dann gilt der 28.02.
                let fit = |md: (i8, i8)| {
                    if md == (2, 29) && !d.in_leap_year() {
                        (2, 28)
                    } else {
                        md
                    }
                };
                let day = (d.month(), d.day());
                if from <= to {
                    fit(from) <= day && day <= fit(to)
                } else {
                    day >= fit(from) || day <= fit(to)
                }
            }
        }
    }
}

fn month_day(s: &str) -> Option<(i8, i8)> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b'-' {
        return None;
    }
    let m = number(&b[..2])? as i8;
    let d = number(&b[3..])? as i8;
    // 2000 ist ein Schaltjahr, der 29.02. also erlaubt.
    Date::new(2000, m, d).ok().map(|_| (m, d))
}

fn full_date(s: &str) -> Option<Date> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y = number(&b[..4])? as i16;
    let m = number(&b[5..7])? as i8;
    let d = number(&b[8..])? as i8;
    Date::new(y, m, d).ok()
}

/// Auswertbare Form von [`When`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    pub dates: Option<Dates>,
    /// Bit 0 = Montag.
    weekdays: u8,
    pub time: Option<(u16, u16)>,
}

impl Window {
    /// `None`, wenn Datum oder Uhrzeit unlesbar sind: Der Eintrag gilt dann nie.
    pub(crate) fn parse(w: &When) -> Option<Window> {
        let dates = match &w.dates {
            Some(d) => Some(Dates::parse(d)?),
            None => None,
        };
        let time = match &w.time {
            Some(t) => Some(span(t)?),
            None => None,
        };
        let weekdays = if w.weekdays.is_empty() {
            0x7f
        } else {
            w.weekdays.iter().fold(0, |m, d| m | 1 << (*d as u8))
        };
        Some(Window {
            dates,
            weekdays,
            time,
        })
    }

    /// Beginnt das Fenster an diesem Tag?
    pub(crate) fn starts_on(&self, d: Date) -> bool {
        let weekday = Weekday::from(d.weekday()) as u8;
        self.weekdays & (1 << weekday) != 0 && self.dates.is_none_or(|x| x.contains(d))
    }

    pub(crate) fn matches(&self, t: DateTime) -> bool {
        let day = t.date();
        let Some((from, to)) = self.time else {
            return self.starts_on(day);
        };
        let now = minute_of_day(t);
        if from < to {
            from <= now && now < to && self.starts_on(day)
        } else if now >= from {
            self.starts_on(day)
        } else {
            // Nach Mitternacht zählt das Fenster zum Vortag.
            now < to && day.yesterday().is_ok_and(|d| self.starts_on(d))
        }
    }
}

/// Liegt `now` in der Ruhezeit `[start, end)`? Leere oder unlesbare Angaben
/// und `start == end` bedeuten: keine Ruhezeit.
pub fn in_quiet(start: &str, end: &str, now: &Zoned) -> bool {
    let (Some(from), Some(to)) = (hhmm(start), hhmm(end)) else {
        return false;
    };
    let t = minute_of_day(now.datetime());
    if from < to {
        from <= t && t < to
    } else {
        from > to && (t >= from || t < to)
    }
}
