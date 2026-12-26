//! Waveforms loaded into the registers of the UC8179.
//!
//! Panels made before about 2023-10 have no 4 gray waveform in their memory.
//! For them the tables below are loaded. The gray ones are published, the one
//! for partial refreshes is derived here. [`Waveform::check`] holds for every table that is sent:
//!
//! - each table applies the positive and the negative voltage for the same
//!   time, so no direct voltage builds up in the ink,
//! - VCOM stays at its direct voltage, so a pixel never sees more than the
//!   source voltage of 15 V,
//! - a refresh takes 10 s at most.
//!
//! The source voltage (15 V) and gate voltage (20 V) are those of the panel's
//! own waveforms and cannot be changed.

use std::fmt;

use crate::{Error, Result};

/// One table: 7 groups of 4 levels (2 bits each), 4 frame counts and a repeat
/// count. Level 1 (VDH) drives to black, 2 (VDL) to white, 0 not at all.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Lut(pub [u8; 42]);

impl Lut {
    /// Level and number of frames of step 0..28, repeats included.
    const fn step(&self, i: usize) -> (u8, u32) {
        let g = i / 4 * 6;
        let level = (self.0[g] >> (6 - 2 * (i % 4))) & 3;
        let frames = self.0[g + 1 + i % 4] as u32 * self.0[g + 5] as u32;
        (level, frames)
    }

    /// Frames towards black minus frames towards white.
    pub const fn balance(&self) -> i32 {
        let (mut sum, mut i) = (0, 0);
        while i < 28 {
            match self.step(i) {
                (1, n) => sum += n as i32,
                (2, n) => sum -= n as i32,
                _ => {}
            }
            i += 1;
        }
        sum
    }

    /// Length in frames.
    pub const fn frames(&self) -> u32 {
        self.frames_from(0, 28)
    }

    const fn frames_from(&self, from: usize, to: usize) -> u32 {
        let (mut sum, mut i) = (0, from);
        while i < to {
            sum += self.step(i).1;
            i += 1;
        }
        sum
    }

    /// Whether `level` is applied at any time.
    const fn uses(&self, level: u8) -> bool {
        let mut i = 0;
        while i < 28 {
            let (l, n) = self.step(i);
            if l == level && n > 0 {
                return true;
            }
            i += 1;
        }
        false
    }

    /// Whether no voltage is applied.
    pub const fn is_idle(&self) -> bool {
        !self.uses(1) && !self.uses(2) && !self.uses(3)
    }
}

/// Lists the steps: `+` to black, `-` to white, `0` nothing, each with its
/// frames.
impl fmt::Display for Lut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for group in self.0.as_chunks::<6>().0.iter().filter(|g| g[5] > 0) {
            f.write_str("[")?;
            for i in 0..4 {
                if group[1 + i] > 0 {
                    let level = (group[0] >> (6 - 2 * i)) & 3;
                    write!(f, " {}{}", b"0+-R"[level as usize] as char, group[1 + i])?;
                }
            }
            write!(f, " ]x{} ", group[5])?;
        }
        write!(f, "sum {} of {} frames", self.balance(), self.frames())
    }
}

impl fmt::Debug for Lut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Lut({self})")
    }
}

/// Tables for the commands 0x20 to 0x24 and what belongs to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waveform {
    /// Parameter of command 0x30: 3 is 20 Hz, 6 is 50 Hz.
    pub(crate) rate: u8,
    /// Parameter of command 0x82: -0.10 V minus 0.05 V per step.
    pub(crate) vcom_dc: u8,
    pub(crate) tables: [Lut; 5],
}

/// VCOM in the memory of a panel from before 2023-10 for all its full
/// waveforms, -2.5 V.
const VCOM_DC: u8 = 0x30;
const MAX_MS: u32 = 10_000;

impl Waveform {
    /// VCOM, then white to white, black to white, white to black and black to
    /// black, for 4 gray white, light, dark and black.
    pub fn tables(&self) -> &[Lut; 5] {
        &self.tables
    }

    /// Duration of the refresh itself.
    pub const fn millis(&self) -> u32 {
        let hz = match self.rate {
            3 => 20,
            6 => 50,
            _ => return u32::MAX,
        };
        self.tables[0].frames() * 1000 / hz
    }

    const fn is_safe(&self) -> bool {
        let vcom = &self.tables[0];
        if !vcom.is_idle() || self.vcom_dc > VCOM_DC || self.millis() > MAX_MS {
            return false;
        }
        let mut t = 1;
        while t < 5 {
            let lut = &self.tables[t];
            // Level 3 is the voltage for red, which has its own setting.
            if lut.balance() != 0 || lut.uses(3) {
                return false;
            }
            let mut g = 0;
            while g < 28 {
                if lut.frames_from(g, g + 4) > vcom.frames_from(g, g + 4) {
                    return false;
                }
                g += 4;
            }
            t += 1;
        }
        true
    }

    /// Error unless the rules in the module description are met.
    pub fn check(&self) -> Result<()> {
        if self.is_safe() {
            return Ok(());
        }
        Err(Error::BadWaveform)
    }

    /// The same tables with another VCOM voltage (command 0x82), 0x30 at most.
    pub fn with_vcom_dc(self, vcom_dc: u8) -> Result<Self> {
        let w = Waveform { vcom_dc, ..self };
        w.check().map(|()| w)
    }

    /// The same tables at 20 Hz instead of 50 Hz.
    pub fn slow(self) -> Result<Self> {
        let w = Waveform { rate: 3, ..self };
        w.check().map(|()| w)
    }
}

/* Waveform of GRAY4_FACTORY: from the UC8179 driver in Seeed Studio's
   Seeed_GFX2, taken from cleishm/idfxx_epaper_uc8179 3.0.1 (Apache-2.0), which
   describes it as the factory grayscale waveform of the GDEY075T7:

   Copyright (c) 2026 Seeed Studio

   Permission is hereby granted, free of charge, to any person obtaining a copy
   of this software and associated documentation files (the "Software"), to deal
   in the Software without restriction, including without limitation the rights
   to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
   copies of the Software, and to permit persons to whom the Software is
   furnished to do so, subject to the following conditions:

   The above copyright notice and this permission notice shall be included in
   all copies or substantial portions of the Software.

   THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
   IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
   FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
   AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
   LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
   FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
   IN THE SOFTWARE.
*/

/// 4 gray, 3.4 s: the waveform newer panels (GDEY075T7) have in their memory.
/// The published code sets VCOM to 0x12; here it is that of the older panel.
#[rustfmt::skip]
pub const GRAY4_FACTORY: Waveform = Waveform {
    rate: 6,
    vcom_dc: VCOM_DC,
    tables: [
        Lut([
            0x00, 0x00, 0x06, 0x08, 0x07, 0x01,
            0x00, 0x06, 0x0A, 0x0B, 0x0A, 0x01,
            0x00, 0x03, 0x03, 0x00, 0x00, 0x03,
            0x00, 0x05, 0x09, 0x06, 0x06, 0x01,
            0x00, 0x02, 0x02, 0x0A, 0x0A, 0x01,
            0x00, 0x0A, 0x11, 0x06, 0x07, 0x01,
            0x00, 0x02, 0x01, 0x02, 0x01, 0x01,
        ]),
        Lut([
            0x15, 0x00, 0x06, 0x08, 0x07, 0x01,
            0x54, 0x06, 0x0A, 0x0B, 0x0A, 0x01,
            0x90, 0x03, 0x03, 0x00, 0x00, 0x03,
            0x2A, 0x05, 0x09, 0x06, 0x06, 0x01,
            0xAA, 0x02, 0x02, 0x0A, 0x0A, 0x01,
            0x00, 0x0A, 0x11, 0x06, 0x07, 0x01,
            0x28, 0x02, 0x01, 0x02, 0x01, 0x01,
        ]),
        Lut([
            0x2A, 0x00, 0x06, 0x08, 0x07, 0x01,
            0x59, 0x06, 0x0A, 0x0B, 0x0A, 0x01,
            0x90, 0x03, 0x03, 0x00, 0x00, 0x03,
            0x5A, 0x05, 0x09, 0x06, 0x06, 0x01,
            0xA8, 0x02, 0x02, 0x0A, 0x0A, 0x01,
            0x45, 0x0A, 0x11, 0x06, 0x07, 0x01,
            0xA8, 0x02, 0x01, 0x02, 0x01, 0x01,
        ]),
        Lut([
            0x16, 0x00, 0x06, 0x08, 0x07, 0x01,
            0xA0, 0x06, 0x0A, 0x0B, 0x0A, 0x01,
            0x90, 0x03, 0x03, 0x00, 0x00, 0x03,
            0x99, 0x05, 0x09, 0x06, 0x06, 0x01,
            0xA0, 0x02, 0x02, 0x0A, 0x0A, 0x01,
            0x40, 0x0A, 0x11, 0x06, 0x07, 0x01,
            0x20, 0x02, 0x01, 0x02, 0x01, 0x01,
        ]),
        Lut([
            0x26, 0x00, 0x06, 0x08, 0x07, 0x01,
            0x6A, 0x06, 0x0A, 0x0B, 0x0A, 0x01,
            0x90, 0x03, 0x03, 0x00, 0x00, 0x03,
            0x65, 0x05, 0x09, 0x06, 0x06, 0x01,
            0x50, 0x02, 0x02, 0x0A, 0x0A, 0x01,
            0x10, 0x0A, 0x11, 0x06, 0x07, 0x01,
            0x10, 0x02, 0x01, 0x02, 0x01, 0x01,
        ]),
    ],
};

/// 4 gray, 2.2 s: the manufacturer's example waveform. Pixel tables as in
/// Waveshare's `epd4in2.py` (`EPD_4IN2_4Gray_lut_*`, MIT license).
///
/// Changed: the original also moves VCOM by 15 V in the second group, which
/// puts 30 V across the ink. Here VCOM is constant, so black and white are
/// driven less hard before the gray is set.
#[rustfmt::skip]
pub const GRAY4_DEMO: Waveform = Waveform {
    rate: 6,
    vcom_dc: VCOM_DC,
    tables: [
        start([
            0x00, 0x0A, 0x00, 0x00, 0x00, 0x01,
            0x00, 0x14, 0x14, 0x00, 0x00, 0x01,
            0x00, 0x14, 0x0A, 0x00, 0x00, 0x01,
            0x00, 0x13, 0x0A, 0x01, 0x00, 0x01,
        ]),
        start([
            0x40, 0x0A, 0x00, 0x00, 0x00, 0x01,
            0x90, 0x14, 0x14, 0x00, 0x00, 0x01,
            0x10, 0x14, 0x0A, 0x00, 0x00, 0x01,
            0xA0, 0x13, 0x01, 0x00, 0x00, 0x01,
        ]),
        start([
            0x40, 0x0A, 0x00, 0x00, 0x00, 0x01,
            0x90, 0x14, 0x14, 0x00, 0x00, 0x01,
            0x00, 0x14, 0x0A, 0x00, 0x00, 0x01,
            0x99, 0x0B, 0x04, 0x04, 0x01, 0x01,
        ]),
        start([
            0x40, 0x0A, 0x00, 0x00, 0x00, 0x01,
            0x90, 0x14, 0x14, 0x00, 0x00, 0x01,
            0x00, 0x14, 0x0A, 0x00, 0x00, 0x01,
            0x99, 0x0C, 0x01, 0x03, 0x04, 0x01,
        ]),
        start([
            0x80, 0x0A, 0x00, 0x00, 0x00, 0x01,
            0x90, 0x14, 0x14, 0x00, 0x00, 0x01,
            0x20, 0x14, 0x0A, 0x00, 0x00, 0x01,
            0x50, 0x13, 0x01, 0x00, 0x00, 0x01,
        ]),
    ],
};

/// Partial refresh while a 4 gray frame is shown.
///
/// Judged on a panel from before 2023-10 at room temperature after 6 partial
/// refreshes in a row: digits as black as the black next to them, no shadow,
/// the gray around them unchanged. Not judged: 11 in a row, and the cold.
/// Below about 15 °C the ink is slower; `OVER_GRAY[1]` is meant for that. The
/// driver does not choose it by itself, it reads the sensor of the panel only
/// once after the start.
pub const PARTIAL_OVER_GRAY: Waveform = OVER_GRAY[0];

/// Waveforms for a partial refresh next to gray, shortest first. They differ in
/// the time for the way between black and white, all at 50 Hz and 15 V:
///
/// 0. 17 frames, 0.7 s: as long as the panel's own partial waveform drives
///    (50 frames at 150 Hz, 0.33 s).
/// 1. 25 frames, 1.0 s: as its own fast waveform at 50 Hz.
/// 2. 32 frames, 1.3 s: 30 % more, for an aged panel.
///
/// Both references were read from the memory of a panel from before 2023-10.
pub const OVER_GRAY: [Waveform; 3] = [over_gray(17), over_gray(25), over_gray(32)];

/// Derived from two rules. A pixel that stays gets no voltage at all, so gray
/// cannot drift. A pixel that changes is driven the whole way to its new color;
/// the same time in the opposite direction comes first and keeps the sum at
/// zero. There the pixel already is at that end and only gets more saturated.
const fn over_gray(way: u8) -> Waveform {
    // Two steps: 1 drives to black, 2 to white.
    const REST: u8 = 0;
    const TO_WHITE: u8 = 1 << 6 | 2 << 4;
    const TO_BLACK: u8 = 2 << 6 | 1 << 4;
    Waveform {
        rate: 6,
        vcom_dc: VCOM_DC,
        tables: [
            start([REST, way, way, 0, 0, 1]),
            start([REST, way, way, 0, 0, 1]),
            start([TO_WHITE, way, way, 0, 0, 1]),
            start([TO_BLACK, way, way, 0, 0, 1]),
            start([REST, way, way, 0, 0, 1]),
        ],
    }
}

/// A table that begins with these groups; the others are empty.
const fn start<const N: usize>(groups: [u8; N]) -> Lut {
    let mut lut = [0; 42];
    let mut i = 0;
    while i < N {
        lut[i] = groups[i];
        i += 1;
    }
    Lut(lut)
}

// An unsafe table does not compile.
const _: () = assert!(GRAY4_FACTORY.is_safe());
const _: () = assert!(GRAY4_DEMO.is_safe());
const _: () = assert!(leaves_gray(&OVER_GRAY[0]) && leaves_gray(&OVER_GRAY[1]) && leaves_gray(&OVER_GRAY[2]));

const fn leaves_gray(w: &Waveform) -> bool {
    w.is_safe() && w.tables[1].is_idle() && w.tables[4].is_idle()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Position of the ink after a table, 0 black to 1 white, for a pixel that
    /// needs `full` frames from one end to the other.
    fn end(lut: &Lut, mut x: f64, full: f64) -> f64 {
        for g in lut.0.as_chunks::<6>().0 {
            for _ in 0..g[5] {
                for i in 0..4 {
                    let d = f64::from(g[1 + i]) / full;
                    x = match (g[0] >> (6 - 2 * i)) & 3 {
                        1 => (x - d).max(0.0),
                        2 => (x + d).min(1.0),
                        _ => x,
                    };
                }
            }
        }
        x
    }

    #[test]
    fn unsafe_waveforms_are_refused() {
        let ok = GRAY4_FACTORY;
        assert!(ok.check().is_ok());
        let with = |table: usize, byte: usize, value: u8| {
            let mut w = ok;
            w.tables[table].0[byte] = value;
            w.check().is_err()
        };
        assert!(with(4, 1 + 6, 7), "unbalanced");
        assert!(with(0, 0, 0x10), "VCOM moved");
        assert!(with(0, 5, 255), "too long");
        assert!(with(1, 0, 0xFF), "voltage for red");
        assert!(ok.with_vcom_dc(0x31).is_err());
        assert!(ok.with_vcom_dc(0x12).is_ok());
        assert_eq!(ok.millis(), 3440);
        assert_eq!(ok.slow().unwrap().millis(), 8600);
        assert_eq!(GRAY4_DEMO.millis(), 2200);
        assert_eq!(OVER_GRAY.map(|w| w.millis()), [680, 1000, 1280]);
    }

    #[test]
    fn tables_end_in_the_right_order() {
        // Rough model: the darker level must end darker, whatever was before.
        for full in [12.0, 15.0, 18.0] {
            for start in [0.0, 0.5, 1.0] {
                let [_, white, light, dark, black] =
                    GRAY4_FACTORY.tables.map(|t| end(&t, start, full));
                assert!(white > light && light > dark && dark > black);
            }
        }
        let [_, white, light, dark, black] = GRAY4_DEMO.tables.map(|t| end(&t, 0.5, 12.0));
        assert!(white > light && light > dark && dark > black);
        for (w, full) in [(OVER_GRAY[0], 17.0), (OVER_GRAY[1], 25.0), (OVER_GRAY[2], 32.0)] {
            let t = w.tables;
            assert_eq!((end(&t[2], 0.0, full), end(&t[3], 1.0, full)), (1.0, 0.0));
            assert_eq!((end(&t[1], 0.3, full), end(&t[4], 0.7, full)), (0.3, 0.7));
        }
    }
}
