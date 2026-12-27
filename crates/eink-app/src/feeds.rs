//! Letzter Stand aller Quellen und wann sie wieder geholt werden.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use eink_core::{FetchError, Fetched, Settings, SourceData, SourceKey, SourceStatus, SourceView, Store};
use jiff::{SignedDuration, Timestamp, Zoned};

const RETRY: [Duration; 3] =
    [Duration::from_secs(120), Duration::from_secs(600), Duration::from_secs(1800)];
/// So oft darf der Zwischenspeicher einer Quelle auf die Karte.
const SAVE_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Vorschauen im Editor können beliebig viele Adressen ausprobieren.
const MAX_SLOTS: usize = 32;

#[derive(Default)]
struct Slot {
    data: Option<Arc<Fetched>>,
    in_flight: bool,
    failures: u32,
    retry_at: Option<Duration>,
    tried_at: Option<Timestamp>,
    saved: Option<Duration>,
}

pub struct Feeds {
    store: Store,
    slots: HashMap<SourceKey, Slot>,
    /// Eigener Hotspot: nur das Gerät selbst wird gefragt.
    offline: bool,
}

impl SourceView for Feeds {
    fn get(&self, key: &SourceKey) -> Option<Arc<Fetched>> {
        let data = self.slots.get(key)?.data.clone()?;
        if !self.offline || *key == SourceKey::System || data.error.is_some() {
            return Some(data);
        }
        // Wie eine gestörte Quelle: Der Wert bekommt sein Alter dazu, bis er verfällt.
        let since = Some(data.fetched_at);
        Some(Arc::new(Fetched { failing_since: since, error: Some(FetchError::Offline), ..(*data).clone() }))
    }
}

/// Gemeinsamer Takt aller Quellen, damit das WLAN nur einmal aufwacht.
pub struct Cadence {
    cron: String,
    every: i64,
    offset: i64,
}

impl Cadence {
    /// `seed` verschiebt den Takt um bis zu 5 Minuten, sonst fragten alle
    /// Rahmen der Welt zur vollen Stunde.
    pub fn new(s: &Settings, seed: u64) -> Self {
        let every = s.refresh_interval.max(60);
        Cadence { cron: s.refresh_cron.clone(), every, offset: (seed % 300) as i64 % every }
    }

    /// Erster Termin nach `t`, bei Abständen auf festem Raster ab Mitternacht.
    pub fn next(&self, t: &Zoned) -> Timestamp {
        if !self.cron.is_empty() {
            if let Ok(Some(next)) = eink_schedule::cron_next(&self.cron, t) {
                return next.timestamp();
            }
        }
        let now = t.timestamp().as_second();
        let local = now + i64::from(t.offset().seconds()) - self.offset;
        let next = now + self.every - local.rem_euclid(self.every);
        Timestamp::from_second(next).unwrap_or(Timestamp::MAX)
    }
}

impl Feeds {
    pub fn new(store: Store) -> Self {
        Feeds { store, slots: HashMap::new(), offline: false }
    }

    /// Wechselt der Betrieb? Zurück am Netz ist alles sofort fällig.
    pub fn set_offline(&mut self, offline: bool) -> bool {
        if self.offline == offline {
            return false;
        }
        self.offline = offline;
        if !offline {
            for (_, s) in self.slots.iter_mut().filter(|(k, _)| **k != SourceKey::System) {
                (s.retry_at, s.tried_at, s.failures) = (None, None, 0);
            }
        }
        true
    }

    /// Die Uhr ist um `by` gesprungen: Zeitpunkte ab `from` stammen noch von der alten.
    pub fn shift(&mut self, from: Timestamp, by: SignedDuration) {
        for s in self.slots.values_mut() {
            shift(&mut s.tried_at, from, by);
            if let Some(d) = &mut s.data {
                let mut new = (**d).clone();
                let mut at = Some(new.fetched_at);
                shift(&mut at, from, by);
                new.fetched_at = at.unwrap_or(new.fetched_at);
                shift(&mut new.failing_since, from, by);
                *d = Arc::new(new);
            }
        }
    }

    fn blocked(&self, key: &SourceKey) -> bool {
        self.offline && *key != SourceKey::System
    }

    /// Lädt gespeicherte Stände nach und wirft Überzähliges weg.
    pub fn touch(&mut self, keys: &[SourceKey]) {
        for key in keys {
            if !self.slots.contains_key(key) {
                let data = self.store.cache_get(key).map(Arc::new);
                self.slots.insert(key.clone(), Slot { data, ..Slot::default() });
            }
        }
        if self.slots.len() > MAX_SLOTS {
            self.slots.retain(|k, s| s.in_flight || keys.contains(k));
        }
    }

    /// Termin des nächsten Abrufs; `now` oder früher = fällig.
    fn due(&self, key: &SourceKey, c: &Cadence, now: &Zoned, mono: Duration) -> Timestamp {
        let Some(slot) = self.slots.get(key) else { return now.timestamp() };
        if let Some(at) = slot.retry_at {
            let wait = jiff::SignedDuration::try_from(at.saturating_sub(mono)).unwrap_or_default();
            return now.timestamp().saturating_add(wait).unwrap_or(Timestamp::MAX);
        }
        // Nach mehreren Fehlern im Takt weiter, gerechnet ab dem Versuch.
        let last = slot.tried_at.max(slot.data.as_ref().filter(|d| d.error.is_none()).map(|d| d.fetched_at));
        match last {
            // Zeitpunkte aus der Zukunft stammen von einer falsch gehenden Uhr.
            Some(t) if t <= now.timestamp() => c.next(&t.to_zoned(now.time_zone().clone())),
            _ => now.timestamp(),
        }
    }

    pub fn next_due(&self, keys: &[SourceKey], c: &Cadence, now: &Zoned, mono: Duration) -> Option<Timestamp> {
        keys.iter()
            .filter(|k| !self.blocked(k))
            .filter(|k| !self.slots.get(k).is_some_and(|s| s.in_flight))
            .map(|k| self.due(k, c, now, mono))
            .min()
    }

    /// Fällige Quellen; sie gelten ab jetzt als unterwegs.
    pub fn start_due(&mut self, keys: &[SourceKey], c: &Cadence, now: &Zoned, mono: Duration) -> Vec<SourceKey> {
        let due: Vec<_> = keys
            .iter()
            .filter(|k| !self.blocked(k))
            .filter(|k| !self.slots.get(k).is_some_and(|s| s.in_flight))
            .filter(|k| self.due(k, c, now, mono) <= now.timestamp())
            .cloned()
            .collect();
        for k in &due {
            self.slots.entry(k.clone()).or_default().in_flight = true;
        }
        due
    }

    pub fn in_flight(&self, keys: &[SourceKey]) -> bool {
        keys.iter().any(|k| self.slots.get(k).is_some_and(|s| s.in_flight))
    }

    /// Wartet eine Quelle auf ihren ersten brauchbaren Stand? Ein verfallener
    /// erscheint im Bild nicht mehr und zählt darum wie ein fehlender.
    pub fn loading(&self, keys: &[SourceKey], now: Timestamp) -> bool {
        let old = |k: &SourceKey, d: &Fetched| {
            let end = d.fetched_at.saturating_add(SignedDuration::from_hours(k.max_age_hours()));
            d.data != SourceData::None && end.is_ok_and(|end| end <= now)
        };
        keys.iter().any(|k| {
            self.slots.get(k).is_some_and(|s| s.in_flight && s.data.as_ref().is_none_or(|d| old(k, d)))
        })
    }

    /// `at`: wann der andere Rahmen die Daten geholt hat, sonst jetzt.
    pub fn done(
        &mut self,
        key: SourceKey,
        r: Result<SourceData, FetchError>,
        at: Option<Timestamp>,
        now: Timestamp,
        mono: Duration,
    ) {
        let at = at.unwrap_or(now).min(now);
        let slot = self.slots.entry(key.clone()).or_default();
        slot.in_flight = false;
        slot.tried_at = Some(now);
        match r {
            Ok(data) => {
                slot.failures = 0;
                slot.retry_at = None;
                let changed = slot.data.as_ref().is_none_or(|d| d.data != data);
                let fetched =
                    Arc::new(Fetched { data, fetched_at: at, failing_since: None, error: None });
                slot.data = Some(fetched.clone());
                let rested = slot.saved.is_none_or(|t| mono.saturating_sub(t) >= SAVE_EVERY);
                if changed && rested && key != SourceKey::System {
                    slot.saved = Some(mono);
                    if let Err(e) = self.store.cache_put(&key, &fetched) {
                        log::warn!("Zwischenspeicher: {e:?}");
                    }
                }
            }
            Err(e) => {
                slot.retry_at = RETRY.get(slot.failures as usize).map(|d| mono + *d);
                slot.failures = slot.failures.saturating_add(1);
                let old = slot.data.as_deref();
                slot.data = Some(Arc::new(Fetched {
                    data: old.map_or(SourceData::None, |d| d.data.clone()),
                    fetched_at: old.map_or(now, |d| d.fetched_at),
                    failing_since: Some(old.and_then(|d| d.failing_since).unwrap_or(now)),
                    error: Some(e),
                }));
            }
        }
    }

    /// Neue Zugangsdaten: sofort wieder versuchen.
    pub fn forget_hass(&mut self) {
        self.slots.retain(|k, s| s.in_flight || !matches!(k, SourceKey::Hass { .. }));
    }

    pub fn status(&self, keys: &[SourceKey]) -> Vec<SourceStatus> {
        keys.iter()
            .map(|k| {
                let d = self.get(k);
                SourceStatus {
                    key_label: label(k),
                    fetched_at: d.as_ref().filter(|d| d.data != SourceData::None).map(|d| d.fetched_at),
                    failing_since: d.as_ref().and_then(|d| d.failing_since),
                    error: d.and_then(|d| d.error),
                }
            })
            .collect()
    }
}

/// Rechnet einen Zeitpunkt um, den die alte Uhr vergeben hat.
pub fn shift(t: &mut Option<Timestamp>, from: Timestamp, by: SignedDuration) {
    if let Some(v) = t.filter(|v| *v >= from) {
        *t = Some(v.saturating_add(by).unwrap_or(v));
    }
}

/// Nur der Rechnername, denn der Rest einer Kalender-Adresse ist geheim.
fn label(k: &SourceKey) -> String {
    let host = |url: &str| {
        let rest = url.split_once("://").map_or(url, |(_, r)| r);
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        host.rsplit('@').next().unwrap_or("").to_string()
    };
    match k {
        SourceKey::Weather { .. } => "Wetter".into(),
        SourceKey::Calendar { url } => format!("Kalender {}", host(url)),
        SourceKey::News { url } => format!("Nachrichten {}", host(url)),
        SourceKey::Json { url } => format!("Daten {}", host(url)),
        SourceKey::Hass { entity } => format!("Home Assistant {entity}"),
        SourceKey::System => "Gerät".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_is_fixed_and_shifted() {
        let s = Settings { refresh_interval: 21600, ..Settings::default() };
        let c = Cadence::new(&s, 100);
        let at = |t: &str| t.parse::<Zoned>().unwrap();
        for t in ["2027-02-01T06:01:40[Europe/Berlin]", "2027-02-01T11:59[Europe/Berlin]"] {
            let next = c.next(&at(t)).to_zoned(at(t).time_zone().clone());
            assert_eq!(next.to_string(), "2027-02-01T12:01:40+01:00[Europe/Berlin]");
        }
        let cron = Settings { refresh_cron: "0 7 * * *".into(), ..s };
        let next = Cadence::new(&cron, 100).next(&at("2027-02-01T08:00[Europe/Berlin]"));
        assert_eq!(next, at("2027-02-02T07:00[Europe/Berlin]").timestamp());
    }

    #[test]
    fn labels_hide_secret_paths() {
        let k = SourceKey::Calendar { url: "https://u:p@cal.example/geheim/basic.ics?t=1".into() };
        assert_eq!(label(&k), "Kalender cal.example");
    }
}
