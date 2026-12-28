//! Nachrichten im Umschlag.

use eink_core::{Amount, BlobRef, DeviceId, Fetched, FrameCard, Item, ItemKey, Shown, SourceKey, Stamp};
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
    /// Die Kennung aus der letzten Antwort des Empfängers. Er lehnt alles ab,
    /// was seine jetzige nicht nennt: So nützt ein Mitschnitt nichts.
    #[serde(default)]
    pub run: String,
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
    /// Gehört in die nächste Anfrage.
    #[serde(default)]
    pub run: String,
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
}

/// Gemeinsame Version, `None` = zu weit auseinander.
pub fn common_proto(theirs: u32) -> Option<u32> {
    let low = theirs.min(crate::PROTO);
    (low >= 1 && theirs.abs_diff(crate::PROTO) <= 1).then_some(low)
}
