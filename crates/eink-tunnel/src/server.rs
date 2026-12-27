//! Welcher Server vorausgewählt ist und woran ein Rahmen ihn wiedererkennt.

use serde::{Deserialize, Serialize};

use ring::signature::{UnparsedPublicKey, ED25519};

use crate::login::{unhex, Identity};

/// Vorausgewählter Server. Einzige Stelle; verbunden wird erst nach „Einrichten“.
pub const SERVER: &str = "eink.mysvc.de";
/// Geräteeingang der zweiten Fassung, auf derselben Adresse wie das Portal.
pub const PFAD: &str = "/v2";
/// Reserveschlüssel des vorausgewählten Servers. Steht er hier, vertraut der
/// Rahmen auch beim ersten Mal nur ihm. Wird vor der ersten Ausgabe eingetragen.
pub const SERVER_RESERVE: Option<&str> = Some("84bf6cbe7c87ea99fbc6fe1021328869ec5115896c06b8dd63cefca7e364d142");

/// Ein unterschriebener Text. Unterschrieben wird genau die Zeichenfolge in
/// `inhalt`, deshalb gibt es keinen Streit über die Schreibweise von JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    pub inhalt: String,
    pub unterschrift: String,
}

fn text(zweck: &str, bezug: &[&[u8]], inhalt: &str) -> Vec<u8> {
    let mut m = zweck.as_bytes().to_vec();
    m.push(0);
    // Längen davor, damit sich keine zwei Bezüge ineinander verschieben lassen.
    for b in bezug.iter().copied().chain([inhalt.as_bytes()]) {
        m.extend((b.len() as u32).to_be_bytes());
        m.extend(b);
    }
    m
}

impl Brief {
    pub fn schreiben<T: Serialize>(von: &Identity, zweck: &str, bezug: &[&[u8]], inhalt: &T) -> serde_json::Result<Self> {
        let inhalt = serde_json::to_string(inhalt)?;
        let unterschrift = von.sign(&text(zweck, bezug, &inhalt));
        Ok(Brief { inhalt, unterschrift })
    }

    /// `schluessel` ist der öffentliche Schlüssel als 64 Hexziffern.
    pub fn stimmt(&self, schluessel: &str, zweck: &str, bezug: &[&[u8]]) -> bool {
        let (Some(k), Some(u)) = (unhex::<32>(schluessel), unhex::<64>(&self.unterschrift)) else { return false };
        UnparsedPublicKey::new(&ED25519, k).verify(&text(zweck, bezug, &self.inhalt), &u).is_ok()
    }
}

/// Ausweis des Servers, vom Reserveschlüssel unterschrieben. Schlüsselwechsel
/// und Umzug sind derselbe Vorgang: ein neuer Ausweis mit höherer Nummer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ausweis {
    pub nummer: u32,
    pub adresse: String,
    /// Schlüssel, mit dem der Server jede Verbindung unterschreibt.
    pub laufend: String,
    /// Liegt offline. Nur er darf den nächsten Ausweis unterschreiben.
    pub reserve: String,
}

const AUSWEIS: &str = "eink ausweis v2";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AusweisFehler {
    Unlesbar,
    /// Nicht vom gemerkten Reserveschlüssel: ein anderer Server.
    Fremd,
    /// Älter als der gemerkte.
    Veraltet,
}

/// Nur Namen, keine Zahlenadressen, kein Port.
pub fn ist_name(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host.parse::<std::net::IpAddr>().is_err()
        && host.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

impl Ausweis {
    pub fn unterschreiben(&self, reserve: &Identity) -> serde_json::Result<Brief> {
        Brief::schreiben(reserve, AUSWEIS, &[], self)
    }

    /// Prüft gegen das, was der Rahmen sich gemerkt hat. `Ok` heißt: merken.
    /// Beim ersten Mal gilt `vorgabe` ([`SERVER_RESERVE`] oder nichts).
    pub fn pruefen(brief: &Brief, gemerkt: Option<&Ausweis>, vorgabe: Option<&str>) -> Result<Ausweis, AusweisFehler> {
        let neu: Ausweis = serde_json::from_str(&brief.inhalt).map_err(|_| AusweisFehler::Unlesbar)?;
        if !ist_name(&neu.adresse) || unhex::<32>(&neu.laufend).is_none() || unhex::<32>(&neu.reserve).is_none() {
            return Err(AusweisFehler::Unlesbar);
        }
        if gemerkt == Some(&neu) {
            return Ok(neu);
        }
        let von = gemerkt.map(|g| g.reserve.as_str()).or(vorgabe).unwrap_or(&neu.reserve);
        if !brief.stimmt(von, AUSWEIS, &[]) {
            return Err(AusweisFehler::Fremd);
        }
        if gemerkt.is_some_and(|g| neu.nummer <= g.nummer) {
            return Err(AusweisFehler::Veraltet);
        }
        Ok(neu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wer(n: u8) -> Identity {
        Identity::from_seed(&[n; 32])
    }

    fn ausweis(nummer: u32, laufend: u8, reserve: u8) -> Ausweis {
        Ausweis { nummer, adresse: "eink.portal.example".into(), laufend: wer(laufend).id(), reserve: wer(reserve).id() }
    }

    #[test]
    fn the_first_one_is_kept_and_only_the_reserve_key_replaces_it() {
        let eins = ausweis(1, 1, 2);
        let b = eins.unterschreiben(&wer(2)).unwrap();
        assert_eq!(Ausweis::pruefen(&b, None, None), Ok(eins.clone()));
        assert_eq!(Ausweis::pruefen(&b, Some(&eins), None), Ok(eins.clone()));
        // Mit fester Vorgabe zählt auch beim ersten Mal nur sie.
        assert_eq!(Ausweis::pruefen(&b, None, Some(&wer(9).id())), Err(AusweisFehler::Fremd));
        assert_eq!(Ausweis::pruefen(&b, None, Some(&wer(2).id())), Ok(eins.clone()));
        // Neuer laufender Schlüssel samt neuer Reserve, von der alten unterschrieben.
        let zwei = ausweis(2, 3, 4);
        assert_eq!(Ausweis::pruefen(&zwei.unterschreiben(&wer(2)).unwrap(), Some(&eins), None), Ok(zwei.clone()));
        for falsch in [1, 3, 4] {
            assert_eq!(Ausweis::pruefen(&zwei.unterschreiben(&wer(falsch)).unwrap(), Some(&eins), None), Err(AusweisFehler::Fremd));
        }
        // Zurück geht es nicht, auch nicht mit derselben Nummer.
        let alt = ausweis(2, 5, 4);
        assert_eq!(Ausweis::pruefen(&alt.unterschreiben(&wer(4)).unwrap(), Some(&zwei), None), Err(AusweisFehler::Veraltet));
    }

    #[test]
    fn nonsense_is_refused() {
        for adresse in ["", "server", "10.0.0.1", "x.example/a", "x.example:1", "X.example", "a@b.example"] {
            let a = Ausweis { adresse: adresse.into(), ..ausweis(1, 1, 2) };
            assert_eq!(Ausweis::pruefen(&a.unterschreiben(&wer(2)).unwrap(), None, None), Err(AusweisFehler::Unlesbar), "{adresse}");
        }
        assert!(ist_name(SERVER));
        assert!(SERVER_RESERVE.is_none_or(|k| unhex::<32>(k).is_some()));
    }

    #[test]
    fn purpose_and_context_are_signed() {
        let b = Brief::schreiben(&wer(1), "a", &[b"xy", b"z"], &1).unwrap();
        assert!(b.stimmt(&wer(1).id(), "a", &[b"xy", b"z"]));
        assert!(!b.stimmt(&wer(1).id(), "b", &[b"xy", b"z"]));
        assert!(!b.stimmt(&wer(1).id(), "a", &[b"x", b"yz"]));
        assert!(!b.stimmt("zz", "a", &[]));
    }
}
