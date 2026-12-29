//! Zwei gekoppelte Rahmen über den Server, wenn sie sich nicht direkt erreichen.
//!
//! Der Server stellt `POST` [`PFAD`] auf der bestehenden Leitung; der Strom
//! bleibt offen und trägt in beide Richtungen [`Stueck`]e. Jeder Rahmen nennt
//! seine Treffpunkte ([`Ort`]), die nur kennt, wer den gemeinsamen Schlüssel
//! hat. Nur wenn beide denselben nennen, reicht der Server weiter. Der Inhalt
//! ist schon verschlüsselt und an Absender, Empfänger und Anfrage gebunden.

use std::pin::Pin;
use std::task::{Context, Poll};

use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame};
use tokio::sync::mpsc;

/// Steht in `Gruss` und `Hallo`, wenn beide Seiten das hier können.
pub const MERKMAL: &str = "partner";
pub const PFAD: &str = "/leitung/partner";
pub const STUECK: usize = 16 << 10;
/// Größte Nachricht zwischen zwei Rahmen.
pub const MAX_NACHRICHT: usize = 4 << 20;
/// Während eines Schlüsselwechsels hat ein Paar zwei Treffpunkte.
pub const MAX_ORTE: usize = 16;
const KOPF: usize = 24;

pub type Ort = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Was {
    /// Rahmen: Hier bin ich zu treffen. Ersetzt die vorige Liste.
    Orte = 1,
    Frage = 2,
    Antwort = 3,
    /// Diese Anfrage kommt nicht (ganz) an.
    Abbruch = 4,
    /// Server: Der andere ist da (`ende`) oder weg.
    Da = 5,
    /// Server: für heute genug.
    Voll = 6,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stueck {
    pub was: Was,
    pub ort: Ort,
    pub nr: u32,
    /// Letztes Stück der Nachricht.
    pub ende: bool,
    pub inhalt: Bytes,
}

impl Stueck {
    pub fn knapp(was: Was, ort: Ort, nr: u32, ende: bool) -> Self {
        Stueck { was, ort, nr, ende, inhalt: Bytes::new() }
    }

    pub fn orte(orte: &[Ort]) -> Self {
        Stueck { was: Was::Orte, ort: [0; 16], nr: 0, ende: true, inhalt: orte.concat().into() }
    }

    pub fn schreiben(&self) -> Bytes {
        let mut b = Vec::with_capacity(KOPF + self.inhalt.len());
        b.push(self.was as u8);
        b.extend_from_slice(&self.ort);
        b.extend_from_slice(&self.nr.to_be_bytes());
        b.push(self.ende.into());
        b.extend_from_slice(&(self.inhalt.len() as u16).to_be_bytes());
        b.extend_from_slice(&self.inhalt);
        b.into()
    }
}

/// Setzt Stücke aus einem Körper zusammen. `None`: zu Ende oder unbrauchbar.
pub struct Leser<B> {
    koerper: B,
    rest: Vec<u8>,
}

impl<B: Body<Data = Bytes> + Unpin> Leser<B> {
    pub fn neu(koerper: B) -> Self {
        Leser { koerper, rest: Vec::new() }
    }

    pub async fn weiter(&mut self) -> Option<Stueck> {
        loop {
            if let Some(k) = self.rest.first_chunk::<KOPF>() {
                let was = match k[0] {
                    1 => Was::Orte,
                    2 => Was::Frage,
                    3 => Was::Antwort,
                    4 => Was::Abbruch,
                    5 => Was::Da,
                    6 => Was::Voll,
                    _ => return None,
                };
                let len = usize::from(u16::from_be_bytes([k[22], k[23]]));
                if len > STUECK || k[21] > 1 {
                    return None;
                }
                if self.rest.len() >= KOPF + len {
                    let s = Stueck {
                        was,
                        ort: k[1..17].try_into().ok()?,
                        nr: u32::from_be_bytes(k[17..21].try_into().ok()?),
                        ende: k[21] == 1,
                        inhalt: Bytes::copy_from_slice(&self.rest[KOPF..KOPF + len]),
                    };
                    self.rest.drain(..KOPF + len);
                    if self.rest.is_empty() {
                        // Im Leerlauf bleibt nichts belegt.
                        self.rest = Vec::new();
                    }
                    return Some(s);
                }
            }
            let f = self.koerper.frame().await?.ok()?;
            if let Ok(d) = f.into_data() {
                self.rest.extend_from_slice(&d);
            }
        }
    }
}

/// Körper aus einem Kanal: endet, wenn der letzte Absender wegfällt.
pub struct Strom(pub mpsc::Receiver<Bytes>);

impl Body for Strom {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        self.0.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b))))
    }
}

#[cfg(feature = "frame")]
pub use rahmen::Partner;

#[cfg(feature = "frame")]
mod rahmen {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::{mpsc as warten, Arc, Mutex};
    use std::time::{Duration, Instant};
    use tokio::sync::watch;

    /// Angefangene und wartende Anfragen zusammen, damit niemand den Speicher füllt.
    const MAX_OFFEN: usize = 6 << 20;
    const MAX_WARTEND: usize = 4;

    type Antwortet = Box<dyn Fn(Ort, Vec<u8>) -> Option<Vec<u8>> + Send + Sync>;
    type Meldet = Box<dyn Fn(Ort) + Send + Sync>;

    /// Was schon da ist und wer darauf wartet.
    type Offen = (Vec<u8>, warten::Sender<Option<Vec<u8>>>);

    #[derive(Default)]
    struct Innen {
        /// Zählt die Leitungen: Eine alte räumt nichts von der neuen weg.
        lauf: u64,
        raus: Option<mpsc::Sender<Bytes>>,
        da: HashSet<Ort>,
        nr: u32,
        offen: HashMap<(Ort, u32), Offen>,
    }

    /// Seite des Rahmens.
    pub struct Partner {
        innen: Mutex<Innen>,
        orte: watch::Sender<Vec<Ort>>,
        antwortet: Antwortet,
        /// Der andere ist gerade gekommen.
        meldet: Meldet,
        belegt: AtomicUsize,
        dran: Mutex<()>,
        wartend: AtomicUsize,
    }

    impl Partner {
        pub fn neu(antwortet: Antwortet, meldet: Meldet) -> Arc<Self> {
            Arc::new(Partner {
                innen: Mutex::default(),
                orte: watch::channel(Vec::new()).0,
                antwortet,
                meldet,
                belegt: AtomicUsize::new(0),
                dran: Mutex::default(),
                wartend: AtomicUsize::new(0),
            })
        }

        /// Die Treffpunkte aller Partner, die es jetzt gibt.
        pub fn orte(&self, mut orte: Vec<Ort>) {
            orte.sort_unstable();
            orte.truncate(MAX_ORTE);
            self.innen().da.retain(|o| orte.contains(o));
            self.orte.send_if_modified(|alt| *alt != orte && { *alt = orte; true });
        }

        pub fn da(&self, ort: &Ort) -> bool {
            self.innen().da.contains(ort)
        }

        fn innen(&self) -> std::sync::MutexGuard<'_, Innen> {
            self.innen.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        /// Fragt den anderen und wartet auf die Antwort. Nicht aus tokio rufen.
        pub fn fragen(&self, ort: Ort, frage: &[u8], frist: Duration) -> Option<Vec<u8>> {
            let bis = Instant::now() + frist;
            let (tx, rx) = warten::channel();
            let (raus, nr) = {
                let mut i = self.innen();
                if !i.da.contains(&ort) || frage.len() > MAX_NACHRICHT {
                    return None;
                }
                i.nr = i.nr.wrapping_add(1);
                let nr = i.nr;
                i.offen.insert((ort, nr), (Vec::new(), tx));
                (i.raus.clone()?, nr)
            };
            let gesendet = stuecke(Was::Frage, ort, nr, frage).all(|s| {
                let mut s = s.schreiben();
                loop {
                    match raus.try_send(s) {
                        Ok(()) => return true,
                        Err(mpsc::error::TrySendError::Full(voll)) if Instant::now() < bis => s = voll,
                        Err(_) => return false,
                    }
                    // Die Leitung ist langsamer als der Rahmen.
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
            let antwort = if gesendet { rx.recv_timeout(bis.saturating_duration_since(Instant::now())).ok().flatten() } else { None };
            if antwort.is_none() {
                self.innen().offen.remove(&(ort, nr));
                let _ = raus.try_send(Stueck::knapp(Was::Abbruch, ort, nr, true).schreiben());
            }
            antwort
        }

        /// Übernimmt den Strom des Servers; das Ergebnis ist der Rückweg.
        pub fn verbinden<B>(self: &Arc<Self>, koerper: B) -> Strom
        where
            B: Body<Data = Bytes> + Unpin + Send + 'static,
        {
            let (raus, strom) = mpsc::channel(4);
            let lauf = {
                let mut i = self.innen();
                *i = Innen { lauf: i.lauf + 1, nr: i.nr, raus: Some(raus.clone()), ..Innen::default() };
                i.lauf
            };
            let ich = self.clone();
            tokio::spawn(async move {
                let mut orte = ich.orte.subscribe();
                orte.mark_changed();
                let melden = async {
                    while orte.changed().await.is_ok() {
                        let jetzt = Stueck::orte(&orte.borrow_and_update()).schreiben();
                        if raus.send(jetzt).await.is_err() {
                            return;
                        }
                    }
                };
                tokio::select! {
                    () = melden => {}
                    () = ich.lesen(Leser::neu(koerper), &raus) => {}
                    () = raus.closed() => {}
                }
                let mut i = ich.innen();
                if i.lauf == lauf {
                    *i = Innen { lauf, nr: i.nr, ..Innen::default() };
                }
            });
            Strom(strom)
        }

        async fn lesen<B: Body<Data = Bytes> + Unpin>(self: &Arc<Self>, mut l: Leser<B>, raus: &mpsc::Sender<Bytes>) {
            let mut halb: HashMap<Ort, Halb> = HashMap::new();
            while let Some(s) = l.weiter().await {
                if !self.orte.borrow().contains(&s.ort) {
                    continue;
                }
                match s.was {
                    Was::Da if s.ende => {
                        if self.innen().da.insert(s.ort) {
                            (self.meldet)(s.ort);
                        }
                    }
                    Was::Da => {
                        let mut i = self.innen();
                        i.da.remove(&s.ort);
                        i.offen.retain(|(o, _), _| *o != s.ort);
                        halb.remove(&s.ort);
                    }
                    Was::Abbruch | Was::Voll => {
                        self.innen().offen.remove(&(s.ort, s.nr));
                        if halb.get(&s.ort).is_some_and(|h| h.nr == s.nr) && s.was == Was::Abbruch {
                            halb.remove(&s.ort);
                        }
                    }
                    Was::Antwort => {
                        let mut i = self.innen();
                        let Some((b, _)) = i.offen.get_mut(&(s.ort, s.nr)) else { continue };
                        b.extend_from_slice(&s.inhalt);
                        let zu_viel = b.len() > MAX_NACHRICHT;
                        if s.ende || zu_viel {
                            if let Some((b, tx)) = i.offen.remove(&(s.ort, s.nr)) {
                                let _ = tx.send((!zu_viel).then_some(b));
                            }
                        }
                    }
                    Was::Frage => {
                        let h = halb.entry(s.ort).or_insert_with(|| Halb::neu(self, s.nr));
                        if h.nr != s.nr {
                            *h = Halb::neu(self, s.nr);
                        }
                        if !h.dazu(&s.inhalt) {
                            halb.remove(&s.ort);
                            let _ = raus.try_send(Stueck::knapp(Was::Abbruch, s.ort, s.nr, true).schreiben());
                        } else if s.ende {
                            if let Some(h) = halb.remove(&s.ort) {
                                self.beantworten(s.ort, h, raus.clone());
                            }
                        }
                    }
                    Was::Orte => return,
                }
            }
        }

        /// Eine nach der anderen, abseits der Leitung.
        fn beantworten(self: &Arc<Self>, ort: Ort, mut h: Halb, raus: mpsc::Sender<Bytes>) {
            if self.wartend.fetch_add(1, SeqCst) >= MAX_WARTEND {
                self.wartend.fetch_sub(1, SeqCst);
                let _ = raus.try_send(Stueck::knapp(Was::Abbruch, ort, h.nr, true).schreiben());
                return;
            }
            let ich = self.clone();
            tokio::task::spawn_blocking(move || {
                let _dran = ich.dran.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let frage = std::mem::take(&mut h.daten);
                match (ich.antwortet)(ort, frage) {
                    Some(a) => _ = stuecke(Was::Antwort, ort, h.nr, &a).all(|s| raus.blocking_send(s.schreiben()).is_ok()),
                    None => _ = raus.blocking_send(Stueck::knapp(Was::Abbruch, ort, h.nr, true).schreiben()),
                }
                ich.wartend.fetch_sub(1, SeqCst);
            });
        }
    }

    fn stuecke(was: Was, ort: Ort, nr: u32, alles: &[u8]) -> impl Iterator<Item = Stueck> + '_ {
        let n = alles.len().div_ceil(STUECK).max(1);
        (0..n).map(move |i| {
            let teil = &alles[i * STUECK..alles.len().min((i + 1) * STUECK)];
            Stueck { was, ort, nr, ende: i + 1 == n, inhalt: Bytes::copy_from_slice(teil) }
        })
    }

    /// Eine Anfrage, die noch ankommt. Zählt in `belegt`, bis sie beantwortet ist.
    struct Halb {
        nr: u32,
        daten: Vec<u8>,
        gezaehlt: usize,
        bei: Arc<Partner>,
    }

    impl Halb {
        fn neu(bei: &Arc<Partner>, nr: u32) -> Self {
            Halb { nr, daten: Vec::new(), gezaehlt: 0, bei: bei.clone() }
        }

        fn dazu(&mut self, b: &[u8]) -> bool {
            self.gezaehlt += b.len();
            let alle = self.bei.belegt.fetch_add(b.len(), SeqCst) + b.len();
            if self.gezaehlt > MAX_NACHRICHT || alle > MAX_OFFEN {
                return false;
            }
            self.daten.extend_from_slice(b);
            true
        }
    }

    impl Drop for Halb {
        fn drop(&mut self) {
            self.bei.belegt.fetch_sub(self.gezaehlt, SeqCst);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use tokio::time::timeout;

        /// Ein böser Server schickt, was er will: Speicher und Arbeit bleiben begrenzt.
        #[tokio::test]
        async fn a_flood_from_the_server_stays_small() {
            let ort = |n: u8| [n; 16];
            let p = Partner::neu(Box::new(|_, b| { std::thread::sleep(Duration::from_millis(50)); Some(b) }), Box::new(|_| {}));
            p.orte((1..=4).map(ort).collect());
            let (tx, rx) = mpsc::channel(4);
            let mut raus = Leser::neu(p.verbinden(Strom(rx)));
            let gelesen = tokio::spawn(async move {
                let (mut abbruch, mut antwort) = (0, 0);
                while let Some(s) = raus.weiter().await {
                    abbruch += u32::from(s.was == Was::Abbruch);
                    antwort += u32::from(s.was == Was::Antwort && s.ende);
                }
                (abbruch, antwort)
            });
            let voll = Bytes::from(vec![0; STUECK]);
            let mut hoechstens = 0;
            // Endlose Anfragen an vier Orten zugleich, einer davon fremd.
            for i in 0..2000u32 {
                let s = Stueck { was: Was::Frage, ort: ort(1 + (i % 5) as u8), nr: 1, ende: false, inhalt: voll.clone() };
                tx.send(s.schreiben()).await.unwrap();
                hoechstens = hoechstens.max(p.belegt.load(SeqCst));
            }
            assert!(hoechstens <= MAX_OFFEN + STUECK, "{hoechstens}");
            // Viele fertige Anfragen: Die meisten werden abgelehnt statt aufgehoben.
            for nr in 10..200 {
                tx.send(Stueck { was: Was::Frage, ort: ort(1), nr, ende: true, inhalt: voll.clone() }.schreiben()).await.unwrap();
            }
            // Antworten, nach denen niemand gefragt hat.
            tx.send(Stueck { was: Was::Antwort, ort: ort(1), nr: 7, ende: true, inhalt: voll }.schreiben()).await.unwrap();
            // Unsinn beendet den Strom.
            tx.send(Bytes::from(vec![99; 64])).await.unwrap();
            let (abbruch, antwort) = timeout(Duration::from_secs(20), gelesen).await.unwrap().unwrap();
            assert!((1..100).contains(&antwort) && abbruch > 0, "{abbruch} {antwort}");
            timeout(Duration::from_secs(5), async { while p.belegt.load(SeqCst) > 0 { tokio::time::sleep(Duration::from_millis(10)).await } }).await.expect("Speicher bleibt belegt");
        }
    }
}
