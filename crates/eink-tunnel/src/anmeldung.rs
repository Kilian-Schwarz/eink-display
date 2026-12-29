//! Anmeldung, Fassung 2: Beide Seiten weisen sich aus.
//!
//! 1. Server: [`Gruss`] mit Zufall und seinem Ausweis.
//! 2. Rahmen: [`Hallo`], unterschrieben mit seinem Schlüssel.
//! 3. Server: [`Antwort`], unterschrieben mit dem laufenden Schlüssel.
//!
//! Jede Unterschrift deckt den angewählten Namen und alles davor Gesagte ab.
//! Danach läuft wie in Fassung 1 HTTP/2 mit vertauschten Rollen.

use std::io;

use futures_util::StreamExt;
use ring::digest::{digest, SHA256};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

use crate::login::{hex, random, send, unhex, Identity};
use crate::server::{Ausweis, AusweisFehler, Brief};

pub const PROTOKOLL: u32 = 2;
/// Steigt, wenn sich an den Routen in [`crate::routen`] etwas Unverträgliches ändert.
pub const SCHNITTSTELLE: u16 = 1;
const MAX_TEXT: usize = 4096;
const VOM_RAHMEN: &str = "eink rahmen v2";
const VOM_SERVER: &str = "eink server v2";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gruss {
    pub v: u32,
    pub zufall: String,
    pub ausweis: Brief,
    /// Was der Server zusätzlich kann. Ältere Rahmen überlesen es.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merkmale: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hallo {
    pub v: u32,
    /// Öffentlicher Schlüssel des Rahmens, 64 Hexziffern.
    pub schluessel: String,
    pub zufall: String,
    pub fassung: String,
    pub schnittstelle: u16,
    /// Abstand der Lebenszeichen in Sekunden.
    pub takt: u16,
    /// Nur, was der Server eben genannt hat: Ein älterer lehnt Unbekanntes ab.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merkmale: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nein {
    /// Rahmen oder Haushalt vom Betreiber gesperrt.
    Gesperrt,
    /// Fassung liegt unter der Notbremse: zu Hause aktualisieren.
    ZuAlt,
    /// Obergrenze erreicht oder Vorraum voll, später wieder.
    Voll,
    /// Der Betreiber hat alles abgeschaltet.
    Pause,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Antwort {
    /// Gehört zu einem Haushalt. Die Kennung steht im Portal im Pfad.
    Verbunden { kennung: String },
    /// Unbekannt: Der Server fragt nur nach dem Stand und löst einen
    /// Einrichtungslink ein, andere Anfragen gibt es hier nicht.
    Vorraum { sekunden: u16 },
    Nein(Nein),
}

#[derive(Debug)]
pub enum Fehler {
    Leitung(io::Error),
    /// Die Gegenseite spricht eine andere Fassung.
    Protokoll,
    Ausweis(AusweisFehler),
    /// Unterschrift der Gegenseite stimmt nicht.
    Unterschrift,
}

impl From<io::Error> for Fehler {
    fn from(e: io::Error) -> Self {
        Fehler::Leitung(e)
    }
}

fn summe(text: &str) -> [u8; 32] {
    digest(&SHA256, text.as_bytes()).as_ref().try_into().expect("32 Bytes")
}

async fn text<S: AsyncRead + AsyncWrite + Unpin>(ws: &mut WebSocketStream<S>) -> io::Result<String> {
    loop {
        match ws.next().await {
            Some(Ok(Message::Text(t))) if t.len() <= MAX_TEXT => return Ok(t.to_string()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            Some(Ok(_)) => return Err(io::ErrorKind::InvalidData.into()),
            Some(Err(e)) => return Err(io::Error::other(e)),
            None => return Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

fn lesen<'a, T: Deserialize<'a>>(t: &'a str) -> Result<T, Fehler> {
    serde_json::from_str(t).map_err(|_| Fehler::Protokoll)
}

/// Was der Rahmen über sich und den Server mitbringt.
pub struct Rahmen<'a> {
    pub ich: &'a Identity,
    pub fassung: &'a str,
    pub takt: u16,
    /// Angewählter Name, ohne Port.
    pub server: &'a str,
    pub gemerkt: Option<&'a Ausweis>,
    pub vorgabe: Option<&'a str>,
}

/// Liest nur, wie sich der Server dort ausweist, und sagt nichts über den
/// Rahmen. Echt ist das erst nach [`anmelden`]: Den Ausweis kann jeder abschreiben.
pub async fn ansehen<S>(ws: &mut WebSocketStream<S>, gemerkt: Option<&Ausweis>, vorgabe: Option<&str>) -> Result<Ausweis, Fehler>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let gruss: Gruss = lesen(&text(ws).await?)?;
    Ausweis::pruefen(&gruss.ausweis, gemerkt, vorgabe).map_err(Fehler::Ausweis)
}

/// Seite des Rahmens. Der Ausweis ist geprüft; ist er neuer als der gemerkte,
/// speichert ihn der Aufrufer (und wählt künftig `adresse` darin an).
pub async fn anmelden<S>(ws: &mut WebSocketStream<S>, r: &Rahmen<'_>) -> Result<(Antwort, Ausweis), Fehler>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let server = r.server.to_ascii_lowercase();
    let t = text(ws).await?;
    let gruss: Gruss = lesen(&t)?;
    if gruss.v != PROTOKOLL || unhex::<32>(&gruss.zufall).is_none() {
        return Err(Fehler::Protokoll);
    }
    let ausweis = Ausweis::pruefen(&gruss.ausweis, r.gemerkt, r.vorgabe).map_err(Fehler::Ausweis)?;
    let hallo = Hallo {
        v: PROTOKOLL,
        schluessel: r.ich.id(),
        zufall: hex(&random::<32>()?),
        fassung: r.fassung.into(),
        schnittstelle: SCHNITTSTELLE,
        takt: r.takt,
        merkmale: gruss.merkmale.iter().filter(|m| *m == crate::partner::MERKMAL).take(1).cloned().collect(),
    };
    let g = summe(&t);
    let brief = Brief::schreiben(r.ich, VOM_RAHMEN, &[server.as_bytes(), &g], &hallo).map_err(io::Error::from)?;
    let h = summe(&serde_json::to_string(&brief).map_err(io::Error::from)?);
    send(ws, &brief).await?;
    let t = text(ws).await?;
    let antwort: Brief = lesen(&t)?;
    if !antwort.stimmt(&ausweis.laufend, VOM_SERVER, &[server.as_bytes(), &g, &h]) {
        return Err(Fehler::Unterschrift);
    }
    Ok((lesen(&antwort.inhalt)?, ausweis))
}

/// Ein Rahmen, der sich ausgewiesen hat und auf die Antwort wartet.
pub struct Wartend {
    pub hallo: Hallo,
    gruss: [u8; 32],
    brief: [u8; 32],
}

/// Seite des Servers, erster Teil. Der Aufrufer setzt eine Zeitgrenze.
pub async fn begruessen<S>(ws: &mut WebSocketStream<S>, server: &str, ausweis: &Brief) -> Result<Wartend, Fehler>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let gruss = Gruss { v: PROTOKOLL, zufall: hex(&random::<32>()?), ausweis: ausweis.clone(), merkmale: vec![crate::partner::MERKMAL.into()] };
    let g = summe(&serde_json::to_string(&gruss).map_err(io::Error::from)?);
    send(ws, &gruss).await?;
    let t = text(ws).await?;
    let brief: Brief = lesen(&t)?;
    let hallo: Hallo = lesen(&brief.inhalt)?;
    let schlicht = |v: &str| (1..=40).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b));
    if hallo.v != PROTOKOLL || !schlicht(&hallo.fassung) || unhex::<32>(&hallo.zufall).is_none() {
        return Err(Fehler::Protokoll);
    }
    // Groß geschrieben wäre es ein zweiter Name für denselben Schlüssel.
    if hallo.schluessel != hallo.schluessel.to_ascii_lowercase()
        || !brief.stimmt(&hallo.schluessel, VOM_RAHMEN, &[server.to_ascii_lowercase().as_bytes(), &g])
    {
        return Err(Fehler::Unterschrift);
    }
    Ok(Wartend { hallo, gruss: g, brief: summe(&t) })
}

/// Zweiter Teil: die Entscheidung, unterschrieben mit dem laufenden Schlüssel.
pub async fn antworten<S>(ws: &mut WebSocketStream<S>, ich: &Identity, server: &str, w: &Wartend, a: &Antwort) -> io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let server = server.to_ascii_lowercase();
    send(ws, &Brief::schreiben(ich, VOM_SERVER, &[server.as_bytes(), &w.gruss, &w.brief], a)?).await?;
    if matches!(a, Antwort::Nein(_)) {
        let _ = ws.close(None).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tokio::io::{duplex, DuplexStream};
    use tokio_tungstenite::tungstenite::protocol::Role;

    use super::*;

    const NAME: &str = "eink.portal.example";

    async fn paar() -> (WebSocketStream<DuplexStream>, WebSocketStream<DuplexStream>) {
        let (a, b) = duplex(16 << 10);
        (WebSocketStream::from_raw_socket(a, Role::Client, None).await, WebSocketStream::from_raw_socket(b, Role::Server, None).await)
    }

    fn wer(n: u8) -> Identity {
        Identity::from_seed(&[n; 32])
    }

    /// `laufend` ist der Schlüssel, den der Server wirklich hat.
    async fn lauf(laufend: u8, angewaehlt: &str, a: Antwort) -> (Result<(Antwort, Ausweis), Fehler>, Result<Hallo, Fehler>) {
        let (mut r, mut s) = paar().await;
        let ausweis = Ausweis { nummer: 1, adresse: NAME.into(), laufend: wer(1).id(), reserve: wer(2).id() };
        let brief = ausweis.unterschreiben(&wer(2)).unwrap();
        let ich = wer(7);
        let rahmen = Rahmen { ich: &ich, fassung: "2.1.0", takt: 55, server: angewaehlt, gemerkt: None, vorgabe: None };
        let server = async move {
            let w = begruessen(&mut s, NAME, &brief).await?;
            antworten(&mut s, &wer(laufend), NAME, &w, &a).await?;
            Ok(w.hallo)
        };
        tokio::join!(anmelden(&mut r, &rahmen), server)
    }

    #[tokio::test]
    async fn both_sides_prove_themselves() {
        for a in [Antwort::Verbunden { kennung: "k7q2m9ac".into() }, Antwort::Vorraum { sekunden: 900 }, Antwort::Nein(Nein::ZuAlt)] {
            let (r, s) = lauf(1, "Eink.Portal.example", a.clone()).await;
            assert_eq!(r.unwrap().0, a);
            assert_eq!(s.unwrap().schluessel, wer(7).id());
        }
    }

    #[tokio::test]
    async fn a_false_server_cannot_even_refuse() {
        let (r, _) = lauf(3, NAME, Antwort::Nein(Nein::Gesperrt)).await;
        assert!(matches!(r, Err(Fehler::Unterschrift)));
    }

    #[tokio::test]
    async fn a_signature_for_another_name_is_worthless() {
        let (_, s) = lauf(1, "anders.example", Antwort::Vorraum { sekunden: 1 }).await;
        assert!(matches!(s, Err(Fehler::Unterschrift)));
    }

    /// Ein Rahmen oder Server von vorher kennt die Merkmale nicht.
    #[tokio::test]
    async fn the_feature_is_named_only_to_who_knows_it() {
        let (_, s) = lauf(1, NAME, Antwort::Vorraum { sekunden: 1 }).await;
        assert_eq!(s.unwrap().merkmale, [crate::partner::MERKMAL]);
        // Der ältere Server nennt nichts und lehnt unbekannte Felder ab: Dann steht auch nichts da.
        let (mut r, mut s) = paar().await;
        let ausweis = Ausweis { nummer: 1, adresse: NAME.into(), laufend: wer(1).id(), reserve: wer(2).id() };
        let gruss = serde_json::json!({ "v": PROTOKOLL, "zufall": hex(&random::<32>().unwrap()), "ausweis": ausweis.unterschreiben(&wer(2)).unwrap() });
        let ich = wer(7);
        let rahmen = Rahmen { ich: &ich, fassung: "2.1.0", takt: 55, server: NAME, gemerkt: None, vorgabe: None };
        let alt = async move {
            send(&mut s, &gruss).await.unwrap();
            let brief: Brief = serde_json::from_str(&text(&mut s).await.unwrap()).unwrap();
            brief.inhalt
        };
        let (_, inhalt) = tokio::join!(anmelden(&mut r, &rahmen), alt);
        assert!(!inhalt.contains("merkmale"), "{inhalt}");
    }

    #[test]
    fn the_wire_format_stays() {
        let j = |a: Antwort| serde_json::to_string(&a).unwrap();
        assert_eq!(j(Antwort::Verbunden { kennung: "k7q2m9ac".into() }), r#"{"verbunden":{"kennung":"k7q2m9ac"}}"#);
        assert_eq!(j(Antwort::Vorraum { sekunden: 900 }), r#"{"vorraum":{"sekunden":900}}"#);
        assert_eq!(j(Antwort::Nein(Nein::ZuAlt)), r#"{"nein":"zu_alt"}"#);
    }
}
