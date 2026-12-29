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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eink_core::{say, Say, UpdateInfo};
use eink_release::addresses::{self, AddressState, SignedAddresses};
use eink_release::{Checked, Client, Manifest, Offer, Outcome, PackageError, Sha256, SignedDelegation};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};

use crate::system::Updater;

pub const TARGET: &str = if cfg!(target_arch = "arm") {
    "armv6"
} else if cfg!(target_arch = "aarch64") {
    "aarch64"
} else {
    "x86_64"
};

/// Antworten größer als das gelten als Störung.
const MAX_RESPONSE: u64 = eink_release::MAX_RESPONSE as u64;
/// Gepackt und ausgepackt.
const MAX_ARCHIVE: u64 = 32 << 20;
const MAX_UNPACKED: u64 = 64 << 20;
/// So viel bleibt auf der Karte frei.
const RESERVE: u64 = 16 << 20;
/// Nach so vielen Fehlschlägen in Folge wird die Ersatzadresse gefragt …
const MIRROR_AFTER: u32 = 3;
/// … und außerdem in diesem Abstand, was auch immer die Adresse sagt.
const MIRROR_EVERY: u64 = 7 * 24 * 3600;
const GENERIC_NOTES: &str = "Neue Version verfügbar.";

/// Kanäle, wie sie in Adresse und Manifest stehen.
pub const STABLE: &str = "stable";
pub const PREVIEW: &str = "beta";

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

/// Ob `a` neuer ist als `b`, nach der Nummer des Releases. Unlesbares ist nie neuer.
pub fn newer(a: &str, b: &str) -> bool {
    let number = |v: &str| eink_release::number_of(v.split('+').next().unwrap_or_default());
    number(a) > number(b)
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
    /// Öffentliche Prüfschlüssel, aktiv und Reserve.
    pub keys: Vec<[u8; 32]>,
    pub app: String,
    pub component: String,
    pub arch: String,
    /// Kanal, der in der signierten Liste stehen muss.
    pub channel: &'static str,
    /// Startadressen. Sie bleiben letzter Rückfall, wenn die Adressdatei
    /// unbrauchbar ist oder keine ihrer Adressen antwortet.
    pub updates: Vec<String>,
    pub mirrors: Vec<String>,
    /// Nur für Tests: `http://` und die öffentlich bekannten Beispielschlüssel.
    pub insecure: bool,
}

impl Config {
    /// Knows no addresses and no keys, so it asks nobody. The program puts in
    /// its own (`eink-app/build.rs`).
    pub fn new(root: &Path, current: &str) -> Self {
        Config {
            root: root.into(),
            current: current.into(),
            keys: Vec::new(),
            app: String::new(),
            component: String::new(),
            arch: TARGET.into(),
            channel: STABLE,
            updates: Vec::new(),
            mirrors: Vec::new(),
            insecure: false,
        }
    }

    /// Kanal „Vorschau“ statt „stabil“.
    pub fn preview(mut self) -> Self {
        self.channel = PREVIEW;
        self
    }
}

/// Was sich der Updater zwischen zwei Suchen merkt (`update-state.json`).
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// Los für die Staffel, lokal gewürfelt, nie gesendet.
    secret: String,
    /// Fehlschläge der Updateadresse in Folge.
    failures: u32,
    /// Letzte Antwort der Ersatzadresse, Sekunden.
    mirror_at: u64,
}

/// Ein Angebot samt der Datei, aus der es kam.
type Found = (Offer, String);

pub struct SignedUpdater {
    config: Config,
    fetch: Box<dyn Fetch>,
    probe: Probe,
    restart: Box<dyn FnMut() + Send>,
    manual: bool,
    clock_unreliable: bool,
    /// Nur für Tests: `true` bricht nach dem Schritt ab wie ein Stromausfall.
    pub cut: Box<dyn FnMut(Step) -> bool + Send>,
}

fn bad_signature() -> Say {
    say!(de: "Die Unterschrift des Updates stimmt nicht.", en: "The update’s signature doesn’t match.")
}

fn unusable() -> Say {
    say!(de: "Die Angaben zum Update sind unbrauchbar.", en: "The details about the update can’t be used.")
}

fn withdrawn() -> Say {
    say!(de: "Die neue Version wurde zurückgezogen.", en: "The new version has been withdrawn.")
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

/// Ein Release des Servers braucht eine sichere Uhr, der Pi hat keine Batterie
/// dafür. „Später noch einmal“ ist nie endgültig, gemerkt wird dabei nichts.
fn clock_not_set() -> Say {
    say!(de: "Die Uhr des Rahmens ist noch nicht gestellt. Er versucht es später noch einmal.", en: "The frame’s clock isn’t set yet. It will try again later.")
}

fn not_yet() -> Say {
    say!(de: "Die neue Version lässt sich gerade nicht prüfen. Der Rahmen versucht es später noch einmal.", en: "The new version can’t be checked right now. The frame will try again later.")
}

fn wait_reason(why: eink_release::Reject) -> Option<Say> {
    match why {
        eink_release::Reject::Clock => Some(clock_not_set()),
        eink_release::Reject::DelegationTime => Some(not_yet()),
        _ => None,
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn append(list: &mut Vec<String>, more: &[String]) {
    for a in more {
        if !list.contains(a) {
            list.push(a.clone());
        }
    }
}

impl SignedUpdater {
    pub fn new(config: Config, fetch: Box<dyn Fetch>, restart: Box<dyn FnMut() + Send>) -> Self {
        SignedUpdater { config, fetch, probe: Box::new(run_version), restart, manual: false, clock_unreliable: false, cut: Box::new(|_| false) }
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

    fn get(&mut self, url: &str) -> Result<Vec<u8>, Say> {
        if !eink_release::is_allowed_url(url, self.config.insecure) {
            return Err(unusable());
        }
        let mut body = Vec::new();
        let from = self.fetch.open(url)?;
        from.take(MAX_RESPONSE + 1).read_to_end(&mut body).map_err(|e| Say::name(e.to_string()))?;
        if body.len() as u64 > MAX_RESPONSE {
            return Err(unusable());
        }
        Ok(body)
    }

    fn memory(&self) -> Memory {
        let text = fs::read(self.config.root.join("update-state.json")).unwrap_or_default();
        let mut memory: Memory = serde_json::from_slice(&text).unwrap_or_default();
        if memory.secret.is_empty() {
            let mut b = [0u8; 8];
            // Ohne Zufall bleibt das Los leer und für alle gleich; nur die Staffel litte.
            let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
            memory.secret = eink_release::hex(&b);
        }
        memory
    }

    fn remember(&self, memory: &Memory) {
        if let Ok(text) = serde_json::to_vec(memory) {
            let _ = write_file(&self.config.root.join("update-state.json"), &text);
        }
    }

    /// Die änderbare Adressdatei `addresses.json`. Sie liest auch die
    /// Grundversion, wenn `eink-rescue` sie startet.
    fn address_state(&self) -> AddressState {
        let file = fs::read(self.config.root.join("addresses.json")).ok();
        file.and_then(|b| serde_json::from_slice::<AddressState>(&b).ok())
            .filter(|s| !s.updates.is_empty())
            .unwrap_or_else(|| AddressState {
                updates: self.config.updates.clone(),
                mirrors: self.config.mirrors.clone(),
                ..AddressState::default()
            })
    }

    fn save_addresses(&self, state: &AddressState) {
        if let Ok(text) = serde_json::to_vec_pretty(state) {
            let _ = write_file(&self.config.root.join("addresses.json"), &text);
        }
    }

    /// Updateadressen und Ersatzadressen in der Reihenfolge, in der sie
    /// gefragt werden.
    fn candidates(&self, state: &AddressState) -> (Vec<String>, Vec<String>) {
        let mut updates = state.update_candidates();
        append(&mut updates, &self.config.updates);
        let mut mirrors = state.mirror_candidates();
        append(&mut mirrors, &self.config.mirrors);
        (updates, mirrors)
    }

    /// Where reports go: the update addresses. Empty without keys and addresses.
    pub fn addresses(&self) -> Vec<String> {
        if self.config.keys.is_empty() || self.config.updates.is_empty() {
            return Vec::new();
        }
        let (mut updates, _) = self.candidates(&self.address_state());
        updates.retain(|u| eink_release::is_allowed_url(u, self.config.insecure));
        updates
    }

    /// Holt das signierte Adressdokument. Nur eines mit höherer Nummer ändert
    /// die Liste; alles andere wird übergangen.
    fn refresh_addresses(&mut self, state: AddressState) -> AddressState {
        let (mut bases, mirrors) = self.candidates(&state);
        append(&mut bases, &mirrors);
        for base in bases {
            let url = format!("{base}{}", eink_release::addresses_path(&self.config.app));
            let Ok(body) = self.get(&url) else { continue };
            let Ok(signed) = serde_json::from_slice::<SignedAddresses>(&body) else { continue };
            let Ok(doc) = addresses::open(&signed, &self.config.keys, self.config.insecure) else { continue };
            if let Ok(new) = state.apply(&doc, &self.config.app, self.config.insecure) {
                self.save_addresses(&new);
                return new;
            }
        }
        state
    }

    /// Die neueste Vollmacht des Serverschlüssels, wie sie ankam. Der Client prüft
    /// sie bei jedem Lauf neu. Fehlt sie, gehen Updates trotzdem weiter.
    fn delegation(&self) -> Option<SignedDelegation> {
        let file = fs::read(self.config.root.join("delegation.json")).ok()?;
        serde_json::from_slice(&file).ok()
    }

    fn client(&self, secret: &str) -> Client {
        let c = &self.config;
        // Neuer als das laufende Programm und als die eingespielte Version. Beide
        // unterscheiden sich, wenn gerade die Grundversion läuft.
        let mut own = c.current.clone();
        if let Some(installed) = self.installed().filter(|i| newer(i, &own)) {
            own = installed;
        }
        let failed = fs::read_to_string(c.root.join("failed")).unwrap_or_default();
        Client {
            app: c.app.clone(),
            component: c.component.clone(),
            platform: "linux".into(),
            arch: c.arch.clone(),
            channel: c.channel.into(),
            own_number: eink_release::number_of(&own).unwrap_or(0),
            keys: c.keys.clone(),
            allow_test_keys: c.insecure,
            secret: secret.into(),
            os_version: None,
            runtime_version: None,
            blocked: failed.lines().filter_map(|l| eink_release::number_of(l.trim())).collect(),
            require_signed_notes: true,
            security_only: false,
            // Rahmen brauchen keine Lizenz.
            licensed: false,
            updates_until: None,
            delegation: self.delegation(),
            clock_unreliable: self.clock_unreliable,
            sha256: eink_release::sha256,
        }
    }

    /// Eine Antwort lesen. Eine Quelle mit falscher Unterschrift oder
    /// unbrauchbaren Angaben zählt wie eine gestörte.
    fn read_offers(&mut self, client: &Client, url: &str, step: Option<u64>) -> Result<Vec<Offer>, Say> {
        let body = self.get(url)?;
        let mut client = Client { delegation: self.delegation(), ..client.clone() };
        if client.learn(&body) {
            if let Some(text) = client.delegation.as_ref().and_then(|d| serde_json::to_vec(d).ok()) {
                let _ = write_file(&self.config.root.join("delegation.json"), &text);
            }
        }
        let offers = eink_release::parse_response(&body).map_err(|_| unusable())?;
        if let Outcome::Nothing(Some(why)) = client.select(&offers, now(), step) {
            if why == eink_release::Reject::DelegationTime {
                return Err(not_yet());
            }
            if why.is_fault() {
                use eink_release::Reject as R;
                let signature = matches!(why, R::Signature | R::UnknownKey | R::TestKey);
                return Err(if signature { bad_signature() } else { unusable() });
            }
        }
        for o in &offers {
            let manifest = client.check(o, now(), step).ok().map(|c| c.manifest);
            if manifest.is_some_and(|m| !acceptable(&m, &o.notes)) {
                return Err(unusable());
            }
        }
        Ok(offers)
    }

    /// Erste brauchbare Antwort einer Liste von Adressen.
    fn ask(&mut self, client: &Client, bases: &[String], paths: &[String], step: Option<u64>) -> Result<(String, Vec<Found>), Say> {
        let mut last = say!(de: "Der Updateserver ist gerade nicht erreichbar.", en: "The update server can’t be reached right now.");
        for base in bases {
            for path in paths {
                let url = format!("{base}{path}");
                match self.read_offers(client, &url, step) {
                    Ok(offers) => return Ok((base.clone(), offers.into_iter().map(|o| (o, url.clone())).collect())),
                    Err(e) => last = e,
                }
            }
        }
        Err(last)
    }

    fn search(&mut self) -> Result<Option<UpdateInfo>, Say> {
        let mut memory = self.memory();
        let state = self.address_state();
        let mut state = self.refresh_addresses(state);
        let client = self.client(&memory.secret);
        let (updates, mirrors) = self.candidates(&state);
        let parts = (client.app.clone(), client.component.clone(), client.arch.clone(), client.channel.clone());
        let (app, component, arch, channel) = (&parts.0, &parts.1, &parts.2, &parts.3);
        let current = [eink_release::current_path(app, component, "linux", arch, channel)];

        let mut offers = Vec::new();
        let mut answered = Vec::new();
        let mut error = None;
        match self.ask(&client, &updates, &current, None) {
            Ok((base, found)) => {
                memory.failures = 0;
                answered.push(base);
                offers.extend(found);
            }
            Err(e) => {
                memory.failures = memory.failures.saturating_add(1);
                error = Some(e);
            }
        }
        let down = error.is_some() && (self.manual || memory.failures >= MIRROR_AFTER);
        if down || now().abs_diff(memory.mirror_at) >= MIRROR_EVERY {
            // Ist der aktuelle Stand dort gelöscht, liegt noch der vorige da.
            let paths = [current[0].clone(), eink_release::previous_path(app, component, "linux", arch, channel)];
            if let Ok((base, found)) = self.ask(&client, &mirrors, &paths, None) {
                memory.mirror_at = now();
                answered.push(base);
                offers.extend(found);
            }
        }
        self.remember(&memory);
        if answered.is_empty() {
            return Err(error.unwrap_or_else(unusable));
        }
        let genuine = |base: &&String| offers.iter().any(|(o, url)| url.starts_with(base.as_str()) && client.check(o, now(), None).map_or_else(|why| !why.is_fault(), |_| true));
        let confirmed = answered.iter().filter(genuine).fold(state.clone(), |s, base| s.confirmed(base));
        if confirmed != state {
            self.save_addresses(&confirmed);
            state = confirmed;
        }

        let list: Vec<Offer> = offers.iter().map(|(o, _)| o.clone()).collect();
        let (updates, mirrors) = self.candidates(&state);
        let mut bases = answered;
        append(&mut bases, &updates);
        append(&mut bases, &mirrors);
        // Was eben gelernt wurde, gilt schon für diese Auswahl.
        let client = Client { delegation: self.delegation(), ..client.clone() };
        let outcome = client.resolve(&list, now(), |n| {
            let path = [eink_release::step_path(app, component, "linux", arch, channel, n)];
            let (_, found) = self.ask(&client, &bases, &path, Some(n)).ok()?;
            let step = found.iter().map(|(o, _)| o.clone()).collect();
            offers.extend(found);
            Some(step)
        });
        // Beleg für `eink-rescue`: Diese Version findet noch Updates. Nur nach
        // einer gültigen Unterschrift.
        let signed = list.iter().any(|o| client.check(o, now(), None).map_or_else(|why| !why.is_fault(), |_| true));
        if signed {
            let _ = write_file(&self.config.root.join("checked"), b"");
        }
        match outcome {
            Outcome::Install(c) => {
                let source = offers.iter().find(|(o, _)| *o == c.offer).map_or_else(String::new, |f| f.1.clone());
                Ok(Some(info(*c, source)))
            }
            Outcome::Nothing(Some(eink_release::Reject::Step)) => Err(say!(de: "Ein nötiger Zwischenschritt fehlt.", en: "A version in between is missing.")),
            Outcome::Nothing(Some(why)) => wait_reason(why).map_or(Ok(None), Err),
            _ => Ok(None),
        }
    }

    /// Direkt vor dem Einspielen: Bietet dieselbe Quelle genau das noch an?
    fn confirm(&mut self, wanted: &UpdateInfo) -> Result<UpdateInfo, Say> {
        let mut client = self.client(&self.memory().secret);
        let step = wanted.source.contains("/v1/step/").then(|| {
            serde_json::from_str::<Manifest>(&wanted.manifest).map_or(0, |m| m.number)
        });
        let offers = self.read_offers(&client, &wanted.source, step)?;
        client.delegation = self.delegation();
        let offer = offers
            .iter()
            .find(|o| o.manifest == wanted.manifest && o.signature == wanted.signature && o.key_id == wanted.key_id)
            .ok_or_else(withdrawn)?;
        let checked = client.check(offer, now(), step).map_err(|why| wait_reason(why).unwrap_or_else(|| say!(de: "Diese Version wird nicht installiert.", en: "This version won’t be installed.")))?;
        if checked.manifest.min_number > client.own_number {
            return Err(say!(de: "Vorher ist ein Zwischenschritt nötig.", en: "Another version has to be installed first."));
        }
        if !acceptable(&checked.manifest, &offer.notes) {
            return Err(unusable());
        }
        Ok(info(checked, wanted.source.clone()))
    }

    /// Orte der Reihe nach, bis eine Datei in Größe und Prüfsumme stimmt.
    fn download(&mut self, info: &UpdateInfo, to: &Path) -> Result<(), Say> {
        let mut places = info.locations.clone();
        if let Some((base, _)) = info.source.split_once("/v1/") {
            append(&mut places, &[format!("{base}{}", eink_release::package_path(&info.sha256))]);
        }
        // Die Orte stehen nicht in der Unterschrift. Danach kommen deshalb die
        // Ersatzadressen; geprüft werden ohnehin die Bytes.
        let (_, mirrors) = self.candidates(&self.address_state());
        let package = eink_release::package_path(&info.sha256);
        append(&mut places, &mirrors.iter().map(|b| format!("{b}{package}")).collect::<Vec<_>>());
        let mut last = say!(de: "Die Datei kam nicht vollständig an.", en: "The file didn’t arrive completely.");
        for url in places.iter().filter(|u| eink_release::is_allowed_url(u, self.config.insecure)) {
            let from = match self.fetch.open(url) {
                Ok(from) => from,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            let mut file = File::create(to).map_err(io_text)?;
            match eink_release::copy_package(from, &mut file, info.size, &info.sha256, Sha256::default()) {
                Ok(()) => return file.sync_all().map_err(io_text),
                Err(PackageError::Io(e)) if e.raw_os_error() == Some(libc::ENOSPC) => return Err(io_text(e)),
                Err(PackageError::Io(e)) => last = io_text(e),
                Err(PackageError::Hash) => last = say!(de: "Die geladene Datei ist nicht das angekündigte Update.", en: "The downloaded file isn’t the announced update."),
                Err(_) => last = say!(de: "Die Datei kam nicht vollständig an.", en: "The file didn’t arrive completely."),
            }
        }
        Err(last)
    }

    /// Is `program`, version `version`, exactly what the update service has
    /// released with a valid signature? Installs nothing; the folder of this
    /// updater is a throwaway one with a very old `current`.
    pub fn released(&mut self, version: &str, program: &Path) -> Result<(), Say> {
        let no = || say!(de: "Diese Version ist noch nicht freigegeben.", en: "This version hasn’t been released yet.");
        let info = self.check()?.filter(|i| i.version == version).ok_or_else(no)?;
        let (archive, dir) = (self.config.root.join("package"), self.config.root.join("unpacked"));
        self.download(&info, &archive)?;
        Self::unpack(&archive, &dir)?;
        let same = fs::read(dir.join("eink")).and_then(|a| fs::read(program).map(|b| a == b)).map_err(io_text)?;
        same.then_some(()).ok_or_else(|| say!(de: "Freigegeben ist ein anderes Programm mit derselben Version.", en: "A different program with the same version has been released."))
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
        // Größe und Prüfsumme prüft schon das Laden.
        self.download(info, archive)?;
        self.at(Step::Downloaded)?;
        self.at(Step::Verified)?;
        Self::unpack(archive, staging)?;
        self.at(Step::Unpacked)?;
        (self.probe)(&staging.join("eink"), &info.version)?;
        self.at(Step::Probed)
    }

}

impl Updater for SignedUpdater {
    fn check(&mut self) -> Result<Option<UpdateInfo>, Say> {
        if self.config.keys.is_empty() || self.config.updates.is_empty() {
            return Ok(None);
        }
        let found = self.search()?;
        Ok(found.filter(|i| self.wanted(&i.version)))
    }

    fn by_hand(&mut self) {
        self.manual = true;
    }

    fn clock_reliable(&mut self, yes: bool) {
        self.clock_unreliable = !yes;
    }

    fn install(&mut self, info: &UpdateInfo) -> Result<(), Say> {
        if self.config.keys.is_empty() || self.config.updates.is_empty() {
            return Err(say!(de: "Diese Version aktualisiert sich nicht selbst.", en: "This version doesn’t update itself."));
        }
        let info = self.confirm(info)?;
        if !self.wanted(&info.version) {
            return Err(say!(de: "Diese Version wird nicht installiert.", en: "This version won’t be installed."));
        }
        let done = self.steps(&info);
        if done.is_ok() {
            (self.restart)();
        }
        done
    }
}

/// Was der Rahmen über die allgemeinen Regeln hinaus verlangt.
/// Ein Hinweistext ist beim Rahmen nur signiert erlaubt (`notes_sha256`). Ein
/// Release ganz ohne Text braucht die Prüfsumme nicht.
fn acceptable(m: &Manifest, notes: &str) -> bool {
    valid_version(&m.version) && m.size <= MAX_ARCHIVE && (m.notes_sha256.is_some() || notes.is_empty())
}

fn info(c: Checked, source: String) -> UpdateInfo {
    let urgent = c.manifest.kind == "security" || c.offer.required_from.is_some_and(|t| now() >= t);
    UpdateInfo {
        version: c.manifest.version,
        notes: c.notes.unwrap_or_else(|| GENERIC_NOTES.into()),
        size: c.manifest.size,
        sha256: c.manifest.sha256,
        manifest: c.offer.manifest,
        key_id: c.offer.key_id,
        signature: c.offer.signature,
        source,
        locations: c.offer.locations,
        urgent,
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
