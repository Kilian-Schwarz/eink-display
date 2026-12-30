//! „Von unterwegs nutzen“: Einstellung, Schlüssel und Zustand. Die Verbindung
//! selbst hält `eink_tunnel::frame`, sie läuft auf dem Faden der Weboberfläche.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eink_core::ports::PortError;
use eink_core::store::{write_atomic, SECRET};
use eink_core::{say, Say, ZentralePort, ZentraleState, ZentraleStatus};
use eink_tunnel::anmeldung::Nein;
use eink_tunnel::direkt::Anschluss;
use eink_tunnel::partner::{Partner, PFAD};
use hyper::{body::Incoming, Request};
use eink_tunnel::frame::{self, Gedaechtnis, Lage, Target, Woher, Ziel};
use eink_tunnel::login::{hex, random, unhex, Identity};
use eink_tunnel::server::{ist_vorausgewaehlt, Ausweis, AusweisFehler, Brief, SERVER, SERVER_FRUEHER, SERVER_RESERVE};
use eink_web::Via;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::engine::lock;

pub const FILE: &str = "zentrale.json";
/// Nach einem Umzug des Servers bleibt die alte Adresse so lange als Ausweg.
const ALTE_ADRESSE_S: u64 = 30 * 24 * 3600;

#[cfg(feature = "betrieb")]
const _: () = assert!(SERVER_RESERVE.is_some(), "SERVER_RESERVE in eink-tunnel/src/server.rs must be set for production.");

/// Inhalt der Datei. Fehlt sie, war die Verbindung nie an. Fassung 1 gehörte
/// zur alten Zentrale: Davon bleibt nur der Schlüssel.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Saved {
    version: u32,
    /// Eingetragen und gewollt. Während des Einrichtens steht hier noch nein.
    an: bool,
    /// Wie eingegeben, mit Port, wenn er nicht 443 ist. Leer: der ab Werk ausgewählte.
    server: String,
    /// Keim des Schlüssels in Hex. Verlässt den Rahmen nie.
    #[serde(default)]
    schluessel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ausweis: Option<Ausweis>,
    /// Bisherige Adresse und bis wann sie noch gilt, Sekunden seit 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alt: Option<(String, u64)>,
    /// Stand vor „Neu verbinden“, solange noch niemand den Link benutzt hat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vorher: Option<Box<Saved>>,
}

impl Saved {
    fn seed(&self) -> Option<[u8; 32]> {
        unhex(&self.schluessel)
    }

    /// Wohin zuerst gewählt wurde. Leer steht für den Server ab Werk; hat sich
    /// einer mit dem früheren Namen ausgewiesen, war es dieser.
    fn server(&self) -> &str {
        match &self.ausweis {
            _ if self.version == 2 && !self.server.is_empty() => &self.server,
            Some(a) if self.version == 2 && a.adresse == SERVER_FRUEHER => SERVER_FRUEHER,
            _ => SERVER,
        }
    }

    /// Für Menschen und für Links: Der vorausgewählte Server heißt überall gleich,
    /// auch wenn die Verbindung noch unter dem früheren Namen steht.
    fn gezeigt(&self) -> String {
        heutiger_name(self.server())
    }
}

pub struct Zentrale {
    path: PathBuf,
    beat: Duration,
    saved: Mutex<Saved>,
    /// Solange richtet jemand ein, dann verbindet sich auch ein Rahmen ohne Haushalt.
    bis: Mutex<Option<Instant>>,
    will: watch::Sender<Option<Ziel>>,
    lage: watch::Sender<Lage>,
    /// Entsteht beim ersten Einrichten; vorher läuft nichts.
    ich: watch::Sender<Option<Arc<Identity>>>,
}

fn heutiger_name(server: &str) -> String {
    eink_tunnel::server::namen(server).swap_remove(0)
}

/// Abstand der Lebenszeichen aus `EINK_ZENTRALE_TAKT`.
pub fn beat(text: &str) -> Duration {
    match text.trim().parse::<u64>() {
        Ok(s) => Duration::from_secs(s.clamp(20, 240)),
        Err(_) => eink_tunnel::BEAT,
    }
}

fn load(path: &Path) -> Saved {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                log::warn!("cannot read {FILE}: {e}");
            }
            return Saved::default();
        }
    };
    match serde_json::from_slice::<Saved>(&raw) {
        Ok(s) if matches!(s.version, 1 | 2) && (s.schluessel.is_empty() || s.seed().is_some()) => s,
        _ => {
            log::warn!("{FILE} is damaged, the connection stays off");
            Saved::default()
        }
    }
}

fn jetzt() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Zentrale {
    pub fn new(data: &Path, beat: Duration) -> Arc<Self> {
        let path = data.join(FILE);
        let saved = load(&path);
        let ich = saved.seed().map(|s| Arc::new(Identity::from_seed(&s)));
        let z = Zentrale {
            path,
            beat,
            saved: Mutex::new(saved),
            bis: Mutex::default(),
            will: watch::Sender::new(None),
            lage: watch::Sender::new(Lage::Aus),
            ich: watch::Sender::new(ich),
        };
        let ziel = z.ziel(&lock(&z.saved));
        z.will.send_replace(ziel);
        Arc::new(z)
    }

    /// Hält die Verbindung, solange sie gewollt ist. Schläft ohne Wecker, bis
    /// jemand den Rahmen zum ersten Mal einrichtet.
    pub async fn run(self: Arc<Self>, router: eink_web::Router, partner: Arc<Partner>) {
        let mut ich = self.ich.subscribe();
        if ich.wait_for(Option::is_some).await.is_err() {
            return;
        }
        let serve = move |w: Woher, request: Request<Incoming>| {
            // Auf der Leitung spricht nur der Server; im Vorraum gibt es das nicht.
            let fuer_partner = !w.vorraum && request.method() == hyper::Method::POST && request.uri().path() == PFAD;
            let (router, partner) = (router.clone(), partner.clone());
            async move {
                if fuer_partner {
                    return hyper::Response::new(eink_web::Body::new(partner.verbinden(request.into_body())));
                }
                eink_web::answer_away(router, Via { host: w.server, vorraum: w.vorraum }, request).await
            }
        };
        let version = eink_core::VERSION.to_string();
        let mut lage = self.lage.subscribe();
        let eintragen = async {
            let mut war = false;
            loop {
                let drin = matches!(*lage.borrow_and_update(), Lage::Verbunden { .. });
                if drin {
                    self.eingetragen();
                } else if war && self.will.borrow().is_some() {
                    crate::logbook::count("line_lost");
                }
                war = drin;
                if lage.changed().await.is_err() {
                    return;
                }
            }
        };
        let halten = async {
            // Mit einem neuen Schlüssel beginnt auch die Verbindung von vorn.
            loop {
                let Some(jetzt) = ich.borrow_and_update().clone() else { return };
                let laufen = frame::laufen(self.will.subscribe(), self.lage.clone(), jetzt, version.clone(), frame::tls_config, self.clone(), serve.clone());
                tokio::select! {
                    () = laufen => return,
                    r = ich.changed() => if r.is_err() { return },
                }
            }
        };
        tokio::join!(halten, eintragen, self.aufraeumen());
    }

    /// Das Netz ist wieder da: nicht auf den nächsten Versuch warten.
    pub fn kick(&self) {
        self.will.send_if_modified(|t| match t {
            Some(t) => {
                t.kick += 1;
                true
            }
            None => false,
        });
    }

    fn richtet_ein(&self) -> bool {
        lock(&self.bis).is_some_and(|b| b > Instant::now())
    }

    fn ziel(&self, saved: &Saved) -> Option<Ziel> {
        if !(saved.version == 2 && saved.seed().is_some() && (saved.an || self.richtet_ein())) {
            return None;
        }
        let t = Target::parse(saved.server(), self.beat)?;
        Some(Ziel {
            vorgabe: SERVER_RESERVE.filter(|_| ist_vorausgewaehlt(&t.host)).map(Into::into),
            umzug: (t.host == SERVER_FRUEHER).then(|| SERVER.into()),
            server: t.host,
            port: t.port,
            ausweich: saved.alt.as_ref().filter(|(_, bis)| *bis > jetzt()).map(|(a, _)| a.clone()),
            beat: self.beat,
            gemerkt: saved.ausweis.clone(),
            kick: self.will.borrow().as_ref().map_or(0, |w| w.kick) + 1,
        })
    }

    fn write(&self, saved: &mut Saved, new: Saved) -> Result<(), PortError> {
        if *saved != new {
            let text = serde_json::to_vec_pretty(&new).map_err(|e| failed(e.into()))?;
            write_atomic(&self.path, &text, SECRET).map_err(failed)?;
            *saved = new;
        }
        Ok(())
    }

    /// Der Server führt den Rahmen in einem Haushalt: ab jetzt auch nach einem Neustart.
    fn eingetragen(&self) {
        let mut saved = lock(&self.saved);
        // Inzwischen ausgeschaltet: Dann bleibt es aus.
        if saved.an || self.will.borrow().is_none() {
            return;
        }
        let new = Saved { an: true, ..saved.clone() };
        if self.write(&mut saved, new).is_ok() {
            *lock(&self.bis) = None;
        }
    }

    /// Bricht „Neu verbinden“ ab: Der alte Schlüssel gilt wieder.
    fn zurueck(&self, saved: &mut Saved) -> bool {
        let Some(alt) = saved.vorher.clone() else { return false };
        if self.write(saved, *alt).is_err() {
            return false;
        }
        *lock(&self.bis) = None;
        self.wechseln(saved);
        true
    }

    /// Wählt mit dem Schlüssel aus `saved` neu an.
    fn wechseln(&self, saved: &Saved) {
        self.lage.send_replace(Lage::Aus);
        let ziel = self.ziel(saved);
        self.will.send_replace(ziel);
        self.ich.send_replace(saved.seed().map(|s| Arc::new(Identity::from_seed(&s))));
    }

    /// Nimmt ein „Neu verbinden“ zurück, das niemand zu Ende gebracht hat.
    async fn aufraeumen(&self) {
        let mut ich = self.ich.subscribe();
        loop {
            let offen = {
                let mut saved = lock(&self.saved);
                saved.vorher.is_some() && (self.richtet_ein() || !self.zurueck(&mut saved))
            };
            if offen {
                tokio::time::sleep(Duration::from_secs(5)).await;
            } else if ich.changed().await.is_err() {
                return;
            }
        }
    }

    fn describe(&self, saved: &Saved) -> ZentraleStatus {
        let an = saved.an && saved.version == 2 || self.richtet_ein();
        use ZentraleState as Z;
        let (zustand, text) = match &*self.lage.borrow() {
            _ if !an => (Z::Off, Say::default()),
            Lage::Aus | Lage::Waehlt => (Z::Connecting, Say::default()),
            Lage::Vorraum => (Z::Vorraum, Say::default()),
            Lage::Verbunden { .. } => (Z::Connected, Say::default()),
            Lage::Wartet { warum } => (Z::Waiting, warum.clone()),
            Lage::Abgelehnt(Nein::Gesperrt) => (Z::Refused, say!(de: "Dieser Rahmen ist auf dem Server gesperrt. Zu Hause ändert sich nichts.", en: "This frame is blocked on the server. Nothing changes at home.")),
            Lage::Abgelehnt(Nein::ZuAlt) => (Z::Refused, say!(de: "Der Rahmen braucht zuerst ein Update. Danach verbindet er sich von selbst.", en: "The frame needs an update first. Then it connects by itself.")),
            Lage::Abgelehnt(Nein::Voll) => (Z::Waiting, say!(de: "Auf dem Server ist gerade kein Platz frei.", en: "The server has no free space right now.")),
            Lage::Abgelehnt(Nein::Pause) => (Z::Waiting, say!(de: "Der Server macht gerade Pause.", en: "The server is taking a break.")),
            Lage::Falsch(AusweisFehler::Unlesbar | AusweisFehler::Fremd | AusweisFehler::Veraltet) => {
                (Z::Falsch, say!(de: "Der Server hat sich nicht ausgewiesen. Es wurde nichts übertragen.", en: "The server didn’t prove its identity. Nothing was sent."))
            }
            Lage::Unbekannt => (Z::Unbekannt, say!(de: "Der Server kennt diesen Rahmen nicht mehr. Richte ihn neu ein.", en: "The server no longer knows this frame. Set it up again.")),
        };
        ZentraleStatus {
            an,
            server: saved.gezeigt(),
            vorgabe: SERVER.into(),
            umstieg: saved.version == 1 && saved.an,
            zustand,
            text,
            merkmal: saved.ausweis.as_ref().map(|a| a.reserve.chars().take(16).collect()),
        }
    }
}

impl Gedaechtnis for Zentrale {
    fn merken(&self, von: &Ziel, ausweis: &Ausweis) -> bool {
        let mut saved = lock(&self.saved);
        let gilt = |z: &Ziel| (&z.server, z.port, &z.gemerkt) == (&von.server, von.port, &von.gemerkt);
        if !self.will.borrow().as_ref().is_some_and(gilt) {
            return false;
        }
        let mut new = Saved { ausweis: Some(ausweis.clone()), ..saved.clone() };
        if ausweis.adresse != von.server {
            new.server = mit_port(&ausweis.adresse, von.port);
            new.alt = Some((von.server.clone(), jetzt() + ALTE_ADRESSE_S));
        }
        if self.write(&mut saved, new).is_err() {
            return false;
        }
        // Gilt ab dem nächsten Anwählen, diese Verbindung bleibt.
        self.will.send_if_modified(|z| {
            if let Some(z) = z {
                z.gemerkt = Some(ausweis.clone());
                if ausweis.adresse != z.server {
                    z.ausweich = Some(std::mem::replace(&mut z.server, ausweis.adresse.clone()));
                    z.umzug = None;
                }
            }
            false
        });
        true
    }

    fn einrichten_bis(&self) -> Option<Instant> {
        lock(&self.bis).filter(|b| *b > Instant::now())
    }
}

fn mit_port(host: &str, port: u16) -> String {
    if port == 443 { host.into() } else { format!("{host}:{port}") }
}

fn failed(e: io::Error) -> PortError {
    log::error!("{FILE} not saved: {e}");
    PortError::new(500, "internal", say!(de: "Das ließ sich nicht speichern. Es hat sich nichts geändert.", en: "That couldn’t be saved. Nothing has changed."))
}

impl ZentralePort for Zentrale {
    fn status(&self) -> Result<ZentraleStatus, PortError> {
        Ok(self.describe(&lock(&self.saved)))
    }

    fn schluessel(&self) -> Option<String> {
        self.ich.borrow().as_ref().map(|i| i.id())
    }

    fn hardware(&self) -> Option<String> {
        eink_device::identity::serial().map(|s| eink_tunnel::stand::hardware(&s))
    }

    fn set(&self, on: Option<bool>, server: Option<String>) -> Result<ZentraleStatus, PortError> {
        let mut saved = lock(&self.saved);
        let mut new = saved.clone();
        if let Some(server) = server {
            let name = match Target::parse(&server, self.beat) {
                Some(t) => heutiger_name(&mit_port(&t.host, t.port)),
                None if server.trim().is_empty() => SERVER.into(),
                None => return Err(PortError::new(400, "invalid", say!(de: "Das ist keine Serveradresse. Sie sieht aus wie eink.meine-seite.example.", en: "That isn’t a server address. It looks like eink.my-site.example."))),
            };
            if name != saved.gezeigt() {
                if saved.an && saved.version == 2 || self.richtet_ein() {
                    return Err(PortError::new(409, "first_off", say!(de: "Trenne den Rahmen zuerst vom jetzigen Server.", en: "Disconnect the frame from the current server first.")));
                }
                new = Saved { version: 2, an: false, server: name, ausweis: None, alt: None, ..new };
            }
        }
        if let Some(on) = on {
            if on && (new.version != 2 || new.schluessel.is_empty()) {
                return Err(PortError::new(409, "setup_first", say!(de: "Richte den Rahmen zuerst ein.", en: "Set up the frame first.")));
            }
            // Ausschalten beendet auch ein „Neu verbinden“, sonst käme mit dem alten Schlüssel die Verbindung zurück.
            let alt = if on { None } else { new.vorher.take() };
            new = Saved { version: 2, an: on, ..alt.map_or(new, |v| *v) };
        }
        let zurueck = new.schluessel != saved.schluessel;
        let changed = new.an != saved.an || new.server != saved.server;
        self.write(&mut saved, new)?;
        if on == Some(false) {
            *lock(&self.bis) = None;
        }
        if zurueck {
            self.wechseln(&saved);
        } else if changed || on == Some(false) {
            self.lage.send_replace(if saved.an { Lage::Waehlt } else { Lage::Aus });
            let ziel = self.ziel(&saved);
            self.will.send_replace(ziel);
        } else if on == Some(true) && !matches!(*self.lage.borrow(), Lage::Verbunden { .. }) {
            // Sofort sichtbar, sonst zeigt die Oberfläche bis zur nächsten Nachfrage den alten Grund.
            self.lage.send_replace(Lage::Waehlt);
            self.kick();
        }
        Ok(self.describe(&saved))
    }

    fn neuer_schluessel(&self) -> Result<(), PortError> {
        let mut saved = lock(&self.saved);
        if saved.vorher.is_some() || saved.schluessel.is_empty() {
            return Ok(());
        }
        let schluessel = hex(&random::<32>().map_err(failed)?);
        let new = Saved { version: 2, an: false, schluessel, vorher: Some(Box::new(saved.clone())), ..saved.clone() };
        self.write(&mut saved, new)?;
        // Vor dem Wechsel, sonst räumt `aufraeumen` ihn gleich wieder weg.
        *lock(&self.bis) = Some(Instant::now() + Duration::from_secs(60));
        self.wechseln(&saved);
        Ok(())
    }

    fn neuer_schluessel_gilt(&self) -> Result<(), PortError> {
        let mut saved = lock(&self.saved);
        let new = Saved { vorher: None, ..saved.clone() };
        self.write(&mut saved, new)
    }

    fn einrichten(&self, sekunden: u32) -> Result<ZentraleStatus, PortError> {
        let mut saved = lock(&self.saved);
        let mut new = saved.clone();
        if new.version != 2 {
            // Von der alten Zentrale bleibt nur der Schlüssel.
            new = Saved { version: 2, schluessel: new.schluessel, ..Saved::default() };
        }
        if new.schluessel.is_empty() {
            new.schluessel = hex(&random::<32>().map_err(failed)?);
        }
        self.write(&mut saved, new)?;
        *lock(&self.bis) = Some(Instant::now() + Duration::from_secs(sekunden.into()));
        let laeuft = self.will.borrow().is_some() && matches!(*self.lage.borrow(), Lage::Waehlt | Lage::Vorraum | Lage::Verbunden { .. });
        if !laeuft {
            self.lage.send_replace(Lage::Waehlt);
            let ziel = self.ziel(&saved);
            self.will.send_replace(ziel);
        }
        if self.ich.borrow().is_none() {
            if let Some(seed) = saved.seed() {
                self.ich.send_replace(Some(Arc::new(Identity::from_seed(&seed))));
            }
        }
        Ok(self.describe(&saved))
    }

    fn ausweis(&self, brief: &str) -> Result<(), PortError> {
        let falsch = || PortError::new(400, "falscher_ausweis", say!(de: "Dieser Ausweis gehört nicht zum gemerkten Server.", en: "This certificate doesn’t belong to the saved server."));
        let von = self.will.borrow().clone().ok_or_else(falsch)?;
        // Ohne gemerkten Ausweis wäre jeder recht, das entscheidet nur das Verbinden.
        let gemerkt = von.gemerkt.as_ref().ok_or_else(falsch)?;
        let brief: Brief = serde_json::from_str(brief).map_err(|_| falsch())?;
        let neu = Ausweis::pruefen(&brief, Some(gemerkt), None).map_err(|_| falsch())?;
        if self.merken(&von, &neu) { Ok(()) } else { Err(PortError::new(500, "internal", say!(de: "Das ließ sich nicht speichern.", en: "That couldn’t be saved."))) }
    }

    fn anschluss(&self, host: &str, kennwort: &str) -> Result<(), PortError> {
        let port = self.will.borrow().as_ref().map(|z| z.port).ok_or_else(PortError::unavailable)?;
        let (host, a) = (host.to_string(), Anschluss { kennwort: kennwort.into() });
        let laeufer = tokio::runtime::Handle::try_current().map_err(|_| PortError::unavailable())?;
        laeufer.spawn(async move {
            match frame::anschluss_zeigen(&host, port, &a, &frame::tls_config).await {
                Ok(()) => log::info!("Server: kennt jetzt auch den IPv6-Anschluss"),
                Err(e) => log::debug!("Server: über IPv6 nicht erreicht: {e}"),
            }
        });
        Ok(())
    }

    fn einrichten_ende(&self) {
        let mut saved = lock(&self.saved);
        *lock(&self.bis) = None;
        if self.zurueck(&mut saved) {
            return;
        }
        if !saved.an {
            self.lage.send_replace(Lage::Aus);
            self.will.send_replace(None);
        } else if *self.lage.borrow() == Lage::Vorraum {
            self.kick();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("eink-zentrale-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn open(d: &Path) -> Arc<Zentrale> {
        Zentrale::new(d, beat(""))
    }

    fn ausweis(nummer: u32, adresse: &str) -> Ausweis {
        Ausweis { nummer, adresse: adresse.into(), laufend: "1".repeat(64), reserve: "2".repeat(64) }
    }

    /// Als hätte der Server den Rahmen in einen Haushalt aufgenommen.
    fn eingerichtet(d: &Path) -> Arc<Zentrale> {
        let z = open(d);
        z.einrichten(900).unwrap();
        z.eingetragen();
        z
    }

    #[test]
    fn nothing_exists_until_someone_sets_it_up() {
        let d = dir("aus");
        let z = open(&d);
        let s = z.status().unwrap();
        assert_eq!((s.an, s.server.as_str(), s.zustand, s.umstieg), (false, SERVER, ZentraleState::Off, false));
        assert!(z.will.borrow().is_none() && z.schluessel().is_none() && !d.join(FILE).exists());
        assert_eq!(z.set(Some(true), None).unwrap_err().code, "setup_first");
        assert!(z.schluessel().is_none() && !d.join(FILE).exists());
        // Einrichten verbindet, überlebt aber keinen Neustart, solange niemand den Link benutzt.
        assert!(z.einrichten(900).unwrap().an);
        assert!(z.will.borrow().is_some());
        assert!(open(&d).will.borrow().is_none());
        z.einrichten_ende();
        assert!(z.will.borrow().is_none() && !z.status().unwrap().an);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn starting_over_gets_a_new_key_only_when_someone_connects() {
        let d = dir("neuer-schluessel");
        let z = eingerichtet(&d);
        let alt = z.schluessel().unwrap();
        let neu = || {
            z.neuer_schluessel().unwrap();
            z.einrichten(900).unwrap();
            z.schluessel().unwrap()
        };
        let erster = neu();
        assert_ne!(erster, alt);
        assert_eq!(neu(), erster, "ein zweiter Link im selben Anlauf");
        z.einrichten_ende();
        assert_eq!(z.schluessel().unwrap(), alt, "abgebrochen: der bisherige Zugang bleibt");
        assert!(z.will.borrow().is_some() && z.status().unwrap().an);
        // Ausschalten mitten im Anlauf bleibt aus.
        neu();
        assert!(!z.set(Some(false), None).unwrap().an);
        assert!(!z.zurueck(&mut lock(&z.saved)) && z.will.borrow().is_none());
        assert_eq!(z.schluessel().unwrap(), alt);
        z.set(Some(true), None).unwrap();
        let zweiter = neu();
        // Strom weg, bevor jemand den Link benutzt.
        let w = open(&d);
        assert!(w.zurueck(&mut lock(&w.saved)));
        assert_eq!(w.schluessel().unwrap(), alt);
        w.neuer_schluessel().unwrap();
        w.einrichten(900).unwrap();
        w.neuer_schluessel_gilt().unwrap();
        w.eingetragen();
        w.einrichten_ende();
        let fertig = w.schluessel().unwrap();
        assert!(fertig != alt && fertig != zweiter);
        let w = open(&d);
        assert_eq!(w.schluessel().unwrap(), fertig);
        assert!(!std::fs::read_to_string(d.join(FILE)).unwrap().contains("vorher"), "der alte Schlüssel ist weg");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_key_stays_the_same_and_private() {
        let d = dir("schluessel");
        let z = eingerichtet(&d);
        let id = z.schluessel().unwrap();
        let file = d.join(FILE);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!std::fs::read_to_string(&file).unwrap().contains(&id));
        assert!(open(&d).will.borrow().is_some(), "nach einem Neustart wieder verbunden");
        assert_eq!(z.set(Some(false), None).unwrap().zustand, ZentraleState::Off);
        let z = open(&d);
        assert!(z.will.borrow().is_none());
        assert!(z.set(Some(true), None).unwrap().an);
        assert_eq!(z.schluessel().unwrap(), id);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_frame_from_the_old_zentrale_keeps_its_key_and_waits() {
        let d = dir("umstieg");
        let alt = format!(r#"{{"version":1,"an":true,"server":"geraete.rahmen.example","schluessel":"{}"}}"#, "07".repeat(32));
        std::fs::write(d.join(FILE), &alt).unwrap();
        let z = open(&d);
        let s = z.status().unwrap();
        assert_eq!((s.umstieg, s.an, s.server.as_str()), (true, false, SERVER));
        assert!(z.will.borrow().is_none());
        // Bis jemand einrichtet, bleibt die alte Datei für den Rückweg.
        assert_eq!(std::fs::read_to_string(d.join(FILE)).unwrap(), alt);
        let s = z.einrichten(900).unwrap();
        assert!(!s.umstieg && s.an);
        assert_eq!(z.schluessel().unwrap(), Identity::from_seed(&[7; 32]).id());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn another_server_only_while_it_is_off() {
        let d = dir("eigener");
        let z = open(&d);
        assert_eq!(z.set(None, Some("10.0.0.1".into())).unwrap_err().status, 400);
        let s = z.set(None, Some(" https://Eink.Portal.example/ ".into())).unwrap();
        assert_eq!((s.server.as_str(), s.an), ("eink.portal.example", false));
        assert!(z.schluessel().is_none());
        z.einrichten(900).unwrap();
        let ziel = z.will.borrow().clone().unwrap();
        assert!(ziel.vorgabe.is_none() && z.merken(&ziel, &ausweis(1, "eink.portal.example")));
        z.eingetragen();
        assert_eq!(z.status().unwrap().merkmal.unwrap(), "2".repeat(16));
        assert_eq!(z.set(None, Some("anders.example".into())).unwrap_err().code, "first_off");
        z.set(Some(false), None).unwrap();
        // Leer heißt zurück zum vorausgewählten; der alte Ausweis ist vergessen.
        let s = z.set(None, Some(String::new())).unwrap();
        assert_eq!((s.server.as_str(), s.merkmal), (SERVER, None));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_move_is_kept_without_cutting_the_line() {
        let d = dir("umzug");
        let z = open(&d);
        z.set(None, Some("eink.portal.example".into())).unwrap();
        z.einrichten(900).unwrap();
        let mut will = z.will.subscribe();
        will.mark_unchanged();
        let ziel = z.will.borrow().clone().unwrap();
        assert!(z.merken(&ziel, &ausweis(2, "neu.portal.example")));
        assert!(!will.has_changed().unwrap());
        assert!(!z.merken(&ziel, &ausweis(3, "x.example")), "gehört zu einem alten Ziel");
        z.eingetragen();
        for z in [z, open(&d)] {
            let w = z.will.borrow().clone().unwrap();
            assert_eq!((w.server.as_str(), w.ausweich.as_deref(), w.gemerkt.unwrap().nummer), ("neu.portal.example", Some("eink.portal.example"), 2));
        }
        let _ = std::fs::remove_dir_all(d);
    }

    /// So liegen die Dateien der Rahmen, die mit dem früheren Namen gekoppelt sind:
    /// ohne Angabe (ab Werk) oder von Hand eingetragen.
    #[test]
    fn a_frame_paired_under_the_old_name_moves_without_pairing_again() {
        for server in ["", SERVER_FRUEHER] {
            let d = dir(if server.is_empty() { "wechsel" } else { "wechsel-hand" });
            let karte = |nummer, adresse: &str| Ausweis { reserve: SERVER_RESERVE.unwrap().into(), ..ausweis(nummer, adresse) };
            let datei = serde_json::json!({ "version": 2, "an": true, "server": server, "schluessel": "07".repeat(32), "ausweis": karte(1, SERVER_FRUEHER) });
            std::fs::write(d.join(FILE), datei.to_string()).unwrap();
            let z = open(&d);
            let ziel = z.will.borrow().clone().unwrap();
            assert_eq!((ziel.server.as_str(), ziel.umzug.as_deref(), ziel.ausweich.as_deref()), (SERVER_FRUEHER, Some(SERVER), None));
            assert_eq!(ziel.vorgabe.as_deref(), SERVER_RESERVE);
            // Menschen lesen überall den jetzigen Namen, und ihn einzutragen ist keine Änderung.
            assert_eq!(z.status().unwrap().server, SERVER);
            for gleich in [SERVER, SERVER_FRUEHER, ""] {
                let s = z.set(None, Some(gleich.into())).unwrap();
                assert!(s.an && s.server == SERVER, "{gleich}");
            }
            assert_eq!(z.will.borrow().as_ref(), Some(&ziel));
            // Der Server hat sich unter dem neuen Namen ausgewiesen.
            assert!(z.merken(&ziel, &karte(2, SERVER)));
            for z in [z, open(&d)] {
                let w = z.will.borrow().clone().unwrap();
                assert_eq!((w.server.as_str(), w.umzug, w.ausweich.as_deref(), w.gemerkt.unwrap().nummer), (SERVER, None, Some(SERVER_FRUEHER), 2));
                assert_eq!((z.schluessel().unwrap(), z.status().unwrap().server), (Identity::from_seed(&[7; 32]).id(), SERVER.into()));
            }
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_new_frame_starts_under_the_new_name() {
        let d = dir("neu");
        let z = open(&d);
        assert_eq!(z.set(None, Some(SERVER_FRUEHER.into())).unwrap().server, SERVER);
        z.einrichten(900).unwrap();
        let w = z.will.borrow().clone().unwrap();
        assert_eq!((w.server.as_str(), w.umzug, w.ausweich, w.vorgabe.as_deref()), (SERVER, None, None, SERVER_RESERVE));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn trying_again_writes_nothing_and_keeps_a_good_connection() {
        let d = dir("nochmal");
        let z = eingerichtet(&d);
        std::fs::remove_file(d.join(FILE)).unwrap();
        let kicks = || z.will.borrow().as_ref().unwrap().kick;
        let vorher = kicks();
        z.lage.send_replace(Lage::Abgelehnt(Nein::Gesperrt));
        assert_eq!(z.set(Some(true), None).unwrap().zustand, ZentraleState::Connecting);
        assert_eq!(kicks(), vorher + 1);
        z.lage.send_replace(Lage::Verbunden { kennung: "k7q2m9ac".into() });
        assert_eq!(z.set(Some(true), None).unwrap().zustand, ZentraleState::Connected);
        assert_eq!(kicks(), vorher + 1);
        z.kick();
        assert_eq!(kicks(), vorher + 2);
        assert!(!d.join(FILE).exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_broken_file_means_off() {
        let d = dir("kaputt");
        std::fs::write(d.join(FILE), r#"{"version":2,"an":true,"server":"eink.portal.example","schluessel":"kurz"}"#).unwrap();
        assert!(!open(&d).status().unwrap().an);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn beat_has_limits() {
        for (text, s) in [("", 55), ("abc", 55), ("5", 20), ("60", 60), ("9999", 240)] {
            assert_eq!(beat(text).as_secs(), s, "{text}");
        }
    }

    #[test]
    fn neither_backup_nor_reset_keeps_it() {
        use std::io::Read;
        let d = dir("weg");
        let id = eingerichtet(&d).schluessel().unwrap();
        let secret = load(&d.join(FILE)).schluessel;
        std::fs::write(d.join("unterwegs.json"), r#"{"version":1,"person":"geheime-person"}"#).unwrap();
        let mut all = Vec::new();
        crate::backup::backup_stream(&d).unwrap().read_to_end(&mut all).unwrap();
        for text in [FILE, "unterwegs.json", "geheime-person", &secret, &id] {
            assert!(!all.windows(text.len()).any(|w| w == text.as_bytes()), "{text}");
        }
        std::fs::write(d.join("zuruecksetzen.json"), r#"{"keep_photos":true}"#).unwrap();
        assert!(eink_device::apply_pending_reset(&d).unwrap());
        assert!(!d.join(FILE).exists() && !d.join("unterwegs.json").exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_new_identity_card_needs_the_reserve_key_we_know() {
        let d = dir("ausweis");
        let z = eingerichtet(&d);
        let (reserve, fremd) = (Identity::from_seed(&[2; 32]), Identity::from_seed(&[3; 32]));
        let karte = |nummer, adresse: &str, r: &Identity| Ausweis { reserve: r.id(), ..ausweis(nummer, adresse) };
        let brief = |a: &Ausweis, r: &Identity| serde_json::to_string(&a.unterschreiben(r).unwrap()).unwrap();
        // Noch nichts gemerkt: Über diesen Weg kommt auch nichts dazu.
        let neu = karte(2, "neu.example", &reserve);
        assert_eq!(z.ausweis(&brief(&neu, &reserve)).unwrap_err().code, "falscher_ausweis");
        let von = z.will.borrow().clone().unwrap();
        assert!(z.merken(&von, &karte(1, SERVER, &reserve)));
        for schlecht in [brief(&karte(3, "x.example", &fremd), &fremd), brief(&neu, &fremd), "{}".into()] {
            assert_eq!(z.ausweis(&schlecht).unwrap_err().code, "falscher_ausweis");
        }
        assert_eq!(z.status().unwrap().server, SERVER);
        z.ausweis(&brief(&neu, &reserve)).unwrap();
        assert_eq!(open(&d).status().unwrap().server, "neu.example");
        let _ = std::fs::remove_dir_all(d);
    }
}
