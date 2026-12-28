//! Was `eink-render` mit anderen Crates teilt.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::decode::Decoded;
use crate::design::Design;
use crate::frame::{Frame, PanelMode, Rect};
use crate::photos::PhotoExtra;
use crate::plan::PhotoKey;
use crate::source::{SourceKey, SourceView};
use crate::text::{Lang, Say};

/// Einrichtung und Fehler, immer ohne Raster gezeichnet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Screen {
    Hotspot {
        ssid: String,
        password: String,
        url: String,
        problem: Option<Say>,
        /// Dauerbetrieb statt Einrichtung: andere Überschrift.
        #[serde(default)]
        own: bool,
        /// Code für ein neues Rahmen-Passwort, nur nach dreimaligem Einstecken.
        #[serde(default)]
        code: Option<String>,
        /// Nobody has chosen a language yet: show both.
        #[serde(default)]
        both: bool,
    },
    Connected {
        url_ip: String,
        url_name: String,
        /// Einmaliges Geheimnis für die erste Anmeldung, steht nur im QR-Code.
        #[serde(default)]
        start: Option<String>,
    },
    Notice {
        title: Say,
        lines: Vec<Say>,
        qr: Option<String>,
    },
}

/// Eigenschaften des angeschlossenen Panels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelProfile {
    pub width: u32,
    pub height: u32,
    pub mode: PanelMode,
    /// Gemessene Helligkeit der vier Graustufen, dunkel nach hell.
    pub gray_levels: Option<[u8; 4]>,
    /// Rahmen steht auf dem Kopf.
    pub rotate180: bool,
    /// Fotos nach Atkinson statt mit dem Verfahren, das `eink-image` wählt.
    pub atkinson: bool,
    /// Panel kann Teilaktualisierung. Sonst zeigen Uhren das Datum und
    /// Countdowns Tage, und nichts tickt.
    pub live: bool,
}

impl PanelProfile {
    /// 800x480, ungedreht, nichts gemessen.
    pub fn new(mode: PanelMode) -> Self {
        PanelProfile {
            width: 800,
            height: 480,
            mode,
            gray_levels: None,
            rotate180: false,
            atkinson: false,
            live: mode != PanelMode::Color6,
        }
    }
}

/// Tatsächliche Lage eines Elements im fertigen Bild.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElementBox {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub font_size: Option<u32>,
    pub state: BoxState,
    /// Nur bei Elementen mit Text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fitted: Option<Fitted>,
    /// Müllabfuhr: letzter bekannter Tag, damit die Oberfläche rechtzeitig
    /// nach dem neuen Kalender fragt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<jiff::civil::Date>,
}

/// Wie der Inhalt im Feld angeordnet ist, für die Auswahl im Editor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fitted {
    /// Gewählte Anordnung; leer, wenn es nur eine gibt.
    pub arrange: String,
    /// Anordnungen, die ins Feld passen.
    pub options: Vec<String>,
    /// Bemalter Anteil des Felds in Prozent.
    pub used: u8,
    /// Breite und Höhe, in der die gewünschte Schriftgröße passt, falls die
    /// Schrift verkleinert oder der Inhalt gekürzt ist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub need: Option<(i32, i32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxState {
    Ok,
    Shrunk,
    Grown,
    Truncated,
    Hidden,
    Stale,
    Failed,
    Loading,
    MissingImage,
}

/// Frühester Zeitpunkt, zu dem dieselbe Seite allein durch Zeitablauf anders
/// aussieht.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Validity {
    pub at: jiff::Timestamp,
    pub weight: Weight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    /// Tageswechsel, Terminbeginn, Ablauf.
    Content,
    /// Uhr oder Countdown in Stunden oder Minuten, im gewählten Takt.
    Tick,
}

/// Alles, wovon ein Bild abhängt.
pub struct RenderInput<'a> {
    pub page: &'a Page,
    pub at: &'a jiff::Zoned,
    /// `false`: keine Uhrzeit, kein Datum, keinen Countdown zeichnen.
    pub clock_ok: bool,
    /// Ruhezeit: tickende Elemente zeigen `whenQuiet` statt einer Uhrzeit.
    pub quiet: bool,
    /// Uhren mit Sekunden, jede Stelle zeigt diese Ziffer; ihre Lage steht in
    /// [`Rendered::cells`].
    pub seconds: Option<u8>,
    /// Language of everything the frame writes itself. Texts of the owner stay.
    pub lang: Lang,
    pub panel: &'a PanelProfile,
    pub sources: &'a dyn SourceView,
    pub media: &'a dyn MediaView,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Design(Arc<Design>),
    Photo(String),
    Builtin,
    Screen(Screen),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rendered {
    pub frame: Frame,
    pub boxes: Vec<ElementBox>,
    pub valid_until: Option<Validity>,
    pub used: Vec<SourceKey>,
    /// Flächen tickender Elemente, vorbereitet für Teilaktualisierung.
    pub live: Vec<Rect>,
    /// Felder aller Widgets mit wechselndem Inhalt, auch gerade leerer und
    /// auch der Uhren, immer in derselben Reihenfolge. Anders als in `live`
    /// kann darunter Grau liegen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<Rect>,
    /// Fingerabdruck von allem außer dem Inhalt der Widgets: Aufbau, Fotos,
    /// Texte. Ist er gleich, unterscheiden sich zwei Bilder nur durch Uhren
    /// und Daten. `None`: unbekannt, etwa bei festen Seiten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still: Option<u64>,
    /// Fotos einer Seite, so wie gerade gewählt.
    #[serde(skip)]
    pub photos: Vec<DrawnPhoto>,
    /// Ziffern der Uhren, nur mit [`RenderInput::seconds`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnPhoto {
    /// Stelle in [`Design::elements`].
    pub element: usize,
    pub name: String,
    /// Zusatz unten links, etwa „Heute vor 3 Jahren“.
    pub line: String,
}

/// Platz einer Ziffer. In ihm liegt jede der zehn Ziffern ganz.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub rect: Rect,
    /// 0 bis 5: Zehner und Einer von Stunde, Minute und Sekunde.
    pub unit: u8,
}

/// Einziger Zugang des Renderers zu Bildern und Schriften.
pub trait MediaView {
    fn image(&self, name: &str) -> Option<Arc<Decoded>>;
    fn photo(&self, name: &str) -> PhotoExtra;
    /// Ändert sich mit dem Inhalt der Datei. `None`: unbekannt, dann sucht der
    /// Renderer die Hochladezeit im Album „alle“.
    fn stamp(&self, _name: &str) -> Option<u64> {
        None
    }
    /// Aufbereitetes Foto aus [`MediaView::keep_prepared`], über Neustarts hinweg.
    fn prepared(&self, _key: &str) -> Option<Vec<u8>> {
        None
    }
    fn keep_prepared(&self, _key: &str, _data: &[u8]) {}
    fn font(&self, name: &str) -> Option<Arc<Vec<u8>>>;
    fn album(&self, id: &str) -> Vec<PhotoKey>;
}
