//! Port of `epd7in3e.py`.

use std::time::Duration;

use crate::transport::{command_with, reset, wait_idle};
use crate::{Error, Result, Transport, PIXELS};

const BYTES: usize = PIXELS / 2;

/// Low level driver. Buffers hold 4 bits per pixel as produced by
/// [`crate::pack_color6`].
///
/// These methods do not guard the power supply; use [`crate::Panel`] for that.
pub struct Epd7in3e<T: Transport>(pub T);

impl<T: Transport> Epd7in3e<T> {
    fn cmd(&mut self, command: u8, params: &[u8]) -> Result<()> {
        command_with(&mut self.0, command, params)
    }

    fn wait(&mut self) -> Result<()> {
        wait_idle(&mut self.0, None)
    }

    pub fn init(&mut self) -> Result<()> {
        self.0.power_on()?;
        reset(&mut self.0)?;
        self.wait()?;
        self.0.delay(Duration::from_millis(30));

        self.cmd(0xAA, &[0x49, 0x55, 0x20, 0x08, 0x09, 0x18])?;
        self.cmd(0x01, &[0x3F])?;
        self.cmd(0x00, &[0x5F, 0x69])?;
        self.cmd(0x03, &[0x00, 0x54, 0x00, 0x44])?;
        self.cmd(0x05, &[0x40, 0x1F, 0x1F, 0x2C])?;
        self.cmd(0x06, &[0x6F, 0x1F, 0x17, 0x49])?;
        self.cmd(0x08, &[0x6F, 0x1F, 0x1F, 0x22])?;
        self.cmd(0x30, &[0x03])?;
        self.cmd(0x50, &[0x3F])?;
        self.cmd(0x60, &[0x02, 0x00])?;
        self.cmd(0x61, &[0x03, 0x20, 0x01, 0xE0])?;
        self.cmd(0x84, &[0x01])?;
        self.cmd(0xE3, &[0x2F])?;
        self.cmd(0x04, &[])?;
        self.wait()
    }

    fn turn_on_display(&mut self) -> Result<()> {
        self.cmd(0x04, &[])?;
        self.wait()?;
        self.cmd(0x12, &[0x00])?;
        self.wait()?;
        self.cmd(0x02, &[0x00])?;
        self.wait()
    }

    pub fn display(&mut self, buf: &[u8]) -> Result<()> {
        if buf.len() != BYTES {
            return Err(Error::BadFrame(format!(
                "buffer has {} bytes, expected {BYTES}",
                buf.len()
            )));
        }
        self.cmd(0x10, &[])?;
        self.0.data(buf)?;
        self.turn_on_display()
    }

    /// Fill the panel with white.
    pub fn clear(&mut self) -> Result<()> {
        self.display(&vec![0x11; BYTES])
    }

    /// Deep sleep, then cut the power.
    pub fn sleep(&mut self) -> Result<()> {
        self.cmd(0x07, &[0xA5])?;
        self.0.delay(Duration::from_millis(2000));
        self.0.power_off()
    }
}
