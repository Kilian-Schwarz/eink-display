//! Safe high level API: power, refresh budget and partial updates.

use std::fmt;
use std::time::{Duration, Instant, SystemTime};

use crate::{
    gray4_planes, pack_color6, pack_gray4, pack_mono, Epd7in3e, Epd7in5V2, Error, Mode, Model,
    Result, Transport, Waveform, Window, DEFAULT_MAX_PARTIALS, MIN_FULL_REFRESH_INTERVAL, PIXELS,
    WIDTH,
};

/// Who asked for the refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Trigger {
    /// Schedule or timer: respects [`MIN_FULL_REFRESH_INTERVAL`].
    #[default]
    Auto,
    /// A person pressed a button: may ignore the interval.
    Manual,
}

/// How to show a frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Use a partial refresh if possible: 7.5" panel, known image on screen,
    /// and only black and white pixels, before and after, in the area that
    /// changes. Otherwise the refresh is a full one.
    pub partial: bool,
    pub trigger: Trigger,
}

/// What kind of refresh was performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    Full,
    /// Shortened full refresh, see [`Panel::show_fast`].
    Fast,
    Partial,
}

/// Where the 4 gray and partial waveforms come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    /// 4 gray from the panel's memory if it has such a waveform, which is read
    /// before the first 4 gray frame; from the registers if not or if it
    /// cannot be read. Partial refreshes over 4 gray from the registers, others
    /// from memory.
    #[default]
    Auto,
    /// Always from memory, as the reference driver does.
    Memory,
    /// 4 gray, and partial refreshes over it, always from the registers.
    Registers,
}

/// Why a partial refresh is not possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedsFull {
    /// The panel shows a 4 gray frame, see
    /// [`Panel::set_partial_over_gray`].
    GrayFrame,
    /// The model has no partial refresh.
    Model,
    /// It is not known what the panel shows.
    UnknownImage,
    /// The area shows gray or shall show gray.
    Gray,
    /// The allowed number of partial refreshes is used up.
    Limit,
}

impl fmt::Display for NeedsFull {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NeedsFull::GrayFrame => "partial refresh of a 4 gray image is not enabled",
            NeedsFull::Model => "no partial refresh on this model",
            NeedsFull::UnknownImage => "image on the panel unknown",
            NeedsFull::Gray => "gray pixels in the area",
            NeedsFull::Limit => "too many partial refreshes",
        })
    }
}

/// One step of [`Panel::run_ticks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tick {
    pub window: Window,
    /// New content of the window, row by row, one bit per pixel, 1 = black.
    pub black: Vec<u8>,
}

/// What [`Panel::run_ticks`] is about to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Data is transferred, next the high voltages are switched on.
    Power,
    /// Everything is ready, next the image changes.
    Drive,
}

/// Decides about content and time of each step.
pub trait Ticker {
    /// The next step, `None` ends the run. May block.
    fn next(&mut self) -> Option<Tick>;
    /// Block until it is time. `false` drops this step.
    fn wait(&mut self, phase: Phase) -> bool;
    /// The step is visible, and the high voltages are off again.
    fn shown(&mut self, tick: &Tick);
}

/// Cuts the power when dropped, unless the normal path already did.
struct PowerGuard<'a, T: Transport> {
    transport: &'a mut T,
    armed: bool,
}

impl<T: Transport> Drop for PowerGuard<'_, T> {
    fn drop(&mut self) {
        if self.armed {
            // The original error matters more than a failure here.
            let _ = self.transport.power_off();
        }
    }
}

/// Run `f`, which ends with the power off; cut it as well if `f` fails.
pub(crate) fn session<T: Transport, R>(
    t: &mut T,
    f: impl FnOnce(&mut T) -> Result<R>,
) -> Result<R> {
    let mut guard = PowerGuard {
        transport: t,
        armed: true,
    };
    let result = f(guard.transport)?;
    guard.armed = false;
    Ok(result)
}

/// Bytes per row of the 2 bit image.
const ROW: usize = WIDTH / 4;

/// A frame as 2 bit image, black 0 and white 3, so that black/white and gray
/// frames can be compared.
fn pack_levels(mode: Mode, pixels: &[u8]) -> Vec<u8> {
    let mut packed = pack_gray4(pixels);
    if mode == Mode::Mono {
        for b in &mut packed {
            *b |= *b << 1;
        }
    }
    packed
}

/// The smallest window with all differences.
fn difference(old: &[u8], new: &[u8]) -> Option<Window> {
    let mut found: Option<Window> = None;
    for (i, _) in old.iter().zip(new).enumerate().filter(|(_, (a, b))| a != b) {
        let (x, y) = (i % ROW / 2 * 8, i / ROW);
        let w = found.get_or_insert(Window {
            x0: x,
            y0: y,
            x1: x + 8,
            y1: y + 1,
        });
        w.x0 = w.x0.min(x);
        w.x1 = w.x1.max(x + 8);
        w.y1 = y + 1;
    }
    found
}

fn has_gray(levels: &[u8], w: Window) -> bool {
    (w.y0..w.y1).any(|y| {
        levels[y * ROW + w.x0 / 4..y * ROW + w.x1 / 4]
            .iter()
            .any(|b| (b ^ (b >> 1)) & 0x55 != 0)
    })
}

/// Content of a window of a 2 bit image without gray, 1 = black.
fn read_black(levels: &[u8], w: Window) -> Vec<u8> {
    let half = |b: u8| (0..4).fold(0, |v, i| v << 1 | (b >> (7 - 2 * i) & 1));
    (w.y0..w.y1)
        .flat_map(|y| levels[y * ROW + w.x0 / 4..y * ROW + w.x1 / 4].chunks(2))
        .map(|two| !(half(two[0]) << 4 | half(two[1])))
        .collect()
}

/// The reverse of [`read_black`].
fn write_black(levels: &mut [u8], w: Window, black: &[u8]) {
    let double = |n: u8| (0..4).fold(0, |v, i| (v << 2) | (((n >> (3 - i)) & 1) * 3));
    let mut from = black.iter();
    for y in w.y0..w.y1 {
        let row = &mut levels[y * ROW + w.x0 / 4..y * ROW + w.x1 / 4];
        for (two, b) in row.chunks_mut(2).zip(&mut from) {
            two[0] = double(!b >> 4);
            two[1] = double(!b & 15);
        }
    }
}

fn check_pixels(mode: Mode, pixels: &[u8]) -> Result<()> {
    if pixels.len() != PIXELS {
        return Err(Error::BadFrame(format!(
            "{} pixels, expected {PIXELS}",
            pixels.len()
        )));
    }
    if let Some(bad) = pixels.iter().find(|&&p| p >= mode.levels()) {
        return Err(Error::BadFrame(format!("level {bad} in {mode:?} frame")));
    }
    Ok(())
}

/// A panel. Between two calls it is always asleep and without power.
pub struct Panel<T: Transport> {
    transport: T,
    model: Model,
    max_partials: u32,
    partials: u32,
    /// Automatic full refreshes are refused until then.
    blocked_until: Option<Instant>,
    /// Partial refresh allowed while a 4 gray frame is shown.
    partial_over_gray: bool,
    source: Source,
    gray_waveform: Waveform,
    over_gray_waveform: Waveform,
    /// Whether the panel has its own 4 gray waveform, once read.
    own_gray: Option<bool>,
    /// The last full refresh used the 4 gray waveform.
    gray_frame: bool,
    tick_times: [Duration; 4],
    /// 2 bit image currently visible, if known.
    shown: Option<Vec<u8>>,
}

#[cfg(target_os = "linux")]
impl Panel<crate::LinuxTransport> {
    /// Claim the GPIO lines of the Raspberry Pi. The panel stays unpowered.
    pub fn open(model: Model) -> Result<Self> {
        Ok(Panel::with_transport(model, crate::LinuxTransport::open()?))
    }
}

impl<T: Transport> Panel<T> {
    pub fn with_transport(model: Model, transport: T) -> Self {
        Panel {
            transport,
            model,
            max_partials: DEFAULT_MAX_PARTIALS,
            partials: 0,
            blocked_until: None,
            partial_over_gray: crate::LIMITS_7IN5_V2.partial_over_gray,
            source: Source::Auto,
            gray_waveform: crate::GRAY4_FACTORY,
            over_gray_waveform: crate::PARTIAL_OVER_GRAY,
            own_gray: None,
            gray_frame: false,
            tick_times: [Duration::ZERO; 4],
            shown: None,
        }
    }

    pub fn model(&self) -> Model {
        self.model
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Number of partial refreshes after which a full one is forced.
    pub fn set_max_partials(&mut self, n: u32) {
        self.max_partials = n;
    }

    /// Choose where waveforms come from.
    pub fn set_source(&mut self, source: Source) {
        self.source = source;
    }

    /// Replace the 4 gray waveform for the registers, [`crate::GRAY4_FACTORY`]
    /// by default.
    pub fn set_gray_waveform(&mut self, waveform: Waveform) {
        self.gray_waveform = waveform;
    }

    /// Replace the waveform of partial refreshes over gray,
    /// [`crate::PARTIAL_OVER_GRAY`] by default.
    pub fn set_over_gray_waveform(&mut self, waveform: Waveform) {
        self.over_gray_waveform = waveform;
    }

    /// The register waveform for 4 gray, or `None` to use the panel's memory.
    fn gray_registers(&mut self) -> Option<Waveform> {
        let own = match self.source {
            Source::Memory => true,
            Source::Registers => false,
            Source::Auto => *self.own_gray.get_or_insert_with(|| {
                crate::read_controller(&mut self.transport)
                    .is_ok_and(|info| info.plausible() && info.has_gray4())
            }),
        };
        (!own).then_some(self.gray_waveform)
    }

    /// Allow partial refreshes of black/white areas while a 4 gray frame is
    /// shown. Off by default: no source tells whether the gray around the
    /// window stays as it is.
    pub fn set_partial_over_gray(&mut self, allowed: bool) {
        self.partial_over_gray = allowed;
    }

    /// Partial refreshes since the last full one.
    pub fn partials(&self) -> u32 {
        self.partials
    }

    /// Zero if an automatic full refresh is allowed right now.
    pub fn time_until_full_allowed(&self) -> Duration {
        self.blocked_until.map_or(Duration::ZERO, |t| {
            t.saturating_duration_since(Instant::now())
        })
    }

    /// Continue the 180 s interval of an earlier process. Without a battery
    /// backed clock `now` may lie before `last_full`; then the whole interval
    /// is waited again.
    pub fn restore_last_full(&mut self, last_full: SystemTime, now: SystemTime) {
        let wait = now
            .duration_since(last_full)
            .map_or(MIN_FULL_REFRESH_INTERVAL, |age| {
                MIN_FULL_REFRESH_INTERVAL.saturating_sub(age)
            });
        self.blocked_until = Some(Instant::now() + wait);
    }

    /// Tell what the panel shows, so that a new process can go on with partial
    /// refreshes. Only call this if the last refresh is known to have finished
    /// with this frame; otherwise the wrong pixels are switched.
    pub fn restore_shown(&mut self, mode: Mode, pixels: &[u8], partials: u32) -> Result<()> {
        self.check_frame(mode, pixels)?;
        if self.model == Model::Epd7in5V2 {
            self.shown = Some(pack_levels(mode, pixels));
            self.gray_frame = mode == Mode::Gray4;
            self.partials = partials;
        }
        Ok(())
    }

    fn check_frame(&self, mode: Mode, pixels: &[u8]) -> Result<()> {
        if !self.model.supports(mode) {
            return Err(Error::Unsupported(self.model, mode));
        }
        check_pixels(mode, pixels)
    }

    fn start_full(&mut self, trigger: Trigger) -> Result<()> {
        let wait = self.time_until_full_allowed();
        if trigger == Trigger::Auto && !wait.is_zero() {
            return Err(Error::TooSoon { wait });
        }
        // Counted from the attempt on, so a failing panel is not hammered.
        self.blocked_until = Some(Instant::now() + MIN_FULL_REFRESH_INTERVAL);
        self.shown = None;
        Ok(())
    }

    /// Show a frame of 800x480 level indices, then put the panel to sleep.
    pub fn show(&mut self, mode: Mode, pixels: &[u8], options: Options) -> Result<Refresh> {
        self.check_frame(mode, pixels)?;
        if options.partial && self.partial_blocked().is_none() {
            let new = pack_levels(mode, pixels);
            // An unchanged frame is driven once more as a whole.
            let window = self
                .shown
                .as_ref()
                .and_then(|old| difference(old, &new))
                .unwrap_or(Window::FULL);
            match self.partial(new, &[window]) {
                Err(Error::NeedsFull(_)) => {}
                done => return done.map(|_| Refresh::Partial),
            }
        }

        let buf = match mode {
            Mode::Mono => pack_mono(pixels),
            Mode::Gray4 => pack_gray4(pixels),
            Mode::Color6 => pack_color6(pixels),
        };
        self.start_full(options.trigger)?;
        let registers = match mode {
            Mode::Gray4 => self.gray_registers(),
            _ => None,
        };
        session(&mut self.transport, |t| match mode {
            Mode::Mono => {
                let mut epd = Epd7in5V2(t);
                epd.init()?;
                epd.display(&buf)?;
                epd.sleep()
            }
            Mode::Gray4 => {
                let mut epd = Epd7in5V2(t);
                match registers {
                    Some(w) => epd.init_registers(&w)?,
                    None => epd.init_4gray()?,
                }
                epd.display_4gray(&buf)?;
                epd.sleep()
            }
            Mode::Color6 => {
                let mut epd = Epd7in3e(t);
                epd.init()?;
                epd.display(&buf)?;
                epd.sleep()
            }
        })?;
        self.partials = 0;
        self.gray_frame = mode == Mode::Gray4;
        self.shown = (self.model == Model::Epd7in5V2).then(|| pack_levels(mode, pixels));
        Ok(Refresh::Full)
    }

    /// Black/white frame with the shortened full refresh (about 1.5 s instead
    /// of 4 s, one flash). It leaves more ghosting than a full refresh, so it
    /// counts like a partial one, and becomes a full one when those are used
    /// up. The 180 s interval applies.
    pub fn show_fast(&mut self, pixels: &[u8], trigger: Trigger) -> Result<Refresh> {
        self.check_frame(Mode::Mono, pixels)?;
        if self.partials >= self.max_partials {
            let options = Options {
                partial: false,
                trigger,
            };
            return self.show(Mode::Mono, pixels, options);
        }
        self.start_full(trigger)?;
        let buf = pack_mono(pixels);
        session(&mut self.transport, |t| {
            let mut epd = Epd7in5V2(t);
            epd.init_fast()?;
            epd.display(&buf)?;
            epd.sleep()
        })?;
        self.partials += 1;
        self.gray_frame = false;
        self.shown = Some(pack_levels(Mode::Mono, pixels));
        Ok(Refresh::Fast)
    }

    /// Partial refresh of some rectangles, for a clock or other widgets. The
    /// rest of the panel keeps its image, also a 4 gray one, but the windows
    /// themselves must be black/white before and after. `pixels` is the whole
    /// new frame and may differ from the visible one only inside `windows`.
    ///
    /// The visible frame is known from the last refresh of this `Panel` or
    /// from [`Self::restore_shown`], so a new `Panel` per job works as well.
    ///
    /// The controller knows one window only. If the smallest window around all
    /// of them is free of gray, it is refreshed at once, otherwise one after
    /// the other. Returns the number of refreshes made.
    ///
    /// Fails with [`Error::NeedsFull`] without touching the panel if that is
    /// not possible; the caller then shows a full frame.
    pub fn show_windows(&mut self, mode: Mode, pixels: &[u8], windows: &[Window]) -> Result<u32> {
        self.check_frame(mode, pixels)?;
        for w in windows {
            w.bytes()?;
        }
        if let Some(why) = self.partial_blocked() {
            return Err(Error::NeedsFull(why));
        }
        self.partial(pack_levels(mode, pixels), windows)
    }

    /// Over plain black and white the panel's own partial waveform always does:
    /// 0.34 s instead of 0.68 s.
    fn partial_registers(&self) -> bool {
        self.gray_frame && self.source != Source::Memory
    }

    /// Reason why no partial refresh at all is possible right now.
    fn partial_blocked(&self) -> Option<NeedsFull> {
        if self.model != Model::Epd7in5V2 {
            Some(NeedsFull::Model)
        } else if self.shown.is_none() {
            Some(NeedsFull::UnknownImage)
        } else if self.gray_frame && !self.partial_over_gray {
            Some(NeedsFull::GrayFrame)
        } else if self.partials >= self.max_partials {
            Some(NeedsFull::Limit)
        } else {
            None
        }
    }

    /// `new` is the whole 2 bit image.
    fn partial(&mut self, new: Vec<u8>, windows: &[Window]) -> Result<u32> {
        let old = match &self.shown {
            None => return Err(Error::NeedsFull(NeedsFull::UnknownImage)),
            Some(old) => old,
        };
        let gray = |w: &Window| has_gray(old, *w) || has_gray(&new, *w);
        if windows.iter().any(gray) {
            return Err(Error::NeedsFull(NeedsFull::Gray));
        }
        // The frame after each refresh, the last one has to be `new`.
        let mut steps = vec![old.clone()];
        let mut joined = windows.to_vec();
        if let Some(all) = windows.iter().copied().reduce(Window::union) {
            if !gray(&all) {
                joined = vec![all];
            }
        }
        for w in &joined {
            let mut frame = steps[steps.len() - 1].clone();
            for y in w.y0..w.y1 {
                let row = y * ROW + w.x0 / 4..y * ROW + w.x1 / 4;
                frame[row.clone()].copy_from_slice(&new[row]);
            }
            steps.push(frame);
        }
        if steps[steps.len() - 1] != new {
            return Err(Error::BadFrame("change outside of the windows".into()));
        }
        if joined.is_empty() {
            return Ok(0);
        }
        // Gray outside of a window counts as black or white, the same in both
        // images, so it is "unchanged" for the controller.
        let bits: Vec<_> = steps.iter().map(|s| gray4_planes(s).1).collect();
        let over_gray = self.over_gray_waveform;
        let registers = self.partial_registers();
        // Unknown until the refresh has succeeded.
        self.shown = None;
        session(&mut self.transport, |t| {
            let mut epd = Epd7in5V2(t);
            if registers {
                epd.init_registers(&over_gray)?;
            } else {
                epd.init_part()?;
            }
            for (pair, w) in bits.windows(2).zip(&joined) {
                epd.refresh_window(&pair[0], &pair[1], *w)?;
            }
            epd.sleep()
        })?;
        self.partials += 1;
        self.shown = Some(new);
        Ok(joined.len() as u32)
    }

    /// Many small partial refreshes in one go, for a clock with seconds. The
    /// supply stays on, so there is no reset, no full transfer and no 2 s for
    /// deep sleep per step. The high voltages are on only while the image
    /// changes: Waveshare warns of damage if the panel stays in that state.
    ///
    /// The number of steps is *not* limited here. They count as
    /// [`Self::partials`]; the caller has to order a full refresh in time.
    /// Returns the number of refreshes; after an error the image is unknown.
    pub fn run_ticks(&mut self, ticker: &mut dyn Ticker) -> Result<u32> {
        if let Some(why) = self.partial_blocked().filter(|w| *w != NeedsFull::Limit) {
            return Err(Error::NeedsFull(why));
        }
        let Some(mut levels) = self.shown.take() else {
            return Err(Error::NeedsFull(NeedsFull::UnknownImage));
        };
        let over_gray = self.over_gray_waveform;
        let registers = self.partial_registers();
        let partials = &mut self.partials;
        let mut spent = [Duration::ZERO; 4];
        let count = session(&mut self.transport, |t| {
            let mut epd = Epd7in5V2(t);
            if registers {
                epd.init_registers(&over_gray)?;
            } else {
                epd.init_part()?;
            }
            epd.begin_ticks(&gray4_planes(&levels).1)?;
            let mut count = 0;
            while let Some(tick) = ticker.next() {
                let w = tick.window;
                if tick.black.len() != w.bytes()? {
                    return Err(Error::BadFrame("size of the tick".into()));
                }
                if has_gray(&levels, w) {
                    return Err(Error::NeedsFull(NeedsFull::Gray));
                }
                let mut at = Instant::now();
                let mut lap = |i: usize| {
                    let now = Instant::now();
                    spent[i] += now - std::mem::replace(&mut at, now);
                };
                epd.load_tick(&read_black(&levels, w), &tick.black, w)?;
                lap(0);
                if !ticker.wait(Phase::Power) {
                    continue;
                }
                epd.voltages_on()?;
                lap(1);
                if !ticker.wait(Phase::Drive) {
                    epd.voltages_off()?;
                    continue;
                }
                // Counted from the attempt on, like full refreshes.
                *partials += 1;
                count += 1;
                epd.drive_tick()?;
                lap(2);
                epd.voltages_off()?;
                lap(3);
                write_black(&mut levels, w, &tick.black);
                ticker.shown(&tick);
            }
            epd.sleep()?;
            Ok(count)
        })?;
        self.shown = Some(levels);
        self.tick_times = spent.map(|d| d / count.max(1));
        Ok(count)
    }

    /// Mean per step of the last [`Self::run_ticks`]: transfer, voltages on
    /// (and waiting for the beat), image change, voltages off.
    pub fn tick_times(&self) -> [Duration; 4] {
        self.tick_times
    }

    /// Full refresh to white.
    pub fn clear(&mut self, trigger: Trigger) -> Result<()> {
        self.start_full(trigger)?;
        let model = self.model;
        session(&mut self.transport, |t| match model {
            Model::Epd7in5V2 => {
                let mut epd = Epd7in5V2(t);
                epd.init()?;
                epd.clear()?;
                epd.sleep()
            }
            Model::Epd7in3e => {
                let mut epd = Epd7in3e(t);
                epd.init()?;
                epd.clear()?;
                epd.sleep()
            }
        })?;
        self.partials = 0;
        self.gray_frame = false;
        if model == Model::Epd7in5V2 {
            self.shown = Some(vec![0xFF; PIXELS / 4]);
        }
        Ok(())
    }
}
