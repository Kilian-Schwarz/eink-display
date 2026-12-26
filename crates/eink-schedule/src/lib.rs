//! Was wann gezeigt wird. Nur reine Funktionen: keine Uhr, keine Dateien, kein
//! Zustand.
//!
//! Ausgewertet wird immer die Wanduhr der Zeitzone, die im übergebenen
//! `Zoned` steckt.

mod change;
mod check;
mod cron;
mod resolve;
mod rotate;
mod time;

pub use change::{next_change, override_until, timeline};
pub use check::{overlaps, validate};
pub use cron::cron_next;
pub use resolve::resolve;
pub use rotate::rotation_index;
pub use time::in_quiet;
