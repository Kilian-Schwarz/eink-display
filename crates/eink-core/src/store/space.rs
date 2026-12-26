//! Platz auf der Karte: Aufteilung und was bei Knappheit geschieht.
//!
//! Von selbst verschwindet nur, was jederzeit neu entsteht. Fotos und
//! Fassungen löscht allein der Nutzer.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::photos::{IMAGES, TRASH};
use super::versions::VERSIONS;
use super::{fs, Store, StoreError};

const LOW: u64 = 500 << 20;
const TIGHT: u64 = 200 << 20;
const FULL: u64 = 50 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageLevel {
    Ok,
    /// Unter 500 MB: Hinweis.
    Low,
    /// Unter 200 MB: Der Zwischenspeicher wird geleert.
    Tight,
    /// Unter 50 MB: keine neuen Fotos, Einstellungen und Seiten gehen weiter.
    Full,
}

impl StorageLevel {
    pub fn of(free: u64) -> Self {
        match free {
            f if f < FULL => StorageLevel::Full,
            f if f < TIGHT => StorageLevel::Tight,
            f if f < LOW => StorageLevel::Low,
            _ => StorageLevel::Ok,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    pub files: u64,
    pub bytes: u64,
}

/// Belegung in Byte. `total` umfasst die ganze Karte samt Betriebssystem.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Storage {
    pub free: u64,
    pub total: u64,
    pub level: StorageLevel,
    pub photos: Share,
    pub trash: Share,
    pub versions: Share,
    pub cache: Share,
    /// Stände vor Einspielen, Koppeln und Update.
    pub safety: Share,
    pub other: Share,
}

fn measure(path: &Path, out: &mut Share) {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if meta.is_dir() {
        for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
            measure(&e.path(), out);
        }
    } else if meta.is_file() {
        out.files += 1;
        out.bytes += meta.len();
    }
}

impl Store {
    pub fn storage(&self) -> Result<Storage, StoreError> {
        let (free, total) = fs::space(&self.0.dir)?;
        let of = |paths: &[&str]| {
            let mut s = Share::default();
            paths.iter().for_each(|p| measure(&self.path(p), &mut s));
            s
        };
        let safety = ["before-restore", "before-sync.tar", "before-update", "after-update", "before-rust"];
        let mut all = Share::default();
        measure(&self.0.dir, &mut all);
        let mut s = Storage {
            free,
            total,
            level: StorageLevel::of(free),
            photos: of(&[IMAGES]),
            trash: of(&[TRASH]),
            versions: of(&["designs/history", VERSIONS]),
            cache: of(&["cache"]),
            safety: of(&safety),
            other: Share::default(),
        };
        for part in [s.photos, s.trash, s.versions, s.cache, s.safety] {
            all.files = all.files.saturating_sub(part.files);
            all.bytes = all.bytes.saturating_sub(part.bytes);
        }
        s.other = all;
        Ok(s)
    }

    /// Entfernt gerechnete Bilder. Abgerufene Kalender und Wetterdaten bleiben,
    /// sie wären ohne Internet nicht zu ersetzen.
    pub fn clear_cache(&self) -> io::Result<()> {
        fn clear(dir: &Path) -> io::Result<()> {
            for e in std::fs::read_dir(dir)?.flatten() {
                if e.file_type()?.is_dir() {
                    clear(&e.path())?;
                } else {
                    std::fs::remove_file(e.path())?;
                }
            }
            Ok(())
        }
        for sub in ["cache/photos", "cache/pages"] {
            match clear(&self.path(sub)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// Löscht den Stand vor dem letzten Einspielen einer Sicherung.
    pub fn drop_before_restore(&self) -> io::Result<()> {
        match std::fs::remove_dir_all(self.path("before-restore")) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Beim Start und ein paar Mal am Tag: Reserve anlegen, bei Knappheit
    /// Platz schaffen.
    pub fn tend_storage(&self) -> Result<StorageLevel, StoreError> {
        let level = StorageLevel::of(fs::space(&self.0.dir)?.0);
        if level >= StorageLevel::Tight {
            self.clear_cache()?;
            self.count("storage_low", 1);
        }
        if level < StorageLevel::Full {
            fs::keep_reserve(&self.0.dir)?;
        }
        Ok(level)
    }
}
