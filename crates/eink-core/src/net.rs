//! Daten zu Netz und Update. Sie liegen hier und nicht in `eink-device`, weil
//! die Weboberfläche sie ausliefert, ohne `eink-device` zu kennen.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wifi {
    pub ssid: String,
    /// 0..=100.
    pub signal: u8,
    pub secured: bool,
}

/// `Debug` verschweigt das Passwort.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub ssid: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub hidden: bool,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("ssid", &self.ssid)
            .field("password_set", &self.password.is_some())
            .field("hidden", &self.hidden)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectError {
    WrongPassword,
    NotFound,
    NoAddress,
    Timeout,
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetStatus {
    pub mode: NetMode,
    pub ssid: Option<String>,
    pub ip: Option<IpAddr>,
    pub signal: Option<u8>,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetMode {
    Hotspot,
    Online,
    Offline,
    /// Das WLAN richtet jemand anders ein (kein `EINK_MANAGE_DEVICE`).
    Unmanaged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetEvent {
    LinkUp,
    LinkDown,
    AddressChanged(IpAddr),
}

/// Warum der Hotspot läuft.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    FirstRun,
    WifiLost,
    UserRequest,
}

/// Fehler von NetworkManager oder Kernel, als Text fürs Protokoll. Enthält nie
/// ein Passwort.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetError(pub String);

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NetError {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    /// Deutsch, für Laien. Gefiltert: nur reiner Text ohne Adressen.
    pub notes: String,
    pub size: u64,
    /// SHA-256 des Archivs, 64 kleine Hexziffern.
    pub sha256: String,
    /// Die signierte Hülle, wie sie ankam.
    pub manifest: String,
    pub key_id: String,
    pub signature: String,
    /// Datei, aus der das Angebot stammt: Vor dem Einspielen wird sie neu gelesen.
    pub source: String,
    /// Ladeorte in ihrer Reihenfolge.
    pub locations: Vec<String>,
    /// Sicherheitsupdate oder Frist abgelaufen: keine Wartezeit.
    pub urgent: bool,
}
