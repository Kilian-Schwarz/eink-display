//! Der Inhalt von Anfragen von unterwegs: Größe, Takt, gespeicherte Werte
//! statt Marken, und was sich nur zu Hause ändern lässt.

use eink_core::say;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::Duration;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use eink_core::PageRef;
use eink_tunnel::routen::{Route, FOTO};
use serde_json::{json, Map, Value};

use crate::api::Ctx;
use crate::http::{blocking, ApiError};
use crate::marken::Fehler;

/// Anfragen je Wegart und Person: (Name, Anzahl, Zeitraum). Alle zusammen
/// dürfen [`ALLE`]-mal so viel, damit eine die übrigen nicht aussperrt.
fn art(r: &Route) -> Option<(&'static str, usize, Duration)> {
    const MIN: Duration = Duration::from_secs(60);
    const STD: Duration = Duration::from_secs(3600);
    let name = r.art()?;
    let (zahl, je) = match name {
        "vorschau" => (90, MIN),
        "abruf" => (40, MIN),
        // Alle 0,6 s eine Nachricht, schneller zeichnet das Display nicht.
        "malen" => (120, MIN),
        "geraet" => (6, STD),
        _ => (240, STD),
    };
    Some((name, zahl, je))
}

pub const ALLE: usize = 3;

type Reihen = HashMap<(&'static str, String), VecDeque<Duration>>;

/// Bremse für alles, was unterwegs Arbeit macht. Ein Neustart beginnt von vorn.
#[derive(Default)]
pub struct Takt(Mutex<Reihen>);

impl Takt {
    pub fn nehmen(&self, r: &Route, person: &str, now: Duration) -> Result<(), ApiError> {
        let Some((name, zahl, je)) = art(r) else { return Ok(()) };
        let mut alle = crate::auth::lock(&self.0);
        alle.retain(|(art, _), q| {
            while *art == name && q.front().is_some_and(|t| now.saturating_sub(*t) >= je) {
                q.pop_front();
            }
            !q.is_empty()
        });
        let zusammen: usize = alle.iter().filter(|(k, _)| k.0 == name).map(|(_, q)| q.len()).sum();
        let q = alle.entry((name, person.to_string())).or_default();
        if q.len() >= zahl || zusammen >= zahl * ALLE {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "zu_schnell", say!(de: "Das waren viele Anfragen auf einmal. Versuche es gleich noch einmal.", en: "That was a lot of requests at once. Try again in a moment.")));
        }
        q.push_back(now);
        Ok(())
    }
}

fn zuhause() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "nur_zuhause", say!(de: "Das geht nur zu Hause, im WLAN des Rahmens.", en: "This only works at home, on the frame’s Wi-Fi."))
}

impl From<Fehler> for ApiError {
    fn from(f: Fehler) -> Self {
        match f {
            Fehler::Unbekannt => ApiError::new(StatusCode::CONFLICT, "marke_unbekannt", say!(de: "Diese Seite wurde inzwischen geändert. Lade sie neu.", en: "This page has been changed in the meantime. Reload it.")),
            Fehler::NurOeffentlich => ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "nur_oeffentlich", say!(de: "Diese Adresse geht von unterwegs nicht. Trag sie zu Hause ein.", en: "This address doesn’t work from away. Enter it at home.")),
            Fehler::NurZuhause => zuhause(),
        }
    }
}

/// Prüft und ergänzt den Inhalt, bevor der Weg ihn sieht.
pub async fn herein(ctx: &Ctx, zutritt: &crate::away::Zutritt, request: Request) -> Result<Request, Response> {
    let (route, person) = (zutritt.route, zutritt.person.clone());
    if route.anfrage == 0 || route.anfrage == FOTO {
        return Ok(request);
    }
    let (mut head, body) = request.into_parts();
    let grenze = usize::try_from(route.anfrage).unwrap_or(usize::MAX);
    let bytes = axum::body::to_bytes(body, grenze)
        .await
        .map_err(|_| ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "zu_gross", say!(de: "Das ist zu groß.", en: "That’s too big.")).into_response())?;
    let umbau = matches!(
        (route.methode, route.pfad),
        ("PUT", "/api/designs/{id}") | ("POST", "/api/designs" | "/api/templates" | "/api/render" | "/api/widget_content" | "/update_settings" | "/api/clock/seconds")
            | ("PATCH", "/api/templates/{id}" | "/api/designs/{id}" | "/api/prefs" | "/api/device/energy")
    );
    if !umbau {
        return Ok(Request::from_parts(head, Body::from(bytes)));
    }
    let Ok(Value::Object(mut v)) = serde_json::from_slice(&bytes) else {
        return Err(ApiError::invalid(say!(de: "Diese Angaben passen nicht.", en: "These details don’t work.")).into_response());
    };
    let kennung = head.uri.path().rsplit('/').next().unwrap_or_default().to_string();
    let c = ctx.clone();
    let v = blocking(move || umbauen(&c, route, &person, &kennung, &mut v).map(|()| v))
        .await
        .and_then(|r| r)
        .map_err(IntoResponse::into_response)?;
    head.headers.remove(header::CONTENT_LENGTH);
    Ok(Request::from_parts(head, Body::from(Value::Object(v).to_string())))
}

fn umbauen(ctx: &Ctx, route: &Route, person: &str, id: &str, v: &mut Map<String, Value>) -> Result<(), ApiError> {
    let store = &ctx.app.store;
    let marken = &ctx.marken;
    match (route.methode, route.pfad) {
        ("PUT", "/api/designs/{id}") => {
            // Unterwegs fehlt der Inhalt einer Seite mit WLAN-Code; Speichern würde ihn löschen.
            if store.design(id).is_ok_and(|d| d.has_wifi_code()) {
                return Err(zuhause());
            }
            flaeche_passt(v.get("canvas"), store.design(id).ok().as_deref())?;
            if let Some(e) = v.get_mut("elements") {
                seite_passt(e, store.design(id).ok().as_deref())?;
                marken.herein(person, Some(id), e)?;
            }
        }
        ("POST", _) if ["/api/designs", "/api/templates"].contains(&route.pfad) => {
            flaeche_passt(v.get("canvas"), None)?;
            if let Some(e) = v.get_mut("elements") {
                seite_passt(e, None)?;
                marken.herein(person, None, e)?;
            }
        }
        // Eine Vorlage zeigt unterwegs keine geheimen Angaben; mitgespeichert gingen sie verloren.
        ("PATCH", "/api/templates/{id}" | "/api/designs/{id}") if v.contains_key("elements") => return Err(zuhause()),
        (_, "/api/render") => {
            let mut page: PageRef = v.get("page").cloned().and_then(|p| serde_json::from_value(p).ok()).ok_or_else(|| ApiError::invalid(say!(de: "Diese Seite passt nicht.", en: "This page doesn’t work.")))?;
            if let PageRef::Inline(d) = &mut page {
                let mut e = json!(d.elements);
                flaeche_passt(Some(&json!(d.canvas)), store.design(&d.id).ok().as_deref())?;
                seite_passt(&e, store.design(&d.id).ok().as_deref())?;
                marken.herein(person, Some(&d.id), &mut e)?;
                d.elements = serde_json::from_value(e).map_err(ApiError::internal)?;
            }
            v.insert("page".into(), json!(page));
            // Sonst überholte eine Vorschau von unterwegs die zu Hause.
            let client = format!("fern:{}", v.get("client_id").and_then(Value::as_str).unwrap_or_default());
            v.insert("client_id".into(), json!(client));
        }
        (_, "/api/widget_content") => {
            let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            let (seite, element, art) = (text("page"), text("element"), text("type"));
            if let Some(p) = v.get_mut("properties") {
                angaben_passen(p)?;
                marken.element(person, &seite, &element, &art, p)?;
            }
        }
        (_, "/update_settings") if ["display_type", "setup_completed"].iter().any(|k| v.contains_key(*k)) => return Err(zuhause()),
        ("PATCH", "/api/prefs") => {
            const FREI: [&str; 7] = ["timezone", "place", "holiday_state", "people", "device_name", "clock_quiet", "energy"];
            if v.keys().any(|k| !FREI.contains(&k.as_str())) {
                return Err(zuhause());
            }
            if let Some(e) = v.get_mut("energy") {
                steckdose_bleibt(ctx, e)?;
            }
            if let Some(Value::Object(ort)) = v.get_mut("place") {
                if !ort.get("lat").is_some_and(Value::is_number) || !ort.get("lon").is_some_and(Value::is_number) {
                    let alt = store.prefs().place.filter(|a| ort.get("name").and_then(Value::as_str) == Some(&a.name));
                    v.insert("place".into(), json!(alt.ok_or_else(|| ApiError::invalid(say!(de: "Wähle den Ort aus der Liste.", en: "Pick the place from the list.")))?));
                }
            }
        }
        ("PATCH", "/api/device/energy") if v.contains_key("plug") => return Err(zuhause()),
        (_, "/api/clock/seconds") if !["10m", "1h"].contains(&v.get("for").and_then(Value::as_str).unwrap_or("10m")) => return Err(zuhause()),
        _ => {}
    }
    Ok(())
}

/// Welches Gerät von Home Assistant den Strom misst, steht nur zu Hause.
/// Fehlt es, bleibt das gespeicherte. Eine Liste läse serde als Felder der Reihe nach.
fn steckdose_bleibt(ctx: &Ctx, energy: &mut Value) -> Result<(), ApiError> {
    let Value::Object(e) = energy else { return Err(ApiError::invalid(say!(de: "Diese Angaben passen nicht.", en: "These details don’t work."))) };
    if e.get("plug").is_some_and(|p| p.as_str() != Some("")) {
        return Err(zuhause());
    }
    e.insert("plug".into(), json!(ctx.app.store.prefs().energy.plug));
    Ok(())
}

const ELEMENTE: usize = 400;
const TEXT: usize = 4 << 10;
const KALENDER: usize = 5;
/// Lage und Maße in Punkten; das größte Display hat 1600.
const MASS: f64 = 10_000.0;
const SCHRIFT: f64 = 1000.0;

/// Eine winzige Fläche würde beim Zeichnen riesig vergrößert, mit allem darauf.
fn flaeche_passt(neu: Option<&Value>, da: Option<&eink_core::Design>) -> Result<(), ApiError> {
    let gleich = |c: &Value| da.is_some_and(|d| c["width"] == d.canvas.width && c["height"] == d.canvas.height);
    let gut = |v: &Value| v.as_f64().is_none_or(|v| (100.0..=MASS).contains(&v));
    match neu {
        Some(c) if !gleich(c) && !(gut(&c["width"]) && gut(&c["height"])) => Err(zu_viel()),
        _ => Ok(()),
    }
}

/// Zahlen stehen in den Angaben auch als Text, der Zeichner liest beides.
fn zahl(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// Was eine Seite von unterwegs höchstens enthalten darf. Alles davon zeichnet
/// der Rahmen im selben Faden wie sein Display.
fn seite_passt(elemente: &Value, da: Option<&eink_core::Design>) -> Result<(), ApiError> {
    let alle = elemente.as_array().map_or(&[][..], Vec::as_slice);
    if alle.len() > ELEMENTE {
        return Err(zu_viel());
    }
    let mut zahl: HashMap<&str, usize> = HashMap::new();
    for e in alle {
        *zahl.entry(e["id"].as_str().unwrap_or_default()).or_default() += 1;
        let masse = ["x", "y", "width", "height", "rotation"];
        if masse.iter().any(|k| e[*k].as_f64().is_some_and(|v| v.abs() > MASS)) {
            return Err(zu_viel());
        }
        angaben_passen(&e["properties"])?;
    }
    // Alte Seiten von zu Hause können doppelte Kennungen haben. Die bleiben, neue kommen nicht dazu.
    let bisher = |id: &str| da.map_or(0, |d| d.elements.iter().filter(|e| e.id == id).count());
    if zahl.into_iter().any(|(id, n)| n > 1 && !id.is_empty() && n > bisher(id)) {
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "element_doppelt", say!(de: "Zwei Elemente dieser Seite haben dieselbe Kennung. Lade die Seite neu.", en: "Two elements on this page have the same ID. Reload the page.")));
    }
    Ok(())
}

fn angaben_passen(p: &Value) -> Result<(), ApiError> {
    fn kurz(v: &Value) -> bool {
        match v {
            Value::String(s) => s.len() <= TEXT,
            Value::Array(a) => a.iter().all(kurz),
            Value::Object(m) => m.iter().all(|(k, v)| k.len() <= TEXT && kurz(v)),
            _ => true,
        }
    }
    let schrift = ["fontSize", "minFontSize", "strokeWidth", "rx", "ry"].iter().any(|k| zahl(&p[*k]).is_some_and(|v| v.abs() > SCHRIFT));
    let kalender = p["calendars"].as_array().is_some_and(|c| c.len() > KALENDER);
    if schrift || kalender || !kurz(p) { Err(zu_viel()) } else { Ok(()) }
}

fn zu_viel() -> ApiError {
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "seite_zu_voll", say!(de: "Diese Seite ist für unterwegs zu umfangreich. Bearbeite sie zu Hause.", en: "This page is too large to edit from away. Edit it at home."))
}

/// `/api/prefs` für unterwegs: nur Bekanntes, nie Koordinaten. Gäste sehen,
/// was die Anzeige braucht, keine Geburtstage und keinen Ort.
pub fn prefs(v: &mut Value, gast: bool) {
    const GAST: &[&str] = &["timezone", "holiday_state", "device_name", "panel_mode"];
    const MEHR: &[&str] = &["place", "people", "clock_quiet", "nearby_hidden", "energy", "panel_type", "gray_levels", "rotate180", "fast_wifi", "auto_update", "update_channel", "usage_reports"];
    let Value::Object(m) = v else { return };
    m.retain(|k, _| GAST.contains(&k.as_str()) || (!gast && MEHR.contains(&k.as_str())));
    if let Some(Value::Object(ort)) = m.get_mut("place") {
        ort.retain(|k, _| k == "name");
    }
    if let Some(Value::Object(energy)) = m.get_mut("energy") {
        ohne_steckdose(energy);
    }
}

/// Die Kennung der Steckdose ist ein Name aus dem Haushalt.
pub fn ohne_steckdose(energy: &mut Map<String, Value>) {
    if energy.get("plug").is_some_and(|p| p.as_str() != Some("")) {
        energy.insert("plug".into(), json!(""));
    }
}
