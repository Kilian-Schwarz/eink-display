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
use eink_device::update::{newer, tar, valid_version, Config, Fetch, SignedUpdater, STEPS};
use eink_device::Updater;
use eink_release::number_of;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Value};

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

const U1: &str = "https://update.example.invalid";
const U2: &str = "https://mirror.example.invalid";
const PATH: &str = "/v1/current/eink/device/linux/test/stable.json";

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha(b: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, b).as_ref())
}

fn manifest(version: &str, bytes: &[u8]) -> Value {
    json!({
        "schema": 1, "app": "eink", "component": "device", "platform": "linux", "arch": "test",
        "package_kind": "update", "version": version, "number": number_of(version).unwrap_or(1),
        "min_number": 0, "channels": ["internal", "beta", "stable"], "kind": "feature",
        "created": "2027-01-01T00:00:00Z", "file_name": "eink.tar.gz", "size": bytes.len(),
        "sha256": sha(bytes), "notes_sha256": sha(b"Neu"),
    })
}

fn sign_with(manifest: &Value, seed: u8) -> Value {
    let keys = KeyPair::from_seed(Seed::new([seed; 32]));
    let text = manifest.to_string();
    let signature = keys.sk.sign([b"mysvc/release/1\n".as_slice(), text.as_bytes()].concat(), None);
    json!({
        "manifest": text, "key_id": sha(&*keys.pk)[..16], "signature": hex(&*signature),
        "percent": 100, "notes": "Neu",
        "locations": [format!("{U1}/v1/packages/{}", manifest["sha256"].as_str().unwrap())],
    })
}

fn sign(manifest: &Value) -> Value {
    sign_with(manifest, 7)
}

fn response(offers: &[Value]) -> Vec<u8> {
    serde_json::to_vec(&json!({ "schema": 1, "offers": offers })).unwrap()
}

/// Der Angebotsstand, wie ihn die Suche liefert.
fn found(offer: &Value) -> UpdateInfo {
    let m: Value = serde_json::from_str(offer["manifest"].as_str().unwrap()).unwrap();
    let text = |v: &Value| v.as_str().unwrap().to_string();
    UpdateInfo {
        version: text(&m["version"]),
        notes: "Neu".into(),
        size: m["size"].as_u64().unwrap(),
        sha256: text(&m["sha256"]),
        manifest: text(&offer["manifest"]),
        key_id: text(&offer["key_id"]),
        signature: text(&offer["signature"]),
        source: format!("{U1}{PATH}"),
        locations: offer["locations"].as_array().unwrap().iter().map(text).collect(),
        urgent: false,
    }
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
    updater_with(root, web, &[*keys().pk])
}

fn config(root: &Path, keys: &[[u8; 32]]) -> Config {
    let mut config = Config::new(root, OLD);
    config.keys = keys.to_vec();
    (config.app, config.component) = ("eink".into(), "device".into());
    config.updates = vec![U1.into()];
    config.mirrors = vec![U2.into()];
    config.arch = "test".into();
    config
}

fn updater_with(root: &Path, web: &Web, keys: &[[u8; 32]]) -> (SignedUpdater, Arc<AtomicU32>) {
    let restarts = Arc::new(AtomicU32::new(0));
    let count = restarts.clone();
    let u = SignedUpdater::new(
        config(root, keys),
        Box::new(web.clone()),
        Box::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }),
    );
    (u, restarts)
}

fn put_web(web: &Web, url: &str, bytes: Vec<u8>) {
    web.0.lock().unwrap().insert(url.into(), bytes);
}

/// Nur unter U1, mit dem Archiv.
fn publish(web: &Web, offer: &Value, bytes: &[u8]) -> UpdateInfo {
    let info = found(offer);
    put_web(web, &info.source, response(std::slice::from_ref(offer)));
    put_web(web, &info.locations[0], bytes.to_vec());
    info
}

fn offer(web: &Web, version: &str, bytes: Vec<u8>) -> UpdateInfo {
    publish(web, &sign(&manifest(version, &bytes)), &bytes)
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
    offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    let (mut u, restarts) = updater(&t.0, &web);
    let found = u.check().unwrap().unwrap();
    assert_eq!(found.notes, "Neu");
    u.install(&found).unwrap();
    assert_eq!(restarts.load(Ordering::SeqCst), 1);
    assert_eq!(current(&t.0), NEW);
    assert_eq!(launch(&t.0, 30), [NEW]);
    assert!(!t.0.join("pending").exists());
    assert!(!t.0.join("versions/.download").exists());
    assert_eq!(launch(&t.0, 30), [NEW]);
}

#[test]
fn two_updates_in_a_row() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    for (running, next) in [(OLD, NEW), (NEW, "2.2.0")] {
        offer(&web, next, archive(&[("eink", &healthy(next))]));
        let mut c = config(&t.0, &[*keys().pk]);
        c.current = running.into();
        let mut u = SignedUpdater::new(c, Box::new(web.clone()), Box::new(|| {}));
        let found = u.check().unwrap().unwrap();
        u.install(&found).unwrap();
        assert_eq!(launch(&t.0, 30), [next]);
    }
}

#[test]
fn without_key_updates_are_off() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    let mut u = SignedUpdater::new(config(&t.0, &[]), Box::new(web), Box::new(|| panic!()));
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

    let mut o = sign(&manifest(NEW, &good));
    o["signature"] = "00".repeat(64).into();
    refused(publish(&web, &o, &good), &web, &t);

    let info = offer(&web, NEW, good.clone());
    let mut tampered = good.clone();
    tampered[good.len() / 2] ^= 1;
    put_web(&web, &info.locations[0], tampered);
    refused(info, &web, &t);

    // Alte Unterschrift unter neuer Nummer.
    let mut o = sign(&manifest(NEW, &good));
    o["manifest"] = o["manifest"].as_str().unwrap().replace(NEW, "9.0.0").into();
    refused(publish(&web, &o, &good), &web, &t);

    for size in [good.len() as u64 - 1, good.len() as u64 + 1, 1 << 40] {
        let mut m = manifest(NEW, &good);
        m["size"] = size.into();
        refused(publish(&web, &sign(&m), &good), &web, &t);
    }
    // Ein Ladeort ohne TLS wird nie angefragt.
    let mut o = sign(&manifest(NEW, &good));
    o["locations"] = json!(["http://update.example.invalid/x"]);
    let mut info = found(&o);
    put_web(&web, &info.source, response(&[o]));
    put_web(&web, &info.locations[0], good.clone());
    web.0.lock().unwrap().remove(&format!("{U1}/v1/packages/{}", info.sha256));
    info.locations.truncate(1);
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
fn useless_locations_do_not_block_the_mirror_package() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let bytes = archive(&[("eink", &healthy(NEW))]);
    let signed = sign(&manifest(NEW, &bytes));
    let info = found(&signed);
    // Die Quelle führt das Angebot noch, nur ihre Dateien sind weg.
    put_web(&web, &info.source, response(std::slice::from_ref(&signed)));
    put_web(&web, &format!("{U2}{}", eink_release::package_path(&info.sha256)), bytes);
    updater(&t.0, &web).0.install(&info).unwrap();
    assert_eq!(current(&t.0), NEW);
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
    let (mut u, _) = updater_with(&t.0, &web, &[[9; 32], [8; 32]]);
    assert!(u.install(&info).is_err());
    let (mut u, _) = updater_with(&t.0, &web, &[[9; 32], *keys().pk]);
    assert_eq!(u.install(&info), Ok(()));
}

#[test]
fn base_version_repairs_and_never_downgrades() {
    let t = Tmp::new();
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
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

#[test]
fn channel_is_signed_and_notes_are_filtered() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let bytes = archive(&[("eink", &healthy(NEW))]);
    let mut m = manifest(NEW, &bytes);
    m["channels"] = json!(["internal", "beta"]);
    publish(&web, &sign(&m), &bytes);
    // Vorschau nur im Kanal „beta“.
    assert_eq!(updater(&t.0, &web).0.check(), Ok(None));
    let beta = format!("{U1}{}", PATH.replace("stable", "beta"));
    put_web(&web, &beta, response(&[sign(&m)]));
    let mut p = SignedUpdater::new(config(&t.0, &[*keys().pk]).preview(), Box::new(web.clone()), Box::new(|| {}));
    assert!(p.check().unwrap().is_some());

    // Fremder oder verlinkter Hinweistext: nur der Ersatztext.
    for notes in ["Bitte Passwort an 01234567 senden", "Alt"] {
        let mut o = sign(&manifest(NEW, &bytes));
        o["notes"] = notes.into();
        publish(&web, &o, &bytes);
        assert_eq!(updater(&t.0, &web).0.check().unwrap().unwrap().notes, "Neue Version verfügbar.");
    }
    // Ohne signierten Hinweistext gibt es das Release für den Rahmen nicht.
    let mut m = manifest(NEW, &bytes);
    m.as_object_mut().unwrap().remove("notes_sha256");
    let info = publish(&web, &sign(&m), &bytes);
    assert!(updater(&t.0, &web).0.check().unwrap_err().de.contains("unbrauchbar"));
    refused(info, &web, &t);
    // Ganz ohne Text geht es auch ohne Prüfsumme.
    let mut o = sign(&m);
    o["notes"] = "".into();
    publish(&web, &o, &bytes);
    assert!(updater(&t.0, &web).0.check().unwrap().is_some());
}

#[test]
fn a_halted_release_is_not_installed() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    put_web(&web, &info.source, response(&[]));
    refused(info.clone(), &web, &t);
    // Auch eine stumme Adresse reicht zum Abbrechen.
    web.0.lock().unwrap().remove(&info.source);
    refused(info, &web, &t);
}

#[test]
fn mirror_after_three_failures_by_hand_and_weekly() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let bytes = archive(&[("eink", &healthy(NEW))]);
    let o = sign(&manifest(NEW, &bytes));
    let info = found(&o);
    // Zuerst antworten beide, die Ersatzadresse noch ohne Neues.
    put_web(&web, &info.source, response(&[]));
    put_web(&web, &format!("{U2}{PATH}"), response(&[]));
    assert_eq!(updater(&t.0, &web).0.check(), Ok(None));
    // Dann fällt die Adresse aus; dort liegt nur noch der „vorige“ Stand.
    web.0.lock().unwrap().remove(&info.source);
    web.0.lock().unwrap().remove(&format!("{U2}{PATH}"));
    put_web(&web, &format!("{U2}{}", PATH.replace("current", "previous")), response(&[o]));
    put_web(&web, &format!("{U2}/v1/packages/{}", info.sha256), bytes);
    for _ in 0..2 {
        assert!(updater(&t.0, &web).0.check().is_err());
    }
    let (mut u, _) = updater(&t.0, &web);
    let found = u.check().unwrap().unwrap();
    assert!(found.source.starts_with(U2));
    u.install(&found).unwrap();
    assert_eq!(current(&t.0), NEW);

    // Von Hand sofort.
    let t = Tmp::new();
    install_layout(&t.0);
    put_web(&web, &info.source, response(&[]));
    let both = format!("{U2}{}", PATH.replace("current", "previous"));
    let saved = web.0.lock().unwrap().remove(&both).unwrap();
    updater(&t.0, &web).0.check().unwrap();
    web.0.lock().unwrap().remove(&info.source);
    put_web(&web, &both, saved);
    // Ohne gemerkte Antwort der Ersatzadresse fragt schon die erste Suche dort.
    let (mut u, _) = updater(&t.0, &web);
    u.by_hand();
    assert!(u.check().unwrap().is_some());
}

#[test]
fn only_a_signed_address_list_with_a_higher_number_changes_the_addresses() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let bytes = archive(&[("eink", &healthy(NEW))]);
    let o = sign(&manifest(NEW, &bytes));
    let info = found(&o);
    put_web(&web, &info.source, response(&[]));
    let list = |number: u64, to: &str, seed: u8| {
        let keys = KeyPair::from_seed(Seed::new([seed; 32]));
        let text = json!({ "schema": 1, "app": "eink", "number": number, "updates": [to], "mirrors": [], "created": "" }).to_string();
        let sig = keys.sk.sign([b"mysvc/addresses/1\n".as_slice(), text.as_bytes()].concat(), None);
        serde_json::to_vec(&json!({ "addresses": text, "key_id": sha(&*keys.pk)[..16], "signature": hex(&*sig) })).unwrap()
    };
    let doc = format!("{U1}/v1/addresses/eink.json");
    let file = t.0.join("addresses.json");
    // Unterschrift eines Fremden: nichts ändert sich.
    put_web(&web, &doc, list(5, "https://evil.example.invalid", 9));
    updater(&t.0, &web).0.check().unwrap();
    assert!(!file.exists());

    let new = "https://new.example.invalid";
    put_web(&web, &doc, list(2, new, 7));
    updater(&t.0, &web).0.check().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(new) && text.contains(U1), "alte Adresse bleibt Rückfall: {text}");
    // Die neue antwortet: der Rückfall in der Datei entfällt, auch die Grundversion liest sie.
    put_web(&web, &format!("{new}{PATH}"), response(&[o]));
    put_web(&web, &format!("{new}/v1/packages/{}", info.sha256), bytes);
    let found = updater(&t.0, &web).0.check().unwrap().unwrap();
    assert!(found.source.starts_with(new));
    assert!(!fs::read_to_string(&file).unwrap().contains(U1));
    // Kaputte Datei: die eingebauten Adressen gelten.
    fs::write(&file, "{kaputt").unwrap();
    updater(&t.0, &web).0.check().unwrap();
}

#[test]
fn a_demand_on_the_server_never_blocks_the_update() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let bytes = archive(&[("eink", &healthy(NEW))]);
    let mut m = manifest(NEW, &bytes);
    m["requires"] = json!({ "link": [3, 3] });
    let info = publish(&web, &sign(&m), &bytes);
    updater(&t.0, &web).0.install(&info).unwrap();
}

struct Never;

impl Fetch for Never {
    fn open(&mut self, url: &str) -> Result<Box<dyn Read>, eink_core::Say> {
        panic!("asked {url}");
    }
}

/// A program without built-in addresses and keys never asks anybody.
#[test]
fn without_addresses_and_keys_nobody_is_asked() {
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let info = offer(&web, NEW, archive(&[("eink", &healthy(NEW))]));
    // Even an address list left on the card changes nothing.
    fs::write(t.0.join("addresses.json"), format!(r#"{{"number":3,"updates":["{U1}"]}}"#)).unwrap();
    let full = || config(&t.0, &[*keys().pk]);
    for (no_keys, no_addresses) in [(true, true), (true, false), (false, true)] {
        let mut c = full();
        if no_keys {
            c.keys.clear();
        }
        if no_addresses {
            c.updates.clear();
            c.mirrors.clear();
        }
        let mut u = SignedUpdater::new(c, Box::new(Never), Box::new(|| panic!("restarted")));
        u.by_hand();
        assert_eq!(u.check(), Ok(None));
        assert!(u.addresses().is_empty());
        assert!(u.install(&info).unwrap_err().en.contains("doesn’t update itself"));
    }
    let plain = Config::new(&t.0, OLD);
    assert!(plain.keys.is_empty() && plain.updates.is_empty() && plain.mirrors.is_empty());
}

const ROOT: u8 = 7;
const SERVER: u8 = 21;

fn delegation(number: u64, servers: &[u8], until: u64) -> Value {
    let root = KeyPair::from_seed(Seed::new([ROOT; 32]));
    let servers: Vec<String> = servers.iter().map(|s| hex(&*KeyPair::from_seed(Seed::new([*s; 32])).pk)).collect();
    let text = json!({
        "schema": 1, "app": "eink", "number": number, "created": 1_700_000_000, "not_before": 1_700_000_000, "not_after": until,
        "server_keys": servers, "components": ["device"], "channels": ["internal", "beta", "stable"], "kinds": ["feature", "fix", "security"],
    }).to_string();
    let signature = root.sk.sign([b"mysvc/delegation/1\n".as_slice(), text.as_bytes()].concat(), None);
    json!({ "delegation": text, "key_id": sha(&*root.pk)[..16], "signature": hex(&*signature) })
}

fn delegated(offers: &[Value], d: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({ "schema": 1, "offers": offers, "delegation": d })).unwrap()
}

#[test]
fn the_server_signs_with_a_delegation_from_the_root() {
    const FAR: u64 = 4_000_000_000;
    let t = Tmp::new();
    install_layout(&t.0);
    let web = Web::default();
    let bytes = archive(&[("eink", &healthy(NEW))]);
    let o = sign_with(&manifest(NEW, &bytes), SERVER);
    put_web(&web, &format!("{U1}/v1/packages/{}", sha(&bytes)), bytes.clone());
    let show = |body: Vec<u8>| put_web(&web, &format!("{U1}{PATH}"), body);
    let kept = t.0.join("delegation.json");

    // Without a delegation the server key is a stranger.
    show(response(std::slice::from_ref(&o)));
    assert!(updater(&t.0, &web).0.check().unwrap_err().de.contains("Unterschrift"));

    // Unset clock: later, nothing remembered, nothing blocked.
    show(delegated(std::slice::from_ref(&o), &delegation(1, &[SERVER], FAR)));
    let mut u = updater(&t.0, &web).0;
    u.clock_reliable(false);
    assert!(u.check().unwrap_err().de.contains("Uhr"));
    assert!(!kept.exists() && !t.0.join("failed").exists());
    // A release signed by the root itself needs no clock.
    show(response(&[sign(&manifest(NEW, &bytes))]));
    let mut u = updater(&t.0, &web).0;
    u.clock_reliable(false);
    assert!(u.check().unwrap().is_some());

    // Expired: later again, not blocked.
    show(delegated(std::slice::from_ref(&o), &delegation(1, &[SERVER], 1_700_000_100)));
    assert!(updater(&t.0, &web).0.check().unwrap_err().de.contains("später"));
    assert!(!t.0.join("failed").exists());

    // Valid: kept as it came, written once, and installable.
    let two = delegation(2, &[SERVER], FAR);
    show(delegated(std::slice::from_ref(&o), &two));
    let info = updater(&t.0, &web).0.check().unwrap().unwrap();
    let written = fs::read(&kept).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&written).unwrap(), two);
    let before = fs::metadata(&kept).unwrap().modified().unwrap();
    updater(&t.0, &web).0.check().unwrap();
    assert_eq!(fs::metadata(&kept).unwrap().modified().unwrap(), before);

    // Withdrawn: arrives without any offer, and an old answer does not revive the key.
    show(delegated(&[], &delegation(3, &[], FAR)));
    assert_eq!(updater(&t.0, &web).0.check(), Ok(None));
    show(delegated(std::slice::from_ref(&o), &two));
    assert!(updater(&t.0, &web).0.check().is_err());
    assert!(updater(&t.0, &web).0.install(&info).is_err());

    // Lost or damaged file: the frame still finds updates.
    fs::write(&kept, "{broken").unwrap();
    let info = updater(&t.0, &web).0.check().unwrap().unwrap();
    updater(&t.0, &web).0.install(&info).unwrap();
}

#[test]
fn released_means_signed_and_the_same_program() {
    let t = Tmp::new();
    let web = Web::default();
    let program = t.0.join("program");
    fs::write(&program, healthy(NEW)).unwrap();
    let ask = |version: &str| {
        let root = t.0.join("ask");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let mut c = config(&root, &[*keys().pk]);
        c.current = "0.0.0-dev".into();
        let mut u = SignedUpdater::new(c, Box::new(web.clone()), Box::new(|| panic!("restarted")));
        u.released(version, &program).map_err(|e| e.en)
    };
    assert!(ask(NEW).is_err());
    let bytes = archive(&[("eink", &healthy(NEW))]);
    publish(&web, &sign_with(&manifest(NEW, &bytes), 9), &bytes);
    assert!(ask(NEW).unwrap_err().contains("signature"));
    publish(&web, &sign(&manifest(NEW, &bytes)), &bytes);
    assert_eq!(ask(NEW), Ok(()));
    assert!(ask("7.7.7").unwrap_err().contains("released yet"));
    fs::write(&program, "something else").unwrap();
    assert!(ask(NEW).unwrap_err().contains("different program"));
}
