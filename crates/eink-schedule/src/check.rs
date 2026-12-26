//! Prüfung eines Plans und Hinweise auf Überschneidungen.

use std::collections::HashSet;

use eink_core::{Plan, PlanProblem, Show};
use jiff::civil::{date, Date};

use crate::time::{hhmm, Dates, Window};

/// Erlaubte Wechselabstände unter einem Tag; darüber Vielfache von 1440.
const PERIODS: [u32; 10] = [5, 10, 15, 30, 60, 120, 180, 360, 720, 1440];

struct Problems(Vec<PlanProblem>);

impl Problems {
    fn add(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.0.push(PlanProblem {
            path: path.into(),
            message: message.into(),
        });
    }

    fn show(&mut self, plan: &Plan, path: String, show: &Show) {
        let (value, what) = match show {
            Show::Design { id } => (id, "eine Seite"),
            Show::Album { id } => (id, "ein Album"),
            Show::Photo { name } => (name, "ein Foto"),
            Show::Playlist { id } => (id, "eine Abfolge"),
        };
        if value.is_empty() {
            self.add(path, format!("Bitte {what} auswählen."));
        } else if matches!(show, Show::Playlist { id } if !plan.playlists.iter().any(|p| &p.id == id))
        {
            self.add(path, "Diese Abfolge gibt es nicht mehr.");
        }
    }
}

/// Prüft, was ohne Kenntnis der vorhandenen Seiten und Fotos prüfbar ist.
/// Fehlende Inhalte sind kein Fehler, sie werden beim Anzeigen übersprungen.
pub fn validate(plan: &Plan) -> Result<(), Vec<PlanProblem>> {
    let mut p = Problems(Vec::new());
    if plan.version != 1 {
        p.add(
            "version",
            "Dieser Plan stammt aus einer anderen Programmversion.",
        );
    }
    if let Some(show) = &plan.default {
        p.show(plan, "default".into(), show);
    }

    let mut ids = HashSet::new();
    for (i, list) in plan.playlists.iter().enumerate() {
        let at = format!("playlists[{i}]");
        if list.id.is_empty() || !ids.insert(list.id.as_str()) {
            p.add(
                format!("{at}.id"),
                "Jede Abfolge braucht eine eigene Kennung.",
            );
        }
        let m = list.every_minutes;
        if !(PERIODS.contains(&m) || m > 0 && m % 1440 == 0) {
            p.add(
                format!("{at}.every_minutes"),
                "Wechsel nur alle 5, 10, 15 oder 30 Minuten, alle 1, 2, 3, 6 oder 12 Stunden oder alle ganzen Tage.",
            );
        }
        if list.items.is_empty() {
            p.add(format!("{at}.items"), "Die Abfolge ist leer.");
        }
        for (k, item) in list.items.iter().enumerate() {
            let path = format!("{at}.items[{k}]");
            if matches!(item, Show::Playlist { .. }) {
                p.add(path, "Eine Abfolge kann keine andere Abfolge enthalten.");
            } else {
                p.show(plan, path, item);
            }
        }
    }

    let mut ids = HashSet::new();
    for (i, entry) in plan.entries.iter().enumerate() {
        let at = format!("entries[{i}]");
        if entry.id.is_empty() || !ids.insert(entry.id.as_str()) {
            p.add(
                format!("{at}.id"),
                "Jeder Eintrag braucht eine eigene Kennung.",
            );
        }
        p.show(plan, format!("{at}.show"), &entry.show);
        if let Some(d) = &entry.when.dates {
            if Dates::parse(d).is_none() {
                let backwards =
                    !d.yearly && d.from.len() == 10 && d.to.len() == 10 && d.from > d.to;
                p.add(
                    format!("{at}.when.dates"),
                    if backwards {
                        "Das Ende liegt vor dem Anfang."
                    } else {
                        "Dieses Datum gibt es nicht."
                    },
                );
            }
        }
        if let Some(t) = &entry.when.time {
            let path = format!("{at}.when.time");
            match (hhmm(&t.from), hhmm(&t.to)) {
                (Some(a), Some(b)) if a == b => {
                    p.add(path, "Beginn und Ende dürfen nicht gleich sein.")
                }
                (Some(_), Some(_)) => {}
                _ => p.add(path, "Bitte Uhrzeiten wie 06:30 angeben."),
            }
        }
    }

    if p.0.is_empty() {
        Ok(())
    } else {
        Err(p.0)
    }
}

/// Paare `(gewinnt, verdeckt)`: eingeschaltete Einträge derselben Ebene, die
/// mindestens eine Minute gemeinsam haben. Dass ein Anlass den Wochenplan
/// überdeckt, ist gewollt und wird nicht gemeldet.
pub fn overlaps(plan: &Plan) -> Vec<(String, String)> {
    let windows: Vec<(&str, Window)> = plan
        .entries
        .iter()
        .filter(|e| e.enabled)
        .filter_map(|e| Some((e.id.as_str(), Window::parse(&e.when)?)))
        .collect();
    let mut out = Vec::new();
    for (i, (first, a)) in windows.iter().enumerate() {
        for (second, b) in &windows[i + 1..] {
            if a.dates.is_some() == b.dates.is_some() && meet(a, b) {
                out.push(((*first).to_owned(), (*second).to_owned()));
            }
        }
    }
    out
}

/// Gibt es eine Minute, in der beide Fenster gelten?
fn meet(a: &Window, b: &Window) -> bool {
    // Minuten ab Beginn des Starttags; über Mitternacht reicht es über 1440.
    let range = |w: &Window| match w.time {
        None => (0, 1440),
        Some((from, to)) if from < to => (i32::from(from), i32::from(to)),
        Some((from, to)) => (i32::from(from), i32::from(to) + 1440),
    };
    let (ra, rb) = (range(a), range(b));
    // Um wie viele Tage b später beginnen kann als a.
    let shifts: Vec<i32> = [-1, 0, 1]
        .into_iter()
        .filter(|s| ra.0 < rb.1 + s * 1440 && rb.0 + s * 1440 < ra.1)
        .collect();
    if shifts.is_empty() {
        return false;
    }
    let (mut day, last) = search_range(a, b);
    while day <= last {
        if a.starts_on(day)
            && shifts.iter().any(|s| match s {
                -1 => day.yesterday().is_ok_and(|d| b.starts_on(d)),
                0 => b.starts_on(day),
                _ => day.tomorrow().is_ok_and(|d| b.starts_on(d)),
            })
        {
            return true;
        }
        let Ok(next) = day.tomorrow() else { break };
        day = next;
    }
    false
}

/// Tage, unter denen sich ein gemeinsamer finden muss.
fn search_range(a: &Window, b: &Window) -> (Date, Date) {
    for w in [a, b] {
        if let Some(Dates::Fixed(from, to)) = w.dates {
            // Mehr als 28 Jahre wiederholt sich nichts Neues.
            let cap = from
                .checked_add(jiff::Span::new().years(29))
                .unwrap_or(Date::MAX);
            return (from, to.min(cap));
        }
    }
    // 28 Jahre: alle Kombinationen aus Wochentag, Datum und Schaltjahr.
    (date(2001, 1, 1), date(2028, 12, 31))
}
