//! `uploaded_images/`, `fonts/`, `trash/`, `media_meta.json`, `photos.json`.
//!
//! Die Dateien selbst sind maßgeblich: Ein Bild ohne Eintrag wird trotzdem
//! gelistet, ein Eintrag ohne Bild nicht. So bleibt nach einem Stromausfall
//! zwischen zwei Dateien nichts unauffindbar.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{MutexGuard, PoisonError};

use jiff::Timestamp;

use serde::{Deserialize, Serialize};

use super::versions::image_names;
use super::{fs, random_hex6, safe_name, Store, StoreError};
use crate::decode::{decode_image, image_size, thumbnail, ImageError};
use crate::intake::{intake, Intake};
use crate::design::Props;
use crate::frame::Fnv;
use crate::media::{FontMeta, ImageMeta, MediaMeta};
use crate::photos::{PhotoBook, PhotoExtra, Trashed};

pub(super) const IMAGES: &str = "uploaded_images";
pub(super) const THUMBS: &str = "uploaded_images/thumbs";
pub(super) const TRASH: &str = "trash";
pub(super) const TRASH_THUMBS: &str = "trash/thumbs";
pub(super) const FONTS: &str = "fonts";
/// So viel Platz bleibt für alles andere, wenn ein Bild dazukommt.
const KEEP_FREE: u64 = 50 << 20;

pub(super) const MAX_IMAGE: usize = 10 << 20;
const MAX_FONT: usize = 5 << 20;
pub(super) const THUMB: u32 = 300;

impl From<ImageError> for StoreError {
    fn from(e: ImageError) -> Self {
        match e {
            ImageError::TooLarge => StoreError::TooLarge,
            ImageError::Unknown | ImageError::Broken => StoreError::BadImage,
        }
    }
}

/// Ein neu aufgenommenes Bild.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub meta: ImageMeta,
    /// Im Mittel sehr dunkel.
    pub dark: bool,
    /// Dasselbe Bild liegt schon unter diesem Namen da.
    pub duplicate_of: Option<String>,
}

/// Wer ein Foto noch braucht.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PhotoUses {
    /// Namen der Seiten, die es jetzt zeigen.
    pub pages: BTreeSet<String>,
    /// Namen der Seiten, von denen frühere Fassungen es zeigen.
    pub version_pages: BTreeSet<String>,
    /// Anzahl dieser Fassungen.
    pub versions: usize,
    /// Im jetzigen oder einem früheren Plan.
    pub plan: bool,
}

/// Datei eines laufenden Uploads.
pub struct TempUpload {
    pub path: PathBuf,
    pub file: std::fs::File,
}

impl Drop for TempUpload {
    fn drop(&mut self) {
        // Nach `add_image_file` ist sie schon umbenannt.
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Store {
    /// Alle Bilder, nach Name sortiert.
    pub fn images(&self) -> Vec<ImageMeta> {
        let mut known = self.0.media.get().images;
        file_names(&self.path(IMAGES), &["png", "jpg", "jpeg"])
            .into_iter()
            .map(|name| match known.iter().position(|m| m.filename == name) {
                Some(i) => known.swap_remove(i),
                None => self.describe(&name),
            })
            .collect()
    }

    /// Nimmt ein Bild auf: verkleinert, richtig herum, ohne Standort, sparsam
    /// gepackt (siehe `intake.rs`). Das Aufnahmedatum wandert in die Angaben.
    /// Der Name bekommt 8 Zeichen aus dem Inhalt angehängt: Vom iPhone heißen
    /// alle Bilder `image.jpg`, und zwei Rahmen dürfen nie denselben Namen für
    /// verschiedene Bilder vergeben.
    pub fn add_image(
        &self,
        name: &str,
        bytes: &[u8],
        now: Timestamp,
    ) -> Result<ImageMeta, StoreError> {
        Ok(self.store_image(name, bytes.to_vec(), now)?.meta)
    }

    /// Leere Datei zum Hineinschreiben eines Uploads; danach
    /// [`Store::add_image_file`]. Wird mit dem Rückgabewert gelöscht.
    pub fn temp_upload(&self) -> Result<TempUpload, StoreError> {
        // `.…​.tmp`: Reste nach einem Absturz räumt `Store::open` weg.
        let path = self.path("cache").join(format!(".upload-{}.tmp", random_hex6()?));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(TempUpload { path, file })
    }

    /// Wie [`Store::add_image`], liest das Bild aus einer Datei.
    pub fn add_image_file(
        &self,
        name: &str,
        path: &Path,
        now: Timestamp,
    ) -> Result<Added, StoreError> {
        if std::fs::metadata(path)?.len() > MAX_IMAGE as u64 {
            return Err(StoreError::TooLarge);
        }
        self.store_image(name, std::fs::read(path)?, now)
    }

    fn store_image(&self, name: &str, bytes: Vec<u8>, now: Timestamp) -> Result<Added, StoreError> {
        if bytes.len() > MAX_IMAGE {
            return Err(StoreError::TooLarge);
        }
        // Vor dem Dekodieren, das auf kleinen Geräten Sekunden dauert.
        if fs::space(&self.0.dir)?.0 < KEEP_FREE {
            return Err(StoreError::Full);
        }
        let Intake { bytes, mime, width, height, thumb, taken, dark } = intake(bytes)?;
        let ext = if mime == "image/png" { "png" } else { "jpg" };

        self.before_write()?;
        let _guard = self.lock_files();
        let duplicate_of = self.same_image(&bytes);
        let mut hash = Fnv::new();
        hash.write(&bytes);
        let stem = format!("{}-{:08x}", clean_stem(name, "bild"), hash.0 as u32);
        let filename = free_name(&stem, ext, |n| {
            self.path(IMAGES).join(n).exists() || self.path(TRASH).join(n).exists()
        });
        fs::write_new(&self.path(IMAGES).join(&filename), &bytes, fs::PUBLIC)?;
        fs::write_new(&self.path(THUMBS).join(&filename), &thumb, fs::PUBLIC)?;
        let meta = ImageMeta {
            filename,
            original_name: name.into(),
            uploaded_at: now,
            size: bytes.len() as u64,
            width,
            height,
            mime_type: mime.into(),
            has_thumb: true,
            extra: Props::new(),
        };
        self.edit_media(|m| put_image(m, meta.clone()))?;
        if let Some(at) = taken.and_then(|t| t.at(&self.prefs().timezone)) {
            self.edit_book(|b| {
                b.photos.entry(meta.filename.clone()).or_default().taken_at = Some(at);
            })?;
        }
        self.count("photo_added", 1);
        Ok(Added { meta, dark, duplicate_of })
    }

    /// Übernimmt ein Foto von einem anderen Rahmen, geprüft und verkleinert wie ein
    /// Upload. Es behält seinen Namen, daran ist es später wiederzuerkennen; ein
    /// vorhandenes Foto wird nie überschrieben. `false`: war schon hier. Liegt es
    /// im Papierkorb, kommt es zurück.
    pub fn take_photo(&self, name: &str, path: &Path, from: &PhotoExtra, now: Timestamp) -> Result<bool, StoreError> {
        let ext = extension(safe_name(name)?);
        if !["png", "jpg", "jpeg"].contains(&ext.as_str()) || super::is_bundled(name) {
            return Err(StoreError::BadName);
        }
        if self.path(IMAGES).join(name).exists() {
            return Ok(false);
        }
        if self.path(TRASH).join(name).exists() {
            return self.untrash(name).map(|()| true);
        }
        if std::fs::metadata(path)?.len() > MAX_IMAGE as u64 {
            return Err(StoreError::TooLarge);
        }
        if fs::space(&self.0.dir)?.0 < KEEP_FREE {
            return Err(StoreError::Full);
        }
        let Intake { bytes, mime, width, height, thumb, .. } = intake(std::fs::read(path)?)?;
        let short = |s: &str| s.chars().filter(|c| !c.is_control() || *c == '\n').take(200).collect::<String>();
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        // Nur bekannte Angaben mit gültigen Werten; ausgeblendet kommt nichts herüber.
        let extra = PhotoExtra {
            focus: from.focus.filter(|f| unit(f.x) && unit(f.y)),
            fit: from.fit,
            rotate: if [90, 180, 270].contains(&from.rotate) { from.rotate } else { 0 },
            taken_at: from.taken_at,
            title: short(&from.title),
            caption: short(&from.caption),
            ..PhotoExtra::default()
        };

        self.before_write()?;
        let _guard = self.lock_files();
        let to = self.path(IMAGES).join(name);
        if to.exists() || self.path(TRASH).join(name).exists() {
            return Ok(false);
        }
        fs::write_new(&to, &bytes, fs::PUBLIC)?;
        fs::write_new(&self.path(THUMBS).join(name), &thumb, fs::PUBLIC)?;
        let meta = ImageMeta {
            filename: name.into(),
            original_name: name.into(),
            uploaded_at: now,
            size: bytes.len() as u64,
            width,
            height,
            mime_type: mime.into(),
            has_thumb: true,
            extra: Props::new(),
        };
        self.edit_media(|m| put_image(m, meta))?;
        if extra != PhotoExtra::default() {
            self.edit_book(|b| {
                b.photos.insert(name.into(), extra);
            })?;
        }
        Ok(true)
    }

    /// Ein vorhandenes Bild mit genau diesem Inhalt.
    fn same_image(&self, bytes: &[u8]) -> Option<String> {
        file_names(&self.path(IMAGES), &["png", "jpg", "jpeg"]).into_iter().find(|n| {
            let path = self.path(IMAGES).join(n);
            std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64)
                && std::fs::read(&path).is_ok_and(|old| old == bytes)
        })
    }

    /// Ersetzt den Inhalt eines Bilds durch einen sparsameren. Der Name bleibt,
    /// weil Seiten, Plan und Fassungen darauf verweisen; was darin steckt, sagen
    /// die ersten Bytes, nicht die Endung. [`StoreError::Conflict`], wenn sich
    /// die Datei seit `old` geändert hat.
    pub fn swap_image(&self, name: &str, old: &[u8], new: &Intake) -> Result<(), StoreError> {
        self.before_write()?;
        let _guard = self.lock_files();
        let path = self.image_path(name)?;
        if std::fs::read(&path)? != old {
            return Err(StoreError::Conflict);
        }
        let known = self.0.media.get().images.into_iter().find(|m| m.filename == name);
        let mut meta = known.unwrap_or_else(|| self.describe(name));
        // Vorher: Danach steht das Datum nirgends mehr.
        if let Some(at) = new.taken.and_then(|t| t.at(&self.prefs().timezone)) {
            self.edit_book(|b| {
                b.photos.entry(name.into()).or_default().taken_at.get_or_insert(at);
            })?;
        }
        fs::write_new(&path, &new.bytes, fs::PUBLIC)?;
        meta.size = new.bytes.len() as u64;
        meta.mime_type = new.mime.into();
        (meta.width, meta.height) = (new.width, new.height);
        self.edit_media(|m| put_image(m, meta))
    }

    /// Pfad eines vorhandenen Bilds, nicht aus dem Papierkorb.
    pub fn image_path(&self, name: &str) -> Result<PathBuf, StoreError> {
        existing(self.path(IMAGES).join(safe_name(name)?))
    }

    /// Vorschaubild, auch von Bildern im Papierkorb.
    pub fn thumb_path(&self, name: &str) -> Result<PathBuf, StoreError> {
        let name = safe_name(name)?;
        existing(self.path(THUMBS).join(name))
            .or_else(|_| existing(self.path(TRASH_THUMBS).join(name)))
    }

    /// Wie [`Store::thumb_path`], rechnet ein fehlendes Vorschaubild aber
    /// nach: Fotos können von Hand, aus einer Sicherung oder vom anderen Rahmen
    /// in den Ordner gekommen sein. Ein unlesbares Bild wird je Programmlauf nur
    /// einmal versucht und ergibt [`StoreError::BadImage`].
    pub fn make_thumb(&self, name: &str) -> Result<PathBuf, StoreError> {
        match self.thumb_path(name) {
            Err(StoreError::NotFound) => {}
            other => return other,
        }
        let places = [(IMAGES, THUMBS), (TRASH, TRASH_THUMBS)];
        let source = || places.into_iter().find(|(d, _)| self.path(d).join(name).is_file());
        let (dir, _) = source().ok_or(StoreError::NotFound)?;
        let path = self.path(dir).join(name);
        let key = (name.to_string(), fs::modified(&path));
        let failed = || self.0.no_thumb.lock().unwrap_or_else(PoisonError::into_inner);
        if failed().contains(&key) {
            return Err(StoreError::BadImage);
        }
        let image = match decode_image(&std::fs::read(&path)?) {
            Ok(i) => i,
            Err(e) => {
                log::warn!("Ein Foto ließ sich nicht lesen: {e}");
                failed().insert(key);
                return Err(StoreError::BadImage);
            }
        };
        let png = thumbnail(&image, THUMB);
        drop(image);
        // Es kann inzwischen in den Papierkorb gewandert sein.
        let _guard = self.lock_files();
        let (_, thumbs) = source().ok_or(StoreError::NotFound)?;
        let to = self.path(thumbs).join(name);
        fs::write_new(&to, &png, fs::PUBLIC)?;
        Ok(to)
    }

    // --- Zusatzangaben, Alben, Papierkorb ---

    /// Der Papierkorb darin entspricht immer dem Ordner `trash/`.
    pub fn photos(&self) -> PhotoBook {
        let mut book = self.0.photos.get();
        let files = file_names(&self.path(TRASH), &["png", "jpg", "jpeg"]);
        book.trash.retain(|t| files.contains(&t.name));
        for name in files {
            if !book.trash.iter().any(|t| t.name == name) {
                book.trash.push(Trashed {
                    deleted_at: fs::modified(&self.path(TRASH).join(&name)),
                    name,
                    extra: PhotoExtra::default(),
                    albums: Vec::new(),
                });
            }
        }
        book
    }

    /// Ändert Zusatzangaben und Alben. Änderungen an `trash` verfallen, dafür
    /// gibt es [`Store::trash_image`] und [`Store::untrash`].
    pub fn edit_photos(&self, f: impl FnOnce(&mut PhotoBook)) -> Result<PhotoBook, StoreError> {
        let Ok(book) = self.try_edit_photos(|b| {
            f(b);
            Ok::<(), std::convert::Infallible>(())
        })?;
        Ok(book)
    }

    /// Lehnt `f` ab, bleibt alles, wie es ist.
    pub fn try_edit_photos<E>(&self, f: impl FnOnce(&mut PhotoBook) -> Result<(), E>) -> Result<Result<PhotoBook, E>, StoreError> {
        super::refusable(|no| {
            self.edit(&self.0.photos, |b| {
                let old = b.clone();
                f(b).map_err(|e| no.put(e))?;
                b.trash = old.trash;
                unique(b);
                self.keep_extras(&old.photos, &b.photos)
            })?;
            Ok(self.photos())
        })
    }

    /// Verschiebt ein Bild in den Papierkorb und merkt sich seine Alben.
    /// Dort bleibt es, bis es jemand von Hand löscht.
    pub fn trash_image(&self, name: &str, now: Timestamp) -> Result<(), StoreError> {
        self.before_write()?;
        let _guard = self.lock_files();
        let from = self.image_path(name)?;
        let to = self.path(TRASH).join(name);
        let meta = self
            .0
            .media
            .get()
            .images
            .into_iter()
            .find(|m| m.filename == name);
        let meta = meta.unwrap_or_else(|| self.describe(name));
        // Angaben zuerst: Ohne sie ginge beim Zurückholen das Datum verloren.
        fs::write_json(&meta_path(&to), &meta, fs::PUBLIC)?;
        fs::rename(&from, &to)?;
        fs::sync_dir(&to);
        fs::sync_dir(&from);
        move_if_there(
            &self.path(THUMBS).join(name),
            &self.path(TRASH_THUMBS).join(name),
        );

        self.edit_book(|b| {
            let mut albums = Vec::new();
            for a in &mut b.albums {
                let before = a.photos.len();
                a.photos.retain(|p| p != name);
                if a.photos.len() != before {
                    albums.push(a.id.clone());
                }
            }
            let extra = b.photos.remove(name).unwrap_or_default();
            b.trash.retain(|t| t.name != name);
            b.trash.push(Trashed {
                name: name.into(),
                deleted_at: now,
                extra,
                albums,
            });
        })?;
        self.edit_media(|m| m.images.retain(|i| i.filename != name))
    }

    /// Holt ein Bild samt Angaben zurück, in alle Alben, die es noch gibt.
    pub fn untrash(&self, name: &str) -> Result<(), StoreError> {
        self.before_write()?;
        let _guard = self.lock_files();
        let from = existing(self.path(TRASH).join(safe_name(name)?))?;
        let to = self.path(IMAGES).join(name);
        if to.exists() {
            return Err(StoreError::Conflict);
        }
        let item = self.photos().trash.into_iter().find(|t| t.name == name);
        fs::rename(&from, &to)?;
        fs::sync_dir(&to);
        fs::sync_dir(&from);
        move_if_there(
            &self.path(TRASH_THUMBS).join(name),
            &self.path(THUMBS).join(name),
        );

        let meta = std::fs::read(meta_path(&from))
            .ok()
            .and_then(|b| serde_json::from_slice::<ImageMeta>(&b).ok())
            .unwrap_or_else(|| self.describe(name));
        self.edit_media(|m| put_image(m, meta))?;
        self.edit_book(|b| {
            b.trash.retain(|t| t.name != name);
            let Some(item) = item else { return };
            if item.extra != PhotoExtra::default() {
                b.photos.insert(name.into(), item.extra);
            }
            for a in b.albums.iter_mut().filter(|a| item.albums.contains(&a.id)) {
                a.photos.push(name.into());
            }
        })?;
        remove_if_there(&meta_path(&from));
        Ok(())
    }

    /// Löscht alles im Papierkorb endgültig. Was dann fehlt, sagt vorher
    /// [`Store::photo_uses`].
    pub fn empty_trash(&self) -> Result<(), StoreError> {
        self.before_write()?;
        let _guard = self.lock_files();
        self.erase(|_| true)
    }

    /// Löscht diese Fotos aus dem Papierkorb endgültig; andere übergeht es.
    pub fn erase_photos(&self, names: &[String]) -> Result<(), StoreError> {
        self.before_write()?;
        let _guard = self.lock_files();
        self.erase(|t| names.contains(&t.name))
    }

    pub fn trash_size(&self, name: &str) -> u64 {
        safe_name(name)
            .and_then(|n| Ok(std::fs::metadata(self.path(TRASH).join(n))?))
            .map_or(0, |m| m.len())
    }

    /// Wer diese Fotos noch braucht; ungenutzte fehlen.
    pub fn photo_uses(&self, names: &[String]) -> BTreeMap<String, PhotoUses> {
        let mut out: BTreeMap<String, PhotoUses> = BTreeMap::new();
        let mut mark = |found: &BTreeSet<String>, f: &dyn Fn(&mut PhotoUses)| {
            for n in names.iter().filter(|n| found.contains(*n)) {
                f(out.entry(n.clone()).or_default());
            }
        };
        let used = |v: serde_json::Result<serde_json::Value>| {
            let mut found = BTreeSet::new();
            image_names(&v.unwrap_or_default(), &mut found);
            found
        };
        let live: BTreeMap<String, String> = self
            .0
            .designs
            .all()
            .into_values()
            .map(|i| {
                mark(&used(serde_json::to_value(&*i.design)), &|u| {
                    u.pages.insert(i.design.name.clone());
                });
                (i.design.id.clone(), i.design.name.clone())
            })
            .collect();
        for id in self.kept_ids() {
            let Ok(versions) = self.design_versions(&id) else { continue };
            versions.each(|h| {
                let old = h.d.rsplit_once(" - ").map_or(h.d.as_str(), |(name, _)| name);
                let name = live.get(&id).map_or(old, String::as_str);
                mark(&h.i, &|u| {
                    u.versions += 1;
                    u.version_pages.insert(name.into());
                });
            });
        }
        mark(&used(serde_json::to_value(self.0.plan.get())), &|u| u.plan = true);
        self.own_versions("plan").each(|h| mark(&h.i, &|u| u.plan = true));
        out
    }

    // --- Schriften ---

    /// Nach Name sortiert.
    pub fn fonts(&self) -> Vec<FontMeta> {
        let mut known = self.0.media.get().fonts;
        file_names(&self.path(FONTS), &["ttf", "otf"])
            .into_iter()
            .map(|name| match known.iter().position(|m| m.filename == name) {
                Some(i) => known.swap_remove(i),
                None => {
                    let path = self.path(FONTS).join(&name);
                    FontMeta {
                        original_name: name.clone(),
                        uploaded_at: fs::modified(&path),
                        size: std::fs::metadata(&path).map_or(0, |m| m.len()),
                        filename: name,
                        extra: Props::new(),
                    }
                }
            })
            .collect()
    }

    /// Nimmt TrueType und OpenType; ob die Schrift brauchbar ist, zeigt erst
    /// der Renderer.
    pub fn add_font(
        &self,
        name: &str,
        bytes: &[u8],
        now: Timestamp,
    ) -> Result<FontMeta, StoreError> {
        let ext = extension(name);
        let known_magic = [&b"\0\x01\0\0"[..], b"OTTO", b"true"];
        if !["ttf", "otf"].contains(&ext.as_str())
            || !known_magic.iter().any(|m| bytes.starts_with(m))
        {
            return Err(StoreError::BadImage);
        }
        if bytes.len() > MAX_FONT {
            return Err(StoreError::TooLarge);
        }
        self.before_write()?;
        let _guard = self.lock_files();
        let filename = free_name(&clean_stem(name, "schrift"), &ext, |n| {
            self.path(FONTS).join(n).exists()
        });
        fs::write_atomic(&self.path(FONTS).join(&filename), bytes, fs::PUBLIC)?;
        let meta = FontMeta {
            filename,
            original_name: name.into(),
            uploaded_at: now,
            size: bytes.len() as u64,
            extra: Props::new(),
        };
        self.edit_media(|m| {
            m.fonts.retain(|f| f.filename != meta.filename);
            m.fonts.push(meta.clone());
        })?;
        Ok(meta)
    }

    pub fn delete_font(&self, name: &str) -> Result<(), StoreError> {
        self.before_write()?;
        let _guard = self.lock_files();
        let path = self.font_path(name)?;
        std::fs::remove_file(&path)?;
        fs::sync_dir(&path);
        self.edit_media(|m| m.fonts.retain(|f| f.filename != name))
    }

    pub fn font_path(&self, name: &str) -> Result<PathBuf, StoreError> {
        existing(self.path(FONTS).join(safe_name(name)?))
    }

    // --- intern ---

    pub(super) fn lock_files(&self) -> MutexGuard<'_, ()> {
        self.0.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn edit_media(&self, f: impl FnOnce(&mut MediaMeta)) -> Result<(), StoreError> {
        self.edit(&self.0.media, |m| {
            f(m);
            Ok(())
        })
        .map(drop)
    }

    pub(super) fn edit_book(&self, f: impl FnOnce(&mut PhotoBook)) -> Result<(), StoreError> {
        self.edit(&self.0.photos, |b| {
            f(b);
            unique(b);
            Ok(())
        })
        .map(drop)
    }

    fn erase(&self, which: impl Fn(&Trashed) -> bool) -> Result<(), StoreError> {
        let gone: Vec<String> = self
            .photos()
            .trash
            .into_iter()
            .filter(|t| which(t))
            .map(|t| t.name)
            .collect();
        if gone.is_empty() {
            return Ok(());
        }
        for name in &gone {
            let path = self.path(TRASH).join(name);
            remove_if_there(&path);
            remove_if_there(&meta_path(&path));
            remove_if_there(&self.path(TRASH_THUMBS).join(name));
            // Endgültig heißt auch: nicht im Stand vor dem letzten Einspielen.
            for dir in [IMAGES, THUMBS, TRASH, TRASH_THUMBS] {
                remove_if_there(&self.path("before-restore").join(dir).join(name));
            }
        }
        self.edit_book(|b| b.trash.retain(|t| !gone.contains(&t.name)))
    }

    /// Angaben zu einem Bild, das nicht in `media_meta.json` steht.
    pub(super) fn describe(&self, name: &str) -> ImageMeta {
        let path = self.path(IMAGES).join(name);
        let bytes = std::fs::read(&path).unwrap_or_default();
        let (width, height, mime) = image_size(&bytes).unwrap_or((0, 0, ""));
        ImageMeta {
            filename: name.into(),
            original_name: name.into(),
            uploaded_at: fs::modified(&path),
            size: bytes.len() as u64,
            width,
            height,
            mime_type: mime.into(),
            has_thumb: self.path(THUMBS).join(name).is_file(),
            extra: Props::new(),
        }
    }
}

/// Jedes Foto höchstens einmal je Album.
fn unique(b: &mut PhotoBook) {
    for a in &mut b.albums {
        let mut seen = HashSet::new();
        a.photos.retain(|p| seen.insert(p.clone()));
    }
}

pub(super) fn put_image(m: &mut MediaMeta, meta: ImageMeta) {
    m.images.retain(|i| i.filename != meta.filename);
    m.images.push(meta);
}

pub(super) fn meta_path(image: &Path) -> PathBuf {
    let mut p = image.as_os_str().to_owned();
    p.push(".meta.json");
    p.into()
}

fn existing(path: PathBuf) -> Result<PathBuf, StoreError> {
    if path.is_file() {
        Ok(path)
    } else {
        Err(StoreError::NotFound)
    }
}

pub(super) fn move_if_there(from: &Path, to: &Path) {
    log_unless_missing(from, fs::rename(from, to));
}

pub(super) fn remove_if_there(path: &Path) {
    log_unless_missing(path, fs::remove(path));
}

fn log_unless_missing(path: &Path, result: io::Result<()>) {
    match result {
        Err(e) if e.kind() != io::ErrorKind::NotFound => log::warn!("{}: {e}", path.display()),
        _ => {}
    }
}

pub(super) fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

/// Dateien mit einer der Endungen und zulässigem Namen, sortiert.
pub(super) fn file_names(dir: &Path, extensions: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| safe_name(n).is_ok() && extensions.contains(&extension(n).as_str()))
        .collect();
    names.sort();
    names
}

fn free_name(stem: &str, ext: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                format!("{stem}.{ext}")
            } else {
                format!("{stem}-{n}.{ext}")
            }
        })
        .find(|n| !taken(n))
        .expect("die Suche endet beim ersten freien Namen")
}

/// Macht aus einem beliebigen Namen einen, den auch die Go-Version annimmt.
fn clean_stem(original: &str, fallback: &str) -> String {
    let base = original.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
    let mut out = String::new();
    for c in stem.chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'Ä' => out.push_str("Ae"),
            'Ö' => out.push_str("Oe"),
            'Ü' => out.push_str("Ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() || "-_() ".contains(c) => out.push(c),
            _ => out.push('_'),
        }
    }
    out.truncate(100);
    let out = out.trim();
    if out.is_empty() {
        fallback.into()
    } else {
        out.to_string()
    }
}
