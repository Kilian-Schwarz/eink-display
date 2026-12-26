//! Wählt je Element die Anordnung, die im Feld am besten zu lesen ist.
//!
//! Ein Element nennt seine Möglichkeiten (`Form`), die erste ist die
//! bisherige. Gemessen wird der längste mögliche Inhalt, nicht der gezeigte:
//! Uhrzeit, Wochentag und Monat ändern die Wahl nie. `choose` ist eine reine
//! Funktion über diese Maße.

use crate::layout::{Block, Fit, Outcome, Setter};

/// Eine mögliche Anordnung.
#[derive(Clone, Debug)]
pub struct Form {
    /// Name in `properties.arrange`. Mehrere Formen dürfen denselben tragen.
    pub name: &'static str,
    pub block: Block,
    /// Längster möglicher Inhalt; fehlt er, zählt der gezeigte.
    pub probe: Option<Block>,
    /// Dasselbe für den Fall, dass statt der Uhrzeit das Datum dasteht. Die
    /// Wahl trifft trotzdem `probe`, damit beide Displayarten gleich aussehen.
    pub stand_in: Option<Block>,
    /// Größe der Hauptsache und des übrigen Texts in Schriftgrößen.
    pub lead: f32,
    pub second: f32,
    /// 1 = alles steht da, weniger bei gekürztem oder weggelassenem Text.
    pub rich: f32,
}

impl Form {
    pub fn new(name: &'static str, block: Block) -> Self {
        Form { name, block, probe: None, stand_in: None, lead: 1.0, second: 1.0, rich: 1.0 }
    }

    pub fn sizes(self, lead: f32, second: f32) -> Self {
        Form { lead, second, ..self }
    }

    pub fn probe(self, probe: Block) -> Self {
        Form { probe: Some(probe), ..self }
    }

    pub fn rich(self, rich: f32) -> Self {
        Form { rich, ..self }
    }
}

/// Maße einer Form im Feld.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    pub name: &'static str,
    /// Pixel der Hauptsache und des übrigen Texts.
    pub lead: f32,
    pub second: f32,
    /// Anteil des Inhalts, der zu sehen ist.
    pub shown: f32,
    /// Nichts abgeschnitten.
    pub whole: bool,
    /// 1: Ein Wort müsste mitten durch getrennt werden, 2: Die Spalten sind zu
    /// schmal für den Inhalt.
    pub torn: u8,
    /// Anteil von Breite und Höhe, der bemalt ist.
    pub wide: f32,
    pub high: f32,
    /// Schriftgröße, bei der die genaue Suche beginnt.
    pub size: u32,
}

/// So viel besser muss eine andere Anordnung sein, damit sie die bisherige
/// ablöst (Entscheidung 28).
const BETTER: f32 = 1.15;
/// Darunter ist Nebentext aus zwei Metern nicht zu lesen, ab `CLEAR` gut.
const SMALL: f32 = 16.0;
const CLEAR: f32 = 20.0;
/// So viele Schriftgrößen braucht eine Spalte mindestens.
const COLUMN: i32 = 11;

/// Ist `o` deutlich besser als die bisherige Anordnung `c`?
fn beats(c: &Measured, o: &Measured) -> bool {
    let merit = |m: &Measured| m.lead * m.shown;
    if merit(o) >= BETTER * merit(c) {
        return o.second >= CLEAR || o.second >= 0.85 * c.second;
    }
    let same = o.lead >= 0.97 * c.lead && o.shown >= c.shown;
    same && c.second < SMALL && o.second >= 1.3 * c.second
}

/// Lesbarkeit der Hauptsache samt Vollständigkeit zuerst, dann Nebentext,
/// Ausnutzung und Ausgewogenheit. 1 ist das Beste, was die Liste hergibt.
fn score(m: &Measured, lead: f32, second: f32) -> f32 {
    let filled = (m.wide * m.high).sqrt();
    let even = 1.0 - (m.wide - m.high).abs();
    0.62 * m.lead * m.shown / lead + 0.18 * m.second / second + 0.12 * filled + 0.08 * even
}

/// Nummer der besten Form. `wanted` legt den Namen fest, solange die Form ins
/// Feld passt. `loyal`: Die erste bleibt, wenn nichts deutlich besser ist.
pub fn choose(all: &[Measured], wanted: &str, loyal: bool) -> usize {
    if all.is_empty() {
        return 0;
    }
    let fixed = all.iter().any(|m| m.name == wanted && m.whole);
    let least = all.iter().map(|m| m.torn).min().unwrap_or(0);
    let open: Vec<usize> = (0..all.len())
        .filter(|&i| if fixed { all[i].name == wanted } else { all[i].torn == least })
        .collect();
    let top = |f: fn(&Measured) -> f32| {
        open.iter().map(|&i| f(&all[i])).fold(f32::MIN_POSITIVE, f32::max)
    };
    let (lead, second) = (top(|m| m.lead * m.shown), top(|m| m.second));
    let classic = open.first().copied().unwrap_or(0);
    let mut best = classic;
    let mut most = if loyal { f32::MIN } else { score(&all[classic], lead, second) };
    for &i in open.iter().skip(1) {
        if loyal && !beats(&all[classic], &all[i]) {
            continue;
        }
        let s = score(&all[i], lead, second);
        if s > most + 1e-4 {
            (best, most) = (i, s);
        }
    }
    best
}

/// Namen, die sich im Editor anbieten lassen: alles, was hineinpasst, und die
/// gewählte.
pub fn possible(all: &[Measured], chosen: usize) -> Vec<&'static str> {
    let mut names = Vec::new();
    let at = all.get(chosen).map(|m| m.name);
    // Kleiner als die Hälfte der besten Schrift ist keine Hilfe.
    let lead = all.iter().map(|m| m.lead).fold(0.0, f32::max);
    for m in all {
        if (Some(m.name) == at || m.whole && m.lead * 2.0 >= lead) && !names.contains(&m.name) {
            names.push(m.name);
        }
    }
    names
}

/// Schätzt, wie eine Form im Feld aussieht, ohne ein Zeichen zu bauen.
pub fn measure(
    setter: &mut Setter<'_, '_>,
    form: &Form,
    area: (i32, i32),
    size: u32,
    floor: u32,
    fit: Fit,
) -> Measured {
    setter.rough = true;
    // Zwei Prozent Luft: Gezeichnet wird in ganzen Pixeln.
    let narrow = (area.0 - area.0 / 50, area.1);
    let probe = form.probe.as_ref().unwrap_or(&form.block).neutral();
    let (p, at, outcome) = setter.fit_as(&probe, None, narrow, size, floor, fit, None);
    setter.rough = false;
    let total = probe.items();
    // In so schmalen Spalten bleibt von jedem Eintrag nur der Anfang.
    let cramped = probe.columns > 1 && area.0 < probe.columns as i32 * at as i32 * COLUMN;
    let torn = if cramped { 2 } else { u8::from(p.is_split()) };
    let whole = outcome != Outcome::Truncated && torn == 0 && p.ink.h <= area.1.max(1);
    let shown = match (whole || fit == Fit::Grow, total) {
        (true, _) => 1.0,
        (false, 0) => 0.5,
        (false, n) => (p.items as f32 / n as f32).min(0.9),
    };
    let cut = 0.3 * p.trimmed as f32 / total.max(1) as f32;
    let part = |ink: i32, room: i32| (ink as f32 / room.max(1) as f32).clamp(0.0, 1.0);
    Measured {
        name: form.name,
        lead: form.lead * at as f32,
        second: form.second * at as f32,
        shown: shown * form.rich * (1.0 - cut.min(0.3)),
        whole,
        torn,
        wide: part(p.ink.w, area.0),
        high: part(p.ink.h, area.1),
        size: at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(name: &'static str, lead: f32, second: f32) -> Measured {
        Measured { name, lead, second, shown: 1.0, whole: true, torn: 0, wide: 0.5, high: 0.5, size: 20 }
    }

    #[test]
    fn small_gains_keep_the_known_arrangement() {
        let all = [m("alt", 30.0, 20.0), m("neu", 34.0, 20.0)];
        assert_eq!(choose(&all, "auto", true), 0, "13 % reichen nicht");
        let all = [m("alt", 30.0, 20.0), m("neu", 35.0, 20.0)];
        assert_eq!(choose(&all, "auto", true), 1, "17 % reichen");
        let all = [m("alt", 30.0, 30.0), m("neu", 35.0, 12.0)];
        assert_eq!(choose(&all, "auto", true), 0, "nicht auf Kosten des übrigen Texts");
    }

    #[test]
    fn missing_content_and_unreadable_text_count() {
        let cut = Measured { shown: 0.5, whole: false, ..m("alt", 20.0, 20.0) };
        assert_eq!(choose(&[cut, m("neu", 18.0, 18.0)], "auto", true), 1);
        assert_eq!(choose(&[m("alt", 31.0, 13.0), m("neu", 31.0, 20.0)], "auto", true), 1);
        let less = Measured { shown: 0.85, ..m("neu", 24.0, 24.0) };
        assert_eq!(choose(&[m("alt", 22.0, 22.0), less], "auto", true), 0);
    }

    #[test]
    fn a_wish_counts_while_it_fits() {
        let mut all = [m("a", 30.0, 20.0), m("b", 60.0, 30.0), m("c", 16.0, 16.0)];
        assert_eq!(choose(&all, "c", true), 2);
        assert_eq!(choose(&all, "gibt es nicht", true), 1);
        all[2].whole = false;
        assert_eq!(choose(&all, "c", true), 1);
        assert_eq!(possible(&all, 1), ["a", "b"]);
    }

    #[test]
    fn a_torn_word_is_the_last_resort() {
        let torn = Measured { shown: 0.9, whole: false, torn: 1, ..m("neu", 30.0, 30.0) };
        let cut = Measured { shown: 0.4, whole: false, ..m("alt", 20.0, 20.0) };
        assert_eq!(choose(&[cut, torn], "auto", true), 0);
        assert_eq!(choose(&[torn], "auto", true), 0);
    }

    #[test]
    fn a_fuller_field_decides_between_equals() {
        let wide = Measured { wide: 0.9, high: 0.8, ..m("breit", 40.0, 20.0) };
        let all = [m("alt", 20.0, 10.0), m("neu", 40.0, 20.0), wide];
        assert_eq!(choose(&all, "auto", true), 2);
    }
}
