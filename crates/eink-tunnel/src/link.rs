//! Der Link, der einen Browser und einen Rahmen miteinander bekannt macht:
//! beim Einrichten zu Hause, beim Einladen und für ein weiteres Handy.
//!
//! `https://<server>/einrichten#1.<43 Zeichen>`. Der Teil nach `#` geht nicht
//! an den Server. Aus ihm folgen zwei Werte: die Karte für den Server und je
//! Rahmen ein Schlüssel, mit dem Browser und Rahmen einander prüfen.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::digest::{digest, SHA256};
use ring::{hkdf, hmac};
use serde::{Deserialize, Serialize};

use crate::login::{hex, random, unhex};

/// Einrichten und weiteres Handy.
pub const GILT: u32 = 15 * 60;
/// Einladung aus dem Portal.
pub const GILT_EINLADUNG: u32 = 24 * 3600;
pub const MAX_NAME: usize = 40;
const MAX_INHALT: usize = 4096;

pub struct Geheimnis([u8; 32]);

impl Geheimnis {
    pub fn neu() -> std::io::Result<Self> {
        Ok(Geheimnis(random()?))
    }

    pub fn lesen(fragment: &str) -> Option<Self> {
        let raw = URL_SAFE_NO_PAD.decode(fragment.strip_prefix('#').unwrap_or(fragment).strip_prefix("1.")?).ok()?;
        Some(Geheimnis(raw.try_into().ok()?))
    }

    /// Ganze Adresse, auch für den QR-Code. Nie protokollieren.
    pub fn adresse(&self, server: &str) -> String {
        format!("https://{server}/einrichten#1.{}", URL_SAFE_NO_PAD.encode(self.0))
    }

    fn ableiten(&self, zweck: &[&[u8]]) -> [u8; 32] {
        struct L;
        impl hkdf::KeyType for L {
            fn len(&self) -> usize {
                32
            }
        }
        let mut out = [0; 32];
        hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(&self.0).expand(zweck, L).and_then(|o| o.fill(&mut out)).expect("32 Bytes");
        out
    }

    /// Zeigt der Browser dem Server.
    pub fn karte(&self) -> Karte {
        Karte(self.ableiten(&[b"eink server v1"]))
    }

    /// Kennt nur, wer den Link hat, und der Rahmen mit diesem Schlüssel.
    pub fn fuer_rahmen(&self, schluessel: &str) -> Vertrauen {
        Vertrauen(self.ableiten(&[b"eink rahmen v1", b"\0", schluessel.as_bytes()]))
    }
}

pub struct Karte([u8; 32]);

impl Karte {
    pub fn lesen(text: &str) -> Option<Self> {
        unhex(text).map(Karte)
    }

    pub fn text(&self) -> String {
        hex(&self.0)
    }

    /// Nur das kennt und speichert der Server vor dem Einlösen.
    pub fn pruefsumme(&self) -> String {
        hex(digest(&SHA256, &self.0).as_ref())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seite {
    Browser,
    Rahmen,
}

/// Text mit Prüfwert. Geprüft wird genau die Zeichenfolge in `inhalt`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beleg {
    pub inhalt: String,
    pub beweis: String,
}

pub struct Vertrauen([u8; 32]);

impl Vertrauen {
    /// Bei Einladungen erzeugt der Browser des Einladenden den Wert.
    pub fn lesen(text: &str) -> Option<Self> {
        unhex(text).map(Vertrauen)
    }

    pub fn text(&self) -> String {
        hex(&self.0)
    }

    fn mac(&self, von: Seite) -> (hmac::Key, &'static [u8]) {
        let zweck: &[u8] = match von {
            Seite::Browser => b"eink browser v1\0",
            Seite::Rahmen => b"eink rahmen v1\0",
        };
        (hmac::Key::new(hmac::HMAC_SHA256, &self.0), zweck)
    }

    pub fn belegen(&self, von: Seite, inhalt: String) -> Beleg {
        let (k, zweck) = self.mac(von);
        let beweis = hex(hmac::sign(&k, &[zweck, inhalt.as_bytes()].concat()).as_ref());
        Beleg { inhalt, beweis }
    }

    pub fn pruefen(&self, von: Seite, b: &Beleg) -> bool {
        let (k, zweck) = self.mac(von);
        b.inhalt.len() <= MAX_INHALT
            && unhex::<32>(&b.beweis).is_some_and(|m| hmac::verify(&k, &[zweck, b.inhalt.as_bytes()].concat(), &m).is_ok())
    }
}

/// Öffentlicher Teil eines Passkeys. In Stufe 1 merkt der Rahmen ihn sich nur.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Passkey {
    pub id: String,
    /// P-256 unkomprimiert, 130 Hexziffern, beginnt mit 04.
    pub schluessel: String,
}

/// `inhalt` des Belegs vom Browser.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vorstellung {
    /// Öffentlicher Schlüssel des Rahmens, damit nichts bei einem anderen gilt.
    pub rahmen: String,
    /// `https://<server>`; der Rahmen vergleicht mit seiner Einstellung, siehe [`crate::server::namen`].
    pub ursprung: String,
    /// Kennung der Person, 32 Hexziffern, vergibt der Server.
    pub person: String,
    pub name: String,
    /// Etwa „iPhone“, für die Liste der verbundenen Geräte.
    pub geraet: String,
    pub passkeys: Vec<Passkey>,
}

/// `POST /leitung/vorstellen`. Bleibt offen, bis zu Hause jemand entschieden hat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vorstellen {
    pub pruefsumme: String,
    pub beleg: Beleg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ergebnis {
    Ja,
    Nein,
    Abgelaufen,
    /// Der Beleg stimmt nicht: Der Browser kannte den Link nicht wirklich.
    Falsch,
}

/// Antwort darauf; `sitzung` und `beleg` nur bei [`Ergebnis::Ja`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entscheidung {
    pub ergebnis: Ergebnis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sitzung: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beleg: Option<Beleg>,
}

/// `inhalt` des Belegs vom Rahmen, für den Browser.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zusage {
    pub rahmen: String,
    pub person: String,
    pub ergebnis: Ergebnis,
}

/// Name einer Person, eines Geräts oder eines Rahmens: kurz, sichtbar, einzeilig.
pub fn ist_anzeigename(n: &str) -> bool {
    // Unsichtbare Zeichen und Schreibrichtungswechsel könnten einen anderen Namen vortäuschen.
    let boese = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    (1..=MAX_NAME).contains(&n.chars().count()) && n.trim() == n && !n.chars().any(boese)
}

impl Vorstellung {
    pub fn gueltig(&self, rahmen: &str, server: &str) -> bool {
        self.rahmen == rahmen
            && crate::server::namen(server).iter().any(|n| self.ursprung.strip_prefix("https://") == Some(n))
            && unhex::<16>(&self.person).is_some()
            && ist_anzeigename(&self.name)
            && ist_anzeigename(&self.geraet)
            && self.passkeys.len() <= 10
            && self.passkeys.iter().all(|p| {
                (1..=1366).contains(&p.id.len())
                    && p.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    && p.schluessel.starts_with("04")
                    && unhex::<65>(&p.schluessel).is_some()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{SERVER, SERVER_FRUEHER};

    /// Dieselben Werte rechnet `beispiele/link.mjs` mit WebCrypto nach.
    #[test]
    fn the_browser_gets_the_same_values() {
        let g = Geheimnis([7; 32]);
        let v = g.fuer_rahmen("ab");
        let b = v.belegen(Seite::Browser, "{}".into());
        let ist = serde_json::json!({
            "adresse": g.adresse("eink.portal.example"), "karte": g.karte().text(),
            "pruefsumme": g.karte().pruefsumme(), "vertrauen": v.text(), "beweis": b.beweis,
        });
        let soll: serde_json::Value = serde_json::from_str(include_str!("../beispiele/link.json")).unwrap();
        assert_eq!(ist, soll, "{ist:#}");
    }

    #[test]
    fn links_are_read_back_and_nothing_else() {
        let g = Geheimnis::neu().unwrap();
        let url = g.adresse("eink.portal.example");
        let (_, fragment) = url.split_once('#').unwrap();
        assert_eq!(fragment.len(), 45);
        assert_eq!(Geheimnis::lesen(fragment).unwrap().karte().text(), g.karte().text());
        for schlecht in ["", "1.", "2.AAAA", &fragment[..44], &format!("{fragment}A"), &fragment[2..]] {
            assert!(Geheimnis::lesen(schlecht).is_none(), "{schlecht}");
        }
    }

    #[test]
    fn a_proof_holds_for_one_side_one_text_one_frame() {
        let g = Geheimnis::neu().unwrap();
        let v = g.fuer_rahmen("aa");
        let b = v.belegen(Seite::Browser, "x".into());
        assert!(v.pruefen(Seite::Browser, &b));
        assert!(!v.pruefen(Seite::Rahmen, &b));
        assert!(!v.pruefen(Seite::Browser, &Beleg { inhalt: "y".into(), ..b.clone() }));
        assert!(!g.fuer_rahmen("ab").pruefen(Seite::Browser, &b));
        let lang = v.belegen(Seite::Browser, "x".repeat(MAX_INHALT + 1));
        assert!(!v.pruefen(Seite::Browser, &lang));
    }

    #[test]
    fn names_and_introductions_have_limits() {
        for gut in ["Anna", "Küche oben", "Oma & Opa 👵"] {
            assert!(ist_anzeigename(gut), "{gut}");
        }
        for schlecht in ["", " Anna", "a\nb", "a\u{202e}b", "a\u{200b}", &"x".repeat(41)] {
            assert!(!ist_anzeigename(schlecht), "{schlecht:?}");
        }
        let v = Vorstellung {
            rahmen: "aa".into(),
            ursprung: "https://eink.portal.example".into(),
            person: "0".repeat(32),
            name: "Anna".into(),
            geraet: "iPhone".into(),
            passkeys: vec![Passkey { id: "abc_-".into(), schluessel: format!("04{}", "1".repeat(128)) }],
        };
        assert!(v.gueltig("aa", "eink.portal.example"));
        assert!(!v.gueltig("ab", "eink.portal.example"));
        assert!(!v.gueltig("aa", "portal.example"));
        // Beide Namen des vorausgewählten Servers, aber nur bei ihm.
        for (server, andere) in [(SERVER, SERVER_FRUEHER), (SERVER_FRUEHER, SERVER)] {
            let u = |n: &str| Vorstellung { ursprung: format!("https://{n}"), ..v.clone() };
            assert!(u(server).gueltig("aa", server) && u(andere).gueltig("aa", server));
            assert!(!u(&format!("a.{andere}")).gueltig("aa", server) && !u(andere).gueltig("aa", "eink.portal.example") && !v.gueltig("aa", server));
        }
        assert!(!Vorstellung { ursprung: "http://eink.portal.example".into(), ..v.clone() }.gueltig("aa", "eink.portal.example"));
        assert!(!Vorstellung { passkeys: vec![v.passkeys[0].clone(); 11], ..v }.gueltig("aa", "eink.portal.example"));
    }
}
