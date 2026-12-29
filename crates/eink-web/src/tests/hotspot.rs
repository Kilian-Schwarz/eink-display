//! Dauerbetrieb mit eigenem Hotspot, vergessenes Passwort, Uhr vom Handy.

use std::time::Duration;

use serde_json::{json, Value};

use super::device::CODE;
use super::support::*;

/// Verwalteter Rahmen, der über seinen Hotspot angesprochen wird.
fn managed(password: bool) -> Server {
    let mut setup = Setup { password, ..Setup::default() };
    setup.config.manage_device = true;
    setup.config.hotspot_ip = [127, 0, 0, 1].into();
    Server::start(setup)
}

fn own() -> Server {
    let s = managed(true);
    s.device.set_own(true);
    s
}

fn reset(s: &Server, code: &str, password: &str) -> Response {
    s.send(Request::new("POST", "/api/auth/reset").json(&json!({ "code": code, "password": password })))
}

fn login(s: &Server, password: &str) -> u16 {
    s.send(Request::new("POST", "/api/auth/login").json(&json!({ "password": password }))).status
}

#[test]
fn own_mode_shows_the_login_and_never_the_setup() {
    let mut s = own();
    let open = |m: &str, p: &str| s.send(Request::new(m, p));
    let r = open("GET", "/");
    assert_eq!((r.status, r.header("location")), (302, "/login"));
    assert_eq!(open("GET", "/setup").status, 401);
    for (method, path) in [
        ("GET", "/api/setup/state"),
        ("POST", "/api/setup/finish"),
        ("POST", "/api/setup/rescan"),
        ("GET", "/api/device/hotspot"),
        ("POST", "/api/device/hotspot"),
        ("POST", "/api/device/hotspot/show"),
        ("POST", "/api/device/hotspot/leave"),
        ("POST", "/api/clock"),
        ("GET", "/api/photos"),
    ] {
        assert_eq!(open(method, path).status, 401, "{method} {path}");
    }
    s.sign_in();
    assert_eq!(s.get("/").header("location"), "/designer");
    assert_eq!(s.get("/setup").header("location"), "/designer");
    let wifi = json!({ "wifi": { "ssid": "Heimnetz", "password": "wlan-geheim" } });
    assert_eq!(s.call("POST", "/api/setup/finish", wifi).status, 409, "nicht mitten im Betrieb");
    assert!(s.device.hotspot_calls().is_empty());
}

#[test]
fn own_mode_does_not_redirect_foreign_names() {
    let s = own();
    let foreign = |path: &str, host: &str| s.send(Request::new("GET", path).header("Host", host));
    for (path, host) in [
        ("/generate_204", "connectivitycheck.gstatic.com"),
        ("/hotspot-detect.html", "captive.apple.com"),
        ("/", "boese.example"),
    ] {
        let r = foreign(path, host);
        assert_eq!((r.status, r.header("location")), (404, ""), "{host}");
    }
    s.device.set_own(false);
    s.device.set_hotspot(true);
    assert_eq!(foreign("/hotspot-detect.html", "captive.apple.com").status, 302, "Einrichtung");
}

#[test]
fn only_real_use_keeps_the_hotspot_open() {
    let mut s = own();
    s.send(Request::new("GET", "/api/photos"));
    s.send(Request::new("GET", "/login"));
    assert_eq!(login(&s, "falsch"), 401);
    assert_eq!(s.device.used(), 0);
    s.sign_in();
    assert_eq!(s.device.used(), 1, "Anmeldung");
    for path in ["/api/status", "/api/device/hotspot", "/api/remote", "/api/auth/status", "/api/frames"] {
        s.get(path);
    }
    assert_eq!(s.device.used(), 1, "ein offenes Fenster hält nichts wach");
    let foreign = s.authed("POST", "/api/trigger_refresh").header("Origin", "http://boese.example");
    assert_eq!(s.send(foreign).status, 403);
    assert_eq!(s.device.used(), 1, "fremde Seite");
    s.get("/designer");
    s.call("POST", "/api/trigger_refresh", json!({}));
    assert_eq!(s.device.used(), 3);

    // Dieselbe Anfrage aus einem anderen Netz zählt nicht.
    let mut other = Server::start(Setup::default());
    other.device.set_own(true);
    other.sign_in();
    other.get("/designer");
    assert_eq!(other.device.used(), 0);
}

#[test]
fn hotspot_config_is_checked() {
    let mut s = managed(true);
    s.sign_in();
    let set = |ssid: &str, password: &str, times: Value| {
        s.call("POST", "/api/device/hotspot", json!({ "ssid": ssid, "password": password, "times": times })).status
    };
    let always = || json!({ "kind": "always" });
    let good = "sonne-regal-4827";
    let umlauts = "ä".repeat(17);
    for (ssid, password) in [
        ("", good), ("  ", good), (umlauts.as_str(), good), ("a\nb", good),
        ("Rahmen", "kurz123"), ("Rahmen", "mit-ümlaut-drin"), ("Rahmen", &"x".repeat(64)), ("Rahmen", "tab\tim-wort"),
    ] {
        assert_eq!(set(ssid, password, always()), 400, "{ssid:?} {password:?}");
    }
    let daily = |from: u16, to: u16| json!({ "kind": "daily", "from": from, "to": to });
    assert_eq!(set("Rahmen", good, daily(1440, 60)), 400);
    assert_eq!(set("Rahmen", good, daily(600, 600)), 400);
    assert!(!eink_core::ports::DevicePort::hotspot_active(&*s.device));
    assert_eq!(set(&"ä".repeat(16), &"x".repeat(63), daily(1320, 60)), 202, "über Mitternacht");

    let mut unmanaged = Server::start(Setup::default());
    unmanaged.sign_in();
    assert_eq!(unmanaged.get("/api/device/hotspot").status, 409);
}

#[test]
fn setup_with_own_hotspot_sets_the_password_first() {
    let s = managed(false);
    s.device.set_hotspot(true);
    let post = |body: Value| s.send(Request::new("POST", "/api/setup/finish").json(&body)).status;
    let own = json!({ "ssid": "Rahmen", "password": "sonne-regal-4827", "times": { "kind": "after_power" } });
    assert_eq!(post(json!({ "hotspot": own })), 400, "ohne Passwort");
    assert_eq!(post(json!({ "password": "rahmen-passwort" })), 400, "ohne Wahl");
    let short = json!({ "ssid": "Rahmen", "password": "kurz", "times": { "kind": "always" } });
    assert_eq!(post(json!({ "hotspot": short, "password": "rahmen-passwort" })), 400);
    assert!(s.store.auth_hash().is_none());
    assert_eq!(post(json!({ "hotspot": own, "password": "rahmen-passwort", "name": "kueche" })), 202);
    assert_eq!(s.store.prefs().device_name, "kueche");
    // Ab jetzt ist die Einrichtung zu.
    assert_eq!(s.send(Request::new("GET", "/api/setup/state")).status, 401);
    assert_eq!(login(&s, "rahmen-passwort"), 200);
}

/// The page sends its language along; the display follows it, not the browser.
#[test]
fn setup_brings_the_language_of_the_page() {
    let hotspot = json!({ "ssid": "Rahmen", "password": "sonne-regal-4827", "times": { "kind": "always" } });
    let wifi = json!({ "ssid": "Heimnetz", "password": "wlan-geheim" });
    for (kind, target) in [("hotspot", &hotspot), ("wifi", &wifi)] {
        for (language, accept, want) in [("en", "de", "en"), ("de", "en", "de"), ("", "en-US", "en"), ("fr", "de", "de")] {
            let s = managed(false);
            s.device.set_hotspot(true);
            let body = json!({ kind: target, "password": "rahmen-passwort", "language": language });
            let r = s.send(Request::new("POST", "/api/setup/finish").header("accept-language", accept).json(&body));
            assert_eq!((r.status, s.store.raw_settings().language.as_str()), (202, want), "{kind} {language} {accept}");
        }
    }
}

/// A failed first try (wrong Wi-Fi password) must not fix the language.
#[test]
fn a_later_language_counts_until_the_frame_was_online() {
    let wifi = json!({ "ssid": "Heimnetz", "password": "wlan-geheim" });
    for (new, last) in [(true, "en"), (false, "de")] {
        let s = managed(false);
        s.device.set_hotspot(true);
        if new {
            s.device.set_new();
        }
        for language in ["de", "en"] {
            let body = json!({ "wifi": wifi, "password": "rahmen-passwort", "language": language });
            assert_eq!(s.send(Request::new("POST", "/api/setup/finish").json(&body)).status, 202);
        }
        assert_eq!(s.store.raw_settings().language, last);
    }
}

#[test]
fn hotspot_messages_follow_the_reader() {
    let s = managed(false);
    s.device.set_hotspot(true);
    let short = json!({ "hotspot": { "ssid": "Rahmen", "password": "kurz", "times": { "kind": "always" } }, "password": "rahmen-passwort" });
    for (accept, start) in [("en", "The Wi-Fi password needs"), ("de", "Das WLAN-Passwort braucht")] {
        let r = s.send(Request::new("POST", "/api/setup/finish").header("accept-language", accept).json(&short));
        assert!(r.status == 400 && r.json()["message"].as_str().unwrap().starts_with(start), "{}", r.text());
    }
}

#[test]
fn reset_needs_the_code_from_the_display() {
    let mut s = own();
    s.sign_in();
    assert_eq!(reset(&s, "12345", "ganz-neu-gesetzt").status, 400);
    assert_eq!(reset(&s, CODE, "kurz").status, 400, "verbraucht den Code nicht");
    let r = reset(&s, "000000", "ganz-neu-gesetzt");
    assert_eq!((r.status, r.json()["code"].as_str()), (400, Some("wrong_code")));
    assert_eq!(s.get("/api/photos").status, 200, "alte Anmeldung gilt noch");

    let r = reset(&s, "482 715", "ganz-neu-gesetzt");
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(s.get("/api/photos").status, 401, "alle Sitzungen beendet");
    s.cookie = r.header("set-cookie").split(';').next().unwrap().into();
    assert_eq!(s.get("/api/photos").status, 200, "neu angemeldet");
    assert_eq!(login(&s, PASSWORD), 401);
    let r = reset(&s, CODE, "noch-einmal-neu");
    assert_eq!(r.json()["code"], "wrong_code", "nur einmal gültig");
    assert_eq!(login(&s, "ganz-neu-gesetzt"), 200);
}

#[test]
fn reset_is_limited_to_the_hotspot_and_a_few_tries() {
    let s = own();
    s.device.expire_code();
    for _ in 0..5 {
        assert_eq!(reset(&s, CODE, "ganz-neu-gesetzt").status, 400);
    }
    let r = reset(&s, CODE, "ganz-neu-gesetzt");
    assert_eq!(r.status, 429);
    assert!(!r.header("retry-after").is_empty());

    let far = Server::start(Setup::default());
    far.device.set_own(true);
    assert_eq!(reset(&far, CODE, "ganz-neu-gesetzt").status, 403);
    let cross = Request::new("POST", "/api/auth/reset")
        .header("Origin", "http://boese.example")
        .json(&json!({ "code": CODE, "password": "ganz-neu-gesetzt" }));
    assert_eq!(own().send(cross).status, 403);
}

#[test]
fn a_used_code_survives_a_failed_save() {
    use std::os::unix::fs::PermissionsExt;
    let s = own();
    let mode = |m: u32| std::fs::set_permissions(&s.dir, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    let r = reset(&s, CODE, "ganz-neu-gesetzt");
    mode(0o700);
    assert_eq!((r.status, r.json()["code"].as_str()), (507, Some("not_saved")), "{}", r.text());
    assert_eq!(login(&s, PASSWORD), 200, "das alte gilt weiter");
    assert_eq!(reset(&s, "111111", "ganz-neu-gesetzt").status, 400, "nur derselbe Code");
    s.clock.advance(Duration::from_secs(16 * 60));
    assert_eq!(reset(&s, CODE, "ganz-neu-gesetzt").status, 400, "nicht ewig");

    let s = own();
    let mode = |m: u32| std::fs::set_permissions(&s.dir, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    assert_eq!(reset(&s, CODE, "ganz-neu-gesetzt").status, 507);
    mode(0o700);
    assert_eq!(reset(&s, CODE, "ganz-neu-gesetzt").status, 200);
}

#[test]
fn phone_sets_an_unknown_clock_without_ending_the_session() {
    let mut s = own();
    s.clock.jump_to("1970-01-01T00:10:00Z".parse().unwrap());
    s.clock.set_synced(false);
    s.sign_in();
    let send = |now_ms: i64| s.call("POST", "/api/clock", json!({ "now_ms": now_ms, "zone": "Europe/Vienna" }));
    assert_eq!(send(0).status, 400);
    assert_eq!(send(4_200_000_000_000).status, 400);
    assert_eq!(send(1_803_888_000_000).status, 200);
    assert_eq!(eink_core::Clock::now(&*s.clock).as_millisecond(), 1_803_888_000_000);
    assert_eq!(s.get("/api/photos").status, 200, "Sitzung übersteht den Sprung");
    assert_eq!(s.store.prefs().timezone, "Europe/Vienna");
    // Und gilt danach nicht länger als jede andere.
    s.clock.advance(Duration::from_secs(181 * 24 * 3600));
    assert_eq!(s.get("/api/photos").status, 401);

    let mut known = own();
    known.sign_in();
    let r = known.call("POST", "/api/clock", json!({ "now_ms": 1_803_888_000_000_i64 }));
    assert_eq!((r.status, r.json()["code"].as_str()), (409, Some("clock_set")));
}

#[test]
fn a_session_from_a_clock_that_ran_ahead_is_shortened() {
    let mut s = own();
    s.clock.jump_to("2090-01-01T00:00:00Z".parse().unwrap());
    s.sign_in();
    s.clock.jump_to("2027-03-01T08:00:00Z".parse().unwrap());
    assert_eq!(s.get("/api/photos").status, 200);
    s.clock.advance(Duration::from_secs(181 * 24 * 3600));
    assert_eq!(s.get("/api/photos").status, 401);
}

/// Kein Test: Oberfläche zum Ansehen, bis der Prozess endet. Aufruf mit
/// `EINK_ANSEHEN=home|own|setup|problem cargo test -p eink-web ansehen -- --ignored`.
#[test]
#[ignore = "läuft, bis man es beendet"]
fn ansehen() {
    let mode = std::env::var("EINK_ANSEHEN").unwrap_or_default();
    let mut setup = Setup { password: mode != "setup", port: 4216, ..Setup::default() };
    setup.config.manage_device = true;
    setup.config.hotspot_ip = [127, 0, 0, 1].into();
    let s = Server::start(setup);
    match mode.as_str() {
        "own" => s.device.set_own(true),
        "setup" => s.device.set_hotspot(true),
        "problem" => s.device.set_problem(Some("unused")),
        _ => {}
    }
    println!("http://{} Passwort {PASSWORD}", s.host());
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// Frisch ausgepackt, der Rahmen sendet seinen Hotspot.
fn unpacked() -> Server {
    let mut setup = Setup { password: false, seed: false, ..Setup::default() };
    setup.config.manage_device = true;
    setup.config.hotspot_ip = [127, 0, 0, 1].into();
    let s = Server::start(setup);
    s.device.set_hotspot(true);
    s.device.set_new();
    s
}

fn finish(s: &Server, body: Value) -> u16 {
    s.send(Request::new("POST", "/api/setup/finish").json(&body)).status
}

fn start(s: &Server, start: &str) -> Response {
    s.send(Request::new("POST", "/api/auth/login").json(&json!({ "start": start })))
}

/// WLAN und Passwort genügen, der Rest hat Vorgaben.
#[test]
fn setup_needs_only_wifi_and_password() {
    let wifi = json!({ "ssid": "Heimnetz", "password": "wlan-geheim" });
    for (language, name) in [("de", "Bilderrahmen"), ("en", "Picture-frame")] {
        let s = unpacked();
        let body = json!({ "wifi": wifi, "password": "rahmen-passwort", "language": language });
        assert_eq!(finish(&s, body.clone()), 202);
        assert_eq!(s.store.prefs().device_name, name);
        assert!(s.store.prefs().place.is_none());
        assert_eq!(s.device.template.lock().unwrap().as_deref(), Some("foto-datum"));
        // Zweiter Versuch, eine Seite gibt es inzwischen: keine zweite.
        s.store.create_design("Foto", vec![serde_json::from_value(json!({
            "id": "a", "type": "text", "x": 0, "y": 0, "width": 9, "height": 9, "properties": {}
        })).unwrap()], Default::default(), "2026-12-28T12:00:00Z".parse().unwrap()).unwrap();
        assert_eq!(finish(&s, body), 202);
        assert_eq!(*s.device.template.lock().unwrap(), None);
    }
}

/// Der QR-Code nach dem Verbinden meldet genau ein Handy an.
#[test]
fn the_first_sign_in_works_once_and_only_with_the_secret() {
    let wifi = |password: &str| json!({ "ssid": "Heimnetz", "password": password });
    let s = unpacked();
    assert_eq!(finish(&s, json!({ "wifi": wifi("falsch-falsch"), "password": "rahmen-passwort" })), 202);
    let first = s.device.start.lock().unwrap().take().unwrap();
    // Falsches WLAN-Passwort: nur das WLAN noch einmal, der alte Code verfällt.
    assert_eq!(finish(&s, json!({ "wifi": wifi("wlan-geheim") })), 202);
    let second = s.device.start.lock().unwrap().take().unwrap();
    assert!(first != second && second.len() == 43);

    // Vergisst man das Scannen, gilt nur noch das Passwort.
    assert_eq!(finish(&s, json!({ "wifi": wifi("wlan-geheim") })), 202);
    let late = s.device.start.lock().unwrap().take().unwrap();
    assert_eq!(start(&s, &second).status, 401);
    assert_eq!(finish(&s, json!({ "wifi": wifi("wlan-geheim") })), 202);
    let second = s.device.start.lock().unwrap().take().unwrap();
    assert_eq!(start(&s, &late).status, 401);
    s.clock.advance(Duration::from_secs(5 * 60));

    for wrong in [first.as_str(), "x", "rahmen-passwort"] {
        assert_eq!(start(&s, wrong).status, 401);
    }
    let r = start(&s, &second);
    assert_eq!(r.status, 200);
    let cookie = r.header("set-cookie").split(';').next().unwrap().to_string();
    assert_eq!(s.send(Request::new("GET", "/api/prefs").header("Cookie", &cookie)).status, 200);
    assert_eq!(start(&s, &second).status, 401, "gilt nur einmal");
    assert_eq!(login(&s, "rahmen-passwort"), 200, "das Passwort gilt daneben");
}

#[test]
fn the_first_sign_in_expires() {
    let s = unpacked();
    let wifi = json!({ "ssid": "Heimnetz", "password": "wlan-geheim" });
    assert_eq!(finish(&s, json!({ "wifi": wifi, "password": "rahmen-passwort" })), 202);
    let code = s.device.start.lock().unwrap().take().unwrap();
    s.clock.advance(Duration::from_secs(16 * 60));
    assert_eq!(start(&s, &code).status, 401);
    assert_eq!(login(&s, "rahmen-passwort"), 200);
}

/// Wer später das Display sieht, darf ein anderes WLAN eintragen, sonst nichts:
/// kein neues Passwort, keine Anmeldung, kein neuer Name, keine andere Seite.
#[test]
fn others_cannot_take_over_through_the_hotspot() {
    let s = managed(true);
    s.device.set_hotspot(true);
    let before = (s.store.auth_hash(), s.store.prefs());
    assert_eq!(finish(&s, json!({
        "wifi": { "ssid": "Fremdnetz", "password": "fremd-fremd" }, "password": "gekapert-gekapert",
        "name": "fremd", "template": "woche", "timezone": "Asia/Tokyo", "holiday_state": "BY",
        "place": { "name": "Fremdort", "lat": 1.0, "lon": 2.0 },
    })), 202);
    assert!(s.device.start.lock().unwrap().is_none() && s.device.template.lock().unwrap().is_none());
    assert_eq!((s.store.auth_hash(), s.store.prefs()), before);
    assert_eq!(login(&s, "gekapert-gekapert"), 401);
}

/// Dreimal eingesteckt: Das Handy landet von selbst bei der Eingabe des Codes.
#[test]
fn the_reset_code_leads_straight_to_its_page() {
    for own_mode in [true, false] {
        let s = managed(true);
        if own_mode { s.device.set_own(true) } else { s.device.set_hotspot(true) }
        let ask = |path: &str, host: Option<&str>| {
            let r = Request::new("GET", path);
            s.send(match host { Some(h) => r.header("Host", h), None => r })
        };
        assert_eq!(ask("/api/auth/status", None).json()["reset"], false);
        s.device.shown.store(true, std::sync::atomic::Ordering::SeqCst);
        let r = ask("/hotspot-detect.html", Some("captive.apple.com"));
        assert_eq!((r.status, r.header("location")), (302, "http://127.0.0.1/"));
        let r = ask("/", None);
        assert_eq!((r.status, r.header("location")), (302, "/login"));
        let status = ask("/api/auth/status", None).json();
        assert_eq!((&status["reset"], &status["setup"]), (&json!(true), &json!(!own_mode)));
        assert_eq!(ask("/setup", None).status, if own_mode { 401 } else { 200 });
        assert_eq!(login(&s, "geraten-geraten"), 401);
    }
}

/// The switch in the setup: off is off, leaving it alone or on is no consent.
#[test]
fn the_setup_can_switch_reports_off() {
    let wifi = json!({ "ssid": "Heimnetz", "password": "wlan-geheim" });
    let body = |v: Value| {
        let mut b = json!({ "wifi": wifi, "password": "rahmen-passwort" });
        if !v.is_null() {
            b["usage_reports"] = v;
        }
        b
    };
    let state = |s: &Server| s.send(Request::new("GET", "/api/setup/state")).json()["reports"].clone();
    let s = unpacked();
    assert_eq!(state(&s), json!({ "service": "updates.example", "on": true }));
    for (sent, want) in [(Value::Null, None), (json!(true), None), (json!(false), Some(false)), (Value::Null, Some(false)), (json!(true), None), (json!(false), Some(false))] {
        assert_eq!(finish(&s, body(sent.clone())), 202);
        let p = s.store.prefs();
        assert_eq!((p.usage_reports, p.usage_text), (want, None), "{sent}");
        assert_eq!(state(&s)["on"], want.is_none(), "{sent}");
    }
    // Later the setup needs no sign-in and only changes the Wi-Fi.
    let s = managed(true);
    s.device.set_hotspot(true);
    assert_eq!(state(&s), Value::Null);
    assert_eq!(finish(&s, body(json!(false))), 202);
    assert_eq!(s.store.prefs().usage_reports, None);
}
