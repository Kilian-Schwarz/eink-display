//! Mit dem Passkey auf jedem Gerät: Der Rahmen prüft die Unterschrift der
//! Anmeldung selbst, dem Wort des Servers glaubt er nicht.
//!
//! Damit nichts Altes gilt, gibt jeder Rahmen dem Server im Stand einen frischen
//! Zufallswert, seine Probe. Der Server fasst die Proben aller Rahmen in einem
//! Baum zusammen und schreibt dessen Wurzel in die Aufgabe, die der Passkey
//! unterschreibt. Mit dem Weg zur Wurzel sieht jeder Rahmen, dass seine Probe
//! darin steckt, die Unterschrift also danach entstanden ist.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::digest::{Context, SHA256};
use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1};
use serde::{Deserialize, Serialize};

use crate::link::Passkey;
use crate::login::{hex, unhex};

/// Aufgabe: 8 Bytes Zeit, 16 Zufall, 32 Wurzel, 32 Siegel des Servers.
pub const AUFGABE: usize = 88;
pub const WURZEL: std::ops::Range<usize> = 24..56;
/// So lange darf jemand für den Fingerabdruck brauchen, samt Weg zum Rahmen.
/// So lange gilt eine Probe noch, nachdem sie abgelöst ist.
pub const NACHLAUF: std::time::Duration = std::time::Duration::from_secs(5 * 60 + 30);
/// Genug für 65.536 Rahmen.
const MAX_WEG: usize = 16;

type Summe = [u8; 32];

fn summe(teile: &[&[u8]]) -> Summe {
    let mut c = Context::new(&SHA256);
    teile.iter().for_each(|t| c.update(t));
    c.finish().as_ref().try_into().expect("32 Bytes")
}

/// Vorn 0 oder 1, damit nie ein Knoten als Blatt durchgeht.
fn blatt(rahmen: &str, probe: &Summe) -> Summe {
    summe(&[b"\0eink probe v1\0", rahmen.as_bytes(), b"\0", probe])
}

fn knoten(links: &Summe, rechts: &Summe) -> Summe {
    summe(&[b"\x01", links, rechts])
}

/// Nachbar auf dem Weg vom Blatt zur Wurzel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nachbar {
    pub links: bool,
    pub wert: String,
}

/// Seite des Servers.
pub struct Baum {
    rahmen: Vec<String>,
    /// Blätter zuerst, zuletzt die Wurzel.
    stufen: Vec<Vec<Summe>>,
}

impl Baum {
    /// Paare aus öffentlichem Schlüssel des Rahmens und seiner Probe in Hex. Unlesbare fehlen.
    pub fn neu(proben: impl IntoIterator<Item = (String, String)>) -> Self {
        let (rahmen, blaetter): (Vec<_>, Vec<_>) =
            proben.into_iter().filter_map(|(r, p)| unhex(&p).map(|p| (blatt(&r, &p), r))).map(|(b, r)| (r, b)).take(1 << MAX_WEG).unzip();
        let mut stufen = vec![blaetter];
        while stufen.last().is_some_and(|s| s.len() > 1) {
            let s = stufen.last().expect("eben geprüft");
            // Ein Übriger steigt unverändert auf.
            let hoch = s.chunks(2).map(|p| if let [l, r] = p { knoten(l, r) } else { p[0] }).collect();
            stufen.push(hoch);
        }
        Baum { rahmen, stufen }
    }

    /// Ohne Rahmen lauter Nullen, dahin führt kein Weg.
    pub fn wurzel(&self) -> Summe {
        self.stufen.last().and_then(|s| s.first()).copied().unwrap_or_default()
    }

    pub fn weg(&self, rahmen: &str) -> Option<Vec<Nachbar>> {
        let mut i = self.rahmen.iter().position(|r| r == rahmen)?;
        let mut weg = Vec::new();
        for s in &self.stufen {
            if let Some(n) = s.get(i ^ 1) {
                weg.push(Nachbar { links: i & 1 == 1, wert: hex(n) });
            }
            i /= 2;
        }
        Some(weg)
    }
}

/// Führt der Weg von dieser Probe dieses Rahmens zur Wurzel?
fn fuehrt_hin(rahmen: &str, probe: &Summe, weg: &[Nachbar], wurzel: &[u8]) -> bool {
    let ende = weg.iter().take(MAX_WEG + 1).try_fold(blatt(rahmen, probe), |h, n| {
        let w = unhex(&n.wert)?;
        Some(if n.links { knoten(&w, &h) } else { knoten(&h, &w) })
    });
    weg.len() <= MAX_WEG && ende.is_some_and(|e| e[..] == *wurzel)
}

/// Antwort des Passkeys, alles base64url ohne `=`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unterschrift {
    /// Kennung des Passkeys wie in [`Passkey::id`].
    pub id: String,
    pub client_data: String,
    pub authenticator_data: String,
    pub signatur: String,
}

/// `POST /leitung/anmelden`. Bringt der Browser schon eine Rahmensitzung mit,
/// steht sie im Kopf [`crate::SITZUNG`]; gilt sie noch, bleibt es bei ihr.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anmelden {
    pub person: String,
    pub geraet: String,
    pub unterschrift: Unterschrift,
    pub weg: Vec<Nachbar>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ausgang {
    Ja,
    /// Der Rahmen kennt die Person nicht (mehr).
    PersonUnbekannt,
    /// Die Person schon, diesen Passkey noch nicht: siehe [`Nachreichen`].
    PasskeyUnbekannt,
    /// Probe abgelaufen oder Unterschrift schon benutzt: noch einmal bestätigen.
    Veraltet,
    Falsch,
}

/// Antwort auf [`Anmelden`]; `sitzung` nur bei [`Ausgang::Ja`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Angemeldet {
    pub ausgang: Ausgang,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sitzung: Option<String>,
}

/// `POST /leitung/passkeys` mit gültiger Rahmensitzung im Kopf: alle Passkeys
/// dieser Person. Fehlende vergisst der Rahmen, neue merkt er sich.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nachreichen {
    pub passkeys: Vec<Passkey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fehlt {
    Falsch,
    Veraltet,
}

/// Gehören Herkunft und rpId zu diesem Server? Unter dem jetzigen Namen darf der
/// Browser auch den Passkey des früheren benutzen, umgekehrt nie.
fn vom_server(ursprung: &str, rp: &[u8], server: &str) -> bool {
    let namen = crate::server::namen(server);
    let Some(i) = namen.iter().position(|n| ursprung.strip_prefix("https://") == Some(n)) else { return false };
    // Der Passkey gehört zum Namen des Servers, ein Anschluss (`:8443`) steht nur in der Herkunft.
    namen[i..].iter().any(|n| *rp == summe(&[n.split(':').next().unwrap_or_default().as_bytes()]))
}

/// Seite des Rahmens. `proben`: die noch gültigen. Liefert die Aufgabe; der
/// Aufrufer lehnt sie beim zweiten Mal ab.
pub fn pruefen<'a>(u: &Unterschrift, weg: &[Nachbar], passkey: &Passkey, rahmen: &str, server: &str, proben: impl IntoIterator<Item = &'a Summe>) -> Result<Vec<u8>, Fehlt> {
    #[derive(Deserialize)]
    struct Daten {
        #[serde(rename = "type")]
        art: String,
        challenge: String,
        origin: String,
        #[serde(rename = "crossOrigin", default)]
        fremd: bool,
    }
    let b64 = |t: &str| (t.len() <= 4096).then(|| URL_SAFE_NO_PAD.decode(t).ok()).flatten().ok_or(Fehlt::Falsch);
    let (client, auth, signatur) = (b64(&u.client_data)?, b64(&u.authenticator_data)?, b64(&u.signatur)?);
    let punkt: [u8; 65] = unhex(&passkey.schluessel).ok_or(Fehlt::Falsch)?;
    if u.id != passkey.id {
        return Err(Fehlt::Falsch);
    }
    // Erst die Unterschrift, dann was darin steht.
    let gesagt = [&auth[..], &summe(&[&client])].concat();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, punkt).verify(&gesagt, &signatur).map_err(|_| Fehlt::Falsch)?;
    let d: Daten = serde_json::from_slice(&client).map_err(|_| Fehlt::Falsch)?;
    // Byte 32: Merker; 1 = jemand war da, 4 = Finger, Gesicht oder Bildschirmsperre geprüft.
    let da = auth.len() >= 37 && vom_server(&d.origin, &auth[..32], server) && auth[32] & 5 == 5;
    if !da || d.art != "webauthn.get" || d.fremd {
        return Err(Fehlt::Falsch);
    }
    let aufgabe = URL_SAFE_NO_PAD.decode(&d.challenge).ok().filter(|a| a.len() == AUFGABE).ok_or(Fehlt::Falsch)?;
    if !proben.into_iter().any(|p| fuehrt_hin(rahmen, p, weg, &aufgabe[WURZEL])) {
        return Err(Fehlt::Veraltet);
    }
    Ok(aufgabe)
}

/// Baut gültige und kaputte Unterschriften, auch für die Tests der anderen Crates.
#[doc(hidden)]
pub mod pruefling {
    use ring::rand::SystemRandom;
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};

    use super::*;

    pub struct Pruefling {
        paar: EcdsaKeyPair,
        pub id: String,
        pub art: &'static str,
        pub ursprung: String,
        pub rp: String,
        pub merker: u8,
    }

    impl Pruefling {
        pub fn neu(id: &str, server: &str) -> Self {
            let r = SystemRandom::new();
            let p = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &r).expect("key");
            let paar = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, p.as_ref(), &r).expect("key");
            Pruefling { paar, id: id.into(), art: "webauthn.get", ursprung: format!("https://{server}"), rp: server.split(':').next().unwrap_or_default().into(), merker: 5 }
        }

        pub fn passkey(&self) -> Passkey {
            Passkey { id: self.id.clone(), schluessel: hex(self.paar.public_key().as_ref()) }
        }

        pub fn unterschreiben(&self, wurzel: Summe, zufall: u8) -> Unterschrift {
            let mut aufgabe = [zufall; AUFGABE];
            aufgabe[WURZEL].copy_from_slice(&wurzel);
            let client = serde_json::json!({ "type": self.art, "challenge": URL_SAFE_NO_PAD.encode(aufgabe), "origin": self.ursprung, "crossOrigin": false }).to_string();
            let auth = [&summe(&[self.rp.as_bytes()])[..], &[self.merker, 0, 0, 0, 0]].concat();
            let gesagt = [&auth[..], &summe(&[client.as_bytes()])].concat();
            let s = self.paar.sign(&SystemRandom::new(), &gesagt).expect("sign");
            Unterschrift { id: self.id.clone(), client_data: URL_SAFE_NO_PAD.encode(client), authenticator_data: URL_SAFE_NO_PAD.encode(auth), signatur: URL_SAFE_NO_PAD.encode(s) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pruefling::Pruefling;
    use super::*;

    const S: &str = "eink.portal.example";

    fn baum(n: u8) -> Baum {
        Baum::neu((0..n).map(|i| (format!("r{i}"), hex(&[i; 32]))))
    }

    #[test]
    fn every_frame_finds_its_way_and_no_other() {
        for n in 1..=9 {
            let b = baum(n);
            for i in 0..n {
                let weg = b.weg(&format!("r{i}")).unwrap();
                assert!(fuehrt_hin(&format!("r{i}"), &[i; 32], &weg, &b.wurzel()), "{i} von {n}");
                assert!(!fuehrt_hin(&format!("r{i}"), &[99; 32], &weg, &b.wurzel()));
                assert!(!fuehrt_hin("fremd", &[i; 32], &weg, &b.wurzel()));
            }
        }
        assert_eq!(baum(0).wurzel(), [0; 32]);
        assert!(baum(2).weg("r2").is_none());
        // Ein Knoten gibt sich nicht als Blatt aus.
        assert!(!fuehrt_hin("r0", &[0; 32], &[], &baum(2).wurzel()));
        let lang = vec![Nachbar { links: false, wert: hex(&[0; 32]) }; MAX_WEG + 1];
        assert!(!fuehrt_hin("r0", &[0; 32], &lang, &baum(1).wurzel()));
    }

    /// Während des Umzugs gelten beide Namen des vorausgewählten Servers, sonst nichts.
    #[test]
    fn both_names_of_the_preselected_server_count_and_no_neighbour() {
        use crate::server::{SERVER as M, SERVER_FRUEHER as A};
        let b = baum(1);
        let gilt = |herkunft: &str, rp: &str, server: &str| {
            let mut p = Pruefling::neu("k1", M);
            (p.ursprung, p.rp) = (format!("https://{herkunft}"), rp.into());
            pruefen(&p.unterschreiben(b.wurzel(), 7), &b.weg("r0").unwrap(), &p.passkey(), "r0", server, [&[0; 32]]).is_ok()
        };
        for server in [A, M] {
            assert!(gilt(A, A, server) && gilt(M, M, server) && gilt(M, A, server), "{server}");
            assert!(!gilt(A, M, server), "die frühere Seite bekommt keine neuen Passkeys");
            for fremd in [format!("a.{M}"), format!("a.{A}"), format!("{M}.boese.example"), A.split_once('.').unwrap().1.into(), "boese.example".into(), format!("{M}:8443")] {
                assert!(!gilt(&fremd, M, server) && !gilt(&fremd, A, server) && !gilt(&fremd, &fremd, server), "{fremd}");
                assert!(!gilt(M, &fremd, server), "{fremd}");
            }
        }
        // Wer einen eigenen Server gewählt hat, glaubt keinem von beiden, und umgekehrt.
        assert!(!gilt(M, M, S) && !gilt(A, A, S) && !gilt(S, S, M) && gilt(S, S, S));
    }

    #[test]
    fn only_a_fresh_signature_of_this_passkey_counts() {
        let b = baum(3);
        let (weg, probe) = (b.weg("r1").unwrap(), [1; 32]);
        let gut = Pruefling::neu("k1", S);
        let u = gut.unterschreiben(b.wurzel(), 7);
        let ja = |u: &Unterschrift, k: &Passkey, r: &str, p: &Summe| pruefen(u, &weg, k, r, S, [p]);
        assert_eq!(ja(&u, &gut.passkey(), "r1", &probe).unwrap().len(), AUFGABE);
        // Probe eines anderen Rahmens, abgelöste Probe, anderer Rahmen.
        for (r, p) in [("r1", [2; 32]), ("r2", probe), ("r2", [2; 32])] {
            assert_eq!(ja(&u, &gut.passkey(), r, &p), Err(Fehlt::Veraltet));
        }
        assert_eq!(pruefen(&u, &weg, &gut.passkey(), "r1", "anders.example", [&probe]), Err(Fehlt::Falsch));
        // Eigener Server mit Anschluss: Die Herkunft nennt ihn, der Passkey nicht. Ein anderer Anschluss zählt nicht.
        let u8443 = Pruefling::neu("k1", "eink.portal.example:8443");
        let v = u8443.unterschreiben(b.wurzel(), 7);
        assert!(pruefen(&v, &weg, &u8443.passkey(), "r1", "eink.portal.example:8443", [&probe]).is_ok());
        for s in [S, "eink.portal.example:8444", "anders.example:8443"] {
            assert_eq!(pruefen(&v, &weg, &u8443.passkey(), "r1", s, [&probe]), Err(Fehlt::Falsch), "{s}");
        }
        // Der Server erfindet eine Unterschrift oder nimmt einen fremden Schlüssel.
        let fremd = Pruefling::neu("k1", S);
        assert_eq!(ja(&fremd.unterschreiben(b.wurzel(), 7), &gut.passkey(), "r1", &probe), Err(Fehlt::Falsch));
        let anderer = gut.unterschreiben(b.wurzel(), 8);
        assert_eq!(ja(&Unterschrift { client_data: anderer.client_data, ..u.clone() }, &gut.passkey(), "r1", &probe), Err(Fehlt::Falsch));
        assert_eq!(ja(&Unterschrift { id: "k2".into(), ..u }, &gut.passkey(), "r1", &probe), Err(Fehlt::Falsch));
        type Aendern = fn(&mut Pruefling);
        let faelle: [Aendern; 7] = [
            |p| p.art = "webauthn.create",
            |p| p.ursprung = "http://eink.portal.example".into(),
            |p| p.ursprung = "https://eink.portal.example.boese.example".into(),
            |p| p.ursprung = "https://a.eink.portal.example".into(),
            |p| p.rp = "portal.example".into(),
            |p| p.merker = 1,
            |p| p.merker = 4,
        ];
        for (i, aendern) in faelle.iter().enumerate() {
            let mut p = Pruefling::neu("k1", S);
            aendern(&mut p);
            assert_eq!(ja(&p.unterschreiben(b.wurzel(), 7), &p.passkey(), "r1", &probe), Err(Fehlt::Falsch), "{i}");
        }
    }
}
