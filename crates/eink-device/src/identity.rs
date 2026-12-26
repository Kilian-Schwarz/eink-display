//! Was diesen Rahmen ausmacht: Netzwerkname, Hotspot-Passwort, zuletzt
//! gezeigte Adresse. Liegt in `data/device.json` (0600) und gehört nicht in
//! die Sicherung.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "device.json";
/// Ohne 0/o, 1/l/i, damit sich nichts verwechseln lässt.
const LETTERS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
/// So oft hintereinander kurz eingesteckt öffnet den Hotspot.
const RESCUE_STARTS: u32 = 3;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    version: u32,
    name: String,
    hotspot_password: String,
    address: Option<IpAddr>,
    /// Starts, die nicht lange genug liefen.
    short_starts: u32,
    boot_id: String,
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            version: 1,
            name: String::new(),
            hotspot_password: String::new(),
            address: None,
            short_starts: 0,
            boot_id: String::new(),
        }
    }
}

pub struct Identity {
    path: PathBuf,
    saved: Saved,
}

impl Identity {
    /// Fehlt die Datei oder ist sie kaputt, entsteht eine neue. `serial` macht
    /// den Namen über eine neue Karte hinweg gleich.
    pub fn load(dir: &Path, serial: Option<&str>) -> io::Result<Self> {
        let path = dir.join(FILE);
        let mut saved: Saved = fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let before = (saved.name.clone(), saved.hotspot_password.clone());
        if hostname(&saved.name).as_deref() != Some(saved.name.as_str()) {
            saved.name = match serial.map(str::trim).filter(|s| !s.is_empty()) {
                Some(s) => format!("bilderrahmen-{}", short_hash(s)),
                None => format!("bilderrahmen-{}", random(4)?),
            };
        }
        let good = |p: &str| (8..=63).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric());
        if !good(&saved.hotspot_password) {
            saved.hotspot_password = random(10)?;
        }
        let changed = before != (saved.name.clone(), saved.hotspot_password.clone());
        let me = Identity { path, saved };
        if changed {
            me.save()?;
        }
        Ok(me)
    }

    pub fn name(&self) -> &str {
        &self.saved.name
    }

    /// Name des Hotspots, wie er auf dem Display steht.
    pub fn ssid(&self) -> String {
        let mut c = self.saved.name.chars();
        let name: String = c.next().map(|f| f.to_ascii_uppercase()).into_iter().chain(c).collect();
        name.chars().take(32).collect()
    }

    pub fn password(&self) -> &str {
        &self.saved.hotspot_password
    }

    pub fn address(&self) -> Option<IpAddr> {
        self.saved.address
    }

    pub fn set_address(&mut self, ip: IpAddr) -> io::Result<()> {
        if self.saved.address == Some(ip) {
            return Ok(());
        }
        self.saved.address = Some(ip);
        self.save()
    }

    pub fn set_name(&mut self, name: &str) -> io::Result<()> {
        if self.saved.name == name {
            return Ok(());
        }
        self.saved.name = name.into();
        self.save()
    }

    /// Zählt Starts. `true`, wenn der Stecker dreimal hintereinander kurz
    /// gezogen wurde: der Weg zurück ohne Taste und ohne Weboberfläche. Ein
    /// Neustart nur des Dienstes (gleiche `boot_id`) zählt nicht.
    pub fn note_start(&mut self, boot_id: &str) -> bool {
        if boot_id.is_empty() || self.saved.boot_id == boot_id {
            return false;
        }
        self.saved.boot_id = boot_id.into();
        self.saved.short_starts += 1;
        let rescue = self.saved.short_starts >= RESCUE_STARTS;
        if rescue {
            self.saved.short_starts = 0;
        }
        self.keep();
        rescue
    }

    /// Läuft lange genug: Der nächste Start ist wieder der erste.
    pub fn settled(&mut self) {
        if self.saved.short_starts != 0 {
            self.saved.short_starts = 0;
            self.keep();
        }
    }

    fn keep(&self) {
        if let Err(e) = self.save() {
            log::warn!("{FILE} nicht geschrieben: {e}");
        }
    }

    fn save(&self) -> io::Result<()> {
        write_private(&self.path, &serde_json::to_vec_pretty(&self.saved)?)
    }
}

/// Atomar und nur für den eigenen Benutzer lesbar.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut f = private_file(&tmp)?;
    let done = f.write_all(bytes).and_then(|()| f.sync_all()).and_then(|()| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done?;
    match path.parent() {
        Some(dir) => File::open(dir)?.sync_all(),
        None => Ok(()),
    }
}

/// Neue Datei mit 0600; vorhandene (auch Verknüpfungen) werden nie benutzt.
pub(crate) fn private_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

fn random(n: usize) -> io::Result<String> {
    let mut source = File::open("/dev/urandom")?;
    let limit = 256 - 256 % LETTERS.len();
    let mut out = String::new();
    let mut byte = [0u8];
    while out.len() < n {
        source.read_exact(&mut byte)?;
        let b = usize::from(byte[0]);
        if b < limit {
            out.push(char::from(LETTERS[b % LETTERS.len()]));
        }
    }
    Ok(out)
}

/// Vier Zeichen aus der Seriennummer (FNV-1a).
fn short_hash(s: &str) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for b in s.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    h ^= h >> 32;
    (0..4)
        .map(|i| char::from(LETTERS[(h >> (i * 8)) as usize % LETTERS.len()]))
        .collect()
}

/// Macht aus „Küche oben“ den Netzwerknamen `kueche-oben`.
pub fn hostname(name: &str) -> Option<String> {
    let mut out = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            'a'..='z' | '0'..='9' => out.push(c),
            _ if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    out.truncate(32);
    let out = out.trim_end_matches('-');
    (!out.is_empty()).then(|| out.to_string())
}

/// Seriennummer des Raspberry Pi.
pub fn serial() -> Option<String> {
    let raw = fs::read_to_string("/proc/device-tree/serial-number").ok()?;
    let s = raw.trim_matches(['\0', '\n', ' ']).to_string();
    (!s.is_empty()).then_some(s)
}

/// Wechselt bei jedem Start des Geräts.
pub fn boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|s| s.trim().to_string()).unwrap_or_default()
}
