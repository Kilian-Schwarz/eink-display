use std::time::Duration;

use eink_panel::*;

/// Default settings of a 7.5 inch black/white panel, as read from a device.
const DEFAULTS: [u8; 19] = [
    0xA5, 0x1F, 0x17, 0x17, 0x27, 0x17, 0, 0x10, 7, 0x22, 0x64, 1, 0xE0, 0, 0, 0, 0, 3, 0,
];
const BW_REVISION: [u8; 7] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x0C];

/// Memory of an old panel: fast and gray share range 6, no revision.
fn memory() -> Vec<u8> {
    let mut m = vec![0xFF; 0xBE4];
    m[..12].copy_from_slice(&[0xA5, 5, 10, 15, 20, 30, 80, 100, 127, 255, 255, 255]);
    m[0x0C..0x1F].copy_from_slice(&DEFAULTS);
    for r in 0..8 {
        m[0x49 + r * 0xF7..0x49 + (r + 1) * 0xF7].fill(r as u8);
    }
    m
}

fn answer(bytes: &[u8]) -> [u8; 16] {
    let mut a = [0; 16];
    a[..bytes.len()].copy_from_slice(bytes);
    a
}

fn answers(revision: &[u8], otp: Option<Vec<u8>>) -> Probe {
    Probe {
        ready_after: Some(Duration::from_millis(5)),
        revision: [answer(revision); 2],
        otp,
        ..Probe::default()
    }
}

fn verdict(p: &Probe) -> Verdict {
    decide(p).verdict
}

fn found(confidence: Confidence, gray4: Gray4) -> Verdict {
    Verdict::Found {
        model: Model::Epd7in5V2,
        confidence,
        gray4: Some(gray4),
    }
}

#[test]
fn black_white_panel_is_certain() {
    let mut m = memory();
    let v = verdict(&answers(&BW_REVISION, Some(m.clone())));
    assert_eq!(v, found(Confidence::Certain, Gray4::Registers));
    // A bound between 90 and 95 degrees gives gray a waveform of its own.
    m[1..12].copy_from_slice(&[0, 10, 20, 30, 80, 90, 100, 127, 127, 127, 127]);
    let v = verdict(&answers(&BW_REVISION, Some(m)));
    assert_eq!(v, found(Confidence::Certain, Gray4::Memory));
}

/// The answer of a real 7.3 inch (E), read on 2026-12-28.
#[test]
fn six_color_panel_is_certain() {
    let e73 = Verdict::Found { model: Model::Epd7in3e, confidence: Confidence::Certain, gray4: None };
    assert_eq!(verdict(&answers(&[1, 1, 4, 0, 0, 0, 0], None)), e73);
    for other in [[1, 1, 4, 0, 0, 0, 1], [1, 1, 3, 0, 0, 0, 0], [0, 1, 4, 0, 0, 0, 0]] {
        assert_eq!(verdict(&answers(&other, None)), Verdict::Unknown(Unknown::Unrecognised), "{other:?}");
    }
}

#[test]
fn failed_cross_check_is_only_likely() {
    let v = verdict(&answers(&[1, 2, 3, 4, 5, 6, 0x0C], Some(memory())));
    assert_eq!(v, found(Confidence::Likely, Gray4::Registers));
    let mut m = memory();
    m[0x49 + 4 * 0xF7..0x49 + 5 * 0xF7].fill(0xFF);
    let v = verdict(&answers(&BW_REVISION, Some(m)));
    assert_eq!(v, found(Confidence::Likely, Gray4::Registers));
}

#[test]
fn relatives_are_not_taken_for_it() {
    let with = |at: usize, value| {
        let mut m = memory();
        m[at] = value;
        verdict(&answers(&BW_REVISION, Some(m)))
    };
    // Black/white/red, 640 pixels wide, no default settings, empty memory.
    assert!(matches!(with(0x0D, 0x0F), Verdict::Unsupported(n) if n.contains("red")));
    assert!(matches!(with(0x16, 0x50), Verdict::Unsupported(_)));
    assert_eq!(with(0x0C, 0xFF), Verdict::Unknown(Unknown::Incomplete));
    assert_eq!(with(0, 0xFF), Verdict::Unknown(Unknown::Incomplete));
    let jd = verdict(&answers(&[3, 2, 1], None));
    assert!(matches!(jd, Verdict::Unsupported(_)));
}

#[test]
fn never_guesses() {
    let unknown = |p: &Probe| match verdict(p) {
        Verdict::Unknown(why) => why,
        v => panic!("{v:?}"),
    };
    assert_eq!(unknown(&Probe::default()), Unknown::NotReady);
    assert_eq!(unknown(&answers(&[0; 7], None)), Unknown::NoAnswer);
    assert_eq!(unknown(&answers(&[0xFF; 16], None)), Unknown::NoAnswer);
    assert_eq!(unknown(&answers(&[1, 1, 1], None)), Unknown::Unrecognised);
    let mut p = answers(&[1, 1, 1], None);
    p.revision[1][0] = 9;
    assert_eq!(unknown(&p), Unknown::Unstable);
    assert_eq!(p.fingerprint(), None);
}

#[test]
fn fingerprint_tells_panels_apart() {
    let bw = answers(&BW_REVISION, Some(memory())).fingerprint();
    let mut other = memory();
    other[0x100] ^= 1;
    assert_ne!(bw, answers(&BW_REVISION, Some(other)).fingerprint());
    assert_ne!(bw, answers(&[0xFF; 16], None).fingerprint());
    // Whatever follows the register does not matter.
    let mut p = answers(&BW_REVISION, Some(memory()));
    p.revision[1][9] = 0x55;
    assert_eq!(bw, p.fingerprint());
}

fn run(busy_reads: usize, answers: Vec<Vec<u8>>) -> (Recorder, Verdict, Probe) {
    let mut r = Recorder::default();
    r.busy_reads = busy_reads;
    r.answers = answers.into();
    let (p, d) = detect(&mut r).unwrap();
    (r, d.verdict, p)
}

/// Commands and data sent.
fn sent(r: &Recorder) -> Vec<String> {
    let sent = |l: &String| l.starts_with("cmd") || l.starts_with("data");
    r.lines().into_iter().filter(sent).collect()
}

#[test]
fn black_white_panel_on_the_bus() {
    let revision = BW_REVISION.to_vec();
    let (r, v, p) = run(5, vec![revision.clone(), revision, memory()]);
    assert_eq!(v, found(Confidence::Certain, Gray4::Registers));
    assert_eq!(p.ready_after, Some(Duration::from_millis(3)));
    assert_eq!(
        sent(&r),
        ["cmd 70", "cmd 70", "cmd a2", "cmd 07", "data a5"]
    );
    assert!(!r.powered);
}

#[test]
fn memory_is_not_read_from_other_controllers() {
    for revision in [vec![3, 2, 1], vec![0xFF; 16], vec![]] {
        let (r, _, _) = run(0, vec![revision.clone(), revision]);
        assert_eq!(sent(&r), ["cmd 70", "cmd 70", "cmd 07", "data a5"]);
        assert!(!r.powered);
    }
}

#[test]
fn nothing_is_sent_while_busy_is_low() {
    let (r, v, _) = run(usize::MAX, vec![]);
    assert_eq!(v, Verdict::Unknown(Unknown::NotReady));
    assert_eq!(sent(&r), [""; 0]);
    assert!(!r.powered);
}
