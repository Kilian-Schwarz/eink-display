//! `diary.json`: Zahl wichtiger Ereignisse je Tag, dauerhaft und klein. Die
//! ausführlichen Meldungen stehen im Journal und verfallen dort.
//!
//! Ältere Tage werden zu Monaten, sehr alte Monate zu Jahren zusammengezählt.
//! Es gibt nur feste Bezeichnungen, nie Namen, Adressen oder Inhalte.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use jiff::{civil::Date, Timestamp};
use serde::{Deserialize, Serialize};

use super::doc::Doc;
use super::{fs, Store};

const DAYS: usize = 45;
const MONTHS: usize = 60;
/// Arten je Zeitraum, darüber hinaus zählt `other`.
const KINDS: usize = 24;
const NOTE: usize = 60;
/// Reine Zähler warten so lange, das schont die Karte.
const WRITE_EVERY: Duration = Duration::from_secs(6 * 3600);

/// Schlüssel ist `2027-03-01`, `2027-03` oder `2027`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Diary {
    pub version: u32,
    #[serde(default)]
    pub periods: BTreeMap<String, BTreeMap<String, DiaryEvent>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiaryEvent {
    pub n: u64,
    /// Zusatz zum letzten Ereignis, etwa die Versionsnummer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Default for Diary {
    fn default() -> Self {
        Diary { version: 1, periods: BTreeMap::new() }
    }
}

impl Diary {
    fn add(&mut self, period: String, kind: &str, n: u64, note: &str) {
        let events = self.periods.entry(period).or_default();
        // Der Stromverbrauch darf nie in `other` verschwinden.
        let kind = if events.contains_key(kind) || events.len() < KINDS || kind.starts_with("energy_") { kind } else { "other" };
        let e = events.entry(kind.into()).or_default();
        e.n = e.n.saturating_add(n);
        if !note.is_empty() {
            e.note = note.chars().take(NOTE).collect();
        }
    }

    /// Hält die Obergrenze ein: Die Summen bleiben, nur der Tag geht verloren.
    fn condense(&mut self) {
        for (length, keep, shorter) in [(10, DAYS, 7), (7, MONTHS, 4)] {
            let keys: Vec<String> =
                self.periods.keys().filter(|k| k.len() == length).cloned().collect();
            for key in &keys[..keys.len().saturating_sub(keep)] {
                for (kind, e) in self.periods.remove(key).unwrap_or_default() {
                    self.add(key[..shorter].into(), &kind, e.n, &e.note);
                }
            }
        }
    }
}

pub(super) struct Book {
    file: Doc<Diary>,
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    waiting: Vec<(Date, String, u64)>,
    written: Option<Instant>,
}

impl Book {
    pub fn load(dir: &Path, problems: &mut Vec<crate::Say>) -> Self {
        let file = Doc::load(dir.join("diary.json"), fs::PUBLIC, Some(1), Diary::default(), problems);
        Book { file, open: Mutex::default() }
    }

    /// Fehler werden nicht gemeldet: Eine Meldung landete wieder hier.
    fn write(&self, open: &mut Open, extra: Option<(Date, &str, &str)>) {
        let waiting = std::mem::take(&mut open.waiting);
        let done = self.file.edit(|d| {
            for (day, kind, n) in &waiting {
                d.add(day.to_string(), kind, *n, "");
            }
            if let Some((day, kind, note)) = extra {
                d.add(day.to_string(), kind, 1, note);
            }
            d.condense();
            Ok(())
        });
        open.written = Some(Instant::now());
        if done.is_err() {
            open.waiting = waiting;
        }
    }
}

impl Store {
    fn today(&self) -> Date {
        let zone = jiff::tz::TimeZone::get(&self.prefs().timezone);
        Timestamp::now().to_zoned(zone.unwrap_or_else(|_| jiff::tz::TimeZone::system())).date()
    }

    /// Zählt mit; auf die Karte kommt es höchstens alle sechs Stunden.
    pub fn count(&self, kind: &str, n: u64) {
        if n > 0 {
            self.count_on(self.today(), kind, n);
        }
    }

    #[doc(hidden)]
    pub fn count_on(&self, day: Date, kind: &str, n: u64) {
        // Wer gerade schreibt, hält die Sperre: Eine Meldung von dort verfällt.
        let Ok(mut open) = self.0.diary.open.try_lock() else { return };
        let room = open.waiting.len() < 200;
        match open.waiting.iter_mut().find(|w| w.0 == day && w.1 == kind) {
            Some(w) => w.2 = w.2.saturating_add(n),
            None if room => open.waiting.push((day, kind.into(), n)),
            None => {}
        }
        let since = open.written.get_or_insert_with(Instant::now).elapsed();
        if since >= WRITE_EVERY {
            self.0.diary.write(&mut open, None);
        }
    }

    /// Ein seltenes Ereignis, sofort auf die Karte. `note` nie mit Inhalten
    /// des Nutzers füllen.
    pub fn note(&self, kind: &str, note: &str) {
        let day = self.today();
        let Ok(mut open) = self.0.diary.open.try_lock() else { return };
        self.0.diary.write(&mut open, Some((day, kind, note)));
    }

    /// Beim Beenden: Gezähltes auf die Karte.
    pub fn flush_diary(&self) {
        let mut open = self.0.diary.open.lock().unwrap_or_else(PoisonError::into_inner);
        if !open.waiting.is_empty() {
            self.0.diary.write(&mut open, None);
        }
    }

    /// Samt allem, was noch nicht auf der Karte steht.
    pub fn diary(&self) -> Diary {
        let mut d = self.0.diary.file.get();
        let open = self.0.diary.open.lock().unwrap_or_else(PoisonError::into_inner);
        for (day, kind, n) in &open.waiting {
            d.add(day.to_string(), kind, *n, "");
        }
        d
    }
}
