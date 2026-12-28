//! Eine JSON-Datei, die im Speicher mitgeführt wird.

use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError, RwLock};

use serde::{de::DeserializeOwned, Serialize};

use super::{fs, StoreError};

pub struct Doc<T> {
    path: PathBuf,
    mode: u32,
    /// Lesen wartet nie auf die Karte, nur Schreiben auf Schreiben.
    write: Mutex<()>,
    value: RwLock<T>,
    /// Gesetzt = Datei nicht verstanden, also nie überschreiben.
    frozen: Option<crate::Say>,
}

impl<T: Clone + PartialEq + Serialize + DeserializeOwned> Doc<T> {
    /// Fehlt die Datei, gilt `default`. Unlesbares JSON wird zur Seite gelegt.
    /// Eine höhere `version` als `newest` oder ein Lesefehler der Karte sperrt
    /// das Schreiben. Meldungen für Menschen landen in `problems`.
    pub fn load(
        path: PathBuf,
        mode: u32,
        newest: Option<u64>,
        default: T,
        problems: &mut Vec<crate::Say>,
    ) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut frozen = None;
        let value = match std::fs::read(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => default,
            Err(e) => {
                frozen = Some(crate::say!(de: "{name} ließ sich nicht lesen: {e}", en: "Couldn’t read {name}: {e}"));
                default
            }
            Ok(bytes) => {
                let raw = serde_json::from_slice::<serde_json::Value>(&bytes);
                let version = raw.as_ref().ok().and_then(|v| v.get("version")?.as_u64());
                let parsed = raw.and_then(serde_json::from_value::<T>);
                if newest.is_some_and(|n| version.is_some_and(|v| v > n)) {
                    frozen = Some(crate::say!(de: "{name} stammt von einer neueren Programmversion und wird nicht geändert", en: "{name} comes from a newer version of the program and is left unchanged"));
                    parsed.unwrap_or(default)
                } else {
                    parsed.unwrap_or_else(|e| {
                        log::error!("{name}: {e}");
                        match fs::set_aside(&path) {
                            Ok(()) => problems
                                .push(crate::say!(de: "{name} war beschädigt und wurde zur Seite gelegt", en: "{name} was damaged and was set aside")),
                            Err(e) => {
                                frozen = Some(crate::say!(de: "{name} ist beschädigt und ließ sich nicht verschieben: {e}", en: "{name} is damaged and couldn’t be moved: {e}"));
                            }
                        }
                        default
                    })
                }
            }
        };
        problems.extend(frozen.clone());
        Doc {
            path,
            mode,
            write: Mutex::new(()),
            value: RwLock::new(value),
            frozen,
        }
    }

    /// Von einer neueren Version oder unlesbar: wird nie überschrieben.
    pub fn frozen(&self) -> Option<&str> {
        self.frozen.as_ref().map(|s| s.en.as_str())
    }

    /// Gibt es die Datei? Fehlte sie beim Start oder war sie beschädigt, gilt
    /// `false`, bis jemand etwas ändert.
    pub fn on_card(&self) -> bool {
        self.path.exists()
    }

    /// Liest einen Teil, ohne alles zu kopieren.
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.value.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn get(&self) -> T {
        self.value
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Schreibt nur bei einer Änderung. Scheitert `f` oder das Schreiben, gilt
    /// der alte Stand weiter.
    pub fn edit<R>(
        &self,
        f: impl FnOnce(&mut T) -> Result<R, StoreError>,
    ) -> Result<(T, R), StoreError> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let old = self.get();
        let mut new = old.clone();
        let result = f(&mut new)?;
        if new != old || !self.path.exists() {
            if let Some(why) = &self.frozen {
                return Err(StoreError::Io(why.en.clone()));
            }
            fs::write_json(&self.path, &new, self.mode)?;
            *self.value.write().unwrap_or_else(PoisonError::into_inner) = new.clone();
        }
        Ok((new, result))
    }
}
