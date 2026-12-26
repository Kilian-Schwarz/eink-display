//! Das fertige Programm mit der Zentrale an, aber nicht erreichbar: Zu Hause
//! geht dabei alles weiter.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const PASSWORD: &str = "geheim-und-lang";

struct Program(Child, PathBuf);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

/// Eine Anfrage aus dem Heimnetz: Status, Cookie, Körper.
fn home(port: u16, method: &str, path: &str, cookie: &str, body: Value) -> (u16, String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body = if method == "GET" { String::new() } else { body.to_string() };
    write!(s, "{method} {path} HTTP/1.1\r\nHost: localhost:{port}\r\nCookie: {cookie}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut all = Vec::new();
    s.read_to_end(&mut all).unwrap();
    let all = String::from_utf8_lossy(&all).into_owned();
    let (head, body) = all.split_once("\r\n\r\n").unwrap();
    let set = head.lines().find_map(|l| l.strip_prefix("set-cookie: ")).unwrap_or("").split(';').next().unwrap();
    (head[9..12].parse().unwrap(), set.into(), body.into())
}

#[test]
fn off_by_default_and_home_stays_fast_without_a_server() {
    let dir = std::env::temp_dir().join(format!("eink-unterwegs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (port, far) = (free(), free());
    let child = Command::new(env!("CARGO_BIN_EXE_eink"))
        .args(["serve", "--data", dir.to_str().unwrap(), "--port", &port.to_string(), "--panel", "none"])
        .env_clear().env("TZ", "Europe/Berlin").env("EINK_ZENTRALE_TAKT", "20").stdin(Stdio::null()).spawn().unwrap();
    let _program = Program(child, dir.clone());
    let end = Instant::now() + Duration::from_secs(60);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < end, "startet nicht");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Hinter diesem Anschluss hört niemand.
    let server = format!("geraete.localhost:{far}");

    // Ohne Passwort geht es nicht an, und ab Werk gibt es nichts.
    let r = home(port, "PATCH", "/api/zentrale", "", json!({ "an": true, "server": server }));
    assert!(r.0 == 409 && r.2.contains("password_first"), "{r:?}");
    assert_eq!(home(port, "POST", "/api/auth/setup", "", json!({ "password": PASSWORD })).0, 200);
    let me = home(port, "POST", "/api/auth/login", "", json!({ "password": PASSWORD })).1;
    let status = || -> Value { serde_json::from_str(&home(port, "GET", "/api/zentrale", &me, json!({})).2).unwrap() };
    assert_eq!(status()["zustand"], "off");
    assert!(!dir.join("zentrale.json").exists());

    assert_eq!(home(port, "PATCH", "/api/zentrale", &me, json!({ "an": true, "server": server })).0, 200);
    let end = Instant::now() + Duration::from_secs(40);
    while status()["zustand"] != "waiting" {
        assert!(Instant::now() < end, "{}", status());
        std::thread::sleep(Duration::from_millis(50));
    }
    let begin = Instant::now();
    for path in ["/health", "/api/designs", "/api/status", "/designer"] {
        assert_eq!(home(port, "GET", path, &me, json!({})).0, 200, "{path}");
    }
    assert!(begin.elapsed() < Duration::from_secs(2), "{:?}", begin.elapsed());

    let v: Value = serde_json::from_str(&home(port, "PATCH", "/api/zentrale", &me, json!({ "an": false })).2).unwrap();
    assert_eq!(v["zustand"], "off");
}
