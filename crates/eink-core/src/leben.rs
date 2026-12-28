//! Lebensdauer des Displays über mehrere Speicherkarten hinweg (`leben.json`).
//! Was dieser Rahmen selbst zählt, steht in `wear.json` und hat immer recht.
//! Was frühere Karten gezählt haben, liegt getrennt daneben und kommt vom Server.

use crate::say;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::wear::{Counts, Wear};

const TAG_S: i64 = 24 * 3600;
/// So lange lässt sich „Display getauscht“ zurücknehmen.
pub const RUECKGAENGIG_S: i64 = 7 * TAG_S;
/// 01.01.2020, davor gab es keinen Rahmen.
const FRUEHESTENS: i64 = 1_577_836_800;
/// Mehr schafft kein Display: Ein ganzes Bild dauert einige Sekunden.
const GANZE_JE_TAG: u64 = 20_000;
/// Eine Uhr mit Sekunden wechselt 86.400-mal am Tag einen Ausschnitt.
const TEILE_JE_TAG: u64 = 86_400;
/// Ein Start dauert rund eine Minute.
const STARTS_JE_TAG: u64 = 1440;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Beginn {
    /// Neue Speicherkarte oder erster Start: dasselbe Display zählt weiter.
    #[default]
    Karte,
    /// Neues Display, neue Akte.
    Display,
}

/// Was frühere Karten für dasselbe Display gezählt haben.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frueher {
    pub zaehler: Counts,
    pub stunden: u64,
    pub starts: u64,
    /// Sekunden seit 1970, 0 = nichts bekannt.
    pub seit: i64,
}

/// Stand vor „Display getauscht“.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vorher {
    serie: String,
    beginn: Beginn,
    starts: u32,
    sekunden: u64,
    frueher: Frueher,
    wear: Wear,
    /// Sekunden seit 1970.
    bis: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Leben {
    pub version: u32,
    /// Zufall, 32 Hexziffern. Leer, bis das Programm zum ersten Mal startet.
    pub serie: String,
    pub beginn: Beginn,
    pub starts: u32,
    pub sekunden: u64,
    pub frueher: Frueher,
    /// In `wear.json` stand schon etwas. Ist sie später leer, ging sie verloren.
    pub gezaehlt: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vorher: Option<Vorher>,
}

pub fn leer(w: &Wear) -> bool {
    w.totals == Counts::default() && w.before == 0
}

impl Leben {
    fn neu(serie: String, beginn: Beginn) -> Self {
        Leben { version: 1, serie, beginn, ..Leben::default() }
    }

    /// Ein Start des Programms. `serie` ist frischer Zufall und zählt nur, wenn
    /// eine neue Zählung beginnt.
    pub fn start(&mut self, w: &Wear, serie: String) {
        if self.serie.is_empty() || self.gezaehlt && leer(w) {
            *self = Self::neu(serie, Beginn::Karte);
        }
        self.starts = self.starts.saturating_add(1);
        self.gezaehlt |= !leer(w);
    }

    /// Neues Display. Ist noch gar nichts gezählt, bleibt der Rückweg stehen,
    /// sonst nähme ihn ein zweites Tippen weg.
    pub fn getauscht(&mut self, w: &Wear, serie: String, now: i64) {
        if self.beginn == Beginn::Display && leer(w) {
            return;
        }
        let neu = Self::neu(serie, Beginn::Display);
        let alt = std::mem::replace(self, neu);
        self.vorher = Some(Vorher {
            serie: alt.serie,
            beginn: alt.beginn,
            starts: alt.starts,
            sekunden: alt.sekunden,
            frueher: alt.frueher,
            wear: w.clone(),
            bis: now.saturating_add(RUECKGAENGIG_S),
        });
    }

    pub fn rueckgaengig_bis(&self, now: i64) -> Option<i64> {
        self.vorher.as_ref().map(|v| v.bis).filter(|bis| now < *bis)
    }

    /// Doch kein neues Display: Die alte Zählung geht weiter, das inzwischen
    /// Gezählte kommt dazu.
    pub fn zurueck(&mut self, w: &Wear, now: i64) -> Option<Wear> {
        self.rueckgaengig_bis(now)?;
        let v = self.vorher.take()?;
        let wear = v.wear.dazu(w);
        *self = Leben {
            version: 1,
            serie: v.serie,
            beginn: v.beginn,
            starts: v.starts.saturating_add(self.starts),
            sekunden: v.sekunden.saturating_add(self.sekunden),
            frueher: v.frueher,
            gezaehlt: !leer(&wear),
            vorher: None,
        };
        Some(wear)
    }

    /// Antwort des Servers. Sie ändert nie, was hier gezählt wurde, und senkt
    /// auch nichts, was er früher gesagt hat. `Err`: warum sie nicht stimmen kann.
    pub fn uebernehmen(&mut self, neu: &Frueher, w: &Wear, now: i64) -> Result<(), crate::Say> {
        if (neu.zaehler, neu.stunden, neu.starts) == (Counts::default(), 0, 0) {
            return Ok(());
        }
        if self.beginn == Beginn::Display {
            return Err(say!(de: "Dieses Display hat hier angefangen, davor gab es nichts.", en: "This display started here, there was nothing before."));
        }
        let eigen = if w.since == Timestamp::UNIX_EPOCH { now } else { w.since.as_second().min(now) };
        if !(FRUEHESTENS..=eigen).contains(&neu.seit) {
            return Err(say!(de: "Der Beginn der früheren Zählung passt nicht.", en: "The start of the earlier count doesn’t fit."));
        }
        // Angefangene Tage und Stunden zählen ganz.
        let spanne = (now - neu.seit).unsigned_abs();
        let tage = spanne / TAG_S.unsigned_abs() + 1;
        let z = &neu.zaehler;
        let ganze = z.full.saturating_add(z.gray).saturating_add(z.fast);
        if ganze > tage.saturating_mul(GANZE_JE_TAG) || z.partial > tage.saturating_mul(TEILE_JE_TAG) {
            return Err(say!(de: "So oft kann das Display seitdem nicht gewechselt haben.", en: "The display can’t have changed that often since then."));
        }
        if neu.stunden > spanne.div_ceil(3600) {
            return Err(say!(de: "So viele Stunden sind seitdem nicht vergangen.", en: "That many hours haven’t passed since then."));
        }
        if neu.starts > tage.saturating_mul(STARTS_JE_TAG) {
            return Err(say!(de: "So oft kann der Rahmen seitdem nicht gestartet sein.", en: "The frame can’t have started that often since then."));
        }
        let f = &mut self.frueher;
        f.zaehler = Counts {
            full: f.zaehler.full.max(z.full),
            gray: f.zaehler.gray.max(z.gray),
            fast: f.zaehler.fast.max(z.fast),
            partial: f.zaehler.partial.max(z.partial),
        };
        f.stunden = f.stunden.max(neu.stunden);
        f.starts = f.starts.max(neu.starts);
        f.seit = if f.seit == 0 { neu.seit } else { f.seit.min(neu.seit) };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JETZT: i64 = 1_900_000_000;

    fn wear(full: u64, partial: u64, since: i64) -> Wear {
        Wear {
            since: Timestamp::from_second(since).unwrap(),
            totals: Counts { full, partial, ..Counts::default() },
            ..Wear::default()
        }
    }

    fn frueher(full: u64, partial: u64, tage: i64) -> Frueher {
        Frueher { zaehler: Counts { full, partial, ..Counts::default() }, stunden: 10, starts: 3, seit: JETZT - tage * TAG_S }
    }

    fn karte() -> Leben {
        let mut l = Leben::default();
        l.start(&Wear::default(), "a".repeat(32));
        l
    }

    #[test]
    fn the_server_only_ever_raises_what_came_before() {
        let w = wear(5, 7, JETZT - TAG_S);
        let mut l = karte();
        l.uebernehmen(&frueher(900, 4000, 100), &w, JETZT).unwrap();
        let hoch = l.frueher;
        // Weniger, gar nichts, oder nur in einem Feld mehr.
        l.uebernehmen(&frueher(3, 2, 90), &w, JETZT).unwrap();
        l.uebernehmen(&Frueher::default(), &w, JETZT).unwrap();
        assert_eq!(l.frueher, hoch);
        l.uebernehmen(&frueher(1, 5000, 90), &w, JETZT).unwrap();
        assert_eq!((l.frueher.zaehler.full, l.frueher.zaehler.partial, l.frueher.seit), (900, 5000, hoch.seit));
    }

    #[test]
    fn what_cannot_be_is_refused_and_changes_nothing() {
        let w = wear(5, 7, JETZT - TAG_S);
        let mut l = karte();
        let gut = frueher(900, 4000, 100);
        l.uebernehmen(&gut, &w, JETZT).unwrap();
        let vorher = l.clone();
        for (was, schlecht) in [
            ("vor 2020", Frueher { seit: FRUEHESTENS - 1, ..gut }),
            ("1970", Frueher { seit: 0, ..gut }),
            ("kleinste Zahl", Frueher { seit: i64::MIN, ..gut }),
            ("Zukunft", Frueher { seit: JETZT + 1, ..gut }),
            ("nach dem eigenen Beginn", Frueher { seit: JETZT - TAG_S + 1, ..gut }),
            ("zu viele ganze Bilder", frueher(101 * GANZE_JE_TAG + 1, 0, 100)),
            ("zu viele Ausschnitte", frueher(0, 101 * TEILE_JE_TAG + 1, 100)),
            ("Überlauf", Frueher { zaehler: Counts { full: u64::MAX, gray: u64::MAX, fast: 9, partial: 0 }, ..gut }),
            ("zu viele Stunden", Frueher { stunden: 2401, ..gut }),
            ("zu viele Starts", Frueher { starts: 101 * STARTS_JE_TAG + 1, ..gut }),
        ] {
            assert!(l.uebernehmen(&schlecht, &w, JETZT).is_err(), "{was}");
            assert_eq!(l, vorher, "{was}");
        }
        // Genau an der Grenze geht es.
        let rand = Frueher { stunden: 2400, starts: 101 * STARTS_JE_TAG, ..frueher(101 * GANZE_JE_TAG, 101 * TEILE_JE_TAG, 100) };
        l.uebernehmen(&rand, &w, JETZT).unwrap();
        assert_eq!(l.frueher.stunden, 2400);
    }

    #[test]
    fn a_lost_counter_starts_a_new_series_and_a_restart_does_not() {
        let mut l = karte();
        let (a, b) = ("a".repeat(32), "b".repeat(32));
        l.start(&wear(5, 0, JETZT), b.clone());
        assert_eq!((&l.serie, l.starts, l.gezaehlt), (&a, 2, true));
        l.start(&Wear::default(), b.clone());
        assert_eq!((&l.serie, l.starts, l.beginn, l.gezaehlt), (&b, 1, Beginn::Karte, false));
    }

    #[test]
    fn a_new_display_starts_at_zero_and_can_be_taken_back() {
        let alt = wear(500, 60, JETZT - 9 * TAG_S);
        let mut l = karte();
        l.uebernehmen(&frueher(900, 4000, 100), &alt, JETZT).unwrap();
        l.getauscht(&alt, "b".repeat(32), JETZT);
        assert_eq!((l.beginn, l.frueher, l.starts), (Beginn::Display, Frueher::default(), 0));
        // Eine verspätete Antwort zum alten Display gehört nicht zum neuen.
        assert!(l.uebernehmen(&frueher(900, 4000, 100), &Wear::default(), JETZT).is_err());
        // Zweimal getippt: Der Rückweg bleibt.
        l.getauscht(&Wear::default(), "c".repeat(32), JETZT + 5);
        assert_eq!(l.serie, "b".repeat(32));

        let neu = wear(2, 3, JETZT);
        let mut spaet = l.clone();
        assert!(spaet.zurueck(&neu, JETZT + RUECKGAENGIG_S).is_none() && spaet == l);
        let w = l.zurueck(&neu, JETZT + RUECKGAENGIG_S - 1).unwrap();
        assert_eq!((w.totals.full, w.totals.partial, w.since), (502, 63, alt.since));
        assert_eq!((l.serie, l.frueher.zaehler.full, l.vorher), ("a".repeat(32), 900, None));
    }
}
