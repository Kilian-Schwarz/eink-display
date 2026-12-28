//! `fixtures/api/` passt zu den Typen, die die Weboberfläche ausliefert.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eink_core::*;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/api")
}

fn load(name: &str) -> Value {
    let path = dir().join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Liest `value` als `T` und schreibt es gleich zurück. So fallen fehlende,
/// überzählige und falsch benannte Felder auf.
fn exact<T: DeserializeOwned + Serialize>(value: &Value) -> T {
    let typed: T = serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{e}: {value}"));
    assert_same(&serde_json::to_value(&typed).unwrap(), value);
    typed
}

/// Wie `==`, nur dass 50 und 50.0 gleich sind und f32 gerundet sein darf.
fn assert_same(a: &Value, b: &Value) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            assert_eq!(x.keys().collect::<Vec<_>>(), y.keys().collect::<Vec<_>>());
            x.iter().for_each(|(k, v)| assert_same(v, &y[k]));
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len());
            x.iter().zip(y).for_each(|(x, y)| assert_same(x, y));
        }
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            assert!((x - y).abs() < 1e-6, "{x} != {y}");
        }
        _ => assert_eq!(a, b),
    }
}

fn exact_list<T: DeserializeOwned + Serialize>(value: &Value) -> Vec<T> {
    value.as_array().unwrap().iter().map(exact).collect()
}

fn pick(value: &Value, keys: &[&str]) -> Value {
    keys.iter()
        .map(|k| (k.to_string(), value[*k].clone()))
        .collect()
}

#[test]
fn index_and_files_match() {
    let index = load("index.json");
    let mut listed = HashSet::from(["index.json".to_string()]);
    for e in index.as_array().unwrap() {
        match e.get("file").and_then(Value::as_str) {
            Some(file) => {
                assert!(listed.insert(file.into()), "{file} doppelt");
                let body = load(file);
                if e["status"].as_u64().unwrap() >= 400 {
                    assert!(body["message"].is_string(), "{file}: Fehlerform");
                }
            }
            None => assert!(e["type"].is_string() || e["status"] == 302, "{e}"),
        }
    }
    let present: HashSet<String> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(present, listed);
}

#[test]
fn status_and_settings() {
    // `offline` und `language` ergänzt erst eink-web.
    let mut status = load("status.json");
    for key in ["offline", "language"] {
        assert!(status.as_object_mut().unwrap().remove(key).is_some());
    }
    exact::<Status>(&status);
    exact::<ShowAck>(&load("post_show_now.json"));
    exact::<ShowAck>(&load("delete_show_now.json"));
    exact::<Prefs>(&load("prefs.json"));
    exact::<Prefs>(&load("patch_prefs.json"));
    exact::<NetStatus>(&load("device_wifi.json"));
    exact_list::<Wifi>(&load("setup_state.json")["networks"]);
    exact::<ConnectError>(&load("setup_state.json")["problem"]);

    let profiles = serde_json::to_value(DisplayProfile::ALL).unwrap();
    assert_eq!(load("_display_profiles.json"), profiles);
    for name in ["_settings.json", "post__update_settings.json"] {
        let v = load(name);
        assert_eq!(v["display"], profiles[0]);
        let s: Settings = serde_json::from_value(v).unwrap();
        assert_eq!(s.extra.keys().collect::<Vec<_>>(), ["display"], "{name}");
        assert!(settings::valid_quiet(&s.sleep_start, &s.sleep_end));
    }
}

#[test]
fn designs() {
    for mut card in load("designs.json")["designs"].as_array().unwrap().clone() {
        // Den Ordner ergänzt die Weboberfläche aus `pages.json`.
        let folder = card.as_object_mut().unwrap().remove("folder");
        assert!(folder.is_some_and(|f| f.is_null() || f.is_string()));
        exact::<DesignCard>(&card);
    }
    for name in [
        "post_designs.json",
        "designs_active.json",
        "designs_d-kueche.json",
        "put_designs_d-kueche.json",
        "patch_designs_d-kueche.json",
        "post_designs_d-kueche_duplicate.json",
        "post_designs_d-kueche_history_2027-02-27T18-20-00_restore.json",
    ] {
        assert!(exact::<Design>(&load(name)).extra.is_empty(), "{name}");
    }
    exact_list::<HistoryEntry>(&load("designs_d-kueche_history.json"));
    exact::<HistorySnapshot>(&load("designs_d-kueche_history_2027-02-27T18-20-00.json"));
}

#[test]
fn plan() {
    for name in ["plan.json", "put_plan.json"] {
        let v = load(name);
        assert!(exact::<Plan>(&v["plan"]).extra.is_empty());
        exact_list::<(String, String)>(&v["overlaps"]);
    }
    exact_list::<PlanProblem>(&load("put_plan_400.json")["problems"]);
    let segments = load("plan_timeline.json");
    let mut last = None;
    for s in segments["segments"].as_array().unwrap() {
        exact::<Resolved>(&pick(s, &["target", "reason"]));
        assert!(last.is_none_or(|l| l == s["from"]), "Lücke vor {s}");
        last = Some(s["to"].clone());
    }
}

#[test]
fn photos() {
    const META: [&str; 8] = [
        "filename",
        "original_name",
        "uploaded_at",
        "size",
        "width",
        "height",
        "mime_type",
        "has_thumb",
    ];
    const EXTRA: [&str; 7] = ["focus", "fit", "hidden", "adjust", "taken_at", "caption", "rotate"];
    let mut list = load("photos.json")["photos"].as_array().unwrap().clone();
    list.push(load("patch_photos_beispiel-1_jpg.json"));
    list.push(load("post_trash_beispiel-3_jpg_restore.json"));
    for p in &list {
        exact::<ImageMeta>(&pick(p, &META));
        exact::<PhotoExtra>(&pick(p, &EXTRA));
        exact::<Vec<String>>(&p["albums"]);
        assert_eq!(p.as_object().unwrap().len(), META.len() + EXTRA.len() + 1);
    }
    let added = load("post_photos.json");
    exact::<ImageMeta>(&added["meta"]);
    exact::<PhotoExtra>(&added["extra"]);
    exact_list::<ImageMeta>(&load("media_images.json")["images"]);
    exact_list::<FontMeta>(&load("media_fonts.json")["fonts"]);
    for t in load("trash.json").as_array().unwrap() {
        // Größe und Verwendung ergänzt die Weboberfläche.
        assert!(t["size"].is_u64() && t.get("uses").is_some());
        exact::<Trashed>(&pick(t, &["albums", "deleted_at", "extra", "name"]));
    }
    exact_list::<Album>(&load("albums.json"));
}

#[test]
fn render_reply_is_a_real_frame() {
    let v = load("post_render.json");
    exact_list::<ElementBox>(&v["boxes"]);
    exact::<Resolved>(&v["resolved"]);
    let frame = Frame::from_png(&base64(v["png"].as_str().unwrap())).unwrap();
    assert_eq!(
        (frame.width, frame.height, frame.mode),
        (800, 480, exact(&v["mode"]))
    );
    assert_eq!(frame.hash(), exact(&v["hash"]));
    assert_eq!(load("status.json")["shown"]["hash"], v["hash"]);
}

fn base64(text: &str) -> Vec<u8> {
    const SIGNS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut bits, mut n) = (Vec::new(), 0u32, 0);
    for c in text.bytes().filter(|&c| c != b'=') {
        bits = bits << 6 | SIGNS.iter().position(|&s| s == c).unwrap() as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out
}
