//! Kleine Vorschaubilder der Seiten und aufbereitete Fotos auf der Karte.
//!
//! Alles hier darf jederzeit fehlen und entsteht dann neu. Darum wird nichts
//! einzeln auf die Karte gezwungen (`fsync`), das Betriebssystem bündelt die
//! Schreibvorgänge. Nach einem Stromausfall halb Geschriebenes fällt beim Lesen auf.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;
use std::{fs, io};

use eink_core::{Change, Thumb};

/// Bilder einzelner Fotos und früherer Fassungen; Seiten behalten ihres immer.
const MAX_OTHERS: usize = 150;
/// Aufbereitete Fotos, je Vollbild 384 KB.
const MAX_PHOTOS: u64 = 40 << 20;
/// Darunter bleibt der Platz für Fotos des Nutzers.
const MIN_FREE_MB: u64 = 300;
const MAX_WANTED: usize = 60;
/// Letzte 12 Byte jeder PNG-Datei.
const PNG_END: &[u8] = b"\0\0\0\0IEND\xaeB`\x82";

/// Kennung dieses Programms: Nach einem Update kann dieselbe Seite anders
/// aussehen, auch wenn die Versionsnummer gleich blieb.
pub fn build() -> &'static str {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| {
        let meta = std::env::current_exe().and_then(fs::metadata);
        let (len, at) = meta.map_or((0, 0), |m| {
            let at = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
            (m.len(), at.map_or(0, |d| d.as_secs()))
        });
        format!("{}-{len:x}-{at:x}", env!("CARGO_PKG_VERSION"))
    })
}

pub fn fnv(parts: &[&[u8]]) -> u64 {
    parts
        .iter()
        // Trenner, damit "ab","c" etwas anderes ergibt als "a","bc".
        .flat_map(|p| p.iter().copied().chain([0xff]))
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Inhalt einer Seite (`key`) und Tag, für den das Bild gilt; 0 = jeder Tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub key: u64,
    pub day: u32,
}

impl Stamp {
    fn parse(s: &str) -> Option<Self> {
        let (key, day) = s.split_once('-')?;
        Some(Stamp { key: u64::from_str_radix(key, 16).ok()?, day: day.parse().ok()? })
    }

    pub fn matches(self, key: u64, today: u32) -> bool {
        self.key == key && (self.day == 0 || self.day == today)
    }
}

impl std::fmt::Display for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:016x}-{}", self.key, self.day)
    }
}

struct Item {
    stamp: Stamp,
    fresh: bool,
    used: u64,
}

/// Verzeichnis `cache/pages`. Seite und Stempel stehen im Dateinamen, es gibt
/// kein Register, das mitgeschrieben werden müsste.
pub struct Thumbs {
    dir: PathBuf,
    items: BTreeMap<String, Item>,
    wanted: VecDeque<String>,
    counter: u64,
}

impl Thumbs {
    pub fn open(cache: &Path) -> Self {
        let dir = cache.join("pages");
        if let Err(e) = fs::create_dir_all(&dir) {
            log::warn!("{}: {e}", dir.display());
        }
        let mut t = Thumbs { dir, items: BTreeMap::new(), wanted: VecDeque::new(), counter: 0 };
        let mut files: Vec<_> = fs::read_dir(&t.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e))
            .collect();
        files.sort_by_key(|(at, _)| *at);
        for (_, e) in files {
            let name = e.file_name().to_string_lossy().into_owned();
            let parsed = name.strip_suffix(".png").and_then(|n| {
                let (page, stamp) = n.rsplit_once('.')?;
                Some((decode(page)?, Stamp::parse(stamp)?))
            });
            match parsed {
                Some((page, stamp)) => t.insert(&page, stamp, false),
                None => drop(fs::remove_file(e.path())),
            }
        }
        t
    }

    fn insert(&mut self, page: &str, stamp: Stamp, fresh: bool) {
        self.counter += 1;
        let new = Item { stamp, fresh, used: self.counter };
        if let Some(old) = self.items.insert(page.into(), new) {
            if old.stamp != stamp {
                let _ = fs::remove_file(self.path(page, old.stamp));
            }
        }
    }

    fn path(&self, page: &str, stamp: Stamp) -> PathBuf {
        self.dir.join(format!("{}.{stamp}.png", encode(page)))
    }

    pub fn stamp(&self, page: &str) -> Option<Stamp> {
        self.items.get(page).map(|i| i.stamp)
    }

    pub fn set_fresh(&mut self, page: &str, fresh: bool) {
        if let Some(i) = self.items.get_mut(page) {
            i.fresh = fresh;
        }
    }

    /// Eine Änderung: Ob die Bilder noch stimmen, prüft die Engine.
    pub fn doubt(&mut self, page: Option<&str>) {
        match page {
            Some(p) => self.set_fresh(p, false),
            None => self.items.values_mut().for_each(|i| i.fresh = false),
        }
    }

    pub fn doubt_change(&mut self, what: &Change) {
        match what {
            Change::Design(id) => self.doubt(Some(&format!("design:{id}"))),
            Change::Plan => {}
            _ => self.doubt(None),
        }
    }

    pub fn list(&self) -> BTreeMap<String, Thumb> {
        self.items
            .iter()
            .map(|(k, i)| (k.clone(), Thumb { v: i.stamp.to_string(), fresh: i.fresh }))
            .collect()
    }

    /// Merkt sich Seiten, auf die gerade jemand schaut. `true`: Es gibt etwas zu tun.
    pub fn want(&mut self, pages: &[String]) -> bool {
        let mut new = false;
        for p in pages.iter().take(MAX_WANTED) {
            let known = known_kind(p) && p.len() < 400;
            if known && !self.items.get(p).is_some_and(|i| i.fresh) && !self.wanted.contains(p) {
                self.wanted.push_back(p.clone());
                new = true;
            }
        }
        while self.wanted.len() > MAX_WANTED {
            self.wanted.pop_front();
        }
        new
    }

    pub fn next_wanted(&mut self) -> Option<String> {
        self.wanted.pop_front()
    }

    /// Datei zum Ausliefern. Eine beschädigte verschwindet und entsteht neu.
    pub fn file(&mut self, page: &str) -> Option<(String, PathBuf)> {
        self.counter += 1;
        let used = self.counter;
        let item = self.items.get_mut(page)?;
        item.used = used;
        let stamp = item.stamp;
        let path = self.path(page, stamp);
        if whole(&path) {
            return Some((stamp.to_string(), path));
        }
        self.remove(page);
        None
    }

    pub fn store(&mut self, page: &str, stamp: Stamp, png: &[u8]) {
        let path = self.path(page, stamp);
        if let Err(e) = write_lazy(&path, png) {
            log::warn!("Vorschaubild: {e}");
            return;
        }
        self.insert(page, stamp, true);
        self.trim();
    }

    pub fn remove(&mut self, page: &str) {
        if let Some(i) = self.items.remove(page) {
            let _ = fs::remove_file(self.path(page, i.stamp));
        }
    }

    /// Räumt Bilder gelöschter Seiten samt früherer Fassungen weg.
    pub fn retain_designs(&mut self, ids: &[String]) {
        let there = |id: &str| ids.iter().any(|i| i == id);
        let gone: Vec<String> = self
            .items
            .keys()
            .filter(|k| match k.split_once(':') {
                Some(("design", id)) => !there(id),
                Some(("version", v)) => v.split_once('/').is_none_or(|(id, _)| !there(id)),
                _ => false,
            })
            .cloned()
            .collect();
        for k in gone {
            self.remove(&k);
        }
    }

    /// Hält die Obergrenze ein; am längsten nicht Benutztes geht zuerst.
    fn trim(&mut self) {
        let mut others: Vec<(u64, String)> = self
            .items
            .iter()
            .filter(|(k, _)| !k.starts_with("design:"))
            .map(|(k, i)| (i.used, k.clone()))
            .collect();
        others.sort();
        let extra = others.len().saturating_sub(MAX_OTHERS);
        for (_, k) in &others[..extra] {
            self.remove(k);
        }
    }
}

fn known_kind(page: &str) -> bool {
    page == "builtin" || ["design:", "photo:", "version:"].iter().any(|p| page.starts_with(p))
}

fn whole(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let go = || -> io::Result<bool> {
        let mut f = fs::File::open(path)?;
        let mut end = [0; 12];
        f.seek(SeekFrom::End(-12))?;
        f.read_exact(&mut end)?;
        Ok(end == *PNG_END)
    };
    go().unwrap_or(false)
}

fn write_lazy(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let r = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, path));
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// Umkehrbar und sicher als Dateiname.
fn encode(page: &str) -> String {
    let mut out = String::new();
    for b in page.bytes() {
        if b.is_ascii_alphanumeric() || b"-_".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02x}"));
        }
    }
    // Dateinamen dürfen 255 Byte haben. Gekürzte gelten nur bis zum Neustart.
    if out.len() > 200 { format!("%lang{:016x}", fnv(&[page.as_bytes()])) } else { out }
}

fn decode(name: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut it = name.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok().filter(|p| known_kind(p))
}

/// Aufbereitete Fotos in `cache/photos/<programm>/`.
pub struct Prepared {
    dir: PathBuf,
}

impl Prepared {
    pub fn open(cache: &Path) -> Self {
        let root = cache.join("photos");
        let mine = format!("{:016x}", fnv(&[build().as_bytes()]));
        for e in fs::read_dir(&root).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy() != mine {
                let _ = fs::remove_dir_all(e.path());
            }
        }
        let dir = root.join(mine);
        if let Err(e) = fs::create_dir_all(&dir) {
            log::warn!("{}: {e}", dir.display());
        }
        Prepared { dir }
    }

    fn path(&self, key: &str) -> PathBuf {
        let k = key.as_bytes();
        self.dir.join(format!("{:016x}{:016x}", fnv(&[k]), fnv(&[b"2", k])))
    }

    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.path(key);
        let mut data = fs::read(&path).ok()?;
        let body = data.len().saturating_sub(4);
        if data.len() > 4 && data[body..] == sum(&data[..body]).to_le_bytes() {
            data.truncate(body);
            return Some(data);
        }
        let _ = fs::remove_file(path);
        None
    }

    pub fn put(&self, key: &str, data: &[u8]) {
        if crate::serve::free_mb(&self.dir) < MIN_FREE_MB {
            return;
        }
        let mut all = Vec::with_capacity(data.len() + 4);
        all.extend_from_slice(data);
        all.extend_from_slice(&sum(data).to_le_bytes());
        if let Err(e) = write_lazy(&self.path(key), &all) {
            log::warn!("Fotozwischenspeicher: {e}");
        }
        self.trim(MAX_PHOTOS);
    }

    /// Das Älteste geht zuerst.
    fn trim(&self, max: u64) {
        let mut files: Vec<_> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.metadata().ok().map(|m| (m.modified().ok(), m.len(), e.path())))
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort();
        for (_, len, path) in files {
            if total <= max {
                break;
            }
            let _ = fs::remove_file(path);
            total -= len;
        }
    }
}

/// Prüfsumme, wortweise: Am Pi zählt jede Millisekunde.
fn sum(data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<4>();
    let step = |h: u32, w: u32| (h ^ w).wrapping_mul(0x0100_0193).rotate_left(5);
    let h = words.iter().fold(data.len() as u32 ^ 0x811c_9dc5, |h, w| step(h, u32::from_le_bytes(*w)));
    rest.iter().fold(h, |h, &b| step(h, u32::from(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("eink-thumbs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn png() -> Vec<u8> {
        eink_core::Frame::filled(8, 8, eink_core::PanelMode::Mono, 1).to_small_png()
    }

    #[test]
    fn index_survives_a_restart_and_drops_damaged_files() {
        let d = dir("neustart");
        let mut t = Thumbs::open(&d);
        let page = "photo:Größe 1.jpg";
        t.store(page, Stamp { key: 7, day: 0 }, &png());
        t.store("design:a", Stamp { key: 1, day: 20270101 }, &png());
        t.store("design:a", Stamp { key: 2, day: 20270102 }, &png());
        fs::write(d.join("pages/kaputt.png"), b"x").unwrap();

        let mut t = Thumbs::open(&d);
        assert_eq!(t.stamp(page), Some(Stamp { key: 7, day: 0 }));
        assert_eq!(t.stamp("design:a"), Some(Stamp { key: 2, day: 20270102 }));
        assert!(!t.list()["design:a"].fresh, "nach dem Start erst prüfen");
        assert_eq!(fs::read_dir(d.join("pages")).unwrap().count(), 2, "alte Fassung ist weg");

        // Stromausfall mitten im Schreiben: leere Datei.
        let (_, path) = t.file("design:a").unwrap();
        fs::write(&path, b"").unwrap();
        assert!(t.file("design:a").is_none());
        assert!(!path.exists() && t.stamp("design:a").is_none());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn old_pictures_make_room_but_pages_stay() {
        let d = dir("grenze");
        let mut t = Thumbs::open(&d);
        t.store("design:a", Stamp { key: 1, day: 0 }, &png());
        for i in 0..MAX_OTHERS + 5 {
            t.store(&format!("photo:{i}.jpg"), Stamp { key: 1, day: 0 }, &png());
            t.file("photo:0.jpg"); // wird immer wieder angesehen
        }
        assert!(t.stamp("design:a").is_some() && t.stamp("photo:0.jpg").is_some());
        assert!(t.stamp("photo:1.jpg").is_none());
        assert_eq!(fs::read_dir(d.join("pages")).unwrap().count(), MAX_OTHERS + 1);
        t.store("version:a/2027", Stamp { key: 1, day: 0 }, &png());
        t.retain_designs(&["b".into()]);
        assert!(t.stamp("design:a").is_none() && t.stamp("version:a/2027").is_none());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn prepared_photos_are_checked_and_limited() {
        let d = dir("fotos");
        let p = Prepared::open(&d);
        p.put("a", &[1, 2, 3, 4, 5]);
        assert_eq!(p.get("a").as_deref(), Some(&[1, 2, 3, 4, 5][..]));
        assert_eq!(p.get("b"), None);
        let path = p.path("a");
        let mut bytes = fs::read(&path).unwrap();
        bytes[2] = 9;
        fs::write(&path, bytes).unwrap();
        assert_eq!(p.get("a"), None);
        assert!(!path.exists());

        for k in ["a", "b", "c"] {
            p.put(k, &[0; 100]);
        }
        p.trim(220);
        assert_eq!(fs::read_dir(&p.dir).unwrap().count(), 2);

        // Andere Fassung des Programms: alles neu.
        let old = d.join("photos/alt");
        fs::create_dir_all(&old).unwrap();
        Prepared::open(&d);
        assert!(!old.exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn names_are_safe_and_reversible() {
        for p in ["design:a/../b", "photo:ä ö.%2e.jpg", "builtin", "version:x/2027-02-27T18-20-00"] {
            let e = encode(p);
            assert!(!e.contains(['/', '.', ':']), "{e}");
            assert_eq!(decode(&e).as_deref(), Some(p));
        }
        assert_eq!(decode("geheim"), None);
        assert!(encode(&format!("photo:{}", "ü".repeat(120))).len() < 200);
    }
}
