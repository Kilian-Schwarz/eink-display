//! `pages.json`: Ordner für Seiten. Eigene Datei, weil die Go-Version
//! unbekannte Felder in Designs löscht.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{random_hex6, Store, StoreError};
use crate::design::Props;

/// Mehr Ordner legt niemand von Hand an.
const MAX_FOLDERS: usize = 200;

/// Jede Seite liegt in höchstens einem Ordner; Ordner liegen nicht ineinander.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageBook {
    pub version: u32,
    /// Reihenfolge der Liste ist die Reihenfolge der Anzeige.
    #[serde(default)]
    pub folders: Vec<PageFolder>,
    /// Design-Kennung → Ordner-Kennung. Verwaiste Einträge gelten nicht.
    #[serde(default)]
    pub pages: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: Props,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageFolder {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub extra: Props,
}

impl Default for PageBook {
    fn default() -> Self {
        PageBook {
            version: 1,
            folders: Vec::new(),
            pages: BTreeMap::new(),
            extra: Props::new(),
        }
    }
}

impl PageBook {
    /// Ordner einer Seite, sofern es ihn noch gibt.
    pub fn folder_of(&self, design: &str) -> Option<&str> {
        let id = self.pages.get(design)?;
        self.folders.iter().find(|f| &f.id == id).map(|f| f.id.as_str())
    }

    fn folder(&self, id: &str) -> bool {
        self.folders.iter().any(|f| f.id == id)
    }

    fn taken(&self, name: &str, except: &str) -> bool {
        let name = name.to_lowercase();
        self.folders
            .iter()
            .any(|f| f.id != except && f.name.to_lowercase() == name)
    }

    fn assign(&mut self, pages: &[String], folder: Option<&str>) {
        for page in pages {
            match folder {
                Some(f) => self.pages.insert(page.clone(), f.to_string()),
                None => self.pages.remove(page),
            };
        }
    }
}

impl Store {
    pub fn page_book(&self) -> PageBook {
        self.0.pages.get()
    }

    /// Ersetzt alles auf einmal (Abgleich zwischen Rahmen).
    pub fn set_page_book(&self, book: PageBook) -> Result<(), StoreError> {
        self.edit_pages(|old| {
            *old = book;
            old.version = 1;
            Ok(())
        })
    }

    fn edit_pages<R>(
        &self,
        f: impl FnOnce(&mut PageBook) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        Ok(self.edit(&self.0.pages, f)?.1)
    }

    fn existing_pages(&self, pages: &[String]) -> Vec<String> {
        pages
            .iter()
            .filter(|p| self.design(p).is_ok())
            .cloned()
            .collect()
    }

    /// Legt einen Ordner an und legt `pages` gleich hinein.
    /// [`StoreError::Conflict`], wenn es den Namen schon gibt.
    pub fn create_folder(&self, name: &str, pages: &[String]) -> Result<PageFolder, StoreError> {
        let id = format!("f-{}", random_hex6()?);
        let pages = self.existing_pages(pages);
        self.edit_pages(|b| {
            if b.taken(name, "") || b.folder(&id) {
                return Err(StoreError::Conflict);
            }
            if b.folders.len() >= MAX_FOLDERS {
                return Err(StoreError::TooLarge);
            }
            let folder = PageFolder {
                id,
                name: name.to_string(),
                extra: Props::new(),
            };
            b.folders.push(folder.clone());
            b.assign(&pages, Some(&folder.id));
            Ok(folder)
        })
    }

    pub fn rename_folder(&self, id: &str, name: &str) -> Result<PageFolder, StoreError> {
        self.edit_pages(|b| {
            if b.taken(name, id) {
                return Err(StoreError::Conflict);
            }
            let folder = b.folders.iter_mut().find(|f| f.id == id);
            let folder = folder.ok_or(StoreError::NotFound)?;
            folder.name = name.to_string();
            Ok(folder.clone())
        })
    }

    /// Die Seiten darin bleiben und liegen danach in keinem Ordner.
    pub fn delete_folder(&self, id: &str) -> Result<(), StoreError> {
        self.edit_pages(|b| {
            if !b.folder(id) {
                return Err(StoreError::NotFound);
            }
            b.folders.retain(|f| f.id != id);
            b.pages.retain(|_, f| f != id);
            Ok(())
        })
    }

    /// `None` heißt: aus jedem Ordner heraus. Unbekannte Seiten werden
    /// übergangen; ergibt die verschobenen.
    pub fn move_pages(
        &self,
        pages: &[String],
        folder: Option<&str>,
    ) -> Result<Vec<String>, StoreError> {
        let pages = self.existing_pages(pages);
        self.edit_pages(|b| {
            if folder.is_some_and(|f| !b.folder(f)) {
                return Err(StoreError::NotFound);
            }
            b.assign(&pages, folder);
            Ok(pages)
        })
    }

    /// Nach dem endgültigen Löschen einer Seite; im Papierkorb behält sie
    /// ihren Ordner. Ohne Eintrag wird nichts geschrieben.
    pub fn forget_page(&self, design: &str) -> Result<(), StoreError> {
        if !self.0.pages.get().pages.contains_key(design) {
            return Ok(());
        }
        self.edit_pages(|b| {
            b.pages.remove(design);
            Ok(())
        })
    }
}
