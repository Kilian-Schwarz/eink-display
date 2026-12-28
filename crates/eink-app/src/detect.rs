//! Welcher Treiber gilt: Erkennung, gespeicherte Wahl und Einstellung
//! zusammen. Das S/W-Display weist sich sicher aus. Das farbige nennt seinen
//! Typ nicht; auf einem neuen Rahmen gilt ein bereites Display ohne Ausweis
//! darum als das farbige. Sonst bliebe es leer, und ohne den QR-Code darauf
//! käme niemand zur Auswahl.

use eink_core::{say, Gray4Source, PanelFound, PanelRecord, PanelSource, PanelType, Settings};
use eink_panel::{Confidence, Gray4, Unknown, Verdict};
use jiff::Timestamp;

use crate::panel::display_type;

/// Was neben der Messung zählt.
pub struct Known<'a> {
    pub choice: PanelType,
    pub record: Option<&'a PanelRecord>,
    /// `settings.json`, wie sie wirklich dasteht, ohne Vorgaben.
    pub raw: &'a Settings,
}

pub fn judge(
    verdict: &Verdict,
    fingerprint: Option<String>,
    known: &Known<'_>,
    now: Timestamp,
) -> PanelFound {
    let record = |kind: &str, source, gray4| {
        PanelFound::Ready(PanelRecord {
            version: 1,
            display_type: kind.to_string(),
            source,
            fingerprint: fingerprint.clone(),
            gray4,
            checked: now,
        })
    };
    let fixed = known.choice.display_type();
    // Von Hand bestätigt, und es ist noch dasselbe Display.
    let confirmed = known
        .record
        .filter(|r| r.source == PanelSource::Confirmed)
        .filter(|r| fingerprint.is_some() && r.fingerprint == fingerprint);

    match *verdict {
        Verdict::Found { model, confidence, gray4 } => {
            let kind = display_type(model);
            let gray4 = gray4.map(|g| match g {
                Gray4::Memory => Gray4Source::Memory,
                Gray4::Registers => Gray4Source::Registers,
            });
            match fixed {
                Some(want) if want == kind => record(kind, PanelSource::Fixed, gray4),
                Some(_) if confidence == Confidence::Certain => {
                    PanelFound::Confirm { suggested: kind.into() }
                }
                Some(want) => record(want, PanelSource::Fixed, None),
                None if confidence == Confidence::Certain => {
                    record(kind, PanelSource::Detected, gray4)
                }
                None => match confirmed {
                    Some(r) => record(
                        &r.display_type,
                        PanelSource::Confirmed,
                        gray4.filter(|_| r.display_type == kind),
                    ),
                    None => PanelFound::Confirm { suggested: kind.into() },
                },
            }
        }
        Verdict::Unsupported(name) => PanelFound::Unsupported { name: name.into() },
        Verdict::Unknown(Unknown::NotReady | Unknown::Unstable) => PanelFound::NoHardware,
        Verdict::Unknown(why) => {
            if let Some(want) = fixed {
                return record(want, PanelSource::Fixed, None);
            }
            if let Some(r) = confirmed {
                return record(&r.display_type, PanelSource::Confirmed, r.gray4);
            }
            // Bestand der Go-Version: ausdrücklich eingestellt und bisher so
            // betrieben. Gilt genau einmal, danach zählt `panel.json`.
            if known.record.is_none() && crate::panel::model(&known.raw.display_type).is_some() {
                return record(&known.raw.display_type, PanelSource::Confirmed, None);
            }
            // War hier zuletzt ein S/W-Display, sitzt eher das Kabel locker.
            let color = eink_core::settings::DISPLAY_7IN3_E;
            if why != Unknown::Incomplete && known.record.is_none_or(|r| r.display_type == color) {
                return record(color, PanelSource::Detected, None);
            }
            PanelFound::Choose { reason: say!(de: "Das Display nennt seinen Typ nicht.", en: "The display doesn’t report its type.") }
        }
    }
}

/// Anderes Display als beim letzten Mal: Zähler und Bild gelten nicht mehr.
pub fn swapped(old: Option<&PanelRecord>, new: &PanelRecord) -> bool {
    old.is_some_and(|o| {
        o.display_type != new.display_type
            || (o.fingerprint.is_some()
                && new.fingerprint.is_some()
                && o.fingerprint != new.fingerprint)
    })
}

/// Ausgabe von `eink panel detect`.
pub fn report(t: &mut impl eink_panel::Transport) -> Result<String, String> {
    let (probe, d) = eink_panel::detect(t).map_err(|e| e.to_string())?;
    Ok(format!("{probe}\n{:?}\n{}\n", d.verdict, d.evidence.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eink_core::settings::{DISPLAY_7IN3_E, DISPLAY_7IN5_V2};
    use eink_panel::Model;

    fn found(model: Model, confidence: Confidence) -> Verdict {
        Verdict::Found { model, confidence, gray4: Some(Gray4::Registers) }
    }

    fn run(v: Verdict, fp: &str, choice: PanelType, rec: Option<&PanelRecord>, raw: &str) -> PanelFound {
        let raw = Settings { display_type: raw.into(), ..Settings::default() };
        judge(&v, Some(fp.into()), &Known { choice, record: rec, raw: &raw }, Timestamp::UNIX_EPOCH)
    }

    fn rec(kind: &str, source: PanelSource, fp: &str) -> PanelRecord {
        PanelRecord {
            version: 1,
            display_type: kind.into(),
            source,
            fingerprint: Some(fp.into()),
            gray4: None,
            checked: Timestamp::UNIX_EPOCH,
        }
    }

    fn ready(f: PanelFound) -> (String, PanelSource) {
        match f {
            PanelFound::Ready(r) => (r.display_type, r.source),
            other => panic!("{other:?}"),
        }
    }

    const BW: Model = Model::Epd7in5V2;

    #[test]
    fn certain_wins_over_old_settings() {
        let f = run(found(BW, Confidence::Certain), "a", PanelType::Auto, None, DISPLAY_7IN3_E);
        assert_eq!(ready(f), (DISPLAY_7IN5_V2.into(), PanelSource::Detected));
    }

    #[test]
    fn likely_asks_unless_confirmed_before() {
        let v = found(BW, Confidence::Likely);
        let f = run(v, "a", PanelType::Auto, None, "");
        assert_eq!(f, PanelFound::Confirm { suggested: DISPLAY_7IN5_V2.into() });
        let r = rec(DISPLAY_7IN5_V2, PanelSource::Confirmed, "a");
        assert_eq!(ready(run(v, "a", PanelType::Auto, Some(&r), "")).1, PanelSource::Confirmed);
        assert!(matches!(run(v, "b", PanelType::Auto, Some(&r), ""), PanelFound::Confirm { .. }));
    }

    #[test]
    fn fixed_choice_never_drives_a_contradicting_panel() {
        let f = run(found(BW, Confidence::Certain), "a", PanelType::E73, None, "");
        assert_eq!(f, PanelFound::Confirm { suggested: DISPLAY_7IN5_V2.into() });
        let f = run(Verdict::Unknown(Unknown::NoAnswer), "a", PanelType::E73, None, "");
        assert_eq!(ready(f), (DISPLAY_7IN3_E.into(), PanelSource::Fixed));
    }

    #[test]
    fn unknown_uses_the_old_installation_once() {
        let v = Verdict::Unknown(Unknown::NoAnswer);
        let f = run(v, "ff", PanelType::Auto, None, DISPLAY_7IN3_E);
        assert_eq!(ready(f), (DISPLAY_7IN3_E.into(), PanelSource::Confirmed));
        let r = rec(DISPLAY_7IN5_V2, PanelSource::Detected, "a");
        assert!(matches!(
            run(v, "ff", PanelType::Auto, Some(&r), DISPLAY_7IN3_E),
            PanelFound::Choose { .. }
        ));
    }

    #[test]
    fn a_silent_panel_on_a_new_frame_is_the_color_one() {
        for u in [Unknown::NoAnswer, Unknown::Unrecognised] {
            let v = Verdict::Unknown(u);
            let PanelFound::Ready(r) = run(v, "ff", PanelType::Auto, None, "") else { panic!("{u:?}") };
            assert_eq!((r.display_type.as_str(), r.source), (DISPLAY_7IN3_E, PanelSource::Detected));
            // Beim nächsten Start ebenso, auch wenn die Antwort anders rauscht.
            assert_eq!(ready(run(v, "00", PanelType::Auto, Some(&r), DISPLAY_7IN3_E)).0, DISPLAY_7IN3_E);
        }
        let v = Verdict::Unknown(Unknown::Incomplete);
        assert!(matches!(run(v, "c", PanelType::Auto, None, ""), PanelFound::Choose { .. }));
    }

    #[test]
    fn nothing_is_driven_without_hardware() {
        for u in [Unknown::NotReady, Unknown::Unstable] {
            let f = run(Verdict::Unknown(u), "a", PanelType::V75, None, DISPLAY_7IN5_V2);
            assert_eq!(f, PanelFound::NoHardware);
        }
        let f = run(Verdict::Unsupported("X"), "a", PanelType::Auto, None, "");
        assert_eq!(f, PanelFound::Unsupported { name: "X".into() });
    }

    #[test]
    fn swap_is_seen_by_type_or_fingerprint() {
        let a = rec(DISPLAY_7IN5_V2, PanelSource::Detected, "a");
        assert!(!swapped(None, &a) && !swapped(Some(&a), &a));
        assert!(swapped(Some(&a), &rec(DISPLAY_7IN5_V2, PanelSource::Detected, "b")));
        assert!(swapped(Some(&a), &rec(DISPLAY_7IN3_E, PanelSource::Detected, "a")));
    }

    #[test]
    fn report_names_verdict_and_reasons() {
        let mut t = eink_panel::Recorder::default();
        let text = report(&mut t).unwrap();
        assert!(text.contains("Unknown"), "{text}");
        assert!(!t.powered, "Display bleibt unter Strom");
    }
}
