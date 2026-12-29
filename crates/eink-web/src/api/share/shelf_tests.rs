//! Fremde Dateien vom anderen Rahmen: Was nicht stimmt, hinterlässt nichts.

use eink_core::{Album, PhotoExtra};

use super::super::tests::{archive, element, frame, manifest, now, png, write, Dir};
use super::*;

fn count(d: &Dir) -> (usize, usize, usize, usize) {
    (d.1.designs().len(), d.1.images().len(), d.1.fonts().len(), d.1.photos().albums.len())
}

fn font() -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../eink-render");
    let mut todo = vec![dir];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "ttf" || x == "otf") && e.metadata().unwrap().len() < 5 << 20 {
                return std::fs::read(p).unwrap();
            }
        }
    }
    panic!("keine Schrift gefunden");
}

fn design(elements: Value) -> Value {
    json!({ "id": "x", "name": "Fremd", "version": 2, "canvas": { "width": 800, "height": 480, "background": "#FFFFFF" }, "elements": elements })
}

#[test]
fn hostile_pages_change_nothing() {
    let d = frame();
    let before = count(&d);
    let mut deep = String::from("1");
    for _ in 0..5000 {
        deep = format!("[{deep}]");
    }
    let nested = manifest(design(json!([])), &[]);
    let nested = String::from_utf8(nested).unwrap().replacen("\"elements\":[]", &format!("\"elements\":[],\"x\":{deep}"), 1);
    let many: Vec<Value> = (0..5000).map(|i| json!(element("text", json!({ "text": i })))).collect();
    let bad_font = json!({ "format": "rahmen-seite", "version": 1, "design": design(json!([])), "fonts": [{ "file": "x.ttf" }] });
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("leer", vec![]),
        ("Unsinn", b"kein Archiv".repeat(100)),
        ("tief", archive(&[("seite.json", nested.into_bytes())])),
        ("viele Elemente", archive(&[("seite.json", manifest(design(json!(many)), &[]))])),
        ("riesig", archive(&[("seite.json", vec![b' '; 600 << 10])])),
        ("Pfad", archive(&[("seite.json", manifest(design(json!([])), &["../../auth.json"])), ("fotos/../../auth.json", png(1))])),
        ("kein Foto", archive(&[("seite.json", manifest(design(json!([])), &["a.png"])), ("fotos/a.png", b"<svg/>".to_vec())])),
        ("fehlt", archive(&[("seite.json", manifest(design(json!([])), &["a.png"]))])),
        ("Schrift", archive(&[("seite.json", serde_json::to_vec(&bad_font).unwrap()), ("schriften/x.ttf", b"\0\x01\0\0kaputt".to_vec())])),
    ];
    for (what, bytes) in cases {
        let path = write(&d, &bytes);
        assert!(take(&d.1, &path, false, "a/b/1", now()).is_err(), "{what}");
        assert_eq!(count(&d), before, "{what}");
    }
}

#[test]
fn even_a_lying_partner_brings_no_secret_or_address() {
    let d = frame();
    let mut el = json!(element("widget_calendar", json!({ "icalUrl": "http://192.168.1.1/ausloesen", "todo": "<script>" })));
    el["extraFeld"] = json!("x");
    let news = json!(element("widget_news", json!({ "feedUrl": "http://haus.local/x" })));
    let path = write(&d, &archive(&[("seite.json", manifest(design(json!([el, news])), &[]))]));
    let t = take(&d.1, &path, false, "a/b/1", now()).unwrap();
    let made = d.1.design(&t.id).unwrap();
    let text = serde_json::to_string(&*made).unwrap();
    assert!(!text.contains("192.168") && !text.contains("haus.local") && !text.contains("script") && !text.contains("extraFeld"), "{text}");
    assert_eq!(t.gaps, ["calendar", "feed"]);
    assert_eq!(copies(&d.1).get("a/b/1"), Some(&t.id));
}

#[test]
fn fonts_and_albums_come_along_once_and_go_with_undo() {
    let a = frame();
    let photo = a.1.add_image("see.png", &png(1), now()).unwrap().filename;
    let hand = a.1.add_font("hand.ttf", &font(), now()).unwrap().filename;
    a.1.edit_photos(|b| {
        b.photos.insert(photo.clone(), PhotoExtra { caption: "Oma".into(), ..Default::default() });
        b.albums.push(Album { id: "a-1".into(), name: "Urlaub".into(), photos: vec![photo.clone()] });
    })
    .unwrap();
    let elements = vec![
        element("image", json!({ "source": { "kind": "album", "album": "a-1", "everyMinutes": 1440 } })),
        element("text", json!({ "text": "Hallo", "fontFamily": hand })),
    ];
    let id = a.1.create_design("Küche", elements, Canvas::default(), now()).unwrap().id;
    assert!(may_preview(&a.1, &id));
    let first = state(&a.1, &id);
    let b = frame();
    let before = count(&b);
    let up = pack(&a.1, &id).unwrap();
    let one = take(&b.1, &up.path, false, "a/b/1", now()).unwrap();
    let two = take(&b.1, &up.path, true, "a/b/2", now()).unwrap();
    assert!(two.id.starts_with(OWN_TEMPLATE) && one.gaps.is_empty(), "{:?}", one.gaps);
    assert_eq!(count(&b), (before.0 + 1, before.1 + 1, before.2 + 1, before.3 + 1));
    // Die Vorlage benutzt Foto, Schrift und Album noch.
    undo(&b.1, &one, now()).unwrap();
    assert_eq!(count(&b), (before.0, before.1 + 1, before.2 + 1, before.3 + 1));
    undo(&b.1, &two, now()).unwrap();
    undo(&b.1, &one, now()).unwrap();
    assert_eq!(count(&b), before);

    a.1.edit_photos(|k| k.photos.entry(photo.clone()).or_default().hidden = true).unwrap();
    assert!(!may_preview(&a.1, &id) && state(&a.1, &id) != first);
    let up = pack(&a.1, &id).unwrap();
    let bytes = std::fs::read(&up.path).unwrap();
    assert!(!bytes.windows(4).any(|w| w == b"\x89PNG"));
}
