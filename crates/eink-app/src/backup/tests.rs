use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

use eink_core::{Canvas, Store};

use super::*;

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "eink-bak-{}-{}",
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
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(data: &Path, name: &str, bytes: &[u8]) {
    let path = data.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// Alle Dateien eines Ordners mit Inhalt.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            if e.file_type().unwrap().is_dir() {
                walk(base, &e.path(), out);
            } else if e.file_type().unwrap().is_file() {
                let rel = e.path().strip_prefix(base).unwrap().to_string_lossy().into_owned();
                out.insert(rel, fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn managed(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    tree(dir).into_iter().filter(|(n, _)| belongs(n)).collect()
}

fn filled(name: &str) -> Tmp {
    let t = Tmp::new();
    let store = Store::open(&t.0).unwrap();
    let now = "2027-03-01T10:00:00Z".parse().unwrap();
    store.create_design(name, Vec::new(), Canvas::default(), now).unwrap();
    store.edit_prefs(|p| p.device_name = name.into()).unwrap();
    store.edit_settings(|s| s.setup_completed = true).unwrap();
    store.set_auth_hash("$2b$10$GEHEIMERHASH", false).unwrap();
    store
        .set_hass(&eink_core::HassConfig { base_url: "http://ha.invalid".into(), token: "GEHEIMTOKEN".into() })
        .unwrap();
    store.set_plan(Plan::default(), &store.plan().1).unwrap();
    store.edit_photos(|b| b.photos.entry(format!("{name}.jpg")).or_default().hidden = true).unwrap();
    store.create_folder(name, &[]).unwrap();
    let long = format!("uploaded_images/{}.jpg", "l".repeat(150));
    for (file, bytes) in [
        (format!("uploaded_images/{name}.jpg"), vec![1; 70_000]),
        (format!("uploaded_images/thumbs/{name}.jpg"), vec![2; 512]),
        (long, vec![3; 1024]),
        ("fonts/Hand.ttf".into(), vec![4; 100]),
        (format!("trash/{name}-alt.jpg"), vec![5; 10]),
        ("sync.json".into(), b"{\"key\":\"GEHEIMSYNC\"}".to_vec()),
        ("wifi.nmconnection".into(), b"psk=GEHEIMWLAN".to_vec()),
        ("cache/abc.json".into(), b"GEHEIMCACHE".to_vec()),
    ] {
        put(&t.0, &file, &bytes);
    }
    std::os::unix::fs::symlink("/etc/passwd", t.0.join("uploaded_images/link.jpg")).unwrap();
    t
}

fn read_all(data: &Path) -> Vec<u8> {
    let mut out = Vec::new();
    backup_stream(data).unwrap().read_to_end(&mut out).unwrap();
    out
}

#[test]
fn backup_restores_identical_files_without_secrets() {
    let (from, to) = (filled("eins"), filled("zwei"));
    assert!(managed(&from.0).contains_key("pages.json"));
    let tar = read_all(&from.0);
    let text = String::from_utf8_lossy(&tar);
    for secret in ["GEHEIM", "auth.json", "hass.json", "sync.json", "nmconnection", "root:"] {
        assert!(!text.contains(secret), "{secret} ist in der Sicherung");
    }
    let before = tree(&to.0);
    let report = stage_restore(&to.0, &mut tar.as_slice(), 0).unwrap();
    assert_eq!((report.photos, report.plan), (2, true));
    assert!(report.designs >= 2);
    // Vor dem Neustart ist noch nichts getauscht.
    assert_eq!(managed(&to.0), before.iter().filter(|(n, _)| belongs(n)).map(|(a, b)| (a.clone(), b.clone())).collect());

    assert!(apply_pending_restore(&to.0).unwrap());
    assert_eq!(managed(&to.0), managed(&from.0));
    let kept = managed(&to.0.join(KEPT));
    assert_eq!(kept, before.iter().filter(|(n, _)| belongs(n)).map(|(a, b)| (a.clone(), b.clone())).collect());
    // Passwort, Token und Kopplung dieses Rahmens bleiben.
    for name in ["auth.json", "hass.json", "sync.json"] {
        assert_eq!(tree(&to.0)[name], before[name], "{name}");
    }
    assert!(!to.0.join(STAGING).exists() && !to.0.join(COMMIT).exists() && !to.0.join(PLAN).exists());
    assert!(!apply_pending_restore(&to.0).unwrap());
    let store = Store::open(&to.0).unwrap();
    assert!(store.problems().is_empty(), "{:?}", store.problems());
    assert_eq!(store.prefs().device_name, "eins");
}

#[test]
fn reports_switched_off_survive_a_restore() {
    for (here, there, after) in [(Some(false), None, Some(false)), (Some(false), Some(true), Some(false)), (None, None, None), (None, Some(false), Some(false))] {
        let (from, to) = (filled("eins"), filled("zwei"));
        Store::open(&from.0).unwrap().edit_prefs(|p| p.usage_reports = there).unwrap();
        Store::open(&to.0).unwrap().edit_prefs(|p| p.usage_reports = here).unwrap();
        stage_restore(&to.0, &mut read_all(&from.0).as_slice(), 0).unwrap();
        apply_pending_restore(&to.0).unwrap();
        let p = Store::open(&to.0).unwrap().prefs();
        assert_eq!((p.usage_reports, p.device_name.as_str()), (after, "eins"), "{here:?} {there:?}");
    }
}

#[test]
fn power_cut_after_every_step_ends_with_the_backup() {
    let from = filled("eins");
    let tar = read_all(&from.0);
    for cut in 1.. {
        let to = filled("zwei");
        let old = managed(&to.0);
        stage_restore(&to.0, &mut tar.as_slice(), 0).unwrap();
        let mut steps = 0;
        let done = apply(&to.0, &mut || {
            steps += 1;
            if steps == cut {
                Err(io::Error::other("Strom weg"))
            } else {
                Ok(())
            }
        });
        if done.is_ok() {
            assert!(cut > 10, "nur {cut} Schritte");
            break;
        }
        apply_pending_restore(&to.0).unwrap();
        assert_eq!(managed(&to.0), managed(&from.0), "Abbruch nach Schritt {cut}");
        assert_eq!(managed(&to.0.join(KEPT)), old, "Abbruch nach Schritt {cut}");
        Store::open(&to.0).unwrap();
    }
}

fn tar_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    tar::append(&mut out, MANIFEST, b"{\"format\":1}").unwrap();
    for (n, d) in files {
        tar::append(&mut out, n, d).unwrap();
    }
    out.extend(tar::END);
    out
}

struct Abort<'a>(&'a [u8]);

impl Read for Abort<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf)? {
            0 => Err(io::ErrorKind::ConnectionReset.into()),
            n => Ok(n),
        }
    }
}

#[test]
fn hostile_truncated_and_oversized_backups_change_nothing() {
    let to = filled("zwei");
    let old = tree(&to.0);
    let good = read_all(&filled("eins").0);
    let refused = |bytes: &mut dyn Read, reserve: u64| {
        let e = stage_restore(&to.0, bytes, reserve).unwrap_err();
        assert!(!to.0.join(COMMIT).exists() && !to.0.join(STAGING).exists(), "{e}");
        assert!(!apply_pending_restore(&to.0).unwrap());
        assert_eq!(tree(&to.0), old, "{e}");
        e.status
    };
    for name in ["../draussen", "/etc/draussen", "designs/../../draussen", "uploaded_images/.x"] {
        assert_eq!(refused(&mut tar_of(&[(name, b"x")]).as_slice(), 0), 400, "{name}");
    }
    // Symlink statt Datei.
    let mut link = tar_of(&[]);
    link.truncate(link.len() - tar::END.len());
    let mut h = tar::header("uploaded_images/x.jpg", 0);
    h[156] = b'2';
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    link.extend(h);
    link.extend(tar::END);
    assert_eq!(refused(&mut link.as_slice(), 0), 400);
    for cut in [0, 100, 600, good.len() / 2, good.len() - 600] {
        assert_eq!(refused(&mut &good[..cut], 0), 400, "bei {cut}");
    }
    assert_eq!(refused(&mut Abort(&good), 0), 400);
    assert_eq!(refused(&mut tar_of(&[("designs/a.json", b"{kaputt")]).as_slice(), 0), 400);
    assert_eq!(refused(&mut tar_of(&[("schedule.json", b"{\"version\":99}")]).as_slice(), 0), 400);
    assert_eq!(refused(&mut tar_of(&[("fonts/a.ttf", b"1"), ("fonts/a.ttf", b"2")]).as_slice(), 0), 400);
    assert_eq!(refused(&mut tar_of(&[]).get(1024..).unwrap(), 0), 400);
    // Volle Karte.
    assert_eq!(refused(&mut good.as_slice(), u64::MAX / 2), 507);
    assert!(!to.0.parent().unwrap().join("draussen").exists());
}

#[test]
fn unknown_and_secret_entries_are_ignored() {
    let to = filled("zwei");
    let tar = tar_of(&[("auth.json", b"{}"), ("hass.json", b"{}"), ("neu/ding", b"x")]);
    let before = fs::read(to.0.join("auth.json")).unwrap();
    stage_restore(&to.0, &mut tar.as_slice(), 0).unwrap();
    assert!(apply_pending_restore(&to.0).unwrap());
    assert_eq!(fs::read(to.0.join("auth.json")).unwrap(), before);
    assert!(!to.0.join("neu").exists());
}

#[test]
fn own_templates_belong_to_a_backup() {
    assert!(belongs("templates/eigene-1.json") && belongs("templates/trash/eigene-2.json"));
    assert!(!belongs("templates/.x") && !belongs("templates/a/b.json"));
    let (tmp, old) = (Tmp::new(), Tmp::new());
    let data = &tmp.0;
    drop(Store::open(data).unwrap());
    drop(Store::open(&old.0).unwrap());
    let now = jiff::Timestamp::now();
    let store = Store::open(data).unwrap();
    let keep = store.create_template("Bleibt", "", Canvas::default(), vec![], now).unwrap();
    let gone = store.create_template("Weg", "", Canvas::default(), vec![], now).unwrap();
    store.delete_template(&gone.id, now).unwrap();
    let names = list(data).unwrap();
    assert!(names.contains(&format!("templates/{}.json", keep.id)));
    assert!(names.contains(&format!("templates/trash/{}.json", gone.id)));
}

#[test]
fn restoring_moves_templates_and_never_drops_them() {
    let (with, without) = (Tmp::new(), Tmp::new());
    let store = Store::open(&with.0).unwrap();
    let t = store.create_template("Bleibt", "", Canvas::default(), vec![], jiff::Timestamp::now()).unwrap();
    drop(Store::open(&without.0).unwrap());
    let (full, bare) = (read_all(&with.0), read_all(&without.0));
    // Eine Sicherung ohne Vorlagen lässt die vorhandenen stehen.
    stage_restore(&with.0, &mut bare.as_slice(), 0).unwrap();
    assert!(apply_pending_restore(&with.0).unwrap());
    assert_eq!(Store::open(&with.0).unwrap().template(&t.id).unwrap(), t);
    stage_restore(&without.0, &mut full.as_slice(), 0).unwrap();
    assert!(apply_pending_restore(&without.0).unwrap());
    assert_eq!(Store::open(&without.0).unwrap().template(&t.id).unwrap(), t);
}
