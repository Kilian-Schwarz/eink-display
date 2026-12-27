//! Der Store als Quelle für Planung und Renderer.

use std::sync::Arc;

use super::{is_bundled, Store};
use crate::decode::{decode_image, Decoded};
use crate::memories::Memories;
use crate::photos::PhotoExtra;
use crate::plan::{Catalog, PhotoKey, ALBUM_ALL};
use crate::view::MediaView;

impl Store {
    fn album_photos(&self, id: &str) -> Vec<PhotoKey> {
        let book = self.photos();
        // Welche davon heute passen, entscheidet `memories`.
        let past = Memories::of(id).is_some();
        let members = if id == ALBUM_ALL || past {
            None
        } else {
            match book.albums.iter().find(|a| a.id == id) {
                Some(a) => Some(&a.photos),
                None => return Vec::new(),
            }
        };
        let images = self.images();
        let aside = members.is_none() && Store::bundled_step_aside(&book, &images);
        images
            .into_iter()
            .filter(|m| !(aside && is_bundled(&m.filename)))
            .filter(|m| members.is_none_or(|names| names.contains(&m.filename)))
            .filter_map(|m| {
                let extra = book.photos.get(&m.filename);
                let fits = |e: &PhotoExtra| !e.hidden && !(past && e.no_memory);
                if !extra.map_or(!past, |e| fits(e) && (!past || e.taken_at.is_some())) {
                    return None;
                }
                Some(PhotoKey {
                    name: m.filename,
                    taken_at: extra.and_then(|e| e.taken_at),
                    uploaded_at: m.uploaded_at,
                })
            })
            .collect()
    }
}

/// Liest bei jedem Aufruf den Bilderordner. Für lange Vorschauen vorher eine
/// eigene Momentaufnahme ziehen.
impl Catalog for Store {
    fn design_exists(&self, id: &str) -> bool {
        self.design(id).is_ok()
    }

    fn album(&self, id: &str) -> Vec<PhotoKey> {
        self.album_photos(id)
    }

    fn idle_album(&self) -> bool {
        self.bundled_idle()
    }

    fn photo_exists(&self, name: &str) -> bool {
        self.image_path(name).is_ok_and(|p| p.is_file())
    }
}

/// Dekodiert bei jedem Aufruf neu; Zwischenspeichern ist Sache des Aufrufers.
impl MediaView for Store {
    fn image(&self, name: &str) -> Option<Arc<Decoded>> {
        let bytes = std::fs::read(self.image_path(name).ok()?).ok()?;
        match decode_image(&bytes) {
            Ok(d) => Some(Arc::new(d)),
            Err(e) => {
                log::warn!("Bild {name}: {e}");
                None
            }
        }
    }

    fn photo(&self, name: &str) -> PhotoExtra {
        self.photos().photos.remove(name).unwrap_or_default()
    }

    fn stamp(&self, name: &str) -> Option<u64> {
        let meta = std::fs::metadata(self.image_path(name).ok()?).ok()?;
        let since = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some((since.as_nanos() as u64).rotate_left(20) ^ meta.len())
    }

    fn font(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        std::fs::read(self.font_path(name).ok()?).ok().map(Arc::new)
    }

    fn album(&self, id: &str) -> Vec<PhotoKey> {
        self.album_photos(id)
    }
}
