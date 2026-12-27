//! Wann sich etwas ändert.
//!
//! Die Auflösung hängt nur von der Wanduhr und vom Ende des "Jetzt anzeigen"
//! ab. Ändern kann sie sich daher nur, wenn die Wanduhr eine Fenstergrenze,
//! Mitternacht oder eine Wechselgrenze erreicht, wenn die Uhr umgestellt wird
//! oder bei `until`. Nur diese Zeitpunkte werden mit `resolve` geprüft.
//!
//! Zwischen zwei Umstellungen läuft die Wanduhr gleichmäßig, die nächste
//! Grenze lässt sich dort direkt ausrechnen. Keine Ortszeit wird dafür in
//! einen Zeitpunkt zurückgerechnet.

use std::collections::BTreeSet;

use eink_core::{Catalog, Override, OverrideShow, Plan, Segment, Show};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, Zoned};

use crate::resolve::{period, Resolver};
use crate::time::DAY_MIN;

/// Zeitpunkte nach `at` bis höchstens `end`, an denen sich etwas ändern kann.
struct Candidates {
    tz: TimeZone,
    /// Fenstergrenzen als Minuten des Tages. Mitternacht kommt ohnehin dazu.
    marks: BTreeSet<i64>,
    periods: BTreeSet<i64>,
    until: Option<Timestamp>,
    /// Nächste Umstellung nach `at`.
    transition: Option<Timestamp>,
    at: Timestamp,
    end: Timestamp,
}

impl Candidates {
    fn new(
        r: &Resolver<'_>,
        ov: Option<&Override>,
        tz: &TimeZone,
        after: Timestamp,
        end: Timestamp,
    ) -> Self {
        let mut marks = BTreeSet::new();
        let mut periods = BTreeSet::new();
        let mut rotates = |show: &Show| match show {
            Show::Album { .. } => {
                periods.insert(180);
            }
            Show::Playlist { id } => {
                if let Some(p) = r.playlist(id) {
                    periods.insert(period(p));
                }
            }
            _ => {}
        };
        for (i, window) in &r.entries {
            if let Some((from, to)) = window.time {
                marks.extend([i64::from(from), i64::from(to)]);
            }
            rotates(&r.plan.entries[*i].show);
        }
        if let Some(show) = &r.plan.default {
            rotates(show);
        }
        let mut until = None;
        if let Some(ov) = ov {
            if let OverrideShow::Show(show) = &ov.show {
                rotates(show);
                until = ov.until;
            }
        }
        Candidates {
            transition: next_transition(tz, after),
            tz: tz.clone(),
            marks,
            periods,
            until,
            at: after,
            end,
        }
    }

    /// Nächste Grenze nach `at`, gerechnet mit dem Abstand zu UTC, der bei
    /// `at` gilt. Liegt eine Umstellung davor, gewinnt ohnehin sie.
    fn boundary(&self) -> Option<Timestamp> {
        let offset = i64::from(self.tz.to_offset(self.at).seconds());
        let wall = (self.at.as_second() + offset).div_euclid(60);
        let (day, minute) = (wall.div_euclid(DAY_MIN), wall.rem_euclid(DAY_MIN));
        let mark = match self.marks.range(minute + 1..).next() {
            Some(m) => day * DAY_MIN + m,
            None => (day + 1) * DAY_MIN,
        };
        let next = self
            .periods
            .iter()
            .map(|p| (wall.div_euclid(*p) + 1) * p)
            .fold(mark, i64::min);
        Timestamp::from_second(next * 60 - offset).ok()
    }
}

fn next_transition(tz: &TimeZone, after: Timestamp) -> Option<Timestamp> {
    tz.following(after).next().map(|t| t.timestamp())
}

impl Iterator for Candidates {
    type Item = Timestamp;

    fn next(&mut self) -> Option<Timestamp> {
        let until = self.until.filter(|u| *u > self.at);
        let next = [self.boundary(), self.transition, until]
            .into_iter()
            .flatten()
            .min()?;
        if next > self.end || next <= self.at {
            return None;
        }
        self.at = next;
        if self.transition.is_some_and(|t| t <= next) {
            self.transition = next_transition(&self.tz, next);
        }
        Some(next)
    }
}

fn plus_hours(t: Timestamp, hours: u32) -> Timestamp {
    t.checked_add(SignedDuration::from_hours(i64::from(hours)))
        .unwrap_or(Timestamp::MAX)
}

/// Erster Zeitpunkt nach `now` und höchstens `horizon_h` Stunden später, an dem
/// [`crate::resolve`] etwas anderes liefert (Ziel oder Grund).
///
/// Während einer befristeten Pause ändert sich bis zu deren Ende nichts,
/// geliefert wird dann `until`.
pub fn next_change(
    plan: &Plan,
    ov: Option<&Override>,
    now: &Zoned,
    active: Option<&str>,
    cat: &dyn Catalog,
    horizon_h: u32,
) -> Option<Timestamp> {
    let start = now.timestamp();
    let end = plus_hours(start, horizon_h);
    if let Some(Override {
        show: OverrideShow::Hold { hold: true },
        until: Some(until),
    }) = ov
    {
        if *until > start {
            return (*until <= end).then_some(*until);
        }
    }
    let r = Resolver::new(plan, active, cat, now.time_zone());
    let tz = now.time_zone();
    let current = r.at(ov, start, now.datetime());
    Candidates::new(&r, ov, tz, start, end).find(|&t| r.at(ov, t, tz.to_datetime(t)) != current)
}

/// Ende eines "Jetzt anzeigen" oder einer Pause ohne `until`: der nächste
/// Planwechsel (anderer Grund, nicht bloß das nächste Foto), spätestens nach
/// 24 Stunden.
pub fn override_until(
    plan: &Plan,
    set_at: &Zoned,
    active: Option<&str>,
    cat: &dyn Catalog,
) -> Timestamp {
    let start = set_at.timestamp();
    let end = plus_hours(start, 24);
    let r = Resolver::new(plan, active, cat, set_at.time_zone());
    let tz = set_at.time_zone();
    let reason = r.at(None, start, set_at.datetime()).reason;
    Candidates::new(&r, None, tz, start, end)
        .find(|&t| r.at(None, t, tz.to_datetime(t)).reason != reason)
        .unwrap_or(end)
}

/// Lückenlose Abschnitte von `from` bis `to` (ausschließlich), ausgewertet in
/// der Zeitzone von `from`.
pub fn timeline(
    plan: &Plan,
    ov: Option<&Override>,
    from: &Zoned,
    to: &Zoned,
    active: Option<&str>,
    cat: &dyn Catalog,
) -> Vec<Segment> {
    let (start, end) = (from.timestamp(), to.timestamp());
    if start >= end {
        return Vec::new();
    }
    let r = Resolver::new(plan, active, cat, from.time_zone());
    let tz = from.time_zone();
    let mut open = Segment {
        from: start,
        to: end,
        resolved: r.at(ov, start, from.datetime()),
    };
    let mut out = Vec::new();
    for t in Candidates::new(&r, ov, tz, start, end).take_while(|t| *t < end) {
        let resolved = r.at(ov, t, tz.to_datetime(t));
        if resolved != open.resolved {
            let next = Segment {
                from: t,
                to: end,
                resolved,
            };
            out.push(Segment {
                to: t,
                ..std::mem::replace(&mut open, next)
            });
        }
    }
    out.push(open);
    out
}
