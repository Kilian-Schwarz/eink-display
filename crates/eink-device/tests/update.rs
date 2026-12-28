//! Signierte Updates und das Startskript, mit erfundenen Schlüsseln und
//! Shell-Skripten als "Programm".

use std::collections::HashMap;
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ed25519_compact::{KeyPair, Seed};
use eink_core::UpdateInfo;
use eink_device::update::{newer, signed_message, tar, valid_version, Config, Fetch, SignedUpdater, PREVIEW, STABLE, STEPS};
use eink_device::Updater;
use flate2::write::GzEncoder;
use flate2::Compression;

const OLD: &str = "2.0.0";
const NEW: &str = "2.1.0";

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "eink-upd-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `run` ist, was das Programm beim normalen Start tut.
fn program(version: &str, run: &str) -> Vec<u8> {
    format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo eink {version}; exit 0; fi\n\
         echo {version} >>\"$EINK_ROOT/starts\"\n{run}\n"
    )
    .into_bytes()
}

fn healthy(version: &str) -> Vec<u8> {
    program(version, &format!("echo {version} >\"$EINK_ROOT/healthy\"\nexit 0"))
}

fn put(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn install_layout(root: &Path) {
    put(&root.join("versions").join(OLD).join("eink"), &healthy(OLD));
    std::os::unix::fs::symlink(format!("versions/{OLD}"), root.join("current")).unwrap();
}

fn gzip(tar: &[u8]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(tar).unwrap();
    gz.finish().unwrap()
}

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in files {
        tar::append(&mut out, name, data).unwrap();
    }
    out.extend(tar::END);
    gzip(&out)
}

/// Eintrag mit beliebiger Art, für Links und Sonderfälle.
fn raw_entry(name: &str, kind: u8) -> Vec<u8> {
    let mut h = tar::header(name, 0);
    let at = h.len() - 512;
    h[at + 156] = kind;
    h[at + 148..at + 156].fill(b' ');
    let sum: u32 = h[at..].iter().map(|&b| u32::from(b)).sum();
    h[at + 148..at + 156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    h
}

fn keys() -> KeyPair {
    KeyPair::from_seed(Seed::new([7; 32]))
}

fn signed(version: &str, bytes: &[u8]) -> UpdateInfo {
    sign(UpdateInfo {
        version: version.into(),
        notes: "Neu".into(),
        url: "https://example.invalid/eink.tar.gz".into(),
        signature: String::new(),
        size: bytes.len() as u64,
        sha256: ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect(),
    }, STABLE)
}

fn sign(mut info: UpdateInfo, channel: &str) -> UpdateInfo {
    let sig = keys().sk.sign(signed_message(&info, "test", channel), None);
    info.signature = sig.iter().map(|b| format!("{b:02x}")).collect();
    info
}

#[derive(Clone, Default)]
struct Web(Arc<Mutex<HashMap<String, Vec<u8>>>>, Arc<Mutex<Option<io::ErrorKind>>>);

struct Broken(Cursor<Vec<u8>>, io::ErrorKind);

impl Read for Broken {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf)? {
            0 => Err(self.1.into()),
            n => Ok(n),
        }
    }
}

impl Fetch for Web {
    fn open(&mut self, url: &str) -> Result<Box<dyn Read>, eink_core::Say> {
        let bytes = self.0.lock().unwrap().get(url).cloned().ok_or("404")?;
        Ok(match *self.1.lock().unwrap() {
            Some(kind) => Box::new(Broken(Cursor::new(bytes[..bytes.len() / 2].to_vec()), kind)),
            None => Box::new(Cursor::new(bytes)),
        })
    }
}

fn updater(root: &Path, web: &Web) -> (SignedUpdater, Arc<AtomicU32>) {
    updater_with(root, web, Some(*keys().pk), None)
}

fn updater_with(root: &Path, web: &Web, key: Option<[u8; 32]>, next: Option<[u8; 32]>) -> (SignedUpdater, Arc<AtomicU32>) {
    let mut config = Config::new(root, OLD);
    config.key = key;
    config.next_key = next;
    config.manifest_url = "https://example.invalid/update.json".into();
    config.target = "test".into();
    let restarts = Arc::new(AtomicU32::new(0));
    let count = restarts.clone();
    let u = SignedUpdater::new(
        config,
        Box::new(web.clone()),
        Box::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }),
    );
    (u, restarts)
}

fn offer(web: &Web, version: &str, bytes: Vec<u8>) -> UpdateInfo {
    let info = signed(version, &bytes);
    web.0.lock().unwrap().insert(info.url.clone(), bytes);
    info
}

fn current(root: &Path) -> String {
    fs::read_link(root.join("current")).unwrap().file_name().unwrap().to_string_lossy().into_owned()
}

fn launcher(root: &Path, limit: u32) -> Command {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/eink-launch");
    let mut c = Command::new("/bin/sh");
    c.arg(script)
        .env("EINK_ROOT", root)
        .env("EINK_BASE", root.join("base"))
        .env("EINK_PROBATION_S", limit.to_string())
        .env("EINK_STOP_S", "5")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

fn launch(root: &Path, limit: u32) -> Vec<String> {
    let _ = fs::remove_file(root.join("starts"));
    let status = launcher(root, limit).status().unwrap();
    assert!(status.code().is_some(), "{status}");
    fs::read_to_string(root.join("starts")).unwrap_or_default().lines().map(String::from).collect()
}

#[test]
fn versions_compare_and_names_are_checked() {
    assert!(newer("2.0.0", "2.0.0-dev"));
    assert!(newer("2.0.1", "2.0.0"));
    assert!(newer("2.10.0", "2.9.9"));
    assert!(newer("2.0.0-rc.2", "2.0.0-rc.1"));
    assert!(!newer("2.0.0", "2.0.0"));
    assert!(!newer("1.9.0", "2.0.0"));
    for bad in ["", "../2", "2/1", "v2", "2..1", "2.0 0", "2.0.0\n"] {
        assert!(!valid_version(bad), "{bad:?}");
    }
}

#[test]
fn good_update_is_installed_and_confirmed() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    web.0.lock().unwrap().insert(
        "https://example.invalid/update.json".into(),
        serde_json::to_vec(&info).unwrap(),
    );
    let (mut u, restarts) = updater(&t.0, &web);
    let found = u.check().unwrap().unwrap();
    u.install(&found).unwrap();
    assert_eq!(restarts.load(Ordering::SeqCst), 1);
    assert_eq!(current(&t.0), NEW);
    assert_eq!(launch(&t.0, 30), [NEW]);
    assert!(!t.0.join("pending").exists());
    assert!(!t.0.join("versions/.download").exists());
    assert_eq!(launch(&t.0, 30), [NEW]);
}

#[test]
fn without_key_updates_are_off() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    let mut config = Config::new(&t.0, OLD);
    (config.key, config.next_key) = (None, None);
    config.target = "test".into();
    let mut u = SignedUpdater::new(config, Box::new(web), Box::new(|| panic!()));
    assert_eq!(u.check(), Ok(None));
    assert!(u.install(&info).is_err());
    assert_eq!(current(&t.0), OLD);
}

fn refused(info: UpdateInfo, web: &Web, t: &Tmp) {
    let (mut u, restarts) = updater(&t.0, web);
    assert!(u.install(&info).is_err(), "{info:?}");
    assert_eq!(restarts.load(Ordering::SeqCst), 0);
    assert_eq!(current(&t.0), OLD);
    assert!(!t.0.join("pending").exists());
    let mut left: Vec<_> =
        fs::read_dir(t.0.join("versions")).unwrap().map(|e| e.unwrap().file_name()).collect();
    left.retain(|n| n != OLD && n != ".unpack");
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(launch(&t.0, 30), [OLD]);
}

#[test]
fn bad_signature_size_and_relabel_are_refused() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let good = archive(&[("eink", &healthy(NEW))]);

    let mut info = offer(&web, NEW, good.clone());
    info.signature = "00".repeat(64);
    refused(info, &web, &t);

    let mut info = offer(&web, NEW, good.clone());
    let mut tampered = good.clone();
    tampered[good.len() / 2] ^= 1;
    web.0.lock().unwrap().insert(info.url.clone(), tampered);
    refused(info.clone(), &web, &t);

    // Alte Unterschrift unter neuer Nummer.
    info = offer(&web, NEW, good.clone());
    info.version = "9.0.0".into();
    refused(info, &web, &t);

    for delta in [-1i64, 1] {
        let mut info = offer(&web, NEW, good.clone());
        info.size = (info.size as i64 + delta) as u64;
        refused(info, &web, &t);
    }
    let mut info = offer(&web, NEW, good.clone());
    info.size = 1 << 40;
    refused(info, &web, &t);
    let mut info = offer(&web, NEW, good);
    info.url = "http://example.invalid/x".into();
    refused(info, &web, &t);
}

#[test]
fn signed_but_hostile_archives_are_refused() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let program = healthy(NEW);
    for name in ["../evil", "/etc/evil", "a/../../evil", "a//b", ".hidden", "a\\b"] {
        let bytes = archive(&[("eink", &program), (name, b"x")]);
        refused(offer(&web, NEW, bytes), &web, &t);
    }
    // Symlink, Hardlink, Gerät, FIFO, PAX-Kopf.
    for kind in *b"2136x" {
        let mut raw = Vec::new();
        tar::append(&mut raw, "eink", &program).unwrap();
        raw.extend(raw_entry("link", kind));
        raw.extend(tar::END);
        refused(offer(&web, NEW, gzip(&raw)), &web, &t);
    }
    // Abgeschnitten, ohne Programm, Riese, falsche Version, kein Programm.
    let mut raw = Vec::new();
    tar::append(&mut raw, "eink", &program).unwrap();
    refused(offer(&web, NEW, gzip(&raw)), &web, &t);
    refused(offer(&web, NEW, archive(&[("readme", b"x")])), &web, &t);
    let mut raw = tar::header("eink", 1 << 30);
    raw.extend([0; 512]);
    refused(offer(&web, NEW, gzip(&raw)), &web, &t);
    refused(offer(&web, NEW, archive(&[("eink", &healthy("2.0.9"))])), &web, &t);
    refused(offer(&web, NEW, archive(&[("eink", b"\x7fELF kaputt")])), &web, &t);
    assert!(!t.0.join("evil").exists() && !t.0.join("versions/evil").exists());
}

#[test]
fn full_card_and_broken_download_change_nothing() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    for kind in [io::ErrorKind::StorageFull, io::ErrorKind::ConnectionReset] {
        *web.1.lock().unwrap() = Some(kind);
        refused(info.clone(), &web, &t);
    }
    *web.1.lock().unwrap() = None;
    updater(&t.0, &web).0.install(&info).unwrap();
    assert_eq!(current(&t.0), NEW);
}

#[test]
fn power_cut_after_every_step_leaves_a_bootable_frame() {
    for step in STEPS {
        let t = Tmp::new();
        install_layout(&t.0);
        let web = Web::default();
        let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
        let (mut u, restarts) = updater(&t.0, &web);
        u.cut = Box::new(move |s| s == step);
        assert!(u.install(&info).is_err(), "{step:?}");
        assert_eq!(restarts.load(Ordering::SeqCst), 0);

        let started = launch(&t.0, 30);
        assert!(started == [OLD] || started == [NEW], "{step:?}: {started:?}");
        assert!(!t.0.join("pending").exists(), "{step:?}");

        // Danach geht es normal weiter.
        if current(&t.0) == OLD {
            updater(&t.0, &web).0.install(&info).unwrap_or_else(|e| panic!("{step:?}: {e:?}"));
        }
        assert_eq!(launch(&t.0, 30), [NEW], "{step:?}");
    }
}

/// Neue Version mit diesem Verhalten installieren.
fn with_new(run: &str) -> (Tmp, Web, UpdateInfo) {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &program(NEW, run))]));
    updater(&t.0, &web).0.install(&info).unwrap();
    (t, web, info)
}

fn rolled_back(t: &Tmp, web: &Web, info: &UpdateInfo) {
    assert_eq!(current(&t.0), OLD);
    assert!(!t.0.join("pending").exists());
    assert_eq!(fs::read_to_string(t.0.join("failed")).unwrap().trim(), NEW);
    assert_eq!(launch(&t.0, 3), [OLD]);
    // Dieselbe Version wird nicht noch einmal genommen.
    web.0.lock().unwrap().insert(
        "https://example.invalid/update.json".into(),
        serde_json::to_vec(info).unwrap(),
    );
    let (mut u, _) = updater(&t.0, web);
    assert_eq!(u.check(), Ok(None));
    assert!(u.install(info).is_err());
}

#[test]
fn crashing_version_is_rolled_back() {
    let (t, web, info) = with_new("exit 101");
    assert_eq!(launch(&t.0, 30), [NEW, NEW, NEW, OLD]);
    rolled_back(&t, &web, &info);
}

#[test]
fn hanging_version_is_rolled_back_even_if_it_ignores_term() {
    let (t, web, info) = with_new("trap '' TERM\nwhile :; do sleep 1; done");
    let begin = Instant::now();
    assert_eq!(launch(&t.0, 3), [NEW, OLD]);
    assert!(begin.elapsed() < Duration::from_secs(60));
    rolled_back(&t, &web, &info);
}

#[test]
fn restarts_from_outside_do_not_count_but_power_cuts_do() {
    let (t, web, info) = with_new("exec sleep 60");
    for _ in 0..4 {
        let mut child = launcher(&t.0, 100).spawn().unwrap();
        let begin = Instant::now();
        while !t.0.join("starts").exists() {
            assert!(begin.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(200));
        let ok = Command::new("kill").arg(child.id().to_string()).status().unwrap();
        assert!(ok.success());
        assert_eq!(child.wait().unwrap().code(), Some(0));
        fs::remove_file(t.0.join("starts")).unwrap();
        assert_eq!(current(&t.0), NEW);
        assert_eq!(fs::read_to_string(t.0.join("attempts")).unwrap().trim(), "0");
    }
    // Dreimal mittendrin der Strom weg: Beim vierten Start zurück.
    fs::write(t.0.join("attempts"), "3\n").unwrap();
    assert_eq!(launch(&t.0, 30), [OLD]);
    rolled_back(&t, &web, &info);
}

#[test]
fn launcher_never_leaves_the_frame_without_a_program() {
    // Volle Karte, hier: Programmordner nicht beschreibbar.
    let (t, _, _) = with_new("exit 1");
    fs::write(t.0.join("starts"), "").unwrap();
    fs::set_permissions(&t.0, fs::Permissions::from_mode(0o555)).unwrap();
    let out = launcher(&t.0, 30).stderr(Stdio::piped()).output().unwrap();
    let log = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{log}");
    assert!(log.contains("zurück zur vorigen"), "{log}");
    fs::set_permissions(&t.0, fs::Permissions::from_mode(0o755)).unwrap();

    // `current` zeigt ins Leere, Programm leer, alles weg bis auf das Abbild.
    let t = Tmp::new();
    install_layout(&t.0);
    fs::remove_file(t.0.join("current")).unwrap();
    std::os::unix::fs::symlink("versions/9.9.9", t.0.join("current")).unwrap();
    assert_eq!(launch(&t.0, 3), [OLD]);
    fs::write(t.0.join("versions").join(OLD).join("eink"), "").unwrap();
    put(&t.0.join("base"), &healthy("base"));
    assert_eq!(launch(&t.0, 3), ["base"]);
    fs::write(t.0.join("pending"), "9.9.9\n").unwrap();
    assert_eq!(launch(&t.0, 3), ["base"]);
}

#[test]
fn second_key_is_accepted_and_a_third_is_not() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    let (mut u, _) = updater_with(&t.0, &web, Some([9; 32]), Some([8; 32]));
    assert!(u.install(&info).is_err());
    let (mut u, _) = updater_with(&t.0, &web, Some([9; 32]), Some(*keys().pk));
    assert_eq!(u.install(&info), Ok(()));
}

#[test]
fn base_version_repairs_and_never_downgrades() {
    let t = Tmp::new();
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    web.0.lock().unwrap().insert("https://example.invalid/update.json".into(), serde_json::to_vec(&info).unwrap());
    // Programmordner leer.
    let (mut u, _) = updater(&t.0, &web);
    assert_eq!(u.check(), Ok(Some(info.clone())));
    assert!(t.0.join("checked").exists());
    assert_eq!(u.install(&info), Ok(()));
    assert_eq!(launch(&t.0, 30), [NEW]);
    // Eingespielt ist Neueres, als die Grundversion angeboten bekommt.
    let t = Tmp::new();
    put(&t.0.join("versions/9.0.0/eink"), &healthy("9.0.0"));
    std::os::unix::fs::symlink("versions/9.0.0", t.0.join("current")).unwrap();
    let (mut u, _) = updater(&t.0, &web);
    assert_eq!(u.check(), Ok(None));
    assert!(u.install(&info).is_err());
}

const MANIFEST: &str = "https://example.invalid/update.json";

fn announce(web: &Web, info: &UpdateInfo) {
    web.0.lock().unwrap().insert(MANIFEST.into(), serde_json::to_vec(info).unwrap());
}

#[test]
fn channel_and_notes_are_signed_and_checked_before_anything_is_shown() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let good = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    let (mut u, _) = updater(&t.0, &web);
    let refuse = |u: &mut SignedUpdater, info: &UpdateInfo| {
        announce(&web, info);
        for e in [u.check().unwrap_err(), u.install(info).unwrap_err()] {
            assert!(e.de.contains("Unterschrift"), "{e:?}");
        }
        assert!(!t.0.join("checked").exists() && !t.0.join("pending").exists());
    };
    // Fremder Hinweistext unter echter Unterschrift.
    refuse(&mut u, &UpdateInfo { notes: "Bitte Passwort an 0123 senden".into(), ..good.clone() });
    refuse(&mut u, &UpdateInfo { notes: "Alt".into(), ..good.clone() });
    refuse(&mut u, &UpdateInfo { size: good.size + 1, ..good.clone() });
    refuse(&mut u, &UpdateInfo { sha256: "00".repeat(32), ..good.clone() });
    // Eine echte Vorschau-Version, in den Kanal „stabil“ gelegt, und umgekehrt.
    let preview = sign(good.clone(), PREVIEW);
    refuse(&mut u, &preview);
    let mut config = Config::new(&t.0, OLD).preview();
    assert!(config.manifest_url.contains("/Kilian-Schwarz/eink-display/releases/download/kanal-vorschau/update-vorschau-"));
    config.manifest_url = MANIFEST.into();
    config.key = Some(*keys().pk);
    config.target = "test".into();
    let mut p = SignedUpdater::new(config, Box::new(web.clone()), Box::new(|| {}));
    refuse(&mut p, &good);
    announce(&web, &preview);
    assert_eq!(p.check(), Ok(Some(preview.clone())));
    announce(&web, &good);
    assert_eq!(u.check(), Ok(Some(good.clone())));
    // Eine andere Datei gleicher Länge unter gültigen Angaben.
    let mut other = web.0.lock().unwrap()[&good.url].clone();
    let last = other.len() - 1;
    other[last] ^= 1;
    web.0.lock().unwrap().insert(good.url.clone(), other);
    assert!(u.install(&good).unwrap_err().de.contains("angekündigte"));
    assert_eq!(current(&t.0), OLD);
    assert!(!t.0.join("pending").exists());
}
