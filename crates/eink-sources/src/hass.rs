//! Zustände aus Home Assistant, nur lesend. Das Token geht ausschließlich in
//! die Kopfzeile und nur an den eingestellten Rechner.

use eink_core::{FetchError, HassConfig, HassState};
use serde::Deserialize;

use crate::http::{user_url, Http, Limits, Request};

const LIMIT: u64 = 1 << 20;

#[derive(Deserialize)]
struct State {
    state: String,
    #[serde(default)]
    attributes: Attributes,
}

#[derive(Default, Deserialize)]
struct Attributes {
    unit_of_measurement: Option<String>,
    friendly_name: Option<String>,
}

/// Alles außer den unbedenklichen Zeichen wird kodiert, damit eine Kennung den
/// Pfad nicht verlassen kann.
fn segment(entity: &str) -> Result<String, FetchError> {
    let entity = entity.trim();
    if matches!(entity, "" | "." | "..") {
        return Err(FetchError::NotConfigured);
    }
    Ok(entity
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'_' | b'-' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect())
}

pub(crate) fn fetch(
    http: &Http,
    config: Option<HassConfig>,
    entity: &str,
    limits: Limits,
) -> Result<HassState, FetchError> {
    let config = config
        .filter(HassConfig::configured)
        .ok_or(FetchError::NotConfigured)?;
    let base = user_url(&config.base_url)?;
    let url = format!(
        "{}/api/states/{}",
        base.trim_end_matches('/'),
        segment(entity)?
    );
    // Ein Token mit Zeilenumbruch oder Ähnlichem ließe sich nicht senden.
    let token = config.token.trim();
    if !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(FetchError::Unauthorized);
    }
    let body = http.get(&Request {
        what: "Home Assistant",
        url: &url,
        limit: LIMIT,
        limits,
        bearer: Some(token),
        pinned: true,
        away: false,
    })?;
    let state: State = serde_json::from_slice(&body.bytes).map_err(|_| {
        log::warn!("Home Assistant: Antwort ist unlesbar");
        FetchError::Invalid
    })?;
    Ok(HassState {
        entity: entity.trim().to_string(),
        state: state.state,
        name: state.attributes.friendly_name.unwrap_or_default(),
        unit: state.attributes.unit_of_measurement.unwrap_or_default(),
    })
}
