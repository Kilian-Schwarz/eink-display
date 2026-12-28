//! Uhr im Sekundentakt: Wunsch, Stand und Folgen für Display und Strom. Der
//! Wunsch gilt nur, solange das Programm läuft, und wird nirgends gespeichert.

use crate::say;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::energy::{self, Board};
use crate::ports::PortError;
use crate::wear::{days_left, PanelLimits, Wear};

/// Wählbare Takte in Sekunden.
pub const STEPS: [u32; 4] = [1, 5, 10, 30];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecondsFor {
    #[default]
    #[serde(rename = "10m")]
    TenMinutes,
    #[serde(rename = "1h")]
    Hour,
    /// Bis zur Ruhezeit, ohne sie bis 22 Uhr.
    #[serde(rename = "evening")]
    Evening,
    #[serde(rename = "forever")]
    Forever,
}

/// `POST /api/clock/seconds`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondsWish {
    pub step: u32,
    #[serde(default, rename = "for")]
    pub how_long: SecondsFor,
    /// `"forever"` bestätigt die Dauer ohne Ende.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

impl SecondsWish {
    pub fn check(&self) -> Result<(), PortError> {
        if !STEPS.contains(&self.step) {
            return Err(PortError::new(400, "invalid", say!(de: "Wähle 1, 5, 10 oder 30 Sekunden.", en: "Choose 1, 5, 10, or 30 seconds.")));
        }
        if self.how_long == SecondsFor::Forever && self.confirm.as_deref() != Some("forever") {
            return Err(PortError::new(
                409,
                "confirm_forever",
                say!(de: "Ohne Ende nutzt der Sekundentakt das Display stark ab. Bestätige das bitte ausdrücklich.", en: "Without an end, updating every few seconds wears out the display quickly. Please confirm that you want this."),
            ));
        }
        Ok(())
    }
}

/// Folgen eines Takts, wenn er immer liefe; Ruhezeit abgezogen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TickOption {
    /// Sekunden, 60 = Minutentakt.
    pub step: u32,
    pub per_day: u64,
    /// Tage, bis der Nennwert dieses Displays erreicht ist.
    pub days_left: Option<u32>,
    /// Geschätzter zusätzlicher Strom.
    pub extra_wh_day: f64,
}

/// Teil von `clock` in `GET /api/status`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockTicks {
    /// Gewünschter Takt der gezeigten Uhr in Sekunden, 0 = sie steht.
    pub tick_s: u32,
    /// Was das Display wirklich schafft; fehlt, solange keine Sekunden laufen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_s: Option<u32>,
    /// Gezeigte Seite, falls eine Uhr darauf ist.
    pub design: Option<String>,
    /// Ende des Sekundentakts; fehlt bei „dauerhaft“.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    /// Eingeschaltet, auch wenn er gerade ruht (Ruhezeit, Seite ohne Uhr).
    pub seconds: bool,
    pub possible: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<crate::Say>,
    /// Folgen des Takts, der gerade gilt.
    pub per_day: u64,
    pub days_left: Option<u32>,
    pub extra_wh_day: f64,
    /// Nennwert des Herstellers und was davon übrig ist.
    pub rated: Option<u64>,
    pub left: Option<u64>,
    /// Kürzester Takt, den dieses Display schafft; 0 = keiner.
    pub fastest_s: u32,
    /// Mit Sekunden verliert die Seite ihre Grautöne, solange sie laufen.
    pub plain: bool,
    pub options: Vec<TickOption>,
}

/// `actual`: was das Display bei Wunsch `step` schafft. `awake_s`: so lange
/// läuft die Uhr am Tag.
pub fn cost(step: u32, actual: u32, awake_s: u32, wear: &Wear, limits: &PanelLimits, board: &Board) -> TickOption {
    let per_day = f64::from(awake_s) / f64::from(actual.max(1));
    TickOption {
        step,
        per_day: per_day.round() as u64,
        days_left: days_left(wear, limits, 0.0, per_day).map(|d| d as u32),
        extra_wh_day: (energy::extra_wh(per_day, step < 60, board) * 10.0).round() / 10.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wear::Counts;

    fn wish(json: &str) -> SecondsWish {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn forever_needs_a_second_yes() {
        assert_eq!(wish(r#"{"step":1}"#).how_long, SecondsFor::TenMinutes);
        assert!(wish(r#"{"step":1,"for":"evening"}"#).check().is_ok());
        assert_eq!(wish(r#"{"step":1,"for":"forever"}"#).check().unwrap_err().status, 409);
        assert_eq!(wish(r#"{"step":1,"for":"forever","confirm":"ja"}"#).check().unwrap_err().status, 409);
        assert!(wish(r#"{"step":1,"for":"forever","confirm":"forever"}"#).check().is_ok());
        assert_eq!(wish(r#"{"step":2}"#).check().unwrap_err().status, 400);
    }

    #[test]
    fn days_count_what_is_left_on_this_panel() {
        let limits = PanelLimits {
            min_full_gap: std::time::Duration::from_secs(180),
            min_partial_gap: None,
            max_partials: Some(11),
            max_partial_area: None,
            partial_over_gray: true,
            max_untouched: std::time::Duration::from_secs(86_400),
            rated_full: Some(1_000_000),
            rated_partial: None,
            rated_years: Some(5),
        };
        let board = Board::of("Raspberry Pi Zero W").unwrap();
        let fresh = cost(1, 1, 17 * 3600, &Wear::default(), &limits, &board);
        assert_eq!((fresh.per_day, fresh.days_left), (61_200, Some(16)));
        let half = Wear { totals: Counts { partial: 500_000, ..Counts::default() }, ..Wear::default() };
        assert_eq!(cost(1, 1, 17 * 3600, &half, &limits, &board).days_left, Some(8));
        assert_eq!(cost(60, 60, 17 * 3600, &half, &limits, &board).per_day, 1020);
        // Ein Display, das nur alle zwei Sekunden kann.
        let slow = cost(1, 2, 17 * 3600, &half, &limits, &board);
        assert_eq!((slow.step, slow.per_day, slow.days_left), (1, 30_600, Some(16)));
        assert_eq!(crate::wear::cycles_left(&half, &limits), Some(500_000));
        // Ohne Nennwert keine Zahl.
        let none = PanelLimits { rated_full: None, ..limits };
        assert_eq!(cost(1, 1, 86_400, &half, &none, &board).days_left, None);
        assert!(fresh.extra_wh_day > 0.5 && fresh.extra_wh_day < 5.0, "{fresh:?}");
    }
}
