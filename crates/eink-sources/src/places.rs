//! Ortssuche über Nominatim nach dessen Nutzungsregeln: höchstens eine Anfrage
//! je Sekunde, Wiederholungen 12 h aus dem Speicher, erkennbarer Absender.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::http::{Http, Request, Timeouts};

const URL: &str = "https://nominatim.openstreetmap.org/search";
const INTERVAL: Duration = Duration::from_secs(1);
const TTL: Duration = Duration::from_secs(12 * 3600);
const MAX_ENTRIES: usize = 128;
const MAX_RESULTS: usize = 10;
const MAX_QUERY_CHARS: usize = 200;
const LIMIT: u64 = 1 << 20;

type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

#[derive(Default)]
struct Memory {
    last_request: Option<Instant>,
    /// Ältester Eintrag zuerst.
    cache: Vec<(String, Instant, Vec<Value>)>,
}

/// Grundlage für `LookupPort::search_places`; darf aus mehreren Fäden gerufen
/// werden.
pub struct PlaceSearch {
    http: Http,
    timeouts: Timeouts,
    url: String,
    now: Clock,
    memory: Mutex<Memory>,
}

impl Default for PlaceSearch {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaceSearch {
    pub fn new() -> Self {
        PlaceSearch {
            http: Http::new(),
            timeouts: Timeouts::default(),
            url: URL.to_string(),
            now: Arc::new(Instant::now),
            memory: Mutex::default(),
        }
    }

    /// Anderer Dienst mit der Schnittstelle von Nominatim.
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = url.into();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_clock(mut self, now: Clock) -> Self {
        self.now = now;
        self
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Bis zu 10 Treffer im Format von `GET /location_search`. Jeder Fehler und
    /// eine zu schnelle Folge ergeben eine leere Liste.
    pub fn search(&self, query: &str) -> Vec<Value> {
        let query: String = query.trim().chars().take(MAX_QUERY_CHARS).collect();
        let key = query
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if key.is_empty() {
            return Vec::new();
        }
        {
            let now = (self.now)();
            let mut memory = self.memory();
            memory
                .cache
                .retain(|(_, at, _)| now.saturating_duration_since(*at) < TTL);
            if let Some((_, _, hit)) = memory.cache.iter().find(|(k, _, _)| *k == key) {
                return hit.clone();
            }
            if memory
                .last_request
                .is_some_and(|t| now.saturating_duration_since(t) < INTERVAL)
            {
                return Vec::new();
            }
            memory.last_request = Some(now);
        }
        let Some(results) = self.request(&query) else {
            return Vec::new();
        };
        let now = (self.now)();
        let mut memory = self.memory();
        memory.cache.retain(|(k, _, _)| *k != key);
        memory.cache.push((key, now, results.clone()));
        if memory.cache.len() > MAX_ENTRIES {
            memory.cache.remove(0);
        }
        results
    }

    fn request(&self, query: &str) -> Option<Vec<Value>> {
        let encoded: String = query
            .bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(b).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect();
        let url = format!(
            "{}?accept-language={}&addressdetails=1&format=json&limit={MAX_RESULTS}&q={encoded}",
            self.url,
            eink_core::text::spoken().code()
        );
        let body = self
            .http
            .get(&Request {
                what: "place search",
                url: &url,
                limit: LIMIT,
                limits: self.timeouts.web(),
                bearer: None,
                pinned: false,
                away: false,
            })
            .ok()?;
        let raw: Vec<Value> = serde_json::from_slice(&body.bytes)
            .map_err(|_| log::warn!("place search: unreadable answer"))
            .ok()?;
        Some(raw.iter().take(MAX_RESULTS).map(enrich).collect())
    }
}

fn first<'a>(object: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter()
        .filter_map(|k| object.get(k)?.as_str())
        .find(|v| !v.is_empty())
        .unwrap_or("")
}

/// `display_name`, `lat` und `lon` bleiben unverändert, die Einrichtung liest sie.
fn enrich(item: &Value) -> Value {
    let display = first(item, &["display_name"]);
    let address = item.get("address").unwrap_or(&Value::Null);
    let city = first(
        address,
        &["city", "town", "village", "municipality", "hamlet"],
    );
    let region = first(address, &["state", "county"]);
    let country = first(address, &["country"]);
    let postcode = first(address, &["postcode"]);
    let kind = first(item, &["addresstype", "type"]);
    let name = match first(item, &["name"]) {
        "" => display.split(',').next().unwrap_or("").trim(),
        name => name,
    };

    let mut parts: Vec<&str> = Vec::new();
    let lead = if kind == "postcode" { postcode } else { "" };
    for part in [lead, name, city, region, country] {
        if !part.is_empty() && !parts.contains(&part) {
            parts.push(part);
        }
    }
    json!({
        "display_name": display,
        "lat": first(item, &["lat"]),
        "lon": first(item, &["lon"]),
        "name": name,
        "type": kind,
        "postcode": postcode,
        "city": city,
        "region": region,
        "country": country,
        "label": parts.join(", "),
    })
}
