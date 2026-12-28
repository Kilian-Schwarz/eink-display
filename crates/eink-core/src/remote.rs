//! Fernzugriff über ein VPN: was die Weboberfläche davon kennt. Umgesetzt in
//! `eink-device::remote`.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::ports::PortError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteProvider {
    Netbird,
    Tailscale,
    Wireguard,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteState {
    #[default]
    None,
    /// Eingerichtet, aber abgeschaltet.
    Off,
    /// Ein Auftrag läuft; [`RemoteStatus::step`] sagt, welcher.
    Working,
    /// Wartet, bis jemand [`RemoteStatus::login_url`] öffnet.
    Login,
    Connecting,
    Connected,
    /// Angemeldet, im Konto des Anbieters aber noch nicht freigegeben.
    Approval,
    /// Die Anmeldung gilt nicht mehr.
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemoteProblem {
    pub code: String,
    pub message: crate::Say,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RemoteStatus {
    /// Der Rahmen kann den Fernzugriff selbst einrichten.
    pub available: bool,
    pub provider: Option<RemoteProvider>,
    /// `false`: von Hand eingerichtet, der Rahmen zeigt ihn nur an.
    pub managed: bool,
    pub state: RemoteState,
    /// `loading`, `installing`, `connecting`, `checking`, `removing`.
    pub step: Option<String>,
    pub login_url: Option<String>,
    pub address: Option<IpAddr>,
    pub name: Option<String>,
    /// RFC 3339; danach verlangt der Anbieter eine neue Anmeldung.
    pub expires: Option<String>,
    /// Nur WireGuard: ob die Gegenstelle je geantwortet hat.
    pub answered: Option<bool>,
    pub problem: Option<RemoteProblem>,
}

/// Ohne `Debug`, weil Schlüssel darin stehen.
#[derive(Clone, Deserialize)]
pub struct RemoteRequest {
    pub provider: RemoteProvider,
    /// Eigener Server (NetBird selbst betrieben, Headscale); leer = Anbieter.
    #[serde(default)]
    pub server: String,
    /// Leer = Anmeldung per Link oder vorhandene Anmeldung.
    #[serde(default)]
    pub key: String,
    /// Nur WireGuard: Inhalt der Konfigurationsdatei.
    #[serde(default)]
    pub config: String,
    /// Name des Rahmens; setzt die Weboberfläche ein, nie der Browser.
    #[serde(skip)]
    pub name: String,
}

pub trait RemotePort: Send + Sync {
    /// Ob `local` eine Adresse in einem VPN ist. Billig, blockiert nicht.
    fn over_tunnel(&self, _local: IpAddr) -> bool {
        false
    }
    /// Ob das VPN den Rahmen genau so nennt. Nur aus dem Gedächtnis.
    fn knows_host(&self, _name: &str) -> bool {
        false
    }
    /// Fragt den Namen neu ab, höchstens alle 30 s. Darf blockieren.
    fn learn_names(&self) {}
    fn status(&self) -> Result<RemoteStatus, PortError> {
        Ok(RemoteStatus::default())
    }
    /// Stößt Installation (falls nötig) und Verbindung an.
    fn connect(&self, _request: RemoteRequest) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Trennt; bricht auch eine wartende Anmeldung ab.
    fn disconnect(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Entfernt Programm, Anmeldung und Schlüssel.
    fn remove(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
}

/// Kein Fernzugriff.
pub struct NoRemote;

impl RemotePort for NoRemote {}
