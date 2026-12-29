//! Nachrichten im Umschlag.

use eink_core::{Amount, BlobRef, DeviceId, Doc, Fetched, FrameCard, Item, ItemKey, ShelfEntry, ShelfPhoto, Shown, SourceKey, Stamp};
use serde::{Deserialize, Serialize};

/// So viel Rohdaten je Stück einer Datei.
pub const CHUNK: usize = 256 << 10;
/// Dokumente, die eine Änderungsnachricht gleich mitbringt.
pub const INLINE: usize = 64 << 10;
/// Dokumente je Nachricht; ein einzelnes darf größer sein.
pub const BATCH: usize = 1 << 20;
pub const BATCH_ITEMS: usize = 32;
/// Größer wird keine Seite; die Oberfläche nimmt höchstens 2 MB an.
pub const MAX_DOC: usize = 2 << 20;
pub const MAX_BLOB: u64 = 32 << 20;

#[derive(Serialize, Deserialize)]
pub struct Envelope {
    /// In dieser Fassung ist die Nachricht geschrieben, `digest` eingeschlossen.
    pub proto: u32,
    /// Die höchste Fassung, die der Absender beherrscht. Fehlt bei Fassung 1.
    #[serde(default)]
    pub can: u32,
    /// Name und Display des Absenders, wie sie jetzt sind.
    #[serde(default)]
    pub card: Option<FrameCard>,
    pub digest: String,
    #[serde(default)]
    pub showing: Option<String>,
    /// Unter welcher Adresse der Absender zu erreichen ist.
    #[serde(default)]
    pub addr: String,
    /// Der Absender hat den Empfänger zuletzt nicht erreicht.
    #[serde(default)]
    pub blocked: bool,
    /// Der Absender hat das Folgen beendet. Ältere Fassungen überlesen das Feld.
    #[serde(default)]
    pub paused: bool,
    /// Mit `paused`: Jeder zeigt seins, es hat niemand etwas beendet.
    #[serde(default)]
    pub apart: bool,
    /// Die Kennung aus der letzten Antwort des Empfängers. Er lehnt alles ab,
    /// was seine jetzige nicht nennt: So nützt ein Mitschnitt nichts.
    #[serde(default)]
    pub run: String,
    /// Ob der Empfänger beim Absender stöbern darf. Fehlt bei Fassungen, die das
    /// noch nicht kennen.
    #[serde(default)]
    pub shelf: Option<bool>,
    pub msg: PeerMsg,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PeerMsg {
    Changed { items: Vec<Item> },
    Index,
    Get { keys: Vec<ItemKey> },
    /// Ein Stück einer Datei holen.
    Blob { sha256: String, offset: u64 },
    /// Ein Stück einer Datei bringen. Ohne Daten: fragen, wie viel da ist.
    Push { sha256: String, size: u64, offset: u64, data: String },
    Sources { keys: Vec<SourceKey>, fresh_since: jiff::Timestamp },
    /// "Übernimm meine Inhalte", nur direkt nach dem Koppeln.
    Adopt,
    /// Neuer gemeinsamer Schlüssel. Ältere Fassungen antworten `bad_message`,
    /// dann bleibt der bisherige.
    Rekey { pk: String },
    Bye,
    /// „Nur das Gezeigte“, `lead` gibt vor. Ab da gelten von diesem Partner nur
    /// noch die folgenden Nachrichten, dazu `Blob`, `Push`, `Rekey` und `Bye`.
    Mode { lead: DeviceId },
    /// Der Vorgebende: das zeige ich. Leer: nur ein Lebenszeichen; `kept` ist der
    /// Grund, aus dem das Bild nicht mitkommt.
    Shown {
        shown: Option<Shown>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<String>,
    },
    /// Der Folgende fragt; `rev` ist, was er hat.
    Given { rev: Option<String> },
    /// Stöbern: eine Seite der Liste, `page` ab 0. `what`: `photos`, `pages`,
    /// `albums`, `album:<id>` oder `plan` (dort zählt `page` Einträge), anderes wird wie eine unbekannte Nachricht beantwortet.
    Look { what: String, page: u32 },
    /// Vorschaubilder, höchstens [`eink_core::SHELF_IMAGES`].
    Peek { what: String, ids: Vec<String> },
    /// Prüfsumme, Größe und Angaben eines Fotos.
    Open { what: String, id: String },
    /// Ein Stück davon. Ohne die Prüfsumme aus `Opened` gibt es nichts.
    Piece { what: String, id: String, sha256: String, offset: u64 },
}

impl PeerMsg {
    /// Gehört zum Stöbern: gilt in jeder Art der Kopplung, solange der Schalter an ist.
    pub fn browses(&self) -> bool {
        matches!(self, PeerMsg::Look { .. } | PeerMsg::Peek { .. } | PeerMsg::Open { .. } | PeerMsg::Piece { .. })
    }
}

#[derive(Serialize, Deserialize)]
pub struct ReplyEnvelope {
    pub proto: u32,
    #[serde(default)]
    pub can: u32,
    #[serde(default)]
    pub card: Option<FrameCard>,
    pub digest: String,
    #[serde(default)]
    pub showing: Option<String>,
    #[serde(default)]
    pub blocked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
    /// Gehört in die nächste Anfrage.
    #[serde(default)]
    pub run: String,
    #[serde(default)]
    pub shelf: Option<bool>,
    pub reply: PeerReply,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PeerReply {
    Ok,
    Index { heads: Vec<Head>, amount: Amount },
    Items { items: Vec<Item> },
    Blob { data: String, end: bool },
    /// So viel der Datei liegt schon da.
    Have { size: u64 },
    Sources { found: Vec<(SourceKey, Fetched)> },
    Rekeyed { pk: String },
    /// Diese Dateien fehlen noch.
    Want { blobs: Vec<BlobRef> },
    /// Leer: nichts Neues.
    Shown {
        shown: Option<Shown>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<String>,
    },
    Shelf { list: Vec<ShelfPhoto>, total: u32 },
    /// Der Plan ab dem gefragten Eintrag; `more`: Es kommen noch welche.
    Plan { entries: Vec<ShelfEntry>, more: bool },
    /// Name und Bild. Es können weniger sein als gefragt.
    Peeks { found: Vec<(String, String)> },
    Opened { sha256: String, size: u64, doc: Doc },
    Refused { code: String },
}

/// Eintrag des Verzeichnisses: was es gibt, ohne Inhalt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub key: ItemKey,
    pub stamp: Stamp,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub blob: Option<BlobRef>,
    /// Kommt nur im gemeinsamen WLAN mit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub home: bool,
}

/// Gemeinsame Version, `None` = zu weit auseinander.
pub fn common_proto(theirs: u32) -> Option<u32> {
    let low = theirs.min(crate::PROTO);
    (low >= 1 && theirs.abs_diff(crate::PROTO) <= 1).then_some(low)
}
