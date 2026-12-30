//! Fälle aus `middleware/auth_test.go` und `handlers/auth_test.go`, dazu
//! Host-Prüfung, Hotspot, Oberfläche und Zeitlimits.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use serde_json::json;

use super::support::*;

fn login(s: &Server, password: &str) -> Response {
    s.send(Request::new("POST", "/api/auth/login").json(&json!({ "password": password })))
}

#[test]
fn client_token_opens_only_the_client_endpoints() {
    let mut setup = Setup::default();
    setup.config.client_token = "client-token".into();
    let s = Server::start(setup);
    // Eine aufgelaufene Aktualisierung, damit niemand wartet.
    for (method, path) in [
        ("GET", "/settings"),
        ("GET", "/preview"),
        ("GET", "/api/refresh_status"),
        ("GET", "/api/frame"),
        ("POST", "/api/client_heartbeat"),
    ] {
        let with = |t: &str| s.send(Request::new(method, path).header("X-Client-Token", t));
        assert_eq!(with("client-token").status, 200, "{path}");
        assert_eq!(with("falsch").status, 401, "{path}");
        assert_eq!(with("").status, 401, "{path}");
    }
    // Ohne Cookie keine Herkunftsprüfung.
    let r = s.send(
        Request::new("POST", "/api/client_heartbeat")
            .header("X-Client-Token", "client-token")
            .header("Origin", "http://fremd.example"),
    );
    assert_eq!(r.status, 200);
    let r = s.send(Request::new("POST", "/update_settings").header("X-Client-Token", "client-token"));
    assert_eq!(r.status, 401, "kein Generalschlüssel");

    let closed = Server::start(Setup::default());
    let r = closed.send(Request::new("GET", "/settings").header("X-Client-Token", ""));
    assert_eq!(r.status, 401, "ohne eingestelltes Token zu");
}

#[test]
fn origin_check() {
    let s = Server::signed_in();
    let host = s.host();
    let cases: [(&[(&str, &str)], u16); 8] = [
        (&[("Origin", &format!("http://{host}"))], 200),
        (&[("Origin", &format!("https://{host}"))], 200),
        (&[("Origin", "http://boese.example")], 403),
        (&[("Origin", "null")], 403),
        (&[("Sec-Fetch-Site", "same-origin")], 200),
        (&[("Sec-Fetch-Site", "none")], 200),
        (&[("Sec-Fetch-Site", "same-site")], 403),
        (&[], 200),
    ];
    for (headers, want) in cases {
        let mut r = s.authed("POST", "/api/trigger_refresh");
        for (k, v) in headers {
            r = r.header(k, v);
        }
        assert_eq!(s.send(r).status, want, "{headers:?}");
    }
    let r = s.send(s.authed("GET", "/api/designs").header("Origin", "http://boese.example"));
    assert_eq!(r.status, 200, "Lesen prüft keine Herkunft");
    assert_eq!(r.header("access-control-allow-origin"), "");
}

#[test]
fn cloud_mode_lists_origins() {
    let mut setup = Setup::default();
    setup.config.cloud = true;
    setup.config.cors_origins = vec!["https://app.example.org".into()];
    let mut s = Server::start(setup);
    s.sign_in();
    let post = |origin: &str, host: &str| {
        s.send(s.authed("POST", "/api/trigger_refresh").header("Origin", origin).header("Host", host))
    };
    let ok = post("https://app.example.org", "rahmen.example.com");
    assert_eq!(ok.status, 200);
    assert_eq!(ok.header("access-control-allow-origin"), "https://app.example.org");
    assert_eq!(post("https://boese.example", "rahmen.example.com").status, 403);
    let pre = s.send(Request::new("OPTIONS", "/api/plan").header("Origin", "https://app.example.org"));
    assert_eq!(pre.status, 204);
    assert!(pre.header("access-control-allow-methods").contains("PUT"));
}

#[test]
fn options_never_reaches_the_routes() {
    let s = Server::start(Setup::default());
    let r = s.send(Request::new("OPTIONS", "/api/plan").header("Origin", "http://x.example"));
    assert_eq!((r.status, r.header("access-control-allow-origin")), (204, ""));
}

#[test]
fn foreign_host_names_are_refused() {
    let s = Server::signed_in();
    let get = |host: &str| s.send(Request::new("GET", "/health").header("Host", host)).status;
    for host in [
        "192.168.1.5:5000", "[fe80::1]:5000", "localhost", "rahmen", "rahmen.local:5000",
        "eink.fritz.box", "a.home.arpa", "Rahmen.LAN.",
    ] {
        assert_eq!(get(host), 200, "{host}");
    }
    for host in ["boese.example", "local.boese.example", "a.localx", "x@y", "[abc]"] {
        assert_eq!(get(host), 421, "{host}");
    }
    let mut empty = Request::new("GET", "/health");
    empty.headers.push(("Host".into(), String::new()));
    assert_eq!(s.send(empty).status, 421);
}

#[test]
fn without_password_open_unless_managed() {
    let open = Server::start(Setup { password: false, ..Setup::default() });
    assert_eq!(open.get("/api/designs").status, 200);
    assert_eq!(open.get("/designer").status, 200);
    let r = open.send(Request::new("POST", "/api/auth/setup")
        .header("Origin", "http://boese.example")
        .json(&json!({ "password": "uebernommen" })));
    assert_eq!(r.status, 403, "fremde Seite setzt kein Passwort");

    let mut setup = Setup { password: false, ..Setup::default() };
    setup.config.manage_device = true;
    let managed = Server::start(setup);
    assert_eq!(managed.get("/api/designs").status, 401);
    assert_eq!(managed.get("/designer").status, 302);
    assert_eq!(managed.get("/login").status, 200);
}

#[test]
fn hotspot_redirects_and_allows_setup() {
    let mut setup = Setup { password: false, ..Setup::default() };
    setup.config.manage_device = true;
    setup.config.hotspot_ip = [127, 0, 0, 1].into();
    let s = Server::start(setup);
    assert_eq!(s.get("/api/setup/state").status, 401, "ohne Hotspot nur mit Sitzung");
    s.device.set_hotspot(true);
    let r = s.send(Request::new("GET", "/hotspot-detect.html").header("Host", "captive.apple.com"));
    assert_eq!((r.status, r.header("location")), (302, "http://127.0.0.1/"));
    assert_eq!(s.get("/api/setup/state").status, 200);
    assert_eq!(s.get("/api/designs").status, 401, "alles andere braucht eine Sitzung");
    assert_eq!(s.send(Request::new("POST", "/api/setup/rescan")).status, 202);
    assert_eq!(s.device.calls(), ["rescan"]);

    // Hotspot an, aber Anfrage über eine andere Adresse.
    let mut setup = Setup { password: false, ..Setup::default() };
    setup.config.manage_device = true;
    let other = Server::start(setup);
    other.device.set_hotspot(true);
    assert_eq!(other.get("/api/setup/state").status, 401);
}

#[test]
fn setup_finish_stores_password_before_connecting() {
    let mut setup = Setup { password: false, ..Setup::default() };
    setup.config.manage_device = true;
    setup.config.hotspot_ip = [127, 0, 0, 1].into();
    let s = Server::start(setup);
    s.device.set_hotspot(true);
    let post = |body: serde_json::Value| s.send(Request::new("POST", "/api/setup/finish").json(&body));
    let wifi = json!({ "ssid": "Heimnetz", "password": "wlan-geheim" });
    assert_eq!(post(json!({ "wifi": wifi })).status, 400, "ohne Passwort");
    assert_eq!(post(json!({ "wifi": wifi, "password": "x", "timezone": "Mond/Krater" })).status, 400);
    assert!(s.device.calls().is_empty() && s.store.auth_hash().is_none());
    let whole = json!({ "wifi": wifi, "password": "rahmen-passwort", "name": "kueche", "holiday_state": "NI" });
    assert_eq!(post(whole).status, 202);
    let prefs = s.store.prefs();
    assert_eq!((prefs.device_name.as_str(), prefs.holiday_state.as_str()), ("kueche", "NI"));
    assert!(bcrypt::verify("rahmen-passwort", &s.store.auth_hash().unwrap()).unwrap());
    assert!(s.store.settings().setup_completed);
    assert_eq!(s.device.calls(), ["connect Heimnetz"]);
    // Ein zweiter Aufruf ändert das Passwort nicht.
    assert_eq!(post(json!({ "wifi": wifi, "password": "gekapert" })).status, 202);
    assert!(bcrypt::verify("rahmen-passwort", &s.store.auth_hash().unwrap()).unwrap());
}

#[test]
fn login_cookie_and_logout() {
    let s = Server::start(Setup::default());
    let r = login(&s, PASSWORD);
    assert_eq!(r.status, 200);
    let cookie = r.header("set-cookie").to_string();
    for part in ["eink_session=", "Path=/", "HttpOnly", "SameSite=Lax", "Max-Age=34560000"] {
        assert!(cookie.contains(part), "{cookie}");
    }
    assert!(!cookie.contains("Secure"));
    let value = cookie.split(';').next().unwrap();
    assert_eq!(value.len(), "eink_session=".len() + 43);
    assert_ne!(login(&s, PASSWORD).header("set-cookie"), cookie);

    let with = |m: &str, p: &str| s.send(Request::new(m, p).header("Cookie", value));
    assert_eq!(with("GET", "/api/auth/status").json()["authenticated"], true);
    let out = with("POST", "/api/auth/logout");
    assert!(out.header("set-cookie").contains("Max-Age=0"));
    assert_eq!(with("GET", "/api/designs").status, 401);

    let mut setup = Setup::default();
    setup.config.cookie_secure = true;
    assert!(login(&Server::start(setup), PASSWORD).header("set-cookie").ends_with("; Secure"));
}

#[test]
fn sessions_slide_expire_and_are_capped() {
    let mut s = Server::signed_in();
    let day = Duration::from_secs(24 * 3600);
    s.clock.advance(day * 170);
    assert_eq!(s.get("/api/designs").status, 200);
    s.clock.advance(day * 170);
    assert_eq!(s.get("/api/designs").status, 200, "gleitend");
    s.clock.advance(day * 181);
    assert_eq!(s.get("/api/designs").status, 401);

    s.sign_in();
    let first = s.cookie.clone();
    for _ in 0..32 {
        s.sign_in();
    }
    let r = s.send(Request::new("GET", "/api/designs").header("Cookie", &first));
    assert_eq!(r.status, 401, "höchstens 32");
    assert_eq!(s.get("/api/designs").status, 200);
}

#[test]
fn sign_in_survives_a_restart_but_not_a_new_password() {
    use crate::auth::Sessions;
    use axum::http::HeaderMap;
    use std::os::unix::fs::PermissionsExt;

    let s = Server::signed_in();
    let mut headers = HeaderMap::new();
    headers.insert("cookie", s.cookie.parse().unwrap());
    let now = eink_core::Clock::now(&*s.clock);
    let restart = || Sessions::new(s.store.clone()).check(&headers, now, true);
    assert!(restart());

    let path = s.store.dir().join("sessions.json");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    let token = s.cookie.split('=').nth(1).unwrap().split(';').next().unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains(token), "Schlüssel im Klartext");

    s.store.set_auth_hash("$2b$04$anders", false).unwrap();
    assert!(!restart(), "Passwort außerhalb geändert");
    std::fs::write(&path, b"kaputt").unwrap();
    assert!(!restart());
}

#[test]
fn go_hash_and_wrong_passwords() {
    let s = Server::start(Setup { password: false, ..Setup::default() });
    let r = login(&s, "x");
    assert_eq!((r.status, r.json()["message"].as_str()), (400, Some("no password set")));
    let hash = bcrypt::hash_with_result("aus-go", 4).unwrap().format_for_version(bcrypt::Version::TwoA);
    s.store.set_auth_hash(&hash, false).unwrap();
    assert_eq!(login(&s, "aus-go").status, 200);
    let r = login(&s, "falsch");
    assert_eq!((r.status, r.header("set-cookie")), (401, ""));
}

#[test]
fn setup_sets_the_first_password_once() {
    let s = Server::start(Setup { password: false, ..Setup::default() });
    let set = |p: &str| {
        s.send(Request::new("POST", "/api/auth/setup").json(&json!({ "password": p })))
    };
    assert_eq!(set("").status, 400);
    assert_eq!(set(&"x".repeat(73)).status, 400);
    let results: Vec<u16> = std::thread::scope(|scope| {
        let all: Vec<_> = ["a1", "b2", "c3"].map(|p| scope.spawn(move || set(p).status)).into();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(results.iter().filter(|&&r| r == 200).count(), 1, "{results:?}");
    assert_eq!(results.iter().filter(|&&r| r == 403).count(), 2, "{results:?}");
    let status = s.send(Request::new("GET", "/api/auth/status")).json();
    assert_eq!(status, json!({ "password_set": true, "authenticated": false, "hotspot": false, "reset": false, "setup": false, "name": "eink", "away": false }));
}

#[test]
fn rate_limit_for_login_and_setup() {
    let s = Server::start(Setup::default());
    for _ in 0..5 {
        assert_eq!(login(&s, "falsch").status, 401);
    }
    let r = login(&s, PASSWORD);
    assert_eq!((r.status, r.header("retry-after")), (429, "60"));
    // X-Forwarded-For hilft nicht.
    let r = s.send(Request::new("POST", "/api/auth/login")
        .header("X-Forwarded-For", "10.0.0.9")
        .json(&json!({ "password": PASSWORD })));
    assert_eq!(r.status, 429);
    s.clock.advance(Duration::from_secs(61));
    for _ in 0..4 {
        login(&s, "falsch");
    }
    assert_eq!(login(&s, PASSWORD).status, 200, "Erfolg setzt zurück");
    for _ in 0..5 {
        assert_eq!(login(&s, "falsch").status, 401);
    }
    let r = s.send(Request::new("POST", "/api/auth/setup").json(&json!({ "password": "x" })));
    assert_eq!(r.status, 429);
}

#[test]
fn assets_with_gzip_etag_and_policy() {
    let s = Server::signed_in();
    let plain = s.get("/static/js/alles.js");
    assert_eq!(plain.status, 200);
    assert_eq!(plain.header("content-type"), "text/javascript; charset=utf-8");
    assert_eq!(plain.header("content-encoding"), "");
    let gz = s.send(Request::new("GET", "/static/js/alles.js").header("Accept-Encoding", "gzip, br"));
    assert_eq!(gz.header("content-encoding"), "gzip");
    assert!(gz.body.starts_with(&[0x1f, 0x8b]) && gz.body.len() < plain.body.len());
    assert_ne!(gz.header("etag"), plain.header("etag"));
    let again = s.send(Request::new("GET", "/static/js/alles.js")
        .header("Accept-Encoding", "gzip")
        .header("If-None-Match", gz.header("etag")));
    assert_eq!((again.status, again.body.len()), (304, 0));

    for path in ["/designer", "/login", "/frames"] {
        let page = s.get(path);
        assert_eq!(page.status, 200);
        assert_eq!(
            page.header("content-security-policy"),
            "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
             img-src 'self' blob: data:; connect-src 'self'; manifest-src 'self'; form-action 'self'; \
             base-uri 'none'; frame-ancestors 'none'"
        );
        assert_eq!(page.header("x-content-type-options"), "nosniff");
    }
    let font = s.get("/static/css/fonts/atkinson.woff2");
    assert_eq!((font.status, font.header("content-type")), (200, "font/woff2"));
    assert_eq!(s.get("/static/js/core/README.md").status, 404);
    let icon = s.send(Request::new("GET", "/favicon.ico"));
    assert_eq!((icon.status, icon.header("content-type")), (200, "image/png"));
}

#[test]
fn the_built_page_loads_one_bundle_that_is_kept_until_the_next_version() {
    let s = Server::signed_in();
    let html = s.get("/designer").text();
    let v = html.split("/static/v-").nth(1).unwrap().split('/').next().unwrap().to_string();
    // Ein Skript, davor die deutschen Texte, und ein Stil, alles unter der Kennung.
    assert_eq!(html.matches("<script").count(), 2, "{html}");
    assert!(html.find("js/texte-de.js\" defer") < html.find("js/alles.js"), "{html}");
    assert!(html.contains(&format!("src=\"/static/v-{v}/js/alles.js\"")));
    assert!(html.contains(&format!("href=\"/static/v-{v}/css/alles.css\"")));
    assert_eq!(html.matches("/static/").count(), html.matches("/static/v-").count());
    assert_eq!(s.get("/designer").header("cache-control"), "no-cache");

    let js = s.get(&format!("/static/v-{v}/js/alles.js"));
    assert_eq!((js.status, js.header("cache-control")), (200, "public, max-age=31536000, immutable"));
    let js = js.text();
    assert!(js.contains("all[\"js/pages/editor.js\"]"));
    assert!(!js.lines().any(|l| l.starts_with("import ") || l.starts_with("export ")));
    // Vorlagen lädt die Oberfläche einzeln, alle müssen da sein.
    for t in s.get(&format!("/static/v-{v}/templates/index.json")).json().as_array().unwrap() {
        let dir = t["dir"].as_str().map_or(String::new(), |d| format!("{d}/"));
        let one = s.get(&format!("/static/v-{v}/templates/{dir}{}.json", t["id"].as_str().unwrap()));
        assert!(one.status == 200 && one.json()["elements"].is_array(), "{t}");
    }

    // Nach einem Update gibt es die alte Fassung nicht mehr, nie ein Gemisch.
    assert_eq!(s.get("/static/v-0000000000000000/js/alles.js").status, 404);
    assert_eq!(s.get("/static/js/alles.js").header("cache-control"), "no-cache");
}

#[test]
fn page_pictures_are_kept_by_version_and_checked_otherwise() {
    let s = Server::signed_in();
    let file = std::env::temp_dir().join(format!("eink-web-thumb-{}.png", std::process::id()));
    std::fs::write(&file, png(4, 4, 1)).unwrap();
    s.engine.set_thumb("design:d-1", "aa-0", file.clone());
    let want = "%5B%22design:d-1%22,%22photo:x.jpg%22%5D";
    let list = s.get(&format!("/api/thumbs?want={want}")).json();
    assert_eq!(list, json!({"items": {"design:d-1": {"v": "aa-0", "fresh": true}}}));
    assert_eq!(s.engine.wanted(), ["design:d-1", "photo:x.jpg"]);
    assert_eq!(s.get("/api/thumbs?want=x").status, 400);

    let exact = s.get("/api/thumbs/image?page=design:d-1&v=aa-0");
    assert_eq!((exact.status, exact.header("content-type")), (200, "image/png"));
    assert_eq!(exact.header("cache-control"), "private, max-age=31536000, immutable");
    // Eine alte Adresse bekommt das neueste Bild, aber nicht für immer.
    let old = s.get("/api/thumbs/image?page=design:d-1&v=alt");
    assert_eq!((old.status, old.header("cache-control")), (200, "private, no-cache"));
    let again = s.send(
        s.authed("GET", "/api/thumbs/image?page=design:d-1").header("If-None-Match", old.header("etag")),
    );
    assert_eq!(again.status, 304);
    let none = s.get("/api/thumbs/image?page=photo:x.jpg&v=");
    assert_eq!((none.status, none.json()["code"].as_str().unwrap().to_string()), (404, "pending".into()));
    assert_eq!(s.send(Request::new("GET", "/api/thumbs")).status, 401);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn shown_image_uses_its_hash_as_etag() {
    let s = Server::signed_in();
    let first = s.get("/api/shown.png");
    assert_eq!(first.status, 200);
    let r = s.send(s.authed("GET", "/api/shown.png").header("If-None-Match", first.header("etag")));
    assert_eq!(r.status, 304);
    s.engine.set_shown(None);
    assert_eq!(s.get("/api/shown.png").status, 404);
    let r = s.get("/api/frame");
    assert_eq!(r.header("x-eink-mode"), "mono");
    assert_eq!(r.header("x-eink-next"), "60");
    assert!(r.header("x-eink-live").starts_with("[{"));
}

#[test]
fn slow_connections_do_not_block_others() {
    let s = Server::start(Setup::default());
    let slow: Vec<_> = (0..20)
        .map(|_| {
            let mut c = s.connect();
            c.write_all(b"GET /health HTTP/1.1\r\nHost: loc").unwrap();
            c
        })
        .collect();
    let started = Instant::now();
    assert_eq!(s.send(Request::new("GET", "/health")).status, 200);
    assert!(started.elapsed() < Duration::from_secs(2));

    // Stockender Kopf und stockender Körper werden nach 15 s getrennt.
    let mut body = s.connect();
    write!(
        body,
        "POST /api/auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Length: 50\r\n\r\n{{"
    )
    .unwrap();
    let mut head = slow.into_iter().next().unwrap();
    let mut rest = Vec::new();
    head.read_to_end(&mut rest).unwrap();
    let waited = started.elapsed();
    assert!(rest.is_empty());
    assert!(waited > Duration::from_secs(13) && waited < Duration::from_secs(25), "{waited:?}");
    let r = Response::read(&mut body);
    assert_eq!(r.status, 408);
}

/// `.box` kann jeder kaufen: Ein solcher Name darf den Rahmen nicht erreichen.
#[test]
fn only_names_nobody_can_buy_count_as_local() {
    use crate::guard::local_host;
    for bad in ["evil.box", "a.evil.box:80", "evilfritz.box", "fritz.box.example", "evil.com", "evil.box."] {
        assert!(!local_host(bad, &[]), "{bad}");
    }
    for good in ["rahmen.fritz.box", "RAHMEN.Fritz.Box:5000", "rahmen.local", "rahmen", "192.168.7.8", "rahmen.lan", "[fe80::1]:80"] {
        assert!(local_host(good, &[]), "{good}");
    }
    assert!(local_host("mein.box", &["mein.box".into()]), "eigens freigegeben");
}

/// `eink.local` ist nur der Einstieg, gearbeitet wird unter dem eigenen Namen.
#[test]
fn the_shared_name_only_leads_to_the_own_one() {
    let mut s = Server::signed_in();
    // Ein Rahmen allein zu Hause.
    s.state.peers = std::sync::Arc::new(Alone);
    s.reload();
    s.sign_in();
    let port = s.addr.port();
    let at = |s: &Server, m: &str, p: &str, host: &str| s.send(s.authed(m, p).header("Host", host));

    for (path, host) in [
        ("/", "eink.local"), ("/designer?a=1&b=%2F", "eink.local:80"), ("/login", "EINK.local."),
        ("/static/css/app.css", "eink.local"), ("//boese.example/x", "eink.local"), ("/@boese.example", "eink.local:9999"),
    ] {
        let r = at(&s, "GET", path, host);
        assert_eq!((r.status, r.header("cache-control")), (302, "no-store"), "{path}");
        assert_eq!(r.header("location"), format!("http://kueche.local:{port}{path}"), "Host und Anschluss nie aus der Anfrage");
    }
    assert_eq!(at(&s, "HEAD", "/designer", "eink.local").status, 302);

    // Nichts speichern, nichts abfragen, auch nicht angemeldet und mit passender Herkunft.
    for (m, p) in [
        ("POST", "/api/auth/login"), ("POST", "/update_settings"), ("DELETE", "/api/designs/d-advent"), ("PUT", "/api/plan"),
        ("POST", "/"), ("GET", "/api/status"), ("GET", "/api/neighbours"), ("GET", "/settings"), ("GET", "/api/peer/hello"), ("POST", "/api/peer/pair"),
    ] {
        let r = s.send(s.authed(m, p).header("Host", "eink.local").header("Origin", "http://eink.local"));
        assert_eq!((r.status, r.json()["code"].as_str().unwrap()), (421, "entry_only"), "{m} {p}");
        assert!(r.header("location").is_empty());
    }
    assert_eq!(s.get("/api/designs/d-advent").status, 200, "noch da");

    // Ähnliche und fremde Namen führen nirgendwohin.
    for host in ["eink.local.boese.example", "xeink.local.example", "boese.example", "eink.local@boese.example", "eink.local/boese"] {
        let r = at(&s, "GET", "/", host);
        assert_eq!((r.status, r.header("location")), (421, ""), "{host}");
    }
    // Der eigene Name und die Adresse bleiben, wie sie sind: keine Schleife.
    for host in ["kueche.local", "127.0.0.1", "eink.fritz.box"] {
        assert_eq!(at(&s, "GET", "/designer", host).status, 200, "{host}");
    }

    // Im Hotspot gibt es nur diesen Rahmen und vielleicht keine Namen.
    for own in [false, true] {
        // Der Dauerbetrieb schaltet in der Attrappe den Hotspot mit um.
        s.device.set_own(own);
        s.device.set_hotspot(true);
        assert_eq!(at(&s, "GET", "/designer", "eink.local").status, 200, "{own}");
        assert_eq!(at(&s, "GET", "/api/status", "eink.local").status, 200, "{own}");
    }
    s.device.set_own(false);
    s.device.set_hotspot(false);

    // avahi kennt den eigenen Namen gerade nicht: an die Adresse, an der es ankam.
    s.state.peers = std::sync::Arc::new(eink_core::FakePeers { own_host: None, ..Default::default() });
    s.reload();
    let r = at(&s, "GET", "/designer", "eink.local");
    assert_eq!((r.status, r.header("location")), (302, &*format!("http://{}/designer", s.addr)));
}

/// Gibt es weitere Rahmen, führt die Startseite von `eink.local` zur Auswahl. Alles andere bleibt.
#[test]
fn the_shared_name_lets_you_choose_between_several() {
    let mut s = Server::signed_in();
    let port = s.addr.port();
    let to = |r: &Response| (r.status, r.header("location").to_string());
    let choice = (302, format!("http://kueche.local:{port}/frames"));
    let start = |s: &Server| Request::new("GET", "/").header("Host", "eink.local").header("Cookie", &s.cookie);

    // Angemeldet oder nicht: Die Sitzung gilt je Hostname, hier zählt sie nie.
    assert_eq!(to(&s.send(start(&s))), choice);
    assert_eq!(to(&s.send(Request::new("GET", "/").header("Host", "EINK.local.:80"))), choice);
    assert_eq!(to(&s.send(Request::new("HEAD", "/").header("Host", "eink.local"))), choice);
    assert_eq!(s.send(start(&s)).header("cache-control"), "no-store");

    // Tiefe Links und alles andere wie bisher.
    for path in ["/designer", "/login", "/health", "/?x=1", "//", "/frames", "/static/css/icon.svg"] {
        let r = s.send(Request::new("GET", path).header("Host", "eink.local"));
        assert_eq!(to(&r), (302, format!("http://kueche.local:{port}{path}")));
    }
    let r = s.send(Request::new("POST", "/").header("Host", "eink.local"));
    assert_eq!((r.status, r.json()["code"].as_str().unwrap()), (421, "entry_only"));
    // Unter dem eigenen Namen gibt es keine Auswahl.
    assert_eq!(to(&s.send(s.authed("GET", "/").header("Host", "kueche.local"))), (302, "/designer".into()));

    // Die Seite steht jedem im Heimnetz offen und nennt selbst niemanden.
    s.store.edit_prefs(|p| p.device_name = "Küche".into()).unwrap();
    let r = s.send(Request::new("GET", "/frames").header("Host", "kueche.local"));
    assert!(r.status == 200 && !r.text().contains("Flur") && !r.text().contains("Küche"), "{}", r.text());

    // Eine fremde Seite erfährt nichts und stößt keine Suche an.
    let foreign = s.send(start(&s).header("Sec-Fetch-Site", "cross-site"));
    assert_eq!(to(&foreign), (302, format!("http://kueche.local:{port}/")));

    // Im Hotspot gibt es nur diesen Rahmen.
    s.device.set_hotspot(true);
    assert!(!s.send(start(&s)).header("location").contains("/frames"));
    s.device.set_hotspot(false);

    // Ohne eigenen Namen über die Adresse.
    s.state.peers = std::sync::Arc::new(eink_core::FakePeers { own_host: None, ..Default::default() });
    s.reload();
    assert_eq!(to(&s.send(start(&s))), (302, format!("http://{}/frames", s.addr)));
}
