//! Anfragen über den Server von unterwegs: was dort geht und was nicht. Alles
//! ist zu, was nicht in `eink_tunnel::routen::ROUTEN` steht. Der Rahmen prüft
//! jede Anfrage selbst, auch wenn der Server sie schon geprüft hat.

use eink_core::say;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{MatchedPath, Request};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use eink_tunnel::routen::{self, Inhalt, Recht, Route};
use serde_json::Value;
use tower_service::Service;

use crate::api::Ctx;
use crate::gaeste::Rolle;
use crate::http::ApiError;

/// Herkunft einer durchgereichten Anfrage. Hängt der Aufrufer von
/// [`answer_away`] an; aus einem Kopf entsteht sie nie.
#[derive(Clone, Debug)]
pub struct Via {
    /// Angewählter Server, ohne Port.
    pub host: String,
    /// Der Rahmen gehört noch zu keinem Haushalt.
    pub vorraum: bool,
}

/// So oft in einer Stunde wechseln „Jetzt zeigen“ und ein geänderter Plan
/// zusammen von unterwegs das Bild. Zu
/// Hause gibt es keine Grenze: Dort sieht man, was am Display passiert.
pub const JETZT_JE_STUNDE: usize = 30;
const STUNDE: Duration = Duration::from_secs(3600);

/// Zeitpunkte (`Clock::mono`) der letzten Wechsel von unterwegs. Ein Neustart
/// beginnt von vorn.
#[derive(Default)]
pub struct Bremse(Mutex<VecDeque<Duration>>);

impl Bremse {
    /// Zählt mit oder lehnt ab und sagt, wann es wieder geht.
    pub fn nehmen(&self, now: Duration) -> Result<(), ApiError> {
        let mut q = crate::auth::lock(&self.0);
        while q.front().is_some_and(|t| now.saturating_sub(*t) >= STUNDE) {
            q.pop_front();
        }
        if q.len() < JETZT_JE_STUNDE {
            q.push_back(now);
            return Ok(());
        }
        let rest = STUNDE.saturating_sub(now.saturating_sub(q[0])).as_secs().div_ceil(60).max(1);
        let wann = if rest == 1 { say!(de: "In einer Minute", en: "In a minute") } else { say!(de: "In {rest} Minuten", en: "In {rest} minutes") };
        Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "zu_oft",
            eink_core::Say::new(
                format!("Von unterwegs lässt sich das Bild höchstens {JETZT_JE_STUNDE}-mal in der Stunde wechseln, auch über den Plan. Das schont das Display. {} geht es wieder. Zu Hause gibt es keine Grenze.", wann.de),
                format!("Away from home you can change the picture at most {JETZT_JE_STUNDE} times an hour, the schedule included. That is easier on the display. {} it works again. At home there is no limit.", wann.en),
            ),
        ))
    }
}

/// Wer fragt und auf welchem Weg.
#[derive(Clone)]
pub struct Zutritt {
    pub person: String,
    pub rolle: Rolle,
    pub route: &'static Route,
}

/// Derselbe Router noch einmal, für die Anfragen einer direkten Verbindung.
/// Hängt nur an `/leitung/direkt`: Hielte der Zustand ihn, hielten sich beide.
#[derive(Clone)]
pub struct Wieder(pub axum::Router);

#[path = "koerper.rs"]
pub mod koerper;
pub use koerper::{herein, Takt};

/// Beantwortet eine durchgereichte Anfrage mit demselben Router wie zu Hause,
/// ohne Umweg über einen Anschluss.
pub async fn answer_away<B>(mut router: axum::Router, via: Via, request: axum::http::Request<B>) -> Response
where
    B: HttpBody<Data = Bytes> + Send + 'static,
    B::Error: Into<axum::BoxError>,
{
    let mut request = request.map(Body::new);
    request.extensions_mut().insert(via);
    if request.uri().path() == "/leitung/direkt" {
        request.extensions_mut().insert(Wieder(router.clone()));
    }
    match router.call(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    }
}

/// Fragen des Servers selbst, ohne Person. Die zweite Angabe: auch im Vorraum.
const LEITUNG: &[(&str, &str, bool)] = &[
    ("/leitung/stand", "GET", true),
    ("/leitung/vorstellen", "POST", true),
    ("/leitung/anmelden", "POST", false),
    ("/leitung/passkeys", "POST", false),
    ("/leitung/entfernen", "POST", false),
    ("/leitung/rolle", "POST", false),
    ("/leitung/abmelden", "POST", false),
    ("/leitung/abschied", "POST", false),
    ("/leitung/ausweis", "POST", false),
    ("/leitung/leben", "POST", false),
    ("/leitung/einladung", "POST", false),
    ("/leitung/einladung/{nr}", "DELETE", false),
    ("/leitung/diagnose", "GET", false),
    ("/leitung/direkt", "POST", false),
    ("/leitung/direkt/{id}/weiter", "POST", false),
    ("/leitung/finden", "POST", false),
    ("/leitung/anschluss", "POST", false),
];

/// Was nur zu Hause geht. Zählt nicht zur Entscheidung, sondern zwingt jede
/// neue Route zu einer: Der Test unten verlangt sie in genau einer Liste.
#[cfg(test)]
pub const HOME: &[(&str, &str)] = &[
    ("/setup", "GET"),
    ("/api/auth/setup", "POST"),
    ("/api/auth/password", "POST"),
    ("/api/frame", "GET"),
    ("/api/refresh_status", "GET"),
    ("/api/client_heartbeat", "POST"),
    ("/api/hass/config", "POST"),
    // Zurücksetzen des Passworts geht nur über den Hotspot des Rahmens.
    ("/api/auth/reset", "POST"),
    ("/api/neighbours", "GET"),
    ("/api/clock", "POST"),
    ("/api/device/hotspot", "GET POST"),
    ("/api/device/hotspot/show", "POST"),
    ("/api/device/hotspot/leave", "POST"),
    ("/api/setup/status", "GET"),
    ("/api/setup/state", "GET"),
    ("/api/setup/finish", "POST"),
    ("/api/setup/rescan", "POST"),
    ("/api/device/wifi", "GET"),
    ("/api/device/wifi/change", "POST"),
    ("/api/device/backup", "GET"),
    ("/api/device/restore", "POST"),
    ("/api/device/reset", "POST"),
    ("/api/remote", "GET"),
    ("/api/remote/connect", "POST"),
    ("/api/remote/disconnect", "POST"),
    ("/api/remote/remove", "POST"),
    ("/api/remote/qr/{what}", "GET"),
    ("/api/zentrale", "PATCH"),
    ("/api/frames/search", "POST"),
    ("/api/frames/pair", "POST DELETE"),
    ("/api/frames/pair/code", "POST"),
    ("/api/frames/pair/keep", "POST"),
    ("/api/frames/shared", "PATCH"),
    ("/api/frames/{id}", "DELETE"),
    ("/api/peer/hello", "GET"),
    ("/api/peer/pair", "POST"),
    ("/api/peer/x", "POST"),
    ("/", "GET"),
    ("/designer", "GET"),
    ("/media", "GET"),
    ("/login", "GET"),
    ("/frames", "GET"),
    ("/static/{*path}", "GET"),
    ("/favicon.ico", "GET"),
    ("/health", "GET"),
    ("/api/auth/login", "POST"),
    ("/api/auth/logout", "POST"),
    ("/api/auth/status", "GET"),
    ("/api/designs/active", "GET"),
    ("/api/gone-designs/{id}", "DELETE"),
    ("/api/gone-templates/{id}", "DELETE"),
    ("/api/designs/{id}/activate", "POST"),
    ("/api/designs/{id}/file", "GET"),
    ("/api/designs/{id}/file/info", "GET"),
    ("/api/page-file/check", "POST"),
    ("/api/page-file/import", "POST"),
    ("/api/media/images/{f}", "DELETE"),
    ("/api/media/fonts/upload", "POST"),
    ("/api/media/fonts/{f}", "DELETE"),
    ("/font/{f}", "GET"),
    ("/preview", "GET"),
    ("/api/preview_live", "POST"),
    ("/display_profiles", "GET"),
    ("/api/hass/config", "GET"),
    ("/api/hass/entities", "GET"),
    ("/api/trash", "DELETE"),
    ("/api/trash/erase", "POST"),
    ("/api/photos/bundled", "POST"),
    ("/api/panel/detect", "POST"),
    ("/api/panel/choose", "POST"),
    ("/api/panel/confirm", "POST"),
    ("/api/device/storage/clear", "POST"),
    ("/api/device/storage/optimize", "POST DELETE"),
    ("/api/device/diary", "GET"),
    ("/api/device/power_off", "POST"),
    ("/api/zentrale", "GET"),
    ("/api/frames/lost/{id}", "DELETE"),
    ("/api/frames/lost/{id}/restore", "POST"),
    ("/api/zentrale/einrichten", "POST DELETE"),
    ("/api/leben/neu", "POST DELETE"),
    ("/api/zentrale/diagnose", "GET"),
    ("/api/zentrale/personen/{id}", "DELETE"),
    ("/api/zentrale/personen/{id}/rolle", "POST"),
    ("/api/zentrale/personen/{id}/gesehen", "POST"),
    ("/api/zentrale/geraete/{id}", "DELETE"),
];

fn refuse(status: StatusCode, code: &str, message: impl Into<eink_core::Say>) -> Response {
    ApiError::new(status, code, message).into_response()
}

fn at_home() -> Response {
    refuse(StatusCode::FORBIDDEN, "nur_zuhause", say!(de: "Das geht nur zu Hause, im WLAN des Rahmens.", en: "This only works at home, on the frame’s Wi-Fi."))
}

/// Der Wächter für unterwegs. Freigaben fürs Heimnetz (fremde Namen, Hotspot,
/// Client-Token, CORS, Betrieb ohne Passwort) gelten hier nicht, und die
/// Anmeldung von zu Hause auch nicht. Mit Rolle: Die Antwort noch filtern.
pub fn check(ctx: &Ctx, via: &Via, request: &mut Request) -> Result<Option<Zutritt>, Response> {
    let headers = request.headers();
    let host = only(headers, header::HOST);
    let named = request.uri().authority().is_none_or(|a| a.as_str().eq_ignore_ascii_case(&via.host));
    if !host.is_some_and(|h| h.eq_ignore_ascii_case(&via.host)) || !named {
        return Err(ApiError::old(StatusCode::MISDIRECTED_REQUEST, "unknown host").into_response());
    }
    if ctx.app.store.auth_hash().is_none() {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "password_first",
            say!(de: "Von unterwegs geht es erst, wenn der Rahmen ein Passwort hat. Lege es zu Hause unter Gerät fest.", en: "Away from home only works once the frame has a password. Set one at home under Settings."),
        ));
    }
    // Die Route, die auch bedient wird, und die aus der Liste müssen dieselbe sein.
    let method = request.method().as_str();
    let matched = request.extensions().get::<MatchedPath>().map_or("", |m| m.as_str());
    if matched.starts_with("/leitung/") {
        let known = LEITUNG.iter().any(|(r, m, vorraum)| *r == matched && *m == method && (*vorraum || !via.vorraum));
        return if known { Ok(None) } else { Err(at_home()) };
    }
    let route = routen::finden(method, request.uri().path()).filter(|r| r.pfad == matched && !via.vorraum);
    let Some(route) = route else { return Err(at_home()) };
    let clock = &ctx.app.clock;
    let guest = only(headers, eink_tunnel::SITZUNG).and_then(|t| ctx.gaeste.person(t, clock.now(), clock.synced()));
    let Some((person, guest)) = guest else {
        return Err(refuse(StatusCode::UNAUTHORIZED, "kennt_dich_nicht", say!(de: "Der Rahmen kennt dieses Gerät nicht. Verbinde es zu Hause am Rahmen.", en: "The frame doesn’t know this device. Connect it at home on the frame.")));
    };
    if route.recht != Recht::Ansehen && guest == Rolle::Gast {
        return Err(refuse(StatusCode::FORBIDDEN, "nur_ansehen", say!(de: "Du kannst diesen Rahmen ansehen, aber nichts ändern.", en: "You can view this frame but not change anything.")));
    }
    if route.recht == Recht::Besitzer && guest != Rolle::Besitzer {
        return Err(refuse(StatusCode::FORBIDDEN, "nur_besitzer", say!(de: "Das darf nur, wem der Rahmen gehört.", en: "Only the owner of the frame can do this.")));
    }
    ctx.takt.nehmen(route, &person, clock.mono()).map_err(IntoResponse::into_response)?;
    Ok(Some(Zutritt { person, rolle: guest, route }))
}

/// Antworten nur mit Namen von Fotos und Orten, nach denen gerade jemand sucht. Alles andere wird gefiltert.
fn ungefiltert(pfad: &str) -> bool {
    // Die Abholtage kommen aus der Datei, die der Fragende eben selbst geschickt hat.
    pfad == "/location_search" || pfad == "/api/pickups" || ["/api/photos", "/api/albums", "/api/trash"].iter().any(|p| pfad.starts_with(p))
}

/// Felder, die unterwegs immer leer sind, gleich wo sie stehen.
pub const SECRET_FIELDS: [&str; 15] = [
    "ssid", "ip", "icalUrl", "icalurl", "calendars", "pickups", "url", "feedUrl", "base_url", "token", "key_label", "location", "latitude", "longitude", "host",
];

/// Ersetzt geheime Angaben in Seiten durch Marken (`marken`), leert sonst die Felder oben und jeden Text, der eine Adresse enthält. Die zweite
/// Regel fängt, was jemand später an ein Feld anbaut, das hier niemand kennt.
pub async fn filter(ctx: &Ctx, Zutritt { person, rolle, route }: Zutritt, response: Response) -> Response {
    if response.status().is_success() && (route.inhalt == Inhalt::Bild || ungefiltert(route.pfad)) {
        return response;
    }
    if response.status().is_client_error() || response.status().is_server_error() {
        return fester_satz(response).await;
    }
    let (mut head, body) = response.into_parts();
    let json = head.headers.get(header::CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"application/json"));
    let bytes = match axum::body::to_bytes(body, 8 << 20).await {
        Ok(b) => b,
        Err(e) => return ApiError::internal(e).into_response(),
    };
    let Some(mut v) = json.then(|| serde_json::from_slice::<Value>(&bytes).ok()).flatten() else {
        // 304 und Ähnliches ohne Inhalt; alles andere ginge ungeprüft hinaus.
        return if bytes.is_empty() { Response::from_parts(head, Body::empty()) } else { ApiError::internal("response cannot be checked").into_response() };
    };
    if route.pfad == "/api/prefs" && head.status.is_success() {
        koerper::prefs(&mut v, rolle == Rolle::Gast);
    }
    if let Some(e) = v.get_mut("prefs").and_then(Value::as_object_mut).filter(|_| route.pfad == "/api/device/energy") {
        koerper::ohne_steckdose(e);
    }
    // Marken einer Vorlage gälten in keiner Seite; dort sind die Felder leer.
    let ohne = rolle == Rolle::Gast || route.pfad.starts_with("/api/templates");
    ctx.marken.hinaus(&mut v, (!ohne).then_some(person.as_str()));
    head.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(head, Body::from(v.to_string()))
}

/// Von einem Fehler gehen nur Code und fester Satz hinaus. Der Satz von zu Hause kann Adressen und Pfade nennen.
pub async fn fester_satz(response: Response) -> Response {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 << 10).await.unwrap_or_default();
    let v: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let code = v["code"].as_str().filter(|c| (1..=40).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')).unwrap_or("abgelehnt");
    ApiError::new(status, code, eink_tunnel::fehler::satz_vom_rahmen(code)).into_response()
}

pub fn clean(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                if SECRET_FIELDS.contains(&k.as_str()) && !v.is_null() {
                    *v = Value::Null;
                } else {
                    clean(v);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(clean),
        Value::String(s) if address(s) => *s = String::new(),
        _ => {}
    }
}

/// Webadresse, Zahlenadresse oder ein Name, den es nur im Heimnetz gibt.
pub fn address(s: &str) -> bool {
    s.contains("://")
        || s.split(|c: char| c.is_whitespace() || "/()[],;\"'<>".contains(c)).any(|w| {
            let host = w.rsplit_once(':').filter(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())).map_or(w, |(h, _)| h);
            let l = host.trim_end_matches('.').to_ascii_lowercase();
            l.parse::<std::net::Ipv4Addr>().is_ok()
                || (w.matches(':').count() > 1 && w.parse::<std::net::Ipv6Addr>().is_ok())
                || crate::guard::LOCAL_SUFFIXES.iter().any(|e| l.len() > e.len() && l.ends_with(e))
        })
}

/// Der Wert eines Kopfs, der genau einmal da sein muss.
fn only(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    let mut all = headers.get_all(name).iter();
    let first = all.next()?.to_str().ok()?;
    all.next().is_none().then_some(first)
}

/// Kein Zwischenspeicher auf dem Weg darf Fotos oder Antworten behalten, und
/// keine Seite nebenan darf sie einbinden.
pub fn seal(path: &str, response: &mut Response) {
    let asset = path.starts_with("/static/") && response.status().is_success();
    let headers = response.headers_mut();
    headers.insert(header::HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("same-origin"));
    let private = headers
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|w| matches!(w.trim(), "private" | "no-store")));
    if !asset && !private {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    }
}

#[cfg(test)]
pub mod tests {
    use eink_tunnel::routen::ROUTEN;

    use super::*;

    /// Alle Routen samt Methoden, aus dem Quelltext gelesen.
    pub fn routes() -> Vec<(String, String)> {
        let mut out = Vec::new();
        for source in [include_str!("api/mod.rs"), include_str!("frames.rs")] {
            for part in source.split(".route(").skip(1) {
                let route = part.split('"').nth(1).unwrap();
                // Bis zur schließenden Klammer des Aufrufs.
                let mut depth = 1;
                let end = part.find(|c| {
                    depth += i32::from(c == '(') - i32::from(c == ')');
                    depth == 0
                });
                let call = &part[..end.unwrap()];
                for (word, method) in
                    [("get(", "GET"), ("post(", "POST"), ("put(", "PUT"), ("patch(", "PATCH"), ("delete(", "DELETE")]
                {
                    let own = |i: usize| !call[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':');
                    if call.match_indices(word).any(|(i, _)| own(i)) {
                        out.push((route.to_string(), method.to_string()));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn addresses_are_found_and_names_are_not() {
        for bad in ["http://a.example/x.ics", "webcal://x", "192.168.7.20", "Fehler (10.0.0.4:8123)", "homeassistant.local", "nas.fritz.box:80", "fe80::1"] {
            assert!(address(bad), "{bad}");
        }
        for good in ["", "Küche", "Oma & Opa", "12:30", "2.1.0", "Bild 1.jpg", "Montag, 4.5.", "2027-01-01T00:00:00Z", "a.b.c"] {
            assert!(!address(good), "{good}");
        }
    }

    /// Auch Adressen ohne `://`, die der zweiten Regel entgehen, und die Namen dazu.
    #[test]
    fn a_list_of_calendars_stays_at_home() {
        let mut v = serde_json::json!({ "elements": [{ "type": "widget_calendar", "properties": {
            "title": "Termine", "icalUrl": "kalender.example/geheim-1",
            "calendars": [{ "name": "geheim-2", "mark": "G" }, { "icalUrl": "kalender.example/geheim-3", "name": "geheim-4" }] } }],
            "loose": [{ "icalUrl": "kalender.example/geheim-5" }] });
        clean(&mut v);
        let text = v.to_string();
        assert!(!text.contains("geheim") && text.contains("Termine"), "{text}");
    }

    #[test]
    fn pickup_days_and_their_address_stay_at_home() {
        let mut v = serde_json::json!({ "elements": [{ "type": "widget_pickups", "properties": {
            "layout": "list", "icalUrl": "entsorger.example/geheim-1", "pickups": [{ "day": "2027-01-04", "title": "geheim-2" }] } }] });
        clean(&mut v);
        let text = v.to_string();
        assert!(!text.contains("geheim") && !text.contains("2027") && text.contains("layout"), "{text}");
    }

    #[test]
    fn every_route_is_in_exactly_one_list() {
        let flat = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter().flat_map(|(r, ms)| ms.split(' ').map(|m| (r.to_string(), m.to_string()))).collect()
        };
        let away = ROUTEN.iter().map(|r| (r.pfad.to_string(), r.methode.to_string()));
        let server = LEITUNG.iter().map(|(r, m, _)| (r.to_string(), m.to_string()));
        let mut listed: Vec<_> = flat(HOME).into_iter().chain(away).chain(server).collect();
        let mut real = routes();
        assert!(real.len() > 120, "{}", real.len());
        listed.sort();
        real.sort();
        let missing: Vec<_> = real.iter().filter(|r| !listed.contains(r)).collect();
        assert!(missing.is_empty(), "zu Hause oder unterwegs? {missing:?}");
        assert_eq!(listed, real, "doppelt oder ohne Route");
    }
}
