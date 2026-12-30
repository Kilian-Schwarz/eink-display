use std::sync::Arc;

use eink_core::{Engine, FakePeers, PanelMode};
use serde_json::{json, Value};

use super::support::*;

const PEER: &str = "00000000000000bb";

#[test]
fn frames_need_a_session_and_hide_documents() {
    let s = Server::signed_in();
    for (method, path) in [
        ("GET", "/api/frames"),
        ("POST", "/api/frames/search"),
        ("POST", "/api/frames/pair"),
        ("DELETE", "/api/frames/pair"),
        ("POST", "/api/frames/pair/code"),
        ("POST", "/api/frames/pair/keep"),
        ("DELETE", "/api/frames/00000000000000bb"),
        ("POST", "/api/frames/00000000000000bb/mirror"),
        ("POST", "/api/frames/lost/1/restore"),
    ] {
        assert_eq!(s.send(Request::new(method, path)).status, 401, "{method} {path}");
    }
    let r = s.get("/api/frames?ask=1");
    assert_eq!(r.status, 200);
    let v: Value = serde_json::from_str(&r.text()).unwrap();
    assert_eq!(v["peers"][0]["state"], "same");
    assert_eq!(v["peers"][0]["card"]["panel"]["mode"], "color6");
    assert_eq!(v["lost"][0]["label"], "Der Plan");
    assert!(!r.text().contains("geheim"), "{}", r.text());
    let found: Value = serde_json::from_str(&s.call("POST", "/api/frames/search", json!({})).text()).unwrap();
    assert_eq!(found["found"][0]["name"], "Flur");
}

#[test]
fn a_new_password_renews_the_keys_of_all_frames() {
    let mut s = Server::signed_in();
    let peers = Arc::new(FakePeers::default());
    s.state.peers = peers.clone();
    s.reload();
    s.sign_in();
    let renewed = || peers.calls.lock().unwrap().iter().filter(|c| *c == "renew").count();
    let set = |old: &str| s.call("POST", "/api/auth/password", json!({ "old": old, "new": "neu-neu-neu" })).status;
    assert_eq!((set("falsch"), renewed()), (401, 0));
    assert_eq!((set(PASSWORD), renewed()), (200, 1));
}

#[test]
fn pairing_answers() {
    let s = Server::signed_in();
    let call = |path: &str, body: Value| {
        let r = s.call("POST", path, body);
        (r.status, serde_json::from_str::<Value>(&r.text()).unwrap())
    };
    let (status, v) = call("/api/frames/pair", json!({ "addr": "192.168.1.30" }));
    assert_eq!((status, &v["step"]), (200, &json!("waiting")));
    for (addr, status, code) in [("voll", 429, "too_many"), ("alt", 409, "needs_update"), ("weg", 404, "not_found")] {
        let (got, v) = call("/api/frames/pair", json!({ "addr": addr }));
        assert_eq!((got, &v["code"]), (status, &json!(code)));
    }
    let (status, v) = call("/api/frames/pair/code", json!({ "code": "11111111" }));
    assert_eq!((status, &v["code"], &v["left"]), (400, &json!("wrong_code"), &json!(2)));
    assert_eq!(call("/api/frames/pair/code", json!({ "code": "00000000" })).0, 410);
    let (status, v) = call("/api/frames/pair/code", json!({ "code": "48271935" }));
    assert_eq!((status, &v["step"], &v["theirs"]["photos"]), (200, &json!("choose"), &json!(40)));
    assert_eq!(v["all"], json!(true));
    assert_eq!(s.call("POST", "/api/frames/allow", json!({})).status, 405, "Erlauben gibt es nicht mehr");
    assert_eq!(call("/api/frames/pair/keep", json!({ "keep": "mine" })).0, 202);
    let (status, v) = call("/api/frames/pair/keep", json!({ "keep": "theirs" }));
    assert_eq!((status, &v["code"]), (507, &json!("no_space")));
    assert_eq!(s.call("DELETE", "/api/frames/pair", json!({})).status, 200);
    assert_eq!(s.call("DELETE", &format!("/api/frames/{PEER}"), json!({})).status, 200);
    assert_eq!(s.call("DELETE", "/api/frames/gibtsnicht", json!({})).status, 404);
    assert_eq!(call("/api/frames/lost/1/restore", json!({})).0, 200);
    assert_eq!(call("/api/frames/lost/7/restore", json!({})).0, 404);
}

/// Andere Rahmen kommen ohne Sitzung und unter jedem Namen herein, Browser nie.
#[test]
fn peers_are_not_browsers() {
    let s = Server::start(Setup::default());
    let hello = || Request::new("GET", "/api/peer/hello").header("Host", "rahmen.vpn.example.com");
    let r = s.send(hello());
    assert_eq!(r.status, 200);
    let v: Value = serde_json::from_str(&r.text()).unwrap();
    assert_eq!((&v["name"], &v["addr"]), (&json!("Küche"), &json!("")));
    for (k, v) in [("Origin", "http://boese.example"), ("Origin", "null"), ("Sec-Fetch-Site", "same-origin")] {
        assert_eq!(s.send(hello().header(k, v)).status, 403, "{k}: {v}");
        let start = Request::new("POST", "/api/peer/pair").header(k, v);
        assert_eq!(s.send(start).status, 403);
    }
    // Der übrige Schutz gilt weiter.
    assert_eq!(s.send(Request::new("GET", "/api/frames").header("Host", "rahmen.vpn.example.com")).status, 421);
    s.device.set_hotspot(true);
    assert_eq!(s.send(hello()).status, 404);
}

#[test]
fn pairing_between_frames() {
    let s = Server::start(Setup::default());
    let send = |body: Value| s.send(Request::new("POST", "/api/peer/pair").json(&body));
    let card = serde_json::to_value(FakePeers::card("00000000000000cc", "Flur", PanelMode::Mono)).unwrap();
    assert_eq!(send(json!({ "step": "start", "proto": 1, "from": card, "pk": "00" })).status, 429);
    assert_eq!(send(json!({ "step": "finish", "session": "x", "proof": "y" })).status, 401);
    assert_eq!(send(json!({ "step": "unsinn" })).status, 400);
    assert_eq!(send(json!({ "step": "finish", "session": "x".repeat(9000), "proof": "" })).status, 413);
}

#[test]
fn strangers_are_slowed_down() {
    let s = Server::start(Setup::default());
    let x = |from: &str, body: &[u8]| {
        let mut r = Request::new("POST", "/api/peer/x").header("X-Eink-Peer", from);
        r.body = body.to_vec();
        s.send(r)
    };
    let r = x(PEER, b"gut");
    assert_eq!((r.status, r.text().as_str()), (200, "antwort"));
    // Fremder Absender und falscher Schlüssel sehen gleich aus.
    let (a, b) = (x("00000000000000ff", b"gut"), x(PEER, b"schlecht"));
    assert_eq!((a.status, a.text()), (401, b.text()));
    assert!(a.text().contains("unknown_peer"));
    assert_eq!(x(PEER, &vec![0; (3 << 20) + 1]).status, 413);
    let mut last = 0;
    for _ in 0..30 {
        last = x("00000000000000ff", b"gut").status;
    }
    assert_eq!(last, 429);
    s.clock.advance(std::time::Duration::from_secs(61));
    assert_eq!(x(PEER, b"gut").status, 200);

    let hello = || s.send(Request::new("GET", "/api/peer/hello")).status;
    let codes: Vec<u16> = (0..70).map(|_| hello()).collect();
    assert_eq!((codes[0], codes[69]), (200, 429));
    // Die Oberfläche bleibt davon unberührt.
    assert_eq!(s.send(Request::new("GET", "/health")).status, 200);
    let _ = s.engine.status();
}

#[test]
fn what_is_shared_can_be_changed_and_nonsense_is_refused() {
    let s = Server::signed_in();
    let ask = |id: &str, body: Value| {
        let r = s.call("POST", &format!("/api/frames/{id}/mirror"), body);
        (r.status, r.json()["code"].as_str().unwrap_or_default().to_string())
    };
    for (name, value) in [("Origin", "http://boese.example"), ("Sec-Fetch-Site", "cross-site")] {
        let r = s.send(s.authed("POST", &format!("/api/frames/{PEER}/mirror")).header(name, value).json(&json!({ "mode": "lead" })));
        assert_eq!(r.status, 403, "{name}");
    }
    let ok = (200, String::new());
    assert_eq!(ask(PEER, json!({ "mode": "lead" })), ok);
    assert_eq!(ask(PEER, json!({ "mode": "follow" })), ok);
    for (id, mode, status, code) in [
        (PEER, "off", 409, "not_following"),
        ("00000000000000cc", "lead", 409, "chain"),
        ("00000000000000cc", "off", 502, "unreachable"),
        ("00000000000000dd", "lead", 404, "not_found"),
        ("%2e%2e%2fsync", "off", 404, "not_found"),
    ] {
        let (got, named) = ask(id, json!({ "mode": mode }));
        assert!(got == status && (named == code || code == "not_found"), "{id} {mode}: {got} {named}");
    }
    for body in [json!({}), json!({ "mode": "all" }), json!({ "mode": "Lead" }), json!({ "mode": 1 }), json!([]), json!(null)] {
        assert_eq!(ask(PEER, body.clone()).0, 400, "{body}");
    }
}

/// Andere Rahmen im Heimnetz: ohne Anmeldung, aber nur von zu Hause.
#[test]
fn neighbours_are_told_only_at_home() {
    let s = Server::start(Setup::default());
    let ask = || Request::new("GET", "/api/neighbours");
    let r = s.send(ask());
    assert_eq!(r.status, 200);
    assert_eq!(r.json(), json!({ "frames": [{ "name": "Flur", "url": "http://192.168.1.21" }], "searching": true }));
    assert_eq!(s.send(ask().header("Sec-Fetch-Site", "same-origin")).status, 200);

    // Der Rahmen nennt sich selbst, damit man bei mehreren sieht, wo man ist.
    s.store.edit_prefs(|p| p.device_name = "Küche".into()).unwrap();
    assert_eq!(s.send(Request::new("GET", "/api/auth/status")).json()["name"], "Küche");

    // Fremde Namen (DNS-Rebinding) und fremde Seiten.
    assert_eq!(s.send(ask().header("Host", "boese.example")).status, 421);
    assert_eq!(s.send(ask().header("Origin", "http://boese.example")).status, 404);
    for site in ["cross-site", "same-site"] {
        assert_eq!(s.send(ask().header("Sec-Fetch-Site", site)).status, 404, "{site}");
    }
    // Nur lesen.
    assert_ne!(s.send(Request::new("POST", "/api/neighbours")).status, 200);

    // Hotspot, der eigene wie der zur Einrichtung.
    s.device.set_hotspot(true);
    assert_eq!(s.send(ask()).status, 404);
    s.device.set_own(true);
    assert_eq!(s.send(ask()).status, 404);
    s.device.set_own(false);
    s.device.set_hotspot(false);
    assert_eq!(s.send(ask()).status, 200);

    // Über die Leitung nie, auch nicht mit gültiger Sitzung.
    let (s, t) = super::away::with_guests(Setup::default(), &[(1, eink_tunnel::stand::Art::Neu)]);
    let r = super::away::away(&s, Request::new("GET", "/frames").header("x-eink-sitzung", &t[0]));
    assert!(r.status >= 400, "{}", r.status);
    for r in [ask(), ask().header("x-eink-sitzung", &t[0])] {
        let r = super::away::away(&s, r);
        assert!(r.status >= 400 && !r.text().contains("Flur"), "{} {}", r.status, r.text());
    }

    // Betrieb auf einem Server im Internet.
    let mut setup = Setup::default();
    setup.config.cloud = true;
    assert_eq!(Server::start(setup).send(ask()).status, 404);
}

#[test]
fn browsing_and_copying_has_an_answer_for_every_case() {
    let mut s = Server::signed_in();
    s.state.peers = Arc::new(FakePeers::with_cases());
    s.reload();
    s.sign_in();
    let call = |m: &str, path: &str, body: Value| {
        let r = s.call(m, path, body);
        (r.status, serde_json::from_str::<Value>(&r.text()).unwrap())
    };
    let get = |path: &str| {
        let r = s.get(path);
        (r.status, serde_json::from_str::<Value>(&r.text()).unwrap())
    };
    let v = get("/api/frames").1;
    assert_eq!((v["may_look"].clone(), v["ask_look"].clone(), v["peers"].as_array().unwrap().len()), (Value::Null, json!(true), 7));
    let shelf = |id: &str, q: &str| get(&format!("/api/frames/00000000000000{id}/shelf/photos{q}"));
    assert_eq!(shelf("bb", "").1["list"].as_array().unwrap().len(), 200);
    assert_eq!(shelf("bb", "?page=1").1["list"].as_array().unwrap().len(), 30);
    assert_eq!(shelf("d0", "").1["total"], 0);
    for (id, status, code) in [("d1", 502, "unreachable"), ("d2", 409, "needs_update"), ("d3", 403, "closed"), ("ff", 404, "not_found")] {
        let (got, v) = shelf(id, "");
        assert_eq!((got, v["code"].as_str().unwrap()), (status, code), "{id}");
    }
    assert_eq!(get("/api/frames/00000000000000bb/shelf/designs").0, 400);
    let (status, v) = get("/api/frames/00000000000000bb/shelf/pages");
    assert_eq!((status, &v["total"], &v["list"][0]["gaps"], &v["list"][4]["template"]), (200, &json!(5), &json!(["calendar"]), &json!(true)));
    assert_eq!(get("/api/frames/00000000000000d2/shelf/pages").1["code"], "needs_update");
    let images = |ids: Value| get(&format!("/api/frames/00000000000000bb/shelf/photos/images?ids={}", ids.to_string().replace('"', "%22")));
    let (status, v) = images(json!(["foto-00000001.jpg", "gibt-es-nicht.jpg"]));
    assert_eq!((status, v["images"].as_array().unwrap().len()), (200, 1));
    assert!(v["images"][0]["src"].as_str().unwrap().starts_with("data:image/jpeg;base64,/9j/"));
    assert_eq!(images(json!([])).0, 400);
    assert_eq!(images(json!(vec!["a.jpg"; 13])).0, 400);

    let ids: Vec<String> = (1..=30).map(|n| format!("foto-{n:08x}.jpg")).collect();
    let take = |id: &str, ids: &[String], show: bool| call("POST", &format!("/api/frames/00000000000000{id}/take"), json!({ "what": "photos", "ids": ids, "show": show }));
    assert_eq!(take("d4", &ids, false).1["code"], "no_space");
    assert_eq!(take("bb", &[], false).0, 400);
    assert_eq!(take("bb", &ids, true).0, 400);
    assert_eq!(take("bb", &vec!["a.jpg".to_string(); 201], false).0, 400);
    assert_eq!(call("POST", "/api/frames/take/undo", json!({})).0, 404);
    assert_eq!(take("d5", &ids, false).0, 202);
    assert_eq!(take("bb", &ids, false).1["code"], "busy");
    assert_eq!(call("POST", "/api/frames/take/undo", json!({})).0, 409);
    let end = || loop {
        let v = get("/api/frames/take").1;
        if v["state"] != "running" {
            break v;
        }
    };
    let v = end();
    assert_eq!((&v["state"], &v["done"], &v["error"]["code"]), (&json!("broken"), &json!(12), &json!("unreachable")));
    assert_eq!(call("POST", "/api/frames/take/resume", json!({})).0, 202);
    let v = end();
    assert_eq!((&v["state"], &v["done"], &v["here"], v["added"].as_array().unwrap().len()), (&json!("done"), &json!(30), &json!(1), 29));
    assert_eq!(call("POST", "/api/frames/take/undo", json!({})).1["state"], "undone");
    assert_eq!(call("PATCH", "/api/frames/shared", json!({ "on": false })).1["may_look"], false);
    assert_eq!(get("/api/frames").1["ask_look"], false);
}
