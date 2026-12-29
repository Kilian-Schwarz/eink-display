//! Live malen in der Engine: Plan ruht, Ende, Neustart, Farbdisplay.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eink_app::engine::{Core, Job, Msg};
use eink_app::malen::{entwurf, Gang, Takt, JE_TAG};
use eink_app::How;
use eink_core::malen::{Grund, Malstand, Schritt};
use eink_core::ports::PortError;
use eink_core::testing::FakeClock;
use eink_core::*;
use eink_panel::Ticker;
use jiff::Timestamp;

struct Uhr(Arc<FakeClock>);

impl Takt for Uhr {
    fn mono(&self) -> Duration {
        self.0.mono()
    }
    fn rast(&mut self, d: Duration) -> bool {
        self.0.advance(d);
        true
    }
    fn lebt(&mut self) {}
}

struct Rig {
    core: Core,
    clock: Arc<FakeClock>,
    store: Store,
    dir: PathBuf,
    voll: Vec<Arc<Frame>>,
    teile: usize,
    nr: u32,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new(kind: &str) -> Rig {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("eink-malen-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let clock = Arc::new(FakeClock::at("2026-12-28T12:00:00Z"));
        store.edit_settings(|s| s.display_type = kind.into()).unwrap();
        let core = Self::core(&store, &clock, kind);
        let mut r = Rig { core, clock, store, dir, voll: vec![], teile: 0, nr: 0 };
        r.lauf(300);
        r.voll.clear();
        r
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

    fn lauf(&mut self, s: u64) {
        let ende = self.clock.mono() + Duration::from_secs(s);
        while self.clock.mono() < ende {
            let schlaf = self.core.turn();
            let jobs = std::mem::take(&mut self.core.jobs);
            let mut etwas = false;
            for job in jobs {
                match job {
                    Job::Show { frame, how, .. } => {
                        assert_eq!(how, How::Full);
                        self.voll.push(frame);
                        self.clock.advance(Duration::from_secs(4));
                        self.core.handle(Msg::PanelDone(Ok(Refreshed::Full)));
                        etwas = true;
                    }
                    Job::Malen(brett) => {
                        let mut g = Gang::new(brett, Uhr(self.clock.clone()));
                        while let Some(t) = g.next() {
                            self.clock.advance(Duration::from_millis(600));
                            g.shown(&t);
                            self.teile += 1;
                        }
                        self.core.handle(Msg::MalenDone(Ok(())));
                        etwas = true;
                    }
                    _ => {}
                }
            }
            if !etwas {
                self.clock.advance(schlaf.clamp(Duration::from_millis(10), Duration::from_secs(5)));
            }
        }
    }

    fn anfangen(&mut self) -> Result<Malstand, PortError> {
        let (reply, rx) = eink_core::Reply::channel();
        self.core.handle(Msg::MalenAnfang(Grund::Leer, reply));
        rx.wait(Duration::from_secs(1)).unwrap()
    }

    fn strich(&mut self, f: u8) {
        self.nr += 1;
        let p = vec![40, 40, 400, 300];
        let brett = self.core.shared().malen.clone();
        brett.innen().sitzung.as_mut().unwrap().schritte(self.nr, &[Schritt::Strich { neu: true, f, d: 18, p, e: true }], self.clock.mono()).unwrap();
        self.core.handle(Msg::Malen);
    }

    fn ende(&mut self, behalten: bool) {
        self.core.shared().malen.innen().sitzung.as_mut().unwrap().ende = Some(behalten);
        self.core.handle(Msg::Malen);
        self.lauf(60);
    }

    fn gemalt(&self) -> usize {
        self.store.photos().albums.iter().filter(|a| ["Gemalt", "Painted"].contains(&a.name.as_str())).map(|a| a.photos.len()).sum()
    }
}

#[test]
fn strokes_become_partials_and_keeping_makes_a_photo() {
    let mut r = Rig::new(settings::DISPLAY_7IN5_V2);
    let vorher = r.core.wear().totals.partial;
    let s = r.anfangen().unwrap();
    assert!(s.live && s.bild.is_some() && s.sitzung.is_some());
    assert_eq!(r.anfangen().unwrap_err().code, "malt_schon");
    r.lauf(6);
    assert!(r.voll[0].pixels.iter().all(|p| *p == 1), "zuerst eine leere Fläche");
    r.strich(0);
    r.lauf(20);
    assert_eq!((r.teile, r.voll.len()), (1, 1));
    assert_eq!(r.core.wear().totals.partial, vorher + 1);
    r.ende(true);
    assert_eq!(r.gemalt(), 1);
    assert!(!entwurf(&r.dir).exists() && r.voll.len() == 2, "danach zeigt ein ganzes Bild den Plan");
    // Verwerfen lässt nichts zurück, das Album bleibt eins.
    r.nr = 0;
    r.anfangen().unwrap();
    r.strich(0);
    r.lauf(70);
    r.ende(false);
    assert!(r.gemalt() == 1 && !entwurf(&r.dir).exists());
}

#[test]
fn it_ends_on_its_own_and_survives_a_restart() {
    let mut r = Rig::new(settings::DISPLAY_7IN5_V2);
    r.anfangen().unwrap();
    // Sonst steckte der Strich schon im ersten ganzen Bild.
    r.lauf(6);
    r.strich(0);
    r.lauf(400);
    assert!(r.core.shared().malen.innen().sitzung.is_none());
    assert_eq!(r.gemalt(), 1);
    r.clock.advance(Duration::from_secs(2));
    r.nr = 0;
    r.anfangen().unwrap();
    r.lauf(6);
    r.strich(0);
    r.lauf(70);
    // Strom weg.
    assert!(entwurf(&r.dir).exists());
    r.core = Rig::core(&r.store, &r.clock, settings::DISPLAY_7IN5_V2);
    r.lauf(10);
    assert_eq!(r.gemalt(), 2);
    assert!(!entwurf(&r.dir).exists() && !r.voll.is_empty());
    // Beenden ohne zu malen darf den Tageszähler nicht löschen.
    r.core.shutdown();
    r.core = Rig::core(&r.store, &r.clock, settings::DISPLAY_7IN5_V2);
    assert!(r.anfangen().unwrap().heute >= 2);
}

#[test]
fn color_waits_for_the_button() {
    let mut r = Rig::new(settings::DISPLAY_7IN3_E);
    let s = r.anfangen().unwrap();
    assert!(!s.live && s.mode == PanelMode::Color6);
    r.strich(3);
    for (f, y) in [(0, 20), (2, 340), (4, 380), (5, 430)] {
        r.nr += 1;
        let brett = r.core.shared().malen.clone();
        brett.innen().sitzung.as_mut().unwrap().schritte(r.nr, &[Schritt::Strich { neu: true, f, d: 30, p: vec![30, y, 770, y], e: true }], r.clock.mono()).unwrap();
    }
    r.lauf(100);
    assert!(r.voll.is_empty() && r.teile == 0);
    let id = s.sitzung.unwrap();
    r.core.shared().malen.innen().zeigen(&id, r.clock.mono()).unwrap();
    r.lauf(30);
    assert_eq!((r.voll.len(), r.teile), (1, 0));
    let gemalt = r.voll[0].clone();
    assert!((0..6).all(|f| gemalt.pixels.contains(&f)));
    // Behalten und als Foto gezeigt: Punkt für Punkt dasselbe, auch das dunkle Grün.
    r.ende(true);
    let name = r.store.photos().albums[0].photos[0].clone();
    r.core.handle(Msg::Show(Some(Override { show: OverrideShow::Show(Show::Photo { name }), until: None })));
    r.lauf(100);
    assert!(r.voll.last().unwrap().pixels == gemalt.pixels);
}

#[test]
fn the_day_has_a_limit_and_painting_goes_on() {
    let mut r = Rig::new(settings::DISPLAY_7IN5_V2);
    r.anfangen().unwrap();
    r.lauf(6);
    std::fs::write(r.dir.join("cache/malen.json"), format!("{{\"tag\":\"2026-12-28\",\"teile\":{JE_TAG}}}")).unwrap();
    r.ende(false);
    r.core = Rig::core(&r.store, &r.clock, settings::DISPLAY_7IN5_V2);
    std::fs::write(r.dir.join("cache/malen.json"), format!("{{\"tag\":\"2026-12-28\",\"teile\":{JE_TAG}}}")).unwrap();
    let s = r.anfangen().unwrap();
    assert!(!s.live && s.pause);
    r.strich(0);
    r.lauf(20);
    assert_eq!(r.teile, 0);
}
