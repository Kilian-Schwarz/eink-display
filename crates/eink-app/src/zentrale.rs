//! „Von unterwegs über die Zentrale“: Einstellung, Schlüssel und Zustand. Die
//! Verbindung selbst hält `eink_tunnel::frame`, sie läuft auf dem Faden der
//! Weboberfläche.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eink_core::ports::PortError;
use eink_core::store::{write_atomic, SECRET};
use eink_core::{ZentralePort, ZentraleState, ZentraleStatus};
use eink_tunnel::frame::{self, State, Target};
use eink_tunnel::login::{hex, random, unhex, Identity, Refusal};
use eink_web::Via;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::engine::lock;

pub const FILE: &str = "zentrale.json";

/// Inhalt der Datei. Fehlt sie, war die Verbindung nie an.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Saved {
    version: u32,
    an: bool,
    server: String,
    /// Keim des Schlüssels in Hex. Verlässt den Rahmen nie.
    #[serde(default)]
    schluessel: String,
}

impl Saved {
    fn seed(&self) -> Option<[u8; 32]> {
        unhex(&self.schluessel)
    }
}

pub struct Zentrale {
    path: PathBuf,
    beat: Duration,
    saved: Mutex<Saved>,
    want: watch::Sender<Option<Target>>,
    state: watch::Sender<State>,
    /// Entsteht beim ersten Einschalten; vorher läuft nichts.
    me: watch::Sender<Option<Arc<Identity>>>,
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
                log::warn!("{FILE} nicht lesbar: {e}");
            }
            return Saved::default();
        }
    };
    match serde_json::from_slice::<Saved>(&raw) {
        Ok(s) if s.version == 1 && (s.schluessel.is_empty() || s.seed().is_some()) => s,
        _ => {
            log::warn!("{FILE} ist beschädigt, die Verbindung bleibt aus");
            Saved::default()
        }
    }
}

impl Zentrale {
    pub fn new(data: &Path, beat: Duration) -> Arc<Self> {
        let path = data.join(FILE);
        let saved = load(&path);
        let me = saved.seed().map(|s| Arc::new(Identity::from_seed(&s)));
        let want = target(&saved, beat).filter(|_| me.is_some());
        Arc::new(Zentrale {
            path,
            beat,
            saved: Mutex::new(saved),
            want: watch::Sender::new(want),
            state: watch::Sender::new(State::Off),
            me: watch::Sender::new(me),
        })
    }

    /// Hält die Verbindung, solange sie gewollt ist. Schläft ohne Wecker, bis
    /// sie jemand zum ersten Mal einschaltet.
    pub async fn run(self: Arc<Self>, router: eink_web::Router) {
        let mut me = self.me.subscribe();
        let me = match me.wait_for(Option::is_some).await {
            Ok(me) => me.clone(),
            Err(_) => return,
        };
        let Some(me) = me else { return };
        let serve = move |away: frame::Away, request| {
            eink_web::answer_away(router.clone(), Via { host: away.host, sender: away.sender }, request)
        };
        let version = env!("CARGO_PKG_VERSION").to_string();
        frame::run(self.want.subscribe(), self.state.clone(), me, version, frame::tls_config, serve).await;
    }

    /// Das Netz ist wieder da: nicht auf den nächsten Versuch warten.
    pub fn kick(&self) {
        self.want.send_if_modified(|t| match t {
            Some(t) => {
                t.kick += 1;
                true
            }
            None => false,
        });
    }

    fn describe(&self, saved: &Saved) -> ZentraleStatus {
        let (zustand, text, adresse) = match (&*self.state.borrow(), saved.an) {
            (_, false) => (ZentraleState::Off, "", None),
            (State::Off | State::Connecting, true) => (ZentraleState::Connecting, "", None),
            (State::Connected { address }, true) => (ZentraleState::Connected, "", Some(address.clone())),
            (State::Waiting { why }, true) => (ZentraleState::Waiting, *why, None),
            (State::Refused(why), true) => (
                ZentraleState::Refused,
                match why {
                    Refusal::Unbekannt => "Die Zentrale kennt diesen Rahmen noch nicht. Ihr Betreiber muss die Kennung eintragen.",
                    Refusal::Gesperrt => "Der Betreiber der Zentrale hat diesen Rahmen gesperrt.",
                    Refusal::Protokoll => "Rahmen und Zentrale verstehen sich nicht. Eine Seite braucht ein Update.",
                },
                None,
            ),
        };
        ZentraleStatus {
            an: saved.an,
            server: saved.server.clone(),
            kennung: self.me.borrow().as_ref().map(|m| m.id()).unwrap_or_default(),
            zustand,
            text: text.into(),
            adresse,
        }
    }
}

fn target(saved: &Saved, beat: Duration) -> Option<Target> {
    Target::parse(&saved.server, beat).filter(|_| saved.an)
}

fn failed(e: io::Error) -> PortError {
    log::error!("{FILE} nicht gespeichert: {e}");
    PortError::new(500, "internal", "Das ließ sich nicht speichern. Es hat sich nichts geändert.")
}

impl ZentralePort for Zentrale {
    fn status(&self) -> Result<ZentraleStatus, PortError> {
        Ok(self.describe(&lock(&self.saved)))
    }

    fn set(&self, on: Option<bool>, server: Option<String>) -> Result<ZentraleStatus, PortError> {
        let mut saved = lock(&self.saved);
        let mut new = Saved { version: 1, ..saved.clone() };
        new.an = on.unwrap_or(new.an);
        if let Some(server) = server {
            new.server = match Target::parse(&server, self.beat) {
                Some(t) if t.port == 443 => t.host,
                Some(t) => format!("{}:{}", t.host, t.port),
                None if server.trim().is_empty() && !new.an => String::new(),
                None => {
                    return Err(PortError::new(400, "invalid", "Das ist keine Adresse einer Zentrale. Sie sieht aus wie geraete.rahmen.example."));
                }
            };
        }
        if new.an && new.server.is_empty() {
            return Err(PortError::new(400, "invalid", "Trage zuerst die Adresse der Zentrale ein."));
        }
        if new.an && new.schluessel.is_empty() {
            new.schluessel = hex(&random::<32>().map_err(failed)?);
        }
        let changed = new.an != saved.an || new.server != saved.server;
        if changed || new.schluessel != saved.schluessel {
            let text = serde_json::to_vec_pretty(&new).map_err(|e| failed(e.into()))?;
            write_atomic(&self.path, &text, SECRET).map_err(failed)?;
            *saved = new;
        }
        if changed {
            // Der alte Zustand gehört zum alten Ziel.
            self.state.send_replace(if saved.an { State::Connecting } else { State::Off });
            self.want.send_replace(target(&saved, self.beat));
        } else if on == Some(true) && !matches!(*self.state.borrow(), State::Connected { .. }) {
            // Sofort sichtbar, sonst zeigt die Oberfläche bis zur nächsten Nachfrage den alten Grund.
            self.state.send_replace(State::Connecting);
            self.kick();
        }
        if self.me.borrow().is_none() {
            if let Some(seed) = saved.seed() {
                self.me.send_replace(Some(Arc::new(Identity::from_seed(&seed))));
            }
        }
        Ok(self.describe(&saved))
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

    #[test]
    fn nothing_exists_until_it_is_switched_on() {
        let d = dir("aus");
        let z = open(&d);
        assert_eq!(z.status().unwrap(), ZentraleStatus::default());
        assert!(z.want.borrow().is_none() && z.me.borrow().is_none());
        // Nur die Adresse eintragen erzeugt noch keinen Schlüssel.
        z.set(None, Some(" https://Geraete.rahmen.example/ ".into())).unwrap();
        assert!(z.me.borrow().is_none());
        assert_eq!(z.set(None, None).unwrap().server, "geraete.rahmen.example");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_key_stays_the_same_and_private() {
        let d = dir("schluessel");
        let z = open(&d);
        assert_eq!(z.set(Some(true), None).unwrap_err().status, 400);
        assert_eq!(z.set(Some(true), Some("10.0.0.1".into())).unwrap_err().status, 400);
        assert!(!d.join(FILE).exists());
        let on = z.set(Some(true), Some("geraete.rahmen.example".into())).unwrap();
        assert!(on.an && on.kennung.len() == 64 && on.zustand == ZentraleState::Connecting);
        let file = d.join(FILE);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!std::fs::read_to_string(&file).unwrap().contains(&on.kennung));
        let off = z.set(Some(false), None).unwrap();
        assert_eq!((off.zustand, off.kennung == on.kennung), (ZentraleState::Off, true));
        assert!(z.want.borrow().is_none());
        // Nach einem Neustart derselbe Rahmen, und er bleibt aus.
        let z = open(&d);
        assert_eq!(z.status().unwrap(), off);
        assert_eq!(z.set(Some(true), None).unwrap().kennung, on.kennung);
        assert!(open(&d).want.borrow().is_some());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn trying_again_writes_nothing_and_keeps_a_good_connection() {
        let d = dir("nochmal");
        let z = open(&d);
        z.set(Some(true), Some("geraete.rahmen.example".into())).unwrap();
        std::fs::remove_file(d.join(FILE)).unwrap();
        let kicks = || z.want.borrow().as_ref().unwrap().kick;
        z.state.send_replace(State::Refused(Refusal::Gesperrt));
        assert_eq!(z.set(Some(true), None).unwrap().zustand, ZentraleState::Connecting);
        assert_eq!(kicks(), 1);
        z.state.send_replace(State::Connected { address: "k7q2m9.rahmen.example".into() });
        assert_eq!(z.set(Some(true), None).unwrap().adresse.as_deref(), Some("k7q2m9.rahmen.example"));
        assert_eq!(kicks(), 1);
        z.kick();
        assert_eq!(kicks(), 2);
        assert!(!d.join(FILE).exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_broken_file_means_off() {
        let d = dir("kaputt");
        std::fs::write(d.join(FILE), r#"{"version":1,"an":true,"server":"geraete.rahmen.example","schluessel":"kurz"}"#).unwrap();
        assert_eq!(open(&d).status().unwrap(), ZentraleStatus::default());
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
        let on = open(&d).set(Some(true), Some("geraete.rahmen.example".into())).unwrap();
        let secret = load(&d.join(FILE)).schluessel;
        let mut all = Vec::new();
        crate::backup::backup_stream(&d).unwrap().read_to_end(&mut all).unwrap();
        for text in [FILE, &secret, &on.kennung] {
            assert!(!all.windows(text.len()).any(|w| w == text.as_bytes()), "{text}");
        }
        assert!(String::from_utf8_lossy(&all).contains("Verbindung zur Zentrale"));
        std::fs::write(d.join("zuruecksetzen.json"), r#"{"keep_photos":true}"#).unwrap();
        assert!(eink_device::apply_pending_reset(&d).unwrap());
        assert!(!d.join(FILE).exists());
        let _ = std::fs::remove_dir_all(d);
    }
}
