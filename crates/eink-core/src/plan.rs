//! Planung (`schedule.json`). Ausgewertet wird sie in `eink-schedule`.

use serde::{Deserialize, Serialize};

use crate::design::Props;

/// ID des Albums, das alle sichtbaren Fotos enthält.
pub const ALBUM_ALL: &str = "alle";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub version: u32,
    /// `None` = Design mit `active = true`.
    #[serde(default)]
    pub default: Option<Show>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    /// Reihenfolge = Vorrang innerhalb der Ebene.
    #[serde(default)]
    pub entries: Vec<Entry>,
    #[serde(flatten)]
    pub extra: Props,
}

impl Default for Plan {
    fn default() -> Self {
        Plan {
            version: 1,
            default: None,
            playlists: Vec::new(),
            entries: Vec::new(),
            extra: Props::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Show {
    Design { id: String },
    Album { id: String },
    Photo { name: String },
    Playlist { id: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub every_minutes: u32,
    pub order: Order,
    /// Enthält selbst keine Playlist.
    pub items: Vec<Show>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    #[default]
    Listed,
    Shuffle,
    Date,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub show: Show,
    pub when: When,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct When {
    /// Gesetzt = Ebene Anlass.
    #[serde(default)]
    pub dates: Option<DateSpan>,
    /// Leer = alle Tage.
    #[serde(default)]
    pub weekdays: Vec<Weekday>,
    #[serde(default)]
    pub time: Option<TimeSpan>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mo,
    Tu,
    We,
    Th,
    Fr,
    Sa,
    Su,
}

impl From<jiff::civil::Weekday> for Weekday {
    fn from(d: jiff::civil::Weekday) -> Self {
        use jiff::civil::Weekday as J;
        match d {
            J::Monday => Weekday::Mo,
            J::Tuesday => Weekday::Tu,
            J::Wednesday => Weekday::We,
            J::Thursday => Weekday::Th,
            J::Friday => Weekday::Fr,
            J::Saturday => Weekday::Sa,
            J::Sunday => Weekday::Su,
        }
    }
}

/// `YYYY-MM-DD`, bei `yearly` `MM-DD`; beide Tage gehören dazu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateSpan {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub yearly: bool,
}

/// `HH:MM`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSpan {
    pub from: String,
    pub to: String,
}

/// Was es überhaupt zu zeigen gibt. [`ALBUM_ALL`] = alle sichtbaren Fotos.
pub trait Catalog {
    fn design_exists(&self, id: &str) -> bool;
    /// Nur sichtbare, vorhandene Fotos, nach Name sortiert.
    fn album(&self, id: &str) -> Vec<PhotoKey>;
    /// Gibt es das Foto? Zählt auch ausgeblendete: Wer es selbst aussucht, will es sehen.
    fn photo_exists(&self, name: &str) -> bool {
        self.album(ALBUM_ALL).iter().any(|k| k.name == name)
    }
    /// Without a default in the plan, show all photos instead of the empty page.
    fn idle_album(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoKey {
    pub name: String,
    pub taken_at: Option<jiff::Timestamp>,
    pub uploaded_at: jiff::Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Design(String),
    Photo(String),
    /// Eingebautes Datum-Bild, nie leer.
    Builtin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    pub target: Target,
    /// Zusatz unten links im Foto, etwa „Heute vor 3 Jahren“.
    #[serde(default, skip_serializing_if = "crate::Say::is_empty")]
    pub line: crate::Say,
    pub reason: Reason,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reason {
    Override,
    Occasion { entry: String },
    Weekly { entry: String },
    Default,
    Fallback,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub from: jiff::Timestamp,
    pub to: jiff::Timestamp,
    pub resolved: Resolved,
}

/// `path` zeigt auf die Stelle im Plan, `message` ist deutsch und für Laien.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanProblem {
    pub path: String,
    pub message: crate::Say,
}

/// "Jetzt anzeigen" bzw. Pause.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Override {
    pub show: OverrideShow,
    /// `None` = bis zum nächsten Planwechsel, höchstens 24 h.
    #[serde(default)]
    pub until: Option<jiff::Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OverrideShow {
    Show(Show),
    /// Bild stehen lassen.
    Hold {
        hold: bool,
    },
}
