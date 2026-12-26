//! Inhalte für den Gleichlauf lesen und genau so wieder schreiben.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eink_core::*;
use serde_json::json;

mod common;
use common::{at, TempDir};

fn png(level: u8) -> Vec<u8> {
    Frame::filled(40, 20, PanelMode::Mono, level).to_png(Look::Nominal)
}

/// Bestand mit allem, was es gibt.
fn full(dir: &Path) -> Store {
    let s = Store::open(dir).unwrap();
    let now = at("2027-01-01T10:00:00Z");
    let d = s.create_design("Küche", Vec::new(), Canvas::default(), now).unwrap();
    s.create_design("Flur", Vec::new(), Canvas::default(), now).unwrap();
    s.activate(&d.id).unwrap();
    s.delete_design("design_default").unwrap();
    let a = s.add_image("Berg.png", &png(0), now).unwrap().filename;
    let b = s.add_image("See.png", &png(1), now).unwrap().filename;
    s.edit_photos(|book| {
        book.photos.insert(a.clone(), PhotoExtra {
            caption: "Gipfel".into(),
            focus: Some(Focus { x: 0.1, y: 0.7 }),
            rotate: 90,
            ..PhotoExtra::default()
        });
        book.albums.push(Album { id: "x".into(), name: "Urlaub".into(), photos: vec![a, b.clone()] });
    })
    .unwrap();
    s.trash_image(&b, now).unwrap();
    s.add_font("Schrift.ttf", b"\0\x01\0\0rest", now).unwrap();
    let (mut plan, rev) = s.plan();
    plan.default = Some(Show::Album { id: "x".into() });
    s.set_plan(plan, &rev).unwrap();
    s.edit_settings(|s| (s.refresh_interval, s.sleep_start, s.sleep_end) = (900, "22:00".into(), "06:00".into())).unwrap();
    s.edit_prefs(|p| p.place = Some(Place { name: "Musterstadt".into(), lat: 50.1, lon: 8.123456 })).unwrap();
    s.set_hass(&HassConfig { base_url: "http://ha".into(), token: "t".into() }).unwrap();
    s
}

fn docs(s: &Store) -> BTreeMap<String, Doc> {
    s.sync_items().unwrap().into_iter().map(|(k, l)| (k, l.doc)).collect()
}

fn put(key: &str, doc: Option<Doc>, blob: Option<PathBuf>) -> Put {
    Put { key: key.into(), doc, blob, was: None, keep: false }
}

fn copy_blob(store: &Store, path: &Path, n: usize) -> PathBuf {
    let to = store.dir().join(format!("cache/{n}.part"));
    std::fs::copy(path, &to).unwrap();
    to
}

/// Überträgt alles von `from` nach `to`, wie es `eink-sync` täte.
fn transfer(from: &Store, to: &Store) {
    let items = from.sync_items().unwrap();
    let rank = |k: &str| ["font", "photo", "album", "design"].iter().position(|p| k.starts_with(p)).unwrap_or(9);
    let mut keys: Vec<&String> = items.keys().collect();
    keys.sort_by_key(|k| rank(k));
    let puts: Vec<Put> = keys
        .iter()
        .enumerate()
        .map(|(n, k)| {
            let blob = items[*k].blob.as_ref().map(|b| copy_blob(to, &b.path, n));
            put(k, Some(items[*k].doc.clone()), blob)
        })
        .collect();
    for (p, r) in puts.iter().zip(to.sync_apply(&puts)) {
        // Was zurückkommt, muss genau das sein, was danach dasteht: Sonst
        // hielte der Abgleich jede Übernahme für eine Änderung.
        let own = r.unwrap_or_else(|e| panic!("{}: {e}", p.key)).unwrap();
        assert_eq!(own, *p.doc.as_ref().unwrap(), "{}", p.key);
    }
}

#[test]
fn everything_arrives_unchanged() {
    let (a, b) = (TempDir::new("sync-a"), TempDir::new("sync-b"));
    let from = full(a.path());
    let to = Store::open(b.path()).unwrap();
    transfer(&from, &to);
    assert_eq!(docs(&from), docs(&to));
    assert_eq!(from.active_id(), to.active_id());
    assert_eq!(from.photos(), to.photos());
    assert_eq!(from.plan(), to.plan());
    assert_eq!(to.settings().refresh_interval, 900);
    assert_eq!(to.designs().len(), 2, "die leere Startseite ist weg");
    for m in to.images() {
        assert!(to.thumb_path(&m.filename).is_ok(), "Vorschau selbst erzeugt");
    }
    // Auch nach einem Neustart.
    let before = docs(&to);
    drop(to);
    assert_eq!(docs(&Store::open(b.path()).unwrap()), before);
    // Aus dem Papierkorb zurück, auf beiden.
    let name = from.photos().trash[0].name.clone();
    from.untrash(&name).unwrap();
    let to = Store::open(b.path()).unwrap();
    transfer(&from, &to);
    assert_eq!(docs(&from), docs(&to));
    assert!(to.image_path(&name).is_ok() && to.photos().trash.is_empty());
}

#[test]
fn own_things_stay_untouched() {
    let (a, b) = (TempDir::new("sync-own-a"), TempDir::new("sync-own-b"));
    let from = full(a.path());
    let to = Store::open(b.path()).unwrap();
    to.set_auth_hash("$2b$geheim", false).unwrap();
    to.edit_prefs(|p| (p.device_name, p.rotate180, p.gray_levels) = ("Küche".into(), true, Some([1, 2, 3, 4]))).unwrap();
    to.edit_settings(|s| s.dither_algorithm = "atkinson".into()).unwrap();
    transfer(&from, &to);
    let p = to.prefs();
    assert_eq!((p.device_name.as_str(), p.rotate180, p.gray_levels), ("Küche", true, Some([1, 2, 3, 4])));
    assert_eq!(to.settings().dither_algorithm, "atkinson");
    assert_eq!(to.auth_hash().as_deref(), Some("$2b$geheim"));
    let all = serde_json::to_string(&docs(&to)).unwrap();
    assert!(!all.contains("$2b$geheim") && !all.contains("atkinson"));
}

/// Dazwischen hat jemand etwas geändert: Es wird nicht überschrieben.
#[test]
fn a_change_in_between_wins() {
    let dir = TempDir::new("sync-cas");
    let s = full(dir.path());
    let stale = docs(&s);
    let photo = s.images()[0].filename.clone();
    let id = s.active_id().unwrap();
    s.update_design(&id, DesignPatch { name: Some("Neu".into()), ..Default::default() }, at("2027-01-02T00:00:00Z")).unwrap();
    s.edit_photos(|b| {
        b.photos.get_mut(&photo).unwrap().caption = "neu".into();
        b.albums[0].name = "neu".into();
    })
    .unwrap();
    let (mut plan, rev) = s.plan();
    plan.default = None;
    s.set_plan(plan, &rev).unwrap();
    s.edit_prefs(|p| p.holiday_state = "BY".into()).unwrap();
    s.set_hass(&HassConfig::default()).unwrap();
    let now = docs(&s);
    for key in [format!("design/{id}"), format!("photo/{photo}"), "album/x".into(), "plan".into(), "settings".into(), "hass".into()] {
        assert_ne!(stale[&key], now[&key], "{key}");
        let p = Put { was: Some(Some(stale[&key].clone())), ..put(&key, Some(stale[&key].clone()), None) };
        assert_eq!(s.sync_apply(&[p]), [Err(StoreError::Conflict)], "{key}");
        let p = Put { was: Some(None), ..put(&key, Some(stale[&key].clone()), None) };
        assert_eq!(s.sync_apply(&[p]), [Err(StoreError::Conflict)], "{key}");
    }
    assert_eq!(docs(&s), now);
}

/// Fehlende oder kaputte Dateien dürfen nie wie leere Inhalte aussehen.
#[test]
fn damaged_files_are_in_doubt() {
    let dir = TempDir::new("sync-kaputt");
    let s = full(dir.path());
    let before = docs(&s);
    let photo = format!("photo/{}", s.images()[0].filename);
    drop(s);
    let break_file = |name: &str| std::fs::write(dir.path().join(name), "{ halb").unwrap();
    for (file, keys) in [
        ("schedule.json", vec!["plan"]),
        ("settings.json", vec!["settings"]),
        ("eink.json", vec!["settings"]),
        ("hass.json", vec!["hass"]),
        ("photos.json", vec![photo.as_str()]),
        ("media_meta.json", vec![photo.as_str()]),
    ] {
        let good = std::fs::read(dir.path().join(file)).unwrap();
        for missing in [false, true] {
            if missing { std::fs::remove_file(dir.path().join(file)).unwrap() } else { break_file(file) }
            let s = Store::open(dir.path()).unwrap();
            let items = s.sync_items().unwrap();
            for k in &keys {
                assert!(items[*k].doubt, "{file}: {k}");
                assert_ne!(items[*k].doc, before[*k], "{file}: {k}");
                // Vom anderen geholt, gilt es wieder als sicher.
                s.sync_apply(&[put(k, Some(before[*k].clone()), None)]).pop().unwrap().unwrap();
                let now = s.sync_items().unwrap();
                assert!(!now[*k].doubt && now[*k].doc == before[*k], "{file}: {k}");
            }
            for (k, l) in &items {
                assert!(l.doubt || before.get(k) == Some(&l.doc), "{file}: {k} verändert ohne Zweifel");
            }
            drop(s);
            std::fs::write(dir.path().join(file), &good).unwrap();
        }
    }
}

/// Eine Änderung an einem Foto macht die Angaben der übrigen nicht sicher.
#[test]
fn doubt_is_kept_per_photo() {
    let dir = TempDir::new("sync-zweifel");
    let s = full(dir.path());
    let other = s.add_image("Wald.png", &png(1), at("2027-01-03T00:00:00Z")).unwrap().filename;
    let first = s.images().iter().map(|m| m.filename.clone()).find(|n| *n != other).unwrap();
    drop(s);
    std::fs::remove_file(dir.path().join("photos.json")).unwrap();
    let s = Store::open(dir.path()).unwrap();
    s.edit_photos(|b| {
        b.photos.insert(other.clone(), PhotoExtra { caption: "x".into(), ..Default::default() });
    })
    .unwrap();
    let items = s.sync_items().unwrap();
    assert!(items[&format!("photo/{first}")].doubt);
    assert!(!items[&format!("photo/{other}")].doubt);
}

/// Ein Lesefehler der Karte ist keine Löschung aller Fotos.
#[test]
fn unreadable_folder_is_an_error() {
    for folder in ["uploaded_images", "trash", "fonts"] {
        let dir = TempDir::new("sync-ordner");
        let s = full(dir.path());
        std::fs::rename(dir.path().join(folder), dir.path().join("weg")).unwrap();
        assert!(s.sync_items().is_err(), "{folder}");
    }
}

/// Dateien einer neueren Version bleiben unberührt und werden nicht gesendet.
#[test]
fn newer_versions_are_left_alone() {
    let dir = TempDir::new("sync-neuer");
    let s = full(dir.path());
    let newer = json!({ "version": 9, "default": null, "neu": 1 });
    assert!(s.sync_apply(&[put("plan", Some(newer.clone()), None)])[0].is_err());
    drop(s);
    std::fs::write(dir.path().join("schedule.json"), newer.to_string()).unwrap();
    let s = Store::open(dir.path()).unwrap();
    assert!(!s.sync_items().unwrap().contains_key("plan"));
    let plan = serde_json::to_value(Plan::default()).unwrap();
    assert!(s.sync_apply(&[put("plan", Some(plan), None)])[0].is_err());
    std::fs::write(dir.path().join("photos.json"), r#"{"version":9}"#).unwrap();
    let s = Store::open(dir.path()).unwrap();
    assert!(s.sync_items().is_err(), "keine Fotos ohne ihre Alben melden");
}

#[test]
fn untouched_frame_offers_no_page() {
    let dir = TempDir::new("sync-leer");
    let s = Store::open(dir.path()).unwrap();
    let items = s.sync_items().unwrap();
    assert!(!items.keys().any(|k| k.starts_with("design/") || k == "active"), "{:?}", items.keys());
    assert!(items["plan"].doubt && items["settings"].doubt && items["hass"].doubt);
}

/// Namen aus dem Netz führen nie aus dem Datenordner hinaus.
#[test]
fn hostile_names_are_refused() {
    let dir = TempDir::new("sync-namen");
    let s = full(dir.path());
    let before = docs(&s);
    let photo = before.iter().find(|(k, _)| k.starts_with("photo/")).unwrap().1.clone();
    for name in ["../../etc/passwd", "..", "a/b.png", ".versteckt.png", "x.sh", "", "photos.json", "x\0.png"] {
        for kind in ["photo", "font"] {
            let mut doc = photo.clone();
            doc["meta"]["filename"] = name.into();
            doc["filename"] = name.into();
            let blob = copy_blob(&s, &s.image_path(&s.images()[0].filename).unwrap(), 7);
            assert!(s.sync_apply(&[put(&format!("{kind}/{name}"), Some(doc), Some(blob))])[0].is_err(), "{kind} {name}");
            assert!(s.sync_apply(&[put(&format!("{kind}/{name}"), None, None)])[0].is_err(), "{kind} {name}");
        }
    }
    // Kennungen von Seiten dürfen beliebig aussehen, die Datei nicht.
    let mut d = before.iter().find(|(k, _)| k.starts_with("design/")).unwrap().1.clone();
    d["id"] = "../../boese".into();
    s.sync_apply(&[put("design/../../boese", Some(d), None)]).pop().unwrap().unwrap();
    assert!(s.design("../../boese").is_ok());
    assert!(!dir.path().join("../../boese.json").exists());
    s.sync_apply(&[put("design/../../boese", None, None)]).pop().unwrap().unwrap();
    assert_eq!(docs(&s), before);
    assert!(s.sync_apply(&[put("auth", Some(json!("x")), None), put("unbekannt/x", Some(json!(1)), None)]).iter().all(Result::is_err));
}

#[test]
fn replaced_design_goes_to_history_on_request() {
    let dir = TempDir::new("sync-verlauf");
    let s = full(dir.path());
    let id = s.active_id().unwrap();
    let key = format!("design/{id}");
    let mut doc = docs(&s)[&key].clone();
    doc["name"] = "Von drüben".into();
    s.sync_apply(&[Put { keep: true, ..put(&key, Some(doc), None) }]).pop().unwrap().unwrap();
    assert_eq!(s.design(&id).unwrap().name, "Von drüben");
    let h = s.history(&id);
    assert_eq!(s.snapshot(&id, &h[0].timestamp).unwrap().design.name, "Küche");
    assert_eq!(s.active_id().unwrap(), id);
}

#[test]
fn deleting_everything() {
    let dir = TempDir::new("sync-loeschen");
    let s = full(dir.path());
    let keys: Vec<Put> = docs(&s).keys().filter(|k| k.contains('/')).map(|k| put(k, None, None)).collect();
    for r in s.sync_apply(&keys) {
        assert_eq!(r, Ok(None));
    }
    assert!(!docs(&s).keys().any(|k| k.contains('/')));
    assert!(s.images().is_empty() && s.photos().trash.is_empty() && s.fonts().is_empty());
    assert_eq!(s.designs().len(), 1, "eine leere Seite gibt es immer");
}

#[test]
fn sync_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("sync-datei");
    let s = Store::open(dir.path()).unwrap();
    assert!(s.sync_file().is_none());
    s.set_sync_file(Some(b"{}")).unwrap();
    assert_eq!(s.sync_file().unwrap(), b"{}");
    let mode = std::fs::metadata(dir.path().join("sync.json")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    s.set_sync_file(None).unwrap();
    assert!(s.sync_file().is_none());
}
