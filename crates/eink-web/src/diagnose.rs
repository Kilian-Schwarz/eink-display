//! Was der Betreiber des Servers bei eingeschalteter Diagnose abrufen kann:
//! Tag, Art aus einer festen Liste, Anzahl und die Fassung des Programms.
//! Quelle ist das Tagesprotokoll; dessen Zusätze werden nie übernommen.

use eink_core::Diary;
use eink_tunnel::stand::{Diagnose, Eintrag, Ereignis, MAX_EREIGNISSE};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::ToSpan;

use crate::api::Ctx;

/// So viele Tage zurück.
const TAGE: i64 = 14;

/// Bezeichnung im Tagesprotokoll und was davon hinausgeht. Alles andere bleibt hier.
const ARTEN: &[(&str, Ereignis)] = &[
    ("start", Ereignis::Start),
    ("update", Ereignis::UpdateGelungen),
    ("storage_low", Ereignis::SpeicherKnapp),
    ("panel_failed", Ereignis::DisplayAntwortetNicht),
    ("line_lost", Ereignis::LeitungAbgerissen),
];

pub fn liste(ctx: &Ctx) -> Diagnose {
    aus(&ctx.app.store.diary(), ctx.app.clock.now().to_zoned(TimeZone::UTC).date())
}

fn aus(buch: &Diary, heute: Date) -> Diagnose {
    let von = heute.saturating_sub(TAGE.days());
    // Östlich von Greenwich beginnt der Tag früher.
    let bis = heute.saturating_add(1.day());
    let mut eintraege = Vec::new();
    for (tag, arten) in &buch.periods {
        // Beginn des Tages in Weltzeit: Der echte verriete die Zeitzone.
        let Some(tag) = tag.parse::<Date>().ok().filter(|t| tag.len() == 10 && (von..=bis).contains(t)) else { continue };
        let Ok(zeit) = tag.to_zoned(TimeZone::UTC) else { continue };
        for (name, art) in ARTEN {
            if let Some(e) = arten.get(*name).filter(|e| e.n > 0) {
                eintraege.push(Eintrag { zeit: zeit.timestamp().as_second(), art: *art, anzahl: u32::try_from(e.n).unwrap_or(u32::MAX) });
            }
        }
    }
    let zuviel = eintraege.len().saturating_sub(MAX_EREIGNISSE);
    eintraege.drain(..zuviel);
    Diagnose { fassung: env!("CARGO_PKG_VERSION").into(), eintraege }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use eink_core::DiaryEvent;
    use serde_json::{json, Value};

    /// Eigene Liste, nicht aus `ARTEN`: Wer dort etwas ergänzt, entscheidet hier noch einmal.
    const ERLAUBT: [&str; 5] = ["start", "update_gelungen", "speicher_knapp", "display_antwortet_nicht", "leitung_abgerissen"];
    const KOEDER: [&str; 6] = ["Musterwlan", "192.168.1.20", "Hannover", "Oma Erna.jpg", "https://heim.example/kalender", "0a:1b:2c:3d:4e:5f"];

    /// Nur bekannte Schlüssel, nur Zahlen und Wörter aus der Liste.
    pub(crate) fn nur_erlaubtes(v: &Value) {
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(v), ["eintraege", "fassung"]);
        let fassung = v["fassung"].as_str().unwrap();
        assert!(fassung.len() <= 20 && fassung.starts_with(|c: char| c.is_ascii_digit()) && fassung == env!("CARGO_PKG_VERSION"));
        for e in v["eintraege"].as_array().unwrap() {
            assert_eq!(keys(e), ["anzahl", "art", "zeit"]);
            assert!(ERLAUBT.contains(&e["art"].as_str().unwrap()), "{e}");
            assert!(e["anzahl"].is_u64() && e["zeit"].as_i64().unwrap() % 86_400 == 0, "{e}");
        }
    }

    #[test]
    fn only_listed_words_and_numbers_leave() {
        let mut buch = Diary::default();
        for tag in ["2027-03-10", "2027-03-09", "2027-02-24", "2027-02-23", "2027-03-12", "2027-03", "2027", "Hannover"] {
            let p = buch.periods.entry(tag.into()).or_default();
            for k in KOEDER {
                p.insert(k.into(), DiaryEvent { n: 7, note: k.into() });
                p.insert(format!("error_{k}"), DiaryEvent { n: 7, note: k.into() });
            }
            for (name, _) in ARTEN {
                p.insert((*name).into(), DiaryEvent { n: 3, note: KOEDER.join(" ") });
            }
            for k in ["photo_added", "energy_wh", "other", "start "] {
                p.insert(k.into(), DiaryEvent { n: 1, note: String::new() });
            }
        }
        let d = aus(&buch, "2027-03-10".parse().unwrap());
        let v = json!(d);
        nur_erlaubtes(&v);
        assert_eq!(d.eintraege.len(), 3 * ARTEN.len(), "nur die letzten zwei Wochen, keine Monate");
        assert_eq!(v["eintraege"][0], json!({ "zeit": 1_803_427_200, "art": "start", "anzahl": 3 }));
        let text = v.to_string();
        for k in KOEDER {
            assert!(!text.contains(k), "{k}");
        }
        assert!(Diagnose::lesen(text.as_bytes()).is_some(), "der Server nimmt es an");
    }

    #[test]
    fn huge_counts_and_an_empty_book() {
        let mut buch = Diary::default();
        assert!(aus(&buch, "2027-03-10".parse().unwrap()).eintraege.is_empty());
        buch.periods.entry("2027-03-10".into()).or_default().insert("start".into(), DiaryEvent { n: u64::MAX, note: String::new() });
        assert_eq!(aus(&buch, "2027-03-10".parse().unwrap()).eintraege[0].anzahl, u32::MAX);
    }
}
