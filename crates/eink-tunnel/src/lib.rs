//! Dauerverbindung eines Rahmens zur Zentrale.
//!
//! Der Rahmen öffnet einen WebSocket nach außen und weist sich mit seinem
//! Schlüssel aus ([`login`]). Danach läuft darin HTTP/2 mit vertauschten
//! Rollen: Die Zentrale stellt die Anfragen, der Rahmen beantwortet sie
//! ([`frame`]). Die Zentrale selbst gehört nicht zu diesem Projekt. Einen Befehlskanal gibt es nicht.

pub mod anmeldung;
pub mod bild;
pub mod direkt;
pub mod fehler;
pub mod link;
pub mod partner;
pub mod login;
pub mod pipe;
pub mod probe;
pub mod routen;
pub mod server;
pub mod sprache;
pub mod stand;

#[cfg(feature = "frame")]
pub mod frame;

use std::time::Duration;

use hyper::header::{self, HeaderMap, HeaderName};

/// Abstand der Lebenszeichen, wenn nichts anderes eingestellt ist.
pub const BEAT: Duration = Duration::from_secs(55);
/// So lange darf die Antwort auf ein Lebenszeichen dauern.
pub const PATIENCE: Duration = Duration::from_secs(20);
/// Anfragen zugleich je Rahmen.
pub const MAX_STREAMS: u32 = 32;
/// Pfad auf der Geräteadresse der Zentrale.
pub const PATH: &str = "/v1";
/// Kopf, in dem die Zentrale dem Rahmen den Absender nennt. Sie entfernt ihn
/// aus jeder Anfrage, bevor sie ihn setzt; der Rahmen liest ihn nur hier.
pub const SENDER: HeaderName = HeaderName::from_static("x-eink-sender");
/// Kopf mit der Sitzung, die der Rahmen diesem Browser gegeben hat. Der Server
/// entfernt ihn aus jeder Browseranfrage und setzt ihn aus dem Cookie.
pub const SITZUNG: HeaderName = HeaderName::from_static("x-eink-sitzung");

/// Entfernt Köpfe, die nur für eine Verbindung gelten (RFC 9110, 7.6.1).
pub fn strip_hop_headers(headers: &mut HeaderMap) {
    let named: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    let fixed = [
        header::CONNECTION,
        header::TRANSFER_ENCODING,
        header::UPGRADE,
        header::TE,
        header::TRAILER,
        header::PROXY_AUTHENTICATE,
        header::PROXY_AUTHORIZATION,
        HeaderName::from_static("keep-alive"),
        HeaderName::from_static("proxy-connection"),
        HeaderName::from_static("http2-settings"),
    ];
    for name in named.iter().chain(&fixed) {
        headers.remove(name);
    }
}
