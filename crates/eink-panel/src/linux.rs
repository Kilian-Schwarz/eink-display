//! spidev and GPIO character device (ABI v2) access via plain ioctls.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::thread;
use std::time::{Duration, Instant};

use crate::{Error, Result, Transport, SPI_MODE, SPI_SPEED_HZ};

// BCM numbers as in epdconfig.py. CS (GPIO 8) is driven by the SPI controller.
const RST: u32 = 17;
const DC: u32 = 25;
const PWR: u32 = 18;
const BUSY: u32 = 24;
/// Data in and out share the MOSI line (SPI_3WIRE).
const SPI_MODE_READ: u8 = SPI_MODE | 0x10;
/// The controller needs at least 150 ns per bit when read.
const SPI_READ_HZ: u32 = 1_000_000;
const SPI_DEVICE: &str = "/dev/spidev0.0";

const fn ioc(dir: u32, kind: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((kind as u32) << 8) | nr as u32
}
const WRITE: u32 = 1;
const READ: u32 = 2;

const SPI_WR_MODE: u32 = ioc(WRITE, b'k', 1, 1);
const SPI_WR_MAX_SPEED: u32 = ioc(WRITE, b'k', 4, 4);

#[repr(C)]
struct ChipInfo {
    name: [u8; 32],
    label: [u8; 32],
    lines: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Attribute {
    id: u32,
    padding: u32,
    value: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ConfigAttribute {
    attr: Attribute,
    mask: u64,
}

#[repr(C)]
struct LineConfig {
    flags: u64,
    num_attrs: u32,
    padding: [u32; 5],
    attrs: [ConfigAttribute; 10],
}

#[repr(C)]
struct LineRequest {
    offsets: [u32; 64],
    consumer: [u8; 32],
    config: LineConfig,
    num_lines: u32,
    event_buffer_size: u32,
    padding: [u32; 5],
    fd: i32,
}

#[repr(C)]
struct LineValues {
    bits: u64,
    mask: u64,
}

const _: () = assert!(std::mem::size_of::<ChipInfo>() == 68);
const _: () = assert!(std::mem::size_of::<LineRequest>() == 592);

const GET_CHIPINFO: u32 = ioc(READ, 0xB4, 0x01, std::mem::size_of::<ChipInfo>());
const GET_LINE: u32 = ioc(READ | WRITE, 0xB4, 0x07, std::mem::size_of::<LineRequest>());
const GET_VALUES: u32 = ioc(READ | WRITE, 0xB4, 0x0E, std::mem::size_of::<LineValues>());
const SET_VALUES: u32 = ioc(READ | WRITE, 0xB4, 0x0F, std::mem::size_of::<LineValues>());

const FLAG_INPUT: u64 = 1 << 2;
const FLAG_OUTPUT: u64 = 1 << 3;
const FLAG_PULL_DOWN: u64 = 1 << 9;

fn io_error(what: impl Into<String>) -> Error {
    Error::Io(what.into(), io::Error::last_os_error())
}

/// # Safety
/// `arg` must be the type the kernel expects for `request`.
unsafe fn ioctl<A>(file: &File, request: u32, arg: &mut A, what: &str) -> Result<()> {
    // The request type differs between libcs, hence the cast.
    if unsafe { libc::ioctl(file.as_raw_fd(), request as _, arg as *mut A) } < 0 {
        return Err(io_error(what));
    }
    Ok(())
}

fn open_rw(path: &str) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| Error::Io(format!("open {path}"), e))
}

fn configure(spi: &File, mut mode: u8, mut speed: u32) -> Result<()> {
    // SAFETY: these requests take a u8 and a u32.
    unsafe {
        ioctl(spi, SPI_WR_MODE, &mut mode, "set SPI mode")?;
        ioctl(spi, SPI_WR_MAX_SPEED, &mut speed, "set SPI speed")
    }
}

/// Find the chip of the SoC pin controller by label; numbering varies between
/// boards and kernels.
fn find_gpio_chip() -> Result<File> {
    const LABELS: [&str; 3] = ["pinctrl-bcm2835", "pinctrl-bcm2711", "pinctrl-rp1"];
    let mut denied = None;
    for n in 0..32 {
        let path = format!("/dev/gpiochip{n}");
        let file = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(f) => f,
            Err(e) => {
                if e.kind() == io::ErrorKind::PermissionDenied {
                    denied = Some(Error::Io(format!("open {path}"), e));
                }
                continue;
            }
        };
        // SAFETY: all-zero is a valid ChipInfo.
        let mut info: ChipInfo = unsafe { std::mem::zeroed() };
        // SAFETY: GET_CHIPINFO fills a gpiochip_info.
        if unsafe { ioctl(&file, GET_CHIPINFO, &mut info, "GPIO chip info") }.is_err() {
            continue;
        }
        let label = info.label.split(|&b| b == 0).next().unwrap_or_default();
        if LABELS.iter().any(|l| l.as_bytes() == label) {
            return Ok(file);
        }
    }
    Err(denied.unwrap_or(Error::NoGpioChip))
}

const BUSY_LINE: Duration = Duration::from_secs(3);

/// One requested GPIO line.
struct Line(File);

impl Line {
    /// Outputs start low.
    fn request(chip: &File, offset: u32, flags: u64) -> Result<Line> {
        // SAFETY: all-zero is a valid gpio_v2_line_request.
        let mut req: LineRequest = unsafe { std::mem::zeroed() };
        req.offsets[0] = offset;
        req.num_lines = 1;
        req.consumer[..10].copy_from_slice(b"eink-panel");
        req.config.flags = flags;
        // A process being started at this moment (nmcli) briefly holds a copy of
        // the line we just gave back. Seen once at boot: the display was gone until the next start.
        let end = Instant::now() + BUSY_LINE;
        loop {
            // SAFETY: GET_LINE takes a gpio_v2_line_request.
            match unsafe { ioctl(chip, GET_LINE, &mut req, &format!("request GPIO {offset}")) } {
                Err(Error::Io(_, e)) if e.raw_os_error() == Some(libc::EBUSY) && Instant::now() < end => thread::sleep(Duration::from_millis(50)),
                r => break r?,
            }
        }
        // SAFETY: on success the kernel returns a new descriptor we now own.
        Ok(Line(unsafe { File::from_raw_fd(req.fd) }))
    }

    fn set(&self, high: bool) -> Result<()> {
        let mut v = LineValues {
            bits: u64::from(high),
            mask: 1,
        };
        // SAFETY: SET_VALUES takes a gpio_v2_line_values.
        unsafe { ioctl(&self.0, SET_VALUES, &mut v, "set GPIO") }
    }

    fn get(&self) -> Result<bool> {
        let mut v = LineValues { bits: 0, mask: 1 };
        // SAFETY: GET_VALUES takes a gpio_v2_line_values.
        unsafe { ioctl(&self.0, GET_VALUES, &mut v, "read GPIO")? };
        Ok(v.bits & 1 != 0)
    }
}

/// The real hardware: `/dev/spidev0.0` and four GPIO lines.
pub struct LinuxTransport {
    rst: Line,
    dc: Line,
    pwr: Line,
    busy: Line,
    spi: Option<File>,
    chunk: usize,
}

impl LinuxTransport {
    /// Claim the lines; all outputs are driven low, so the panel is off.
    pub fn open() -> Result<Self> {
        let chip = find_gpio_chip()?;
        let chunk = std::fs::read_to_string("/sys/module/spidev/parameters/bufsiz")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .filter(|&n| n > 0)
            .unwrap_or(4096);
        Ok(LinuxTransport {
            pwr: Line::request(&chip, PWR, FLAG_OUTPUT)?,
            rst: Line::request(&chip, RST, FLAG_OUTPUT)?,
            dc: Line::request(&chip, DC, FLAG_OUTPUT)?,
            busy: Line::request(&chip, BUSY, FLAG_INPUT | FLAG_PULL_DOWN)?,
            spi: None,
            chunk,
        })
    }

    fn spi(&mut self) -> Result<&mut File> {
        self.spi.as_mut().ok_or_else(|| {
            Error::Io(
                "SPI access".into(),
                io::Error::new(io::ErrorKind::NotConnected, "panel is powered off"),
            )
        })
    }

    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        let size = self.chunk;
        let spi = self.spi()?;
        for chunk in bytes.chunks(size) {
            spi.write_all(chunk)
                .map_err(|e| Error::Io("SPI write".into(), e))?;
        }
        Ok(())
    }
}

impl Transport for LinuxTransport {
    fn power_on(&mut self) -> Result<()> {
        self.pwr.set(true)?;
        let spi = open_rw(SPI_DEVICE)?;
        configure(&spi, SPI_MODE, SPI_SPEED_HZ)?;
        self.spi = Some(spi);
        Ok(())
    }

    fn power_off(&mut self) -> Result<()> {
        self.spi = None;
        // Try all three, even if one fails.
        let rst = self.rst.set(false);
        let dc = self.dc.set(false);
        let pwr = self.pwr.set(false);
        rst.and(dc).and(pwr)
    }

    fn set_rst(&mut self, high: bool) -> Result<()> {
        self.rst.set(high)
    }

    fn command(&mut self, command: u8) -> Result<()> {
        self.dc.set(false)?;
        self.write(&[command])
    }

    fn data(&mut self, data: &[u8]) -> Result<()> {
        self.dc.set(true)?;
        self.write(data)
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<()> {
        self.dc.set(true)?;
        // The answer starts anew with every chip select, so it has to fit
        // into one transfer.
        if buf.len() > self.chunk {
            return Err(Error::Io(
                "SPI read".into(),
                io::Error::new(io::ErrorKind::InvalidInput, "longer than spidev bufsiz"),
            ));
        }
        let spi = self.spi()?;
        configure(spi, SPI_MODE_READ, SPI_READ_HZ)?;
        let result = spi
            .read_exact(buf)
            .map_err(|e| Error::Io("SPI read".into(), e));
        // Also after an error, or the next command would be lost.
        configure(spi, SPI_MODE, SPI_SPEED_HZ)?;
        result
    }

    fn is_idle(&mut self) -> Result<bool> {
        self.busy.get()
    }

    fn delay(&mut self, duration: Duration) {
        thread::sleep(duration);
    }
}

impl Drop for LinuxTransport {
    fn drop(&mut self) {
        let _ = self.power_off();
    }
}
