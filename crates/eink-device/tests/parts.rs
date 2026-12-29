mod common;

use common::TempDir;
use eink_core::NetEvent;
use eink_device::identity::{hostname, Identity};
use eink_device::netlink::{parse, Filter, Raw, Watch};
use eink_device::{apply_pending_reset, LinuxSystem, System};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

fn message(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut m = Vec::new();
    m.extend((16 + body.len() as u32).to_ne_bytes());
    m.extend(kind.to_ne_bytes());
    m.extend([0; 10]);
    m.extend(body);
    m.resize(m.len().div_ceil(4) * 4, 0);
    m
}

fn link(index: i32, flags: u32) -> Vec<u8> {
    let mut b = vec![0, 0, 1, 0];
    b.extend(index.to_ne_bytes());
    b.extend(flags.to_ne_bytes());
    b.extend([0xff; 4]);
    message(16, &b)
}

fn addr(kind: u16, index: u32, ip: [u8; 4]) -> Vec<u8> {
    let mut b = vec![2, 24, 0, 0];
    b.extend(index.to_ne_bytes());
    // IFA_LABEL davor, IFA_ADDRESS und IFA_LOCAL danach.
    b.extend([10, 0, 3, 0]);
    b.extend(b"wlan0\0\0\0");
    for k in [1u16, 2] {
        b.extend(8u16.to_ne_bytes());
        b.extend(k.to_ne_bytes());
        b.extend(ip);
    }
    message(kind, &b)
}

#[test]
fn reads_kernel_messages() {
    const UP: u32 = 1 << 16;
    let home = [192, 0, 2, 10];
    let mut buf = link(3, UP);
    buf.extend(link(2, UP)); // andere Karte
    buf.extend(addr(20, 3, home));
    buf.extend(addr(21, 3, home));
    buf.extend(link(3, 0));
    assert_eq!(
        parse(&buf, 3),
        [Raw::Link(true), Raw::AddrNew(home.into()), Raw::AddrGone(home.into()), Raw::Link(false)]
    );
    for cut in 0..buf.len() {
        parse(&buf[..cut], 3);
    }
    parse(&[0xff; 64], 3);
    parse(&[0; 64], 3);
}

#[test]
fn only_changes_become_events() {
    let mut f = Filter::default();
    let home = [192, 0, 2, 10].into();
    assert_eq!(f.feed(Raw::Link(true)), Some(NetEvent::LinkUp));
    assert_eq!(f.feed(Raw::Link(true)), None);
    assert_eq!(f.feed(Raw::AddrNew([10, 42, 0, 1].into())), None, "eigener Hotspot");
    assert_eq!(f.feed(Raw::AddrNew([169, 254, 3, 4].into())), None);
    assert_eq!(f.feed(Raw::AddrNew(home)), Some(NetEvent::AddressChanged(home.into())));
    assert_eq!(f.feed(Raw::AddrGone([10, 42, 0, 1].into())), None);
    assert_eq!(f.feed(Raw::AddrGone(home)), Some(NetEvent::LinkDown));
    assert_eq!(f.feed(Raw::Link(false)), Some(NetEvent::LinkDown));
    assert_eq!(f.feed(Raw::Link(false)), None);
}

#[test]
fn waker_ends_the_wait() {
    let mut w = Watch::new("gibtesnicht0").unwrap();
    let wake = w.waker();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        wake();
        wake();
    });
    let begin = Instant::now();
    assert_eq!(w.wait(Duration::from_secs(20)), None);
    assert!(begin.elapsed() < Duration::from_secs(5));
    let begin = Instant::now();
    w.wait(Duration::from_millis(50));
    assert!(begin.elapsed() >= Duration::from_millis(45), "ein alter Weckruf wirkt nicht nach");
}

#[test]
fn identity_is_stable_and_private() {
    let dir = TempDir::new();
    let a = Identity::load(&dir.0, Some("10000000abcdef01\0")).unwrap();
    let b = Identity::load(&dir.0, None).unwrap();
    assert_eq!((a.name(), a.password()), (b.name(), b.password()));
    assert_eq!(a.password().len(), 10);
    assert!(!a.password().contains(['0', 'o', '1', 'l', 'i']));
    let file = dir.0.join("device.json");
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    fs::write(&file, b"{kaputt").unwrap();
    let c = Identity::load(&dir.0, Some("10000000abcdef01")).unwrap();
    assert_eq!(c.password().len(), 10);
    let other = TempDir::new();
    let d = Identity::load(&other.0, Some("10000000abcdef01")).unwrap();
    assert_eq!(c.name(), d.name(), "neue Karte, gleicher Name");
    assert_ne!(c.password(), d.password());
}

#[test]
fn three_short_starts_ask_for_the_hotspot() {
    let dir = TempDir::new();
    let start = |boot: &str| Identity::load(&dir.0, None).unwrap().note_start(boot);
    assert!(!start("a"));
    assert!(!start("a"), "Neustart nur des Dienstes");
    assert!(!start("b"));
    assert!(start("c"));
    assert!(!start("d"), "danach von vorn");
    assert!(!start("e"));
    let mut i = Identity::load(&dir.0, None).unwrap();
    assert!(i.note_start("f"));
    i.settled();
    assert!(!start("g"));
    Identity::load(&dir.0, None).unwrap().settled();
    assert!(!start("h") && !start("i"), "dazwischen lief er lange genug");
}

/// Entscheidung 68: Neue Rahmen heißen nach dem Produkt, eingerichtete behalten Namen, WLAN und Passwort.
#[test]
fn new_name_for_new_frames_only() {
    let dir = TempDir::new();
    let i = Identity::load(&dir.0, Some("00000000abcdef01")).unwrap();
    let end = i.name().strip_prefix("eink-display-").unwrap().to_string();
    assert_eq!((end.len(), i.ssid()), (4, format!("Paper-Pictures-{end}")));
    let again = TempDir::new();
    assert_eq!(Identity::load(&again.0, Some("00000000abcdef01")).unwrap().name(), i.name(), "neue Karte, gleicher Name");

    let old = TempDir::new();
    let file = old.0.join("device.json");
    fs::write(&file, r#"{"version":1,"name":"bilderrahmen-ab12","hotspot_password":"abcdefghjk"}"#).unwrap();
    let before = fs::read(&file).unwrap();
    for _ in 0..2 {
        let i = Identity::load(&old.0, Some("00000000abcdef01")).unwrap();
        assert_eq!((i.name(), i.ssid().as_str(), i.password()), ("bilderrahmen-ab12", "Bilderrahmen-ab12", "abcdefghjk"));
    }
    assert_eq!(fs::read(&file).unwrap(), before, "die Datei wird nicht umgeschrieben");
}

#[test]
fn network_names() {
    assert_eq!(hostname("Küche oben").as_deref(), Some("kueche-oben"));
    assert_eq!(hostname("  Omas Rahmen!! ").as_deref(), Some("omas-rahmen"));
    assert_eq!(hostname("🎄"), None);
    assert!(hostname(&"ab ".repeat(40)).unwrap().len() <= 32);
}

fn data() -> TempDir {
    let dir = TempDir::new();
    fs::create_dir_all(dir.0.join("designs/history")).unwrap();
    fs::create_dir_all(dir.0.join("uploaded_images")).unwrap();
    for f in ["auth.json", "photos.json", "wear.json", "leben.json", "designs/a.json", "uploaded_images/x.jpg", "device.json"] {
        fs::write(dir.0.join(f), "{}").unwrap();
    }
    dir
}

#[test]
fn factory_reset_happens_at_the_next_start() {
    for keep in [true, false] {
        let dir = data();
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = calls.clone();
        let run = Box::new(move |a: &[&str]| {
            log.lock().unwrap().push(a.join(" "));
            Ok(())
        });
        assert!(!apply_pending_reset(&dir.0).unwrap());
        LinuxSystem::with_run(&dir.0, None, run).factory_reset(keep).unwrap();
        assert_eq!(*calls.lock().unwrap(), ["systemctl --no-ask-password reboot"]);
        assert!(dir.0.join("auth.json").exists(), "bis zum Neustart bleibt alles");
        assert!(apply_pending_reset(&dir.0).unwrap());
        for gone in ["auth.json", "designs", "device.json", "zuruecksetzen.json"] {
            assert!(!dir.0.join(gone).exists(), "{gone}");
        }
        assert!(dir.0.join("wear.json").exists(), "Verschleiß gehört zum Display");
        assert!(dir.0.join("leben.json").exists(), "sonst finge die Zählung beim Server neu an");
        assert_eq!(dir.0.join("uploaded_images/x.jpg").exists(), keep);
        assert_eq!(dir.0.join("photos.json").exists(), keep);
        assert!(!apply_pending_reset(&dir.0).unwrap());
    }
}

/// Kopfüber eingebaut bleibt kopfüber, auch wenn sonst alles gelöscht wird und
/// der Strom mittendrin ausfällt. Vom Besitzer bleibt nichts.
#[test]
fn a_frame_built_upside_down_stays_so() {
    for keep in ["{\"keep_photos\":false}", "{\"keep_photos\":true}"] {
        for (turned, stays) in [(true, true), (false, false)] {
            let dir = data();
            let prefs = dir.0.join("eink.json");
            let owner = eink_core::Prefs { rotate180: turned, device_name: "kueche".into(), holiday_state: "NI".into(), ..Default::default() };
            fs::write(&prefs, serde_json::to_vec(&owner).unwrap()).unwrap();
            for _ in 0..2 {
                fs::write(dir.0.join("zuruecksetzen.json"), keep).unwrap();
                assert!(apply_pending_reset(&dir.0).unwrap());
                assert_eq!(prefs.exists(), stays);
            }
            if stays {
                let now: eink_core::Prefs = serde_json::from_slice(&fs::read(&prefs).unwrap()).unwrap();
                assert_eq!(now, eink_core::Prefs { rotate180: true, ..Default::default() });
                let store = eink_core::Store::open(&dir.0).unwrap();
                assert!(store.prefs().rotate180 && store.auth_hash().is_none());
            }
        }
    }
}

#[test]
fn reset_does_not_follow_links() {
    let dir = data();
    let outside = TempDir::new();
    fs::write(outside.0.join("wichtig"), "x").unwrap();
    std::os::unix::fs::symlink(&outside.0, dir.0.join("verweis")).unwrap();
    fs::write(dir.0.join("zuruecksetzen.json"), "{\"keep_photos\":false}").unwrap();
    apply_pending_reset(&dir.0).unwrap();
    assert!(outside.0.join("wichtig").exists());
    assert!(!dir.0.join("verweis").exists());
}

#[test]
fn update_without_updater_is_explained() {
    let dir = data();
    let mut s = LinuxSystem::with_run(&dir.0, None, Box::new(|_| Ok(())));
    assert!(s.check_update().unwrap_err().de.contains("nicht selbst aktualisieren"));
}
