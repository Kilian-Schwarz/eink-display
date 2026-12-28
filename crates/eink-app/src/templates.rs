//! Vorlagen für die Einrichtung ohne Browser-Oberfläche.

use eink_core::{Design, Lang, Store};
use serde_json::Value;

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

/// The page of a template in one language. English is the block `en`: by
/// element, whatever differs from German (same as `written` in vorlagen.js).
fn page(text: &str, lang: Lang) -> serde_json::Result<Design> {
    let mut file: Value = serde_json::from_str(text)?;
    let en = file.as_object_mut().and_then(|f| f.remove("en"));
    if let (Lang::En, Some(en)) = (lang, en) {
        file["name"] = en["name"].clone();
        for el in file["elements"].as_array_mut().into_iter().flatten() {
            let Some(texts) = el["id"].as_str().and_then(|id| en["elements"][id].as_object()).cloned() else { continue };
            if let Some(p) = el["properties"].as_object_mut() {
                p.extend(texts);
            }
        }
    }
    serde_json::from_value(file)
}

/// Wetter ohne eigenen Ort nimmt den des Rahmens, auch wenn der erst später
/// bekannt wird (wie `followPlace` in model.js).
fn follow_place(d: &mut Design) {
    for e in &mut d.elements {
        if e.properties.get("slot").and_then(Value::as_str) == Some("ort") && !e.properties.contains_key("latitude") {
            e.properties.insert("usePlace".into(), true.into());
        }
    }
}

/// Legt aus der Vorlage eine Seite in der Sprache des Rahmens an und zeigt sie.
pub fn activate(store: &Store, id: &str, now: jiff::Timestamp) -> Result<(), String> {
    let (_, text) = ALL.iter().find(|(path, _)| id_of(path) == id).ok_or("gibt es nicht")?;
    let mut t = page(text, store.settings().lang()).map_err(|e| e.to_string())?;
    follow_place(&mut t);
    let d = store.create_design(&t.name, t.elements, t.canvas, now).map_err(|e| format!("{e:?}"))?;
    store.activate(&d.id).map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_speaks_the_language_of_the_frame() {
        let text = r##"{"name":"Hallo","version":2,"canvas":{"width":800,"height":480,"background":"#FFFFFF"},
            "elements":[{"id":"a","type":"text","x":0,"y":0,"width":9,"height":9,"properties":{"text":"Tag","fontSize":30}}],
            "en":{"name":"Hello","about":"","elements":{"a":{"text":"Day"}}}}"##;
        for (lang, name, word) in [(Lang::De, "Hallo", "Tag"), (Lang::En, "Hello", "Day")] {
            let d = serde_json::to_value(page(text, lang).unwrap()).unwrap();
            let p = &d["elements"][0]["properties"];
            assert_eq!((d["name"].as_str(), p["text"].as_str()), (Some(name), Some(word)));
            assert!(p["fontSize"] == 30 && d.get("en").is_none(), "{d}");
        }
    }

    #[test]
    fn weather_waits_for_the_place_of_the_frame() {
        for (path, text) in ALL {
            let mut d = page(text, Lang::De).unwrap();
            follow_place(&mut d);
            for e in d.elements.iter().filter(|e| ["widget_weather", "widget_forecast"].contains(&e.kind.as_str())) {
                assert_eq!(e.properties.get("usePlace"), Some(&Value::Bool(true)), "{path} {}", e.id);
            }
        }
    }

    #[test]
    fn every_listed_template_can_be_used() {
        let index = include_str!("../../eink-web/assets/templates/index.json");
        let index: Vec<serde_json::Value> = serde_json::from_str(index).unwrap();
        let dir = std::env::temp_dir().join(format!("eink-templates-{}", std::process::id()));
        let store = Store::open(&dir).unwrap();
        // Hier steht, was `/api/setup/finish` annimmt; die Oberfläche kennt mehr.
        for (path, _) in ALL {
            let id = id_of(path);
            assert!(index.iter().any(|t| t["id"] == id), "{id}");
            activate(&store, id, "2027-03-01T10:00:00Z".parse().unwrap()).unwrap();
        }
        for gone in ["pinnwand", "gibt-es-nicht"] {
            assert!(activate(&store, gone, jiff::Timestamp::UNIX_EPOCH).is_err());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
