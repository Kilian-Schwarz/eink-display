//! Live malen: was zwischen Oberfläche, Weboberfläche und Engine hin und her geht.

use serde::{Deserialize, Serialize};

use crate::ports::PortError;
use crate::{PanelMode, Say};

/// Maße der Malfläche, so wie man vor dem Rahmen steht.
pub const BREITE: i32 = 800;
pub const HOEHE: i32 = 480;
/// Schritte je Nachricht und Zahlen je Strichstück (zwei je Punkt).
pub const SCHRITTE: usize = 64;
pub const ZAHLEN: usize = 2000;
/// Dickster Stift in Punkten.
pub const DICKE: u8 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grund {
    Leer,
    /// Das gerade gezeigte Bild.
    Bild,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "t")]
pub enum Schritt {
    /// Stück eines Strichs. `p` sind Punkte `x, y` hintereinander, `neu` fängt
    /// einen Strich an, `e` hebt den Stift ab.
    #[serde(rename = "s")]
    Strich {
        #[serde(default)]
        neu: bool,
        /// Farbe wie in `Frame::pixels`: 0 Schwarz, 1 Weiß, 2 Gelb, 3 Rot, 4 Blau, 5 Grün.
        f: u8,
        d: u8,
        p: Vec<i16>,
        #[serde(default)]
        e: bool,
    },
    #[serde(rename = "z")]
    Zurueck,
    #[serde(rename = "l")]
    Leeren,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "was", rename_all = "snake_case")]
pub enum Auftrag {
    Anfangen { auf: Grund },
    /// `nr` zählt die Nachrichten einer Sitzung ab 1.
    Schritte { sitzung: String, nr: u32, schritte: Vec<Schritt> },
    /// Gesamtstand holen, wenn etwas verloren ging.
    Laden { sitzung: String },
    Zeigen { sitzung: String },
    Ende { sitzung: String, behalten: bool },
}

impl Auftrag {
    /// Mengen und Werte; Punkte außerhalb kappt erst der Zeichner.
    pub fn check(&self) -> Result<(), PortError> {
        let Auftrag::Schritte { schritte, .. } = self else { return Ok(()) };
        let gut = schritte.len() <= SCHRITTE
            && schritte.iter().all(|s| match s {
                Schritt::Strich { f, d, p, .. } => *f < 6 && (1..=DICKE).contains(d) && p.len() % 2 == 0 && p.len() <= ZAHLEN,
                _ => true,
            });
        if gut {
            return Ok(());
        }
        Err(PortError::new(400, "invalid", crate::say!(de: "Diese Angaben passen nicht.", en: "These details don’t work.")))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Malstand {
    /// Jemand malt gerade.
    pub aktiv: bool,
    pub breite: i32,
    pub hoehe: i32,
    pub mode: PanelMode,
    /// Striche erscheinen von selbst auf dem Display.
    pub live: bool,
    /// Heute oder in dieser Sitzung wurde das Display genug bewegt.
    pub pause: bool,
    /// Gerade läuft ein ganzes Bild.
    pub zeichnet: bool,
    /// Etwas ist zum Display unterwegs.
    pub offen: bool,
    /// Letzte übernommene Nachricht.
    pub nr: u32,
    /// Teilbilder dieser Sitzung und heute.
    pub teile: u32,
    pub heute: u32,
    /// Vom Eingang des letzten gezeigten Strichs bis zum Auftrag ans Display.
    pub warte_ms: u32,
    /// Nur nach dem Anfangen und in der eigenen Sitzung.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sitzung: Option<String>,
    /// PNG in Base64, nur nach Anfangen und Laden.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bild: Option<String>,
    /// Behaltenes Bild unter Fotos.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foto: Option<String>,
}

/// Name des Albums.
pub fn album() -> Say {
    crate::say!(de: "Gemalt", en: "Painted")
}
