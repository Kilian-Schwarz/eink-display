//! Abruf und Parsen von Wetter, Kalendern, Nachrichten, JSON, Home Assistant,
//! Ortssuche und Systemwerten. Wann abgerufen wird, entscheidet die Engine.
//!
//! Ein Fehler ist immer ein `Err`, nie eine leere Liste: Die Engine behält dann
//! den letzten Stand, statt „keine Termine“ zu zeigen.

pub mod ics;

mod hass;
mod hass_list;
mod http;
mod json;
mod news;
mod places;
mod system;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod way_tests;
#[cfg(test)]
mod pickup_tests;
mod text;
mod way;
mod weather;
mod xml;

pub use hass_list::HassDirectory;
pub use http::Timeouts;
pub use json::{json_path, value_text};
pub use places::PlaceSearch;

use eink_core::pickups::{pickups, Pickup, MAX_PICKUPS};
use eink_core::{FetchError, Fetcher, SourceData, SourceKey, Store};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

/// Größte Kalenderdatei; alles andere darf [`SMALL_LIMIT`] groß sein.
const CALENDAR_LIMIT: u64 = 4 << 20;
const SMALL_LIMIT: u64 = 1 << 20;
/// So weit im Voraus werden Serientermine entfaltet.
const CALENDAR_DAYS: i64 = 400;

/// Eine Datei der Müllabfuhr darf auch das übernächste Jahr enthalten.
const FILE_DAYS: i64 = 800;

const WEATHER_URL: &str = "https://api.open-meteo.com/v1/forecast";

/// Holt die Daten einer Quelle. Läuft im `fetch`-Faden und blockiert dort.
pub struct HttpFetcher {
    store: Store,
    http: http::Http,
    timeouts: Timeouts,
    weather_url: String,
}

impl HttpFetcher {
    /// `store` liefert die Verbindung zu Home Assistant und die Zeitzone.
    pub fn new(store: Store) -> Self {
        HttpFetcher {
            store,
            http: http::Http::new(),
            timeouts: Timeouts::default(),
            weather_url: WEATHER_URL.to_string(),
        }
    }

    #[cfg(test)]
    fn with_http(mut self, http: http::Http) -> Self {
        self.http = http;
        self
    }

    /// Andere Zeitlimits, für Tests und sehr langsame Leitungen.
    pub fn with_timeouts(mut self, timeouts: Timeouts) -> Self {
        self.timeouts = timeouts;
        self
    }

    /// Anderer Wetterdienst mit der Schnittstelle von open-meteo.
    pub fn with_weather_url(mut self, url: impl Into<String>) -> Self {
        self.weather_url = url.into();
        self
    }

    fn timezone(&self) -> TimeZone {
        let configured = self.store.prefs().timezone;
        [Some(configured), std::env::var("TZ").ok()]
            .into_iter()
            .flatten()
            .filter(|name| !name.is_empty())
            .find_map(|name| TimeZone::get(&name).ok())
            .or_else(|| TimeZone::get("Europe/Berlin").ok())
            .unwrap_or(TimeZone::UTC)
    }

    fn calendar(&self, url: &str, now: Timestamp) -> Result<SourceData, FetchError> {
        let body = self.http.get(&http::Request {
            what: "Kalender",
            url: &http::user_url(url)?,
            limit: CALENDAR_LIMIT,
            limits: self.timeouts.calendar(),
            bearer: None,
            pinned: false,
            away: http::from_away(url),
        })?;
        // Ohne Längenangabe sähe ein abgerissener Download wie ein Kalender
        // mit weniger Terminen aus.
        if !body.length_known && starts_calendar(&body.bytes) && !ends_calendar(&body.bytes) {
            log::warn!("Kalender ist unvollständig angekommen");
            return Err(FetchError::Offline);
        }
        let tz = self.timezone();
        let today = now
            .to_zoned(tz.clone())
            .start_of_day()
            .map_err(|_| FetchError::Invalid)?;
        let to = today
            .checked_add(CALENDAR_DAYS.days())
            .map_err(|_| FetchError::Invalid)?;
        let events = ics::events(&body.bytes, today.timestamp(), to.timestamp(), &tz)
            .inspect_err(|_| log::warn!("Kalender: Antwort ist keine Kalenderdatei"))?;
        Ok(SourceData::Calendar(events))
    }

    fn get_small(&self, what: &'static str, url: &str, away: bool) -> Result<Vec<u8>, FetchError> {
        self.http
            .get(&http::Request {
                what,
                url,
                limit: SMALL_LIMIT,
                limits: self.timeouts.web(),
                bearer: None,
                pinned: false,
                away,
            })
            .map(|body| body.bytes)
    }
}

impl Fetcher for HttpFetcher {
    fn fetch(&mut self, key: &SourceKey, now: Timestamp) -> Result<SourceData, FetchError> {
        match key {
            SourceKey::Weather { lat, lon } => {
                let url = weather::url(&self.weather_url, lat, lon)?;
                let body = self.get_small("Wetter", &url, false)?;
                weather::parse(&body)
                    .map(SourceData::Weather)
                    .inspect_err(|_| log::warn!("Wetter: Antwort ist unlesbar"))
            }
            SourceKey::Calendar { url } => self.calendar(url, now),
            SourceKey::News { url } => {
                let body = self.get_small("Nachrichten", &http::user_url(url)?, http::from_away(url))?;
                news::parse(&body)
                    .map(SourceData::News)
                    .inspect_err(|_| log::warn!("Nachrichten: Antwort ist kein RSS oder Atom"))
            }
            SourceKey::Json { url } => {
                let body = self.get_small("JSON", &http::user_url(url)?, http::from_away(url))?;
                json::parse(&body)
                    .map(SourceData::Json)
                    .inspect_err(|_| log::warn!("JSON: Antwort ist unlesbar"))
            }
            SourceKey::Hass { entity } => {
                hass::fetch(&self.http, self.store.hass(), entity, self.timeouts.lan())
                    .map(SourceData::Hass)
            }
            SourceKey::System => Ok(SourceData::System(system::read(std::path::Path::new("/")))),
        }
    }
}

/// Liest eine Kalenderdatei der Müllabfuhr: ab heute, Serien aufgelöst, die
/// frühesten [`MAX_PICKUPS`]. `Err`: kein ganzer Kalender oder zu groß.
pub fn read_pickups(bytes: &[u8], now: Timestamp, tz: &TimeZone) -> Result<Vec<Pickup>, FetchError> {
    if bytes.len() as u64 > CALENDAR_LIMIT {
        return Err(FetchError::TooLarge);
    }
    if !starts_calendar(bytes) || !ends_calendar(bytes) {
        return Err(FetchError::Invalid);
    }
    let start = now.to_zoned(tz.clone()).start_of_day().map_err(|_| FetchError::Invalid)?;
    let to = start.checked_add(FILE_DAYS.days()).map_err(|_| FetchError::Invalid)?;
    let mut all = pickups(&ics::events(bytes, start.timestamp(), to.timestamp(), tz)?, tz);
    all.retain(|p| p.day >= start.date());
    all.truncate(MAX_PICKUPS);
    Ok(all)
}

fn starts_calendar(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1024)]
        .windows(15)
        .any(|w| w.eq_ignore_ascii_case(b"BEGIN:VCALENDAR"))
}

fn ends_calendar(bytes: &[u8]) -> bool {
    let tail = &bytes[bytes.len().saturating_sub(1024)..];
    tail.windows(13)
        .any(|w| w.eq_ignore_ascii_case(b"END:VCALENDAR"))
}
