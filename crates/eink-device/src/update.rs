//! Signierte Updates nach `versions/<v>/` samt kleinem tar-Leser und -Schreiber.
//!
//! Aufbau unter dem Programmordner (Vorgabe `/opt/eink`):
//! `versions/<v>/eink`, `current` und `previous` (relative Symlinks),
//! `pending` (Version auf Probe), `healthy` (schreibt das Programm), `failed`
//! (zurückgerollte Versionen). Den Rückfall macht `packaging/eink-launch`,
//! damit er auch greift, wenn die neue Version gar nicht startet.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ed25519_compact::{PublicKey, Signature};
use ring::digest::{Context, SHA256};
use eink_core::{say, Say, UpdateInfo};
use flate2::read::GzDecoder;

use crate::system::Updater;

/// Öffentlicher Schlüssel der Veröffentlichungen. Solange er fehlt, sucht und
/// installiert der Rahmen keine Updates.
pub const PUBLIC_KEY: Option<[u8; 32]> = None;
/// Zweiter Schlüssel für einen Wechsel. Der private Teil liegt getrennt vom
/// ersten; geht der verloren, lassen sich die Rahmen weiter erreichen.
pub const NEXT_KEY: Option<[u8; 32]> = None;
/// Beide zusammenhängend im Programm, damit `release/check_elf.py` sie findet:
/// Ein Programm ohne Schlüssel nähme nie wieder ein Update an.
static KEYS: [Option<[u8; 32]>; 2] = [PUBLIC_KEY, NEXT_KEY];
/// Je Kanal eine feste Veröffentlichung mit `update-<kanal>-<ziel>.json` je Bauziel.
/// Nicht `releases/latest`: Darauf zeigt auch jede andere Veröffentlichung.
pub const CHANNEL_BASE: &str = "https://github.com/Kilian-Schwarz/eink-display/releases/download/kanal-";

pub const TARGET: &str = if cfg!(target_arch = "arm") {
    "armv6"
} else if cfg!(target_arch = "aarch64") {
    "aarch64"
} else {
    "x86_64"
};

const MAX_MANIFEST: u64 = 64 << 10;
/// Gepackt und ausgepackt.
const MAX_ARCHIVE: u64 = 32 << 20;
const MAX_UNPACKED: u64 = 64 << 20;
/// So viel bleibt auf der Karte frei.
const RESERVE: u64 = 16 << 20;

/// Kanäle, wie sie in Adresse und Unterschrift stehen.
pub const STABLE: &str = "stabil";
pub const PREVIEW: &str = "vorschau";

/// Die signierte Nachricht. Version und Bauziel verhindern, dass ein alter
/// oder fremder Bau als neuer gilt, der Kanal, dass eine Vorschau bei allen
/// landet, die Prüfsumme bindet das Archiv. Der Hinweistext steht am Ende und
/// mit Länge davor. Nur die Adresse ist frei: Was dort liegt, muss passen.
pub fn signed_message(info: &UpdateInfo, target: &str, channel: &str) -> Vec<u8> {
    let UpdateInfo { version, notes, size, sha256, .. } = info;
    format!("eink-update-v2\n{version}\n{target}\n{channel}\n{size}\n{sha256}\n{}\n{notes}", notes.len()).into_bytes()
}

/// tar in der GNU-Form: nur gewöhnliche Dateien, lange Namen als `L`-Eintrag.
pub mod tar {
    use std::io::{self, Read, Write};

    use eink_core::{say, Say};

    const BLOCK: usize = 512;
    const MAX_NAME: u64 = 1024;

    /// Why an archive is refused; the log gets the English sentence.
    #[derive(Debug)]
    pub struct Why(pub Say);

    impl std::fmt::Display for Why {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0.en)
        }
    }

    impl std::error::Error for Why {}

    fn bad(why: Say) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, Why(why))
    }

    /// Relativer Pfad ohne `..`, ohne versteckte Teile und Steuerzeichen.
    pub fn safe_path(name: &str) -> bool {
        !name.is_empty()
            && name.len() as u64 <= MAX_NAME
            && !name.chars().any(|c| c.is_control() || c == '\\')
            && name.split('/').all(|part| !part.is_empty() && !part.starts_with('.') && part.len() <= 255)
    }

    fn block(name: &[u8], size: u64, kind: u8) -> [u8; BLOCK] {
        let mut h = [0u8; BLOCK];
        h[..name.len().min(100)].copy_from_slice(&name[..name.len().min(100)]);
        h[100..108].copy_from_slice(b"0000644\0");
        h[108..116].copy_from_slice(b"0000000\0");
        h[116..124].copy_from_slice(b"0000000\0");
        h[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
        h[136..148].copy_from_slice(b"00000000000\0");
        h[156] = kind;
        h[257..265].copy_from_slice(b"ustar  \0");
        h[148..156].fill(b' ');
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        h
    }

    /// Nullen bis zur nächsten Blockgrenze nach `size` Bytes.
    pub fn padding(size: u64) -> usize {
        (BLOCK - (size % BLOCK as u64) as usize) % BLOCK
    }

    /// Kopf eines Eintrags; danach folgen `size` Bytes und [`padding`].
    pub fn header(name: &str, size: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(BLOCK);
        if name.len() > 100 {
            let long = name.len() as u64 + 1;
            out.extend(block(b"././@LongLink", long, b'L'));
            out.extend(name.as_bytes());
            out.push(0);
            out.resize(out.len() + padding(long), 0);
        }
        out.extend(block(name.as_bytes(), size, b'0'));
        out
    }

    /// Schlusszeichen: zwei leere Blöcke.
    pub const END: [u8; 2 * BLOCK] = [0; 2 * BLOCK];

    pub fn append(out: &mut impl Write, name: &str, data: &[u8]) -> io::Result<()> {
        out.write_all(&header(name, data.len() as u64))?;
        out.write_all(data)?;
        out.write_all(&END[..padding(data.len() as u64)])
    }

    #[derive(Debug)]
    pub struct Entry {
        pub name: String,
        pub size: u64,
    }

    /// Liest Eintrag für Eintrag. Links, Geräte, Ordner mit `..` und alles
    /// andere als gewöhnliche Dateien und Ordner sind ein Fehler, ebenso ein
    /// fehlendes Schlusszeichen.
    pub struct Reader<R> {
        inner: R,
        left: u64,
        pad: usize,
    }

    impl<R: Read> Reader<R> {
        pub fn new(inner: R) -> Self {
            Reader { inner, left: 0, pad: 0 }
        }

        /// Der Strom, um mitzuzählen, wo ein Eintrag steht.
        pub fn inner(&self) -> &R {
            &self.inner
        }

        /// Der Rest des Stroms nach dem Schlusszeichen.
        pub fn into_inner(self) -> R {
            self.inner
        }

        fn block(&mut self) -> io::Result<[u8; BLOCK]> {
            let mut b = [0u8; BLOCK];
            self.inner.read_exact(&mut b)?;
            Ok(b)
        }

        fn skip(&mut self) -> io::Result<()> {
            io::copy(self, &mut io::sink())?;
            let mut pad = [0u8; BLOCK];
            self.inner.read_exact(&mut pad[..self.pad])?;
            self.pad = 0;
            Ok(())
        }

        /// Nächste Datei; ihr Inhalt kommt danach aus dem `Read` des Lesers.
        #[allow(clippy::should_implement_trait)]
        pub fn next(&mut self) -> io::Result<Option<Entry>> {
            let mut long: Option<String> = None;
            loop {
                self.skip()?;
                let h = self.block()?;
                if h.iter().all(|&b| b == 0) {
                    if long.is_some() || !self.block()?.iter().all(|&b| b == 0) {
                        return Err(bad(say!(de: "Ende beschädigt", en: "the end is damaged")));
                    }
                    return Ok(None);
                }
                let mut blank = h;
                blank[148..156].fill(b' ');
                let sum: u64 = blank.iter().map(|&b| u64::from(b)).sum();
                if octal(&h[148..156]) != Some(sum) {
                    return Err(bad(say!(de: "Prüfsumme falsch", en: "wrong checksum")));
                }
                let size = octal(&h[124..136]).ok_or_else(|| bad(say!(de: "Größe unlesbar", en: "unreadable size")))?;
                self.left = size;
                self.pad = padding(size);
                let kind = h[156];
                if kind == b'L' {
                    if size > MAX_NAME + 1 || long.is_some() {
                        return Err(bad(say!(de: "Name zu lang", en: "name too long")));
                    }
                    let mut name = Vec::new();
                    self.read_to_end(&mut name)?;
                    name.truncate(name.iter().position(|&b| b == 0).unwrap_or(name.len()));
                    long = Some(String::from_utf8(name).map_err(|_| bad(say!(de: "Name unlesbar", en: "unreadable name")))?);
                    continue;
                }
                let name = match long.take() {
                    Some(n) => n,
                    None => {
                        let mut name = text(&h[..100])?;
                        // Nur im POSIX-Format steht hier ein Vorsatz.
                        if &h[257..263] == b"ustar\0" {
                            let prefix = text(&h[345..500])?;
                            if !prefix.is_empty() {
                                name = format!("{prefix}/{name}");
                            }
                        }
                        name
                    }
                };
                let dir = kind == b'5';
                let checked = if dir { name.strip_suffix('/').unwrap_or(&name) } else { &name };
                if !safe_path(checked) {
                    return Err(bad(say!(de: "unerlaubter Pfad", en: "path not allowed")));
                }
                match kind {
                    b'0' | 0 => return Ok(Some(Entry { name, size })),
                    b'5' if size == 0 => continue,
                    _ => return Err(bad(say!(de: "unerlaubter Eintrag (Link oder Sonderdatei)", en: "entry not allowed (link or special file)"))),
                }
            }
        }
    }

    impl<R: Read> Read for Reader<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let want = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
            if want == 0 {
                return Ok(0);
            }
            let n = self.inner.read(&mut buf[..want])?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.left -= n as u64;
            Ok(n)
        }
    }

    fn text(field: &[u8]) -> io::Result<String> {
        let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
        String::from_utf8(field[..end].to_vec()).map_err(|_| bad(say!(de: "Name unlesbar", en: "unreadable name")))
    }

    fn octal(field: &[u8]) -> Option<u64> {
        let s = std::str::from_utf8(field).ok()?;
        let s = s.trim_matches(|c| c == ' ' || c == '\0');
        u64::from_str_radix(s, 8).ok()
    }
}

/// Freier Platz für normale Nutzer auf dem Dateisystem von `path`.
pub fn free_bytes(path: &Path) -> io::Result<u64> {
    let name = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: gültige C-Zeichenkette und eine genullte Struktur zum Füllen.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(name.as_ptr(), &mut s) } != 0 {
        return Err(io::Error::last_os_error());
    }
    #[allow(clippy::unnecessary_cast)]
    Ok((s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
}

/// Ziffern, Buchstaben, `.`, `-`, `+`: taugt als Ordnername und Zeile.
pub fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.starts_with(|c: char| c.is_ascii_digit())
        && !v.contains("..")
        && v.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))
}

/// Ob `a` neuer ist als `b` (`x.y.z` mit optionalem `-vorab`).
pub fn newer(a: &str, b: &str) -> bool {
    fn parts(v: &str) -> ([u64; 3], bool, Vec<(u64, &str)>) {
        let v = v.split('+').next().unwrap_or_default();
        let (core, pre) = v.split_once('-').map_or((v, ""), |(c, p)| (c, p));
        let mut n = [0; 3];
        for (slot, part) in n.iter_mut().zip(core.split('.')) {
            *slot = part.parse().unwrap_or(0);
        }
        let pre_parts = pre.split('.').map(|p| (p.parse().unwrap_or(u64::MAX), p)).collect();
        (n, pre.is_empty(), pre_parts)
    }
    parts(a) > parts(b)
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Atomar: daneben schreiben, auf die Karte sichern, umbenennen.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    sync_dir(path.parent().unwrap_or(Path::new(".")))
}

/// Meldet dem Startskript, dass diese Version läuft. Aufrufen, wenn die
/// Weboberfläche antwortet und die Engine ein Bild gerechnet hat.
pub fn confirm_healthy(root: &Path, version: &str) -> io::Result<()> {
    write_file(&root.join("healthy"), format!("{version}\n").as_bytes())
}

fn line(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.lines().next()?.trim().to_string()).filter(|l| !l.is_empty())
}

fn linked(root: &Path, name: &str) -> Option<String> {
    let to = fs::read_link(root.join(name)).ok()?;
    Some(to.file_name()?.to_str()?.to_string())
}

fn link(root: &Path, name: &str, version: &str) -> io::Result<()> {
    let new = root.join(format!("{name}.new"));
    match fs::remove_file(&new) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::os::unix::fs::symlink(Path::new("versions").join(version), &new)?;
    fs::rename(&new, root.join(name))?;
    sync_dir(root)
}

/// Netzabruf; die Umsetzung mit TLS liegt in `eink-app`.
pub trait Fetch: Send {
    fn open(&mut self, url: &str) -> Result<Box<dyn Read>, Say>;
}

/// Schritte der Installation in ihrer Reihenfolge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Cleaned,
    Downloaded,
    Verified,
    Unpacked,
    Probed,
    Placed,
    PreviousSet,
    PendingSet,
    Switched,
}

pub const STEPS: [Step; 9] = [
    Step::Cleaned,
    Step::Downloaded,
    Step::Verified,
    Step::Unpacked,
    Step::Probed,
    Step::Placed,
    Step::PreviousSet,
    Step::PendingSet,
    Step::Switched,
];

type Probe = Box<dyn FnMut(&Path, &str) -> Result<(), Say> + Send>;

pub struct Config {
    /// Programmordner, `/opt/eink`.
    pub root: PathBuf,
    /// Laufende Version.
    pub current: String,
    pub key: Option<[u8; 32]>,
    pub next_key: Option<[u8; 32]>,
    pub manifest_url: String,
    pub target: String,
    /// Kanal, für den die Unterschrift gelten muss.
    pub channel: &'static str,
}

fn manifest_url(channel: &str) -> String {
    format!("{CHANNEL_BASE}{channel}/update-{channel}-{TARGET}.json")
}

impl Config {
    pub fn new(root: &Path, current: &str) -> Self {
        let keys = std::hint::black_box(&KEYS);
        Config {
            root: root.into(),
            current: current.into(),
            key: keys[0],
            next_key: keys[1],
            manifest_url: manifest_url(STABLE),
            target: TARGET.into(),
            channel: STABLE,
        }
    }

    /// Kanal „Vorschau“ statt „stabil“.
    pub fn preview(mut self) -> Self {
        self.manifest_url = manifest_url(PREVIEW);
        self.channel = PREVIEW;
        self
    }
}

pub struct SignedUpdater {
    config: Config,
    fetch: Box<dyn Fetch>,
    probe: Probe,
    restart: Box<dyn FnMut() + Send>,
    /// Nur für Tests: `true` bricht nach dem Schritt ab wie ein Stromausfall.
    pub cut: Box<dyn FnMut(Step) -> bool + Send>,
}

fn no_space() -> Say {
    say!(de: "Für das Update ist nicht genug Platz auf der Speicherkarte.", en: "There isn’t enough space on the memory card for the update.")
}

fn io_text(e: io::Error) -> Say {
    if e.raw_os_error() == Some(libc::ENOSPC) {
        return no_space();
    }
    let why = e.get_ref().and_then(|w| w.downcast_ref::<tar::Why>()).map_or_else(|| Say::name(e.to_string()), |w| w.0.clone());
    say!(
        de: "Das Update hat nicht geklappt. Der Rahmen läuft mit der bisherigen Version weiter. ({})",
        en: "The update didn’t work. The frame keeps running the previous version. ({})";
        why.de
    )
}

impl SignedUpdater {
    pub fn new(config: Config, fetch: Box<dyn Fetch>, restart: Box<dyn FnMut() + Send>) -> Self {
        SignedUpdater { config, fetch, probe: Box::new(run_version), restart, cut: Box::new(|_| false) }
    }

    fn at(&mut self, step: Step) -> Result<(), Say> {
        if (self.cut)(step) {
            Err(say!(de: "Abbruch nach {step:?}", en: "Stopped after {step:?}"))
        } else {
            Ok(())
        }
    }

    fn versions(&self) -> PathBuf {
        self.config.root.join("versions")
    }

    fn rejected(&self, version: &str) -> bool {
        fs::read_to_string(self.config.root.join("failed"))
            .is_ok_and(|t| t.lines().any(|l| l.trim() == version))
    }

    /// Die eingespielte Version, sofern ihr Programm noch da ist.
    fn installed(&self) -> Option<String> {
        linked(&self.config.root, "current").filter(|c| {
            fs::metadata(self.versions().join(c).join("eink")).is_ok_and(|m| m.is_file() && m.len() > 0)
        })
    }

    /// Neuer als das laufende Programm und als die eingespielte Version. Beide
    /// unterscheiden sich, wenn gerade die Grundversion läuft.
    fn wanted(&self, version: &str) -> bool {
        newer(version, &self.config.current)
            && !self.rejected(version)
            && self.installed().is_none_or(|c| newer(version, &c))
    }

    /// Reste früherer Versuche und alle Versionen außer der laufenden und der
    /// vorigen.
    fn clean(&self) -> io::Result<()> {
        let keep = [linked(&self.config.root, "current"), linked(&self.config.root, "previous")];
        for entry in fs::read_dir(self.versions())? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if keep.iter().flatten().any(|k| *k == name) || name == self.config.current {
                continue;
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    fn download(&mut self, info: &UpdateInfo, to: &Path) -> Result<(), Say> {
        let mut from = self.fetch.open(&info.url)?;
        let mut file = File::create(to).map_err(io_text)?;
        let n = io::copy(&mut (&mut from).take(info.size + 1), &mut file).map_err(io_text)?;
        if n != info.size {
            return Err(say!(de: "Die Datei kam nicht vollständig an.", en: "The file didn’t arrive completely."));
        }
        file.sync_all().map_err(io_text)
    }

    /// Gilt die Unterschrift eines der beiden Schlüssel für genau diese
    /// Angaben, dieses Bauziel und den eingestellten Kanal?
    fn verify(&self, info: &UpdateInfo, key: [u8; 32]) -> Result<(), Say> {
        let message = signed_message(info, &self.config.target, self.config.channel);
        let signature = unhex(&info.signature).and_then(|b| Signature::from_slice(&b).ok());
        let good = signature.is_some_and(|s| {
            [Some(key), self.config.next_key].into_iter().flatten().any(|k| PublicKey::new(k).verify(&message, &s).is_ok())
        });
        good.then_some(()).ok_or_else(|| say!(de: "Die Unterschrift des Updates stimmt nicht.", en: "The update’s signature doesn’t match."))
    }

    fn unpack(archive: &Path, into: &Path) -> Result<(), Say> {
        fs::create_dir(into).map_err(io_text)?;
        let gz = GzDecoder::new(File::open(archive).map_err(io_text)?);
        let mut tar = tar::Reader::new(gz);
        let mut total = 0;
        while let Some(entry) = tar.next().map_err(io_text)? {
            total += entry.size;
            if total > MAX_UNPACKED {
                return Err(say!(de: "Das Update ist zu groß.", en: "The update is too large."));
            }
            let path = into.join(&entry.name);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(io_text)?;
            }
            let mode = if entry.name == "eink" { 0o755 } else { 0o644 };
            let mut file =
                OpenOptions::new().write(true).create_new(true).mode(mode).open(&path).map_err(io_text)?;
            file.set_permissions(fs::Permissions::from_mode(mode)).map_err(io_text)?;
            io::copy(&mut tar, &mut file).map_err(io_text)?;
            file.sync_all().map_err(io_text)?;
            if let Some(dir) = path.parent() {
                sync_dir(dir).map_err(io_text)?;
            }
        }
        if !into.join("eink").is_file() {
            return Err(say!(de: "Im Update fehlt das Programm.", en: "The program is missing from the update."));
        }
        sync_dir(into).map_err(io_text)
    }

    fn steps(&mut self, info: &UpdateInfo) -> Result<(), Say> {
        let root = self.config.root.clone();
        // Fehlt sie (Karte beschädigt), läuft gerade die Grundversion und
        // richtet die Ordner mit diesem Update wieder ein.
        let current = self.installed();
        if current.is_some() && line(&root.join("pending")) == current {
            return Err(say!(de: "Die letzte Version wird noch geprüft. Bitte in ein paar Minuten noch einmal.", en: "The last version is still being checked. Please try again in a few minutes."));
        }
        fs::create_dir_all(self.versions()).map_err(io_text)?;
        self.clean().map_err(io_text)?;
        // Die vorige Version ist oben behalten; die neue darf nicht darauf liegen.
        if linked(&root, "previous").as_deref() == Some(&info.version) {
            if let Some(current) = &current {
                link(&root, "previous", current).map_err(io_text)?;
                self.clean().map_err(io_text)?;
            }
        }
        if free_bytes(&root).map_err(io_text)? < info.size.saturating_mul(4) + RESERVE {
            return Err(no_space());
        }
        self.at(Step::Cleaned)?;

        let archive = self.versions().join(".download");
        let staging = self.versions().join(".unpack");
        let done = self.fill(info, &archive, &staging);
        let _ = fs::remove_file(&archive);
        done?;
        let target = self.versions().join(&info.version);
        if target.exists() {
            fs::remove_dir_all(&target).map_err(io_text)?;
        }
        fs::rename(&staging, &target).map_err(io_text)?;
        sync_dir(&self.versions()).map_err(io_text)?;
        self.at(Step::Placed)?;

        if let Some(current) = &current {
            link(&root, "previous", current).map_err(io_text)?;
        }
        self.at(Step::PreviousSet)?;
        for stale in ["healthy", "attempts"] {
            match fs::remove_file(root.join(stale)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(io_text(e)),
                _ => {}
            }
        }
        // Vor dem Umschalten: Das Startskript verwirft `pending`, solange
        // `current` noch woanders hinzeigt, prüft aber nie zu wenig.
        write_file(&root.join("pending"), format!("{}\n", info.version).as_bytes()).map_err(io_text)?;
        self.at(Step::PendingSet)?;
        link(&root, "current", &info.version).map_err(io_text)?;
        self.at(Step::Switched)
    }

    /// Laden, prüfen, auspacken, ausprobieren.
    fn fill(&mut self, info: &UpdateInfo, archive: &Path, staging: &Path) -> Result<(), Say> {
        self.download(info, archive)?;
        self.at(Step::Downloaded)?;
        same_hash(info, archive)?;
        self.at(Step::Verified)?;
        Self::unpack(archive, staging)?;
        self.at(Step::Unpacked)?;
        (self.probe)(&staging.join("eink"), &info.version)?;
        self.at(Step::Probed)
    }

    fn valid(&self, info: &UpdateInfo) -> Result<(), Say> {
        if !valid_version(&info.version)
            || !info.url.starts_with("https://")
            || info.size == 0
            || info.size > MAX_ARCHIVE
            || info.sha256.len() != 64
        {
            return Err(say!(de: "Die Angaben zum Update sind unbrauchbar.", en: "The details about the update can’t be used."));
        }
        Ok(())
    }
}

impl Updater for SignedUpdater {
    fn check(&mut self) -> Result<Option<UpdateInfo>, Say> {
        let Some(key) = self.config.key else { return Ok(None) };
        let from = self.fetch.open(&self.config.manifest_url)?;
        let mut text = Vec::new();
        from.take(MAX_MANIFEST).read_to_end(&mut text).map_err(|e| Say::name(e.to_string()))?;
        let info: UpdateInfo = serde_json::from_slice(&text).map_err(|e| Say::name(e.to_string()))?;
        self.valid(&info)?;
        // Schon hier: Version und Hinweistext erscheinen in der Oberfläche.
        self.verify(&info, key)?;
        // Beleg für `eink-rescue`: Diese Version findet noch Updates.
        let _ = write_file(&self.config.root.join("checked"), b"");
        Ok(self.wanted(&info.version).then_some(info))
    }

    fn install(&mut self, info: &UpdateInfo) -> Result<(), Say> {
        let key = self.config.key.ok_or_else(|| say!(de: "Updates sind auf diesem Rahmen abgeschaltet.", en: "Updates are turned off on this frame."))?;
        self.valid(info)?;
        self.verify(info, key)?;
        if !self.wanted(&info.version) {
            return Err(say!(de: "Diese Version wird nicht installiert.", en: "This version won’t be installed."));
        }
        let done = self.steps(info);
        if done.is_ok() {
            (self.restart)();
        }
        done
    }
}

/// `eink --version` muss laufen und die Version nennen. So fällt ein falsches
/// Bauziel oder eine falsch beschriftete Datei vor dem Umschalten auf.
fn run_version(program: &Path, version: &str) -> Result<(), Say> {
    let broken = || say!(de: "Das neue Programm startet auf diesem Rahmen nicht.", en: "The new program doesn’t start on this frame.");
    let begin = Instant::now();
    // Startet nebenan gerade ein anderes Programm, hält es die frisch
    // geschriebene Datei noch kurz offen (ETXTBSY). Das ist kein Fehler.
    let mut child = loop {
        let started = Command::new(program)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        match started {
            Ok(child) => break child,
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && begin.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return Err(broken()),
        }
    };
    loop {
        match child.try_wait().map_err(|_| broken())? {
            Some(status) if status.success() => break,
            Some(_) => return Err(broken()),
            None if begin.elapsed() > Duration::from_secs(60) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(broken());
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    let mut out = String::new();
    if let Some(pipe) = child.stdout.take() {
        pipe.take(4096).read_to_string(&mut out).map_err(|_| broken())?;
    }
    if out.split_whitespace().any(|w| w == version) {
        Ok(())
    } else {
        Err(broken())
    }
}

/// Ist das geladene Archiv das unterschriebene?
fn same_hash(info: &UpdateInfo, file: &Path) -> Result<(), Say> {
    let mut file = File::open(file).map_err(io_text)?;
    let mut sum = Context::new(&SHA256);
    let mut buf = vec![0u8; 64 << 10];
    loop {
        match file.read(&mut buf).map_err(io_text)? {
            0 => break,
            n => sum.update(&buf[..n]),
        }
    }
    if unhex(&info.sha256).as_deref() == Some(sum.finish().as_ref()) {
        Ok(())
    } else {
        Err(say!(de: "Die geladene Datei ist nicht das angekündigte Update.", en: "The downloaded file isn’t the announced update."))
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}
