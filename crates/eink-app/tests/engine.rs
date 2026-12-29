//! Abschnitt 5 des Vertrags mit gestellter Uhr und gespieltem Panel.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eink_app::engine::{lock, Core, Job, Msg};
use eink_app::How;
use eink_core::testing::FakeClock;
use eink_core::*;
use serde_json::json;

struct Rig {
    core: Core,
    clock: Arc<FakeClock>,
    store: Store,
    dir: PathBuf,
    /// Ortszeit, Art und ob ein Mensch es wollte.
    shown: Vec<(String, How, bool)>,
    fetched: Vec<String>,
    wakes: u32,
    offline: bool,
    broken: bool,
    /// Zahnarzt in Minuten nach Mitternacht.
    dentist: i64,
    /// Zuletzt am Panel.
    frame: Option<Arc<Frame>>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn clock_design() -> Vec<Element> {
    serde_json::from_value(json!([
        {"id":"t","type":"text","x":20,"y":300,"width":400,"height":60,"rotation":0,"zIndex":1,
         "locked":false,"visible":true,"properties":{"text":"Hallo","fontSize":40}},
        {"id":"u","type":"widget_clock","x":80,"y":40,"width":400,"height":160,"rotation":0,"zIndex":2,
         "locked":false,"visible":true,"properties":{"layout":"digital_large","tickMinutes":5,"fontSize":100}}
    ]))
    .unwrap()
}

fn text(t: &str) -> Vec<Element> {
    let mut e = clock_design();
    e.truncate(1);
    e[0].properties.insert("text".into(), t.into());
    e
}

fn news() -> Vec<Element> {
    serde_json::from_value(json!([
        {"id":"n","type":"widget_news","x":20,"y":20,"width":700,"height":300,"rotation":0,"zIndex":1,
         "locked":false,"visible":true,"properties":{"feedUrl":"https://example.org/rss","maxItems":3}}
    ]))
    .unwrap()
}

impl Rig {
    fn new(at: &str, elements: Vec<Element>) -> Rig {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("eink-engine-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let clock = Arc::new(FakeClock::at(at));
        let d = store.create_design("Test", elements, Canvas::default(), clock.now()).unwrap();
        store.activate(&d.id).unwrap();
        store
            .edit_settings(|s| {
                s.display_type = settings::DISPLAY_7IN5_V2.into();
                s.refresh_interval = 3600;
            })
            .unwrap();
        Self::on(dir, store, clock)
    }

    fn on(dir: PathBuf, store: Store, clock: Arc<FakeClock>) -> Rig {
        let mut core = Core::new(store.clone(), clock.clone(), 120);
        core.handle(Msg::Found { found: PanelFound::Ready(record("a")), real: true });
        let (shown, fetched) = (vec![], vec![]);
        Rig { core, clock, store, dir, shown, fetched, wakes: 0, offline: false, broken: false, dentist: 15 * 60, frame: None }
    }

    /// Programm neu gestartet, die Dateien bleiben.
    fn restart(mut self, clean: bool) -> Rig {
        if clean {
            self.core.handle(Msg::Stop);
            self.core.shutdown();
        }
        let dir = std::mem::take(&mut self.dir);
        let store = Store::open(&dir).unwrap();
        Self::on(dir, store, self.clock.clone())
    }

    fn local(&self) -> String {
        let tz = jiff::tz::TimeZone::get("Europe/Berlin").unwrap();
        self.clock.now().to_zoned(tz).strftime("%d. %H:%M:%S").to_string()
    }

    fn jobs(&mut self) -> bool {
        let jobs = std::mem::take(&mut self.core.jobs);
        let any = !jobs.is_empty();
        for job in jobs {
            match job {
                Job::Fetch(keys) => {
                    self.clock.advance(Duration::from_secs(2));
                    for k in keys {
                        self.fetched.push(self.local());
                        let item = NewsItem { title: "Neu".into(), summary: String::new(), published: None };
                        let r = match (self.offline, &k) {
                            (true, _) => Err(FetchError::Offline),
                            (_, SourceKey::News { .. }) => Ok(SourceData::News(vec![item])),
                            (_, SourceKey::Weather { .. }) => Ok(SourceData::Weather(self.weather())),
                            (_, SourceKey::Calendar { .. }) => Ok(SourceData::Calendar(self.events())),
                            _ => Err(FetchError::Invalid),
                        };
                        lock(&self.core.shared().mailbox).push((k, r, None));
                    }
                    self.core.handle(Msg::Fetched);
                    self.wakes += 1;
                }
                Job::Show { how, manual, frame } => {
                    self.check(&frame, &how);
                    self.shown.push((self.local(), how.clone(), manual));
                    self.clock.advance(Duration::from_secs(4));
                    let r = match how {
                        _ if self.broken => Err(PanelError::Hardware("kein Strom".into())),
                        How::Full => Ok(Refreshed::Full),
                        How::Partial(r) => Ok(Refreshed::Partial(r.len() as u32)),
                    };
                    self.core.handle(Msg::PanelDone(r));
                    self.wakes += 1;
                }
                Job::Ticks(_) | Job::Malen(_) | Job::Halt => unreachable!("nur in seconds.rs"),
                Job::Detect => {}
            }
        }
        any
    }

    /// Jede Stunde anders.
    fn weather(&self) -> Weather {
        let z = self.clock.now().to_zoned(jiff::tz::TimeZone::get("Europe/Berlin").unwrap());
        let day = |i: i64| WeatherDay {
            date: z.date().checked_add(jiff::Span::new().days(i)).unwrap(),
            min: 1.0, max: 9.0 + i as f64, code: 61, rain_mm: None,
        };
        Weather {
            temp: 5.0 + f64::from(z.hour()), feels_like: None, code: 3, humidity: None, wind_kmh: None,
            sunrise: None, sunset: None, daily: (0..5).map(day).collect(), hourly: vec![],
        }
    }

    fn events(&self) -> Vec<Event> {
        let z = self.clock.now().to_zoned(jiff::tz::TimeZone::get("Europe/Berlin").unwrap());
        let midnight = z.start_of_day().unwrap().timestamp();
        let event = |title: &str, minute: i64| {
            let start = midnight + jiff::SignedDuration::from_mins(minute);
            let when = EventTime::Timed { start, end: start + jiff::SignedDuration::from_hours(1) };
            Event { uid: title.into(), title: title.into(), location: String::new(), when }
        };
        vec![event("Zahnarzt", self.dentist), event("Chor", 19 * 60 + 32), event("Müll", 24 * 60 + 7 * 60)]
    }

    /// Eine Teilaktualisierung ändert nur ihre Fenster und nie Grau, sonst
    /// lehnt das Panel sie ab.
    fn check(&mut self, frame: &Arc<Frame>, how: &How) {
        if let (How::Partial(rects), Some(old)) = (how, &self.frame) {
            let inside = |x: u32, y: u32| rects.iter().any(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
            for (i, (a, b)) in frame.pixels.iter().zip(&old.pixels).enumerate() {
                match inside(i as u32 % 800, i as u32 / 800) {
                    true => assert!([a, b].iter().all(|p| [0, 3].contains(*p)), "Grau im Fenster"),
                    false => assert_eq!(a, b, "Änderung außerhalb der Fenster"),
                }
            }
        }
        self.frame = Some(frame.clone());
    }

    fn settle(&mut self) -> Duration {
        for _ in 0..50 {
            let sleep = self.core.turn();
            if !self.jobs() {
                return sleep;
            }
        }
        panic!("kommt nicht zur Ruhe");
    }

    fn run(&mut self, total: Duration) {
        let end = self.clock.mono() + total;
        // Nach jedem Vorschaubild meldet sich die Engine sofort wieder, damit
        // Wichtigeres dazwischenkommt. Das endet mit dem letzten Bild.
        let mut again = 0;
        loop {
            let sleep = self.settle();
            let left = end.saturating_sub(self.clock.mono());
            if left.is_zero() {
                return;
            }
            if sleep.is_zero() {
                again += 1;
                assert!(again < 20, "dreht sich im Kreis um {}", self.local());
                continue;
            }
            again = 0;
            self.clock.advance(sleep.min(left));
            self.wakes += 1;
        }
    }

    fn hours(&mut self, h: u64) {
        self.run(Duration::from_secs(h * 3600));
    }

    fn fulls(&self) -> Vec<&str> {
        self.shown.iter().filter(|s| s.1 == How::Full).map(|s| s.0.as_str()).collect()
    }

    fn show(&mut self, s: OverrideShow, until: Option<jiff::Timestamp>) {
        self.core.handle(Msg::Show(Some(Override { show: s, until })));
    }
}

fn record(fingerprint: &str) -> PanelRecord {
    PanelRecord {
        version: 1,
        display_type: settings::DISPLAY_7IN5_V2.into(),
        source: PanelSource::Detected,
        fingerprint: Some(fingerprint.into()),
        gray4: Some(Gray4Source::Registers),
        checked: jiff::Timestamp::UNIX_EPOCH,
    }
}

#[test]
fn static_page_costs_one_refresh_a_day_and_few_wakeups() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.hours(24);
    assert_eq!(r.shown.len(), 1, "{:?}", r.shown);
    assert!(r.wakes <= 6 * 24, "{} Aufwachvorgänge", r.wakes);
    r.hours(1);
    assert_eq!(r.shown.len(), 2, "Pflege nach 24 Stunden: {:?}", r.shown);
}

#[test]
fn data_page_stays_under_six_wakeups_an_hour() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", news());
    r.hours(1);
    r.wakes = 0;
    r.hours(20);
    assert!(r.wakes <= 6 * 20, "{} Aufwachvorgänge", r.wakes);
    assert_eq!(r.shown.len(), 1);
    assert!((20..=23).contains(&r.fetched.len()), "{:?}", r.fetched);
}

#[test]
fn clock_ticks_partially_with_full_refresh_once_an_hour() {
    let mut r = Rig::new("2027-03-01T10:07:00+01:00", clock_design());
    r.run(Duration::from_secs(2 * 3600));
    assert_eq!(r.fulls(), ["01. 10:07:00", "01. 11:00:00", "01. 12:00:00"]);
    let mut row = 0;
    for (_, how, _) in &r.shown {
        row = if *how == How::Full { 0 } else { row + 1 };
        assert!(row <= 11);
    }
    assert_eq!(r.shown.len(), 25, "{:?}", r.shown);
    let w = r.core.wear();
    assert_eq!((w.totals.gray, w.totals.partial), (3, 22));
}

#[test]
fn a_fresh_picture_is_not_refreshed_again_at_the_next_hour() {
    let mut r = Rig::new("2027-03-01T10:50:00+01:00", clock_design());
    r.run(Duration::from_secs(50 * 60));
    assert_eq!(r.fulls(), ["01. 10:50:00"]);
    assert!(r.shown.len() > 8, "{:?}", r.shown);
}

#[test]
fn clock_rests_at_night_without_general_quiet_time() {
    let mut r = Rig::new("2027-03-01T22:50:00+01:00", clock_design());
    r.run(Duration::from_secs(7 * 3600 + 600));
    let times: Vec<_> = r.shown.iter().map(|s| &s.0[4..]).collect();
    // Letzter Takt 22:55, um 23:00 verschwindet die Uhrzeit, um 06:00 geht es weiter.
    // Um Mitternacht darf das Datum wechseln.
    assert!(times.iter().all(|t| *t < "00:01" || *t >= "06:00" ), "{times:?}");
    assert!(times.iter().any(|t| t.starts_with("23:00")) && times.iter().any(|t| t.starts_with("06:00")));
}

#[test]
fn general_quiet_time_stops_everything() {
    let mut r = Rig::new("2027-03-01T21:00:00+01:00", clock_design());
    r.store.edit_settings(|s| (s.sleep_start, s.sleep_end) = ("22:00".into(), "07:00".into())).unwrap();
    r.hours(12);
    let night: Vec<_> = r.shown.iter().filter(|s| s.0.as_str() > "01. 22:00:30" && s.0.as_str() < "02. 07:00:00").collect();
    assert!(night.is_empty(), "{night:?}");
    assert!(r.shown.iter().any(|s| s.0 == "01. 22:00:00"));
    assert!(r.shown.iter().any(|s| s.0 == "02. 07:00:00"));
}

/// Zähler seit einem Datum; Bezeichnungen wie in `clock_design`.
fn since(unit: &str) -> Vec<Element> {
    let mut e = clock_design().remove(0);
    e.kind = "widget_timer".into();
    e.properties = serde_json::from_value(serde_json::json!({"layout": "days_only", "fontSize": 40, "label": "zusammen",
        "target": {"kind": "since", "date": "2024-02-29", "unit": unit}, "milestones": true})).unwrap();
    vec![e]
}

#[test]
fn a_day_counter_changes_once_a_day_and_waits_for_the_morning() {
    // Über die Umstellung auf Sommerzeit am 28.03.2027.
    let mut r = Rig::new("2027-03-26T12:00:00+01:00", since("days"));
    r.hours(4 * 24);
    let days: Vec<_> = r.shown.iter().skip(1).map(|s| &s.0[..9]).collect();
    assert_eq!(days, ["27. 00:00", "28. 00:00", "29. 00:00", "30. 00:00"], "{:?}", r.shown);

    let mut r = Rig::new("2027-03-26T12:00:00+01:00", since("days"));
    r.store.edit_settings(|s| (s.sleep_start, s.sleep_end) = ("22:00".into(), "07:00".into())).unwrap();
    r.hours(3 * 24);
    assert!(r.shown.iter().all(|s| ("07:00".."22:01").contains(&&s.0[4..9])), "{:?}", r.shown);
    assert_eq!(r.shown.iter().filter(|s| &s.0[4..9] == "07:00").count(), 3, "{:?}", r.shown);

    // In Jahren gezählt gibt es um Mitternacht nichts Neues, nur die tägliche Auffrischung.
    let mut r = Rig::new("2027-03-26T12:00:00+01:00", since("years"));
    r.hours(4 * 24);
    assert!(r.shown.len() == 4 && r.shown.iter().all(|s| &s.0[4..6] != "00"), "{:?}", r.shown);
}

#[test]
fn quiet_time_fetches_nothing_but_a_human_may() {
    let mut r = Rig::new("2027-03-01T21:00:00+01:00", news());
    r.store.edit_settings(|s| (s.sleep_start, s.sleep_end) = ("22:00".into(), "07:00".into())).unwrap();
    r.hours(5);
    assert!(r.fetched.iter().all(|t| t.as_str() < "01. 22:00:10"), "{:?}", r.fetched);
    let d = r.store.create_design("B", text("Nacht"), Canvas::default(), r.clock.now()).unwrap();
    r.show(OverrideShow::Show(Show::Design { id: d.id }), None);
    r.settle();
    assert!(r.shown.last().unwrap().2);
    let n = r.shown.len();
    r.hours(1);
    assert_eq!(r.shown.len(), n);
}

#[test]
fn several_saves_give_one_refresh_after_20_seconds() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.hours(1);
    let id = r.store.active_id().unwrap();
    for t in ["A", "B", "C"] {
        let patch = DesignPatch { elements: Some(text(t)), ..DesignPatch::default() };
        r.store.update_design(&id, patch, r.clock.now()).unwrap();
        r.core.handle(Msg::Changed(Change::Design(id.clone())));
        r.run(Duration::from_secs(10));
    }
    assert_eq!(r.shown.len(), 1);
    r.run(Duration::from_secs(15));
    assert_eq!(r.shown.len(), 2);
}

/// Was auf dem Display nur zu Hause zu sehen ist, weiß der Rahmen auch nach
/// einem Neustart, und im Zweifel gilt es als geheim.
#[test]
fn the_shown_picture_knows_whether_it_is_secret() {
    let secret = |r: &Rig| r.core.shared().view.lock().unwrap().private;
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.run(Duration::from_secs(60));
    assert!(!secret(&r));
    let code = eink_core::Screen::Notice { title: "4827 1935".into(), lines: vec![], qr: None };
    r.core.handle(Msg::Screen(Some(code)));
    r.run(Duration::from_secs(120));
    assert!(secret(&r), "Kopplungscode");
    r.core.handle(Msg::Screen(None));
    r.run(Duration::from_secs(3600));
    assert!(!secret(&r));
    let wifi = serde_json::from_value(serde_json::json!([{ "id": "q", "type": "widget_qr", "x": 100, "y": 100, "width": 200, "height": 200,
        "properties": { "wifi": { "ssid": "Netz", "password": "geheim" } } }])).unwrap();
    let d = r.store.create_design("WLAN", wifi, Canvas::default(), r.clock.now()).unwrap();
    r.show(OverrideShow::Show(Show::Design { id: d.id }), None);
    r.run(Duration::from_secs(120));
    assert!(secret(&r), "WLAN-Code");
    let r = r.restart(true);
    assert!(secret(&r) && r.store.state().private == Some(true));
    let mut state = r.store.state();
    state.private = None;
    r.store.set_state(&state, None).unwrap();
    assert!(secret(&r.restart(false)), "Stand einer älteren Fassung");
}

#[test]
fn show_now_waits_30_seconds_and_survives_a_restart() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.run(Duration::from_secs(10));
    let d = r.store.create_design("B", text("Besuch"), Canvas::default(), r.clock.now()).unwrap();
    let until = r.clock.now() + jiff::SignedDuration::from_hours(2);
    r.show(OverrideShow::Show(Show::Design { id: d.id.clone() }), Some(until));
    r.run(Duration::from_secs(60));
    assert_eq!(r.shown.len(), 2);
    assert_eq!(r.shown[1].0, "01. 10:00:34");
    let mut r = r.restart(true);
    r.run(Duration::from_secs(3600));
    assert!(r.shown.is_empty(), "gleiches Bild, kein Refresh: {:?}", r.shown);
    r.hours(1);
    assert_eq!(r.shown.len(), 1, "Ende von Jetzt anzeigen");
    assert!(r.store.state().over.is_some(), "Abgelaufenes bleibt stehen");
}

#[test]
fn a_hidden_photo_shows_when_a_human_picks_it() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.run(Duration::from_secs(60));
    let jpg = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../eink-core/tests/data/zweifarbig.jpg")).unwrap();
    let name = r.store.add_image("herz.jpg", &jpg, r.clock.now()).unwrap().filename;
    r.store.edit_photos(|b| b.photos.entry(name.clone()).or_default().hidden = true).unwrap();
    r.show(OverrideShow::Show(Show::Photo { name: name.clone() }), None);
    r.run(Duration::from_secs(120));
    assert_eq!(r.page().unwrap().page, Target::Photo(name));
}

#[test]
fn pause_keeps_the_page_and_removes_the_clock() {
    let mut r = Rig::new("2027-03-01T10:01:00+01:00", clock_design());
    r.run(Duration::from_secs(300));
    let until = r.clock.now() + jiff::SignedDuration::from_hours(3);
    r.show(OverrideShow::Hold { hold: true }, Some(until));
    r.run(Duration::from_secs(120));
    let n = r.shown.len();
    r.hours(2);
    assert_eq!(r.shown.len(), n, "{:?}", r.shown);
    r.hours(1);
    assert!(r.shown.len() > n);
}

#[test]
fn crash_with_a_clock_forces_a_full_refresh() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", clock_design());
    r.run(Duration::from_secs(1200));
    let mut r = r.restart(false);
    r.run(Duration::from_secs(300));
    assert_eq!(r.shown[0].1, How::Full);
}

#[test]
fn unsynced_clock_leaves_the_panel_alone() {
    let mut r = Rig::new("1970-01-02T00:00:00Z", clock_design());
    r.clock.set_synced(false);
    r.hours(1);
    assert!(r.shown.is_empty());
    r.clock.jump_to("2027-03-01T10:00:00Z".parse().unwrap());
    r.clock.set_synced(true);
    r.run(Duration::from_secs(60));
    assert_eq!(r.shown.len(), 1);
}

#[test]
fn failing_source_is_retried_after_2_10_30_minutes() {
    let mut r = Rig::new("2027-03-01T10:10:00+01:00", news());
    r.offline = true;
    r.run(Duration::from_secs(45 * 60));
    let minutes: Vec<_> = r.fetched.iter().map(|t| &t[4..9]).collect();
    assert_eq!(minutes, ["10:10", "10:12", "10:22", "10:52"]);
}

#[test]
fn broken_panel_is_retried_with_growing_pauses() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", clock_design());
    r.broken = true;
    r.hours(2);
    let minutes: Vec<_> = r.shown.iter().map(|t| &t.0[4..9]).collect();
    assert_eq!(minutes, ["10:00", "10:01", "10:06", "10:36", "11:36"]);
    assert_eq!(lock(&r.core.shared().view).status.panel.state, PanelState::Error);
    assert_eq!(r.core.wear().totals, Counts::default());
}

fn tell(r: &mut Rig, zurueck: bool) -> Result<(), eink_core::ports::PortError> {
    let (reply, rx) = Reply::channel();
    r.core.handle(Msg::Getauscht { zurueck, reply });
    rx.wait(Duration::from_secs(1)).unwrap()
}

/// „Display getauscht“ von Hand: null, neues Bild, und alles wieder zurück.
#[test]
fn a_new_display_told_by_hand_can_be_taken_back() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.store.leben_start().unwrap();
    r.hours(1);
    let frueher = eink_core::leben::Frueher {
        zaehler: Counts { full: 700, ..Counts::default() },
        stunden: 9,
        starts: 2,
        seit: r.clock.now().as_second() - 40 * 86_400,
    };
    let (w, now) = (r.store.wear(), r.clock.now().as_second());
    r.store.edit_leben(|l| { l.uebernehmen(&frueher, &w, now).unwrap(); Ok(()) }).unwrap();
    r.run(Duration::from_secs(10));
    let serie = r.store.leben().serie;
    let full = |r: &Rig| lock(&r.core.shared().view).status.wear.full;
    tell(&mut r, true).unwrap_err();
    assert_eq!((r.core.wear().totals.gray, full(&r)), (1, 701), "die Anzeige rechnet mit, der eigene Zähler nicht");

    tell(&mut r, false).unwrap();
    assert_eq!((full(&r), r.store.wear().totals), (0, Counts::default()));
    r.run(Duration::from_secs(60));
    assert_eq!((r.shown.len(), full(&r)), (2, 1), "ein frisches Bild auf dem neuen Display");
    let l = r.store.leben();
    assert!(l.serie != serie && l.beginn == eink_core::leben::Beginn::Display);

    // Auch nach einem Neustart noch rückgängig, das neue Bild kommt dazu.
    let diary = |r: &Rig| r.store.diary().periods.values().filter_map(|p| Some(p.get("panel_full")?.n)).sum::<u64>();
    let mut r = r.restart(true);
    let counted = diary(&r);
    tell(&mut r, true).unwrap();
    assert_eq!((full(&r), r.core.wear().totals.gray, r.store.wear().totals.gray), (702, 2, 2));
    assert_eq!((r.store.leben().serie, diary(&r)), (serie, counted));
    assert_eq!(tell(&mut r, true).unwrap_err().code, "vorbei");
}

/// Neue Karte: `wear.json` und `leben.json` fehlen, der Server bringt den Rest.
#[test]
fn a_new_card_starts_a_series_of_its_own() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.store.leben_start().unwrap();
    r.hours(1);
    let old = r.store.leben();
    // Zurücksetzen behält beide Dateien: dieselbe Zählung geht weiter.
    let r = r.restart(true);
    r.store.leben_start().unwrap();
    assert_eq!((&r.store.leben().serie, r.store.leben().starts), (&old.serie, 2));
    let card = Rig::new("2027-03-02T10:00:00+01:00", text("Hallo"));
    card.store.leben_start().unwrap();
    let new = card.store.leben();
    assert!(new.serie != old.serie && new.serie.len() == 32 && new.beginn == eink_core::leben::Beginn::Karte);
}

#[test]
fn swapped_panel_starts_a_new_counter() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.hours(1);
    assert_eq!(r.core.wear().totals.gray, 1);
    r.core.handle(Msg::Found { found: PanelFound::Ready(record("b")), real: true });
    r.run(Duration::from_secs(10));
    assert_eq!(r.core.wear().totals.gray, 1, "nur das neue Bild");
    assert_eq!(r.shown.len(), 2);
    assert_eq!(r.store.leben().beginn, eink_core::leben::Beginn::Display);
    let old = std::fs::read_dir(&r.dir).unwrap().flatten();
    assert_eq!(old.filter(|f| f.file_name().to_string_lossy().starts_with("wear-")).count(), 1);
}

#[test]
fn nothing_is_driven_until_a_human_chose_the_panel() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    let found = PanelFound::Choose { reason: "?".into() };
    r.core.handle(Msg::Found { found, real: true });
    r.hours(1);
    assert!(r.shown.is_empty());
}

#[test]
fn newer_preview_replaces_the_waiting_one() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    let mut ask = |client: &str, page| {
        let (reply, rx) = Reply::channel();
        let req = RenderRequest { page, at: None, mode: Some(PanelMode::Color6), client_id: client.into(), wait_sources: false };
        r.core.handle(Msg::Render(req, reply));
        rx
    };
    let (a, b, c) = (ask("x", PageRef::PlanAt), ask("x", PageRef::PlanAt), ask("y", PageRef::PlanAt));
    r.settle();
    r.settle();
    assert!(a.wait(Duration::ZERO).is_none());
    let b = b.wait(Duration::ZERO).unwrap();
    assert_eq!(b.frame.mode, PanelMode::Color6);
    assert!(b.resolved.is_some() && c.wait(Duration::ZERO).is_some());
}

#[test]
fn stop_waits_for_the_running_image() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("Hallo"));
    r.core.turn();
    r.core.handle(Msg::Stop);
    assert!(!r.core.stopped());
    r.core.handle(Msg::PanelDone(Ok(Refreshed::Full)));
    assert!(r.core.stopped());
}

// --- Vorschaubilder ---

fn thumbs(r: &Rig) -> std::collections::BTreeMap<String, Thumb> {
    lock(&r.core.shared().thumbs).list()
}

fn page(r: &Rig) -> String {
    format!("design:{}", r.store.active_id().unwrap())
}

#[test]
fn thumbs_are_made_when_idle_and_only_again_when_something_changed() {
    let mut r = Rig::new("2027-03-10T09:00[Europe/Berlin]", text("Hallo"));
    // Erst das Panel, dann das Vorschaubild.
    r.core.turn();
    assert_eq!(r.core.jobs.len(), 1);
    assert!(thumbs(&r).is_empty());
    r.settle();
    let name = page(&r);
    let first = thumbs(&r)[&name].clone();
    assert!(first.fresh && first.v.ends_with("-0"), "Text gilt jeden Tag: {first:?}");

    // Neuer Tag, neues Programm: gleiches Bild, nichts wird geschrieben.
    let (_, path) = lock(&r.core.shared().thumbs).file(&name).unwrap();
    let written = std::fs::metadata(&path).unwrap().modified().unwrap();
    r.hours(30);
    let mut r = r.restart(true);
    assert!(!thumbs(&r)[&name].fresh);
    r.settle();
    assert_eq!(thumbs(&r)[&name], first);
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), written);

    // Gespeichert: Das alte Bild bleibt abrufbar, bis das neue da ist.
    let id = r.store.active_id().unwrap();
    let mut d = (*r.store.design(&id).unwrap()).clone();
    d.elements = text("Neu");
    r.store.update_design(&id, eink_core::store::DesignPatch { elements: Some(d.elements), ..Default::default() }, r.clock.now()).unwrap();
    lock(&r.core.shared().thumbs).doubt(Some(&name));
    r.core.handle(Msg::Changed(Change::Design(id)));
    assert!(!thumbs(&r)[&name].fresh && path.exists());
    r.run(Duration::from_secs(1));
    let second = thumbs(&r)[&name].clone();
    assert!(second.fresh && second.v != first.v && !path.exists());
}

#[test]
fn thumbs_follow_the_day_and_missing_data_but_never_wait() {
    let mut r = Rig::new("2027-03-10T09:00[Europe/Berlin]", news());
    r.settle();
    let name = page(&r);
    let monday = thumbs(&r)[&name].v.clone();
    assert!(monday.ends_with("-20270310"));
    r.hours(16);
    assert!(thumbs(&r)[&name].v.ends_with("-20270311"));

    // Eine zweite Seite, die nie am Panel war: erst leer, nach dem Abruf mit Daten.
    let mut e = news();
    e[0].properties.insert("feedUrl".into(), "https://example.org/andere".into());
    let d = r.store.create_design("Zweite", e, Canvas::default(), r.clock.now()).unwrap();
    r.core.handle(Msg::Changed(Change::Design(d.id.clone())));
    r.clock.advance(Duration::from_secs(1));
    let name = format!("design:{}", d.id);
    r.core.turn();
    let empty = thumbs(&r)[&name].v.clone();
    assert!(r.core.jobs.iter().any(|j| matches!(j, Job::Fetch(_))));
    r.settle();
    assert_ne!(thumbs(&r)[&name].v, empty);

    r.store.delete_design(&d.id).unwrap();
    r.core.handle(Msg::Changed(Change::Design(d.id)));
    r.run(Duration::from_secs(1));
    assert!(!thumbs(&r).contains_key(&name));
}

#[test]
fn someone_waiting_goes_before_thumbs() {
    let mut r = Rig::new("2027-03-10T09:00[Europe/Berlin]", text("Hallo"));
    r.settle();
    let mut elements = text("Foto");
    elements[0].kind = "image".into();
    elements[0].properties = serde_json::from_value(json!({"image": "gibt-es-nicht.jpg"})).unwrap();
    let d = r.store.create_design("Foto", elements, Canvas::default(), r.clock.now()).unwrap();
    let name = format!("design:{}", d.id);
    r.core.handle(Msg::Changed(Change::Design(d.id.clone())));
    r.clock.advance(Duration::from_secs(1));

    // Die Anfrage steckt noch in der Leitung: Das halbe Bild wird verworfen.
    let shared = r.core.shared();
    shared.waiting.store(1, Ordering::SeqCst);
    assert_eq!(r.core.turn(), Duration::ZERO);
    assert!(!thumbs(&r).contains_key(&name));

    // Sie kommt an und ist vor dem Vorschaubild fertig.
    let (reply, rx) = Reply::channel();
    let req = RenderRequest {
        page: PageRef::Design(d.id),
        at: None,
        mode: None,
        client_id: "a".into(),
        wait_sources: false,
    };
    r.core.handle(Msg::Render(req, reply));
    assert_eq!(shared.waiting.load(Ordering::SeqCst), 0);
    r.core.turn();
    assert!(rx.wait(Duration::ZERO).is_some());
    r.settle();
    assert!(thumbs(&r)[&name].fresh);
}

#[test]
fn saving_what_the_editor_just_showed_needs_no_second_drawing() {
    let mut r = Rig::new("2027-03-10T09:00[Europe/Berlin]", text("Hallo"));
    r.settle();
    let id = r.store.active_id().unwrap();
    let mut d = (*r.store.design(&id).unwrap()).clone();
    d.elements = text("Aus dem Editor");
    let (reply, _rx) = Reply::channel();
    let req = RenderRequest {
        page: PageRef::Inline(d.clone()),
        at: None,
        mode: None,
        client_id: "a".into(),
        wait_sources: false,
    };
    r.core.handle(Msg::Render(req, reply));
    r.core.turn();
    r.store.update_design(&id, eink_core::store::DesignPatch { elements: Some(d.elements), ..Default::default() }, r.clock.now()).unwrap();
    r.core.handle(Msg::Changed(Change::Design(id)));
    r.clock.advance(Duration::from_secs(1));
    // Würde gezeichnet, bräche es wegen der wartenden Anfrage ab.
    r.core.shared().waiting.store(1, Ordering::SeqCst);
    r.core.turn();
    assert!(thumbs(&r)[&page(&r)].fresh);
}

/// Entscheidung 25: Uhr auf Farbe im eigenen Takt, nachts Ruhe, jeder Wechsel zählt.
#[test]
fn clock_on_color_ticks_with_full_refreshes_and_rests_at_night() {
    let mut e = clock_design();
    e[1].properties.insert("colorTickMinutes".into(), json!(15));
    let mut r = Rig::new("2027-03-01T20:02:00Z", e);
    let color = PanelRecord { display_type: settings::DISPLAY_7IN3_E.into(), gray4: None, ..record("c") };
    r.core.handle(Msg::Found { found: PanelFound::Ready(color), real: true });
    r.hours(1);
    assert!((4..=6).contains(&r.shown.len()), "{:?}", r.shown);
    assert!(r.shown.iter().all(|(_, how, _)| *how == How::Full), "{:?}", r.shown);
    assert_eq!(r.core.wear().totals.full, r.shown.len() as u64);
    r.hours(1);
    r.shown.clear();
    // 23:02 bis 05:02: nur der Datumswechsel um Mitternacht.
    r.hours(6);
    assert!(r.shown.len() <= 2, "{:?}", r.shown);
    r.shown.clear();
    r.hours(2);
    assert!(r.shown.len() >= 4 && r.shown[0].0.contains("06:0"), "{:?}", r.shown);
}

#[test]
fn text_of_a_widget_waits_for_its_source() {
    let mut r = Rig::new("2027-03-01T08:00:00Z", text("a"));
    r.settle();
    let mut ask = |kind: &str, p: serde_json::Value| {
        let (reply, rx) = Reply::channel();
        r.core.handle(Msg::Text(kind.into(), p.as_object().unwrap().clone(), reply));
        r.settle();
        rx.wait(Duration::from_secs(1)).flatten()
    };
    let news = ask("widget_news", json!({"feedUrl":"https://example.org/rss","maxItems":3}));
    assert!(news.is_some_and(|t| t.contains("Neu")));
    assert_eq!(ask("shape", json!({})), None);
}

/// Ein Farbbild je Takt soll die Karte nicht beschreiben, und nach einem
/// Absturz darf der Rahmen dem alten Bild auf der Karte nicht glauben.
#[test]
fn clock_on_color_spares_the_card_and_survives_a_crash() {
    let mut e = clock_design();
    e[1].properties.insert("colorTickMinutes".into(), json!(15));
    let mut r = Rig::new("2027-03-01T10:02:00Z", e);
    let color = PanelRecord { display_type: settings::DISPLAY_7IN3_E.into(), gray4: None, ..record("c") };
    let found = Msg::Found { found: PanelFound::Ready(color), real: true };
    r.core.handle(found);
    r.hours(1);
    assert!(r.shown.len() >= 4);
    assert!(r.store.last_frame().is_none(), "nach jedem Takt geschrieben");
    assert!(!r.store.wear().clean, "ein Absturz bliebe unbemerkt");
    r.core.shutdown();
    let saved = r.store.last_frame().expect("beim Beenden gesichert");
    assert_eq!(Some(saved.hash().to_string()), r.store.state().frame);
    assert!(r.store.wear().clean);
}

#[test]
fn a_greeting_refreshes_only_at_its_edges_and_never_at_night() {
    let mut page = text("Hallo");
    page[0].properties.insert("variants".into(), serde_json::json!([
        { "from": "05:00", "to": "11:00", "texts": ["Guten Morgen"] },
        { "from": "11:00", "to": "14:00", "texts": ["Mahlzeit"] },
        { "from": "14:00", "to": "18:00", "texts": ["Mahlzeit"] },
        { "from": "18:00", "to": "22:00", "texts": ["Guten Abend"] },
        { "from": "22:00", "to": "05:00", "texts": ["Gute Nacht"] },
    ]));
    let mut r = Rig::new("2026-12-28T12:00:00+01:00", page);
    r.store.edit_settings(|s| (s.sleep_start, s.sleep_end) = ("23:00".into(), "06:00".into())).unwrap();
    r.hours(48);
    let at: Vec<_> = r.fulls().iter().map(|t| t.to_string()).collect();
    println!("{at:?}");
    assert_eq!(at.len(), 9, "{at:?}");
}

// Eigener Hotspot ohne Internet

#[derive(Default)]
struct Net(std::sync::atomic::AtomicBool);

impl ports::DevicePort for Net {
    fn own_hotspot(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl Rig {
    /// Derselbe Bestand nach dem Einstecken, im eigenen Hotspot oder im WLAN.
    fn plugged_in(mut self, net: &Arc<Net>) -> Rig {
        let dir = std::mem::take(&mut self.dir);
        let mut r = Self::on(dir.clone(), Store::open(&dir).unwrap(), self.clock.clone());
        r.core = Core::new(r.store.clone(), r.clock.clone(), 120).with_own(eink_app::own::Own::of(net.clone()));
        r.core.handle(Msg::Found { found: PanelFound::Ready(record("a")), real: true });
        r
    }

    fn page(&self) -> Option<ShownPage> {
        lock(&self.core.shared().view).status.shown.clone()
    }
}

fn own() -> Arc<Net> {
    let n = Arc::new(Net::default());
    n.0.store(true, Ordering::SeqCst);
    n
}

fn entry(id: &str, design: &str, when: serde_json::Value) -> Entry {
    serde_json::from_value(json!({
        "id": id, "name": id, "enabled": true, "show": {"type": "design", "id": design}, "when": when
    }))
    .unwrap()
}

#[test]
fn without_a_time_the_own_hotspot_shows_only_what_always_holds() {
    let r = Rig::new("2027-01-04T10:00:00+01:00", clock_design());
    let other = r.store.create_design("Montag", text("Montag"), Canvas::default(), r.clock.now()).unwrap();
    let (mut plan, rev) = r.store.plan();
    plan.entries = vec![
        entry("tag", &other.id, json!({"dates": {"from": "2027-01-01", "to": "2027-01-31"}})),
        entry("mo", &other.id, json!({"weekdays": ["mo"]})),
        entry("zeit", &other.id, json!({"time": {"from": "00:00", "to": "23:59"}})),
    ];
    r.store.set_plan(plan, &rev).unwrap();
    r.store.edit_settings(|s| (s.sleep_start, s.sleep_end) = ("09:00".into(), "11:00".into())).unwrap();
    r.clock.set_synced(false);
    let mut r = r.plugged_in(&own());
    r.run(Duration::from_secs(3600));
    assert_eq!(r.shown.len(), 1, "eine Seite, keine Uhr, keine Ruhezeit: {:?}", r.shown);
    assert_eq!(r.page().unwrap().reason, Reason::Default);
    // Das Handy stellt die Uhr: Der Montag gilt, und zwar gleich.
    r.clock.set_from_phone("2027-03-01T15:00:00Z".parse().unwrap()).unwrap();
    r.core.handle(Msg::Changed(Change::Settings));
    r.run(Duration::from_secs(10));
    assert_eq!(r.shown.len(), 2, "{:?}", r.shown);
    assert!(matches!(r.page().unwrap().reason, Reason::Weekly { .. }));
}

#[test]
fn the_slideshow_goes_on_without_a_time() {
    let r = Rig::new("2027-01-04T10:00:00+01:00", text("A"));
    let a = r.store.active_id().unwrap();
    let b = r.store.create_design("B", text("B"), Canvas::default(), r.clock.now()).unwrap();
    let (mut plan, rev) = r.store.plan();
    plan.playlists = vec![serde_json::from_value(json!({
        "id": "p", "name": "P", "every_minutes": 60, "order": "listed",
        "items": [{"type": "design", "id": a}, {"type": "design", "id": b.id}]
    })).unwrap()];
    plan.default = Some(Show::Playlist { id: "p".into() });
    r.store.set_plan(plan, &rev).unwrap();
    r.clock.set_synced(false);
    let mut r = r.plugged_in(&own());
    r.hours(6);
    assert!((6..=7).contains(&r.shown.len()), "{:?}", r.shown);
}

#[test]
fn the_own_hotspot_fetches_nothing_and_catches_up_later() {
    let mut r = Rig::new("2027-03-01T10:10:00+01:00", news());
    r.run(Duration::from_secs(60));
    assert_eq!(r.fetched.len(), 1);
    let net = own();
    let mut r = r.plugged_in(&net);
    r.hours(12);
    let (reply, _rx) = Reply::channel();
    let id = r.store.active_id().unwrap();
    r.core.handle(Msg::Render(
        RenderRequest { client_id: "x".into(), page: PageRef::Design(id), at: None, mode: None, wait_sources: true },
        reply,
    ));
    r.run(Duration::from_secs(60));
    assert_eq!(r.fetched, Vec::<String>::new());
    let status = lock(&r.core.shared().view).status.sources.clone();
    assert_eq!(status[0].error, Some(FetchError::Offline), "der alte Wert zeigt sein Alter");
    assert!(status[0].fetched_at.is_some());
    net.0.store(false, Ordering::SeqCst);
    r.core.handle(Msg::Screen(None));
    r.run(Duration::from_secs(60));
    assert_eq!(r.fetched.len(), 1, "zurück im WLAN gleich wieder");
    assert_eq!(lock(&r.core.shared().view).status.sources[0].error, None);
}

#[test]
fn setting_the_clock_moves_what_the_old_one_stamped() {
    let r = Rig::new("2027-01-04T10:00:00+01:00", text("A"));
    r.clock.set_synced(false);
    let mut r = r.plugged_in(&own());
    r.run(Duration::from_secs(600));
    let until = r.clock.now() + jiff::SignedDuration::from_hours(3);
    r.show(OverrideShow::Hold { hold: true }, Some(until));
    r.run(Duration::from_secs(60));
    let before = lock(&r.core.shared().view).status.panel.last_full.unwrap();
    let old = r.clock.now();
    let new: jiff::Timestamp = "2027-03-01T15:00:00Z".parse().unwrap();
    r.clock.set_from_phone(new).unwrap();
    r.run(Duration::from_secs(5));
    let s = lock(&r.core.shared().view).status.clone();
    let by = new.duration_since(old);
    assert_eq!(s.override_.unwrap().until, Some(until + by), "noch drei Stunden, nicht abgelaufen");
    assert!(s.panel.last_full.unwrap() >= before + by);
    assert!(s.shown.unwrap().since >= "2027-03-01T14:00:00Z".parse().unwrap());
}

#[test]
fn an_override_from_before_the_power_cut_waits_for_the_time() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", text("A"));
    r.run(Duration::from_secs(300));
    let until = r.clock.now() + jiff::SignedDuration::from_hours(5);
    r.show(OverrideShow::Hold { hold: true }, Some(until));
    r.run(Duration::from_secs(60));
    r.clock.advance(Duration::from_secs(60));
    r.clock.set_synced(false);
    let mut r = r.plugged_in(&own());
    r.run(Duration::from_secs(60));
    assert!(lock(&r.core.shared().view).status.override_.is_none());
    r.clock.set_from_phone(r.clock.now()).unwrap();
    r.run(Duration::from_secs(60));
    assert!(lock(&r.core.shared().view).status.override_.is_some());
}

/// Uhr, Wetter und Termine auf Weiß, daneben ein Foto; `weather` ist das Feld
/// des Wetters.
fn day_page(clock: bool, weather: [i32; 4]) -> Vec<Element> {
    let el = |id: &str, kind: &str, b: [i32; 4], p: serde_json::Value| {
        json!({"id": id, "type": kind, "x": b[0], "y": b[1], "width": b[2], "height": b[3], "rotation": 0,
            "zIndex": if kind == "image" { 0 } else { 1 }, "locked": false, "visible": true, "properties": p})
    };
    let mut all = vec![
        el("f", "image", [420, 0, 380, 480], json!({"image": "berge.png"})),
        el("w", "widget_weather", weather, json!({"layout": "standard", "fontSize": 30, "latitude": 52.5, "longitude": 13.4})),
        el("k", "widget_calendar", [10, 250, 390, 220], json!({"icalUrl": "https://example.org/k.ics", "fontSize": 24})),
    ];
    if clock {
        all.push(el("u", "widget_clock", [10, 10, 390, 120], json!({"layout": "digital_large", "tickMinutes": 5, "fontSize": 90})));
    }
    serde_json::from_value(json!(all)).unwrap()
}

/// 24 Stunden ab `at`, mittags rückt ein Termin.
fn day(at: &str, page: Vec<Element>, quiet: bool) -> Rig {
    let mut r = Rig::new(at, page);
    r.store.edit_prefs(|p| p.clock_quiet = quiet).unwrap();
    let photo = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/media/berge.png");
    let to = r.store.dir().join("uploaded_images");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(photo, to.join("berge.png")).unwrap();
    r.hours(4);
    r.dentist = 16 * 60;
    r.hours(20);
    println!("voll {} teil {} {:?}", r.fulls().len(), r.shown.len() - r.fulls().len(), r.fulls());
    println!("aufgewacht {}, abgerufen {}", r.wakes, r.fetched.len());
    r
}

#[test]
fn a_day_with_weather_and_calendar_beside_a_photo() {
    for quiet in [false, true] {
        let r = day("2027-03-01T10:07:00+01:00", day_page(true, [10, 140, 390, 100]), quiet);
        let fulls = r.fulls();
        // Nur der Stundentakt der Uhr, nachts Anfang und Ende ihrer Ruhe.
        let odd: Vec<_> = fulls[1..].iter().filter(|t| !t.ends_with(":00:00")).collect();
        assert!(odd.is_empty(), "{odd:?}");
        assert_eq!(fulls.len(), if quiet { 19 } else { 25 }, "{fulls:?}");
        // Daten gehen mit der Uhr hinaus, nie allein dazwischen.
        let alone = r.shown[2..].iter().filter(|s| !quiet || ("06:00".."23:00").contains(&&s.0[4..9]));
        for (t, ..) in alone {
            assert!(t.ends_with(":00") && ["0", "5"].contains(&&t[8..9]), "{t}");
        }
        let mut row = 0;
        for (_, how, _) in &r.shown {
            row = if *how == How::Full { 0 } else { row + 1 };
            assert!(row <= 11);
        }
    }
}

#[test]
fn a_day_without_a_clock_changes_its_data_at_once() {
    let r = day("2027-03-01T10:07:00+01:00", day_page(false, [10, 140, 390, 100]), true);
    assert!(r.fulls().len() <= 4, "{:?}", r.fulls());
    assert!(r.shown.len() >= 24, "{:?}", r.shown);
    assert!(r.wakes <= 7 * 24, "{} Aufwachvorgänge", r.wakes);
}

#[test]
fn weather_on_a_photo_waits_for_the_next_full_image() {
    let over = [430, 100, 340, 120];
    let r = day("2027-03-01T10:07:00+01:00", day_page(true, over), false);
    let fulls = r.fulls();
    assert_eq!(fulls.len(), 25, "{fulls:?}");
    assert!(fulls[1..].iter().all(|t| t.ends_with(":00:00")), "{fulls:?}");

    // Ohne Uhr höchstens eine Stunde später, ohne sich im Kreis zu drehen.
    let r = day("2027-03-01T10:07:00+01:00", day_page(false, over), true);
    assert!(r.fulls().len() <= 25, "{:?}", r.fulls());
    assert!(r.wakes <= 8 * 24, "{} Aufwachvorgänge", r.wakes);
}

#[test]
fn a_changed_design_does_not_wait() {
    let mut r = Rig::new("2027-03-01T10:07:00+01:00", day_page(true, [10, 140, 390, 100]));
    r.run(Duration::from_secs(1500));
    let mut e = day_page(true, [10, 140, 390, 100]);
    e[1].properties.insert("fontSize".into(), 50.into());
    let id = r.store.active_id().unwrap();
    r.store.update_design(&id, DesignPatch { elements: Some(e), ..DesignPatch::default() }, r.clock.now()).unwrap();
    let n = r.fulls().len();
    r.core.handle(Msg::Changed(Change::Design(id)));
    r.run(Duration::from_secs(25));
    assert_eq!(r.fulls().len(), n + 1, "{:?}", r.shown);
}

#[test]
fn data_shown_without_a_clock_survives_a_crash() {
    let mut r = Rig::new("2027-03-01T10:07:00+01:00", day_page(false, [10, 140, 390, 100]));
    r.hours(3);
    assert!(matches!(r.shown.last().unwrap().1, How::Partial(_)));
    let saved = r.store.last_frame().unwrap();
    assert_eq!(Some(&saved), r.frame.as_deref());
}

fn weather_page() -> Vec<Element> {
    let mut e = news().remove(0);
    e.kind = "widget_weather".into();
    e.properties = serde_json::from_value(json!({"latitude": 52.37, "longitude": 9.73})).unwrap();
    vec![e]
}

/// Rahmen mit Ruhezeit 22 bis 7 Uhr, dessen Wetter von 20 Uhr stammt.
fn asleep(at: &str) -> Rig {
    let mut r = Rig::new("2027-03-01T20:00:00+01:00", weather_page());
    r.store.edit_settings(|s| (s.sleep_start, s.sleep_end) = ("22:00".into(), "07:00".into())).unwrap();
    r.hours(1);
    let to: jiff::Timestamp = at.parse().unwrap();
    let r = r.restart(true);
    r.clock.advance(Duration::try_from(to.duration_since(r.clock.now())).unwrap());
    r
}

#[test]
fn a_start_at_night_waits_for_expired_weather_and_draws_once() {
    let mut r = asleep("2027-03-02T04:00:00+01:00");
    r.hours(2);
    assert_eq!(r.fetched.len(), 1, "{:?}", r.fetched);
    assert_eq!(r.shown.len(), 1, "{:?}", r.shown);
    assert_eq!(r.shown[0].0, "02. 04:00:02");
}

#[test]
fn late_weather_at_night_is_drawn_once_more_and_then_it_is_quiet() {
    let mut r = asleep("2027-03-02T04:00:00+01:00");
    r.core.turn();
    let Some(Job::Fetch(keys)) = r.core.jobs.pop() else { panic!("holt nichts") };
    r.clock.advance(Duration::from_secs(26));
    r.settle();
    let first = r.shown.len();
    let w = r.weather();
    lock(&r.core.shared().mailbox).push((keys[0].clone(), Ok(SourceData::Weather(w)), None));
    r.core.handle(Msg::Fetched);
    r.settle();
    assert_eq!(r.shown.len(), first + 1, "{:?}", r.shown);
    let (n, wakes) = (r.shown.len(), r.wakes);
    r.hours(2);
    assert_eq!((r.shown.len(), r.fetched.len()), (n, 0));
    assert!(r.wakes - wakes <= 8, "{} Mal aufgewacht", r.wakes - wakes);
}

#[test]
fn the_first_picture_of_the_morning_has_its_weather() {
    let mut r = Rig::new("2027-03-01T20:00:00+01:00", weather_page());
    r.store.edit_settings(|s| (s.sleep_start, s.sleep_end) = ("22:00".into(), "07:00".into())).unwrap();
    r.run(Duration::from_secs(11 * 3600 + 60));
    let morning: Vec<_> = r.shown.iter().map(|s| s.0.as_str()).filter(|s| *s >= "02. 06").collect();
    assert_eq!(morning, ["02. 07:00:02"], "{:?}", r.shown);
    assert!(r.fetched.iter().all(|t| !("01. 22:00:10".."02. 07:00:00").contains(&t.as_str())), "{:?}", r.fetched);
}

#[test]
fn a_start_at_night_without_a_clock_waits_for_the_time_and_then_draws_once() {
    let mut r = asleep("2027-03-02T04:00:00+01:00");
    r.clock.set_synced(false);
    r.run(Duration::from_secs(600));
    assert_eq!((r.shown.len(), r.fetched.len()), (0, 0));
    r.clock.set_synced(true);
    r.hours(2);
    assert_eq!((r.shown.len(), r.fetched.len()), (1, 1), "{:?} {:?}", r.shown, r.fetched);
}

#[test]
fn a_start_during_a_pause_fetches_once_and_then_stands_still() {
    let mut r = Rig::new("2027-03-01T10:00:00+01:00", weather_page());
    r.run(Duration::from_secs(300));
    let until = r.clock.now() + jiff::SignedDuration::from_hours(30);
    r.show(OverrideShow::Hold { hold: true }, Some(until));
    r.run(Duration::from_secs(60));
    let mut r = r.restart(true);
    r.clock.advance(Duration::from_secs(8 * 3600));
    r.hours(12);
    assert_eq!((r.shown.len(), r.fetched.len()), (1, 1), "{:?} {:?}", r.shown, r.fetched);
}
