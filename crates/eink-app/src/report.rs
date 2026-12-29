//! What a frame tells the update service about itself, unless its owner switches
//! it off: once a day the version, the display type, the Pi model, how many
//! updates worked or failed, and for a crash the place in the program. Nothing
//! before the hint about it could be seen for a day. No text, no names, no
//! identifier. `tests` below pin the exact bytes.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use eink_core::settings::{Prefs, USAGE_TEXT};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Text of the question before it became a hint; consents from then have no other note.
const FIRST_TEXT: &str = "1";
/// So long the hint can be seen before the first report without a decision, seconds.
pub const WAIT: i64 = 86_400;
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
    /// When this program first saw the yes, or since when the hint can be seen.
    since: i64,
    /// The last report went out without a decision, `since` is no consent.
    by_default: bool,
    /// Newest installed version already counted, seconds.
    installed: i64,
    /// Rolled back versions already counted.
    failed: Vec<String>,
    /// Crashes a service refused that does not know `default` yet.
    kept: Vec<Crash>,
}

/// The version it happened in and the place in the program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crash {
    version: String,
    place: String,
}

/// Why the frame may report.
#[derive(Clone, Debug, PartialEq)]
pub enum Basis {
    Off,
    /// Nobody decided; the hint can be seen since then.
    Default(i64),
    /// Somebody switched it on, having read this version of the text.
    Consent(String),
}

impl Basis {
    pub fn of(p: &Prefs, hint: Option<i64>, now: i64) -> Basis {
        match p.usage_reports {
            Some(false) => Basis::Off,
            Some(true) => Basis::Consent(p.usage_text.clone().unwrap_or_else(|| FIRST_TEXT.into())),
            None => hint.filter(|t| now - t >= WAIT).map_or(Basis::Off, Basis::Default),
        }
    }
}

pub struct Message {
    pub path: &'static str,
    pub body: String,
    crash: Option<Crash>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Done,
    /// 422: understood, but not accepted.
    Refused,
    Failed,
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

/// The messages for today, or none. While it is off the memory is emptied.
pub fn today(basis: &Basis, old: &Memory, now: i64, f: &Facts) -> (Vec<Message>, Memory) {
    let day = now.div_euclid(86_400);
    let (by_default, since) = match basis {
        Basis::Off => return (Vec::new(), Memory::default()),
        Basis::Default(hint) => (true, *hint),
        Basis::Consent(_) => (false, if old.since == 0 || old.by_default { now } else { old.since }),
    };
    if old.since != 0 && old.day == day {
        return (Vec::new(), old.clone());
    }
    let new = Memory {
        day,
        since,
        by_default,
        installed: f.history.iter().copied().max().unwrap_or(0).max(old.installed),
        failed: f.failed.to_vec(),
        kept: Vec::new(),
    };
    let mut counts = vec![json!({ "name": "panel", "value": one_of(PANELS, f.panel) }), json!({ "name": "pi", "value": one_of(PIS, f.pi) })];
    // The first report says nothing about the time before it.
    if old.since != 0 {
        let good = f.history.iter().filter(|t| **t > old.installed).count();
        let bad = f.failed.iter().filter(|v| !old.failed.contains(v)).count();
        for (value, n) in [("ok", good), ("failed", bad)] {
            if n > 0 {
                counts.push(json!({ "name": "update", "value": value, "count": n }));
            }
        }
    }
    let stats = json!({ "app": f.app, "version": f.version, "counts": counts }).to_string();
    let mut out = vec![Message { path: STATS, body: stats, crash: None }];
    let (field, text) = match basis {
        Basis::Consent(text) => ("consent", text.as_str()),
        _ => ("default", USAGE_TEXT),
    };
    // Only the start of the day leaves the frame: the exact second would tie its reports together.
    let at = since - since.rem_euclid(86_400);
    let mut crashes = old.kept.clone();
    for place in f.places {
        let c = Crash { version: f.version.into(), place: place.clone() };
        if !crashes.contains(&c) {
            crashes.push(c);
        }
    }
    for c in crashes.into_iter().take(MAX_PLACES) {
        let body = json!({
            "app": f.app, "component": f.component, "version": c.version, "platform": "linux",
            field: { "at": at, "text_version": text },
            "exception": "panic", "stack": c.place,
        });
        out.push(Message { path: CRASHES, body: body.to_string(), crash: Some(c) });
    }
    (out, new)
}

/// Sends until something goes wrong. What is left waits for tomorrow only
/// without a decision: a service of an older version refuses `default`.
pub fn send(messages: Vec<Message>, new: &Memory, post: &mut dyn FnMut(&str, &str) -> Sent) -> Memory {
    let mut after = new.clone();
    let mut rest = messages.into_iter();
    while let Some(m) = rest.next() {
        let answer = post(m.path, &m.body);
        if answer == Sent::Done {
            continue;
        }
        log::info!("report to the update service: {answer:?}");
        if new.by_default {
            after.kept = std::iter::once(m).chain(rest).filter_map(|m| m.crash).collect();
        }
        break;
    }
    after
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

    fn asked(answer: Option<bool>, text: Option<&str>) -> Prefs {
        Prefs { usage_reports: answer, usage_text: text.map(Into::into), ..Prefs::default() }
    }

    fn pairs(m: Vec<Message>) -> Vec<(&'static str, String)> {
        m.into_iter().map(|m| (m.path, m.body)).collect()
    }

    const FIRST: &str = r#"{"app":"eink","counts":[{"name":"panel","value":"waveshare_7in5_v2"},{"name":"pi","value":"zero-w"}],"version":"2.0.0"}"#;

    #[test]
    fn a_no_and_the_first_day_send_nothing() {
        let now = 9 * DAY;
        assert_eq!(Basis::of(&asked(Some(false), None), Some(DAY), now), Basis::Off);
        assert_eq!(Basis::of(&asked(None, None), None, now), Basis::Off);
        assert_eq!(Basis::of(&asked(None, None), Some(8 * DAY + 1), now), Basis::Off);
        assert_eq!(Basis::of(&asked(None, None), Some(8 * DAY), now), Basis::Default(8 * DAY));
        let old = Memory { day: 1, since: 5, kept: vec![Crash { version: "2.0.0".into(), place: "y.rs:1".into() }], ..Memory::default() };
        let (m, new) = today(&Basis::Off, &old, now, &facts(&[1], &["2.1.0".into()], &["x.rs:1".into()]));
        assert_eq!((pairs(m), new), (Vec::new(), Memory::default()));
    }

    #[test]
    fn once_a_day_and_exactly_these_bytes() {
        let yes = Basis::of(&asked(Some(true), Some("2")), None, 9 * DAY);
        let (first, m) = today(&yes, &Memory::default(), 9 * DAY + 4711, &facts(&[8 * DAY], &[], &[]));
        assert_eq!(m.since, 9 * DAY + 4711, "kept exactly");
        assert_eq!(pairs(first), [(STATS, FIRST.to_string())]);
        assert!(today(&yes, &m, 9 * DAY + 80_000, &facts(&[], &[], &[])).0.is_empty());
        let (next, m) = today(&yes, &m, 10 * DAY, &facts(&[8 * DAY, 9 * DAY], &["2.2.0".into()], &["eink-app/src/x.rs:7".into()]));
        let next = pairs(next);
        assert!(next[0].1.contains(r#"{"count":1,"name":"update","value":"ok"},{"count":1,"name":"update","value":"failed"}"#), "{}", next[0].1);
        assert_eq!(next[1], (CRASHES, format!(r#"{{"app":"eink","component":"device","consent":{{"at":{},"text_version":"2"}},"exception":"panic","platform":"linux","stack":"eink-app/src/x.rs:7","version":"2.0.0"}}"#, 9 * DAY)));
        let (later, _) = today(&yes, &m, 11 * DAY, &facts(&[8 * DAY, 9 * DAY], &["2.2.0".into()], &[]));
        assert!(!later[0].body.contains("update"));
    }

    #[test]
    fn without_a_decision_exactly_these_bytes() {
        let (m, new) = today(&Basis::Default(700_000), &Memory::default(), 9 * DAY, &facts(&[8 * DAY], &["2.1.0".into()], &["eink-app/src/x.rs:7".into()]));
        assert_eq!(pairs(m), [
            (STATS, FIRST.to_string()),
            (CRASHES, r#"{"app":"eink","component":"device","default":{"at":691200,"text_version":"2"},"exception":"panic","platform":"linux","stack":"eink-app/src/x.rs:7","version":"2.0.0"}"#.to_string()),
        ]);
        // A yes afterwards starts with its own time.
        let (m, new) = today(&Basis::Consent("2".into()), &new, 10 * DAY, &facts(&[], &[], &["a.rs:1".into()]));
        assert!(m[1].body.contains(&format!(r#""consent":{{"at":{},"#, 10 * DAY)) && !m[1].body.contains("default"), "{}", m[1].body);
        assert!(!new.by_default);
        // What goes out is rounded, what is kept is not.
        assert_eq!(today(&Basis::Default(700_000), &Memory::default(), 9 * DAY, &facts(&[], &[], &[])).1.since, 700_000);
    }

    #[test]
    fn an_old_yes_names_the_old_text() {
        assert_eq!(Basis::of(&asked(Some(true), None), None, 0), Basis::Consent("1".into()));
        let old: Memory = serde_json::from_str(r#"{"day":8,"since":700,"installed":5,"failed":[]}"#).unwrap();
        let (m, _) = today(&Basis::Consent("1".into()), &old, 9 * DAY, &facts(&[], &[], &["a.rs:1".into()]));
        assert!(m[1].body.contains(r#""consent":{"at":0,"text_version":"1"}"#), "{}", m[1].body);
    }

    #[test]
    fn a_refused_default_waits_for_the_next_day() {
        let places = ["a.rs:1".to_string(), "b.rs:2".to_string()];
        let by_default = Basis::Default(DAY);
        let mut asked = Vec::new();
        let mut old_service = |path: &str, _: &str| {
            asked.push(path.to_string());
            if path == CRASHES { Sent::Refused } else { Sent::Done }
        };
        let (m, new) = today(&by_default, &Memory::default(), 9 * DAY, &facts(&[], &[], &places));
        let kept = send(m, &new, &mut old_service);
        assert_eq!((kept.kept.len(), &asked[..]), (2, &[STATS.to_string(), CRASHES.to_string()][..]), "one refusal is enough");
        assert!(today(&by_default, &kept, 9 * DAY + 80_000, &facts(&[], &[], &[])).0.is_empty(), "not again on the same day");

        // The next day under a newer version: the old crash keeps its version.
        let newer = Facts { version: "2.0.1", ..facts(&[], &[], &places[..1]) };
        let (m, new) = today(&by_default, &kept, 10 * DAY, &newer);
        let versions: Vec<bool> = m[1..].iter().map(|m| m.body.contains(r#""version":"2.0.0""#)).collect();
        assert_eq!(versions, [true, true, false]);
        assert_eq!(send(m, &new, &mut |_, _| Sent::Done).kept, []);

        // Refused with a consent: gone, as before.
        let (m, new) = today(&Basis::Consent("2".into()), &Memory::default(), 9 * DAY, &facts(&[], &[], &places));
        assert_eq!(send(m, &new, &mut |_, _| Sent::Refused).kept, []);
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
