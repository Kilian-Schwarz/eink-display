//! Dateien in Stücken nach `cache/sync/<sha256>.part`. Die Dateilänge ist der
//! Stand; nach einem Abbruch geht es dort weiter.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crate::crypto::sha256_file;
use crate::wire::CHUNK;

const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

pub struct Blobs {
    dir: PathBuf,
    /// Fertig geprüfte Dateien. Zugleich die Sperre für jedes Schreiben.
    ready: Mutex<Vec<String>>,
    /// Prüfsummen nach Inode, Größe und Änderungszeit; überstehen Umbenennen.
    sums: Mutex<HashMap<(u64, u64, i64, i64), String>>,
}

pub fn valid_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Blobs {
    pub fn new(dir: PathBuf) -> Self {
        Blobs { dir, ready: Mutex::default(), sums: Mutex::default() }
    }

    /// Wirft liegen gebliebene Stücke weg.
    pub fn clean(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else { return };
        for e in entries.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|a| a > KEEP));
            if old && e.path().extension().is_some_and(|x| x == "part") {
                let _ = fs::remove_file(e.path());
            }
        }
    }

    pub fn path(&self, sha: &str) -> PathBuf {
        self.dir.join(format!("{sha}.part"))
    }

    fn have_locked(&self, ready: &mut Vec<String>, sha: &str, size: u64) -> io::Result<u64> {
        let path = self.path(sha);
        let len = match fs::metadata(&path) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                ready.retain(|s| s != sha);
                return Ok(0);
            }
            Err(e) => return Err(e),
        };
        if len < size || ready.iter().any(|s| s == sha) {
            return Ok(len);
        }
        if len == size && sha256_file(&path)? == sha {
            File::open(&path)?.sync_all()?;
            ready.push(sha.into());
            return Ok(len);
        }
        // Falsch übertragen oder nach einem Stromausfall beschädigt.
        log::warn!("übertragene Datei passt nicht zur Prüfsumme, beginne neu");
        fs::remove_file(&path)?;
        Ok(0)
    }

    /// So viel liegt schon da; bei voller Länge ist die Summe geprüft.
    pub fn have(&self, sha: &str, size: u64) -> io::Result<u64> {
        self.have_locked(&mut lock(&self.ready), sha, size)
    }

    pub fn complete(&self, sha: &str, size: u64) -> bool {
        self.have(sha, size).is_ok_and(|n| n == size)
    }

    /// Hängt ein Stück an und liefert den neuen Stand. Passt `offset` nicht,
    /// bleibt alles, wie es ist.
    pub fn append(&self, sha: &str, size: u64, offset: u64, data: &[u8]) -> io::Result<u64> {
        let mut ready = lock(&self.ready);
        let have = self.have_locked(&mut ready, sha, size)?;
        if have != offset || data.is_empty() || have + data.len() as u64 > size {
            return Ok(have);
        }
        fs::create_dir_all(&self.dir)?;
        let mut f = OpenOptions::new().append(true).create(true).mode(0o600).open(self.path(sha))?;
        f.write_all(data)?;
        drop(f);
        self.have_locked(&mut ready, sha, size)
    }

    /// Legt eine Kopie einer eigenen Datei als fertigen Blob ab.
    pub fn adopt(&self, from: &Path, sha: &str) -> io::Result<()> {
        let mut ready = lock(&self.ready);
        fs::create_dir_all(&self.dir)?;
        let to = self.path(sha);
        fs::copy(from, &to)?;
        File::open(&to)?.sync_all()?;
        ready.push(sha.into());
        Ok(())
    }

    /// Fertige Datei für den `n`-ten Auftrag mit diesem Inhalt. Die erste ist
    /// der Blob selbst, weitere sind Kopien. Nach einem Stromausfall kann der
    /// Blob schon verschoben sein, die Kopien liegen dann noch da.
    pub fn nth(&self, sha: &str, n: usize) -> Option<PathBuf> {
        let blob = self.path(sha);
        if n == 0 {
            return blob.exists().then_some(blob);
        }
        let copy = self.dir.join(format!("{sha}-{n}.part"));
        if blob.exists() {
            let made = fs::copy(&blob, &copy).and_then(|_| File::open(&copy)?.sync_all());
            if let Err(e) = made {
                log::error!("Kopie eines Bilds: {e}");
                let _ = fs::remove_file(&copy);
            }
        }
        copy.exists().then_some(copy)
    }

    /// Nach dem Übernehmen ist die Datei umbenannt.
    pub fn forget(&self, sha: &str) {
        lock(&self.ready).retain(|s| s != sha);
    }

    /// Prüfsumme einer Datei im Bestand; gerechnet wird je Datei einmal.
    pub fn sum(&self, path: &Path) -> io::Result<String> {
        let m = fs::metadata(path)?;
        let id = (m.ino(), m.len(), m.mtime(), m.mtime_nsec());
        if let Some(s) = lock(&self.sums).get(&id) {
            return Ok(s.clone());
        }
        let sum = sha256_file(path)?;
        lock(&self.sums).insert(id, sum.clone());
        Ok(sum)
    }

    pub fn read(path: &Path, offset: u64) -> io::Result<(Vec<u8>, bool)> {
        let mut f = File::open(path)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(offset))?;
        let mut data = Vec::new();
        f.take(CHUNK as u64).read_to_end(&mut data)?;
        let end = offset + data.len() as u64 >= len;
        Ok((data, end))
    }
}
