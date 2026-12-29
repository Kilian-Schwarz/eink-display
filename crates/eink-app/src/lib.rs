//! Engine, Fäden und Unterbefehle des Programms `eink`.

pub mod backup;
pub mod cases;
pub mod client;
pub mod decide;
pub mod detect;
pub mod energy;
pub mod engine;
pub mod feeds;
pub mod homename;
pub mod line;
pub mod logbook;
pub mod malen;
pub mod neighbours;
pub mod oldport;
pub mod own;
pub mod panel;
pub mod peers;
pub mod report;
pub mod rollout;
pub mod seconds;
pub mod serve;
pub mod spiegel;
mod take;
mod take_plan;
pub mod templates;
pub mod thumbs;
pub mod update;
pub mod upkeep;
pub mod watchdog;
pub mod zentrale;

pub use decide::{decide, Decision, WearNow};
pub use panel::{How, PanelPort};

/// Zeitzone aus den Einstellungen, sonst `TZ`, sonst Europe/Berlin.
pub fn timezone(configured: &str) -> jiff::tz::TimeZone {
    [configured, &std::env::var("TZ").unwrap_or_default(), "Europe/Berlin"]
        .into_iter()
        .filter(|n| !n.is_empty())
        .find_map(|n| jiff::tz::TimeZone::get(n).ok())
        .unwrap_or(jiff::tz::TimeZone::UTC)
}
