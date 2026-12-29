//! Drehbücher: Was ein Mensch erlebt, vom Einstecken bis zum Bild.

mod common;

use common::*;
use eink_core::ports::DevicePort;
use eink_core::{ConnectError, NetMode, Screen, Why};
use eink_device::fake::{Ap, FakeNet};
use eink_device::SetupState;
use std::time::Duration;

fn first_run() -> Rig {
    let net = FakeNet::default();
    net.world().add_ap(home());
    Rig::new(net, false, false)
}

#[test]
fn first_start_to_first_picture() {
    let mut r = first_run();
    let Seen::Show(Screen::Hotspot { ssid, password, url, problem: None, own: false, code: None, .. }) = r.last() else {
        panic!("{:?}", r.last())
    };
    assert!(ssid.starts_with("Paper-Pictures-") && password.len() == 10);
    assert_eq!(url, "http://10.42.0.1");
    assert!(r.device.hotspot_active());
    let p = r.device.setup_progress().unwrap();
    assert_eq!((p.state, p.networks[0].ssid.as_str()), ("hotspot", HOME));

    r.device.connect(login(HOME, PW), Some("kalender".into())).unwrap();
    assert_eq!(r.device.setup_progress().unwrap().state, "connecting");
    r.work();
    assert_eq!(r.display.template.lock().unwrap().as_deref(), Some("kalender"));
    assert!(!r.device.hotspot_active());
    assert_eq!(r.device.setup_progress().unwrap().state, "online");
    let Seen::Show(Screen::Connected { url_ip, url_name, start: None }) = r.last() else { panic!() };
    assert_eq!(url_ip, "http://192.0.2.10");
    assert!(url_name.starts_with("http://eink-display-") && url_name.ends_with(".local"));
    assert_eq!(r.shows(), 2);

    r.drive_for(min(11));
    assert_eq!(r.last(), Seen::Resume);
    r.drive_for(min(600));
    assert_eq!(r.seen().len(), 3, "danach Ruhe");
}

#[test]
fn wrong_password_then_right() {
    let mut r = first_run();
    r.device.connect(login(HOME, "falschfalsch"), None).unwrap();
    r.work();
    assert!(r.device.hotspot_active(), "Hotspot ist wieder da");
    assert!(r.problem().unwrap().contains("Passwort abgelehnt"), "{:?}", r.problem());
    assert_eq!(r.device.setup_progress().unwrap().problem, Some(ConnectError::WrongPassword));
    // Noch einmal falsch: Das Display sagt schon das Richtige.
    r.device.connect(login(HOME, "wiederfalsch"), None).unwrap();
    r.work();
    assert_eq!(r.shows(), 2);
    r.device.connect(login(HOME, PW), None).unwrap();
    r.work();
    assert!(r.runner.machine().online());
    assert_eq!(r.shows(), 3, "höchstens drei Bilder je Einrichtung");
}

/// Das Geheimnis für die erste Anmeldung übersteht ein falsches Passwort und
/// steht danach genau einmal auf dem Display.
#[test]
fn the_first_sign_in_is_shown_once() {
    let mut r = first_run();
    r.device.sign_in_with("alt".into());
    r.work();
    r.device.connect(login(HOME, "falschfalsch"), None).unwrap();
    r.work();
    r.device.sign_in_with("geheim".into());
    r.work();
    r.device.connect(login(HOME, PW), None).unwrap();
    r.work();
    let codes: Vec<_> = r.seen().into_iter().filter_map(|s| match s {
        Seen::Show(Screen::Connected { start, .. }) => Some(start),
        _ => None,
    }).collect();
    assert_eq!(codes, [Some("geheim".to_string())]);
    r.device.open_hotspot().unwrap();
    r.work();
    r.device.connect(login(HOME, PW), None).unwrap();
    r.work();
    assert!(matches!(r.last(), Seen::Show(Screen::Connected { start: None, .. })), "{:?}", r.last());
}

#[test]
fn every_failure_has_a_screen_and_a_way_back() {
    for (ap, password, want) in [
        (None, PW, "nicht zu finden"),
        (Some(Ap { ip: None, ..home() }), PW, "vergibt keine Adresse"),
        (Some(home()), "falschfalsch", "Passwort abgelehnt"),
    ] {
        let net = FakeNet::default();
        if let Some(ap) = ap {
            net.world().add_ap(ap);
        }
        let mut r = Rig::new(net, false, false);
        r.device.connect(login(HOME, password), None).unwrap();
        r.work();
        let text = r.problem().unwrap();
        assert!(text.contains(want), "{text}");
        assert!(text.chars().count() <= 100, "{text}");
        assert!(r.device.hotspot_active());
        // Ursache behoben: Der zweite Versuch gelingt.
        r.net.world().add_ap(home());
        r.device.connect(login(HOME, PW), None).unwrap();
        r.work();
        assert!(r.runner.machine().online());
        assert!(r.shows() <= 3);
    }
}

#[test]
fn different_failures_do_not_flood_the_display() {
    let mut r = first_run();
    r.device.connect(login(HOME, "falschfalsch"), None).unwrap();
    r.work();
    r.device.connect(login("Gibtesnicht", PW), None).unwrap();
    r.work();
    assert_eq!(r.shows(), 2);
    assert_eq!(r.device.setup_progress().unwrap().problem, Some(ConnectError::NotFound), "die Seite weiß es");
    r.drive_for(min(11));
    assert!(r.problem().unwrap().contains("Gibtesnicht"), "später zieht das Display nach");
    assert_eq!(r.shows(), 3);
}

#[test]
fn router_away_ten_minutes() {
    let mut r = Rig::settled();
    let gone = r.net.now();
    r.net.world().remove_ap(HOME);
    r.net.at(gone + min(10), |w| w.add_ap(home()));
    r.drive(gone + min(4));
    assert!(r.seen().is_empty(), "das Bild bleibt vorerst stehen");
    r.drive(gone + min(7));
    assert!(r.problem().unwrap().contains("verbindet sich der Rahmen von selbst"));
    r.drive(gone + min(15));
    assert!(r.runner.machine().online());
    assert_eq!(r.last(), Seen::Resume);
    assert_eq!(r.shows(), 1);
    assert!(r.net.world().longest_dark <= min(7));
}

#[test]
fn short_outage_is_invisible() {
    let mut r = Rig::settled();
    let gone = r.net.now();
    r.net.world().remove_ap(HOME);
    r.net.at(gone + min(3), |w| w.add_ap(home()));
    r.drive(gone + min(30));
    assert!(r.runner.machine().online());
    assert!(r.seen().is_empty());
}

#[test]
fn slow_router_after_power_cut() {
    let net = FakeNet::default();
    net.world().learn(HOME, PW);
    net.at(min(3), |w| w.add_ap(home()));
    let mut r = Rig::new(net, true, false);
    r.drive(min(20));
    assert!(r.runner.machine().online() && r.seen().is_empty());
}

#[test]
fn power_cut_while_connecting() {
    // Passwort des Rahmens ist gespeichert, das WLAN noch nicht.
    let r = first_run();
    r.device.connect(login(HOME, PW), None).unwrap();
    let dir = r.dir.clone();
    let old = r.seen();
    drop(r);
    let net = FakeNet::default();
    net.world().add_ap(home());
    let mut r = Rig::with_dir(net, true, false, dir);
    assert!(matches!(r.runner.machine().state(), SetupState::Hotspot { why: Why::FirstRun, .. }));
    assert_eq!(r.last(), old[0], "gleicher Name, gleiches Passwort");
    r.device.connect(login(HOME, PW), None).unwrap();
    r.work();
    assert!(r.runner.machine().online());
}

#[test]
fn address_change_is_announced_once_a_day() {
    let mut r = Rig::settled();
    r.net.world().move_to(HOME, [192, 0, 2, 77]);
    r.drive_for(min(1));
    let Seen::Show(Screen::Connected { url_ip, .. }) = r.last() else { panic!() };
    assert_eq!(url_ip, "http://192.0.2.77");
    r.drive_for(min(15));
    assert_eq!(r.last(), Seen::Resume);
    r.net.world().move_to(HOME, [192, 0, 2, 78]);
    r.drive_for(min(60));
    assert_eq!(r.shows(), 1);
    // Während die Adresse auf dem Display steht, darf sie nicht falsch sein.
    r.drive_for(min(24 * 60));
    r.net.world().move_to(HOME, [192, 0, 2, 79]);
    r.drive_for(min(1));
    r.net.world().move_to(HOME, [192, 0, 2, 80]);
    r.drive_for(min(5));
    let Seen::Show(Screen::Connected { url_ip, .. }) = r.last() else { panic!() };
    assert_eq!(url_ip, "http://192.0.2.80");
}

#[test]
fn new_address_after_power_cut_is_announced() {
    let mut r = Rig::settled();
    r.drive_for(min(1));
    let dir = r.dir.clone();
    drop(r);
    let net = FakeNet::default();
    net.world().add_ap(Ap::new(HOME, PW, [192, 0, 2, 200]));
    net.world().learn(HOME, PW);
    let mut r = Rig::with_dir(net, true, false, dir);
    r.drive(min(2));
    assert!(matches!(r.last(), Seen::Show(Screen::Connected { .. })));
}

#[test]
fn failed_change_returns_to_the_old_wifi() {
    let mut r = Rig::settled();
    r.net.world().add_ap(Ap::new("Neu", "neuespasswort", [198, 51, 100, 4]));
    r.device.open_hotspot().unwrap();
    r.work();
    assert_eq!(r.problem(), None);
    r.device.connect(login("Neu", "vertippt!"), None).unwrap();
    r.work();
    assert_eq!(r.net.world().joined(), Some(HOME));
    let Seen::Show(Screen::Notice { title, lines, qr }) = r.last() else { panic!("{:?}", r.last()) };
    assert!(title.de.contains("nicht geklappt") && lines[0].de.contains("„Neu“"));
    assert_eq!(qr.as_deref(), Some("http://192.0.2.10"));
    r.drive_for(min(11));
    assert_eq!(r.last(), Seen::Resume);
    assert_eq!(r.shows(), 2);
}

#[test]
fn failed_change_without_old_wifi_reopens_the_hotspot() {
    let mut r = Rig::settled();
    r.device.open_hotspot().unwrap();
    r.work();
    r.net.world().remove_ap(HOME);
    r.device.connect(login("Neu", PW), None).unwrap();
    r.work();
    assert!(r.device.hotspot_active());
    assert!(r.problem().unwrap().contains("„Neu“"));
    // Das alte Netz kommt wieder, ohne dass jemand etwas tut.
    r.net.world().add_ap(home());
    r.drive_for(min(25));
    assert!(r.runner.machine().online());
}

#[test]
fn successful_change() {
    let mut r = Rig::settled();
    r.net.world().add_ap(Ap::new("Neu", "neuespasswort", [198, 51, 100, 4]));
    r.device.open_hotspot().unwrap();
    r.work();
    r.device.connect(login("Neu", "neuespasswort"), None).unwrap();
    r.work();
    let Seen::Show(Screen::Connected { url_ip, .. }) = r.last() else { panic!() };
    assert_eq!(url_ip, "http://198.51.100.4");
}

#[test]
fn unused_change_goes_back_by_itself() {
    let mut r = Rig::settled();
    r.device.open_hotspot().unwrap();
    r.work();
    r.drive_for(min(9));
    assert!(r.device.hotspot_active());
    r.drive_for(min(3));
    assert!(r.runner.machine().online());
    assert_eq!(r.last(), Seen::Resume);
}

#[test]
fn someone_on_the_page_is_not_cut_off() {
    let mut r = Rig::settled();
    r.net.world().remove_ap(HOME);
    r.drive_for(min(6));
    assert!(r.device.hotspot_active());
    let calls = r.net.world().calls.len();
    for _ in 0..14 {
        r.device.setup_progress().unwrap();
        r.drive_for(min(1));
        assert!(r.device.hotspot_active());
    }
    assert_eq!(r.net.world().calls.len(), calls);
}

#[test]
fn a_phone_that_stays_connected_does_not_block_the_return() {
    let mut r = Rig::settled();
    r.net.world().remove_ap(HOME);
    r.drive_for(min(7));
    r.net.world().clients = 1;
    r.net.world().add_ap(home());
    r.drive_for(min(20));
    assert!(r.runner.machine().online());
}

#[test]
fn forgotten_setup_never_joins_without_a_password() {
    // WLAN bekannt, aber das Passwort des Rahmens fehlt: Im Heimnetz wäre er gesperrt.
    let net = FakeNet::default();
    net.world().add_ap(home());
    net.world().learn(HOME, PW);
    let mut r = Rig::new(net, false, false);
    r.drive(min(120));
    assert!(r.device.hotspot_active());
    assert_eq!(r.shows(), 1);
}

#[test]
fn plug_trick_opens_the_hotspot() {
    let net = FakeNet::default();
    net.world().add_ap(home());
    net.world().learn(HOME, PW);
    let mut r = Rig::new(net, true, true);
    assert!(r.device.hotspot_active());
    // Solange der Code gilt, bleibt der Hotspot; danach kehrt er zurück.
    r.drive(min(14));
    assert!(r.device.hotspot_active());
    r.drive(min(17));
    assert!(r.runner.machine().online(), "ungenutzt kehrt er zurück");
}

#[test]
fn broken_radio_says_so_and_recovers() {
    let net = FakeNet::default();
    net.world().hotspot_works = false;
    net.world().add_ap(home());
    let mut r = Rig::new(net, false, false);
    r.drive(min(3));
    let Seen::Show(Screen::Notice { lines, .. }) = r.last() else { panic!("{:?}", r.seen()) };
    assert!(lines[0].de.contains("Stecker"));
    r.drive(min(30));
    assert_eq!(r.shows(), 1);
    r.net.world().hotspot_works = true;
    r.drive_for(min(3));
    assert!(r.device.hotspot_active());
    assert!(matches!(r.last(), Seen::Show(Screen::Hotspot { .. })));
}

#[test]
fn a_dying_hotspot_is_restarted() {
    let mut r = first_run();
    r.net.at(min(2), |w| w.kill_hotspot());
    r.drive(min(4));
    assert!(r.device.hotspot_active() && r.net.world().hotspot_on());
    assert_eq!(r.shows(), 1);
}

#[test]
fn rescan_refreshes_the_list_without_a_new_picture() {
    let mut r = first_run();
    r.net.world().add_ap(Ap::new("Nachbar", PW, [192, 0, 2, 9]));
    r.device.rescan().unwrap();
    r.work();
    assert_eq!(r.device.setup_progress().unwrap().networks.len(), 2);
    assert!(r.device.hotspot_active());
    assert_eq!(r.shows(), 1);
}

#[test]
fn second_connect_while_busy_is_refused() {
    let mut r = first_run();
    r.device.connect(login(HOME, PW), None).unwrap();
    assert_eq!(r.device.connect(login(HOME, PW), None).unwrap_err().status, 409);
    r.work();
    r.device.connect(login(HOME, PW), None).unwrap();
    r.work();
    assert_eq!(r.shows(), 2, "ein später Auftrag stört die Verbindung nicht");
    assert!(r.runner.machine().online());
}

#[test]
fn factory_reset_forgets_wifi_first() {
    let mut r = Rig::settled();
    r.device.factory_reset(true).unwrap();
    r.work();
    assert_eq!(r.net.world().calls.last().unwrap(), "forget_known");
    assert_eq!(r.system.calls(), ["factory_reset true"]);
}

#[test]
fn update_needs_a_check_first() {
    let mut r = Rig::settled();
    assert_eq!(r.device.install_update().unwrap_err().code, "no_update");
    let d = r.device.clone();
    let asked = std::thread::spawn(move || d.check_update().unwrap());
    while !asked.is_finished() {
        r.work();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(asked.join().unwrap().available.as_deref(), Some("2.1.0"));
    r.device.install_update().unwrap();
    r.work();
    assert_eq!(r.system.calls(), ["install 2.1.0"]);
}

/// Der echte Faden in echter Zeit: Aufträge wecken ihn sofort.
#[test]
fn thread_answers_and_stops() {
    let net = FakeNet::live();
    net.world().add_ap(home());
    net.world().learn(HOME, PW);
    let dir = std::sync::Arc::new(TempDir::new());
    let r = Rig::with_dir(net, true, false, dir);
    let Rig { runner, device, .. } = r;
    let thread = runner.spawn().unwrap();
    let begin = std::time::Instant::now();
    let s = device.status().unwrap();
    assert_eq!((s.mode, s.ssid.as_deref()), (NetMode::Online, Some(HOME)));
    device.stop();
    thread.join().unwrap();
    assert!(begin.elapsed() < Duration::from_secs(2));
}
