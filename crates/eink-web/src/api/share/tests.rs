use std::net::IpAddr;
use std::time::Duration;

use eink_core::{Element, HassConfig, Store};
use serde_json::json;

use super::*;

pub(super) struct Dir(pub(super) std::path::PathBuf, pub(super) Store);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn frame() -> Dir {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!("eink-share-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(&path).unwrap();
    let store = Store::open(&path).unwrap();

    Dir(path, store)
}

pub(super) fn png(level: u8) -> Vec<u8> {
    eink_core::Frame::filled(64, 48, eink_core::PanelMode::Mono, level).to_png(eink_core::Look::Nominal)
}

pub(super) fn element(kind: &str, props: Value) -> Element {
    serde_json::from_value(json!({ "id": format!("el-{kind}"), "type": kind, "x": 0, "y": 0, "width": 200, "height": 100, "properties": props })).unwrap()
}

pub(super) fn now() -> jiff::Timestamp {
    "2026-12-25T12:00:00Z".parse().unwrap()
}

/// Eine Seite mit Foto, Schrift und allem Privaten.
fn source() -> (Dir, String) {
    let d = frame();
    let photo = d.1.add_image("see.png", &png(1), now()).unwrap().filename;
    let font = d.1.add_font("hand.ttf", b"\0\x01\0\0schrift", now()).unwrap().filename;
    d.1.edit_photos(|b| {
        b.photos.insert(photo.clone(), PhotoExtra { caption: "Oma".into(), rotate: 90, ..Default::default() });
        b.albums.push(Album { id: "a-1".into(), name: "Urlaub".into(), photos: vec![photo.clone()] });
    })
    .unwrap();
    let elements = vec![
        element("image", json!({ "image": photo, "source": { "kind": "album", "album": "a-1", "everyMinutes": 1440 } })),
        element("text", json!({ "text": "Hallo", "fontFamily": font, "onColor": { "color": "#FF0000" } })),
        element("widget_calendar", json!({ "icalUrl": "https://cal.example/privat-geheim.ics", "title": "Termine" })),
        element("widget_hass", json!({ "entityId": "sensor.schlafzimmer, person.anna", "hassMode": "presence" })),
        element("widget_weather", json!({ "latitude": 50.5, "longitude": 8.25, "locationName": "Musterort" })),
        element("widget_umbrella", json!({ "latitude": 50.5, "longitude": 8.25, "locationName": "Musterort", "fromHour": 6 })),
        element("widget_custom", json!({ "url": "https://api.example/x?key=geheim" })),
        element("widget_qr", json!({ "wifi": { "ssid": "Zuhause", "password": "geheim-wlan" } })),
        element("shape", json!({ "qrOf": "el-widget_qr", "fill": "#000000" })),
    ];
    let id = d.1.create_design("Küche", elements, Canvas::default(), now()).unwrap().id;
    d.1.set_hass(&HassConfig { base_url: "http://ha.local".into(), token: "geheim-token".into() }).unwrap();
    (d, id)
}

pub(super) fn write(d: &Dir, bytes: &[u8]) -> std::path::PathBuf {
    let p = d.0.join("eingang.rahmenseite");
    std::fs::write(&p, bytes).unwrap();
    p
}

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn private_things_stay_home_unless_asked_for() {
    let (d, id) = source();
    let (name, bytes) = build(&d.1, &id, false).unwrap();
    assert_eq!(name, "Küche");
    for secret in ["geheim", "schlafzimmer", "Musterort", "50.5", "Zuhause\"", "Oma", "qrOf"] {
        assert!(!contains(&bytes, secret), "{secret}");
    }
    assert!(contains(&bytes, "usePlace") && contains(&bytes, "Hallo"));
    let (_, full) = build(&d.1, &id, true).unwrap();
    for kept in ["privat-geheim.ics", "sensor.schlafzimmer", "Musterort", "geheim-wlan"] {
        assert!(contains(&full, kept), "{kept}");
    }
    // Zugang und Bildunterschrift auch dann nicht.
    assert!(!contains(&full, "geheim-token") && !contains(&full, "Oma"));
    assert_eq!(private_parts(&d.1.design(&id).unwrap()).len(), 5);
}

#[test]
fn another_frame_gets_page_photo_font_and_album() {
    let (a, id) = source();
    let (_, bytes) = build(&a.1, &id, false).unwrap();
    let b = frame();
    let file = write(&b, &bytes);
    let preview = check(&b.1, &file, false).unwrap();
    assert_eq!(preview["photos"][0]["existing"], false);
    let (at, len) = (preview["photos"][0]["offset"].as_u64().unwrap() as usize, preview["photos"][0]["size"].as_u64().unwrap() as usize);
    assert!(bytes[at..at + len].starts_with(b"\x89PNG"));
    assert_eq!(preview["missing"], json!(["calendar", "devices", "hass", "place", "url", "wifi"]));
    assert!(b.1.images().is_empty(), "Prüfen ändert nichts");

    let mut added = Added::default();
    let made = apply(&b.1, &file, false, false, now(), &mut added).unwrap();
    assert_eq!((made["name"].as_str(), made["photos"].as_u64()), (Some("Küche"), Some(1)));
    let design = b.1.design(made["id"].as_str().unwrap()).unwrap();
    let photo = b.1.images()[0].filename.clone();
    let book = b.1.photos();
    assert_eq!(design.elements[0].properties["image"], json!(photo));
    assert_eq!(design.elements[0].properties["source"]["album"], json!(book.albums[0].id));
    assert_eq!(design.elements[1].properties["fontFamily"], json!(b.1.fonts()[0].filename));
    assert_eq!(book.photos[&photo].rotate, 90);

    // Noch einmal: nichts doppelt, nichts überschrieben.
    let before = design.clone();
    let again = apply(&b.1, &file, false, false, now(), &mut Added::default()).unwrap();
    assert_eq!(again["name"], "Küche (2)");
    assert_eq!((b.1.images().len(), b.1.fonts().len(), b.1.photos().albums.len()), (1, 1, 1));
    assert_eq!(*b.1.design(&before.id).unwrap(), *before);
}

#[test]
fn a_foreign_address_is_dropped_on_the_way_in() {
    let (a, id) = source();
    let (_, bytes) = build(&a.1, &id, true).unwrap();
    let b = frame();
    let file = write(&b, &bytes);
    let made = apply(&b.1, &file, false, false, now(), &mut Added::default()).unwrap();
    let design = b.1.design(made["id"].as_str().unwrap()).unwrap();
    assert!(private_parts(&design).is_empty());
    let kept = apply(&b.1, &file, true, true, now(), &mut Added::default()).unwrap();
    assert!(!private_parts(&b.1.design(kept["id"].as_str().unwrap()).unwrap()).is_empty());
}

pub(super) fn archive(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in entries {
        tar::append(&mut out, name, data).unwrap();
    }
    out.extend_from_slice(&tar::END);
    out
}

pub(super) fn manifest(design: Value, photos: &[&str]) -> Vec<u8> {
    json!({ "format": "rahmen-seite", "version": 1, "design": design, "photos": photos.iter().map(|p| json!({ "file": p })).collect::<Vec<_>>() }).to_string().into_bytes()
}

#[test]
fn hostile_files_are_refused_and_change_nothing() {
    let d = frame();
    let page = |elements: Value| json!({ "name": "x", "version": 2, "elements": elements });
    let ok_page = manifest(page(json!([])), &[]);
    let mut huge = png(0);
    huge[16..24].copy_from_slice(&[0, 0, 0x80, 0, 0, 0, 0x80, 0]);
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("kein Archiv", b"hallo".to_vec()),
        ("leer", tar::END.to_vec()),
        ("Pfad nach oben", archive(&[("seite.json", ok_page.clone()), ("fotos/../../x.png", png(0))])),
        ("unbekannter Ordner", archive(&[("seite.json", ok_page.clone()), ("designs/x.json", vec![])])),
        ("Foto ohne Eintrag", archive(&[("seite.json", ok_page.clone()), ("fotos/a.png", png(0))])),
        ("Eintrag ohne Foto", archive(&[("seite.json", manifest(page(json!([])), &["a.png"]))])),
        ("kein Bild", archive(&[("seite.json", manifest(page(json!([])), &["a.png"])), ("fotos/a.png", b"text".to_vec())])),
        ("Riesenbild", archive(&[("seite.json", manifest(page(json!([])), &["a.png"])), ("fotos/a.png", huge)])),
        ("Riesenfläche", archive(&[("seite.json", manifest(json!({ "name": "x", "version": 2, "canvas": { "width": 100000, "height": 100000 }, "elements": [] }), &[]))])),
        ("Riesenschrift", archive(&[("seite.json", manifest(page(json!([{ "id": "a", "type": "text", "properties": { "fontSize": 1e9 } }])), &[]))])),
        ("abgeschnitten", archive(&[("seite.json", ok_page.clone())])[..700].to_vec()),
        ("kaputtes Foto", archive(&[("seite.json", manifest(page(json!([])), &["a.png", "b.png"])), ("fotos/a.png", png(1)), ("fotos/b.png", png(0)[..40].to_vec())])),
    ];
    for (what, bytes) in cases {
        let file = write(&d, &bytes);
        let mut added = Added::default();
        assert!(apply(&d.1, &file, false, false, now(), &mut added).is_err(), "{what}");
        for name in &added.photos {
            d.1.trash_image(name, now()).unwrap();
        }
        assert!(d.1.images().is_empty() && d.1.designs().iter().all(|p| p.name != "x"), "{what}");
    }
}

#[test]
fn a_photo_loses_place_and_comments_but_keeps_its_rotation() {
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
    exif.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
    exif.extend_from_slice(&[0x25, 0x88, 4, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    exif.extend_from_slice(b"GPS-GEHEIM");
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
    jpeg.extend_from_slice(&u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
    jpeg.extend_from_slice(&exif);
    jpeg.extend_from_slice(&[0xff, 0xda, 0, 3, 1, 0x55, 0xff, 0x00, 0x56, 0xff, 0xd9]);
    jpeg.extend_from_slice(b"ANHANG-GEHEIM");
    let clean = clean_image(&jpeg).unwrap();
    assert!(!contains(&clean, "GEHEIM"));
    assert_eq!(orientation(&clean[6..]), Some(6));
    assert!(clean.ends_with(&[0x55, 0xff, 0x00, 0x56, 0xff, 0xd9]));
    assert_eq!(clean_image(&clean).unwrap(), clean);
    assert!(clean_image(&jpeg[..20]).is_none());
}

fn page(elements: Vec<Element>) -> Design {
    let mut d = Design::new("p", "Seite");
    d.elements = elements;
    d
}

fn stripped(kind: &str, props: Value) -> Option<Value> {
    let mut d = page(vec![element(kind, props)]);
    strip_private(&mut d);
    d.elements.pop().map(|e| Value::Object(e.properties))
}

fn read_source(path: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// Alle Wörter, die in `text` auf `start` folgen, bis zum nächsten anderen Zeichen.
fn after(text: &str, start: &str) -> Vec<String> {
    text.match_indices(start)
        .map(|(at, _)| text[at + start.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect())
        .filter(|w: &String| !w.is_empty())
        .collect()
}

/// Schlüssel eines JavaScript-Objekts auf oberster Ebene: `{ a: 1, b: { c: 2 } }` gibt a und b.
fn object_keys(text: &str) -> Vec<String> {
    let (mut depth, mut quoted, mut word, mut out) = (0, false, String::new(), Vec::new());
    for c in text.chars() {
        match c {
            '\'' => quoted = !quoted,
            _ if quoted => {}
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            ':' if depth == 1 => out.push(std::mem::take(&mut word)),
            c if c.is_ascii_alphanumeric() => {
                word.push(c);
                continue;
            }
            _ => {}
        }
        word.clear();
    }
    out
}

/// Der Katalog der Oberfläche: je Elementtyp alle Einstellungen.
fn catalog() -> Vec<(String, Vec<String>)> {
    let js = read_source("assets/js/pages/catalog.js");
    let keys = |text: &str| {
        let mut k = after(text, "key: '");
        k.extend(after(text, "COUNT('"));
        k
    };
    // Gemeinsame Bausteine: `const TICK = […];`
    let mut shared: Vec<(String, Vec<String>)> = Vec::new();
    let all = &js[..js.find("export const ELEMENTS").unwrap()];
    for block in all.split("\nconst ").skip(1) {
        let name = block.split([' ', '=']).next().unwrap().to_string();
        let mut k = keys(block);
        if name == "PLACE" {
            k = ["latitude", "longitude", "locationName", "usePlace"].map(String::from).to_vec();
        }
        shared.push((name, k));
    }
    let look = keys(&all[all.find("export const TEXT_LOOK").unwrap()..all.find("const EMPTY").unwrap()]);
    let body = &js[js.find("export const ELEMENTS = {").unwrap()..];
    let body = &body[body.find('\n').unwrap() + 1..body.find("\n};").unwrap()];
    let mut out: Vec<(String, String)> = Vec::new();
    for line in body.lines() {
        match line.strip_prefix("  ").filter(|l| !l.starts_with(' ')).and_then(|l| l.split_once(": {")) {
            Some((name, rest)) => out.push((name.to_string(), rest.to_string())),
            None => out.last_mut().unwrap().1.push_str(line),
        }
    }
    out.into_iter()
        .map(|(kind, text)| {
            let mut k = keys(&text);
            k.extend(object_keys(&text[text.find("start: ").unwrap() + 7..]));
            for (name, more) in &shared {
                if text.contains(&format!("{name},")) || text.contains(&format!("{name}]")) || text.contains(&format!("{name}(")) {
                    k.extend(more.clone());
                }
            }
            if kind.starts_with("widget_") || kind == "text" {
                k.extend(look.clone());
            }
            (kind, k)
        })
        .collect()
}

/// Neues Element oder neue Einstellung? Dann hier rot, bis in `allowed.rs`
/// entschieden ist, ob es in eine Datei darf.
#[test]
fn every_known_setting_is_decided() {
    let decided = |kind: &str, key: &str| {
        rules(kind).is_some_and(|r| r.iter().any(|f| f.iter().any(|(k, _)| *k == key)))
    };
    let catalog = catalog();
    assert!(catalog.len() >= 14 && catalog.iter().map(|(_, k)| k.len()).sum::<usize>() > 200, "Katalog nicht erkannt");
    for (kind, keys) in &catalog {
        assert!(rules(kind).is_some(), "Element {kind} fehlt in allowed.rs");
        for key in keys {
            // `everyMinutes` und `order` stehen unter `source`.
            let nested = kind == "image" && ["everyMinutes", "order"].contains(&key.as_str());
            assert!(nested || decided(kind, key), "{kind}.{key} fehlt in allowed.rs");
        }
    }
    let kinds: Vec<&str> = catalog.iter().map(|(k, _)| k.as_str()).chain(["widget_qr"]).collect();

    // Was der Zeichner liest, auch ohne Eintrag im Katalog.
    fn names(fields: allowed::Fields, out: &mut BTreeSet<&'static str>) {
        fn inner(rule: &'static allowed::Rule, out: &mut BTreeSet<&'static str>) {
            match rule {
                allowed::Rule::Object(f) => names(f, out),
                allowed::Rule::List(r) => inner(r, out),
                _ => {}
            }
        }
        for (k, r) in fields {
            out.insert(k);
            inner(r, out);
        }
    }
    let mut known = BTreeSet::from(["wifi", "ssid", "password", "hidden", "birthday"]);
    for kind in &kinds {
        for fields in rules(kind).unwrap() {
            names(fields, &mut known);
        }
    }
    for file in ["page", "widgets", "daytime"] {
        let source = read_source(&format!("../eink-render/src/{file}.rs"));
        let source = source.split("#[cfg(test)]").next().unwrap();
        let mut read = Vec::new();
        for how in ["str_or(\"", "f64_or(\"", "i64_or(\"", "bool_or(\"", ".get(\"", "contains_key(\"", "entries(p, \""] {
            read.extend(after(source, how));
        }
        for list in source.split("first(").skip(1).filter_map(|t| t.split_once("&[")?.1.split_once(']')) {
            read.extend(after(list.0, "\"").into_iter().filter(|w| w.len() > 1));
        }
        assert!(read.len() > 5, "{file}.rs nicht erkannt");
        read.retain(|key| !known.contains(key.as_str()));
        assert!(read.is_empty(), "{file}.rs liest {read:?}, das fehlt in allowed.rs");
    }
    // Was die Oberfläche einem Element sonst noch mitgibt.
    assert!(stripped("widget_neu", json!({ "text": "x" })).is_none());
}

/// Alles Erdenkliche an jedes Element geschrieben: Nichts davon kommt durch.
#[test]
fn nothing_private_passes_in_any_element() {
    let secret = "geheim77";
    for (kind, mut keys) in catalog().into_iter().chain([("widget_qr".into(), vec!["wifi".into()]), ("i-text".into(), vec!["text".into()]), ("textbox".into(), vec!["text".into()])]) {
        keys.extend(["headers", "note", "alt", "name", "content", "url", "feedUrl", "icalUrl", "entityId", "match", "jsonPath", "text", "title", "label"].map(String::from));
        for bad in [
            format!("wifi:T:WPA;S:Netz;P:{secret};;"),
            format!("  WiFi : S:Netz ; P:{secret};"),
            format!("https://kalender.example/{secret}/basic.ics"),
            format!("kalender.example/x?token={secret}"),
            format!("webcal://nutzer:{secret}@kalender.example/x"),
            format!("Termine:https://kalender.example/?k={secret}"),
            format!("http://192.168.7.7:8123/api?{secret}"),
            format!("nas.local/{secret}"),
        ] {
            let mut props = Props::new();
            for k in &keys {
                props.insert(k.clone(), json!(bad));
                props.insert(format!("x{k}"), json!({ "tief": [bad] }));
            }
            props.insert("onColor".into(), json!({ "color": bad, "extra": bad }));
            props.insert("source".into(), json!({ "kind": "album", "album": bad, "extra": bad }));
            props.insert("target".into(), json!({ "kind": "list", "icalUrl": bad, "match": bad, "items": [{ "title": bad, "date": bad, "note": bad }] }));
            props.insert("calendars".into(), json!([{ "name": bad, "mark": bad }, { "icalUrl": bad, "name": bad, "mark": bad, "note": bad }]));
            props.insert("variants".into(), json!([{ "from": bad, "texts": [bad], "note": bad }]));
            props.insert("occasions".into(), json!([{ "on": "12-24", "texts": [bad], "note": bad }]));
            let mut d = page(vec![element(&kind, Value::Object(props))]);
            d.canvas.extra.insert("notiz".into(), json!(bad));
            d.elements[0].extra.insert("notiz".into(), json!(bad));
            strip_private(&mut d);
            let text = json!(d).to_string();
            assert!(!text.contains(secret) && !text.contains("192.168") && !text.contains("nas.local"), "{kind}: {text}");
            assert!(private_parts(&d).is_empty(), "{kind}");
        }
    }
}

#[test]
fn people_days_and_devices_stay_home() {
    for kind in ["text", "i-text", "textbox"] {
        let got = stripped(kind, json!({
            "text": "Hallo Bertine, hallo Bertinensee", "name": "Bertine",
            "variants": [{ "from": "05:00", "to": "11:00", "texts": ["Guten Morgen, Bertine!"] }],
            "occasions": [{ "on": "05-04", "texts": ["Alles Gute"], "birthday": true }, { "on": "12-24", "texts": ["Frohes Fest"] }],
        })).unwrap();
        assert_eq!(got["text"], "Hallo {name}, hallo Bertinensee");
        assert_eq!(got["variants"][0]["texts"][0], "Guten Morgen, {name}!");
        assert_eq!(got["occasions"], json!([{ "on": "12-24", "texts": ["Frohes Fest"] }]));
        assert!(got.get("name").is_none());
        // Ohne Tageszeiten setzt der Rahmen nichts ein.
        for (text, plain) in [("Hallo Bertine", "Hallo"), ("Guten Tag, Bertine!", "Guten Tag!"), ("Bertine, komm essen", "komm essen")] {
            assert_eq!(stripped(kind, json!({ "text": text, "name": "Bertine" })).unwrap()["text"], plain);
        }
    }
    let timer = |props: Value| stripped("widget_timer", props).unwrap();
    assert_eq!(timer(json!({ "label": "Bertines Geburtstag", "targetDate": "2027-05-04", "layout": "custom" })), json!({ "layout": "custom" }));
    assert_eq!(timer(json!({ "label": "Bertine", "target": { "kind": "yearly", "date": "05-04" } })), json!({ "target": { "kind": "yearly" } }));
    let since = timer(json!({ "label": "ohne Bertine", "finishedText": "", "milestones": true, "milestoneText": "Danke, Bertine",
        "layout": "tally", "target": { "kind": "since", "date": "2019-05-04", "unit": "years" } }));
    assert_eq!(since, json!({ "label": "", "milestones": true, "milestoneText": "", "layout": "tally",
        "target": { "kind": "since", "unit": "years" } }));
    let fest = json!({ "label": "Weihnachten", "target": { "kind": "yearly", "date": "12-24" } });
    assert_eq!(timer(fest.clone()), fest);
    let list = timer(json!({ "target": { "kind": "list", "items": [
        { "title": "Bertine", "date": "05-04", "yearly": true }, { "title": "Umzug", "date": "2027-03-01" }] } }));
    assert_eq!(list["target"]["items"], json!([{ "title": "Umzug", "date": "2027-03-01" }]));
    assert_eq!(stripped("widget_hass", json!({ "label": "Bertines Zimmer", "entityId": "person.bertine", "hassMode": "presence" })).unwrap(),
        json!({ "label": "", "entityId": "", "hassMode": "presence" }));

    // Das WLAN-Passwort auch dann nicht, wenn es daneben als Text steht.
    let mut d = page(vec![
        element("widget_qr", json!({ "wifi": { "ssid": "Funkloch", "password": "elf zwölf 13" } })),
        element("text", json!({ "text": "Passwort: elf zwölf 13" })),
        element("text", json!({ "text": "Funkloch" })),
        element("text", json!({ "text": "Musterwort", "fill": "password" })),
    ]);
    strip_private(&mut d);
    let texts: Vec<_> = d.elements.iter().map(|e| e.properties.get("text").cloned().unwrap_or_default()).collect();
    assert_eq!(texts, [Value::Null, json!(""), json!(""), json!("Passwort")]);
}

#[test]
fn every_calendar_of_a_list_stays_home() {
    let props = || json!({ "icalUrl": "https://kalender.example/geheim-1.ics", "title": "Termine", "calendars": [
        { "name": "Praxis Bertine", "mark": "Ber" },
        { "icalUrl": "kalender.example/geheim-2", "name": "Judo Bertine", "mark": "J" }] });
    assert_eq!(stripped("widget_calendar", props()).unwrap(),
        json!({ "icalUrl": "", "title": "Termine", "calendars": [{}, { "icalUrl": "" }] }));
    let d = page(vec![element("widget_calendar", props())]);
    assert!(json!(private_parts(&d)).to_string().contains("2 Kalender"), "{:?}", private_parts(&d));

    // Beim Einlesen: Adressen im Heimnetz auch aus der Liste, und Fehlendes wird gemeldet.
    let home = frame();
    let mut p = props();
    p["calendars"][1]["icalUrl"] = json!("http://nas/kalender.ics");
    let id = home.1.create_design("Fremd", vec![element("widget_calendar", p)], Canvas::default(), now()).unwrap().id;
    for private in [true, false] {
        let (_, bytes) = build(&home.1, &id, private).unwrap();
        assert!(private || !contains(&bytes, "geheim") && !contains(&bytes, "nas/") && !contains(&bytes, "Bertine"));
        let b = frame();
        let file = write(&b, &bytes);
        assert_eq!(check(&b.1, &file, true).unwrap()["home"], if private { json!(["http://nas/kalender.ics"]) } else { json!([]) });
        let made = apply(&b.1, &file, true, false, now(), &mut Added::default()).unwrap();
        let design = b.1.design(made["id"].as_str().unwrap()).unwrap();
        assert!(!json!(design.elements).to_string().contains("nas/"));
        assert!(missing(&b.1, &design).contains(&"calendar"));
    }
}

#[test]
fn the_bin_calendar_stays_home() {
    let file = json!({ "layout": "list", "fromHour": 17, "pickups": [{ "day": "2027-01-04", "title": "Restmüll geheim-1" }] });
    let link = json!({ "icalUrl": "https://entsorger.example/geheim-2.ics" });
    assert_eq!(stripped("widget_pickups", file.clone()).unwrap(), json!({ "layout": "list", "fromHour": 17 }));
    assert_eq!(stripped("widget_pickups", link.clone()).unwrap(), json!({ "icalUrl": "" }));
    let d = page(vec![element("widget_pickups", file), element("widget_pickups", link)]);
    let said = json!(private_parts(&d)).to_string();
    assert!(said.contains("Müllabfuhr") && said.contains("Adresse deines Kalenders"), "{said}");

    let home = frame();
    let id = home.1.create_design("Tonnen", d.elements, Canvas::default(), now()).unwrap().id;
    let (_, bytes) = build(&home.1, &id, false).unwrap();
    assert!(!contains(&bytes, "geheim") && !contains(&bytes, "2027-01-04"));
    // Am anderen Rahmen steht dabei, dass der Kalender fehlt.
    let b = frame();
    let got = write(&b, &bytes);
    let made = apply(&b.1, &got, false, false, now(), &mut Added::default()).unwrap();
    assert!(made["missing"].to_string().contains("calendar"), "{made}");
    // Eine Adresse im Heimnetz wartet auf ein Ja.
    let id = home.1.create_design("Nas", vec![element("widget_pickups", json!({ "icalUrl": "http://nas/tonnen.ics" }))], Canvas::default(), now()).unwrap().id;
    let (_, bytes) = build(&home.1, &id, true).unwrap();
    assert_eq!(check(&b.1, &write(&b, &bytes), true).unwrap()["home"], json!(["http://nas/tonnen.ics"]));
}

#[test]
fn ordinary_text_stays_as_it_is() {
    let w = Words::default();
    for text in ["24.12./25.12. um 10:30/11:30", "Und/oder z.B. so.\nNeue  Zeile", "www.verein.example", "mail@verein.example", "1/2 Liter", "WLAN: frag uns", "WIFI: frag uns", "Mo./Di. frei", "-1°", "♥"] {
        assert_eq!(w.clean(text), text);
    }
    assert_eq!(w.clean("Mehr (https://verein.example/a?b=c) dort"), "Mehr (verein.example dort");
    assert_eq!(w.clean("Uhr: http://192.168.7.8/x\nEnde"), "Uhr: \nEnde");
}

#[test]
fn home_addresses_wait_for_a_yes() {
    for home in ["http://192.168.7.8/x", "http://nas/x", "https://nas.local", "webcal://fritz.box/a", "http://127.1/", "http://2130706433/", "http://[fe80::1]/", "http://a@10.0.0.1/", "http://0x7f.1/", "http://a%2eb/"] {
        assert!(is_home(home), "{home}");
    }
    for out in ["https://kalender.example/x", "webcal://kalender.example:443/x", "https://evil.box/"] {
        assert!(!is_home(out), "{out}");
    }
    let d = frame();
    let id = d.1.create_design("Fremd", vec![
        element("widget_custom", json!({ "url": "http://192.168.7.8/schalten" })),
        element("widget_news", json!({ "feedUrl": "https://zeitung.example/rss" })),
        element("widget_timer", json!({ "target": { "kind": "calendar", "icalUrl": "http://nas/kalender.ics" } })),
    ], Canvas::default(), now()).unwrap().id;
    let (_, bytes) = build(&d.1, &id, true).unwrap();
    let b = frame();
    let file = write(&b, &bytes);
    assert_eq!(check(&b.1, &file, true).unwrap()["home"], json!(["http://192.168.7.8/schalten", "http://nas/kalender.ics"]));
    let take = |home: bool| {
        let made = apply(&b.1, &file, true, home, now(), &mut Added::default()).unwrap();
        json!(b.1.design(made["id"].as_str().unwrap()).unwrap().elements).to_string()
    };
    let careful = take(false);
    assert!(!careful.contains("192.168") && !careful.contains("nas") && careful.contains("zeitung.example/rss"));
    assert!(take(true).contains("192.168.7.8/schalten"));
}

/// Namen für [`is_home`]; alle übrigen gibt es nicht.
pub(super) fn look_up(name: &str, _: Duration) -> Option<Vec<IpAddr>> {
    let ips: &[&str] = match name {
        "192.168.1.1.nip.example" => &["192.168.1.1"],
        "beides.example" => &["93.184.215.14", "10.0.0.7"],
        "sechs.example" => &["fd00::7"],
        "verpackt.example" => &["::ffff:192.168.1.1"],
        "kalender.example" => &["93.184.215.14", "2606:2800:21f::1"],
        "langsam.example" => return None,
        _ => &[],
    };
    Some(ips.iter().map(|ip| ip.parse().unwrap()).collect())
}

#[test]
fn names_that_lead_home_are_asked_about() {
    for home in ["http://192.168.1.1.nip.example/x", "https://beides.example", "http://sechs.example:81/", "http://verpackt.example/", "http://langsam.example/"] {
        assert!(is_home(home), "{home}");
    }
    assert!(!is_home("https://kalender.example/x") && !is_home("https://gibtsnicht.example/"));
    // Beim Säubern von Text wird nichts aufgelöst.
    assert_eq!(Words::default().clean("Mehr: https://beides.example/x"), "Mehr: beides.example");

    let d = frame();
    let design = |url: &str| Design { elements: vec![element("widget_news", json!({ "feedUrl": url }))], ..d.1.create_design("x", vec![], Canvas::default(), now()).unwrap() };
    assert_eq!(home_addresses(&mut design("http://192.168.1.1.nip.example/x"), false).len(), 1);
    assert!(home_addresses(&mut design("https://kalender.example/x"), false).is_empty());
}

#[test]
fn looking_up_names_has_a_limit() {
    let public = |_: &str, _: Duration| Some(vec![IpAddr::from([93, 184, 215, 14])]);
    let mut l = words::Lookups::new();
    assert!((0..200).all(|n| !l.leads_home(format!("n{n}.example"), public)));
    assert!(l.leads_home("zuviel.example".into(), public));
    assert!(!l.leads_home("n7.example".into(), |_, _| panic!("schon bekannt")));

    assert!(words::look_up("localhost", Duration::from_secs(3)).unwrap().into_iter().all(words::home_ip));
}

#[test]
fn home_and_internet_addresses() {
    for ip in ["0.0.0.0", "0.1.2.3", "10.1.2.3", "100.64.0.1", "100.127.255.255", "127.0.0.1", "169.254.1.1", "172.31.0.1", "192.168.0.1", "224.0.0.1", "255.255.255.255", "::", "::1", "::ffff:10.0.0.1", "64:ff9b::c0a8:101", "2002:c0a8:101::1", "fd00::1", "fe80::1", "ff02::1"] {
        assert!(words::home_ip(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["1.1.1.1", "100.63.255.255", "100.128.0.1", "172.32.0.1", "2003:e0::1", "::ffff:1.1.1.1", "64:ff9b::101:101", "2002:101:101::1"] {
        assert!(!words::home_ip(ip.parse().unwrap()), "{ip}");
    }
}

/// Die mitgelieferten Vorlagen enthalten nichts Privates. Das Filtern lässt
/// sie deshalb, wie sie sind; Ausnahmen stehen hier.
#[test]
fn builtin_templates_pass_unchanged() {
    fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.is_dir() {
                files(&p, out);
            } else if p.extension().is_some_and(|x| x == "json") && !p.ends_with("index.json") && !p.ends_with("index.en.json") {
                out.push(p);
            }
        }
    }
    let mut all = Vec::new();
    files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/templates"), &mut all);
    assert!(all.len() >= 177 && all.iter().any(|p| p.parent().is_some_and(|d| d.ends_with("paar"))), "{}", all.len());
    let mut asked = 0;
    for path in all {
        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut d = Design::new("p", "Vorlage");
        d.elements = serde_json::from_value(raw["elements"].clone()).unwrap();
        let mut before = d.elements.clone();
        strip_private(&mut d);
        for el in &mut before {
            // Leere WLAN-Angaben. Der Jahrestag ist ein persönlicher Tag, danach wird gefragt.
            el.properties.remove("wifi");
            el.extra.clear();
            if el.kind == "widget_timer" && el.properties.get("ask") == Some(&json!("Wann ist euer Jahrestag?")) {
                el.properties["target"].as_object_mut().unwrap().remove("date");
                if el.properties.get("label").is_some_and(|l| l != "Jahrestag") {
                    el.properties.remove("label");
                }
                asked += 1;
            }
            // Zähler: Startdatum und Text gehören der Person, die Felder bleiben zum Ausfüllen.
            if el.properties.get("target").is_some_and(|t| t["kind"] == "since") {
                el.properties["target"].as_object_mut().unwrap().remove("date");
                el.properties.remove("finishedText");
                for key in ["label", "milestoneText"] {
                    if let Some(v) = el.properties.get_mut(key) {
                        *v = json!("");
                    }
                }
            }
        }
        assert_eq!(json!(d.elements), json!(before), "{}", path.display());
    }
    assert!(asked <= 3, "{asked} Vorlagen verlieren einen Tag");
}

/// Jedes Paket aus `Cargo.lock` steht in der Sammeldatei der Lizenzen.
#[test]
fn licences_cover_every_package() {
    // Jedes Programm nennt genau, was in ihm steckt. Ziele wie in lizenzen.py.
    for (crate_, targets, file, rest) in [
        ("eink-app", ["arm-unknown-linux-musleabihf", "aarch64-unknown-linux-musl"], "assets/lizenzen.txt", &["Schriften auf dem Display"][..]),
        ("eink-zentrale", ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"], "../eink-zentrale/assets/portal/lizenzen.txt", &["SQLite"]),
    ] {
        // Der Server liegt in einem eigenen Projekt und fehlt hier vielleicht.
        if !std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/..")).join(crate_).is_dir() {
            assert_eq!(crate_, "eink-zentrale");
            continue;
        }
        let mut wanted = BTreeSet::new();
        for target in targets {
            let out = std::process::Command::new(env!("CARGO"))
                .args(["tree", "-p", crate_, "-e", "normal", "--target", target, "--prefix", "none", "--format", "{p}", "--locked"])
                .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            // Eigene Pakete zeigen ihren Ordner, `eink-app v2.0.0 (/…)`, fremde nur Name und Version.
            for line in String::from_utf8(out.stdout).unwrap().lines().filter(|l| !l.contains(" (/")) {
                let mut words = line.split(' ');
                wanted.insert(format!("{} {}", words.next().unwrap(), words.next().unwrap().trim_start_matches('v')));
            }
        }
        let texts = read_source(file);
        let list = texts.split_once("Programmteile:\n\n").unwrap().1.split_once("\n\n").unwrap().0;
        let listed: BTreeSet<String> = list.lines().filter(|l| !l.contains("SQLite")).map(|l| l.trim().split_once(':').unwrap().0.to_string()).collect();
        let differ: Vec<_> = wanted.symmetric_difference(&listed).collect();
        assert!(differ.is_empty(), "{file}: {differ:?} fehlt oder ist zu viel: python3 packaging/lizenzen.py");
        assert!(listed.len() > 100);
        for text in ["PolyForm Noncommercial License", "SIL OPEN FONT LICENSE", "Lucide", "musl", "Unicode"].iter().chain(rest) {
            assert!(texts.contains(text), "{file}: {text}");
        }
    }
    assert!(!read_source("assets/lizenzen.txt").contains("rusqlite"), "Der Rahmen nennt den Server");
}

#[test]
fn memories_travel_without_photos_and_spare_album() {
    let (a, id) = source();
    let mut d = a.1.design(&id).unwrap().as_ref().clone();
    d.elements[0].properties["source"]["album"] = json!("erinnerungen-ohne:album_geheim");
    let d = a.1.create_design("Rückblick", d.elements, d.canvas, now()).unwrap();
    let (_, bytes) = build(&a.1, &d.id, false).unwrap();
    assert!(!contains(&bytes, "album_geheim"));
    let b = frame();
    let file = write(&b, &bytes);
    let made = apply(&b.1, &file, false, false, now(), &mut Added::default()).unwrap();
    let design = b.1.design(made["id"].as_str().unwrap()).unwrap();
    assert_eq!(design.elements[0].properties["source"]["album"], "erinnerungen-ohne");
    assert!(b.1.photos().albums.is_empty());
}
