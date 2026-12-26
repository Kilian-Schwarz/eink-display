//! Limits of the panels as far as a manufacturer states them.
//!
//! Sources:
//! - \[1\] GDEY075T7 datasheet, chapters 8 and 15:
//!   <https://www.laskakit.cz/user/related_files/gdey075t7.pdf>
//! - \[2\] Waveshare 7.5inch e-Paper HAT manual, precautions and FAQ:
//!   <https://www.waveshare.com/wiki/7.5inch_e-Paper_HAT_Manual>
//! - \[3\] Good Display, usage guidelines:
//!   <https://www.good-display.com/news/80.html>

use std::time::Duration;

use crate::{Mode, Model, DEFAULT_MAX_PARTIALS, MIN_FULL_REFRESH_INTERVAL};

/// See the constants for the values. `None`: not supported or not stated.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Least time between automatic full refreshes \[2\]\[3\].
    pub min_full_gap: Duration,
    /// A refresh is due after this time, even of the same image \[1\]\[2\].
    pub max_untouched: Duration,
    /// Partial refreshes before a full one: 5 according to \[2\] (FAQ) and
    /// \[3\]. Waveshare's example program makes 10.
    /// 11 is a deliberate choice above the 5: a clock with 5 minute ticks then
    /// flashes once an hour. The 5 guards against ghosting, not a hard limit.
    pub max_partials: Option<u32>,
    /// Least time between partial refreshes. \[2\] exempts panels with partial
    /// refresh from the 180 s, so nothing beyond the refresh time itself is
    /// required. \[3\] asks for 180 s without this exemption: a clock that
    /// ticks every 3 minutes or slower satisfies both.
    pub min_partial_gap: Option<Duration>,
    /// Largest part of the panel in a partial refresh. No limit is stated;
    /// Waveshare's example program refreshes the whole panel this way.
    pub max_partial_area: Option<f32>,
    /// Partial refresh on a panel that shows 4 gray. No source covers it. On
    /// for the 7.5 inch panel: gray drawn with `GRAY4_FACTORY`
    /// stayed unchanged outside of the window over 5 partial refreshes on a
    /// panel from before 2023-10 (`panel_test gray4-then-partial`), as long as
    /// unchanged pixels get no voltage. `PARTIAL_OVER_GRAY` guarantees that.
    pub partial_over_gray: bool,
    /// Rated number of refreshes: "1000000times or 5years" \[1\], also \[2\].
    pub rated_full: Option<u64>,
    /// No separate rating is stated. To be safe, count partial refreshes
    /// towards `rated_full`.
    pub rated_partial: Option<u64>,
    /// Rated age in years \[1\].
    pub rated_years: Option<u32>,
}

/// 7.5 inch black/white.
pub const LIMITS_7IN5_V2: Limits = Limits {
    min_full_gap: MIN_FULL_REFRESH_INTERVAL,
    max_untouched: Duration::from_secs(24 * 3600),
    max_partials: Some(DEFAULT_MAX_PARTIALS),
    min_partial_gap: Some(Duration::ZERO),
    max_partial_area: Some(1.0),
    partial_over_gray: true,
    rated_full: Some(1_000_000),
    rated_partial: None,
    rated_years: Some(5),
};

/// 7.3 inch, 6 colors: no partial refresh; its life was not researched.
pub const LIMITS_7IN3E: Limits = Limits {
    max_partials: None,
    min_partial_gap: None,
    max_partial_area: None,
    partial_over_gray: false,
    rated_full: None,
    rated_years: None,
    ..LIMITS_7IN5_V2
};

impl Model {
    /// Limits for frames of this mode.
    pub fn limits(self, mode: Mode) -> Limits {
        match (self, mode) {
            (Model::Epd7in3e, _) => LIMITS_7IN3E,
            (Model::Epd7in5V2, Mode::Gray4) if !LIMITS_7IN5_V2.partial_over_gray => Limits {
                max_partials: None,
                min_partial_gap: None,
                max_partial_area: None,
                ..LIMITS_7IN5_V2
            },
            (Model::Epd7in5V2, _) => LIMITS_7IN5_V2,
        }
    }
}
