//! Eigene Vorlagen: `templates/<kennung>.json`, gelöschte in
//! `templates/trash/`. Sie liegen neben den Seiten, weil die Go-Version jede
//! Datei in `designs/` als Seite zeigt; diesen Ordner beachtet sie nicht.
//! Gelesen wird erst beim Öffnen der Galerie, im Speicher bleibt nichts.

use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{fs, random_hex6, safe_name, Store, StoreError};
use crate::design::{Canvas, Element, Props};

/// So beginnt jede Kennung; mitgelieferte Vorlagen heißen nie so.
pub const OWN_TEMPLATE: &str = "eigene-";
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnTemplate {
    pub version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub about: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<Timestamp>,
    pub canvas: Canvas,
    pub elements: Vec<Element>,
    #[serde(flatten)]
    pub extra: Props,
}

/// Fehlende Felder bleiben, wie sie sind.
#[derive(Clone, Debug, Default)]
pub struct TemplatePatch {
    pub name: Option<String>,
    pub about: Option<String>,
    pub canvas: Option<Canvas>,
    pub elements: Option<Vec<Element>>,
}

fn named(name: &str) -> Result<String, StoreError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(StoreError::BadName);
    }
    Ok(name.to_string())
}

impl Store {
    fn template_path(&self, id: &str, gone: bool) -> Result<PathBuf, StoreError> {
        if !id.starts_with(OWN_TEMPLATE) {
            return Err(StoreError::NotFound);
        }
        let id = safe_name(id).map_err(|_| StoreError::NotFound)?;
        let dir = self.path("templates");
        Ok(if gone { dir.join("trash") } else { dir }.join(format!("{id}.json")))
    }

    /// Alle Vorlagen samt Papierkorb für den Gleichlauf. Was da ist, sich aber
    /// nicht lesen lässt, kommt ohne Inhalt: Fehlte es, sähe es gelöscht aus.
    pub(super) fn sync_templates(&self) -> Result<Vec<(String, Option<OwnTemplate>)>, StoreError> {
        let mut out: Vec<(String, Option<OwnTemplate>)> = Vec::new();
        for gone in [false, true] {
            let mut dir = self.path("templates");
            if gone {
                dir.push("trash");
            }
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            for entry in entries {
                let name = entry?.file_name();
                let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) else { continue };
                // Nach einem Stromausfall gibt es sie zweimal, dann gilt die lebende.
                if self.template_path(id, gone).is_err() || out.iter().any(|(i, _)| i == id) {
                    continue;
                }
                let read = self.read_template(id, gone).ok().filter(|t| t.version <= VERSION);
                out.push((id.into(), read));
            }
        }
        Ok(out)
    }

    /// Schreibt genau diese Fassung; `None` löscht endgültig.
    pub(super) fn sync_put_template(&self, id: &str, new: Option<OwnTemplate>) -> Result<(), StoreError> {
        let gone = new.as_ref().is_some_and(|t| t.deleted_at.is_some());
        if let Some(t) = &new {
            if t.id != id || t.version > VERSION || t.elements.len() > 400 {
                return Err(StoreError::BadName);
            }
            self.put_template(t, gone)?;
        } else {
            self.before_write()?;
        }
        for place in [false, true].into_iter().filter(|p| new.is_none() || *p != gone) {
            let path = self.template_path(id, place)?;
            if path.exists() {
                fs::remove(&path)?;
                fs::sync_dir(&path);
            }
        }
        Ok(())
    }

    fn read_template(&self, id: &str, gone: bool) -> Result<OwnTemplate, StoreError> {
        let bytes = match std::fs::read(self.template_path(id, gone)?) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(StoreError::NotFound),
            Err(e) => return Err(e.into()),
        };
        let mut t: OwnTemplate =
            serde_json::from_slice(&bytes).map_err(|e| StoreError::Io(e.to_string()))?;
        t.id = id.to_string();
        Ok(t)
    }

    /// Unlesbares bleibt liegen und fehlt nur in der Liste.
    fn list_templates(&self, gone: bool) -> Result<Vec<OwnTemplate>, StoreError> {
        let mut dir = self.path("templates");
        if gone {
            dir.push("trash");
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for entry in entries {
            let name = entry?.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) else { continue };
            match self.read_template(id, gone) {
                Ok(t) => out.push(t),
                Err(StoreError::NotFound) => {}
                Err(e) => log::warn!("Vorlage {id}: {e}"),
            }
        }
        Ok(out)
    }

    /// Eigene Vorlagen, zuletzt geänderte zuerst.
    pub fn templates(&self) -> Result<Vec<OwnTemplate>, StoreError> {
        let mut list = self.list_templates(false)?;
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
        Ok(list)
    }

    /// Gelöschte Vorlagen, zuletzt gelöschte zuerst.
    pub fn gone_templates(&self) -> Result<Vec<OwnTemplate>, StoreError> {
        let mut list = self.list_templates(true)?;
        list.sort_by_key(|t| std::cmp::Reverse(t.deleted_at));
        Ok(list)
    }

    pub fn template(&self, id: &str) -> Result<OwnTemplate, StoreError> {
        self.read_template(id, false)
    }

    fn put_template(&self, t: &OwnTemplate, gone: bool) -> Result<(), StoreError> {
        self.before_write()?;
        let path = self.template_path(&t.id, gone)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        fs::write_json(&path, t, fs::PUBLIC)
    }

    pub fn create_template(
        &self,
        name: &str,
        about: &str,
        canvas: Canvas,
        elements: Vec<Element>,
        now: Timestamp,
    ) -> Result<OwnTemplate, StoreError> {
        let name = named(name)?;
        let _guard = self.0.designs.lock();
        let id = loop {
            let id = format!("{OWN_TEMPLATE}{}", random_hex6()?);
            if !self.template_path(&id, false)?.exists() && !self.template_path(&id, true)?.exists() {
                break id;
            }
        };
        let t = OwnTemplate {
            version: VERSION,
            id,
            name,
            about: about.trim().to_string(),
            created_at: now,
            updated_at: now,
            deleted_at: None,
            canvas,
            elements,
            extra: Props::new(),
        };
        self.put_template(&t, false)?;
        Ok(t)
    }

    pub fn update_template(
        &self,
        id: &str,
        patch: TemplatePatch,
        now: Timestamp,
    ) -> Result<OwnTemplate, StoreError> {
        let _guard = self.0.designs.lock();
        let mut t = self.template(id)?;
        if let Some(name) = patch.name {
            t.name = named(&name)?;
        }
        if let Some(about) = patch.about {
            t.about = about.trim().to_string();
        }
        if let Some(canvas) = patch.canvas {
            t.canvas = canvas;
        }
        if let Some(elements) = patch.elements {
            t.elements = elements;
        }
        t.updated_at = now;
        self.put_template(&t, false)?;
        Ok(t)
    }

    pub fn duplicate_template(&self, id: &str, now: Timestamp) -> Result<OwnTemplate, StoreError> {
        let t = self.template(id)?;
        let copy = crate::say!(de: "Kopie von {}", en: "Copy of {}"; t.name);
        let name: String = copy.get(eink_text::spoken()).chars().take(80).collect();
        self.create_template(&name, &t.about, t.canvas, t.elements, now)
    }

    /// Verschiebt in den Papierkorb und wieder heraus. Erst wird am Ziel
    /// geschrieben: Fällt dazwischen der Strom aus, gibt es sie zweimal.
    fn shift_template(&self, id: &str, gone: Option<Timestamp>) -> Result<OwnTemplate, StoreError> {
        let _guard = self.0.designs.lock();
        let to_trash = gone.is_some();
        let mut t = self.read_template(id, !to_trash)?;
        if !to_trash && self.template_path(id, false)?.exists() {
            return Err(StoreError::Conflict);
        }
        t.deleted_at = gone;
        self.put_template(&t, to_trash)?;
        let old = self.template_path(id, !to_trash)?;
        fs::remove(&old)?;
        fs::sync_dir(&old);
        Ok(t)
    }

    pub fn delete_template(&self, id: &str, now: Timestamp) -> Result<(), StoreError> {
        self.shift_template(id, Some(now)).map(drop)
    }

    pub fn revive_template(&self, id: &str) -> Result<OwnTemplate, StoreError> {
        self.shift_template(id, None)
    }

    /// Endgültig, nur aus dem Papierkorb.
    pub fn forget_template(&self, id: &str) -> Result<(), StoreError> {
        let _guard = self.0.designs.lock();
        let path = self.template_path(id, true)?;
        if !path.exists() {
            return Err(StoreError::NotFound);
        }
        fs::remove(&path)?;
        fs::sync_dir(&path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + s).unwrap()
    }

    #[test]
    fn survives_reopening_trash_and_unknown_fields() {
        let dir = std::env::temp_dir().join(format!("eink-vorlagen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir).unwrap();
        let pages = store.designs().len();
        assert!(store.templates().unwrap().is_empty());
        assert_eq!(store.create_template(" ", "", Canvas::default(), vec![], at(0)), Err(StoreError::BadName));
        let one = store.create_template("Gruß", "Am Morgen", Canvas::default(), vec![], at(0)).unwrap();
        let two = store.duplicate_template(&one.id, at(5)).unwrap();
        assert_eq!(two.name, "Kopie von Gruß");
        let patch = TemplatePatch { name: Some("Abend".into()), ..Default::default() };
        store.update_template(&one.id, patch, at(9)).unwrap();

        // Felder einer neueren Fassung bleiben beim Ändern stehen.
        let file = dir.join(format!("templates/{}.json", one.id));
        let mut raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        raw["neu"] = 7.into();
        std::fs::write(&file, raw.to_string()).unwrap();
        std::fs::write(dir.join("templates/eigene-kaputt.json"), b"{").unwrap();

        drop(store);
        let store = Store::open(&dir).unwrap();
        let names: Vec<String> = store.templates().unwrap().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["Abend", "Kopie von Gruß"]);
        assert!(dir.join("templates/eigene-kaputt.json").exists());
        assert_eq!(store.designs().len(), pages, "Vorlagen sind keine Seiten");

        assert_eq!(store.forget_template(&one.id), Err(StoreError::NotFound), "nur aus dem Papierkorb");
        store.delete_template(&one.id, at(20)).unwrap();
        assert_eq!(store.template(&one.id), Err(StoreError::NotFound));
        assert_eq!(store.gone_templates().unwrap()[0].deleted_at, Some(at(20)));
        let back = store.revive_template(&one.id).unwrap();
        assert_eq!((back.deleted_at, back.extra["neu"].as_i64()), (None, Some(7)));
        assert!(store.gone_templates().unwrap().is_empty());
        store.delete_template(&one.id, at(30)).unwrap();
        store.forget_template(&one.id).unwrap();
        assert_eq!(store.revive_template(&one.id), Err(StoreError::NotFound));
        for bad in ["", "eigene-../x", "countdown", "../designs/x"] {
            assert_eq!(store.template(bad), Err(StoreError::NotFound), "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
