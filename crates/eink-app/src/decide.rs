//! Ob und wie das Panel aktualisiert wird. Reine Funktion.

use std::time::Duration;

use eink_core::{Frame, FullReason, PanelLimits, PanelMode, Rect, Rendered};

/// So bald darf ein Mensch das ganze Bild wieder wechseln.
pub const MANUAL_GAP: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Nothing,
    Partial(Vec<Rect>),
    Full(FullReason),
    Wait(Duration),
}

/// `None` = Zeitpunkt unbekannt, sperrt also nichts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WearNow {
    pub partials_since_full: u32,
    pub since_full: Option<Duration>,
    pub since_partial: Option<Duration>,
}

/// `shown` ist `None`, solange unbekannt ist, was am Panel steht.
///
/// Ist nur das Kontingent der Teilaktualisierungen aufgebraucht und der letzte
/// Vollrefresh noch zu jung, entfällt der Schritt ganz (`Nothing`): Der nächste
/// Takt der Uhr bringt die richtige Zeit.
pub fn decide(
    shown: Option<&Frame>,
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
        } else if reason == FullReason::PartialLimit {
            Decision::Nothing
        } else {
            Decision::Wait(left)
        }
    };

    let Some(old) = shown else {
        return full(FullReason::UnknownPanelState);
    };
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
    if old.mode != new.frame.mode
        || !rects.iter().all(|r| new.live.iter().any(|l| l.contains(r)))
    {
        return full(FullReason::Content);
    }
    let gray = old.mode == PanelMode::Gray4;
    if (gray && !limits.partial_over_gray)
        || !rects.iter().all(|r| pure(old, r) && pure(&new.frame, r))
    {
        return full(FullReason::GrayInArea);
    }
    let changed: u64 = rects.iter().map(Rect::area).sum();
    let all = u64::from(old.width) * u64::from(old.height);
    if changed as f64 > f64::from(area) * all as f64 {
        return full(FullReason::Area);
    }
    if wear.partials_since_full.saturating_add(rects.len() as u32) > max {
        return full(FullReason::PartialLimit);
    }
    match wear.since_partial.map(|d| gap.saturating_sub(d)) {
        Some(left) if !left.is_zero() => Decision::Wait(left),
        _ => Decision::Partial(rects),
    }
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
        PanelLimits { partial_over_gray: true, ..crate::panel::limits(eink_panel::Model::Epd7in5V2, PanelMode::Mono) }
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
        Rendered { frame, boxes: vec![], valid_until: None, used: vec![], live: vec![LIVE] }
    }

    fn after(secs: u64) -> WearNow {
        WearNow { since_full: Some(Duration::from_secs(secs)), ..WearNow::default() }
    }

    #[test]
    fn same_image_does_nothing_until_care_is_due() {
        let f = base(PanelMode::Gray4);
        let same = Rendered { frame: f.clone(), ..with(&f, (0, 0), 0) };
        let go = |w, manual| decide(Some(&f), &same, &w, &limits(), manual);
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
        let d = decide(Some(&f), &with(&f, (90, 90), 0), &after(10), &limits(), false);
        assert!(matches!(d, Decision::Partial(r) if r.len() == 1 && LIVE.contains(&r[0])));
    }

    #[test]
    fn change_outside_live_area_is_content() {
        let f = base(PanelMode::Gray4);
        let new = with(&f, (400, 90), 0);
        let go = |s| decide(Some(&f), &new, &after(s), &limits(), false);
        assert_eq!(go(180), Decision::Full(FullReason::Content));
        assert_eq!(go(100), Decision::Wait(Duration::from_secs(80)));
    }

    #[test]
    fn gray_in_the_area_needs_a_full_refresh() {
        let f = base(PanelMode::Gray4);
        let d = decide(Some(&f), &with(&f, (90, 90), 1), &after(999), &limits(), false);
        assert_eq!(d, Decision::Full(FullReason::GrayInArea));
        let unproven = PanelLimits { partial_over_gray: false, ..limits() };
        let d = decide(Some(&f), &with(&f, (90, 90), 0), &after(999), &unproven, false);
        assert_eq!(d, Decision::Full(FullReason::GrayInArea));
    }

    #[test]
    fn large_area_needs_a_full_refresh() {
        let f = base(PanelMode::Mono);
        let small = PanelLimits { max_partial_area: Some(0.0001), ..limits() };
        let d = decide(Some(&f), &with(&f, (90, 90), 0), &after(999), &small, false);
        assert_eq!(d, Decision::Full(FullReason::Area));
    }

    #[test]
    fn partials_are_limited_and_a_tick_is_dropped_if_too_early() {
        let f = base(PanelMode::Mono);
        let new = with(&f, (90, 90), 0);
        let go = |n, s| {
            let w = WearNow { partials_since_full: n, ..after(s) };
            decide(Some(&f), &new, &w, &limits(), false)
        };
        assert!(matches!(go(10, 999), Decision::Partial(_)));
        assert_eq!(go(11, 999), Decision::Full(FullReason::PartialLimit));
        assert_eq!(go(11, 100), Decision::Nothing);
    }

    #[test]
    fn a_human_waits_30_seconds_at_most() {
        let f = base(PanelMode::Gray4);
        let new = with(&f, (400, 90), 0);
        let go = |s| decide(Some(&f), &new, &after(s), &limits(), true);
        assert_eq!(go(30), Decision::Full(FullReason::Manual));
        assert_eq!(go(20), Decision::Wait(Duration::from_secs(10)));
    }

    #[test]
    fn color_panel_has_no_partials() {
        let f = base(PanelMode::Color6);
        let l = crate::panel::limits(eink_panel::Model::Epd7in3e, PanelMode::Color6);
        let d = decide(Some(&f), &with(&f, (90, 90), 0), &after(999), &l, false);
        assert_eq!(d, Decision::Full(FullReason::Content));
    }
}
