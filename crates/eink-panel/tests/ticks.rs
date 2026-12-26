use eink_panel::*;

const W: Window = Window { x0: 80, y0: 100, x1: 96, y1: 102 };

/// Shows `steps` alternating contents; `skip` are dropped before `at`.
struct Run {
    steps: u32,
    made: u32,
    skip: Option<(u32, Phase)>,
    seen: Vec<Vec<u8>>,
}

fn run(steps: u32, skip: Option<(u32, Phase)>) -> Run {
    Run { steps, made: 0, skip, seen: vec![] }
}

impl Ticker for Run {
    fn next(&mut self) -> Option<Tick> {
        self.made += 1;
        let on = if self.made % 2 == 1 { 0xF0 } else { 0x0F };
        (self.made <= self.steps).then(|| Tick { window: W, black: vec![on; 4] })
    }
    fn wait(&mut self, phase: Phase) -> bool {
        self.skip != Some((self.made, phase))
    }
    fn shown(&mut self, tick: &Tick) {
        self.seen.push(tick.black.clone());
    }
}

fn panel(mode: Mode) -> Panel<Recorder> {
    let mut p = Panel::with_transport(Model::Epd7in5V2, Recorder::default());
    p.restore_shown(mode, &vec![mode.levels() - 1; PIXELS], 0).unwrap();
    p
}

fn count(p: &Panel<Recorder>, line: &str) -> usize {
    p.transport().lines().iter().filter(|l| l.as_str() == line).count()
}

#[test]
fn voltages_are_off_between_steps_and_supply_at_the_end() {
    let mut p = panel(Mode::Mono);
    assert_eq!(p.run_ticks(&mut run(5, None)).unwrap(), 5);
    assert_eq!(p.partials(), 5);
    let log = p.transport().lines();
    assert_eq!((count(&p, "pwr 1"), log.last().unwrap().as_str()), (1, "pwr 0"));
    // Every refresh (12) lies between voltages on (04) and off (02).
    let order: Vec<_> = log.iter().filter(|l| ["cmd 04", "cmd 12", "cmd 02"].contains(&l.as_str())).collect();
    assert_eq!(order.len(), 2 + 5 * 3 + 1, "{log:?}");
    assert!(order[2..17].chunks(3).all(|c| c == ["cmd 04", "cmd 12", "cmd 02"]));
}

#[test]
fn next_partial_refresh_starts_from_the_last_step() {
    let mut p = panel(Mode::Mono);
    p.run_ticks(&mut run(3, None)).unwrap();
    let mut now = vec![1; PIXELS];
    for y in 100..102 {
        for x in [80, 81, 82, 83, 88, 89, 90, 91] {
            now[y * 800 + x] = 0;
        }
    }
    // Same frame: nothing outside of an empty list of windows differs.
    assert_eq!(p.show_windows(Mode::Mono, &now, &[]).unwrap(), 0);
}

#[test]
fn dropped_steps_do_not_refresh() {
    for phase in [Phase::Power, Phase::Drive] {
        let mut p = panel(Mode::Mono);
        let mut r = run(4, Some((2, phase)));
        assert_eq!(p.run_ticks(&mut r).unwrap(), 3);
        assert_eq!(r.seen.len(), 3);
        assert_eq!(count(&p, "cmd 12"), 3);
    }
}

#[test]
fn unknown_image_color_and_gray_are_refused() {
    let mut p = Panel::with_transport(Model::Epd7in5V2, Recorder::default());
    let unknown = p.run_ticks(&mut run(1, None));
    assert!(matches!(unknown, Err(Error::NeedsFull(NeedsFull::UnknownImage))));
    let mut p = Panel::with_transport(Model::Epd7in3e, Recorder::default());
    assert!(matches!(p.run_ticks(&mut run(1, None)), Err(Error::NeedsFull(NeedsFull::Model))));
    let mut p = Panel::with_transport(Model::Epd7in5V2, Recorder::default());
    p.restore_shown(Mode::Gray4, &vec![1; PIXELS], 0).unwrap();
    assert!(matches!(p.run_ticks(&mut run(1, None)), Err(Error::NeedsFull(NeedsFull::Gray))));
    assert!(!p.transport().powered);
}

#[test]
fn a_stuck_panel_loses_power() {
    let mut p = panel(Mode::Mono);
    p.transport_mut().busy_reads = usize::MAX;
    assert!(matches!(p.run_ticks(&mut run(1, None)), Err(Error::BusyTimeout)));
    assert!(!p.transport().powered);
}
