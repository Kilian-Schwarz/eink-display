//! Texts of the interface at build time, for the build script
//! of `eink-web`: joins `texte/de/*.json`, finds what the code
//! uses and makes one HTML page per language.

use std::collections::{BTreeMap, BTreeSet};
use std::env;

use serde_json::Value;

use crate::bundle;

pub type Files = BTreeMap<String, Vec<u8>>;
/// English key to German: a sentence, or `[one, many]` under `one || many`.
pub type Table = BTreeMap<String, Value>;

/// Takes the dictionaries out of the files and leaves `js/texte-de.js`.
pub fn join(all: &mut Files) -> Table {
    let mut table = Table::new();
    let parts: Vec<String> = all.keys().filter(|n| n.starts_with("texte/")).cloned().collect();
    for name in parts {
        let data = all.remove(&name).unwrap();
        let part: Table = serde_json::from_slice(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
        for (key, german) in part {
            let old = table.insert(key.clone(), german.clone());
            assert!(old.is_none_or(|o| o == german), "{name}: two German texts for {key:?}, add a context after |");
        }
    }
    let script = format!("globalThis.texteDe = {};\n", serde_json::to_string(&table).unwrap());
    all.insert("js/texte-de.js".into(), script.into_bytes());
    table
}

/// Every sentence used in the code needs German: the release build stops, others warn.
/// Unused entries and leftovers are up to `dev/sprache.test.mjs`.
pub fn check(all: &Files, table: &Table) {
    let mut missing = BTreeSet::new();
    for (name, data) in all {
        let text = String::from_utf8_lossy(data);
        let keys = match name.rsplit_once('.').map(|(_, e)| e) {
            Some("js") if name != "js/texte-de.js" => bundle::texts(&text),
            Some("html") => marks(&text),
            _ => continue,
        };
        missing.extend(keys.into_iter().filter(|k| !table.contains_key(k)).map(|k| format!("{name}: {k}")));
    }
    if missing.is_empty() {
        return;
    }
    let text = format!("German missing in texte/de: {}", missing.into_iter().collect::<Vec<_>>().join(" · "));
    assert!(env::var("PROFILE").as_deref() != Ok("release"), "{text}");
    println!("cargo:warning={text}");
}

fn marks(html: &str) -> Vec<String> {
    html.split("[[").skip(1).filter_map(|p| p.split_once("]]")).map(|(k, _)| k.to_string()).collect()
}

/// `[[English]]` in the page becomes a sentence of `lang`. `words`: load the
/// German texts; the English page needs them only to write into a German frame.
pub fn page(html: &str, table: &Table, lang: &str, display: &str, words: bool) -> String {
    let mut out = html.to_string();
    for key in marks(html) {
        let plain = key.rsplit_once('|').map_or(key.as_str(), |(k, _)| k);
        let text = table.get(&key).and_then(Value::as_str).filter(|_| lang == "de").unwrap_or(plain);
        out = out.replace(&format!("[[{key}]]"), text);
    }
    let head = format!(" lang=\"{lang}\" data-display=\"{display}\"");
    let tag = out.find("<html").and_then(|i| out[i..].find(" lang=\"en\"").map(|k| i + k)).expect("page without <html lang=\"en\">");
    out.replace_range(tag..tag + " lang=\"en\"".len(), &head);
    if !words {
        out = out.lines().filter(|l| !l.contains("texte-de.js")).map(|l| format!("{l}\n")).collect();
    }
    out
}
