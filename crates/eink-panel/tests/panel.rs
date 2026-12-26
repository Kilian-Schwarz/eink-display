use eink_panel::*;

fn panel() -> Panel<Recorder> {
    Panel::with_transport(Model::Epd7in5V2, Recorder::default())
}

/// Partial refresh over 4 gray switched on.
fn over_gray() -> Panel<Recorder> {
    let mut p = panel();
    p.set_partial_over_gray(true);
    p
}

fn manual(partial: bool) -> Options {
    Options {
        partial,
        trigger: Trigger::Manual,
    }
}

#[test]
fn gray4_truth_table() {
    // One byte holds black, dark, light, white.
    let packed = pack_gray4(&[0, 1, 2, 3, 0, 1, 2, 3]);
    assert_eq!(packed, [0x1B, 0x1B]);
    let (p10, p13) = gray4_planes(&packed);
    assert_eq!(p10, [0b1010_1010]);
    assert_eq!(p13, [0b1100_1100]);
}

#[test]
fn color6_codes() {
    assert_eq!(pack_color6(&[0, 1, 2, 3, 4, 5]), [0x01, 0x23, 0x56]);
}

#[test]
fn busy_timeout_cuts_power() {
    let mut p = panel();
    p.transport_mut().busy_reads = usize::MAX;
    let r = p.show(Mode::Mono, &vec![1; PIXELS], manual(false));
    assert!(matches!(r, Err(Error::BusyTimeout)));
    assert!(!p.transport().powered);
    let log = p.transport().lines();
    assert_eq!(log.last().unwrap(), "pwr 0");
    assert!(log.iter().any(|l| l == "delay 10"));
}

#[test]
fn every_show_ends_powered_off() {
    for (model, mode) in [
        (Model::Epd7in5V2, Mode::Mono),
        (Model::Epd7in5V2, Mode::Gray4),
        (Model::Epd7in3e, Mode::Color6),
    ] {
        let mut p = Panel::with_transport(model, Recorder::default());
        p.show(mode, &vec![1; PIXELS], manual(false)).unwrap();
        assert!(!p.transport().powered);
        assert_eq!(p.transport().lines().last().unwrap(), "pwr 0");
    }
}

#[test]
fn bad_input_touches_no_hardware() {
    let mut p = panel();
    let short = p.show(Mode::Mono, &[0; 8], manual(false));
    let level = p.show(Mode::Mono, &vec![2; PIXELS], manual(false));
    let mode = p.show(Mode::Color6, &vec![0; PIXELS], manual(false));
    assert!(matches!(short, Err(Error::BadFrame(_))));
    assert!(matches!(level, Err(Error::BadFrame(_))));
    assert!(matches!(mode, Err(Error::Unsupported(..))));
    assert!(p.transport().lines().is_empty());
}

#[test]
fn automatic_full_refresh_respects_interval() {
    let mut p = panel();
    let white = vec![1; PIXELS];
    assert!(p.time_until_full_allowed().is_zero());
    p.show(Mode::Mono, &white, Options::default()).unwrap();
    assert!(!p.time_until_full_allowed().is_zero());
    let r = p.show(Mode::Mono, &white, Options::default());
    assert!(matches!(r, Err(Error::TooSoon { .. })));
    assert!(matches!(p.clear(Trigger::Auto), Err(Error::TooSoon { .. })));
    p.clear(Trigger::Manual).unwrap();
}

#[test]
fn partials_are_counted_and_limited() {
    let mut p = panel();
    let white = vec![1; PIXELS];
    let black = vec![0; PIXELS];
    // Nothing known on screen yet, so the first one is full.
    assert_eq!(
        p.show(Mode::Mono, &white, manual(true)).unwrap(),
        Refresh::Full
    );
    for n in 1..=DEFAULT_MAX_PARTIALS {
        let auto = Options {
            partial: true,
            trigger: Trigger::Auto,
        };
        assert_eq!(p.show(Mode::Mono, &black, auto).unwrap(), Refresh::Partial);
        assert_eq!(p.partials(), n);
    }
    assert_eq!(
        p.show(Mode::Mono, &white, manual(true)).unwrap(),
        Refresh::Full
    );
    assert_eq!(p.partials(), 0);
}

#[test]
fn partial_restores_old_image() {
    let mut p = panel();
    p.clear(Trigger::Manual).unwrap();
    p.transport_mut().clear_log();
    p.show(Mode::Mono, &vec![0; PIXELS], manual(true)).unwrap();
    let log = p.transport().lines();
    let data_after = |cmd: &str| {
        let i = log.iter().position(|l| l == cmd).unwrap();
        log[i + 1].clone()
    };
    // In partial mode 1 = white: old frame white, new frame black.
    assert_eq!(data_after("cmd 10"), format!("data {}", "ff".repeat(48000)));
    assert_eq!(data_after("cmd 13"), format!("data {}", "00".repeat(48000)));
}

#[test]
fn changing_gray_pixels_needs_a_full_refresh() {
    let mut p = panel();
    p.show(Mode::Gray4, &vec![2; PIXELS], manual(false))
        .unwrap();
    let r = p.show(Mode::Mono, &vec![1; PIXELS], manual(true)).unwrap();
    assert_eq!(r, Refresh::Full);
}

/// Data block following the first occurrence of a command.
fn data_after(log: &[String], cmd: &str) -> String {
    let i = log.iter().position(|l| l == cmd).expect(cmd);
    log[i + 1].strip_prefix("data ").unwrap().to_string()
}

const CLOCK: Window = Window {
    x0: 80,
    y0: 40,
    x1: 240,
    y1: 100,
};

fn fill(mut frame: Vec<u8>, w: Window, level: u8) -> Vec<u8> {
    for y in w.y0..w.y1 {
        frame[y * WIDTH + w.x0..y * WIDTH + w.x1].fill(level);
    }
    frame
}

/// Gray bars with a white box at `CLOCK`.
fn gray_with_box() -> Vec<u8> {
    let inside = |x, y| (CLOCK.x0..CLOCK.x1).contains(&x) && (CLOCK.y0..CLOCK.y1).contains(&y);
    (0..PIXELS)
        .map(|i| {
            let (x, y) = (i % WIDTH, i / WIDTH);
            if inside(x, y) {
                3
            } else {
                (x / 200) as u8
            }
        })
        .collect()
}

#[test]
fn region_on_gray_image() {
    let mut p = over_gray();
    p.show(Mode::Gray4, &gray_with_box(), manual(false))
        .unwrap();
    p.transport_mut().clear_log();
    let new = fill(gray_with_box(), CLOCK, 0);
    assert_eq!(p.show_windows(Mode::Gray4, &new, &[CLOCK]).unwrap(), 1);
    let log = p.transport().lines();
    assert!(log.iter().any(|l| l == "data a907"));
    // x 80..=239, y 40..=99
    assert_eq!(data_after(&log, "cmd 90"), "005000ef0028006301");
    let (old, new) = (data_after(&log, "cmd 10"), data_after(&log, "cmd 13"));
    assert_eq!(old.len(), 2 * PIXELS / 8);
    assert_eq!(new.len(), old.len());
    for (i, (a, b)) in old
        .as_bytes()
        .chunks(2)
        .zip(new.as_bytes().chunks(2))
        .enumerate()
    {
        let (x, y) = (i % 100 * 8, i / 100);
        if (80..240).contains(&x) && (40..100).contains(&y) {
            assert_eq!((a, b), (&b"ff"[..], &b"00"[..]), "white to black");
        } else {
            assert_eq!(a, b, "outside of the window nothing changes");
        }
    }
    // The window is set before the refresh starts.
    let at = |c: &str| log.iter().position(|l| l == c).unwrap();
    assert!(at("cmd 91") < at("cmd 90") && at("cmd 90") < at("cmd 12"));
    assert_eq!(p.partials(), 1);
    assert!(!p.transport().powered);
}

#[test]
fn region_needs_black_and_white() {
    let mut p = over_gray();
    let white = vec![1; PIXELS];
    let gray = vec![2; PIXELS];
    fn needs(r: Result<u32>, why: NeedsFull) {
        assert!(matches!(r, Err(Error::NeedsFull(w)) if w == why), "{r:?}");
    }
    needs(
        p.show_windows(Mode::Mono, &white, &[CLOCK]),
        NeedsFull::UnknownImage,
    );
    p.restore_shown(Mode::Gray4, &gray, 0).unwrap();
    let new = fill(gray.clone(), CLOCK, 0);
    needs(p.show_windows(Mode::Gray4, &new, &[CLOCK]), NeedsFull::Gray);
    p.restore_shown(Mode::Mono, &white, 0).unwrap();
    let new = fill(vec![3; PIXELS], CLOCK, 1);
    needs(p.show_windows(Mode::Gray4, &new, &[CLOCK]), NeedsFull::Gray);
    p.restore_shown(Mode::Mono, &white, DEFAULT_MAX_PARTIALS)
        .unwrap();
    needs(
        p.show_windows(Mode::Mono, &white, &[CLOCK]),
        NeedsFull::Limit,
    );

    p.restore_shown(Mode::Mono, &white, 0).unwrap();
    let bad = Window { x0: 84, ..CLOCK };
    let r = p.show_windows(Mode::Mono, &white, &[bad]);
    assert!(matches!(r, Err(Error::BadFrame(_))));
    // A change the windows do not cover would be lost.
    let r = p.show_windows(Mode::Mono, &vec![0; PIXELS], &[CLOCK]);
    assert!(matches!(r, Err(Error::BadFrame(_))));
    assert_eq!(p.show_windows(Mode::Mono, &white, &[]).unwrap(), 0);
    assert!(p.transport().lines().is_empty());
}

const DATE: Window = Window {
    x0: 400,
    y0: 300,
    x1: 480,
    y1: 320,
};

#[test]
fn partial_over_gray_can_be_turned_off() {
    let mut p = panel();
    p.set_partial_over_gray(false);
    let old = gray_with_box();
    p.show(Mode::Gray4, &old, manual(false)).unwrap();
    let r = p.show_windows(Mode::Gray4, &fill(old, CLOCK, 0), &[CLOCK]);
    assert!(matches!(r, Err(Error::NeedsFull(NeedsFull::GrayFrame))));
    for mode in [Mode::Gray4, Mode::Mono] {
        assert_eq!(
            Model::Epd7in5V2.limits(mode).max_partials,
            Some(DEFAULT_MAX_PARTIALS)
        );
    }
}

#[test]
fn windows_join_if_no_gray_between() {
    let old = vec![1; PIXELS];
    let new = fill(fill(old.clone(), CLOCK, 0), DATE, 0);
    let mut p = panel();
    p.restore_shown(Mode::Mono, &old, 0).unwrap();
    let n = p.show_windows(Mode::Mono, &new, &[DATE, CLOCK]).unwrap();
    assert_eq!(n, 1);
    // x 80..=479, y 40..=319
    let log = p.transport().lines();
    assert_eq!(data_after(&log, "cmd 90"), "005001df0028013f01");
}

#[test]
fn windows_with_gray_between_are_separate() {
    let old = fill(gray_with_box(), DATE, 3);
    let new = fill(fill(old.clone(), CLOCK, 0), DATE, 0);
    let mut p = over_gray();
    p.restore_shown(Mode::Gray4, &old, 0).unwrap();
    let n = p.show_windows(Mode::Gray4, &new, &[CLOCK, DATE]).unwrap();
    assert_eq!((n, p.partials()), (2, 1));
    let log = p.transport().lines();
    let blocks = |cmd: &str| -> Vec<String> {
        (0..log.len())
            .filter(|&i| log[i] == cmd)
            .map(|i| log[i + 1].clone())
            .collect()
    };
    assert_eq!(
        blocks("cmd 90"),
        ["data 005000ef0028006301", "data 019001df012c013f01"]
    );
    // The second refresh starts from the result of the first one.
    let (olds, news) = (blocks("cmd 10"), blocks("cmd 13"));
    assert_eq!(olds[1], news[0]);
    assert_ne!(news[0], news[1]);
    // Data for the second window must not be limited to the first one.
    let at = |c: &str, n: usize| {
        log.iter()
            .enumerate()
            .filter(|(_, l)| *l == c)
            .nth(n)
            .unwrap()
            .0
    };
    assert!(at("cmd 92", 0) < at("cmd 10", 1));
    assert_eq!(log.iter().filter(|l| *l == "pwr 1").count(), 1);
}

#[test]
fn partial_frame_uses_changed_area_only() {
    let mut p = over_gray();
    let mut frame = gray_with_box();
    p.show(Mode::Gray4, &frame, manual(false)).unwrap();
    // Two black pixels: x 100, y 50 and x 121, y 60.
    frame[50 * WIDTH + 100] = 0;
    frame[60 * WIDTH + 121] = 0;
    p.transport_mut().clear_log();
    let r = p.show(Mode::Gray4, &frame, manual(true)).unwrap();
    assert_eq!(r, Refresh::Partial);
    // x 96..=127, y 50..=60
    let log = p.transport().lines();
    assert_eq!(data_after(&log, "cmd 90"), "0060007f0032003c01");
    // A change of a gray pixel needs the full waveform.
    frame[0] = 1;
    frame[300] = 2;
    let r = p.show(Mode::Gray4, &frame, manual(true)).unwrap();
    assert_eq!(r, Refresh::Full);
}

#[test]
fn failed_partial_makes_image_unknown() {
    let mut p = panel();
    p.clear(Trigger::Manual).unwrap();
    p.transport_mut().busy_reads = usize::MAX;
    let new = fill(vec![1; PIXELS], CLOCK, 0);
    let r = p.show_windows(Mode::Mono, &new, &[CLOCK]);
    assert!(matches!(r, Err(Error::BusyTimeout)));
    p.transport_mut().busy_reads = 0;
    let r = p.show_windows(Mode::Mono, &new, &[CLOCK]);
    assert!(matches!(r, Err(Error::NeedsFull(NeedsFull::UnknownImage))));
}

#[test]
fn interval_survives_restart() {
    use std::time::{Duration, SystemTime};
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let wait = |age: i64| {
        let mut p = panel();
        let last = if age < 0 {
            now + Duration::from_secs(age.unsigned_abs())
        } else {
            now - Duration::from_secs(age as u64)
        };
        p.restore_last_full(last, now);
        p.time_until_full_allowed().as_secs_f64()
    };
    assert!((119.0..=120.0).contains(&wait(60)));
    assert_eq!(wait(180), 0.0);
    // Clock was set back: wait the whole interval.
    assert!((179.0..=180.0).contains(&wait(-3600)));

    let mut p = panel();
    p.restore_last_full(now, now);
    let r = p.show(Mode::Mono, &vec![1; PIXELS], Options::default());
    assert!(matches!(r, Err(Error::TooSoon { .. })));
}

#[test]
fn fast_counts_like_partial() {
    let mut p = panel();
    let white = vec![1; PIXELS];
    for n in 1..=DEFAULT_MAX_PARTIALS {
        assert_eq!(p.show_fast(&white, Trigger::Manual).unwrap(), Refresh::Fast);
        assert_eq!(p.partials(), n);
    }
    let r = p.show_fast(&white, Trigger::Auto);
    assert!(matches!(r, Err(Error::TooSoon { .. })));
    assert_eq!(p.show_fast(&white, Trigger::Manual).unwrap(), Refresh::Full);
    assert_eq!(p.partials(), 0);
}

#[test]
fn window_around_rectangle() {
    assert_eq!(
        Window::around(83, 10, 20, 5),
        Some(Window {
            x0: 80,
            y0: 10,
            x1: 104,
            y1: 15
        })
    );
    assert_eq!(Window::around(-10, -10, 2000, 2000), Some(Window::FULL));
    assert_eq!(Window::around(800, 0, 10, 10), None);
    assert_eq!(Window::around(-10, 0, 10, 10), None);
}

/// Checks everything a register waveform sends, from the recorded commands.
fn check_registers(log: &[String]) -> Vec<Lut> {
    assert_eq!(data_after(log, "cmd 01"), "07173f3f07", "20 V and 15 V");
    assert!(u8::from_str_radix(&data_after(log, "cmd 82"), 16).unwrap() <= 0x30);
    assert_eq!(data_after(log, "cmd 00"), "3f");
    let luts: Vec<Lut> = (0x20..=0x25)
        .map(|c| {
            let hex = data_after(log, &format!("cmd {c:x}"));
            let bytes: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            Lut(bytes.try_into().unwrap())
        })
        .collect();
    assert!(luts[0].is_idle() && luts[5].is_idle());
    for lut in &luts {
        assert_eq!(lut.balance(), 0, "{lut}");
        assert!(lut.frames() <= luts[0].frames());
    }
    // Loaded before the refresh.
    let at = |c: &str| log.iter().rposition(|l| l == c).unwrap();
    assert!(at("cmd 25") < at("cmd 12"));
    luts
}

#[test]
fn gray_from_registers() {
    for waveform in [GRAY4_FACTORY, GRAY4_DEMO] {
        let mut p = panel();
        p.set_source(Source::Registers);
        p.set_gray_waveform(waveform);
        let frame: Vec<u8> = (0..PIXELS).map(|i| (i % 4) as u8).collect();
        p.show(Mode::Gray4, &frame, manual(false)).unwrap();
        let log = p.transport().lines();
        let luts = check_registers(&log);
        assert_eq!(luts[..5], waveform.tables()[..]);
        assert_eq!(data_after(&log, "cmd 50"), "9007");
        // black, dark, light, white: (new, old) = 11, 10, 01, 00
        assert_eq!(data_after(&log, "cmd 13")[..2], *"cc");
        assert_eq!(data_after(&log, "cmd 10")[..2], *"aa");
    }
}

#[test]
fn partial_over_gray_leaves_the_rest_without_voltage() {
    let mut p = over_gray();
    let old = gray_with_box();
    p.show(Mode::Gray4, &old, manual(false)).unwrap();
    p.transport_mut().clear_log();
    p.show_windows(Mode::Gray4, &fill(old, CLOCK, 0), &[CLOCK])
        .unwrap();
    let log = p.transport().lines();
    let luts = check_registers(&log);
    assert!(luts[1].is_idle() && luts[4].is_idle());
    // Set after the initialisation: 1 is white in both memories.
    let i = log.iter().rposition(|l| l == "data a907").unwrap();
    assert_eq!(log[i - 1], "cmd 50");
    assert!(!log.iter().any(|l| l == "cmd e5"));
    // On a black/white frame the faster waveform of the panel is used.
    p.show(Mode::Mono, &vec![1; PIXELS], manual(false)).unwrap();
    p.transport_mut().clear_log();
    let new = fill(vec![1; PIXELS], CLOCK, 0);
    p.show_windows(Mode::Mono, &new, &[CLOCK]).unwrap();
    assert!(p.transport().lines().iter().any(|l| l == "cmd e5"));
}
