//! Misst, wie schnell das 7,5"-Panel Sekunden zeigen kann. Höchstens 60
//! Teilaktualisierungen und 2 Vollbilder. Der Dienst `eink` muss gestoppt sein.
//!
//! clock_timing [--steps 20] [--every 1000] [--big] [--registers] [--dry-run]

use std::error::Error;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eink_panel::*;

const MOST: u32 = 60;
/// Segmente a bis g je Ziffer.
const DIGITS: [u8; 10] = [0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F];
const CELL: (usize, usize) = (80, 160);

fn segment(i: u8) -> (usize, usize, usize, usize) {
    let (w, h, t) = (64, 144, 12);
    match i {
        0 => (0, 0, w, t),
        1 => (w - t, 0, t, h / 2),
        2 => (w - t, h / 2, t, h / 2),
        3 => (0, h - t, w, t),
        4 => (0, h / 2, t, h / 2),
        5 => (0, 0, t, h / 2),
        _ => (0, (h - t) / 2, w, t),
    }
}

/// HHMMSS als ganzes Bild, Zellen ab x = 160, y = 160.
fn frame(second: u64) -> Vec<u8> {
    let mut img = vec![1; PIXELS];
    let (h, m, s) = (second / 3600 % 24, second / 60 % 60, second % 60);
    for (cell, d) in [h / 10, h % 10, m / 10, m % 10, s / 10, s % 10].into_iter().enumerate() {
        for i in (0..7).filter(|i| DIGITS[d as usize] >> i & 1 == 1) {
            let (x, y, w, h) = segment(i);
            for row in y..y + h {
                let from = (168 + row) * WIDTH + 168 + cell * CELL.0 + x;
                img[from..from + w].fill(0);
            }
        }
    }
    img
}

fn window(cells: std::ops::Range<usize>) -> Window {
    Window { x0: 160 + cells.start * CELL.0, x1: 160 + cells.end * CELL.0, y0: 160, y1: 160 + CELL.1 }
}

struct Clock {
    every: Duration,
    left: u32,
    big: bool,
    goal: Duration,
    marks: [Instant; 3],
    rows: Vec<[Duration; 4]>,
}

fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

impl Ticker for Clock {
    fn next(&mut self) -> Option<Tick> {
        self.left = self.left.checked_sub(1)?;
        // Der nächste Takt, der noch zu schaffen ist.
        let every = self.every.as_millis();
        let goal = ((now().as_millis() + 250) / every + 1) * every;
        self.goal = Duration::from_millis(goal as u64);
        let img = frame(self.goal.as_secs());
        let w = if self.big { window(0..6) } else { window(4..6) };
        let black = (w.y0..w.y1)
            .flat_map(|y| img[y * WIDTH + w.x0..y * WIDTH + w.x1].chunks(8))
            .map(|c| c.iter().fold(0, |b, p| b << 1 | u8::from(*p == 0)))
            .collect();
        self.marks[0] = Instant::now();
        Some(Tick { window: w, black })
    }

    fn wait(&mut self, phase: Phase) -> bool {
        let lead = if phase == Phase::Power { 200 } else { 0 };
        self.marks[if phase == Phase::Power { 1 } else { 2 }] = Instant::now();
        let from = self.goal.saturating_sub(Duration::from_millis(lead));
        std::thread::sleep(from.saturating_sub(now()));
        if phase == Phase::Power {
            self.rows.push([self.marks[1] - self.marks[0], Duration::ZERO, Duration::ZERO, Duration::ZERO]);
            self.marks[1] = Instant::now();
        } else if let Some(row) = self.rows.last_mut() {
            row[1] = self.marks[2] - self.marks[1];
            row[3] = now().saturating_sub(self.goal);
            self.marks[2] = Instant::now();
        }
        true
    }

    fn shown(&mut self, _: &Tick) {
        if let Some(row) = self.rows.last_mut() {
            row[2] = self.marks[2].elapsed();
        }
    }
}

fn measure<T: Transport>(p: &mut Panel<T>, steps: u32, every: Duration, big: bool) -> eink_panel::Result<()> {
    p.show(Mode::Mono, &frame(now().as_secs()), Options { partial: false, trigger: Trigger::Manual })?;
    let mut c = Clock { every, left: steps, big, goal: Duration::ZERO, marks: [Instant::now(); 3], rows: vec![] };
    let begin = Instant::now();
    let made = p.run_ticks(&mut c);
    let all = begin.elapsed();
    println!("Takt  Daten  Spannung-an  Bild+Spannung-aus  zu-spaet  Summe (ms)");
    let mut worst = Duration::ZERO;
    for (i, r) in c.rows.iter().enumerate() {
        let sum = r[0] + r[1] + r[2];
        worst = worst.max(sum);
        println!(
            "{:4} {:6} {:12} {:18} {:9} {:6}",
            i + 1,
            r[0].as_millis(),
            r[1].as_millis(),
            r[2].as_millis(),
            r[3].as_millis(),
            sum.as_millis()
        );
    }
    println!("{} Teilaktualisierungen in {:.1} s, laengster Takt {} ms", made?, all.as_secs_f32(), worst.as_millis());
    println!("Kleinster sicherer Takt (mit 250 ms Reserve): {} s", (worst.as_millis() + 250).div_ceil(1000));
    p.show(Mode::Mono, &vec![1; PIXELS], Options { partial: false, trigger: Trigger::Manual }).map(drop)
}

fn main() -> std::result::Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str, default: u64| match args.iter().position(|a| a == name) {
        Some(i) => args.get(i + 1).ok_or("Wert fehlt")?.parse::<u64>().map_err(Box::<dyn Error>::from),
        None => Ok(default),
    };
    let steps = value("--steps", 20)?.clamp(1, u64::from(MOST)) as u32;
    let every = Duration::from_millis(value("--every", 1000)?.max(500));
    let source = if has("--registers") { Source::Registers } else { Source::Memory };
    if has("--dry-run") {
        let mut p = Panel::with_transport(Model::Epd7in5V2, Recorder::default());
        p.set_source(source);
        return Ok(measure(&mut p, steps, every, has("--big"))?);
    }
    #[cfg(target_os = "linux")]
    {
        let mut p = Panel::open(Model::Epd7in5V2)?;
        p.set_source(source);
        Ok(measure(&mut p, steps, every, has("--big"))?)
    }
    #[cfg(not(target_os = "linux"))]
    Err("nur auf dem Pi, sonst --dry-run".into())
}
