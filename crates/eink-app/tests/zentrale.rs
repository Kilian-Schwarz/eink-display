//! Das fertige Programm an einem kleinen Testserver: einrichten, abbrechen, Passkey,
//! Server weg, wieder da, falscher Server, entfernen. Zu Hause geht dabei
//! immer alles weiter.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eink_tunnel::anmeldung::{antworten, begruessen, Antwort};
use eink_tunnel::link::{Entscheidung, Ergebnis, Geheimnis, Seite, Vorstellen, Vorstellung, Zusage};
use eink_tunnel::login::Identity;
use eink_tunnel::pipe::Pipe;
use eink_tunnel::probe::{pruefling::Pruefling, Angemeldet, Anmelden, Ausgang, Baum};
use eink_tunnel::server::Ausweis;
use eink_tunnel::stand::{Art, Stand};
use eink_tunnel::SITZUNG;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::client::conn::http2;
use hyper::Request;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use serde_json::{json, Value};

const NAME: &str = "eink.localhost";
const KENNUNG: &str = "k7q2m9ac";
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

/// Der Server aus Sicht des Rahmens, ohne die Serverseite aus `eink-tunnel`.
struct Mini {
    link: Arc<Mutex<Option<http2::SendRequest<Full<Bytes>>>>>,
    calls: Arc<AtomicUsize>,
    /// Vollständige Anmeldungen: Ein Rahmen, der den Ausweis ablehnt, zählt nicht.
    hallos: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

/// `keim`: Schlüssel des Servers. `drin`: Der Rahmen gehört zu einem Haushalt.
async fn mini(port: u16, keim: u8, drin: Arc<AtomicBool>) -> Mini {
    let l = loop {
        match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Ok(l) => break l,
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    };
    let m = Mini { link: Arc::default(), calls: Arc::default(), hallos: Arc::default(), task: tokio::spawn(async {}) };
    let (slot, calls, hallos) = (m.link.clone(), m.calls.clone(), m.hallos.clone());
    let task = tokio::spawn(async move {
        let mut all = tokio::task::JoinSet::new();
        loop {
            let (c, _) = l.accept().await.unwrap();
            calls.fetch_add(1, SeqCst);
            let (slot, hallos, drin) = (slot.clone(), hallos.clone(), drin.clone());
            all.spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(c).await else { return };
                let (ich, reserve) = (Identity::from_seed(&[keim; 32]), Identity::from_seed(&[keim + 1; 32]));
                let ausweis = Ausweis { nummer: 1, adresse: NAME.into(), laufend: ich.id(), reserve: reserve.id() };
                let Ok(w) = begruessen(&mut ws, NAME, &ausweis.unterschreiben(&reserve).unwrap()).await else { return };
                hallos.fetch_add(1, SeqCst);
                let a = if drin.load(SeqCst) { Antwort::Verbunden { kennung: KENNUNG.into() } } else { Antwort::Vorraum { sekunden: 900 } };
                antworten(&mut ws, &ich, NAME, &w, &a).await.unwrap();
                let io = TokioIo::new(Pipe::answering(ws, Duration::from_secs(60)));
                let (send, conn) = http2::Builder::new(TokioExecutor::new()).timer(TokioTimer::new()).handshake(io).await.unwrap();
                *slot.lock().unwrap() = Some(send);
                let _ = conn.await;
                slot.lock().unwrap().take();
            });
        }
    });
    Mini { task, ..m }
}

impl Mini {
    /// Eine Anfrage an den Rahmen: Status und Körper.
    async fn ask(&self, method: &str, path: &str, sitzung: &str, body: Value) -> (u16, String) {
        let mut send = loop {
            if let Some(s) = self.link.lock().unwrap().clone() {
                break s;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        let body = if method == "GET" { String::new() } else { body.to_string() };
        let mut q = Request::builder().method(method).uri(format!("https://{NAME}{path}"));
        if !sitzung.is_empty() {
            q = q.header(SITZUNG, sitzung);
        }
        send.ready().await.unwrap();
        let a = send.send_request(q.body(Full::new(Bytes::from(body))).unwrap()).await.unwrap();
        let status = a.status().as_u16();
        (status, String::from_utf8_lossy(&a.into_body().collect().await.unwrap().to_bytes()).into())
    }

    async fn stand(&self) -> Stand {
        let r = self.ask("GET", "/leitung/stand", "", json!({})).await;
        Stand::lesen(r.1.as_bytes()).unwrap_or_else(|| panic!("{r:?}"))
    }

    /// Der Server trennt, wie nach dem Einrichten (Entscheidung 58a).
    async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

/// Der Passkey von Anna, in jedem Aufruf derselbe.
/// Wie im Browser: Die Herkunft nennt auch den Anschluss.
fn schluessel(server: &str) -> &'static Pruefling {
    static P: std::sync::OnceLock<Pruefling> = std::sync::OnceLock::new();
    P.get_or_init(|| Pruefling::neu("anna", server))
}

/// Was ein Browser mit dem Link tut.
fn vorstellung(adresse: &str, rahmen: &str, server: &str, name: &str) -> Vorstellen {
    let g = Geheimnis::lesen(adresse.split_once('#').unwrap().1).unwrap();
    let v = Vorstellung {
        rahmen: rahmen.into(),
        ursprung: format!("https://{server}"),
        person: "0a".repeat(16),
        name: name.into(),
        geraet: "iPhone".into(),
        passkeys: vec![schluessel(server).passkey()],
    };
    let beleg = g.fuer_rahmen(rahmen).belegen(Seite::Browser, serde_json::to_string(&v).unwrap());
    Vorstellen { pruefsumme: g.karte().pruefsumme(), beleg }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn set_up_lost_back_and_removed_while_home_never_notices() {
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
    let drin = Arc::new(AtomicBool::new(false));
    let z = mini(far, 1, drin.clone()).await;
    let server = format!("{NAME}:{far}");
    let file = dir.join("zentrale.json");

    // Ab Werk gibt es nichts, und ohne Passwort bleibt es dabei.
    let r = home(port, "POST", "/api/zentrale/einrichten", "", json!({}));
    assert!(r.0 == 409 && r.2.contains("password_first"), "{r:?}");
    assert_eq!(home(port, "POST", "/api/auth/setup", "", json!({ "password": PASSWORD })).0, 200);
    let me = home(port, "POST", "/api/auth/login", "", json!({ "password": PASSWORD })).1;
    let call = |method: &str, path: &str, body: Value| -> Value {
        let r = home(port, method, path, &me, body);
        assert_eq!(r.0, 200, "{method} {path}: {}", r.2);
        serde_json::from_str(&r.2).unwrap()
    };
    let status = || call("GET", "/api/zentrale", json!({}));
    let until = |what: &str, f: &dyn Fn(&Value) -> bool| -> Value {
        let end = Instant::now() + Duration::from_secs(40);
        loop {
            let v = status();
            if f(&v) {
                return v;
            }
            assert!(Instant::now() < end, "{what}: {v}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let state = |s: &'static str| until(s, &|v| v["zustand"] == s);
    assert_eq!(status()["zustand"], "off");
    // Nur die Auswahl eines Servers verbindet nicht und erzeugt keinen Schlüssel.
    call("PATCH", "/api/zentrale", json!({ "server": server }));
    let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!((saved["schluessel"].as_str().unwrap(), z.calls.load(SeqCst)), ("", 0));

    // Einrichten: Link am Rahmen, der Server kennt nur dessen Prüfsumme.
    let setup = || call("POST", "/api/zentrale/einrichten", json!({}))["link"]["adresse"].as_str().unwrap().to_string();
    let link = setup();
    state("vorraum");
    let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["an"], false, "ein Neustart verbindet nicht von selbst");
    let id = Identity::from_seed(&eink_tunnel::login::unhex(saved["schluessel"].as_str().unwrap()).unwrap()).id();
    let good = vorstellung(&link, &id, &server, "Anna");
    let angebot = z.stand().await.angebot.unwrap();
    assert_eq!((&angebot.pruefsumme, angebot.art), (&good.pruefsumme, Art::Neu));
    for path in ["/api/designs", "/leitung/entfernen", "/designer"] {
        assert_eq!(z.ask("GET", path, "", json!({})).await.0, 403, "{path}");
    }
    let present = async |z: &Mini, v: &Vorstellen| -> Entscheidung {
        serde_json::from_str(&z.ask("POST", "/leitung/vorstellen", "", json!(v)).await.1).unwrap()
    };
    // Wer den Link nicht kennt oder ihn an einen anderen Server trägt, kommt nicht herein.
    let mut forged = good.clone();
    forged.beleg.inhalt = forged.beleg.inhalt.replace("Anna", "Hugo");
    assert_eq!(present(&z, &forged).await.ergebnis, Ergebnis::Falsch);
    assert_eq!(present(&z, &vorstellung(&link, &id, "fremd.example", "Anna")).await.ergebnis, Ergebnis::Falsch);
    assert_eq!((&status()["personen"], status()["link"].is_null()), (&json!([]), false), "der Link gilt noch");

    // Abgebrochen: Der Link ist weg, der Rahmen trennt sich wieder.
    call("DELETE", "/api/zentrale/einrichten", json!({}));
    state("off");

    // Der Link genügt: Sitzung und Beleg für den Browser, ohne dass zu Hause jemand Ja sagt.
    let link = setup();
    state("vorraum");
    let good = vorstellung(&link, &id, &server, "Anna");
    let begin = Instant::now();
    let e = present(&z, &good).await;
    assert!(e.ergebnis == Ergebnis::Ja && begin.elapsed() < Duration::from_secs(2), "{:?} {:?}", e.ergebnis, begin.elapsed());
    let token = e.sitzung.unwrap();
    let proof = e.beleg.unwrap();
    let trust = Geheimnis::lesen(link.split_once('#').unwrap().1).unwrap().fuer_rahmen(&id);
    let said: Zusage = serde_json::from_str(&proof.inhalt).unwrap();
    assert!(trust.pruefen(Seite::Rahmen, &proof) && said.rahmen == id && said.ergebnis == Ergebnis::Ja);
    // Nach einem Abriss dieselbe Antwort, für einen anderen Browser keine.
    assert_eq!(present(&z, &good).await.sitzung.as_deref(), Some(token.as_str()));
    assert_eq!(present(&z, &vorstellung(&link, &id, &server, "Hugo")).await.ergebnis, Ergebnis::Abgelaufen);
    drin.store(true, SeqCst);
    z.stop().await;
    let z = mini(far, 1, drin.clone()).await;
    let v = state("connected");
    assert_eq!((&v["personen"][0]["name"], &v["personen"][0]["rolle"]), (&json!("Anna"), &json!("besitzer")));
    until("gespeichert", &|_| serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["an"] == true);

    assert_eq!((&v["personen"][0]["neu"], &v["personen"][0]["per_link"], &v["sichern"]["an"]), (&json!(true), &json!(true), &json!(false)));
    // Ohne Seriennummer (hier: kein Raspberry Pi) gibt es keine Meldung.
    call("PATCH", "/api/zentrale", json!({ "sichern": true }));
    if !std::path::Path::new("/proc/device-tree/serial-number").exists() {
        assert!(z.stand().await.leben.is_none());
    }
    let l: Value = serde_json::from_str(&z.ask("GET", "/api/leben", &token, json!({})).await.1).unwrap();
    assert!(l["starts"] == 1 && l["summe"]["voll"].is_u64() && l["sichern"] == json!({ "an": true }), "{l}");

    // Unterwegs zählt nur diese Sitzung, und nur für die gemeinsame Liste.
    assert_eq!(z.ask("GET", "/api/designs", &token, json!({})).await.0, 200);
    for wrong in ["", "falsch", me.split_once('=').unwrap().1] {
        assert_eq!(z.ask("GET", "/api/designs", wrong, json!({})).await.0, 401, "{wrong}");
    }
    for (method, path) in [("PATCH", "/api/zentrale"), ("GET", "/api/device/backup"), ("GET", "/designer"), ("GET", "/api/peer/hello")] {
        let r = z.ask(method, path, &token, json!({ "an": false })).await;
        assert!(r.0 == 403 && r.1.contains("nur_zuhause"), "{path}: {r:?}");
    }
    assert_eq!(home(port, "GET", "/leitung/stand", &me, json!({})).0, 404);
    // Im Leerlauf schreibt die Verbindung nichts.
    let written = std::fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), written);

    // Der Server fällt aus: zu Hause bleibt alles schnell.
    z.stop().await;
    state("waiting");
    let begin = Instant::now();
    for path in ["/health", "/api/designs", "/api/status", "/designer"] {
        assert_eq!(home(port, "GET", path, &me, json!({})).0, 200, "{path}");
    }
    assert!(begin.elapsed() < Duration::from_secs(2), "{:?}", begin.elapsed());

    // Ein anderer Server unter derselben Adresse erfährt nicht einmal den Schlüssel.
    let false_one = mini(far, 5, drin.clone()).await;
    let v = state("falsch");
    assert!(v["text"].as_str().unwrap().contains("nichts übertragen"), "{v}");
    assert!(false_one.calls.load(SeqCst) > 0 && false_one.hallos.load(SeqCst) == 0);
    false_one.stop().await;

    // Der richtige ist wieder da; „Erneut versuchen“ zeigt sofort den neuen Stand.
    let z = mini(far, 1, drin.clone()).await;
    assert_eq!(call("PATCH", "/api/zentrale", json!({ "an": true }))["zustand"], "connecting");
    state("connected");
    assert_eq!(z.ask("GET", "/api/designs", &token, json!({})).await.0, 200);

    // Eine Einladung aus dem Portal: Der Rahmen lässt genau diese Person herein, ohne Ja zu Hause.
    let g = Geheimnis::neu().unwrap();
    let brief = json!({ "nr": g.karte().pruefsumme()[..16], "vertrauen": g.fuer_rahmen(&id).text(), "rolle": "gast", "sekunden": 600 });
    assert_eq!(z.ask("POST", "/leitung/einladung", "", brief.clone()).await.0, 401);
    assert_eq!(z.ask("POST", "/leitung/einladung", &token, brief).await.0, 200);
    let mut hugo = vorstellung(&g.adresse(&server), &id, &server, "Hugo");
    let mut wer: Vorstellung = serde_json::from_str(&hugo.beleg.inhalt).unwrap();
    wer.person = "0b".repeat(16);
    hugo.beleg = g.fuer_rahmen(&id).belegen(Seite::Browser, serde_json::to_string(&wer).unwrap());
    let e = present(&z, &hugo).await;
    let gast = e.sitzung.unwrap_or_else(|| panic!("{:?}", e.ergebnis));
    assert_eq!(z.ask("GET", "/api/designs", &gast, json!({})).await.0, 200);
    assert_eq!(z.ask("POST", "/leitung/entfernen", "", json!({ "person": wer.person })).await.0, 200);
    assert_eq!(z.ask("GET", "/api/designs", &gast, json!({})).await.0, 401);

    // Ein neuer Browser nur mit dem Passkey; „Gerät abmelden“ macht vorher Unterschriebenes wertlos.
    let baum = Baum::neu([("fremd".to_string(), "77".repeat(32)), (id.clone(), z.stand().await.probe.unwrap())]);
    let anmelden = |zufall| json!(Anmelden { person: "0a".repeat(16), geraet: "Computer".into(), unterschrift: schluessel(&server).unterschreiben(baum.wurzel(), zufall), weg: baum.weg(&id).unwrap() });
    let r = z.ask("POST", "/leitung/anmelden", "", anmelden(1)).await;
    let pc = serde_json::from_str::<Angemeldet>(&r.1).unwrap_or_else(|_| panic!("{r:?}")).sitzung.unwrap_or_else(|| panic!("{r:?}"));
    assert_eq!(z.ask("GET", "/api/designs", &pc, json!({})).await.0, 200);
    let v = status();
    let geraet = v["personen"][0]["geraete"].as_array().unwrap().iter().find(|g| g["geraet"] == "Computer").unwrap()["id"].as_str().unwrap().to_string();
    call("DELETE", &format!("/api/zentrale/geraete/{geraet}"), json!({}));
    assert_eq!(z.ask("GET", "/api/designs", &pc, json!({})).await.0, 401);
    let r: Angemeldet = serde_json::from_str(&z.ask("POST", "/leitung/anmelden", "", anmelden(2)).await.1).unwrap();
    assert_eq!((r.ausgang, r.sitzung), (Ausgang::Veraltet, None));

    // Diagnose: erst nach dem Schalter zu Hause, und der Start von eben steht darin.
    assert_eq!(z.ask("GET", "/leitung/diagnose", "", json!({})).await.0, 403);
    call("PATCH", "/api/zentrale", json!({ "diagnose": true }));
    assert!(z.stand().await.diagnose_bis.is_some());
    let r = z.ask("GET", "/leitung/diagnose", "", json!({})).await;
    let d = eink_tunnel::stand::Diagnose::lesen(r.1.as_bytes()).unwrap_or_else(|| panic!("{r:?}"));
    let zahl = |a| d.eintraege.iter().filter(|e| e.art == a).map(|e| e.anzahl).sum::<u32>();
    assert_eq!((zahl(eink_tunnel::stand::Ereignis::Start), zahl(eink_tunnel::stand::Ereignis::LeitungAbgerissen)), (1, 1), "{r:?}");
    assert!(status()["diagnose"]["geholt"].is_u64());

    // Entfernt: Die Sitzung gilt nicht mehr, ohne Personen endet die Verbindung, zu Hause ändert sich nichts.
    let v = call("DELETE", &format!("/api/zentrale/personen/{}", "0a".repeat(16)), json!({}));
    assert_eq!((&v["zustand"], &v["personen"]), (&json!("off"), &json!([])));
    assert_eq!(v["sichern"], json!({ "an": false, "gemeldet": null }));
    let calls = z.calls.load(SeqCst);
    std::thread::sleep(Duration::from_secs(5));
    assert!(z.link.lock().unwrap().is_none() && z.calls.load(SeqCst) == calls);
    assert_eq!(home(port, "GET", "/api/designs", &me, json!({})).0, 200);
}
