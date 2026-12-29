//! Schreiben, das einen Stromausfall übersteht.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::StoreError;

/// Liegt in `data/` und macht Platz, wenn die Karte voll ist: Einstellungen,
/// Seiten und Plan lassen sich dann trotzdem noch speichern.
pub const RESERVE: &str = ".reserve";
const RESERVE_BYTES: u64 = 4 << 20;

pub const PUBLIC: u32 = 0o644;
pub const SECRET: u32 = 0o600;

fn tmp_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.tmp"))
}

/// Schreibt daneben, sichert auf die Karte und benennt um: Wer liest, sieht
/// immer den alten oder den neuen Stand. Gleicher Inhalt wird nicht
/// geschrieben, das schont die Karte. Aufrufer halten die Schreibsperre.
/// Auf voller Karte wird einmal die Reserve freigegeben.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    if same_content(path, bytes) {
        return Ok(());
    }
    match write_new(path, bytes, mode) {
        Err(e) if is_full(&e) && free_reserve(path) => write_new(path, bytes, mode),
        other => other,
    }
}

/// Wie [`write_atomic`], lässt die Reserve aber in Ruhe. Für Fotos.
pub fn write_new(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let tmp = tmp_path(path);
    let result = (|| {
        step(Step::Write)?;
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(&tmp)?;
        f.set_permissions(fs::Permissions::from_mode(mode))?;
        if let Err(e) = step(Step::Write) {
            // So sieht es auf der Karte aus, wenn mittendrin Schluss ist.
            let _ = f.write_all(&bytes[..bytes.len() / 2]);
            return Err(e);
        }
        f.write_all(bytes)?;
        step(Step::Write)?;
        f.sync_all()?;
        rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = remove(&tmp);
        return result;
    }
    sync_dir(path);
    Ok(())
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    step(Step::Other)?;
    fs::rename(from, to)
}

pub fn remove(path: &Path) -> io::Result<()> {
    step(Step::Other)?;
    fs::remove_file(path)
}

pub fn is_full(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
}

fn free_reserve(path: &Path) -> bool {
    let gone = path.ancestors().skip(1).take(6).any(|d| remove(&d.join(RESERVE)).is_ok());
    if gone {
        log::warn!("Speicherkarte voll, Reserve freigegeben");
        #[cfg(feature = "testing")]
        fault::freed();
    }
    gone
}

/// Legt die Reserve an, sobald wieder genug Platz ist.
pub fn keep_reserve(dir: &Path) -> io::Result<()> {
    let path = dir.join(RESERVE);
    if fs::metadata(&path).is_ok_and(|m| m.len() == RESERVE_BYTES) {
        return Ok(());
    }
    write_new(&path, &vec![0; RESERVE_BYTES as usize], SECRET)
}

/// Freier Platz für den Dienst und Größe des Dateisystems, in Byte.
pub fn space(dir: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
    // SAFETY: statvfs besteht nur aus Zahlen und wird vom Aufruf gefüllt.
    #[allow(clippy::unnecessary_cast)]
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut s) != 0 {
            return Err(io::Error::last_os_error());
        }
        let block = s.f_frsize as u64;
        Ok((block.saturating_mul(s.f_bavail as u64), block.saturating_mul(s.f_blocks as u64)))
    }
}

enum Step {
    Write,
    Other,
}

/// Fehlerstelle für Tests; im fertigen Programm leer.
#[cfg(not(feature = "testing"))]
fn step(_: Step) -> io::Result<()> {
    Ok(())
}

#[cfg(feature = "testing")]
fn step(s: Step) -> io::Result<()> {
    fault::step(matches!(s, Step::Write))
}

/// Stromausfall und volle Karte an einer bestimmten Stelle, je Faden.
#[cfg(feature = "testing")]
pub mod fault {
    use std::cell::Cell;
    use std::io;

    #[derive(Clone, Copy, PartialEq)]
    pub enum Fault {
        /// Ab hier passiert nichts mehr auf der Karte.
        PowerCut,
        /// Schreiben scheitert, bis jemand die Reserve freigibt.
        Full,
    }

    thread_local! {
        static ARMED: Cell<Option<(u32, Fault)>> = const { Cell::new(None) };
        static HIT: Cell<bool> = const { Cell::new(false) };
    }

    /// Scheitert nach `after` weiteren Schritten.
    pub fn arm(after: u32, fault: Fault) {
        ARMED.set(Some((after, fault)));
        HIT.set(false);
    }

    /// `true`, wenn die Stelle erreicht wurde.
    pub fn disarm() -> bool {
        ARMED.set(None);
        HIT.take()
    }

    pub(super) fn freed() {
        if let Some((_, Fault::Full)) = ARMED.get() {
            ARMED.set(None);
        }
    }

    pub(super) fn step(write: bool) -> io::Result<()> {
        let Some((left, fault)) = ARMED.get() else { return Ok(()) };
        if fault == Fault::Full && !write {
            return Ok(());
        }
        if left > 0 {
            ARMED.set(Some((left - 1, fault)));
            return Ok(());
        }
        HIT.set(true);
        Err(match fault {
            Fault::PowerCut => io::Error::other("Strom weg"),
            Fault::Full => io::ErrorKind::StorageFull.into(),
        })
    }
}

fn same_content(path: &Path, bytes: &[u8]) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    if f.metadata().map_or(true, |m| m.len() != bytes.len() as u64) {
        return false;
    }
    let mut old = Vec::with_capacity(bytes.len());
    f.read_to_end(&mut old).is_ok() && old == bytes
}

/// Macht Umbenennen und Löschen in diesem Ordner dauerhaft.
pub fn sync_dir(path: &Path) {
    if let Some(dir) = path.parent() {
        if let Err(e) = File::open(dir).and_then(|d| d.sync_all()) {
            log::warn!("Ordner {} nicht gesichert: {e}", dir.display());
        }
    }
}

/// Entfernt Reste abgebrochener Schreibvorgänge.
pub fn clean_tmp(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') && name.ends_with(".tmp") {
            let _ = fs::remove_file(e.path());
        }
    }
}

pub fn write_json<T: Serialize>(path: &Path, value: &T, mode: u32) -> Result<(), StoreError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| StoreError::Io(e.to_string()))?;
    Ok(write_atomic(path, &bytes, mode)?)
}

/// Legt eine unlesbare Datei als `<name>.kaputt-<zeit>` zur Seite.
pub fn set_aside(path: &Path) -> io::Result<()> {
    let mut to = path.as_os_str().to_owned();
    let stamp = jiff::Timestamp::now().strftime("%Y-%m-%dT%H-%M-%S");
    to.push(format!(".kaputt-{stamp}"));
    fs::rename(path, to)?;
    sync_dir(path);
    Ok(())
}

/// Whether [`set_aside`] ever moved this file away, or it cannot be told.
pub fn was_set_aside(path: &Path) -> bool {
    let start = format!("{}.kaputt-", path.file_name().unwrap_or_default().to_string_lossy());
    let Some(Ok(mut dir)) = path.parent().map(fs::read_dir) else { return true };
    dir.any(|e| e.map_or(true, |e| e.file_name().to_string_lossy().starts_with(&start)))
}

pub fn modified(path: &Path) -> jiff::Timestamp {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| jiff::Timestamp::try_from(t).ok())
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
}
