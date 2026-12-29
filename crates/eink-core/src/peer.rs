//! Gleichlauf mehrerer Rahmen: Typen und die Sicht der Weboberfläche.
//! Protokoll in `eink-sync`, Umsetzung in `eink-app`.

use std::collections::BTreeMap;
use std::fmt;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::design::Props;
use crate::frame::PanelMode;
use crate::plan::{Order, When};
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

/// Auf welchem Weg zwei Rahmen sprechen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Wifi,
    Internet,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerStatus {
    /// Leer: gerade keine Verbindung.
    #[serde(default)]
    pub way: Option<Way>,
    /// So viel geht nur im gemeinsamen WLAN hinüber.
    #[serde(default)]
    pub held: u32,
    /// Ob dieser Rahmen dort stöbern darf. Leer: noch nichts von ihm gehört.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shelf: Option<ShelfState>,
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
    #[serde(default)]
    pub mode: PeerMode,
    /// Dorthin wird gerade umgestellt, die Antwort des anderen fehlt noch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switching: Option<PeerMode>,
    /// Warum der Vorgebende sein Bild gerade nicht weitergibt: `wifi`, `hidden`,
    /// `missing`, `too_big`. Drüben bleibt das vorige stehen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// Hier wurde das Folgen beendet. Die Kopplung bleibt, „Wieder folgen“ genügt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// Dieser Rahmen gibt vor, aber drüben wurde das Folgen beendet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ended: bool,
    /// Jeder zeigt seins: verbunden, aber keiner gibt vor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
}

/// Was an der Karte eines Partners verlangt werden kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorWish {
    /// Dieser Rahmen gibt vor.
    Lead,
    /// Dieser Rahmen folgt, auch wieder nach [`MirrorWish::Off`].
    Follow,
    /// Nicht mehr folgen.
    Off,
    /// Verbunden bleiben, aber jeder zeigt seins.
    Apart,
}

/// Was mit einem Partner geteilt wird, aus Sicht dieses Rahmens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerMode {
    /// Fotos, Seiten, Vorlagen, Plan.
    #[default]
    All,
    /// Dieser Rahmen gibt vor, der andere zeigt es.
    Lead,
    /// Dieser Rahmen zeigt, was der andere vorgibt.
    Follow,
}

impl PeerMode {
    pub fn is_all(&self) -> bool {
        *self == PeerMode::All
    }
}

/// „Nur das Gezeigte“: ein Stand. Den Inhalt von `doc` kennt nur `eink-app`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    /// Ändert sich mit dem Inhalt.
    pub rev: String,
    pub doc: Doc,
    #[serde(default)]
    pub blobs: Vec<BlobRef>,
}

/// Ohne Inhalt: Darin stehen Termine.
impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shown").field("rev", &self.rev).finish_non_exhaustive()
    }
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
    /// „Andere Rahmen dürfen meine Fotos und Seiten sehen“; leer: nicht gefragt.
    #[serde(default)]
    pub may_look: Option<bool>,
    /// Jetzt einmal danach fragen.
    #[serde(default)]
    pub ask_look: bool,
}

/// Was ein Partner zum Stöbern sagt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShelfState {
    Open,
    /// Dort ist der Schalter aus.
    Closed,
    /// Kennt das Stöbern noch nicht.
    NeedsUpdate,
}

/// Fotos je Seite der Liste, Vorschaubilder und Fotos je Auftrag.
pub const SHELF_PAGE: usize = 200;
pub const SHELF_IMAGES: usize = 12;
pub const MAX_TAKE: usize = 200;
pub const MAX_SHELF_NAME: usize = 200;

/// Ein Foto des anderen Rahmens, ohne Bild.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfPhoto {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    pub size: u64,
    pub added: jiff::Timestamp,
    /// Liegt hier schon. Trägt erst der eigene Rahmen ein.
    #[serde(default)]
    pub here: bool,
    /// Nur bei Seiten: eine eigene Vorlage.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub template: bool,
    /// Nur bei Seiten: was nicht mitkommt und hier einzutragen ist, siehe [`GAPS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<String>,
    /// Nur bei Alben: so viele Fotos sind zu sehen.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Ein Eintrag im Plan des anderen Rahmens, nur zum Ansehen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShelfEntry {
    /// Leer: was sonst zu sehen ist. Beim eigenen Rahmen steht hier ein
    /// Kennzeichen, das sich mit jeder Änderung drüben ändert.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub when: When,
    /// Nur wenn Teile sich abwechseln: Takt in Minuten und Reihenfolge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_minutes: Option<u32>,
    #[serde(default)]
    pub order: Order,
    #[serde(default)]
    pub parts: Vec<ShelfPart>,
}

/// Was ein Eintrag zeigt.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfPart {
    /// Siehe [`PARTS`]. `all`: alle Fotos des Rahmens, der den Plan hat.
    pub kind: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u32,
    /// Als Erinnerung, mit oder ohne Zeile im Bild; leer: gewöhnlich.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<String>,
    /// Kommt nicht mit, siehe [`LACKS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lacks: Option<String>,
}

pub const PARTS: [&str; 4] = ["page", "photo", "album", "all"];
pub const LACKS: [&str; 2] = ["hidden", "gone"];
/// So viele Einträge und Teile je Eintrag glaubt ein Rahmen dem anderen.
pub const MAX_SHELF_ENTRIES: usize = 500;
pub const MAX_SHELF_PARTS: usize = 60;
/// Fotos je übernommenem Album.
pub const MAX_ALBUM: usize = 5000;

/// Was einer übernommenen Seite fehlen kann.
pub const GAPS: [&str; 9] = ["calendar", "hass", "devices", "place", "feed", "url", "date", "wifi", "photo"];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shelf {
    /// Der andere Rahmen.
    pub id: DeviceId,
    pub name: String,
    pub list: Vec<ShelfPhoto>,
    /// Nur beim Plan, dann ist `list` leer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<ShelfEntry>,
    /// Alle Fotos, nicht nur diese Seite.
    pub total: u32,
    pub page: u32,
    pub pages: u32,
    /// So viele Bytes passen hier noch.
    pub room: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TakeState {
    #[default]
    None,
    Running,
    Done,
    /// Von Hand beendet, „Weiter“ geht.
    Stopped,
    /// Abgerissen, der Grund steht in `error`. „Weiter“ geht.
    Broken,
    Undone,
}

/// Stand des Übernehmens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Take {
    /// `photos`, `pages`, `albums` oder `plan`; leer ohne Auftrag.
    pub what: String,
    /// Nur bei Seiten: was hier noch einzutragen ist.
    pub gaps: Vec<String>,
    /// Zählt je Auftrag hoch.
    pub nr: u32,
    pub state: TakeState,
    pub id: DeviceId,
    pub name: String,
    pub total: u32,
    /// Erledigt: neu, schon hier oder nicht zu übernehmen.
    pub done: u32,
    /// Neu angelegt, das nimmt „Rückgängig“ zurück. Bei Alben und Plan erst am
    /// Ende das Album oder der Eintrag.
    pub added: Vec<String>,
    /// Nur bei Alben und Plan: so viele Fotos und Seiten sind schon neu hier.
    pub fresh: u32,
    /// Seite, die hier noch einzurichten ist.
    pub open: String,
    pub here: u32,
    /// Drüben inzwischen weg oder unlesbar.
    pub failed: u32,
    /// Das eine Foto wird gezeigt, sobald das Display frei ist.
    pub shown: bool,
    #[serde(skip)]
    pub error: Option<PeerError>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Pairing {
    Waiting { name: String, takes_s: u32, until: jiff::Timestamp },
    /// `theirs` fehlt, wenn der andere es gerade nicht sagen kann. Das ist nicht
    /// dasselbe wie leer: Eine Vorauswahl wäre geraten.
    Choose {
        /// Der andere Rahmen, für [`Peers::mirror`].
        #[serde(default)]
        id: DeviceId,
        mine: Amount,
        theirs: Option<Amount>,
        name: String,
        /// „Alles gleich“ war gewollt, die Frage ist echt. Sonst fehlt nur noch
        /// das Umstellen auf „jeder seins“, dann mit [`MirrorWish::Apart`] weiter.
        #[serde(default)]
        all: bool,
    },
    Joining { done: u32, total: u32 },
    /// Verbunden, jeder Rahmen zeigt seins.
    Done { id: DeviceId, name: String },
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
    /// Nur ältere Rahmen: Dort hat niemand „Verbinden erlauben“ gedrückt.
    NotAllowed,
    /// Wer selbst folgt, gibt nichts weiter und folgt nur einem.
    Chain,
    /// Dieser Rahmen folgt dem anderen nicht.
    NotFollowing,
    /// Die Adresse liegt nicht im Heimnetz.
    NotHome,
    /// Der andere Rahmen zeigt seine Fotos nicht.
    Closed,
    /// Unsinnige Angaben.
    Invalid,
    Io,
}

/// Adressen, an denen gekoppelt werden darf: Heimnetz, dieses Gerät und VPN
/// (auch 100.64.0.0/10). Eine Liste des Erlaubten, alles Unbekannte ist draußen.
/// Weltweite IPv6-Adressen auch im eigenen WLAN: Man sieht ihnen nicht an, wo sie stehen.
pub fn home_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || v4.is_loopback() || v4.is_link_local() || (a == 100 && b & 0xc0 == 64)
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// Der Name, unter dem im Heimnetz immer ein Rahmen antwortet. Steht nur hier.
pub const HOME_NAME: &str = "eink.local";

/// Ein anderer Rahmen im Heimnetz, zum Öffnen im Browser.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Neighbour {
    pub name: String,
    /// `http://192.168.1.20`, immer eine private Adresse.
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Neighbours {
    pub frames: Vec<Neighbour>,
    /// Es läuft gerade eine Suche; in ein paar Sekunden steht mehr fest.
    pub searching: bool,
}

/// Aufrufe blockieren und gehören nicht in den Web-Faden.
pub trait Peers: Send + Sync {
    /// `<Hostname>.local`, wie ihn avahi gerade für diesen Rahmen führt; leer,
    /// solange das nicht feststeht. Kehrt sofort zurück.
    fn own_host(&self) -> Option<String> {
        None
    }
    /// Andere Rahmen im Heimnetz aus dem Zwischenspeicher. Kehrt sofort zurück
    /// und stößt höchstens einmal je Minute eine Suche an.
    fn neighbours(&self) -> Neighbours {
        Neighbours::default()
    }
    /// Öffentliche Auskunft.
    fn hello(&self) -> FrameCard;
    /// `ask`: Partner einmal anfragen, blockiert bis 5 s.
    fn frames(&self, ask: bool) -> Frames;
    /// Blockiert 3 s.
    fn search(&self) -> Vec<FrameCard>;
    /// `apart`: Nach dem Code zeigt jeder Rahmen seins ([`Pairing::Done`]). Sonst
    /// folgt die Frage, wessen Inhalte gelten ([`Pairing::Choose`]).
    fn pair(&self, addr: &str, apart: bool) -> Result<Pairing, PeerError>;
    fn pair_code(&self, code: &str) -> Result<Pairing, PeerError>;
    fn pair_keep(&self, keep: Keep) -> Result<Pairing, PeerError>;
    fn pair_cancel(&self);
    /// Neue gemeinsame Schlüssel mit allen Partnern, etwa nach einem neuen Passwort.
    fn renew(&self);
    /// „Nur zeigen, was der andere zeigt“: umstellen, beenden, wieder folgen.
    fn mirror(&self, id: &str, wish: MirrorWish) -> Result<(), PeerError>;
    fn unpair(&self, id: &str) -> Result<(), PeerError>;
    fn restore_lost(&self, id: u32) -> Result<(), PeerError>;
    /// Hinweis weggetippt.
    fn dismiss_lost(&self, id: u32) -> Result<(), PeerError>;
    /// Vor dem Werksreset: allen Partnern abmelden.
    fn leave(&self);
    /// Schalter „Andere Rahmen dürfen meine Fotos und Seiten sehen“.
    fn let_look(&self, on: bool) -> Result<(), PeerError>;
    /// Eine Seite der Liste, `page` ab 0. `what`: bisher nur `photos`.
    fn shelf(&self, id: &str, what: &str, page: u32) -> Result<Shelf, PeerError>;
    /// Vorschaubilder als PNG oder JPEG. Was fehlt, gibt es nicht (mehr).
    fn shelf_images(&self, id: &str, what: &str, ids: &[String]) -> Result<Vec<(String, Vec<u8>)>, PeerError>;
    /// Kehrt sofort zurück. `show`: danach zeigen, nur mit genau einem Foto.
    fn take(&self, id: &str, what: &str, ids: &[String], show: bool) -> Result<Take, PeerError>;
    fn take_state(&self) -> Take;
    /// Nach Abbruch oder Abriss den Rest holen.
    fn take_resume(&self) -> Result<Take, PeerError>;
    fn take_stop(&self) -> Take;
    /// Legt nur das neu Angelegte in den Papierkorb.
    fn take_undo(&self) -> Result<Take, PeerError>;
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
///
/// Mit `cases` kommen Partner für alle Fälle beim Stöbern dazu, erkennbar am
/// Namen: leer, offline, ältere Fassung, Schalter aus, kein Platz, Abriss.
#[cfg(feature = "testing")]
pub struct FakePeers {
    pub own_host: Option<String>,
    pub calls: std::sync::Mutex<Vec<String>>,
    pub cases: bool,
    pub may_look: std::sync::Mutex<Option<bool>>,
    pub take: std::sync::Mutex<(Take, Vec<String>)>,
}

#[cfg(feature = "testing")]
mod fake {
    use super::*;
    use crate::plan::{TimeSpan, Weekday};

    impl Default for FakePeers {
        fn default() -> Self {
            FakePeers { own_host: Some("kueche.local".into()), calls: Default::default(), cases: false, may_look: Default::default(), take: Default::default() }
        }
    }

    /// Kennung, Name und was beim Stöbern geschieht.
    pub const CASES: [(&str, &str, Option<ShelfState>); 7] = [
        ("00000000000000bb", "Wohnzimmer", Some(ShelfState::Open)),
        ("00000000000000d0", "Leer", Some(ShelfState::Open)),
        ("00000000000000d1", "Offline", None),
        ("00000000000000d2", "Ältere Fassung", Some(ShelfState::NeedsUpdate)),
        ("00000000000000d3", "Schalter aus", Some(ShelfState::Closed)),
        ("00000000000000d4", "Kein Platz", Some(ShelfState::Open)),
        ("00000000000000d5", "Abriss", Some(ShelfState::Open)),
    ];

    impl FakePeers {
        pub fn with_cases() -> Self {
            FakePeers { cases: true, ..Self::default() }
        }

        fn case(id: &str, what: &str) -> Result<&'static str, PeerError> {
            if !["photos", "pages", "albums", "plan"].contains(&what) && !what.starts_with("album:") {
                return Err(PeerError::Invalid);
            }
            let (_, name, _) = CASES.iter().find(|c| c.0 == id).ok_or(PeerError::NotFound)?;
            match *name {
                "Offline" => Err(PeerError::Unreachable),
                "Ältere Fassung" => Err(PeerError::NeedsUpdate),
                "Schalter aus" => Err(PeerError::Closed),
                name => Ok(name),
            }
        }

        fn photo(n: usize) -> ShelfPhoto {
            let at = "2027-02-20T12:00:00Z".parse::<jiff::Timestamp>().unwrap();
            ShelfPhoto {
                id: format!("foto-{n:08x}.jpg"),
                title: if n == 1 { "Am See".into() } else { String::new() },
                width: if n.is_multiple_of(3) { 960 } else { 1600 },
                height: if n.is_multiple_of(3) { 1280 } else { 1200 },
                size: 400_000 + 1000 * n as u64,
                added: at - jiff::SignedDuration::from_hours(n as i64),
                here: n == 2,
                ..ShelfPhoto::default()
            }
        }

        fn page(n: usize) -> ShelfPhoto {
            ShelfPhoto {
                id: format!("design_{n:08x}"),
                title: format!("Seite {n}"),
                width: 800,
                height: 480,
                template: n == 5,
                gaps: if n == 1 { vec!["calendar".into()] } else { Vec::new() },
                ..Self::photo(n)
            }
        }

        fn album() -> ShelfPhoto {
            ShelfPhoto { id: "a-1".into(), title: "Urlaub".into(), size: 1_200_000, count: 3, ..Self::photo(1) }
        }

        fn entries() -> Vec<ShelfEntry> {
            let part = |kind: &str, id: &str, title: &str| ShelfPart { kind: kind.into(), id: id.into(), title: title.into(), size: 400_000, ..ShelfPart::default() };
            let morning = When { weekdays: vec![Weekday::Mo, Weekday::Fr], time: Some(TimeSpan { from: "06:30".into(), to: "09:00".into() }), dates: None };
            vec![
                ShelfEntry { id: "00000000000000e1".into(), name: "Frühstück".into(), enabled: true, when: morning, parts: vec![part("page", "design_00000001", "Seite 1")], ..ShelfEntry::default() },
                ShelfEntry { name: String::new(), enabled: true, parts: vec![part("all", "", "")], ..ShelfEntry::default() },
            ]
        }

        /// Ein Schritt des Auftrags: drei Fotos je Abfrage, damit man ihn sieht.
        fn step(&self) -> Take {
            let mut t = self.take.lock().unwrap();
            let (take, left) = &mut *t;
            if take.state == TakeState::Running {
                if take.name == "Abriss" && take.nr == 1 && take.done >= 12 {
                    // „Weiter“ zählt die Nummer hoch und kommt durch.
                    (take.state, take.error) = (TakeState::Broken, Some(PeerError::Unreachable));
                    return take.clone();
                }
                for _ in 0..3 {
                    let Some(id) = left.pop() else { break };
                    take.done += 1;
                    if id == Self::photo(2).id { take.here += 1 } else { take.added.push(id) }
                }
                if left.is_empty() {
                    take.state = TakeState::Done;
                }
            }
            take.clone()
        }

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
        fn own_host(&self) -> Option<String> {
            self.own_host.clone()
        }
        fn neighbours(&self) -> Neighbours {
            self.note("neighbours".into());
            Neighbours { frames: vec![Neighbour { name: "Flur".into(), url: "http://192.168.1.21".into() }], searching: true }
        }
        fn frames(&self, ask: bool) -> Frames {
            self.note(format!("frames {ask}"));
            let at = "2027-03-01T07:59:00Z".parse().unwrap();
            let mut card = Self::card("00000000000000bb", "Wohnzimmer", PanelMode::Color6);
            card.paired = true;
            let normal = PeerStatus {
                    way: Some(Way::Wifi),
                    held: 0,
                    shelf: Some(ShelfState::Open),
                    kept: None,
                    paused: false,
                    ended: false,
                    apart: false,
                    card,
                    state: LinkState::Same,
                    last_ok: Some(at),
                    waiting: 0,
                    done: 0,
                    total: 0,
                    showing: Some("Küche".into()),
                    mode: PeerMode::All,
                    switching: None,
                };
            let more = CASES.iter().skip(1).filter(|_| self.cases).map(|(id, name, shelf)| {
                let mut p = PeerStatus { card: Self::card(id, name, PanelMode::Mono), shelf: *shelf, mode: PeerMode::Lead, apart: true, ..normal.clone() };
                p.card.paired = true;
                if shelf.is_none() {
                    (p.state, p.way) = (LinkState::Unreachable, None);
                }
                p
            });
            // Bei „Alles gleich“ gibt es nichts zu stöbern.
            let may_look = *self.may_look.lock().unwrap();
            let first = PeerStatus { mode: if self.cases { PeerMode::Lead } else { PeerMode::All }, apart: self.cases, ..normal.clone() };
            Frames {
                me: self.hello(),
                peers: std::iter::once(first).chain(more).collect(),
                lost: vec![Lost {
                    id: 1,
                    key: "plan".into(),
                    label: "Der Plan".into(),
                    at,
                    won_by: "Wohnzimmer".into(),
                    doc: Some(serde_json::json!({ "geheim": true })),
                }],
                pairing: None,
                may_look,
                ask_look: may_look.is_none(),
            }
        }
        fn search(&self) -> Vec<FrameCard> {
            vec![Self::card("00000000000000cc", "Flur", PanelMode::Color6)]
        }
        fn pair(&self, addr: &str, apart: bool) -> Result<Pairing, PeerError> {
            self.note(format!("pair {addr}{}", if apart { " apart" } else { "" }));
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
                    id: "00000000000000cc".into(),
                    mine: Amount { pages: 2, photos: 3 },
                    theirs: Some(Amount { pages: 5, photos: 40 }),
                    name: "Flur".into(),
                    all: true,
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
        fn renew(&self) {
            self.note("renew".into());
        }
        fn mirror(&self, id: &str, wish: MirrorWish) -> Result<(), PeerError> {
            self.note(format!("mirror {id} {wish:?}"));
            match (id, wish) {
                ("00000000000000bb", MirrorWish::Off) => Err(PeerError::NotFollowing),
                ("00000000000000bb", _) => Ok(()),
                ("00000000000000cc", MirrorWish::Lead) => Err(PeerError::Chain),
                ("00000000000000cc", _) => Err(PeerError::Unreachable),
                _ => Err(PeerError::NotFound),
            }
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
        fn let_look(&self, on: bool) -> Result<(), PeerError> {
            self.note(format!("let_look {on}"));
            *self.may_look.lock().unwrap() = Some(on);
            Ok(())
        }
        fn shelf(&self, id: &str, what: &str, page: u32) -> Result<Shelf, PeerError> {
            self.note(format!("shelf {id} {what} {page}"));
            let name = Self::case(id, what)?;
            let total = match name {
                "Leer" => 0,
                _ if what == "albums" => 1,
                _ if what == "plan" => 2,
                _ if what.starts_with("album:") => 3,
                "Abriss" => 30,
                _ if what == "pages" => 5,
                _ => 230,
            };
            let from = page as usize * SHELF_PAGE;
            Ok(Shelf {
                id: id.into(),
                name: name.into(),
                list: (from..total.min(from + SHELF_PAGE)).filter(|_| what != "plan").map(|n| match what {
                    "pages" => Self::page(n + 1),
                    "albums" => Self::album(),
                    _ => Self::photo(n + 1),
                }).collect(),
                entries: if what == "plan" && total > 0 { Self::entries() } else { Vec::new() },
                total: total as u32,
                page,
                pages: total.div_ceil(SHELF_PAGE) as u32,
                room: if name == "Kein Platz" { 1_000_000 } else { 9_000_000_000 },
            })
        }
        fn shelf_images(&self, id: &str, what: &str, ids: &[String]) -> Result<Vec<(String, Vec<u8>)>, PeerError> {
            self.note(format!("shelf_images {id} {}", ids.len()));
            Self::case(id, what)?;
            if ids.len() > SHELF_IMAGES {
                return Err(PeerError::Invalid);
            }
            let picture = |n: usize| ["bundled-mountain-lake.jpg", "bundled-misty-forest.jpg", "bundled-northern-lights.jpg"][n % 3];
            let one = |n: usize| crate::bundled_bytes(picture(n)).unwrap_or_default().to_vec();
            Ok(ids.iter().enumerate().filter(|(_, i)| i.starts_with("foto-") || i.starts_with("design_")).map(|(n, i)| (i.clone(), one(n))).collect())
        }
        fn take(&self, id: &str, what: &str, ids: &[String], show: bool) -> Result<Take, PeerError> {
            self.note(format!("take {id} {} {show}", ids.len()));
            let name = Self::case(id, what)?;
            if ids.is_empty() || ids.len() > MAX_TAKE || show && ids.len() != 1 {
                return Err(PeerError::Invalid);
            }
            if name == "Kein Platz" {
                return Err(PeerError::NoSpace);
            }
            let mut t = self.take.lock().unwrap();
            if t.0.state == TakeState::Running {
                return Err(PeerError::Busy);
            }
            let new = Take { nr: 1, state: TakeState::Running, what: what.into(), id: id.into(), name: name.into(), total: ids.len() as u32, shown: show, ..Take::default() };
            *t = (new.clone(), ids.iter().rev().cloned().collect());
            Ok(new)
        }
        fn take_state(&self) -> Take {
            self.step()
        }
        fn take_resume(&self) -> Result<Take, PeerError> {
            let mut t = self.take.lock().unwrap();
            if !matches!(t.0.state, TakeState::Stopped | TakeState::Broken) {
                return Err(PeerError::NotFound);
            }
            t.0.nr += 1;
            (t.0.state, t.0.error) = (TakeState::Running, None);
            Ok(t.0.clone())
        }
        fn take_stop(&self) -> Take {
            let mut t = self.take.lock().unwrap();
            if t.0.state == TakeState::Running {
                t.0.state = TakeState::Stopped;
            }
            t.0.clone()
        }
        fn take_undo(&self) -> Result<Take, PeerError> {
            let mut t = self.take.lock().unwrap();
            match t.0.state {
                TakeState::Running => Err(PeerError::Busy),
                _ if t.0.added.is_empty() => Err(PeerError::NotFound),
                _ => {
                    t.0.added.clear();
                    (t.0.state, t.0.shown) = (TakeState::Undone, false);
                    Ok(t.0.clone())
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_home_addresses_count_as_home() {
        let home = |s: &str| home_ip(s.parse().unwrap());
        for s in ["10.0.0.5", "172.16.0.1", "172.31.255.1", "192.168.1.20", "127.0.0.1", "169.254.3.4", "100.64.0.1", "100.127.9.9",
            "::1", "fd12:3456::1", "fc00::1", "fe80::1", "::ffff:192.168.1.20"]
        {
            assert!(home(s), "{s}");
        }
        for s in ["8.8.8.8", "172.32.0.1", "172.15.0.1", "192.169.0.1", "100.63.0.1", "100.128.0.1", "0.0.0.0", "224.0.0.251", "255.255.255.255",
            "2a00:1450::1", "::", "::ffff:8.8.8.8", "::8.8.8.8", "64:ff9b::c0a8:101", "2002:c0a8:101::1", "fec0::1", "ff02::fb"]
        {
            assert!(!home(s), "{s}");
        }
    }
}
