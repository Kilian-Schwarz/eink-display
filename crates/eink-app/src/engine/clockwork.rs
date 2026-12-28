//! Sekundentakt in der Engine: Wunsch, Ende, Stand und Folgen. Alles nur im
//! Speicher, nach einem Neustart ist er aus.

use std::sync::Arc;
use std::time::Duration;

use eink_core::energy::Board;
use eink_core::ports::PortError;
use eink_core::ticks::{self, SecondsFor};
use eink_core::*;
use jiff::{SignedDuration, Timestamp, Zoned};

use super::{lock, next_time, Core, Job, Since, CLOCK_QUIET, MAX_SLEEP, RETRY};
use crate::seconds::{check, fit, next_full, Atlas, Digits, Plan, Progress, GUESS};

fn no_clock() -> Say {
    say!(de: "Auf der gezeigten Seite ist keine Uhr mit Stunden und Minuten.", en: "The page on display has no clock with hours and minutes.")
}
fn color_only() -> Say {
    say!(de: "Auf dem Farbdisplay ist jeder Wechsel ein ganzes Bild: 22 Sekunden mit Flackern. Sekunden gehen dort nicht.", en: "On the color display every change redraws the whole picture: 22 seconds of flickering. Seconds don’t work there.")
}
/// Kürzer lohnt der Anlauf des Panels nicht.
const SHORTEST: Duration = Duration::from_millis(1500);
/// Ohne Ruhezeit endet „bis abends“ hier.
const EVENING: &str = "22:00";

struct Wish {
    step: u32,
    until: Option<Timestamp>,
    /// Das Ende ist eine Uhrzeit („bis abends“), keine Dauer.
    evening: bool,
    since: Timestamp,
    count: u64,
}

pub(super) struct Clockwork {
    wish: Option<Wish>,
    /// Steht am Panel, samt Ziffern. Bleibt nach dem Ende stehen, bis das
    /// ganze Bild gewechselt ist, und läuft so lange richtig weiter.
    pub atlas: Option<Arc<Atlas>>,
    digits: Digits,
    step: u32,
    /// Der Faden `panel` tickt; `true` = er soll aufhören.
    pub running: Option<bool>,
    actual: Option<u32>,
    cost: Option<Duration>,
    /// Seite, auf der es nicht geht, und warum.
    pub refused: Option<(Option<Target>, Say)>,
    /// Takt der gezeigten Uhr in Sekunden, 0 ohne Uhr.
    pub tick_s: u32,
    /// Noch nicht im Tagesprotokoll.
    pub uncounted: u64,
    board: Board,
}

impl Clockwork {
    pub fn new() -> Self {
        let zero = Board { idle_w: 0.55, cpu_w: 0.55 };
        Clockwork {
            wish: None,
            atlas: None,
            digits: [0; 6],
            step: 1,
            running: None,
            actual: None,
            cost: None,
            refused: None,
            tick_s: 0,
            uncounted: 0,
            board: Board::of(&crate::energy::model("/".as_ref())).unwrap_or(zero),
        }
    }

    /// Am Panel steht jetzt dieses Bild oder eins ohne Sekunden.
    pub fn show(&mut self, atlas: Option<(Arc<Atlas>, Digits)>) {
        match atlas {
            Some((a, d)) => (self.atlas, self.digits) = (Some(a), d),
            None => (self.atlas, self.actual) = (None, None),
        }
    }

    pub fn ends(&self) -> Option<Timestamp> {
        self.wish.as_ref().and_then(|w| w.until)
    }

    /// Die Uhr wurde gestellt: Zehn Minuten bleiben zehn Minuten.
    pub fn shift(&mut self, by: SignedDuration) {
        if let Some(w) = &mut self.wish {
            w.since = w.since.saturating_add(by).unwrap_or(w.since);
            if !w.evening {
                w.until = w.until.map(|t| t.saturating_add(by).unwrap_or(t));
            }
        }
    }

    pub fn wants(&self, at: Option<&Resolved>, page: &Page, mode: PanelMode, now: Timestamp) -> bool {
        self.wish.as_ref().is_some_and(|w| w.until.is_none_or(|u| now < u))
            && mode != PanelMode::Color6
            && has_seconds(page)
            && self.refused.as_ref().is_none_or(|(t, _)| t.as_ref() != at.map(|r| &r.target))
    }

    pub fn refuse(&mut self, at: Option<&Resolved>, why: Say) {
        self.refused = Some((at.map(|r| r.target.clone()), why));
    }

    fn end(&mut self, now: Timestamp, why: &str) -> bool {
        let Some(w) = self.wish.take() else { return false };
        let minutes = now.duration_since(w.since).as_mins();
        log::info!("seconds off ({why}): {} ticks in {minutes} min", w.count);
        true
    }
}

fn elements(page: &Page) -> &[Element] {
    match page {
        Page::Design(d) => &d.elements,
        _ => &[],
    }
}

/// Sichtbare Uhren mit Uhrzeit.
fn clocks(page: &Page) -> impl Iterator<Item = &Element> {
    let timed = |e: &&Element| e.kind == "widget_clock" && e.is_visible() && e.properties.str_or("layout", "") != "date_only";
    elements(page).iter().filter(timed)
}

/// Sichtbare Zähler, die auch Stunden und Minuten zeigen.
fn timers(page: &Page) -> impl Iterator<Item = &Element> {
    let timed = |e: &&Element| {
        let p = &e.properties;
        let shape = p.str_or("customTemplate", "%hours%");
        let since = p.get("target").and_then(|t| t.get("kind")).is_some_and(|k| k == "since");
        e.kind == "widget_timer" && e.is_visible() && !since && match p.str_or("layout", "").as_ref() {
            "days_only" => false,
            "custom" => ["%hours%", "%minutes%", "%total_hours%"].iter().any(|m| shape.contains(m)),
            _ => true,
        }
    };
    elements(page).iter().filter(timed)
}

fn has_seconds(page: &Page) -> bool {
    clocks(page).any(|e| {
        let p = &e.properties;
        let shape = p.str_or("customTemplate", "%HH%:%MM%");
        p.str_or("layout", "") != "custom"
            || (shape.contains("%MM%") && !shape.contains("%hh%") && !shape.contains("%AMPM%"))
    })
}

/// Kürzester eingestellter Takt der Uhren und Zähler in Sekunden, 0 = keine läuft.
pub(super) fn clock_tick(page: &Page, mode: PanelMode) -> u32 {
    let timers = timers(page).filter(|_| mode != PanelMode::Color6);
    let minutes = clocks(page).chain(timers).map(|e| match mode {
        PanelMode::Color6 => match e.properties.i64_or("colorTickMinutes", 0) {
            t if t > 0 => t.clamp(15, 60),
            _ => 0,
        },
        _ => e.properties.i64_or("tickMinutes", 5).clamp(0, 60),
    });
    minutes.filter(|t| *t > 0).min().unwrap_or(0) as u32 * 60
}

fn refuse(why: Say) -> PortError {
    PortError::new(409, "no_seconds", why)
}

impl Core {
    /// Läuft der Sekundentakt, stört nur, was ein neues Bild braucht.
    pub(super) fn ticking_turn(&mut self) -> Duration {
        let mono = self.clock.mono();
        if let Some(halted) = self.clockwork.running {
            let due = self.change_at.map(|at| at.saturating_sub(mono));
            if halted || self.dirty || self.manual || due.is_some_and(|d| d.is_zero()) {
                return self.halt();
            }
            return due.unwrap_or(MAX_SLEEP);
        }
        let now = self.clock.now();
        if self.clockwork.ends().is_some_and(|u| u <= now) {
            self.clockwork.end(now, "time is up");
            self.dirty = true;
            self.rested = false;
        }
        let sleep = self.panel_turn();
        if self.start_ticks(sleep) { MAX_SLEEP } else { sleep }
    }

    /// Hört nach dem laufenden Takt auf.
    pub(super) fn halt(&mut self) -> Duration {
        if self.clockwork.running == Some(false) {
            self.clockwork.running = Some(true);
            self.jobs.push(Job::Halt);
        }
        MAX_SLEEP
    }

    fn start_ticks(&mut self, sleep: Duration) -> bool {
        let Some(atlas) = self.clockwork.atlas.clone() else { return false };
        let idle = self.busy.is_none() && self.setup.is_some() && self.failures == 0 && self.known;
        if !idle || sleep < SHORTEST || !self.clock.synced() {
            return false;
        }
        let now = self.clock.now();
        let cost = self.cost();
        let end = SignedDuration::try_from(sleep).ok().and_then(|d| now.checked_add(d).ok());
        let c = &mut self.clockwork;
        if let Some(w) = &c.wish {
            c.step = w.step;
        }
        let actual = fit(c.step, cost);
        c.actual = Some(actual);
        let end = end.unwrap_or(Timestamp::MAX);
        // Bis zum Ende kommt kein Takt mehr: schlafen statt sofort zurückkehren.
        let next = (now.as_second().div_euclid(i64::from(actual)) + 1) * i64::from(actual);
        if next >= end.as_second() {
            return false;
        }
        c.running = Some(false);
        let (digits, step) = (c.digits, c.step);
        self.jobs.push(Job::Ticks(Plan { atlas, tz: self.tz(), digits, step, end, cost }));
        true
    }

    /// Dauer eines Takts, gemessen oder geschätzt.
    fn cost(&self) -> Duration {
        self.clockwork.cost.unwrap_or(GUESS)
    }

    /// Nächstes Vollbild im Sekundentakt.
    pub(super) fn seconds_full(&self) -> Option<Timestamp> {
        self.state.last_full.map(|t| next_full(t, &self.tz()))
    }

    pub(super) fn ticked(&mut self, p: Progress) {
        let Some(atlas) = self.clockwork.atlas.clone() else { return };
        self.clockwork.actual = Some(p.actual);
        self.clockwork.cost = Some(p.cost);
        if p.skipped > 0 {
            log::debug!("seconds: {} skipped, interval {} s", p.skipped, p.actual);
        }
        if p.count == 0 {
            return;
        }
        let now = self.clock.now();
        self.clockwork.digits = p.digits;
        if let Some(w) = &mut self.clockwork.wish {
            w.count += u64::from(p.count);
        }
        let frame = Arc::new(atlas.frame(&p.digits));
        self.shown = Some(frame.clone());
        lock(&self.shared.view).shown = Some(frame);
        self.unsaved = true;
        self.partials = self.partials.saturating_add(p.count);
        self.last_partial = Some(Since { mono: self.clock.mono(), before: Duration::ZERO });
        self.last_partial_at = Some(now);
        self.wear.record(RefreshKind::Partial, p.count, &now.to_zoned(self.tz()));
        self.clockwork.uncounted += u64::from(p.count);
        self.wear_unsaved = true;
        if self.clock.mono().saturating_sub(self.wear_saved) >= super::SECONDS_FLUSH {
            self.save_wear(false);
        }
    }

    pub(super) fn ticks_done(&mut self, p: Progress, r: std::result::Result<(), PanelError>) {
        self.clockwork.running = None;
        self.ticked(p);
        let Err(e) = r else { return };
        // Nicht gleich noch einmal: erst wieder ein ganzes Bild, ohne Sekunden.
        log::error!("seconds: {e}");
        self.clockwork.end(self.clock.now(), "display error");
        self.clockwork.refused = Some((self.page.as_ref().map(|p| p.target.clone()), say!(de: "Das Display hat den Sekundentakt abgebrochen.", en: "The display stopped the seconds.")));
        self.clockwork.show(None);
        self.shown = None;
        self.known = false;
        self.failures += 1;
        self.error = Some(e.say());
        self.wait_until = Some(self.clock.mono() + RETRY[0]);
        self.dirty = true;
    }

    /// Warum es jetzt keine Sekunden gibt.
    fn no_seconds(&self) -> Option<Say> {
        let color = self.profile(None).mode == PanelMode::Color6;
        let Some((resolved, quiet, paused)) = &self.target else {
            return Some(if color { color_only() } else { say!(de: "Der Rahmen startet noch.", en: "The frame is still starting up.") });
        };
        let page = resolved.as_ref().map(|r| self.page_of(&r.target));
        let refused = self.clockwork.refused.as_ref();
        Some(match page {
            _ if color => color_only(),
            _ if self.setup.as_ref().is_none_or(|s| !s.real) => say!(de: "Hier ist kein Display angeschlossen.", en: "No display is connected here."),
            _ if !self.clock.synced() => say!(de: "Die Uhr des Rahmens ist noch nicht gestellt.", en: "The frame’s clock isn’t set yet."),
            None => say!(de: "Gerade steht eine Meldung auf dem Display.", en: "A message is on the display right now."),
            _ if *paused => say!(de: "Das Bild ist angehalten.", en: "The picture is on hold."),
            _ if quiet.clocks => say!(de: "Gerade ist Ruhezeit, da steht die Uhr.", en: "It’s quiet hours, so the clock stands still."),
            Some(p) if !has_seconds(&p) => no_clock(),
            _ => refused.filter(|(t, _)| t.as_ref() == resolved.as_ref().map(|r| &r.target))?.1.clone(),
        })
    }

    pub(super) fn set_seconds(&mut self, wish: Option<SecondsWish>) -> std::result::Result<ClockTicks, PortError> {
        let now = self.clock.now();
        if let Some(wish) = wish {
            wish.check()?;
            // Nach einem Fehlschlag darf ein Mensch es noch einmal versuchen.
            let refused = self.clockwork.refused.take();
            if let Some(why) = self.no_seconds() {
                self.clockwork.refused = refused;
                return Err(refuse(why));
            }
            let z = now.to_zoned(self.tz());
            let target = self.target.as_ref().and_then(|t| t.0.as_ref()).map(|r| r.target.clone());
            if let Some(page) = target.map(|t| self.page_of(&t)) {
                check(&self.draw_seconds(&page, &z, 0)).map_err(refuse)?;
            }
            let after = |s| now.checked_add(SignedDuration::from_secs(s)).ok();
            let until = match wish.how_long {
                SecondsFor::TenMinutes => after(600),
                SecondsFor::Hour => after(3600),
                SecondsFor::Evening => Some(self.evening(&z)?),
                SecondsFor::Forever => None,
            };
            log::info!("seconds on: every {} s, until {}", wish.step, until.map_or("further notice".into(), |u| u.to_string()));
            self.clockwork.end(now, "chosen again");
            // Der alte Takt sagt nichts über den neuen.
            self.clockwork.actual = None;
            self.clockwork.wish = Some(Wish { step: wish.step, until, evening: wish.how_long == SecondsFor::Evening, since: now, count: 0 });
        } else if !self.clockwork.end(now, "by hand") {
            return Ok(self.clock_ticks(&self.limits(), now));
        }
        self.manual = true;
        self.dirty = true;
        self.rested = false;
        Ok(self.clock_ticks(&self.limits(), now))
    }

    fn quiet_times(&self) -> Option<(String, String)> {
        let s = self.store.settings();
        if !s.sleep_start.is_empty() && !s.sleep_end.is_empty() {
            return Some((s.sleep_start.clone(), s.sleep_end.clone()));
        }
        self.store.prefs().clock_quiet.then(|| (CLOCK_QUIET.0.into(), CLOCK_QUIET.1.into()))
    }

    fn evening(&self, z: &Zoned) -> std::result::Result<Timestamp, PortError> {
        let start = self.quiet_times().map_or(EVENING.into(), |q| q.0);
        let at = next_time(&start, z).ok_or_else(PortError::unavailable)?;
        let left = at.duration_since(z.timestamp()).as_mins();
        // Nach 22 Uhr wäre „abends“ erst morgen.
        if left <= 10 || left > 20 * 60 {
            return Err(PortError::new(409, "too_late", say!(de: "Bis zum Abend sind es keine zehn Minuten mehr. Wähle eine andere Dauer.", en: "There are less than ten minutes left until the evening. Choose a different duration.")));
        }
        Ok(at)
    }

    /// So lange läuft die Uhr am Tag, in Sekunden.
    fn awake_s(&self) -> u32 {
        let minute = |t: &str| {
            let (h, m) = t.split_once(':')?;
            Some(h.parse::<i32>().ok()? * 60 + m.parse::<i32>().ok()?)
        };
        let quiet = self.quiet_times().and_then(|(a, b)| Some((minute(&b)? - minute(&a)?).rem_euclid(1440)));
        (1440 - quiet.unwrap_or(0)) as u32 * 60
    }

    pub(super) fn clock_ticks(&self, limits: &PanelLimits, now: Timestamp) -> ClockTicks {
        let c = &self.clockwork;
        let why = self.no_seconds();
        let page = self.target.as_ref().and_then(|t| t.0.as_ref()).map(|r| &r.target);
        let clock = page.map(|t| self.page_of(t)).filter(|p| clocks(p).chain(timers(p)).next().is_some());
        let awake = self.awake_s();
        let mode = self.profile(None).mode;
        let color = mode == PanelMode::Color6;
        let takes = self.cost();
        let cost = |step| {
            let actual = if step < 60 { fit(step, takes) } else { step };
            ticks::cost(step, actual, awake, &self.wear, limits, &c.board)
        };
        let wish = c.wish.as_ref().filter(|w| w.until.is_none_or(|u| now < u));
        let normal = clock.as_ref().map_or(0, |p| clock_tick(p, mode));
        let tick_s = wish.map_or(normal, |w| w.step);
        let running = c.actual.filter(|_| wish.is_some() && c.atlas.is_some());
        let pace = match running.unwrap_or(tick_s) {
            0 => None,
            s => Some(cost(s)),
        };
        ClockTicks {
            tick_s,
            actual_s: running,
            design: clock.and(page).and_then(|t| match t {
                Target::Design(id) => Some(id.clone()),
                _ => None,
            }),
            until: wish.and_then(|w| w.until),
            seconds: wish.is_some(),
            possible: why.is_none(),
            why,
            per_day: pace.map_or(0, |p| p.per_day),
            days_left: pace.and_then(|p| p.days_left),
            extra_wh_day: pace.map_or(0.0, |p| p.extra_wh_day),
            rated: limits.rated_full,
            left: eink_core::wear::cycles_left(&self.wear, limits),
            fastest_s: if color { 0 } else { fit(1, takes) },
            plain: mode == PanelMode::Gray4,
            options: if color { Vec::new() } else { ticks::STEPS.into_iter().chain([60]).map(cost).collect() },
        }
    }
}

