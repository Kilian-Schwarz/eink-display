//! Driver for the Waveshare panels `epd7in5_V2` (800x480, B/W and 4 gray)
//! and `epd7in3e` (800x480, 6 colors).
//!
//! The command sequences follow Waveshare's Python reference driver byte by
//! byte. Hardware access is only available on Linux; the [`Recorder`]
//! transport works everywhere.

mod detect;
mod epd7in3e;
mod epd7in5_v2;
mod limits;
#[cfg(target_os = "linux")]
mod linux;
mod otp;
mod pack;
mod panel;
mod transport;
mod waveform;

use std::fmt;
use std::time::Duration;

pub use detect::{decide, detect, probe, Confidence, Detection, Gray4, Probe, Unknown, Verdict};
pub use epd7in3e::Epd7in3e;
pub use epd7in5_v2::{gray4_planes, Epd7in5V2, Window};
pub use limits::{Limits, LIMITS_7IN3E, LIMITS_7IN5_V2};
#[cfg(target_os = "linux")]
pub use linux::LinuxTransport;
pub use otp::{read_controller, ControllerInfo, Format, Waveforms};
pub use pack::{pack_color6, pack_gray4, pack_mono};
pub use panel::{NeedsFull, Options, Panel, Phase, Refresh, Source, Tick, Ticker, Trigger};
pub use transport::{Recorder, Transport};
pub use waveform::{Lut, Waveform, GRAY4_DEMO, GRAY4_FACTORY, OVER_GRAY, PARTIAL_OVER_GRAY};

/// Width of both supported panels in pixels.
pub const WIDTH: usize = 800;
/// Height of both supported panels in pixels.
pub const HEIGHT: usize = 480;
/// Number of pixels in one frame.
pub const PIXELS: usize = WIDTH * HEIGHT;

/// SPI clock used by the reference driver.
pub const SPI_SPEED_HZ: u32 = 4_000_000;
/// SPI mode used by the reference driver.
pub const SPI_MODE: u8 = 0;

/// Minimum distance between two full refreshes recommended by Waveshare.
/// Enforced for [`Trigger::Auto`], skipped for [`Trigger::Manual`].
pub const MIN_FULL_REFRESH_INTERVAL: Duration = Duration::from_secs(180);
/// Default number of partial refreshes after which a full refresh is forced.
/// Good Display and the Waveshare FAQ ask for a full one after 5; see
/// [`Limits::max_partials`] for why this is higher.
pub const DEFAULT_MAX_PARTIALS: u32 = 11;
/// Longest time the driver waits for the BUSY line before giving up.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(60);
/// Sleep between two looks at the BUSY line.
pub const BUSY_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Supported panel models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    /// 7.5 inch, black/white or 4 gray.
    Epd7in5V2,
    /// 7.3 inch, 6 colors (Spectra 6).
    Epd7in3e,
}

impl Model {
    /// Whether the panel can show frames of this mode.
    pub fn supports(self, mode: Mode) -> bool {
        self.modes().contains(&mode)
    }
}

/// Meaning of the level indices of a frame (one byte per pixel, row major).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 0 black, 1 white.
    Mono,
    /// 0 black, 1 dark gray, 2 light gray, 3 white.
    Gray4,
    /// 0 black, 1 white, 2 yellow, 3 red, 4 blue, 5 green.
    Color6,
}

impl Mode {
    /// Number of valid level indices.
    pub fn levels(self) -> u8 {
        match self {
            Mode::Mono => 2,
            Mode::Gray4 => 4,
            Mode::Color6 => 6,
        }
    }
}

/// Everything that can go wrong while driving a panel.
#[derive(Debug)]
pub enum Error {
    /// A kernel interface failed. The string names the operation.
    Io(String, std::io::Error),
    /// No GPIO chip with a Raspberry Pi pin controller label was found.
    NoGpioChip,
    /// The panel kept BUSY asserted for longer than [`BUSY_TIMEOUT`].
    BusyTimeout,
    /// The frame has the wrong length or contains an invalid level index.
    BadFrame(String),
    /// The waveform could harm the panel, see [`Waveform::check`].
    BadWaveform,
    /// The model cannot show this mode.
    Unsupported(Model, Mode),
    /// [`Panel::show_windows`] is not possible; show a full frame instead.
    NeedsFull(NeedsFull),
    /// An automatic full refresh came too early; retry after `wait`.
    TooSoon {
        /// Time left until a full refresh is allowed.
        wait: Duration,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(what, e) => write!(f, "{what}: {e}"),
            Error::NoGpioChip => write!(f, "no GPIO chip with label pinctrl-* found"),
            Error::BusyTimeout => write!(
                f,
                "panel stayed busy for more than {} s",
                BUSY_TIMEOUT.as_secs()
            ),
            Error::BadFrame(why) => write!(f, "invalid frame: {why}"),
            Error::BadWaveform => write!(f, "waveform unbalanced, too long or VCOM out of range"),
            Error::Unsupported(model, mode) => write!(f, "{model:?} cannot show {mode:?}"),
            Error::NeedsFull(why) => write!(f, "full refresh needed: {why}"),
            Error::TooSoon { wait } => write!(
                f,
                "full refresh not allowed for another {} s",
                wait.as_secs()
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(_, e) => Some(e),
            _ => None,
        }
    }
}

/// Result type of this crate.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
