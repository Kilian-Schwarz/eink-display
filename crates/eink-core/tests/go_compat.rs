//! Dateien der Go-Version laden und speichern, ohne dass etwas verloren geht.

use std::path::{Path, PathBuf};

use eink_core::{Design, DesignPatch, PropsExt, Store};
use serde_json::{json, Value};

mod common;
use common::{at, TempDir};

fn go_designs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/designs")
}

/// Jedes Feld bleibt gleich. Hinzukommen dürfen nur Felder mit dem Wert, den
/// auch Go beim Speichern ergänzt.
fn assert_kept(old: &Value, new: &Value, path: &str) {
    match (old, new) {
        (Value::Object(o), Value::Object(n)) => {
            for (k, v) in o {
                let here = format!("{path}.{k}");
                assert_kept(v, n.get(k).unwrap_or_else(|| panic!("{here} fehlt")), &here);
            }
            for (k, v) in n.iter().filter(|(k, _)| !o.contains_key(*k)) {
                let empty = [
                    json!(null),
                    json!(false),
                    json!(0),
                    json!(""),
                    json!([]),
                    json!({}),
                ];
                assert!(empty.contains(v), "{path}.{k} = {v} kam hinzu");
            }
        }
        (Value::Array(o), Value::Array(n)) => {
            assert_eq!(o.len(), n.len(), "{path}: Länge");
            for (i, (o, n)) in o.iter().zip(n).enumerate() {
                assert_kept(o, n, &format!("{path}[{i}]"));
            }
        }
        _ => assert_eq!(old, new, "{path}"),
    }
}

fn round_trip(path: &Path) {
    let bytes = std::fs::read(path).unwrap();
    let old: Value = serde_json::from_slice(&bytes).unwrap();
    let design = Design::from_json(&bytes, "datei").unwrap();
    let mut new = serde_json::to_value(&design).unwrap();
    if old.get("id").is_none() {
        assert_eq!(new["id"], "datei");
        new.as_object_mut().unwrap().remove("id");
    }
    assert_kept(&old, &new, &path.display().to_string());
}

#[test]
fn go_testdata_keeps_every_field() {
    let mut count = 0;
    for e in std::fs::read_dir(go_designs()).unwrap() {
        round_trip(&e.unwrap().path());
        count += 1;
    }
    assert!(count >= 7, "nur {count} Testdesigns gefunden");
}

#[test]
fn unknown_fields_survive_at_every_level() {
    let old = json!({
        "id": "a", "name": "A", "version": 2, "timestamp": "t", "active": true,
        "keep_alive": false, "zukunft": {"x": [1, 2.5, null]},
        "conditionalRules": [{"id": "r", "condition": {"a": 1}}],
        "created_at": "0001-01-01T00:00:00Z",
        "updated_at": "2026-07-20T01:06:16.123456789Z",
        "canvas": {"width": 800, "height": 480, "background": "#FFFFFF", "raster": 10},
        "elements": [{
            "id": "e", "type": "text", "x": 10, "y": 0.1, "width": 100.25, "height": 20,
            "rotation": 13, "zIndex": 3, "locked": true, "visible": false, "groupId": null,
            "properties": {"fontSize": 24, "opacity": 0.3333333333333333, "neu": {"a": []}},
            "conditions": [{"type": "time", "value": 5}], "fremd": "x"
        }]
    });
    let design = Design::from_json(&serde_json::to_vec(&old).unwrap(), "x").unwrap();
    assert_eq!(serde_json::to_value(&design).unwrap(), old);
}

#[test]
fn store_keeps_foreign_designs_and_settings() {
    let tmp = TempDir::new("compat");
    std::fs::create_dir_all(tmp.path().join("designs")).unwrap();
    for e in std::fs::read_dir(go_designs()).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), tmp.path().join("designs").join(e.file_name())).unwrap();
    }
    let settings = json!({
        "display_type": "waveshare_7in5_v2", "refresh_interval": 21600,
        "last_client_refresh": "2026-12-25T18:03:00Z", "fremd": [1]
    });
    std::fs::write(tmp.path().join("settings.json"), settings.to_string()).unwrap();
    exercise(tmp.path());
    let new = read(&tmp.path().join("settings.json"));
    assert_eq!(new["sleep_start"], "23:00");
    assert_eq!(
        new.get("render_quality"),
        None,
        "Vorgabe darf nicht als Einstellung erscheinen"
    );
}

/// Ordner öffnen, alles einmal anfassen, neu öffnen und vergleichen.
fn exercise(dir: &Path) {
    let before = tree(dir);
    let store = Store::open(dir).unwrap();
    assert_eq!(store.problems(), &[] as &[eink_core::Say]);
    assert_eq!(tree(dir), before, "Öffnen allein darf nichts ändern");

    let shown = store.active_id().unwrap();
    for card in store.designs() {
        store.activate(&card.id).unwrap();
    }
    store.activate(&shown).unwrap();
    store
        .edit_settings(|s| {
            s.sleep_start = "23:00".into();
            s.sleep_end = "06:00".into();
        })
        .unwrap();

    let reopened = Store::open(dir).unwrap();
    assert_eq!(reopened.active_id().unwrap(), shown);
    for (name, old) in &before {
        let backup = read(&dir.join("before-rust").join(name));
        assert_eq!(&backup, old, "Sicherung von {name}");
        let mut old = old.clone();
        let mut new = read(&dir.join(name));
        if name.starts_with("designs/") {
            for v in [&mut old, &mut new] {
                let v = v.as_object_mut().unwrap();
                v.remove("active");
                v.remove("id");
            }
            assert_kept(&old, &new, name);
        } else if name == "settings.json" {
            for (k, v) in old.as_object().unwrap() {
                if !k.starts_with("sleep_") {
                    assert_eq!(&new[k], v, "{name}.{k}");
                }
            }
        } else {
            assert_eq!(new, old, "{name}");
        }
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn tree(dir: &Path) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for sub in ["", "designs"] {
        for e in std::fs::read_dir(dir.join(sub)).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_some_and(|x| x == "json") {
                let name = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_string();
                out.push((name, read(&path)));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Bestand vom eigenen Gerät: `EINK_TEST_DATA=<ordner>` zeigt auf einen
/// Datenordner. Gearbeitet wird auf einer Kopie.
#[test]
fn real_data_folder() {
    let Some(source) = std::env::var_os("EINK_TEST_DATA") else {
        eprintln!("übersprungen: EINK_TEST_DATA ist nicht gesetzt");
        return;
    };
    let source = PathBuf::from(source);
    let tmp = TempDir::new("bestand");
    copy_dir(&source, tmp.path());

    let mut history = 0;
    for e in walk(&tmp.path().join("designs")) {
        let raw = read(&e);
        if let Some(design) = raw.get("design") {
            let copy = tmp.path().join("stand.tmp");
            std::fs::write(&copy, design.to_string()).unwrap();
            round_trip(&copy);
            history += 1;
        } else {
            round_trip(&e);
        }
    }
    exercise(tmp.path());

    let store = Store::open(tmp.path()).unwrap();
    let images = store.images();
    for meta in &images {
        let bytes = std::fs::read(store.image_path(&meta.filename).unwrap()).unwrap();
        let decoded = eink_core::decode_image(&bytes).unwrap();
        assert_eq!((decoded.width, decoded.height), (meta.width, meta.height));
        assert_eq!(meta.size, bytes.len() as u64);
        assert_eq!(meta.has_thumb, store.thumb_path(&meta.filename).is_ok());
    }
    for card in store.designs() {
        let entries = store.history(&card.id);
        if let Some(entry) = entries.first() {
            let id = &card.id;
            let restored = store
                .restore(id, &entry.timestamp, at("2027-01-01T00:00:00Z"))
                .unwrap();
            let snapshot = store.snapshot(id, &entry.timestamp).unwrap();
            assert_eq!(restored.elements, snapshot.design.elements);
        }
    }
    println!(
        "Bestand: {} Designs, {history} Verlaufsstände, {} Bilder",
        store.designs().len(),
        images.len()
    );
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else if path.extension().is_some_and(|x| x == "json") {
            out.push(path);
        }
    }
    out
}

#[test]
fn old_format_is_migrated_like_go() {
    let old = json!({
        "name": "Alt", "timestamp": "2024", "active": true, "keep_alive": true,
        "resolution": [800, 480], "filename": "alt.json",
        "modules": [
            {"type": "text", "content": "Hallo", "position": {"x": 210, "y": 170},
             "size": {"width": 100, "height": 40},
             "styleData": {"font": "Arial", "fontSize": "24", "fontBold": "true", "textColor": "#000"}},
            {"type": "weather", "content": "", "position": {"x": 200, "y": 160},
             "size": {"width": 50, "height": 50}, "styleData": {"latitude": "52.4"}},
            {"type": "datetime", "content": "", "position": {"x": 0, "y": 0},
             "size": {"width": 1, "height": 1}, "styleData": null},
            {"type": "line", "content": "", "position": {"x": 200, "y": 200},
             "size": {"width": 300, "height": 2}, "styleData": {}}
        ]
    });
    let d = Design::from_json(&serde_json::to_vec(&old).unwrap(), "alt").unwrap();
    assert_eq!(
        (d.id.as_str(), d.version, d.active, d.keep_alive),
        ("alt", 2, true, true)
    );
    let kinds: Vec<_> = d.elements.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["text", "widget_weather", "widget_clock", "shape"]);
    let text = &d.elements[0];
    assert_eq!(
        (text.x, text.y, text.id.as_str()),
        (10.0, 10.0, "migrated_0")
    );
    assert_eq!(text.properties["content"], "Hallo");
    assert_eq!(text.properties["fontFamily"], "Arial");
    assert!(text.properties.bool_or("bold", false));
    assert_eq!(text.properties.f64_or("fontSize", 0.0), 24.0);
    assert_eq!(d.elements[1].properties["style"], "compact");
    assert_eq!(d.elements[2].properties["format"], "YYYY-MM-DD HH:mm");
    assert_eq!(d.elements[3].properties["fill"], true);
}

#[test]
fn null_lists_and_props_from_go_are_empty() {
    let raw = json!({
        "name": "A", "version": 2, "canvas": {"width": 800, "height": 480, "background": ""},
        "elements": null
    });
    assert!(Design::from_json(raw.to_string().as_bytes(), "a")
        .unwrap()
        .elements
        .is_empty());

    let raw = json!({"latitude": 52.37, "lat": "52.37", "n": 5, "on": "true", "leer": null});
    let p = raw.as_object().unwrap();
    assert_eq!(p.str_or("latitude", ""), "52.37");
    assert_eq!(p.f64_or("lat", 0.0), 52.37);
    assert_eq!(p.i64_or("n", 0), 5);
    assert_eq!(p.str_or("n", ""), "5");
    assert!(p.bool_or("on", false));
    assert_eq!(p.str_or("leer", "x"), "x");
}

#[test]
fn several_active_designs_newest_wins_and_next_save_cleans_up() {
    let tmp = TempDir::new("aktiv");
    let dir = tmp.path().join("designs");
    std::fs::create_dir_all(&dir).unwrap();
    for (id, updated) in [
        ("a", "2026-01-01"),
        ("b", "2026-03-01"),
        ("c", "2026-02-01"),
    ] {
        let d = json!({
            "id": id, "name": id, "version": 2, "elements": [], "active": id != "d",
            "canvas": {"width": 800, "height": 480, "background": "#FFFFFF"},
            "updated_at": format!("{updated}T00:00:00Z")
        });
        std::fs::write(dir.join(format!("{id}.json")), d.to_string()).unwrap();
    }
    let store = Store::open(tmp.path()).unwrap();
    assert_eq!(store.active_id().as_deref(), Some("b"));
    assert_eq!(store.designs().iter().filter(|c| c.active).count(), 1);

    let patch = DesignPatch {
        keep_alive: Some(true),
        ..Default::default()
    };
    store
        .update_design("a", patch, at("2027-01-01T00:00:00Z"))
        .unwrap();
    let active: Vec<_> = ["a", "b", "c"]
        .into_iter()
        .filter(|id| read(&dir.join(format!("{id}.json")))["active"] == true)
        .collect();
    assert_eq!(
        active,
        ["b"],
        "Bearbeiten darf das gezeigte Design nicht wechseln"
    );
}
