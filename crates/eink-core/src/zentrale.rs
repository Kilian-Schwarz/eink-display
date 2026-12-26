//! „Von unterwegs über die Zentrale“: was die Weboberfläche davon kennt.
//! Umgesetzt in `eink-app::zentrale`.

use serde::Serialize;

use crate::ports::PortError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ZentraleState {
    #[default]
    Off,
    Connecting,
    Connected,
    /// Getrennt, der Rahmen versucht es von selbst wieder.
    Waiting,
    /// Die Zentrale will diesen Rahmen nicht; daran ändert nur ein Mensch etwas.
    Refused,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ZentraleStatus {
    pub an: bool,
    /// Wie eingegeben, ohne `https://`; leer, solange nie eine genannt wurde.
    pub server: String,
    /// 64 Hexzeichen, die der Betreiber einträgt; leer bis zum ersten Einschalten.
    pub kennung: String,
    pub zustand: ZentraleState,
    /// Grund für Menschen, bei `waiting` und `refused`.
    pub text: String,
    /// Unter diesem Namen ist der Rahmen von unterwegs da, nur bei `connected`.
    pub adresse: Option<String>,
}

pub trait ZentralePort: Send + Sync {
    fn status(&self) -> Result<ZentraleStatus, PortError> {
        Err(PortError::unavailable())
    }
    /// Ändert, was genannt ist. `on: Some(true)` bei schon eingeschalteter
    /// Verbindung versucht es sofort neu, statt auf den nächsten Versuch zu warten.
    fn set(&self, _on: Option<bool>, _server: Option<String>) -> Result<ZentraleStatus, PortError> {
        Err(PortError::unavailable())
    }
}

/// Keine Verbindung zu einer Zentrale.
pub struct NoZentrale;

impl ZentralePort for NoZentrale {}

/// Merkt sich nur, was eingestellt wurde.
#[cfg(any(test, feature = "testing"))]
#[derive(Default)]
pub struct FakeZentrale(pub std::sync::Mutex<ZentraleStatus>);

#[cfg(any(test, feature = "testing"))]
impl ZentralePort for FakeZentrale {
    fn status(&self) -> Result<ZentraleStatus, PortError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn set(&self, on: Option<bool>, server: Option<String>) -> Result<ZentraleStatus, PortError> {
        let mut s = self.0.lock().unwrap();
        s.an = on.unwrap_or(s.an);
        s.server = server.unwrap_or_else(|| s.server.clone());
        s.zustand = if s.an { ZentraleState::Connecting } else { ZentraleState::Off };
        Ok(s.clone())
    }
}
