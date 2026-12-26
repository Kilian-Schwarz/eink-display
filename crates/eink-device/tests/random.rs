//! Zufällige Ereignisfolgen gegen die beiden Zusagen: immer erreichbar, wenige
//! Bilder.

mod common;

use common::*;
use eink_core::ports::{DevicePort, HotspotConfig, HotspotTimes};
use eink_core::{ConnectError, NetEvent, Screen, Wifi};
use eink_device::fake::{Ap, FakeNet};
use eink_device::setup::OUTAGE;
use eink_device::{step, Action, Facts, Input, Machine, SetupState};
use std::time::Duration;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }
}

const fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// Ganze Kette in gedehnter Zeit. Ohne WLAN und ohne Hotspot darf der Rahmen nur
/// so lange sein: fünf Minuten Geduld, ein laufender Versuch, Suche und Start.
const DARK: Duration = secs(300 + 60);

/// Jede vierte Saat hat ein Funkmodul, das den Hotspot zeitweise verweigert.
fn world(seed: u64, hours: u64) -> Duration {
    let shaky = seed % 4 == 3;
    let mut d = Dice(seed * 0x9e37_79b9 + 1);
    let net = FakeNet::default();
    let ready = d.roll(4) > 0;
    {
        let mut w = net.world();
        w.add_ap(home());
        if d.roll(3) > 0 {
            w.learn(HOME, PW);
        }
    }
    let end = secs(hours * 3600);
    let mut t = Duration::ZERO;
    loop {
        t += secs(1 + d.roll(2400));
        if t >= end {
            break;
        }
        let what = d.roll(if shaky { 10 } else { 8 });
        let ip = [192, 0, 2, 10 + d.roll(3) as u8];
        let n = d.roll(3) as u32;
        net.at(t, move |w| match what {
            0 | 1 => w.remove_ap(HOME),
            2..=4 => w.add_ap(Ap::new(HOME, PW, ip)),
            5 => w.move_to(HOME, ip),
            6 => w.clients = n,
            7 => w.kill_hotspot(),
            _ => w.hotspot_works = !w.hotspot_works,
        });
    }
    let mut r = Rig::new(net, ready, d.roll(5) == 0);
    let mut humans = 0;
    while r.net.now() < end {
        r.drive_for(secs(1 + d.roll(3000)));
        match d.roll(12) {
            0 => {
                humans += 1;
                r.device.open_hotspot().unwrap();
            }
            1 if r.device.hotspot_active() => {
                humans += 1;
                let pw = if d.roll(2) == 0 { PW } else { "falschfalsch" };
                r.device.connect(login(HOME, pw), None).unwrap();
            }
            2 if r.device.hotspot_active() => {
                r.device.setup_progress().unwrap();
            }
            3 if r.device.hotspot_active() => r.device.rescan().unwrap(),
            _ => {}
        }
        r.work();
    }
    let dark = r.net.world().longest_dark;
    assert!(shaky || dark <= DARK, "Saat {seed}: {dark:?} nicht erreichbar");

    // Von selbst höchstens zwei Bildschirme je Stunde, dazu drei je Auftrag.
    let hourly = if shaky { 4 } else { 2 };
    let allowed = hours as usize * hourly + humans * 3 + 3;
    assert!(r.shows() <= allowed, "Saat {seed}: {} Bilder, erlaubt {allowed}", r.shows());
    let log = r.display.log.lock().unwrap();
    for pair in log.windows(2) {
        assert_ne!(pair[0].1, pair[1].1, "Saat {seed}: dasselbe Bild zweimal bei {:?}", pair[1].0);
    }

    // Steht der Hotspot auf dem Display, passen Name und Passwort.
    let identity = eink_device::Identity::load(&r.dir.0, None).unwrap();
    for (_, s) in log.iter() {
        if let Seen::Show(Screen::Hotspot { ssid, password, .. }) = s {
            assert_eq!((ssid.as_str(), password.as_str()), (identity.ssid().as_str(), identity.password()));
        }
    }
    drop(log);

    // Kein Zustand hält fest: Kommt das WLAN zurück und bleibt, kommt auch der Rahmen.
    {
        let mut w = r.net.world();
        w.add_ap(home());
        w.clients = 0;
        w.hotspot_works = true;
    }
    r.drive_for(min(60));
    if r.net.world().joined().is_none() {
        assert!(r.device.hotspot_active(), "Saat {seed}: {:?}", r.runner.machine().state());
        r.device.connect(login(HOME, PW), None).unwrap();
        r.work();
        assert!(r.runner.machine().online(), "Saat {seed}: {:?}", r.runner.machine().state());
    }
    dark
}

#[test]
fn random_worlds() {
    let longest = (0..160).map(|seed| (seed % 4 != 3, world(seed, 24))).filter(|w| w.0).map(|w| w.1).max();
    // Der Fall kommt auch wirklich vor, die Grenze prüft also etwas.
    assert!(longest > Some(OUTAGE), "{longest:?}");
    println!("längste Zeit ohne WLAN und Hotspot: {longest:?}");
}

#[test]
fn four_random_months() {
    world(12_345, 24 * 120);
}

/// Unsinnige Reihenfolgen: kein Absturz, immer ein Wecker, und mit passenden
/// Antworten endet jede Folge in „verbunden“ oder im Hotspot.
#[test]
fn random_inputs() {
    let facts = Facts { ssid: "B".into(), password: "abcdefghij".into(), name: "b".into(), port: 5000 };
    for seed in 0..3000 {
        let mut d = Dice(seed * 77 + 5);
        let daily = HotspotTimes::Daily { from: 600, to: 660 };
        let mut m = Machine::new(facts.clone()).with_mode(seed % 3 == 0, daily);
        let mut now = Duration::ZERO;
        let mut shows = Vec::new();
        for _ in 0..200 {
            now += secs(d.roll(400));
            let ip = [192, 0, 2, d.roll(3) as u8].into();
            let input = match d.roll(26) {
                0 => Input::Started {
                    known: d.roll(2) == 0,
                    ready: d.roll(2) == 0,
                    rescue: d.roll(2) == 0,
                    hint: d.roll(2) == 0,
                    address: None,
                },
                1 => Input::Net(NetEvent::LinkUp),
                2 => Input::Net(NetEvent::LinkDown),
                3 => Input::Net(NetEvent::AddressChanged(ip)),
                4 => Input::OpenHotspot,
                5 => Input::Connect(login("X", PW)),
                6 => Input::Rescan,
                7 => Input::Scanned(vec![Wifi { ssid: "X".into(), signal: 1, secured: true }]),
                8 => Input::HotspotResult(d.roll(2) == 0),
                9 => Input::ConnectResult(Ok(ip)),
                10 => Input::ConnectResult(Err(ConnectError::Timeout)),
                11 => Input::KnownResult((d.roll(2) == 0).then_some(ip)),
                12 => Input::HotspotClients(d.roll(2) as u32),
                13 => Input::Activity,
                14 => Input::Wall((d.roll(3) > 0).then(|| d.roll(1440) as u16)),
                15 | 16 => Input::SetOwn(HotspotConfig {
                    ssid: ["B", "C"][d.roll(2) as usize].into(),
                    password: "abcdefghij".into(),
                    times: if d.roll(2) == 0 { daily } else { HotspotTimes::AfterPower },
                }),
                17 => Input::Leave,
                18 => Input::ShowHotspot,
                19 | 20 => Input::Used,
                21 => Input::CodeGone(d.roll(2) == 0),
                22 | 23 => Input::Saved(d.roll(2) == 0),
                _ => Input::Tick,
            };
            let (next, actions) = step(m, input, now);
            m = next;
            let wakes = actions.iter().filter(|a| matches!(a, Action::WakeIn(_))).count();
            assert!(wakes == 1 && matches!(actions.last(), Some(Action::WakeIn(w)) if *w <= min(30)));
            shows.extend(actions.iter().filter(|a| matches!(a, Action::Show(_))).map(|_| now));
        }
        // Nur noch Termine und wahrheitsgemäße Antworten.
        let mut queue = std::collections::VecDeque::from([Input::Tick]);
        let begin = now;
        while now < begin + min(60) {
            let input = queue.pop_front().unwrap_or(Input::Tick);
            let (next, actions) = step(m, input, now);
            m = next;
            for a in actions {
                match a {
                    Action::StartHotspot => queue.push_back(Input::HotspotResult(true)),
                    Action::Connect(_) => queue.push_back(Input::ConnectResult(Err(ConnectError::NotFound))),
                    Action::RetryKnown => queue.push_back(Input::KnownResult(None)),
                    Action::SaveOwn(_) | Action::SaveHome => queue.push_back(Input::Saved(true)),
                    Action::WakeIn(w) if queue.is_empty() => now += w,
                    _ => {}
                }
            }
        }
        while !queue.is_empty() {
            let input = queue.pop_front().unwrap();
            let (next, actions) = step(m, input, now);
            m = next;
            for a in actions {
                match a {
                    Action::StartHotspot => queue.push_back(Input::HotspotResult(true)),
                    Action::SaveOwn(_) | Action::SaveHome => queue.push_back(Input::Saved(true)),
                    _ => {}
                }
            }
        }
        let fine = matches!(m.state(), SetupState::Online | SetupState::Hotspot { .. });
        assert!(fine, "Saat {seed}: {:?}", m.state());
    }
}
