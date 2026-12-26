//! Vorlagen für die Einrichtung ohne Browser-Oberfläche.

use eink_core::{Design, Store};

macro_rules! templates {
    ($($path:literal),* $(,)?) => {
        const ALL: &[(&str, &str)] = &[
            $(($path, include_str!(concat!("../../eink-web/assets/templates/", $path, ".json")))),*
        ];
    };
}

templates!("foto-datum", "foto-kalender", "tagesuebersicht", "woche", "countdown", "fotowand", "familie/unsere-pinnwand", "nur-foto");

/// Kennung ohne Ordner, wie sie Einrichtung und Verzeichnis verwenden.
fn id_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Legt aus der Vorlage eine Seite an und zeigt sie.
pub fn activate(store: &Store, id: &str, now: jiff::Timestamp) -> Result<(), String> {
    let (_, text) = ALL.iter().find(|(path, _)| id_of(path) == id).ok_or("gibt es nicht")?;
    let t: Design = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let d = store.create_design(&t.name, t.elements, t.canvas, now).map_err(|e| format!("{e:?}"))?;
    store.activate(&d.id).map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_template_can_be_used() {
        let index = include_str!("../../eink-web/assets/templates/index.json");
        let index: Vec<serde_json::Value> = serde_json::from_str(index).unwrap();
        let dir = std::env::temp_dir().join(format!("eink-templates-{}", std::process::id()));
        let store = Store::open(&dir).unwrap();
        // Hier stehen nur die Vorlagen der Einrichtung; die Oberfläche kennt mehr.
        for (path, _) in ALL {
            let id = id_of(path);
            assert!(index.iter().any(|t| t["id"] == id), "{id}");
            activate(&store, id, "2027-03-01T10:00:00Z".parse().unwrap()).unwrap();
        }
        for gone in ["pinnwand", "gibt-es-nicht"] {
            assert!(activate(&store, gone, jiff::Timestamp::UNIX_EPOCH).is_err());
        }
        std::fs::remove_dir_all(dir).unwrap();
        let setup = include_str!("../../eink-web/assets/setup/index.html");
        for (path, _) in ALL {
            assert!(setup.contains(&format!("['{}',", id_of(path))), "{path}");
        }
    }
}
