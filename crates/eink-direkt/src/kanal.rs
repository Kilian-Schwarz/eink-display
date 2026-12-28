//! Anfragen und Antworten in einem geordneten Kanal. Eine Nachricht ist ein
//! Stück: Art (1 Byte), Nummer der Anfrage (4 Bytes, big endian), Inhalt.
//!
//! Browser: 1 KOPF, 2 STUECK, 3 ENDE, 4 ABBRUCH. Rahmen: dazu 5 PLATZ.

use std::collections::{BTreeMap, VecDeque};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{ready, Context, Poll};
use std::time::{Duration, Instant};

use eink_tunnel::bild::{pruefen, Urteil, KOPF as BILDKOPF};
use eink_tunnel::fehler::satz_vom_rahmen;
use eink_tunnel::routen::{finden, Inhalt as Art, Route, FOTO};
use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::{header, Request, Response, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify};
use tokio::task::AbortHandle;

use crate::{BoxError, Dienst, Inhalt};

pub const KOPF: u8 = 1;
pub const STUECK: u8 = 2;
pub const ENDE: u8 = 3;
pub const ABBRUCH: u8 = 4;
pub const PLATZ: u8 = 5;
/// Inhalt einer Nachricht, ohne die fünf Bytes davor.
pub const GROSS: usize = 16 << 10;
pub const RAND: usize = 5;
/// So viel darf der Browser schicken, bevor er auf PLATZ wartet.
pub const ANFANG: u64 = 128 << 10;
/// Anfragen zugleich je Verbindung.
pub const ZUGLEICH: usize = 8;
/// So viel bleibt mindestens bis zum ENDE zurück. Ein Formular ist schon mit
/// seinem letzten Rand (höchstens 76 Zeichen) vollständig; käme der vorher an,
/// wirkte eine Anfrage, die der Browser nie zu Ende geschickt hat.
const ZURUECK: usize = 1 << 10;
/// Anfragen in kurzer Folge, und wie viele je Sekunde nachwachsen.
const VORRAT: f64 = 400.0;
const NACHSCHUB: f64 = 40.0;
/// Pfad samt Abfrage; der Server lässt eine Abfrage bis 4 KB durch.
const WEG: usize = 5 << 10;

/// Regelverstoß: Die Verbindung geht zu.
pub type Regel<T> = Result<T, &'static str>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kopf {
    m: String,
    p: String,
    #[serde(default)]
    t: Option<String>,
    #[serde(default)]
    l: Option<u64>,
}

enum Teil {
    Stueck(Bytes),
    Ende,
}

/// Körper einer Anfrage. Endet er ohne ENDE, ist das ein Fehler und nie ein
/// scheinbar vollständiges Ende.
pub struct Koerper {
    rx: Option<mpsc::UnboundedReceiver<Teil>>,
    rest: u64,
    /// Gelesene Bytes, aus denen neuer Platz wird.
    gelesen: Arc<AtomicU64>,
    melder: Arc<Notify>,
}

impl Body for Koerper {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let Some(rx) = &mut self.rx else { return Poll::Ready(None) };
        Poll::Ready(match ready!(rx.poll_recv(cx)) {
            Some(Teil::Stueck(b)) => {
                self.rest = self.rest.saturating_sub(b.len() as u64);
                self.gelesen.fetch_add(b.len() as u64, Ordering::Relaxed);
                self.melder.notify_one();
                Some(Ok(Frame::data(b)))
            }
            Some(Teil::Ende) => {
                self.rx = None;
                None
            }
            None => Some(Err("aborted".into())),
        })
    }

    fn is_end_stream(&self) -> bool {
        self.rx.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.rest)
    }
}

/// Innen statt KOPF: Der Rahmen kennt die Sitzung nicht mehr.
const LETZTER_KOPF: u8 = 0x81;

/// Ein Teil der Antwort, fertig zum Senden bis auf die Nummer.
type Heraus = (u8, Bytes);

struct Vorgang {
    /// Noch nicht gestartet: wartet auf ENDE, weil kein Inhalt kommt.
    wartet: Option<Request<()>>,
    hinein: Option<mpsc::UnboundedSender<Teil>>,
    halten: VecDeque<Bytes>,
    soll: u64,
    empfangen: u64,
    zugesagt: u64,
    gelesen: Arc<AtomicU64>,
    ende: bool,
    route: &'static Route,
    heraus: mpsc::Receiver<Heraus>,
    tx: Option<mpsc::Sender<Heraus>>,
    /// Nur lesende Anfragen brechen ab, wenn niemand mehr wartet.
    abbrechen: Option<AbortHandle>,
}

impl Drop for Vorgang {
    fn drop(&mut self) {
        if let Some(a) = &self.abbrechen {
            a.abort();
        }
    }
}

pub struct Kanal {
    dienst: Dienst,
    melder: Arc<Notify>,
    letzte: u32,
    offen: BTreeMap<u32, Vorgang>,
    /// Fertige Nachrichten, die keinen Vorgang (mehr) haben.
    sofort: VecDeque<(u8, u32, Bytes)>,
    /// Zuletzt bediente Nummer: reihum, damit ein großes Bild nicht alles aufhält.
    zuletzt: u32,
    vorrat: f64,
    stand: Instant,
    /// Der Rahmen kennt die Sitzung nicht mehr.
    pub abgemeldet: bool,
}

fn nachricht(art: u8, nr: u32, inhalt: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(RAND + inhalt.len());
    v.push(art);
    v.extend(nr.to_be_bytes());
    v.extend(inhalt);
    v
}

impl Kanal {
    pub fn neu(dienst: Dienst, melder: Arc<Notify>) -> Self {
        Kanal { dienst, melder, letzte: 0, offen: BTreeMap::new(), sofort: VecDeque::new(), zuletzt: 0, vorrat: VORRAT, stand: Instant::now(), abgemeldet: false }
    }

    pub fn herein(&mut self, text: &[u8], jetzt: Instant) -> Regel<()> {
        let (kopf, inhalt) = text.split_at_checked(RAND).ok_or("short message")?;
        let nr = u32::from_be_bytes(kopf[1..].try_into().expect("vier Bytes"));
        if inhalt.len() > GROSS {
            return Err("long message");
        }
        if kopf[0] == KOPF {
            if nr <= self.letzte {
                return Err("number used twice");
            }
            self.letzte = nr;
            return self.kopf(nr, inhalt, jetzt);
        }
        if nr == 0 || nr > self.letzte {
            return Err("unknown number");
        }
        if !matches!(kopf[0], STUECK | ENDE | ABBRUCH) || (kopf[0] == STUECK) == inhalt.is_empty() {
            return Err("unknown message");
        }
        // Schon beantwortet: Der Rest einer Anfrage kann noch unterwegs sein.
        let Some(v) = self.offen.get_mut(&nr) else { return Ok(()) };
        if v.ende && kopf[0] != ABBRUCH {
            return Err("message after end");
        }
        match kopf[0] {
            STUECK => {
                v.empfangen += inhalt.len() as u64;
                if v.empfangen > v.soll || v.empfangen > v.zugesagt {
                    return Err("too much");
                }
                v.halten.push_back(Bytes::copy_from_slice(inhalt));
                let mut hinten: usize = v.halten.iter().map(Bytes::len).sum();
                while let Some(b) = v.halten.front().filter(|b| hinten - b.len() >= ZURUECK).cloned() {
                    hinten -= b.len();
                    v.halten.pop_front();
                    v.hinein(Teil::Stueck(b));
                }
            }
            ENDE => {
                if v.empfangen != v.soll {
                    return Err("incomplete");
                }
                v.ende = true;
                while let Some(b) = v.halten.pop_front() {
                    v.hinein(Teil::Stueck(b));
                }
                v.hinein(Teil::Ende);
                v.hinein = None;
                if let Some(q) = v.wartet.take() {
                    let koerper = Koerper { rx: None, rest: 0, gelesen: v.gelesen.clone(), melder: self.melder.clone() };
                    starten(&self.dienst, &self.melder, v, q.map(|()| koerper));
                }
            }
            _ => {
                self.offen.remove(&nr);
            }
        }
        Ok(())
    }

    fn absagen(&mut self, nr: u32, status: StatusCode, code: &str) {
        let (kopf, text) = fehler(status, code, None);
        self.sofort.extend([(KOPF, nr, kopf), (STUECK, nr, text), (ENDE, nr, Bytes::new())]);
        self.melder.notify_one();
    }

    fn kopf(&mut self, nr: u32, inhalt: &[u8], jetzt: Instant) -> Regel<()> {
        let k: Kopf = serde_json::from_slice(inhalt).map_err(|_| "bad head")?;
        let gut = k.p.starts_with('/') && k.p.len() <= WEG && k.p.bytes().all(|b| b.is_ascii_graphic() && b != b'#');
        if !gut {
            return Err("bad path");
        }
        // Absagen warten auch auf Platz im Kanal; wer sie nicht abholt, bekommt keine mehr.
        if self.offen.len() >= ZUGLEICH || self.sofort.len() >= 3 * ZUGLEICH {
            return Err("too many requests");
        }
        self.vorrat = (self.vorrat + jetzt.saturating_duration_since(self.stand).as_secs_f64() * NACHSCHUB).min(VORRAT);
        self.stand = jetzt;
        if self.vorrat < 1.0 {
            self.absagen(nr, StatusCode::TOO_MANY_REQUESTS, "zu_schnell");
            return Ok(());
        }
        self.vorrat -= 1.0;
        let pfad = k.p.split('?').next().unwrap_or_default();
        let Some(route) = finden(&k.m, pfad) else {
            self.absagen(nr, StatusCode::FORBIDDEN, "nur_zuhause");
            return Ok(());
        };
        let soll = k.l.unwrap_or(0);
        if soll > route.anfrage {
            self.absagen(nr, StatusCode::PAYLOAD_TOO_LARGE, "zu_gross");
            return Ok(());
        }
        let mut q = Request::builder().method(k.m.as_str()).uri(&k.p);
        if route.methode != "GET" {
            // Wie der Server: Fotos als Formular, alles andere ist JSON.
            let typ = if route.anfrage == FOTO { k.t.as_deref().filter(|t| t.starts_with("multipart/form-data;") && t.len() <= 200) } else { Some("application/json") };
            q = q.header(header::CONTENT_TYPE, typ.ok_or("bad type")?).header(header::CONTENT_LENGTH, soll);
        }
        let q = q.body(()).map_err(|_| "bad head")?;
        let (tx, heraus) = mpsc::channel(4);
        let gelesen = Arc::new(AtomicU64::new(0));
        let mut v = Vorgang {
            wartet: None, hinein: None, halten: VecDeque::new(), soll, empfangen: 0, zugesagt: ANFANG, gelesen: gelesen.clone(),
            ende: false, route, heraus, tx: Some(tx), abbrechen: None,
        };
        if soll == 0 {
            // Ohne Inhalt sieht niemand, ob noch etwas fehlt: erst mit ENDE beginnen.
            v.wartet = Some(q);
        } else {
            let (hinein, rx) = mpsc::unbounded_channel();
            v.hinein = Some(hinein);
            let koerper = Koerper { rx: Some(rx), rest: soll, gelesen, melder: self.melder.clone() };
            starten(&self.dienst, &self.melder, &mut v, q.map(|()| koerper));
        }
        self.offen.insert(nr, v);
        Ok(())
    }

    /// Die nächste Nachricht an den Browser.
    pub fn heraus(&mut self) -> Option<Vec<u8>> {
        if let Some((art, nr, b)) = self.sofort.pop_front() {
            return Some(nachricht(art, nr, &b));
        }
        for (nr, v) in &mut self.offen {
            // Zugesagt bleibt, was gelesen ist, plus der Anfang; in Schritten, nicht je Stück.
            let neu = (v.gelesen.load(Ordering::Relaxed) + ANFANG).min(v.soll.max(ANFANG));
            if !v.ende && (neu >= v.zugesagt + ANFANG / 4 || neu > v.zugesagt && neu >= v.soll) {
                let mehr = u32::try_from(neu - v.zugesagt).unwrap_or(u32::MAX);
                v.zugesagt += u64::from(mehr);
                return Some(nachricht(PLATZ, *nr, &mehr.to_be_bytes()));
            }
        }
        let reihe: Vec<u32> = self.offen.range(self.zuletzt.saturating_add(1)..).chain(self.offen.range(..=self.zuletzt)).map(|(nr, _)| *nr).collect();
        for nr in reihe {
            let v = self.offen.get_mut(&nr)?;
            let (art, b) = match v.heraus.try_recv() {
                Ok(h) => h,
                Err(mpsc::error::TryRecvError::Empty) => continue,
                // Der Bearbeiter ist ohne ENDE weg.
                Err(mpsc::error::TryRecvError::Disconnected) => (ABBRUCH, Bytes::new()),
            };
            self.abgemeldet |= art == LETZTER_KOPF;
            let art = if art == LETZTER_KOPF { KOPF } else { art };
            self.zuletzt = nr;
            if art == ENDE || art == ABBRUCH {
                self.offen.remove(&nr);
            }
            return Some(nachricht(art, nr, &b));
        }
        None
    }
}

impl Vorgang {
    fn hinein(&mut self, t: Teil) {
        // Liest niemand mehr, steht die Antwort schon fest; der Rest verfällt.
        if self.hinein.as_ref().is_some_and(|h| h.send(t).is_err()) {
            self.hinein = None;
        }
    }
}

fn starten(dienst: &Dienst, melder: &Arc<Notify>, v: &mut Vorgang, q: Request<Koerper>) {
    let Some(tx) = v.tx.take() else { return };
    let (antwort, melder, route) = (dienst(q), melder.clone(), v.route);
    let lauf = tokio::spawn(async move {
        let aus = Ausgang { tx: Some(tx), melder };
        let _ = antworten(antwort.await, route, &aus).await;
    });
    v.abbrechen = (route.methode == "GET").then(|| lauf.abort_handle());
}

struct Ausgang {
    /// `None` erst beim Abbau.
    tx: Option<mpsc::Sender<Heraus>>,
    melder: Arc<Notify>,
}

/// Auch wer ohne ENDE aufhört, weckt: Dann folgt der ABBRUCH.
impl Drop for Ausgang {
    fn drop(&mut self) {
        self.tx = None;
        self.melder.notify_one();
    }
}

impl Ausgang {
    async fn geben(&self, art: u8, b: Bytes) -> Result<(), ()> {
        self.tx.as_ref().ok_or(())?.send((art, b)).await.map_err(|_| ())?;
        self.melder.notify_one();
        Ok(())
    }
}

/// Von einem Fehler gehen nur Zustand, Code und fester Satz hinaus. 401 heißt
/// immer „nicht ausgeführt“: Der Browser fragt dann über den Server, der den Grund kennt.
fn fehler(status: StatusCode, code: &str, warten: Option<u64>) -> (Bytes, Bytes) {
    let (status, code) = match status.as_u16() {
        s @ (401 | 403 | 404 | 409 | 410 | 413 | 415 | 422 | 429 | 503) => (s, code),
        400..=499 => (400, code),
        _ => (502, "falsche_antwort"),
    };
    let code = Some(code).filter(|c| (1..=40).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')).unwrap_or("abgelehnt");
    let text = json!({ "code": code, "message": satz_vom_rahmen(code) }).to_string();
    let mut kopf = json!({ "s": status, "t": "application/json", "l": text.len() });
    if let Some(r) = warten {
        kopf["r"] = r.into();
    }
    (kopf.to_string().into(), text.into())
}

const MELDUNG: u64 = 64 << 10;

async fn antworten(r: Response<Inhalt>, route: &Route, aus: &Ausgang) -> Result<(), ()> {
    let (kopf, mut koerper) = r.into_parts();
    let status = kopf.status;
    if !status.is_success() {
        let (mut b, mut rest) = (Vec::new(), MELDUNG);
        while let Ok(Some(t)) = stueck(&mut koerper, &mut rest).await {
            b.extend_from_slice(&t);
        }
        let v: Value = serde_json::from_slice(&b).unwrap_or_default();
        let warten = kopf.headers.get(header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.parse().ok());
        let (k, text) = fehler(status, v["code"].as_str().unwrap_or(""), warten);
        aus.geben(if status == StatusCode::UNAUTHORIZED { LETZTER_KOPF } else { KOPF }, k).await?;
        aus.geben(STUECK, text).await?;
        return aus.geben(ENDE, Bytes::new()).await;
    }
    let laenge = koerper.size_hint().exact();
    let mut rest = route.inhalt.hoechstens();
    if laenge.is_some_and(|l| l > rest) {
        return Err(());
    }
    // Ein Bild nennt sich nach seinen ersten Bytes, nie nach dem, was jemand behauptet.
    let mut anfang = Vec::new();
    let mut typ = "application/json";
    if route.inhalt == Art::Bild && status != StatusCode::NO_CONTENT {
        typ = loop {
            let b = stueck(&mut koerper, &mut rest).await?.ok_or(())?;
            anfang.extend_from_slice(&b);
            match pruefen(&anfang) {
                Urteil::Gut(f) => break f.typ(),
                Urteil::Mehr if anfang.len() < BILDKOPF => {}
                _ => return Err(()),
            }
        };
    }
    let mut k = json!({ "s": status.as_u16(), "t": typ });
    if let Some(l) = laenge {
        k["l"] = l.into();
    }
    aus.geben(KOPF, k.to_string().into()).await?;
    let mut b = Bytes::from(anfang);
    loop {
        while !b.is_empty() {
            // Kopie: Ein Ausschnitt hielte das ganze Bild fest, bis der Browser gelesen hat.
            let t = Bytes::copy_from_slice(&b.split_to(b.len().min(GROSS)));
            aus.geben(STUECK, t).await?;
        }
        match stueck(&mut koerper, &mut rest).await? {
            Some(n) => b = n,
            None => return aus.geben(ENDE, Bytes::new()).await,
        }
    }
}

/// So lange darf ein Bearbeiter zwischen zwei Stücken schweigen.
const STILLE: Duration = Duration::from_secs(60);

async fn stueck(k: &mut Inhalt, rest: &mut u64) -> Result<Option<Bytes>, ()> {
    loop {
        let f = tokio::time::timeout(STILLE, k.frame()).await.map_err(|_| ())?;
        let Some(f) = f else { return Ok(None) };
        let Ok(b) = f.map_err(|_| ())?.into_data() else { continue };
        *rest = rest.checked_sub(b.len() as u64).ok_or(())?;
        if !b.is_empty() {
            return Ok(Some(b));
        }
    }
}
