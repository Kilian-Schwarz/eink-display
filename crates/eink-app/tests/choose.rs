//! Displayauswahl mit Testbild gegen das PNG-Panel.

use std::sync::{mpsc, Arc};
use std::time::Duration;

use eink_app::engine::Msg;
use eink_app::line::{self, Answer, Ask, PanelJob, PngBench};
use eink_core::testing::FakeClock;
use eink_core::*;
use eink_panel::Unknown;

const WAIT: Duration = Duration::from_secs(60);

#[test]
fn a_human_chooses_with_test_images_and_the_choice_survives() {
    let dir = std::env::temp_dir().join(format!("eink-choose-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let clock = Arc::new(FakeClock::at("2027-03-01T08:00:00Z"));
    let pngs = dir.join("bilder");
    let images = || std::fs::read_dir(&pngs).map_or(0, |d| d.count());
    let start = || {
        let (jobs, rx) = mpsc::channel();
        let (tx, messages) = mpsc::channel();
        let (b, s, c) = (PngBench(pngs.clone(), Unknown::Incomplete), store.clone(), clock.clone());
        std::thread::spawn(move || line::run(b, s, c, rx, tx, eink_app::watchdog::Beat::new("panel")));
        let first = match messages.recv_timeout(WAIT).unwrap() {
            Msg::Found { found, real: true } => found,
            _ => panic!("erst die Erkennung"),
        };
        (jobs, messages, first)
    };
    let ask = |jobs: &mpsc::Sender<PanelJob>, a: Ask| -> Answer {
        let (tx, rx) = mpsc::channel();
        jobs.send(PanelJob::Ask(a, Some(tx))).unwrap();
        rx.recv_timeout(WAIT).unwrap()
    };

    let (jobs, _messages, first) = start();
    assert!(matches!(first, PanelFound::Choose { .. }), "{first:?}");
    assert_eq!(ask(&jobs, Ask::Confirm(true)).unwrap_err().code, "not_chosen");
    assert_eq!(images(), 0);

    let found = ask(&jobs, Ask::Choose(settings::DISPLAY_7IN5_V2)).unwrap();
    assert_eq!(found, PanelFound::Confirm { suggested: settings::DISPLAY_7IN5_V2.into() });
    assert!(images() > 0);
    assert!(matches!(ask(&jobs, Ask::Confirm(false)).unwrap(), PanelFound::Choose { .. }));

    ask(&jobs, Ask::Choose(settings::DISPLAY_7IN3_E)).unwrap();
    let PanelFound::Ready(r) = ask(&jobs, Ask::Confirm(true)).unwrap() else { panic!("nicht bereit") };
    assert_eq!((r.display_type.as_str(), r.source), (settings::DISPLAY_7IN3_E, PanelSource::Confirmed));

    // So legt es die Engine ab; beim nächsten Start fragt niemand mehr.
    store.set_panel_record(&r).unwrap();
    let (_jobs, _messages, first) = start();
    assert!(matches!(&first, PanelFound::Ready(n) if n.display_type == r.display_type), "{first:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Neuer Rahmen mit Farbdisplay: Es nennt seinen Typ nicht und muss trotzdem
/// von selbst angehen, sonst fehlt der QR-Code für die Einrichtung.
#[test]
fn a_new_frame_with_a_silent_panel_starts_in_color() {
    for (n, u) in [Unknown::NoAnswer, Unknown::Unrecognised, Unknown::Unstable].into_iter().enumerate() {
        let dir = std::env::temp_dir().join(format!("eink-stumm-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let clock = Arc::new(FakeClock::at("2027-03-01T08:00:00Z"));
        let (jobs, rx) = mpsc::channel();
        let (tx, messages) = mpsc::channel();
        let bench = PngBench(dir.join("bilder"), u);
        std::thread::spawn(move || line::run(bench, store, clock, rx, tx, eink_app::watchdog::Beat::new("panel")));
        let Msg::Found { found: PanelFound::Ready(r), real: true } = messages.recv_timeout(WAIT).unwrap() else {
            panic!("{u:?}: nicht bereit")
        };
        assert_eq!((r.display_type.as_str(), r.source), (settings::DISPLAY_7IN3_E, PanelSource::Detected), "{u:?}");
        drop(jobs);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
