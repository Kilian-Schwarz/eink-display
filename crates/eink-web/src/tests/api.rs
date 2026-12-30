//! Jede Zeile aus `fixtures/api/index.json` (= Tabellen in Abschnitt 3):
//! Erfolg samt Form der Antwort, ohne Sitzung, fremde Herkunft.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::support::*;

/// Aufbau und Körper, damit die Zeile gelingt.
fn case(method: &str, route: &str, expected: u16, file: &str) -> (Setup, Request) {
    let mut setup = Setup::default();
    let row = fixtures_row(method, route, file);
    let path = row["path"].as_str().unwrap().to_string();
    let mut request = Request::new(method, &path);
    let managed = route.starts_with("/api/device/") && expected != 409
        || route.starts_with("/api/setup/");
    setup.config.manage_device = managed;
    if route.starts_with("/api/setup/") || route == "/api/auth/reset" {
        setup.config.hotspot_ip = [127, 0, 0, 1].into();
    }
    let plan = fixture("plan.json");
    let jpeg = png(90, 60, 1);
    request = match (method, route, expected) {
        ("POST", "/api/frames/{id}/take", _) => request.json(&json!({ "what": "photos", "ids": ["foto-00000001.jpg"] })),
        ("PATCH", "/api/frames/shared", _) => request.json(&json!({ "on": true })),
        ("POST", "/api/auth/login", _) => request.json(&json!({ "password": PASSWORD })),
        ("POST", "/api/auth/setup", _) => {
            setup.password = false;
            request.json(&json!({ "password": "neues-passwort" }))
        }
        ("POST", "/api/auth/password", _) => {
            request.json(&json!({ "old": PASSWORD, "new": "ein-anderes-passwort" }))
        }
        ("POST", "/api/auth/reset", _) => {
            request.json(&json!({ "code": super::device::CODE, "password": "ganz-neues-passwort" }))
        }
        ("POST", "/api/clock", _) => {
            request.json(&json!({ "now_ms": 1_803_888_000_000_i64, "zone": "Europe/Berlin" }))
        }
        ("POST", "/api/device/hotspot", _) => request.json(&fixture("device_hotspot.json")["config"]),
        ("POST", "/api/page-folders", _) => {
            request.json(&json!({ "name": "Feste", "pages": ["d-kueche"] }))
        }
        ("POST", "/api/page-folders/move", _) => request
            .json(&json!({ "pages": ["d-kueche", "d-advent"], "folder": "f-alt" })),
        ("PATCH", "/api/page-folders/{id}", _) => {
            request.json(&json!({ "name": "Frühere Seiten" }))
        }
        ("POST", "/api/designs", _) => request.json(&json!({ "name": "Neue Seite" })),
        ("PUT", "/api/designs/{id}", _) => request.json(&fixture("put_designs_d-kueche.json")),
        ("PATCH", "/api/designs/{id}", _) => request.json(&json!({ "name": "Küche unten" })),
        ("POST", "/api/media/images/upload", _) => request.form(&[("file", "Ausflug.png", &jpeg)]),
        ("POST", "/api/media/fonts/upload", _) => {
            let font = include_bytes!("../../../eink-render/fonts/EinkSans-Regular.ttf");
            request.form(&[("file", "Neu.ttf", font)])
        }
        ("POST", "/api/photos", _) => request.form(&[
            ("file", "Ausflug.png", &png(90, 60, 0)),
            ("taken_at", "", b"2026-08-02T12:30:00Z"),
            ("album", "", b"a-urlaub"),
        ]),
        ("PATCH", "/api/photos/{f}", _) => {
            request.json(&json!({ "focus": { "x": 0.5, "y": 0.25 }, "caption": "Am See" }))
        }
        ("POST", "/api/photos/bulk", _) => {
            request.json(&json!({ "names": ["beispiel-1.jpg", "weg.jpg"], "action": "hide" }))
        }
        ("POST", "/api/albums", _) => {
            request.json(&json!({ "name": "Urlaub", "photos": ["beispiel-1.jpg"] }))
        }
        ("PATCH", "/api/albums/{id}", _) => request.json(&json!({ "name": "Sommerurlaub" })),
        ("POST", "/api/preview_live", _) => request.json(&fixture("designs_d-kueche.json")),
        ("POST", "/api/widget_content", _) => {
            request.json(&json!({ "type": "widget_calendar", "properties": {} }))
        }
        ("POST", "/update_settings", _) => request.json(&json!({ "refresh_interval": 3600 })),
        ("POST", "/api/client_heartbeat", _) => request.json(&json!({ "status": "ok" })),
        ("POST", "/api/hass/config", _) => request.json(
            &json!({ "base_url": "http://homeassistant.local:8123", "token": "anderes-token" }),
        ),
        ("PATCH", "/api/prefs", _) => request.json(&json!({ "device_name": "wohnzimmer" })),
        ("POST", "/api/render", _) => {
            request.json(&json!({ "page": "plan_at", "client_id": "t" }))
        }
        ("PUT", "/api/plan", 409) => request.json(&json!({ "plan": plan["plan"], "rev": "alt" })),
        ("PUT", "/api/plan", 400) => {
            let mut bad = plan["plan"].clone();
            bad["entries"][1]["when"]["time"] = json!({ "from": "18:00", "to": "18:00" });
            request.json(&json!({ "plan": bad, "rev": "alt" }))
        }
        ("PUT", "/api/plan", _) => request.json(&json!({ "plan": plan["plan"], "rev": "?" })),
        ("POST", "/api/panel/choose", _) => request.json(&json!({ "display_type": "waveshare_7in5_v2" })),
        ("POST", "/api/panel/confirm", _) => request.json(&json!({ "ok": true })),
        ("POST", "/api/clock/seconds", _) => request.json(&json!({ "step": 1 })),
        ("POST", "/api/show_now", _) => {
            request.json(&json!({ "show": { "type": "design", "id": "d-advent" } }))
        }
        ("POST", "/api/setup/finish", _) => {
            setup.password = false;
            request.json(&json!({
                "wifi": { "ssid": "Heimnetz", "password": "wlan-geheim" },
                "password": "neues-passwort", "timezone": "Europe/Berlin",
            }))
        }
        ("POST", "/api/device/restore", _) => request.form(&[("file", "s.tar", &[7u8; 70_000])]),
        ("POST", "/api/device/reset", _) => {
            request.json(&json!({ "confirm": "ZURÜCKSETZEN", "keep_photos": true }))
        }
        _ => request,
    };
    if route.starts_with("/api/albums/") && method == "DELETE" && expected == 200 {
        request.path += "?force=true";
    }
    if route == "/api/designs/{id}" && method == "DELETE" && expected == 200 {
        request.path += "?force=true";
    }
    if route == "/location_search" {
        request.path += "?q=Musterstadt";
    }
    (setup, request)
}

fn rows() -> Vec<Value> {
    fixture("index.json").as_array().unwrap().clone()
}

fn fixtures_row(method: &str, route: &str, file: &str) -> Value {
    rows()
        .into_iter()
        .find(|r| {
            r["method"] == method && r["route"] == route && r["file"].as_str().unwrap_or("") == file
        })
        .unwrap()
}

/// Felder, die in der Antwort fehlen dürfen oder zusätzlich da sind.
fn shape(expected: &Value, actual: &Value, at: &str, problems: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            let want: BTreeSet<_> = e.keys().collect();
            let got: BTreeSet<_> = a.keys().collect();
            for k in want.difference(&got) {
                problems.push(format!("{at}.{k} fehlt"));
            }
            let extra_ok = ["problems", "label"];
            for k in got.difference(&want).filter(|k| !extra_ok.contains(&k.as_str())) {
                problems.push(format!("{at}.{k} zusätzlich"));
            }
            for (k, v) in e {
                if let Some(other) = a.get(k) {
                    // Inhalt eines Designs prüfen die Tests von eink-core.
                    // `page` und `target` sind je nach Ziel Text oder Objekt.
                    if !matches!(k.as_str(), "elements" | "extra" | "properties" | "page" | "target") {
                        shape(v, other, &format!("{at}.{k}"), problems);
                    }
                }
            }
        }
        (Value::Array(e), Value::Array(a)) => {
            if let (Some(e), Some(a)) = (e.first(), a.first()) {
                shape(e, a, &format!("{at}[0]"), problems);
            }
        }
        (Value::Null, _) | (_, Value::Null) => {}
        (e, a) => {
            if std::mem::discriminant(e) != std::mem::discriminant(a) {
                problems.push(format!("{at}: {e} erwartet, {a} bekommen"));
            }
        }
    }
}

#[test]
fn every_endpoint_succeeds_and_matches_its_fixture() {
    let mut problems = Vec::new();
    for row in rows() {
        let (method, route) = (row["method"].as_str().unwrap(), row["route"].as_str().unwrap());
        if method == "ANY" {
            continue;
        }
        let status = row["status"].as_u64().unwrap() as u16;
        let file = row["file"].as_str().unwrap_or("");
        let (setup, mut request) = case(method, route, status, file);
        let signed = setup.password && !matches!(route, "/api/auth/login" | "/api/auth/reset");
        let mut server = Server::start(setup);
        if route.starts_with("/api/setup/") || route == "/api/auth/reset" {
            server.device.set_hotspot(true);
        }
        server.clock.set_synced(route != "/api/clock");
        if signed {
            server.sign_in();
            request = request.header("Cookie", &server.cookie);
        }
        if route == "/api/render" && status == 409 {
            server.engine.drop_renders(true);
        }
        if route == "/api/plan" && method == "PUT" && status == 200 {
            let rev = server.get("/api/plan").json()["rev"].clone();
            let mut body: Value = serde_json::from_slice(&request.body).unwrap();
            body["rev"] = rev;
            request.body = body.to_string().into_bytes();
        }
        // Ohne Termin antwortet der Long-Poll erst nach 25 s.
        let response = server.send(request);
        let what = format!("{method} {route} {file}");
        if response.status != status {
            problems.push(format!("{what}: Status {} {}", response.status, response.text()));
            continue;
        }
        if !file.is_empty() {
            let mut found = Vec::new();
            shape(&fixture(file), &response.json(), "", &mut found);
            problems.extend(found.into_iter().map(|p| format!("{what}: {p}")));
        } else if let Some(kind) = row["type"].as_str() {
            let got = response.header("content-type");
            // Die Testbilder sind PNG unter der Endung .jpg; maßgeblich ist der Inhalt.
            let png = kind == "image/jpeg" && got == "image/png";
            if got != kind && !png {
                problems.push(format!("{what}: Typ {got} statt {kind}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_endpoint_refuses_without_session_and_foreign_origin() {
    let mut problems = Vec::new();
    let mut server = Server::start(Setup::default());
    server.sign_in();
    for row in rows() {
        let (method, route) = (row["method"].as_str().unwrap(), row["route"].as_str().unwrap());
        let access = row["access"].as_str().unwrap();
        if method == "ANY" {
            continue;
        }
        let path = row["path"].as_str().unwrap();
        let what = format!("{method} {route}");

        let anonymous = server.send(Request::new(method, path));
        let page = matches!(route, "/" | "/designer" | "/media");
        let fine = match access {
            "Ö" => anonymous.status != 401 || route == "/api/auth/login",
            _ if page => anonymous.status == 302 && anonymous.header("location") == "/login",
            _ => {
                anonymous.status == 401
                    && anonymous.json() == fixture("error_401.json")
            }
        };
        if !fine {
            problems.push(format!("{what} ohne Sitzung: {}", anonymous.status));
        }

        if method != "GET" {
            for (name, value) in
                [("Origin", "http://boese.example"), ("Sec-Fetch-Site", "cross-site")]
            {
                let r = server.send(server.authed(method, path).header(name, value));
                if r.status != 403 || r.json() != fixture("error_403.json") {
                    problems.push(format!("{what} mit {name} {value}: {}", r.status));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn removed_endpoints_are_gone() {
    let s = Server::signed_in();
    for path in ["/design", "/designs", "/images_all", "/fonts_all", "/weather_styles", "/nix"] {
        assert_eq!(s.get(path).status, 404, "{path}");
        assert_eq!(s.send(Request::new("GET", path)).status, 401, "{path} ohne Sitzung");
    }
    for path in ["/set_active_design", "/upload_image", "/refresh-display", "/delete_design"] {
        assert_eq!(s.call("POST", path, json!({})).status, 404, "{path}");
    }
}

#[test]
fn uploads_are_limited_and_names_are_cleaned() {
    let s = Server::signed_in();
    let mut big = png(8, 8, 1);
    big.resize((10 << 20) + 1, 0);
    let r = s.send(s.authed("POST", "/api/media/images/upload").form(&[("file", "a.png", &big)]));
    assert_eq!((r.status, r.json()["message"].as_str()), (400, Some("File too large (max 10MB)")));
    let r = s.send(s.authed("POST", "/api/photos").form(&[("file", "a.png", &big)]));
    assert_eq!(r.status, 413);
    let r = s.send(
        s.authed("POST", "/api/media/fonts/upload").form(&[("file", "a.ttf", &big[..6 << 20])]),
    );
    assert_eq!(r.status, 400);
    let r = s.send(s.authed("PUT", "/api/plan").header("Content-Type", "application/json"));
    assert_eq!(r.status, 400);
    let mut request = s.authed("POST", "/api/designs");
    request.body = vec![b' '; (2 << 20) + 1];
    assert_eq!(s.send(request).status, 413);
    assert_eq!(s.store.images().len(), 2);

    let small = png(8, 8, 1);
    for name in ["../../böse Datei.png", "../../böse Datei.png"] {
        let r = s.send(s.authed("POST", "/api/photos").form(&[("file", name, &small)]));
        assert_eq!(r.status, 200, "{}", r.text());
    }
    let names: Vec<_> = s.store.images().into_iter().map(|m| m.filename).collect();
    let cleaned = names.iter().filter(|n| n.starts_with("boese Datei") && !n.contains('/'));
    assert_eq!(cleaned.count(), 2, "{names:?}");
    assert!(!s.dir.parent().unwrap().join("boese Datei.png").exists());

    let r = s.send(s.authed("POST", "/api/media/images/upload").form(&[("file", "x.exe", &small)]));
    assert_eq!(r.status, 400);
    let r = s.send(s.authed("POST", "/api/media/images/upload").form(&[("file", "x.png", b"nix")]));
    assert_eq!(r.status, 400);
    for path in [
        "/image/..%2Fauth.json",
        "/image/%2e%2e%2fauth.json",
        "/font/..%2Fhass.json",
        "/api/media/images/thumb/..%2F..%2Fauth.json",
        "/static/../auth.json",
        "/static/..%2Fauth.json",
        "/api/designs/..%2F..%2Fauth.json/history",
    ] {
        let r = s.get(path);
        assert!(!r.text().contains("password_hash") && !r.text().contains("token\""), "{path}");
        assert!(r.status == 404 || r.text() == "[]", "{path}: {}", r.status);
    }
}

#[test]
fn secrets_stay_inside() {
    let s = Server::signed_in();
    let hash = s.store.auth_hash().unwrap();
    for path in ["/api/hass/config", "/settings", "/api/status", "/api/prefs", "/api/setup/status"] {
        let text = s.get(path).text();
        assert!(!text.contains("streng-geheimes-token") && !text.contains(&hash), "{path}");
    }
    // Leeres Token: bleibt nur bei derselben Adresse erhalten.
    let same = json!({ "base_url": "http://homeassistant.local:8123", "token": "" });
    assert_eq!(s.call("POST", "/api/hass/config", same).json()["token_set"], true);
    let other = json!({ "base_url": "http://fremd.example", "token": "" });
    assert_eq!(s.call("POST", "/api/hass/config", other).json()["token_set"], false);
    for url in ["", "file:///etc/passwd", "gopher://x", "http://", "http://u:p@host"] {
        let body = json!({ "base_url": url, "token": "t" });
        assert_eq!(s.call("POST", "/api/hass/config", body).status, 400, "{url}");
    }
    // Beides leer trennt die Verbindung.
    let gone = s.call("POST", "/api/hass/config", json!({ "base_url": "", "token": "" })).json();
    assert_eq!((&gone["base_url"], &gone["token_set"]), (&json!(""), &json!(false)));
    assert!(s.store.hass().is_none_or(|h| h.token.is_empty()));
}

#[test]
fn status_names_pages_and_problems() {
    let s = Server::signed_in();
    let status = s.get("/api/status").json();
    assert_eq!(status["shown"]["label"], "Datum");
    assert!(status["problems"].is_array());
}

#[test]
fn designs_in_the_plan_are_protected() {
    let s = Server::signed_in();
    let r = s.call("DELETE", "/api/designs/d-advent", json!(null));
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["used_by"][0]["id"], "e-advent");
    assert_eq!(s.call("DELETE", "/api/designs/d-advent?force=true", json!(null)).status, 200);
    assert!(!s.engine.changes().is_empty());
}

#[test]
fn settings_follow_the_go_rules() {
    let s = Server::signed_in();
    let update = |body: Value| s.call("POST", "/update_settings", body);
    assert_eq!(update(json!({ "refresh_cron": "0 6 * * *" })).json()["refresh_cron"], "0 6 * * *");
    assert_eq!(update(json!({ "refresh_interval": 900 })).json()["refresh_cron"], "");
    for bad in [
        json!({ "display_type": "x" }),
        json!({ "refresh_cron": "nie" }),
        json!({ "render_quality": "x" }),
        json!({ "dither_algorithm": "x" }),
        json!({ "calibration": "x" }),
        json!({ "panel_image_mode": "x" }),
        json!({ "sleep_start": "23:00" }),
        json!({ "sleep_start": "23:00", "sleep_end": "23:00" }),
    ] {
        assert_eq!(update(bad.clone()).status, 400, "{bad}");
    }
    let r = update(json!({ "sleep_start": "22:00", "sleep_end": "06:00" })).json();
    assert_eq!((r["sleep_start"].as_str(), r["refresh_interval"].as_i64()), (Some("22:00"), Some(900)));
    assert_eq!(update(json!({ "setup_completed": true })).status, 200);
    update(json!({ "setup_completed": false }));
    assert!(s.store.settings().setup_completed);
}

#[test]
fn refresh_status_for_the_old_client() {
    let s = Server::signed_in();
    let poll = || s.get("/api/refresh_status").json();
    assert_eq!(poll()["reason"], "interval", "neues Gerät");
    s.call("POST", "/api/client_heartbeat", json!({}));
    // Ein Auslöser weckt den wartenden Abruf sofort.
    let started = std::time::Instant::now();
    s.clock.advance(std::time::Duration::from_secs(2));
    let waiting = s.authed("GET", "/api/refresh_status");
    let answer = std::thread::scope(|scope| {
        let poll = scope.spawn(|| s.send(waiting).json());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(s.call("POST", "/api/trigger_refresh", json!(null)).status, 200);
        poll.join().unwrap()
    });
    assert_eq!(answer["reason"], "manual");
    assert!(started.elapsed().as_secs() < 10);
}

#[test]
fn setup_wizard_only_on_a_fresh_frame() {
    let fresh = || Server::start(Setup { password: false, seed: false, ..Setup::default() });
    let wizard = |s: &Server| s.send(Request::new("GET", "/api/setup/status")).json()["wizard"].clone();
    let s = fresh();
    assert_eq!(wizard(&s), true);
    // Spuren des alten Clients zählen nicht.
    s.send(Request::new("POST", "/api/client_heartbeat"));
    s.send(Request::new("POST", "/api/trigger_refresh"));
    assert_eq!(wizard(&s), true);
    for (method, path, body) in [
        ("POST", "/update_settings", json!({ "render_quality": "fast" })),
        ("POST", "/update_settings", json!({ "setup_completed": true })),
        ("POST", "/api/designs", json!({ "name": "x" })),
        ("POST", "/api/auth/setup", json!({ "password": "x" })),
    ] {
        let s = fresh();
        assert_eq!(s.send(Request::new(method, path).json(&body)).status, 200);
        assert_eq!(wizard(&s), false, "{path} {body}");
    }
}

#[test]
fn managed_only_and_device_calls() {
    let s = Server::signed_in();
    for (method, path) in [
        ("GET", "/api/device/wifi"),
        ("POST", "/api/device/wifi/change"),
        ("POST", "/api/device/power_off"),
    ] {
        let r = s.call(method, path, json!({}));
        assert_eq!((r.status, r.json()["code"].as_str()), (409, Some("not_managed")), "{path}");
    }
    // Sicherung geht auch ohne.
    let r = s.get("/api/device/backup");
    assert_eq!((r.status, r.text().as_str()), (200, "tar"));
    assert!(r.header("content-disposition").contains("\"eink-display-2027-03-01.tar\""));
    // Größer als jeder Puffer: kommt als Strom vollständig an.
    let big: Vec<u8> = (0..(5 << 20)).map(|i| b'a' + (i % 26) as u8).collect();
    s.device.set_backup(big.clone());
    let r = s.get("/api/device/backup");
    assert_eq!((r.status, r.header("transfer-encoding")), (200, "chunked"));
    assert_eq!(r.body.len(), big.len());
    let data = vec![9u8; 300_000];
    let r = s.send(s.authed("POST", "/api/device/restore").form(&[("file", "s.tar", &data)]));
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(s.device.restored(), data);
    assert!(s.device.calls().is_empty());
}

#[test]
fn password_change_ends_other_sessions() {
    let mut s = Server::signed_in();
    let other = s.cookie.clone();
    s.sign_in();
    let wrong = json!({ "old": "falsch", "new": "neu-neu-neu" });
    assert_eq!(s.call("POST", "/api/auth/password", wrong).status, 401);
    let right = json!({ "old": PASSWORD, "new": "neu-neu-neu" });
    assert_eq!(s.call("POST", "/api/auth/password", right).status, 200);
    assert_eq!(s.get("/api/designs").status, 200);
    let stale = Request::new("GET", "/api/designs").header("Cookie", &other);
    assert_eq!(s.send(stale).status, 401);
}

fn size_of(png: &[u8]) -> (u32, u32) {
    let d = eink_core::decode_image(png).unwrap();
    (d.width, d.height)
}

#[test]
fn rotate_is_checked_and_turns_the_thumbnail_only() {
    let s = Server::signed_in();
    let thumb = "/api/media/images/thumb/beispiel-1.jpg";
    let original = std::fs::read(s.dir.join("uploaded_images/beispiel-1.jpg")).unwrap();
    let before = s.get(thumb);
    assert_eq!(size_of(&before.body), (30, 20));
    for bad in [json!(45), json!(360), json!(-90), json!("90")] {
        let r = s.call("PATCH", "/api/photos/beispiel-1.jpg", json!({ "rotate": bad }));
        assert_eq!(r.status, 400, "{bad}");
    }
    let r = s.call("PATCH", "/api/photos/beispiel-1.jpg", json!({ "rotate": 90 }));
    assert_eq!((r.status, r.json()["rotate"].as_u64()), (200, Some(90)));
    let after = s.get(thumb);
    assert_eq!(size_of(&after.body), (20, 30));
    assert_ne!(after.header("etag"), before.header("etag"));
    let again = s.send(s.authed("GET", thumb).header("If-None-Match", after.header("etag")));
    assert_eq!(again.status, 304);
    assert_eq!(std::fs::read(s.dir.join("uploaded_images/beispiel-1.jpg")).unwrap(), original);
}

/// Sonst fragt der Browser bei jedem Öffnen für jedes Foto einzeln nach, und auf einem kleinen Pi dauert das.
#[test]
fn a_thumbnail_is_kept_when_its_address_names_content_and_turn() {
    let s = Server::signed_in();
    for name in ["see-1a2b3c4d.jpg", "see-1a2b3c4d-2.jpg", "see-urlaub.jpg", "see-1a2b3c4.jpg"] {
        std::fs::write(s.dir.join("uploaded_images").join(name), png(64, 32, 90)).unwrap();
    }
    let keep = |name: &str, r: &str| s.get(&format!("/api/media/images/thumb/{name}{r}")).header("cache-control").to_string();
    let (forever, ask) = ("private, max-age=31536000, immutable", "private, no-cache");
    assert_eq!(keep("see-1a2b3c4d.jpg", "?r=0"), forever);
    assert_eq!(keep("see-1a2b3c4d-2.jpg", "?r=0"), forever);
    for (name, r) in [("see-1a2b3c4d.jpg", ""), ("see-1a2b3c4d.jpg", "?r=90"), ("see-1a2b3c4d.jpg", "?r=x"), ("see-urlaub.jpg", "?r=0"), ("see-1a2b3c4.jpg", "?r=0")] {
        assert_eq!(keep(name, r), ask, "{name}{r}");
    }
    assert_eq!(s.call("PATCH", "/api/photos/see-1a2b3c4d.jpg", json!({ "rotate": 90 })).status, 200);
    assert_eq!((keep("see-1a2b3c4d.jpg", "?r=0"), keep("see-1a2b3c4d.jpg", "?r=90")), (ask.to_string(), forever.to_string()));
}

#[test]
fn a_title_names_a_photo_and_stays_out_of_the_picture_text() {
    let s = Server::signed_in();
    let url = "/api/photos/beispiel-1.jpg";
    s.call("PATCH", url, json!({ "caption": "Am See" }));
    let r = s.call("PATCH", url, json!({ "title": "Sommer 7" })).json();
    assert_eq!((r["title"].as_str(), r["caption"].as_str()), (Some("Sommer 7"), Some("Am See")));
    for (word, n) in [("sommer%207", 1), ("am%20see", 1), ("gibtsnicht", 0)] {
        assert_eq!(s.get(&format!("/api/photos?search={word}")).json()["total"], n, "{word}");
    }
    let r = s.call("PATCH", url, json!({ "title": "" })).json();
    assert_eq!((r.get("title"), r["caption"].as_str()), (None, Some("Am See")));
    assert_eq!(s.call("PATCH", url, json!({ "title": "x".repeat(501) })).status, 400);
}

#[test]
fn a_photo_can_be_left_out_of_the_memories() {
    let s = Server::signed_in();
    let url = "/api/photos/beispiel-1.jpg";
    for (sent, seen) in [(json!({ "no_memory": true }), true), (json!({ "caption": "See" }), true), (json!({ "no_memory": false }), false)] {
        let r = s.call("PATCH", url, sent);
        assert_eq!(r.status, 200);
        assert_eq!(r.json()["no_memory"].as_bool().unwrap_or(false), seen);
    }
    assert_eq!(s.call("PATCH", url, json!({ "no_memory": "ja" })).status, 400);
    assert_eq!(s.call("PATCH", url, json!({ "keine": true })).status, 400);
}

#[test]
fn memories_can_be_shown_now_and_planned() {
    let s = Server::signed_in();
    let show = |id: &str| s.call("POST", "/api/show_now", json!({ "show": { "type": "album", "id": id }, "until": null })).status;
    assert_eq!(show("erinnerungen"), 200);
    assert_eq!(show("erinnerungen-ohne:weg"), 200);
    assert_ne!(show("erinnerungen2"), 200);
}

#[test]
fn add_album_never_lists_a_photo_twice() {
    let s = Server::signed_in();
    let body = json!({
        "names": ["beispiel-1.jpg", "beispiel-2.png", "beispiel-2.png"],
        "action": "add_album",
        "album": "a-urlaub",
    });
    for _ in 0..2 {
        assert_eq!(s.call("POST", "/api/photos/bulk", body.clone()).status, 200);
    }
    assert_eq!(s.store.photos().albums[0].photos, ["beispiel-1.jpg", "beispiel-2.png"]);
}

#[test]
fn uploads_leave_no_temporary_files_and_copies_keep_unknown_fields() {
    let s = Server::signed_in();
    let image = png(90, 60, 1);
    for data in [image.as_slice(), b"nix"] {
        s.send(s.authed("POST", "/api/photos").form(&[("file", "a.png", data)]));
    }
    s.send(s.authed("POST", "/api/media/images/upload").form(&[("file", "b.png", &image)]));
    assert_eq!(s.store.images().len(), 4);
    assert_eq!(std::fs::read_dir(s.dir.join("cache")).unwrap().count(), 0);

    let mut design = (*s.store.design("d-kueche").unwrap()).clone();
    design.extra.insert("conditionalRules".into(), json!([{ "a": 1 }]));
    let path = s.dir.join("designs/d-kueche.json");
    std::fs::write(&path, serde_json::to_vec(&design).unwrap()).unwrap();
    let store = eink_core::Store::open(&s.dir).unwrap();
    let copy = store.duplicate_design("d-kueche", "Kopie", "2027-03-01T08:00:00Z".parse().unwrap()).unwrap();
    assert_eq!(copy.extra["conditionalRules"], json!([{ "a": 1 }]));
    assert!(!copy.active);
    assert_eq!(store.active_id().as_deref(), Some("d-kueche"));
    let r = s.send(s.authed("POST", "/api/designs/d-kueche/duplicate"));
    assert_eq!(r.status, 200, "{}", r.text());
}

#[test]
fn page_folders_keep_pages_and_follow_copies() {
    let server = Server::signed_in();
    let folder_of = |id: &str| {
        let all = server.get("/api/designs").json();
        let all = all["designs"].as_array().unwrap().clone();
        all.iter().find(|d| d["id"] == id).unwrap()["folder"].clone()
    };
    let new = server.call("POST", "/api/designs", json!({ "name": "Im Ordner", "folder": "f-alt" }));
    let new = new.json()["id"].as_str().unwrap().to_string();
    assert_eq!(folder_of(&new), "f-alt");
    let copy = server.call("POST", "/api/designs/d-advent/duplicate", json!({}));
    assert_eq!(folder_of(copy.json()["id"].as_str().unwrap()), "f-alt");
    let lost = server.call("POST", "/api/designs", json!({ "name": "Ohne", "folder": "f-weg" }));
    assert_eq!(lost.status, 200);

    for name in ["", "   ", &"x".repeat(61)] {
        let r = server.call("POST", "/api/page-folders", json!({ "name": name }));
        assert_eq!(r.status, 400, "{name}");
    }
    let twice = server.call("POST", "/api/page-folders", json!({ "name": "alt" }));
    assert_eq!((twice.status, twice.json()["code"].clone()), (409, json!("name_taken")));
    let gone = server.call("POST", "/api/page-folders/move", json!({ "pages": [new], "folder": "f-weg" }));
    assert_eq!(gone.status, 404);

    let before = server.get("/api/designs").json()["designs"].as_array().unwrap().len();
    assert_eq!(server.call("DELETE", "/api/page-folders/f-alt", json!({})).status, 200);
    let after = server.get("/api/designs").json()["designs"].as_array().unwrap().len();
    assert_eq!(before, after);
    assert_eq!(folder_of(&new), serde_json::Value::Null);
    assert_eq!(server.get("/api/page-folders").json(), json!([]));
}

#[test]
fn photos_without_a_thumbnail_get_one() {
    let s = Server::signed_in();
    let images = s.dir.join("uploaded_images");
    std::fs::write(images.join("von-hand.png"), png(640, 320, 90)).unwrap();
    std::fs::write(images.join("defekt.png"), b"\x89PNG\r\n\x1a\nnix").unwrap();
    let get = |name: &str| s.send(s.authed("GET", &format!("/api/media/images/thumb/{name}")));
    let first = get("von-hand.png");
    assert_eq!(first.status, 200);
    assert_eq!(eink_core::image_size(&first.body).unwrap(), (300, 150, "image/png"));
    // Beim zweiten Mal kommt es aus der Datei.
    std::fs::write(images.join("von-hand.png"), b"weg").unwrap();
    assert_eq!(get("von-hand.png").body, first.body);
    for _ in 0..2 {
        let r = get("defekt.png");
        assert_eq!(r.status, 200);
        assert_eq!(eink_core::image_size(&r.body).unwrap(), (300, 200, "image/png"));
    }
    assert_eq!(get("fehlt.png").status, 404);
}

#[test]
fn storage_trash_and_versions_tell_the_truth() {
    let s = Server::signed_in();
    let r = s.send(s.authed("GET", "/api/device/storage"));
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    assert!(v["free"].as_u64().unwrap() > 0 && v["photos"]["files"].as_u64().unwrap() > 0);
    let r = s.send(s.authed("POST", "/api/device/storage/optimize").json(&json!({ "apply": true })));
    assert_eq!(r.status, 400, "ohne Sicherung wird nichts ersetzt");
    let r = s.send(s.authed("GET", "/api/designs/d-kueche/history?limit=1"));
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    assert!(v["items"].is_array() && v["total"].is_number());
    s.send(s.authed("DELETE", "/api/media/images/beispiel-1.jpg"));
    let r = s.send(s.authed("GET", "/api/trash"));
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    let item = v.as_array().unwrap().iter().find(|t| t["name"] == "beispiel-1.jpg").unwrap();
    assert!(item["size"].as_u64().unwrap() > 0 && item.get("uses").is_some());
    let r = s.send(s.authed("POST", "/api/trash/erase").json(&json!({ "names": ["beispiel-1.jpg"] })));
    assert_eq!(r.status, 200);
    assert!(!s.dir.join("trash/beispiel-1.jpg").exists());
}

#[test]
fn deleted_pages_come_back_with_their_folder() {
    let s = Server::signed_in();
    let page = s.call("POST", "/api/designs", json!({ "name": "Ausflug", "elements": [] })).json();
    let id = page["id"].as_str().unwrap().to_string();
    let patch = json!({ "elements": [{ "id": "a", "type": "text", "x": 0, "y": 0, "width": 90, "height": 40, "properties": { "text": "Hallo" } }] });
    assert_eq!(s.call("PUT", &format!("/api/designs/{id}"), patch).status, 200);
    let folder = s.call("POST", "/api/page-folders", json!({ "name": "Reisen", "pages": [id] })).json()["id"].clone();
    let one = format!("/api/gone-designs/{id}");

    assert_eq!(s.call("DELETE", &one, json!({})).status, 409, "nur aus dem Papierkorb");
    assert_eq!(s.call("DELETE", &format!("/api/designs/{id}"), json!({})).status, 200);
    let gone = s.get("/api/gone-designs").json();
    let item = gone.as_array().unwrap().iter().find(|g| g["id"] == id.as_str()).unwrap().clone();
    assert_eq!((&item["name"], &item["versions"]), (&json!("Ausflug"), &json!(2)));
    let last = s.get(&format!("/api/designs/{id}/history/{}", item["last"].as_str().unwrap())).json();
    assert_eq!(last["design"]["elements"][0]["properties"]["text"], "Hallo");

    assert_eq!(s.call("POST", &format!("{one}/restore"), json!({})).status, 200);
    assert_eq!(s.call("POST", &format!("{one}/restore"), json!({})).status, 409);
    let cards = s.get("/api/designs").json();
    let card = cards["designs"].as_array().unwrap().iter().find(|d| d["id"] == id.as_str()).unwrap().clone();
    assert_eq!((&card["folder"], &card["active"]), (&folder, &json!(false)));

    s.call("DELETE", &format!("/api/designs/{id}"), json!({}));
    assert_eq!(s.call("DELETE", &one, json!({})).status, 200);
    assert_eq!(s.call("POST", &format!("{one}/restore"), json!({})).status, 404);
    assert!(!s.store.page_book().pages.contains_key(&id));
}

#[test]
fn earlier_plans_can_be_read_and_put_back() {
    let s = Server::signed_in();
    let first = s.get("/api/plan").json();
    assert!(!first["plan"]["entries"].as_array().unwrap().is_empty());
    let before = s.get("/api/plan/history").json()["total"].as_u64().unwrap();
    let mut empty = first["plan"].clone();
    empty["entries"] = json!([]);
    let now = s.call("PUT", "/api/plan", json!({ "plan": empty, "rev": first["rev"] }));
    assert_eq!(now.status, 200);

    let list = s.get("/api/plan/history?limit=1").json();
    assert_eq!(list["total"].as_u64().unwrap(), before + 1);
    let ts = list["items"][0]["timestamp"].as_str().unwrap();
    let old = s.get(&format!("/api/plan/history/{ts}")).json();
    assert_eq!(old["plan"], first["plan"]);
    let back = s.call("PUT", "/api/plan", json!({ "plan": old["plan"], "rev": now.json()["rev"] }));
    assert_eq!(back.json()["plan"], first["plan"]);
    assert_eq!(s.get("/api/plan/history").json()["total"].as_u64().unwrap(), before + 2);
    for bad in ["2020-01-01T00-00-00", "..%2F..%2Fplan", "x"] {
        assert_eq!(s.get(&format!("/api/plan/history/{bad}")).status, 404, "{bad}");
    }
}

#[test]
fn energy_settings_are_checked() {
    let s = Server::signed_in();
    // Die Attrappe der Engine hat keine Pflege.
    assert_eq!(s.send(s.authed("GET", "/api/device/energy")).status, 409);
    let patch = |v: serde_json::Value| s.send(s.authed("PATCH", "/api/prefs").json(&v)).status;
    assert_eq!(patch(json!({ "energy": { "price_ct": 31.5 } })), 200);
    assert_eq!(s.store.prefs().energy.price_ct, Some(31.5));
    assert_eq!(patch(json!({ "energy": { "price_ct": -1 } })), 400);
    assert_eq!(patch(json!({ "energy": { "measured": { "watts": 900.0, "at_plug": true } } })), 400);
    assert_eq!(s.store.prefs().energy.price_ct, Some(31.5));
}

#[test]
fn birthdays_are_kept_in_one_list_and_checked() {
    let s = Server::signed_in();
    let patch = |v: serde_json::Value| s.send(s.authed("PATCH", "/api/prefs").json(&json!({ "people": v }))).status;
    assert_eq!(patch(json!([{ "name": "Oma Erna", "day": "05-03", "year": 1947, "kind": "birthday" }, { "name": "Hochzeitstag", "day": "02-29", "kind": "anniversary" }])), 200);
    let one = |day: &str| json!([{ "name": "Mia", "day": day, "kind": "birthday" }]);
    for bad in [one("02-30"), one("5-3"), json!([{ "name": " ", "day": "05-03", "kind": "birthday" }]), json!([{ "name": "Mia", "day": "05-03", "kind": "quatsch" }]), json!(vec![one("05-03")[0].clone(); 201])] {
        assert_eq!(patch(bad), 400);
    }
    assert_eq!(s.store.prefs().people.unwrap().len(), 2);
    assert_eq!(patch(json!([])), 200);
    assert_eq!(s.store.prefs().people, Some(Vec::new()));
}

#[test]
fn a_bin_calendar_is_read_and_not_kept() {
    let s = Server::signed_in();
    let send = |bytes: &[u8]| s.send(s.authed("POST", "/api/pickups").form(&[("file", "Müll.ics", bytes)]));
    let good = send(b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n");
    assert_eq!((good.status, good.json()), (200, json!({ "pickups": [{ "day": "2027-01-04", "title": "Restmüll" }] })));
    let bad = send(b"\x89PNG");
    assert_eq!((bad.status, bad.json()["code"].clone()), (400, json!("no_calendar")));
    let huge = send(&vec![b'x'; (4 << 20) + 1]);
    assert_eq!((huge.status, huge.json()["code"].clone()), (413, json!("too_large")));
    assert_eq!(s.send(s.authed("POST", "/api/pickups").form(&[("anderes", "x", b"y")])).status, 400);
    assert_eq!(s.send(Request::new("POST", "/api/pickups").form(&[("file", "a.ics", b"BEGIN:VCALENDAR")])).status, 401);
}

#[test]
fn an_old_name_with_umlauts_does_not_block_other_settings() {
    let s = Server::signed_in();
    s.store.edit_prefs(|p| p.device_name = "Küche oben".into()).unwrap();
    let patch = |v: serde_json::Value| s.send(s.authed("PATCH", "/api/prefs").json(&v)).status;
    assert_eq!(patch(json!({ "energy": { "price_ct": 31.5 } })), 200);
    assert_eq!(s.store.prefs().device_name, "kueche-oben");
    assert_eq!(patch(json!({ "device_name": "Küche" })), 400);
}

/// The setting decides for the display, the browser for the messages.
#[test]
fn languages_of_display_and_reader() {
    let s = Server::signed_in();
    let status = || s.get("/api/status").json()["language"].clone();
    assert_eq!(status(), "de", "a frame in use stays German");
    let set = |l: &str| s.call("POST", "/update_settings", json!({ "language": l }));
    assert_eq!(set("fr").status, 400);
    assert_eq!(set("en").json()["language"], "en");
    assert_eq!(status(), "en");
}

/// A new frame takes the language of its setup, an old one keeps German.
#[test]
fn setup_brings_the_language() {
    for (body, accept, want) in [
        (json!({"password": "sonnenschein"}), "en-US", "en"),
        (json!({"password": "sonnenschein"}), "de", "de"),
        (json!({"password": "sonnenschein", "language": "de"}), "en", "de"),
    ] {
        let s = Server::start(Setup { password: false, seed: false, ..Setup::default() });
        let r = s.send(Request::new("POST", "/api/auth/setup").header("accept-language", accept).json(&body));
        assert_eq!((r.status, s.store.raw_settings().language.as_str()), (200, want));
    }
    // Set up before the setting existed.
    let s = Server::start(Setup { password: false, seed: false, ..Setup::default() });
    s.store.edit_settings(|x| x.setup_completed = true).unwrap();
    let r = s.send(Request::new("POST", "/api/auth/setup").header("accept-language", "en").json(&json!({"password": "sonnenschein"})));
    assert_eq!((r.status, s.store.settings().lang()), (200, eink_core::Lang::De));
}

/// Sentences inside `json!` and `to_value` follow the reader, too.
#[test]
fn nested_sentences_follow_the_reader() {
    let s = Server::signed_in();
    let ask = |path: &str, accept: &str| s.send(Request::new("GET", path).header("Cookie", &s.cookie).header("Accept-Language", accept)).json();
    for (accept, name) in [("de", "Uhr mit Datum"), ("en", "Clock with date")] {
        let r = ask("/api/widget_layouts/widget_clock", accept);
        assert!(r["layouts"].as_array().unwrap().iter().any(|l| l["name"] == name), "{r}");
    }
}

/// Nobody decided: that stays so until someone uses the switch itself.
#[test]
fn only_the_switch_decides_about_reports() {
    let mut s = Server::start(Setup::default());
    s.sign_in();
    let patch = |body: Value| {
        let r = s.call("PATCH", "/api/prefs", body);
        assert_eq!(r.status, 200, "{}", r.text());
        let p = s.store.prefs();
        (p.usage_reports, p.usage_text, p.usage_notice_seen)
    };
    assert_eq!(patch(json!({ "auto_update": false, "device_name": "flur" })), (None, None, false));
    assert_eq!(patch(json!({ "usage_notice_seen": true })), (None, None, true));
    assert!(s.get("/api/prefs").json().get("usage_reports").is_none());
    // The frame notes the text itself, whatever the request claims.
    assert_eq!(patch(json!({ "usage_text": "9" })), (None, None, true));
    assert_eq!(patch(json!({ "usage_reports": true, "usage_text": "9" })), (Some(true), Some("2".into()), true));
    assert_eq!(patch(json!({ "usage_reports": false })), (Some(false), None, true));
    assert_eq!(patch(json!({ "auto_update": true })), (Some(false), None, true));
    // A yes to the former question keeps the former text.
    s.store.edit_prefs(|p| (p.usage_reports, p.usage_text) = (Some(true), None)).unwrap();
    assert_eq!(patch(json!({ "auto_update": false, "usage_reports": true })), (Some(true), None, true));
}
