//! Was diesen Rahmen ausmacht: Netzwerkname, Hotspot, Betriebsart, zuletzt
//! gezeigte Adresse. Liegt in `data/device.json` (0600) und gehört nicht in
//! die Sicherung. Der Startzähler liegt daneben in einer eigenen Datei.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use eink_core::ports::{HotspotConfig, HotspotTimes};
use serde::{Deserialize, Deserializer, Serialize};

const FILE: &str = "device.json";
/// Startzähler. Feste Länge und an Ort und Stelle überschrieben: Das geht auch
/// bei voller Karte.
const STARTS: &str = "starts";
const STARTS_LEN: usize = 64;
/// Ohne 0/o, 1/l/i, damit sich nichts verwechseln lässt.
const LETTERS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
/// Neue Rahmen heißen so, mit vier Zeichen dahinter. Gespeicherte Namen bleiben.
const NEW_NAME: &str = "eink-display-";
/// So oft hintereinander kurz eingesteckt öffnet den Hotspot.
const RESCUE_STARTS: u32 = 3;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    version: u32,
    name: String,
    hotspot_password: String,
    /// Selbst gewählter Name des Hotspots; sonst folgt er dem Netzwerknamen.
    hotspot_name: Option<String>,
    /// Dauerbetrieb nur mit eigenem Hotspot.
    own_hotspot: bool,
    #[serde(deserialize_with = "lenient_times")]
    hotspot_times: HotspotTimes,
    /// Bekannte WLANs sind (vielleicht) stillgelegt.
    parked: bool,
    address: Option<IpAddr>,
    /// Zähler früherer Fassungen; wird nur noch einmal übernommen.
    #[serde(skip_serializing)]
    short_starts: u32,
    #[serde(skip_serializing)]
    boot_id: String,
}

/// Eine unbekannte Angabe darf nicht die ganze Datei unlesbar machen, sonst
/// wäre auch das Passwort weg. Im Zweifel erreichbar bleiben.
fn lenient_times<'de, D: Deserializer<'de>>(d: D) -> Result<HotspotTimes, D::Error> {
    let raw = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(raw).ok().filter(good_times).unwrap_or_default())
}

pub(crate) fn good_ssid(s: &str) -> bool {
    (1..=32).contains(&s.len()) && !s.chars().any(char::is_control)
}

pub(crate) fn good_password(p: &str) -> bool {
    (8..=63).contains(&p.len()) && p.bytes().all(|b| (b' '..=b'~').contains(&b))
}

pub(crate) fn good_times(t: &HotspotTimes) -> bool {
    match t {
        HotspotTimes::Daily { from, to } => *from < 1440 && *to < 1440 && from != to,
        _ => true,
    }
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            version: 1,
            name: String::new(),
            hotspot_password: String::new(),
            hotspot_name: None,
            own_hotspot: false,
            hotspot_times: HotspotTimes::default(),
            parked: false,
            address: None,
            short_starts: 0,
            boot_id: String::new(),
        }
    }
}

pub struct Identity {
    path: PathBuf,
    saved: Saved,
    starts: Starts,
}

/// Starts, die nicht lange genug liefen, und der Start, der zuletzt zählte.
struct Starts {
    path: PathBuf,
    count: u32,
    boot_id: String,
    /// Genau dieser Start ist der zweite kurze hintereinander.
    second: bool,
}

impl Starts {
    fn load(path: PathBuf, old: (u32, &str)) -> Self {
        let mut me = Starts { path, count: old.0, boot_id: old.1.into(), second: false };
        match fs::read(&me.path) {
            Ok(raw) => {
                let text = String::from_utf8_lossy(&raw);
                let mut words = text.split_ascii_whitespace();
                me.count = words.next().and_then(|n| n.parse().ok()).unwrap_or(0);
                me.boot_id = words.next().unwrap_or_default().into();
            }
            // Gleich anlegen: Später könnte die Karte voll sein.
            Err(_) => me.save(),
        }
        me
    }

    fn save(&self) {
        if let Err(e) = self.write() {
            log::warn!("{STARTS} nicht geschrieben: {e}");
        }
    }

    fn write(&self) -> io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let id: String = self.boot_id.chars().filter(char::is_ascii_graphic).take(48).collect();
        let line = format!("{} {id}", self.count.min(999));
        let bytes = format!("{line:<width$}\n", width = STARTS_LEN - 1);
        let mut f = match OpenOptions::new().write(true).custom_flags(libc::O_NOFOLLOW).open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => private_file(&self.path)?,
            Err(e) => return Err(e),
        };
        f.write_all(bytes.as_bytes())?;
        f.sync_all()
    }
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
                Some(s) => format!("{NEW_NAME}{}", short_hash(s)),
                None => format!("{NEW_NAME}{}", random(4)?),
            };
        }
        saved.hotspot_name = saved.hotspot_name.filter(|n| good_ssid(n));
        if !good_password(&saved.hotspot_password) {
            saved.hotspot_password = random(10)?;
        }
        let changed = before != (saved.name.clone(), saved.hotspot_password.clone());
        let starts = Starts::load(dir.join(STARTS), (saved.short_starts, &saved.boot_id));
        let me = Identity { path, saved, starts };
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
        if let Some(name) = &self.saved.hotspot_name {
            return name.clone();
        }
        if let Some(end) = self.saved.name.strip_prefix(NEW_NAME) {
            return format!("Paper-Pictures-{end}").chars().take(32).collect();
        }
        let mut c = self.saved.name.chars();
        let name: String = c.next().map(|f| f.to_ascii_uppercase()).into_iter().chain(c).collect();
        name.chars().take(32).collect()
    }

    pub fn password(&self) -> &str {
        &self.saved.hotspot_password
    }

    /// Dauerbetrieb nur mit eigenem Hotspot.
    pub fn own_hotspot(&self) -> bool {
        self.saved.own_hotspot
    }

    pub fn hotspot(&self) -> HotspotConfig {
        HotspotConfig { ssid: self.ssid(), password: self.password().into(), times: self.saved.hotspot_times }
    }

    /// Bekannte WLANs sind stillgelegt oder waren gerade dabei.
    pub fn parked(&self) -> bool {
        self.saved.parked
    }

    /// Dauerbetrieb mit diesem Hotspot. Scheitert das Schreiben, gilt der alte
    /// Stand weiter, auch auf der Karte.
    pub fn set_own(&mut self, c: &HotspotConfig) -> io::Result<()> {
        self.change(|s| {
            s.own_hotspot = true;
            s.hotspot_name = Some(c.ssid.clone());
            s.hotspot_password = c.password.clone();
            s.hotspot_times = c.times;
            s.parked = true;
        })
    }

    /// Zurück im Heim-WLAN. Name und Passwort bleiben für das nächste Mal; die
    /// Profile gelten als stillgelegt, bis [`Identity::released`] kommt.
    pub fn set_home(&mut self) -> io::Result<()> {
        self.change(|s| s.own_hotspot = false)
    }

    pub fn released(&mut self) -> io::Result<()> {
        self.change(|s| s.parked = false)
    }

    fn change(&mut self, f: impl FnOnce(&mut Saved)) -> io::Result<()> {
        let old = self.saved.clone();
        f(&mut self.saved);
        let done = self.save();
        if done.is_err() {
            self.saved = old;
            // Vielleicht scheiterte erst das Festschreiben des Ordners.
            let _ = self.save();
        }
        done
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
        let starts = &mut self.starts;
        if boot_id.is_empty() || starts.boot_id == boot_id {
            return false;
        }
        starts.boot_id = boot_id.into();
        starts.count += 1;
        let rescue = starts.count >= RESCUE_STARTS;
        starts.second = starts.count + 1 == RESCUE_STARTS;
        if rescue {
            starts.count = 0;
        }
        starts.save();
        rescue
    }

    /// Noch einmal kurz einstecken, und der Zugang erscheint. Nach einem
    /// Neustart nur des Dienstes wieder `false`.
    pub fn second_start(&self) -> bool {
        self.starts.second
    }

    /// Läuft lange genug: Der nächste Start ist wieder der erste.
    pub fn settled(&mut self) {
        if self.starts.count != 0 {
            self.starts.count = 0;
            self.starts.save();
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

/// Sechs Ziffern, alle gleich wahrscheinlich.
pub(crate) fn digits() -> io::Result<String> {
    const LIMIT: u32 = u32::MAX - u32::MAX % 1_000_000;
    let mut source = File::open("/dev/urandom")?;
    let mut raw = [0u8; 4];
    loop {
        source.read_exact(&mut raw)?;
        let n = u32::from_ne_bytes(raw);
        if n < LIMIT {
            return Ok(format!("{:06}", n % 1_000_000));
        }
    }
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
