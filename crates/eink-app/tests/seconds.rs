//! Uhr im Sekundentakt mit gestellter Uhr und gespieltem Panel.

use std::cell::Cell as Slot;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eink_app::engine::{Core, Job, Msg};
use eink_app::seconds::{digits, fit, next_full, Atlas, Pace, Plan, Progress, Run};
use eink_app::How;
use eink_core::ports::PortError;
use eink_core::testing::FakeClock;
use eink_core::*;
use eink_panel::{Phase, Ticker};
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde_json::json;

const MS: Duration = Duration::from_millis(1);

fn berlin() -> TimeZone {
    TimeZone::get("Europe/Berlin").unwrap()
}

fn wall(t: Timestamp) -> String {
    t.to_zoned(berlin()).strftime("%H:%M:%S").to_string()
}

fn read(d: &[u8; 6]) -> String {
    format!("{}{}:{}{}:{}{}", d[0], d[1], d[2], d[3], d[4], d[5])
}

struct Script {
    clock: Arc<FakeClock>,
    /// Ab hier liegt ein anderer Auftrag vor.
    halt: Option<Duration>,
    reports: Vec<Progress>,
}

impl Pace for Script {
    fn now(&self) -> Timestamp {
        self.clock.now()
    }

    fn rest(&mut self, d: Duration) -> bool {
        let left = self.halt.map(|h| h.saturating_sub(self.clock.mono()));
        self.clock.advance(d.min(left.unwrap_or(d)));
        left.is_none_or(|l| l > d)
    }

    fn report(&mut self, p: Progress) {
        self.reports.push(p);
    }
}

/// Dauer von Übertragen, Spannung und Treiben.
type Speed = [u64; 3];
const FAST: Speed = [40, 100, 400];
const OVER_GRAY: Speed = [40, 100, 1400];

/// Spielt das Panel. Je Takt: Zeitpunkt des Treibens und gezeigte Uhrzeit.
fn play(plan: Plan, clock: &Arc<FakeClock>, speed: Speed, halt: Option<Duration>) -> (Vec<(Timestamp, String)>, Vec<Progress>) {
    let slow = Slot::new(0);
    play_with(plan, clock, speed, halt, &slow)
}

fn play_with(plan: Plan, clock: &Arc<FakeClock>, speed: Speed, halt: Option<Duration>, slow_at: &Slot<u32>) -> (Vec<(Timestamp, String)>, Vec<Progress>) {
    let mut frame = plan.atlas.frame(&plan.digits);
    let atlas = plan.atlas.clone();
    let mut run = Run::new(plan, Script { clock: clock.clone(), halt, reports: vec![] });
    let mut out = Vec::new();
    while let Some(tick) = run.next() {
        assert!(tick.window.x0 % 8 == 0 && tick.window.x1 % 8 == 0);
        clock.advance(MS * speed[0] as u32);
        if slow_at.get() == out.len() as u32 && slow_at.get() > 0 {
            // Der Rahmen war mit etwas anderem beschäftigt.
            clock.advance(Duration::from_millis(3300));
            slow_at.set(0);
        }
        if !run.wait(Phase::Power) {
            continue;
        }
        clock.advance(MS * speed[1] as u32);
        if !run.wait(Phase::Drive) {
            continue;
        }
        let at = clock.now();
        clock.advance(MS * speed[2] as u32);
        let w = tick.window;
        for (i, p) in (w.y0..w.y1).flat_map(|y| (w.x0..w.x1).map(move |x| y * 800 + x)).enumerate() {
            frame.pixels[p] = if tick.black[i / 8] >> (7 - i % 8) & 1 == 1 { 0 } else { frame.mode.levels() - 1 };
        }
        run.shown(&tick);
        let p = run.progress();
        run.pace.reports.push(p);
        assert_eq!(frame, atlas.frame(&p.digits), "das Panel zeigt, was gemeldet wird");
        out.push((at, read(&p.digits)));
    }
    let last = run.progress();
    let mut reports = run.pace.reports;
    reports.push(last);
    (out, reports)
}

fn atlas() -> Arc<Atlas> {
    let mut r = Rig::new("2027-03-01T10:07:00+01:00", vec![clock_at(40)]);
    r.wish(1, SecondsFor::Hour).unwrap();
    r.start().atlas
}

fn plan(clock: &FakeClock, step: u32, secs: i64) -> Plan {
    let now = clock.now();
    let end = Timestamp::from_second(now.as_second() + secs).unwrap();
    Plan { atlas: atlas(), tz: berlin(), digits: digits(now, &berlin()), step, end, cost: Duration::from_millis(550) }
}

/// Jeder Takt zeigt die Sekunde, in der er beginnt, höchstens eine halbe zu spät.
fn honest(ticks: &[(Timestamp, String)]) {
    for (at, shown) in ticks {
        assert_eq!(&wall(*at), shown);
        assert!(at.subsec_millisecond() <= 500, "{at}");
    }
}

#[test]
fn every_step_shows_only_its_own_seconds() {
    for step in [1, 5, 10, 30] {
        let clock = Arc::new(FakeClock::at("2027-03-01T10:58:57.300+01:00"));
        let (ticks, _) = play(plan(&clock, step, 183), &clock, FAST, None);
        honest(&ticks);
        assert!(ticks.iter().all(|t| t.0.as_second() % i64::from(step) == 0));
        let gaps: Vec<_> = ticks.windows(2).map(|w| w[1].0.as_second() - w[0].0.as_second()).collect();
        assert!(gaps.iter().all(|g| *g == i64::from(step)), "{step}: {gaps:?}");
        assert!(ticks.len() as u32 >= 183 / step - 1, "{step}: {}", ticks.len());
        assert!(ticks.iter().any(|t| t.1 == "11:00:00"), "Minuten- und Stundenwechsel");
    }
}

#[test]
fn midnight_and_both_clock_changes() {
    for (from, has, never) in [
        ("2027-03-01T23:59:55+01:00", "00:00:00", "24:00:00"),
        ("2027-03-28T01:59:55+01:00", "03:00:00", "02:00:00"),
        ("2027-10-31T02:59:55+02:00", "02:00:00", "03:00:00"),
    ] {
        let clock = Arc::new(FakeClock::at(from));
        let (ticks, _) = play(plan(&clock, 1, 12), &clock, FAST, None);
        honest(&ticks);
        assert!(ticks.iter().any(|t| t.1 == has) && ticks.iter().all(|t| t.1 != never), "{ticks:?}");
        assert!(ticks.len() >= 11);
    }
}

#[test]
fn missed_seconds_are_left_out_and_one_delay_changes_nothing() {
    let clock = Arc::new(FakeClock::at("2027-03-01T10:07:00.100+01:00"));
    let (ticks, all) = play_with(plan(&clock, 1, 30), &clock, FAST, None, &Slot::new(10));
    honest(&ticks);
    let gaps: Vec<_> = ticks.windows(2).map(|w| w[1].0.as_second() - w[0].0.as_second()).collect();
    assert_eq!(gaps.iter().filter(|g| **g != 1).count(), 1, "{gaps:?}");
    assert!(all.iter().map(|p| p.skipped).sum::<u32>() >= 1);
    assert_eq!(all.last().unwrap().actual, 1);
}

#[test]
fn a_slow_panel_ticks_every_two_seconds() {
    let clock = Arc::new(FakeClock::at("2027-03-01T10:07:00.100+01:00"));
    let (ticks, all) = play(plan(&clock, 1, 60), &clock, OVER_GRAY, None);
    honest(&ticks);
    assert_eq!(all.last().unwrap().actual, 2);
    let late = &ticks[2..];
    assert!(late.windows(2).all(|w| w[1].0.as_second() - w[0].0.as_second() == 2), "{ticks:?}");
    assert_eq!([fit(1, MS * 550), fit(1, MS * 1540), fit(5, MS * 1540), fit(1, MS * 6500)], [1, 2, 5, 10]);
}

#[test]
fn another_job_ends_the_run_within_a_second() {
    for step in [1, 30] {
        let clock = Arc::new(FakeClock::at("2027-03-01T10:07:00.100+01:00"));
        let halt = clock.mono() + Duration::from_millis(12_345);
        play(plan(&clock, step, 600), &clock, FAST, Some(halt));
        assert!(clock.mono() < halt + Duration::from_secs(1), "{step}");
    }
}

#[test]
fn full_refresh_on_every_tenth_minute() {
    let next = |t: &str| wall(next_full(t.parse().unwrap(), &berlin()));
    assert_eq!(next("2027-03-01T10:03:20+01:00"), "10:10:00");
    assert_eq!(next("2027-03-01T10:07:00+01:00"), "10:20:00");
    assert_eq!(next("2027-03-01T10:10:00+01:00"), "10:20:00");
}

// Mit der Engine

struct Rig {
    core: Core,
    clock: Arc<FakeClock>,
    store: Store,
    dir: PathBuf,
    /// Uhrzeit und Art jedes normalen Bilds.
    shown: Vec<(String, How)>,
    ticks: Vec<(Timestamp, String)>,
    speed: Speed,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn clock_at(y: i32) -> serde_json::Value {
    json!({"id":format!("u{y}"),"type":"widget_clock","x":80,"y":y,"width":600,"height":160,"rotation":0,"zIndex":2,
        "locked":false,"visible":true,"properties":{"layout":"digital_large","tickMinutes":5,"fontSize":100}})
}

impl Rig {
    fn new(at: &str, elements: Vec<serde_json::Value>) -> Rig {
        Self::with(at, elements, settings::DISPLAY_7IN5_V2)
    }

    fn with(at: &str, elements: Vec<serde_json::Value>, kind: &str) -> Rig {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("eink-seconds-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let clock = Arc::new(FakeClock::at(at));
        let elements = serde_json::from_value(json!(elements)).unwrap();
        let d = store.create_design("Test", elements, Canvas::default(), clock.now()).unwrap();
        store.activate(&d.id).unwrap();
        store
            .edit_settings(|s| {
                s.display_type = kind.into();
                s.refresh_interval = 3600;
            })
            .unwrap();
        let core = Self::core(&store, &clock, kind);
        let (shown, ticks) = (vec![], vec![]);
        Rig { core, clock, store, dir, shown, ticks, speed: FAST }
    }

    fn core(store: &Store, clock: &Arc<FakeClock>, kind: &str) -> Core {
        let mut core = Core::new(store.clone(), clock.clone(), 120);
        let record = PanelRecord {
            version: 1,
            display_type: kind.into(),
            source: PanelSource::Detected,
            fingerprint: Some("a".into()),
            gray4: None,
            checked: Timestamp::UNIX_EPOCH,
        };
        core.handle(Msg::Found { found: PanelFound::Ready(record), real: true });
        core
    }

    fn wish(&mut self, step: u32, how_long: SecondsFor) -> Result<ClockTicks, PortError> {
        self.core.turn();
        self.ask(Some(SecondsWish { step, how_long, confirm: Some("forever".into()) }))
    }

    fn ask(&mut self, wish: Option<SecondsWish>) -> Result<ClockTicks, PortError> {
        let (reply, rx) = Reply::channel();
        self.core.handle(Msg::Seconds(wish, reply));
        rx.wait(Duration::from_secs(1)).unwrap()
    }

    fn status(&self) -> ClockTicks {
        eink_app::engine::lock(&self.core.shared().view).status.clock.ticks.clone()
    }

    /// Erledigt anstehende normale Bilder.
    fn show(&mut self) -> bool {
        let mut any = false;
        for i in (0..self.core.jobs.len()).rev() {
            if let Job::Show { .. } = &self.core.jobs[i] {
                let Job::Show { how, .. } = self.core.jobs.remove(i) else { unreachable!() };
                self.shown.push((wall(self.clock.now()), how.clone()));
                self.clock.advance(Duration::from_secs(4));
                let r = match how {
                    How::Full => Refreshed::Full,
                    How::Partial(r) => Refreshed::Partial(r.len() as u32),
                };
                self.core.handle(Msg::PanelDone(Ok(r)));
                any = true;
            }
        }
        any
    }

    /// Bis der erste Lauf beginnt.
    fn start(&mut self) -> Plan {
        for _ in 0..20 {
            let sleep = self.core.turn();
            if self.core.jobs.iter().any(|j| matches!(j, Job::Ticks(_))) {
                return self.plan();
            }
            if !self.show() {
                self.clock.advance(sleep.max(MS));
            }
        }
        panic!("keine Takte");
    }

    fn plan(&mut self) -> Plan {
        let at = self.core.jobs.iter().position(|j| matches!(j, Job::Ticks(_))).expect("keine Takte");
        let Job::Ticks(p) = self.core.jobs.remove(at) else { unreachable!() };
        p
    }

    /// Läuft bis zu diesem Zeitpunkt; ein Lauf, der weiterginge, wird angehalten.
    fn run(&mut self, total: Duration) {
        let end = self.clock.mono() + total;
        for _ in 0..100_000 {
            let sleep = self.core.turn();
            if self.show() {
                continue;
            }
            if self.core.jobs.iter().any(|j| matches!(j, Job::Ticks(_))) {
                let plan = self.plan();
                let (ticks, reports) = play(plan, &self.clock, self.speed, Some(end));
                self.ticks.extend(ticks);
                let (last, before) = reports.split_last().unwrap();
                for p in before {
                    self.core.handle(Msg::Ticked(*p));
                }
                self.core.handle(Msg::TicksDone(*last, Ok(())));
            } else {
                self.core.jobs.clear();
                let left = end.saturating_sub(self.clock.mono());
                self.clock.advance(sleep.max(MS).min(left));
            }
            if self.clock.mono() >= end {
                return;
            }
        }
        panic!("kommt nicht voran");
    }

    fn fulls(&self) -> Vec<&str> {
        self.shown.iter().filter(|s| s.1 == How::Full).map(|s| s.0.as_str()).collect()
    }
}

fn minutes(m: u64) -> Duration {
    Duration::from_secs(m * 60)
}

#[test]
fn ten_minutes_run_out_and_everything_is_counted() {
    let mut r = Rig::new("2027-03-01T10:03:00+01:00", vec![clock_at(40)]);
    r.run(minutes(1));
    let s = r.wish(1, SecondsFor::TenMinutes).unwrap();
    assert!(s.seconds && s.possible && s.tick_s == 1);
    r.run(minutes(5));
    let s = r.status();
    assert_eq!((s.seconds, s.actual_s, s.per_day), (true, Some(1), 61_200), "{s:?}");
    r.run(minutes(10));
    honest(&r.ticks);
    let s = r.status();
    assert_eq!((s.seconds, s.actual_s, s.tick_s, s.until), (false, None, 300, None));
    assert_eq!(r.fulls(), ["10:03:00", "10:04:00", "10:10:00", "10:14:00"]);
    let partial = r.shown.len() - r.fulls().len();
    assert!(r.ticks.len() > 560, "{}", r.ticks.len());
    assert_eq!(r.core.wear().totals.partial as usize, r.ticks.len() + partial);
    assert_eq!(r.core.wear().totals.whole(), 4);
}

#[test]
fn quiet_time_pauses_even_forever_and_a_restart_ends_it() {
    let mut r = Rig::new("2027-03-01T22:50:00+01:00", vec![clock_at(40)]);
    r.wish(5, SecondsFor::Forever).unwrap();
    r.run(minutes(8 * 60));
    honest(&r.ticks);
    let at: Vec<_> = r.ticks.iter().map(|t| t.1.as_str()).collect();
    assert!(at.iter().all(|t| *t >= "22:50" && *t < "23:03" || *t >= "06:00:00" && *t < "07:00"), "{:?}", r.fulls());
    assert!(at.contains(&"06:30:00") || at.contains(&"06:29:55"));
    assert!(r.status().seconds && r.status().until.is_none());
    // Neu gestartet, auch nach einem Absturz: aus.
    let mut core = Rig::core(&r.store, &r.clock, settings::DISPLAY_7IN5_V2);
    core.turn();
    std::mem::swap(&mut r.core, &mut core);
    assert_eq!((r.status().seconds, r.status().tick_s), (false, 300));
}

#[test]
fn nothing_is_written_per_tick() {
    let mut r = Rig::new("2027-03-01T10:03:00+01:00", vec![clock_at(40)]);
    r.wish(1, SecondsFor::Forever).unwrap();
    r.run(minutes(12));
    let files = |dir: &PathBuf| {
        let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().is_file()).map(|e| (e.path(), e.metadata().unwrap().modified().unwrap())).collect();
        all.sort();
        all
    };
    let (mut before, n) = (files(&r.dir), r.ticks.len());
    let mut wrote = 0;
    for _ in 0..30 {
        r.run(minutes(1));
        let now = files(&r.dir);
        wrote += u32::from(now != before);
        before = now;
    }
    assert!(r.ticks.len() > n + 1700, "{}", r.ticks.len() - n);
    assert!((2..=6).contains(&wrote), "nur je Vollbild und je Zählerstand alle zehn Minuten: {wrote}");
    let saved: Wear = serde_json::from_slice(&std::fs::read(r.dir.join("wear.json")).unwrap()).unwrap();
    assert!(r.core.wear().totals.partial - saved.totals.partial <= 620);
}

#[test]
fn a_human_goes_first_and_switching_off_leaves_no_seconds() {
    let mut r = Rig::new("2027-03-01T10:03:00+01:00", vec![clock_at(40)]);
    r.wish(1, SecondsFor::Hour).unwrap();
    r.run(minutes(2));
    r.core.turn();
    assert!(r.core.jobs.iter().any(|j| matches!(j, Job::Ticks(_))));
    r.core.jobs.clear();
    let s = r.wish(10, SecondsFor::Hour).unwrap();
    assert_eq!((s.tick_s, s.actual_s), (10, None), "der alte Takt gilt nicht mehr");
    r.core.jobs.clear();
    r.core.handle(Msg::TicksDone(Progress { count: 0, skipped: 0, digits: [1, 0, 0, 5, 0, 0], actual: 1, cost: MS * 540 }, Ok(())));
    r.run(minutes(2));
    r.core.turn();
    r.core.jobs.clear();
    assert!(!r.ask(None).unwrap().seconds);
    r.core.turn();
    assert!(matches!(r.core.jobs[..], [Job::Halt]), "der Lauf soll aufhören");
    r.core.turn();
    assert_eq!(r.core.jobs.len(), 1, "nur einmal");
    let digits = [1, 0, 0, 5, 0, 0];
    let p = Progress { count: 0, skipped: 0, digits, actual: 1, cost: MS * 540 };
    r.core.handle(Msg::TicksDone(p, Ok(())));
    r.core.jobs.clear();
    r.core.turn();
    assert!(matches!(r.core.jobs[..], [Job::Show { how: How::Full, manual: true, .. }]));
    r.show();
    r.core.turn();
    assert!(!r.core.jobs.iter().any(|j| matches!(j, Job::Ticks(_))));
}

#[test]
fn page_changes_go_on_with_the_clock_of_the_new_page() {
    let mut r = Rig::new("2027-03-01T10:03:00+01:00", vec![clock_at(40)]);
    r.wish(1, SecondsFor::Hour).unwrap();
    r.run(minutes(4));
    let two = serde_json::from_value(json!([clock_at(200)])).unwrap();
    let d = r.store.create_design("Zwei", two, Canvas::default(), r.clock.now()).unwrap();
    let show = OverrideShow::Show(Show::Design { id: d.id.clone() });
    r.core.handle(Msg::Show(Some(Override { show, until: None })));
    let n = r.ticks.len();
    r.run(minutes(1));
    assert_eq!(r.fulls(), ["10:03:00", "10:03:34", "10:07:00"]);
    assert!(r.ticks.len() > n + 45);
    assert_eq!(r.status().design.as_deref(), Some(d.id.as_str()));
    honest(&r.ticks);
}

#[test]
fn refused_with_a_reason() {
    let mut r = Rig::with("2027-03-01T10:03:00+01:00", vec![clock_at(40)], settings::DISPLAY_7IN3_E);
    let e = r.wish(1, SecondsFor::Hour).unwrap_err();
    assert!(e.status == 409 && e.message.de.contains("Farbdisplay"), "{e:?}");
    assert!(r.status().options.is_empty() && !r.status().possible);
    let mut r = Rig::new("2027-03-01T23:30:00+01:00", vec![clock_at(40)]);
    assert!(r.wish(1, SecondsFor::Hour).unwrap_err().message.de.contains("Ruhezeit"));
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", vec![]);
    assert!(r.wish(1, SecondsFor::Hour).unwrap_err().message.de.contains("keine Uhr"));
    let mut r = Rig::new("2027-03-01T22:51:00+01:00", vec![clock_at(40)]);
    assert_eq!(r.wish(1, SecondsFor::Evening).unwrap_err().code, "too_late");
    let mut r = Rig::new("2027-03-01T21:00:00+01:00", vec![clock_at(40)]);
    assert_eq!(wall(r.wish(1, SecondsFor::Evening).unwrap().until.unwrap()), "23:00:00");
    let mut tilted = clock_at(40);
    tilted["rotation"] = json!(20);
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", vec![tilted]);
    assert!(r.wish(1, SecondsFor::Hour).unwrap_err().message.de.contains("schräg"));
    r.run(minutes(2));
    assert!(r.ticks.is_empty() && !r.status().seconds);
    assert!(!r.shown.is_empty());
}

#[test]
fn a_failing_panel_ends_the_seconds() {
    let mut r = Rig::new("2027-03-01T10:03:00+01:00", vec![clock_at(40)]);
    r.wish(1, SecondsFor::Forever).unwrap();
    let p = r.start();
    let p = Progress { count: 0, skipped: 0, digits: p.digits, actual: 1, cost: MS * 540 };
    r.core.handle(Msg::TicksDone(p, Err(PanelError::Hardware("hängt".into()))));
    r.run(minutes(5));
    assert!(!r.status().seconds && r.ticks.is_empty());
    assert_eq!(r.fulls(), ["10:03:00", "10:03:34", "10:06:38"], "ein ganzes Bild nach der Pause");
}

#[test]
fn a_clock_every_minute_gets_a_full_refresh_every_quarter() {
    let mut c = clock_at(40);
    c["properties"]["tickMinutes"] = json!(1);
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", vec![c]);
    r.run(minutes(60) + Duration::from_secs(5));
    assert_eq!(r.fulls(), ["10:00:00", "10:15:00", "10:30:00", "10:45:00", "11:00:00"]);
    assert_eq!(r.shown.len(), 61);
    let s = r.status();
    assert_eq!((s.tick_s, s.per_day, s.options.len()), (60, 1020, 5));
}

#[test]
fn a_timer_every_minute_counts_like_a_clock() {
    let timer = |layout: &str, kind: &str| {
        json!({"id":"t","type":"widget_timer","x":80,"y":40,"width":600,"height":160,"rotation":0,"zIndex":2,"locked":false,"visible":true,
            "properties":{"layout":layout,"tickMinutes":1,"targetDate":"2027-04-01T00:00:00","target":{"kind":kind,"date":"2026-04-01"}}})
    };
    for (layout, kind, tick) in [("countdown_large", "date", 60), ("days_only", "date", 0), ("countdown_large", "since", 0)] {
        let mut r = Rig::new("2027-03-01T10:00:00+01:00", vec![timer(layout, kind)]);
        r.run(minutes(1));
        assert_eq!(r.status().tick_s, tick, "{layout} {kind}");
    }
}

#[test]
fn numbers_fit_this_panel() {
    let mut r = Rig::new("2027-03-01T10:03:00+01:00", vec![clock_at(40)]);
    r.run(minutes(1));
    let s = r.status();
    assert_eq!((s.rated, s.left, s.options[0].step), (Some(1_000_000), Some(999_999), 1));
    assert_eq!(s.options[0].per_day, 61_200 / u64::from(s.fastest_s));
    r.speed = OVER_GRAY;
    r.wish(1, SecondsFor::Hour).unwrap();
    r.run(minutes(3));
    r.core.turn();
    let s = r.status();
    assert_eq!((s.fastest_s, s.actual_s, s.per_day, s.options[0].per_day), (2, Some(2), 30_600, 30_600));
}

#[test]
fn a_gray_page_is_black_and_white_while_seconds_run() {
    let mut r = Rig::new("2027-03-01T10:03:00+01:00", vec![clock_at(40)]);
    r.store.edit_prefs(|p| p.panel_mode = PanelChoice::Gray4).unwrap();
    r.run(minutes(1));
    let mode = |r: &Rig| eink_app::engine::lock(&r.core.shared().view).shown.as_ref().unwrap().mode;
    assert_eq!(mode(&r), PanelMode::Gray4);
    assert!(r.status().plain && r.status().fastest_s == 1);
    r.wish(1, SecondsFor::TenMinutes).unwrap();
    r.run(minutes(2));
    assert_eq!(mode(&r), PanelMode::Mono);
    assert!(r.ticks.len() > 80, "{}", r.ticks.len());
    r.ask(None).unwrap();
    r.run(minutes(1));
    assert_eq!(mode(&r), PanelMode::Gray4);
    assert_eq!(r.shown.last().unwrap().1, How::Full);
}

/// Uhr allein, neben anderem und über einer Fläche: Die eingesetzten Ziffern
/// sehen genauso aus wie die ganz gezeichnete Seite.
#[test]
fn inserted_digits_look_like_the_drawn_page() {
    let shape = json!({"id":"s","type":"shape","x":0,"y":0,"width":420,"height":480,"rotation":0,"zIndex":0,"locked":false,"visible":true,"properties":{"fill":"#808080"}});
    let text = json!({"id":"t","type":"text","x":80,"y":300,"width":600,"height":100,"rotation":0,"zIndex":1,"locked":false,"visible":true,"properties":{"text":"Guten Tag"}});
    for elements in [vec![clock_at(40)], vec![clock_at(40), text], vec![shape, clock_at(40)]] {
        let mut r = Rig::new("2027-03-01T10:03:00+01:00", elements.clone());
        r.wish(1, SecondsFor::Hour).unwrap();
        let atlas = r.start().atlas;
        let d: Design = serde_json::from_value(json!({"id":"d","name":"x","version":2,"elements":elements})).unwrap();
        for digit in [1, 7] {
            let whole = eink_render::render(&RenderInput { lang: eink_core::Lang::De,
                page: &Page::Design(Arc::new(d.clone())),
                at: &r.clock.now().to_zoned(berlin()),
                clock_ok: true,
                quiet: false,
                seconds: Some(digit),
                panel: &PanelProfile { gray_levels: eink_app::engine::GRAY_LEVELS.into(), ..PanelProfile::new(PanelMode::Mono) },
                sources: &eink_core::testing::MapSources::default(),
                media: &r.store,
            });
            assert!(whole.frame == atlas.frame(&[digit; 6]), "{} Elemente", elements.len());
        }
    }
}

#[test]
fn a_corrected_clock_keeps_ten_minutes_ten_minutes() {
    let mut r = Rig::new("2027-03-01T10:03:00+01:00", vec![clock_at(40)]);
    let until = r.wish(1, SecondsFor::TenMinutes).unwrap().until.unwrap();
    r.run(minutes(2));
    let hour = jiff::SignedDuration::from_hours(1);
    r.clock.jump_to(r.clock.now() + hour);
    r.run(minutes(1));
    r.core.turn();
    assert_eq!(r.status().until, Some(until + hour));
    honest(&r.ticks);
    r.run(minutes(9));
    r.core.turn();
    assert!(!r.status().seconds);
}
