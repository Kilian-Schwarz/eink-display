//! Meldungen fürs Journal. Gleiche Meldungen werden zusammengefasst, Fehler
//! und Warnungen zählen außerdem im Tagesprotokoll, dort ohne Wortlaut.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use eink_core::Store;

/// So lange schweigt eine Meldung, die schon einmal kam.
const QUIET: Duration = Duration::from_secs(3600);
const REMEMBER: usize = 32;

#[derive(Default)]
struct Repeats(Vec<Seen>);

struct Seen {
    text: String,
    printed: Instant,
    skipped: u32,
}

impl Repeats {
    /// Was jetzt ausgegeben werden soll.
    fn admit(&mut self, text: String, now: Instant) -> Option<String> {
        if let Some(s) = self.0.iter_mut().find(|s| s.text == text) {
            if now.saturating_duration_since(s.printed) < QUIET {
                s.skipped += 1;
                return None;
            }
            s.printed = now;
            return Some(match std::mem::take(&mut s.skipped) {
                0 => text,
                n => format!("{text} (repeated {n} times since the last message)"),
            });
        }
        if self.0.len() == REMEMBER {
            let oldest = (0..REMEMBER).min_by_key(|&i| self.0[i].printed).unwrap_or(0);
            self.0.swap_remove(oldest);
        }
        self.0.push(Seen { text: text.clone(), printed: now, skipped: 0 });
        Some(text)
    }
}

static REPEATS: Mutex<Repeats> = Mutex::new(Repeats(Vec::new()));
static STORE: OnceLock<Store> = OnceLock::new();

/// Ab jetzt zählt das Tagesprotokoll dieses Datenordners mit.
pub fn attach(store: &Store) {
    let version = env!("CARGO_PKG_VERSION");
    let known = store.diary().periods.values().rev().find_map(|p| Some(p.get("start")?.note.clone()));
    store.note("start", version);
    if known.is_some_and(|v| v != version) {
        store.note("update", version);
    }
    if let Err(e) = store.leben_start() {
        log::warn!("leben.json not saved: {e:?}");
    }
    let _ = STORE.set(store.clone());
}

/// Zählt ein Ereignis ohne Wortlaut. Vor [`attach`] geschieht nichts.
pub fn count(kind: &str) {
    if let Some(store) = STORE.get() {
        store.count(kind, 1);
    }
}

/// `error_eink_panel`: Der Programmteil genügt, der Wortlaut könnte Namen
/// oder Adressen enthalten.
fn kind(level: log::Level, target: &str) -> Option<String> {
    let what = match level {
        log::Level::Error => "error",
        log::Level::Warn => "warn",
        _ => return None,
    };
    let part = target.split("::").take(2).collect::<Vec<_>>().join("_");
    Some(format!("{what}_{part}"))
}

pub struct Log;

impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata<'_>) -> bool {
        // ureq und rustls schrieben sonst ganze Adressen mit, auch geheime.
        let noisy = ["ureq", "rustls"].iter().any(|t| m.target().starts_with(t));
        // Beschreiben schon bei einem doppelten Paket ihre ganze Warteschlange.
        let chatty = ["dimpl", "sctp_proto"].iter().any(|t| m.target().starts_with(t));
        m.level() <= log::max_level() && (!noisy || m.level() <= log::Level::Warn) && (!chatty || m.level() <= log::Level::Error)
    }

    fn log(&self, r: &log::Record<'_>) {
        if !self.enabled(r.metadata()) {
            return;
        }
        if let (Some(store), Some(kind)) = (STORE.get(), kind(r.level(), r.target())) {
            store.count(&kind, 1);
        }
        let level = match r.level() {
            log::Level::Error => 3,
            log::Level::Warn => 4,
            log::Level::Info => 6,
            _ => 7,
        };
        let text = r.args().to_string();
        let line = REPEATS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .admit(text, Instant::now());
        if let Some(line) = line {
            // Vorsatz fürs Journal.
            eprintln!("<{level}>{line}");
        }
    }

    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_lines_are_counted_not_printed() {
        let mut r = Repeats::default();
        let t = Instant::now();
        assert_eq!(r.admit("a".into(), t).as_deref(), Some("a"));
        assert_eq!(r.admit("b".into(), t).as_deref(), Some("b"));
        for _ in 0..500 {
            assert_eq!(r.admit("a".into(), t + Duration::from_secs(60)), None);
        }
        let later = r.admit("a".into(), t + QUIET).unwrap();
        assert!(later.starts_with("a (") && later.contains("500 times"), "{later}");
        for i in 0..1000 {
            r.admit(i.to_string(), t);
        }
        assert_eq!(r.0.len(), REMEMBER);
    }

    #[test]
    fn the_diary_never_sees_the_text() {
        assert_eq!(kind(log::Level::Error, "eink_app::panel::epd").as_deref(), Some("error_eink_app_panel"));
        assert_eq!(kind(log::Level::Info, "eink_app"), None);
    }
}
