//! Anfragen über die Zentrale: gefälschte Köpfe, gesperrte Endpunkte, eigene
//! Sitzung. Der Tunnel ist hier der direkte Aufruf mit [`Via`].

use std::net::IpAddr;

use axum::http;
use serde_json::json;

use super::support::*;
use crate::away::{tests::routes, HOME};
use crate::Via;

const HOST: &str = "k7q2m9.rahmen.example";
const ORIGIN: &str = "https://k7q2m9.rahmen.example";

fn ip(n: u8) -> IpAddr {
    IpAddr::from([203, 0, 113, n])
}

fn away_from(s: &Server, r: Request, sender: IpAddr) -> Response {
    let mut q = http::Request::builder().method(r.method.as_str()).uri(&r.path);
    if !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        q = q.header("host", HOST);
    }
    for (k, v) in &r.headers {
        q = q.header(k, v);
    }
    let q = q.body(axum::body::Body::from(r.body)).unwrap();
    let via = Via { host: HOST.into(), sender };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let (head, body) = crate::answer_away(s.router.clone(), via, q).await.into_parts();
        let headers = head.headers.iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_string())).collect();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap().to_vec();
        Response { status: head.status.as_u16(), headers, body }
    })
}

fn away(s: &Server, r: Request) -> Response {
    away_from(s, r, ip(7))
}

fn login(s: &Server, password: &str, sender: IpAddr) -> Response {
    let r = Request::new("POST", "/api/auth/login").json(&json!({ "password": password })).header("Origin", ORIGIN);
    away_from(s, r, sender)
}

fn cookie(r: &Response) -> String {
    assert_eq!(r.status, 200, "{}", r.text());
    r.header("set-cookie").split(';').next().unwrap().to_string()
}

fn signed_in() -> (Server, String) {
    let s = Server::start(Setup::default());
    let c = cookie(&login(&s, PASSWORD, ip(7)));
    (s, c)
}

/// Eine Route mit eingesetzten Werten.
fn path_of(route: &str) -> String {
    route.replace("{*path}", "css/app.css").replace("{type}", "widget_clock").replace("{what}", "login")
        .replace("{id}", "x1").replace("{f}", "x1.png").replace("{ts}", "2027-01-01T00-00-00")
}

#[test]
fn own_cookie_and_each_only_where_it_was_made() {
    let mut s = Server::start(Setup::default());
    let r = login(&s, PASSWORD, ip(7));
    let set = r.header("set-cookie").to_string();
    assert!(set.starts_with("__Host-eink_session=") && set.contains("; Secure") && set.contains("Path=/;") && !set.contains("Domain"), "{set}");
    let c = cookie(&r);
    let token = c.split_once('=').unwrap().1;
    let get = |c: &str| away(&s, Request::new("GET", "/api/designs").header("Cookie", c)).status;
    assert_eq!(get(&c), 200);
    assert_eq!(get(&format!("eink_session={token}")), 401, "unterwegs zählt nur der eigene Name");
    // Zu Hause gilt der Schlüssel unter keinem Namen.
    for c in [c.clone(), format!("eink_session={token}")] {
        assert_eq!(s.send(Request::new("GET", "/api/designs").header("Cookie", &c)).status, 401);
    }
    s.sign_in();
    let home = s.cookie.split_once('=').unwrap().1.to_string();
    let r = Request::new("GET", "/api/designs").header("Cookie", &format!("__Host-eink_session={home}"));
    assert_eq!(away(&s, r).status, 401);
    // Abmelden unterwegs lässt zu Hause alles, wie es ist.
    let r = away(&s, Request::new("POST", "/api/auth/logout").header("Cookie", &c).header("Origin", ORIGIN));
    assert!(r.status == 200 && r.header("set-cookie").starts_with("__Host-eink_session=;"));
    assert_eq!(away(&s, Request::new("GET", "/api/designs").header("Cookie", &c)).status, 401);
    assert_eq!(s.get("/api/designs").status, 200);
}

#[test]
fn sessions_survive_a_restart_and_old_files_count_as_home() {
    let (s, c) = signed_in();
    let file = s.dir.join("sessions.json");
    let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["sessions"][0]["away"], true);
    let token = c.split_once('=').unwrap().1.to_string();
    let check = |name: &str, away: bool| {
        let mut h = http::HeaderMap::new();
        h.insert("cookie", format!("{name}={token}").parse().unwrap());
        crate::auth::Sessions::new(s.store.clone()).check(&h, eink_core::Clock::now(&*s.clock), true, away)
    };
    assert!(check("__Host-eink_session", true) && !check("eink_session", false));
    saved["sessions"][0].as_object_mut().unwrap().remove("away");
    std::fs::write(&file, saved.to_string()).unwrap();
    assert!(check("eink_session", false) && !check("__Host-eink_session", true));
}

#[test]
fn everything_not_listed_is_closed_even_with_a_session() {
    let (s, c) = signed_in();
    let closed = |method: &str, path: &str| {
        let r = away(&s, Request::new(method, path).header("Cookie", &c).header("Origin", ORIGIN).json(&json!({})));
        assert_eq!((r.status, r.json()["code"].clone()), (403, json!("nur_zuhause")), "{method} {path}");
    };
    for (route, methods) in HOME {
        for m in methods.split(' ') {
            closed(m, &path_of(route));
        }
    }
    for (m, p) in [
        ("OPTIONS", "/api/designs"), ("DELETE", "/api/designs"), ("GET", "/gibt/es/nicht"), ("HEAD", "/api/device/backup"),
        ("GET", "/api/designs/"), ("GET", "//api/designs"), ("GET", "/api/device/../designs"), ("GET", "/api/%64esigns"),
        ("GET", "/API/designs"),
    ] {
        let r = away(&s, Request::new(m, p).header("Cookie", &c));
        assert_eq!(r.status, 403, "{m} {p}");
    }
    assert!(s.device.calls().is_empty(), "das Gerät hat davon nichts gehört");
}

#[test]
fn the_open_ones_ask_for_a_session() {
    let s = Server::start(Setup::default());
    let free = ["/", "/designer", "/media", "/login", "/static/{*path}", "/favicon.ico", "/health", "/api/auth/status", "/api/auth/login"];
    let mut seen = 0;
    for (route, method) in routes() {
        let home = HOME.iter().any(|(r, ms)| *r == route && ms.split(' ').any(|m| m == method));
        if home || free.contains(&route.as_str()) {
            continue;
        }
        let r = away(&s, Request::new(&method, &path_of(&route)).header("Origin", ORIGIN));
        assert_eq!(r.status, 401, "{method} {route}");
        seen += 1;
    }
    assert!(seen > 80, "{seen}");
    assert_eq!(away(&s, Request::new("GET", "/designer")).header("location"), "/login");
    assert_eq!(away(&s, Request::new("GET", "/login")).status, 200);
}

#[test]
fn only_the_one_name() {
    let (s, c) = signed_in();
    let with = |host: &str| away(&s, Request::new("GET", "/api/designs").header("Host", host).header("Cookie", &c)).status;
    assert_eq!(with(HOST), 200);
    for host in ["", "localhost", "192.168.7.20", "kueche.local", "nachbar.rahmen.example", "rahmen.example", "k7q2m9.rahmen.example:443", "k7q2m9.rahmen.example.boese.example"] {
        assert_eq!(with(host), if host.is_empty() { 200 } else { 421 }, "{host}");
    }
    let twice = Request::new("GET", "/api/designs").header("Host", HOST).header("Host", "kueche.local").header("Cookie", &c);
    assert_eq!(away(&s, twice).status, 421);
    let absolute = Request::new("GET", "http://kueche.local/api/designs").header("Host", HOST).header("Cookie", &c);
    assert_eq!(away(&s, absolute).status, 421);
    // Im Heimnetz bleibt die Adresse fremd.
    assert_eq!(s.send(Request::new("GET", "/login").header("Host", HOST)).status, 421);
}

#[test]
fn headers_never_make_a_request_come_from_away_or_home() {
    let mut s = Server::start(Setup::default());
    s.sign_in();
    // Zu Hause ändert der Kopf der Zentrale nichts, auch nicht die Zählung.
    let try_home = |n: u8| {
        s.send(Request::new("POST", "/api/auth/login").json(&json!({ "password": "falsch" }))
            .header("X-Eink-Sender", &ip(n).to_string()).header("X-Forwarded-For", &ip(n).to_string())).status
    };
    assert_eq!((1..=6).map(try_home).collect::<Vec<_>>(), [401, 401, 401, 401, 401, 429]);
    let r = s.send(s.authed("GET", "/api/auth/status").header("X-Eink-Sender", "203.0.113.9"));
    assert_eq!(r.json(), json!({ "password_set": true, "authenticated": true, "hotspot": false, "away": false }));
    // Unterwegs öffnen Köpfe aus dem Heimnetz nichts.
    let r = Request::new("GET", "/api/device/wifi").header("Cookie", &s.cookie).header("X-Forwarded-For", "127.0.0.1")
        .header("X-Forwarded-Host", "localhost").header("X-Eink-Sender", "127.0.0.1").header("Forwarded", "for=127.0.0.1;host=localhost");
    assert_eq!(away(&s, r).status, 403);
}

#[test]
fn client_token_hotspot_and_cloud_mode_open_nothing() {
    let mut setup = Setup::default();
    setup.config.client_token = "client-token".into();
    setup.config.cloud = true;
    setup.config.cors_origins = vec!["https://freund.example".into()];
    let s = Server::start(setup);
    s.device.set_hotspot(true);
    let r = away(&s, Request::new("GET", "/settings").header("X-Client-Token", "client-token"));
    assert_eq!(r.status, 401);
    assert_eq!(away(&s, Request::new("GET", "/api/frame").header("X-Client-Token", "client-token")).status, 403);
    assert_eq!(away(&s, Request::new("GET", "/setup")).status, 403);
    assert_eq!(away(&s, Request::new("GET", "/")).header("location"), "/login");
    let r = away(&s, Request::new("GET", "/api/auth/status").header("Origin", "https://freund.example"));
    assert!(r.header("access-control-allow-origin").is_empty());
    assert_eq!(away(&s, Request::new("GET", "/api/peer/hello")).status, 403);
}

#[test]
fn writing_needs_the_own_page() {
    let (s, c) = signed_in();
    let post = |origin: &str, site: &str| {
        away(&s, Request::new("POST", "/api/trigger_refresh").header("Cookie", &c).header("Origin", origin).header("Sec-Fetch-Site", site)).status
    };
    assert_eq!((post(ORIGIN, ""), post("", "same-origin")), (200, 200));
    for (origin, site) in [
        ("", ""), ("", "none"), ("", "same-site"), ("", "cross-site"), ("null", "same-origin"),
        ("http://k7q2m9.rahmen.example", ""), ("https://nachbar.rahmen.example", "same-origin"), ("https://boese.example", ""),
        ("https://k7q2m9.rahmen.example:8443", ""), ("https://k7q2m9.rahmen.example.boese.example", ""), ("http://kueche.local", ""),
    ] {
        assert_eq!(post(origin, site), 403, "{origin} {site}");
    }
    // Auch die Anmeldung selbst.
    let r = away(&s, Request::new("POST", "/api/auth/login").json(&json!({ "password": PASSWORD })).header("Origin", "https://boese.example"));
    assert_eq!(r.status, 403);
}

#[test]
fn without_a_password_nothing_answers() {
    let s = Server::start(Setup { password: false, ..Setup::default() });
    for (method, path) in [("GET", "/"), ("GET", "/login"), ("GET", "/health"), ("GET", "/api/designs"), ("POST", "/api/auth/login"), ("POST", "/api/auth/setup"), ("GET", "/static/css/app.css")] {
        let r = away(&s, Request::new(method, path).header("Origin", ORIGIN).json(&json!({ "password": PASSWORD })));
        assert_eq!((r.status, r.json()["code"].clone()), (403, json!("password_first")), "{path}");
    }
    assert!(s.store.auth_hash().is_none());
    let r = s.call("PATCH", "/api/zentrale", json!({ "an": true }));
    assert_eq!((r.status, r.json()["code"].clone()), (409, json!("password_first")));
}

#[test]
fn guessing_is_counted_per_sender_and_never_locks_the_home() {
    let mut s = Server::start(Setup::default());
    let wrong = |n: u8| login(&s, "falsch", ip(n)).status;
    assert_eq!((0..6).map(|_| wrong(1)).collect::<Vec<_>>(), [401, 401, 401, 401, 401, 429]);
    assert_eq!(wrong(2), 401, "ein anderer Absender ist nicht betroffen");
    // Der gemeinsame Vorrat ist nach zwanzig Versuchen leer.
    let all = (10..60).filter(|&n| wrong(n) == 401).count();
    assert_eq!(all, 14);
    s.sign_in();
    assert_eq!(s.get("/api/designs").status, 200);
}

#[test]
fn answers_stay_out_of_shared_caches() {
    let (s, c) = signed_in();
    let get = |p: &str| away(&s, Request::new("GET", p).header("Cookie", &c));
    for p in ["/designer", "/login", "/favicon.ico", "/health", "/image/beispiel-1.jpg", "/font/Handschrift.ttf", "/api/media/images/thumb/beispiel-1.jpg", "/api/designs", "/settings", "/static/gibt-es-nicht.js"] {
        let r = get(p);
        let cache = r.header("cache-control");
        assert!(!cache.contains("public") && (cache.contains("private") || cache.contains("no-store")), "{p}: {cache}");
        assert_eq!(r.header("cross-origin-resource-policy"), "same-origin", "{p}");
        assert_eq!(r.header("x-content-type-options"), "nosniff", "{p}");
    }
    let html = get("/designer").text();
    let v = html.split("/static/v-").nth(1).unwrap().split('/').next().unwrap();
    assert!(get(&format!("/static/v-{v}/js/alles.js")).header("cache-control").contains("immutable"));
    // Zu Hause bleibt es, wie es war.
    assert_eq!(s.send(Request::new("GET", "/favicon.ico")).header("cache-control"), "public, max-age=604800");
}

#[test]
fn the_page_learns_where_it_is_and_not_the_wifi() {
    let (mut s, c) = signed_in();
    let get = |p: &str| away(&s, Request::new("GET", p).header("Cookie", &c)).json();
    assert_eq!(get("/api/auth/status")["away"], true);
    let net = get("/api/status")["net"].clone();
    assert!(net["ssid"].is_null() && net["ip"].is_null() && net["name"].is_string(), "{net}");
    assert_eq!(get("/api/zentrale")["zustand"], "off");
    s.sign_in();
    let r = s.call("PATCH", "/api/zentrale", json!({ "an": true, "server": "geraete.rahmen.example" }));
    assert_eq!((r.status, r.json()["an"].clone(), r.json()["zustand"].clone()), (200, json!(true), json!("connecting")));
}

#[test]
fn from_away_it_only_goes_off() {
    let (mut s, c) = signed_in();
    s.sign_in();
    let on = || s.get("/api/zentrale").json()["an"].clone();
    s.call("PATCH", "/api/zentrale", json!({ "an": true, "server": "geraete.rahmen.example" }));
    let post = |origin: &str, cookie: &str| away(&s, Request::new("POST", "/api/zentrale/off").header("Origin", origin).header("Cookie", cookie)).status;
    assert_eq!((post("https://boese.example", &c), post(ORIGIN, "")), (403, 401));
    std::thread::sleep(std::time::Duration::from_millis(1300));
    assert_eq!(on(), true);
    // Die Antwort kommt noch durch, erst danach ist Schluss.
    let q = http::Request::post("/api/zentrale/off").header("host", HOST).header("origin", ORIGIN).header("cookie", &c).body(axum::body::Body::empty()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let r = crate::answer_away(s.router.clone(), Via { host: HOST.into(), sender: ip(7) }, q).await;
        assert_eq!((r.status().as_u16(), on()), (200, json!(true)));
        for _ in 0..100 {
            if on() == false { break; }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });
    assert_eq!(on(), false);
    let r = away(&s, Request::new("PATCH", "/api/zentrale").json(&json!({ "an": true })).header("Origin", ORIGIN).header("Cookie", &c));
    assert_eq!((r.status, r.json()["code"].clone(), on()), (403, json!("nur_zuhause"), json!(false)));
}
