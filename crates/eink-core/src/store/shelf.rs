//! Fotos für verbundene Rahmen: was sie sehen dürfen und was hier schon liegt.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use super::photos::{file_names, IMAGES, TRASH};
use super::{is_bundled, safe_name, Store, StoreError};
use crate::peer::{ShelfPhoto, MAX_SHELF_NAME};
use crate::photos::PhotoExtra;

const KINDS: [&str; 3] = ["png", "jpg", "jpeg"];

/// Endet der Name auf die Prüfsumme des Inhalts? Dann genügt er zum Vergleich.
fn summed(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    stem.rsplit_once('-').is_some_and(|(_, h)| h.len() == 8 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// Ein Fotoname, wie ihn ein anderer Rahmen nennen darf.
pub fn valid_photo_name(name: &str) -> bool {
    let kind = name.rsplit_once('.').is_some_and(|(stem, e)| !stem.is_empty() && KINDS.contains(&e.to_ascii_lowercase().as_str()));
    kind && name.len() <= MAX_SHELF_NAME && !name.starts_with('.') && !name.chars().any(char::is_control) && safe_name(name).is_ok()
}

/// Kennung einer Seite oder eigenen Vorlage, wie ein anderer Rahmen sie nennen darf.
pub fn valid_page_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_SHELF_NAME && !id.starts_with('.') && !id.chars().any(char::is_control) && safe_name(id).is_ok()
}

/// Kennung eines eigenen Albums; „alle“ und die Erinnerungen sind keine.
pub fn valid_album_id(id: &str) -> bool {
    valid_page_id(id) && !id.contains(':') && id != crate::plan::ALBUM_ALL && crate::memories::Memories::of(id).is_none()
}

impl Store {
    /// Alle Fotos, die andere Rahmen sehen dürfen, das neueste zuerst.
    pub fn shelf_photos(&self) -> Vec<ShelfPhoto> {
        let known: HashMap<String, _> = self.0.media.get().images.into_iter().map(|m| (m.filename.clone(), m)).collect();
        let book = self.0.photos.get();
        let mut all: Vec<ShelfPhoto> = file_names(&self.path(IMAGES), &KINDS)
            .into_iter()
            .filter(|n| !is_bundled(n) && valid_photo_name(n) && !book.photos.get(n).is_some_and(|e| e.hidden))
            .map(|n| {
                let m = known.get(&n).cloned().unwrap_or_else(|| self.describe(&n));
                let title = book.photos.get(&n).map(|e| e.title.clone()).unwrap_or_default();
                ShelfPhoto { id: n, title, width: m.width, height: m.height, size: m.size, added: m.uploaded_at, ..ShelfPhoto::default() }
            })
            .collect();
        all.sort_by(|a, b| b.added.cmp(&a.added).then_with(|| a.id.cmp(&b.id)));
        all
    }

    /// Alben mit wenigstens einem sichtbaren Foto; Größe und Anzahl zählen nur diese.
    pub fn shelf_albums(&self) -> Vec<ShelfPhoto> {
        let seen: HashMap<String, (u64, jiff::Timestamp)> = self.shelf_photos().into_iter().map(|p| (p.id, (p.size, p.added))).collect();
        let one = |a: crate::photos::Album| {
            let photos: BTreeSet<&String> = a.photos.iter().collect();
            let photos: Vec<_> = photos.into_iter().filter_map(|n| seen.get(n)).collect();
            let added = photos.iter().map(|p| p.1).max()?;
            valid_album_id(&a.id).then(|| ShelfPhoto { id: a.id, title: a.name, size: photos.iter().map(|p| p.0).sum(), added, count: photos.len() as u32, ..ShelfPhoto::default() })
        };
        self.0.photos.get().albums.into_iter().filter_map(one).collect()
    }

    /// Die sichtbaren Fotos eines Albums.
    pub fn shelf_album(&self, id: &str) -> Vec<ShelfPhoto> {
        let book = self.0.photos.get();
        let Some(album) = book.albums.iter().find(|a| a.id == id) else { return Vec::new() };
        let names: BTreeSet<&String> = album.photos.iter().collect();
        self.shelf_photos().into_iter().filter(|p| names.contains(&p.id)).collect()
    }

    /// Ein Foto, das andere Rahmen sehen dürfen, mit den Angaben, die mitgehen.
    pub fn shelf_photo(&self, name: &str) -> Option<(PathBuf, PhotoExtra)> {
        if !valid_photo_name(name) || is_bundled(name) {
            return None;
        }
        let path = self.path(IMAGES).join(name);
        // Kein Verweis: Er könnte aus dem Ordner hinausführen.
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
            return None;
        }
        let e = self.0.photos.get().photos.get(name).cloned().unwrap_or_default();
        let open = PhotoExtra {
            focus: e.focus,
            fit: e.fit,
            rotate: e.rotate,
            taken_at: e.taken_at,
            title: e.title,
            caption: e.caption,
            ..PhotoExtra::default()
        };
        (!e.hidden).then_some((path, open))
    }

    /// Ob ein Foto des anderen Rahmens hier schon liegt, nach Name und Größe.
    pub fn photo_here(&self, name: &str, size: u64) -> bool {
        valid_photo_name(name) && std::fs::metadata(self.path(IMAGES).join(name)).is_ok_and(|m| summed(name) || m.len() == size)
    }

    /// Holt genau dieses Foto aus dem Papierkorb, ohne es noch einmal zu laden.
    pub fn restore_same(&self, name: &str) -> Result<bool, StoreError> {
        if !valid_photo_name(name) || !summed(name) || !self.path(TRASH).join(name).is_file() {
            return Ok(false);
        }
        self.untrash(name).map(|()| true)
    }

    /// Größen aller Fotos, um gleichen Inhalt unter anderem Namen zu finden.
    pub fn photo_sizes(&self) -> BTreeMap<u64, Vec<PathBuf>> {
        let mut out: BTreeMap<u64, Vec<PathBuf>> = BTreeMap::new();
        for n in file_names(&self.path(IMAGES), &KINDS) {
            let path = self.path(IMAGES).join(n);
            if let Ok(m) = std::fs::metadata(&path) {
                out.entry(m.len()).or_default().push(path);
            }
        }
        out
    }

    /// Unter welchem Namen ein fremdes Foto hier abgelegt wird. Ein altes Foto
    /// ohne Prüfsumme im Namen kann wie ein ganz anderes von hier heißen.
    pub fn name_for(&self, name: &str, sha256: &str) -> String {
        let taken = self.path(IMAGES).join(name).exists() || self.path(TRASH).join(name).exists();
        match name.rsplit_once('.') {
            Some((stem, ext)) if taken && !summed(name) => {
                let cut = stem.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|i| *i <= MAX_SHELF_NAME - 20).last().unwrap_or(0);
                format!("{}-{}.{ext}", &stem[..cut], sha256.get(..8).unwrap_or("00000000"))
            }
            _ => name.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_photo_names_are_accepted() {
        for n in ["see-0a1b2c3d.jpg", "Am See.PNG", "a.jpeg"] {
            assert!(valid_photo_name(n), "{n}");
        }
        for n in ["", ".jpg", "..", "../see.jpg", "a/b.jpg", "a\\b.jpg", "/etc/passwd", "see.svg", "see", "a\n.jpg", ".x.jpg"] {
            assert!(!valid_photo_name(n), "{n}");
        }
        assert!(!valid_photo_name(&format!("{}.jpg", "a".repeat(300))));
        assert!(summed("see-0a1b2c3d.jpg") && !summed("IMG_1234.jpg") && !summed("see-0A1B2C3D.jpg"));
    }
}
