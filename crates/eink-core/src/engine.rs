//! Sicht der Weboberfläche auf die Engine. Umsetzung in `eink-app`, Attrappe
//! in [`crate::testing`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::design::Design;
use crate::frame::{Frame, FrameHash, PanelMode};
use crate::net::NetStatus;
use crate::photos::PhotoExtra;
use crate::plan::{Override, Reason, Resolved, Target};
use crate::reply::Reply;
use crate::ports::PortError;
use crate::source::FetchError;
use crate::ticks::{ClockTicks, SecondsWish};
use crate::view::ElementBox;
use crate::wear::WearForecast;

pub trait Engine: Send + Sync {
    fn render(&self, req: RenderRequest, reply: Reply<RenderReply>);
    /// `None` beendet "Jetzt anzeigen" und kehrt zum Plan zurück.
    fn show_now(&self, ov: Option<Override>) -> ShowAck;
    fn changed(&self, what: Change);
    fn status(&self) -> Status;
    /// Zuletzt am Panel bestätigtes Bild.
    fn shown(&self) -> Option<Arc<Frame>>;
    /// Dieses Bild ist nur zu Hause zu sehen: ein WLAN-Code, ein Kopplungscode,
    /// Hotspot oder Passwort. Im Zweifel ja.
    fn shown_private(&self) -> bool {
        true
    }
    /// Sekundentakt der gezeigten Uhr einschalten, mit `None` aus. Wartet auf
    /// die Antwort der Engine.
    fn seconds(&self, _wish: Option<SecondsWish>) -> Result<ClockTicks, PortError> {
        Err(PortError::unavailable())
    }
    /// Live malen; ohne Auftrag nur der Stand, `sitzung` hält die eigene am Leben.
    fn malen(&self, _auftrag: Option<crate::malen::Auftrag>, _sitzung: Option<&str>) -> Result<crate::malen::Malstand, PortError> {
        Err(PortError::unavailable())
    }
    /// Ein neues Display hängt am Rahmen: Zähler auf null. `zurueck` nimmt das
    /// wieder zurück. Wartet auf die Antwort der Engine.
    fn display_getauscht(&self, _zurueck: bool) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Vorhandene Vorschaubilder; was in `want` steht, entsteht als Nächstes.
    /// Seiten: `design:<id>`, `photo:<name>`, `version:<id>/<zeit>`, `builtin`.
    fn thumbs(&self, _want: &[String]) -> BTreeMap<String, Thumb> {
        BTreeMap::new()
    }
    /// Fassung und Datei eines Vorschaubilds.
    fn thumb(&self, _page: &str) -> Option<(String, PathBuf)> {
        None
    }
    /// Pflege des Datenordners; `None` in Tests und ohne Hintergrundfaden.
    fn upkeep(&self) -> Option<Arc<dyn crate::ports::UpkeepPort>> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumb {
    /// Ändert sich mit dem Bild.
    pub v: String,
    /// `false`: Ein neueres ist unterwegs.
    pub fresh: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RenderRequest {
    pub page: PageRef,
    #[serde(default)]
    pub at: Option<jiff::Timestamp>,
    #[serde(default)]
    pub mode: Option<PanelMode>,
    /// Von mehreren wartenden Anfragen derselben Sitzung zählt die neueste.
    pub client_id: String,
    #[serde(default)]
    pub wait_sources: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageRef {
    /// Noch nicht gespeichertes Design aus dem Editor.
    Inline(Design),
    Design(String),
    Photo {
        name: String,
        /// Noch nicht gespeicherte Einstellungen.
        #[serde(default)]
        extra: Option<PhotoExtra>,
    },
    /// Was der Plan zum Zeitpunkt `at` zeigt.
    PlanAt,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RenderReply {
    pub frame: Frame,
    pub boxes: Vec<ElementBox>,
    pub resolved: Option<Resolved>,
    /// Quellen fehlen noch, ein erneuter Aufruf lohnt sich.
    pub loading: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Design(String),
    Plan,
    Photos,
    Settings,
    Hass,
    /// Eigene Vorlagen: für das Bild ohne Belang, für den Partner nicht.
    Templates,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowAck {
    pub accepted: bool,
    pub starts_in_s: u32,
    pub takes_s: u32,
}

/// Antwort von `GET /api/status`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub shown: Option<ShownPage>,
    pub next: Option<NextPage>,
    /// Dieser Rahmen zeigt gerade, was ein anderer vorgibt; `shown` nennt dann
    /// keine eigene Seite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub following: Option<Following>,
    #[serde(rename = "override")]
    pub override_: Option<Override>,
    pub panel: PanelStatus,
    pub wear: WearStatus,
    pub clock: ClockStatus,
    pub sources: Vec<SourceStatus>,
    pub net: NetStatus,
    pub storage: StorageStatus,
    pub version: String,
    pub uptime_s: u64,
    pub rss_kb: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Following {
    /// Beendet: Das letzte Bild bleibt nur noch bis zum nächsten eigenen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ended: bool,
    pub id: crate::DeviceId,
    /// Name des vorgebenden Rahmens.
    pub name: String,
    /// Name der Seite dort; leer bei einem Foto.
    pub title: String,
    /// Seit wann es diesen Stand gibt.
    pub since: jiff::Timestamp,
    /// Er ist da, steht aber noch nicht am Panel (Mindestabstand, Ruhezeit).
    pub waits: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShownPage {
    pub hash: FrameHash,
    pub page: Target,
    pub reason: Reason,
    pub since: jiff::Timestamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NextPage {
    pub at: jiff::Timestamp,
    pub page: Target,
    pub reason: Reason,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelStatus {
    pub mode: PanelMode,
    pub state: PanelState,
    pub last_full: Option<jiff::Timestamp>,
    pub last_partial: Option<jiff::Timestamp>,
    pub error: Option<crate::Say>,
    pub next_full_allowed_s: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WearStatus {
    /// Alle Refreshs des ganzen Bilds, auch geschätzte von vor dem Zähler.
    pub full: u64,
    pub partial: u64,
    /// Nach einem Absturz oder mit geschätztem Anfang: eher mehr als gezählt.
    pub at_least: bool,
    pub forecast: WearForecast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelState {
    Idle,
    Refreshing,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClockStatus {
    pub synced: bool,
    pub time: jiff::Timestamp,
    pub timezone: String,
    #[serde(default, flatten)]
    pub ticks: ClockTicks,
}

/// `key_label` ist für Menschen und enthält nie eine vollständige Adresse,
/// weil Kalender-Links geheim sind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceStatus {
    pub key_label: String,
    pub fetched_at: Option<jiff::Timestamp>,
    pub failing_since: Option<jiff::Timestamp>,
    pub error: Option<FetchError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageStatus {
    pub free_mb: u64,
}
