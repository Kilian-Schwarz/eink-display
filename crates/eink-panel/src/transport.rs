//! Hardware abstraction and the recording stand-in.

use std::time::Duration;

use crate::{Error, Result, BUSY_POLL_INTERVAL, BUSY_TIMEOUT, SPI_MODE, SPI_SPEED_HZ};

/// The few things a panel driver needs from the hardware.
pub trait Transport {
    /// Switch the panel supply on (PWR high), then open SPI.
    fn power_on(&mut self) -> Result<()>;
    /// Close SPI and drive RST, DC and PWR low. Must be safe to call twice.
    fn power_off(&mut self) -> Result<()>;
    /// Set the reset line.
    fn set_rst(&mut self, high: bool) -> Result<()>;
    /// Send one command byte (DC low).
    fn command(&mut self, command: u8) -> Result<()>;
    /// Send data bytes (DC high).
    fn data(&mut self, data: &[u8]) -> Result<()>;
    /// Read the answer to the last command (DC high). The controller answers on
    /// the line it also receives on (3-wire read), which not every adapter
    /// allows.
    fn read(&mut self, buf: &mut [u8]) -> Result<()>;
    /// Read BUSY; `true` means idle (line high).
    fn is_idle(&mut self) -> Result<bool>;
    /// Sleep.
    fn delay(&mut self, duration: Duration);
}

impl<T: Transport + ?Sized> Transport for &mut T {
    fn power_on(&mut self) -> Result<()> {
        (**self).power_on()
    }
    fn power_off(&mut self) -> Result<()> {
        (**self).power_off()
    }
    fn set_rst(&mut self, high: bool) -> Result<()> {
        (**self).set_rst(high)
    }
    fn command(&mut self, command: u8) -> Result<()> {
        (**self).command(command)
    }
    fn data(&mut self, data: &[u8]) -> Result<()> {
        (**self).data(data)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<()> {
        (**self).read(buf)
    }
    fn is_idle(&mut self) -> Result<bool> {
        (**self).is_idle()
    }
    fn delay(&mut self, duration: Duration) {
        (**self).delay(duration)
    }
}

/// Send parameter bytes one transfer each, like the reference's `send_data`.
pub(crate) fn command_with<T: Transport>(t: &mut T, command: u8, params: &[u8]) -> Result<()> {
    t.command(command)?;
    params.iter().try_for_each(|p| t.data(&[*p]))
}

pub(crate) fn reset<T: Transport>(t: &mut T) -> Result<()> {
    t.set_rst(true)?;
    t.delay(Duration::from_millis(20));
    t.set_rst(false)?;
    t.delay(Duration::from_millis(2));
    t.set_rst(true)?;
    t.delay(Duration::from_millis(20));
    Ok(())
}

/// Poll until idle. `poll_command` is sent before every look (7.5" needs 0x71).
pub(crate) fn wait_idle<T: Transport>(t: &mut T, poll_command: Option<u8>) -> Result<()> {
    let mut waited = Duration::ZERO;
    loop {
        if let Some(c) = poll_command {
            t.command(c)?;
        }
        if t.is_idle()? {
            return Ok(());
        }
        if waited >= BUSY_TIMEOUT {
            return Err(Error::BusyTimeout);
        }
        t.delay(BUSY_POLL_INTERVAL);
        waited += BUSY_POLL_INTERVAL;
    }
}

/// Transport that records what would be sent, one text line per event.
/// Consecutive data transfers are merged. Nothing sleeps.
#[derive(Debug, Default)]
pub struct Recorder {
    events: Vec<Event>,
    /// Number of upcoming BUSY reads that report "busy".
    pub busy_reads: usize,
    /// Answers for the next reads; missing bytes are read as 0.
    pub answers: std::collections::VecDeque<Vec<u8>>,
    /// Whether the panel is currently powered.
    pub powered: bool,
}

#[derive(Debug)]
enum Event {
    Line(String),
    Data(Vec<u8>),
}

impl Recorder {
    fn push(&mut self, line: impl Into<String>) {
        self.events.push(Event::Line(line.into()));
    }

    /// Full log; data is written as hex.
    pub fn lines(&self) -> Vec<String> {
        self.render(usize::MAX)
    }

    /// Log with data blocks longer than `max` bytes shortened.
    pub fn summary(&self, max: usize) -> Vec<String> {
        self.render(max)
    }

    fn render(&self, max: usize) -> Vec<String> {
        let hex = |d: &[u8]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        self.events
            .iter()
            .map(|e| match e {
                Event::Line(l) => l.clone(),
                Event::Data(d) if d.len() <= max => format!("data {}", hex(d)),
                Event::Data(d) => format!("data {}... ({} bytes)", hex(&d[..max]), d.len()),
            })
            .collect()
    }

    /// Forget everything recorded so far.
    pub fn clear_log(&mut self) {
        self.events.clear();
    }
}

impl Transport for Recorder {
    fn power_on(&mut self) -> Result<()> {
        self.powered = true;
        self.push("pwr 1");
        self.push("spi_open 0 0");
        self.push(format!("spi_speed {SPI_SPEED_HZ}"));
        self.push(format!("spi_mode {SPI_MODE}"));
        Ok(())
    }
    fn power_off(&mut self) -> Result<()> {
        self.powered = false;
        for line in ["spi_close", "rst 0", "dc 0", "pwr 0"] {
            self.push(line);
        }
        Ok(())
    }
    fn set_rst(&mut self, high: bool) -> Result<()> {
        self.push(format!("rst {}", u8::from(high)));
        Ok(())
    }
    fn command(&mut self, command: u8) -> Result<()> {
        self.push(format!("cmd {command:02x}"));
        Ok(())
    }
    fn data(&mut self, data: &[u8]) -> Result<()> {
        match self.events.last_mut() {
            Some(Event::Data(d)) => d.extend_from_slice(data),
            _ => self.events.push(Event::Data(data.to_vec())),
        }
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<()> {
        self.push(format!("read {}", buf.len()));
        buf.fill(0);
        for (to, from) in buf
            .iter_mut()
            .zip(self.answers.pop_front().unwrap_or_default())
        {
            *to = from;
        }
        Ok(())
    }
    fn is_idle(&mut self) -> Result<bool> {
        self.push("busy");
        if self.busy_reads > 0 {
            self.busy_reads -= 1;
            return Ok(false);
        }
        Ok(true)
    }
    fn delay(&mut self, duration: Duration) {
        self.push(format!("delay {}", duration.as_millis()));
    }
}
