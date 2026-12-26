//! Seite des Rahmens: anwählen, bedienen, nach einem Abbruch neu anwählen.

use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use hyper::body::{Body, Incoming};
use hyper::header::{self, HeaderValue};
use hyper::server::conn::http2::Builder;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode, Uri};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{sleep, timeout, Instant};

use crate::login::{self, Identity, Refusal};
use crate::pipe::{self, Pipe};
use crate::{strip_hop_headers, MAX_STREAMS, PATIENCE, PATH, SENDER};

/// Vom Anwählen bis zur Anmeldung.
const DIAL: Duration = Duration::from_secs(30);
/// Pausen zwischen den Versuchen; dazu kommt noch einmal bis zu so viel Zufall.
const PAUSES: [u64; 4] = [2, 10, 60, 300];
/// Abgelehnt: Das ändert sich nur, wenn jemand etwas tut.
const REFUSED: u64 = 60;
const REFUSED_MAX: u64 = 3 * 3600;
/// Hielt die Verbindung so lange, zählt der nächste Versuch wieder als erster.
const STEADY: Duration = Duration::from_secs(60);

/// Wohin. Jede Änderung trennt sofort und wählt neu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Name aus der Oberfläche, etwa `geraete.rahmen.example`.
    pub host: String,
    pub port: u16,
    pub beat: Duration,
    /// Zählt hoch, wenn sofort neu versucht werden soll.
    pub kick: u64,
}

impl Target {
    /// Nur Namen. Ohne Verschlüsselung geht es allein zum eigenen Rechner,
    /// für Tests: `geraete.localhost:4213`.
    pub fn parse(text: &str, beat: Duration) -> Option<Self> {
        let text = text.trim().trim_end_matches('/').to_ascii_lowercase();
        let text = text.strip_prefix("https://").or(text.strip_prefix("wss://")).unwrap_or(&text);
        let (host, port) = match text.split_once(':') {
            Some((h, p)) => (h, p.parse().ok().filter(|p| *p > 0)?),
            None => (text, 443),
        };
        let label = |l: &str| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        let ok = host.len() <= 253 && host.contains('.') && host.split('.').all(label) && host.parse::<IpAddr>().is_err();
        ok.then(|| Target { host: host.into(), port, beat, kick: 0 })
    }

    pub fn local(&self) -> bool {
        self.host.ends_with(".localhost")
    }

    /// Eine Zentrale darf nur Adressen neben ihrer eigenen vergeben, sonst
    /// könnte sie dem Rahmen einen Namen aus dem Heimnetz unterschieben.
    fn owns(&self, address: &str) -> bool {
        let Some((_, parent)) = self.host.split_once('.') else { return false };
        address.strip_suffix(parent).and_then(|a| a.strip_suffix('.')).is_some_and(|l| {
            !l.is_empty() && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && address != self.host
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Connecting,
    Connected { address: String },
    /// Getrennt, der nächste Versuch kommt von selbst.
    Waiting { why: &'static str },
    Refused(Refusal),
}

/// Herkunft einer durchgereichten Anfrage. Entsteht nur hier, nie aus einem
/// Kopf einer Anfrage aus dem Heimnetz.
#[derive(Clone, Debug)]
pub struct Away {
    /// Die eine Adresse des Rahmens bei der Zentrale, ohne Port.
    pub host: String,
    pub sender: IpAddr,
}

/// Vertraut den Zertifikaten, denen auch Browser vertrauen.
pub fn tls_config() -> Arc<ClientConfig> {
    tls_config_with(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() })
}

pub fn tls_config_with(roots: RootCertStore) -> Arc<ClientConfig> {
    // Wie in eink-sources: ring ist hier Absicht, aws-lc übersetzt nicht für ARMv6.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let mut c = ClientConfig::builder_with_provider(provider.into())
        .with_safe_default_protocol_versions()
        .expect("ring kann TLS 1.2 und 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth();
    c.resumption = rustls::client::Resumption::in_memory_sessions(2);
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(c)
}

/// Hält die Verbindung, solange `want` ein Ziel nennt. Ist es `None`, schläft
/// die Aufgabe ohne Wecker und ohne Verbindung. Endet mit dem Sender von `want`.
pub async fn run<F, R, B>(
    mut want: watch::Receiver<Option<Target>>,
    state: watch::Sender<State>,
    me: Arc<Identity>,
    version: String,
    tls: impl Fn() -> Arc<ClientConfig>,
    serve: F,
) where
    F: Fn(Away, Request<Incoming>) -> R + Clone + Send + 'static,
    R: Future<Output = Response<B>> + Send + 'static,
    B: Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let mut tries = 0u32;
    loop {
        let target = want.borrow_and_update().clone();
        let Some(target) = target else {
            state.send_replace(State::Off);
            tries = 0;
            if want.changed().await.is_err() {
                return;
            }
            continue;
        };
        let begin = Instant::now();
        state.send_replace(State::Connecting);
        let session = async {
            let io = match timeout(DIAL, dial(&target, &me, &version, &tls)).await {
                Ok(Ok(Ok((io, address)))) => {
                    log::info!("Zentrale: verbunden");
                    state.send_replace(State::Connected { address: address.clone() });
                    (io, address)
                }
                Ok(Ok(Err(refused))) => return State::Refused(refused),
                Ok(Err(e)) => {
                    log::info!("Zentrale nicht erreicht: {e}");
                    return State::Waiting { why: reason(&e) };
                }
                Err(_) => return State::Waiting { why: "Die Zentrale antwortet nicht." },
            };
            let r = attend(io.0, io.1, serve.clone()).await;
            log::info!("Zentrale: getrennt{}", r.err().map(|e| format!(", {e}")).unwrap_or_default());
            State::Waiting { why: "Die Verbindung zur Zentrale ist abgerissen." }
        };
        let ended = tokio::select! {
            s = session => s,
            c = want.changed() => {
                if c.is_err() { return }
                tries = 0;
                continue;
            }
        };
        if begin.elapsed() > STEADY && matches!(ended, State::Waiting { .. }) {
            tries = 0;
        }
        let pause = pause(tries, matches!(ended, State::Refused(_)));
        if let State::Refused(r) = &ended {
            log::warn!("Zentrale lehnt ab: {r:?}");
        }
        state.send_replace(ended);
        tries = tries.saturating_add(1);
        tokio::select! {
            () = sleep(pause) => {}
            c = want.changed() => {
                if c.is_err() { return }
                tries = 0;
            }
        }
    }
}

/// Wächst mit jedem Fehlschlag und ist zufällig gestreut, damit nach einem
/// Neustart der Zentrale nicht alle Rahmen im selben Moment kommen.
fn pause(tries: u32, refused: bool) -> Duration {
    let base = if refused {
        (REFUSED << tries.min(16)).min(REFUSED_MAX)
    } else {
        PAUSES[(tries as usize).min(PAUSES.len() - 1)]
    };
    let r = login::random::<2>().map_or(0, |b| u64::from(u16::from_le_bytes(b)));
    Duration::from_millis(base * 1000 + base * 1000 * r / 65535)
}

fn reason(e: &io::Error) -> &'static str {
    let tls = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
    match tls {
        Some(rustls::Error::InvalidCertificate(_)) => {
            "Das Zertifikat der Zentrale ist ungültig. Prüfe die Adresse, und ob die Uhr des Rahmens stimmt."
        }
        _ if e.kind() == io::ErrorKind::AddrNotAvailable => "Diese Adresse gibt es nicht, oder der Rahmen hat kein Internet.",
        _ => "Die Zentrale antwortet nicht.",
    }
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

type Dialled = Result<(Pipe<Box<dyn Io>>, String), Refusal>;

async fn dial(t: &Target, me: &Identity, version: &str, tls: &impl Fn() -> Arc<ClientConfig>) -> io::Result<Dialled> {
    let tcp = if t.local() {
        TcpStream::connect(("127.0.0.1", t.port)).await?
    } else {
        let all: Vec<_> = tokio::net::lookup_host((t.host.as_str(), t.port))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::AddrNotAvailable))?
            .collect();
        TcpStream::connect(&all[..]).await?
    };
    tcp.set_nodelay(true)?;
    let io: Box<dyn Io> = if t.local() {
        Box::new(tcp)
    } else {
        let name = ServerName::try_from(t.host.clone()).map_err(io::Error::other)?;
        Box::new(tokio_rustls::TlsConnector::from(tls()).connect(name, tcp).await?)
    };
    let scheme = if t.local() { "ws" } else { "wss" };
    let standard = !t.local() && t.port == 443;
    let port = if standard { String::new() } else { format!(":{}", t.port) };
    let url = format!("{scheme}://{}{port}{PATH}", t.host);
    let (mut ws, _) = tokio_tungstenite::client_async_with_config(url, io, Some(pipe::config()))
        .await
        .map_err(io::Error::other)?;
    let takt = u16::try_from(t.beat.as_secs().max(1)).unwrap_or(u16::MAX);
    Ok(match login::sign_in(&mut ws, &t.host, me, version, takt).await? {
        Ok(address) if t.owns(&address) => Ok((Pipe::asking(ws, t.beat, PATIENCE), address)),
        Ok(_) => return Err(io::Error::other("unzulässige Adresse zugeteilt")),
        Err(r) => Err(r),
    })
}

async fn attend<F, R, B>(io: Pipe<Box<dyn Io>>, address: String, serve: F) -> hyper::Result<()>
where
    F: Fn(Away, Request<Incoming>) -> R + Clone + Send + 'static,
    R: Future<Output = Response<B>> + Send + 'static,
    B: Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    Builder::new(TokioExecutor::new())
        .timer(TokioTimer::new())
        .max_concurrent_streams(MAX_STREAMS)
        .initial_stream_window_size(256 << 10)
        .initial_connection_window_size(512 << 10)
        .max_send_buf_size(64 << 10)
        .max_header_list_size(32 << 10)
        .serve_connection(
            TokioIo::new(io),
            service_fn(move |q| {
                let work = accept(q, &address).map(|(away, q)| serve(away, q));
                async move {
                    match work {
                        Ok(work) => Ok(work.await),
                        // Kommt nur von einer fehlerhaften Zentrale: Strom abbrechen.
                        Err(why) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("Anfrage abgelehnt: {why}"))),
                    }
                }
            }),
        )
        .await
}

/// Macht aus einem HTTP/2-Strom eine Anfrage, wie sie auch aus dem Heimnetz
/// kommen könnte, und trennt dabei ab, was nur die Zentrale sagen darf.
fn accept(q: Request<Incoming>, address: &str) -> Result<(Away, Request<Incoming>), StatusCode> {
    let (mut p, body) = q.into_parts();
    let mut senders = p.headers.get_all(SENDER).iter();
    let sender = senders.next().and_then(|v| v.to_str().ok()?.parse().ok());
    let (Some(sender), None) = (sender, senders.next()) else { return Err(StatusCode::BAD_REQUEST) };
    if p.uri.authority().is_none_or(|a| a.as_str() != address) || p.method == hyper::Method::CONNECT {
        return Err(StatusCode::MISDIRECTED_REQUEST);
    }
    p.headers.remove(SENDER);
    strip_hop_headers(&mut p.headers);
    p.headers.insert(header::HOST, HeaderValue::from_str(address).map_err(|_| StatusCode::BAD_REQUEST)?);
    let path = p.uri.path_and_query().map_or("/", |p| p.as_str());
    p.uri = path.parse::<Uri>().map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok((Away { host: address.into(), sender }, Request::from_parts(p, body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_grow_and_scatter() {
        for (n, base) in [2u64, 10, 60, 300, 300].iter().enumerate() {
            let all: Vec<_> = (0..50).map(|_| pause(n as u32, false)).collect();
            assert!(all.iter().all(|p| (*base * 1000..=2 * base * 1000).contains(&(p.as_millis() as u64))), "{all:?}");
            assert!(all.iter().any(|p| *p != all[0]));
        }
        assert!(pause(0, true) >= Duration::from_secs(60) && pause(40, true) <= Duration::from_secs(6 * 3600));
    }

    #[test]
    fn only_names_and_only_neighbours() {
        let t = |s| Target::parse(s, crate::BEAT);
        for bad in ["", "geraete", "10.0.0.1", "a b.example", "geraete.rahmen.example/x", "x.example:0", "u@x.example", "-a.example"] {
            assert!(t(bad).is_none(), "{bad}");
        }
        let z = t(" https://Geraete.rahmen.example/ ").unwrap();
        assert_eq!((z.host.as_str(), z.port), ("geraete.rahmen.example", 443));
        assert!(z.owns("k7q2m9.rahmen.example"));
        for bad in ["geraete.rahmen.example", "wohnzimmer.local", "a.b.rahmen.example", "rahmen.example", ".rahmen.example", "xrahmen.example"] {
            assert!(!z.owns(bad), "{bad}");
        }
    }
}
