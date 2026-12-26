//! Zonennamen auflösen: IANA, Windows, `VTIMEZONE` aus der Datei, zuletzt der
//! Versatz im Namen. Bekannte Namen gehen vor, weil mitgelieferte
//! `VTIMEZONE`-Blöcke oft gekürzt oder veraltet sind.

use jiff::tz::TimeZone;

use super::rule::Rule;
use super::time::{from_datetime, parse_offset, to_datetime, Base, When, DAY};
use super::windows;

/// Mehr verschiedene Zonen hat keine echte Datei.
pub const MAX_ZONES: usize = 256;
/// Wechsel je Abschnitt: jährlich ab 1601 reicht das bis 2200.
const MAX_CHANGES: usize = 600;

pub enum Zone {
    Utc,
    Known(TimeZone),
    /// Wechsel aufsteigend: Wanduhr davor, Versatz davor, Versatz danach.
    Table(Vec<(i64, i64, i64)>),
}

impl Zone {
    /// Wanduhr nach UTC-Sekunden. Doppelte Stunde: die erste. Fehlende Stunde:
    /// mit dem Versatz davor, 02:30 wird also 03:30.
    pub fn to_utc(&self, civil: i64) -> Option<i64> {
        Some(match self {
            Zone::Utc => civil,
            Zone::Known(tz) => tz.to_timestamp(to_datetime(civil)?).ok()?.as_second(),
            Zone::Table(changes) => {
                let i = changes
                    .partition_point(|(at, before, after)| civil >= at + (after - before).max(0));
                let offset = match i {
                    0 => changes.first()?.1,
                    i => changes[i - 1].2,
                };
                civil - offset
            }
        })
    }

    /// UTC-Sekunden nach Wanduhr. `None` in der zweiten Hälfte einer doppelten
    /// Stunde, dort gibt es keinen eindeutigen Rückweg.
    pub fn to_civil(&self, utc: i64) -> Option<i64> {
        let civil = match self {
            Zone::Utc => utc,
            Zone::Known(tz) => {
                from_datetime(tz.to_datetime(jiff::Timestamp::from_second(utc).ok()?))
            }
            Zone::Table(changes) => {
                let i = changes.partition_point(|(at, before, _)| utc >= at - before);
                utc + match i {
                    0 => changes.first()?.1,
                    i => changes[i - 1].2,
                }
            }
        };
        (self.to_utc(civil)? == utc).then_some(civil)
    }
}

/// Ein Abschnitt STANDARD oder DAYLIGHT.
#[derive(Default)]
pub struct Observance {
    pub start: Option<When>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub rules: Vec<Rule>,
    pub dates: Vec<When>,
}

#[derive(Default)]
pub struct Definition {
    pub id: String,
    /// `X-LIC-LOCATION`
    pub location: String,
    pub parts: Vec<Observance>,
}

impl Definition {
    fn table(&self, until: i64) -> Option<Zone> {
        let mut changes = vec![];
        for p in &self.parts {
            let (Some(start), Some(from), Some(to)) = (p.start, p.from, p.to) else {
                continue;
            };
            changes.push((start.civil, from, to));
            changes.extend(p.dates.iter().map(|d| (d.civil, from, to)));
            for r in &p.rules {
                let mut budget = 1_000_000;
                let mut left = MAX_CHANGES;
                r.each(
                    start.civil,
                    start.civil,
                    until.min(r.latest()),
                    &mut budget,
                    |t| {
                        let fits = r.until.is_none_or(|u| match u.base {
                            Base::Utc => t - from <= u.civil,
                            Base::Date => t < u.civil + DAY,
                            _ => t <= u.civil,
                        });
                        if fits {
                            changes.push((t, from, to));
                            left -= 1;
                        }
                        fits && left > 0
                    },
                );
            }
        }
        changes.sort_unstable_by_key(|(at, from, _)| at - from);
        changes.dedup();
        (!changes.is_empty()).then_some(Zone::Table(changes))
    }
}

/// Die Zonennamen einer Datei, durchnummeriert.
#[derive(Default)]
pub struct Names(Vec<String>);

impl Names {
    pub fn id(&mut self, name: &str) -> Base {
        let name = name.trim();
        if let Some(i) = self.0.iter().position(|n| n == name) {
            return Base::Zone(i as u16);
        }
        if name.is_empty() || self.0.len() == MAX_ZONES {
            return Base::Floating;
        }
        self.0.push(name.to_owned());
        Base::Zone(self.0.len() as u16 - 1)
    }
}

/// Zu jeder Nummer aus `Names` die Zone.
pub struct Zones {
    known: Vec<Zone>,
    local: Zone,
}

impl Zones {
    /// Unbekannte Namen gelten als Ortszeit.
    pub fn new(names: &Names, definitions: &[Definition], local: &TimeZone, until: i64) -> Self {
        let resolve = |name: &String| {
            let def = definitions.iter().find(|d| d.id == *name);
            known(name)
                .or_else(|| known(&def?.location))
                .map(Zone::Known)
                .or_else(|| def?.table(until))
                .or_else(|| from_offset(name, local))
                .unwrap_or_else(|| Zone::Known(local.clone()))
        };
        Zones {
            known: names.0.iter().map(resolve).collect(),
            local: Zone::Known(local.clone()),
        }
    }

    pub fn get(&self, base: Base) -> &Zone {
        match base {
            Base::Utc => &Zone::Utc,
            Base::Zone(i) => self.known.get(usize::from(i)).unwrap_or(&self.local),
            Base::Date | Base::Floating => &self.local,
        }
    }
}

fn known(name: &str) -> Option<TimeZone> {
    if name.is_empty() {
        return None;
    }
    if let Some(iana) = windows::iana_name(name) {
        return TimeZone::get(iana).ok();
    }
    if let Ok(tz) = TimeZone::get(name) {
        return Some(tz);
    }
    // „/mozilla.org/20050126_1/Europe/Berlin“, „tzone://Microsoft/Utc“
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
    (1..=3.min(parts.len().saturating_sub(1)))
        .rev()
        .find_map(|n| TimeZone::get(&parts[parts.len() - n..].join("/")).ok())
}

/// „(UTC+01:00) Amsterdam, Berlin“ oder „GMT+0100“ ohne Beschreibung. Passt der
/// Versatz zur Winterzeit am Ort, ist fast sicher die Ortszeit gemeint.
fn from_offset(name: &str, local: &TimeZone) -> Option<Zone> {
    let s = name.trim_start_matches('(');
    let s = ["UTC", "GMT"].iter().find_map(|p| s.strip_prefix(p))?;
    let end = s
        .find(|c: char| !matches!(c, '+' | '-' | ':' | '0'..='9'))
        .unwrap_or(s.len());
    let offset = if end == 0 {
        0
    } else {
        parse_offset(&s[..end])?
    };
    let winter = |month| {
        let noon = jiff::civil::date(2026, month, 1).at(12, 0, 0, 0);
        Some(i64::from(local.to_zoned(noon).ok()?.offset().seconds()))
    };
    if winter(1)?.min(winter(7)?) == offset {
        return Some(Zone::Known(local.clone()));
    }
    let offset = jiff::tz::Offset::from_seconds(offset as i32).ok()?;
    Some(Zone::Known(TimeZone::fixed(offset)))
}
