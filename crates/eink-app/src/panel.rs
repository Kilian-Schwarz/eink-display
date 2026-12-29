//! Anschluss des Panels.

use std::time::Duration;
use std::path::PathBuf;

use eink_core::settings::{DISPLAY_7IN3_E, DISPLAY_7IN5_V2};
use eink_core::{Frame, Look, PanelError, PanelLimits, PanelMode, Rect, Refreshed};
use eink_panel::{Mode, Model, Options, Panel, Phase, Refresh, Ticker, Transport, Trigger, Window};

/// Umsetzungen: [`Epd`] (hält ein `eink_panel::Panel` für die Laufzeit, Strom
/// nur während des Auftrags), [`PngFile`] (Entwicklung), [`NoPanel`] (Server
/// ohne Panel).
pub trait PanelPort: Send {
    fn show(&mut self, frame: &Frame, how: How, manual: bool) -> Result<Refreshed, PanelError>;
    fn limits(&self, mode: PanelMode) -> PanelLimits;
    /// Lässt die Uhr laufen, bis `ticker` aufhört. Davor steht ein Bild.
    fn ticks(&mut self, _ticker: &mut dyn Ticker) -> Result<(), PanelError> {
        Err(PanelError::Hardware("Sekunden sind an diesem Display nicht möglich".into()))
    }
    /// Ob Refreshs ein Display abnutzen und gezählt werden.
    fn wears(&self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    Full,
    Partial(Vec<Rect>),
}

pub fn model(display_type: &str) -> Option<Model> {
    match display_type {
        DISPLAY_7IN5_V2 => Some(Model::Epd7in5V2),
        DISPLAY_7IN3_E => Some(Model::Epd7in3e),
        _ => None,
    }
}

pub fn display_type(model: Model) -> &'static str {
    match model {
        Model::Epd7in5V2 => DISPLAY_7IN5_V2,
        Model::Epd7in3e => DISPLAY_7IN3_E,
    }
}

pub fn mode(m: PanelMode) -> Mode {
    match m {
        PanelMode::Mono => Mode::Mono,
        PanelMode::Gray4 => Mode::Gray4,
        PanelMode::Color6 => Mode::Color6,
    }
}

pub fn limits(model: Model, m: PanelMode) -> PanelLimits {
    let l = model.limits(mode(m));
    PanelLimits {
        min_full_gap: l.min_full_gap,
        min_partial_gap: l.min_partial_gap,
        max_partials: l.max_partials,
        max_partial_area: l.max_partial_area,
        partial_over_gray: l.partial_over_gray,
        max_untouched: l.max_untouched,
        rated_full: l.rated_full,
        rated_partial: l.rated_partial,
        rated_years: l.rated_years,
    }
}

/// Bild, wie es über die Leitung und `GET /api/frame` geht.
pub fn pack(f: &Frame) -> Vec<u8> {
    match f.mode {
        PanelMode::Mono => eink_panel::pack_mono(&f.pixels),
        PanelMode::Gray4 => eink_panel::pack_gray4(&f.pixels),
        PanelMode::Color6 => eink_panel::pack_color6(&f.pixels),
    }
}

/// Umkehrung von [`pack`]; `None` bei falscher Länge oder unbekanntem Wert.
pub fn unpack(m: PanelMode, width: u32, height: u32, bytes: &[u8]) -> Option<Frame> {
    let bits = match m {
        PanelMode::Mono => 1,
        PanelMode::Gray4 => 2,
        PanelMode::Color6 => 4,
    };
    let count = width as usize * height as usize;
    if bytes.len() * 8 != count * bits {
        return None;
    }
    let mask = (1u8 << bits) - 1;
    let mut pixels = Vec::with_capacity(count);
    for i in 0..count {
        let raw = bytes[i * bits / 8] >> (8 - bits - i * bits % 8) & mask;
        pixels.push(match m {
            PanelMode::Mono => 1 - raw,
            PanelMode::Gray4 => raw,
            PanelMode::Color6 => [0, 1, 2, 3, 255, 4, 5].get(raw as usize).copied()?,
        });
    }
    (!pixels.contains(&255)).then_some(Frame { width, height, mode: m, pixels })
}

/// Teilaktualisierungen zwischen zwei Vollbildern, wenn die Uhr jede Minute
/// wechselt: eine Viertelstunde.
pub const MINUTE_PARTIALS: u32 = 14;

/// Das echte Display.
pub struct Epd<T: Transport> {
    panel: Panel<T>,
}

impl<T: Transport> Epd<T> {
    pub fn new(mut panel: Panel<T>) -> Self {
        let over_gray = panel.model().limits(Mode::Gray4).partial_over_gray;
        panel.set_partial_over_gray(over_gray);
        // Den Rhythmus gibt die Engine vor; hier nur die äußerste Grenze.
        panel.set_max_partials(MINUTE_PARTIALS);
        Epd { panel }
    }

    pub fn panel_mut(&mut self) -> &mut Panel<T> {
        &mut self.panel
    }
}

fn failed(e: eink_panel::Error) -> PanelError {
    match e {
        eink_panel::Error::TooSoon { wait } => PanelError::TooSoon(wait),
        e => PanelError::Hardware(e.to_string()),
    }
}

impl<T: Transport + Send> PanelPort for Epd<T> {
    fn show(&mut self, frame: &Frame, how: How, manual: bool) -> Result<Refreshed, PanelError> {
        let m = mode(frame.mode);
        let trigger = if manual { Trigger::Manual } else { Trigger::Auto };
        if let How::Partial(rects) = how {
            let windows: Vec<Window> = rects
                .iter()
                .map(|r| Window {
                    x0: r.x as usize,
                    y0: r.y as usize,
                    x1: (r.x + r.w) as usize,
                    y1: (r.y + r.h) as usize,
                })
                .collect();
            match self.panel.show_windows(m, &frame.pixels, &windows) {
                Ok(n) => return Ok(Refreshed::Partial(n)),
                Err(eink_panel::Error::NeedsFull(why)) => log::info!("Vollrefresh nötig: {why}"),
                Err(e) => return Err(failed(e)),
            }
        }
        match self.panel.show(m, &frame.pixels, Options { partial: false, trigger }) {
            Ok(Refresh::Partial) => Ok(Refreshed::Partial(1)),
            Ok(_) => Ok(Refreshed::Full),
            Err(e) => Err(failed(e)),
        }
    }

    fn ticks(&mut self, ticker: &mut dyn Ticker) -> Result<(), PanelError> {
        let n = self.panel.run_ticks(ticker).map_err(failed)?;
        if n > 0 {
            let [load, on, drive, off] = self.panel.tick_times().map(|d| d.as_millis());
            log::info!("panel: {n} quick updates, on average {load} ms transfer, {on} ms voltage on, {drive} ms image, {off} ms voltage off");
        }
        Ok(())
    }

    fn limits(&self, m: PanelMode) -> PanelLimits {
        limits(self.panel.model(), m)
    }
}

/// Schreibt jedes Bild als PNG in einen Ordner, das neueste als `panel.png`.
pub struct PngFile {
    dir: PathBuf,
    model: Model,
    count: u32,
    /// `EINK_PNG_MS`: so lange dauert ein gespieltes Bild.
    takes: Duration,
    last: Option<Frame>,
}

impl PngFile {
    pub fn new(dir: impl Into<PathBuf>, model: Model) -> std::io::Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let ms = std::env::var("EINK_PNG_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        Ok(PngFile { dir, model, count: 0, takes: Duration::from_millis(ms), last: None })
    }
}

impl PanelPort for PngFile {
    fn show(&mut self, frame: &Frame, how: How, _: bool) -> Result<Refreshed, PanelError> {
        self.count += 1;
        let (kind, done) = match &how {
            How::Full => ("voll", Refreshed::Full),
            How::Partial(r) => ("teil", Refreshed::Partial(r.len() as u32)),
        };
        let png = frame.to_png(Look::Panel);
        let write = |name: &str| {
            std::fs::write(self.dir.join(name), &png).map_err(|e| PanelError::Hardware(e.to_string()))
        };
        write(&format!("{:04}-{kind}.png", self.count))?;
        std::thread::sleep(self.takes);
        // Erst jetzt steht das Bild.
        write("panel.png")?;
        self.last = Some(frame.clone());
        Ok(done)
    }

    /// Nur `panel.png`; eine Datei je Sekunde füllte den Ordner.
    fn ticks(&mut self, ticker: &mut dyn Ticker) -> Result<(), PanelError> {
        let frame = self.last.as_mut().ok_or_else(|| PanelError::Hardware("noch kein Bild".into()))?;
        let white = if frame.mode == PanelMode::Gray4 { 3 } else { 1 };
        while let Some(tick) = ticker.next() {
            if !ticker.wait(Phase::Power) || !ticker.wait(Phase::Drive) {
                continue;
            }
            std::thread::sleep(self.takes.min(Duration::from_millis(400)));
            let w = tick.window;
            let bits = tick.black.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1 == 1));
            let places = (w.y0..w.y1).flat_map(|y| (w.x0..w.x1).map(move |x| y * 800 + x));
            for (at, black) in places.zip(bits) {
                frame.pixels[at] = if black { 0 } else { white };
            }
            std::fs::write(self.dir.join("panel.png"), frame.to_png(Look::Panel))
                .map_err(|e| PanelError::Hardware(e.to_string()))?;
            ticker.shown(&tick);
        }
        Ok(())
    }

    fn limits(&self, m: PanelMode) -> PanelLimits {
        limits(self.model, m)
    }
}

/// Server ohne Panel. Tut, als hätte alles geklappt, damit die Oberfläche das
/// Bild zeigt, das am Panel stünde.
pub struct NoPanel(pub Model);

impl PanelPort for NoPanel {
    fn show(&mut self, _: &Frame, how: How, _: bool) -> Result<Refreshed, PanelError> {
        Ok(match how {
            How::Full => Refreshed::Full,
            How::Partial(r) => Refreshed::Partial(r.len() as u32),
        })
    }

    fn limits(&self, m: PanelMode) -> PanelLimits {
        limits(self.0, m)
    }

    fn wears(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eink_panel::Recorder;

    #[test]
    fn packed_frames_survive_the_round_trip() {
        for m in [PanelMode::Mono, PanelMode::Gray4, PanelMode::Color6] {
            let pixels = (0..800 * 480).map(|i| (i * 7 % m.levels() as usize) as u8).collect();
            let f = Frame { width: 800, height: 480, mode: m, pixels };
            assert_eq!(unpack(m, 800, 480, &pack(&f)).as_ref(), Some(&f));
            assert_eq!(unpack(m, 800, 480, &[0; 7]), None);
        }
    }

    #[test]
    fn epd_partial_over_gray_and_power_off() {
        let mut epd = Epd::new(Panel::with_transport(Model::Epd7in5V2, Recorder::default()));
        let gray = Frame::filled(800, 480, PanelMode::Gray4, 3);
        assert_eq!(epd.show(&gray, How::Full, false), Ok(Refreshed::Full));
        let mut next = gray.clone();
        next.pixels[..8].fill(0);
        let r = Rect { x: 0, y: 0, w: 8, h: 1 };
        assert_eq!(epd.show(&next, How::Partial(vec![r]), false), Ok(Refreshed::Partial(1)));
        assert!(!epd.panel.transport().powered);
        // Zu früh für ein automatisches ganzes Bild, ein Mensch darf.
        assert!(matches!(epd.show(&gray, How::Full, false), Err(PanelError::TooSoon(_))));
        assert_eq!(epd.show(&gray, How::Full, true), Ok(Refreshed::Full));
    }
}
