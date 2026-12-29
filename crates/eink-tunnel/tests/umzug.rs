//! Der Server bekommt einen neuen Namen: Wann wechselt ein Rahmen, und wer kann
//! ihn dazu bringen? Beide Namen liegen auf demselben Anschluss, wie bei Cloudflare.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eink_tunnel::anmeldung::{antworten, begruessen, Antwort};
use eink_tunnel::frame::{self, Gedaechtnis, Lage, Woher, Ziel};
use eink_tunnel::login::Identity;
use eink_tunnel::server::{Ausweis, AusweisFehler};
use futures_util::StreamExt;
use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request as Wunsch, Response as Zusage};

const ALT: &str = "eink.localhost";
const NEU: &str = "paper.localhost";

fn wer(n: u8) -> Identity {
    Identity::from_seed(&[n; 32])
}

/// Echt sind nur Schlüssel 1 (laufend) und 2 (Reserve).
fn ausweis(nummer: u32, adresse: &str, laufend: u8, reserve: u8) -> Ausweis {
    Ausweis { nummer, adresse: adresse.into(), laufend: wer(laufend).id(), reserve: wer(reserve).id() }
}

/// Was unter einem Namen antwortet: der gezeigte Ausweis, wer ihn unterschrieben
/// hat und der Schlüssel, den dieser Server wirklich besitzt. Ohne: 421.
#[derive(Clone)]
struct Da {
    ausweis: Ausweis,
    unterschrieben: u8,
    besitzt: u8,
}

fn echt(nummer: u32, name: &str) -> Da {
    Da { ausweis: ausweis(nummer, name, 1, 2), unterschrieben: 2, besitzt: 1 }
}

type Namen = Arc<Mutex<HashMap<&'static str, Da>>>;

struct Netz {
    port: u16,
    da: Namen,
    /// Jeder Versuch: unter welchem Namen, und ob sich der Rahmen zu erkennen gab.
    besucht: Arc<Mutex<Vec<(String, bool)>>>,
    trennen: watch::Sender<()>,
}

async fn netz(da: &[(&'static str, Da)]) -> Netz {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let n = Netz { port: l.local_addr().unwrap().port(), da: Arc::new(Mutex::new(da.iter().cloned().collect())), besucht: Default::default(), trennen: watch::channel(()).0 };
    let (da, besucht, trennen) = (n.da.clone(), n.besucht.clone(), n.trennen.clone());
    tokio::spawn(async move {
        loop {
            let (c, _) = l.accept().await.unwrap();
            tokio::spawn(bedienen(c, da.clone(), besucht.clone(), trennen.subscribe()));
        }
    });
    n
}

async fn bedienen(c: TcpStream, da: Namen, besucht: Arc<Mutex<Vec<(String, bool)>>>, mut trennen: watch::Receiver<()>) {
    let mut gefunden = None;
    #[allow(clippy::result_large_err)]
    let kopf = |q: &Wunsch, a: Zusage| {
        let host = q.headers()["host"].to_str().unwrap().split(':').next().unwrap().to_string();
        gefunden = da.lock().unwrap().get(host.as_str()).cloned().map(|d| (host.clone(), d));
        if gefunden.is_some() {
            return Ok(a);
        }
        besucht.lock().unwrap().push((host, false));
        let mut nein = ErrorResponse::new(None);
        *nein.status_mut() = hyper::StatusCode::MISDIRECTED_REQUEST;
        Err(nein)
    };
    let ws = tokio_tungstenite::accept_hdr_async(c, kopf).await;
    let (Ok(mut ws), Some((host, d))) = (ws, gefunden) else { return };
    let brief = d.ausweis.unterschreiben(&wer(d.unterschrieben)).unwrap();
    let w = begruessen(&mut ws, &host, &brief).await;
    besucht.lock().unwrap().push((host.clone(), w.is_ok()));
    let Ok(w) = w else { return };
    antworten(&mut ws, &wer(d.besitzt), &host, &w, &Antwort::Verbunden { kennung: host.split('.').next().unwrap().into() }).await.unwrap();
    // Lesen beantwortet auch die Lebenszeichen.
    tokio::select! {
        () = async { while let Some(Ok(_)) = ws.next().await {} } => {}
        _ = trennen.changed() => {}
    }
}

/// Merkt sich wie der echte Rahmen, was zu speichern ist.
#[derive(Default)]
struct Kopf {
    gemerkt: Mutex<Vec<Ausweis>>,
    will: Mutex<Option<watch::Sender<Option<Ziel>>>>,
}

impl Gedaechtnis for Kopf {
    fn merken(&self, von: &Ziel, ausweis: &Ausweis) -> bool {
        self.gemerkt.lock().unwrap().push(ausweis.clone());
        self.will.lock().unwrap().as_ref().unwrap().send_if_modified(|z| {
            let z = z.as_mut().unwrap();
            z.gemerkt = Some(ausweis.clone());
            if ausweis.adresse != von.server {
                z.ausweich = Some(std::mem::replace(&mut z.server, ausweis.adresse.clone()));
                z.umzug = None;
            }
            false
        });
        true
    }

    fn einrichten_bis(&self) -> Option<std::time::Instant> {
        None
    }
}

struct Rahmen {
    lage: watch::Receiver<Lage>,
    kopf: Arc<Kopf>,
    will: watch::Sender<Option<Ziel>>,
}

/// Mit A gekoppelt, neue Fassung: Er versucht zuerst M.
fn rahmen(port: u16, beat: Duration) -> Rahmen {
    let ziel = Ziel { server: ALT.into(), port, ausweich: None, umzug: Some(NEU.into()), beat, gemerkt: Some(ausweis(1, ALT, 1, 2)), vorgabe: Some(wer(2).id()), kick: 0 };
    starten(ziel)
}

fn starten(ziel: Ziel) -> Rahmen {
    let will = watch::Sender::new(Some(ziel));
    let (tx, lage) = watch::channel(Lage::Aus);
    let kopf = Arc::new(Kopf::default());
    *kopf.will.lock().unwrap() = Some(will.clone());
    let antwort = |_: Woher, _: Request<Incoming>| async { Response::new(http_body_util::Empty::<Bytes>::new()) };
    tokio::spawn(frame::laufen(will.subscribe(), tx, Arc::new(wer(7)), "2.0.0".into(), frame::tls_config, kopf.clone(), antwort));
    Rahmen { lage, kopf, will }
}

impl Rahmen {
    async fn verbunden(&mut self, name: &str) {
        let soll = Lage::Verbunden { kennung: name.split('.').next().unwrap().into() };
        timeout(Duration::from_secs(60), self.lage.wait_for(|l| *l == soll)).await.unwrap_or_else(|_| panic!("nicht unter {name}")).unwrap();
    }
}

const RUHIG: Duration = Duration::from_secs(55);

#[tokio::test]
async fn a_frame_moves_by_itself_and_remembers_the_way_back() {
    let n = netz(&[(ALT, echt(1, ALT)), (NEU, echt(2, NEU))]).await;
    let mut r = rahmen(n.port, RUHIG);
    r.verbunden(NEU).await;
    assert_eq!(*r.kopf.gemerkt.lock().unwrap(), [ausweis(2, NEU, 1, 2)]);
    let z = r.will.borrow().clone().unwrap();
    assert_eq!((z.server.as_str(), z.ausweich.as_deref(), z.umzug), (NEU, Some(ALT), None));
    assert_eq!(*n.besucht.lock().unwrap(), [(NEU.to_string(), true)], "die frühere Adresse braucht er nicht");
    // Ein Neustart des Servers führt nicht zurück zu A.
    n.trennen.send_replace(());
    r.lage.wait_for(|l| matches!(l, Lage::Wartet { .. })).await.unwrap();
    r.verbunden(NEU).await;
    assert!(n.besucht.lock().unwrap().iter().all(|(h, _)| h == NEU));
    // Fällt M aus, trägt A noch. Dort steht der frühere Ausweis desselben Servers, gemerkt bleibt der neue.
    n.da.lock().unwrap().remove(NEU);
    n.trennen.send_replace(());
    r.lage.wait_for(|l| matches!(l, Lage::Wartet { .. })).await.unwrap();
    r.verbunden(ALT).await;
    assert_eq!(r.kopf.gemerkt.lock().unwrap().len(), 1);
}

/// Wer den Namen M an sich bringt oder A übernimmt, bekommt den Rahmen nicht.
#[tokio::test]
async fn nobody_else_gets_the_frame_by_calling_himself_the_new_server() {
    let faelle = [
        // Kein Eingang für Rahmen, so antwortet ein Server vor dem Umzug.
        ("421", None),
        ("eigener Ausweis, eigene Schlüssel", Some(Da { ausweis: ausweis(9, NEU, 5, 6), unterschrieben: 6, besitzt: 5 })),
        ("nennt den echten Reserveschlüssel, unterschreibt selbst", Some(Da { ausweis: ausweis(9, NEU, 5, 2), unterschrieben: 5, besitzt: 5 })),
        ("echter Ausweis abgeschrieben", Some(Da { besitzt: 5, ..echt(2, NEU) })),
        ("echter Ausweis für A abgeschrieben", Some(Da { besitzt: 5, ..echt(1, ALT) })),
        ("echter Server, Ausweis für M vergessen", Some(echt(1, ALT))),
    ];
    for (wie, falsch) in faelle {
        let mut da = vec![(ALT, echt(1, ALT))];
        da.extend(falsch.map(|f| (NEU, f)));
        let n = netz(&da).await;
        let begin = std::time::Instant::now();
        let mut r = rahmen(n.port, RUHIG);
        let mut sah = r.lage.clone();
        let gesehen = tokio::spawn(async move {
            let mut alle = Vec::new();
            while sah.changed().await.is_ok() {
                let l = sah.borrow_and_update().clone();
                alle.push(l.clone());
                if matches!(l, Lage::Verbunden { .. }) { break; }
            }
            alle
        });
        r.verbunden(ALT).await;
        assert!(begin.elapsed() < Duration::from_secs(5), "{wie}: ohne Pause weiter mit A");
        assert!(r.kopf.gemerkt.lock().unwrap().is_empty(), "{wie}: nichts übernommen");
        assert_eq!(r.will.borrow().as_ref().unwrap().umzug.as_deref(), Some(NEU), "{wie}: später noch einmal");
        assert!(gesehen.await.unwrap().iter().all(|l| matches!(l, Lage::Waehlt | Lage::Verbunden { .. })), "{wie}: zu Hause steht keine Störung");
        assert_eq!(n.besucht.lock().unwrap()[0].0, NEU, "{wie}");
    }
}

/// A ist schon abgeschaltet und M gibt es noch nicht oder nur falsch: Er rät nicht, sondern wartet.
#[tokio::test]
async fn without_the_old_address_only_the_real_server_counts() {
    let falsch = Da { besitzt: 5, ..echt(2, NEU) };
    let n = netz(&[(NEU, falsch)]).await;
    let mut r = rahmen(n.port, RUHIG);
    r.lage.wait_for(|l| matches!(l, Lage::Wartet { .. })).await.unwrap();
    assert!(r.kopf.gemerkt.lock().unwrap().is_empty());
    // Ein Rahmen, der die ganze Zeit aus war, findet M in der nächsten Runde ohne A.
    n.da.lock().unwrap().insert(NEU, echt(2, NEU));
    r.verbunden(NEU).await;
}

#[tokio::test]
async fn a_connected_frame_looks_again_and_moves_later() {
    let n = netz(&[(ALT, echt(1, ALT))]).await;
    // 33 Lebenszeichen sind hier etwa eine Sekunde.
    let mut r = rahmen(n.port, Duration::from_millis(30));
    r.verbunden(ALT).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(n.besucht.lock().unwrap().iter().filter(|(h, _)| h == NEU).count() >= 2, "sieht nach");
    assert_eq!(n.besucht.lock().unwrap().iter().filter(|(h, _)| h == ALT).count(), 1, "und bleibt dabei verbunden");
    n.da.lock().unwrap().insert(NEU, echt(2, NEU));
    r.verbunden(NEU).await;
    // Beim Nachsehen gibt er sich nicht zu erkennen, erst beim Umsteigen.
    let neu: Vec<_> = n.besucht.lock().unwrap().iter().filter(|(h, ja)| h == NEU && *ja).cloned().collect();
    assert_eq!(neu.len(), 1);
}

/// Nach dem Umzug: M, mit A als Ausweg.
fn umgezogen(port: u16, beat: Duration) -> Rahmen {
    starten(Ziel { server: NEU.into(), port, ausweich: Some(ALT.into()), umzug: None, beat, gemerkt: Some(ausweis(2, NEU, 1, 2)), vorgabe: Some(wer(2).id()), kick: 0 })
}

/// War der Server beim Neustart ein paar Sekunden weg, landet der Rahmen beim Ausweg. Dort bleibt er nur kurz.
#[tokio::test]
async fn a_short_outage_does_not_leave_the_frame_on_the_old_address() {
    let n = netz(&[(ALT, echt(1, ALT))]).await;
    // Zwei Lebenszeichen sind hier 1 Sekunde, 33 mindestens 16.
    let mut r = umgezogen(n.port, Duration::from_millis(500));
    r.verbunden(ALT).await;
    n.da.lock().unwrap().insert(NEU, echt(2, NEU));
    let begin = std::time::Instant::now();
    r.verbunden(NEU).await;
    assert!(begin.elapsed() < Duration::from_secs(10), "{:?}", begin.elapsed());
}

/// Wer den Ausweis nur abgeschrieben hat, reißt den Rahmen nicht ständig von A weg.
#[tokio::test]
async fn a_copied_id_does_not_make_the_frame_jump_back_and_forth() {
    let n = netz(&[(ALT, echt(1, ALT)), (NEU, Da { besitzt: 5, ..echt(2, NEU) })]).await;
    let mut r = umgezogen(n.port, Duration::from_millis(500));
    r.verbunden(ALT).await;
    tokio::time::sleep(Duration::from_secs(14)).await;
    let besucht = n.besucht.lock().unwrap().clone();
    let zahl = |name: &str| besucht.iter().filter(|(h, ja)| h == name && *ja).count();
    assert_eq!((zahl(NEU), zahl(ALT)), (2, 2), "{besucht:?}");
    r.verbunden(ALT).await;
}

/// Beide weg: Nach jeder Pause kommt zuerst M, der Ausweg gleich danach.
#[tokio::test]
async fn while_everything_is_down_each_round_starts_with_the_new_address() {
    let n = netz(&[]).await;
    let _r = umgezogen(n.port, RUHIG);
    tokio::time::sleep(Duration::from_secs(14)).await;
    let namen: Vec<_> = n.besucht.lock().unwrap().iter().map(|(h, _)| h.clone()).collect();
    assert_eq!(namen[..4], [NEU, ALT, NEU, ALT]);
}

/// Nach dem Umzug hilft kein Herunterstufen: Ein abgelöster Schlüssel bleibt abgelöst.
#[tokio::test]
async fn an_old_id_with_a_replaced_key_is_refused_on_the_old_address() {
    let n = netz(&[(ALT, echt(1, ALT))]).await;
    let ziel = Ziel { server: ALT.into(), port: n.port, ausweich: None, umzug: None, beat: RUHIG, gemerkt: Some(ausweis(2, NEU, 3, 2)), vorgabe: None, kick: 0 };
    let mut r = starten(ziel);
    r.lage.wait_for(|l| *l == Lage::Falsch(AusweisFehler::Veraltet)).await.unwrap();
    // Der Server bemerkt den Abbruch erst einen Augenblick später.
    while n.besucht.lock().unwrap().is_empty() { tokio::time::sleep(Duration::from_millis(10)).await; }
    assert!(!n.besucht.lock().unwrap()[0].1, "der Rahmen gab sich nicht zu erkennen");
}
