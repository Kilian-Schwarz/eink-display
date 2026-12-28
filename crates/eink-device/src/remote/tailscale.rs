//! Tailscale, mit eigenem Server Headscale.

use eink_core::ports::PortError;
use eink_core::{say, RemoteProvider, RemoteRequest, RemoteState, RemoteStatus};
use serde_json::Value;

use super::{clean_name, invalid, request_text, Fields, Helper, Interface, Provider};

pub struct Tailscale;

impl Provider for Tailscale {
    fn id(&self) -> RemoteProvider {
        RemoteProvider::Tailscale
    }

    fn request(&self, r: &RemoteRequest, _: &[Interface]) -> Result<String, PortError> {
        let key = r.key.trim();
        // Damit ließe sich das ganze Konto verwalten; das gehört auf keinen Rahmen.
        if key.starts_with("tskey-api-") || key.starts_with("tskey-client-") || key.starts_with("tskey-scim-") {
            return Err(invalid(say!(de: "Das ist ein Schlüssel für die Verwaltung deines Kontos. Nimm einen „Auth key“, er beginnt mit tskey-auth-.", en: "That key is for managing your account. Use an “auth key”; it starts with tskey-auth-.")));
        }
        request_text(r)
    }

    fn read(&self, helper: &dyn Helper, _: &Fields, out: &mut RemoteStatus) {
        let Some(v) = helper.read("tailscale.json").and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
            return;
        };
        let me = &v["Self"];
        out.state = match v["BackendState"].as_str().unwrap_or("") {
            _ if me["Expired"] == true => RemoteState::Expired,
            "Running" => RemoteState::Connected,
            "Starting" => RemoteState::Connecting,
            "NeedsMachineAuth" => RemoteState::Approval,
            "NeedsLogin" => RemoteState::Expired,
            _ => RemoteState::Off,
        };
        let ips = me["TailscaleIPs"].as_array().or(v["TailscaleIPs"].as_array());
        let mut ips = ips.into_iter().flatten().filter_map(|ip| ip.as_str()?.parse::<std::net::IpAddr>().ok());
        out.address = ips.find(|ip| ip.is_ipv4());
        out.name = me["DNSName"].as_str().and_then(clean_name);
        out.expires = me["KeyExpiry"].as_str().filter(|t| !t.starts_with("0001")).map(Into::into);
    }
}
