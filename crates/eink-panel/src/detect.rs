//! Finding out which panel is connected.
//!
//! [`probe`] asks the panel, [`decide`] judges the answers, [`detect`] does
//! both. No voltage is switched on and nothing is refreshed, so the image stays.
//!
//! What is sent, and why this order is harmless on every panel in question:
//!
//! 1. Reset, then BUSY only. High means idle on the UC81xx family and on the
//!    7.3 inch color panels, low means idle on SSD16xx (7.5 inch HD). If the
//!    line does not stay high, nothing is sent at all.
//! 2. `0x70`, twice. A revision register on UC8179, JD79665 and, by
//!    Pimoroni's register list, on the 7.3 inch color panels.
//! 3. `0xA2` only after the UC8179 has identified itself. There it reads the
//!    waveform memory; on the JD79665 the same number configures programming.
//! 4. Deep sleep (`0x07`, the same on all of them), then power off.
//!
//! Datasheets: UC8179
//! <https://www.orientdisplay.com/wp-content/uploads/2022/09/UC8179.pdf>,
//! JD79665
//! <https://files.waveshare.com/wiki/7.5inch_e-Paper_(H)/7.5inch_e-Paper_(H).pdf>,
//! SSD1677 <https://www.crystalfontz.com/controllers/SolomonSystech/SSD1677/497/>.

use std::fmt;
use std::time::Duration;

use crate::otp::read_otp;
use crate::panel::session;
use crate::transport::command_with;
use crate::{Mode, Model, Result, Transport, Waveforms, HEIGHT, WIDTH};

/// Longest wait for BUSY after the reset.
const READY_TIMEOUT: Duration = Duration::from_secs(3);
/// BUSY has to stay high this long. An SSD16xx raises it only briefly.
const READY_HOLD: Duration = Duration::from_millis(100);
const TICK: Duration = Duration::from_millis(1);

/// Bytes read from the revision register, more than any known one has.
const REVISION_LEN: usize = 16;
/// Bytes of the UC8179's revision, the chip revision being the last one.
const UC8179_LEN: usize = 7;
const UC8179_CHIP: u8 = 0x0C;
const JD79665: [u8; 3] = [3, 2, 1];
/// Read from a 7.3 inch (E) on 2026-12-28; published nowhere.
const E73: [u8; UC8179_LEN] = [0x01, 0x01, 0x04, 0x00, 0x00, 0x00, 0x00];

/// Raw answers of a panel. `Display` writes all of them as text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Probe {
    /// BUSY high before the power was switched on.
    pub busy_unpowered: bool,
    /// BUSY high while the reset line was low.
    pub busy_in_reset: bool,
    /// Approximate time from the reset until BUSY was high for good; `None` if
    /// that did not happen. Nothing was read then.
    pub ready_after: Option<Duration>,
    /// Two answers to command `0x70`.
    pub revision: [[u8; REVISION_LEN]; 2],
    /// Start of the waveform memory, only read from a UC8179.
    pub otp: Option<Vec<u8>>,
}

impl Probe {
    fn is_uc8179(&self) -> bool {
        let [a, b] = self.revision.map(|r| r[UC8179_LEN - 1]);
        a == UC8179_CHIP && b == UC8179_CHIP
    }

    /// Recognises the same panel later on, for a choice made by hand. `None` if
    /// the panel did not get ready or its answers differ. Panels of one batch
    /// share it, and so do all panels that do not answer.
    pub fn fingerprint(&self) -> Option<String> {
        self.ready_after?;
        // Only the bytes every register of this kind can have are compared.
        let [a, b] = self.revision.map(|r| hex(&r[..UC8179_LEN]));
        if a != b {
            return None;
        }
        Some(match &self.otp {
            Some(otp) => {
                // FNV-1a
                let hash = otp.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
                    (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
                });
                format!("{a}-{hash:016x}")
            }
            None => a,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl fmt::Display for Probe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "busy_unpowered {}", u8::from(self.busy_unpowered))?;
        writeln!(f, "busy_in_reset {}", u8::from(self.busy_in_reset))?;
        match self.ready_after {
            Some(t) => writeln!(f, "ready_after_ms {}", t.as_millis())?,
            None => return writeln!(f, "ready_after_ms never"),
        }
        for r in &self.revision {
            writeln!(f, "cmd70 {}", hex(r))?;
        }
        for (i, line) in self.otp.iter().flat_map(|o| o.chunks(32)).enumerate() {
            writeln!(f, "cmda2 {:04x} {}", i * 32, hex(line))?;
        }
        Ok(())
    }
}

/// How sure a result is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    /// The panel's memory names color mode and size, all cross-checks agree.
    Certain,
    /// It does, but a cross-check failed. Let the user confirm.
    Likely,
}

/// Where a panel's 4 gray waveform comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gray4 {
    /// Built in.
    Memory,
    /// Has to be loaded, see [`crate::GRAY4_FACTORY`].
    Registers,
}

/// Why the panel is not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unknown {
    /// BUSY did not become high: no panel, or one with another controller
    /// family (SSD16xx).
    NotReady,
    /// Only 00 or ff: no panel, or one that cannot be read.
    NoAnswer,
    /// Two reads gave different answers: bad contact or nothing connected.
    Unstable,
    /// An answer no rule exists for.
    Unrecognised,
    /// A UC8179 whose memory does not tell which panel it drives.
    Incomplete,
}

/// Result of [`decide`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Found {
        model: Model,
        confidence: Confidence,
        /// `None` if the model has no 4 gray mode.
        gray4: Option<Gray4>,
    },
    /// Identified, but this crate has no driver for it.
    Unsupported(&'static str),
    /// Do not guess and do not try drivers in turn: ask the user.
    Unknown(Unknown),
}

/// Verdict with the observations it rests on, for logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub verdict: Verdict,
    pub evidence: Vec<String>,
}

impl Model {
    /// Width and height in pixels.
    pub fn size(self) -> (usize, usize) {
        (WIDTH, HEIGHT)
    }

    /// Modes the model can show.
    pub fn modes(self) -> &'static [Mode] {
        match self {
            Model::Epd7in5V2 => &[Mode::Mono, Mode::Gray4],
            Model::Epd7in3e => &[Mode::Color6],
        }
    }

    /// Name of the reference driver.
    pub fn driver(self) -> &'static str {
        match self {
            Model::Epd7in5V2 => "epd7in5_V2",
            Model::Epd7in3e => "epd7in3e",
        }
    }
}

/// Wait until BUSY has been high for [`READY_HOLD`].
fn wait_ready<T: Transport>(t: &mut T) -> Result<Option<Duration>> {
    let mut now = Duration::ZERO;
    let mut high_since = None;
    while now < READY_TIMEOUT {
        if t.is_idle()? {
            let since = *high_since.get_or_insert(now);
            if now - since >= READY_HOLD {
                return Ok(Some(since));
            }
        } else {
            high_since = None;
        }
        t.delay(TICK);
        now += TICK;
    }
    Ok(None)
}

/// Collect the answers; the panel is without power afterwards.
pub fn probe<T: Transport>(t: &mut T) -> Result<Probe> {
    session(t, |t| {
        let mut p = Probe {
            busy_unpowered: t.is_idle()?,
            ..Probe::default()
        };
        t.power_on()?;
        t.set_rst(true)?;
        t.delay(Duration::from_millis(20));
        t.set_rst(false)?;
        t.delay(Duration::from_millis(2));
        p.busy_in_reset = t.is_idle()?;
        t.set_rst(true)?;
        p.ready_after = wait_ready(t)?;
        if p.ready_after.is_some() {
            for answer in &mut p.revision {
                t.command(0x70)?;
                t.read(answer)?;
            }
            if p.is_uc8179() {
                p.otp = Some(read_otp(t)?);
            }
            command_with(t, 0x07, &[0xA5])?;
        }
        t.power_off()?;
        Ok(p)
    })
}

/// Judge recorded answers.
pub fn decide(p: &Probe) -> Detection {
    let mut evidence = Vec::new();
    let verdict = judge(p, &mut evidence);
    Detection { verdict, evidence }
}

fn judge(p: &Probe, evidence: &mut Vec<String>) -> Verdict {
    let mut note = |s: String| evidence.push(s);
    let Some(ready) = p.ready_after else {
        note("BUSY not high after the reset".into());
        return Verdict::Unknown(Unknown::NotReady);
    };
    note(format!(
        "BUSY high {} ms after the reset",
        ready.as_millis()
    ));
    let [first, second] = &p.revision;
    let revision = &first[..UC8179_LEN];
    if revision != &second[..UC8179_LEN] {
        note("two reads of the revision differ".into());
        return Verdict::Unknown(Unknown::Unstable);
    }
    note(format!("revision {}", hex(revision)));
    if [0x00, 0xFF].iter().any(|v| revision.iter().all(|b| b == v)) {
        return Verdict::Unknown(Unknown::NoAnswer);
    }
    if revision == E73 {
        note("7.3 inch (E), 6 colors".into());
        return Verdict::Found { model: Model::Epd7in3e, confidence: Confidence::Certain, gray4: None };
    }
    if revision.starts_with(&JD79665) {
        note("JD79665, 4 colors".into());
        return Verdict::Unsupported("7.5 inch (H) or relative, black/white/yellow/red");
    }
    if !p.is_uc8179() {
        return Verdict::Unknown(Unknown::Unrecognised);
    }
    note("chip revision of the UC8179".into());
    let Some(memory) = p.otp.as_deref().and_then(Waveforms::parse) else {
        note("waveform memory without check code".into());
        return Verdict::Unknown(Unknown::Incomplete);
    };
    let Some(format) = memory.format() else {
        note("memory does not name color mode and size".into());
        return Verdict::Unknown(Unknown::Incomplete);
    };
    note(format!(
        "memory: {}x{}, {}",
        format.width,
        format.height,
        if format.red {
            "black/white/red"
        } else {
            "black/white"
        }
    ));
    if (format.width, format.height) != (WIDTH, HEIGHT) {
        return Verdict::Unsupported("UC8179 panel of another size");
    }
    if format.red {
        return Verdict::Unsupported("7.5 inch (B) V2, black/white/red");
    }
    let same_revision = memory.revision()[..] == revision[..UC8179_LEN - 1];
    let has_waveform = memory.has_room_temperature();
    note(format!(
        "revision in memory agrees: {same_revision}, waveform for 25 C: {has_waveform}"
    ));
    let gray4 = if memory.has_gray4() {
        Gray4::Memory
    } else {
        Gray4::Registers
    };
    note(format!("4 gray waveform from: {gray4:?}"));
    Verdict::Found {
        model: Model::Epd7in5V2,
        confidence: if same_revision && has_waveform {
            Confidence::Certain
        } else {
            Confidence::Likely
        },
        gray4: Some(gray4),
    }
}

/// [`probe`], then [`decide`].
pub fn detect<T: Transport>(t: &mut T) -> Result<(Probe, Detection)> {
    let p = probe(t)?;
    let d = decide(&p);
    Ok((p, d))
}
