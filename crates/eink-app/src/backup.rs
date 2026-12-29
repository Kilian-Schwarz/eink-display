//! Sicherung von `data/` als `.tar` und Einspielen.
//!
//! Gesichert wird nur, was in [`FILES`] und [`DIRS`] steht; Passwort, WLAN,
//! Home-Assistant-Zugang und `sync.json` sind nie dabei. Eingespielt wird in
//! zwei Schritten, weil der laufende `Store` seine Dateien im Speicher hält:
//! prüfen und nach `restore.new/` legen, neu starten, und vor dem Öffnen des
//! `Store` mit [`apply_pending_restore`] tauschen.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eink_core::ports::{DevicePort, NoPort, PortError, RestoreReport};
use eink_core::{say, Say, Design, MediaMeta, NetStatus, PhotoBook, Plan, Prefs, Settings};
use eink_device::service::Archive;
use eink_device::update::{free_bytes, tar, write_file};

const FILES: [&str; 6] = ["settings.json", "media_meta.json", "schedule.json", "photos.json", "pages.json", "eink.json"];
const DIRS: [&str; 6] = ["designs", "uploaded_images", "fonts", "trash", TEMPLATES, VERSIONS];
/// Gepackte Fassungen. Sicherungen von früher haben sie nicht; dann bleiben
/// die vorhandenen stehen, statt im Stand davor zu verschwinden.
const VERSIONS: &str = "versions";
/// Eigene Vorlagen, ebenso.
const TEMPLATES: &str = "templates";
/// Erster Eintrag jeder Sicherung.
const MANIFEST: &str = "sicherung.json";
const STAGING: &str = "restore.new";
const COMMIT: &str = "restore.commit";
const PLAN: &str = "restore.plan";
const KEPT: &str = "before-restore";

/// Steht in jeder Sicherung.
pub fn warning() -> Say {
    say!(de: "Enthält alle Fotos und Seiten. Auf Seiten mit WLAN-Code oder Kalender stehen auch das WLAN-Passwort und die Kalenderadresse. Gib diese Datei nicht weiter.", en: "Contains all photos and pages. Pages with a Wi-Fi code or a calendar also contain the Wi-Fi password and the calendar address. Don’t share this file.")
}

/// Was eine Sicherung nicht enthält, für die Oberfläche.
pub fn not_included() -> [Say; 6] {
    [
        say!(de: "Passwort des Rahmens", en: "The frame’s password"),
        say!(de: "WLAN-Zugang des Rahmens selbst", en: "The frame’s own Wi-Fi access"),
        say!(de: "Zugang zu Home Assistant", en: "Access to Home Assistant"),
        say!(de: "Kopplung mit anderen Rahmen", en: "Pairing with other frames"),
        say!(de: "Zugang von unterwegs", en: "Access away from home"),
        say!(de: "Verschleißzähler und erkanntes Display", en: "Wear counters and detected display"),
    ]
}

const MAX_JSON: u64 = 8 << 20;
const MAX_FILE: u64 = 32 << 20;
const MAX_ENTRIES: usize = 50_000;
/// So viel bleibt beim Einspielen auf der Karte frei.
pub const RESERVE: u64 = 64 << 20;

/// Welche Dateien zu einer Sicherung gehören.
fn belongs(name: &str) -> bool {
    if !tar::safe_path(name) {
        return false;
    }
    let parts: Vec<&str> = name.split('/').collect();
    match parts.as_slice() {
        [file] => FILES.contains(file),
        ["designs", file] => file.ends_with(".json"),
        ["designs", "history", _, file] => file.ends_with(".json"),
        ["uploaded_images" | "trash", file] => *file != "thumbs",
        ["uploaded_images" | "trash", "thumbs", _] => true,
        ["fonts", _] => true,
        ["templates", file] | ["templates", "trash", file] => file.ends_with(".json"),
        ["versions", "design", _, file] => file.ends_with(".pack"),
        ["versions", "plan" | "photos", file] => file.ends_with(".pack") || file.ends_with(".json"),
        _ => false,
    }
}

/// Alle zu sichernden Dateien, sortiert. Symlinks bleiben außen vor.
fn list(data: &Path) -> io::Result<Vec<String>> {
    fn walk(data: &Path, rel: &str, depth: usize, out: &mut Vec<String>) -> io::Result<()> {
        let entries = match fs::read_dir(data.join(rel)) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        for entry in entries {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else { continue };
            let path = format!("{rel}/{name}");
            let kind = entry.file_type()?;
            if kind.is_dir() && depth < 2 {
                walk(data, &path, depth + 1, out)?;
            } else if kind.is_file() && belongs(&path) {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut out: Vec<String> = FILES
        .iter()
        .filter(|f| fs::symlink_metadata(data.join(f)).is_ok_and(|m| m.is_file()))
        .map(|f| f.to_string())
        .collect();
    for dir in DIRS {
        walk(data, dir, 0, &mut out)?;
    }
    out.sort();
    Ok(out)
}

/// Die Sicherung als Strom: Im Speicher liegt immer nur ein Stück.
struct TarStream {
    data: PathBuf,
    files: std::vec::IntoIter<String>,
    /// Kopf, Auffüllung oder Schluss, noch nicht abgeholt.
    pending: io::Cursor<Vec<u8>>,
    file: Option<(File, u64, usize)>,
    done: bool,
}

impl Read for TarStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.pending.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            if let Some((file, left, pad)) = &mut self.file {
                if *left > 0 {
                    let want = buf.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
                    let n = file.read(&mut buf[..want])?;
                    if n == 0 {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    *left -= n as u64;
                    return Ok(n);
                }
                self.pending = io::Cursor::new(vec![0; *pad]);
                self.file = None;
                continue;
            }
            if let Some(name) = self.files.next() {
                // Geschrieben wird nur durch Umbenennen: Die geöffnete Datei
                // behält ihre Länge. Inzwischen Gelöschtes fehlt einfach.
                let open = OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW)
                    .open(self.data.join(&name));
                let file = match open {
                    Ok(f) => f,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(e),
                };
                let size = file.metadata()?.len();
                self.pending = io::Cursor::new(tar::header(&name, size));
                self.file = Some((file, size, tar::padding(size)));
                continue;
            }
            if self.done {
                return Ok(0);
            }
            self.done = true;
            self.pending = io::Cursor::new(tar::END.to_vec());
        }
    }
}

/// Öffnet die Sicherung von `data` zum Lesen.
pub fn backup_stream(data: &Path) -> io::Result<Box<dyn Read + Send>> {
    let manifest = serde_json::json!({ "format": 1, "warning": warning(), "missing": not_included() }).to_string();
    let mut head = Vec::new();
    tar::append(&mut head, MANIFEST, manifest.as_bytes())?;
    Ok(Box::new(TarStream {
        data: data.into(),
        files: list(data)?.into_iter(),
        pending: io::Cursor::new(head),
        file: None,
        done: false,
    }))
}

fn invalid(message: Say) -> PortError {
    PortError::new(400, "invalid", message)
}

fn broken() -> PortError {
    invalid(say!(de: "Diese Datei ist keine vollständige Sicherung eines Rahmens.", en: "This file isn’t a complete backup of a frame."))
}

fn card(e: io::Error) -> PortError {
    if e.raw_os_error() == Some(libc::ENOSPC) {
        no_space()
    } else {
        log::error!("restore: {e}");
        PortError::new(500, "internal", say!(de: "Das Einspielen hat nicht geklappt. Es wurde nichts geändert.", en: "Restoring didn’t work. Nothing was changed."))
    }
}

fn no_space() -> PortError {
    PortError::new(507, "no_space", say!(de: "Auf der Speicherkarte ist nicht genug Platz. Es wurde nichts geändert.", en: "There isn’t enough space on the memory card. Nothing was changed."))
}

fn remove(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Ob `bytes` lesbar ist und aus keiner neueren Programmversion stammt.
fn readable(name: &str, bytes: &[u8]) -> bool {
    fn parse<T: serde::de::DeserializeOwned>(b: &[u8]) -> bool {
        serde_json::from_slice::<T>(b).is_ok()
    }
    let newest = |b: &[u8]| {
        serde_json::from_slice::<serde_json::Value>(b)
            .is_ok_and(|v| v["version"].as_u64().is_none_or(|v| v <= 1))
    };
    match name {
        "settings.json" => parse::<Settings>(bytes),
        "media_meta.json" => parse::<MediaMeta>(bytes),
        "schedule.json" => newest(bytes) && parse::<Plan>(bytes),
        "photos.json" => newest(bytes) && parse::<PhotoBook>(bytes),
        "eink.json" => newest(bytes) && parse::<Prefs>(bytes),
        "pages.json" => newest(bytes) && parse::<eink_core::PageBook>(bytes),
        _ if name.starts_with("templates/") => parse::<eink_core::OwnTemplate>(bytes),
        _ => match name.strip_prefix("designs/") {
            Some(file) if !file.contains('/') => {
                Design::from_json(bytes, file.trim_end_matches(".json")).is_ok()
            }
            _ => true,
        },
    }
}

/// Packt nach `restore.new/` aus und prüft jede Datei.
fn unpack(data: &Path, from: &mut dyn Read, reserve: u64) -> Result<RestoreReport, PortError> {
    let staging = data.join(STAGING);
    for sub in ["designs/history", "uploaded_images/thumbs", "fonts", "trash/thumbs"] {
        fs::create_dir_all(staging.join(sub)).map_err(card)?;
    }
    let mut report = RestoreReport { designs: 0, photos: 0, plan: false };
    let mut tar = tar::Reader::new(from);
    // Ein Lesefehler heißt: abgebrochen oder beschädigt.
    let read_error = |_: io::Error| broken();
    let first = tar.next().map_err(read_error)?.ok_or_else(broken)?;
    if first.name != MANIFEST || first.size > MAX_JSON {
        return Err(broken());
    }
    let mut entries = 0;
    while let Some(entry) = tar.next().map_err(read_error)? {
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err(broken());
        }
        // Unbekanntes wird übergangen, nie geschrieben.
        if !belongs(&entry.name) {
            continue;
        }
        let json = entry.name.ends_with(".json");
        if entry.size > if json { MAX_JSON } else { MAX_FILE } {
            return Err(broken());
        }
        if free_bytes(data).map_err(card)? < entry.size.saturating_add(reserve) {
            return Err(no_space());
        }
        let path = staging.join(&entry.name);
        let dir = path.parent().unwrap_or(&staging).to_path_buf();
        fs::create_dir_all(&dir).map_err(card)?;
        let secret = FILES.contains(&entry.name.as_str());
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if secret { 0o600 } else { 0o644 })
            .open(&path)
            .map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { broken() } else { card(e) })?;
        let mut buf = vec![0; 64 << 10];
        loop {
            let n = tar.read(&mut buf).map_err(read_error)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(card)?;
        }
        file.sync_all().map_err(card)?;
        sync_dir(&dir).map_err(card)?;
        if json && !readable(&entry.name, &fs::read(&path).map_err(card)?) {
            return Err(invalid(
                say!(de: "Die Sicherung enthält eine Datei, die dieser Rahmen nicht lesen kann. Vielleicht hilft ein Update.", en: "The backup contains a file this frame can’t read. An update may help."),
            ));
        }
        let parts: Vec<&str> = entry.name.split('/').collect();
        match parts.as_slice() {
            ["designs", _] => report.designs += 1,
            ["uploaded_images", _] => report.photos += 1,
            ["schedule.json"] => report.plan = true,
            _ => {}
        }
    }
    io::copy(&mut tar.into_inner(), &mut io::sink()).map_err(read_error)?;
    Ok(report)
}

/// Reports switched off here stay off, whatever the backup says.
fn keep_off(data: &Path) -> io::Result<()> {
    let read = |dir: &Path| fs::read(dir.join("eink.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    if read(data).is_none_or(|v| v["usage_reports"] != false) {
        return Ok(());
    }
    let staging = data.join(STAGING);
    let mut new = read(&staging).unwrap_or_else(|| serde_json::json!({ "version": 1 }));
    new["usage_reports"] = false.into();
    write_file(&staging.join("eink.json"), &serde_json::to_vec_pretty(&new)?)
}

/// Prüft die Sicherung vollständig und merkt das Einspielen vor. Bei einem
/// Fehler bleibt `data` unverändert.
pub fn stage_restore(data: &Path, from: &mut dyn Read, reserve: u64) -> Result<RestoreReport, PortError> {
    let discard = || -> io::Result<()> {
        // Zuerst der Auftrag: Ein halber Ordner darf nie eingespielt werden.
        remove(&data.join(COMMIT))?;
        sync_dir(data)?;
        remove(&data.join(PLAN))?;
        remove(&data.join(STAGING))
    };
    discard().map_err(card)?;
    let result = unpack(data, from, reserve).and_then(|report| {
        keep_off(data).map_err(card)?;
        for sub in ["designs/history", "designs", "uploaded_images", "trash", ""] {
            sync_dir(&data.join(STAGING).join(sub)).map_err(card)?;
        }
        write_file(&data.join(COMMIT), b"1\n").map_err(card)?;
        Ok(report)
    });
    if result.is_err() {
        if let Err(e) = discard() {
            log::warn!("leftovers of the restore remain: {e}");
        }
    }
    result
}

/// Beim Start vor `Store::open` (nach `apply_pending_reset`) aufrufen. Der
/// bisherige Stand liegt danach in `before-restore/`. Bricht der Strom ab,
/// macht der nächste Aufruf weiter. `true`, wenn getauscht wurde.
pub fn apply_pending_restore(data: &Path) -> io::Result<bool> {
    apply(data, &mut || Ok(()))
}

/// `after` läuft nach jedem Dateisystemschritt (Tests: Abbruch).
fn apply(data: &Path, after: &mut dyn FnMut() -> io::Result<()>) -> io::Result<bool> {
    let staging = data.join(STAGING);
    if !data.join(COMMIT).exists() {
        remove(&data.join(PLAN))?;
        remove(&staging)?;
        return Ok(false);
    }
    let kept = data.join(KEPT);
    let items = || FILES.into_iter().chain(DIRS);
    let had: Vec<String> = match fs::read_to_string(data.join(PLAN)) {
        Ok(text) => text.lines().map(String::from).collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            remove(&kept)?;
            after()?;
            fs::create_dir_all(&kept)?;
            let had: Vec<String> =
                items().filter(|i| data.join(i).exists()).map(String::from).collect();
            write_file(&data.join(PLAN), had.join("\n").as_bytes())?;
            after()?;
            had
        }
        Err(e) => return Err(e),
    };
    for item in items() {
        // Steht schon am Ziel, wenn der Strom nach dem Tausch ausfiel.
        if [VERSIONS, TEMPLATES].contains(&item) && !staging.join(item).exists() {
            continue;
        }
        let (old, keep, new) = (data.join(item), kept.join(item), staging.join(item));
        if had.iter().any(|h| h == item) && !keep.exists() && old.exists() {
            fs::rename(&old, &keep)?;
            sync_dir(&kept)?;
            sync_dir(data)?;
            after()?;
        }
        if new.exists() {
            fs::rename(&new, &old)?;
            sync_dir(data)?;
            after()?;
        }
    }
    remove(&data.join(COMMIT))?;
    sync_dir(data)?;
    after()?;
    remove(&data.join(PLAN))?;
    remove(&staging)?;
    Ok(true)
}

/// Sicherung und Einspielen für den `DevicePort`.
pub struct Backups {
    data: PathBuf,
    restart: Arc<dyn Fn() + Send + Sync>,
    busy: Mutex<()>,
    pub reserve: u64,
}

impl Backups {
    /// `restart` wird nach dem Einspielen gerufen und darf nicht blockieren
    /// ([`crate::update::restart_soon`]).
    pub fn new(data: &Path, restart: Arc<dyn Fn() + Send + Sync>) -> Self {
        Backups { data: data.into(), restart, busy: Mutex::new(()), reserve: RESERVE }
    }
}

impl Archive for Backups {
    fn backup(&self) -> Result<Box<dyn Read + Send>, PortError> {
        backup_stream(&self.data).map_err(|e| {
            log::error!("backup: {e}");
            PortError::new(500, "internal", say!(de: "Die Sicherung hat nicht geklappt.", en: "The backup didn’t work."))
        })
    }

    fn restore(&self, tar: &mut dyn Read) -> Result<RestoreReport, PortError> {
        let _guard = self
            .busy
            .try_lock()
            .map_err(|_| PortError::new(409, "busy", say!(de: "Es wird schon eine Sicherung eingespielt.", en: "A backup is already being restored.")))?;
        let report = stage_restore(&self.data, tar, self.reserve)?;
        (self.restart)();
        Ok(report)
    }
}

/// Ohne `EINK_MANAGE_DEVICE` anstelle von `NoPort`: Sicherung und Einspielen
/// gehen auch dort.
pub struct Unmanaged(pub Backups);

impl DevicePort for Unmanaged {
    fn status(&self) -> Result<NetStatus, PortError> {
        NoPort.status()
    }

    fn backup(&self) -> Result<Box<dyn Read + Send>, PortError> {
        self.0.backup()
    }

    fn restore(&self, tar: &mut dyn Read) -> Result<RestoreReport, PortError> {
        self.0.restore(tar)
    }
}

#[cfg(test)]
mod tests;
