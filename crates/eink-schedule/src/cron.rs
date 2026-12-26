//! Cron mit fünf Feldern, Verhalten wie in der früheren Go-Fassung.

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Zoned};

const MINUTE: SignedDuration = SignedDuration::from_mins(1);

/// Ein Feld als Bitmenge und ob es etwas anderes als `*` war.
fn field(text: &str, name: &str, min: u32, max: u32) -> Result<(u64, bool), String> {
    let bad = |what: &str| format!("Zeitplan, Feld {name}: {what} \"{text}\" ist ungültig.");
    let num = |s: &str| s.parse::<u32>().map_err(|_| bad("die Angabe"));
    let mut set = 0u64;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => match s.parse::<u32>() {
                Ok(n) if n > 0 => (r, Some(n)),
                _ => return Err(bad("die Schrittweite in")),
            },
            None => (part, None),
        };
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (num(a)?, num(b)?)
        } else {
            // "a/n" heißt: ab a bis zum Ende in Schritten von n.
            let v = num(range)?;
            (v, if step.is_some() { max } else { v })
        };
        if lo < min || hi > max || lo > hi {
            return Err(bad("der Bereich in"));
        }
        for v in (lo..=hi).step_by(step.unwrap_or(1) as usize) {
            set |= 1 << v;
        }
    }
    Ok((set, text != "*"))
}

struct Cron {
    minute: u64,
    hour: u64,
    dom: (u64, bool),
    month: u64,
    dow: (u64, bool),
}

impl Cron {
    fn parse(spec: &str) -> Result<Cron, String> {
        let f: Vec<&str> = spec.split_whitespace().collect();
        let [minute, hour, dom, month, dow] = f[..] else {
            return Err(format!(
                "Zeitplan braucht 5 Felder, angegeben sind {}.",
                f.len()
            ));
        };
        let mut dow = field(dow, "Wochentag", 0, 7)?;
        // 7 ist wie 0 der Sonntag.
        dow.0 = (dow.0 | dow.0 >> 7) & 0x7f;
        Ok(Cron {
            minute: field(minute, "Minute", 0, 59)?.0,
            hour: field(hour, "Stunde", 0, 23)?.0,
            dom: field(dom, "Tag", 1, 31)?,
            month: field(month, "Monat", 1, 12)?.0,
            dow,
        })
    }

    /// Sind Tag und Wochentag beide eingeschränkt, genügt einer davon.
    fn day_matches(&self, d: Date) -> bool {
        let dom = self.dom.0 >> d.day() & 1 == 1;
        let dow = self.dow.0 >> d.weekday().to_sunday_zero_offset() & 1 == 1;
        match (self.dom.1, self.dow.1) {
            (true, true) => dom || dow,
            (true, false) => dom,
            (false, true) => dow,
            (false, false) => true,
        }
    }
}

fn midnight(d: Date) -> DateTime {
    d.at(0, 0, 0, 0)
}

/// Sprung auf eine Wanduhrzeit, aber immer echt vorwärts: In der doppelten
/// Stunde kann die Umrechnung sonst zurückführen.
fn forward(
    tz: &TimeZone,
    to: Option<DateTime>,
    extra: SignedDuration,
    cur: &Zoned,
) -> Option<Zoned> {
    let next = to
        .and_then(|t| tz.to_ambiguous_zoned(t).compatible().ok())
        .and_then(|z| z.checked_add(extra).ok());
    match next {
        Some(z) if z.timestamp() > cur.timestamp() => Some(z),
        _ => cur.checked_add(MINUTE).ok(),
    }
}

/// Nächster Zeitpunkt echt nach `after`, in dessen Zeitzone. `None`, wenn es in
/// den nächsten 5 Jahren keinen gibt. Uhrzeiten, die bei der Umstellung im
/// Frühjahr ausfallen, lösen an dem Tag nicht aus.
/// Mehrere Ausdrücke, mit `;` getrennt, gelten zusammen (feste Uhrzeiten mit
/// verschiedenen Minuten).
pub fn cron_next(spec: &str, after: &Zoned) -> Result<Option<Zoned>, String> {
    let mut first: Option<Zoned> = None;
    for part in spec.split(';') {
        if let Some(next) = next_of(part, after)? {
            if first.as_ref().is_none_or(|f| next.timestamp() < f.timestamp()) {
                first = Some(next);
            }
        }
    }
    Ok(first)
}

fn next_of(spec: &str, after: &Zoned) -> Result<Option<Zoned>, String> {
    let cron = Cron::parse(spec)?;
    let tz = after.time_zone();
    let seconds = after.timestamp().as_second().div_euclid(60) * 60 + 60;
    let Ok(start) = jiff::Timestamp::from_second(seconds) else {
        return Ok(None);
    };
    let mut t = start.to_zoned(tz.clone());
    let Ok(deadline) = t.checked_add(Span::new().years(5)) else {
        return Ok(None);
    };
    while t.timestamp() < deadline.timestamp() {
        let d = t.date();
        let next = if cron.month >> d.month() & 1 == 0 {
            let first = d.first_of_month().checked_add(Span::new().months(1)).ok();
            forward(tz, first.map(midnight), SignedDuration::ZERO, &t)
        } else if !cron.day_matches(d) {
            forward(
                tz,
                d.tomorrow().ok().map(midnight),
                SignedDuration::ZERO,
                &t,
            )
        } else if cron.hour >> t.hour() & 1 == 0 {
            let this_hour = d.at(t.hour(), 0, 0, 0);
            forward(tz, Some(this_hour), SignedDuration::from_hours(1), &t)
        } else if cron.minute >> t.minute() & 1 == 0 {
            t.checked_add(MINUTE).ok()
        } else {
            return Ok(Some(t));
        };
        match next {
            Some(n) => t = n,
            None => break,
        }
    }
    Ok(None)
}
