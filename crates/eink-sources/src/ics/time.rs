//! Kalenderrechnung auf Ganzzahlen und die Zeitwerte aus ICS-Dateien.
//! „Civil“ heißt hier: Sekunden seit 1970-01-01 00:00 nach der Wanduhr.

use jiff::civil::{Date, DateTime};

pub const DAY: i64 = 86_400;

/// Tage seit 1970-01-01.
pub fn day_number(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn year_month_day(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(m <= 2),
        m,
        doy - (153 * mp + 2) / 5 + 1,
    )
}

/// 0 = Montag.
pub fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

pub fn month_len(y: i64, m: i64) -> i64 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn to_date(day: i64) -> Option<Date> {
    let (y, m, d) = year_month_day(day);
    Date::new(y.try_into().ok()?, m as i8, d as i8).ok()
}

pub fn to_datetime(civil: i64) -> Option<DateTime> {
    let s = civil.rem_euclid(DAY);
    let date = to_date(civil.div_euclid(DAY))?;
    Some(date.at((s / 3600) as i8, (s / 60 % 60) as i8, (s % 60) as i8, 0))
}

pub fn from_datetime(t: DateTime) -> i64 {
    day_number(t.year().into(), t.month().into(), t.day().into()) * DAY
        + i64::from(t.hour()) * 3600
        + i64::from(t.minute()) * 60
        + i64::from(t.second())
}

/// Woran ein Zeitwert hängt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    /// Nur ein Datum.
    Date,
    /// Uhrzeit ohne Zone.
    Floating,
    Utc,
    /// Nummer aus `Zones`.
    Zone(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub civil: i64,
    pub base: Base,
}

impl When {
    pub fn day(&self) -> i64 {
        self.civil.div_euclid(DAY)
    }
}

fn number(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

/// `20261224`, `20261224T180000`, `…Z`; dazu verbreitete Abweichungen: ISO mit
/// Trennzeichen, ohne Sekunden, mit Versatz statt `Z`.
pub fn parse_when(value: &str) -> Option<When> {
    let v = value.trim();
    if !v.is_ascii() {
        return None;
    }
    let (date, time) = match v.find(['T', 't', ' ']) {
        Some(i) => (&v[..i], v[i + 1..].trim()),
        None => (v, ""),
    };
    let date = date.replace('-', "");
    if date.len() != 8 {
        return None;
    }
    let (y, m, d) = (
        number(&date[..4])?,
        number(&date[4..6])?,
        number(&date[6..])?,
    );
    if !(1..=9998).contains(&y) || !(1..=12).contains(&m) || !(1..=month_len(y, m)).contains(&d) {
        return None;
    }
    let midnight = day_number(y, m, d) * DAY;
    if time.is_empty() {
        return Some(When {
            civil: midnight,
            base: Base::Date,
        });
    }
    let split = time.find(['Z', 'z', '+', '-']).unwrap_or(time.len());
    let (clock, zone) = time.split_at(split);
    let clock = clock.split('.').next()?.replace(':', "");
    if clock.len() != 4 && clock.len() != 6 {
        return None;
    }
    let (h, min) = (number(&clock[..2])?, number(&clock[2..4])?);
    let sec = if clock.len() == 6 {
        number(&clock[4..])?.min(59)
    } else {
        0
    };
    if min > 59 || h > 24 || (h == 24 && min + sec > 0) {
        return None;
    }
    let civil = midnight + h * 3600 + min * 60 + sec;
    Some(match zone {
        "" => When {
            civil,
            base: Base::Floating,
        },
        "Z" | "z" => When {
            civil,
            base: Base::Utc,
        },
        z => When {
            civil: civil - parse_offset(z)?,
            base: Base::Utc,
        },
    })
}

/// `+0100`, `-0330`, `+01:00`, `+013015` in Sekunden.
pub fn parse_offset(s: &str) -> Option<i64> {
    let s = s.trim();
    let (sign, digits) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    let digits = digits.replace(':', "");
    let n = number(&digits)?;
    let secs = match digits.len() {
        1 | 2 => n * 3600,
        4 => n / 100 * 3600 + n % 100 * 60,
        6 => n / 10_000 * 3600 + n / 100 % 100 * 60 + n % 100,
        _ => return None,
    };
    (secs <= 26 * 3600).then_some(sign * secs)
}

/// Dauer in zwei Teilen: Tage zählen nach der Wanduhr (über die
/// Zeitumstellung hinweg), Stunden nach der Stoppuhr.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub wall: i64,
    pub exact: i64,
}

/// `P1D`, `PT1H30M`, `P2W`. Negative Dauern gelten als 0.
pub fn parse_duration(s: &str) -> Option<Span> {
    let s = s.trim().to_ascii_uppercase();
    let negative = s.starts_with('-');
    let body = s.trim_start_matches(['+', '-']).strip_prefix('P')?;
    let mut span = Span::default();
    let mut digits = 0;
    let mut in_time = false;
    for (i, c) in body.char_indices() {
        let unit = match c {
            '0'..='9' => continue,
            'T' => {
                in_time = true;
                digits = i + 1;
                continue;
            }
            'W' => 7 * DAY,
            'D' => DAY,
            'H' => 3600,
            'M' if in_time => 60,
            'S' => 1,
            _ => return None,
        };
        let n = number(&body[digits..i])?.min(4_000_000_000 / unit) * unit;
        if unit >= DAY {
            span.wall += n;
        } else {
            span.exact += n;
        }
        digits = i + 1;
    }
    (digits == body.len()).then_some(if negative { Span::default() } else { span })
}
