//! Protokoll und Rahmenseite über echte Sockets. Die Gegenstelle hier ist nur
//! so viel, wie die Tests brauchen: anmelden lassen und eine Anfrage stellen.

use std::sync::Arc;
use std::time::Duration;

use eink_tunnel::frame::{self, State, Target};
use eink_tunnel::login::{self, hex, Identity, Refusal};
use eink_tunnel::{pipe, SENDER};
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const NAME: &str = "geraete.localhost";
const ADDRESS: &str = "k7q2m9.localhost";

fn identity(n: u8) -> Identity {
    Identity::from_seed(&[n; 32])
}

async fn listen() -> (TcpListener, u16) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    (l, port)
}

fn start(me: Identity, port: u16, beat: u64) -> (watch::Sender<Option<Target>>, watch::Receiver<State>) {
    let t = Target::parse(&format!("{NAME}:{port}"), Duration::from_secs(beat)).unwrap();
    let (want, rx) = watch::channel(Some(t));
    let (tx, state) = watch::channel(State::Off);
    let serve = |away: frame::Away, q: Request<Incoming>| async move {
        let h = |n: &str| q.headers().get(n).map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
        let text = format!("{} {} {} {} [{}{}]", q.uri().path(), away.sender, away.host, h("host"), h("x-eink-sender"), h("connection"));
        Response::new(Full::new(Bytes::from(text)))
    };
    tokio::spawn(frame::run(rx, tx, Arc::new(me), "2.0.0-test".into(), frame::tls_config, serve));
    (want, state)
}

/// Nimmt eine Verbindung an und prüft die Unterschrift.
async fn greet(l: &TcpListener) -> (WebSocketStream<TcpStream>, login::Hello) {
    let mut ws = tokio_tungstenite::accept_async(l.accept().await.unwrap().0).await.unwrap();
    let hello = login::challenge(&mut ws, NAME).await.unwrap().expect("Unterschrift");
    (ws, hello)
}

#[tokio::test]
async fn a_request_arrives_marked_and_cleaned() {
    let (l, port) = listen().await;
    let (_want, mut state) = start(identity(1), port, 55);
    let (mut ws, hello) = greet(&l).await;
    assert_eq!(hello.schluessel, identity(1).id());
    login::answer(&mut ws, Ok(ADDRESS)).await.unwrap();
    let io = pipe::Pipe::answering(ws, Duration::from_secs(130));
    let (mut send, conn) = hyper::client::conn::http2::handshake::<_, _, Empty<Bytes>>(TokioExecutor::new(), TokioIo::new(io)).await.unwrap();
    tokio::spawn(conn);
    state.wait_for(|s| *s == State::Connected { address: ADDRESS.into() }).await.unwrap();
    let q = Request::post(format!("https://{ADDRESS}/seite?a=b")).header(SENDER, "203.0.113.7").body(Empty::new()).unwrap();
    let a = send.send_request(q).await.unwrap().into_body().collect().await.unwrap().to_bytes();
    assert_eq!(String::from_utf8_lossy(&a), format!("/seite 203.0.113.7 {ADDRESS} {ADDRESS} []"));
    // Ohne Absender nimmt der Rahmen nichts an.
    let q = Request::get(format!("https://{ADDRESS}/")).body(Empty::new()).unwrap();
    assert!(send.send_request(q).await.is_err());
}

#[tokio::test]
async fn refused_and_switched_off() {
    let (l, port) = listen().await;
    let (want, mut state) = start(identity(2), port, 55);
    let (mut ws, _) = greet(&l).await;
    login::answer(&mut ws, Err(Refusal::Gesperrt)).await.unwrap();
    state.wait_for(|s| *s == State::Refused(Refusal::Gesperrt)).await.unwrap();
    want.send_replace(None);
    state.wait_for(|s| *s == State::Off).await.unwrap();
}

#[tokio::test]
async fn silence_is_noticed() {
    let (l, port) = listen().await;
    let (_want, mut state) = start(identity(1), port, 1);
    let (mut ws, _) = greet(&l).await;
    login::answer(&mut ws, Ok(ADDRESS)).await.unwrap();
    // Die Gegenstelle liest nicht mehr: Kein Lebenszeichen wird beantwortet.
    timeout(Duration::from_secs(40), state.wait_for(|s| matches!(s, State::Waiting { .. }))).await.expect("tote Leitung nicht bemerkt").unwrap();
    drop(ws);
}

#[tokio::test]
async fn a_recorded_login_is_worthless() {
    let (l, port) = listen().await;
    tokio::spawn(async move {
        loop {
            let c = l.accept().await.unwrap().0;
            tokio::spawn(async move {
                let mut ws = tokio_tungstenite::accept_async(c).await.unwrap();
                if let Ok(Some(_)) = login::challenge(&mut ws, NAME).await {
                    let _ = login::answer(&mut ws, Ok(ADDRESS)).await;
                }
            });
        }
    });
    // Mitschnitt: Der Rahmen meldet sich bei einem Lauscher an, der die Zahl der echten Zentrale weiterreicht.
    let dial = || async {
        let c = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        tokio_tungstenite::client_async(format!("ws://{NAME}/v1"), c).await.unwrap().0
    };
    let mut real = dial().await;
    let challenge = real.next().await.unwrap().unwrap();
    let ear = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let _f = start(identity(1), ear.local_addr().unwrap().port(), 55);
    let mut victim = tokio_tungstenite::accept_async(ear.accept().await.unwrap().0).await.unwrap();
    victim.send(challenge).await.unwrap();
    let hello = victim.next().await.unwrap().unwrap();
    real.send(hello.clone()).await.unwrap();
    assert!(real.next().await.unwrap().unwrap().to_text().unwrap().contains("adresse"), "frisch gilt sie");
    let mut again = dial().await;
    again.next().await.unwrap().unwrap();
    again.send(hello.clone()).await.unwrap();
    assert!(again.next().await.unwrap().unwrap().to_text().unwrap().contains("unbekannt"));
    // Eine veränderte Angabe macht sie ebenfalls ungültig, Unsinn trennt nur.
    let mut changed = dial().await;
    changed.next().await.unwrap().unwrap();
    changed.send(Message::text(hello.to_text().unwrap().replace("2.0.0-test", "2.0.1-test"))).await.unwrap();
    assert!(changed.next().await.unwrap().unwrap().to_text().unwrap().contains("unbekannt"));
    let mut junk = dial().await;
    junk.next().await.unwrap().unwrap();
    junk.send(Message::text("x".repeat(5000))).await.unwrap();
    assert!(!matches!(junk.next().await, Some(Ok(Message::Text(_)))));
}

#[tokio::test]
async fn certificates_are_checked() {
    let cert = rcgen::generate_simple_self_signed(vec!["geraete.rahmen.example".to_string()]).unwrap();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der());
    #[allow(deprecated)]
    let server = rustls::ServerConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
        .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], key.into()).unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { loop { let _ = acceptor.accept(l.accept().await.unwrap().0).await; } });
    let shake = |c| async move {
        let name = rustls::pki_types::ServerName::try_from("geraete.rahmen.example").unwrap();
        tokio_rustls::TlsConnector::from(c).connect(name, TcpStream::connect(addr).await.unwrap()).await.map(|_| ())
    };
    assert!(shake(frame::tls_config()).await.is_err(), "selbst ausgestellt");
    let mut own = rustls::RootCertStore::empty();
    own.add(cert.cert.der().clone()).unwrap();
    shake(frame::tls_config_with(own)).await.unwrap();
}

#[test]
fn hex_is_the_same_both_ways() {
    let id = identity(3).id();
    assert_eq!(hex(&eink_tunnel::login::unhex::<32>(&id).unwrap()), id);
    assert!(eink_tunnel::login::unhex::<32>("ä").is_none());
}
