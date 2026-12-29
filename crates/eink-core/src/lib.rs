//! Gemeinsamer Kern: Datenmodelle, Ablage auf der Karte, Uhr und die
//! Schnittstellen zwischen den übrigen Crates. Kein Netz, keine Threads,
//! kein Rendern.

/// The version this program reports everywhere (`crates/version.rs`).
pub const VERSION: &str = env!("EINK_VERSION");
/// How it introduces itself to weather and calendar servers.
pub const USER_AGENT: &str = concat!("eink-display/", env!("EINK_VERSION"));

pub mod clock;
pub mod decode;
pub mod design;
pub mod energy;
pub mod engine;
pub mod frame;
pub mod fresh;
pub mod intake;
pub mod leben;
pub mod media;
pub mod memories;
pub mod net;
pub mod people;
pub mod peer;
pub mod photos;
pub mod pickups;
pub mod plan;
pub mod ports;
pub mod record;
pub mod remote;
pub mod reply;
mod serde_util;
pub mod settings;
pub mod source;
pub mod store;
#[cfg(feature = "testing")]
pub mod testing;
/// Both languages, see `eink-text`.
pub use eink_text as text;
pub mod malen;
pub mod ticks;
pub mod view;
pub mod wear;
pub mod zentrale;

pub use clock::{Clock, ClockRefused, SystemClock};
pub use decode::{decode_image, image_size, rotated_png, Decoded, ImageError};
pub use design::{Canvas, Design, Element, Props, PropsExt};
pub use engine::*;
pub use frame::{Frame, FrameHash, Look, PanelMode, Rect};
pub use fresh::fresh_first;
pub use media::{FontMeta, ImageMeta, MediaMeta};
pub use memories::{memories, Memories};
pub use net::*;
pub use peer::*;
pub use photos::{AdjustProps, Album, Focus, PhotoBook, PhotoExtra, PhotoFit, Trashed};
pub use plan::*;
pub use record::{Gray4Source, PanelFound, PanelRecord, PanelSource, PanelType};
pub use remote::*;
pub use reply::{Reply, ReplyReceiver};
pub use settings::{DisplayProfile, HassConfig, PanelChoice, Place, Prefs, Settings, UpdateChannel};
pub use source::*;
pub use text::{say, Lang, Say};
pub use ticks::{ClockTicks, SecondsFor, SecondsWish, TickOption};
pub use zentrale::*;
pub use store::{valid_album_id, valid_page_id, valid_photo_name, bundled_bytes, is_bundled, BUNDLED_ALBUM};
pub use store::{OwnTemplate, TemplatePatch, OWN_TEMPLATE, Added, DesignCard, DesignPatch, Diary, DiaryEvent, GonePage, HistoryEntry, HistoryPage, HistorySnapshot, PhotoUses, Share, Storage, StorageLevel, PageBook, PageFolder, Local, LocalBlob, Ended, Mirrored, Put, State, Store, StoreError, TempUpload};
pub use view::*;
pub use wear::{
    forecast, forecast_with, Counts, FullReason, PanelError, PanelLimits, RefreshKind, Refreshed, Wear, WearDay,
    WearForecast, WearLevel,
};
