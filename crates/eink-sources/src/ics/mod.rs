//! Kalenderdateien.
//!
//! Die Datei wird zweimal zeilenweise gelesen: erst Zonen und geänderte
//! Einzeltermine, dann die Termine selbst. So liegt nie mehr als ein Termin
//! im Speicher, abgesehen vom Ergebnis.

mod lines;
mod rule;
mod scan;
mod time;
mod windows;
mod zone;

#[cfg(test)]
mod tests;

use std::hash::{Hash, Hasher};

use eink_core::{Event, EventTime, FetchError};
use jiff::tz::TimeZone;
use jiff::Timestamp;

use scan::{scan, End, Item, RawEvent};
use time::{from_datetime, to_date, Base, Span, When, DAY};
use zone::{Names, Zones, MAX_ZONES};

/// Mehr Termine kommen nicht zurück; es bleiben die frühesten.
const MAX_EVENTS: usize = 10_000;
/// Änderungen „für alle folgenden“. Verbreitete Programme teilen die Serie
/// stattdessen auf, echte Dateien haben kaum welche.
const MAX_RANGES: usize = 1_000;
/// Rechenschritte je Serie und je Datei, gegen absichtlich teure Regeln.
const SERIES_STEPS: u32 = 1_000_000;
const FILE_STEPS: u32 = 8_000_000;

/// Alle Termine, die `[from, to)` berühren, nach Beginn sortiert, Serien
/// aufgelöst. `local` gilt für Zeiten ohne Zone. Unlesbare Termine fehlen;
/// `Err` nur, wenn es gar kein Kalender ist.
pub fn events(
    bytes: &[u8],
    from: Timestamp,
    to: Timestamp,
    local: &TimeZone,
) -> Result<Vec<Event>, FetchError> {
    let mut names = Names::default();
    let mut definitions = vec![];
    let mut changes: Vec<Change> = vec![];
    let mut versions: Vec<(u64, u32)> = vec![];
    let mut ranges = 0;
    let is_calendar = scan(bytes, &mut names, |item| match item {
        Item::Zone(z) if definitions.len() < MAX_ZONES => definitions.push(z),
        Item::Zone(_) => {}
        Item::Event(e) => {
            if e.uid.is_empty() || (e.start.is_none() && !e.cancelled) {
                return;
            }
            versions.push((version_key(&e), e.sequence));
            if let Some(id) = e.recurrence_id {
                ranges += usize::from(e.and_future);
                let following = e.and_future && ranges <= MAX_RANGES;
                changes.push(Change {
                    uid: hash(&e.uid),
                    id,
                    start: e.start.filter(|_| !e.cancelled),
                    end: e.end,
                    following: following.then(|| Box::new((title(e.title), e.location))),
                });
            }
        }
    });
    if !is_calendar {
        return Err(FetchError::Invalid);
    }

    let mut x = Expander {
        zones: Zones::new(&names, &definitions, local, to.as_second() + 366 * DAY),
        tz: local,
        from: from.as_second(),
        to: to.as_second(),
        replaced: vec![],
        ranges: vec![],
        found: vec![],
        steps: FILE_STEPS,
    };
    drop(definitions);
    changes.into_iter().for_each(|c| x.register(c));
    x.replaced.sort_unstable();
    x.replaced.shrink_to_fit();
    x.ranges.sort_by_key(|r| (r.uid, r.at));

    // Von mehrfach vorhandenen Terminen gilt die höchste Nummer.
    versions.sort_unstable();
    let mut newest: Vec<(u64, u32)> = vec![];
    for pair in versions.windows(2) {
        if pair[0].0 == pair[1].0 {
            if newest.last().is_some_and(|l| l.0 == pair[1].0) {
                newest.pop();
            }
            newest.push(pair[1]);
        }
    }
    drop(versions);

    scan(bytes, &mut names, |item| {
        let Item::Event(e) = item else { return };
        let outdated = !e.uid.is_empty()
            && newest
                .binary_search_by_key(&version_key(&e), |n| n.0)
                .is_ok_and(|i| e.sequence < newest[i].1);
        if !outdated && !e.cancelled {
            x.expand(e);
        }
    });
    x.trim();
    Ok(x.found.into_iter().map(|(_, e)| e).collect())
}

fn hash(value: impl Hash) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// Gleich für verschiedene Fassungen desselben Termins.
fn version_key(e: &RawEvent) -> u64 {
    hash((&e.uid, e.recurrence_id.map(|r| r.civil)))
}

/// Merkmal eines Einzeltermins innerhalb seiner Serie. Kalender mischen Datum
/// und Uhrzeit, deshalb gibt es drei Arten.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Mark {
    /// Zeitpunkt in UTC.
    At(i64),
    /// Reines Datum: trifft jeden Termin des Tages.
    Day(i64),
    /// Mitternacht: trifft ganztägige Termine.
    Midnight(i64),
}

/// Geänderter oder gestrichener Einzeltermin, vor dem Auflösen der Zonen.
struct Change {
    uid: u64,
    id: When,
    /// Fehlt bei gestrichenen.
    start: Option<When>,
    end: Option<End>,
    /// Titel und Ort, wenn die Änderung auch für alle folgenden gilt.
    following: Option<Box<(String, String)>>,
}

/// Änderung ab einem Termin für alle folgenden.
struct Range {
    uid: u64,
    at: i64,
    all_day: bool,
    shift: i64,
    /// `None`: Die Serie endet hier.
    event: Option<(String, String, Span)>,
}

struct Expander<'a> {
    zones: Zones,
    tz: &'a TimeZone,
    from: i64,
    to: i64,
    replaced: Vec<(u64, Mark)>,
    ranges: Vec<Range>,
    /// Mit Beginn in UTC zum Sortieren.
    found: Vec<(i64, Event)>,
    steps: u32,
}

impl Expander<'_> {
    fn utc(&self, w: When) -> Option<i64> {
        self.zones.get(w.base).to_utc(w.civil)
    }

    /// Wanduhr am Ort für einen UTC-Wert, sonst die eigene.
    fn local_civil(&self, w: When) -> i64 {
        match (w.base, Timestamp::from_second(w.civil)) {
            (Base::Utc, Ok(t)) => from_datetime(self.tz.to_datetime(t)),
            _ => w.civil,
        }
    }

    /// `base` gilt für Werte ohne Zone: gemeint ist die des Termins.
    fn marks(&self, mut w: When, base: Base, mut add: impl FnMut(Mark)) {
        if w.base == Base::Date {
            return add(Mark::Day(w.day()));
        }
        if w.base == Base::Floating && base != Base::Date {
            w.base = base;
        }
        if let Some(t) = self.utc(w) {
            add(Mark::At(t));
        }
        for civil in [w.civil, self.local_civil(w)] {
            if civil.rem_euclid(DAY) == 0 {
                add(Mark::Midnight(civil.div_euclid(DAY)));
            }
        }
    }

    fn register(&mut self, c: Change) {
        let Change { uid, id, .. } = c;
        let mut marks = vec![];
        self.marks(id, c.start.map_or(Base::Floating, |s| s.base), |m| {
            marks.push((uid, m))
        });
        self.replaced.extend(marks);
        let Some(texts) = c.following else { return };
        let all_day = id.base == Base::Date;
        let Some(at) = (if all_day {
            Some(id.day())
        } else {
            self.utc(id)
        }) else {
            return;
        };
        let (shift, event) = match c.start {
            None => (0, None),
            Some(s) if (s.base == Base::Date) != all_day => return,
            Some(s) => {
                // Bei verschiedenen Zonen zählt der Abstand der Zeitpunkte.
                let shift = if s.base == id.base {
                    s.civil - id.civil
                } else {
                    let Some(t) = self.utc(s) else { return };
                    t - at
                };
                (shift, Some((texts.0, texts.1, self.span(s, c.end))))
            }
        };
        self.ranges.push(Range {
            uid,
            at,
            all_day,
            shift,
            event,
        });
    }

    /// Dauer ab `start`. Ganztägig immer volle Tage, mindestens einer.
    fn span(&self, start: When, end: Option<End>) -> Span {
        if start.base == Base::Date {
            let days = match end {
                None => 1,
                Some(End::After(d)) => (d.wall + d.exact + DAY - 1) / DAY,
                // Der Endtag zählt nicht mit, außer er hat eine Uhrzeit.
                Some(End::At(e)) => (self.local_civil(e) + DAY - 1).div_euclid(DAY) - start.day(),
            };
            return Span {
                wall: days.max(1) * DAY,
                exact: 0,
            };
        }
        match end {
            None => Span::default(),
            Some(End::After(d)) => d,
            Some(End::At(e))
                if e.base == start.base || matches!(e.base, Base::Date | Base::Floating) =>
            {
                Span {
                    wall: (e.civil - start.civil).max(0),
                    exact: 0,
                }
            }
            Some(End::At(e)) => {
                let exact = self.utc(e).zip(self.utc(start)).map_or(0, |(e, s)| e - s);
                Span {
                    wall: 0,
                    exact: exact.max(0),
                }
            }
        }
    }

    fn expand(&mut self, mut e: RawEvent) {
        let Some(mut start) = e.start else { return };
        if e.outlook_all_day && start.base != Base::Date {
            let day = |w: When| {
                let civil = self.local_civil(w);
                (civil.rem_euclid(DAY) == 0).then_some(When {
                    civil,
                    base: Base::Date,
                })
            };
            if let Some(d) = day(start) {
                start = d;
                if let Some(End::At(end)) = e.end {
                    e.end = Some(day(end).map_or(End::At(end), End::At));
                }
            }
        }
        e.title = title(e.title);
        let all_day = start.base == Base::Date;
        let span = self.span(start, e.end);
        let mut dates: Vec<(i64, Span)> = vec![(start.civil, span)];
        if e.recurrence_id.is_some() {
            self.emit(&e, start.base, start.civil, span);
            return;
        }

        let uid = hash(&e.uid);
        let known = |list: &[(u64, Mark)]| {
            let i = list.partition_point(|r| r.0 < uid);
            !e.uid.is_empty() && list.get(i).is_some_and(|r| r.0 == uid)
        };
        let has_replaced = known(&self.replaced);
        let first_range = self.ranges.partition_point(|r| r.uid < uid);
        let ranges = if e.uid.is_empty() {
            0
        } else {
            self.ranges[first_range..]
                .iter()
                .take_while(|r| r.uid == uid)
                .count()
        };
        let ranges = first_range..first_range + ranges;

        // Wie weit vor dem Fenster ein Termin beginnen und noch hineinragen kann.
        let mut before = span.wall + span.exact;
        let mut after = 0;
        for r in &self.ranges[ranges.clone()] {
            let length = r.event.as_ref().map_or(0, |(_, _, s)| s.wall + s.exact);
            before = before.max(length + r.shift);
            after = after.max(-r.shift);
        }
        let first = self.from - before - 2 * DAY;
        let last = self.to + after + 2 * DAY;

        for rule in &mut e.rules {
            let mut budget = SERIES_STEPS.min(self.steps);
            let granted = budget;
            // Der erste Termin zählt immer mit, auch wenn die Regel ihn nicht trifft.
            if let Some(n) = rule.count {
                if !rule.covers(start.civil, &mut budget) {
                    rule.count = Some(n.saturating_sub(1));
                }
            }
            let mut left = MAX_EVENTS;
            let zone = self.zones.get(start.base);
            rule.each(
                start.civil,
                first,
                last.min(rule.latest()),
                &mut budget,
                |t| {
                    let fits = rule.until.is_none_or(|until| {
                        if all_day {
                            let day = match until.base {
                                // UTC-Mitternacht meint das Datum selbst.
                                Base::Utc if until.civil.rem_euclid(DAY) != 0 => {
                                    self.local_civil(until).div_euclid(DAY)
                                }
                                _ => until.day(),
                            };
                            return t.div_euclid(DAY) <= day;
                        }
                        match until.base {
                            Base::Date => t.div_euclid(DAY) <= until.day(),
                            Base::Utc => zone.to_utc(t).is_some_and(|t| t <= until.civil),
                            _ => t <= until.civil,
                        }
                    });
                    // Uhrzeiten ganztägiger Serien fallen weg.
                    let t = if all_day { t.div_euclid(DAY) * DAY } else { t };
                    if fits {
                        dates.push((t, span));
                        left -= 1;
                    }
                    fits && left > 0
                },
            );
            self.steps -= granted - budget;
        }
        dates.sort_by_key(|d| d.0);
        dates.dedup_by_key(|d| d.0);

        // Zusatztermine können eine andere Zone haben und stehen deshalb für sich.
        let mut extra: Vec<(When, Span)> = vec![];
        for (w, end) in &e.extra {
            let mut w = *w;
            if all_day {
                w = When {
                    civil: self.local_civil(w).div_euclid(DAY) * DAY,
                    base: Base::Date,
                };
            } else if w.base == Base::Date {
                w = When {
                    civil: w.civil + start.civil.rem_euclid(DAY),
                    base: start.base,
                };
            } else if w.base == Base::Floating {
                w.base = start.base;
            }
            let span = if end.is_some() {
                self.span(w, *end)
            } else {
                span
            };
            if w.base != start.base {
                // Möglichst in der Zone der Serie, damit die Dauer gleich gerechnet wird.
                let zone = self.zones.get(start.base);
                if let Some(civil) = self.utc(w).and_then(|t| zone.to_civil(t)) {
                    w = When {
                        civil,
                        base: start.base,
                    };
                }
            }
            if w.base == start.base {
                if let Ok(i) = dates.binary_search_by_key(&w.civil, |d| d.0) {
                    dates[i].1 = span;
                    continue;
                }
            }
            extra.push((w, span));
        }

        let mut except = vec![];
        for x in &e.except {
            self.marks(*x, start.base, |m| except.push(m));
        }
        except.sort_unstable();

        let all = dates.into_iter().map(|(civil, s)| {
            (
                When {
                    civil,
                    base: start.base,
                },
                s,
            )
        });
        for (w, span) in all.chain(extra) {
            let Some(at) = (if all_day { Some(w.day()) } else { self.utc(w) }) else {
                continue;
            };
            let marks = if all_day {
                [Mark::Day(at), Mark::Midnight(at)]
            } else {
                [Mark::At(at), Mark::Day(w.day())]
            };
            if marks.iter().any(|m| {
                except.binary_search(m).is_ok()
                    || (has_replaced && self.replaced.binary_search(&(uid, *m)).is_ok())
            }) {
                continue;
            }
            let range = self.ranges[ranges.clone()]
                .iter()
                .rfind(|r| r.all_day == all_day && r.at <= at);
            match range {
                None => self.emit(&e, w.base, w.civil, span),
                Some(Range { event: None, .. }) => {}
                Some(Range {
                    event: Some((title, location, span)),
                    shift,
                    ..
                }) => {
                    let moved = RawEvent {
                        uid: e.uid.clone(),
                        title: title.clone(),
                        location: location.clone(),
                        ..RawEvent::default()
                    };
                    let (civil, span) = (w.civil + shift, *span);
                    self.emit(&moved, w.base, civil, span);
                }
            }
        }
    }

    fn emit(&mut self, e: &RawEvent, base: Base, civil: i64, span: Span) {
        let zone = self.zones.get(base);
        let Some(start) = zone.to_utc(civil) else {
            return;
        };
        // Beginnt er in der fehlenden Stunde, zählt die Dauer ab dem verschobenen Beginn.
        let shown = zone.to_civil(start).unwrap_or(civil);
        let Some(end) = zone.to_utc(shown + span.wall) else {
            return;
        };
        let end = (end + span.exact).max(start);
        // Ein Termin ohne Dauer zählt an seinem Zeitpunkt.
        if start >= self.to || (end <= self.from && !(start == end && start == self.from)) {
            return;
        }
        let when = if base == Base::Date {
            let day = civil.div_euclid(DAY);
            to_date(day)
                .zip(to_date(day + span.wall / DAY - 1))
                .map(|(from, to_incl)| EventTime::AllDay { from, to_incl })
        } else {
            Timestamp::from_second(start)
                .ok()
                .zip(Timestamp::from_second(end).ok())
                .map(|(start, end)| EventTime::Timed { start, end })
        };
        let Some(when) = when else { return };
        self.found.push((
            start,
            Event {
                uid: e.uid.clone(),
                title: e.title.clone(),
                location: e.location.clone(),
                when,
            },
        ));
        if self.found.len() >= MAX_EVENTS + MAX_EVENTS / 4 {
            self.trim();
        }
    }

    /// Sortieren, Doppelte entfernen, auf die frühesten kürzen.
    fn trim(&mut self) {
        let rank = |w: &EventTime| match w {
            EventTime::AllDay { to_incl, .. } => (
                false,
                i64::from(to_incl.year()) * 400 + i64::from(to_incl.day_of_year()),
            ),
            EventTime::Timed { end, .. } => (true, end.as_second()),
        };
        self.found.sort_unstable_by(|(a, x), (b, y)| {
            a.cmp(b)
                .then_with(|| rank(&x.when).cmp(&rank(&y.when)))
                .then_with(|| (&x.title, &x.uid, &x.location).cmp(&(&y.title, &y.uid, &y.location)))
        });
        self.found.dedup_by(|a, b| a == b);
        if self.found.len() >= MAX_EVENTS {
            self.found.truncate(MAX_EVENTS);
            // Spätere Termine kämen ohnehin nicht mehr in die Auswahl.
            if let Some((start, _)) = self.found.last() {
                self.to = self.to.min(start + 1);
            }
        }
    }
}

fn title(t: String) -> String {
    if t.is_empty() {
        "Ohne Titel".into()
    } else {
        t
    }
}
