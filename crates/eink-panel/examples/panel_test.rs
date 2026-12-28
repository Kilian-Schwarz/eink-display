//! Device check for the panel.
//!
//! panel_test [--dry-run] [--model 7in5|7in3e] <job>
//!
//! gray4-bars, mono-bars, image <file.pgm> [--mono], clear: one full refresh
//! indices <file.bin>   one byte per pixel, 0 to 5: black, white, yellow, red, blue, green (7in3e)
//! fast                 one shortened full refresh (7in5)
//! partial-clock        one full refresh, then a clock and test fields (7in5)
//! gray4-then-partial   the same clock on a 4 gray image (7in5)
//! gray-clock           the same, 6 partial refreshes at most, half a minute to
//!                      look at it, then a full refresh again
//!   --partial <1|2|3>  waveform of the partial refreshes over gray, 1 by default
//!   --steps <n>        number of partial refreshes, 5 by default
//!   --pause <s>        seconds between them, 5 by default
//! --source <auto|memory|registers>   where 4 gray and partial waveforms come
//!                      from; auto by default, see `Source`
//! --gray <factory|demo>  register waveform for 4 gray
//! --vcom <hex>         its VCOM setting, 12 to 30, 30 by default
//! --slow               its frame rate 20 Hz instead of 50 Hz
//! waveforms            print the register waveforms, no hardware
//! detect [dump.txt]    find out which panel is connected; no refresh, no
//!                      driver is assumed; optionally save all raw answers
//! sensor [dump.bin]    read temperature, revision and waveform memory; no
//!                      refresh; optionally save the memory (7in5)

use std::error::Error;
use std::process::ExitCode;
use std::time::Duration;

use eink_panel::{
    detect, read_controller, ControllerInfo, Mode, Model, Options, Panel, Recorder, Source,
    Transport, Trigger, Verdict, Waveform, Window, GRAY4_DEMO, GRAY4_FACTORY, HEIGHT, OVER_GRAY, PARTIAL_OVER_GRAY,
    PIXELS, WIDTH,
};

const USAGE: &str = "usage: panel_test [--dry-run] [--model 7in5|7in3e] [--mono] \
                     [--steps <n>] [--pause <s>] gray4-bars | mono-bars | image <file.pgm> | indices <file.bin> | \
                     clear | fast | partial-clock | gray4-then-partial | gray-clock | sensor [dump.bin] | \
                     detect [dump.txt] | waveforms; options --source --gray --partial --vcom --slow: see the source file";

enum Job {
    Frame(Mode, Vec<u8>),
    Clear,
    Fast(Vec<u8>),
    /// Full refresh, then the clock in `CLOCK` several times.
    Clock {
        mode: Mode,
        base: Vec<u8>,
        steps: u32,
        pause: Duration,
        /// Look at it, then one more full refresh.
        close: bool,
    },
    Sensor(Option<String>),
    Detect(Option<String>),
}

/// Area of the test clock: digits on the left, two test fields on the right.
const CLOCK: Window = Window {
    x0: 120,
    y0: 140,
    x1: 680,
    y1: 260,
};
const FIELD: usize = 100;

/// 5x7 glyphs, one row per byte, bit 4 = left column.
fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        ':' => [0, 4, 4, 0, 4, 4, 0],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        _ => [0; 7],
    }
}

fn text(img: &mut [u8], x: usize, y: usize, scale: usize, level: u8, s: &str) {
    for (i, c) in s.chars().enumerate() {
        for (row, bits) in glyph(c).iter().enumerate() {
            for col in 0..5 {
                if bits & (16 >> col) != 0 {
                    for dy in 0..scale {
                        let start = (y + row * scale + dy) * WIDTH + x + (i * 6 + col) * scale;
                        img[start..start + scale].fill(level);
                    }
                }
            }
        }
    }
}

/// Ordered dithering of `value` (0..=1) to `levels` steps.
fn bayer(x: usize, y: usize, value: f32, levels: u8) -> u8 {
    const M: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    let threshold = (f32::from(M[(y % 4) * 4 + x % 4]) + 0.5) / 16.0;
    (value * f32::from(levels - 1) + threshold)
        .floor()
        .min(f32::from(levels - 1)) as u8
}

/// Four labelled bars on top, a black-to-white ramp below.
fn gray4_bars() -> Vec<u8> {
    const NAMES: [&str; 4] = ["0 SCHWARZ", "1 DUNKEL", "2 HELL", "3 WEISS"];
    let mut img = vec![3; PIXELS];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            img[y * WIDTH + x] = if y < 360 {
                (x / 200) as u8
            } else {
                bayer(x, y, x as f32 / (WIDTH - 1) as f32, 4)
            };
        }
    }
    for (i, name) in NAMES.iter().enumerate() {
        let level = if i < 2 { 3 } else { 0 };
        text(&mut img, i * 200 + 20, 30, 3, level, name);
    }
    img
}

/// Black, 75 %, 50 %, 25 % and white bars plus a dithered ramp.
fn mono_bars() -> Vec<u8> {
    let mut img = vec![1; PIXELS];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let value = if y < 360 {
                (x / 160) as f32 / 4.0
            } else {
                x as f32 / (WIDTH - 1) as f32
            };
            img[y * WIDTH + x] = bayer(x, y, value, 2);
        }
    }
    img
}

/// `img` with the clock at `step` in the window `CLOCK`. The left test field is
/// black at even steps and white at odd ones, the right one the other way
/// round; both have a frame, so that a white field can be seen.
fn with_clock(mut img: Vec<u8>, step: u32, mode: Mode) -> Vec<u8> {
    let white = mode.levels() - 1;
    for y in CLOCK.y0..CLOCK.y1 {
        img[y * WIDTH + CLOCK.x0..y * WIDTH + CLOCK.x1].fill(white);
    }
    let time = format!("12:{:02}", 34 + step % 26);
    text(&mut img, CLOCK.x0 + 10, CLOCK.y0 + 22, 11, 0, &time);
    for (i, x0) in [CLOCK.x1 - 2 * FIELD - 10, CLOCK.x1 - FIELD]
        .into_iter()
        .enumerate()
    {
        let level = if (step as usize + i).is_multiple_of(2) {
            0
        } else {
            white
        };
        for y in 0..FIELD {
            for x in 0..FIELD {
                let edge = x.min(y).min(FIELD - 1 - x.max(y)) < 3;
                img[(CLOCK.y0 + 10 + y) * WIDTH + x0 + x] = if edge { 0 } else { level };
            }
        }
    }
    img
}

/// Next whitespace separated header token, skipping `#` comments.
fn token<'a>(data: &'a [u8], pos: &mut usize) -> Option<&'a str> {
    loop {
        while data.get(*pos)?.is_ascii_whitespace() {
            *pos += 1;
        }
        if data[*pos] != b'#' {
            break;
        }
        while *data.get(*pos)? != b'\n' {
            *pos += 1;
        }
    }
    let start = *pos;
    while data.get(*pos).is_some_and(|b| !b.is_ascii_whitespace()) {
        *pos += 1;
    }
    std::str::from_utf8(&data[start..*pos]).ok()
}

/// Read an 800x480 8 bit PGM (P2 or P5) as values 0..=1.
fn read_pgm(path: &str) -> Result<Vec<f32>, Box<dyn Error>> {
    let data = std::fs::read(path)?;
    let mut pos = 0;
    let mut next = || token(&data, &mut pos).ok_or("truncated PGM");
    let magic = next()?;
    let width: usize = next()?.parse()?;
    let height: usize = next()?.parse()?;
    let max: u16 = next()?.parse()?;
    if (width, height) != (WIDTH, HEIGHT) || max == 0 || max > 255 {
        return Err(format!("need an 8 bit PGM of {WIDTH}x{HEIGHT}").into());
    }
    let values: Vec<u8> = match magic {
        "P5" => data
            .get(pos + 1..pos + 1 + PIXELS)
            .ok_or("truncated PGM")?
            .to_vec(),
        "P2" => (0..PIXELS)
            .map(|_| Ok::<u8, Box<dyn Error>>(next()?.parse()?))
            .collect::<Result<_, _>>()?,
        _ => return Err("not a PGM file".into()),
    };
    Ok(values
        .iter()
        .map(|&v| (f32::from(v) / f32::from(max)).min(1.0))
        .collect())
}

/// Floyd-Steinberg, good enough for a device check.
fn dither(mut v: Vec<f32>, levels: u8) -> Vec<u8> {
    let steps = f32::from(levels - 1);
    let mut out = vec![0; PIXELS];
    for i in 0..PIXELS {
        let level = (v[i] * steps).round().clamp(0.0, steps);
        out[i] = level as u8;
        let err = v[i] - level / steps;
        let x = i % WIDTH;
        for (dx, dy, w) in [(1isize, 0, 7.0), (-1, 1, 3.0), (0, 1, 5.0), (1, 1, 1.0)] {
            let nx = x as isize + dx;
            let j = i as isize + dy * WIDTH as isize + dx;
            if (0..WIDTH as isize).contains(&nx) && (j as usize) < PIXELS {
                v[j as usize] += err * w / 16.0;
            }
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Setup {
    source: Source,
    gray: Waveform,
    partial: Waveform,
}

fn run<T: Transport>(panel: &mut Panel<T>, setup: Setup, job: Job) -> eink_panel::Result<()> {
    panel.set_source(setup.source);
    panel.set_gray_waveform(setup.gray);
    panel.set_over_gray_waveform(setup.partial);
    let start = std::time::Instant::now();
    run_job(panel, job)?;
    eprintln!("done in {:.1} s", start.elapsed().as_secs_f32());
    Ok(())
}

fn run_job<T: Transport>(panel: &mut Panel<T>, job: Job) -> eink_panel::Result<()> {
    let options = Options {
        partial: false,
        trigger: Trigger::Manual,
    };
    match job {
        Job::Frame(mode, pixels) => panel.show(mode, &pixels, options).map(|_| ()),
        Job::Clear => panel.clear(Trigger::Manual),
        Job::Fast(pixels) => panel.show_fast(&pixels, Trigger::Manual).map(|_| ()),
        Job::Clock {
            mode,
            base,
            steps,
            pause,
            close,
        } => {
            panel.show(mode, &with_clock(base.clone(), 0, mode), options)?;
            // Asked for on the command line, so the limit is up to the user.
            panel.set_max_partials(steps);
            panel.set_partial_over_gray(true);
            for step in 1..=steps {
                panel.transport_mut().delay(pause);
                let start = std::time::Instant::now();
                let frame = with_clock(base.clone(), step, mode);
                panel.show_windows(mode, &frame, &[CLOCK])?;
                let left = if step % 2 == 0 { "black" } else { "white" };
                eprintln!(
                    "step {step}: 12:{:02}, left field {left}, {:.1} s including sleep",
                    34 + step % 26,
                    start.elapsed().as_secs_f32()
                );
            }
            if close {
                eprintln!("look at black, white and the gray around the clock, 30 s");
                panel.transport_mut().delay(Duration::from_secs(30));
                panel.show(mode, &with_clock(base, steps, mode), options)?;
            }
            Ok(())
        }
        Job::Detect(dump) => run_detect(panel.transport_mut(), dump),
        Job::Sensor(dump) => {
            let info = read_controller(panel.transport_mut())?;
            report(&info);
            if let Some(path) = dump {
                std::fs::write(&path, &info.otp)
                    .map_err(|e| eink_panel::Error::Io(format!("write {path}"), e))?;
            }
            Ok(())
        }
    }
}

fn run_detect<T: Transport>(t: &mut T, dump: Option<String>) -> eink_panel::Result<()> {
    let (probe, found) = detect(t)?;
    let mut text = format!("verdict {:?}\n", found.verdict);
    for e in &found.evidence {
        text += &format!("evidence {e}\n");
    }
    if let Verdict::Found { model, .. } = found.verdict {
        let (w, h) = model.size();
        text += &format!("driver {}, {w}x{h}, {:?}\n", model.driver(), model.modes());
    }
    text += &format!(
        "fingerprint {}\n",
        probe.fingerprint().as_deref().unwrap_or("none")
    );
    print!("{text}");
    let raw = probe.to_string();
    // The waveform memory is long and only goes into the file.
    for line in raw.lines().filter(|l| !l.starts_with("cmda2")) {
        println!("{line}");
    }
    if let Some(path) = dump {
        std::fs::write(&path, text + &raw)
            .map_err(|e| eink_panel::Error::Io(format!("write {path}"), e))?;
        println!("saved to {path}");
    }
    Ok(())
}

/// The rows are the transitions, for 4 gray the levels.
fn print_tables(tables: &[eink_panel::Lut; 5]) {
    let names = ["VCOM", "WW white", "KW light", "WK dark", "KK black"];
    for (name, lut) in names.iter().zip(tables) {
        println!("  {name:<9} {lut}");
    }
}

fn report(info: &ControllerInfo) {
    println!("revision    {:02x?}", info.revision);
    println!("status      {:#04x}", info.status);
    if !info.plausible() {
        println!("The last revision byte is not 0c: the data line cannot be read.");
        return;
    }
    println!("temperature {} C", info.temperature);
    let Some(w) = info.waveforms() else {
        println!(
            "waveforms   not readable, starts with {:02x?}",
            &info.otp[..16]
        );
        return;
    };
    println!("bounds      {:?}", w.bounds());
    for (name, t) in [
        ("full now", info.temperature),
        ("fast", 0x5A),
        ("gray4", 0x5F),
        ("partial", 0x6E),
    ] {
        let range = w.range_at(t);
        println!("{name:<11} range {range}, VCOM {:#04x}", w.vcom_dc(range));
        print_tables(&w.tables(range));
    }
    println!("own gray4 waveform: {}", w.has_gray4());
    println!(
        "partial leaves unchanged pixels alone: {}",
        w.partial_keeps_unchanged()
    );
}

#[cfg(target_os = "linux")]
fn run_hardware(model: Model, setup: Setup, job: Job) -> Result<(), Box<dyn Error>> {
    Ok(run(&mut Panel::open(model)?, setup, job)?)
}

#[cfg(not(target_os = "linux"))]
fn run_hardware(_: Model, _: Setup, _: Job) -> Result<(), Box<dyn Error>> {
    Err("hardware access needs Linux, use --dry-run".into())
}

fn app() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (mut dry, mut mono, mut model) = (false, false, Model::Epd7in5V2);
    let (mut steps, mut pause) = (5, 5);
    let (mut source, mut gray) = (Source::Auto, GRAY4_FACTORY);
    let (mut vcom, mut slow) = (0x30, false);
    let mut partial = PARTIAL_OVER_GRAY;
    let mut words = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dry-run" => dry = true,
            "--mono" => mono = true,
            "--steps" => steps = args.next().ok_or(USAGE)?.parse()?,
            "--pause" => pause = args.next().ok_or(USAGE)?.parse()?,
            "--source" => {
                source = match args.next().as_deref() {
                    Some("auto") => Source::Auto,
                    Some("memory") => Source::Memory,
                    Some("registers") => Source::Registers,
                    _ => return Err(USAGE.into()),
                }
            }
            "--gray" => {
                gray = match args.next().as_deref() {
                    Some("factory") => GRAY4_FACTORY,
                    Some("demo") => GRAY4_DEMO,
                    _ => return Err(USAGE.into()),
                }
            }
            "--partial" => {
                partial = match args.next().as_deref() {
                    Some("1") => OVER_GRAY[0],
                    Some("2") => OVER_GRAY[1],
                    Some("3") => OVER_GRAY[2],
                    _ => return Err(USAGE.into()),
                }
            }
            "--vcom" => vcom = u8::from_str_radix(&args.next().ok_or(USAGE)?, 16)?,
            "--slow" => slow = true,
            "--model" => {
                model = match args.next().as_deref() {
                    Some("7in5") => Model::Epd7in5V2,
                    Some("7in3e") => Model::Epd7in3e,
                    _ => return Err(USAGE.into()),
                }
            }
            _ => words.push(a),
        }
    }
    // On the color panel black and white keep the indices 0 and 1.
    let bw = if model == Model::Epd7in3e {
        Mode::Color6
    } else {
        Mode::Mono
    };
    if !(0x12..=0x30).contains(&vcom) {
        return Err("--vcom must be 12 to 30".into());
    }
    gray = gray.with_vcom_dc(vcom)?;
    if slow {
        gray = gray.slow()?;
    }
    if words == ["waveforms"] {
        for (name, w) in [("gray4", &gray), ("partial", &partial)] {
            println!("{name}, {} ms", w.millis());
            print_tables(w.tables());
        }
        return Ok(());
    }
    let setup = Setup { source, gray, partial };
    let special = ["fast", "partial-clock", "gray4-then-partial", "gray-clock", "sensor"];
    if model == Model::Epd7in3e && words.iter().any(|w| special.contains(&w.as_str())) {
        return Err("this job needs the 7.5 inch panel".into());
    }
    let job = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["gray4-bars"] => Job::Frame(Mode::Gray4, gray4_bars()),
        ["mono-bars"] => Job::Frame(bw, mono_bars()),
        ["indices", path] => {
            let pixels = std::fs::read(path)?;
            if pixels.len() != PIXELS || pixels.iter().any(|&p| p > 5) || model != Model::Epd7in3e {
                return Err("indices needs --model 7in3e and 800x480 bytes from 0 to 5".into());
            }
            Job::Frame(Mode::Color6, pixels)
        }
        ["image", path] if mono || model == Model::Epd7in3e => {
            Job::Frame(bw, dither(read_pgm(path)?, 2))
        }
        ["image", path] => Job::Frame(Mode::Gray4, dither(read_pgm(path)?, 4)),
        ["clear"] => Job::Clear,
        ["fast"] => Job::Fast(mono_bars()),
        ["partial-clock"] => Job::Clock {
            mode: Mode::Mono,
            base: vec![1; PIXELS],
            steps,
            pause: Duration::from_secs(pause),
            close: false,
        },
        ["gray-clock"] => Job::Clock {
            mode: Mode::Gray4,
            base: gray4_bars(),
            steps: steps.min(6),
            pause: Duration::from_secs(pause),
            close: true,
        },
        ["gray4-then-partial"] => Job::Clock {
            mode: Mode::Gray4,
            base: gray4_bars(),
            steps,
            pause: Duration::from_secs(pause),
            close: false,
        },
        ["detect"] => Job::Detect(None),
        ["detect", dump] => Job::Detect(Some(dump.into())),
        ["sensor"] => Job::Sensor(None),
        ["sensor", dump] => Job::Sensor(Some(dump.into())),
        _ => return Err(USAGE.into()),
    };
    if dry {
        let mut panel = Panel::with_transport(model, Recorder::default());
        run(&mut panel, setup, job)?;
        for line in panel.transport().summary(16) {
            println!("{line}");
        }
        return Ok(());
    }
    run_hardware(model, setup, job)
}

fn main() -> ExitCode {
    match app() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
