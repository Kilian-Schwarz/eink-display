//! Gegen einen nachgebauten Home-Assistant-Server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use eink_core::{HassConfig, Store};

use super::*;

/// Antwortet auf jede Anfrage mit `answer(Kopf)` und merkt sich die Köpfe.
fn server(answer: impl Fn(&str) -> (u16, String) + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            log.lock().unwrap().push(head.clone());
            let (status, text) = answer(&head);
            let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
        }
    });
    (base, seen)
}

fn directory(base: &str) -> (HassDirectory, std::path::PathBuf) {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("eink-hass-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir).unwrap();
    store.set_hass(&HassConfig { base_url: base.into(), token: "geheim-token".into() }).unwrap();
    (HassDirectory::new(store), dir)
}

fn big() -> String {
    let states: Vec<String> = (0..3000)
        .map(|i| {
            let (domain, state) = match i % 6 {
                0 => ("sensor", "21.5"),
                1 => ("person", "home"),
                2 => ("light", "on"),
                3 => ("device_tracker", "not_home"),
                4 => ("alarm_control_panel", "disarmed"),
                _ => ("sensor", "unavailable"),
            };
            format!(
                r#"{{"entity_id":"{domain}.g{i:04}","state":"{state}","attributes":{{"friendly_name":"Gerät {i:04}","unit_of_measurement":"°C","options":["a","b"],"extra":{{"x":"{}"}}}},"context":{{"id":"abc"}}}}"#,
                "y".repeat(700)
            )
        })
        .collect();
    format!("[{}]", states.join(","))
}

#[test]
fn many_devices_are_filtered_with_rooms_and_the_token_stays_in_the_header() {
    let all = big();
    assert!(all.len() > 2 << 20);
    let (base, seen) = server(move |head| {
        if head.starts_with("POST /api/template") {
            (200, "Wohnzimmer\tsensor.g0000,sensor.g0006\nFlur\tperson.g0001\n".into())
        } else {
            (200, all.clone())
        }
    });
    let (hass, dir) = directory(&base);
    let temps = hass.list("temperature").unwrap();
    assert_eq!(temps.len(), 500);
    assert_eq!((temps[0].id.as_str(), temps[0].area.as_str(), temps[0].unit.as_str()), ("sensor.g0000", "Wohnzimmer", "°C"));
    assert_eq!(hass.list("presence").unwrap().len(), 1000);
    assert_eq!(hass.list("alarm").unwrap().len(), 500);
    assert!(!format!("{temps:?}").contains("geheim"));
    for head in seen.lock().unwrap().iter() {
        assert!(head.to_ascii_lowercase().contains("authorization: bearer geheim-token"));
        assert!(!head.lines().next().unwrap().contains("geheim"));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rooms_are_optional_and_errors_are_plain() {
    let (base, _) = server(|head| if head.starts_with("POST") { (401, "nein".into()) } else { (200, r#"[{"entity_id":"person.a","state":"home"}]"#.into()) });
    let (hass, dir) = directory(&base);
    assert_eq!(hass.list("presence").unwrap()[0].area, "");
    std::fs::remove_dir_all(dir).unwrap();

    for (status, body, code) in [(401, "", "hass_token"), (404, "", "hass_address"), (500, "", "hass_error"), (200, "<html>", "hass_offline"), (302, "", "hass_error")] {
        let (base, _) = server(move |_| (status, body.to_string()));
        let (hass, dir) = directory(&base);
        let e = hass.list("alarm").unwrap_err();
        assert_eq!((e.code, e.status), (code, 502), "{status}");
        std::fs::remove_dir_all(dir).unwrap();
    }
    let (hass, dir) = directory("http://127.0.0.1:1");
    let hass = hass.with_timeouts(Timeouts::default());
    assert_eq!(hass.list("alarm").unwrap_err().code, "hass_offline");
    // Ein Server ohne TLS unter einer https-Adresse.
    let (base, _) = server(|_| (200, "[]".into()));
    let (tls, dir2) = directory(&base.replace("http://", "https://"));
    let e = tls.list("alarm").unwrap_err();
    assert!(e.code == "hass_certificate" || e.code == "hass_offline", "{}", e.code);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(dir2).unwrap();
}

#[test]
fn a_certificate_problem_has_its_own_words() {
    assert_eq!(problem(&FetchError::Offline, "sichere Verbindung (Zertifikat) abgelehnt").code, "hass_certificate");
    let (hass, dir) = directory("");
    assert_eq!(hass.list("alarm").unwrap_err().code, "hass_missing");
    std::fs::remove_dir_all(dir).unwrap();
}
