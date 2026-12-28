//! Ob und wie das Panel aktualisiert wird. Reine Funktion.

use std::time::Duration;

use eink_core::{Frame, FullReason, PanelLimits, PanelMode, Rect, Rendered};

/// So bald darf ein Mensch das ganze Bild wieder wechseln.
pub const MANUAL_GAP: Duration = Duration::from_secs(30);

/// So lange wartet eine Änderung über Grau (Widget auf Foto) höchstens auf ein
/// Vollbild, das ohnehin fällig wird.
pub const MAX_HELD: Duration = Duration::from_secs(3600);

#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Nothing,
    /// `rest`: Anderes liegt über Grau und wartet auf das nächste Vollbild.
    Partial { rects: Vec<Rect>, rest: bool },
    Full(FullReason),
    /// Alles Neue liegt über Grau und wartet auf das nächste Vollbild.
    Hold,
    Wait(Duration),
}

/// `None` = Zeitpunkt unbekannt, sperrt also nichts. Teilaktualisierungen zählen
/// je Auftrag, nicht je Fläche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WearNow {
    pub partials_since_full: u32,
    pub since_full: Option<Duration>,
    pub since_partial: Option<Duration>,
}

/// Was am Panel steht.
#[derive(Clone, Copy, Debug)]
pub struct Shown<'a> {
    pub frame: &'a Frame,
    /// Nur Uhren und Daten sind neu ([`Rendered::still`] ist gleich).
    pub same: bool,
    /// Felder der Widgets im gezeigten Bild ([`Rendered::data`]).
    pub data: &'a [Rect],
    /// So lange wartet schon eine Änderung auf das nächste Vollbild.
    pub held: Option<Duration>,
}

impl<'a> Shown<'a> {
    /// Nur das Bild ist bekannt.
    pub fn plain(frame: &'a Frame) -> Self {
        Shown { frame, same: false, data: &[], held: None }
    }
}

/// `shown` ist `None`, solange unbekannt ist, was am Panel steht.
///
/// Ist nur das Kontingent der Teilaktualisierungen aufgebraucht und der letzte
/// Vollrefresh noch zu jung, entfällt der Schritt ganz (`Nothing`): Der nächste
/// Takt der Uhr bringt die richtige Zeit. Ohne Uhr käme keiner, dann `Wait`.
pub fn decide(
    shown: Option<Shown<'_>>,
    new: &Rendered,
    wear: &WearNow,
    limits: &PanelLimits,
    manual: bool,
) -> Decision {
    let gap = if manual { MANUAL_GAP } else { limits.min_full_gap };
    let left = wear
        .since_full
        .map_or(Duration::ZERO, |d| gap.saturating_sub(d));
    let full = |reason| {
        if left.is_zero() {
            Decision::Full(reason)
        } else if reason == FullReason::PartialLimit && !new.live.is_empty() {
            Decision::Nothing
        } else {
            Decision::Wait(left)
        }
    };

    let Some(shown) = shown else {
        return full(FullReason::UnknownPanelState);
    };
    let old = shown.frame;
    let rects = new.frame.diff(old);
    if rects.is_empty() {
        return if wear.since_full.is_some_and(|d| d >= limits.max_untouched) {
            full(FullReason::Care)
        } else {
            Decision::Nothing
        };
    }
    if manual {
        return full(FullReason::Manual);
    }
    let (Some(gap), Some(max), Some(area)) =
        (limits.min_partial_gap, limits.max_partials, limits.max_partial_area)
    else {
        return full(FullReason::Content);
    };
    if old.mode != new.frame.mode || !(shown.same || within(old, &new.frame, &new.live)) {
        return full(FullReason::Content);
    }
    if old.mode == PanelMode::Gray4 && !limits.partial_over_gray {
        return full(FullReason::GrayInArea);
    }
    let areas: Vec<Rect> = match shown.same {
        true => [&new.live[..], &new.data, shown.data].concat(),
        false => new.live.clone(),
    };
    let (rects, rest) = windows(old, &new.frame, rects, &areas);
    if rest && !(shown.same && shown.held.is_none_or(|d| d < MAX_HELD)) {
        return full(FullReason::GrayInArea);
    }
    if rects.is_empty() {
        return Decision::Hold;
    }
    let changed: u64 = rects.iter().map(Rect::area).sum();
    let all = u64::from(old.width) * u64::from(old.height);
    if changed as f64 > f64::from(area) * all as f64 {
        return full(FullReason::Area);
    }
    // Ein Auftrag treibt jede Fläche höchstens einmal, egal wie viele es sind.
    if wear.partials_since_full >= max {
        return full(FullReason::PartialLimit);
    }
    match wear.since_partial.map(|d| gap.saturating_sub(d)) {
        Some(left) if !left.is_zero() => Decision::Wait(left),
        _ => Decision::Partial { rects, rest },
    }
}

/// Liegt jeder geänderte Bildpunkt in einer der Flächen?
fn within(old: &Frame, new: &Frame, areas: &[Rect]) -> bool {
    let inside = |x: u32, y: u32| areas.iter().any(|a| has(a, x, y));
    new.pixels.iter().zip(&old.pixels).enumerate().all(|(i, (a, b))| {
        a == b || inside(i as u32 % new.width, i as u32 / new.width)
    })
}

fn has(a: &Rect, x: u32, y: u32) -> bool {
    x >= a.x && y >= a.y && x < a.x + a.w && y < a.y + a.h
}

/// Was von `rects` ohne Grau ist, und ob etwas übrig bleibt. Ein Rechteck mit
/// Grau wird in seine Flächen zerlegt: Die Uhr soll laufen, auch wenn daneben
/// etwas warten muss.
fn windows(old: &Frame, new: &Frame, rects: Vec<Rect>, areas: &[Rect]) -> (Vec<Rect>, bool) {
    let clean = |r: &Rect| pure(old, r) && pure(new, r);
    let (mut go, gray): (Vec<Rect>, Vec<Rect>) = rects.into_iter().partition(clean);
    let mut rest = false;
    for r in gray {
        let mut done: Vec<Rect> = Vec::new();
        for a in areas {
            // Nur Zellen von 8 Pixeln lassen sich ansteuern.
            let Some(b) = changes(old, new, &r, |x, y| has(a, x, y) && !done.iter().any(|d| has(d, x, y))) else {
                continue;
            };
            if clean(&b) && !done.iter().any(|d| meet(d, &b)) {
                done.push(b);
            }
        }
        rest |= changes(old, new, &r, |x, y| !done.iter().any(|d| has(d, x, y))).is_some();
        go.extend(done);
    }
    go.sort_by_key(|r| (r.y, r.x));
    (go, rest)
}

fn meet(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Kleinstes ansteuerbares Rechteck um die Änderungen in `r`, die `want` nennt.
fn changes(old: &Frame, new: &Frame, r: &Rect, want: impl Fn(u32, u32) -> bool) -> Option<Rect> {
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            let i = (y * new.width + x) as usize;
            if new.pixels[i] != old.pixels[i] && want(x, y) {
                b = Some(b.map_or((x, y, x, y), |b| (b.0.min(x), b.1, b.2.max(x), y)));
            }
        }
    }
    b.map(|(x0, y0, x1, y1)| {
        let x = x0 & !7;
        Rect { x, y: y0, w: ((x1 | 7) + 1).min(new.width) - x, h: y1 + 1 - y0 }
    })
}

/// `old` mit dem Inhalt von `new` in `rects`: So steht es nach einer
/// Teilaktualisierung am Panel.
pub fn patched(old: &Frame, new: &Frame, rects: &[Rect]) -> Frame {
    let mut f = old.clone();
    for r in rects {
        for y in r.y..r.y + r.h {
            let row = (y * f.width + r.x) as usize..(y * f.width + r.x + r.w) as usize;
            f.pixels[row.clone()].copy_from_slice(&new.pixels[row]);
        }
    }
    f
}

/// Nur reines Schwarz und Weiß in `r`.
fn pure(f: &Frame, r: &Rect) -> bool {
    let white = if f.mode == PanelMode::Gray4 { 3 } else { 1 };
    (r.y..r.y + r.h).all(|y| {
        let start = (y * f.width + r.x) as usize;
        f.pixels[start..start + r.w as usize]
            .iter()
            .all(|&p| p == 0 || p == white)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE: Rect = Rect { x: 80, y: 80, w: 160, h: 80 };

    fn limits() -> PanelLimits {
        crate::panel::limits(eink_panel::Model::Epd7in5V2, PanelMode::Gray4)
    }

    fn base(mode: PanelMode) -> Frame {
        Frame::filled(800, 480, mode, mode.levels() - 1)
    }

    fn with(f: &Frame, at: (u32, u32), level: u8) -> Rendered {
        let mut frame = f.clone();
        for y in at.1..at.1 + 10 {
            for x in at.0..at.0 + 10 {
                frame.pixels[(y * 800 + x) as usize] = level;
            }
        }
        Rendered { frame, boxes: vec![], valid_until: None, used: vec![], live: vec![LIVE], data: vec![], photos: vec![], still: None, cells: vec![] }
    }

    fn after(secs: u64) -> WearNow {
        WearNow { since_full: Some(Duration::from_secs(secs)), ..WearNow::default() }
    }

    #[test]
    fn same_image_does_nothing_until_care_is_due() {
        let f = base(PanelMode::Gray4);
        let same = Rendered { frame: f.clone(), ..with(&f, (0, 0), 0) };
        let go = |w, manual| decide(Some(Shown::plain(&f)), &same, &w, &limits(), manual);
        assert_eq!(go(after(86_399), false), Decision::Nothing);
        assert_eq!(go(after(86_399), true), Decision::Nothing);
        assert_eq!(go(after(86_400), false), Decision::Full(FullReason::Care));
    }

    #[test]
    fn unknown_panel_gets_a_full_refresh() {
        let new = with(&base(PanelMode::Gray4), (90, 90), 0);
        let d = decide(None, &new, &WearNow::default(), &limits(), false);
        assert_eq!(d, Decision::Full(FullReason::UnknownPanelState));
    }

    #[test]
    fn clock_change_over_gray_is_partial() {
        let f = base(PanelMode::Gray4);
        let d = decide(Some(Shown::plain(&f)), &with(&f, (90, 90), 0), &after(10), &limits(), false);
        assert!(matches!(d, Decision::Partial { rects: r, rest: false } if r.len() == 1 && LIVE.contains(&r[0])));
    }

    #[test]
    fn change_outside_live_area_is_content() {
        let f = base(PanelMode::Gray4);
        let new = with(&f, (400, 90), 0);
        let go = |s| decide(Some(Shown::plain(&f)), &new, &after(s), &limits(), false);
        assert_eq!(go(180), Decision::Full(FullReason::Content));
        assert_eq!(go(100), Decision::Wait(Duration::from_secs(80)));
    }

    #[test]
    fn gray_in_the_area_needs_a_full_refresh() {
        let f = base(PanelMode::Gray4);
        let d = decide(Some(Shown::plain(&f)), &with(&f, (90, 90), 1), &after(999), &limits(), false);
        assert_eq!(d, Decision::Full(FullReason::GrayInArea));
        let unproven = PanelLimits { partial_over_gray: false, ..limits() };
        let d = decide(Some(Shown::plain(&f)), &with(&f, (90, 90), 0), &after(999), &unproven, false);
        assert_eq!(d, Decision::Full(FullReason::GrayInArea));
    }

    #[test]
    fn large_area_needs_a_full_refresh() {
        let f = base(PanelMode::Mono);
        let small = PanelLimits { max_partial_area: Some(0.0001), ..limits() };
        let d = decide(Some(Shown::plain(&f)), &with(&f, (90, 90), 0), &after(999), &small, false);
        assert_eq!(d, Decision::Full(FullReason::Area));
    }

    #[test]
    fn partials_are_limited_and_a_tick_is_dropped_if_too_early() {
        let f = base(PanelMode::Mono);
        let new = with(&f, (90, 90), 0);
        let go = |n, s| {
            let w = WearNow { partials_since_full: n, ..after(s) };
            decide(Some(Shown::plain(&f)), &new, &w, &limits(), false)
        };
        assert!(matches!(go(10, 999), Decision::Partial { .. }));
        assert_eq!(go(11, 999), Decision::Full(FullReason::PartialLimit));
        assert_eq!(go(11, 100), Decision::Nothing);
    }

    #[test]
    fn a_human_waits_30_seconds_at_most() {
        let f = base(PanelMode::Gray4);
        let new = with(&f, (400, 90), 0);
        let go = |s| decide(Some(Shown::plain(&f)), &new, &after(s), &limits(), true);
        assert_eq!(go(30), Decision::Full(FullReason::Manual));
        assert_eq!(go(20), Decision::Wait(Duration::from_secs(10)));
    }

    #[test]
    fn color_panel_has_no_partials() {
        let f = base(PanelMode::Color6);
        let l = crate::panel::limits(eink_panel::Model::Epd7in3e, PanelMode::Color6);
        let d = decide(Some(Shown::plain(&f)), &with(&f, (90, 90), 0), &after(999), &l, false);
        assert_eq!(d, Decision::Full(FullReason::Content));
    }

    /// Bild mit zwei Feldern dicht nebeneinander, das rechte über Grau.
    fn beside() -> (Frame, Rendered, [Rect; 2]) {
        let mut f = base(PanelMode::Gray4);
        for y in 0..480 {
            f.pixels[y * 800 + 240..y * 800 + 500].fill(2);
        }
        let mut new = with(&f, (228, 90), 0);
        new.frame = with(&new.frame, (244, 95), 0).frame;
        let photo = Rect { x: 240, y: 80, w: 160, h: 80 };
        new.data = vec![LIVE, photo];
        (f, new, [LIVE, photo])
    }

    fn same<'a>(frame: &'a Frame, data: &'a [Rect], held: Option<u64>) -> Option<Shown<'a>> {
        Some(Shown { frame, same: true, data, held: held.map(Duration::from_secs) })
    }

    #[test]
    fn data_goes_alone_but_not_over_gray() {
        let (f, new, areas) = beside();
        let d = decide(same(&f, &areas, None), &new, &after(999), &limits(), false);
        let Decision::Partial { rects, rest: true } = d else { panic!("{d:?}") };
        assert_eq!(rects, [Rect { x: 224, y: 90, w: 16, h: 10 }]);
        let shown = patched(&f, &new.frame, &rects);
        assert!(pure(&shown, &rects[0]) && shown.pixels[95 * 800 + 244] == 2, "Foto bleibt");
        // Der Rest wartet, aber nicht ewig.
        let go = |held| decide(same(&shown, &areas, held), &new, &after(999), &limits(), false);
        assert_eq!(go(None), Decision::Hold);
        assert_eq!(go(Some(3599)), Decision::Hold);
        assert_eq!(go(Some(3600)), Decision::Full(FullReason::GrayInArea));
        // Hat sich auch anderes geändert, geht alles sofort.
        let d = decide(Some(Shown::plain(&f)), &new, &after(999), &limits(), false);
        assert_eq!(d, Decision::Full(FullReason::Content));
        let d = decide(same(&shown, &areas, None), &new, &after(999), &limits(), true);
        assert_eq!(d, Decision::Full(FullReason::Manual));
    }

    #[test]
    fn many_areas_in_one_go_count_once() {
        let f = base(PanelMode::Mono);
        let mut new = with(&f, (90, 90), 0);
        new.frame = with(&new.frame, (500, 300), 0).frame;
        let wear = WearNow { partials_since_full: 10, ..after(999) };
        let go = |w| decide(same(&f, &[], None), &new, w, &limits(), false);
        assert!(matches!(go(&wear), Decision::Partial { rects, rest: false } if rects.len() == 2));
        assert_eq!(go(&WearNow { partials_since_full: 11, ..wear }), Decision::Full(FullReason::PartialLimit));
        // Ohne Uhr kommt kein Takt, der es nachholt.
        new.live.clear();
        let early = WearNow { partials_since_full: 11, ..after(100) };
        assert_eq!(decide(same(&f, &[], None), &new, &early, &limits(), false), Decision::Wait(Duration::from_secs(80)));
    }
}
