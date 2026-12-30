//! Seite des Rahmens: anwählen, bedienen, nach einem Abbruch neu anwählen.
//!
//! Fassung 1: [`Target`], [`run`]. Fassung 2, mit Ausweis des Servers und
//! Vorraum: [`Ziel`], [`laufen`].

use eink_text::{say, Say};
use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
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
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{sleep, timeout, Instant};

use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::WebSocketStream;

use crate::anmeldung::{self, Antwort, Fehler, Nein, Rahmen};
use crate::direkt::{Anschluss, KOPF_ANSCHLUSS};
use crate::login::{self, Identity, Refusal};
use crate::pipe::{self, Pipe};
use crate::server::{Ausweis, AusweisFehler, PFAD};
use crate::{strip_hop_headers, MAX_STREAMS, PATIENCE, PATH, SENDER};

/// Vom Anwählen bis zur Anmeldung.
const DIAL: Duration = Duration::from_secs(30);
/// Pausen zwischen den Versuchen; dazu kommt noch einmal bis zu so viel Zufall.
/// Samt [`DIAL`] beginnt der nächste Versuch spätestens nach 5 Minuten.
const PAUSES: [u64; 4] = [2, 10, 60, 135];
/// Abgelehnt: Das ändert sich nur, wenn jemand etwas tut. Samt [`DIAL`] höchstens 15 Minuten.
const REFUSED: u64 = 60;
const REFUSED_MAX: u64 = 435;
/// Verbunden unter der Adresse, die nur Ausweg ist: Nach so vielen Lebenszeichen
/// sieht er nach der anderen, dazu bis zu so viel Zufall. Zuerst nach zwei
/// Minuten, etwa nach einem Neustart des Servers, dann immer seltener bis zu
/// einer halben Stunde.
const NACHSEHEN_ZUERST: u32 = 2;
const NACHSEHEN: u32 = 33;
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
    Waiting { why: Say },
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
                Err(_) => return State::Waiting { why: say!(de: "Die Zentrale antwortet nicht.", en: "The control server is not responding.") },
            };
            let (io, address) = io;
            let r = attend(io, move |q| accept(q, &address), serve.clone()).await;
            log::info!("Zentrale: getrennt{}", r.err().map(|e| format!(", {e}")).unwrap_or_default());
            State::Waiting { why: say!(de: "Die Verbindung zur Zentrale ist abgerissen.", en: "The connection to the control server was lost.") }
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

fn reason(e: &io::Error) -> Say {
    let tls = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
    match tls {
        Some(rustls::Error::InvalidCertificate(_)) => {
            say!(de: "Das Zertifikat der Zentrale ist ungültig. Prüfe die Adresse, und ob die Uhr des Rahmens stimmt.", en: "The control server’s certificate is not valid. Check the address and whether the frame’s clock is right.")
        }
        _ if e.kind() == io::ErrorKind::AddrNotAvailable => say!(de: "Diese Adresse gibt es nicht, oder der Rahmen hat kein Internet.", en: "This address doesn’t exist, or the frame has no internet."),
        _ => say!(de: "Die Zentrale antwortet nicht.", en: "The control server is not responding."),
    }
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

type Dialled = Result<(Pipe<Box<dyn Io>>, String), Refusal>;

/// `v6`: nur über IPv6.
async fn hin(host: &str, port: u16, v6: bool, tls: &impl Fn() -> Arc<ClientConfig>) -> io::Result<Box<dyn Io>> {
    let local = host.ends_with(".localhost");
    let tcp = if local {
        TcpStream::connect((if v6 { "::1" } else { "127.0.0.1" }, port)).await?
    } else {
        let all: Vec<_> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::AddrNotAvailable))?
            .filter(|a| !v6 || a.is_ipv6())
            .collect();
        TcpStream::connect(&all[..]).await?
    };
    tcp.set_nodelay(true)?;
    Ok(if local {
        Box::new(tcp)
    } else {
        let name = ServerName::try_from(host.to_string()).map_err(io::Error::other)?;
        Box::new(tokio_rustls::TlsConnector::from(tls()).connect(name, tcp).await?)
    })
}

/// Zeigt dem Server einmal den eigenen IPv6-Anschluss, siehe [`Anschluss`].
/// Ohne IPv6 im Heimnetz ein Fehler, und es bleibt, wie es war.
pub async fn anschluss_zeigen(host: &str, port: u16, a: &Anschluss, tls: &impl Fn() -> Arc<ClientConfig>) -> io::Result<()> {
    if !a.gueltig() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let arbeit = async {
        let mut io = hin(host, port, true, tls).await?;
        let stelle = if port == 443 { host.to_string() } else { format!("{host}:{port}") };
        let frage = format!("POST {PFAD} HTTP/1.1\r\nHost: {stelle}\r\nUser-Agent: eink-display\r\n{KOPF_ANSCHLUSS}: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", a.kennwort);
        io.write_all(frage.as_bytes()).await?;
        io.flush().await?;
        let mut anfang = [0; 12];
        io.read_exact(&mut anfang).await?;
        if &anfang == b"HTTP/1.1 204" { Ok(()) } else { Err(io::Error::other("refused")) }
    };
    timeout(DIAL, arbeit).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

async fn oeffnen(host: &str, port: u16, path: &str, agent: &str, tls: &impl Fn() -> Arc<ClientConfig>) -> io::Result<WebSocketStream<Box<dyn Io>>> {
    let local = host.ends_with(".localhost");
    let io = hin(host, port, false, tls).await?;
    let scheme = if local { "ws" } else { "wss" };
    let port = if !local && port == 443 { String::new() } else { format!(":{port}") };
    let mut request = format!("{scheme}://{host}{port}{path}").into_client_request().map_err(io::Error::other)?;
    if let Ok(v) = HeaderValue::from_str(agent) {
        request.headers_mut().insert(header::USER_AGENT, v);
    }
    let (ws, _) = tokio_tungstenite::client_async_with_config(request, io, Some(pipe::config())).await.map_err(io::Error::other)?;
    Ok(ws)
}

fn takt(beat: Duration) -> u16 {
    u16::try_from(beat.as_secs().max(1)).unwrap_or(u16::MAX)
}

async fn dial(t: &Target, me: &Identity, version: &str, tls: &impl Fn() -> Arc<ClientConfig>) -> io::Result<Dialled> {
    let mut ws = oeffnen(&t.host, t.port, PATH, &format!("eink-display/{version}"), tls).await?;
    Ok(match login::sign_in(&mut ws, &t.host, me, version, takt(t.beat)).await? {
        Ok(address) if t.owns(&address) => Ok((Pipe::asking(ws, t.beat, PATIENCE), address)),
        Ok(_) => return Err(io::Error::other("unzulässige Adresse zugeteilt")),
        Err(r) => Err(r),
    })
}

async fn attend<W, F, R, B>(
    io: Pipe<Box<dyn Io>>,
    accept: impl Fn(Request<Incoming>) -> Result<(W, Request<Incoming>), StatusCode>,
    serve: F,
) -> hyper::Result<()>
where
    F: Fn(W, Request<Incoming>) -> R + Clone + Send + 'static,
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
                let work = accept(q).map(|(away, q)| serve(away, q));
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

/// Fassung 2: wohin und woran der Server zu erkennen ist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ziel {
    pub server: String,
    pub port: u16,
    /// Bisherige Adresse nach einem Umzug, nur nach Fehlschlägen.
    pub ausweich: Option<String>,
    /// Neuer Name desselben Servers. Er kommt vor `server` dran, bis sich der
    /// Server dort ausgewiesen hat; bis dahin ist jeder Fehlschlag dort egal.
    pub umzug: Option<String>,
    pub beat: Duration,
    pub gemerkt: Option<Ausweis>,
    pub vorgabe: Option<String>,
    /// Zählt hoch, wenn sofort neu versucht werden soll.
    pub kick: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lage {
    Aus,
    Waehlt,
    /// Verbunden, gehört aber noch zu keinem Haushalt.
    Vorraum,
    Verbunden { kennung: String },
    /// Getrennt, der nächste Versuch kommt von selbst.
    Wartet { warum: Say },
    Abgelehnt(Nein),
    /// Der Server hat sich nicht ausgewiesen, es ging nichts an ihn.
    Falsch(AusweisFehler),
    /// Der Server kennt den Rahmen nicht, und niemand richtet ihn gerade ein.
    /// Weiter geht es erst, wenn sich das Ziel ändert.
    Unbekannt,
}

/// Was das Programm für [`laufen`] weiß und behält.
pub trait Gedaechtnis: Send + Sync {
    /// Speichert den geprüften Ausweis. `false`: Ziel nicht mehr aktuell oder
    /// nicht gespeichert, dann wird getrennt.
    fn merken(&self, von: &Ziel, ausweis: &Ausweis) -> bool;
    /// Bis wann jemand den Rahmen einrichtet. Ohne das bleibt er nicht im Vorraum.
    fn einrichten_bis(&self) -> Option<std::time::Instant>;
}

/// Woher eine Anfrage der Fassung 2 kommt. Entsteht nur hier.
#[derive(Clone, Debug)]
pub struct Woher {
    pub server: String,
    pub vorraum: bool,
}

/// Wie [`run`], für Fassung 2.
pub async fn laufen<F, R, B>(
    mut will: watch::Receiver<Option<Ziel>>,
    lage: watch::Sender<Lage>,
    ich: Arc<Identity>,
    fassung: String,
    tls: impl Fn() -> Arc<ClientConfig>,
    kopf: Arc<dyn Gedaechtnis>,
    serve: F,
) where
    F: Fn(Woher, Request<Incoming>) -> R + Clone + Send + 'static,
    R: Future<Output = Response<B>> + Send + 'static,
    B: Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let mut tries = 0u32;
    // Nach dem Ja schließt der Server den Vorraum: einmal ohne Pause neu wählen.
    let mut sofort = true;
    // Beim Umzug beginnt jede Runde mit dem neuen Namen, danach kommt `server`.
    let mut neuer_name = true;
    // Fehlschläge in Folge. Nach einem Abriss kommt zuerst wieder die richtige Adresse, nicht der Ausweg.
    let mut daneben = 0u32;
    // Wies sich der Server beim Nachsehen aus und beim Umsteigen dann doch nicht, wird es seltener.
    let mut nachsehen = NACHSEHEN_ZUERST;
    loop {
        let ziel = will.borrow_and_update().clone();
        let Some(ziel) = ziel else {
            lage.send_replace(Lage::Aus);
            (tries, daneben) = (0, 0);
            neuer_name = true;
            sofort = true;
            if will.changed().await.is_err() {
                return;
            }
            continue;
        };
        let begin = Instant::now();
        lage.send_replace(Lage::Waehlt);
        let probe = ziel.umzug.clone().filter(|_| std::mem::take(&mut neuer_name));
        let host = probe.as_ref().or(ziel.ausweich.as_ref().filter(|_| daneben % 2 == 1)).unwrap_or(&ziel.server).clone();
        let lieber = ziel.umzug.as_ref().unwrap_or(&ziel.server);
        // Hat sich der Server ausgewiesen? Danach zählt, was er sagt.
        let erreicht = AtomicBool::new(false);
        let umsteigen = AtomicBool::new(false);
        let sitzung = async {
            let (io, antwort) = match timeout(DIAL, waehlen(&ziel, &host, &ich, &fassung, &tls, &*kopf)).await {
                Ok(Ok(v)) => v,
                Ok(Err(Fehler::Leitung(e))) => {
                    log::info!("Server nicht erreicht: {e}");
                    return Lage::Wartet { warum: grund(&e) };
                }
                Ok(Err(Fehler::Protokoll)) => return Lage::Wartet { warum: say!(de: "Rahmen und Server verstehen sich nicht. Einer von beiden braucht ein Update.", en: "The frame and the server don’t understand each other. One of them needs an update.") },
                Ok(Err(Fehler::Ausweis(f))) => return Lage::Falsch(f),
                Ok(Err(Fehler::Unterschrift)) => return Lage::Falsch(AusweisFehler::Fremd),
                Err(_) => return Lage::Wartet { warum: say!(de: "Der Server antwortet nicht.", en: "The server is not responding.") },
            };
            erreicht.store(true, Relaxed);
            let vorraum = match antwort {
                Antwort::Nein(n) => return Lage::Abgelehnt(n),
                Antwort::Vorraum { .. } if kopf.einrichten_bis().is_none() => return Lage::Unbekannt,
                Antwort::Vorraum { .. } => {
                    lage.send_replace(Lage::Vorraum);
                    true
                }
                Antwort::Verbunden { kennung } => {
                    lage.send_replace(Lage::Verbunden { kennung });
                    false
                }
            };
            log::info!("Server: verbunden{}", if vorraum { ", noch nicht eingerichtet" } else { "" });
            let name = host.clone();
            let bedient = attend(io, move |q| annehmen(q, &name, vorraum), serve.clone());
            let ablauf = async {
                while let Some(bis) = kopf.einrichten_bis().filter(|_| vorraum) {
                    tokio::time::sleep_until(bis.into()).await;
                }
                if !vorraum {
                    std::future::pending::<()>().await;
                }
            };
            tokio::select! {
                r = bedient => log::info!("Server: getrennt{}", r.err().map(|e| format!(", {e}")).unwrap_or_default()),
                () = ablauf => return Lage::Unbekannt,
                () = wieder_da(&ziel, lieber, nachsehen, &fassung, &tls), if *lieber != host => umsteigen.store(true, Relaxed),
            }
            if vorraum && kopf.einrichten_bis().is_none() {
                return Lage::Unbekannt;
            }
            Lage::Wartet { warum: if vorraum { Say::default() } else { say!(de: "Die Verbindung zum Server ist abgerissen.", en: "The connection to the server was lost.") } }
        };
        let ende = tokio::select! {
            l = sitzung => l,
            c = will.changed() => {
                if c.is_err() { return }
                (tries, daneben) = (0, 0);
                sofort = true;
                neuer_name = true;
                continue;
            }
        };
        if umsteigen.into_inner() {
            log::info!("Server: wechselt zu {lieber}");
            (tries, daneben, neuer_name) = (0, 0, true);
            nachsehen = NACHSEHEN;
            continue;
        }
        let erreicht = erreicht.into_inner();
        if erreicht && host == *lieber {
            nachsehen = NACHSEHEN_ZUERST;
        }
        if probe.is_some() && !erreicht {
            log::info!("Server: unter {host} noch nicht, weiter mit {}", ziel.server);
            continue;
        }
        neuer_name = true;
        daneben = if erreicht { 0 } else { daneben + 1 };
        if ende == Lage::Unbekannt {
            lage.send_replace(ende);
            if will.changed().await.is_err() {
                return;
            }
            tries = 0;
            continue;
        }
        let abriss = matches!(ende, Lage::Wartet { .. });
        if begin.elapsed() > STEADY && abriss {
            tries = 0;
        }
        let vom_vorraum = abriss && *lage.borrow() == Lage::Vorraum;
        // Der Ausweg gehört zum selben Versuch und kommt gleich danach dran. Nach jeder
        // langen Pause ist so die richtige Adresse dran, auch wenn es den Ausweg nicht mehr gibt.
        let gleich = daneben % 2 == 1 && ziel.ausweich.is_some();
        let warte = if vom_vorraum && std::mem::take(&mut sofort) {
            tries = 0;
            Duration::from_millis(200)
        } else if gleich {
            pause(0, false)
        } else {
            pause(tries, !abriss)
        };
        if let Lage::Abgelehnt(_) | Lage::Falsch(_) = &ende {
            log::warn!("Server: {ende:?}");
        }
        // Zwischen Vorraum und eingetragener Verbindung ist nichts abgerissen.
        lage.send_replace(if vom_vorraum { Lage::Waehlt } else { ende });
        tries = tries.saturating_add(u32::from(!gleich));
        tokio::select! {
            () = sleep(warte) => {}
            c = will.changed() => {
                if c.is_err() { return }
                tries = 0;
                sofort = true;
            }
        }
    }
}

type Gewaehlt = (Pipe<Box<dyn Io>>, Antwort);

async fn waehlen(z: &Ziel, host: &str, ich: &Identity, fassung: &str, tls: &impl Fn() -> Arc<ClientConfig>, kopf: &dyn Gedaechtnis) -> Result<Gewaehlt, Fehler> {
    let mut ws = oeffnen(host, z.port, PFAD, &format!("eink-display/{fassung}"), tls).await?;
    let r = Rahmen { ich, fassung, takt: takt(z.beat), server: host, gemerkt: z.gemerkt.as_ref(), vorgabe: z.vorgabe.as_deref() };
    let (antwort, ausweis) = anmeldung::anmelden(&mut ws, &r).await?;
    if z.umzug.as_deref() == Some(host) && ausweis.adresse != host {
        return Err(io::Error::other("Ausweis für einen anderen Namen").into());
    }
    if z.gemerkt.as_ref() != Some(&ausweis) && !kopf.merken(z, &ausweis) {
        return Err(io::Error::other("Ausweis nicht gemerkt").into());
    }
    Ok((Pipe::asking(ws, z.beat, PATIENCE), antwort))
}

/// Endet, sobald sich der Server unter `host` ausweist. Bis dahin merkt die
/// bestehende Verbindung nichts davon.
async fn wieder_da(z: &Ziel, host: &str, mut takte: u32, fassung: &str, tls: &impl Fn() -> Arc<ClientConfig>) {
    loop {
        let zufall = login::random::<2>().map_or(0, |b| u32::from(u16::from_le_bytes(b)));
        sleep(z.beat * takte + z.beat * takte * zufall / 65535).await;
        takte = (takte * 2).min(NACHSEHEN);
        let sehen = async {
            let mut ws = oeffnen(host, z.port, PFAD, &format!("eink-display/{fassung}"), tls).await?;
            anmeldung::ansehen(&mut ws, z.gemerkt.as_ref(), z.vorgabe.as_deref()).await
        };
        if timeout(DIAL, sehen).await.is_ok_and(|r| r.is_ok_and(|a: Ausweis| a.adresse == host)) {
            return;
        }
    }
}

fn grund(e: &io::Error) -> Say {
    let tls = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
    match tls {
        Some(rustls::Error::InvalidCertificate(_)) => say!(de: "Die sichere Verbindung klappt nicht. Prüfe, ob die Uhr des Rahmens stimmt.", en: "The secure connection doesn’t work. Check whether the frame’s clock is right."),
        _ if e.kind() == io::ErrorKind::AddrNotAvailable => say!(de: "Der Server ist nicht zu finden. Vielleicht hat der Rahmen gerade kein Internet.", en: "Can’t find the server. The frame may have no internet right now."),
        _ => say!(de: "Der Server antwortet nicht.", en: "The server is not responding."),
    }
}

fn annehmen(q: Request<Incoming>, server: &str, vorraum: bool) -> Result<(Woher, Request<Incoming>), StatusCode> {
    let (mut p, body) = q.into_parts();
    if p.uri.authority().is_none_or(|a| a.as_str() != server) || p.method == hyper::Method::CONNECT {
        return Err(StatusCode::MISDIRECTED_REQUEST);
    }
    p.headers.remove(SENDER);
    strip_hop_headers(&mut p.headers);
    p.headers.insert(header::HOST, HeaderValue::from_str(server).map_err(|_| StatusCode::BAD_REQUEST)?);
    let path = p.uri.path_and_query().map_or("/", |p| p.as_str());
    p.uri = path.parse::<Uri>().map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok((Woher { server: server.into(), vorraum }, Request::from_parts(p, body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_grow_and_scatter() {
        for (n, base) in [2u64, 10, 60, 135, 135].iter().enumerate() {
            let all: Vec<_> = (0..50).map(|_| pause(n as u32, false)).collect();
            assert!(all.iter().all(|p| (*base * 1000..=2 * base * 1000).contains(&(p.as_millis() as u64))), "{all:?}");
            assert!(all.iter().any(|p| *p != all[0]));
        }
        for n in 0..50 {
            assert!(pause(n, false) + DIAL <= Duration::from_secs(5 * 60));
            let p = pause(n, true);
            assert!(p >= Duration::from_secs(60) && p + DIAL <= Duration::from_secs(15 * 60), "{p:?}");
        }
    }

    struct Nichts;
    impl Gedaechtnis for Nichts {
        fn merken(&self, _: &Ziel, _: &Ausweis) -> bool {
            false
        }
        fn einrichten_bis(&self) -> Option<std::time::Instant> {
            None
        }
    }

    /// Ein ganzer Tag ohne Server, mit gestellter Uhr.
    #[tokio::test(start_paused = true)]
    async fn after_a_long_outage_the_next_try_is_never_far() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let ziel = Ziel { server: "eink.localhost".into(), port, ausweich: None, umzug: None, beat: crate::BEAT, gemerkt: None, vorgabe: None, kick: 0 };
        let (_will, will) = watch::channel(Some(ziel));
        let (lage, mut sieht) = watch::channel(Lage::Aus);
        let ich = Arc::new(Identity::from_seed(&[7; 32]));
        let antwort = |_: Woher, _: Request<Incoming>| async { Response::new(http_body_util::Empty::<hyper::body::Bytes>::new()) };
        tokio::spawn(laufen(will, lage, ich, "1".into(), tls_config, Arc::new(Nichts), antwort));
        let (beginn, mut vorher, mut abstaende) = (Instant::now(), None, Vec::new());
        while beginn.elapsed() < Duration::from_secs(24 * 3600) {
            sieht.changed().await.unwrap();
            if *sieht.borrow_and_update() == Lage::Waehlt {
                abstaende.extend(vorher.replace(Instant::now()).map(|v: Instant| v.elapsed()));
            }
        }
        assert!(abstaende.iter().all(|a| *a <= Duration::from_secs(301)), "{abstaende:?}");
        // Gestreut, und nicht im Dauerlauf.
        let ruhig = &abstaende[3..];
        assert!(ruhig.iter().all(|a| *a >= Duration::from_secs(135)) && ruhig.iter().any(|a| *a != ruhig[0]) && ruhig.len() < 24 * 60, "{ruhig:?}");
    }

    /// Nur über IPv6, nur mit einem echten Kennwort, und nichts über sich selbst.
    #[tokio::test]
    async fn the_ipv6_line_is_shown_once_and_only_over_ipv6() {
        let l = tokio::net::TcpListener::bind("[::1]:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let a = Anschluss { kennwort: "0f".repeat(32) };
        for (antwort, gut) in [("204 No Content", true), ("404 Not Found", false)] {
            let zeigen = anschluss_zeigen("eink.localhost", port, &a, &tls_config);
            let server = async {
                let (mut s, von) = l.accept().await.unwrap();
                let mut text = Vec::new();
                while !text.ends_with(b"\r\n\r\n") {
                    text.push(s.read_u8().await.unwrap());
                }
                s.write_all(format!("HTTP/1.1 {antwort}\r\n\r\n").as_bytes()).await.unwrap();
                (von, String::from_utf8(text).unwrap())
            };
            let (r, (von, text)) = tokio::join!(zeigen, server);
            assert_eq!((r.is_ok(), von.is_ipv6()), (gut, true));
            assert!(text.starts_with(&format!("POST {PFAD} HTTP/1.1\r\nHost: eink.localhost:{port}\r\n")) && text.contains(&format!("{KOPF_ANSCHLUSS}: {}\r\n", a.kennwort)), "{text}");
        }
        assert!(anschluss_zeigen("eink.localhost", port, &Anschluss { kennwort: "x\r\nCookie: y".into() }, &tls_config).await.is_err());
        let v4 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        assert!(anschluss_zeigen("eink.localhost", v4.local_addr().unwrap().port(), &a, &tls_config).await.is_err());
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
