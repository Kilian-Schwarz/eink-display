//! Anfragen von unterwegs: gefälschte Köpfe, gesperrte Endpunkte, eigene
//! Sitzung, gefilterte Antworten. Der Tunnel ist hier der direkte Aufruf mit [`Via`].

use axum::http;
use eink_tunnel::link::{Geheimnis, Seite, Vorstellung};
use eink_tunnel::routen::ROUTEN;
use eink_tunnel::stand::Art;
use serde_json::{json, Value};

use super::support::*;
use crate::away::{tests::routes, HOME};
use crate::gaeste::{Gaeste, Rolle};
use crate::Via;

pub(super) const HOST: &str = "eink.portal.example";

pub(super) fn away_in(s: &Server, r: Request, vorraum: bool) -> Response {
    away_unter(s, r, HOST, vorraum)
}

/// `host`: Name, unter dem die Leitung steht.
pub(super) fn away_unter(s: &Server, r: Request, host: &str, vorraum: bool) -> Response {
    let mut q = http::Request::builder().method(r.method.as_str()).uri(&r.path);
    if !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        q = q.header("host", host);
    }
    for (k, v) in &r.headers {
        q = q.header(k, v);
    }
    let q = q.body(axum::body::Body::from(r.body)).unwrap();
    let via = Via { host: host.into(), vorraum };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let (head, body) = crate::answer_away(s.router.clone(), via, q).await.into_parts();
        let headers = head.headers.iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_string())).collect();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap().to_vec();
        Response { status: head.status.as_u16(), headers, body }
    })
}

pub(super) fn away(s: &Server, r: Request) -> Response {
    away_in(s, r, false)
}

pub(super) fn person(n: u8, name: &str) -> Vorstellung {
    Vorstellung {
        rahmen: "ab".repeat(32),
        ursprung: format!("https://{HOST}"),
        person: format!("{n:02x}").repeat(16),
        name: name.into(),
        geraet: "iPhone".into(),
        passkeys: Vec::new(),
    }
}

/// Legt die Sitzung vor dem Start an, der Server liest sie aus der Datei.
pub(super) fn with_guests(setup: Setup, who: &[(u8, Art)]) -> (Server, Vec<String>) {
    let mut s = Server::start(setup);
    let now = eink_core::Clock::now(&*s.clock);
    let g = Gaeste::new(&s.dir);
    let tokens = who.iter().map(|(n, art)| g.aufnehmen(*art, &person(*n, "Anna"), now, true).unwrap().unwrap()).collect();
    s.reload();
    (s, tokens)
}

fn signed_in() -> (Server, String) {
    let (s, mut t) = with_guests(Setup::default(), &[(1, Art::Neu)]);
    (s, t.remove(0))
}

pub(super) fn get(s: &Server, token: &str, path: &str) -> Response {
    away(s, Request::new("GET", path).header("X-Eink-Sitzung", token))
}

/// Eine Route mit eingesetzten Werten.
fn path_of(route: &str) -> String {
    route.replace("{*path}", "css/app.css").replace("{type}", "widget_clock").replace("{what}", "login")
        .replace("{id}", "x1").replace("{f}", "x1.png").replace("{ts}", "2027-01-01T00-00-00")
}

#[test]
fn a_session_counts_only_where_it_was_made() {
    let (mut s, t) = signed_in();
    assert_eq!(get(&s, &t, "/api/designs").status, 200);
    s.sign_in();
    let home = s.cookie.split_once('=').unwrap().1.to_string();
    assert_eq!(get(&s, &home, "/api/designs").status, 401);
    // Unterwegs zählt kein Cookie, zu Hause kein Kopf.
    for name in ["eink_session", "__Host-eink_session"] {
        for value in [&t, &home] {
            assert_eq!(away(&s, Request::new("GET", "/api/designs").header("Cookie", &format!("{name}={value}"))).status, 401);
        }
        assert_eq!(s.send(Request::new("GET", "/api/designs").header("Cookie", &format!("{name}={t}"))).status, 401);
    }
    assert_eq!(s.send(Request::new("GET", "/api/designs").header("X-Eink-Sitzung", &t)).status, 401);
    let twice = Request::new("GET", "/api/designs").header("X-Eink-Sitzung", &t).header("X-Eink-Sitzung", &t);
    assert_eq!(away(&s, twice).status, 401);
}

#[test]
fn a_removed_person_is_out_and_home_stays() {
    let (mut s, t) = with_guests(Setup::default(), &[(1, Art::Neu), (2, Art::Dazu), (1, Art::Dazu)]);
    s.sign_in();
    let list = s.get("/api/zentrale").json()["personen"].clone();
    assert_eq!((&list[0]["rolle"], &list[1]["rolle"], list[0]["geraete"].as_array().unwrap().len()), (&json!("besitzer"), &json!("mitglied"), 2));
    // Ein Gerät einzeln, dann die ganze Person.
    let first = list[0]["geraete"][0]["id"].as_str().unwrap();
    assert_eq!(s.call("DELETE", &format!("/api/zentrale/geraete/{first}"), json!({})).status, 200);
    let codes = |s: &Server| t.iter().map(|t| get(s, t, "/api/designs").status).collect::<Vec<_>>();
    assert_eq!(codes(&s), [401, 200, 200]);
    let r = away(&s, Request::new("POST", "/leitung/entfernen").json(&json!({ "person": "01".repeat(16) })));
    assert_eq!((r.status, codes(&s)), (200, vec![401, 200, 401]));
    // Auch nach einem Neustart.
    s.reload();
    assert_eq!(codes(&s), [401, 200, 401]);
    assert_eq!(s.get("/api/designs").status, 200);
    // Abmelden gilt für die eigene Sitzung.
    assert_eq!(away(&s, Request::new("POST", "/leitung/abmelden").header("X-Eink-Sitzung", &t[1])).status, 200);
    assert_eq!(codes(&s), [401, 401, 401]);
}

#[test]
fn starting_over_removes_everyone_before() {
    let (s, t) = with_guests(Setup::default(), &[(1, Art::Neu), (2, Art::Dazu), (3, Art::Neu)]);
    assert_eq!(t.iter().map(|t| get(&s, t, "/api/designs").status).collect::<Vec<_>>(), [401, 401, 200]);
}

#[test]
fn each_side_has_its_own_pot() {
    let mut s = Server::start(Setup::default());
    s.sign_in();
    let g = Gaeste::new(&s.dir);
    let now = eink_core::Clock::now(&*s.clock);
    let all: Vec<_> = (0..40).map(|_| g.aufnehmen(Art::Dazu, &person(1, "Anna"), now, true).unwrap().unwrap()).collect();
    assert_eq!(all.iter().filter(|t| g.person(t, now, true).is_some()).count(), 6);
    let later = now + jiff::Span::new().hours(91 * 24);
    assert!(g.person(&all[39], later, true).is_none(), "90 Tage unbenutzt");
    s.reload();
    assert_eq!(s.get("/api/designs").status, 200);
}

#[test]
fn nobody_pushes_out_the_devices_of_others() {
    let s = Server::start(Setup::default());
    let g = Gaeste::new(&s.dir);
    let now = eink_core::Clock::now(&*s.clock);
    let add = |n: u8| g.aufnehmen(Art::Dazu, &person(n, "Anna"), now, true).unwrap().unwrap();
    let first = add(1);
    let mine: Vec<_> = (0..40).map(|_| add(2)).collect();
    assert!(g.person(&first, now, true).is_some());
    assert_eq!(mine.iter().map(|t| g.person(t, now, true).is_some()).collect::<Vec<_>>(), (0..40).map(|i| i >= 34).collect::<Vec<_>>());
    // Zwanzig Personen mit je sechs Geräten haben Platz, ohne dass jemand fällt.
    for n in 3..=20 {
        (0..6).for_each(|_| drop(add(n)));
    }
    assert!([&first, &mine[39]].iter().all(|t| g.person(t, now, true).is_some()));
    assert!(g.aufnehmen(Art::Dazu, &person(21, "Anna"), now, true).unwrap().is_none());
    assert!(g.personen().iter().all(|p| p.person != person(21, "Anna").person), "abgelehnt heißt: gar nicht erst eingetragen");
    // Wer schon da ist, kann trotzdem ein Gerät tauschen.
    add(2);
}

#[test]
fn a_guest_only_looks() {
    let (s, t) = signed_in();
    let r = away(&s, Request::new("POST", "/leitung/rolle").json(&json!({ "person": "01".repeat(16), "rolle": Rolle::Gast })));
    assert_eq!(r.status, 200);
    assert_eq!(get(&s, &t, "/api/designs").status, 200);
    let r = away(&s, Request::new("DELETE", "/api/show_now").header("X-Eink-Sitzung", &t));
    assert_eq!((r.status, r.json()["code"].clone()), (403, json!("nur_ansehen")));
}

#[test]
fn everything_not_listed_is_closed_even_with_a_session() {
    let (s, t) = signed_in();
    let closed = |method: &str, path: &str| {
        let r = away(&s, Request::new(method, path).header("X-Eink-Sitzung", &t).json(&json!({})));
        assert_eq!((r.status, r.json()["code"].clone()), (403, json!("nur_zuhause")), "{method} {path}");
    };
    for (route, methods) in HOME {
        for m in methods.split(' ') {
            closed(m, &path_of(route));
        }
    }
    for (m, p) in [("OPTIONS", "/api/designs"), ("DELETE", "/api/designs"), ("GET", "/gibt/es/nicht"), ("GET", "/api/designs/"),
        ("GET", "//api/designs"), ("GET", "/api/device/../designs"), ("GET", "/api/%64esigns"), ("GET", "/API/designs"), ("GET", "/image/%2e%2e")] {
        closed(m, p);
    }
    let head = away(&s, Request::new("HEAD", "/api/device/backup").header("X-Eink-Sitzung", &t));
    assert_eq!(head.status, 403);
    assert!(s.device.calls().is_empty(), "das Gerät hat davon nichts gehört");
}

#[test]
fn every_listed_route_asks_for_a_session_and_none_works_in_the_lobby() {
    let (s, t) = signed_in();
    let real = routes();
    let mut seen = 0;
    for r in ROUTEN.iter().filter(|r| real.iter().any(|(p, _)| p == r.pfad)) {
        let q = Request::new(r.methode, &path_of(r.pfad));
        let a = away(&s, q);
        assert_eq!((a.status, a.json()["code"].clone()), (401, json!("kennt_dich_nicht")), "{} {}", r.methode, r.pfad);
        let q = Request::new(r.methode, &path_of(r.pfad)).header("X-Eink-Sitzung", &t);
        assert_eq!(away_in(&s, q, true).status, 403, "{} {}", r.methode, r.pfad);
        seen += 1;
    }
    assert!(seen >= 24, "{seen}");
    assert_eq!(away_in(&s, Request::new("GET", "/leitung/stand"), true).status, 200);
    for p in ["entfernen", "rolle", "abmelden", "abschied", "anmelden", "passkeys"] {
        assert_eq!(away_in(&s, Request::new("POST", &format!("/leitung/{p}")).json(&json!({})), true).status, 403);
    }
}

#[test]
fn only_the_one_name() {
    let (s, t) = signed_in();
    let with = |host: &str| away(&s, Request::new("GET", "/api/designs").header("Host", host).header("X-Eink-Sitzung", &t)).status;
    assert_eq!(with(HOST), 200);
    for host in ["localhost", "192.168.7.20", "kueche.local", "nachbar.portal.example", "eink.portal.example:443", "eink.portal.example.boese.example"] {
        assert_eq!(with(host), 421, "{host}");
    }
    let absolute = Request::new("GET", "http://kueche.local/api/designs").header("Host", HOST).header("X-Eink-Sitzung", &t);
    assert_eq!(away(&s, absolute).status, 421);
    // Im Heimnetz bleibt die Adresse fremd.
    assert_eq!(s.send(Request::new("GET", "/login").header("Host", HOST)).status, 421);
}

#[test]
fn nothing_from_the_home_network_opens_the_way_and_the_other_way_round() {
    let mut setup = Setup::default();
    setup.config.client_token = "client-token".into();
    setup.config.cloud = true;
    let mut s = Server::start(setup);
    s.device.set_hotspot(true);
    let r = Request::new("GET", "/api/designs").header("X-Client-Token", "client-token").header("X-Forwarded-For", "127.0.0.1");
    assert_eq!(away(&s, r).status, 401);
    s.device.set_hotspot(false);
    s.sign_in();
    for (m, p) in [("GET", "/leitung/stand"), ("POST", "/leitung/entfernen"), ("POST", "/leitung/abschied")] {
        assert_eq!(s.call(m, p, json!({})).status, 404, "{p}");
    }
}

#[test]
fn without_a_password_nothing_answers() {
    let s = Server::start(Setup { password: false, ..Setup::default() });
    for (m, p) in [("GET", "/api/designs"), ("GET", "/leitung/stand"), ("POST", "/leitung/vorstellen")] {
        let r = away(&s, Request::new(m, p));
        assert_eq!((r.status, r.json()["code"].clone()), (403, json!("password_first")), "{p}");
    }
    let r = s.call("POST", "/api/zentrale/einrichten", json!({}));
    assert_eq!((r.status, r.json()["code"].clone()), (409, json!("password_first")));
}

#[test]
fn answers_stay_out_of_shared_caches() {
    let (s, t) = signed_in();
    for p in ["/image/beispiel-1.jpg", "/api/media/images/thumb/beispiel-1.jpg", "/api/designs"] {
        let r = get(&s, &t, p);
        let cache = r.header("cache-control");
        assert!(!cache.contains("public") && (cache.contains("private") || cache.contains("no-store")), "{p}: {cache}");
        assert_eq!((r.header("cross-origin-resource-policy"), r.header("x-content-type-options")), ("same-origin", "nosniff"), "{p}");
    }
}

/// Adressen in Seiten, Quellen, Netz und Namen: Nichts davon verlässt das Haus.
#[test]
fn addresses_at_home_stay_there() {
    let (mut s, t) = signed_in();
    s.sign_in();
    let urls = ["https://kalender.example/geheim-1.ics", "http://192.168.7.44/geheim-2", "http://homeassistant.local:8123/geheim-3"];
    let elements: Vec<Value> = urls.iter().enumerate().map(|(i, u)| {
        json!({ "id": format!("e{i}"), "type": "widget_calendar", "x": 0, "y": 0, "width": 200, "height": 100,
            "properties": { "icalUrl": u, "url": u, "feedUrl": u, "calendars": [{ "name": "geheim-5" }, { "icalUrl": u, "name": "geheim-6", "mark": "G" }] } })
    }).collect();
    let r = s.call("POST", "/api/designs", json!({ "name": "Küche http://192.168.7.44/geheim-4", "elements": elements }));
    assert_eq!(r.status, 200, "{}", r.text());
    let id = r.json()["id"].as_str().or(r.json()["design"]["id"].as_str()).unwrap().to_string();
    let mut leaked = Vec::new();
    for route in ROUTEN.iter().filter(|r| r.methode == "GET" && !r.pfad.contains('{')) {
        let text = get(&s, &t, route.pfad).text();
        if ["geheim-", "192.168.", "homeassistant.local"].iter().any(|w| text.contains(w)) {
            leaked.push(route.pfad);
        }
    }
    assert!(leaked.is_empty(), "{leaked:?}");
    let net = get(&s, &t, "/api/status").json()["net"].clone();
    assert!(net["ssid"].is_null() && net["ip"].is_null() && net["name"].is_string(), "{net}");
    for (m, p) in [("GET", format!("/api/designs/{id}/file")), ("POST", "/api/page-file/import".into()), ("POST", "/api/preview_live".into()), ("GET", "/api/hass/config".into())] {
        let r = away(&s, Request::new(m, &p).header("X-Eink-Sitzung", &t).json(&json!({ "elements": elements })));
        assert_eq!(r.status, 403, "{m} {p}");
    }
    assert!(s.get(&format!("/api/designs/{id}")).text().contains("geheim-1"), "zu Hause unverändert");
}

#[test]
fn a_link_is_shown_at_home_ends_when_cancelled_and_after_a_quarter_of_an_hour() {
    let mut s = Server::start(Setup::default());
    s.sign_in();
    let make = || s.call("POST", "/api/zentrale/einrichten", json!({})).json()["link"].clone();
    let offer = || away_in(&s, Request::new("GET", "/leitung/stand"), true).json()["angebot"].clone();
    let l = make();
    assert_eq!((&l["art"], &l["sekunden"]), (&json!("neu"), &json!(900)));
    assert!(l["adresse"].as_str().unwrap().contains("/einrichten#1."));
    assert!(offer()["pruefsumme"].is_string());
    assert!(s.call("DELETE", "/api/zentrale/einrichten", json!({})).json()["link"].is_null() && offer().is_null());
    assert_ne!(make()["adresse"], make()["adresse"]);
    s.clock.advance(std::time::Duration::from_secs(901));
    assert!(offer().is_null() && s.get("/api/zentrale").json()["link"].is_null());
}

#[test]
fn showing_now_has_a_limit_away_and_none_at_home() {
    let (s, token) = signed_in();
    let now = |path: &str| Request::new("POST", path).header("X-Eink-Sitzung", &token).header("content-type", "application/json");
    let ask = || {
        let mut r = now("/api/show_now");
        r.body = br#"{"show":{"hold":true}}"#.to_vec();
        r
    };
    let first = away(&s, ask());
    assert_eq!(first.status, 200, "{}", String::from_utf8_lossy(&first.body));
    for _ in 1..crate::away::JETZT_JE_STUNDE {
        assert_eq!(away(&s, ask()).status, 200);
    }
    let r = away(&s, ask());
    let text = String::from_utf8_lossy(&r.body).into_owned();
    assert!(r.status == 429 && text.contains("zu_oft") && text.contains("Zu Hause gibt es keine Grenze"), "{text}");
    // Zurück zum Plan geht immer.
    assert_eq!(away(&s, Request::new("DELETE", "/api/show_now").header("X-Eink-Sitzung", &token)).status, 200);
}

#[test]
fn the_limit_runs_over_the_last_hour() {
    use std::time::Duration;
    let (b, s) = (crate::away::Bremse::default(), Duration::from_secs);
    for n in 0..crate::away::JETZT_JE_STUNDE as u64 {
        assert!(b.nehmen(s(n * 60)).is_ok());
    }
    assert!(b.nehmen(s(3599)).is_err());
    assert!(b.nehmen(s(3600)).is_ok(), "der älteste zählt nicht mehr");
    assert!(b.nehmen(s(3601)).is_err());
}

/// Ein eingerichteter Rahmen mit erkanntem Display und etwas Nutzung.
fn with_use(sichern: bool) -> (Server, String) {
    let mut s = Server::start(Setup::default());
    s.store.leben_start().unwrap();
    s.state.display.choose("waveshare_7in5_v2").unwrap();
    s.state.display.confirm(true).unwrap();
    let now = eink_core::Clock::now(&*s.clock);
    let mut w = eink_core::Wear::default();
    w.record(eink_core::RefreshKind::Gray, 12, &now.to_zoned(jiff::tz::TimeZone::UTC));
    w.record(eink_core::RefreshKind::Partial, 40, &now.to_zoned(jiff::tz::TimeZone::UTC));
    s.store.set_wear(&w).unwrap();
    let g = Gaeste::new(&s.dir);
    let token = g.aufnehmen(Art::Neu, &person(1, "Anna"), now, true).unwrap().unwrap();
    g.sichern_setzen(sichern).unwrap();
    s.reload();
    s.sign_in();
    (s, token)
}

fn ask_stand(s: &Server) -> Value {
    away(s, Request::new("GET", "/leitung/stand")).json()
}

fn send_earlier(s: &Server, full: u64, days: i64) -> Response {
    let seit = eink_core::Clock::now(&*s.clock).as_second() - days * 86_400;
    let body = json!({ "frueher": { "voll": full, "grau": 0, "schnell": 0, "teil": 0 }, "stunden": 24, "starts": 2, "seit": seit });
    away(s, Request::new("POST", "/leitung/leben").json(&body))
}

/// Ohne verwaltetes Netz (Mac, Docker) hieß der Rahmen unterwegs immer „eink“.
#[test]
fn the_chosen_name_arrives_away() {
    let (mut s, _) = with_use(false);
    s.store.edit_prefs(|p| p.device_name = "biberzimmer".into()).unwrap();
    assert_eq!(ask_stand(&s)["name"], "wohnzimmer", "verwaltet gilt der Name im Netz");
    s.state.device = std::sync::Arc::new(eink_core::ports::NoPort);
    s.reload();
    assert_eq!(ask_stand(&s)["name"], "biberzimmer");
}

const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

#[test]
fn use_is_reported_once_a_day_and_only_when_wanted() {
    let (mut s, _) = with_use(false);
    assert!(ask_stand(&s)["leben"].is_null(), "Vorgabe ist aus");
    assert_eq!(send_earlier(&s, 5, 10).status, 409);
    let set = |s: &Server, body| s.call("PATCH", "/api/zentrale", body).json()["sichern"].clone();
    assert_eq!(set(&s, json!({ "sichern": true })), json!({ "an": true, "gemeldet": null }));
    assert_eq!(send_earlier(&s, 5, 10).status, 409, "noch nichts gemeldet");
    // Im Vorraum und ohne Uhr nicht.
    assert!(away_in(&s, Request::new("GET", "/leitung/stand"), true).json()["leben"].is_null());
    s.clock.set_synced(false);
    assert!(ask_stand(&s)["leben"].is_null());
    s.clock.set_synced(true);

    // Fällig: Auch eine wartende Frage bekommt gleich Antwort, mit unveränderter Nummer.
    let nr = away_in(&s, Request::new("GET", "/leitung/stand"), true).json()["nr"].clone();
    let begin = std::time::Instant::now();
    let r = away(&s, Request::new("GET", &format!("/leitung/stand?nach={nr}")));
    assert!(begin.elapsed().as_secs() < 5);
    let l = eink_tunnel::stand::Stand::lesen(&r.body).unwrap().leben.unwrap();
    assert_eq!((r.json()["nr"].clone(), l.zaehler.grau, l.zaehler.teil, l.starts, l.display.as_str()), (nr, 12, 40, 1, "waveshare_7in5_v2"));
    assert_eq!(l.hardware, "cd".repeat(32));

    // Danach einen Tag nicht, auch nicht nach einem Neustart.
    assert!(ask_stand(&s)["leben"].is_null());
    s.reload();
    s.clock.advance(DAY - std::time::Duration::from_secs(5));
    assert!(ask_stand(&s)["leben"].is_null());
    s.clock.advance(std::time::Duration::from_secs(5));
    assert!(ask_stand(&s)["leben"].is_object());

    // Haken weg: sofort Ruhe, und die Antwort des Servers zählt nicht mehr.
    assert_eq!(set(&s, json!({ "sichern": false })), json!({ "an": false, "gemeldet": null }));
    s.clock.advance(DAY * 2);
    assert!(ask_stand(&s)["leben"].is_null());
    assert_eq!(send_earlier(&s, 5, 10).status, 409);
}

#[test]
fn a_frame_that_cannot_be_told_apart_reports_nothing() {
    let (mut s, _) = with_use(true);
    s.state.zentrale = std::sync::Arc::new(eink_core::NoZentrale);
    s.reload();
    assert!(ask_stand(&s)["leben"].is_null());
    assert!(Gaeste::new(&s.dir).sichern().gemeldet.is_none(), "der Tag ist nicht verbraucht");
}

#[test]
fn the_answer_adds_to_the_count_and_never_replaces_it() {
    let (s, token) = with_use(true);
    assert!(ask_stand(&s)["leben"].is_object());
    let own = s.store.wear();
    assert_eq!(send_earlier(&s, 900, 100).status, 200);
    let l = get(&s, &token, "/api/leben").json();
    assert_eq!((&l["zaehler"]["grau"], &l["frueher"]["voll"], &l["summe"]["voll"], &l["summe"]["grau"], &l["summe"]["teil"]), (&json!(12), &json!(900), &json!(900), &json!(12), &json!(40)));
    assert_eq!((&l["stunden"], &l["starts"], &l["display"]), (&json!(24), &json!(3), &json!("waveshare_7in5_v2")));
    // Von unterwegs nur Ja oder Nein, keine Zeit der Meldung und kein Kennzeichen.
    assert_eq!(l["sichern"], json!({ "an": true }));
    assert!(l.get("rueckgaengig_bis").is_none() && !l.to_string().contains(&"cd".repeat(32)));
    let daheim = s.get("/api/leben").json();
    assert!(daheim["sichern"]["an"] == true && daheim["sichern"]["gemeldet"].is_u64());
    let (ohne, token2) = with_use(false);
    assert_eq!(get(&ohne, &token2, "/api/leben").json()["sichern"], json!({ "an": false }));
    // Weniger senkt nichts, zu viel und Unmögliches ändert nichts.
    assert_eq!(send_earlier(&s, 1, 50).status, 200);
    for (full, days) in [(3_000_000, 100), (900, -1), (900, 9000)] {
        let r = send_earlier(&s, full, days);
        assert!(r.status == 400 && r.text().contains("unplausibel"), "{full} {days}: {}", r.text());
    }
    let negative = json!({ "frueher": { "voll": -5, "grau": 0, "schnell": 0, "teil": 0 }, "stunden": 0, "starts": 0, "seit": 1_700_000_000 });
    assert!(away(&s, Request::new("POST", "/leitung/leben").json(&negative)).status >= 400);
    assert_eq!(get(&s, &token, "/api/leben").json()["frueher"]["voll"], 900);
    assert_eq!(s.store.wear(), own);
    // Die nächste Meldung enthält nur, was hier gezählt wurde.
    s.clock.advance(DAY);
    assert_eq!(ask_stand(&s)["leben"]["zaehler"]["voll"], 0);
}

#[test]
fn leaving_the_server_takes_the_tick_away() {
    let gone = |s: &Server| s.get("/api/zentrale").json()["sichern"] == json!({ "an": false, "gemeldet": null });
    let (s, _) = with_use(true);
    assert!(!gone(&s));
    s.call("PATCH", "/api/zentrale", json!({ "an": false }));
    assert!(gone(&s), "ausgeschaltet");
    let (s, _) = with_use(true);
    assert_eq!(away(&s, Request::new("POST", "/leitung/abschied").json(&json!({}))).status, 200);
    assert!(gone(&s), "abgegeben");
    assert_eq!(s.call("PATCH", "/api/zentrale", json!({ "sichern": true })).status, 409);
    let (s, _) = with_use(true);
    s.call("DELETE", &format!("/api/zentrale/personen/{}", "01".repeat(16)), json!({}));
    assert!(gone(&s), "letzte Person entfernt");
    // Wer dazukommt, ändert den Haken nicht; wer neu anfängt, wählt neu.
    let (s, _) = with_use(true);
    let (g, now) = (Gaeste::new(&s.dir), eink_core::Clock::now(&*s.clock));
    g.aufnehmen(Art::Dazu, &person(2, "Hugo"), now, true).unwrap().unwrap();
    assert!(g.sichern().an);
    g.aufnehmen(Art::Neu, &person(2, "Hugo"), now, true).unwrap().unwrap();
    assert!(!g.sichern().an);
}

#[test]
fn a_new_display_is_told_only_at_home() {
    let (s, token) = with_use(true);
    for m in ["POST", "DELETE"] {
        let r = away(&s, Request::new(m, "/api/leben/neu").header("X-Eink-Sitzung", &token).json(&json!({})));
        assert!(r.status == 403 && r.text().contains("nur_zuhause"));
        assert_eq!(s.call(m, "/api/leben/neu", json!({})).status, 200);
    }
    assert_eq!(s.engine.getauscht(), [false, true]);
    assert_eq!(s.send(Request::new("GET", "/leitung/leben")).status, 404);
}

#[test]
fn changing_the_plan_counts_as_changing_the_picture() {
    let (mut s, token) = signed_in();
    s.sign_in();
    let mut p = s.get("/api/plan").json();
    let mut put = |n: usize, home: bool| {
        p["plan"]["default"] = json!({ "type": "design", "id": if n.is_multiple_of(2) { "d-kueche" } else { "d-advent" } });
        let body = json!({ "plan": p["plan"], "rev": p["rev"] });
        let r = if home { s.call("PUT", "/api/plan", body) } else { away(&s, Request::new("PUT", "/api/plan").header("X-Eink-Sitzung", &token).json(&body)) };
        if r.status == 200 {
            p["rev"] = r.json()["rev"].clone();
        }
        (r.status, r.text())
    };
    assert_eq!(put(1, false).0, 200);
    for _ in 0..5 {
        assert_eq!(put(1, false).0, 200, "derselbe Plan zählt nicht");
    }
    // Zusammen mit „Jetzt zeigen“, nicht je für sich.
    let show = || away(&s, Request::new("POST", "/api/show_now").header("X-Eink-Sitzung", &token).json(&json!({ "show": { "hold": true } }))).status;
    assert_eq!(show(), 200);
    for n in 2..crate::away::JETZT_JE_STUNDE {
        let r = put(n, false);
        assert_eq!(r.0, 200, "{n}: {}", r.1);
    }
    let r = put(30, false);
    assert!(r.0 == 429 && r.1.contains("zu_oft"), "{}", r.1);
    assert_eq!(show(), 429);
    assert_eq!((put(30, true).0, put(31, true).0), (200, 200), "zu Hause keine Grenze");
}

/// Einladung, wie sie ein Browser im Portal erzeugt.
pub(super) struct Karte(pub(super) Geheimnis);

impl Karte {
    pub(super) fn neu() -> Self {
        Karte(Geheimnis::neu().unwrap())
    }

    fn nr(&self) -> String {
        self.0.karte().pruefsumme()[..16].into()
    }

    pub(super) fn laden(&self, s: &Server, token: &str, rolle: &str, person: Option<&str>, sekunden: i64) -> u16 {
        let body = json!({ "nr": self.nr(), "vertrauen": self.0.fuer_rahmen(&"ab".repeat(32)).text(), "rolle": rolle, "person": person, "sekunden": sekunden });
        away(s, Request::new("POST", "/leitung/einladung").header("X-Eink-Sitzung", token).json(&body)).status
    }

    fn vorlage(&self, v: &Vorstellung) -> Value {
        let beleg = self.0.fuer_rahmen(&"ab".repeat(32)).belegen(Seite::Browser, serde_json::to_string(v).unwrap());
        json!({ "pruefsumme": self.0.karte().pruefsumme(), "beleg": beleg })
    }

    pub(super) fn einloesen(&self, s: &Server, v: &Vorstellung) -> Value {
        away(s, Request::new("POST", "/leitung/vorstellen").json(&self.vorlage(v))).json()
    }
}

/// Eingerichtet am Server [`HOST`], zu Hause angemeldet.
pub(super) fn guests(who: &[(u8, Art)]) -> (Server, Vec<String>) {
    let mut s = Server::start(Setup::default());
    s.sign_in();
    assert_eq!(s.call("PATCH", "/api/zentrale", json!({ "server": HOST })).status, 200);
    let g = Gaeste::new(&s.dir);
    let now = eink_core::Clock::now(&*s.clock);
    let tokens = who.iter().map(|(n, art)| g.aufnehmen(*art, &person(*n, "Anna"), now, true).unwrap().unwrap()).collect();
    s.reload();
    (s, tokens)
}

fn role_of(s: &Server, n: u8) -> Value {
    let all = s.get("/api/zentrale").json()["personen"].clone();
    all.as_array().unwrap().iter().find(|p| p["person"] == format!("{n:02x}").repeat(16)).map_or(Value::Null, |p| p["rolle"].clone())
}

#[test]
fn an_invitation_lets_one_person_in_once_without_a_yes_at_home() {
    let (mut s, t) = guests(&[(1, Art::Neu)]);
    let k = Karte::neu();
    assert_eq!(k.laden(&s, &t[0], "gast", None, 86_400), 200);
    // Übersteht einen Neustart, liegt aber nicht offen herum.
    s.reload();
    assert_eq!(k.einloesen(&s, &person(9, "Hugo"))["ergebnis"], "ja");
    let v = k.einloesen(&s, &person(9, "Hugo"));
    assert_eq!(v["ergebnis"], "ja", "derselbe Beleg, dieselbe Antwort");
    let token = v["sitzung"].as_str().unwrap();
    let beleg: eink_tunnel::link::Beleg = serde_json::from_value(v["beleg"].clone()).unwrap();
    assert!(k.0.fuer_rahmen(&"ab".repeat(32)).pruefen(Seite::Rahmen, &beleg));
    assert_eq!((get(&s, token, "/api/designs").status, role_of(&s, 9)), (200, json!("gast")));
    assert_eq!(k.einloesen(&s, &person(8, "Mia"))["ergebnis"], "abgelaufen", "gilt einmal");
    s.clock.advance(std::time::Duration::from_secs(301));
    assert_eq!(k.einloesen(&s, &person(9, "Hugo"))["ergebnis"], "abgelaufen");
}

#[test]
fn the_frame_checks_who_invites_and_how() {
    let (s, t) = guests(&[(1, Art::Neu), (2, Art::Dazu)]);
    let (anna, mitglied) = (&t[0], &t[1]);
    let me = "02".repeat(16);
    let neu = |token: &str, rolle, p: Option<&str>, sek| Karte::neu().laden(&s, token, rolle, p, sek);
    assert_eq!(neu("falsch", "gast", None, 60), 401);
    assert_eq!(neu(mitglied, "gast", None, 60), 403, "nur ein Besitzer lädt andere ein");
    assert_eq!(neu(mitglied, "mitglied", Some(&"01".repeat(16)), 60), 403, "nicht für jemand anderen");
    assert_eq!(neu(anna, "mitglied", Some(&me), 60), 403);
    assert_eq!(neu(anna, "besitzer", None, 60), 403, "kein zweiter Besitzer per Einladung");
    for sek in [0, 86_401] {
        assert_eq!(neu(anna, "gast", None, sek), 400);
    }
    assert!(neu(anna, "gast", None, -1) >= 400);
    for (nr, vertrauen) in [("AB".repeat(8), "ab".repeat(32)), ("ab".repeat(9), "ab".repeat(32)), ("ab".repeat(8), "zz".into())] {
        let body = json!({ "nr": nr, "vertrauen": vertrauen, "rolle": "gast", "sekunden": 60 });
        assert_eq!(away(&s, Request::new("POST", "/leitung/einladung").header("X-Eink-Sitzung", anna).json(&body)).status, 400);
    }
    s.clock.set_synced(false);
    assert_eq!(neu(anna, "gast", None, 60), 409);
    s.clock.set_synced(true);
    let vorraum = away_in(&s, Request::new("POST", "/leitung/einladung").header("X-Eink-Sitzung", anna).json(&json!({})), true);
    assert_eq!(vorraum.status, 403);
    // Zehn offene, dann ist Schluss, bis eine abläuft oder zurückgezogen wird.
    let alle: Vec<_> = (0..10).map(|_| Karte::neu()).collect();
    for k in &alle {
        assert_eq!(k.laden(&s, anna, "gast", None, 60), 200);
    }
    assert_eq!(alle[0].laden(&s, anna, "mitglied", None, 60), 200, "dieselbe noch einmal ersetzt");
    assert_eq!(neu(anna, "gast", None, 60), 409);
    let weg = |token: &str, k: &Karte| away(&s, Request::new("DELETE", &format!("/leitung/einladung/{}", k.nr())).header("X-Eink-Sitzung", token)).status;
    assert_eq!((weg("", &alle[0]), weg(mitglied, &alle[0]), weg(anna, &alle[0]), weg(anna, &alle[0])), (401, 404, 200, 404));
    assert_eq!(alle[0].einloesen(&s, &person(9, "Hugo"))["ergebnis"], "abgelaufen", "zurückgezogen");
    assert_eq!(neu(anna, "gast", None, 60), 200);
    s.clock.advance(std::time::Duration::from_secs(60));
    assert_eq!(alle[1].einloesen(&s, &person(9, "Hugo"))["ergebnis"], "abgelaufen", "Frist vorbei");
    assert_eq!(neu(anna, "gast", None, 60), 200, "abgelaufene zählen nicht mehr");
}

#[test]
fn a_new_phone_is_only_for_its_owner_and_nobody_climbs() {
    let (s, t) = guests(&[(1, Art::Neu), (2, Art::Dazu)]);
    let me = "02".repeat(16);
    let k = Karte::neu();
    assert_eq!(k.laden(&s, &t[1], "besitzer", Some(&me), 900), 200);
    assert_eq!(k.einloesen(&s, &person(3, "Hugo"))["ergebnis"], "falsch");
    // Ein falscher Beleg verbraucht sie nicht, ein fremder Server auch nicht.
    let mut v = k.vorlage(&person(2, "Mia"));
    v["beleg"]["beweis"] = json!("00".repeat(32));
    assert_eq!(away(&s, Request::new("POST", "/leitung/vorstellen").json(&v)).json()["ergebnis"], "falsch");
    let fremd = Vorstellung { ursprung: "https://fremd.example".into(), ..person(2, "Mia") };
    assert_eq!(k.einloesen(&s, &fremd)["ergebnis"], "falsch");
    assert_eq!(away_in(&s, Request::new("POST", "/leitung/vorstellen").json(&k.vorlage(&person(2, "Mia"))), true).json()["ergebnis"], "abgelaufen", "nicht im Vorraum");
    assert_eq!(k.einloesen(&s, &person(2, "Mia"))["ergebnis"], "ja");
    assert_eq!(role_of(&s, 2), "mitglied", "die Rolle aus der Anfrage zählt nicht");
    // Mit einer Einladung als Gast gibt sich niemand als Besitzer aus.
    let g = Karte::neu();
    assert_eq!(g.laden(&s, &t[0], "gast", None, 900), 200);
    assert_eq!(g.einloesen(&s, &person(1, "Anna"))["ergebnis"], "falsch");
    assert_eq!(g.einloesen(&s, &person(2, "Mia"))["ergebnis"], "falsch");
    assert_eq!(g.einloesen(&s, &person(4, "Otto"))["ergebnis"], "ja");
}

#[test]
fn invitations_end_with_whoever_made_them() {
    let post = |s: &Server, path: &str, body: Value| assert_eq!(away(s, Request::new("POST", path).json(&body)).status, 200, "{path}");
    let (eins, zwei) = ("01".repeat(16), "02".repeat(16));
    type Schritt<'a> = (&'a str, Box<dyn Fn(&Server, &str) + 'a>, &'a str, &'a str);
    let cases: Vec<Schritt> = vec![
        ("herabgestuft", Box::new(|s, _| post(s, "/leitung/rolle", json!({ "person": eins, "rolle": "mitglied" }))), "abgelaufen", "ja"),
        ("entfernt", Box::new(|s, _| post(s, "/leitung/entfernen", json!({ "person": eins }))), "abgelaufen", "abgelaufen"),
        ("abgegeben", Box::new(|s, _| post(s, "/leitung/abschied", json!({}))), "abgelaufen", "abgelaufen"),
        ("Gerät zu Hause abgemeldet", Box::new(|s, _| {
            let p = s.get("/api/zentrale").json()["personen"].clone();
            let id = p[0]["geraete"][0]["id"].as_str().unwrap().to_string();
            assert_eq!(s.call("DELETE", &format!("/api/zentrale/geraete/{id}"), json!({})).status, 200);
        }), "abgelaufen", "abgelaufen"),
        ("selbst abgemeldet", Box::new(|s, t| {
            away(s, Request::new("POST", "/leitung/abmelden").header("X-Eink-Sitzung", t).json(&json!({})));
        }), "ja", "ja"),
        ("andere Person entfernt", Box::new(|s, _| post(s, "/leitung/entfernen", json!({ "person": zwei }))), "ja", "ja"),
    ];
    for (name, tun, gast, handy) in cases {
        let (s, t) = guests(&[(1, Art::Neu), (2, Art::Dazu)]);
        let (g, h) = (Karte::neu(), Karte::neu());
        assert_eq!((g.laden(&s, &t[0], "gast", None, 900), h.laden(&s, &t[0], "besitzer", Some(&eins), 900)), (200, 200));
        tun(&s, &t[0]);
        assert_eq!(g.einloesen(&s, &person(9, "Hugo"))["ergebnis"], gast, "{name}");
        assert_eq!(h.einloesen(&s, &person(1, "Anna"))["ergebnis"], handy, "{name}");
    }
}

#[test]
fn diagnosis_is_off_until_someone_at_home_allows_it() {
    let (mut s, t) = guests(&[(1, Art::Neu)]);
    let holen = |s: &Server| away(s, Request::new("GET", "/leitung/diagnose"));
    let zu_hause = |s: &Server| s.get("/api/zentrale").json()["diagnose"].clone();
    s.store.note("start", "Oma Erna.jpg");
    s.store.note("wlan_Musterwlan", "192.168.1.20");
    assert_eq!(zu_hause(&s), json!({ "bis": null, "geholt": null }));
    assert_eq!((holen(&s).status, ask_stand(&s)["diagnose_bis"].clone()), (403, Value::Null));
    assert_eq!(zu_hause(&s)["geholt"], Value::Null, "ein abgelehnter Abruf zählt nicht");
    let nr = ask_stand(&s)["nr"].clone();
    let now = eink_core::Clock::now(&*s.clock).as_second();
    assert_eq!(s.call("PATCH", "/api/zentrale", json!({ "diagnose": true })).status, 200);
    let stand = ask_stand(&s);
    assert!(stand["nr"] != nr && stand["diagnose_bis"] == now + 7 * 86_400, "{stand}");
    assert!(away_in(&s, Request::new("GET", "/leitung/stand"), true).json()["diagnose_bis"].is_null());
    assert_eq!(away_in(&s, Request::new("GET", "/leitung/diagnose"), true).status, 403);
    assert_eq!(away(&s, Request::new("GET", "/api/zentrale/diagnose").header("X-Eink-Sitzung", &t[0])).status, 403);

    // Beide Ausgaben: nur Erlaubtes, und zu Hause steht genau dasselbe.
    let r = holen(&s);
    assert_eq!(r.status, 200);
    crate::diagnose::tests::nur_erlaubtes(&r.json());
    assert_eq!(s.get("/api/zentrale/diagnose").json(), r.json());
    assert_eq!(zu_hause(&s)["geholt"], now);
    s.clock.advance(std::time::Duration::from_secs(90));
    holen(&s);
    s.reload();
    assert_eq!(zu_hause(&s)["geholt"], now + 90);

    // Aus: sofort zu, der letzte Abruf bleibt sichtbar. Und nach sieben Tagen von selbst.
    s.call("PATCH", "/api/zentrale", json!({ "diagnose": false }));
    assert_eq!((holen(&s).status, zu_hause(&s)), (403, json!({ "bis": null, "geholt": now + 90 })));
    s.call("PATCH", "/api/zentrale", json!({ "diagnose": true }));
    s.clock.advance(DAY * 7 - std::time::Duration::from_secs(1));
    assert_eq!(holen(&s).status, 200);
    s.clock.advance(std::time::Duration::from_secs(1));
    assert_eq!((holen(&s).status, zu_hause(&s)["bis"].clone()), (403, Value::Null));

    // Ausschalten, Abgeben und ohne Personen: weg.
    s.call("PATCH", "/api/zentrale", json!({ "diagnose": true }));
    s.call("PATCH", "/api/zentrale", json!({ "an": false }));
    assert_eq!(holen(&s).status, 403);
    s.call("PATCH", "/api/zentrale", json!({ "diagnose": true }));
    away(&s, Request::new("POST", "/leitung/abschied").json(&json!({})));
    assert_eq!((holen(&s).status, zu_hause(&s)), (403, json!({ "bis": null, "geholt": null })));
    assert_eq!(s.call("PATCH", "/api/zentrale", json!({ "diagnose": true })).status, 409);
}

#[test]
fn secret_pictures_stay_at_home() {
    let (s, t) = signed_in();
    let page = |kind: &str, p: serde_json::Value| {
        let e = serde_json::from_value(json!([{ "id": "e", "type": kind, "x": 0, "y": 0, "width": 9, "height": 9, "properties": p }])).unwrap();
        let d = s.store.create_design("Seite", e, eink_core::Canvas::default(), eink_core::Clock::now(&*s.clock)).unwrap();
        format!("design:{}", d.id)
    };
    let free = page("widget_qr", json!({ "content": "https://example.org" }));
    let wifi = page("widget_qr", json!({ "wifi": { "ssid": "Netz", "password": "geheim" } }));
    let typed = page("widget_qr", json!({ "content": " wifi:T:WPA;S:Netz;P:geheim;;" }));
    let old = page("shape", json!({ "qrOf": "x" }));
    let real = s.dir.join("vorschau.png");
    std::fs::write(&real, b"echtes Bild").unwrap();
    let all = [&*free, &wifi, &typed, &old, "design:weg", "version:a/1", "builtin", "photo:a.jpg", "fremd"];
    all.iter().for_each(|p| s.engine.set_thumb(p, "f1", real.clone()));
    let open = [&*free, "builtin", "photo:a.jpg"];
    let list = get(&s, &t, "/api/thumbs").json();
    let hidden = crate::zuhause::bild().unwrap();
    assert!(hidden.starts_with(b"\x89PNG") && hidden.len() > 500);
    for p in all {
        let r = get(&s, &t, &format!("/api/thumbs/image?page={p}&v=f1"));
        let v = &list["items"][p]["v"];
        if open.contains(&p) {
            assert!(r.body == b"echtes Bild" && v == "f1", "{p}");
        } else {
            assert!(r.status == 200 && r.body == hidden && r.header("cache-control") == "private, no-cache", "{p}");
            assert!(if p.starts_with("version:") { v.is_null() } else { v == "zuhause" }, "{p}: {v}");
        }
    }
    // Was gerade am Display steht, samt Kopplungscode, Hotspot und Passwort.
    assert_ne!(get(&s, &t, "/api/shown.png").body, hidden);
    s.engine.set_private(true);
    assert_eq!(get(&s, &t, "/api/shown.png").body, hidden);
}

/// Jeder Weg, der ein Bild liefert, ist oben bedacht oder zeigt nur Fotos.
#[test]
fn every_picture_route_is_decided() {
    use eink_tunnel::routen::{Inhalt, ROUTEN};
    let pictures: Vec<_> = ROUTEN.iter().filter(|r| r.inhalt == Inhalt::Bild).map(|r| r.pfad).collect();
    let photos = ["/api/media/images/thumb/{f}", "/api/photos/{f}/panel.png", "/image/{f}"];
    let guarded = ["/api/shown.png", "/api/thumbs/image"];
    assert!(pictures.iter().all(|p| photos.contains(p) != guarded.contains(p)), "{pictures:?}");
}

/// Entscheidung 91: Wer ohne Frage zu Hause dazukam, fällt dort auf, bis es jemand gesehen hat.
#[test]
fn someone_new_stands_out_at_home_until_seen() {
    let (mut s, t) = guests(&[(1, Art::Neu), (2, Art::Dazu)]);
    let neu = |s: &Server, n: u8| {
        let all = s.get("/api/zentrale").json()["personen"].clone();
        all.as_array().unwrap().iter().find(|p| p["person"] == format!("{n:02x}").repeat(16)).unwrap()["neu"].clone()
    };
    // Auch wer über den Link vom Rahmen kam; „In Ordnung“ gilt je Person.
    assert_eq!((neu(&s, 1), neu(&s, 2)), (json!(true), json!(true)));
    assert_eq!(s.call("POST", &format!("/api/zentrale/personen/{}/gesehen", "01".repeat(16)), json!({})).status, 200);
    assert_eq!((neu(&s, 1), neu(&s, 2)), (json!(false), json!(true)));
    let k = Karte::neu();
    assert_eq!(k.laden(&s, &t[0], "gast", None, 600), 200);
    assert_eq!(k.einloesen(&s, &person(9, "Hugo"))["ergebnis"], "ja");
    // Übersteht den Neustart, und das Entfernen anderer.
    s.reload();
    assert_eq!((neu(&s, 9), neu(&s, 1)), (json!(true), json!(false)));
    let weg = format!("/api/zentrale/personen/{}/gesehen", "09".repeat(16));
    assert_eq!(away(&s, Request::new("POST", &weg).header("X-Eink-Sitzung", &t[0]).json(&json!({}))).status, 403, "nicht von unterwegs");
    // Ein weiteres Gerät derselben Person über eine zweite Einladung nimmt den Hinweis nicht weg.
    let k = Karte::neu();
    assert_eq!(k.laden(&s, &t[0], "gast", None, 600), 200);
    assert_eq!(k.einloesen(&s, &person(9, "Hugo"))["ergebnis"], "ja");
    assert_eq!(neu(&s, 9), true);
    assert_eq!(s.call("POST", &weg, json!({})).status, 200);
    s.reload();
    assert_eq!(neu(&s, 9), false);
    assert_eq!(s.call("POST", &weg, json!({})).status, 200, "mehrfach unschädlich");
}

/// Umstellen geht von überall mit Änderungsrecht, koppeln und trennen nur zu Hause.
#[test]
fn a_second_frame_is_switched_from_away_but_never_connected() {
    let (s, t) = with_guests(Setup::default(), &[(1, Art::Neu), (2, Art::Dazu)]);
    let ask = |token: &str, method: &str, path: &str| {
        away(&s, Request::new(method, path).header("X-Eink-Sitzung", token).json(&json!({ "mode": "follow" })))
    };
    let path = "/api/frames/00000000000000bb/mirror";
    assert_eq!(ask("falsch", "POST", path).status, 401);
    assert_eq!(away(&s, Request::new("POST", path).json(&json!({ "mode": "follow" }))).status, 401, "ohne Marke");
    let send = |path: &str, body: serde_json::Value| away(&s, Request::new("POST", path).header("X-Eink-Sitzung", &t[0]).json(&body)).status;
    for body in [json!({}), json!({ "mode": "all" }), json!({ "mode": 1 }), json!([])] {
        assert_eq!(send(path, body.clone()), 400, "{body}");
    }
    assert_eq!(send("/api/frames/00000000000000dd/mirror", json!({ "mode": "lead" })), 404);
    assert_eq!(send(path, json!({ "mode": "off" })), 409);
    assert_eq!(ask(&t[0], "POST", path).status, 200);
    let r = get(&s, &t[0], "/api/frames");
    let text = String::from_utf8_lossy(&r.body).into_owned();
    assert!(r.status == 200 && text.contains("Wohnzimmer") && !text.contains("192.168.") && !text.contains("geheim"), "{text}");
    for (m, p) in [("DELETE", "/api/frames/00000000000000bb"), ("POST", "/api/frames/search"), ("POST", "/api/frames/pair"), ("DELETE", "/api/frames/pair"), ("POST", "/api/frames/pair/code"), ("POST", "/api/frames/pair/keep"), ("POST", "/api/frames/allow"), ("DELETE", "/api/frames/allow"), ("POST", "/api/frames/lost/1/restore")] {
        let r = ask(&t[0], m, p);
        assert!(r.status == 403 && String::from_utf8_lossy(&r.body).contains("nur_zuhause"), "{m} {p}");
    }
    for (m, p) in [("GET", "/api/peer/hello"), ("POST", "/api/peer/pair"), ("POST", "/api/peer/x")] {
        let status = ask(&t[0], m, p).status;
        assert!((400..500).contains(&status), "{m} {p}: {status}");
    }
    let r = away(&s, Request::new("POST", "/leitung/rolle").json(&json!({ "person": "02".repeat(16), "rolle": Rolle::Gast })));
    assert!(r.status < 300, "{}", r.status);
    for r in [ask(&t[1], "POST", path), get(&s, &t[1], "/api/frames")] {
        assert!(r.status == 403 && String::from_utf8_lossy(&r.body).contains("nur_ansehen"));
    }
}

/// „Im Heimnetz auf der Cloud-Seite anzeigen“: an, bis jemand es ausschaltet, und es bleibt dabei.
#[test]
fn being_found_at_home_can_be_switched_off() {
    let (mut s, _) = signed_in();
    s.sign_in();
    let set = |body| { let r = s.call("PATCH", "/api/zentrale", body); assert_eq!(r.status, 200); r.json()["finden"].clone() };
    assert_eq!(s.get("/api/zentrale").json()["finden"], true);
    assert_eq!(set(json!({ "finden": false })), false);
    assert!(s.store.prefs().nearby_hidden);
    assert_eq!(set(json!({ "sichern": false })), false);
    assert_eq!(set(json!({ "finden": true })), true);
    assert!(!s.store.prefs().nearby_hidden);
}
