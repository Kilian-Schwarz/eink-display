//! Neustart, Ausschalten, Werksreset. Update und Sicherung liefert P10.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use eink_core::{say, Say, UpdateInfo};

use crate::identity::write_private;
use crate::System;

const MARK: &str = "zuruecksetzen.json";
/// Gehört zum Gerät, nicht zum Besitzer: Verschleiß und Art des Displays.
const HARDWARE: [&str; 3] = ["wear.json", "leben.json", "panel.json"];
const PREFS: &str = "eink.json";
const PHOTOS: [&str; 3] = ["uploaded_images", "photos.json", "media_meta.json"];

/// Sucht und installiert neue Versionen (`update.rs`).
pub trait Updater: Send {
    fn check(&mut self) -> Result<Option<UpdateInfo>, Say>;
    /// Die Suche wurde von Hand ausgelöst: Fällt die Adresse aus, gleich die
    /// Ersatzadresse fragen.
    fn by_hand(&mut self) {}
    /// Ob die Zeit bestätigt ist. Ohne das wartet ein Release, das der Server
    /// unterschrieben hat.
    fn clock_reliable(&mut self, _yes: bool) {}
    fn install(&mut self, v: &UpdateInfo) -> Result<(), Say>;
}

type Run = Box<dyn FnMut(&[&str]) -> Result<(), String> + Send>;

pub struct LinuxSystem {
    data: PathBuf,
    updater: Option<Box<dyn Updater>>,
    run: Run,
}

impl LinuxSystem {
    pub fn new(data: &Path, updater: Option<Box<dyn Updater>>) -> Self {
        Self::with_run(data, updater, Box::new(command))
    }

    /// Mit eigener Ausführung, für Tests.
    pub fn with_run(data: &Path, updater: Option<Box<dyn Updater>>, run: Run) -> Self {
        LinuxSystem { data: data.into(), updater, run }
    }

    fn updater(&mut self) -> Result<&mut Box<dyn Updater>, Say> {
        self.updater.as_mut().ok_or_else(|| say!(de: "Dieser Rahmen kann sich nicht selbst aktualisieren.", en: "This frame can’t update itself."))
    }
}

fn command(args: &[&str]) -> Result<(), String> {
    let out = Command::new(args[0])
        .args(&args[1..])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", args[0]))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!("{}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
}

impl System for LinuxSystem {
    fn reboot(&mut self) -> Result<(), String> {
        (self.run)(&["systemctl", "--no-ask-password", "reboot"])
    }

    fn power_off(&mut self) -> Result<(), String> {
        (self.run)(&["systemctl", "--no-ask-password", "poweroff"])
    }

    fn check_update(&mut self) -> Result<Option<UpdateInfo>, Say> {
        self.updater()?.check()
    }

    fn install_update(&mut self, v: &UpdateInfo) -> Result<(), Say> {
        self.updater()?.install(v)
    }

    fn factory_reset(&mut self, keep_photos: bool) -> Result<(), String> {
        let mark = serde_json::json!({ "keep_photos": keep_photos }).to_string();
        write_private(&self.data.join(MARK), mark.as_bytes()).map_err(|e| e.to_string())?;
        self.reboot()
    }
}

/// Wie herum das Display im Rahmen sitzt, bestimmt, wer ihn gebaut hat. Alles
/// andere aus `eink.json` (Ort, Geburtstage, Name) gehört zum Besitzer.
fn keep_mounting(data: &Path) -> io::Result<bool> {
    let path = data.join(PREFS);
    let turned = fs::read(&path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .is_some_and(|v| v["rotate180"] == true);
    if turned {
        write_private(&path, br#"{"version":1,"rotate180":true}"#)?;
    }
    Ok(turned)
}

/// Vor dem Öffnen des Datenordners aufrufen. `true`, wenn gelöscht wurde.
/// Bricht der Strom mittendrin ab, holt der nächste Start den Rest nach.
pub fn apply_pending_reset(data: &Path) -> io::Result<bool> {
    let mark = data.join(MARK);
    let raw = match fs::read(&mark) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    // Unlesbarer Auftrag: Fotos im Zweifel behalten.
    let keep_photos = serde_json::from_slice::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| v["keep_photos"].as_bool())
        .unwrap_or(true);
    let mounting = keep_mounting(data).unwrap_or_else(|e| {
        log::error!("factory reset: rotation is lost: {e}");
        false
    });
    let mut failed = None;
    for entry in fs::read_dir(data)? {
        let entry = entry?;
        let name = entry.file_name();
        let keep = |list: &[&str]| list.iter().any(|k| name == **k);
        if name == MARK || (mounting && name == PREFS) || keep(&HARDWARE) || (keep_photos && keep(&PHOTOS)) {
            continue;
        }
        let gone = if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())
        } else {
            fs::remove_file(entry.path())
        };
        if let Err(e) = gone {
            log::error!("factory reset: {} stays: {e}", name.to_string_lossy());
            failed = Some(e);
        }
    }
    match failed {
        Some(e) => Err(e),
        None => {
            fs::remove_file(&mark)?;
            Ok(true)
        }
    }
}
