//! Fotos, Alben und Papierkorb (`photos.json`, ergänzt `media_meta.json`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::design::Props;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhotoBook {
    pub version: u32,
    #[serde(default)]
    pub photos: BTreeMap<String, PhotoExtra>,
    #[serde(default)]
    pub albums: Vec<Album>,
    #[serde(default)]
    pub trash: Vec<Trashed>,
    #[serde(flatten)]
    pub extra: Props,
}

impl Default for PhotoBook {
    fn default() -> Self {
        PhotoBook {
            version: 1,
            photos: BTreeMap::new(),
            albums: Vec::new(),
            trash: Vec::new(),
            extra: Props::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PhotoExtra {
    /// `None` = Mitte.
    #[serde(default)]
    pub focus: Option<Focus>,
    #[serde(default)]
    pub fit: PhotoFit,
    #[serde(default)]
    pub hidden: bool,
    /// Nicht als Erinnerung zeigen, sonst schon.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_memory: bool,
    #[serde(default)]
    pub adjust: Option<AdjustProps>,
    #[serde(default)]
    pub taken_at: Option<jiff::Timestamp>,
    /// Name in der Galerie. Erscheint nie im Bild.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Text, der unten links ins Bild gezeichnet wird.
    #[serde(default)]
    pub caption: String,
    /// Grad im Uhrzeigersinn: 0, 90, 180 oder 270. Das Original bleibt, wie es
    /// ist; der Fokuspunkt gilt für das gedrehte Bild.
    #[serde(default)]
    pub rotate: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotoFit {
    #[default]
    Cover,
    Contain,
}

/// 0..=1 vom Original, Ursprung links oben.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    pub x: f32,
    pub y: f32,
}

/// Dieselben Felder und Vorgaben wie `eink_image::Adjust`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdjustProps {
    pub auto: bool,
    pub brightness: i8,
    pub contrast: i8,
    pub sharpness: i8,
    pub lift: u8,
}

impl Default for AdjustProps {
    fn default() -> Self {
        AdjustProps {
            auto: true,
            brightness: 0,
            contrast: 0,
            sharpness: 0,
            lift: 50,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub photos: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trashed {
    pub name: String,
    pub deleted_at: jiff::Timestamp,
    #[serde(default)]
    pub extra: PhotoExtra,
    #[serde(default)]
    pub albums: Vec<String>,
}
