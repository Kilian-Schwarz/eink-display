//! „Nur das Gezeigte“: ein Rahmen gibt vor, der andere zeigt dasselbe.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eink_app::engine::{lock, Core, Job, Lead, Msg};
use eink_app::spiegel::{pack, Follow, Packed, Sums};
use eink_app::How;
use eink_core::store::{Ended, Mirrored};
use eink_core::testing::FakeClock;
use eink_core::*;
use jiff::{SignedDuration, Timestamp};
use serde_json::{json, Value};

const SECRETS: [&str; 9] = [
    "geheim-kalender", "zweiter-kalender", "sensor.tresor", "json-token-77", "feed-privat", "anderer-wert-42", "52.3", "dahinten", "familie@",
];

struct Rig {
    core: Core,
    clock: Arc<FakeClock>,
    store: Store,
    dir: PathBuf,
    /// Laufzeit in Sekunden und ob das ganze Bild neu kam.
    shown: Vec<(u64, bool)>,
    fetched: Vec<SourceKey>,
    wakes: u32,
    frame: Option<Arc<Frame>>,
    temp: f64,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn panel(kind: &str) -> PanelRecord {
    PanelRecord {
        version: 1,
        display_type: kind.into(),
        source: PanelSource::Detected,
        fingerprint: Some("a".into()),
        gray4: None,
        checked: Timestamp::UNIX_EPOCH,
    }
}

const BW: &str = settings::DISPLAY_7IN5_V2;
const COLOR: &str = settings::DISPLAY_7IN3_E;

impl Rig {
    fn new(kind: &str, elements: Value) -> Rig {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("eink-follow-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let clock = Arc::new(FakeClock::at("2027-03-01T10:00:00+01:00"));
        store
            .edit_settings(|s| {
                s.display_type = kind.into();
                s.refresh_interval = 3600;
            })
            .unwrap();
        let mut r = Self::on(dir, store, clock, kind);
        r.page(elements);
        r
    }

    fn on(dir: PathBuf, store: Store, clock: Arc<FakeClock>, kind: &str) -> Rig {
        let mut core = Core::new(store.clone(), clock.clone(), 120);
        core.handle(Msg::Found { found: PanelFound::Ready(panel(kind)), real: true });
        Rig { core, clock, store, dir, shown: vec![], fetched: vec![], wakes: 0, frame: None, temp: 5.0 }
    }

    fn page(&mut self, elements: Value) {
        let elements = serde_json::from_value(elements).unwrap();
        let d = self.store.create_design("Küche", elements, Canvas::default(), self.clock.now()).unwrap();
        self.store.activate(&d.id).unwrap();
        self.core.handle(Msg::Changed(Change::All));
    }

    fn data(&self, k: &SourceKey) -> SourceData {
        let day: Timestamp = "2027-03-01T10:00:00+01:00".parse().unwrap();
        match k {
            SourceKey::Weather { .. } => SourceData::Weather(Weather {
                temp: self.temp, feels_like: None, code: 3, humidity: None, wind_kmh: None, sunrise: None, sunset: None, daily: vec![], hourly: vec![],
            }),
            SourceKey::Calendar { url } => {
                let start = day + SignedDuration::from_hours(if url.contains("zweiter") { 5 } else { 3 });
                let when = EventTime::Timed { start, end: start + SignedDuration::from_hours(1) };
                let title = if url.contains("zweiter") { "Chor" } else { "Zahnarzt" };
                SourceData::Calendar(vec![Event { uid: "1@familie@".into(), title: title.into(), location: "Praxis dahinten".into(), when }])
            }
            SourceKey::News { .. } => SourceData::News(vec![NewsItem { title: "Neu".into(), summary: String::new(), published: None }]),
            SourceKey::Json { .. } => SourceData::Json(json!({"a": {"b": 17}, "c": "anderer-wert-42"})),
            SourceKey::Hass { entity } => {
                SourceData::Hass(HassState { entity: entity.clone(), state: "21.5".into(), name: "Tresorraum".into(), unit: "°C".into() })
            }
            SourceKey::System => SourceData::None,
        }
    }

    fn settle(&mut self) -> Duration {
        for _ in 0..80 {
            let sleep = self.core.turn();
            let jobs = std::mem::take(&mut self.core.jobs);
            if jobs.is_empty() {
                if sleep.is_zero() {
                    continue;
                }
                return sleep;
            }
            for job in jobs {
                match job {
                    Job::Fetch(keys) => {
                        for k in keys {
                            let r = Ok(self.data(&k));
                            self.fetched.push(k.clone());
                            lock(&self.core.shared().mailbox).push((k, r, None));
                        }
                        self.core.handle(Msg::Fetched);
                    }
                    Job::Show { how, frame, .. } => {
                        self.shown.push((self.clock.mono().as_secs(), how == How::Full));
                        self.frame = Some(frame);
                        let r = match how {
                            How::Full => Refreshed::Full,
                            How::Partial(r) => Refreshed::Partial(r.len() as u32),
                        };
                        self.core.handle(Msg::PanelDone(Ok(r)));
                    }
                    _ => {}
                }
            }
        }
        panic!("kommt nicht zur Ruhe");
    }

    fn run(&mut self, mins: u64) {
        let end = self.clock.mono() + Duration::from_secs(mins * 60);
        loop {
            let sleep = self.settle();
            let left = end.saturating_sub(self.clock.mono());
            if left.is_zero() {
                return;
            }
            self.clock.advance(sleep.min(left));
            self.wakes += 1;
        }
    }

    fn pack(&self) -> Result<Packed, &'static str> {
        let (_, shot) = lock(&self.core.shared().shot).clone().expect("nichts gezeigt");
        pack(&self.store, &mut Sums::default(), &shot, "Oma", self.clock.now())
    }

    fn rev(&self) -> String {
        self.pack().unwrap().shown.rev
    }

    /// Wie über die Leitung: Text hin, Dateien kopiert, gespeichert, geladen.
    fn take(&mut self, p: Packed) {
        let shown = serde_json::from_slice(&serde_json::to_vec(&p.shown).unwrap()).unwrap();
        let mut files = Vec::new();
        for (sha, path) in &p.files {
            let part = self.dir.join(format!("teil-{sha}"));
            std::fs::copy(path, &part).unwrap();
            files.push((sha.clone(), part));
        }
        self.store.set_mirrored(&Mirrored { from: "aa".into(), at: self.clock.now(), shown, ended: None }, &files).unwrap();
        self.load();
    }

    fn load(&mut self) {
        let m = self.store.mirrored().unwrap();
        let ended = m.ended.clone();
        let stand = Arc::new(Follow::read(&self.store, m).unwrap());
        *lock(&self.core.shared().follow) = Some(Lead { stand, heard: self.clock.now(), ended });
        self.core.handle(Msg::Mirror);
    }

    fn following(&self) -> Option<Following> {
        lock(&self.core.shared().view).status.following.clone()
    }
}

fn el(id: u32, kind: &str, y: u32, p: Value) -> Value {
    json!({"id": format!("e{id}"), "type": kind, "x": 20 + (id % 2) * 390, "y": y, "width": 370, "height": 110, "zIndex": id, "properties": p})
}

fn show(photo: &str) -> Override {
    Override { show: OverrideShow::Show(Show::Photo { name: photo.into() }), until: None }
}

fn text(t: &str) -> Value {
    json!([el(1, "text", 100, json!({"text": t, "content": t, "fontSize": 40}))])
}

fn rich() -> Value {
    json!([
        el(1, "widget_weather", 0, json!({"usePlace": true, "fontSize": 20})),
        el(2, "widget_calendar", 0, json!({"icalUrl": "https://example.org/geheim-kalender.ics", "calendars": [
            {"name": "A", "icalUrl": "https://example.org/geheim-kalender.ics"}, {"name": "B", "icalUrl": "webcal://example.org/zweiter-kalender.ics"}]})),
        el(3, "widget_news", 120, json!({"feedUrl": "https://example.org/feed-privat"})),
        el(4, "widget_custom", 120, json!({"url": "https://example.org/x?key=json-token-77", "jsonPath": "a.b", "prefix": "Wert "})),
        el(5, "widget_hass", 240, json!({"entityId": "sensor.tresor", "label": "Raum"})),
        el(6, "text", 240, json!({"text": "Hallo", "content": "Hallo", "fontSize": 30})),
        el(7, "widget_timer", 360, json!({"target": {"kind": "calendar", "icalUrl": "https://example.org/geheim-kalender.ics", "match": "Zahnarzt"}})),
    ])
}

fn photo(shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, 400, 300);
    e.set_color(png::ColorType::Rgb);
    let px: Vec<u8> = (0..400u32 * 300).flat_map(|i| [(i % 400 / 2) as u8, shade, (i / 400 / 2) as u8]).collect();
    e.write_header().unwrap().write_image_data(&px).unwrap();
    out
}

#[test]
fn the_other_panel_shows_the_same_and_no_secret_leaves() {
    let mut a = Rig::new(BW, rich());
    a.store.edit_prefs(|p| p.place = Some(Place { name: "Stadt".into(), lat: 52.3759, lon: 9.732 })).unwrap();
    a.core.handle(Msg::Changed(Change::All));
    a.run(2);
    let kinds: std::collections::HashSet<_> = a.fetched.iter().collect();
    assert_eq!(kinds.len(), 6, "{kinds:?}");
    let p = a.pack().unwrap();
    let doc = serde_json::to_string(&p.shown).unwrap();
    for s in SECRETS {
        assert!(!doc.contains(s), "{s} geht hinaus: {doc}");
    }
    assert!(["Zahnarzt", "Chor", "Neu", "17", "21.5", "Hallo"].iter().all(|s| doc.contains(s)), "{doc}");
    let mut b = Rig::new(BW, text("eigene Seite"));
    b.take(p);
    b.run(2);
    assert!(b.fetched.is_empty(), "{:?}", b.fetched);
    assert!(a.frame.is_some() && a.frame == b.frame, "nicht dasselbe Bild");
    let f = b.following().expect("Status sagt nichts");
    assert_eq!((f.id.as_str(), f.name.as_str(), f.title.as_str()), ("aa", "Oma", "Küche"));
    // Nur neue Uhrzeit des Abrufs: kein neuer Stand.
    let rev = a.rev();
    a.run(180);
    assert_eq!(a.rev(), rev);
    a.temp = 9.0;
    a.run(70);
    assert_ne!(a.rev(), rev);
    // Auch lange ohne neuen Stand bleibt das Bild, statt leer zu werden.
    let before = b.shown.len();
    lock(&b.core.shared().follow).as_mut().unwrap().heard = b.clock.now() + SignedDuration::from_hours(9);
    b.run(9 * 60);
    assert!(b.following().is_some() && b.shown.len() <= before + 2, "nur die beiden vergangenen Termine: {:?}", b.shown);
}

#[test]
fn photos_come_with_their_crop_and_albums_as_the_chosen_photo() {
    let mut a = Rig::new(BW, text("x"));
    let add = |n: u8| a.store.add_image(&format!("urlaub{n}.png"), &photo(n * 50), a.clock.now()).unwrap().filename;
    let names: Vec<String> = (0..5).map(add).collect();
    a.store.add_font("Meine.ttf", include_bytes!("../../eink-render/fonts/EinkSerif-Bold.ttf"), a.clock.now()).unwrap();
    a.store
        .edit_photos(|b| {
            for n in &names {
                let x = b.photos.entry(n.clone()).or_default();
                (x.focus, x.caption, x.title, x.rotate) = (Some(Focus { x: 0.1, y: 0.9 }), "Am See".into(), "Privater Titel".into(), 90);
            }
        })
        .unwrap();
    a.page(json!([
        {"id":"i","type":"image","x":0,"y":0,"width":500,"height":480,"zIndex":1,"properties":{"source":{"album":"all","everyMinutes":60},"cropX":10,"cropY":10,"cropW":200,"cropH":150}},
        {"id":"j","type":"image","x":500,"y":0,"width":300,"height":480,"zIndex":2,"properties":{"image":"bundled-dunes.jpg"}},
        {"id":"t","type":"text","x":20,"y":20,"width":400,"height":90,"zIndex":3,"properties":{"text":"Schrift","content":"Schrift","fontSize":60,"fontFamily":"Meine"}},
    ]));
    a.run(2);
    let mut b = Rig::new(BW, text("eigene Seite"));
    let p = a.pack().unwrap();
    // Gewählt sein kann auch ein mitgeliefertes Bild aus demselben Album.
    assert!((1..=2).contains(&p.files.len()), "höchstens das gezeigte Foto und die Schrift");
    assert!(p.shown.doc["fonts"]["Meine.ttf"].is_string());
    b.take(p);
    b.run(2);
    assert!(a.frame == b.frame, "nicht dasselbe Bild");

    a.core.handle(Msg::Show(Some(show(&names[0]))));
    a.run(2);
    let p = a.pack().unwrap();
    assert_eq!(p.files.len(), 1);
    assert!(!serde_json::to_string(&p.shown).unwrap().contains("Privater Titel"));
    b.take(p);
    b.run(2);
    assert!(a.frame == b.frame, "Foto nicht gleich");
    // Ein zuvor ausgeblendetes Foto geht nie hinaus, eine WLAN-Seite auch nicht.
    a.store.edit_photos(|b| b.photos.get_mut(&names[0]).unwrap().hidden = true).unwrap();
    a.core.handle(Msg::Changed(Change::All));
    a.run(2);
    assert_eq!(a.pack().err(), Some("hidden"));
    a.core.handle(Msg::Show(None));
    a.page(json!([el(1, "widget_qr", 20, json!({"wifi": {"ssid": "Zuhause", "password": "streng-geheim"}}))]));
    a.run(2);
    assert_eq!(a.pack().err(), Some("wifi"));
}

fn given(t: &str) -> Packed {
    given_by(t, false)
}

fn given_by(t: &str, hand: bool) -> Packed {
    let mut a = Rig::new(BW, text(t));
    if hand {
        let id = a.store.active_id().unwrap();
        a.core.handle(Msg::Show(Some(Override { show: OverrideShow::Show(Show::Design { id }), until: None })));
    }
    a.run(2);
    a.pack().unwrap()
}

#[test]
fn own_quiet_time_and_own_wishes_come_first() {
    let mut b = Rig::new(BW, text("eigene Seite"));
    let own_photo = b.store.add_image("mein.png", &photo(90), b.clock.now()).unwrap().filename;
    b.run(2);
    let own = b.frame.clone();
    b.take(given("eins"));
    b.run(2);
    let one = b.frame.clone();
    assert!(own != one);
    // Hinweis am Gerät und „Jetzt anzeigen“ gehen vor, danach kommt der andere wieder.
    b.core.handle(Msg::Show(Some(show(&own_photo))));
    b.run(3);
    assert!(b.following().is_none() && b.frame != one);
    b.core.handle(Msg::Show(None));
    b.run(3);
    assert!(b.following().is_some() && b.frame == one);
    // Pause hält das Bild des anderen fest.
    b.core.handle(Msg::Show(Some(Override { show: OverrideShow::Hold { hold: true }, until: None })));
    b.run(1);
    b.take(given("zwei"));
    b.run(5);
    assert!(b.frame == one, "Pause gebrochen");
    b.core.handle(Msg::Show(None));
    b.run(2);
    let two = b.frame.clone();
    assert!(two != one);
    // Eigene Ruhezeit 10 bis 14 Uhr.
    b.store.edit_settings(|s| (s.sleep_start, s.sleep_end) = ("10:00".into(), "14:00".into())).unwrap();
    b.core.handle(Msg::Changed(Change::Settings));
    b.run(3);
    let n = b.shown.len();
    b.take(given("drei"));
    b.run(120);
    assert_eq!(b.shown.len(), n, "Ruhezeit gebrochen");
    b.run(150);
    assert!(b.frame != two && b.shown.len() > n, "nach der Ruhezeit kommt es nach");
}

#[test]
fn a_color_panel_keeps_its_distance() {
    let mut b = Rig::new(COLOR, text("eigene Seite"));
    b.run(20);
    b.take(given("eins"));
    b.run(5);
    let n = b.shown.len();
    for t in ["zwei", "drei", "vier"] {
        b.take(given(t));
        b.run(1);
    }
    assert_eq!(b.shown.len(), n, "{:?}", b.shown);
    b.run(10);
    assert_eq!(b.shown.len(), n + 1, "nur der neueste Stand: {:?}", b.shown);
    let gap = b.shown[n].0 - b.shown[n - 1].0;
    assert!((600..=660).contains(&gap), "{gap}");
    assert!(!b.following().unwrap().waits);
    // Drüben von Hand: nach 30 Sekunden.
    b.take(given_by("fünf", true));
    b.run(1);
    assert_eq!(b.shown.len(), n + 2, "{:?}", b.shown);
    let n = n + 1;
    b.run(15);
    b.take(given("vier"));
    b.run(1);
    let n = n + 1;
    // Derselbe Stand noch einmal: nichts geschieht. Die tägliche Pflege bleibt.
    b.take(given("vier"));
    b.run(12 * 60);
    assert_eq!(b.shown.len(), n + 1);
    lock(&b.core.shared().follow).as_mut().unwrap().heard = b.clock.now() + SignedDuration::from_hours(40);
    b.run(26 * 60);
    assert!((n + 2..=n + 3).contains(&b.shown.len()), "{:?}", b.shown);
}

#[test]
fn a_lost_leader_leaves_its_picture_for_a_day() {
    let mut b = Rig::new(BW, text("eigene Seite"));
    b.run(2);
    let own = b.frame.clone();
    let base = b.wakes;
    b.run(20 * 60);
    let alone = b.wakes - base;
    b.take(given("eins"));
    b.run(2);
    let one = b.frame.clone();
    let base = b.wakes;
    b.run(20 * 60);
    assert!(b.frame == one && b.following().is_some());
    assert!(b.wakes - base <= alone + 1, "{} statt {alone} Mal wach", b.wakes - base);
    // Neustart: dasselbe Bild steht noch, nichts blitzt auf.
    let (dir, clock) = (std::mem::take(&mut b.dir), b.clock.clone());
    b.core.handle(Msg::Stop);
    b.core.shutdown();
    let mut b = Rig::on(dir.clone(), Store::open(&dir).unwrap(), clock, BW);
    b.load();
    b.run(3);
    assert!(b.shown.is_empty(), "{:?}", b.shown);
    b.run(25 * 60);
    assert!(b.following().is_none() && b.frame == own, "eigener Plan nach einem Tag");
    b.load();
    b.run(2);
    assert!(b.following().is_some() && b.frame == one);
}

/// Farbe kennt nur ganze Bilder: Jedes unnötige wären 22 Sekunden Flackern.
#[test]
fn a_restart_without_the_leader_leaves_a_color_photo_alone() {
    let mut a = Rig::new(BW, text("x"));
    let name = a.store.add_image("tal.png", &photo(120), a.clock.now()).unwrap().filename;
    a.core.handle(Msg::Show(Some(show(&name))));
    a.run(2);
    let mut b = Rig::new(COLOR, text("eigene Seite"));
    b.run(20);
    let own = b.frame.clone();
    b.take(a.pack().unwrap());
    b.run(2);
    let hash = b.frame.as_ref().unwrap().hash();
    assert!(b.frame != own && !b.following().unwrap().waits);
    // Einmal sauber beendet, einmal Strom weg.
    for clean in [true, false] {
        let (dir, clock) = (std::mem::take(&mut b.dir), b.clock.clone());
        if clean {
            b.core.handle(Msg::Stop);
            b.core.shutdown();
        }
        b = Rig::on(dir.clone(), Store::open(&dir).unwrap(), clock, COLOR);
        b.load();
        b.run(30);
        assert!(b.shown.is_empty(), "sauber {clean}: {:?}", b.shown);
        let status = lock(&b.core.shared().view).status.clone();
        assert_eq!(status.shown.map(|s| s.hash), Some(hash));
        assert!(status.following.is_some_and(|f| !f.waits));
    }
}

impl Rig {
    /// Wie `AppHost::mirror_mode` beim Beenden.
    fn end(&mut self) {
        self.store.end_mirrored(Some(Ended { at: self.clock.now(), own: None }));
        self.load();
    }

    fn restart(mut self, kind: &str) -> Rig {
        let (dir, clock) = (std::mem::take(&mut self.dir), self.clock.clone());
        self.core.handle(Msg::Stop);
        self.core.shutdown();
        let mut r = Rig::on(dir.clone(), Store::open(&dir).unwrap(), clock, kind);
        if r.store.mirrored().is_some() {
            r.load();
        }
        r
    }
}

fn following_on(kind: &str) -> (Rig, Option<Arc<Frame>>) {
    let mut b = Rig::new(kind, text("eigene Seite"));
    b.run(2);
    b.take(given("eins"));
    b.run(15);
    let one = b.frame.clone();
    assert!(b.following().is_some_and(|f| !f.ended && !f.waits));
    (b, one)
}

#[test]
fn after_the_end_the_picture_stays_for_a_day_at_most() {
    for kind in [BW, COLOR] {
        let (mut b, one) = following_on(kind);
        let n = b.shown.len();
        b.end();
        b.run(10 * 60);
        assert!(b.frame == one && b.shown.len() == n && b.following().is_some_and(|f| f.ended));
        // Der Neustart beginnt den Tag nicht von vorn.
        let mut b = b.restart(kind);
        b.run(13 * 60);
        assert!(b.shown.is_empty() && b.following().is_some(), "{:?}", b.shown);
        b.run(70);
        assert!(b.following().is_none() && b.frame != one && !b.shown.is_empty());
        assert!(b.store.mirrored().is_none() && !b.dir.join("spiegel").exists(), "aufgeräumt");
    }
}

#[test]
fn after_the_end_the_next_own_picture_comes_at_once() {
    // Eine andere eigene Seite.
    let (mut b, one) = following_on(BW);
    b.end();
    b.run(5);
    assert!(b.frame == one);
    b.page(text("zweite eigene"));
    b.run(2);
    assert!(b.following().is_none() && b.frame != one && b.store.mirrored().is_none());
    // „Jetzt anzeigen“, auch wenn es dieselbe Seite ist.
    let (mut b, one) = following_on(BW);
    b.end();
    b.run(5);
    let id = b.store.active_id().unwrap();
    b.core.handle(Msg::Show(Some(Override { show: OverrideShow::Show(Show::Design { id }), until: None })));
    b.run(2);
    assert!(b.following().is_none() && b.frame != one);
    b.core.handle(Msg::Show(None));
    b.run(2);
    assert!(b.following().is_none(), "kommt nicht zurück");
    // Beendet, während schon etwas Eigenes steht: Da gibt es nichts zu behalten.
    let (mut b, _) = following_on(BW);
    let id = b.store.active_id().unwrap();
    b.core.handle(Msg::Show(Some(Override { show: OverrideShow::Show(Show::Design { id }), until: None })));
    b.run(2);
    let own = b.frame.clone();
    b.end();
    b.core.handle(Msg::Show(None));
    b.run(2);
    assert!(b.following().is_none() && b.frame == own && b.store.mirrored().is_none());
}

#[test]
fn following_again_takes_the_end_back() {
    let (mut b, one) = following_on(BW);
    b.end();
    b.run(60);
    b.store.end_mirrored(None);
    b.load();
    b.run(20 * 60);
    assert!(b.frame == one && b.following().is_some_and(|f| !f.ended));
}
