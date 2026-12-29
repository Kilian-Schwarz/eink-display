//! HTTP-API, Anmeldung und eingebettete Oberfläche. Kein Rendern, kein Netz,
//! Dateien nur über [`Store`].

use std::sync::Arc;

use eink_core::ports::{DevicePort, DisplayPort, LookupPort};
use eink_core::{Clock, Engine, Peers, RemotePort, Store, ZentralePort};

mod api;
mod assets;
mod auth;
mod away;
mod config;
mod diagnose;
mod frames;
mod gaeste;
mod proben;
mod guard;
mod http;
mod marken;
mod server;
mod tuer;
mod zuhause;
#[cfg(test)]
mod tests;

pub use axum::{body::Body, Router};
pub use away::{answer_away, Via, SECRET_FIELDS};
#[cfg_attr(test, allow(unused_imports))]
pub use api::share::shelf as pages;
pub use config::Config;
pub use server::serve;

/// Alles, was die Endpunkte brauchen.
#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub engine: Arc<dyn Engine>,
    pub clock: Arc<dyn Clock>,
    pub config: Arc<Config>,
    /// Netz und Gerät, umgesetzt außerhalb dieses Crates.
    pub device: Arc<dyn DevicePort>,
    /// Ortssuche, Widget-Texte und das gepackte Bild.
    pub lookup: Arc<dyn LookupPort>,
    /// Erkennung und Auswahl des Displays.
    pub display: Arc<dyn DisplayPort>,
    /// Fernzugriff über ein VPN.
    pub remote: Arc<dyn RemotePort>,
    /// Fernzugriff über die Zentrale.
    pub zentrale: Arc<dyn ZentralePort>,
    /// Gleichlauf mit anderen Rahmen.
    pub peers: Arc<dyn Peers>,
}

/// Fertiger Router samt Wächter. Übernimmt dabei einmalig Passwort und
/// Home-Assistant-Zugang aus der Umgebung (kostet eine bcrypt-Runde).
///
/// Braucht [`serve`]: Ohne die Verbindungsangaben von dort greifen weder
/// Ratenbegrenzung je Adresse noch Lesezeitlimit.
pub fn router(state: AppState) -> axum::Router {
    api::router(state)
}

/// Bündler des Bauskripts, hier nur für seine Tests.
#[cfg(test)]
#[path = "../bundle.rs"]
mod bundle;
