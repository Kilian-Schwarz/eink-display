//! Wiederholungsregeln (RFC 5545, 3.3.10), gerechnet nach der Wanduhr.

use super::time::{day_number, month_len, parse_when, weekday, year_month_day, Base, When, DAY};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Freq {
    Yearly,
    Monthly,
    Weekly,
    Daily,
    Hourly,
    Minutely,
    Secondly,
}

#[derive(Clone, Debug)]
pub struct Rule {
    freq: Freq,
    interval: i64,
    pub count: Option<u64>,
    pub until: Option<When>,
    /// Erster Wochentag, 0 = Montag.
    week_start: i64,
    /// Monate als Bits 1 bis 12.
    months: u16,
    month_days: Vec<i64>,
    year_days: Vec<i64>,
    weeks: Vec<i64>,
    /// Wochentage ohne Nummer als Bits 0 bis 6.
    weekdays: u8,
    /// `2TU`, `-1FR`.
    nth_weekdays: Vec<(i64, i64)>,
    hours: Vec<i64>,
    minutes: Vec<i64>,
    seconds: Vec<i64>,
    positions: Vec<i64>,
}

fn weekday_code(s: &str) -> Option<i64> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .iter()
        .position(|w| w.eq_ignore_ascii_case(s))
        .map(|i| i as i64)
}

/// Unbrauchbare Einträge entfallen, der Rest gilt weiter.
fn numbers(s: &str, min: i64, max: i64, negative: bool) -> Vec<i64> {
    let mut v: Vec<i64> = s
        .split(',')
        .filter_map(|n| n.trim().parse().ok())
        .filter(|n| (min..=max).contains(n) || (negative && (min..=max).contains(&-n)))
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

impl Rule {
    /// `None`, wenn nicht erkennbar ist, was wiederholt wird oder wie lange.
    pub fn parse(text: &str) -> Option<Rule> {
        let mut freq = None;
        let mut r = Rule {
            freq: Freq::Daily,
            interval: 1,
            count: None,
            until: None,
            week_start: 0,
            months: 0,
            month_days: vec![],
            year_days: vec![],
            weeks: vec![],
            weekdays: 0,
            nth_weekdays: vec![],
            hours: vec![],
            minutes: vec![],
            seconds: vec![],
            positions: vec![],
        };
        for part in text.split(';') {
            let Some((key, v)) = part.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match key.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match v.to_ascii_uppercase().as_str() {
                        "YEARLY" => Freq::Yearly,
                        "MONTHLY" => Freq::Monthly,
                        "WEEKLY" => Freq::Weekly,
                        "DAILY" => Freq::Daily,
                        "HOURLY" => Freq::Hourly,
                        "MINUTELY" => Freq::Minutely,
                        "SECONDLY" => Freq::Secondly,
                        _ => return None,
                    })
                }
                "INTERVAL" => r.interval = v.parse().unwrap_or(1).clamp(1, 1_000_000_000),
                "COUNT" => r.count = Some(v.parse().ok()?),
                // Notfalls zählt wenigstens das Datum.
                "UNTIL" => {
                    r.until = Some(parse_when(v).or_else(|| parse_when(v.get(..8)?))?);
                }
                "WKST" => r.week_start = weekday_code(v).unwrap_or(0),
                "BYMONTH" => {
                    r.months = numbers(v, 1, 12, false).iter().fold(0, |m, n| m | 1 << n);
                }
                "BYMONTHDAY" => r.month_days = numbers(v, 1, 31, true),
                "BYYEARDAY" => r.year_days = numbers(v, 1, 366, true),
                "BYWEEKNO" => r.weeks = numbers(v, 1, 53, true),
                "BYHOUR" => r.hours = numbers(v, 0, 23, false),
                "BYMINUTE" => r.minutes = numbers(v, 0, 59, false),
                "BYSECOND" => r.seconds = numbers(v, 0, 59, false),
                "BYSETPOS" => r.positions = numbers(v, 1, 366, true),
                "BYDAY" => {
                    for d in v.split(',').map(str::trim) {
                        let split = d.len().saturating_sub(2);
                        let (Some(n), Some(code)) = (d.get(..split), d.get(split..)) else {
                            continue;
                        };
                        let Some(day) = weekday_code(code) else {
                            continue;
                        };
                        match n.trim() {
                            "" => r.weekdays |= 1 << day,
                            n => match n.parse() {
                                Ok(0) => r.weekdays |= 1 << day,
                                Ok(n) => r.nth_weekdays.push((n, day)),
                                Err(_) => {}
                            },
                        }
                    }
                }
                "RSCALE" if !v.eq_ignore_ascii_case("GREGORIAN") => return None,
                _ => {}
            }
        }
        r.freq = freq?;
        if r.freq > Freq::Monthly {
            // „Der zweite Dienstag“ gibt es nur im Monat und im Jahr.
            for (_, day) in std::mem::take(&mut r.nth_weekdays) {
                r.weekdays |= 1 << day;
            }
        }
        Some(r)
    }

    /// Ergänzt aus dem ersten Termin, was die Regel offen lässt.
    fn complete(&self, start: i64) -> Rule {
        let mut r = self.clone();
        let day = start.div_euclid(DAY);
        let (_, month, month_day) = year_month_day(day);
        let no_day = r.month_days.is_empty()
            && r.year_days.is_empty()
            && r.weekdays == 0
            && r.nth_weekdays.is_empty();
        if no_day {
            match r.freq {
                Freq::Yearly if !r.weeks.is_empty() => r.weekdays = 1 << weekday(day),
                Freq::Yearly => {
                    if r.months == 0 {
                        r.months = 1 << month;
                    }
                    r.month_days.push(month_day);
                }
                Freq::Monthly if r.weeks.is_empty() => r.month_days.push(month_day),
                Freq::Weekly if r.weeks.is_empty() => r.weekdays = 1 << weekday(day),
                _ => {}
            }
        }
        let clock = start.rem_euclid(DAY);
        if r.freq < Freq::Hourly && r.hours.is_empty() {
            r.hours.push(clock / 3600);
        }
        if r.freq < Freq::Minutely && r.minutes.is_empty() {
            r.minutes.push(clock / 60 % 60);
        }
        if r.freq < Freq::Secondly && r.seconds.is_empty() {
            r.seconds.push(clock % 60);
        }
        r
    }

    /// Nur für vervollständigte Regeln.
    fn day_matches(&self, day: i64) -> bool {
        let (y, m, d) = year_month_day(day);
        if self.months != 0 && self.months & (1 << m) == 0 {
            return false;
        }
        let len = month_len(y, m);
        if !self.month_days.is_empty()
            && !self.month_days.contains(&d)
            && !self.month_days.contains(&(d - len - 1))
        {
            return false;
        }
        if self.weekdays != 0 || !self.nth_weekdays.is_empty() {
            let wd = weekday(day);
            // Bezug ist der Monat, bei YEARLY ohne BYMONTH das Jahr.
            let (index, len) = if self.freq == Freq::Yearly && self.months == 0 {
                let first = day_number(y, 1, 1);
                (day - first, day_number(y + 1, 1, 1) - first)
            } else {
                (d - 1, len)
            };
            let (from_start, from_end) = (index / 7 + 1, -((len - 1 - index) / 7 + 1));
            if self.weekdays & (1 << wd) == 0
                && !self
                    .nth_weekdays
                    .iter()
                    .any(|(n, w)| *w == wd && (*n == from_start || *n == from_end))
            {
                return false;
            }
        }
        if !self.year_days.is_empty() {
            let n = day - day_number(y, 1, 1) + 1;
            let len = day_number(y + 1, 1, 1) - day_number(y, 1, 1);
            if !self.year_days.contains(&n) && !self.year_days.contains(&(n - len - 1)) {
                return false;
            }
        }
        if !self.weeks.is_empty() {
            let (week, total) = self.week_of(day);
            if !self.weeks.contains(&week) && !self.weeks.contains(&(week - total - 1)) {
                return false;
            }
        }
        true
    }

    fn week_begin(&self, day: i64) -> i64 {
        day - (weekday(day) - self.week_start).rem_euclid(7)
    }

    /// Kalenderwoche und Anzahl der Wochen im zugehörigen Jahr. Woche 1 ist die
    /// erste mit mindestens vier Tagen, enthält also den 4. Januar.
    fn week_of(&self, day: i64) -> (i64, i64) {
        let begin = self.week_begin(day);
        // Der vierte Tag der Woche liegt immer im Jahr der Woche.
        let (y, ..) = year_month_day(begin + 3);
        let first = self.week_begin(day_number(y, 1, 4));
        let next = self.week_begin(day_number(y + 1, 1, 4));
        ((begin - first) / 7 + 1, (next - first) / 7)
    }

    /// Ruft `emit` aufsteigend für alle Termine in `[from, stop]` auf, bis es
    /// `false` liefert. `budget` begrenzt die Rechenschritte.
    pub fn each(
        &self,
        start: i64,
        from: i64,
        stop: i64,
        budget: &mut u32,
        mut emit: impl FnMut(i64) -> bool,
    ) {
        let r = self.complete(start);
        let start_day = start.div_euclid(DAY);
        let (start_year, start_month, _) = year_month_day(start_day);
        let unit = match r.freq {
            Freq::Yearly | Freq::Monthly => 0,
            Freq::Weekly => 7 * DAY,
            Freq::Daily => DAY,
            Freq::Hourly => 3600,
            Freq::Minutely => 60,
            Freq::Secondly => 1,
        };
        let base = match r.freq {
            Freq::Weekly => r.week_begin(start_day) * DAY,
            Freq::Yearly | Freq::Monthly => 0,
            _ => start.div_euclid(unit) * unit,
        };
        let start_index = match r.freq {
            Freq::Yearly => start_year,
            _ => start_year * 12 + start_month - 1,
        };

        // Uhrzeiten eines Tages, bei stündlich und feiner nur der Teil unterhalb der Einheit.
        let or_zero = |v: &[i64]| if v.is_empty() { vec![0] } else { v.to_vec() };
        let hours = if r.freq < Freq::Hourly {
            or_zero(&r.hours)
        } else {
            vec![0]
        };
        let minutes = if r.freq < Freq::Minutely {
            or_zero(&r.minutes)
        } else {
            vec![0]
        };
        let seconds = if r.freq < Freq::Secondly {
            or_zero(&r.seconds)
        } else {
            vec![0]
        };
        let mut clocks = Vec::with_capacity(hours.len() * minutes.len() * seconds.len());
        for h in &hours {
            for m in &minutes {
                clocks.extend(seconds.iter().map(|s| (h * 3600 + m * 60 + s) as i32));
            }
        }

        // Ohne COUNT lässt sich alles vor dem Fenster überspringen.
        let mut k = 0;
        if r.count.is_none() && from > start {
            let (y, m, _) = year_month_day(from.div_euclid(DAY));
            k = match r.freq {
                Freq::Yearly => (y - start_index) / r.interval,
                Freq::Monthly => (y * 12 + m - 1 - start_index) / r.interval,
                _ => (from - base) / (unit * r.interval),
            };
        }
        let mut left = r.count.unwrap_or(u64::MAX);
        let mut days: Vec<i64> = Vec::new();
        let mut picks: Vec<i64> = Vec::new();

        loop {
            // Zeitraum bestimmen: erster Tag, Anzahl Tage, Beginn.
            let (first_day, n_days, begin) = match r.freq {
                Freq::Yearly => {
                    let y = start_index + k * r.interval;
                    let d = day_number(y, 1, 1);
                    (d, day_number(y + 1, 1, 1) - d, d * DAY)
                }
                Freq::Monthly => {
                    let i = start_index + k * r.interval;
                    let (y, m) = (i.div_euclid(12), i.rem_euclid(12) + 1);
                    let d = day_number(y, m, 1);
                    (d, month_len(y, m), d * DAY)
                }
                _ => {
                    let t = base + k * r.interval * unit;
                    (
                        t.div_euclid(DAY),
                        if r.freq == Freq::Weekly { 7 } else { 1 },
                        t,
                    )
                }
            };
            if begin > stop || left == 0 {
                return;
            }
            let cost = n_days as u32;
            if *budget < cost {
                *budget = 0;
                return;
            }
            *budget -= cost;
            k += 1;

            days.clear();
            days.extend((first_day..first_day + n_days).filter(|d| r.day_matches(*d)));
            // Tagesbeginn, bei stündlich und feiner Beginn der Einheit.
            let mut offset = 0;
            if r.freq >= Freq::Hourly {
                offset = begin.rem_euclid(DAY);
                let miss = |list: &[i64], v: i64| !list.is_empty() && !list.contains(&v);
                // Bis zum Ende des unpassenden Tages, der Stunde, der Minute springen.
                let skip = if days.is_empty() {
                    DAY
                } else if miss(&r.hours, offset / 3600) {
                    3600
                } else if r.freq >= Freq::Minutely && miss(&r.minutes, offset / 60 % 60) {
                    60
                } else if r.freq == Freq::Secondly && miss(&r.seconds, offset % 60) {
                    1
                } else {
                    0
                };
                if skip > 0 {
                    let target = (begin.div_euclid(skip) + 1) * skip;
                    let step = r.interval * unit;
                    k = k.max((target - base + step - 1) / step);
                    continue;
                }
            }

            let total = (days.len() * clocks.len()) as i64;
            let at = |i: i64| {
                let i = i as usize;
                days[i / clocks.len()] * DAY + offset + i64::from(clocks[i % clocks.len()])
            };
            let mut visit = |t: i64| -> bool {
                if t < start {
                    return true;
                }
                if t > stop || left == 0 {
                    return false;
                }
                left -= 1;
                t < from || emit(t)
            };
            if r.positions.is_empty() {
                for i in 0..total {
                    if i >= n_days {
                        if *budget == 0 {
                            return;
                        }
                        *budget -= 1;
                    }
                    if !visit(at(i)) {
                        return;
                    }
                }
            } else {
                picks.clear();
                picks.extend(
                    r.positions
                        .iter()
                        .map(|p| if *p > 0 { p - 1 } else { total + p })
                        .filter(|i| (0..total).contains(i)),
                );
                picks.sort_unstable();
                picks.dedup();
                for i in &picks {
                    if !visit(at(*i)) {
                        return;
                    }
                }
            }
        }
    }

    /// Ob der erste Termin selbst zur Regel passt.
    pub fn covers(&self, start: i64, budget: &mut u32) -> bool {
        let mut hit = false;
        self.each(start, start, start, budget, |_| {
            hit = true;
            false
        });
        hit
    }

    /// Letzter möglicher Zeitpunkt nach der Wanduhr, großzügig aufgerundet:
    /// Die genaue Grenze hängt an der Zone und wird beim Termin geprüft.
    pub fn latest(&self) -> i64 {
        self.until.map_or(i64::MAX, |u| match u.base {
            Base::Utc => u.civil + DAY,
            _ => (u.day() + 1) * DAY,
        })
    }
}
