//! Uhr im Sekundentakt: Ziffern einmal zeichnen, danach nur noch einsetzen, und
//! entscheiden, welche Sekunde als Nächstes ans Panel geht. Ohne Fäden und
//! echte Zeit, beides kommt über [`Pace`].

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use eink_core::{Cell, Frame, Page, PanelMode, Rect, Rendered};
use eink_panel::{Phase, Tick, Ticker, Window};
use jiff::tz::TimeZone;
use jiff::Timestamp;

/// Später als so viel nach der vollen Sekunde wäre die Anzeige falsch.
const LATE: i64 = 500;
/// So viel Luft bleibt je Takt für alles andere auf dem Rahmen.
const SPARE: Duration = Duration::from_millis(250);
/// Vorlauf fürs Einschalten der Spannungen, bis er gemessen ist.
const POWER: i64 = 150;
/// Etwas zu früh fertig ist besser als zu spät.
const EARLY: i64 = 30;
/// Längstens so lange am Stück warten, damit eine gestellte Uhr auffällt.
const NAP: i64 = 5000;
/// Takte, die in jede Minute gleich passen.
const EVEN: [u32; 12] = [1, 2, 3, 4, 5, 6, 10, 12, 15, 20, 30, 60];
/// Dauer eines Takts vor der ersten Messung; am 7,5-Zoll-Display 570 bis 620 ms.
pub const GUESS: Duration = Duration::from_millis(600);

/// Stunde, Minute, Sekunde, je Zehner und Einer.
pub type Digits = [u8; 6];

pub fn digits(at: Timestamp, tz: &TimeZone) -> Digits {
    let z = tz.to_datetime(at);
    let two = |n: i8| [n as u8 / 10, n as u8 % 10];
    let ([a, b], [c, d], [e, f]) = (two(z.hour()), two(z.minute()), two(z.second()));
    [a, b, c, d, e, f]
}

/// Kleinster Takt, den das Panel bei dieser Dauer hält.
pub fn fit(step: u32, cost: Duration) -> u32 {
    let need = cost + SPARE;
    let fits = |n: &&u32| n.is_multiple_of(step.max(1)) && Duration::from_secs(u64::from(**n)) >= need;
    EVEN.iter().find(fits).copied().unwrap_or(60)
}

/// Nächstes Vollbild: volle zehn Minuten, frühestens fünf nach dem letzten.
pub fn next_full(last: Timestamp, tz: &TimeZone) -> Timestamp {
    let offset = i64::from(tz.to_offset(last).seconds());
    let local = last.as_second() + offset + 300;
    Timestamp::from_second((local + 599).div_euclid(600) * 600 - offset).unwrap_or(Timestamp::MAX)
}

/// Seite mit Uhr, zerlegt in Grundbild und je Stelle zehn Ziffern.
#[derive(Debug)]
pub struct Atlas {
    /// Überall die Ziffer 0.
    base: Frame,
    cells: Vec<Cell>,
    glyphs: Vec<Vec<Vec<u8>>>,
}

fn rows(f: &Frame, r: Rect) -> impl Iterator<Item = &[u8]> {
    (r.y..r.y + r.h).map(move |y| {
        let from = (y * f.width + r.x) as usize;
        &f.pixels[from..from + r.w as usize]
    })
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (r, l) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect { x, y, w: r - x, h: l - y }
}

/// Auf ganze Bytes des Panels.
fn aligned(r: Rect, width: u32) -> Rect {
    let x = r.x & !7;
    Rect { x, w: ((r.x + r.w + 7) & !7).min(width) - x, ..r }
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn odd() -> eink_core::Say {
    eink_core::say!(de: "Die Ziffern dieser Uhr lassen sich nicht einzeln wechseln, zum Beispiel weil sie schräg steht. Sekunden gehen nur bei einer geraden Uhr.", en: "The digits of this clock can’t change one by one, for example because it’s tilted. Seconds only work with a straight clock.")
}

/// Ob die Uhr dieser Seite Sekunden zeigen kann. Der Fehler ist für Menschen.
pub fn check(zero: &Rendered) -> Result<(), eink_core::Say> {
    let cells = &zero.cells;
    if cells.is_empty() {
        return Err(odd());
    }
    let apart = cells.iter().enumerate().all(|(i, a)| cells[..i].iter().all(|b| !overlap(a.rect, b.rect)));
    if !apart || cells.iter().any(|c| c.rect.w == 0 || c.rect.h == 0) {
        return Err(odd());
    }
    Ok(())
}

fn cut(f: &Frame, c: &Cell) -> Vec<u8> {
    rows(f, c.rect).flatten().copied().collect()
}

/// Nur die Uhren einer Seite. Alles andere bleibt zwischen zwei Ziffern gleich
/// und muss nicht zehnmal gezeichnet werden.
fn clocks_only(page: &Page) -> Option<Page> {
    let Page::Design(d) = page else { return None };
    let mut d = (**d).clone();
    d.elements.retain(|e| e.kind == "widget_clock");
    Some(Page::Design(Arc::new(d)))
}

impl Atlas {
    /// `zero` ist `page` mit lauter Nullen, `draw` zeichnet eine Seite mit
    /// einer anderen Ziffer. Der Fehler ist für Menschen.
    pub fn of(page: &Page, zero: Rendered, draw: impl Fn(&Page, u8) -> Rendered) -> Result<Atlas, eink_core::Say> {
        check(&zero)?;
        if let Some(bare) = clocks_only(page) {
            let alone = draw(&bare, 0);
            // Liegt nichts unter oder über den Ziffern, genügen die Uhren.
            if alone.cells == zero.cells && zero.cells.iter().all(|c| cut(&alone.frame, c) == cut(&zero.frame, c)) {
                let digits = Atlas::new(alone, |d| draw(&bare, d))?;
                return Ok(Atlas { base: zero.frame, ..digits });
            }
        }
        Atlas::new(zero, |d| draw(page, d))
    }

    fn new(zero: Rendered, mut draw: impl FnMut(u8) -> Rendered) -> Result<Atlas, eink_core::Say> {
        let cells = zero.cells;
        let base = zero.frame;
        debug_assert_eq!(base.mode, PanelMode::Mono);
        let mut glyphs: Vec<Vec<Vec<u8>>> = cells.iter().map(|c| vec![cut(&base, c)]).collect();
        let atlas = Atlas { base, cells, glyphs: Vec::new() };
        for d in 1..10 {
            let r = draw(d);
            if r.cells != atlas.cells || !atlas.same_around(&r.frame) {
                return Err(odd());
            }
            for (g, c) in glyphs.iter_mut().zip(&atlas.cells) {
                g.push(cut(&r.frame, c));
            }
        }
        let atlas = Atlas { glyphs, ..atlas };
        Ok(atlas)
    }

    /// Gleich bis auf die Zellen?
    fn same_around(&self, f: &Frame) -> bool {
        if (f.mode, f.width, f.height) != (self.base.mode, self.base.width, self.base.height) {
            return false;
        }
        let mut other = f.clone();
        for c in &self.cells {
            for y in c.rect.y..c.rect.y + c.rect.h {
                let row = (y * f.width + c.rect.x) as usize..(y * f.width + c.rect.x + c.rect.w) as usize;
                other.pixels[row.clone()].copy_from_slice(&self.base.pixels[row]);
            }
        }
        other.pixels == self.base.pixels
    }

    /// Zeigt `zero` dieselbe Seite?
    pub fn matches(&self, zero: &Rendered) -> bool {
        zero.cells == self.cells && zero.frame == self.base
    }

    fn put(&self, d: &Digits, at: Rect, pixels: &mut [u8]) {
        for (c, g) in self.cells.iter().zip(&self.glyphs) {
            let glyph = &g[usize::from(d[usize::from(c.unit)])];
            for (y, line) in (c.rect.y..).zip(glyph.chunks_exact(c.rect.w as usize)) {
                for (x, &p) in (c.rect.x..).zip(line) {
                    if x >= at.x && x < at.x + at.w && y >= at.y && y < at.y + at.h {
                        pixels[((y - at.y) * at.w + x - at.x) as usize] = p;
                    }
                }
            }
        }
    }

    pub fn frame(&self, d: &Digits) -> Frame {
        let mut f = self.base.clone();
        let all = Rect { x: 0, y: 0, w: f.width, h: f.height };
        self.put(d, all, &mut f.pixels);
        f
    }

    fn window(&self, wanted: impl Fn(usize) -> bool) -> Rect {
        let cells = self.cells.iter().filter(|c| wanted(usize::from(c.unit))).map(|c| c.rect);
        cells.reduce(union).map_or(Rect { x: 0, y: 0, w: 0, h: 0 }, |r| aligned(r, self.base.width))
    }

    /// Kleinstes Fenster um alle Ziffern, die sich ändern.
    pub fn tick(&self, from: &Digits, to: &Digits) -> Option<Tick> {
        let r = self.window(|u| from[u] != to[u]);
        if r.w == 0 {
            return None;
        }
        let mut pixels: Vec<u8> = rows(&self.base, r).flatten().copied().collect();
        self.put(to, r, &mut pixels);
        let pack = |b: &[u8]| b.iter().fold(0, |n, p| n << 1 | u8::from(*p == 0));
        Some(Tick {
            window: Window {
                x0: r.x as usize,
                y0: r.y as usize,
                x1: (r.x + r.w) as usize,
                y1: (r.y + r.h) as usize,
            },
            black: pixels.as_chunks::<8>().0.iter().map(|c| pack(c)).collect(),
        })
    }
}

/// Auftrag für den Faden `panel`.
#[derive(Clone, Debug)]
pub struct Plan {
    pub atlas: Arc<Atlas>,
    pub tz: TimeZone,
    /// Was gerade am Panel steht.
    pub digits: Digits,
    pub step: u32,
    /// Ab hier entscheidet wieder die Engine.
    pub end: Timestamp,
    /// Dauer eines Takts, soweit bekannt.
    pub cost: Duration,
}

/// Was seit der letzten Meldung geschah.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub count: u32,
    /// Ausgelassene Sekunden, weil es zu spät war.
    pub skipped: u32,
    pub digits: Digits,
    pub actual: u32,
    pub cost: Duration,
}

/// Zeit und Außenwelt eines Laufs.
pub trait Pace {
    fn now(&self) -> Timestamp;
    /// Wartet. `false`: Es gibt etwas Wichtigeres, aufhören.
    fn rest(&mut self, d: Duration) -> bool;
    fn report(&mut self, p: Progress);
}

pub struct Run<P> {
    pub pace: P,
    plan: Plan,
    costs: VecDeque<Duration>,
    /// Zuletzt erledigte und nächste Sekunde seit 1970.
    last: i64,
    target: i64,
    to: Digits,
    load: i64,
    power: i64,
    mark: i64,
    drive: i64,
    minute: i64,
    count: u32,
    skipped: u32,
    halted: bool,
}

impl<P: Pace> Run<P> {
    pub fn new(plan: Plan, pace: P) -> Self {
        let now = pace.now().as_millisecond();
        Run {
            costs: VecDeque::new(),
            last: i64::MIN,
            target: 0,
            to: plan.digits,
            load: 0,
            power: POWER,
            mark: now,
            drive: now,
            minute: now.div_euclid(60_000),
            count: 0,
            skipped: 0,
            halted: false,
            plan,
            pace,
        }
    }

    fn ms(&self) -> i64 {
        self.pace.now().as_millisecond()
    }

    /// Mittlerer der letzten Werte: Ein Ausreißer ändert den Takt nicht.
    fn cost(&self) -> Duration {
        let mut all: Vec<_> = self.costs.iter().copied().collect();
        all.sort();
        all.get(all.len() / 2).copied().unwrap_or(self.plan.cost)
    }

    pub fn actual(&self) -> u32 {
        fit(self.plan.step, self.cost())
    }

    /// Stand seit der letzten Meldung.
    pub fn progress(&mut self) -> Progress {
        Progress {
            count: std::mem::take(&mut self.count),
            skipped: std::mem::take(&mut self.skipped),
            digits: self.plan.digits,
            actual: self.actual(),
            cost: self.cost(),
        }
    }

    fn until(&mut self, goal: i64) -> bool {
        loop {
            let left = goal - self.ms();
            if left <= 0 || self.halted {
                return !self.halted;
            }
            // Zurückgestellte Uhr: Das Ziel ist nicht mehr die nächste Sekunde.
            if left > 61_000 {
                return false;
            }
            self.halted = !self.pace.rest(Duration::from_millis(left.min(NAP) as u64));
        }
    }
}

impl<P: Pace> Ticker for Run<P> {
    fn next(&mut self) -> Option<Tick> {
        self.halted |= !self.pace.rest(Duration::ZERO);
        let now = self.ms();
        if now.div_euclid(60_000) != self.minute {
            self.minute = now.div_euclid(60_000);
            let p = self.progress();
            self.pace.report(p);
        }
        let step = i64::from(self.actual());
        if self.last > now / 1000 + step {
            self.last = i64::MIN;
        }
        // Früheste Sekunde, die noch rechtzeitig zu schaffen ist.
        let ready = (now + self.load + self.power - LATE).div_euclid(1000) + 1;
        let mut from = ready.max(self.last.saturating_add(1));
        while !self.halted {
            let s = (from + step - 1).div_euclid(step) * step;
            let at = Timestamp::from_second(s).ok().filter(|t| *t < self.plan.end)?;
            let to = digits(at, &self.plan.tz);
            if let Some(tick) = self.plan.atlas.tick(&self.plan.digits, &to) {
                (self.target, self.to, self.mark) = (s, to, now);
                return Some(tick);
            }
            from = s + 1;
        }
        None
    }

    fn wait(&mut self, phase: Phase) -> bool {
        let (now, due) = (self.ms(), self.target * 1000);
        let on_time = match phase {
            Phase::Power => {
                self.load = now - self.mark;
                let go = self.until(due - self.power - EARLY);
                self.mark = self.ms();
                go && self.mark + self.power <= due + LATE
            }
            Phase::Drive => {
                self.power = (now - self.mark).clamp(0, 2000);
                let go = self.until(due);
                self.drive = self.ms();
                go && self.drive <= due + LATE
            }
        };
        if !on_time {
            self.skipped += u32::from(!self.halted);
            // Nicht noch einmal dieselbe Sekunde.
            self.last = self.last.max(self.target);
        }
        on_time
    }

    fn shown(&mut self, _: &Tick) {
        let took = self.load + self.power + (self.ms() - self.drive);
        self.costs.push_back(Duration::from_millis(took.max(0) as u64));
        if self.costs.len() > 5 {
            self.costs.pop_front();
        }
        self.count += 1;
        self.last = self.target;
        self.plan.digits = self.to;
    }
}
