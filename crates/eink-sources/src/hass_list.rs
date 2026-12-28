//! Liste der Geräte aus Home Assistant zum Aussuchen. `/api/states` wird beim
//! Lesen gefiltert, damit auch Tausende Geräte auf einen Pi Zero passen. Das
//! Token geht nur in die Kopfzeile und an den eingestellten Rechner.

use std::collections::HashMap;
use std::io::{BufReader, Read};

use eink_core::ports::{HassEntity, PortError};
use eink_core::{say, FetchError, HassConfig, Store};
use serde::de::{Deserializer as _, SeqAccess, Visitor};
use serde::Deserialize;

use crate::http::{origin, user_url, Http, Request};
use crate::Timeouts;

const STATES_LIMIT: u64 = 32 << 20;
const AREAS_LIMIT: u64 = 2 << 20;
const MAX_LISTED: usize = 5000;
/// Raum je Gerät, eine Zeile je Raum. Geht nicht mit jedem Schlüssel; dann
/// fehlen nur die Räume.
const AREAS: &str = r#"{"template":"{% for a in areas() %}{{ area_name(a) }}\t{{ area_entities(a)|join(',') }}\n{% endfor %}"}"#;

#[derive(Deserialize)]
struct State {
    entity_id: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    attributes: Attributes,
}

#[derive(Default, Deserialize)]
struct Attributes {
    #[serde(default)]
    unit_of_measurement: Option<String>,
    #[serde(default)]
    friendly_name: Option<String>,
}

fn fits(kind: &str, id: &str, state: &str, unit: Option<&str>) -> bool {
    let domain = id.split('.').next().unwrap_or_default();
    match kind {
        "temperature" => state.trim().parse::<f64>().is_ok_and(f64::is_finite),
        // Nur Zähler, keine Momentanleistung.
        "energy" => matches!(unit, Some("kWh" | "Wh" | "MWh")) && state.trim().parse::<f64>().is_ok_and(f64::is_finite),
        "alarm" => domain == "alarm_control_panel",
        "presence" => matches!(domain, "person" | "device_tracker"),
        _ => true,
    }
}

fn short(mut s: String, max: usize) -> String {
    if let Some((i, _)) = s.char_indices().nth(max) {
        s.truncate(i);
    }
    s
}

/// Liest die Liste Eintrag für Eintrag und behält nur, was passt.
struct Pick<'a>(&'a str);

impl<'de> Visitor<'de> for Pick<'_> {
    type Value = Vec<HassEntity>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a list of states")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::new();
        while let Some(s) = seq.next_element::<State>()? {
            if out.len() < MAX_LISTED && s.entity_id.len() <= 255 && fits(self.0, &s.entity_id, &s.state, s.attributes.unit_of_measurement.as_deref()) {
                out.push(HassEntity {
                    name: short(s.attributes.friendly_name.unwrap_or_default(), 100),
                    area: String::new(),
                    state: short(s.state, 40),
                    unit: short(s.attributes.unit_of_measurement.unwrap_or_default(), 16),
                    id: s.entity_id,
                });
            }
        }
        Ok(out)
    }
}

fn parse(body: impl Read, kind: &str) -> Result<Vec<HassEntity>, serde_json::Error> {
    let mut json = serde_json::Deserializer::from_reader(BufReader::new(body));
    let out = json.deserialize_seq(Pick(kind))?;
    json.end()?;
    Ok(out)
}

fn add_areas(list: &mut [HassEntity], text: &str) {
    let mut areas = HashMap::new();
    for line in text.lines() {
        let Some((area, ids)) = line.split_once('\t') else { continue };
        for id in ids.split(',') {
            areas.insert(id.trim(), area.trim());
        }
    }
    for e in list {
        if let Some(area) = areas.get(e.id.as_str()) {
            e.area = short((*area).to_string(), 60);
        }
    }
}

fn problem(error: &FetchError, reason: &str) -> PortError {
    // Nie 401: Die Oberfläche hielte das für eine abgelaufene Anmeldung.
    match error {
        FetchError::Unauthorized => PortError::new(502, "hass_token", say!(de: "Home Assistant lehnt den Zugangsschlüssel ab. Lege dort einen neuen an und trage ihn unter Gerät ein.", en: "Home Assistant rejects the access token. Create a new one there and enter it under Settings.")),
        _ if reason.contains("Zertifikat") => PortError::new(502, "hass_certificate", say!(de: "Dem Zertifikat von Home Assistant kann der Rahmen nicht vertrauen. Selbst ausgestellte Zertifikate gehen nicht. Trage unter Gerät die Adresse mit http:// ein.", en: "The frame can’t trust Home Assistant’s certificate. Self-signed certificates don’t work. Enter the address with http:// under Settings.")),
        FetchError::Http(404) => PortError::new(502, "hass_address", say!(de: "Unter dieser Adresse antwortet kein Home Assistant. Prüfe die Adresse unter Gerät.", en: "No Home Assistant answers at this address. Check the address under Settings.")),
        FetchError::Http(_) => PortError::new(502, "hass_error", say!(de: "Home Assistant meldet einen Fehler. Versuche es gleich noch einmal.", en: "Home Assistant reports an error. Try again in a moment.")),
        _ => PortError::new(502, "hass_offline", say!(de: "Home Assistant ist nicht erreichbar. Läuft es, und stimmt die Adresse unter Gerät?", en: "Home Assistant can’t be reached. Is it running, and is the address under Settings correct?")),
    }
}

/// Darf aus mehreren Fäden gerufen werden; es läuft immer nur eine Abfrage.
pub struct HassDirectory {
    store: Store,
    http: std::sync::Mutex<Http>,
    timeouts: Timeouts,
}

impl HassDirectory {
    pub fn new(store: Store) -> Self {
        HassDirectory { store, http: std::sync::Mutex::new(Http::new()), timeouts: Timeouts::default() }
    }

    #[cfg(test)]
    fn with_timeouts(mut self, timeouts: Timeouts) -> Self {
        self.timeouts = timeouts;
        self
    }

    pub fn list(&self, kind: &str) -> Result<Vec<HassEntity>, PortError> {
        let not_configured = || PortError::new(409, "hass_missing", say!(de: "Home Assistant ist noch nicht verbunden.", en: "Home Assistant isn’t connected yet."));
        let config = self.store.hass().filter(HassConfig::configured).ok_or_else(not_configured)?;
        let base = user_url(&config.base_url).map_err(|_| not_configured())?;
        let base = base.trim_end_matches('/');
        let token = config.token.trim();
        if !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(problem(&FetchError::Unauthorized, ""));
        }
        let http = self.http.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let request = |url, limit| Request {
            what: "Home Assistant",
            url,
            limit,
            limits: self.timeouts.lan(),
            bearer: Some(token),
            pinned: true,
            away: false,
        };
        let failed = |e: FetchError, reason: String| {
            log::warn!("entity list from {}: {reason}", origin(base));
            problem(&e, &reason)
        };
        let url = format!("{base}/api/states");
        let body = http.stream(&request(&url, STATES_LIMIT), None).map_err(|(e, r)| failed(e, r))?;
        let mut list = parse(body, kind).map_err(|e| {
            let why = if e.is_io() { "transfer aborted or too large" } else { "unreadable answer" };
            failed(FetchError::Invalid, why.into())
        })?;
        let url = format!("{base}/api/template");
        if let Ok(body) = http.stream(&request(&url, AREAS_LIMIT), Some(AREAS.as_bytes())) {
            let mut text = String::new();
            if BufReader::new(body).read_to_string(&mut text).is_ok() {
                add_areas(&mut list, &text);
            }
        }
        list.sort_by(|a, b| (a.area.is_empty(), &a.area, &a.name, &a.id).cmp(&(b.area.is_empty(), &b.area, &b.name, &b.id)));
        Ok(list)
    }
}

#[cfg(test)]
mod tests;
