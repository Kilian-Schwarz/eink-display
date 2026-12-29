//! Welcher Server vorausgewählt ist und woran ein Rahmen ihn wiedererkennt.

use serde::{Deserialize, Serialize};

use ring::signature::{UnparsedPublicKey, ED25519};

use crate::login::{unhex, Identity};

/// Vorausgewählter Server. Einzige Stelle; verbunden wird erst nach „Einrichten“.
pub const SERVER: &str = "paperpictures.app";
/// Unter diesem Namen lief derselbe Server vorher. Rahmen, die ihn noch
/// gespeichert haben, wechseln von selbst zu [`SERVER`], siehe [`crate::frame::Ziel::umzug`].
pub const SERVER_FRUEHER: &str = "eink.mysvc.de";
/// Geräteeingang der zweiten Fassung, auf derselben Adresse wie das Portal.
pub const PFAD: &str = "/v2";
/// Reserveschlüssel des vorausgewählten Servers. Steht er hier, vertraut der
/// Rahmen auch beim ersten Mal nur ihm. Wird vor der ersten Ausgabe eingetragen.
pub const SERVER_RESERVE: Option<&str> = Some("84bf6cbe7c87ea99fbc6fe1021328869ec5115896c06b8dd63cefca7e364d142");

/// Der vorausgewählte Server, unter dem jetzigen oder dem früheren Namen, ohne
/// Anschluss. Beide weisen sich mit [`SERVER_RESERVE`] aus.
pub fn ist_vorausgewaehlt(host: &str) -> bool {
    [SERVER, SERVER_FRUEHER].contains(&host)
}

/// Alle Namen des Servers `server` (mit oder ohne Anschluss), der jetzige zuerst.
/// Nur beim vorausgewählten sind es zwei: Sie stehen fest im Programm, ein
/// Server kann dem Rahmen keinen weiteren nennen.
pub fn namen(server: &str) -> Vec<String> {
    let (host, anschluss) = server.split_at(server.find(':').unwrap_or(server.len()));
    if ist_vorausgewaehlt(host) {
        vec![format!("{SERVER}{anschluss}"), format!("{SERVER_FRUEHER}{anschluss}")]
    } else {
        vec![server.into()]
    }
}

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
        if let Some(g) = gemerkt.filter(|g| neu.nummer <= g.nummer) {
            // Unter der früheren Adresse zeigt der Server seinen früheren Ausweis.
            // Mit denselben Schlüsseln ist es derselbe Server; gemerkt bleibt der neuere.
            return if (&neu.laufend, &neu.reserve) == (&g.laufend, &g.reserve) { Ok(g.clone()) } else { Err(AusweisFehler::Veraltet) };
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
        assert!(ist_name(SERVER) && ist_name(SERVER_FRUEHER) && SERVER != SERVER_FRUEHER);
        assert!(SERVER_RESERVE.is_none_or(|k| unhex::<32>(k).is_some()));
    }

    /// Unter der früheren Adresse zeigt derselbe Server den früheren Ausweis.
    #[test]
    fn an_older_id_with_the_same_keys_is_the_same_server_and_replaces_nothing() {
        let (eins, zwei) = (ausweis(1, 1, 2), Ausweis { adresse: "neu.example".into(), ..ausweis(2, 1, 2) });
        let alt = eins.unterschreiben(&wer(2)).unwrap();
        assert_eq!(Ausweis::pruefen(&alt, Some(&zwei), None), Ok(zwei.clone()));
        // Ein abgelöster Schlüssel kommt so nicht zurück, und ohne Reserveschlüssel geht nichts.
        assert_eq!(Ausweis::pruefen(&alt, Some(&ausweis(2, 3, 2)), None), Err(AusweisFehler::Veraltet));
        assert_eq!(Ausweis::pruefen(&eins.unterschreiben(&wer(1)).unwrap(), Some(&zwei), None), Err(AusweisFehler::Fremd));
    }

    #[test]
    fn only_the_preselected_server_has_two_names() {
        assert_eq!(namen(SERVER), [SERVER, SERVER_FRUEHER]);
        assert_eq!(namen(&format!("{SERVER_FRUEHER}:8443")), [format!("{SERVER}:8443"), format!("{SERVER_FRUEHER}:8443")]);
        for fremd in ["eink.portal.example", "eink.portal.example:8443", &format!("a.{SERVER}"), &format!("{SERVER}.boese.example")] {
            assert_eq!(namen(fremd), [fremd]);
        }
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
