//! Ein WebSocket als Bytestrom, samt Lebenszeichen.
//!
//! Jede Nachricht ist binär und beginnt mit ihrer Art ([`HTTP`], [`BEAT`],
//! [`RELAY`]); alles andere trennt. Als Leben zählt alles, was ankommt: Auf langsamer Leitung steht das Zeichen
//! sonst hinter einem großen Bild an, und die Verbindung gälte als tot.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use std::time::Duration;

use futures_util::{Sink, Stream};
use hyper::body::Bytes;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::{sleep, Instant, Sleep};
use tokio_tungstenite::tungstenite::{protocol::WebSocketConfig, Message};
use tokio_tungstenite::WebSocketStream;

const CHUNK: usize = 32 << 10;

/// Ein Stück des HTTP/2-Stroms.
const HTTP: u8 = 0;
/// Lebenszeichen und Antwort darauf, ohne Inhalt.
const BEAT: u8 = 1;
/// Vorgesehen, noch nicht umgesetzt: verschlüsselter Umschlag von Rahmen zu
/// Rahmen. Danach folgen 32 Bytes Kennung (zur Zentrale: Empfänger, zum Rahmen:
/// Absender, von der Zentrale eingesetzt), 8 Bytes Vorgang und der Umschlag.
/// Die Zentrale leitet nur zwischen gekoppelten Rahmen weiter und speichert
/// nichts. Bis dahin verwerfen beide Seiten solche Nachrichten.
pub const RELAY: u8 = 2;

/// Kleine Puffer: Der Rahmen hat wenig Speicher, und nichts soll sich vor
/// einer langsamen Leitung stauen.
pub fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .read_buffer_size(8 << 10)
        .write_buffer_size(0)
        .max_message_size(Some(256 << 10))
        .max_frame_size(Some(256 << 10))
}

pub struct Pipe<S> {
    ws: WebSocketStream<S>,
    rest: Bytes,
    /// Zuletzt kam etwas an.
    last: Instant,
    /// Nur am Rahmen: Abstand der eigenen Lebenszeichen.
    beat: Option<Duration>,
    /// Rahmen: Geduld nach einem Zeichen. Zentrale: Geduld insgesamt.
    patience: Duration,
    /// Unbeantwortetes Zeichen.
    asked: Option<Instant>,
    timer: Pin<Box<Sleep>>,
    owes: bool,
    unflushed: bool,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Pipe<S> {
    /// Seite des Rahmens: meldet sich nach `beat` Stille.
    pub fn asking(ws: WebSocketStream<S>, beat: Duration, patience: Duration) -> Self {
        Self::new(ws, Some(beat), patience, beat)
    }

    /// Seite der Zentrale: antwortet nur und gibt nach `patience` Stille auf.
    pub fn answering(ws: WebSocketStream<S>, patience: Duration) -> Self {
        Self::new(ws, None, patience, patience)
    }

    fn new(ws: WebSocketStream<S>, beat: Option<Duration>, patience: Duration, first: Duration) -> Self {
        Pipe {
            ws,
            rest: Bytes::new(),
            last: Instant::now(),
            beat,
            patience,
            asked: None,
            timer: Box::pin(sleep(first)),
            owes: false,
            unflushed: false,
        }
    }

    fn heard(&mut self) {
        self.last = Instant::now();
        // Gleich hier stellen, sonst käme je Zeichen ein zweites Aufwachen dazu.
        if let (Some(beat), true) = (self.beat, self.asked.take().is_some()) {
            self.timer.as_mut().reset(self.last + beat);
        }
    }

    /// Lebenszeichen und Fristen. Läuft bei jedem Lesen und Schreiben mit.
    fn tend(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        while self.timer.as_mut().poll(cx).is_ready() {
            let now = Instant::now();
            let due = match (self.beat, self.asked) {
                (Some(_), Some(at)) => at + self.patience,
                (Some(beat), None) => self.last + beat,
                (None, _) => self.last + self.patience,
            };
            if now < due {
                self.timer.as_mut().reset(due);
            } else if self.beat.is_some() && self.asked.is_none() {
                self.asked = Some(now);
                self.owes = true;
                self.timer.as_mut().reset(now + self.patience);
            } else {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "kein Lebenszeichen"));
            }
        }
        if self.owes {
            if let Poll::Ready(r) = Pin::new(&mut self.ws).poll_ready(cx) {
                r.map_err(io::Error::other)?;
                Pin::new(&mut self.ws).start_send(Message::Binary(Bytes::from_static(&[BEAT]))).map_err(io::Error::other)?;
                self.owes = false;
                self.unflushed = true;
            }
        }
        if self.unflushed {
            if let Poll::Ready(r) = Pin::new(&mut self.ws).poll_flush(cx) {
                r.map_err(io::Error::other)?;
                self.unflushed = false;
            }
        }
        Ok(())
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for Pipe<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            if !this.rest.is_empty() {
                let n = this.rest.len().min(buf.remaining());
                buf.put_slice(&this.rest.split_to(n));
                return Poll::Ready(Ok(()));
            }
            match Pin::new(&mut this.ws).poll_next(cx) {
                Poll::Ready(Some(Ok(m))) => {
                    this.heard();
                    match m {
                        Message::Binary(b) => match b.first() {
                            Some(&HTTP) => this.rest = b.slice(1..),
                            Some(&BEAT) if b.len() == 1 => this.owes |= this.beat.is_none(),
                            Some(&RELAY) => {}
                            _ => return Poll::Ready(Err(io::ErrorKind::InvalidData.into())),
                        },
                        Message::Ping(_) | Message::Pong(_) => {}
                        Message::Close(_) => return Poll::Ready(Ok(())),
                        _ => return Poll::Ready(Err(io::ErrorKind::InvalidData.into())),
                    }
                }
                Poll::Ready(Some(Err(e))) => return Poll::Ready(Err(io::Error::other(e))),
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Pending => {
                    this.tend(cx)?;
                    return Poll::Pending;
                }
            }
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Pipe<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        this.tend(cx)?;
        ready!(Pin::new(&mut this.ws).poll_ready(cx)).map_err(io::Error::other)?;
        let n = buf.len().min(CHUNK);
        let mut m = Vec::with_capacity(n + 1);
        m.push(HTTP);
        m.extend_from_slice(&buf[..n]);
        Pin::new(&mut this.ws)
            .start_send(Message::Binary(m.into()))
            .map_err(io::Error::other)?;
        Poll::Ready(Ok(n))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.tend(cx)?;
        Pin::new(&mut self.ws).poll_flush(cx).map_err(io::Error::other)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.ws).poll_close(cx).map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::SinkExt;
    use tokio::io::AsyncReadExt;
    use tokio_tungstenite::tungstenite::protocol::Role;

    async fn after(messages: Vec<Message>) -> io::Result<Vec<u8>> {
        let (a, b) = tokio::io::duplex(1 << 20);
        let mut sender = WebSocketStream::from_raw_socket(a, Role::Client, None).await;
        let mut pipe = Pipe::answering(WebSocketStream::from_raw_socket(b, Role::Server, Some(config())).await, Duration::from_secs(5));
        for m in messages {
            sender.send(m).await.unwrap();
        }
        let _ = sender.close(None).await;
        let mut out = Vec::new();
        pipe.read_to_end(&mut out).await.map(|_| out)
    }

    #[tokio::test]
    async fn only_known_kinds_within_limits() {
        let m = |b: &[u8]| Message::binary(b.to_vec());
        assert_eq!(after(vec![m(&[0, 5]), m(&[1]), m(&[2, 9, 9]), m(&[0]), m(&[0, 6])]).await.unwrap(), [5, 6]);
        for bad in [m(&[]), m(&[3]), m(&[1, 1]), Message::text("x"), m(&vec![0; 300 << 10])] {
            assert!(after(vec![bad]).await.is_err());
        }
    }
}
