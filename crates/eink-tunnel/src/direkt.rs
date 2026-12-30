//! Direkte Verbindung zwischen Browser und Rahmen im eigenen Netz: was beide
//! über den Server aushandeln. Der Server liest beides streng und schreibt es
//! neu; Freitext kommt darin nicht vor.

use std::net::{IpAddr, SocketAddr};

use serde::{Deserialize, Serialize};

use crate::login::unhex;

/// Was `Stand::direkt` meldet. Fehlt es, kann der Rahmen es nicht oder soll nicht.
pub const FASSUNG: u32 = 1;
/// So lange gilt eine Verbindung ohne Verlängerung.
pub const SEKUNDEN: u32 = 180;
pub const MAX_ANFRAGE: usize = 1 << 10;
pub const MAX_ANTWORT: usize = 2 << 10;
pub const MAX_ADRESSEN: usize = 8;

/// Browser an Rahmen. Adressen nennt er nicht: Der Rahmen fragt nie von sich
/// aus an, er würde sie nicht benutzen.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anfrage {
    pub ufrag: String,
    pub pwd: String,
    /// SHA-256 des Zertifikats, 64 kleine Hexziffern.
    pub abdruck: String,
}

/// Rahmen an Browser.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Antwort {
    /// 16 kleine Hexziffern.
    pub id: String,
    pub ufrag: String,
    pub pwd: String,
    pub abdruck: String,
    /// `192.0.2.7:41234` oder `[fd00::1]:41234`, nur aus dem Heimnetz.
    pub adressen: Vec<String>,
    pub sekunden: u32,
}

/// Das Einzige, was der Rahmen jemandem ohne Anmeldung sagt, über den direkten
/// Kanal. Die Adresse nennt er nicht: Sie steht mit der Verbindung fest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gruss {
    pub name: String,
    /// Anschluss seiner Oberfläche.
    pub port: u16,
}

/// Was `Stand::finden` meldet: Der Rahmen kennt auch `/leitung/anschluss`. 1: nur das Grüßen.
pub const FINDEN: u32 = 2;
/// Kopf, mit dem der Rahmen seinen IPv6-Anschluss zeigt, siehe [`Anschluss`].
pub const KOPF_ANSCHLUSS: &str = "x-eink-anschluss";

/// `POST /leitung/anschluss`: Kommt der Rahmen über IPv4, sieht ihn ein Handy
/// mit IPv6 nicht als Nachbarn. Darum ruft er mit diesem Kennwort einmal kurz
/// über IPv6 an. Er nennt keine Adresse: Es zählt nur, woher der Anruf kommt.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anschluss {
    /// 64 kleine Hexziffern, gilt einmal und kurz.
    pub kennwort: String,
}

impl Anschluss {
    pub fn gueltig(&self) -> bool {
        klein::<32>(&self.kennwort)
    }
}

/// RFC 8839: `ice-char`. Die Obergrenzen sind enger als dort.
fn ice(s: &str, laenge: std::ops::RangeInclusive<usize>) -> bool {
    laenge.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

fn klein<const N: usize>(s: &str) -> bool {
    unhex::<N>(s).is_some() && !s.bytes().any(|b| b.is_ascii_uppercase())
}

/// Kennung einer Verbindung, wie sie im Pfad steht.
pub fn ist_id(s: &str) -> bool {
    klein::<8>(s)
}

/// Adresse aus dem eigenen Netz: privat, ULA oder Link-Local. Verpackte
/// IPv4-Adressen (`::ffff:…`) gelten nicht, wer sie bekommt, packt sie vorher aus.
pub fn im_heimnetz(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_link_local(),
        IpAddr::V6(a) => matches!(a.segments()[0] & 0xffc0, 0xfe80) || a.segments()[0] & 0xfe00 == 0xfc00,
    }
}

/// Nur die eine Schreibweise, die der Rahmen benutzt; so gelangt nichts anderes ins SDP.
fn adresse(s: &str) -> bool {
    s.parse::<SocketAddr>().is_ok_and(|a| im_heimnetz(a.ip()) && a.port() >= 1024 && a.to_string() == s)
        && !s.contains('%')
}

impl Anfrage {
    pub fn lesen(roh: &[u8]) -> Option<Self> {
        let a: Anfrage = (roh.len() <= MAX_ANFRAGE).then(|| serde_json::from_slice(roh).ok())??;
        a.gueltig().then_some(a)
    }

    pub fn gueltig(&self) -> bool {
        ice(&self.ufrag, 4..=64) && ice(&self.pwd, 22..=128) && klein::<32>(&self.abdruck)
    }
}

impl Antwort {
    pub fn lesen(roh: &[u8]) -> Option<Self> {
        let a: Antwort = (roh.len() <= MAX_ANTWORT).then(|| serde_json::from_slice(roh).ok())??;
        a.gueltig().then_some(a)
    }

    pub fn gueltig(&self) -> bool {
        ist_id(&self.id)
            && ice(&self.ufrag, 4..=64)
            && ice(&self.pwd, 22..=128)
            && klein::<32>(&self.abdruck)
            && (1..=MAX_ADRESSEN).contains(&self.adressen.len())
            && self.adressen.iter().all(|a| adresse(a))
            && (1..=600).contains(&self.sekunden)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn anfrage() -> Value {
        json!({ "ufrag": "aB+/", "pwd": "a".repeat(24), "abdruck": "0f".repeat(32) })
    }

    fn antwort() -> Value {
        json!({ "id": "0123456789abcdef", "ufrag": "abcd", "pwd": "b".repeat(22), "abdruck": "0f".repeat(32),
            "adressen": ["192.168.7.2:41234", "[fd00::1]:41234", "[fe80::1]:41234"], "sekunden": 180 })
    }

    #[test]
    fn good_ones_come_through_unchanged() {
        let a = Anfrage::lesen(anfrage().to_string().as_bytes()).unwrap();
        assert_eq!(serde_json::to_value(&a).unwrap(), anfrage());
        let a = Antwort::lesen(antwort().to_string().as_bytes()).unwrap();
        assert_eq!(serde_json::to_value(&a).unwrap(), antwort());
    }

    #[test]
    fn a_request_with_anything_else_is_refused() {
        for (feld, wert) in [
            ("ufrag", json!("abc")),
            ("ufrag", json!("a".repeat(65))),
            ("ufrag", json!("ab\r\na=candidate:1")),
            ("ufrag", json!(1)),
            ("pwd", json!("a".repeat(21))),
            ("pwd", json!("ä".repeat(24))),
            ("abdruck", json!("0F".repeat(32))),
            ("abdruck", json!("0f".repeat(31))),
            ("adressen", json!(["192.168.7.2:41234"])),
        ] {
            let mut v = anfrage();
            v[feld] = wert.clone();
            assert!(Anfrage::lesen(v.to_string().as_bytes()).is_none(), "{feld} {wert}");
        }
        let lang = format!("{}{}", anfrage(), " ".repeat(MAX_ANFRAGE));
        assert!(Anfrage::lesen(lang.as_bytes()).is_none());
        assert!(Anfrage::lesen(b"").is_none() && Anfrage::lesen(b"[]").is_none());
    }

    #[test]
    fn an_answer_names_only_addresses_at_home() {
        for schlecht in [
            "8.8.8.8:41234",
            "127.0.0.1:41234",
            "0.0.0.0:41234",
            "100.64.0.1:41234",
            "224.0.0.1:41234",
            "[2001:db8::1]:41234",
            "[::1]:41234",
            "[::ffff:192.168.7.2]:41234",
            "[fe80::1%3]:41234",
            "[ff02::1]:41234",
            "192.168.7.2:80",
            "192.168.7.2",
            "192.168.7.2:041234",
            "rahmen.local:41234",
            "192.168.7.2:41234 typ relay",
        ] {
            let mut v = antwort();
            v["adressen"] = json!([schlecht]);
            assert!(Antwort::lesen(v.to_string().as_bytes()).is_none(), "{schlecht}");
        }
        for (feld, wert) in [
            ("id", json!("0123456789ABCDEF")),
            ("id", json!("../x")),
            ("adressen", json!([])),
            ("adressen", json!(vec!["192.168.7.2:41234"; 9])),
            ("sekunden", json!(0)),
            ("sekunden", json!(100_000)),
            ("neu", json!(1)),
        ] {
            let mut v = antwort();
            v[feld] = wert.clone();
            assert!(Antwort::lesen(v.to_string().as_bytes()).is_none(), "{feld} {wert}");
        }
    }
}
