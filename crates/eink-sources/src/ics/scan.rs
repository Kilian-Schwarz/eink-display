//! Liest Termine und Zonenbeschreibungen nacheinander aus der Datei.

use super::lines::{plain_text, Lines, Prop};
use super::rule::Rule;
use super::time::{parse_duration, parse_offset, parse_when, Base, Span, When};
use super::zone::{Definition, Names, Observance};

/// Zeichen je Text. Auf das Display passt weniger.
const MAX_TEXT: usize = 120;
/// Einzeltermine je Serie (RDATE, EXDATE).
const MAX_DATES: usize = 20_000;
const MAX_RULES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    At(When),
    After(Span),
}

#[derive(Default)]
pub struct RawEvent {
    pub uid: String,
    pub title: String,
    pub location: String,
    pub start: Option<When>,
    pub end: Option<End>,
    pub recurrence_id: Option<When>,
    /// `RANGE=THISANDFUTURE`
    pub and_future: bool,
    pub rules: Vec<Rule>,
    pub extra: Vec<(When, Option<End>)>,
    pub except: Vec<When>,
    pub cancelled: bool,
    pub sequence: u32,
    /// Outlook schreibt ganztägige Termine auch als Mitternacht bis Mitternacht.
    pub outlook_all_day: bool,
}

pub enum Item {
    Event(RawEvent),
    Zone(Definition),
}

#[derive(PartialEq)]
enum Inside {
    Nothing,
    Event,
    /// Alarme und anderes innerhalb eines Termins, Tiefe.
    EventChild(u32),
    Zone,
    Observance,
}

/// Übergibt jeden Termin und jede Zone an `each`. `false`, wenn die Datei kein
/// Kalender ist.
pub fn scan(bytes: &[u8], names: &mut Names, mut each: impl FnMut(Item)) -> bool {
    let mut is_calendar = false;
    let mut inside = Inside::Nothing;
    let mut event = RawEvent::default();
    let mut zone = Definition::default();
    let mut buf = Vec::new();
    let mut name_buf = [0; 32];

    for raw in Lines::new(bytes) {
        if !raw.complete && inside == Inside::Event {
            // Abgeschnittene Datei: Der letzte Wert ist vermutlich unvollständig.
            let mut n = [0; 32];
            if raw.name(&mut n) != "END" {
                break;
            }
        }
        let name = raw.name(&mut name_buf);
        let wanted = match name {
            "BEGIN" | "END" => true,
            "" => false,
            _ => match inside {
                Inside::Event => matches!(
                    name,
                    "UID"
                        | "SUMMARY"
                        | "LOCATION"
                        | "DTSTART"
                        | "DTEND"
                        | "DURATION"
                        | "RRULE"
                        | "RDATE"
                        | "EXDATE"
                        | "RECURRENCE-ID"
                        | "STATUS"
                        | "SEQUENCE"
                        | "X-MICROSOFT-CDO-ALLDAYEVENT"
                ),
                Inside::Zone => matches!(name, "TZID" | "X-LIC-LOCATION"),
                Inside::Observance => {
                    matches!(
                        name,
                        "DTSTART" | "TZOFFSETFROM" | "TZOFFSETTO" | "RRULE" | "RDATE"
                    )
                }
                _ => false,
            },
        };
        if !wanted {
            continue;
        }
        raw.unfold_into(&mut buf);
        let Some(prop) = Prop::parse(&buf) else {
            continue;
        };
        let text = prop.text();
        let value = text.trim();

        if name == "BEGIN" || name == "END" {
            let begin = name == "BEGIN";
            let component = value.to_ascii_uppercase();
            is_calendar |= begin && matches!(component.as_str(), "VCALENDAR" | "VEVENT");
            match (begin, component.as_str()) {
                // Beendet auch einen Termin, dessen END fehlt.
                (_, "VEVENT" | "VCALENDAR") => {
                    if matches!(inside, Inside::Event | Inside::EventChild(_)) {
                        each(Item::Event(std::mem::take(&mut event)));
                    }
                    let opens = begin && component == "VEVENT";
                    inside = if opens {
                        Inside::Event
                    } else {
                        Inside::Nothing
                    };
                }
                (true, "VTIMEZONE") if inside == Inside::Nothing => inside = Inside::Zone,
                (false, "VTIMEZONE") => {
                    if matches!(inside, Inside::Zone | Inside::Observance) {
                        each(Item::Zone(std::mem::take(&mut zone)));
                        inside = Inside::Nothing;
                    }
                }
                (true, _) => match inside {
                    Inside::Event => inside = Inside::EventChild(1),
                    Inside::EventChild(n) => inside = Inside::EventChild(n + 1),
                    Inside::Zone => {
                        zone.parts.push(Observance::default());
                        inside = Inside::Observance;
                    }
                    _ => {}
                },
                (false, _) => match inside {
                    Inside::EventChild(1) => inside = Inside::Event,
                    Inside::EventChild(n) => inside = Inside::EventChild(n - 1),
                    Inside::Observance => inside = Inside::Zone,
                    _ => {}
                },
            }
            continue;
        }

        match inside {
            Inside::Event => event_property(&mut event, name, &buf, &prop, names),
            Inside::Zone if name == "TZID" => zone.id = value.trim_matches('"').to_owned(),
            Inside::Zone => zone.location = value.to_owned(),
            Inside::Observance => {
                let Some(part) = zone.parts.last_mut() else {
                    continue;
                };
                match name {
                    "DTSTART" => part.start = parse_when(value),
                    "TZOFFSETFROM" => part.from = parse_offset(value),
                    "TZOFFSETTO" => part.to = parse_offset(value),
                    "RRULE" => part.rules.extend(Rule::parse(value)),
                    _ => part
                        .dates
                        .extend(value.split(',').take(1_000).filter_map(parse_when)),
                }
            }
            _ => {}
        }
    }
    // Datei ohne Ende: behalten, was schon anzeigbar ist.
    if matches!(inside, Inside::Event | Inside::EventChild(_)) && !event.title.is_empty() {
        each(Item::Event(event));
    }
    is_calendar
}

fn event_property(e: &mut RawEvent, name: &str, line: &[u8], prop: &Prop, names: &mut Names) {
    let text = prop.text();
    let value = text.trim();
    match name {
        "UID" => e.uid = short_uid(value),
        "SUMMARY" => e.title = plain_text(value, " ", MAX_TEXT),
        "LOCATION" => e.location = plain_text(value, ", ", MAX_TEXT),
        "STATUS" => e.cancelled = value.eq_ignore_ascii_case("CANCELLED"),
        "SEQUENCE" => e.sequence = value.parse().unwrap_or(0),
        "X-MICROSOFT-CDO-ALLDAYEVENT" => e.outlook_all_day = value.eq_ignore_ascii_case("TRUE"),
        "DURATION" => {
            if let (Some(d), None) = (parse_duration(value), e.end) {
                e.end = Some(End::After(d));
            }
        }
        // Eine unlesbare Regel lässt den ersten Termin stehen.
        "RRULE" if e.rules.len() < MAX_RULES => e.rules.extend(Rule::parse(value)),
        "DTSTART" => e.start = dates(line, prop, names, 1).first().map(|d| d.0),
        "DTEND" => {
            if let Some((end, _)) = dates(line, prop, names, 1).first() {
                e.end = Some(End::At(*end));
            }
        }
        "RECURRENCE-ID" => {
            e.recurrence_id = dates(line, prop, names, 1).first().map(|d| d.0);
            e.and_future = prop
                .param("RANGE")
                .is_some_and(|r| r.eq_ignore_ascii_case("THISANDFUTURE"));
        }
        "RDATE" => {
            let room = MAX_DATES.saturating_sub(e.extra.len());
            e.extra.extend(dates(line, prop, names, room));
        }
        "EXDATE" => {
            let room = MAX_DATES.saturating_sub(e.except.len());
            e.except
                .extend(dates(line, prop, names, room).into_iter().map(|d| d.0));
        }
        _ => {}
    }
}

/// Sehr lange Kennungen (Exchange) gekürzt, aber weiterhin eindeutig.
fn short_uid(uid: &str) -> String {
    match uid.char_indices().nth(MAX_TEXT) {
        None => uid.to_owned(),
        Some(_) => {
            let head: String = uid.chars().take(MAX_TEXT - 16).collect();
            format!("{head}{:016x}", super::hash(uid))
        }
    }
}

/// Zeitwerte einer Zeile samt Ende bei `VALUE=PERIOD`.
fn dates(line: &[u8], prop: &Prop, names: &mut Names, max: usize) -> Vec<(When, Option<End>)> {
    let found = read_dates(prop, names, max);
    if !found.is_empty() {
        return found;
    }
    Prop::parse_last_colon(line).map_or(found, |p| read_dates(&p, names, max))
}

fn read_dates(prop: &Prop, names: &mut Names, max: usize) -> Vec<(When, Option<End>)> {
    let date_only = prop
        .param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
    let mut zone = None;
    let mut read = |s: &str| {
        let mut w = parse_when(s)?;
        if date_only {
            w = When {
                civil: w.day() * super::time::DAY,
                base: Base::Date,
            };
        }
        if w.base == Base::Floating {
            w.base = *zone.get_or_insert_with(|| {
                prop.param("TZID")
                    .map_or(Base::Floating, |id| names.id(&id))
            });
        }
        Some(w)
    };
    prop.text()
        .split([',', ';'])
        .filter_map(|v| {
            let (start, end) = v.split_once('/').map_or((v, None), |(s, e)| (s, Some(e)));
            let start = read(start)?;
            let end = end.and_then(|e| {
                parse_duration(e)
                    .map(End::After)
                    .or_else(|| read(e).map(End::At))
            });
            Some((start, end))
        })
        .take(max)
        .collect()
}
