//! Port of `epd7in5_V2.py`.

use std::time::Duration;

use crate::transport::{command_with, reset, wait_idle};
use crate::{Error, Result, Transport, Waveform, HEIGHT, PIXELS, WIDTH};

const MONO_BYTES: usize = PIXELS / 8;
const GRAY_BYTES: usize = PIXELS / 4;

/// Area of a partial refresh, end coordinates exclusive.
/// `x0` and `x1` must be multiples of 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Window {
    /// The whole panel.
    pub const FULL: Window = Window {
        x0: 0,
        y0: 0,
        x1: WIDTH,
        y1: HEIGHT,
    };

    /// The smallest valid window around a rectangle, which may reach over the
    /// edge; `None` if nothing of it is on the panel.
    pub fn around(x: i32, y: i32, width: u32, height: u32) -> Option<Window> {
        let clip = |start: i32, len: u32, max: usize| {
            let max = max as i64;
            let end = i64::from(start) + i64::from(len);
            (
                i64::from(start).clamp(0, max) as usize,
                end.clamp(0, max) as usize,
            )
        };
        let ((x0, x1), (y0, y1)) = (clip(x, width, WIDTH), clip(y, height, HEIGHT));
        (x0 < x1 && y0 < y1).then_some(Window {
            x0: x0 / 8 * 8,
            y0,
            x1: x1.next_multiple_of(8),
            y1,
        })
    }

    /// The smallest window around both.
    pub(crate) fn union(self, other: Window) -> Window {
        Window {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub(crate) fn bytes(&self) -> Result<usize> {
        let ok = self.x0.is_multiple_of(8)
            && self.x1.is_multiple_of(8)
            && self.x0 < self.x1
            && self.x1 <= WIDTH
            && self.y0 < self.y1
            && self.y1 <= HEIGHT;
        if !ok {
            return Err(Error::BadFrame(format!("invalid window {self:?}")));
        }
        Ok((self.x1 - self.x0) / 8 * (self.y1 - self.y0))
    }
}

/* 4-gray truth table (code = level index, 2 bits per pixel, MSB first):

   level          code   plane 0x10   plane 0x13
   0 black         00        1            1
   1 dark gray     01        0            1
   2 light gray    10        1            0
   3 white         11        0            0

   So plane 0x10 is the inverted low bit and plane 0x13 the inverted high bit.
*/

/// Per input byte (4 pixels) the 4 plane bits for both planes.
const fn plane_lut(bit: u8) -> [u8; 256] {
    let mut lut = [0u8; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut nibble = 0;
        let mut px = 0;
        while px < 4 {
            let code = (byte as u8) >> (6 - 2 * px);
            nibble = (nibble << 1) | (!(code >> bit) & 1);
            px += 1;
        }
        lut[byte] = nibble;
        byte += 1;
    }
    lut
}

const PLANE_10: [u8; 256] = plane_lut(0);
const PLANE_13: [u8; 256] = plane_lut(1);

/// Split a packed 2 bit buffer into the planes for commands 0x10 and 0x13.
pub fn gray4_planes(packed: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let plane = |lut: &[u8; 256]| {
        packed
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| (lut[p[0] as usize] << 4) | lut[p[1] as usize])
            .collect()
    };
    (plane(&PLANE_10), plane(&PLANE_13))
}

fn invert(buf: &[u8]) -> Vec<u8> {
    buf.iter().map(|b| !b).collect()
}

fn check(buf: &[u8], want: usize) -> Result<()> {
    if buf.len() != want {
        return Err(Error::BadFrame(format!(
            "buffer has {} bytes, expected {want}",
            buf.len()
        )));
    }
    Ok(())
}

/// Low level driver. Mono buffers hold one bit per pixel, 1 = black, as
/// produced by [`crate::pack_mono`] (the reference's `getbuffer`).
///
/// These methods do not guard the power supply; use [`crate::Panel`] for that.
pub struct Epd7in5V2<T: Transport>(pub T);

impl<T: Transport> Epd7in5V2<T> {
    fn cmd(&mut self, command: u8, params: &[u8]) -> Result<()> {
        command_with(&mut self.0, command, params)
    }

    fn wait(&mut self) -> Result<()> {
        wait_idle(&mut self.0, Some(0x71))?;
        self.0.delay(Duration::from_millis(20));
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        self.0.power_on()?;
        reset(&mut self.0)
    }

    fn power_up(&mut self) -> Result<()> {
        self.cmd(0x04, &[])?;
        self.0.delay(Duration::from_millis(100));
        self.wait()
    }

    fn refresh(&mut self) -> Result<()> {
        self.cmd(0x12, &[])?;
        self.0.delay(Duration::from_millis(100));
        self.wait()
    }

    /// Standard full refresh mode.
    pub fn init(&mut self) -> Result<()> {
        self.start()?;
        self.cmd(0x06, &[0x17, 0x17, 0x28, 0x17])?;
        self.cmd(0x01, &[0x07, 0x07, 0x28, 0x17])?;
        self.power_up()?;
        self.cmd(0x00, &[0x1F])?;
        self.cmd(0x61, &[0x03, 0x20, 0x01, 0xE0])?;
        self.cmd(0x15, &[0x00])?;
        self.cmd(0x50, &[0x10, 0x07])?;
        self.cmd(0x60, &[0x22])
    }

    /// Faster full refresh.
    pub fn init_fast(&mut self) -> Result<()> {
        self.start()?;
        self.cmd(0x00, &[0x1F])?;
        self.cmd(0x50, &[0x10, 0x07])?;
        self.power_up()?;
        self.cmd(0x06, &[0x27, 0x27, 0x18, 0x17])?;
        self.cmd(0xE0, &[0x02])?;
        self.cmd(0xE5, &[0x5A])
    }

    /// Partial refresh mode.
    pub fn init_part(&mut self) -> Result<()> {
        self.start()?;
        self.cmd(0x00, &[0x1F])?;
        self.power_up()?;
        self.cmd(0xE0, &[0x02])?;
        self.cmd(0xE5, &[0x6E])
    }

    /// 4 gray mode (panels sold after 2023-10-24 only). Older ones run their
    /// fast waveform, which turns dark gray black and light gray white; use
    /// [`Self::init_registers`] there.
    pub fn init_4gray(&mut self) -> Result<()> {
        self.start()?;
        self.cmd(0x00, &[0x1F])?;
        self.cmd(0x50, &[0x10, 0x07])?;
        self.power_up()?;
        self.cmd(0x06, &[0x27, 0x27, 0x18, 0x17])?;
        self.cmd(0xE0, &[0x02])?;
        self.cmd(0xE5, &[0x5F])
    }

    /// Any mode with a waveform from the registers instead of the panel's
    /// memory. Follow with `display_4gray` or `refresh_window`, depending on
    /// the waveform. Not part of the reference; the order of the commands is
    /// that of the drivers named in `waveform.rs`.
    ///
    /// The planes of `display_4gray` with 0x50 = DDX 00 select the tables by
    /// (new, old): 00 white 0x21, 01 light 0x22, 10 dark 0x23, 11 black 0x24.
    pub fn init_registers(&mut self, waveform: &Waveform) -> Result<()> {
        waveform.check()?;
        self.start()?;
        // Gate 20 V, source 15 V, as in the panel's own waveforms.
        self.cmd(0x01, &[0x07, 0x17, 0x3F, 0x3F, 0x07])?;
        self.cmd(0x30, &[waveform.rate])?;
        self.cmd(0x82, &[waveform.vcom_dc])?;
        self.cmd(0x06, &[0x27, 0x27, 0x28, 0x17])?;
        self.power_up()?;
        self.cmd(0x00, &[0x3F])?;
        self.cmd(0x61, &[0x03, 0x20, 0x01, 0xE0])?;
        self.cmd(0x15, &[0x00])?;
        // Border floating: its table would be one of the grays.
        self.cmd(0x50, &[0x90, 0x07])?;
        self.cmd(0xE3, &[0x88])?;
        self.cmd(0x52, &[0x00])?;
        for (command, lut) in (0x20..).zip(&waveform.tables) {
            self.cmd(command, &[])?;
            self.0.data(&lut.0)?;
        }
        self.cmd(0x25, &[])?;
        self.0.data(&[0; 42])
    }

    /// Show a mono buffer (after `init` or `init_fast`).
    pub fn display(&mut self, buf: &[u8]) -> Result<()> {
        check(buf, MONO_BYTES)?;
        self.cmd(0x10, &[])?;
        self.0.data(&invert(buf))?;
        self.cmd(0x13, &[])?;
        self.0.data(buf)?;
        self.refresh()
    }

    /// Fill the panel with white (after `init`).
    pub fn clear(&mut self) -> Result<()> {
        self.cmd(0x10, &[])?;
        self.0.data(&vec![0xFF; MONO_BYTES])?;
        self.cmd(0x13, &[])?;
        self.0.data(&vec![0x00; MONO_BYTES])?;
        self.refresh()
    }

    /// Partial refresh of `window` (after `init_part`), as in the reference.
    /// `buf` holds only the window, row by row.
    ///
    /// Needs the "old image" memory of a refresh since the last power-up; use
    /// [`Self::refresh_window`] otherwise.
    pub fn display_partial(&mut self, buf: &[u8], window: Window) -> Result<()> {
        check(buf, window.bytes()?)?;
        self.partial_data_format()?;
        self.partial_window(window)?;
        // The reference always transfers a full frame, padded with 0xFF.
        let mut data = invert(buf);
        data.resize(MONO_BYTES, 0xFF);
        self.cmd(0x13, &[])?;
        self.0.data(&data)?;
        self.refresh()
    }

    /// Partial refresh of `window` (after `init_part`) that does not depend on
    /// the controller's memory: `old` is what the panel shows, `new` what it
    /// shall show, both as full mono frames. Only `window` is refreshed.
    ///
    /// Polarity: `init_part` selects black/white mode with old and new data
    /// (0x00 = 0x1F). Register 0x50 = 0xA9 has the polarity bits DDX = 01, for
    /// which the controller takes 1 as white in both memories: (new, old) =
    /// 00 stays black, 01 turns black, 10 turns white, 11 stays white. This
    /// is why the reference inverts its 1 = black buffer here, but not in
    /// `display`, where 0x50 = 0x10 means DDX = 00 and 1 is black. There the
    /// reference writes the inverted image as old data, which is exactly the
    /// old data a following partial refresh expects.
    pub fn refresh_window(&mut self, old: &[u8], new: &[u8], window: Window) -> Result<()> {
        window.bytes()?;
        check(old, MONO_BYTES)?;
        check(new, MONO_BYTES)?;
        self.partial_data_format()?;
        // Both memories are written completely, because their content is
        // undefined after power-up.
        self.cmd(0x10, &[])?;
        self.0.data(&invert(old))?;
        self.cmd(0x13, &[])?;
        self.0.data(&invert(new))?;
        self.partial_window(window)?;
        self.refresh()?;
        // Partial out, or the next data would only reach this window.
        self.cmd(0x92, &[])
    }

    /// Write both memories completely (after `init_part` or `init_registers`)
    /// and switch the high voltages off, ready for [`Self::load_tick`].
    /// Buffers: 1 = black.
    pub(crate) fn begin_ticks(&mut self, shown: &[u8]) -> Result<()> {
        check(shown, MONO_BYTES)?;
        self.partial_data_format()?;
        let white = invert(shown);
        self.cmd(0x10, &[])?;
        self.0.data(&white)?;
        self.cmd(0x13, &[])?;
        self.0.data(&white)?;
        self.voltages_off()
    }

    /// Transfer old and new content of `window` only, 1 = black.
    pub(crate) fn load_tick(&mut self, old: &[u8], new: &[u8], window: Window) -> Result<()> {
        let n = window.bytes()?;
        check(old, n)?;
        check(new, n)?;
        self.partial_window(window)?;
        self.cmd(0x10, &[])?;
        self.0.data(&invert(old))?;
        self.cmd(0x13, &[])?;
        self.0.data(&invert(new))
    }

    /// High voltages on. Unlike `power_up` without the fixed 100 ms.
    pub(crate) fn voltages_on(&mut self) -> Result<()> {
        self.cmd(0x04, &[])?;
        self.wait_quick()
    }

    /// Refresh the loaded window.
    pub(crate) fn drive_tick(&mut self) -> Result<()> {
        self.cmd(0x12, &[])?;
        self.wait_quick()
    }

    /// High voltages off. The controller keeps registers and memory
    /// (UC8179 datasheet, R02H), so the next tick needs no new initialisation.
    pub(crate) fn voltages_off(&mut self) -> Result<()> {
        self.cmd(0x92, &[])?;
        self.cmd(0x02, &[])?;
        self.wait_quick()
    }

    /// BUSY falls a little after the command (0.2 ms in the reference).
    fn wait_quick(&mut self) -> Result<()> {
        self.0.delay(Duration::from_millis(5));
        wait_idle(&mut self.0, Some(0x71))
    }

    /// Border floating, new data copied to old after the refresh, 1 = white.
    fn partial_data_format(&mut self) -> Result<()> {
        self.cmd(0x50, &[0xA9, 0x07])
    }

    fn partial_window(&mut self, window: Window) -> Result<()> {
        self.cmd(0x91, &[])?;
        let [xs, xe, ys, ye] =
            [window.x0, window.x1 - 1, window.y0, window.y1 - 1].map(|v| (v as u16).to_be_bytes());
        self.cmd(
            0x90,
            &[xs[0], xs[1], xe[0], xe[1], ys[0], ys[1], ye[0], ye[1], 0x01],
        )
    }

    /// Show a packed 2 bit buffer (after `init_4gray`), see [`crate::pack_gray4`].
    pub fn display_4gray(&mut self, buf: &[u8]) -> Result<()> {
        check(buf, GRAY_BYTES)?;
        let (p10, p13) = gray4_planes(buf);
        self.cmd(0x10, &[])?;
        self.0.data(&p10)?;
        self.cmd(0x13, &[])?;
        self.0.data(&p13)?;
        self.refresh()
    }

    /// Deep sleep, then cut the power.
    pub fn sleep(&mut self) -> Result<()> {
        self.cmd(0x50, &[0xF7])?;
        self.cmd(0x02, &[])?;
        self.wait()?;
        self.cmd(0x07, &[0xA5])?;
        self.0.delay(Duration::from_millis(2000));
        self.0.power_off()
    }
}
