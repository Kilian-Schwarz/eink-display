use eink_panel::*;

const BANK: usize = 0xBE3;

/// A waveform memory with these upper bounds; range `n` is filled with `n`.
fn otp(bounds: [i8; 11]) -> Vec<u8> {
    let mut m = vec![0; BANK + 1];
    m[0] = 0xA5;
    for (i, b) in bounds.iter().enumerate() {
        m[1 + i] = *b as u8;
    }
    for r in 0..12 {
        m[0x49 + r * 0xF7..0x49 + (r + 1) * 0xF7].fill(r as u8);
    }
    m
}

/// Bounds and ranges 6 (fast) and 7 (partial) of a panel from before 2023-10.
fn old_panel() -> Vec<u8> {
    let mut m = otp([5, 10, 15, 20, 30, 80, 100, 127, -1, -1, -1]);
    let mut put = |range: usize, head: [u8; 6], tables: [&[u8]; 5]| {
        let at = 0x49 + range * 0xF7;
        m[at..at + 0xF7].fill(0);
        m[at..at + 6].copy_from_slice(&head);
        for (t, table) in tables.iter().enumerate() {
            m[at + 6 + t * 42..][..table.len()].copy_from_slice(table);
        }
    };
    let fast = |a, b| [a, 6, 6, 6, 7, 1, b, 6, 6, 6, 7, 1];
    let (none, white, black) = (fast(0, 0), fast(0x55, 0xAA), fast(0xAA, 0x55));
    put(
        6,
        [0x67, 0xBF, 0x3F, 0x0D, 0, 0x30],
        [&none, &white, &white, &black, &black],
    );
    let part = |levels| [levels, 49, 1, 1, 0, 1];
    put(
        7,
        [0xE7, 0xBF, 0x3F, 0x13, 0, 0x20],
        [&part(0), &part(0x20), &part(0xA0), &part(0x50), &part(0x10)],
    );
    m
}

#[test]
fn old_panel_has_no_gray() {
    let w = Waveforms::parse(&old_panel()).unwrap();
    assert_eq!([90, 95, 110].map(|t| w.range_at(t)), [6, 6, 7]);
    assert!(!w.has_gray4());
    let [_, ww, kw, wk, kk] = w.tables(6);
    // Light gray is driven like white, dark gray like black.
    assert_eq!((ww, wk), (kw, kk));
    assert_eq!((ww.balance(), ww.frames()), (0, 50));
    // One frame towards the color the pixel already has.
    let t = w.tables(7);
    assert!(!w.partial_keeps_unchanged());
    assert_eq!([1, 2, 3, 4].map(|i| t[i].balance()), [-1, -50, 50, 1]);
    assert_eq!((w.vcom_dc(6), w.vcom_dc(7)), (0x30, 0x20));
}

/// Commands sent for the first and the second 4 gray frame when the memory
/// reads like this.
fn gray_commands(otp: Vec<u8>, source: Source) -> [Vec<String>; 2] {
    let mut r = Recorder::default();
    r.answers = [vec![21, 0], vec![0, 0, 0, 0, 0, 0, 0x0C], vec![0x13], otp].into();
    let mut p = Panel::with_transport(Model::Epd7in5V2, r);
    p.set_source(source);
    let options = Options {
        partial: false,
        trigger: Trigger::Manual,
    };
    [0, 1].map(|_| {
        p.transport_mut().clear_log();
        p.show(Mode::Gray4, &vec![1; PIXELS], options).unwrap();
        p.transport().lines()
    })
}

#[test]
fn gray_source_follows_the_memory() {
    let uses = |log: &[String], c: &str| log.iter().any(|l| l == c);
    let [first, second] = gray_commands(old_panel(), Source::Auto);
    assert!(uses(&first, "cmd 23") && !uses(&first, "cmd e5"));
    // Read once only.
    assert!(uses(&first, "cmd a2") && !uses(&second, "cmd a2"));
    assert!(uses(&second, "cmd 23"));
    let [new, _] = gray_commands(otp(WITH_GRAY), Source::Auto);
    assert!(uses(&new, "cmd e5") && !uses(&new, "cmd 23"));
    let [unreadable, _] = gray_commands(vec![], Source::Auto);
    assert!(uses(&unreadable, "cmd 23"));
    let [forced, _] = gray_commands(old_panel(), Source::Memory);
    assert!(uses(&forced, "cmd e5") && !uses(&forced, "cmd a2"));
}

const WITH_GRAY: [i8; 11] = [0, 10, 20, 30, 50, 90, 95, 110, 127, 127, 127];

#[test]
fn reads_controller_without_high_voltage() {
    let mut r = Recorder::default();
    r.answers = [
        vec![0xFE, 0],
        vec![1, 2, 3, 4, 5, 6, 0x0C],
        vec![0x13],
        otp(WITH_GRAY),
    ]
    .into();
    let info = read_controller(&mut r).unwrap();
    assert_eq!(info.temperature, -2);
    assert_eq!(info.status, 0x13);
    assert!(info.plausible());
    assert!(info.waveforms().unwrap().has_gray4());
    assert!(!r.powered);
    let commands: Vec<_> = r
        .lines()
        .into_iter()
        .filter(|l| l.starts_with("cmd"))
        .collect();
    // Neither power on (04), refresh (12) nor programming (a0, a1).
    assert_eq!(commands, ["cmd 40", "cmd 70", "cmd 71", "cmd a2", "cmd 07"]);
}

#[test]
fn unconnected_line_is_noticed() {
    let mut r = Recorder::default();
    let info = read_controller(&mut r).unwrap();
    assert!(!info.plausible());
    assert!(info.waveforms().is_none());
}

#[test]
fn gray_waveform_is_recognised() {
    let w = Waveforms::parse(&otp(WITH_GRAY)).unwrap();
    assert_eq!([90, 95, 110, 25].map(|t| w.range_at(t)), [5, 6, 7, 3]);
    assert!(w.has_gray4());
    // Without a bound between 90 and 95 both temperatures share a waveform.
    let old = Waveforms::parse(&otp([0, 10, 20, 30, 50, 100, 127, 127, 127, 127, 127])).unwrap();
    assert!(!old.has_gray4());
    // With a dummy byte in front.
    let mut shifted = vec![0];
    shifted.extend(otp(WITH_GRAY));
    assert_eq!(Waveforms::parse(&shifted), Some(w));
}

#[test]
fn idle_tables_are_recognised() {
    let mut m = otp(WITH_GRAY);
    let range = 0x49 + 7 * 0xF7;
    let ww = range + 0x30;
    let kk = range + 0xAE;
    // Level 0 (ground) for 30 frames, once: no voltage.
    for lut in [ww, kk] {
        m[lut..lut + 42].fill(0);
        m[lut + 1] = 30;
        m[lut + 5] = 1;
    }
    let keeps = |m: &[u8]| Waveforms::parse(m).unwrap().partial_keeps_unchanged();
    assert!(keeps(&m));
    m[kk] = 0b0100_0000;
    assert!(!keeps(&m));
    // Not repeated at all: no voltage either.
    m[kk + 5] = 0;
    assert!(keeps(&m));
}
