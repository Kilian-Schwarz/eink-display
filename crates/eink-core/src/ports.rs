//! Was die Weboberfläche braucht, ohne `eink-device`, Netzabrufe oder den
//! Renderer zu kennen. Alle Methoden dürfen blockieren; die Weboberfläche
//! ruft sie abseits ihres Fadens auf (Ausnahme: [`DevicePort::hotspot_active`]).

use std::io::Read;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::design::Props;
use crate::pickups::Pickup;
use crate::frame::{FrameHash, PanelMode, Rect};
use crate::record::PanelFound;
use crate::settings::UpdateChannel;
use crate::text::{say, Say};
use crate::net::{ConnectError, Credentials, NetMode, NetStatus, Wifi};

/// Fehler eines Anschlusses; `message` ist für Laien, `status` der
/// passende HTTP-Status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortError {
    pub status: u16,
    pub code: &'static str,
    pub message: Say,
}

impl PortError {
    pub fn new(status: u16, code: &'static str, message: impl Into<Say>) -> Self {
        PortError { status, code, message: message.into() }
    }

    pub fn unavailable() -> Self {
        Self::new(503, "unavailable", say!(de: "Das kann der Rahmen gerade nicht.", en: "The frame can’t do that right now."))
    }
}

/// For the log, which is English.
impl std::fmt::Display for PortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message.en)
    }
}

impl std::error::Error for PortError {}

/// Stand der Einrichtung über den Hotspot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupProgress {
    /// `hotspot`, `connecting` oder `online`.
    pub state: &'static str,
    pub networks: Vec<Wifi>,
    pub problem: Option<ConnectError>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    pub available: Option<String>,
    /// Nicht signiert: nur als Text zeigen.
    pub notes: Say,
    /// `idle`, `downloading`, `verifying`, `installing`, `restarting`, `failed`.
    pub state: String,
    /// Warum es zuletzt nicht ging.
    pub error: Option<Say>,
    /// Ob diese Fassung überhaupt Updates prüfen kann (Schlüssel eingebaut).
    pub enabled: bool,
    /// Name of the update service, for people. Empty: there is none.
    pub service: String,
    pub auto: bool,
    pub channel: UpdateChannel,
    pub last_check: Option<jiff::Timestamp>,
    /// Nacht, in der `available` von selbst eingespielt wird.
    pub next_try: Option<jiff::Timestamp>,
    /// Zurückgenommene Versionen, neuer als die laufende.
    pub failed: Vec<String>,
    /// Neueste zuerst.
    pub history: Vec<InstalledVersion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstalledVersion {
    pub version: String,
    pub installed_at: jiff::Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RestoreReport {
    pub designs: u32,
    pub photos: u32,
    pub plan: bool,
}

/// Antwort von `GET /api/frame` (Vertrag 5.6), schon für das Panel gepackt.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameDownload {
    pub hash: FrameHash,
    pub mode: PanelMode,
    pub bytes: Vec<u8>,
    pub live: Vec<Rect>,
    /// Sekunden bis zum nächsten bekannten Wechsel.
    pub next_s: u32,
}

/// Wann der eigene Hotspot sendet, wenn der Rahmen ohne Heim-WLAN läuft.
/// Nach jedem Einstecken sendet er in jedem Fall 30 Minuten.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HotspotTimes {
    /// Nur die 30 Minuten nach dem Einstecken.
    AfterPower,
    /// Zusätzlich täglich von `from` bis `to`, Minuten seit Mitternacht; darf
    /// über Mitternacht gehen. Ohne bekannte Uhrzeit sendet er durchgehend.
    Daily { from: u16, to: u16 },
    #[default]
    Always,
}

/// Gewünschter eigener Hotspot (`POST /api/device/hotspot`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotspotConfig {
    /// 1 bis 32 Byte UTF-8, ohne Steuerzeichen.
    pub ssid: String,
    /// 8 bis 63 druckbare ASCII-Zeichen.
    pub password: String,
    pub times: HotspotTimes,
}

impl std::fmt::Debug for HotspotConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HotspotConfig").field("ssid", &self.ssid).field("times", &self.times).finish_non_exhaustive()
    }
}

/// Antwort von `GET /api/device/hotspot`, nur für Angemeldete.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HotspotStatus {
    /// Der Rahmen läuft dauerhaft nur mit eigenem Hotspot.
    pub own: bool,
    pub config: HotspotConfig,
    /// Umstellung läuft auf Probe: So viele Sekunden bleiben, um sich über den
    /// neuen Hotspot anzumelden, sonst gilt wieder der alte Zustand.
    pub trial_s: Option<u32>,
    /// Es gibt ein früheres WLAN, in das er ohne Passwort zurück kann.
    pub home_known: bool,
    /// Warum die letzte Umstellung zurückgenommen wurde: `unused`,
    /// `start_failed`, `storage`.
    pub problem: Option<&'static str>,
    pub sending: bool,
}

/// Netz, Hotspot, Update und Gerät.
pub trait DevicePort: Send + Sync {
    /// Wird bei jeder Anfrage gefragt: nur einen Merker lesen, nie blockieren.
    fn hotspot_active(&self) -> bool {
        false
    }
    fn status(&self) -> Result<NetStatus, PortError> {
        Err(PortError::unavailable())
    }
    /// Zustand der Einrichtung samt zuletzt gefundener WLANs.
    fn setup_progress(&self) -> Result<SetupProgress, PortError> {
        Err(PortError::unavailable())
    }
    /// Stößt eine neue Suche an; der Hotspot ist dafür kurz weg.
    fn rescan(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Stößt den Verbindungsversuch an und kehrt sofort zurück. Passwort,
    /// Ort und Zeitzone sind dann schon gespeichert.
    /// Auf dem Display steht gerade ein Code für ein neues Rahmen-Passwort.
    fn reset_code_shown(&self) -> bool {
        false
    }
    /// Geheimnis, mit dem der QR-Code nach dem nächsten Verbinden das Handy
    /// anmeldet. Es kommt nur auf das Display.
    fn sign_in_with(&self, _start: String) {}
    fn connect(&self, _wifi: Credentials, _template: Option<String>) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Öffnet den Hotspot, um das WLAN zu wechseln.
    fn open_hotspot(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Dauerbetrieb ohne Internet: nichts abrufen. Nur ein Merker, nie blockierend.
    fn own_hotspot(&self) -> bool {
        false
    }
    fn hotspot_status(&self) -> Result<HotspotStatus, PortError> {
        Err(PortError::unavailable())
    }
    /// Dauerbetrieb mit eigenem Hotspot beginnen oder ändern, erst auf Probe.
    /// Ändern sich nur die Zeiten, gilt es sofort.
    fn set_hotspot(&self, _wanted: HotspotConfig) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Zurück in ein bekanntes WLAN; scheitert das, bleibt der eigene Hotspot.
    fn leave_hotspot(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Name, Passwort und QR-Code kurz auf dem Display zeigen.
    fn show_hotspot(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Jemand hat sich über den Hotspot angemeldet oder benutzt ihn
    /// angemeldet: beendet die Probe, hält den Hotspot offen. Nie blockierend.
    fn hotspot_used(&self) {}
    /// Die Uhr wurde gestellt; Zeiten des Hotspots neu berechnen.
    fn clock_changed(&self) {}
    /// Prüft den Code vom Display (nur nach dreimaligem Einstecken, 15 min,
    /// fünf Versuche, einmal gültig). Danach darf das Passwort neu gesetzt werden.
    fn take_reset_code(&self, _code: &str) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Bekannter Stand, ohne Netz.
    fn update_status(&self) -> Result<UpdateStatus, PortError> {
        Err(PortError::unavailable())
    }
    /// Fragt den Updateserver.
    fn check_update(&self) -> Result<UpdateStatus, PortError> {
        Err(PortError::unavailable())
    }
    fn install_update(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    fn reboot(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    fn power_off(&self) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    fn factory_reset(&self, _keep_photos: bool) -> Result<(), PortError> {
        Err(PortError::unavailable())
    }
    /// Sicherung als `.tar`.
    fn backup(&self) -> Result<Box<dyn Read + Send>, PortError> {
        Err(PortError::unavailable())
    }
    /// Liest die Sicherung stückweise. Ein Lesefehler heißt: abgebrochen oder
    /// zu groß, nichts übernehmen.
    fn restore(&self, _tar: &mut dyn Read) -> Result<RestoreReport, PortError> {
        Err(PortError::unavailable())
    }
}

/// Welches Display angeschlossen ist und die Auswahl von Hand. Jede Antwort
/// ist der neue Stand; ein Testbild dauert bis zu einer Minute.
pub trait DisplayPort: Send + Sync {
    fn found(&self) -> PanelFound;
    fn detect(&self) -> Result<PanelFound, PortError>;
    /// Zeigt ein Testbild; gespeichert wird erst mit [`DisplayPort::confirm`].
    fn choose(&self, display_type: &str) -> Result<PanelFound, PortError>;
    /// Antwort auf "Ist das Testbild zu sehen?".
    fn confirm(&self, ok: bool) -> Result<PanelFound, PortError>;
}

/// Ein Gerät aus Home Assistant für die Auswahlliste.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct HassEntity {
    pub id: String,
    pub name: String,
    /// Raum; leer, wenn Home Assistant keinen nennt.
    pub area: String,
    pub state: String,
    pub unit: String,
}

/// Was nachgeschlagen oder berechnet werden muss.
pub trait LookupPort: Send + Sync {
    /// Treffer im Format von `GET /location_search`; Fehler = leere Liste.
    fn search_places(&self, _query: &str) -> Vec<Value> {
        Vec::new()
    }
    /// Der Text, den der Renderer für das Widget zeichnen würde; `None` =
    /// dieser Elementtyp hat keinen.
    fn widget_content(&self, _kind: &str, _properties: &Props) -> Option<String> {
        None
    }
    /// Geräte aus Home Assistant, die zu `kind` passen
    /// (`temperature`, `alarm`, `presence`).
    fn hass_entities(&self, _kind: &str) -> Result<Vec<HassEntity>, PortError> {
        Err(PortError::unavailable())
    }
    /// Liest eine Kalenderdatei der Müllabfuhr. Gespeichert wird hier nichts.
    fn read_pickups(&self, _file: &[u8]) -> Result<Vec<Pickup>, PortError> {
        Err(PortError::unavailable())
    }
    /// Bild des Plans für `eink client`.
    fn frame(&self, _mode: Option<PanelMode>) -> Result<FrameDownload, PortError> {
        Err(PortError::unavailable())
    }
}

/// Kein Anschluss: Entwicklung und Server ohne Geräteverwaltung.
pub struct NoPort;

impl DevicePort for NoPort {
    fn status(&self) -> Result<NetStatus, PortError> {
        Ok(NetStatus {
            mode: NetMode::Unmanaged,
            ssid: None,
            ip: None,
            signal: None,
            name: "eink".into(),
        })
    }
}

impl LookupPort for NoPort {}

#[cfg(feature = "testing")]
pub use fake::{FakeDevice, FakeDisplay, FakeLookup};

#[cfg(feature = "testing")]
mod fake {
    use std::io::{Cursor, Read};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use serde_json::{json, Value};

    use super::*;

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gerät, das Aufrufe mitschreibt und alles gelingen lässt.
    pub struct FakeDevice {
        hotspot: AtomicBool,
        calls: Mutex<Vec<String>>,
        restored: Mutex<Vec<u8>>,
        backup: Mutex<Vec<u8>>,
    }

    impl Default for FakeDevice {
        fn default() -> Self {
            FakeDevice {
                hotspot: AtomicBool::new(false),
                calls: Mutex::new(Vec::new()),
                restored: Mutex::new(Vec::new()),
                backup: Mutex::new(b"tar".to_vec()),
            }
        }
    }

    impl FakeDevice {
        pub fn set_hotspot(&self, on: bool) {
            self.hotspot.store(on, Ordering::SeqCst);
        }

        pub fn set_backup(&self, bytes: Vec<u8>) {
            *lock(&self.backup) = bytes;
        }

        pub fn calls(&self) -> Vec<String> {
            lock(&self.calls).clone()
        }

        pub fn restored(&self) -> Vec<u8> {
            lock(&self.restored).clone()
        }

        fn note(&self, what: impl Into<String>) -> Result<(), PortError> {
            lock(&self.calls).push(what.into());
            Ok(())
        }
    }

    impl DevicePort for FakeDevice {
        fn hotspot_active(&self) -> bool {
            self.hotspot.load(Ordering::SeqCst)
        }
        fn status(&self) -> Result<NetStatus, PortError> {
            Ok(NetStatus {
                mode: NetMode::Online,
                ssid: Some("Heimnetz".into()),
                ip: Some([192, 0, 2, 10].into()),
                signal: Some(71),
                name: "wohnzimmer".into(),
            })
        }
        fn setup_progress(&self) -> Result<SetupProgress, PortError> {
            Ok(SetupProgress {
                state: "hotspot",
                networks: vec![Wifi { ssid: "Heimnetz".into(), signal: 78, secured: true }],
                problem: Some(ConnectError::WrongPassword),
            })
        }
        fn rescan(&self) -> Result<(), PortError> {
            self.note("rescan")
        }
        fn connect(&self, wifi: Credentials, _: Option<String>) -> Result<(), PortError> {
            self.note(format!("connect {}", wifi.ssid))
        }
        fn open_hotspot(&self) -> Result<(), PortError> {
            self.note("open_hotspot")
        }
        fn update_status(&self) -> Result<UpdateStatus, PortError> {
            Ok(UpdateStatus {
                current: "2.0.0".into(),
                available: Some("2.1.0".into()),
                notes: "Schnellere Vorschau.".into(),
                state: "idle".into(),
                enabled: true,
                service: "updates.example".into(),
                auto: true,
                next_try: Some("2026-12-31T02:10:00Z".parse().expect("Zeit")),
                last_check: Some("2026-12-28T02:10:00Z".parse().expect("Zeit")),
                failed: vec!["2.0.5".into()],
                history: vec![InstalledVersion {
                    version: "2.0.0".into(),
                    installed_at: "2026-12-20T02:12:00Z".parse().expect("Zeit"),
                }],
                ..UpdateStatus::default()
            })
        }
        fn check_update(&self) -> Result<UpdateStatus, PortError> {
            self.note("check_update")?;
            self.update_status()
        }
        fn install_update(&self) -> Result<(), PortError> {
            self.note("install_update")
        }
        fn reboot(&self) -> Result<(), PortError> {
            self.note("reboot")
        }
        fn power_off(&self) -> Result<(), PortError> {
            self.note("power_off")
        }
        fn factory_reset(&self, keep_photos: bool) -> Result<(), PortError> {
            self.note(format!("factory_reset {keep_photos}"))
        }
        fn backup(&self) -> Result<Box<dyn Read + Send>, PortError> {
            Ok(Box::new(Cursor::new(lock(&self.backup).clone())))
        }
        fn restore(&self, tar: &mut dyn Read) -> Result<RestoreReport, PortError> {
            let mut all = Vec::new();
            tar.read_to_end(&mut all)
                .map_err(|_| PortError::new(400, "invalid", say!(de: "Die Sicherung ist unvollständig.", en: "The backup is incomplete.")))?;
            *lock(&self.restored) = all;
            Ok(RestoreReport { designs: 4, photos: 37, plan: true })
        }
    }

    /// Unerkanntes Display; ein Testbild gelingt immer.
    pub struct FakeDisplay(Mutex<PanelFound>);

    impl Default for FakeDisplay {
        fn default() -> Self {
            FakeDisplay(Mutex::new(PanelFound::Choose { reason: say!(de: "unerkannt", en: "not recognised") }))
        }
    }

    impl FakeDisplay {
        fn set(&self, found: PanelFound) -> Result<PanelFound, PortError> {
            *lock(&self.0) = found.clone();
            Ok(found)
        }
    }

    impl DisplayPort for FakeDisplay {
        fn found(&self) -> PanelFound {
            lock(&self.0).clone()
        }
        fn detect(&self) -> Result<PanelFound, PortError> {
            self.set(PanelFound::Choose { reason: say!(de: "unerkannt", en: "not recognised") })
        }
        fn choose(&self, display_type: &str) -> Result<PanelFound, PortError> {
            if !display_type.starts_with("waveshare_") {
                return Err(PortError::new(400, "invalid", say!(de: "Dieses Display kennt der Rahmen nicht.", en: "The frame doesn’t know this display.")));
            }
            self.set(PanelFound::Confirm { suggested: display_type.into() })
        }
        fn confirm(&self, ok: bool) -> Result<PanelFound, PortError> {
            match self.found() {
                PanelFound::Confirm { suggested } if ok => self.set(PanelFound::Ready(crate::PanelRecord {
                    version: 1,
                    display_type: suggested,
                    source: crate::PanelSource::Confirmed,
                    fingerprint: None,
                    gray4: None,
                    checked: jiff::Timestamp::UNIX_EPOCH,
                })),
                PanelFound::Confirm { .. } => self.detect(),
                _ => Err(PortError::new(409, "not_chosen", say!(de: "Zeige zuerst ein Testbild.", en: "Show a test picture first."))),
            }
        }
    }

    /// Feste Antworten.
    pub struct FakeLookup;

    impl LookupPort for FakeLookup {
        fn search_places(&self, query: &str) -> Vec<Value> {
            vec![json!({
                "display_name": format!("{query}, Musterkreis, Deutschland"),
                "lat": "50.0000", "lon": "10.0000", "name": query, "type": "city",
                "postcode": "00000", "city": query, "region": "Musterland",
                "country": "Deutschland", "label": format!("{query}, Musterland, Deutschland"),
            })]
        }
        fn hass_entities(&self, kind: &str) -> Result<Vec<HassEntity>, PortError> {
            Ok(vec![HassEntity {
                id: format!("sensor.{kind}"),
                name: "Wohnzimmer".into(),
                area: "Wohnen".into(),
                state: "21.5".into(),
                unit: "°C".into(),
            }])
        }
        fn read_pickups(&self, file: &[u8]) -> Result<Vec<Pickup>, PortError> {
            let day = jiff::civil::date(2027, 1, 4);
            match file.starts_with(b"BEGIN:VCALENDAR") {
                true => Ok(vec![Pickup { day, title: "Restmüll".into() }]),
                false => Err(PortError::new(400, "no_calendar", say!(de: "Das ist keine Kalenderdatei.", en: "This is not a calendar file."))),
            }
        }
        fn widget_content(&self, kind: &str, _: &Props) -> Option<String> {
            kind.starts_with("widget_").then(|| "Heute 18:00 Elternabend".to_string())
        }
        fn frame(&self, mode: Option<PanelMode>) -> Result<FrameDownload, PortError> {
            Ok(FrameDownload {
                hash: FrameHash(7),
                mode: mode.unwrap_or(PanelMode::Mono),
                bytes: vec![0xff; 48_000],
                live: vec![Rect { x: 0, y: 0, w: 8, h: 8 }],
                next_s: 5,
            })
        }
    }
}

/// Was der Lauf über die vorhandenen Fotos mit einem Foto gemacht hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptimizeResult {
    /// Kleiner bei gleichem Panelbild; ersetzt, wenn `apply` gilt.
    Smaller,
    /// Schon sparsam genug.
    Kept,
    /// Das Panelbild sähe anders aus, also unverändert.
    Differs,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptimizeItem {
    pub name: String,
    pub before: u64,
    pub after: u64,
    pub result: OptimizeResult,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptimizeState {
    /// `false`: nur ausprobiert, nichts ersetzt.
    pub apply: bool,
    pub running: bool,
    /// Bis zum Ende gelaufen.
    pub done: bool,
    pub total: usize,
    pub items: Vec<OptimizeItem>,
}

/// Pflege des Datenordners im Hintergrund.
pub trait UpkeepPort: Send + Sync {
    fn optimize_state(&self) -> OptimizeState;
    /// `false`, wenn schon ein Lauf unterwegs ist.
    fn optimize(&self, apply: bool) -> bool;
    fn optimize_stop(&self);
    /// Stromverbrauch bis eben.
    fn energy(&self) -> Option<crate::energy::Report> {
        None
    }
    /// Beim Beenden: bis eben zählen.
    fn energy_stop(&self) {}
    /// Einstellungen dazu haben sich geändert.
    fn energy_changed(&self) {}
}
