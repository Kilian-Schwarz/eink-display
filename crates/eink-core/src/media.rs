//! `media_meta.json` im Format der Go-Version.

use serde::{Deserialize, Serialize};

use crate::design::Props;
use crate::serde_util::null_default;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MediaMeta {
    #[serde(default, deserialize_with = "null_default")]
    pub images: Vec<ImageMeta>,
    #[serde(default, deserialize_with = "null_default")]
    pub fonts: Vec<FontMeta>,
    #[serde(flatten)]
    pub extra: Props,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageMeta {
    pub filename: String,
    #[serde(default)]
    pub original_name: String,
    pub uploaded_at: jiff::Timestamp,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub has_thumb: bool,
    #[serde(flatten)]
    pub extra: Props,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FontMeta {
    pub filename: String,
    #[serde(default)]
    pub original_name: String,
    pub uploaded_at: jiff::Timestamp,
    #[serde(default)]
    pub size: u64,
    #[serde(flatten)]
    pub extra: Props,
}
