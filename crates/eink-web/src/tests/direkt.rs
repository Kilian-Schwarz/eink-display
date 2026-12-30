//! Direkte Verbindung über den echten Router: gleiche Rechte wie über den Server.

use std::time::Duration;

use axum::http;
use eink_direkt::gegenstelle::*;
use eink_tunnel::direkt::{Anfrage, Antwort};
use eink_tunnel::routen::ROUTEN;
use eink_tunnel::stand::Art;
use serde_json::{json, Value};

use super::away::{away, with_guests, HOST};
use super::support::{Request, Server, Setup};
use crate::away::HOME;
use crate::gaeste::Rolle;
use crate::{Config, Via};

const S: Duration = Duration::from_secs(1);

fn laufen<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

/// Eine Frage des Servers, im selben Ablauf wie die Verbindung.
async fn server(s: &Server, m: &str, p: &str, sitzung: &str, body: Vec<u8>, vorraum: bool) -> (u16, Value) {
    let q = http::Request::builder().method(m).uri(p).header("host", HOST).header("content-type", "application/json").header("x-eink-sitzung", sitzung);
    let q = q.body(axum::body::Body::from(body)).unwrap();
    let (kopf, b) = crate::answer_away(s.router.clone(), Via { host: HOST.into(), vorraum }, q).await.into_parts();
    (kopf.status.as_u16(), serde_json::from_slice(&axum::body::to_bytes(b, 1 << 20).await.unwrap()).unwrap_or_default())
}

async fn verabreden(s: &Server, t: &str, a: &Anfrage) -> (u16, Value) {
    server(s, "POST", "/leitung/direkt", t, serde_json::to_vec(a).unwrap(), false).await
}

async fn auf(s: &Server, t: &str) -> (Browser, Antwort) {
    let (mut b, a) = Browser::neu().await;
    let (status, v) = verabreden(s, t, &a).await;
    assert_eq!(status, 200, "{v}");
    let r: Antwort = serde_json::from_value(v).unwrap();
    b.antwort(&r);
    assert!(b.bis(10 * S, |b| b.offen).await);
    (b, r)
}

fn drei() -> (Server, Vec<String>) {
    let (mut s, t) = with_guests(Setup::default(), &[(1, Art::Neu), (2, Art::Dazu), (3, Art::Dazu)]);
    let r = away(&s, Request::new("POST", "/leitung/rolle").json(&json!({ "person": "03".repeat(16), "rolle": Rolle::Gast })));
    assert_eq!(r.status, 200);
    s.sign_in();
    (s, t)
}

fn formular(name: &str, inhalt: &[u8]) -> Vec<u8> {
    let mut b = format!("--r\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n").into_bytes();
    b.extend(inhalt);
    b.extend(b"\r\n--r--\r\n");
    b
}

const FORM: Option<&str> = Some("multipart/form-data; boundary=r");
const JSON: Option<&str> = Some("application/json");

#[test]
fn only_known_sessions_get_a_connection() {
    let (s, t) = drei();
    laufen(async {
        let (_b, a) = Browser::neu().await;
        for fremd in ["", "x", &"0".repeat(64), s.cookie.split_once('=').unwrap().1] {
            let (status, v) = verabreden(&s, fremd, &a).await;
            assert_eq!((status, v["code"].as_str()), (401, Some("kennt_dich_nicht")), "{fremd}");
        }
        let text = serde_json::to_vec(&a).unwrap();
        assert_eq!(server(&s, "POST", "/leitung/direkt", &t[0], text.clone(), true).await.0, 403, "im Vorraum");
        assert_eq!(server(&s, "GET", "/leitung/direkt", &t[0], text, false).await.0, 403);
        for schlecht in [&b""[..], b"{}", b"[]", &[b' '; 5000]] {
            assert_eq!(server(&s, "POST", "/leitung/direkt", &t[0], schlecht.to_vec(), false).await.0, 400);
        }
        // Zu Hause gibt es den Weg nicht.
        let r = s.send(s.authed("POST", "/leitung/direkt").json(&json!(a)));
        assert!(r.status == 403 || r.status == 404, "{}", r.status);

        let (_b, r) = auf(&s, &t[0]).await;
        let weiter = format!("/leitung/direkt/{}/weiter", r.id);
        assert_eq!(server(&s, "POST", &weiter, &t[0], Vec::new(), false).await.0, 204);
        assert_eq!(server(&s, "POST", &weiter, &t[1], Vec::new(), false).await.0, 404);
        assert_eq!(server(&s, "POST", &weiter, "x", Vec::new(), false).await.0, 401);
        for id in ["0123456789abcdef", "x", "0123456789ABCDEF"] {
            assert_eq!(server(&s, "POST", &format!("/leitung/direkt/{id}/weiter"), &t[0], Vec::new(), false).await.0, 404);
        }
        assert_eq!(server(&s, "GET", "/leitung/stand", "", Vec::new(), false).await.1["direkt"], 1);
        assert_eq!(server(&s, "GET", "/leitung/stand", "", Vec::new(), true).await.1["direkt"], Value::Null);
    });
}

#[test]
fn the_switch_turns_it_off() {
    let config = Config { bcrypt_cost: 4, direkt: false, ..Config::default() };
    let (s, t) = with_guests(Setup { config, ..Setup::default() }, &[(1, Art::Neu)]);
    laufen(async {
        let (_b, a) = Browser::neu().await;
        let (status, v) = verabreden(&s, &t[0], &a).await;
        assert_eq!((status, v["code"].as_str()), (404, Some("direkt_aus")));
        assert_eq!(server(&s, "GET", "/leitung/stand", "", Vec::new(), false).await.1["direkt"], Value::Null);
    });
}

/// Alles, was es nur zu Hause gibt, und alle Fragen des Servers.
#[test]
fn what_stays_at_home_stays_there() {
    let (s, t) = drei();
    laufen(async {
        let (mut b, _) = auf(&s, &t[0]).await;
        let leitung = ["stand", "vorstellen", "entfernen", "rolle", "abmelden", "abschied", "ausweis", "leben", "einladung", "diagnose", "direkt"];
        let wege = HOME.iter().flat_map(|(p, ms)| ms.split(' ').map(|m| (m.to_string(), p.to_string())));
        let wege = wege.chain(leitung.iter().flat_map(|w| ["GET", "POST"].map(|m| (m.to_string(), format!("/leitung/{w}")))));
        for (m, p) in wege {
            let p = p.replace("{*path}", "css/app.css").replace("{what}", "login").replace("{id}", "x1").replace("{f}", "x1.png");
            let e = b.fragen(&m, &p, if m == "GET" { None } else { JSON }, if m == "GET" { b"" } else { b"{}" }).await.unwrap_or_else(|| panic!("{m} {p}"));
            // `/api/designs/active` und Ähnliches trifft auch das Muster `/api/designs/{id}`; dann entscheidet der Router.
            assert!(e.status == 403 && e.json()["code"] == "nur_zuhause", "{m} {p}: {} {}", e.status, e.json());
        }
        assert!(s.store.auth_hash().is_some());
    });
}

#[test]
fn answers_are_the_same_as_through_the_server() {
    let (s, t) = drei();
    laufen(async {
        let (mut b, _) = auf(&s, &t[1]).await;
        for r in ROUTEN.iter().filter(|r| r.methode == "GET" && !r.pfad.contains('{')) {
            let p = if r.pfad == "/location_search" { "/location_search?q=Hannover" } else { r.pfad };
            let (status, v) = server(&s, "GET", p, &t[1], Vec::new(), false).await;
            let Some(e) = b.fragen("GET", p, None, &[]).await else { panic!("{p}") };
            if status == 200 && r.inhalt == eink_tunnel::routen::Inhalt::Json {
                assert_eq!((e.status, e.kopf["t"].as_str()), (200, Some("application/json")), "{p}");
                if !["/api/status", "/api/device/storage", "/api/device/energy", "/api/leben"].contains(&p) {
                    assert_eq!(e.json(), v, "{p}");
                }
            } else if status != 200 {
                assert_eq!((e.status, &e.json()["code"]), (u64::from(status), &v["code"]), "{p}");
            }
        }
        let e = b.fragen("GET", "/image/beispiel-1.jpg", None, &[]).await.unwrap();
        assert_eq!((e.status, e.kopf["t"].as_str()), (200, Some("image/png")));
        // Ändern wirkt.
        let e = b.fragen("POST", "/api/albums", JSON, br#"{"name":"Garten"}"#).await.unwrap();
        assert!(e.status < 300, "{}", e.json());
        assert!(s.store.photos().albums.iter().any(|a| a.name == "Garten"));
    });
}

#[test]
fn a_guest_only_looks_and_a_removed_device_is_out() {
    let (s, t) = drei();
    laufen(async {
        let (mut gast, _) = auf(&s, &t[2]).await;
        assert_eq!(gast.fragen("GET", "/api/photos", None, &[]).await.unwrap().status, 200);
        for r in ROUTEN.iter().filter(|r| r.recht != eink_tunnel::routen::Recht::Ansehen) {
            let p = r.pfad.replace("{id}", "d-kueche").replace("{f}", "beispiel-1.jpg").replace("{ts}", "t1").replace("{type}", "x");
            let typ = if r.anfrage == eink_tunnel::routen::FOTO { FORM } else { JSON };
            let (typ, inhalt) = if r.methode == "GET" { (None, &b""[..]) } else { (typ, &b"{}"[..]) };
            let e = gast.fragen(r.methode, &p, typ, inhalt).await.unwrap();
            assert_eq!((e.status, e.json()["code"].as_str()), (403, Some("nur_ansehen")), "{} {p}", r.methode);
        }
        let (mut b, _) = auf(&s, &t[1]).await;
        assert_eq!(b.fragen("GET", "/api/photos", None, &[]).await.unwrap().status, 200);
        // Mitten in einer Anfrage abgemeldet: Die nächste geht nicht mehr, dann ist zu.
        assert_eq!(server(&s, "POST", "/leitung/entfernen", "", json!({ "person": "02".repeat(16) }).to_string().into_bytes(), false).await.0, 200);
        let e = b.fragen("GET", "/api/photos", None, &[]).await.unwrap();
        assert_eq!((e.status, e.json()["code"].as_str()), (401, Some("kennt_dich_nicht")));
        assert!(b.bis(5 * S, |b| b.zu).await, "bleibt offen");
        // Der Gast merkt davon nichts.
        assert_eq!(gast.fragen("GET", "/api/photos", None, &[]).await.unwrap().status, 200);
    });
}

/// Die Zusage im Vertrag: Ohne ENDE keine Wirkung, wo auch immer es abreißt.
#[test]
fn without_an_end_nothing_happens() {
    let (s, t) = drei();
    let bild = crate::zuhause::bild().unwrap();
    let bilder = || s.store.images().len();
    let vorher = bilder();
    let ics = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART;VALUE=DATE:20270304\r\nSUMMARY:Papier\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    laufen(async {
        for (p, b) in [("/api/photos", formular("a.png", &bild)), ("/api/media/images/upload", formular("b.png", &bild)), ("/api/pickups", formular("c.ics", ics))] {
            for art in ["abriss", "abbruch", "schluss"] {
                let (mut w, _) = auf(&s, &t[1]).await;
                let nr = w.kopf("POST", p, FORM, b.len());
                // Alles bis auf ENDE, das letzte Stück absichtlich winzig: Der Rand des Formulars steht davor.
                for teil in b[..b.len() - 1].chunks(GROSS) {
                    w.schicken(STUECK, nr, teil);
                }
                w.schicken(STUECK, nr, &b[b.len() - 1..]);
                w.bis(S, |b| b.eingang.iter().any(|(a, ..)| *a == KOPF)).await;
                assert!(!w.eingang.iter().any(|(a, ..)| *a == KOPF), "{p}: Antwort ohne ENDE");
                match art {
                    "abriss" => drop(w),
                    "abbruch" => {
                        w.schicken(ABBRUCH, nr, &[]);
                        w.bis(S, |_| false).await;
                        assert_eq!(w.fragen("GET", "/api/photos", None, &[]).await.unwrap().status, 200);
                    }
                    _ => {
                        w.roh(vec![0]);
                        assert!(w.bis(5 * S, |b| b.zu).await);
                    }
                }
                assert_eq!(bilder(), vorher, "{p} {art}");
            }
        }
        // Dieselben Bytes mit ENDE wirken.
        let (mut w, _) = auf(&s, &t[1]).await;
        for (p, b) in [("/api/photos", formular("a.png", &bild)), ("/api/media/images/upload", formular("b.png", &bild)), ("/api/pickups", formular("c.ics", ics))] {
            let e = w.fragen("POST", p, FORM, &b).await.unwrap();
            assert!(e.status < 300, "{p}: {} {}", e.status, e.json());
        }
        assert_eq!(bilder(), vorher + 2);
        // Und ohne Inhalt: erst ENDE löst aus.
        let nr = w.kopf("DELETE", "/api/designs/d-advent?force=true", None, 0);
        w.bis(S, |_| false).await;
        assert!(s.store.design("d-advent").is_ok());
        w.schicken(ENDE, nr, &[]);
        assert!(w.abholen(nr).await.unwrap().status < 300);
        assert!(s.store.design("d-advent").is_err());
    });
}

fn rss() -> u64 {
    let r = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&r.stdout).trim().parse().unwrap()
}

/// Browser im eigenen Prozess, damit [`memory_before_during_after`] nur den Rahmen misst.
#[test]
#[ignore = "nur als Kind der Messung"]
fn browser_im_kind() {
    if std::env::var("EINK_DIREKT_KIND").is_err() {
        return;
    }
    laufen(async {
        let (mut b, a) = Browser::neu().await;
        println!("ANFRAGE {}", json!(a));
        let mut zeile = String::new();
        std::io::stdin().read_line(&mut zeile).unwrap();
        b.antwort(&serde_json::from_str::<Antwort>(&zeile).unwrap());
        assert!(b.bis(10 * S, |b| b.offen).await);
        let bild = crate::zuhause::bild().unwrap();
        let da = std::time::Instant::now();
        let mut menge = 0;
        for n in 0..200 {
            menge += b.fragen("GET", if n % 2 == 0 { "/image/gross.png" } else { "/api/photos" }, None, &[]).await.unwrap().inhalt.len();
        }
        println!("GELESEN {} KB in {:?}", menge / 1024, da.elapsed());
        for _ in 0..20 {
            assert!(b.fragen("POST", "/api/media/images/upload", FORM, &formular("x.png", &bild)).await.unwrap().status < 300);
        }
        println!("FERTIG");
        b.bis(5 * S, |_| false).await;
        b.roh(vec![0]);
        b.bis(5 * S, |b| b.zu).await;
    });
}

/// `cargo test -p eink-web --release -- --ignored --nocapture memory_before`
#[test]
#[ignore = "Messung"]
fn memory_before_during_after() {
    use std::io::{BufRead, Write};
    let (s, t) = drei();
    // 1 MB, das sich nicht packen lässt, hinter einem gültigen Kopf.
    let mut gross = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x08\0\0\0\x08".to_vec();
    gross.resize(1 << 20, 0x5a);
    std::fs::write(s.dir.join("uploaded_images/gross.png"), gross).unwrap();
    for n in 0..3 {
        laufen(async {
            for _ in 0..50 {
                server(&s, "GET", "/api/photos", &t[1], Vec::new(), false).await;
            }
            println!("Lauf {n}: Leerlauf {} KB", rss());
            let mut kind = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "tests::direkt::browser_im_kind", "--nocapture"])
                .env("EINK_DIREKT_KIND", "1").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
            let mut hin = kind.stdin.take().unwrap();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let aus = std::io::BufReader::new(kind.stdout.take().unwrap());
            std::thread::spawn(move || aus.lines().map_while(Result::ok).for_each(|l| { let _ = tx.send(l); }));
            let mut hoch = 0;
            loop {
                tokio::select! {
                    l = rx.recv() => {
                        let Some(l) = l else { break };
                        if let Some((_, a)) = l.split_once("ANFRAGE ") {
                            let (status, v) = verabreden(&s, &t[1], &serde_json::from_str(a).unwrap()).await;
                            assert_eq!(status, 200);
                            writeln!(hin, "{v}").unwrap();
                        } else if l.contains("GELESEN") {
                            println!("  {l}");
                        } else if l.contains("FERTIG") {
                            println!("  offen und still {} KB, höchstens {hoch} KB", rss());
                        }
                    }
                    () = tokio::time::sleep(Duration::from_millis(50)) => hoch = hoch.max(rss()),
                }
            }
            assert!(kind.wait().unwrap().success());
            tokio::time::sleep(3 * S).await;
            println!("  danach {} KB, Aufgaben {}", rss(), tokio::runtime::Handle::current().metrics().num_alive_tasks());
        });
    }
}

/// Vor der Anmeldung am Server: Name und Anschluss über den Kanal, sonst nichts,
/// und der Schalter zu Hause gilt sofort.
#[test]
fn found_at_home_gives_away_only_the_name() {
    let (s, _t) = drei();
    laufen(async {
        assert_eq!(server(&s, "GET", "/leitung/stand", "", Vec::new(), false).await.1["finden"], eink_tunnel::direkt::FINDEN);
        let (mut b, a) = Browser::neu().await;
        let (status, r) = server(&s, "POST", "/leitung/finden", "", serde_json::to_vec(&a).unwrap(), false).await;
        assert_eq!(status, 200, "{r}");
        assert!(!r.to_string().contains("name"), "{r}");
        b.antwort(&serde_json::from_value(r).unwrap());
        assert!(b.bis(Duration::from_secs(10), |b| !b.eingang.is_empty()).await);
        let (art, nr, rest) = b.eingang.pop_front().unwrap();
        let v: Value = serde_json::from_slice(&[&[art][..], &nr.to_be_bytes(), &rest].concat()).unwrap();
        assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["name", "port"]);
        // Aus dem Vorraum fragt niemand danach.
        assert_ne!(server(&s, "POST", "/leitung/finden", "", serde_json::to_vec(&a).unwrap(), true).await.0, 200);
        // Sein IPv6-Netz zeigt er nur dem Server, mit dem er spricht, und nur mit einem echten Kennwort.
        let gut = json!({ "kennwort": "0f".repeat(32) }).to_string().into_bytes();
        for schlecht in [json!({ "kennwort": "x\r\nHost: y" }), json!({}), json!({ "kennwort": "0f".repeat(32), "host": "x" })] {
            assert!(server(&s, "POST", "/leitung/anschluss", "", schlecht.to_string().into_bytes(), false).await.0 >= 400);
        }
        assert_ne!(server(&s, "POST", "/leitung/anschluss", "", gut.clone(), true).await.0, 200);
        assert_eq!(server(&s, "POST", "/leitung/anschluss", "", gut.clone(), false).await.0, 200);
        s.store.edit_prefs(|p| p.nearby_hidden = true).unwrap();
        assert_eq!(server(&s, "POST", "/leitung/anschluss", "", gut, false).await.0, 404);
        assert_eq!(server(&s, "POST", "/leitung/finden", "", serde_json::to_vec(&a).unwrap(), false).await.0, 404);
        assert_eq!(server(&s, "GET", "/leitung/stand", "", Vec::new(), false).await.1["finden"], Value::Null);
    });
}
