//! Gleichlauf mehrerer Rahmen: Typen und die Sicht der Weboberfläche.
//! Protokoll in `eink-sync`, Umsetzung in `eink-app`.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::design::Props;
use crate::frame::PanelMode;
use crate::settings::Place;

/// 16 Hexzeichen aus der Seriennummer.
pub type DeviceId = String;
/// `design/<id>`, `photo/<datei>`, `album/<id>`, `font/<datei>`, `active`,
/// `plan`, `pages` (Ordner der Seiten), `settings`, `hass`, `override`.
pub type ItemKey = String;
pub type Doc = serde_json::Value;

/// Der größere Stempel gewinnt. Reihenfolge der Felder = Vorrang.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Stamp {
    pub ms: i64,
    pub by: DeviceId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobRef {
    pub sha256: String,
    pub size: u64,
}

/// Je Rahmen die jüngste seiner Fassungen, auf der eine andere aufbaut. Fehlt
/// eine Fassung darin, kannte der Verfasser sie nicht: ein Konflikt. Ein
/// einzelner Stempel reicht dafür nicht, denn später heißt nicht bekannt.
pub type Past = BTreeMap<DeviceId, i64>;

/// `doc` leer = gelöscht.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub key: ItemKey,
    pub stamp: Stamp,
    #[serde(default)]
    pub past: Past,
    #[serde(default)]
    pub doc: Option<Doc>,
    #[serde(default)]
    pub blob: Option<BlobRef>,
}

/// Ohne Inhalt: Darin stehen Kalenderadressen und Zugangsdaten.
impl fmt::Debug for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Item")
            .field("key", &self.key)
            .field("stamp", &self.stamp)
            .field("deleted", &self.doc.is_none())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelInfo {
    pub model: String,
    pub width: u32,
    pub height: u32,
    pub mode: PanelMode,
    pub rotate180: bool,
    pub live: bool,
    /// Dauer eines Bildwechsels in Sekunden.
    pub takes_s: u32,
}

/// Einstellungen, die auf allen gekoppelten Rahmen gelten.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedSettings {
    pub refresh_interval: i64,
    #[serde(default)]
    pub refresh_cron: String,
    #[serde(default)]
    pub sleep_start: String,
    #[serde(default)]
    pub sleep_end: String,
    pub clock_quiet: bool,
    #[serde(default)]
    pub timezone: String,
    #[serde(default)]
    pub place: Option<Place>,
    #[serde(default)]
    pub holiday_state: String,
    /// Fehlt bei älteren Versionen und solange niemand sie gepflegt hat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub people: Option<Vec<crate::people::Person>>,
    #[serde(flatten)]
    pub extra: Props,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameCard {
    pub id: DeviceId,
    pub name: String,
    pub panel: PanelInfo,
    /// `host:port`; leer in der öffentlichen Auskunft.
    #[serde(default)]
    pub addr: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub paired: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Same,
    Transferring,
    Unreachable,
    NeedsUpdate { who: DeviceId },
    /// Der andere kennt diesen Rahmen nicht mehr.
    Unknown,
    /// Zu wenig Platz für weitere Fotos.
    LowSpace,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerStatus {
    pub card: FrameCard,
    pub state: LinkState,
    pub last_ok: Option<jiff::Timestamp>,
    /// Eigene Änderungen, die der andere noch nicht hat.
    pub waiting: u32,
    /// Dateien der laufenden Übertragung.
    pub done: u32,
    pub total: u32,
    /// Klartext der dort gezeigten Seite, Stand `last_ok`.
    pub showing: Option<String>,
}

/// Unterlegene Fassung, die der andere nie gesehen hatte.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Lost {
    pub id: u32,
    pub key: ItemKey,
    pub label: String,
    pub at: jiff::Timestamp,
    /// Name des Rahmens, dessen Fassung gilt.
    pub won_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<Doc>,
}

impl fmt::Debug for Lost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lost").field("id", &self.id).field("key", &self.key).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frames {
    pub me: FrameCard,
    pub peers: Vec<PeerStatus>,
    pub lost: Vec<Lost>,
    pub pairing: Option<Pairing>,
    /// So lange darf sich noch ein anderer Rahmen verbinden, 0 = gar nicht.
    #[serde(default)]
    pub allowed_s: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Pairing {
    Waiting { name: String, takes_s: u32, until: jiff::Timestamp },
    /// `theirs` fehlt, wenn der andere es gerade nicht sagen kann. Das ist nicht
    /// dasselbe wie leer: Eine Vorauswahl wäre geraten.
    Choose { mine: Amount, theirs: Option<Amount>, name: String },
    Joining { done: u32, total: u32 },
    Failed { message: crate::Say },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    pub pages: u32,
    pub photos: u32,
}

/// Wessen Inhalte nach dem Koppeln auf beiden gelten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    Mine,
    Theirs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerError {
    NotFound,
    Unreachable,
    WrongCode { left: u8 },
    Expired,
    TooMany,
    /// Einer der beiden hat schon so viele Partner wie möglich.
    Full,
    NeedsUpdate,
    NoSpace,
    /// Unbekannter Absender oder falscher Schlüssel.
    Unknown,
    /// Gerade nicht möglich, etwa weil schon gekoppelt wird.
    Busy,
    /// Am anderen Rahmen hat niemand „Verbinden erlauben“ gedrückt.
    NotAllowed,
    Io,
}

/// Aufrufe blockieren und gehören nicht in den Web-Faden.
pub trait Peers: Send + Sync {
    /// Öffentliche Auskunft.
    fn hello(&self) -> FrameCard;
    /// `ask`: Partner einmal anfragen, blockiert bis 5 s.
    fn frames(&self, ask: bool) -> Frames;
    /// Blockiert 3 s.
    fn search(&self) -> Vec<FrameCard>;
    fn pair(&self, addr: &str) -> Result<Pairing, PeerError>;
    fn pair_code(&self, code: &str) -> Result<Pairing, PeerError>;
    fn pair_keep(&self, keep: Keep) -> Result<Pairing, PeerError>;
    fn pair_cancel(&self);
    /// Lässt zehn Minuten lang einen anderen Rahmen anfragen, oder nicht mehr.
    /// Antwort: Restzeit in Sekunden.
    fn allow(&self, on: bool) -> u32;
    /// Neue gemeinsame Schlüssel mit allen Partnern, etwa nach einem neuen Passwort.
    fn renew(&self);
    fn unpair(&self, id: &str) -> Result<(), PeerError>;
    fn restore_lost(&self, id: u32) -> Result<(), PeerError>;
    /// Hinweis weggetippt.
    fn dismiss_lost(&self, id: u32) -> Result<(), PeerError>;
    /// Vor dem Werksreset: allen Partnern abmelden.
    fn leave(&self);
    /// Ob es sich lohnt, den Körper einer Nachricht dieses Absenders zu lesen.
    fn knows(&self, id: &str) -> bool;
    /// Gegenseite des Koppelns.
    fn on_pair(&self, body: PairRequest) -> Result<PairResponse, PeerError>;
    /// Umschlag hinein, Umschlag heraus.
    fn on_message(&self, from: &str, sealed: Vec<u8>) -> Result<Vec<u8>, PeerError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum PairRequest {
    Start { proto: u32, from: FrameCard, pk: String },
    Finish { session: String, proof: String },
    Cancel { session: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum PairResponse {
    Started { proto: u32, me: FrameCard, pk: String, session: String },
    Finished { proof: String },
    Cancelled,
}

/// Attrappe: ein gekoppelter Farbrahmen, Koppelcode `48271935`.
#[cfg(feature = "testing")]
pub struct FakePeers {
    pub calls: std::sync::Mutex<Vec<String>>,
}

#[cfg(feature = "testing")]
mod fake {
    use super::*;

    impl Default for FakePeers {
        fn default() -> Self {
            FakePeers { calls: std::sync::Mutex::new(Vec::new()) }
        }
    }

    impl FakePeers {
        fn note(&self, what: String) {
            self.calls.lock().unwrap().push(what);
        }

        pub fn card(id: &str, name: &str, mode: PanelMode) -> FrameCard {
            FrameCard {
                id: id.into(),
                name: name.into(),
                panel: PanelInfo {
                    model: if mode == PanelMode::Color6 { "waveshare_7in3_e" } else { "waveshare_7in5_v2" }.into(),
                    width: 800,
                    height: 480,
                    mode,
                    rotate180: false,
                    live: mode != PanelMode::Color6,
                    takes_s: if mode == PanelMode::Color6 { 30 } else { 5 },
                },
                addr: "192.168.1.20:80".into(),
                version: "2.0.0".into(),
                paired: false,
            }
        }
    }

    impl Peers for FakePeers {
        fn hello(&self) -> FrameCard {
            Self::card("00000000000000aa", "Küche", PanelMode::Mono)
        }
        fn frames(&self, ask: bool) -> Frames {
            self.note(format!("frames {ask}"));
            let at = "2027-03-01T07:59:00Z".parse().unwrap();
            let mut card = Self::card("00000000000000bb", "Wohnzimmer", PanelMode::Color6);
            card.paired = true;
            Frames {
                me: self.hello(),
                peers: vec![PeerStatus {
                    card,
                    state: LinkState::Same,
                    last_ok: Some(at),
                    waiting: 0,
                    done: 0,
                    total: 0,
                    showing: Some("Küche".into()),
                }],
                lost: vec![Lost {
                    id: 1,
                    key: "plan".into(),
                    label: "Der Plan".into(),
                    at,
                    won_by: "Wohnzimmer".into(),
                    doc: Some(serde_json::json!({ "geheim": true })),
                }],
                pairing: None,
                allowed_s: 0,
            }
        }
        fn search(&self) -> Vec<FrameCard> {
            vec![Self::card("00000000000000cc", "Flur", PanelMode::Color6)]
        }
        fn pair(&self, addr: &str) -> Result<Pairing, PeerError> {
            self.note(format!("pair {addr}"));
            match addr {
                "voll" => Err(PeerError::TooMany),
                "alt" => Err(PeerError::NeedsUpdate),
                "weg" => Err(PeerError::NotFound),
                _ => Ok(Pairing::Waiting {
                    name: "Flur".into(),
                    takes_s: 30,
                    until: "2027-03-01T08:10:00Z".parse().unwrap(),
                }),
            }
        }
        fn pair_code(&self, code: &str) -> Result<Pairing, PeerError> {
            match code {
                "48271935" => Ok(Pairing::Choose {
                    mine: Amount { pages: 2, photos: 3 },
                    theirs: Some(Amount { pages: 5, photos: 40 }),
                    name: "Flur".into(),
                }),
                "00000000" => Err(PeerError::Expired),
                _ => Err(PeerError::WrongCode { left: 2 }),
            }
        }
        fn pair_keep(&self, keep: Keep) -> Result<Pairing, PeerError> {
            match keep {
                Keep::Mine => Ok(Pairing::Joining { done: 0, total: 40 }),
                Keep::Theirs => Err(PeerError::NoSpace),
            }
        }
        fn pair_cancel(&self) {
            self.note("cancel".into());
        }
        fn allow(&self, on: bool) -> u32 {
            self.note(format!("allow {on}"));
            if on { 600 } else { 0 }
        }
        fn renew(&self) {
            self.note("renew".into());
        }
        fn unpair(&self, id: &str) -> Result<(), PeerError> {
            self.note(format!("unpair {id}"));
            if id == "00000000000000bb" { Ok(()) } else { Err(PeerError::NotFound) }
        }
        fn restore_lost(&self, id: u32) -> Result<(), PeerError> {
            if id == 1 { Ok(()) } else { Err(PeerError::NotFound) }
        }
        fn dismiss_lost(&self, id: u32) -> Result<(), PeerError> {
            self.restore_lost(id)
        }
        fn leave(&self) {
            self.note("leave".into());
        }
        fn knows(&self, id: &str) -> bool {
            id == "00000000000000bb"
        }
        fn on_pair(&self, body: PairRequest) -> Result<PairResponse, PeerError> {
            match body {
                PairRequest::Start { .. } => Err(PeerError::TooMany),
                PairRequest::Finish { .. } => Err(PeerError::WrongCode { left: 1 }),
                PairRequest::Cancel { .. } => Ok(PairResponse::Cancelled),
            }
        }
        fn on_message(&self, from: &str, sealed: Vec<u8>) -> Result<Vec<u8>, PeerError> {
            if self.knows(from) && sealed.starts_with(b"gut") {
                Ok(b"antwort".to_vec())
            } else {
                Err(PeerError::Unknown)
            }
        }
    }
}
