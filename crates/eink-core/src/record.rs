//! Welches Display angeschlossen ist (`panel.json`) und wie sicher das ist.

use serde::{Deserialize, Serialize};

/// Wahl in den Einstellungen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelType {
    /// Selbst erkennen.
    #[default]
    Auto,
    #[serde(rename = "waveshare_7in5_v2")]
    V75,
    #[serde(rename = "waveshare_7in3_e")]
    E73,
}

impl PanelType {
    pub fn is_auto(&self) -> bool {
        *self == PanelType::Auto
    }

    /// `display_type` in `settings.json`; `None` bei `Auto`.
    pub fn display_type(self) -> Option<&'static str> {
        match self {
            PanelType::Auto => None,
            PanelType::V75 => Some(crate::settings::DISPLAY_7IN5_V2),
            PanelType::E73 => Some(crate::settings::DISPLAY_7IN3_E),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelSource {
    Detected,
    /// Von einem Menschen am Testbild bestätigt oder aus dem Bestand.
    Confirmed,
    /// Fest eingestellt.
    Fixed,
}

/// Woher die Wellenform für vier Graustufen kommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gray4Source {
    /// Im Display eingebaut.
    Memory,
    /// Muss geladen werden; so am Gerät belegt.
    Registers,
}

/// `panel.json`. Schreibt nur `eink-app`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelRecord {
    pub version: u32,
    pub display_type: String,
    pub source: PanelSource,
    /// Erkennt dasselbe Display wieder.
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub gray4: Option<Gray4Source>,
    pub checked: jiff::Timestamp,
}

/// Ergebnis der Erkennung für die Oberfläche.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PanelFound {
    /// Erkennung läuft noch.
    Checking,
    Ready(PanelRecord),
    /// Wahrscheinlich dieses, ein Mensch soll zustimmen.
    Confirm { suggested: String },
    /// Ein Mensch muss wählen.
    Choose { reason: crate::Say },
    Unsupported { name: String },
    NoHardware,
}
