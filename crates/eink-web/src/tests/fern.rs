//! Ändern von unterwegs, je Weg und Rolle über den echten Router.

use eink_tunnel::routen::{Recht, ROUTEN};
use serde_json::{json, Value};

use super::away::{away, get, with_guests};
use super::support::*;
use crate::gaeste::Rolle;
use eink_tunnel::stand::Art;

fn tut(s: &Server, t: &str, m: &str, p: &str, v: Value) -> Response {
    away(s, Request::new(m, p).header("X-Eink-Sitzung", t).json(&v))
}

/// Ein Rahmen mit Besitzer, Mitglied und Gast.
fn drei() -> (Server, Vec<String>) {
    let (mut s, t) = with_guests(Setup::default(), &[(1, Art::Neu), (2, Art::Dazu), (3, Art::Dazu)]);
    let r = away(&s, Request::new("POST", "/leitung/rolle").json(&json!({ "person": "03".repeat(16), "rolle": Rolle::Gast })));
    assert_eq!(r.status, 200);
    s.sign_in();
    (s, t)
}

const GEHEIM: &str = "https://kalender.example/geheim-1.ics";

fn seite(s: &Server) -> (String, Value) {
    let r = s.call("POST", "/api/designs", json!({ "name": "Flur", "elements": [
        { "id": "k", "type": "widget_calendar", "x": 0, "y": 0, "width": 200, "height": 100, "properties": { "icalUrl": GEHEIM, "maxEvents": 3 } },
        { "id": "w", "type": "widget_weather", "x": 0, "y": 200, "width": 200, "height": 100, "properties": { "latitude": 52.123456, "longitude": 9.654321 } }] })).json();
    (r["id"].as_str().unwrap().to_string(), r)
}

fn wlan(s: &Server) -> String {
    let r = s.call("POST", "/api/designs", json!({ "name": "Gäste", "elements": [
        { "id": "q", "type": "widget_qr", "x": 0, "y": 0, "width": 200, "height": 200, "properties": { "content": "WIFI:S:Heim;P:geheim-9;;" } }] })).json();
    r["id"].as_str().unwrap().to_string()
}

#[test]
fn roles_hold_on_every_way() {
    let (s, t) = drei();
    for r in ROUTEN.iter().filter(|r| r.recht != Recht::Ansehen) {
        let p = r.pfad.replace("{id}", "x1").replace("{f}", "x1.png").replace("{ts}", "2027-01-01T00-00-00").replace("{type}", "widget_clock");
        let g = tut(&s, &t[2], r.methode, &p, json!({}));
        assert_eq!((g.status, g.json()["code"].as_str()), (403, Some("nur_ansehen")), "Gast {} {p}", r.methode);
        if r.recht == Recht::Besitzer {
            let m = tut(&s, &t[1], r.methode, &p, json!({}));
            assert_eq!((m.status, m.json()["code"].as_str()), (403, Some("nur_besitzer")), "Mitglied {} {p}", r.methode);
        }
    }
}

#[test]
fn saving_from_away_loses_nothing_and_shows_nothing() {
    let (s, t) = drei();
    let (id, vorher) = seite(&s);
    let weg = format!("/api/designs/{id}");
    let mut fern = get(&s, &t[1], &weg).json();
    let text = fern.to_string();
    assert!(!text.contains("geheim-") && !text.contains("52.12") && text.contains("eink-marke-"), "{text}");
    fern["elements"][0]["properties"]["maxEvents"] = json!(5);
    let r = tut(&s, &t[1], "PUT", &weg, json!({ "elements": fern["elements"] }));
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(!r.text().contains("geheim-"));
    let jetzt = s.get(&weg).json();
    assert_eq!(jetzt["elements"][0]["properties"]["icalUrl"], GEHEIM);
    assert_eq!(jetzt["elements"][0]["properties"]["maxEvents"], 5);
    assert_eq!(jetzt["elements"][1]["properties"], vorher["elements"][1]["properties"]);
    // Der Ausgangsstand kommt auch über den Server an.
    s.clock.advance(std::time::Duration::from_secs(5));
    assert_eq!(tut(&s, &t[1], "PUT", &weg, json!({ "name": "Diele", "base": jetzt["updated_at"] })).status, 200);
    let r = tut(&s, &t[1], "PUT", &weg, json!({ "name": "Flur", "base": jetzt["updated_at"] }));
    assert_eq!((r.status, r.json()["code"].as_str()), (409, Some("seite_geaendert")));
    let jetzt = s.get(&weg).json();
    assert_eq!(jetzt["name"], "Diele");
    // Vorschau mit Marken, und eine Marke an fremder Stelle.
    let mut inline = jetzt.clone();
    inline["elements"] = fern["elements"].clone();
    let r = tut(&s, &t[1], "POST", "/api/render", json!({ "client_id": "a", "page": { "inline": inline } }));
    assert_eq!(r.status, 200, "{}", r.text());
    fern["elements"][0]["id"] = json!("fremd");
    let r = tut(&s, &t[1], "PUT", &weg, json!({ "elements": fern["elements"] }));
    assert_eq!((r.status, r.json()["code"].as_str()), (409, Some("marke_unbekannt")));
    fern["elements"][0]["properties"]["icalUrl"] = json!("http://192.168.7.1/x.ics");
    let r = tut(&s, &t[1], "PUT", &weg, json!({ "elements": [fern["elements"][0]] }));
    assert_eq!((r.status, r.json()["code"].as_str()), (422, Some("nur_oeffentlich")));
}

#[test]
fn a_page_with_the_wifi_code_stays_whole_and_unseen() {
    let (s, t) = drei();
    let id = wlan(&s);
    let weg = format!("/api/designs/{id}");
    let (offen, _) = seite(&s);
    let zu = |p: &str, k: &str| {
        let v = get(&s, &t[1], p).json();
        let liste = v["designs"].as_array().or(v.as_array()).unwrap().clone();
        liste.iter().find(|d| d["id"] == k).unwrap()["nur_zuhause"] == true
    };
    assert!(zu("/api/designs", &id) && !zu("/api/designs", &offen));
    let papier = wlan(&s);
    s.call("DELETE", &format!("/api/designs/{papier}"), json!({}));
    s.call("DELETE", &format!("/api/designs/{offen}"), json!({}));
    assert!(zu("/api/gone-designs", &papier) && !zu("/api/gone-designs", &offen));
    let r = get(&s, &t[0], &weg);
    assert!(!r.text().contains("geheim-9") && r.json()["nur_zuhause"] == true, "{}", r.text());
    assert_eq!(tut(&s, &t[0], "PUT", &weg, json!({ "elements": [] })).status, 403);
    assert!(s.get(&weg).text().contains("geheim-9"));
    let platz = crate::auth::base64(&crate::zuhause::bild().unwrap());
    let r = tut(&s, &t[0], "POST", "/api/render", json!({ "client_id": "a", "page": { "design": id } })).json();
    assert!(r["png"] == platz.as_str() && r["nur_zuhause"] == true);
    for p in [format!("{weg}/duplicate"), "/api/templates".into()] {
        let r = tut(&s, &t[0], "POST", &p, json!({ "name": "x", "elements": s.get(&weg).json()["elements"] }));
        assert!(!r.text().contains("geheim-9"), "{p}");
    }
}

#[test]
fn settings_keep_what_only_home_may_change() {
    let (s, t) = drei();
    let r = s.call("PATCH", "/api/prefs", json!({ "place": { "name": "Musterdorf", "lat": 52.123456, "lon": 9.654321 }, "people": [{ "name": "geheim-oma", "day": "05-04" }] }));
    assert_eq!(r.status, 200, "{}", r.text());
    let (m, g) = (get(&s, &t[1], "/api/prefs").text(), get(&s, &t[2], "/api/prefs").text());
    assert!(!m.contains("52.12") && m.contains("Musterdorf") && m.contains("geheim-oma"), "{m}");
    assert!(!g.contains("geheim-oma") && !g.contains("Musterdorf"), "{g}");
    let r = tut(&s, &t[1], "PATCH", "/api/prefs", json!({ "place": { "name": "Musterdorf" }, "clock_quiet": true }));
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(!r.text().contains("52.12"));
    assert_eq!(s.get("/api/prefs").json()["place"]["lat"], 52.123456);
    for k in ["panel_type", "panel_mode", "rotate180", "gray_levels", "fast_wifi", "auto_update", "update_channel", "usage_reports", "usage_notice_seen", "extra"] {
        assert_eq!(tut(&s, &t[0], "PATCH", "/api/prefs", json!({ k: null })).status, 403, "{k}");
    }
    assert_eq!(tut(&s, &t[0], "POST", "/update_settings", json!({ "display_type": "x" })).status, 403);
}

/// Alles, was offen ist, nach eingepflanzten Werten absuchen, auch mit echten Kennungen.
#[test]
fn no_open_answer_carries_a_planted_secret() {
    let (s, t) = drei();
    let (id, _) = seite(&s);
    let _ = wlan(&s);
    let v = s.call("POST", "/api/templates", json!({ "name": "V", "elements": s.get(&format!("/api/designs/{id}")).json()["elements"] })).json();
    s.call("PUT", &format!("/api/designs/{id}"), json!({ "elements": [] }));
    let ts = s.get(&format!("/api/designs/{id}/history")).json()[0]["timestamp"].as_str().unwrap().to_string();
    for wer in &t {
        for r in ROUTEN.iter().filter(|r| r.methode == "GET") {
            let k = if r.pfad.contains("templates") { v["id"].as_str().unwrap_or("x") } else { &id };
            let p = r.pfad.replace("{id}", k).replace("{ts}", &ts).replace("{f}", "x1.png").replace("{type}", "widget_clock");
            let text = get(&s, wer, &p).text();
            assert!(!["geheim-", "52.12", "9.65"].iter().any(|w| text.contains(w)), "{p}: {text}");
        }
    }
}

#[test]
fn size_and_pace_are_limited() {
    let (s, t) = drei();
    let r = tut(&s, &t[1], "POST", "/api/widget_content", json!({ "type": "widget_clock", "properties": { "x": "a".repeat(70_000) } }));
    assert_eq!(r.status, 413);
    let n = (0..60).filter(|_| tut(&s, &t[1], "POST", "/api/widget_content", json!({ "type": "widget_clock", "properties": {} })).status == 200).count();
    assert_eq!(n, 39);
}

/// Entscheidung 89: Der Server darf Rechte senken, aber nicht vergeben.
#[test]
fn more_rights_wait_for_a_yes_at_home() {
    let (s, t) = drei();
    let wer = "03".repeat(16);
    let sagt = |r: &str| assert_eq!(away(&s, Request::new("POST", "/leitung/rolle").json(&json!({ "person": wer, "rolle": r }))).status, 200);
    let zeile = || s.get("/api/zentrale").json()["personen"].as_array().unwrap().iter().find(|p| p["person"] == wer.as_str()).unwrap().clone();
    let darf = || tut(&s, &t[2], "POST", "/api/page-folders", json!({ "name": "x" })).status != 403;
    let antwort = |r: &str, ja: bool| s.call("POST", &format!("/api/zentrale/personen/{wer}/rolle"), json!({ "rolle": r, "ja": ja })).status;
    // Ab zwei Rahmen im Haushalt führt „Person hinzufügen“ zur Einladung. Ein Server vor rc.5 sagt nichts dazu.
    let einladung = || s.get("/api/zentrale").json()["nur_einladung"].clone();
    for ja in [true, false] {
        assert_eq!(away(&s, Request::new("POST", "/leitung/rolle").json(&json!({ "person": wer, "rolle": "gast", "nur_einladung": ja }))).status, 200);
        assert_eq!(einladung(), ja);
    }
    sagt("mitglied");
    assert!(!darf() && zeile()["rolle"] == "gast" && zeile()["wunsch"] == "mitglied");
    // Was inzwischen anders lautet, gilt nicht; und von unterwegs sagt niemand Ja.
    assert_eq!(antwort("besitzer", true), 410);
    assert_eq!(tut(&s, &t[0], "POST", &format!("/api/zentrale/personen/{wer}/rolle"), json!({ "rolle": "mitglied", "ja": true })).status, 403);
    // Nach einem Nein fragt dieselbe Meldung nicht noch einmal.
    assert_eq!(antwort("mitglied", false), 200);
    sagt("mitglied");
    assert!(!darf() && zeile()["wunsch"].is_null());
    sagt("gast");
    sagt("mitglied");
    assert_eq!(antwort("mitglied", true), 200);
    assert!(darf() && zeile()["wunsch"].is_null());
    sagt("besitzer");
    assert_eq!(tut(&s, &t[2], "POST", "/api/device/update/check", json!({})).status, 403);
    sagt("gast");
    assert!(!darf() && zeile()["wunsch"].is_null(), "Senken gilt sofort");
}

/// Die Miniatur der Engine ist hier immer die alte mit dem Code.
#[test]
fn an_old_thumbnail_of_a_page_that_had_the_code_stays_at_home() {
    let (s, t) = drei();
    let (id, _) = seite(&s);
    let q = wlan(&s);
    let datei = s.dir.join("alt.png");
    std::fs::write(&datei, crate::auth::base64(b"geheim-9")).unwrap();
    for p in [&id, &q] { s.engine.set_thumb(&format!("design:{p}"), "alt-1", datei.clone()); }
    let bild = |p: &str| get(&s, &t[2], &format!("/api/thumbs/image?page=design:{p}&v=alt-1")).body == std::fs::read(&datei).unwrap();
    assert!(bild(&id) && !bild(&q));
    assert_eq!(s.call("PUT", &format!("/api/designs/{q}"), json!({ "elements": [] })).status, 200);
    assert!(!bild(&q));
    let liste = get(&s, &t[2], "/api/thumbs").json();
    assert!(liste["items"][format!("design:{q}")]["v"] != "alt-1" && liste["items"][format!("design:{id}")]["v"] == "alt-1", "{liste}");
    let ts = s.get(&format!("/api/designs/{q}/history")).json()[0]["timestamp"].as_str().unwrap().to_string();
    let r = get(&s, &t[0], &format!("/api/designs/{q}/history/{ts}"));
    assert!(r.status == 200 && !r.text().contains("geheim-9") && !r.text().contains("WIFI:"), "{}", r.text());
}

/// Netz und Home Assistant auf jedem Weg, auch ändernd und in Fehlern.
#[test]
fn no_way_carries_wifi_or_home_assistant() {
    let (s, t) = drei();
    let wert = json!({ "ssid": "geheim-netz", "password": "geheim-pass", "base_url": "http://geheim-ha.local:8123", "token": "geheim-token" });
    s.store.set_hass(&eink_core::HassConfig { base_url: "http://geheim-ha.local:8123".into(), token: "geheim-token".into() }).unwrap();
    let (id, _) = seite(&s);
    let q = wlan(&s);
    let haus = s.call("POST", "/api/designs", json!({ "name": "Haus", "elements": [{ "id": "h", "type": "widget_hass", "x": 0, "y": 0, "width": 200, "height": 100, "properties": { "entityId": "sensor.geheim-tuer" } }] })).json()["id"].as_str().unwrap().to_string();
    assert!(get(&s, &t[0], &format!("/api/designs/{haus}")).text().contains("eink-marke-"));
    let mut wege = 0;
    for r in ROUTEN.iter() {
        for (k, wer) in [(&haus, &t[0]), (&id, &t[0]), (&q, &t[0]), (&id, &t[2])] {
            let p = r.pfad.replace("{id}", k).replace("{ts}", "2027-01-01T00-00-00").replace("{f}", "x1.png").replace("{type}", "widget_hass");
            // Nur der Neustart ist hier ohne Aussage.
            for inhalt in [json!({}), wert.clone(), json!({ "elements": 7, "place": { "name": "geheim-ort" } })] {
                s.clock.advance(std::time::Duration::from_secs(3600));
                let a = if r.methode == "GET" { get(&s, wer, &p) } else { tut(&s, wer, r.methode, &p, inhalt) };
                let text = String::from_utf8_lossy(&a.body).into_owned();
                assert!(!text.contains("geheim-") && !text.contains("/var/") && !text.contains(&*s.dir.to_string_lossy()), "{} {p}: {text}", r.methode);
                if a.status >= 400 {
                    let j = a.json();
                    assert_eq!(j["message"], eink_tunnel::fehler::satz_vom_rahmen(j["code"].as_str().unwrap()).de, "{} {p}", r.methode);
                }
                wege += 1;
            }
        }
    }
    assert_eq!(wege, ROUTEN.len() * 12);
}

/// Aktualisieren wechselt das Bild und zählt darum wie „Jetzt zeigen“. Müllkalender und Uhr gehen, Gäste nicht.
#[test]
fn refreshing_from_away_is_limited_and_uploads_arrive() {
    let (s, t) = drei();
    let n = (0..60).filter(|_| tut(&s, &t[1], "POST", "/api/trigger_refresh", json!({})).status == 200).count();
    assert_eq!(n, crate::away::JETZT_JE_STUNDE);
    let teil = |name: &str, inhalt: &[u8]| {
        let mut b = format!("--r\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n").into_bytes();
        b.extend(inhalt);
        b.extend(b"\r\n--r--\r\n");
        b
    };
    let schicken = |wer: &str, p: &str, b: Vec<u8>| {
        let mut q = Request::new("POST", p).header("X-Eink-Sitzung", wer).header("Content-Type", "multipart/form-data; boundary=r");
        q.body = b;
        away(&s, q)
    };
    let bild = crate::zuhause::bild().unwrap();
    let r = schicken(&t[1], "/api/media/images/upload", teil("flur.png", &bild));
    assert!([200, 201].contains(&r.status), "{}", r.text());
    assert_eq!(schicken(&t[1], "/api/media/images/upload", teil("flur.html", b"<script>")).status, 400);
    for p in ["/api/media/images/upload", "/api/pickups"] {
        assert_eq!(schicken(&t[2], p, teil("flur.png", &bild)).status, 403, "{p}");
    }
    assert_eq!(tut(&s, &t[2], "POST", "/api/clock/seconds", json!({})).status, 403);
}

/// Live malen: Besitzer und Mitglieder, Gäste nicht. Unsinn kommt nie bis zur Engine (die hier 503 sagt).
#[test]
fn painting_from_away_is_for_members_and_checked() {
    let (s, t) = drei();
    let strich = |p: Value, d: u32, f: u32| json!({ "was": "schritte", "sitzung": "a", "nr": 1, "schritte": [{ "t": "s", "neu": true, "f": f, "d": d, "p": p }] });
    for wer in [&t[0], &t[1]] {
        assert_eq!(tut(&s, wer, "POST", "/api/malen", strich(json!([1, 2]), 8, 0)).status, 503);
    }
    assert_eq!(tut(&s, &t[2], "POST", "/api/malen", strich(json!([1, 2]), 8, 0)).status, 403);
    assert_eq!(away(&s, Request::new("GET", "/api/malen").header("X-Eink-Sitzung", &t[2])).status, 403);
    let viele = json!({ "was": "schritte", "sitzung": "a", "nr": 1, "schritte": vec![json!({ "t": "l" }); 65] });
    for b in [
        strich(json!([1]), 8, 0), strich(json!([1, 2]), 0, 0), strich(json!([1, 2]), 61, 0), strich(json!([1, 2]), 8, 6),
        strich(json!([99999, 2]), 8, 0), strich(json!(["a", 2]), 8, 0), strich(json!(null), 8, 0), strich(json!(vec![1; 2002]), 8, 0),
        viele, json!({ "was": "loeschen" }), json!([]), json!({ "was": "schritte", "sitzung": "a", "nr": -1, "schritte": [] }),
    ] {
        let r = tut(&s, &t[1], "POST", "/api/malen", b);
        assert!([400, 422].contains(&r.status), "{} {}", r.status, r.text());
    }
    assert_eq!(tut(&s, &t[1], "POST", "/api/malen", json!({ "was": "laden", "sitzung": "x".repeat(40_000) })).status, 413);
    // Die Bremse: 120 Nachrichten je Minute, dann ist kurz Pause.
    let n = (0..200).filter(|_| tut(&s, &t[0], "POST", "/api/malen", strich(json!([1, 2]), 8, 0)).status == 503).count();
    assert_eq!(n, 119);
}

fn texte(n: usize) -> Vec<Value> {
    (0..n).map(|i| json!({ "id": format!("t{i}"), "type": "text", "x": 0, "y": 0, "width": 50, "height": 20, "properties": { "text": "Hallo" } })).collect()
}

/// Fund 1 und 2: Was den Zeichner aufhält, kommt von unterwegs nicht herein, auf keinem Weg.
#[test]
fn a_page_from_away_has_an_upper_limit() {
    let (s, t) = drei();
    let (id, vorher) = seite(&s);
    let stunde = || s.clock.advance(std::time::Duration::from_secs(3600));
    let mit = |k: &str, v: Value| { let mut e = texte(1); e[0]["properties"][k] = v; e };
    let lage = |k: &str, v: Value| { let mut e = texte(1); e[0][k] = v; e };
    let gut = [
        texte(400), mit("text", json!("a".repeat(4096))), mit("fontSize", json!(1000)), mit("fontSize", json!("48")), lage("width", json!(10_000)), lage("x", json!(-500)),
        mit("calendars", json!(vec![json!({ "mark": "a" }); 5])),
    ];
    let boese = [
        texte(401), mit("text", json!("a".repeat(4097))), mit("neu", json!([{ "tief": "a".repeat(4097) }])), mit(&"k".repeat(4097), json!(1)),
        mit("fontSize", json!(1001)), mit("fontSize", json!("99999")), mit("minFontSize", json!(1e9)), mit("strokeWidth", json!(" 5000 ")), mit("rx", json!("1e9")), mit("ry", json!(-1e9)),
        lage("width", json!(10_001)), lage("height", json!(1e300)), lage("x", json!(-1e6)), lage("y", json!(1e6)), lage("rotation", json!(1e6)), mit("calendars", json!(vec![json!({ "mark": "a" }); 6])),
    ];
    let wege = |e: &[Value], c: Value| {
        stunde();
        let inline = json!({ "id": id, "name": "x", "version": 2, "canvas": c, "elements": e });
        [
            tut(&s, &t[1], "PUT", &format!("/api/designs/{id}"), json!({ "elements": e, "canvas": c })),
            tut(&s, &t[1], "POST", "/api/designs", json!({ "name": "x", "elements": e, "canvas": c })),
            tut(&s, &t[1], "POST", "/api/render", json!({ "client_id": "a", "page": { "inline": inline } })),
        ].map(|r| (r.status, r.json()["code"].as_str().unwrap_or_default().to_string()))
    };
    let flaeche = json!({ "width": 800, "height": 480 });
    let voll = (413, "seite_zu_voll".to_string());
    for (i, e) in boese.iter().enumerate() {
        for (weg, r) in wege(e, flaeche.clone()).iter().enumerate() { assert_eq!(*r, voll, "böse {i}, Weg {weg}"); }
        let r = tut(&s, &t[1], "POST", "/api/templates", json!({ "name": "x", "elements": e }));
        assert_eq!(r.status, 413, "Vorlage {i}");
    }
    // Eine winzige Fläche vergrößert alles auf ihr.
    for c in [json!({ "width": 1, "height": 1 }), json!({ "width": 800, "height": 99 }), json!({ "width": 20_000, "height": 480 })] {
        for r in wege(&texte(1), c.clone()) { assert_eq!(r, voll, "{c}"); }
    }
    assert_eq!(s.get(&format!("/api/designs/{id}")).json()["elements"], vorher["elements"], "nichts davon ist gespeichert");
    for (i, e) in gut.iter().enumerate() {
        for r in wege(e, flaeche.clone()) { assert_eq!(r.0, 200, "gut {i}: {}", r.1); }
    }
    let r = tut(&s, &t[1], "POST", "/api/widget_content", json!({ "type": "widget_clock", "properties": { "customTemplate": "a".repeat(5000) } }));
    assert_eq!(r.json()["code"], "seite_zu_voll");
}

/// Fund 2: Neue doppelte Kennungen gehen nicht, alte von zu Hause bleiben speicherbar.
#[test]
fn doubled_ids_are_refused_unless_they_were_there() {
    let (s, t) = drei();
    let (id, _) = seite(&s);
    let doppelt = |n: usize| { let mut e = texte(n); e.iter_mut().for_each(|e| e["id"] = json!("d")); e };
    let r = tut(&s, &t[1], "PUT", &format!("/api/designs/{id}"), json!({ "elements": doppelt(2) }));
    assert_eq!((r.status, r.json()["code"].as_str()), (422, Some("element_doppelt")));
    assert_eq!(tut(&s, &t[1], "POST", "/api/designs", json!({ "name": "x", "elements": doppelt(2) })).status, 422);
    let alt = s.call("POST", "/api/designs", json!({ "name": "Alt", "elements": doppelt(3) })).json()["id"].as_str().unwrap().to_string();
    let wie = |n| tut(&s, &t[1], "PUT", &format!("/api/designs/{alt}"), json!({ "elements": doppelt(n) })).status;
    assert_eq!((wie(4), wie(3), wie(2), wie(3)), (422, 200, 200, 422));
}

/// Fund 2: 400 Elemente mit falschen Marken und vielen Fassungen bleiben schnell.
#[test]
fn saving_many_elements_stays_quick() {
    let (s, t) = drei();
    let viele: Vec<Value> = (0..400).map(|i| json!({ "id": format!("k{i}"), "type": "widget_calendar", "x": 0, "y": 0, "width": 9, "height": 9, "properties": { "icalUrl": format!("https://a.example/{i}") } })).collect();
    let id = s.call("POST", "/api/designs", json!({ "name": "Viele", "elements": viele })).json()["id"].as_str().unwrap().to_string();
    let weg = format!("/api/designs/{id}");
    for n in 0..30 { s.call("PUT", &weg, json!({ "elements": viele[n..] })); }
    let mut fern = get(&s, &t[1], &weg).json()["elements"].clone();
    let start = std::time::Instant::now();
    assert_eq!(tut(&s, &t[1], "PUT", &weg, json!({ "elements": fern })).status, 200);
    for e in fern.as_array_mut().unwrap() { e["properties"]["icalUrl"] = json!(format!("eink-marke-{}", "0".repeat(72))); }
    assert_eq!(tut(&s, &t[1], "PUT", &weg, json!({ "elements": fern })).status, 409);
    assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
}

/// Zu Hause gelten die Grenzen nicht, und unterwegs geht an so einer Seite nichts verloren.
#[test]
fn a_big_page_from_home_stays_fully_usable_at_home() {
    let (s, t) = drei();
    let mut e = texte(600);
    e[..3].iter_mut().for_each(|e| e["id"] = json!("d"));
    e[5]["properties"]["text"] = json!("lang ".repeat(4000));
    e[6]["properties"]["fontSize"] = json!(3000);
    e[7]["type"] = json!("widget_calendar");
    e[7]["properties"] = json!({ "icalUrl": GEHEIM, "calendars": vec![json!({ "icalUrl": GEHEIM, "name": "x" }); 9] });
    let v = s.call("POST", "/api/designs", json!({ "name": "Groß", "elements": e, "canvas": { "width": 50, "height": 30 } }));
    assert_eq!(v.status, 200, "{}", v.text());
    let id = v.json()["id"].as_str().unwrap().to_string();
    let weg = format!("/api/designs/{id}");
    e[8]["x"] = json!(9);
    let hier = |m: &str, p: &str, v: Value| { let r = s.call(m, p, v); assert_eq!(r.status, 200, "{m} {p}: {}", r.text()); r.json() };
    let da = hier("PUT", &weg, json!({ "elements": e }));
    assert_eq!(da["elements"].as_array().unwrap().len(), 600);
    hier("POST", "/api/render", json!({ "client_id": "a", "page": { "inline": da } }));
    hier("POST", &format!("{weg}/duplicate"), json!({}));
    hier("POST", "/api/templates", json!({ "name": "V", "elements": e[..100] }));
    // Unterwegs: ansehen, kopieren und umbenennen gehen, Speichern sagt Nein und ändert nichts.
    let fern = get(&s, &t[1], &weg).json();
    assert_eq!(fern["elements"].as_array().unwrap().len(), 600);
    let r = tut(&s, &t[1], "PUT", &weg, json!({ "elements": fern["elements"] }));
    assert_eq!((r.status, r.json()["code"].as_str()), (413, Some("seite_zu_voll")));
    assert_eq!(tut(&s, &t[1], "PUT", &weg, json!({ "name": "Neu", "canvas": fern["canvas"] })).status, 200);
    assert_eq!(s.get(&weg).json()["elements"], da["elements"]);
}

/// Fund 3 über den ganzen Weg: Die Marken der einen Person nützen der anderen nichts.
#[test]
fn marks_belong_to_the_person_who_got_them() {
    let (s, t) = drei();
    let (id, _) = seite(&s);
    let weg = format!("/api/designs/{id}");
    let (a, b) = (get(&s, &t[0], &weg).json()["elements"].clone(), get(&s, &t[1], &weg).json()["elements"].clone());
    assert_ne!(a[0]["properties"]["icalUrl"], b[0]["properties"]["icalUrl"]);
    let r = tut(&s, &t[1], "PUT", &weg, json!({ "elements": a }));
    assert_eq!((r.status, r.json()["code"].as_str()), (409, Some("marke_unbekannt")));
    assert_eq!(tut(&s, &t[1], "PUT", &weg, json!({ "elements": b })).status, 200);
    assert_eq!(tut(&s, &t[0], "PUT", &weg, json!({ "elements": a })).status, 200, "auch nachdem jemand anders gespeichert hat");
    assert_eq!(s.get(&weg).json()["elements"][0]["properties"]["icalUrl"], GEHEIM);
}

/// Fund 5: Die Steckdose bleibt zu Hause, auch wenn der Rest der Angaben von unterwegs kommt.
#[test]
fn the_plug_is_neither_seen_nor_changed_from_away() {
    let (s, t) = drei();
    let r = s.call("PATCH", "/api/prefs", json!({ "energy": { "price_ct": 30.0, "plug": "sensor.geheim_dose" } }));
    assert_eq!(r.status, 200, "{}", r.text());
    let dose = || s.store.prefs().energy.plug;
    assert_eq!(dose(), "sensor.geheim_dose");
    for wer in &t[..2] {
        s.call("PATCH", "/api/prefs", json!({ "energy": { "price_ct": 30.0, "plug": "sensor.geheim_dose" } }));
        let v = get(&s, wer, "/api/prefs");
        assert!(v.json()["energy"]["price_ct"] == 30.0 && !v.text().contains("geheim_dose"), "{}", v.text());
        for (p, v) in [("/api/prefs", json!({ "energy": { "price_ct": 31.0, "plug": "sensor.anders" } })), ("/api/device/energy", json!({ "plug": "sensor.anders" })), ("/api/device/energy", json!({ "plug": "" }))] {
            let r = tut(&s, wer, "PATCH", p, v);
            assert_eq!((r.status, r.json()["code"].as_str()), (403, Some("nur_zuhause")), "{p}");
        }
        // Zurückgeschickt, wie es ankam, weggelassen oder ganz geleert: Sie bleibt.
        for e in [json!({ "price_ct": 32.0, "plug": "" }), json!({ "price_ct": 33.0 }), json!(null), json!({}), json!([]), json!("x")] {
            let r = tut(&s, wer, "PATCH", "/api/prefs", json!({ "energy": e }));
            assert!(!r.text().contains("geheim_dose"));
            assert_eq!(dose(), "sensor.geheim_dose", "{e}");
        }
    }
    let r = tut(&s, &t[1], "PATCH", "/api/prefs", json!({ "energy": { "price_ct": 34.0, "plug": "" } }));
    assert_eq!((r.status, s.store.prefs().energy.price_ct), (200, Some(34.0)));
}

/// Fund 7: Unterwegs endet die Uhr mit Sekunden nach höchstens einer Stunde.
#[test]
fn seconds_from_away_end_within_the_hour() {
    let (s, t) = drei();
    let wie = |v: Value| { let r = tut(&s, &t[0], "POST", "/api/clock/seconds", v); (r.status, r.json()["code"].as_str().unwrap_or_default().to_string()) };
    for v in [json!({ "step": 1, "for": "forever", "confirm": "forever" }), json!({ "step": 1, "for": "evening" }), json!({ "step": 1, "for": "9h" })] {
        assert_eq!(wie(v), (403, "nur_zuhause".into()));
    }
    assert_ne!(wie(json!({ "step": 1, "for": ["forever"], "confirm": "forever" })).0, 200);
    for v in [json!({ "step": 1 }), json!({ "step": 1, "for": "10m" }), json!({ "step": 5, "for": "1h" })] {
        assert_ne!(wie(v.clone()).1, "nur_zuhause", "{v}");
    }
}

/// Fund 8: Wer die eigene Grenze ausschöpft, sperrt die anderen nicht aus.
#[test]
fn each_person_has_an_own_limit() {
    use crate::away::Takt;
    let route = eink_tunnel::routen::finden("PUT", "/api/designs/x").unwrap();
    let (takt, sek) = (Takt::default(), std::time::Duration::from_secs);
    let mal = |wer: &str, n: usize, zeit: u64| (0..n).filter(|_| takt.nehmen(route, wer, sek(zeit)).is_ok()).count();
    assert_eq!((mal("anna", 1000, 0), mal("mia", 100, 0)), (240, 100));
    assert_eq!((mal("mia", 1000, 1), mal("otto", 1000, 1), mal("hugo", 9, 1)), (140, 240, 0), "alle zusammen das Dreifache");
    assert_eq!((mal("anna", 1000, 3600), mal("hugo", 9, 3600)), (240, 9));
    // Und über den ganzen Weg, mit zwei Geräten derselben Person als einer.
    let (s, t) = drei();
    let frage = |t: &str| tut(&s, t, "POST", "/api/widget_content", json!({ "type": "widget_clock", "properties": {} })).status;
    assert_eq!((0..60).filter(|_| frage(&t[1]) == 200).count(), 40);
    assert_eq!((frage(&t[1]), frage(&t[0])), (429, 200));
}
