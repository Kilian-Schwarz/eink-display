//! Was der Rahmen dem Server über sich sagt: Antworten auf `/leitung/…`.
//! Der Server fragt, der Rahmen schickt nie von selbst.

use serde::{Deserialize, Serialize};

use crate::link::ist_anzeigename;
use crate::login::unhex;

/// So lange hält der Rahmen `GET /leitung/stand?nach=<nr>` offen, solange sich
/// nichts ändert. Der Server gibt nach [`GEDULD_SERVER`] auf.
pub const GEDULD: u64 = 600;
pub const GEDULD_SERVER: u64 = 660;
pub const MAX_STAND: usize = 8 << 10;
pub const MAX_DIAGNOSE: usize = 64 << 10;
pub const MAX_EREIGNISSE: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zustand {
    Gut,
    /// Es gibt etwas zu tun, zu sehen in der Oberfläche.
    Hinweis,
    Stoerung,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Art {
    /// Noch niemandem zugeordnet, oder „Alle entfernen und neu verbinden“.
    Neu,
    /// Weitere Person oder weiteres Handy für den bestehenden Haushalt.
    Dazu,
}

/// Ein offener Einrichtungslink.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Angebot {
    /// [`crate::link::Karte::pruefsumme`]
    pub pruefsumme: String,
    pub art: Art,
    pub sekunden: u32,
}

/// Aktualisierungen des Displays je Art, seit Beginn dieser Zählung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zaehler {
    pub voll: u64,
    pub grau: u64,
    pub schnell: u64,
    pub teil: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Beginn {
    /// Neue Speicherkarte oder erster Start: dasselbe Display zählt weiter.
    Karte,
    /// Jemand hat „Display getauscht“ gewählt: neues Display, neue Akte.
    Display,
}

/// Lebensdauer. Neu höchstens einmal am Tag, sonst fehlt das Feld im Stand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leben {
    /// Zufall, entsteht mit der Zählung. Ein Tausch der Karte beginnt eine neue.
    pub serie: String,
    pub beginn: Beginn,
    /// Sekunden seit 1970.
    pub seit: i64,
    /// Prüfsumme der Seriennummer, siehe [`hardware`].
    pub hardware: String,
    pub display: String,
    pub zaehler: Zaehler,
    pub stunden: u32,
    pub starts: u32,
    /// Höchste Temperatur des Rechners am letzten Tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grad: Option<i16>,
}

/// `POST /leitung/leben`: was frühere Speicherkarten für dasselbe Display
/// gezählt haben. Der Rahmen hält es getrennt und meldet es nie zurück.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frueher {
    pub frueher: Zaehler,
    pub stunden: u64,
    pub starts: u64,
    /// Beginn der ganzen Zählung, Sekunden seit 1970.
    pub seit: i64,
}

/// So verlässt die Seriennummer den Rahmen. Der Server speichert davon nur
/// einen Wert, den er mit einem eigenen Schlüssel gebildet hat.
pub fn hardware(seriennummer: &str) -> String {
    let text = format!("eink hardware v1\0{}", seriennummer.trim_matches(['\0', '\n', ' ']).to_ascii_lowercase());
    crate::login::hex(ring::digest::digest(&ring::digest::SHA256, text.as_bytes()).as_ref())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stand {
    /// Steigt mit jeder Änderung; beginnt nach einem Neustart irgendwo.
    pub nr: u64,
    pub name: String,
    /// Kennzeichen des gezeigten Bildes, 16 Hexziffern. Wechselt mit dem Bild.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bild: Option<String>,
    pub zustand: Zustand,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angebot: Option<Angebot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leben: Option<Leben>,
    /// Bis dahin darf der Betreiber technische Protokolle abrufen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnose_bis: Option<i64>,
    /// Welche Wege der Rahmen kennt (`routen::WEGE`).
    #[serde(default = "crate::routen::erste")]
    pub wege: u32,
    /// Frischer Zufall, 64 Hexziffern, siehe [`crate::probe`]. Fehlt er, kennt der
    /// Rahmen das Anmelden mit dem Passkey noch nicht und fragt beim Verbinden nach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<String>,
    /// Direkte Verbindung im eigenen Netz ([`crate::direkt::FASSUNG`]); 0: geht nicht.
    #[serde(default, skip_serializing_if = "null")]
    pub direkt: u32,
    /// Darf auf der Anmeldeseite erscheinen, wenn ein Browser ihn zu Hause
    /// erreicht ([`crate::direkt::Gruss`], [`crate::direkt::FINDEN`]); 0: geht nicht oder soll nicht.
    #[serde(default, skip_serializing_if = "null")]
    pub finden: u32,
}

fn null(n: &u32) -> bool {
    *n == 0
}

const MAX_ZAEHLER: u64 = 1_000_000_000;

impl Leben {
    pub fn gueltig(&self) -> bool {
        let z = self.zaehler;
        unhex::<16>(&self.serie).is_some()
            && unhex::<32>(&self.hardware).is_some()
            && self.seit >= 0
            && (1..=40).contains(&self.display.len())
            && self.display.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && [z.voll, z.grau, z.schnell, z.teil].iter().all(|n| *n <= MAX_ZAEHLER)
            && self.stunden <= 1_000_000
            && self.starts <= 10_000_000
            && self.grad.is_none_or(|g| (-60..=150).contains(&g))
    }
}

impl Stand {
    /// Liest die Antwort eines Rahmens; alles Unpassende ist `None`.
    pub fn lesen(roh: &[u8]) -> Option<Self> {
        let s: Stand = (roh.len() <= MAX_STAND).then(|| serde_json::from_slice(roh).ok())??;
        let gut = ist_anzeigename(&s.name)
            && s.bild.as_deref().is_none_or(|b| unhex::<8>(b).is_some())
            && s.probe.as_deref().is_none_or(|p| unhex::<32>(p).is_some())
            && s.angebot.as_ref().is_none_or(|a| unhex::<32>(&a.pruefsumme).is_some() && a.sekunden <= crate::link::GILT)
            && s.leben.as_ref().is_none_or(Leben::gueltig);
        gut.then_some(s)
    }
}

/// Feste Arten statt freier Texte: So kann kein Name, Ort oder WLAN mitkommen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ereignis {
    Start,
    AbsturzWeb,
    AbsturzAnzeige,
    DisplayAntwortetNicht,
    DisplayZuLangsam,
    KarteSchreibfehler,
    KarteVoll,
    SpeicherKnapp,
    ZuWarm,
    Unterspannung,
    UhrSprung,
    NetzWeg,
    QuelleFehler,
    UpdateGelungen,
    UpdateZurueck,
    LeitungAbgerissen,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Eintrag {
    /// Sekunden seit 1970, auf die Minute gerundet.
    pub zeit: i64,
    pub art: Ereignis,
    pub anzahl: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnose {
    pub fassung: String,
    pub eintraege: Vec<Eintrag>,
}

impl Diagnose {
    pub fn lesen(roh: &[u8]) -> Option<Self> {
        let d: Diagnose = (roh.len() <= MAX_DIAGNOSE).then(|| serde_json::from_slice(roh).ok())??;
        let fassung = (1..=40).contains(&d.fassung.len()) && d.fassung.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b));
        (fassung && d.eintraege.len() <= MAX_EREIGNISSE && d.eintraege.iter().all(|e| e.zeit % 60 == 0)).then_some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAND: &str = include_str!("../beispiele/stand.json");

    fn anders(f: impl Fn(&mut serde_json::Value)) -> Option<Stand> {
        let mut v = serde_json::from_str(STAND).unwrap();
        f(&mut v);
        Stand::lesen(v.to_string().as_bytes())
    }

    #[test]
    fn the_example_is_exactly_what_we_write() {
        let s = Stand::lesen(STAND.as_bytes()).unwrap();
        let soll: serde_json::Value = serde_json::from_str(STAND).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap(), soll);
        // Ein neuerer Rahmen darf mehr sagen.
        assert!(anders(|v| v["neu"] = 1.into()).is_some());
        assert!(Stand::lesen(br#"{"nr":1,"name":"Rahmen","zustand":"gut"}"#).is_some());
    }

    #[test]
    fn limits_hold() {
        assert!(anders(|v| v["name"] = "x".repeat(41).into()).is_none());
        assert!(anders(|v| v["bild"] = "../x".into()).is_none());
        assert!(anders(|v| v["probe"] = "ab".into()).is_none());
        assert!(anders(|v| v["angebot"]["sekunden"] = 901.into()).is_none());
        assert!(anders(|v| v["leben"]["zaehler"]["voll"] = 2_000_000_000u64.into()).is_none());
        assert!(anders(|v| v["leben"]["zaehler"]["voll"] = (-1).into()).is_none());
        assert!(anders(|v| v["leben"]["display"] = "<b>".into()).is_none());
        assert!(anders(|v| v["leben"]["grad"] = 900.into()).is_none());
        assert!(anders(|v| v["neu"] = "x".repeat(MAX_STAND).into()).is_none());
    }

    #[test]
    fn diagnosis_has_no_room_for_words() {
        assert!(Diagnose::lesen(br#"{"fassung":"2.1.0","eintraege":[{"zeit":60,"art":"start","anzahl":1}]}"#).is_some());
        for schlecht in [
            r#"{"fassung":"2.1.0","eintraege":[{"zeit":61,"art":"start","anzahl":1}]}"#,
            r#"{"fassung":"2.1.0","eintraege":[{"zeit":60,"art":"WLAN Zuhause","anzahl":1}]}"#,
            r#"{"fassung":"2.1.0","eintraege":[{"zeit":60,"art":"start","anzahl":1,"text":"x"}]}"#,
            r#"{"fassung":"mein Haus","eintraege":[]}"#,
        ] {
            assert!(Diagnose::lesen(schlecht.as_bytes()).is_none(), "{schlecht}");
        }
    }

    #[test]
    fn the_serial_number_is_hidden_and_stable() {
        assert_eq!(hardware("00000000ABCDEF01\0"), hardware("00000000abcdef01"));
        assert_eq!(hardware("1").len(), 64);
        assert_ne!(hardware("1"), hardware("2"));
    }
}
