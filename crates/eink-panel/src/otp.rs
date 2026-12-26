//! Reading the controller (UC8179): temperature, revision, waveform memory.
//!
//! Nothing here switches on the high voltage or refreshes the panel. It needs
//! the bidirectional data line, see [`Transport::read`].

use std::time::Duration;

use crate::transport::{reset, wait_idle};
use crate::{Lut, Result, Transport};

/// Length of the first OTP bank up to and including the LUT version.
const BANK: usize = 0xBE3;
const CHECK_CODE: u8 = 0xA5;
const FIRST_RANGE: usize = 0x49;
const RANGE_LEN: usize = 0xF7;
/// Offset of the first table in a range.
const LUTS: usize = 6;

/// Temperatures forced by the reference driver to select a waveform.
const FAST: i8 = 0x5A;
const GRAY4: i8 = 0x5F;
const PARTIAL: i8 = 0x6E;
const ROOM: i8 = 25;

/// Raw answers of the controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerInfo {
    /// Temperature at the controller in degrees Celsius.
    pub temperature: i8,
    /// Product revision (3 bytes), LUT revision (3 bytes), chip revision.
    pub revision: [u8; 7],
    /// Status flags of command 0x71.
    pub status: u8,
    /// Start of the waveform memory.
    pub otp: Vec<u8>,
}

impl ControllerInfo {
    /// The chip revision is fixed at 0x0C; anything else means that nothing
    /// was read (all 0x00 or all 0xFF: data line not connected).
    pub fn plausible(&self) -> bool {
        self.revision[6] == 0x0C
    }

    /// See [`Waveforms::has_gray4`]; false if the memory could not be read.
    pub fn has_gray4(&self) -> bool {
        self.waveforms().is_some_and(|w| w.has_gray4())
    }

    /// The waveform memory, if it could be read.
    pub fn waveforms(&self) -> Option<Waveforms> {
        Waveforms::parse(&self.otp)
    }
}

/// Read temperature, revision, status and waveform memory.
pub fn read_controller<T: Transport>(t: &mut T) -> Result<ControllerInfo> {
    crate::panel::session(t, |t| {
        t.power_on()?;
        reset(t)?;
        wait_idle(t, None)?;
        t.command(0x40)?;
        t.delay(Duration::from_millis(10));
        wait_idle(t, None)?;
        let mut temperature = [0; 2];
        t.read(&mut temperature)?;
        t.command(0x70)?;
        let mut revision = [0; 7];
        t.read(&mut revision)?;
        t.command(0x71)?;
        let mut status = [0];
        t.read(&mut status)?;
        let otp = read_otp(t)?;
        t.command(0x07)?;
        t.data(&[0xA5])?;
        t.power_off()?;
        Ok(ControllerInfo {
            temperature: temperature[0] as i8,
            revision,
            status: status[0],
            otp,
        })
    })
}

/// Read the first bank. Only for the UC8179: on other controllers this command
/// does something else.
pub(crate) fn read_otp<T: Transport>(t: &mut T) -> Result<Vec<u8>> {
    t.command(0xA2)?;
    // One byte more, in case the controller sends a dummy byte first.
    let mut otp = vec![0; BANK + 1];
    t.read(&mut otp)?;
    Ok(otp)
}

/// Color mode and size stored as default settings of the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// Black/white/red instead of black/white.
    pub red: bool,
    pub width: usize,
    pub height: usize,
}

/// The temperature ranges of the waveform memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waveforms {
    bounds: [i8; 11],
    format: Option<Format>,
    revision: [u8; 6],
    ranges: Vec<u8>,
}

impl Waveforms {
    /// Parse the first bank; `None` if the check code is missing.
    pub fn parse(otp: &[u8]) -> Option<Self> {
        let start = otp.iter().take(2).position(|&b| b == CHECK_CODE)?;
        let bank = otp.get(start..start + BANK)?;
        let mut bounds = [0; 11];
        for (to, from) in bounds.iter_mut().zip(&bank[1..12]) {
            *to = *from as i8;
        }
        // Datasheet, "command default setting"; it has a check code of its own.
        let format = (bank[0x0C] == CHECK_CODE).then(|| Format {
            red: bank[0x0D] & 0x10 == 0,
            width: usize::from(bank[0x16] & 0x7F) * 8,
            height: usize::from(bank[0x17] & 3) << 8 | usize::from(bank[0x18]),
        });
        let mut revision = [0; 6];
        revision.copy_from_slice(&bank[BANK - 6..]);
        Some(Waveforms {
            bounds,
            format,
            revision,
            ranges: bank[FIRST_RANGE..FIRST_RANGE + 12 * RANGE_LEN].to_vec(),
        })
    }

    /// Color mode and size, if the manufacturer stored them.
    pub fn format(&self) -> Option<Format> {
        self.format
    }

    /// Product and LUT revision, the same as in [`ControllerInfo::revision`].
    pub fn revision(&self) -> &[u8; 6] {
        &self.revision
    }

    /// Whether there is a waveform for a full refresh at 25 degrees.
    pub fn has_room_temperature(&self) -> bool {
        self.range(self.range_at(ROOM)).iter().any(|&b| b != 0xFF)
    }

    /// Upper temperature of each range but the last.
    pub fn bounds(&self) -> &[i8; 11] {
        &self.bounds
    }

    /// Index of the range the controller uses at this temperature.
    pub fn range_at(&self, temperature: i8) -> usize {
        self.bounds
            .iter()
            .position(|&b| temperature <= b)
            .unwrap_or(11)
    }

    fn range(&self, i: usize) -> &[u8] {
        &self.ranges[i * RANGE_LEN..(i + 1) * RANGE_LEN]
    }

    /// Whether the 4 gray temperature selects a waveform of its own. If not,
    /// `init_4gray` would run the fast or partial waveform.
    pub fn has_gray4(&self) -> bool {
        let gray = self.range(self.range_at(GRAY4));
        [FAST, PARTIAL, ROOM]
            .iter()
            .all(|&t| self.range(self.range_at(t)) != gray)
            && gray.iter().any(|&b| b != 0xFF)
    }

    /// Tables of a range: VCOM, white to white, black to white, white to
    /// black, black to black.
    pub fn tables(&self, range: usize) -> [Lut; 5] {
        let bytes = &self.range(range)[LUTS..];
        std::array::from_fn(|t| Lut(std::array::from_fn(|i| bytes[t * 42 + i])))
    }

    /// VCOM voltage setting of a range (as for command 0x82).
    pub fn vcom_dc(&self, range: usize) -> u8 {
        self.range(range)[5]
    }

    /// Whether the partial waveform leaves unchanged pixels without voltage.
    pub fn partial_keeps_unchanged(&self) -> bool {
        let t = self.tables(self.range_at(PARTIAL));
        t[1].is_idle() && t[4].is_idle()
    }
}
