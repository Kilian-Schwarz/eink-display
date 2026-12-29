//! Mit dem Passkey auf jedem Gerät und einrichten ohne Ja. Der Server gilt hier
//! als übernommen: Er darf alles schicken, was er will.

use std::time::Duration;

use eink_tunnel::link::{Passkey, Seite, Vorstellung};
use eink_tunnel::login::unhex;
use eink_tunnel::probe::{pruefling::Pruefling, Anmelden, Baum, Unterschrift, NACHLAUF};
use eink_tunnel::stand::Art;
use serde_json::{json, Value};

use super::away::{away, away_in, away_unter, get, guests, person, Karte, HOST};
use super::support::*;
use crate::gaeste::Gaeste;

fn rahmen() -> String {
    "ab".repeat(32)
}

fn probe(s: &Server) -> String {
    away(s, Request::new("GET", "/leitung/stand")).json()["probe"].as_str().unwrap().into()
}

/// Wie ihn der Server baut: Der Rahmen steht zwischen zwei anderen.
fn baum(probe: &str) -> Baum {
    Baum::neu([("eins".to_string(), "11".repeat(32)), (rahmen(), probe.into()), ("zwei".to_string(), "22".repeat(32))])
}

fn anmelden(n: u8, u: Unterschrift, b: &Baum) -> Value {
    json!(Anmelden { person: format!("{n:02x}").repeat(16), geraet: "Computer".into(), unterschrift: u, weg: b.weg(&rahmen()).unwrap() })
}

fn schicken(s: &Server, body: &Value, mit: &str) -> Value {
    let r = away(s, Request::new("POST", "/leitung/anmelden").header("X-Eink-Sitzung", mit).json(body));
    assert_eq!(r.status, 200, "{}", r.text());
    r.json()
}

fn ausgang(s: &Server, body: &Value) -> String {
    let r = schicken(s, body, "");
    assert_eq!(r["sitzung"].is_string(), r["ausgang"] == "ja");
    r["ausgang"].as_str().unwrap().into()
}

/// Anna und Mia mit je einem Passkey, zu Hause angemeldet.
fn zwei() -> (Server, Vec<String>, Vec<Pruefling>) {
    let (mut s, _) = guests(&[]);
    let keys: Vec<_> = ["anna", "mia"].iter().map(|k| Pruefling::neu(k, HOST)).collect();
    let g = Gaeste::new(&s.dir);
    let now = eink_core::Clock::now(&*s.clock);
    let neu = |n: u8, art| g.aufnehmen(art, &Vorstellung { passkeys: vec![keys[n as usize - 1].passkey()], ..person(n, "Anna") }, now, true).unwrap().unwrap();
    let t = vec![neu(1, Art::Neu), neu(2, Art::Dazu)];
    s.reload();
    (s, t, keys)
}

fn personen(s: &Server) -> Vec<Value> {
    s.get("/api/zentrale").json()["personen"].as_array().unwrap().clone()
}

fn gespeichert(s: &Server, n: usize) -> Vec<Passkey> {
    let v: Value = serde_json::from_slice(&std::fs::read(s.dir.join("unterwegs.json")).unwrap()).unwrap();
    serde_json::from_value(v["personen"][n]["passkeys"].clone()).unwrap()
}

#[test]
fn a_passkey_opens_the_frame_in_a_new_browser() {
    let (s, t, k) = zwei();
    let b = baum(&probe(&s));
    let v = schicken(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 1), &b), "");
    let neu = v["sitzung"].as_str().unwrap();
    assert!(v["ausgang"] == "ja" && neu != t[0]);
    assert_eq!(get(&s, neu, "/api/designs").status, 200);
    assert_eq!(personen(&s)[0]["geraete"][1]["geraet"], "Computer");
    // Danach gibt es sofort eine neue Probe; die alte reicht noch für jemanden, der gerade den Finger auflegt.
    assert_ne!(probe(&s), "");
    assert!(baum(&probe(&s)).wurzel() != b.wurzel());
    assert_eq!(ausgang(&s, &anmelden(2, k[1].unterschreiben(b.wurzel(), 2), &b)), "ja");
}

/// Die Leitung nennt nur den Namen des Servers, der Browser auch den Anschluss.
#[test]
fn a_server_on_its_own_port_works_too() {
    let mit = "eink.portal.example:8443";
    for (server, soll) in [(mit, "ja"), ("eink.portal.example:8444", "falsch"), (HOST, "falsch"), ("anders.example:8443", "falsch")] {
        let (mut s, _) = guests(&[]);
        assert_eq!(s.call("PATCH", "/api/zentrale", json!({ "server": server })).status, 200);
        let key = Pruefling::neu("anna", mit);
        let now = eink_core::Clock::now(&*s.clock);
        Gaeste::new(&s.dir).aufnehmen(Art::Neu, &Vorstellung { passkeys: vec![key.passkey()], ..person(1, "Anna") }, now, true).unwrap().unwrap();
        s.reload();
        let b = baum(&probe(&s));
        assert_eq!(ausgang(&s, &anmelden(1, key.unterschreiben(b.wurzel(), 1), &b)), soll, "{server}");
    }
}

/// Während des Umzugs: Die Leitung steht unter dem einen Namen, unterschrieben wird unter dem anderen.
#[test]
fn both_names_of_the_preselected_server_open_the_frame_and_no_neighbour() {
    use eink_tunnel::server::{SERVER as M, SERVER_FRUEHER as A};
    let (mut s, _) = guests(&[]);
    assert_eq!(s.call("PATCH", "/api/zentrale", json!({ "server": M })).status, 200);
    let mut key = Pruefling::neu("anna", M);
    let now = eink_core::Clock::now(&*s.clock);
    Gaeste::new(&s.dir).aufnehmen(Art::Neu, &Vorstellung { passkeys: vec![key.passkey()], ..person(1, "Anna") }, now, true).unwrap().unwrap();
    s.reload();
    let unter = format!("a.{M}");
    for (leitung, herkunft, rp, soll) in [
        (A, A, A, "ja"), (A, M, M, "ja"), (A, M, A, "ja"), (M, M, M, "ja"), (M, A, A, "ja"),
        (M, A, M, "falsch"), (M, unter.as_str(), M, "falsch"), (M, HOST, HOST, "falsch"), (M, M, "app", "falsch"),
        // Eine Leitung zu einem dritten Namen erbt nichts davon.
        (HOST, M, M, "falsch"),
    ] {
        (key.ursprung, key.rp) = (format!("https://{herkunft}"), rp.into());
        let stand = away_unter(&s, Request::new("GET", "/leitung/stand"), leitung, false).json();
        let b = baum(stand["probe"].as_str().unwrap());
        let r = away_unter(&s, Request::new("POST", "/leitung/anmelden").header("X-Eink-Sitzung", "").json(&anmelden(1, key.unterschreiben(b.wurzel(), 1), &b)), leitung, false);
        assert_eq!(r.json()["ausgang"], soll, "{leitung} {herkunft} {rp}");
    }
}

#[test]
fn a_waiting_question_gets_the_new_proof_at_once() {
    let (s, _, k) = zwei();
    let stand = away(&s, Request::new("GET", "/leitung/stand")).json();
    let b = baum(stand["probe"].as_str().unwrap());
    let begin = std::time::Instant::now();
    let nachher = std::thread::scope(|x| {
        let wartet = x.spawn(|| away(&s, Request::new("GET", &format!("/leitung/stand?nach={}", stand["nr"]))).json());
        std::thread::sleep(Duration::from_millis(300));
        assert!(!wartet.is_finished());
        assert_eq!(ausgang(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 1), &b)), "ja");
        wartet.join().unwrap()
    });
    assert!(begin.elapsed() < Duration::from_secs(5) && nachher["probe"] != stand["probe"]);
    // Abmelden zu Hause ebenso.
    let id = personen(&s)[0]["geraete"][0]["id"].as_str().unwrap().to_string();
    s.call("DELETE", &format!("/api/zentrale/geraete/{id}"), json!({}));
    assert_ne!(probe(&s), nachher["probe"]);
}

#[test]
fn a_browser_that_is_already_known_keeps_its_session() {
    let (s, t, k) = zwei();
    let b = baum(&probe(&s));
    let datei = std::fs::read(s.dir.join("unterwegs.json")).unwrap();
    let v = schicken(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 1), &b), &t[0]);
    assert_eq!((&v["ausgang"], &v["sitzung"]), (&json!("ja"), &json!(t[0])));
    assert_eq!(std::fs::read(s.dir.join("unterwegs.json")).unwrap(), datei, "nichts geschrieben");
    // Die Sitzung einer anderen Person gibt der Rahmen nicht weiter.
    let v = schicken(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 2), &b), &t[1]);
    assert!(v["ausgang"] == "ja" && v["sitzung"] != t[1]);
    // Das älteste eigene Gerät weicht, nie das von jemand anderem.
    for n in 0..8 {
        let b = baum(&probe(&s));
        assert_eq!(ausgang(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 10 + n), &b)), "ja");
    }
    assert_eq!((get(&s, &t[0], "/api/designs").status, get(&s, &t[1], "/api/designs").status), (401, 200));
    assert_eq!(personen(&s)[0]["geraete"].as_array().unwrap().len(), 6);
}

#[test]
fn a_taken_over_server_cannot_make_one_up() {
    let (s, _, k) = zwei();
    let b = baum(&probe(&s));
    let vorher = personen(&s);
    let gut = |z| k[0].unterschreiben(b.wurzel(), z);
    // Erfunden: gleicher Name, anderer Schlüssel.
    let falsch = Pruefling::neu("anna", HOST);
    assert_eq!(ausgang(&s, &anmelden(1, falsch.unterschreiben(b.wurzel(), 1), &b)), "falsch");
    // Fremder Passkey: der von Mia für Anna, und ein ganz neuer.
    assert_eq!(ausgang(&s, &anmelden(1, k[1].unterschreiben(b.wurzel(), 1), &b)), "passkey_unbekannt");
    assert_eq!(ausgang(&s, &anmelden(1, Unterschrift { id: "anna".into(), ..k[1].unterschreiben(b.wurzel(), 1) }, &b)), "falsch");
    // Andere Seite.
    for host in ["boese.example", "a.eink.portal.example"] {
        let mut p = Pruefling::neu("anna", HOST);
        p.ursprung = format!("https://{host}");
        let r = Gaeste::new(&s.dir);
        r.aufnehmen(Art::Dazu, &Vorstellung { passkeys: vec![p.passkey()], ..person(3, "Otto") }, eink_core::Clock::now(&*s.clock), true).unwrap();
        let mut w = Server::start(Setup::default());
        std::fs::copy(s.dir.join("unterwegs.json"), w.dir.join("unterwegs.json")).unwrap();
        w.reload();
        let b = baum(&probe(&w));
        assert_eq!(ausgang(&w, &anmelden(3, p.unterschreiben(b.wurzel(), 1), &b)), "falsch", "{host}");
    }
    // Unbekannte Person, unlesbarer Name des Geräts, Probe eines anderen Rahmens.
    assert_eq!(ausgang(&s, &anmelden(9, gut(1), &b)), "person_unbekannt");
    let mut v = anmelden(1, gut(1), &b);
    v["geraet"] = json!("a\u{202e}b");
    assert_eq!(ausgang(&s, &v), "falsch");
    let fremd = baum(&"33".repeat(32));
    assert_eq!(ausgang(&s, &anmelden(1, k[0].unterschreiben(fremd.wurzel(), 1), &fremd)), "veraltet");
    assert_eq!(ausgang(&s, &anmelden(1, k[0].unterschreiben([0; 32], 1), &b)), "veraltet", "Wurzel beim Anlegen eines Passkeys");
    assert_eq!(personen(&s), vorher);
    assert_eq!(ausgang(&s, &anmelden(1, gut(1), &b)), "ja", "nichts davon hat etwas verbraucht");
}

#[test]
fn a_signature_counts_once_and_not_for_long() {
    let (s, _, k) = zwei();
    let b = baum(&probe(&s));
    let v = anmelden(1, k[0].unterschreiben(b.wurzel(), 1), &b);
    let spaet = anmelden(1, k[0].unterschreiben(b.wurzel(), 2), &b);
    assert_eq!((ausgang(&s, &v), ausgang(&s, &v)), ("ja".into(), "veraltet".into()));
    s.clock.advance(NACHLAUF - Duration::from_secs(1));
    assert_eq!(ausgang(&s, &v), "veraltet", "auch kurz vor dem Ende der Probe");
    s.clock.advance(Duration::from_secs(1));
    assert_eq!((ausgang(&s, &v), ausgang(&s, &spaet)), ("veraltet".into(), "veraltet".into()));
    // Ohne Anmeldung wechselt die Probe nach zehn Minuten, die alte gilt noch den Nachlauf lang.
    let alt = probe(&s);
    s.clock.advance(Duration::from_secs(600));
    assert_ne!(probe(&s), alt);
    let b = baum(&alt);
    s.clock.advance(NACHLAUF - Duration::from_secs(1));
    assert_eq!(ausgang(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 3), &b)), "ja");
    s.clock.advance(Duration::from_secs(1));
    assert_eq!(ausgang(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 4), &b)), "veraltet");
}

/// Wer unterschreibt und dann abgemeldet wird, kommt mit der zurückgehaltenen Unterschrift nicht zurück.
#[test]
fn whatever_takes_access_away_voids_older_signatures() {
    let (eins, zwei_) = ("01".repeat(16), "02".repeat(16));
    let post = |s: &Server, path: &str, t: &str, v: Value| assert_eq!(away(s, Request::new("POST", path).header("X-Eink-Sitzung", t).json(&v)).status, 200, "{path}");
    type Schritt<'a> = (&'a str, Box<dyn Fn(&Server, &str) + 'a>, &'a str);
    let faelle: Vec<Schritt> = vec![
        ("Gerät zu Hause abgemeldet", Box::new(|s, _| {
            let id = personen(s)[0]["geraete"][0]["id"].as_str().unwrap().to_string();
            assert_eq!(s.call("DELETE", &format!("/api/zentrale/geraete/{id}"), json!({})).status, 200);
        }), "veraltet"),
        ("ein Gerät, das der Rahmen schon vergessen hat", Box::new(|s, _| {
            assert_eq!(s.call("DELETE", "/api/zentrale/geraete/abcdef0123456789", json!({})).status, 200);
        }), "veraltet"),
        ("abgemeldet", Box::new(|s, t| post(s, "/leitung/abmelden", t, json!({}))), "veraltet"),
        ("mit alter Sitzung abgemeldet", Box::new(|s, _| post(s, "/leitung/abmelden", "vergessen", json!({}))), "veraltet"),
        ("andere Person entfernt", Box::new(|s, _| post(s, "/leitung/entfernen", "", json!({ "person": zwei_ }))), "veraltet"),
        ("Rolle gesenkt", Box::new(|s, _| post(s, "/leitung/rolle", "", json!({ "person": eins, "rolle": "gast" }))), "veraltet"),
        ("aus und wieder an", Box::new(|s, _| {
            for an in [false, true] {
                assert_eq!(s.call("PATCH", "/api/zentrale", json!({ "an": an })).status, 200);
            }
        }), "veraltet"),
        ("Person entfernt", Box::new(|s, _| post(s, "/leitung/entfernen", "", json!({ "person": eins }))), "person_unbekannt"),
        ("Person zu Hause getrennt", Box::new(|s, _| {
            assert_eq!(s.call("DELETE", &format!("/api/zentrale/personen/{eins}"), json!({})).status, 200);
        }), "person_unbekannt"),
        ("abgegeben", Box::new(|s, _| post(s, "/leitung/abschied", "", json!({}))), "person_unbekannt"),
        ("gleiche Rolle gemeldet", Box::new(|s, _| post(s, "/leitung/rolle", "", json!({ "person": eins, "rolle": "besitzer" }))), "ja"),
    ];
    for (name, tun, soll) in faelle {
        let (s, t, k) = zwei();
        let b = baum(&probe(&s));
        let v = anmelden(1, k[0].unterschreiben(b.wurzel(), 1), &b);
        tun(&s, &t[0]);
        assert_eq!(ausgang(&s, &v), soll, "{name}");
        // Mit frischer Unterschrift kommt jeder wieder herein, der nicht getrennt wurde.
        let b = baum(&probe(&s));
        let frisch = ausgang(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 2), &b));
        assert_eq!(frisch, if soll == "person_unbekannt" { soll } else { "ja" }, "{name}");
    }
}

#[test]
fn removing_wins_against_signing_in_at_the_same_time() {
    let (s, _, k) = zwei();
    let now = eink_core::Clock::now(&*s.clock);
    let g = Gaeste::new(&s.dir);
    let eins = "01".repeat(16);
    for n in 0..40u8 {
        g.aufnehmen(Art::Dazu, &Vorstellung { passkeys: vec![k[0].passkey()], ..person(1, "Anna") }, now, true).unwrap();
        let b = baum(&g.probe(Duration::ZERO).unwrap());
        let a: Anmelden = serde_json::from_value(anmelden(1, k[0].unterschreiben(b.wurzel(), n), &b)).unwrap();
        let start = std::sync::Barrier::new(2);
        let r = std::thread::scope(|x| {
            let rein = x.spawn(|| {
                start.wait();
                g.passkey(&a, "", &rahmen(), HOST, now, true, Duration::ZERO).unwrap()
            });
            start.wait();
            g.person_entfernen(&eins).unwrap();
            rein.join().unwrap()
        });
        assert!(r.sitzung.is_none_or(|t| g.person(&t, now, true).is_none()), "{n}");
        assert!(g.personen().iter().all(|p| p.person != eins), "{n}");
    }
}

#[test]
fn the_role_stays_what_the_frame_says() {
    let (s, _, k) = zwei();
    assert_eq!(away(&s, Request::new("POST", "/leitung/rolle").json(&json!({ "person": "02".repeat(16), "rolle": "gast" }))).status, 200);
    let b = baum(&probe(&s));
    let v = schicken(&s, &anmelden(2, k[1].unterschreiben(b.wurzel(), 1), &b), "");
    let t = v["sitzung"].as_str().unwrap();
    assert_eq!(get(&s, t, "/api/designs").status, 200);
    let r = away(&s, Request::new("DELETE", "/api/show_now").header("X-Eink-Sitzung", t));
    assert_eq!((r.status, r.json()["code"].clone()), (403, json!("nur_ansehen")));
}

#[test]
fn a_second_passkey_comes_later_and_known_ones_stay_as_they_are() {
    let (s, t, k) = zwei();
    let reichen = |t: &str, p: &[Passkey]| away(&s, Request::new("POST", "/leitung/passkeys").header("X-Eink-Sitzung", t).json(&json!({ "passkeys": p }))).status;
    let zweiter = Pruefling::neu("anna-pc", HOST);
    let b = baum(&probe(&s));
    let v = anmelden(1, zweiter.unterschreiben(b.wurzel(), 1), &b);
    assert_eq!(ausgang(&s, &v), "passkey_unbekannt");
    let datei = || std::fs::read(s.dir.join("unterwegs.json")).unwrap();
    let vorher = datei();
    // Ohne gültige Sitzung nichts, unmögliche Listen auch nicht.
    assert_eq!((reichen("", &[zweiter.passkey()]), reichen("falsch", &[zweiter.passkey()])), (401, 401));
    let viele: Vec<_> = (0..11).map(|n| Passkey { id: format!("k{n}"), ..zweiter.passkey() }).collect();
    let kaputt = Passkey { id: "x y".into(), ..zweiter.passkey() };
    let kurz = Passkey { id: "k".into(), schluessel: "04".into() };
    for p in [&[][..], &viele, &[kaputt], &[kurz], &[zweiter.passkey(), zweiter.passkey()]] {
        assert_eq!(reichen(&t[0], p), 400);
    }
    // Niemand trägt den Passkey einer anderen Person bei sich ein.
    assert_eq!(reichen(&t[1], &[k[1].passkey(), k[0].passkey()]), 400);
    // Unverändert: kein Schreiben.
    assert_eq!(reichen(&t[0], &[k[0].passkey()]), 200);
    assert_eq!(datei(), vorher);
    // Ein bekannter Schlüssel lässt sich nicht austauschen, der neue kommt dazu.
    let getauscht = Passkey { id: "anna".into(), ..zweiter.passkey() };
    assert_eq!(reichen(&t[0], &[getauscht, zweiter.passkey()]), 200);
    assert_eq!((gespeichert(&s, 0), gespeichert(&s, 1)), (vec![k[0].passkey(), zweiter.passkey()], vec![k[1].passkey()]));
    assert_eq!(ausgang(&s, &v), "ja");
    // Gelöschte vergisst der Rahmen.
    assert_eq!(reichen(&t[0], &[zweiter.passkey()]), 200);
    let b = baum(&probe(&s));
    assert_eq!(ausgang(&s, &anmelden(1, k[0].unterschreiben(b.wurzel(), 5), &b)), "passkey_unbekannt");
}

/// Datei, wie sie die Fassung vor dem Passkey geschrieben hat.
#[test]
fn people_connected_before_need_no_new_link() {
    let mut s = Server::start(Setup::default());
    let k = Pruefling::neu("anna", HOST);
    let alt = json!({ "version": 1, "personen": [{ "person": "01".repeat(16), "name": "Anna", "rolle": "besitzer", "passkeys": [k.passkey()] }],
        "sitzungen": [], "sichern": { "an": false, "gemeldet": null }, "einladungen": [], "diagnose": { "bis": null, "geholt": null } });
    std::fs::write(s.dir.join("unterwegs.json"), alt.to_string()).unwrap();
    s.reload();
    let b = baum(&probe(&s));
    assert!(unhex::<32>(&probe(&s)).is_some());
    let v = schicken(&s, &anmelden(1, k.unterschreiben(b.wurzel(), 1), &b), "");
    assert_eq!(get(&s, v["sitzung"].as_str().unwrap(), "/api/designs").status, 200);
    // Nach einem Neustart gilt nichts mehr, was vorher unterschrieben wurde; die Sitzung schon.
    let spaet = anmelden(1, k.unterschreiben(b.wurzel(), 2), &b);
    s.reload();
    assert_eq!(ausgang(&s, &spaet), "veraltet");
    assert_eq!(get(&s, v["sitzung"].as_str().unwrap(), "/api/designs").status, 200);
}

/// Der Link vom Rahmen, wie ihn ein Browser einlöst.
fn einloesen(s: &Server, adresse: &str, v: &Vorstellung, vorraum: bool) -> Value {
    let k = Karte(eink_tunnel::link::Geheimnis::lesen(adresse.split_once('#').unwrap().1).unwrap());
    let beleg = k.0.fuer_rahmen(&rahmen()).belegen(Seite::Browser, serde_json::to_string(v).unwrap());
    away_in(s, Request::new("POST", "/leitung/vorstellen").json(&json!({ "pruefsumme": k.0.karte().pruefsumme(), "beleg": beleg })), vorraum).json()
}

#[test]
fn the_link_from_home_connects_at_once_and_once() {
    let (s, _) = guests(&[]);
    let link = |neu: bool| s.call("POST", "/api/zentrale/einrichten", json!({ "neu": neu })).json()["link"]["adresse"].as_str().unwrap().to_string();
    // Nur wer zu Hause angemeldet ist, bekommt einen.
    assert_eq!(s.send(Request::new("POST", "/api/zentrale/einrichten").json(&json!({}))).status, 401);
    let a = link(false);
    let boese = Vorstellung { ursprung: "https://boese.example".into(), ..person(1, "Anna") };
    assert_eq!(einloesen(&s, &a, &boese, true)["ergebnis"], "falsch");
    let v = einloesen(&s, &a, &person(1, "Anna"), true);
    let t = v["sitzung"].as_str().unwrap().to_string();
    assert_eq!((&v["ergebnis"], get(&s, &t, "/api/designs").status), (&json!("ja"), 200));
    assert_eq!(einloesen(&s, &a, &person(1, "Anna"), true)["sitzung"], json!(t), "nach einem Abriss dieselbe Antwort");
    assert_eq!(einloesen(&s, &a, &person(2, "Mia"), true)["ergebnis"], "abgelaufen", "gilt einmal");
    let z = s.get("/api/zentrale").json();
    let p = &z["personen"][0];
    assert_eq!((&p["rolle"], &p["neu"], &p["per_link"], &z["sichern"]["an"]), (&json!("besitzer"), &json!(true), &json!(true), &json!(false)));
    assert!(z["link"].is_null() && z.get("frage").is_none());
    // Dazu als Mitglied, eine Einladung ist im Text davon zu unterscheiden.
    assert_eq!(einloesen(&s, &link(false), &person(2, "Mia"), false)["ergebnis"], "ja");
    let k = Karte::neu();
    assert_eq!(k.laden(&s, &t, "gast", None, 600), 200);
    assert_eq!(k.einloesen(&s, &person(3, "Hugo"))["ergebnis"], "ja");
    let p = personen(&s);
    assert_eq!((&p[1]["rolle"], &p[1]["per_link"], &p[2]["neu"], &p[2]["per_link"]), (&json!("mitglied"), &json!(true), &json!(true), &json!(false)));
    // Geschlossen, ausgeschaltet oder abgelaufen: Es kommt niemand mehr herein.
    let a = link(false);
    s.call("DELETE", "/api/zentrale/einrichten", json!({}));
    let b = link(false);
    s.call("PATCH", "/api/zentrale", json!({ "an": false }));
    let c = link(false);
    s.clock.advance(Duration::from_secs(900));
    for l in [a, b, c] {
        assert_eq!(einloesen(&s, &l, &person(4, "Otto"), false)["ergebnis"], "abgelaufen");
    }
    // „Neu“ entfernt alle, aber erst wenn der Link benutzt wird.
    let a = link(true);
    assert_eq!(get(&s, &t, "/api/designs").status, 200);
    assert_eq!(einloesen(&s, &a, &person(4, "Otto"), true)["ergebnis"], "ja");
    let p = personen(&s);
    assert_eq!((p.len(), &p[0]["name"], &p[0]["rolle"]), (1, &json!("Otto"), &json!("besitzer")));
    assert_eq!(get(&s, &t, "/api/designs").status, 401);
}
