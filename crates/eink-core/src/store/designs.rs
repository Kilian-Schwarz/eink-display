//! `designs/*.json`; frühere Fassungen siehe `versions.rs`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{fs, random_hex6, safe_name, HistoryEntry, HistoryPage, Store, StoreError};
use crate::design::{Canvas, Design, Element};

/// Eintrag der Designübersicht.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DesignCard {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub element_count: usize,
}

/// Fehlende Felder bleiben, wie sie sind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignPatch {
    pub name: Option<String>,
    pub elements: Option<Vec<Element>>,
    pub canvas: Option<Canvas>,
    pub keep_alive: Option<bool>,
    /// Stand (`updated_at`), von dem die Änderung ausging. Fehlt er, wird nicht geprüft.
    pub base: Option<Timestamp>,
}

/// Eine gelöschte Seite, deren Fassungen noch da sind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GonePage {
    pub id: String,
    pub name: String,
    /// Wann der letzte Stand abgelegt wurde.
    pub deleted_at: Timestamp,
    /// Zeitstempel dieses Stands, für das Vorschaubild.
    pub last: String,
    pub versions: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistorySnapshot {
    pub timestamp: String,
    #[serde(default)]
    pub description: String,
    pub saved_at: Timestamp,
    pub design: Design,
}

#[derive(Clone)]
pub(super) struct Item {
    pub(super) design: Arc<Design>,
    /// Ersatz für fehlende Zeitstempel alter Dateien.
    modified: Timestamp,
}

impl Item {
    fn updated(&self) -> Timestamp {
        given(self.design.updated_at).unwrap_or(self.modified)
    }
}

/// Go schreibt "nicht gesetzt" als Jahr 1.
fn given(t: Option<Timestamp>) -> Option<Timestamp> {
    t.filter(|t| *t > Timestamp::UNIX_EPOCH)
}

/// Dateiname ohne Endung → Design, im Speicher.
pub(super) struct Designs {
    write: Mutex<()>,
    items: RwLock<BTreeMap<String, Item>>,
}

impl Designs {
    pub fn load(dir: &Path, problems: &mut Vec<crate::Say>) -> Result<Self, StoreError> {
        let dir = dir.join("designs");
        let mut items = BTreeMap::new();
        let mut ids = HashSet::new();
        for name in json_names(&dir)? {
            let path = dir.join(format!("{name}.json"));
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    problems.push(crate::say!(de: "Seite {name} ließ sich nicht lesen: {e}", en: "Couldn’t read page {name}: {e}"));
                    continue;
                }
            };
            match Design::from_json(&bytes, &name) {
                Ok(mut design) => {
                    // Eine alte Kopierfunktion übernahm die ID des Originals.
                    if !ids.insert(design.id.clone()) {
                        design.id.clone_from(&name);
                        ids.insert(name.clone());
                    }
                    let item = Item {
                        design: Arc::new(design),
                        modified: fs::modified(&path),
                    };
                    items.insert(name, item);
                }
                Err(e) => {
                    log::error!("Design {name}: {e}");
                    let moved = fs::set_aside(&path).is_ok();
                    problems.push(if moved {
                        crate::say!(de: "Seite {name} ist beschädigt und wurde zur Seite gelegt", en: "Page {name} is damaged and was set aside")
                    } else {
                        crate::say!(de: "Seite {name} ist beschädigt", en: "Page {name} is damaged")
                    });
                }
            }
        }
        Ok(Designs {
            write: Mutex::new(()),
            items: RwLock::new(items),
        })
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, ()> {
        self.write.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn all(&self) -> BTreeMap<String, Item> {
        self.items
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn find(&self, id: &str) -> Result<(String, Arc<Design>), StoreError> {
        let items = self.items.read().unwrap_or_else(PoisonError::into_inner);
        items
            .iter()
            .find(|(_, i)| i.design.id == id)
            .map(|(name, i)| (name.clone(), i.design.clone()))
            .ok_or(StoreError::NotFound)
    }

    /// Sind mehrere aktiv, gilt das zuletzt geänderte; ist es keins, das erste.
    fn active(&self) -> Option<String> {
        let items = self.items.read().unwrap_or_else(PoisonError::into_inner);
        items
            .values()
            .filter(|i| i.design.active)
            .max_by_key(|i| i.updated())
            .or_else(|| items.values().next())
            .map(|i| i.design.id.clone())
    }
}

impl Store {
    /// Übersicht, zuletzt geändertes zuerst.
    pub fn designs(&self) -> Vec<DesignCard> {
        let active = self.active_id();
        let mut cards: Vec<DesignCard> = self
            .0
            .designs
            .all()
            .into_values()
            .map(|i| DesignCard {
                id: i.design.id.clone(),
                name: i.design.name.clone(),
                active: active.as_ref() == Some(&i.design.id),
                created_at: given(i.design.created_at).unwrap_or(i.modified),
                updated_at: i.updated(),
                element_count: i.design.elements.len(),
            })
            .collect();
        cards.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
        cards
    }

    pub fn design(&self, id: &str) -> Result<Arc<Design>, StoreError> {
        self.0.designs.find(id).map(|(_, d)| d)
    }

    /// Standarddesign.
    pub fn active_id(&self) -> Option<String> {
        self.0.designs.active()
    }

    pub fn create_design(
        &self,
        name: &str,
        elements: Vec<Element>,
        canvas: Canvas,
        now: Timestamp,
    ) -> Result<Design, StoreError> {
        if name.trim().is_empty() {
            return Err(StoreError::BadName);
        }
        let _guard = self.0.designs.lock();
        let stamp = now.strftime("%Y-%m-%d_%H-%M-%S").to_string();
        let mut design = Design::new(format!("design_{stamp}_{}", random_hex6()?), name);
        design.elements = elements;
        design.canvas = canvas;
        design.timestamp = stamp;
        design.created_at = Some(now);
        design.updated_at = Some(now);
        self.put(&design.id.clone(), design.clone())?;
        self.tidy_active()?;
        Ok(design)
    }

    /// Verlustfreie Kopie samt unbekannter Felder, ohne Verlauf und nicht
    /// aktiv.
    pub fn duplicate_design(
        &self,
        id: &str,
        name: &str,
        now: Timestamp,
    ) -> Result<Design, StoreError> {
        if name.trim().is_empty() {
            return Err(StoreError::BadName);
        }
        let _guard = self.0.designs.lock();
        let (_, source) = self.0.designs.find(id)?;
        let mut copy = Design::clone(&source);
        let stamp = now.strftime("%Y-%m-%d_%H-%M-%S").to_string();
        copy.id = format!("design_{stamp}_{}", random_hex6()?);
        copy.name = name.into();
        copy.version = 2;
        copy.active = false;
        copy.timestamp = stamp;
        copy.created_at = Some(now);
        copy.updated_at = Some(now);
        // Vor dem Schreiben: Sonst gälte die neue als die zuletzt geänderte.
        self.tidy_active()?;
        self.put(&copy.id.clone(), copy.clone())?;
        Ok(copy)
    }

    /// Legt den vorigen Stand in den Verlauf, außer es ändert sich nur der
    /// Name. Ohne Änderung wird nichts geschrieben. [`StoreError::Conflict`],
    /// wenn `base` nicht mehr der jetzige Stand ist; steht das Gewünschte schon
    /// da, ging nur eine Antwort verloren, und es ist keiner.
    pub fn update_design(
        &self,
        id: &str,
        patch: DesignPatch,
        now: Timestamp,
    ) -> Result<Design, StoreError> {
        if patch.name.as_ref().is_some_and(|n| n.trim().is_empty()) {
            return Err(StoreError::BadName);
        }
        let _guard = self.0.designs.lock();
        let (_, old) = self.0.designs.find(id)?;
        let mut new = Design::clone(&old);
        if let Some(elements) = patch.elements {
            new.elements = elements;
        }
        if let Some(canvas) = patch.canvas {
            new.canvas = canvas;
        }
        if let Some(keep_alive) = patch.keep_alive {
            new.keep_alive = keep_alive;
        }
        let content_changed = new != *old;
        if let Some(name) = patch.name {
            new.name = name;
        }
        if patch.base.is_some_and(|b| old.updated_at != Some(b)) && new != *old {
            return Err(StoreError::Conflict);
        }
        self.replace(&old, new, content_changed, now)
    }

    /// Löscht das Design. Sein letzter Stand und alle früheren bleiben, siehe
    /// [`Store::gone_designs`].
    pub fn delete_design(&self, id: &str) -> Result<(), StoreError> {
        let _guard = self.0.designs.lock();
        self.delete_locked(id)
    }

    pub(super) fn delete_locked(&self, id: &str) -> Result<(), StoreError> {
        let (name, design) = self.0.designs.find(id)?;
        self.before_write()?;
        let untouched = design.elements.is_empty()
            && self.design_versions(id).is_ok_and(|v| v.is_empty());
        if !untouched {
            // Der letzte Stand muss der jüngste sein, auch wenn die Uhr einmal vorging: Er kommt zurück.
            let newest = self.history_page(id, None, 1).items.first().and_then(|e| after(&e.timestamp));
            let now = Timestamp::now().max(design.updated_at.unwrap_or_default()).max(newest.unwrap_or_default());
            self.keep_design(&design, now)?;
        }
        let path = self.design_path(&name);
        fs::remove(&path)?;
        fs::sync_dir(&path);
        self.0
            .designs
            .items
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&name);
        self.tidy_active()?;
        self.ensure_design_locked()
    }

    /// Macht ein Design zum Standard.
    pub fn activate(&self, id: &str) -> Result<(), StoreError> {
        let _guard = self.0.designs.lock();
        self.0.designs.find(id)?;
        self.set_active(id)
    }

    // --- Verlauf ---

    /// Die neuesten 200, neueste zuerst. Mehr mit [`Store::history_page`].
    pub fn history(&self, id: &str) -> Vec<HistoryEntry> {
        self.history_page(id, None, 200).items
    }

    /// `before` ist der letzte Zeitstempel des vorigen Stücks.
    pub fn history_page(&self, id: &str, before: Option<&str>, limit: usize) -> HistoryPage {
        self.design_versions(id).map(|v| v.page(before, limit)).unwrap_or_default()
    }

    pub fn snapshot(&self, id: &str, ts: &str) -> Result<HistorySnapshot, StoreError> {
        let bytes = self.design_versions(id)?.load(ts)?;
        serde_json::from_slice(&bytes).map_err(|e| StoreError::Io(e.to_string()))
    }

    /// Gelöschte Seiten, zuletzt gelöschte zuerst.
    pub fn gone_designs(&self) -> Vec<GonePage> {
        let mut out: Vec<GonePage> = self
            .kept_ids()
            .into_iter()
            .filter(|id| self.0.designs.find(id).is_err())
            .filter_map(|id| {
                let page = self.history_page(&id, None, 1);
                let last = self.snapshot(&id, &page.items.first()?.timestamp).ok()?;
                Some(GonePage {
                    name: last.design.name,
                    deleted_at: last.saved_at,
                    last: last.timestamp,
                    versions: page.total,
                    id,
                })
            })
            .collect();
        out.sort_by_key(|p| std::cmp::Reverse(p.deleted_at));
        out
    }

    /// Kennungen aller Seiten mit Fassungen, auch gelöschter.
    pub(super) fn kept_ids(&self) -> BTreeSet<String> {
        ["designs/history", "versions/design"]
            .iter()
            .filter_map(|d| std::fs::read_dir(self.path(d)).ok())
            .flat_map(|d| d.flatten())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| safe_name(n).is_ok())
            .collect()
    }

    /// Holt eine gelöschte Seite in ihrem letzten Stand zurück, nicht aktiv.
    pub fn revive_design(&self, id: &str, now: Timestamp) -> Result<Design, StoreError> {
        let _guard = self.0.designs.lock();
        if self.0.designs.find(id).is_ok() || self.design_path(safe_name(id)?).exists() {
            return Err(StoreError::Conflict);
        }
        let newest = self.history_page(id, None, 1).items.into_iter().next();
        let mut design = self.snapshot(id, &newest.ok_or(StoreError::NotFound)?.timestamp)?.design;
        design.id = id.into();
        design.active = false;
        design.updated_at = Some(now);
        self.tidy_active()?;
        self.put(id, design.clone())?;
        Ok(design)
    }

    /// Löscht alle Fassungen einer gelöschten Seite endgültig.
    pub fn forget_design(&self, id: &str) -> Result<(), StoreError> {
        let _guard = self.0.designs.lock();
        if self.0.designs.find(id).is_ok() {
            return Err(StoreError::Conflict);
        }
        let versions = self.design_versions(id)?;
        if versions.is_empty() {
            return Err(StoreError::NotFound);
        }
        Ok(versions.erase()?)
    }

    /// Holt einen Stand zurück; der aktuelle landet vorher im Verlauf.
    pub fn restore(&self, id: &str, ts: &str, now: Timestamp) -> Result<Design, StoreError> {
        let snapshot = self.snapshot(id, ts)?;
        let _guard = self.0.designs.lock();
        let (_, old) = self.0.designs.find(id)?;
        self.replace(&old, snapshot.design, true, now)
    }

    /// Ob noch nie jemand etwas gestaltet hat: höchstens ein leeres Design und
    /// kein Verlauf.
    pub fn is_pristine(&self) -> bool {
        let items = self.0.designs.all();
        let history_empty = self
            .kept_ids()
            .iter()
            .all(|id| self.design_versions(id).is_ok_and(|v| v.is_empty()));
        history_empty
            && items.len() <= 1
            && items.values().all(|i| i.design.elements.is_empty())
            && !self.0.problems.iter().any(|p| p.de.starts_with("Seite "))
    }

    // --- intern; Aufrufer halten die Schreibsperre ---

    /// Legt wie Go ein leeres Design an, wenn es gar keins gibt.
    pub(super) fn ensure_design(&self) -> Result<(), StoreError> {
        let _guard = self.0.designs.lock();
        self.ensure_design_locked()
    }

    fn ensure_design_locked(&self) -> Result<(), StoreError> {
        if !self.0.designs.all().is_empty() {
            return Ok(());
        }
        let mut design = Design::new("design_default", "Default Design");
        design.timestamp = "initial".into();
        design.active = true;
        self.put("design_default", design)
    }

    /// Schreibt `new` an die Stelle von `old`; ID und `active` bleiben.
    fn replace(
        &self,
        old: &Design,
        mut new: Design,
        keep_old: bool,
        now: Timestamp,
    ) -> Result<Design, StoreError> {
        new.id.clone_from(&old.id);
        new.active = old.active;
        new.created_at = old.created_at;
        new.version = 2;
        let (name, _) = self.0.designs.find(&old.id)?;
        new.updated_at = old.updated_at;
        if new == *old {
            return Ok(old.clone());
        }
        if keep_old {
            self.keep_design(old, now)?;
        }
        // Wer von mehreren aktiven Designs gilt, hängt an `updated_at`: vorher
        // festhalten, was der Rahmen gerade zeigt.
        self.tidy_active()?;
        new.active = self.0.designs.find(&old.id)?.1.active;
        new.updated_at = Some(now);
        self.put(&name, new.clone())?;
        Ok(new)
    }

    pub(super) fn put(&self, name: &str, design: Design) -> Result<(), StoreError> {
        self.before_write()?;
        let path = self.design_path(name);
        fs::write_json(&path, &design, fs::PUBLIC)?;
        let item = Item {
            design: Arc::new(design),
            modified: fs::modified(&path),
        };
        self.0
            .designs
            .items
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.into(), item);
        Ok(())
    }

    /// Sorgt für genau ein aktives Design.
    fn tidy_active(&self) -> Result<(), StoreError> {
        match self.active_id() {
            Some(id) => self.set_active(&id),
            None => Ok(()),
        }
    }

    pub(super) fn set_active(&self, id: &str) -> Result<(), StoreError> {
        let mut items: Vec<_> = self.0.designs.all().into_iter().collect();
        // Erst einschalten, dann ausschalten: Fällt dazwischen der Strom aus,
        // gibt es zwei aktive Designs und nie keins.
        items.sort_by_key(|(_, i)| i.design.id != id);
        for (name, item) in items {
            let active = item.design.id == id;
            if item.design.active != active {
                self.put(
                    &name,
                    Design {
                        active,
                        ..Design::clone(&item.design)
                    },
                )?;
            }
        }
        Ok(())
    }

    fn design_path(&self, name: &str) -> PathBuf {
        self.path("designs").join(format!("{name}.json"))
    }
}

/// Eine Sekunde nach diesem Stand im Verlauf.
fn after(stamp: &str) -> Option<Timestamp> {
    let t = jiff::civil::DateTime::strptime("%Y-%m-%dT%H-%M-%S", stamp).ok()?;
    Some(t.to_zoned(jiff::tz::TimeZone::UTC).ok()?.timestamp() + jiff::SignedDuration::from_secs(1))
}

/// Namen ohne `.json`, sortiert. Fehlender Ordner = leer.
pub(super) fn json_names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".json")
                .map(str::to_string)
        })
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort();
    Ok(names)
}
