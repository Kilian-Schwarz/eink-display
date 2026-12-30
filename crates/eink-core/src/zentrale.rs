//! „Von unterwegs nutzen“: was die Weboberfläche von der Verbindung zum Server
//! kennt. Umgesetzt in `eink-app::zentrale`.

use serde::Serialize;

use crate::ports::PortError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ZentraleState {
    #[default]
    Off,
    Connecting,
    /// Verbunden, aber noch niemandem zugeordnet.
    Vorraum,
    Connected,
    /// Getrennt, der Rahmen versucht es von selbst wieder.
    Waiting,
    /// Der Server will diesen Rahmen gerade nicht.
    Refused,
    /// Der Server hat sich nicht ausgewiesen, es wurde nichts übertragen.
    Falsch,
    /// Der Server kennt den Rahmen nicht (mehr): neu einrichten.
    Unbekannt,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ZentraleStatus {
    pub an: bool,
    /// Ausgewählter Server, ohne `https://`.
    pub server: String,
    /// Der Server, der ab Werk ausgewählt ist.
    pub vorgabe: String,
    /// War schon über die alte Zentrale verbunden: einmal neu einrichten.
    pub umstieg: bool,
    pub zustand: ZentraleState,
    /// Grund für Menschen.
    pub text: crate::Say,
    /// Woran der Server zu erkennen ist, Anfang seines Reserveschlüssels.
    pub merkmal: Option<String>,
}

pub trait ZentralePort: Send + Sync {
    fn status(&self) -> Result<ZentraleStatus, PortError> {
        Err(PortError::unavailable())
    }
    /// Öffentlicher Schlüssel des Rahmens; `None`, solange nie eingerichtet.
    fn schluessel(&self) -> Option<String> {
        None
    }
    /// An oder aus. `Some(true)` bei schon eingeschalteter Verbindung versucht
    /// es sofort neu. Ein anderer Server geht nur, solange sie aus ist.
    fn set(&self, _on: Option<bool>, _server: Option<String>) -> Result<ZentraleStatus, PortError> {
        Err(PortError::unavailable())
    }
    /// Verbindet für `sekunden` auch ohne Haushalt.
    fn einrichten(&self, _sekunden: u32) -> Result<ZentraleStatus, PortError> {
        Err(PortError::unavailable())
    }
    /// Vor `einrichten`: Der Rahmen meldet sich künftig als ein anderer. Bis
    /// [`ZentralePort::neuer_schluessel_gilt`] kommt der alte bei Abbruch zurück.
    fn neuer_schluessel(&self) -> Result<(), PortError> {
        Ok(())
    }
    fn neuer_schluessel_gilt(&self) -> Result<(), PortError> {
        Ok(())
    }
    /// Neuer Ausweis des Servers als JSON (`eink_tunnel::server::Brief`).
    fn ausweis(&self, _brief: &str) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Zeigt dem Server `host`, mit dem der Rahmen gerade verbunden ist, einmal den
    /// eigenen IPv6-Anschluss (`eink_tunnel::direkt::Anschluss`). Läuft nebenher.
    fn anschluss(&self, _host: &str, _kennwort: &str) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Prüfsumme der Seriennummer des Rechners (`eink_tunnel::stand::hardware`).
    /// Die Nummer selbst verlässt den Rahmen nie.
    fn hardware(&self) -> Option<String> {
        None
    }
    /// Niemand richtet mehr ein. Ein noch nicht zugeordneter Rahmen trennt sich.
    fn einrichten_ende(&self) {}
}

/// Keine Verbindung zu einem Server.
pub struct NoZentrale;

impl ZentralePort for NoZentrale {}

/// Merkt sich nur, was eingestellt wurde.
#[cfg(any(test, feature = "testing"))]
#[derive(Default)]
pub struct FakeZentrale(pub std::sync::Mutex<ZentraleStatus>, pub std::sync::Mutex<Vec<String>>);

#[cfg(any(test, feature = "testing"))]
impl ZentralePort for FakeZentrale {
    fn status(&self) -> Result<ZentraleStatus, PortError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn schluessel(&self) -> Option<String> {
        Some("ab".repeat(32))
    }

    fn anschluss(&self, host: &str, kennwort: &str) -> Result<(), PortError> {
        self.1.lock().unwrap().push(format!("{host} {kennwort}"));
        Ok(())
    }

    fn hardware(&self) -> Option<String> {
        Some("cd".repeat(32))
    }

    fn set(&self, on: Option<bool>, server: Option<String>) -> Result<ZentraleStatus, PortError> {
        let mut s = self.0.lock().unwrap();
        s.an = on.unwrap_or(s.an);
        s.server = server.unwrap_or_else(|| s.server.clone());
        s.zustand = if s.an { ZentraleState::Connecting } else { ZentraleState::Off };
        Ok(s.clone())
    }

    fn einrichten(&self, _sekunden: u32) -> Result<ZentraleStatus, PortError> {
        let mut s = self.0.lock().unwrap();
        s.an = true;
        s.zustand = ZentraleState::Vorraum;
        Ok(s.clone())
    }

    fn einrichten_ende(&self) {
        let mut s = self.0.lock().unwrap();
        if s.zustand == ZentraleState::Vorraum {
            (s.an, s.zustand) = (false, ZentraleState::Off);
        }
    }
}
