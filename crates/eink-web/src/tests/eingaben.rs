//! Eingaben gehen nicht verloren: zwei Geräte zugleich, wiederholte Anfragen.

use serde_json::{json, Value};

use super::support::*;

/// Beide Anfragen zugleich, so oft, dass sie sich sicher einmal überschneiden.
fn zugleich(s: &Server, runden: usize, eins: impl Fn(usize) -> (&'static str, String, Value) + Sync, zwei: impl Fn(usize) -> (&'static str, String, Value) + Sync, pruefen: impl Fn(usize)) {
    for n in 0..runden {
        let start = std::sync::Barrier::new(2);
        let tun = |(m, p, v): (&str, String, Value)| {
            start.wait();
            let r = s.call(m, &p, v);
            assert_eq!(r.status, 200, "{}", r.text());
        };
        std::thread::scope(|t| {
            t.spawn(|| tun(eins(n)));
            t.spawn(|| tun(zwei(n)));
        });
        pruefen(n);
    }
}

#[test]
fn two_phones_change_different_settings_at_once() {
    let s = Server::signed_in();
    zugleich(
        &s,
        150,
        |n| ("PATCH", "/api/prefs".into(), json!({ "people": [{ "name": format!("Oma {n}"), "day": "05-04" }] })),
        |n| ("PATCH", "/api/prefs".into(), json!({ "holiday_state": if n % 2 == 0 { "NI" } else { "BY" } })),
        |n| {
            let p = s.store.prefs();
            assert_eq!(p.people.unwrap()[0].name, format!("Oma {n}"), "Runde {n}");
            assert_eq!(p.holiday_state, if n % 2 == 0 { "NI" } else { "BY" }, "Runde {n}");
        },
    );
}

#[test]
fn two_phones_change_the_same_photo_at_once() {
    let s = Server::signed_in();
    let pfad = "/api/photos/beispiel-1.jpg";
    zugleich(
        &s,
        150,
        |n| ("PATCH", pfad.into(), json!({ "caption": format!("Am See {n}") })),
        |n| ("PATCH", pfad.into(), json!({ "rotate": if n % 2 == 0 { 90 } else { 180 } })),
        |n| {
            let e = s.store.photos().photos["beispiel-1.jpg"].clone();
            assert_eq!((e.caption, e.rotate), (format!("Am See {n}"), if n % 2 == 0 { 90 } else { 180 }), "Runde {n}");
        },
    );
}

/// Fehler 1 ohne Oberfläche: eigene Texte und ein eigenes Foto statt der
/// Beispiele einer Vorlage, dann ansehen und zeigen.
#[test]
fn a_new_page_keeps_its_own_texts_and_photos() {
    let s = Server::signed_in();
    let foto = s.send(s.authed("POST", "/api/photos").form(&[("file", "Eigenes.png", &png(900, 600, 2))])).json()["filename"].clone();
    let seite = json!({ "name": "Unser Garten", "canvas": { "width": 800, "height": 480, "background": "#FFFFFF" }, "elements": [
        { "id": "a", "type": "image", "x": 0, "y": 0, "width": 800, "height": 400, "zIndex": 1, "properties": { "image": foto, "resizeMode": "cover" } },
        { "id": "b", "type": "text", "x": 0, "y": 400, "width": 800, "height": 80, "zIndex": 2, "properties": { "text": "Sommer bei uns", "slot": "titel", "ask": "Was steht darunter?" } }] });
    let neu = s.call("POST", "/api/designs", seite.clone()).json();
    let da = s.get(&format!("/api/designs/{}", neu["id"].as_str().unwrap())).json();
    for v in [&neu, &da] {
        assert_eq!(v["name"], seite["name"]);
        for n in 0..2 {
            assert_eq!(v["elements"][n]["properties"], seite["elements"][n]["properties"]);
        }
    }
    assert_eq!(s.call("POST", "/api/show_now", json!({ "show": { "type": "design", "id": neu["id"] }, "until": null })).status, 200);
    assert_eq!(s.get(&format!("/api/designs/{}", neu["id"].as_str().unwrap())).json(), da);
}

/// Die Seite ist da, nur der Ordner klappt nicht: Ein Fehler hieße, sie sei
/// nicht entstanden, und beim nächsten Versuch gäbe es sie zweimal.
#[test]
fn a_page_without_its_folder_is_still_made_once() {
    let s = Server::signed_in();
    std::fs::remove_file(s.dir.join("pages.json")).unwrap();
    std::fs::create_dir(s.dir.join("pages.json")).unwrap();
    let vorher = s.store.designs().len();
    let r = s.call("POST", "/api/designs", json!({ "name": "Neu", "folder": "f-alt" }));
    assert_eq!((r.status, s.store.designs().len()), (200, vorher + 1), "{}", r.text());
    assert_eq!(s.call("POST", "/api/designs/d-advent/duplicate", json!({})).status, 200);
}

/// Eine abgelehnte Änderung legt keine Datei mit Vorgaben an. Im Gleichlauf
/// sähe sie aus wie eine eigene Wahl und verdrängte die des anderen Rahmens.
#[test]
fn a_refused_change_writes_nothing() {
    let s = Server::signed_in();
    let da = |f: &str| s.dir.join(f).exists();
    assert!(!da("eink.json"));
    assert_eq!(s.call("PATCH", "/api/prefs", json!({ "timezone": "Mond/Krater" })).status, 400);
    assert!(!da("eink.json"));
    let vorher = s.store.photos();
    assert_eq!(s.call("PATCH", "/api/photos/beispiel-1.jpg", json!({ "caption": "weg", "rotate": 45 })).status, 400);
    assert_eq!(s.store.photos(), vorher);
}

/// Zwei Handys haben dieselbe Seite offen: Das zweite erfährt davon, statt das
/// erste still zu überschreiben.
#[test]
fn an_outdated_page_is_refused_only_if_it_says_where_it_came_from() {
    let s = Server::signed_in();
    let text = |t: &str| json!([{ "id": "b", "type": "text", "x": 0, "y": 0, "width": 80, "height": 80, "properties": { "text": t } }]);
    let da = s.call("POST", "/api/designs", json!({ "name": "Flur", "elements": text("alt") })).json();
    let weg = format!("/api/designs/{}", da["id"].as_str().unwrap());
    let put = |t: &str, base: &Value| {
        s.clock.advance(std::time::Duration::from_secs(5));
        s.call("PUT", &weg, json!({ "name": "Flur", "elements": text(t), "base": base }))
    };
    let eins = put("eins", &da["updated_at"]);
    assert_eq!(eins.status, 200, "{}", eins.text());
    let zwei = put("zwei", &da["updated_at"]);
    assert_eq!((zwei.status, zwei.json()["code"].as_str()), (409, Some("seite_geaendert")));
    assert_eq!(zwei.json()["updated_at"], eins.json()["updated_at"]);
    assert_eq!(s.get(&weg).json(), eins.json());
    // Dieselbe Änderung noch einmal: Nur die Antwort war verloren.
    assert_eq!(put("eins", &da["updated_at"]).json(), eins.json());
    assert_eq!(put("zwei", &eins.json()["updated_at"]).status, 200);
    // Alte Oberflächen sagen nichts dazu.
    assert_eq!(put("drei", &Value::Null).status, 200);
    assert_eq!(s.get(&weg).json()["elements"][0]["properties"]["text"], "drei");
}

#[test]
fn of_two_phones_at_once_exactly_one_is_refused() {
    let s = Server::signed_in();
    let id = s.call("POST", "/api/designs", json!({ "name": "Flur" })).json()["id"].as_str().unwrap().to_string();
    let weg = format!("/api/designs/{id}");
    for n in 0..60 {
        s.clock.advance(std::time::Duration::from_secs(5));
        let base = s.get(&weg).json()["updated_at"].clone();
        s.clock.advance(std::time::Duration::from_secs(5));
        let start = std::sync::Barrier::new(2);
        let tun = |wer: &str| {
            start.wait();
            s.call("PUT", &weg, json!({ "name": format!("{wer} {n}"), "base": base })).status
        };
        let mut r = std::thread::scope(|t| {
            let (a, b) = (t.spawn(|| tun("Anna")), t.spawn(|| tun("Ben")));
            [a.join().unwrap(), b.join().unwrap()]
        });
        r.sort();
        assert_eq!(r, [200, 409], "Runde {n}");
    }
}
