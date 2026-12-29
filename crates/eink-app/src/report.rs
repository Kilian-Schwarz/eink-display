//! What a frame tells the update service about itself: nothing, until its
//! owner says yes. Then once a day the version, the display type, the Pi model,
//! how many updates worked or failed, and for a crash the place in the program.
//! No text, no names, no identifier. `tests` below pin the exact bytes.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

/// Goes up when the question in the web interface asks for more than before.
pub const TEXT_VERSION: &str = "1";
pub const STATS: &str = "/v1/stats";
pub const CRASHES: &str = "/v1/crashes";
/// Places kept in memory (tmpfs) between two reports.
const MAX_PLACES: usize = 5;
const FILE: &str = "report.json";

/// Kept beside the versions, written at most once a day.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// Day (since 1970) of the last report.
    day: i64,
    /// When this program first saw the yes, seconds.
    since: i64,
    /// Newest installed version already counted, seconds.
    installed: i64,
    /// Rolled back versions already counted.
    failed: Vec<String>,
}

pub struct Facts<'a> {
    pub app: &'a str,
    pub component: &'a str,
    pub version: &'a str,
    pub panel: &'a str,
    pub pi: &'a str,
    /// Times of the installed versions, seconds.
    pub history: &'a [i64],
    pub failed: &'a [String],
    pub places: &'a [String],
}

/// The values the counters in the administration know; anything else is `other`.
const PANELS: &[&str] = &["waveshare_7in5_v2", "waveshare_7in3_e"];
const PIS: &[&str] = &["zero-w", "zero-2-w", "3-model-b", "3-model-b-plus", "3-model-a-plus", "4-model-b", "5-model-b"];

/// `Raspberry Pi Zero W Rev 1.1` → `zero-w`.
fn one_of(list: &[&'static str], s: &str) -> &'static str {
    let s = s.split(" Rev ").next().unwrap_or("").trim().trim_start_matches("Raspberry Pi ").to_ascii_lowercase().replace(' ', "-");
    if s.is_empty() { "unknown" } else { list.iter().find(|v| **v == s).copied().unwrap_or("other") }
}

/// The messages for today, or none. With a no the memory is emptied.
pub fn today(consent: Option<bool>, old: &Memory, now: i64, f: &Facts) -> (Vec<(&'static str, String)>, Memory) {
    if consent != Some(true) {
        return (Vec::new(), Memory::default());
    }
    let day = now.div_euclid(86_400);
    if old.since != 0 && old.day == day {
        return (Vec::new(), old.clone());
    }
    let new = Memory {
        day,
        since: if old.since == 0 { now } else { old.since },
        installed: f.history.iter().copied().max().unwrap_or(0).max(old.installed),
        failed: f.failed.to_vec(),
    };
    let mut counts = vec![json!({ "name": "panel", "value": one_of(PANELS, f.panel) }), json!({ "name": "pi", "value": one_of(PIS, f.pi) })];
    // The first report after the yes says nothing about the time before it.
    if old.since != 0 {
        let good = f.history.iter().filter(|t| **t > old.installed).count();
        let bad = f.failed.iter().filter(|v| !old.failed.contains(v)).count();
        for (value, n) in [("ok", good), ("failed", bad)] {
            if n > 0 {
                counts.push(json!({ "name": "update", "value": value, "count": n }));
            }
        }
    }
    let mut out = vec![(STATS, json!({ "app": f.app, "version": f.version, "counts": counts }).to_string())];
    for place in f.places.iter().take(MAX_PLACES) {
        out.push((CRASHES, json!({
            "app": f.app, "component": f.component, "version": f.version, "platform": "linux",
            "consent": { "at": new.since, "text_version": TEXT_VERSION },
            "exception": "panic", "stack": place,
        }).to_string()));
    }
    (out, new)
}

pub fn read(root: &Path) -> Memory {
    std::fs::read(root.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Writes only if something changed.
pub fn save(root: &Path, old: &Memory, new: &Memory) {
    if old == new {
        return;
    }
    if *new == Memory::default() {
        let _ = std::fs::remove_file(root.join(FILE));
    } else if let Ok(text) = serde_json::to_vec(new) {
        let _ = eink_device::update::write_file(&root.join(FILE), &text);
    }
}

fn places_file() -> PathBuf {
    std::env::var_os("RUNTIME_DIRECTORY").map_or_else(|| "/run/eink".into(), PathBuf::from).join("panics")
}

/// `…/crates/eink-app/src/x.rs:12` → `eink-app/src/x.rs:12`; never a folder of
/// the computer it was built on.
fn place(file: &str, line: u32) -> String {
    let file = file.rsplit_once("crates/").map_or_else(
        || file.rsplitn(4, '/').take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/"),
        |(_, rest)| rest.to_string(),
    );
    format!("{file}:{line}")
}

/// Notes the place of a panic in tmpfs, never its message.
pub fn watch_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(at) = info.location() {
            let path = places_file();
            if std::fs::metadata(&path).map_or(0, |m| m.len()) < 1000 {
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                    let _ = writeln!(f, "{}", place(at.file(), at.line()));
                }
            }
        }
        before(info);
    }));
}

/// Takes the noted places, each once.
pub fn take_places() -> Vec<String> {
    let path = places_file();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    text.lines().map(String::from).collect::<BTreeSet<_>>().into_iter().take(MAX_PLACES).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn facts<'a>(history: &'a [i64], failed: &'a [String], places: &'a [String]) -> Facts<'a> {
        Facts { app: "eink", component: "device", version: "2.0.0", panel: "waveshare_7in5_v2", pi: "Raspberry Pi Zero W Rev 1.1", history, failed, places }
    }

    #[test]
    fn nothing_leaves_without_a_yes() {
        for consent in [None, Some(false)] {
            let old = Memory { day: 1, since: 5, ..Memory::default() };
            assert_eq!(today(consent, &old, 9 * DAY, &facts(&[1], &["2.1.0".into()], &["x.rs:1".into()])), (Vec::new(), Memory::default()));
        }
    }

    #[test]
    fn once_a_day_and_exactly_these_bytes() {
        let (first, m) = today(Some(true), &Memory::default(), 9 * DAY, &facts(&[8 * DAY], &[], &[]));
        assert_eq!(first, [(STATS, r#"{"app":"eink","counts":[{"name":"panel","value":"waveshare_7in5_v2"},{"name":"pi","value":"zero-w"}],"version":"2.0.0"}"#.to_string())]);
        assert!(today(Some(true), &m, 9 * DAY + 80_000, &facts(&[], &[], &[])).0.is_empty());
        let (next, m) = today(Some(true), &m, 10 * DAY, &facts(&[8 * DAY, 9 * DAY], &["2.2.0".into()], &["eink-app/src/x.rs:7".into()]));
        assert!(next[0].1.contains(r#"{"count":1,"name":"update","value":"ok"},{"count":1,"name":"update","value":"failed"}"#), "{}", next[0].1);
        assert_eq!(next[1], (CRASHES, format!(r#"{{"app":"eink","component":"device","consent":{{"at":{},"text_version":"1"}},"exception":"panic","platform":"linux","stack":"eink-app/src/x.rs:7","version":"2.0.0"}}"#, 9 * DAY)));
        let (later, _) = today(Some(true), &m, 11 * DAY, &facts(&[8 * DAY, 9 * DAY], &["2.2.0".into()], &[]));
        assert!(!later[0].1.contains("update"));
    }

    #[test]
    fn only_known_values() {
        assert_eq!(one_of(PIS, "Raspberry Pi 3 Model B Plus Rev 1.3"), "3-model-b-plus");
        assert_eq!((one_of(PIS, "Annas Bastelrechner"), one_of(PANELS, "")), ("other", "unknown"));
    }

    #[test]
    fn places_carry_no_folder_names() {
        assert_eq!(place("/Users/anna/x/crates/eink-app/src/a.rs", 3), "eink-app/src/a.rs:3");
        assert_eq!(place("/home/anna/registry/src/idx/foo-1.0/src/lib.rs", 3), "foo-1.0/src/lib.rs:3");
    }
}
