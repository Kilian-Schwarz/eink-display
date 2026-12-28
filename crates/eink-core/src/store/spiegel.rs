//! „Nur das Gezeigte“: was ein anderer Rahmen vorgibt, getrennt von allem
//! Eigenen in `data/spiegel`. Fotos, Alben, Suche und Sicherung sehen es nicht.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::photos::remove_if_there;
use super::{fs, Store};
use crate::peer::{DeviceId, Shown};
use crate::{StoreError, Target};

const MOST_BYTES: u64 = 100 << 20;
const MOST_FILES: usize = 60;
const UNUSED: Duration = Duration::from_secs(14 * 24 * 3600);
const STAND: &str = "stand.json";

/// `data/spiegel/stand.json`: der letzte vollständig angekommene Stand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mirrored {
    pub from: DeviceId,
    pub at: Timestamp,
    pub shown: Shown,
    /// Das Folgen ist zu Ende, das Bild bleibt noch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Ended>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ended {
    pub at: Timestamp,
    /// Was der eigene Plan beim Beenden zeigen wollte. Will er etwas anderes, ist
    /// das nächste eigene Bild dran.
    #[serde(default)]
    pub own: Option<Target>,
}

fn sha_name(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Store {
    /// Partner mit „Nur das Gezeigte“. Eine eigene Datei: Ältere Programme lesen
    /// sie nicht und halten so einen Partner nie für „Alles gleich“.
    pub fn mirror_file(&self) -> Option<Vec<u8>> {
        std::fs::read(self.path("spiegel.json")).ok()
    }

    /// Enthält Schlüssel, daher nur für den Dienst lesbar. `None` löscht.
    pub fn set_mirror_file(&self, bytes: Option<&[u8]>) -> Result<(), StoreError> {
        let path = self.path("spiegel.json");
        match bytes {
            Some(b) => Ok(fs::write_atomic(&path, b, fs::SECRET)?),
            None => {
                remove_if_there(&path);
                fs::sync_dir(&path);
                Ok(())
            }
        }
    }

    fn mirror_dir(&self) -> PathBuf {
        self.path("spiegel")
    }

    pub fn mirrored(&self) -> Option<Mirrored> {
        serde_json::from_slice(&std::fs::read(self.mirror_dir().join(STAND)).ok()?).ok()
    }

    /// Ein vorgegebenes Bild oder eine Schrift, nach Prüfsumme benannt.
    pub fn mirror_path(&self, sha: &str) -> Option<PathBuf> {
        Some(self.mirror_dir().join(sha)).filter(|p| sha_name(sha) && p.is_file())
    }

    /// Erst die Dateien, dann der Stand: Ein Abbruch lässt den alten gelten.
    pub fn set_mirrored(&self, new: &Mirrored, files: &[(String, PathBuf)]) -> Result<(), StoreError> {
        let dir = self.mirror_dir();
        std::fs::create_dir_all(&dir)?;
        for (sha, from) in files.iter().filter(|(s, _)| sha_name(s)) {
            std::fs::rename(from, dir.join(sha))?;
        }
        for b in &new.shown.blobs {
            let path = self.mirror_path(&b.sha256).ok_or(StoreError::NotFound)?;
            // Die Änderungszeit sagt, wann es zuletzt gebraucht wurde.
            if let Err(e) = std::fs::File::open(&path).and_then(|f| f.set_modified(SystemTime::now())) {
                log::debug!("Spiegel: {e}");
            }
        }
        let bytes = serde_json::to_vec(new).map_err(|e| StoreError::Io(e.to_string()))?;
        fs::write_atomic(&dir.join(STAND), &bytes, fs::SECRET)?;
        self.tidy_mirror(new);
        Ok(())
    }

    /// Das Gezeigte bleibt immer, der Rest geht nach Alter.
    fn tidy_mirror(&self, now: &Mirrored) {
        let Ok(entries) = std::fs::read_dir(self.mirror_dir()) else { return };
        let mut files: Vec<(Duration, u64, String)> = entries
            .flatten()
            .filter_map(|e| {
                let (name, m) = (e.file_name().into_string().ok()?, e.metadata().ok()?);
                let age = m.modified().ok()?.elapsed().unwrap_or_default();
                sha_name(&name).then_some((age, m.len(), name))
            })
            .collect();
        files.sort();
        let kept = |name: &str| now.shown.blobs.iter().any(|b| b.sha256 == name);
        let (mut count, mut bytes) = (now.shown.blobs.len(), now.shown.blobs.iter().map(|b| b.size).sum::<u64>());
        for (age, size, name) in files.iter().filter(|(_, _, n)| !kept(n)) {
            count += 1;
            bytes += size;
            if *age > UNUSED || count > MOST_FILES || bytes > MOST_BYTES {
                remove_if_there(&self.mirror_dir().join(name));
            }
        }
    }

    /// Vermerkt das Ende des Folgens oder nimmt es zurück.
    pub fn end_mirrored(&self, ended: Option<Ended>) {
        let Some(mut m) = self.mirrored().filter(|m| m.ended != ended) else { return };
        m.ended = ended;
        let saved = serde_json::to_vec(&m).map_err(std::io::Error::from);
        if let Err(e) = saved.and_then(|b| fs::write_atomic(&self.mirror_dir().join(STAND), &b, fs::SECRET)) {
            log::error!("Spiegel: {e}");
        }
    }

    /// Das letzte Bild ist abgelöst.
    pub fn clear_mirrored(&self) {
        match std::fs::remove_dir_all(self.mirror_dir()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => log::warn!("Spiegel: {e}"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peer::BlobRef;

    #[test]
    fn the_shown_picture_stays_and_the_collection_is_untouched() {
        let dir = std::env::temp_dir().join(format!("eink-p2-spiegel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let before = store.sync_items().unwrap().len();
        let sha = |n: usize| format!("{n:064x}");
        let stand = |n: usize| Mirrored {
            ended: None,
            from: "00000000000000aa".into(),
            at: Timestamp::now(),
            shown: Shown { rev: n.to_string(), doc: serde_json::json!({}), blobs: vec![BlobRef { sha256: sha(n), size: 3 }] },
        };
        for n in 0..70 {
            let part = dir.join("teil");
            std::fs::write(&part, b"abc").unwrap();
            store.set_mirrored(&stand(n), &[(sha(n), part)]).unwrap();
        }
        let left = (0..70).filter(|n| store.mirror_path(&sha(*n)).is_some()).count();
        assert!(left <= MOST_FILES && store.mirror_path(&sha(69)).is_some(), "{left}");
        assert_eq!(store.set_mirrored(&stand(99), &[]).unwrap_err(), StoreError::NotFound, "Bild fehlt");
        assert_eq!(store.mirrored().unwrap().shown.rev, "69", "der alte Stand gilt weiter");
        assert!(store.mirror_path("../sync.json").is_none());
        assert_eq!(store.sync_items().unwrap().len(), before, "nichts davon in der Sammlung");
        store.clear_mirrored();
        assert!(store.mirrored().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
