//! Drehbücher für den Dauerbetrieb nur mit eigenem Hotspot.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use eink_core::ports::{DevicePort, HotspotConfig, HotspotTimes};
use eink_core::{ConnectError, Screen};
use eink_device::fake::{Ap, FakeNet, PowerCut};
use eink_device::{Identity, SetupState};

const SPOT: &str = "Omas Bilder";
const KEY: &str = "Rosen & Tulpen #7";

fn spot(times: HotspotTimes) -> HotspotConfig {
    HotspotConfig { ssid: SPOT.into(), password: KEY.into(), times }
}

fn evening() -> HotspotTimes {
    HotspotTimes::Daily { from: 17 * 60, to: 21 * 60 }
}

fn hour(h: u64) -> Option<u64> {
    Some(h * 60)
}

/// Heim-WLAN ist bekannt und in Reichweite.
fn homely() -> FakeNet {
    let net = FakeNet::default();
    {
        let mut w = net.world();
        w.add_ap(home());
        w.learn(HOME, PW);
    }
    net
}

/// Läuft schon dauerhaft mit eigenem Hotspot, eben eingesteckt.
fn owner(times: HotspotTimes, at: Option<u64>, rescue: bool) -> Rig {
    let dir = Arc::new(TempDir::new());
    Identity::load(&dir.0, None).unwrap().set_own(&spot(times)).unwrap();
    Rig::with_clock(homely(), true, rescue, dir, at)
}

/// Stecker raus und wieder rein.
fn replug(r: Rig, rescue: bool, at: Option<u64>) -> Rig {
    let (net, dir) = (r.net.power_cycle(), r.dir.clone());
    drop(r);
    Rig::with_clock(net, true, rescue, dir, at)
}

fn on_air(r: &Rig) -> Option<(String, String, bool)> {
    r.net.world().air().map(|a| (a.ssid.clone(), a.password.clone(), a.own))
}

fn sends_own(r: &Rig) -> bool {
    on_air(r) == Some((SPOT.into(), KEY.into(), true)) && r.device.hotspot_active()
}

fn count(r: &Rig, call: &str) -> usize {
    r.net.world().calls.iter().filter(|c| c.starts_with(call)).count()
}

fn problem(r: &Rig) -> Option<&'static str> {
    r.device.hotspot_status().unwrap().problem
}

fn code(r: &Rig) -> Option<String> {
    match r.last() {
        Seen::Show(Screen::Hotspot { code, .. }) => code,
        other => panic!("kein Hotspot-Bild: {other:?}"),
    }
}

/// Karte voll: Neue Dateien entstehen nicht, vorhandene lassen sich überschreiben.
struct Full(std::path::PathBuf);

impl Full {
    fn new(r: &Rig) -> Self {
        std::fs::set_permissions(&r.dir.0, std::fs::Permissions::from_mode(0o500)).unwrap();
        Full(r.dir.0.clone())
    }
}

impl Drop for Full {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
    }
}

#[test]
fn from_home_to_own_and_back() {
    let mut r = Rig::settled();
    r.device.set_hotspot(spot(HotspotTimes::Always)).unwrap();
    r.work();
    assert!(sends_own(&r) && r.device.own_hotspot());
    let Seen::Show(Screen::Hotspot { ssid, password, own: true, code: None, problem: None, .. }) = r.last() else {
        panic!("{:?}", r.last())
    };
    assert_eq!((ssid.as_str(), password.as_str()), (SPOT, KEY));
    let s = r.device.hotspot_status().unwrap();
    assert!(!s.own && s.sending && s.home_known && s.trial_s.unwrap() > 500, "{s:?}");
    assert!(r.net.world().any_auto(), "auf Probe bleibt das Heim-WLAN bereit");

    r.device.hotspot_used();
    r.work();
    let s = r.device.hotspot_status().unwrap();
    assert!(s.own && s.trial_s.is_none() && s.problem.is_none());
    assert!(!r.net.world().any_auto() && r.net.world().knows(HOME), "stillgelegt, nicht gelöscht");
    assert_eq!(r.last(), Seen::Resume);
    assert_eq!(r.seen().len(), 2);

    // Tagelang: kein Versuch mit dem Heim-WLAN, kein neues Bild.
    let tries = count(&r, "retry_known") + count(&r, "scan");
    r.drive_for(min(3 * 24 * 60));
    assert!(sends_own(&r));
    assert_eq!(count(&r, "retry_known") + count(&r, "scan"), tries);
    assert_eq!(r.seen().len(), 2);

    r.device.leave_hotspot().unwrap();
    assert_eq!(r.device.setup_progress().unwrap().state, "connecting");
    r.work();
    assert_eq!(r.net.world().joined(), Some(HOME));
    assert!(matches!(r.last(), Seen::Show(Screen::Connected { .. })));
    assert!(!r.device.own_hotspot() && !r.device.hotspot_status().unwrap().own);
    assert!(r.net.world().any_auto(), "wieder freigegeben");
    let i = Identity::load(&r.dir.0, None).unwrap();
    assert!(!i.own_hotspot() && !i.parked());
    assert_eq!(i.hotspot().ssid, SPOT, "als Vorschlag für das nächste Mal");
}

#[test]
fn first_setup_straight_to_own() {
    let mut r = Rig::new(FakeNet::default(), false, false);
    let before = on_air(&r).unwrap();
    assert!(!before.2);
    r.device.set_hotspot(spot(HotspotTimes::Always)).unwrap();
    r.work();
    assert!(sends_own(&r));
    // Niemand kommt: Die Einrichtung ist wieder da, und das Display zeigt sie.
    r.drive_for(min(12));
    assert_eq!(on_air(&r).unwrap(), before);
    assert_eq!(problem(&r), Some("unused"));
    let Seen::Show(Screen::Hotspot { ssid, own: false, problem: Some(text), .. }) = r.last() else {
        panic!("{:?}", r.last())
    };
    assert!(ssid == before.0 && [&text.de, &text.en].iter().all(|t| t.chars().count() <= 100), "{text:?}");
    r.device.set_hotspot(spot(HotspotTimes::Always)).unwrap();
    r.work();
    r.device.hotspot_used();
    r.work();
    assert!(r.device.hotspot_status().unwrap().own);
    assert!(!r.device.hotspot_status().unwrap().home_known);
    assert_eq!(r.device.leave_hotspot().unwrap_err().code, "no_home");
}

#[test]
fn nobody_logs_in() {
    let mut r = Rig::settled();
    r.device.set_hotspot(spot(evening())).unwrap();
    r.work();
    r.drive_for(min(9));
    // Eine Seite ohne Anmeldung zählt nicht.
    r.device.setup_progress().unwrap();
    assert!(sends_own(&r));
    r.drive_for(min(3));
    assert_eq!(r.net.world().joined(), Some(HOME));
    assert_eq!(problem(&r), Some("unused"));
    assert!(!r.device.own_hotspot());
    assert_eq!(r.last(), Seen::Resume);
    assert!(!Identity::load(&r.dir.0, None).unwrap().own_hotspot());

    // Geänderter Name im eigenen Betrieb: Der alte kommt zurück.
    let mut r = owner(HotspotTimes::Always, None, false);
    r.device.set_hotspot(HotspotConfig { ssid: "Neu".into(), ..spot(HotspotTimes::Always) }).unwrap();
    r.work();
    assert_eq!(on_air(&r).unwrap().0, "Neu");
    r.drive_for(min(12));
    assert!(sends_own(&r) && r.device.hotspot_status().unwrap().own);
    assert_eq!((problem(&r), r.last()), (Some("unused"), Seen::Resume));
}

#[test]
fn new_hotspot_does_not_start() {
    for own in [false, true] {
        let mut r = if own { owner(HotspotTimes::Always, None, false) } else { Rig::settled() };
        r.net.world().hotspot_works = false;
        let wanted = HotspotConfig { ssid: "Neu".into(), ..spot(HotspotTimes::Always) };
        r.device.set_hotspot(wanted).unwrap();
        r.work();
        // Drei Fehlstarts. Bliebe der Funk länger kaputt, käme zu Recht der Hinweis.
        r.drive_for(Duration::from_secs(60));
        assert_eq!(problem(&r), Some("start_failed"));
        assert_eq!(r.device.hotspot_status().unwrap().own, own);
        r.net.world().hotspot_works = true;
        r.drive_for(min(3));
        assert!(if own { sends_own(&r) } else { r.runner.machine().online() });
        assert_eq!(r.shows(), 0, "{:?}", r.seen());
    }
}

#[test]
fn full_card_takes_the_change_back() {
    let mut r = Rig::settled();
    r.device.set_hotspot(spot(HotspotTimes::Always)).unwrap();
    r.work();
    let full = Full::new(&r);
    r.device.hotspot_used();
    r.work();
    r.drive_for(min(2));
    assert_eq!(problem(&r), Some("storage"));
    assert!(r.runner.machine().online() && !r.device.own_hotspot());
    drop(full);

    let mut r = owner(evening(), hour(18), false);
    let full = Full::new(&r);
    r.device.set_hotspot(spot(HotspotTimes::Always)).unwrap();
    r.work();
    let s = r.device.hotspot_status().unwrap();
    assert_eq!((s.problem, s.config.times), (Some("storage"), evening()));
    // Rückweg: verbunden, aber nicht gespeichert, also zurück.
    r.device.leave_hotspot().unwrap();
    r.work();
    assert!(sends_own(&r) && !r.net.world().any_auto());
    assert_eq!(problem(&r), Some("storage"));
    drop(full);
    r.device.leave_hotspot().unwrap();
    r.work();
    assert!(r.runner.machine().online());
}

#[test]
fn starts_count_on_a_full_card() {
    let r = Rig::settled();
    let _full = Full::new(&r);
    let start = |boot: &str| Identity::load(&r.dir.0, None).unwrap().note_start(boot);
    assert!(!start("a") && !start("b") && start("c") && !start("d"));
}

#[test]
fn old_counter_and_old_file_are_taken_over() {
    let dir = TempDir::new();
    let old = r#"{"version":1,"name":"kueche","hotspot_password":"abcdefghjk","address":null,"short_starts":2,"boot_id":"b"}"#;
    std::fs::write(dir.0.join("device.json"), old).unwrap();
    let mut i = Identity::load(&dir.0, None).unwrap();
    assert_eq!((i.name(), i.ssid().as_str(), i.password()), ("kueche", "Kueche", "abcdefghjk"));
    assert!(!i.own_hotspot() && !i.parked());
    assert!(!i.note_start("b") && i.note_start("c"), "der dritte Start");
    let file = dir.0.join("starts");
    assert_eq!(std::fs::metadata(&file).unwrap().len(), 64);
    std::fs::write(&file, [0u8; 64]).unwrap();
    assert!(!Identity::load(&dir.0, None).unwrap().note_start("d"), "kaputt zählt von vorn");
    // Unbekannte Zeiten einer neueren Fassung kosten nicht das Passwort.
    let odd = r#"{"name":"kueche","hotspot_password":"a b\"c\\d~!","own_hotspot":true,"hotspot_times":{"kind":"monthly"}}"#;
    std::fs::write(dir.0.join("device.json"), odd).unwrap();
    let i = Identity::load(&dir.0, None).unwrap();
    assert_eq!((i.password(), i.hotspot().times, i.own_hotspot()), ("a b\"c\\d~!", HotspotTimes::Always, true));
}

#[test]
fn every_printable_password_survives() {
    let all: String = (' '..='~').collect();
    for password in [&all[..63], &all[32..], "        "] {
        let dir = TempDir::new();
        let c = HotspotConfig { ssid: "ü".repeat(16), password: password.into(), times: evening() };
        Identity::load(&dir.0, None).unwrap().set_own(&c).unwrap();
        assert_eq!(Identity::load(&dir.0, None).unwrap().hotspot(), c);
    }
}

#[test]
fn limits_of_name_password_and_times() {
    let mut r = Rig::settled();
    let set = |ssid: &str, password: &str, times| {
        r.device.set_hotspot(HotspotConfig { ssid: ssid.into(), password: password.into(), times }).map_err(|e| e.status)
    };
    let always = HotspotTimes::Always;
    assert_eq!(set("", KEY, always), Err(400));
    assert_eq!(set(&"ü".repeat(17), KEY, always), Err(400));
    assert_eq!(set("Zeile\n2", KEY, always), Err(400));
    assert_eq!(set(SPOT, "7zeichen", always), Ok(()));
    assert_eq!(set(SPOT, "kurz", always), Err(400));
    assert_eq!(set(SPOT, &"x".repeat(64), always), Err(400));
    assert_eq!(set(SPOT, "Schlüssel", always), Err(400));
    assert_eq!(set(SPOT, KEY, HotspotTimes::Daily { from: 60, to: 60 }), Err(400));
    assert_eq!(set(SPOT, KEY, HotspotTimes::Daily { from: 60, to: 1440 }), Err(400));
    let name = format!("{}ab", "Kü".repeat(10));
    assert_eq!(name.len(), 32);
    assert_eq!(set(&name, KEY, always), Ok(()));
    r.work();
    r.work();
    assert_eq!(on_air(&r).unwrap().0, name);
    r.device.hotspot_used();
    r.work();
    let mut r = replug(r, false, None);
    r.work();
    assert_eq!(on_air(&r), Some((name, KEY.into(), true)));
}

#[test]
fn times_change_at_once() {
    let mut r = owner(HotspotTimes::Always, hour(10), false);
    r.drive(min(60));
    r.device.set_hotspot(spot(evening())).unwrap();
    r.work();
    let s = r.device.hotspot_status().unwrap();
    assert!(s.own && s.trial_s.is_none() && s.config.times == evening());
    r.drive_for(min(2));
    assert!(!r.net.world().radio(), "außerhalb der Zeit und niemand da");
    assert!(r.seen().is_empty());
}

#[test]
fn rests_outside_the_window() {
    let mut r = owner(evening(), hour(10), false);
    r.drive(min(29));
    assert!(sends_own(&r), "30 Minuten nach dem Einstecken");
    r.drive(min(32));
    assert!(!r.net.world().radio() && !r.device.hotspot_active());
    assert!(!r.device.hotspot_status().unwrap().sending && r.device.own_hotspot());
    r.drive(min(6 * 60 + 58));
    assert!(!r.net.world().radio());
    r.drive(min(7 * 60 + 2));
    assert!(sends_own(&r), "17 Uhr");
    r.drive(min(10 * 60 + 58));
    assert!(sends_own(&r));
    r.drive(min(11 * 60 + 2));
    assert!(!r.net.world().radio(), "21 Uhr");
    r.drive(min((24 + 7) * 60 + 2));
    assert!(sends_own(&r), "am nächsten Tag wieder");
    assert!(r.seen().is_empty(), "das Bild bleibt stehen");
}

#[test]
fn window_across_midnight() {
    let mut r = owner(HotspotTimes::Daily { from: 22 * 60, to: 6 * 60 }, hour(20), false);
    r.drive(min(60));
    assert!(!r.net.world().radio());
    for (after, sends) in [(122, true), (239, true), (241, true), (598, true), (602, false), (26 * 60 + 2, true)] {
        r.drive(min(after));
        assert_eq!(r.net.world().hotspot_on(), sends, "nach {after} min");
    }
}

#[test]
fn only_after_plugging_in() {
    let mut r = owner(HotspotTimes::AfterPower, None, false);
    r.drive(min(29));
    assert!(sends_own(&r));
    r.drive(min(32));
    assert!(!r.net.world().radio());
    r.drive(min(5 * 24 * 60));
    assert!(!r.net.world().radio());
    let r = replug(r, false, None);
    assert!(sends_own(&r), "einmal Einstecken genügt");
}

#[test]
fn unknown_time_keeps_sending_until_it_is_set() {
    let mut r = owner(evening(), None, false);
    r.drive(min(9 * 60));
    assert!(sends_own(&r));
    // Das Handy bringt die Zeit mit: 12 Uhr, also Ruhe, sobald es weg ist.
    r.device.hotspot_used();
    *r.clock.lock().unwrap() = Some(12 * 60 + 1440 - 9 * 60);
    r.device.clock_changed();
    r.work();
    r.drive_for(min(4));
    r.drive_for(min(12));
    assert!(!r.net.world().radio());
    // In der Ruhe vorgestellt auf 18 Uhr.
    *r.clock.lock().unwrap() = Some(18 * 60 + 2 * 1440 - r.net.now().as_secs() / 60);
    r.device.clock_changed();
    r.work();
    assert!(sends_own(&r));
    // Ohne Bescheid (Sommerzeit) fällt es nach spätestens zehn Minuten auf.
    *r.clock.lock().unwrap() = Some(22 * 60 + 2 * 1440 - r.net.now().as_secs() / 60);
    r.drive_for(min(11));
    assert!(!r.net.world().radio());
    *r.clock.lock().unwrap() = None;
    r.drive_for(min(11));
    assert!(sends_own(&r), "Uhrzeit wieder unbekannt");
}

#[test]
fn someone_working_keeps_it_open() {
    let mut r = owner(evening(), hour(20), false);
    r.drive(min(55));
    for _ in 0..40 {
        r.device.hotspot_used();
        r.drive_for(min(2));
        assert!(sends_own(&r));
    }
    r.drive_for(min(12));
    assert!(!r.net.world().radio());
}

#[test]
fn shown_on_request_only() {
    let mut r = owner(HotspotTimes::Always, None, false);
    r.drive(min(60));
    assert!(r.seen().is_empty());
    r.device.show_hotspot().unwrap();
    r.work();
    assert!(matches!(r.last(), Seen::Show(Screen::Hotspot { own: true, code: None, .. })));
    r.device.show_hotspot().unwrap();
    r.work();
    r.drive_for(min(11));
    assert_eq!(r.last(), Seen::Resume);
    assert_eq!(r.seen().len(), 2);
    let r = Rig::settled();
    assert_eq!(r.device.show_hotspot().unwrap_err().code, "not_own");
    assert_eq!(r.device.leave_hotspot().unwrap_err().code, "not_own");
}

#[test]
fn dead_hotspot_never_tries_home() {
    let mut r = owner(HotspotTimes::Always, None, false);
    r.drive(min(5));
    r.net.world().hotspot_works = false;
    r.net.world().kill_hotspot();
    r.drive_for(min(30));
    assert_eq!(count(&r, "retry_known"), 0);
    assert!(matches!(r.last(), Seen::Show(Screen::Notice { .. })), "sonst weiß niemand, was los ist");
    r.net.world().hotspot_works = true;
    r.drive_for(min(3));
    assert!(sends_own(&r));
    assert_eq!((r.last(), r.shows()), (Seen::Resume, 1));
}

#[test]
fn into_another_wifi_with_a_password() {
    let mut r = owner(HotspotTimes::AfterPower, None, false);
    r.net.world().add_ap(Ap::new("Neu", "neuespasswort", [198, 51, 100, 4]));
    r.drive(min(25));
    r.device.connect(login("Neu", "vertippt!"), None).unwrap();
    r.work();
    assert!(sends_own(&r) && r.device.own_hotspot());
    assert_eq!(r.device.setup_progress().unwrap().problem, Some(ConnectError::WrongPassword));
    r.drive_for(min(20));
    assert!(sends_own(&r), "Zeit für den zweiten Versuch");
    r.device.connect(login("Neu", "neuespasswort"), None).unwrap();
    r.work();
    assert_eq!(r.net.world().joined(), Some("Neu"));
    assert!(!r.device.own_hotspot() && r.net.world().any_auto());
    let Seen::Show(Screen::Connected { url_ip, .. }) = r.last() else { panic!("{:?}", r.last()) };
    assert_eq!(url_ip, "http://198.51.100.4");
}

#[test]
fn way_back_without_the_old_wifi() {
    let mut r = owner(HotspotTimes::Always, None, false);
    r.net.world().remove_ap(HOME);
    r.device.leave_hotspot().unwrap();
    r.work();
    assert!(sends_own(&r) && r.device.hotspot_status().unwrap().own);
    let p = r.device.setup_progress().unwrap();
    assert_eq!((p.state, p.problem), ("hotspot", Some(ConnectError::Other("home_unreachable".into()))));
    assert!(!r.net.world().any_auto());
}

#[test]
fn setup_for_a_new_wifi_from_own() {
    let mut r = owner(HotspotTimes::Always, None, false);
    r.drive(min(5));
    r.device.open_hotspot().unwrap();
    r.work();
    assert_eq!(on_air(&r), Some((SPOT.into(), KEY.into(), false)));
    assert!(!r.device.own_hotspot() && r.device.hotspot_status().unwrap().own);
    assert!(matches!(r.last(), Seen::Show(Screen::Hotspot { own: false, .. })));
    r.device.connect(login(HOME, "falschfalsch"), None).unwrap();
    r.work();
    assert!(!r.device.own_hotspot() && r.device.hotspot_active(), "gleich noch einmal versuchen");
    r.drive_for(min(12));
    assert!(sends_own(&r) && r.device.own_hotspot(), "ungenutzt zurück");
    assert_eq!(r.last(), Seen::Resume);
    r.device.open_hotspot().unwrap();
    r.work();
    r.device.connect(login(HOME, PW), None).unwrap();
    r.work();
    assert!(r.runner.machine().online() && !r.device.hotspot_status().unwrap().own);
}

#[test]
fn plug_trick_in_both_modes() {
    for own in [false, true] {
        let mut r = if own { owner(evening(), hour(3), true) } else { Rig::new(homely(), true, true) };
        assert!(r.device.hotspot_active());
        let secret = code(&r).unwrap();
        assert!(secret.len() == 6 && secret.bytes().all(|b| b.is_ascii_digit()));
        let wrong = if secret == "000000" { "000001" } else { "000000" };
        let e = r.device.take_reset_code(wrong).unwrap_err();
        assert!(e.code == "wrong_code" && !e.message.de.contains(&secret) && e.message.de.contains('4'));
        r.device.take_reset_code(&format!(" {secret} ")).unwrap();
        assert_eq!(r.device.take_reset_code(&secret).unwrap_err().code, "no_code", "nur einmal");
        r.work();
        if own {
            assert_eq!(r.last(), Seen::Resume);
        } else {
            assert_eq!(code(&r), None, "ein verbrauchter Code steht nicht mehr da");
        }
    }
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn is_hint(s: &Seen) -> bool {
    matches!(s, Seen::Show(Screen::Notice { title, lines, .. })
        if title.de == "Passwort vergessen?" && lines[0].de.contains("noch einmal"))
}

/// Ganzer Weg ohne Vorwissen: Der zweite kurze Start weist auf den dritten hin.
#[test]
fn second_plug_hints_at_the_third() {
    // Gezählt wird ab Programmstart, rund 50 s nach dem Einstecken.
    for wait in [5, 60, 110, 121, 230] {
        let pull = |r: Rig, id: &str| {
            let (net, dir) = (r.net.power_cycle(), r.dir.clone());
            drop(r);
            Rig::boot(net, dir, hour(3), id)
        };
        let mut r = pull(owner(evening(), hour(3), false), "a");
        assert!(!r.seen().iter().any(is_hint), "beim ersten Start nichts");
        r.drive_for(secs(wait));
        let mut r = pull(r, "b");
        assert!(is_hint(&r.last()) && sends_own(&r));
        r.drive_for(secs(wait));
        let due = wait >= 121;
        assert_eq!(r.last() == Seen::Resume, due, "Hinweis nach {wait} s");
        let mut r = pull(r, "c");
        let Seen::Show(Screen::Hotspot { ssid, password, code, url, .. }) = r.last() else { panic!("kein Zugang") };
        assert!(ssid == SPOT && password == KEY && code.is_some());
        assert_eq!(url, "http://10.42.0.1/login", "der Code gehört auf die Anmeldeseite");
        r.drive_for(min(16));
        assert_eq!(r.last(), Seen::Resume);
        r = pull(r, "d");
        assert!(!r.seen().iter().any(is_hint), "die Folge beginnt von vorn");
        r.drive_for(secs(241));
        let r = pull(r, "e");
        assert!(!r.seen().iter().any(is_hint), "lange genug gelaufen");
    }
}

/// Der Hinweis erscheint einmal je Start, auch wenn nur der Dienst neu startet,
/// und nie im Heim-WLAN.
#[test]
fn hint_only_once_and_only_in_own_mode() {
    let r = owner(HotspotTimes::Always, None, false);
    let (net, dir) = (r.net.power_cycle(), r.dir.clone());
    drop(r);
    Identity::load(&dir.0, None).unwrap().note_start("a");
    let r = Rig::boot(net.clone(), dir.clone(), None, "b");
    assert!(is_hint(&r.last()));
    drop(r);
    let mut r = Rig::boot(net, dir, None, "b");
    r.drive_for(min(3));
    assert!(!r.seen().iter().any(is_hint));

    let r = Rig::settled();
    let (net, dir) = (r.net.power_cycle(), r.dir.clone());
    drop(r);
    Identity::load(&dir.0, None).unwrap().note_start("a");
    let mut r = Rig::boot(net, dir, None, "b");
    r.drive_for(min(3));
    assert!(!r.seen().iter().any(is_hint));
}

/// Wer beim Hinweis „Auf dem Display zeigen“ wählt, bekommt den Zugang.
#[test]
fn hint_gives_way_to_a_wish() {
    let r = owner(HotspotTimes::Always, None, false);
    let (net, dir) = (r.net.power_cycle(), r.dir.clone());
    drop(r);
    Identity::load(&dir.0, None).unwrap().note_start("a");
    let mut r = Rig::boot(net, dir, None, "b");
    r.device.show_hotspot().unwrap();
    r.work();
    r.drive_for(min(4));
    assert_eq!(code(&r), None);
}

#[test]
fn code_ends_after_five_tries_or_fifteen_minutes() {
    let mut r = owner(HotspotTimes::Always, None, true);
    let secret = code(&r).unwrap();
    for bad in ["", "1", "abcdef", "12345678901234567890", "ä"] {
        assert!(r.device.take_reset_code(bad).is_err());
    }
    assert_eq!(r.device.take_reset_code(&secret).unwrap_err().code, "no_code");
    r.work();
    assert_eq!(code(&r), None);

    let mut r = owner(HotspotTimes::Always, None, true);
    let secret = code(&r).unwrap();
    r.drive(min(16));
    assert_eq!(r.last(), Seen::Resume);
    assert_eq!(r.device.take_reset_code(&secret).unwrap_err().code, "no_code");

    // Ohne dreimaliges Einstecken und ohne Passwort gibt es keinen.
    let r = owner(HotspotTimes::Always, None, false);
    assert_eq!(r.device.take_reset_code("123456").unwrap_err().code, "no_code");
    let r = Rig::new(homely(), false, true);
    assert_eq!(code(&r), None);
}

#[test]
fn a_flicker_changes_nothing() {
    let r = owner(evening(), hour(18), false);
    let (net, dir) = (r.net.power_cycle(), r.dir.clone());
    drop(r);
    let mut results = Vec::new();
    for boot in ["a", "b"] {
        let rescue = Identity::load(&dir.0, None).unwrap().note_start(boot);
        results.push(rescue);
        let r = Rig::with_clock(net.power_cycle(), true, rescue, dir.clone(), hour(18));
        assert!(sends_own(&r) && r.seen().is_empty());
    }
    assert_eq!(results, [false, false]);
    // Der zweite Lauf hält durch, der nächste Start ist wieder der erste.
    let mut r = Rig::with_clock(net, true, false, dir.clone(), hour(18));
    r.drive(min(5));
    drop(r);
    let mut i = Identity::load(&dir.0, None).unwrap();
    assert!(!i.note_start("c") && !i.note_start("d") && i.note_start("e"));
}

#[test]
fn own_without_a_frame_password_stays_open() {
    // zuruecksetzen.txt hat nur das Passwort des Rahmens entfernt.
    let dir = Arc::new(TempDir::new());
    Identity::load(&dir.0, None).unwrap().set_own(&spot(HotspotTimes::AfterPower)).unwrap();
    let mut r = Rig::with_dir(homely(), false, false, dir);
    r.drive(min(120));
    assert!(sends_own(&r) && matches!(r.last(), Seen::Show(Screen::Hotspot { .. })));
    r.device.hotspot_used();
    r.work();
    assert_eq!(r.last(), Seen::Resume);
    r.drive_for(min(12));
    assert!(!r.net.world().radio());
}

#[test]
fn renaming_the_frame_keeps_the_hotspot() {
    let mut r = Rig::new(FakeNet::default(), false, false);
    let before = on_air(&r);
    r.device.rename("Küche oben").unwrap();
    r.work();
    r.device.connect(login("Weg", PW), None).unwrap();
    r.work();
    assert_eq!(on_air(&r), before, "mitten in der Einrichtung fände das Handy ihn nicht wieder");
    let r = replug(r, false, None);
    assert_eq!(on_air(&r).unwrap().0, "Kueche-oben");
}

/// Der Strom fällt vor und nach jedem einzelnen Schritt eines Wechsels aus.
#[test]
fn power_cut_at_every_step() {
    type Change = fn(&mut Rig);
    let to_own: Change = |r| {
        r.device.set_hotspot(spot(HotspotTimes::Always)).unwrap();
        r.work();
        r.device.hotspot_used();
        r.work();
    };
    let new_name: Change = |r| {
        r.device.set_hotspot(HotspotConfig { ssid: "Neu".into(), ..spot(HotspotTimes::Always) }).unwrap();
        r.work();
        r.device.hotspot_used();
        r.work();
    };
    let leave: Change = |r| {
        r.device.leave_hotspot().unwrap();
        r.work();
    };
    let connect: Change = |r| {
        r.device.connect(login(HOME, PW), None).unwrap();
        r.work();
    };
    for (what, own, change) in
        [("eigener", false, to_own), ("Name", true, new_name), ("zurück", true, leave), ("WLAN", true, connect)]
    {
        let mut cuts = 0;
        for fuse in 0.. {
            let mut r = if own { owner(HotspotTimes::Always, None, false) } else { Rig::settled() };
            r.net.world().fuse = Some(fuse);
            let cut = catch_unwind(AssertUnwindSafe(|| change(&mut r)));
            r.net.world().fuse = None;
            let done = cut.is_ok();
            if let Err(e) = cut {
                assert!(e.is::<PowerCut>(), "{what} {fuse}: anderer Fehler");
                cuts += 1;
            }
            let mut r = replug(r, false, None);
            r.drive(min(3));
            let i = Identity::load(&r.dir.0, None).unwrap();
            if i.own_hotspot() {
                let c = i.hotspot();
                assert_eq!(on_air(&r), Some((c.ssid, c.password, true)), "{what} {fuse}");
                assert!(!r.net.world().any_auto(), "{what} {fuse}: nicht stillgelegt");
            } else {
                assert_eq!(r.net.world().joined(), Some(HOME), "{what} {fuse}");
                assert!(r.net.world().any_auto() && !i.parked(), "{what} {fuse}: nicht freigegeben");
            }
            assert!(r.net.world().knows(HOME));
            if done {
                assert_eq!(i.own_hotspot(), what == "eigener" || what == "Name", "{what}");
                break;
            }
        }
        assert!(cuts >= 5, "{what}: nur {cuts} Schnitte");
    }
}

#[test]
fn power_cut_during_the_trial() {
    let mut r = Rig::settled();
    r.device.set_hotspot(spot(HotspotTimes::Always)).unwrap();
    r.work();
    let mut r = replug(r, false, None);
    r.drive(min(3));
    assert!(r.runner.machine().online() && matches!(r.runner.machine().state(), SetupState::Online));
    assert!(!r.device.own_hotspot());
}

/// Uhr der Wand im Test, aus Sicht des Rahmens.
fn wall(r: &Rig) -> Option<u64> {
    r.clock.lock().unwrap().map(|at| (at + r.net.now().as_secs() / 60) % 1440)
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }
}

/// Zufällige Folgen: Ruhe nur, wenn sie gewollt ist, und Einstecken hilft immer.
#[test]
fn random_owners() {
    let mut rested = 0;
    for seed in 0..200u64 {
        let mut d = Dice(seed * 0x9e37_79b9 + 7);
        let shaky = seed % 4 == 3;
        let pick = |d: &mut Dice| match d.roll(4) {
            0 => HotspotTimes::Always,
            1 => HotspotTimes::AfterPower,
            _ => {
                let from = d.roll(1440) as u16;
                HotspotTimes::Daily { from, to: (from + 1 + d.roll(1438) as u16) % 1440 }
            }
        };
        let times = pick(&mut d);
        let mut r = owner(times, (d.roll(3) > 0).then(|| d.roll(1440)), d.roll(6) == 0);
        for step in 0..60 {
            r.drive_for(Duration::from_secs(1 + d.roll(5000)));
            match d.roll(16) {
                0 | 1 => r.device.hotspot_used(),
                2 => {
                    let ssid = if d.roll(2) == 0 { SPOT } else { "Neu" };
                    let c = HotspotConfig { ssid: ssid.into(), ..spot(pick(&mut d)) };
                    let _ = r.device.set_hotspot(c);
                }
                3 => drop(r.device.leave_hotspot()),
                4 => {
                    let pw = if d.roll(2) == 0 { PW } else { "falschfalsch" };
                    drop(r.device.connect(login(HOME, pw), None));
                }
                5 => drop(r.device.open_hotspot()),
                6 => drop(r.device.show_hotspot()),
                7 => {
                    *r.clock.lock().unwrap() = (d.roll(4) > 0).then(|| d.roll(1440));
                    r.device.clock_changed();
                }
                8 => r.net.world().kill_hotspot(),
                9 => r.net.world().remove_ap(HOME),
                10 => r.net.world().add_ap(home()),
                11 if shaky => {
                    let mut w = r.net.world();
                    w.hotspot_works = !w.hotspot_works;
                }
                12 => {
                    let at = (d.roll(3) > 0).then(|| d.roll(1440));
                    let trick = d.roll(4) == 0;
                    r = replug(r, trick, at);
                }
                _ => {}
            }
            r.work();
            r.work();
            r.drive_for(min(3));

            let s = r.device.hotspot_status().unwrap();
            if !r.net.world().radio() {
                rested += 1;
                let here = format!("Saat {seed}, Schritt {step}: {s:?}, Uhr {:?}, {:?}", wall(&r), r.net.now());
                assert!(s.own && s.trial_s.is_none() && r.net.now() >= min(30), "{here}");
                match (s.config.times, wall(&r)) {
                    (HotspotTimes::AfterPower, _) => {}
                    (HotspotTimes::Daily { from, to }, Some(at)) => {
                        let open = (u64::from(to) + 1440 - u64::from(from)) % 1440;
                        let into = (at + 1440 - u64::from(from)) % 1440;
                        assert!(into >= open || into <= 1, "{here}");
                    }
                    _ => panic!("{here}"),
                }
            }
            if s.own {
                assert!(shaky || r.net.world().joined().is_none(), "Saat {seed}, Schritt {step}");
            }
        }
        let dark = r.net.world().longest_dark;
        assert!(shaky || dark <= min(6), "Saat {seed}: {dark:?} nicht erreichbar");

        r.net.world().hotspot_works = true;
        r.net.world().add_ap(home());
        let own = r.device.hotspot_status().unwrap().own;
        let mut r = replug(r, false, hour(12));
        r.drive(min(3));
        assert!(r.device.hotspot_active() || r.runner.machine().online(), "Saat {seed}");
        assert_eq!(r.device.hotspot_status().unwrap().own, own, "Saat {seed}");
    }
    assert!(rested > 100, "Die Ruhe kommt auch vor: {rested}");
}
