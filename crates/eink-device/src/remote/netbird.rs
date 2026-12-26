//! NetBird, beim Anbieter oder selbst betrieben.

use eink_core::ports::PortError;
use eink_core::{RemoteProvider, RemoteRequest, RemoteState, RemoteStatus};
use serde_json::Value;

use super::{clean_name, request_text, Fields, Helper, Interface, Provider};

pub struct Netbird;

impl Provider for Netbird {
    fn id(&self) -> RemoteProvider {
        RemoteProvider::Netbird
    }

    fn request(&self, r: &RemoteRequest, _: &[Interface]) -> Result<String, PortError> {
        request_text(r)
    }

    fn read(&self, helper: &dyn Helper, _: &Fields, out: &mut RemoteStatus) {
        let Some(v) = helper.read("netbird.json").and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
            return;
        };
        out.state = match v["daemonStatus"].as_str().unwrap_or("") {
            // Ältere Fassungen nennen den Zustand nicht.
            "Connected" => RemoteState::Connected,
            "" if v["management"]["connected"] == true => RemoteState::Connected,
            "Connecting" => RemoteState::Connecting,
            "NeedsLogin" | "SessionExpired" | "LoginFailed" => RemoteState::Expired,
            _ => RemoteState::Off,
        };
        let ip = v["netbirdIp"].as_str().unwrap_or("");
        out.address = ip.split('/').next().and_then(|ip| ip.parse().ok());
        out.name = v["fqdn"].as_str().and_then(clean_name);
        // Nur bei Anmeldung per Link; ein Schlüssel läuft nicht ab.
        out.expires = v["sessionExpiresAt"].as_str().filter(|t| !t.starts_with("0001")).map(Into::into);
    }
}
