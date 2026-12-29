//! Gleichlauf: Zwei oder mehr Rahmen halten dieselben Inhalte. Zusammenführen,
//! Koppeln, Verschlüsseln und das Protokoll. Netz, Ablage und Anzeige kommen
//! über [`Host`], [`PeerLink`] und [`Finder`].

mod blob;
pub mod crypto;
pub mod mdns;
mod mirror;
mod model;
mod node;
mod pair;
mod shelf;
mod wire;

pub use crypto::{open, seal, unhex};
pub use model::{digest, merge, next_stamp, scan, Entry, Merge, Peer, Scan, SyncFile};
pub use shelf::{valid_id as valid_shelf_id, Opened, ALBUM, ALBUMS, PAGES, PHOTOS, PLAN};
pub use node::{Finder, Host, LinkError, Node, Outcome, PeerLink};
pub use wire::{Envelope, Head, PeerMsg, PeerReply, ReplyEnvelope};

/// Protokollversion. Jeder Rahmen spricht die eigene und die vorige.
/// 2: eigene Vorlagen (`template/<id>`).
pub const PROTO: u32 = 2;
