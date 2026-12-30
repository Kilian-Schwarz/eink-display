//! Fernzugriff: Wächter über das VPN und die Endpunkte. Das VPN ist hier die
//! Schleifenadresse, die der Attrappe als Tunnel genannt wird.

use std::time::{Duration, Instant};

use eink_core::RemoteProvider::{Netbird, Tailscale};
use eink_device::remote::Interface;
use serde_json::{json, Value};

use super::support::*;

const NAME: &str = "kueche.netbird.cloud";

fn tunnel(s: &Server) {
    s.remote.edit(|r| {
        r.interfaces = vec![Interface { name: "wt0".into(), address: [127, 0, 0, 1].into(), prefix: 16, tunnel: true }];
    });
}

fn open(password: bool) -> Server {
    let s = Server::start(Setup { password, ..Setup::default() });
    s.remote.set(Netbird, "eigen", true);
    s
}

fn with_host(s: &Server, path: &str, host: &str) -> u16 {
    s.send(s.authed("GET", path).header("Host", host)).status
}

#[test]
fn own_vpn_name_only_through_the_vpn() {
    let s = open(true);
    assert_eq!(with_host(&s, "/login", NAME), 421, "aus dem Heimnetz bleibt der Name fremd");
    tunnel(&s);
    assert_eq!(with_host(&s, "/login", NAME), 200);
    assert_eq!(with_host(&s, "/login", &format!("{}:80", NAME.to_uppercase())), 200);
    for other in ["flur.netbird.cloud", "boese.example", "netbird.cloud", "x.kueche.netbird.cloud", "kueche.netbird.cloud.boese.example"] {
        assert_eq!(with_host(&s, "/login", other), 421, "{other}");
    }
    assert_eq!(with_host(&s, "/api/designs", NAME), 401, "Anmeldung bleibt Pflicht");
}

#[test]
fn foreign_pages_stay_out() {
    let mut s = open(true);
    tunnel(&s);
    s.sign_in();
    let post = |origin: &str| {
        s.send(s.authed("POST", "/api/remote/disconnect").header("Host", NAME).header("Origin", origin)).status
    };
    assert_eq!(post("http://flur.netbird.cloud"), 403);
    assert_eq!(post("http://boese.example"), 403);
    assert_eq!(post(&format!("http://{NAME}")), 202);
}

#[test]
fn no_password_no_remote_access() {
    let s = open(false);
    assert_eq!(s.get("/api/designs").status, 200, "zu Hause wie bisher");
    tunnel(&s);
    for path in ["/", "/login", "/designer", "/api/designs", "/api/auth/status", "/static/css/icon.svg"] {
        let r = s.get(path);
        assert_eq!(r.status, 403, "{path}");
        assert!(r.text().contains("Passwort"), "{path}");
    }
    let r = s.send(Request::new("POST", "/api/auth/setup").json(&json!({ "password": PASSWORD })));
    assert_eq!(r.status, 403, "niemand setzt es von außen");
    assert!(s.store.auth_hash().is_none());
}

/// Wer über das VPN kommt, erfährt nichts über die anderen Rahmen zu Hause.
#[test]
fn neighbours_are_not_told_over_the_vpn() {
    let s = open(true);
    assert_eq!(s.get("/api/neighbours").status, 200);
    let entry = || s.send(s.authed("GET", "/").header("Host", "eink.local"));
    assert!(entry().header("location").ends_with("/frames"));
    tunnel(&s);
    assert_eq!(s.get("/api/neighbours").status, 404);
    // Auch nicht, dass es überhaupt welche gibt.
    let r = entry();
    assert_eq!((r.status, r.header("location")), (302, &*format!("http://{}/", s.addr)));
}

#[test]
fn setting_it_up_needs_password_and_session() {
    let s = Server::start(Setup { password: false, ..Setup::default() });
    let r = s.call("POST", "/api/remote/connect", json!({ "provider": "netbird" }));
    assert_eq!((r.status, r.json()["code"].clone()), (409, json!("password_first")));

    let s = Server::start(Setup::default());
    for (method, path) in [
        ("GET", "/api/remote"),
        ("GET", "/api/remote/qr/login"),
        ("POST", "/api/remote/connect"),
        ("POST", "/api/remote/disconnect"),
        ("POST", "/api/remote/remove"),
    ] {
        assert_eq!(s.send(Request::new(method, path).json(&json!({}))).status, 401, "{path}");
    }
}

fn until(s: &Server, state: &str) -> Value {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let v = s.get("/api/remote").json();
        if v["state"] == state {
            return v;
        }
        assert!(Instant::now() < end, "{v}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn whole_way() {
    let s = Server::signed_in();
    assert_eq!(s.get("/api/remote").json()["state"], "none");
    assert_eq!(s.get("/api/remote/qr/login").status, 404);
    s.remote.edit(|r| r.login = Some("https://login.example.org/a/1".into()));
    // Den Namen bestimmt der Rahmen, nicht die Anfrage.
    let r = s.call("POST", "/api/remote/connect", json!({ "provider": "tailscale", "name": "boese" }));
    assert_eq!(r.status, 202, "{}", r.text());
    assert_eq!(until(&s, "login")["login_url"], "https://login.example.org/a/1");
    let qr = s.get("/api/remote/qr/login");
    assert_eq!((qr.status, qr.header("content-type")), (200, "image/svg+xml"));
    s.remote.proceed();
    let v = until(&s, "connected");
    assert_eq!((&v["address"], &v["managed"], &v["here"]), (&json!("100.90.1.2"), &json!(true), &json!(false)));
    assert_eq!(s.get("/api/remote/qr/address").status, 200);
    assert_eq!(s.get("/api/remote/qr/anderes").status, 404);
    s.remote.edit(|r| assert!(!r.runs[1].1.as_ref().unwrap().contains("boese")));
    assert_eq!(s.call("POST", "/api/remote/remove", json!({})).status, 202);
    until(&s, "none");
}

#[test]
fn keys_never_come_back() {
    let s = Server::signed_in();
    let key = "ABCDEF12-3456-7890-ABCD-EF1234567890";
    s.remote.edit(|r| r.fail.insert("tailscale-connect", "bad_key"));
    let r = s.call("POST", "/api/remote/connect", json!({ "provider": "tailscale", "key": key }));
    assert!(r.status == 202 && !r.text().contains(key));
    let v = until(&s, "off");
    assert_eq!(v["problem"]["code"], "bad_key");
    assert!(!v.to_string().contains(key));
    let bad = s.call("POST", "/api/remote/connect", json!({ "provider": "tailscale", "key": "geheim; reboot" }));
    assert!(bad.status == 400 && !bad.text().contains("geheim"));
    s.remote.set(Tailscale, "fremd", true);
}
