//! Direkte Verbindung eines Browsers im selben Netz: ein WebRTC-Datenkanal,
//! darin Anfragen und Antworten ([`kanal`]).
//!
//! Der Rahmen ist ICE-Lite: Er antwortet nur und schickt nie von sich aus ein
//! Paket an eine Adresse, die ihm jemand nennt. Ausgehandelt wird über den
//! Server ([`eink_tunnel::direkt`]). Alle Verbindungen teilen sich einen
//! UDP-Anschluss und eine Aufgabe. Beides entsteht mit der ersten und endet
//! mit der letzten; dazwischen läuft nichts.

#[cfg(any(test, feature = "gegenstelle"))]
pub mod gegenstelle;
mod kanal;
mod krypto;
mod verbindung;
#[cfg(test)]
mod tests;

use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use eink_tunnel::direkt::{im_heimnetz, Anfrage, Antwort, MAX_ADRESSEN, SEKUNDEN};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::BodyExt;
use hyper::body::Bytes;
use hyper::{Request, Response};
use str0m::config::DtlsCert;
use str0m::crypto::CryptoProvider;
use str0m::net::{Protocol, Receive};
use str0m::Input;
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, Notify};

pub use kanal::Koerper;
use verbindung::Verbindung;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub type Inhalt = UnsyncBoxBody<Bytes, BoxError>;
type Zukunft = Pin<Box<dyn Future<Output = Response<Inhalt>> + Send>>;
/// Beantwortet die Anfragen einer Verbindung. Setzt selbst alle Köpfe außer dem
/// Inhaltstyp, vor allem die geprüfte Sitzung.
pub type Dienst = Arc<dyn Fn(Request<Koerper>) -> Zukunft + Send + Sync>;

pub fn dienst<F, R, B>(f: F) -> Dienst
where
    F: Fn(Request<Koerper>) -> R + Send + Sync + 'static,
    R: Future<Output = Response<B>> + Send + 'static,
    B: http_body::Body<Data = Bytes> + Send + 'static,
    B::Error: Into<BoxError>,
{
    Arc::new(move |q| {
        let r = f(q);
        Box::pin(async move { r.await.map(|b| b.map_err(Into::into).boxed_unsync()) })
    })
}

/// Verbindungen zugleich, und davon je Sitzung.
pub const ALLE: usize = 4;
pub const JE_SITZUNG: usize = 2;
/// Dazu höchstens so viele, die nur grüßen. Eigene Plätze: Wer nicht angemeldet
/// ist, nimmt den anderen keinen weg. Vier: Ein abgebrochener Versuch belegt
/// seinen bis zu [`Fristen::gruss`] lang, und wer nichts sieht, lädt neu.
pub const GRUESSE: usize = 4;

/// Fristen; nur die Tests nehmen andere.
#[derive(Clone, Copy, Debug)]
pub struct Fristen {
    /// Bis der Kanal offen ist.
    pub oeffnen: Duration,
    /// Ohne ein einziges Paket vom Browser.
    pub still: Duration,
    /// Ohne Verlängerung über den Server.
    pub gilt: Duration,
    /// Bis ein Gruß abgeholt wird, und danach bis zum Schluss.
    pub gruss: Duration,
    pub gegruesst: Duration,
}

impl Default for Fristen {
    fn default() -> Self {
        Fristen { oeffnen: Duration::from_secs(20), still: Duration::from_secs(60), gilt: Duration::from_secs(SEKUNDEN.into()), gruss: Duration::from_secs(8), gegruesst: Duration::from_secs(2) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fehler {
    Voll,
    /// Kein Anschluss oder keine Adresse im Heimnetz.
    KeinNetz,
}

pub(crate) enum Zweck {
    Dienst(Dienst),
    /// Ohne Anmeldung: einmal diesen Text schicken und schließen. Was der
    /// Browser schickt, liest niemand.
    Gruss(Vec<u8>),
}

struct Neu {
    anfrage: Anfrage,
    sitzung: String,
    zweck: Zweck,
    antwort: oneshot::Sender<Result<Antwort, Fehler>>,
}

enum Befehl {
    Neu(Box<Neu>),
    Weiter { id: String, sitzung: String, antwort: oneshot::Sender<bool> },
}

struct Werkzeug {
    krypto: Arc<CryptoProvider>,
    zertifikat: DtlsCert,
}

/// Verwaltung; billig zu kopieren. Ohne Verbindung hält sie nur sich selbst.
#[derive(Clone)]
pub struct Direkt(Arc<Innen>);

struct Innen {
    adressen: fn() -> Vec<IpAddr>,
    erlaubt: fn(IpAddr) -> bool,
    fristen: Fristen,
    /// Weg zur laufenden Aufgabe, `None`: Es läuft keine.
    laeuft: Mutex<Option<mpsc::Sender<Befehl>>>,
    werkzeug: OnceLock<Option<Werkzeug>>,
    /// Wie oft die Aufgabe aufgewacht ist.
    #[cfg(test)]
    runden: std::sync::atomic::AtomicUsize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Direkt {
    /// `adressen` nennt die eigenen Adressen, frisch bei jeder Aushandlung.
    pub fn neu(adressen: fn() -> Vec<IpAddr>) -> Self {
        Self::mit(adressen, im_heimnetz, Fristen::default())
    }

    /// Für Tests: andere Netze und Fristen.
    pub fn mit(adressen: fn() -> Vec<IpAddr>, erlaubt: fn(IpAddr) -> bool, fristen: Fristen) -> Self {
        Direkt(Arc::new(Innen { adressen, erlaubt, fristen, laeuft: Mutex::default(), werkzeug: OnceLock::new(), #[cfg(test)] runden: Default::default() }))
    }

    /// Ob gerade Anschluss und Aufgabe bestehen.
    pub fn laeuft(&self) -> bool {
        lock(&self.0.laeuft).is_some()
    }

    /// `sitzung` ist geprüft; nur sie darf verlängern.
    pub async fn verbinden(&self, anfrage: Anfrage, sitzung: String, dienst: Dienst) -> Result<Antwort, Fehler> {
        self.neue(anfrage, sitzung, Zweck::Dienst(dienst)).await
    }

    /// Für jemanden, der nicht angemeldet ist: `text`, sonst nichts.
    pub async fn gruessen(&self, anfrage: Anfrage, text: Vec<u8>) -> Result<Antwort, Fehler> {
        self.neue(anfrage, String::new(), Zweck::Gruss(text)).await
    }

    async fn neue(&self, anfrage: Anfrage, sitzung: String, zweck: Zweck) -> Result<Antwort, Fehler> {
        let (antwort, rx) = oneshot::channel();
        let neu = Befehl::Neu(Box::new(Neu { anfrage, sitzung, zweck, antwort }));
        self.schicken(neu, true)?;
        rx.await.unwrap_or(Err(Fehler::KeinNetz))
    }

    /// `false`: gibt es nicht (mehr) oder gehört einer anderen Sitzung.
    pub async fn weiter(&self, id: &str, sitzung: &str) -> bool {
        let (antwort, rx) = oneshot::channel();
        self.schicken(Befehl::Weiter { id: id.into(), sitzung: sitzung.into(), antwort }, false).is_ok() && rx.await.unwrap_or(false)
    }

    /// Unter der Sperre, unter der die Aufgabe sich auch abmeldet: Ein Befehl
    /// geht so nie an eine, die gerade endet.
    fn schicken(&self, b: Befehl, starten: bool) -> Result<(), Fehler> {
        let mut laeuft = lock(&self.0.laeuft);
        if let Some(tx) = laeuft.as_ref().filter(|tx| !tx.is_closed()) {
            return tx.try_send(b).map_err(|_| Fehler::Voll);
        }
        if !starten {
            return Err(Fehler::KeinNetz);
        }
        let udp = Udp::oeffnen().map_err(|e| {
            log::warn!("direct connection: {e}");
            Fehler::KeinNetz
        })?;
        let (tx, rx) = mpsc::channel(16);
        tx.try_send(b).map_err(|_| Fehler::Voll)?;
        *laeuft = Some(tx);
        tokio::spawn(laufen(self.0.clone(), udp, rx));
        Ok(())
    }
}

/// Der eine Anschluss, für beide Adressarten oder nur für IPv4.
struct Udp {
    s: UdpSocket,
    beide: bool,
    port: u16,
}

impl Udp {
    fn oeffnen() -> io::Result<Udp> {
        let (s, beide) = match std::net::UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)) {
            Ok(s) => (s, true),
            Err(_) => (std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?, false),
        };
        s.set_nonblocking(true)?;
        empfang(&s);
        let port = s.local_addr()?.port();
        Ok(Udp { s: UdpSocket::from_std(s)?, beide, port })
    }

    /// Liest höchstens [`ZUG`] Pakete. Was danach noch da ist, bleibt im Anschluss
    /// und kommt beim nächsten Mal; hier darf keines gelesen und verworfen werden.
    fn lesen(&self, puffer: &mut [u8], mut nimm: impl FnMut(&[u8], SocketAddr)) {
        for _ in 0..ZUG {
            match self.s.try_recv_from(puffer) {
                Ok((n, von)) => nimm(&puffer[..n], von),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
                // Etwa eine Absage des Empfängers (ICMP). Der Anschluss bleibt gut.
                Err(e) => log::debug!("direct connection: {e}"),
            }
        }
    }

    /// Ist der Puffer voll, geht das Paket verloren; SCTP schickt es noch einmal.
    fn senden(&self, text: &[u8], an: SocketAddr) {
        let an = match an {
            SocketAddr::V4(a) if self.beide => SocketAddr::from((a.ip().to_ipv6_mapped(), a.port())),
            a => a,
        };
        if let Err(e) = self.s.try_send_to(text, an) {
            log::debug!("direct connection: {e}");
        }
    }
}

/// So viel soll der Kernel für uns aufheben, während der Rahmen anderes tut. Ein
/// Browser hat bis [`kanal::ANFANG`] unterwegs, und Linux zählt je Paket etwa das
/// Doppelte. Es nimmt still weniger, wenn das System nicht mehr erlaubt.
const EMPFANG: libc::c_int = 256 << 10;

fn empfang(s: &std::net::UdpSocket) {
    let n = EMPFANG;
    // SAFETY: Der Anschluss ist offen; Zeiger und Länge gehören zu `n`.
    let r = unsafe { libc::setsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_RCVBUF, (&raw const n).cast(), size_of_val(&n) as libc::socklen_t) };
    if r != 0 {
        log::debug!("direct connection: {}", io::Error::last_os_error());
    }
}

/// Pakete, die in einem Zug gelesen werden, bevor alles andere drankommt.
const ZUG: usize = 32;

/// Ab so vielen Paketen in einem Zug staut es sich: Dann genügt eine Bestätigung
/// je vier statt je zwei. Mehr nicht, denn Chromium schickt auf jede höchstens
/// vier neue Pakete; bei einer je 16 kam es nicht mehr voran.
const STAU: usize = 8;

async fn laufen(innen: Arc<Innen>, udp: Udp, mut befehle: mpsc::Receiver<Befehl>) {
    log::info!("direct connection: open");
    let melder = Arc::new(Notify::new());
    let mut alle: Vec<Verbindung> = Vec::new();
    // Größer als jedes Paket im Netz; was abgeschnitten wäre, ist ohnehin keines von uns.
    let mut puffer = vec![0u8; 2048];
    let mut erste = true;
    loop {
        let jetzt = Instant::now();
        let mut wecker = jetzt + Duration::from_secs(5);
        for v in &mut alle {
            wecker = wecker.min(antreiben(v, jetzt, &innen, &udp));
        }
        alle.retain(Verbindung::lebt);
        if alle.is_empty() && !erste {
            let mut laeuft = lock(&innen.laeuft);
            if befehle.is_empty() {
                *laeuft = None;
                log::info!("direct connection: closed");
                return;
            }
        }
        erste = false;
        #[cfg(test)]
        innen.runden.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        tokio::select! {
            b = befehle.recv() => match b {
                Some(Befehl::Neu(n)) => neu(&innen, &udp, &mut alle, *n, &melder),
                Some(Befehl::Weiter { id, sitzung, antwort }) => {
                    let v = alle.iter_mut().find(|v| !v.gruesst() && v.id == id && v.sitzung == sitzung);
                    let _ = antwort.send(v.map(|v| v.verlaengern(Instant::now(), &innen.fristen)).is_some());
                }
                None => return,
            },
            _ = udp.s.readable() => {
                let mut n = 0;
                udp.lesen(&mut puffer, |text, von| {
                    n += 1;
                    paket(&innen, &udp, &mut alle, text, von, n <= STAU || n % 4 == 0);
                });
            }
            () = melder.notified() => {}
            () = tokio::time::sleep_until(wecker.into()) => {}
        }
    }
}

fn antreiben(v: &mut Verbindung, jetzt: Instant, innen: &Innen, udp: &Udp) -> Instant {
    v.antreiben(jetzt, &innen.fristen, |text, an| {
        // ICE-Lite schickt nur an Absender geprüfter Anfragen; hier steht es noch einmal.
        if (innen.erlaubt)(an.ip()) {
            udp.senden(text, an);
        }
    })
}

fn paket(innen: &Innen, udp: &Udp, alle: &mut [Verbindung], text: &[u8], von: SocketAddr, treiben: bool) {
    let von = SocketAddr::new(von.ip().to_canonical(), von.port());
    if !(innen.erlaubt)(von.ip()) {
        return;
    }
    let Ok(contents) = text.try_into() else { return };
    let mut r = Receive { proto: Protocol::Udp, source: von, destination: von, contents };
    for v in alle {
        // Welche der eigenen Adressen gemeint war, sagt der Anschluss nicht.
        // Für ICE genügt eine der gleichen Art.
        let Some(ziel) = v.adressen.iter().find(|a| a.is_ipv4() == von.is_ipv4()) else { continue };
        r.destination = SocketAddr::new(*ziel, udp.port);
        let jetzt = Instant::now();
        let eingang = Input::Receive(jetzt, r);
        if v.nimmt(&eingang) {
            v.herein(eingang);
            // Bald nach jedem Paket, damit die Bestätigungen fließen; was hier liegen bleibt, treibt `laufen` an.
            if treiben {
                antreiben(v, jetzt, innen, udp);
            }
            return;
        }
        let Input::Receive(_, zurueck) = eingang else { return };
        r = zurueck;
    }
}

fn neu(innen: &Innen, udp: &Udp, alle: &mut Vec<Verbindung>, n: Neu, melder: &Arc<Notify>) {
    let antwort = (|| {
        let w = innen.werkzeug.get_or_init(|| Some(Werkzeug { krypto: Arc::new(krypto::anbieter()), zertifikat: krypto::zertifikat()? })).as_ref();
        let w = w.ok_or(Fehler::KeinNetz)?;
        let mut adressen: Vec<IpAddr> = (innen.adressen)().into_iter().filter(|a| (innen.erlaubt)(*a) && (udp.beide || a.is_ipv4())).collect();
        // Link-Local braucht bei IPv6 eine Zonenangabe, die ein Browser nicht nimmt, bei IPv4 nimmt str0m sie nicht.
        adressen.retain(|a| match a {
            IpAddr::V4(a) => !a.is_link_local(),
            IpAddr::V6(a) => !a.is_unicast_link_local(),
        });
        let gruss = matches!(n.zweck, Zweck::Gruss(_));
        // Der Link führt auf eine IPv4-Adresse; mehr braucht ein Unbekannter nicht zu wissen.
        adressen.retain(|a| a.is_ipv4() || !gruss);
        adressen.sort_by_key(|a| a.is_ipv6());
        adressen.dedup();
        adressen.truncate(MAX_ADRESSEN);
        if adressen.is_empty() {
            return Err(Fehler::KeinNetz);
        }
        let gruesse = alle.iter().filter(|v| v.gruesst()).count();
        let eigene = alle.iter().filter(|v| !v.gruesst() && v.sitzung == n.sitzung).count();
        if gruss {
            if gruesse >= GRUESSE {
                return Err(Fehler::Voll);
            }
        } else if eigene >= JE_SITZUNG {
            // Die älteste derselben Sitzung weicht: meist eine neu geladene Seite.
            if let Some(i) = alle.iter().position(|v| !v.gruesst() && v.sitzung == n.sitzung) {
                alle.remove(i);
            }
        } else if alle.len() - gruesse >= ALLE {
            return Err(Fehler::Voll);
        }
        let v = Verbindung::neu(w.krypto.clone(), w.zertifikat.clone(), &n.anfrage, n.sitzung, n.zweck, adressen, udp.port, &innen.fristen, melder.clone());
        let mut v = v.map_err(|e| {
            log::warn!("direct connection: {e}");
            Fehler::KeinNetz
        })?;
        let a = v.antwort(udp.port);
        alle.push(v);
        Ok(a)
    })();
    // Wartet niemand mehr, schließt die Frist zum Öffnen sie wieder.
    let _ = n.antwort.send(antwort);
}
