//! Anmeldung: Der Server schickt eine Zufallszahl, der Rahmen unterschreibt sie.
//!
//! Unterschrieben wird auch der Name, den der Rahmen angewählt hat: Eine fremde
//! Zentrale kann die Unterschrift nicht bei der richtigen vorlegen.

use std::io;

use futures_util::{SinkExt, StreamExt};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

pub const PROTOCOL: u32 = 1;
const MAX_TEXT: usize = 2048;

/// Schlüsselpaar eines Rahmens. Ohne `Debug`, weil es geheim ist.
pub struct Identity(Ed25519KeyPair);

impl Identity {
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        // Jede Folge von 32 Bytes ist ein gültiger Ed25519-Keim.
        Identity(Ed25519KeyPair::from_seed_unchecked(seed).expect("32 Bytes"))
    }

    /// Öffentlicher Schlüssel als 64 Hexziffern: die Kennung des Rahmens.
    pub fn id(&self) -> String {
        hex(self.0.public_key().as_ref())
    }

    pub(crate) fn sign(&self, text: &[u8]) -> String {
        hex(self.0.sign(text).as_ref())
    }
}

pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut out = [0; N];
    SystemRandom::new().fill(&mut out).map_err(|_| io::Error::other("kein Zufall"))?;
    Ok(out)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

#[derive(Serialize, Deserialize)]
struct Challenge {
    v: u32,
    zufall: String,
}

/// Was der Rahmen von sich nennt.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello {
    pub v: u32,
    pub schluessel: String,
    pub version: String,
    /// Abstand der Lebenszeichen in Sekunden.
    pub takt: u16,
    unterschrift: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Nicht eingetragen, oder die Unterschrift stimmt nicht: von außen gleich.
    Unbekannt,
    Gesperrt,
    /// Andere Protokollversion.
    Protokoll,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Answer {
    Adresse(String),
    Nein(Refusal),
}

fn signed(server: &str, nonce: &[u8; 32], takt: u16, version: &str) -> Vec<u8> {
    let mut m = b"eink-zentrale v1\0".to_vec();
    m.extend(server.to_ascii_lowercase().bytes());
    m.push(0);
    m.extend(nonce);
    m.extend(takt.to_be_bytes());
    m.extend(version.bytes());
    m
}

pub(crate) async fn send<S, T>(ws: &mut WebSocketStream<S>, v: &T) -> io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
    T: Serialize,
{
    ws.send(Message::text(serde_json::to_string(v)?)).await.map_err(io::Error::other)
}

async fn receive<S, T>(ws: &mut WebSocketStream<S>) -> io::Result<T>
where
    S: AsyncRead + AsyncWrite + Unpin,
    T: DeserializeOwned,
{
    loop {
        match ws.next().await {
            Some(Ok(Message::Text(t))) if t.len() <= MAX_TEXT => return Ok(serde_json::from_str(&t)?),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            Some(Ok(_)) => return Err(io::ErrorKind::InvalidData.into()),
            Some(Err(e)) => return Err(io::Error::other(e)),
            None => return Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

/// Seite des Rahmens. Liefert die Adresse, unter der er erreichbar ist.
pub async fn sign_in<S>(
    ws: &mut WebSocketStream<S>,
    server: &str,
    me: &Identity,
    version: &str,
    takt: u16,
) -> io::Result<Result<String, Refusal>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let c: Challenge = receive(ws).await?;
    if c.v != PROTOCOL {
        return Ok(Err(Refusal::Protokoll));
    }
    let nonce = unhex(&c.zufall).ok_or(io::ErrorKind::InvalidData)?;
    let unterschrift = hex(me.0.sign(&signed(server, &nonce, takt, version)).as_ref());
    let hello = Hello { v: PROTOCOL, schluessel: me.id(), version: version.into(), takt, unterschrift };
    send(ws, &hello).await?;
    Ok(match receive(ws).await? {
        Answer::Adresse(a) => Ok(a),
        Answer::Nein(r) => Err(r),
    })
}

/// Seite der Zentrale. Die Unterschrift ist geprüft, wenn das hier `Some`
/// liefert; ob der Rahmen eingetragen ist, entscheidet der Aufrufer und
/// antwortet mit [`answer`].
pub async fn challenge<S>(ws: &mut WebSocketStream<S>, server: &str) -> io::Result<Option<Hello>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let nonce: [u8; 32] = random()?;
    send(ws, &Challenge { v: PROTOCOL, zufall: hex(&nonce) }).await?;
    let hello: Hello = receive(ws).await?;
    if hello.v != PROTOCOL {
        answer(ws, Err(Refusal::Protokoll)).await?;
        return Ok(None);
    }
    // Die Version landet in der Übersicht: nur Harmloses und Kurzes.
    let plain = |v: &str| v.len() <= 40 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b));
    let key: Option<[u8; 32]> = unhex(&hello.schluessel);
    let proof: Option<[u8; 64]> = unhex(&hello.unterschrift);
    let valid = plain(&hello.version)
        && matches!((key, proof), (Some(k), Some(p)) if UnparsedPublicKey::new(&ED25519, k)
            .verify(&signed(server, &nonce, hello.takt, &hello.version), &p)
            .is_ok());
    if !valid {
        answer(ws, Err(Refusal::Unbekannt)).await?;
        return Ok(None);
    }
    Ok(Some(hello))
}

pub async fn answer<S>(ws: &mut WebSocketStream<S>, a: Result<&str, Refusal>) -> io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let refused = a.is_err();
    send(ws, &a.map_or_else(Answer::Nein, |a| Answer::Adresse(a.into()))).await?;
    if refused {
        let _ = ws.close(None).await;
    }
    Ok(())
}
