//! Grenzwerte des Panels, Zähler (`wear.json`) und Prognose der Lebensdauer.

use std::fmt;
use std::time::Duration;

use jiff::civil::Date;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::leben::Frueher;

/// So viele Tage bleiben einzeln erhalten.
pub const WEAR_DAYS: usize = 60;
/// Über so viele Tage mittelt die Prognose.
const AVERAGE_DAYS: i32 = 30;
const DAYS_PER_YEAR: f64 = 365.25;

/// Werte liefert `eink-panel` je Modell und Modus; `None` = nicht unterstützt
/// oder nicht belegt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelLimits {
    /// Gilt nur für automatische Vollrefreshs.
    pub min_full_gap: Duration,
    pub min_partial_gap: Option<Duration>,
    /// Teilrefreshs bis zum nächsten Vollrefresh.
    pub max_partials: Option<u32>,
    /// Anteil der Fläche, darüber Vollrefresh.
    pub max_partial_area: Option<f32>,
    /// Teilrefresh auf einem Grundbild in Graustufen erlaubt.
    pub partial_over_gray: bool,
    pub max_untouched: Duration,
    /// Lebensdauer in Zyklen.
    pub rated_full: Option<u64>,
    /// `None`: Teilrefreshs zählen gegen `rated_full`.
    pub rated_partial: Option<u64>,
    /// Lebensdauer in Jahren.
    pub rated_years: Option<u32>,
}

/// Was das Panel wirklich getan hat. Der Treiber darf eine Teilaktualisierung
/// zum Vollrefresh hochstufen, nie umgekehrt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refreshed {
    Full,
    /// Anzahl der Teilrefreshs in diesem Auftrag.
    Partial(u32),
}

/// Warum ein Vollrefresh nötig ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullReason {
    Content,
    PartialLimit,
    Area,
    GrayInArea,
    Care,
    UnknownPanelState,
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelError {
    TooSoon(Duration),
    Busy,
    Hardware(String),
}

impl fmt::Display for PanelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PanelError::TooSoon(d) => write!(f, "next picture in {} s", d.as_secs()),
            PanelError::Busy => f.write_str("panel is busy"),
            PanelError::Hardware(why) => write!(f, "Panel: {why}"),
        }
    }
}

impl std::error::Error for PanelError {}

impl PanelError {
    /// For the interface; `Display` is for the log.
    pub fn say(&self) -> crate::Say {
        match self {
            PanelError::TooSoon(d) => crate::say!(de: "nächstes Bild erst in {} s", en: "Next picture in {} s at the earliest"; d.as_secs()),
            PanelError::Busy => crate::say!(de: "Panel ist beschäftigt", en: "The display is busy"),
            PanelError::Hardware(why) => crate::say!(de: "Panel: {why}", en: "Display: {why}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshKind {
    Full,
    Gray,
    Fast,
    Partial,
}

/// Refreshs je Art.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    pub full: u64,
    pub gray: u64,
    pub fast: u64,
    pub partial: u64,
}

impl Counts {
    fn add(&mut self, kind: RefreshKind, n: u32) {
        let field = match kind {
            RefreshKind::Full => &mut self.full,
            RefreshKind::Gray => &mut self.gray,
            RefreshKind::Fast => &mut self.fast,
            RefreshKind::Partial => &mut self.partial,
        };
        *field += u64::from(n);
    }

    fn plus(&mut self, c: &Counts) {
        self.full += c.full;
        self.gray += c.gray;
        self.fast += c.fast;
        self.partial += c.partial;
    }

    /// Alle Refreshs des ganzen Bilds.
    pub fn whole(&self) -> u64 {
        self.full + self.gray + self.fast
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wear {
    pub version: u32,
    /// Beginn der Zählung. 1970 = es wurde noch nichts gezählt.
    pub since: Timestamp,
    /// Geschätzte Vollrefreshs aus der Zeit vor dem Zähler.
    #[serde(default)]
    pub before: u64,
    #[serde(default)]
    pub totals: Counts,
    /// Aufsteigend, die letzten [`WEAR_DAYS`] Tage mit Refreshs.
    #[serde(default)]
    pub days: Vec<WearDay>,
    /// Ordentlich beendet. Fehlt es, können bis zu 6 h Teilrefreshs fehlen.
    #[serde(default)]
    pub clean: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WearDay {
    pub date: Date,
    pub counts: Counts,
}

impl Default for Wear {
    fn default() -> Self {
        Wear {
            version: 1,
            since: Timestamp::UNIX_EPOCH,
            before: 0,
            totals: Counts::default(),
            days: Vec::new(),
            clean: true,
        }
    }
}

impl Wear {
    /// Dieselbe Zählung, ergänzt um eine zweite desselben Displays.
    pub(crate) fn dazu(&self, w: &Wear) -> Wear {
        let mut out = self.clone();
        if out.since == Timestamp::UNIX_EPOCH {
            out.since = w.since;
        }
        out.before += w.before;
        out.totals.plus(&w.totals);
        for d in &w.days {
            match out.days.binary_search_by_key(&d.date, |o| o.date) {
                Ok(i) => out.days[i].counts.plus(&d.counts),
                Err(i) => out.days.insert(i, *d),
            }
        }
        let extra = out.days.len().saturating_sub(WEAR_DAYS);
        out.days.drain(..extra);
        out.clean &= w.clean;
        out
    }

    /// Zählt `n` Refreshs. `now` trägt die Ortszeit für den Tageswert. `since`
    /// wandert nur zurück, falls die Uhr beim ersten Mal vorging.
    pub fn record(&mut self, kind: RefreshKind, n: u32, now: &jiff::Zoned) {
        if self.since == Timestamp::UNIX_EPOCH || now.timestamp() < self.since {
            self.since = now.timestamp();
        }
        self.totals.add(kind, n);
        let date = now.date();
        let at = match self.days.binary_search_by_key(&date, |d| d.date) {
            Ok(i) => i,
            Err(i) => {
                self.days.insert(
                    i,
                    WearDay {
                        date,
                        counts: Counts::default(),
                    },
                );
                i
            }
        };
        self.days[at].counts.add(kind, n);
        let extra = self.days.len().saturating_sub(WEAR_DAYS);
        self.days.drain(..extra);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WearLevel {
    Ok,
    /// In diesem Tempo ist die Zyklenzahl vor den Jahren aufgebraucht.
    Pace,
    /// 80 % verbraucht.
    Near,
    /// Nennwert erreicht. Das Panel kann trotzdem weiterlaufen.
    Reached,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WearForecast {
    pub used_percent: Option<f32>,
    pub age_percent: Option<f32>,
    /// Alle Refreshs des ganzen Bilds, auch Grau und Schnell.
    pub per_day_full: f32,
    pub per_day_partial: f32,
    pub years_left: Option<f32>,
    /// `refreshes` oder `age`.
    pub limited_by: Option<String>,
    pub level: WearLevel,
}

/// Verbrauch gegen die Nennwerte, Tempo aus den letzten 30 vollständigen
/// Tagen. Tage ohne Refresh zählen mit; der laufende Tag und der Tag, an dem
/// die Zählung begann, nicht. Ohne belegten Nennwert keine Jahreszahl.
pub fn forecast(w: &Wear, l: &PanelLimits, today: Date) -> WearForecast {
    forecast_with(w, &Frueher::default(), l, today)
}

/// Samt dem, was frühere Speicherkarten gezählt haben. Das Tempo kommt nur aus
/// den eigenen Tagen.
pub fn forecast_with(w: &Wear, f: &Frueher, l: &PanelLimits, today: Date) -> WearForecast {
    let (per_day_full, per_day_partial) = per_day(w, today);
    let used_now = used(
        (w.before + w.totals.whole() + f.zaehler.whole()) as f64,
        (w.totals.partial + f.zaehler.partial) as f64,
        l,
    );
    let used_per_day = used(per_day_full, per_day_partial, l).unwrap_or(0.0);

    let begun = [w.since, Timestamp::from_second(f.seit).unwrap_or_default()]
        .into_iter()
        .filter(|t| *t != Timestamp::UNIX_EPOCH)
        .min()
        .map(|t| t.to_zoned(jiff::tz::TimeZone::UTC).date());
    let age_years = begun.map_or(0.0, |b| f64::from(days_between(b, today)) / DAYS_PER_YEAR);
    let rated_years = l.rated_years.filter(|&y| y > 0).map(f64::from);
    let age = rated_years.map(|y| age_years / y);

    let by_count = used_now.filter(|_| used_per_day > 0.0).map(|u| {
        (
            (1.0 - u).max(0.0) / used_per_day / DAYS_PER_YEAR,
            "refreshes",
        )
    });
    let by_age = rated_years.map(|y| ((y - age_years).max(0.0), "age"));
    let left = match (by_count, by_age) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    };

    let worst = used_now.unwrap_or(0.0).max(age.unwrap_or(0.0));
    let level = if worst >= 1.0 {
        WearLevel::Reached
    } else if worst >= 0.8 {
        WearLevel::Near
    } else if rated_years.is_some_and(|y| used_per_day * y * DAYS_PER_YEAR > 1.0) {
        WearLevel::Pace
    } else {
        WearLevel::Ok
    };
    WearForecast {
        used_percent: used_now.map(|u| (u * 100.0) as f32),
        age_percent: age.map(|a| (a * 100.0) as f32),
        per_day_full: per_day_full as f32,
        per_day_partial: per_day_partial as f32,
        years_left: left.map(|(y, _)| y as f32),
        limited_by: left.map(|(_, why)| why.to_string()),
        level,
    }
}

/// Tage bis zum Nennwert bei diesem Tempo. `None`, wenn keiner belegt ist.
pub fn days_left(w: &Wear, l: &PanelLimits, full: f64, partial: f64) -> Option<f64> {
    let now = used((w.before + w.totals.whole()) as f64, w.totals.partial as f64, l)?;
    let day = used(full, partial, l).filter(|d| *d > 0.0)?;
    Some((1.0 - now).max(0.0) / day)
}

/// Aktualisierungen, die vom Nennwert noch übrig sind.
pub fn cycles_left(w: &Wear, l: &PanelLimits) -> Option<u64> {
    let now = used((w.before + w.totals.whole()) as f64, w.totals.partial as f64, l)?;
    Some(((1.0 - now).max(0.0) * l.rated_full? as f64).round() as u64)
}

/// Verbrauchter Anteil, 1 = Nennwert. Ohne eigenen Nennwert zählt ein
/// Teilrefresh wie ein voller.
fn used(full: f64, partial: f64, l: &PanelLimits) -> Option<f64> {
    let rated_full = l.rated_full.filter(|&n| n > 0)? as f64;
    let rated_partial = l
        .rated_partial
        .filter(|&n| n > 0)
        .map_or(rated_full, |n| n as f64);
    Some(full / rated_full + partial / rated_partial)
}

fn per_day(w: &Wear, today: Date) -> (f64, f64) {
    let Some(first) = w.days.first() else {
        return (0.0, 0.0);
    };
    let window = today.saturating_sub(jiff::Span::new().days(AVERAGE_DAYS));
    let start = first
        .date
        .saturating_add(jiff::Span::new().days(1))
        .max(window);
    let days = days_between(start, today);
    if days <= 0 {
        return (0.0, 0.0);
    }
    let (full, partial) = w
        .days
        .iter()
        .filter(|d| d.date >= start && d.date < today)
        .fold((0, 0), |(f, p), d| {
            (f + d.counts.whole(), p + d.counts.partial)
        });
    (
        full as f64 / f64::from(days),
        partial as f64 / f64::from(days),
    )
}

fn days_between(from: Date, to: Date) -> i32 {
    from.until(to).map_or(0, |s| s.get_days())
}
