//! Daten aus dem Netz, wie sie `eink-sources` liefert und `eink-render` liest.

use std::sync::Arc;

use jiff::civil::{Date, DateTime};
use serde::{Deserialize, Serialize};

/// Hängt an einer Adresse, die jemand von unterwegs eingetragen hat. Sie führt
/// nie ins Heimnetz, bei keinem Abruf. Weil der Zusatz zur Adresse gehört,
/// bleibt er in Kopien, Verläufen und Sicherungen; gesendet wird er nicht.
pub const VON_UNTERWEGS: &str = "#von-unterwegs";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceKey {
    /// Auf 4 Nachkommastellen normiert, siehe [`SourceKey::weather`].
    Weather {
        lat: String,
        lon: String,
    },
    Calendar {
        url: String,
    },
    News {
        url: String,
    },
    Json {
        url: String,
    },
    Hass {
        entity: String,
    },
    System,
}

impl SourceKey {
    /// `None` bei Werten außerhalb der Erde.
    pub fn weather(lat: f64, lon: f64) -> Option<Self> {
        ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then(|| {
            SourceKey::Weather {
                lat: format!("{lat:.4}"),
                lon: format!("{lon:.4}"),
            }
        })
    }
}

impl SourceKey {
    /// So lange zeigen die Elemente einen Stand, wenn sie nichts anderes sagen.
    pub fn max_age_hours(&self) -> i64 {
        match self {
            SourceKey::Weather { .. } => 6,
            SourceKey::Calendar { .. } => 72,
            _ => 24,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fetched {
    pub data: SourceData,
    pub fetched_at: jiff::Timestamp,
    pub failing_since: Option<jiff::Timestamp>,
    pub error: Option<FetchError>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceData {
    Weather(Weather),
    Calendar(Vec<Event>),
    News(Vec<NewsItem>),
    Json(serde_json::Value),
    Hass(HassState),
    System(SystemInfo),
    None,
}

/// Wetter in Ortszeit der Station. Texte und Symbole macht `eink-render` aus
/// dem WMO-Code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weather {
    pub temp: f64,
    pub feels_like: Option<f64>,
    pub code: u16,
    pub humidity: Option<f64>,
    pub wind_kmh: Option<f64>,
    /// Fehlt nördlich des Polarkreises.
    pub sunrise: Option<DateTime>,
    pub sunset: Option<DateTime>,
    /// Ein Eintrag je Tag.
    pub daily: Vec<WeatherDay>,
    pub hourly: Vec<WeatherHour>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherDay {
    pub date: Date,
    pub min: f64,
    pub max: f64,
    pub code: u16,
    pub rain_mm: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherHour {
    pub at: DateTime,
    pub temp: f64,
    pub code: u16,
    pub rain_mm: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub uid: String,
    pub title: String,
    pub location: String,
    pub when: EventTime,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventTime {
    /// `to_incl` ist der letzte Tag, nicht wie im Kalenderformat der Tag danach.
    AllDay { from: Date, to_incl: Date },
    Timed {
        start: jiff::Timestamp,
        end: jiff::Timestamp,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsItem {
    pub title: String,
    pub summary: String,
    pub published: Option<jiff::Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HassState {
    pub entity: String,
    pub state: String,
    pub name: String,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SystemInfo {
    /// Mittel über 1, 5 und 15 Minuten.
    pub load: [f32; 3],
    pub mem_used_mb: u32,
    pub mem_total_mb: u32,
    pub temp_c: Option<f32>,
    pub uptime_s: u64,
    pub hostname: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FetchError {
    Offline,
    Http(u16),
    TooLarge,
    Invalid,
    NotConfigured,
    Unauthorized,
}

pub trait SourceView {
    fn get(&self, key: &SourceKey) -> Option<Arc<Fetched>>;
}

/// Blockiert und läuft nur im `fetch`-Faden; Zeitlimit 10 s, höchstens 4 MB
/// (ICS), sonst 1 MB.
pub trait Fetcher: Send {
    fn fetch(&mut self, key: &SourceKey, now: jiff::Timestamp) -> Result<SourceData, FetchError>;
}
