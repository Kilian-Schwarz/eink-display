//! Netz, Hotspot, Update und Neustart. Kein HTTP-Server, kein Rendern.
//!
//! [`Device`] ist der Faden `device` und zugleich der `DevicePort` der
//! Weboberfläche. Er führt aus, was die reine Zustandsmaschine [`step`]
//! verlangt, über [`NetControl`] (echt: [`NmCli`], Drehbuch: [`fake::FakeNet`]).

pub mod fake;
pub mod identity;
pub mod netlink;
pub mod nmcli;
pub mod remote;
pub mod service;
pub mod setup;
pub mod system;
pub mod update;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use eink_core::{ConnectError, Credentials, NetError, NetEvent, NetStatus, UpdateInfo, Wifi};

pub use identity::Identity;
pub use nmcli::NmCli;
pub use remote::Remote;
pub use service::{Archive, Device, Host, Options, Runner};
pub use setup::{step, Action, Facts, Input, Machine, SetupState};
pub use system::{apply_pending_reset, LinuxSystem, Updater};

/// Adresse des Rahmens in seinem eigenen WLAN.
pub const HOTSPOT_IP: Ipv4Addr = Ipv4Addr::new(10, 42, 0, 1);

/// Weckt [`NetControl::wait`] aus einem anderen Faden.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub trait NetControl: Send {
    /// Einmal beim Start: Funk einschalten, Reste eines abgebrochenen
    /// Verbindungsversuchs entfernen.
    fn prepare(&mut self) -> Result<(), NetError>;
    fn status(&mut self) -> Result<NetStatus, NetError>;
    /// Nur ohne laufenden Hotspot.
    fn scan(&mut self) -> Result<Vec<Wifi>, NetError>;
    /// `own`: Dauerbetrieb statt Einrichtung. Handys behalten dann ihre mobilen
    /// Daten, weil der Rahmen sich nicht als Weg ins Internet anbietet.
    /// Schaltet den Funk bei Bedarf ein.
    fn hotspot_start(&mut self, ssid: &str, password: &str, own: bool) -> Result<(), NetError>;
    fn hotspot_stop(&mut self) -> Result<(), NetError>;
    /// Funk ganz aus. Suche, Hotspot und Verbindungsversuche schalten ihn
    /// wieder ein, [`NetControl::prepare`] auch.
    fn radio_off(&mut self) -> Result<(), NetError>;
    /// `true`: Bekannte WLANs verbinden sich nicht mehr von selbst, bleiben aber
    /// gespeichert. `false`: wieder freigeben.
    fn park_known(&mut self, park: bool) -> Result<(), NetError>;
    /// Handys im Hotspot; 0, wenn es sich nicht feststellen lässt.
    fn hotspot_clients(&mut self) -> u32;
    /// Dauert bis 60 s; ein Fehlschlag löscht nur das neue Profil.
    fn connect(&mut self, c: &Credentials) -> Result<IpAddr, ConnectError>;
    fn retry_known(&mut self) -> Result<Option<IpAddr>, NetError>;
    fn has_known(&mut self) -> Result<bool, NetError>;
    /// Werksreset: alle gespeicherten WLANs löschen.
    fn forget_known(&mut self) -> Result<(), NetError>;
    /// Kann die Verbindung kurz unterbrechen.
    fn powersave(&mut self, on: bool) -> Result<(), NetError>;
    /// Netzwerkname, bereits als gültiger Hostname.
    fn set_name(&mut self, name: &str) -> Result<(), NetError>;
    /// Wartet auf Netlink, kein Polling. `None` nach `max` oder nach [`Waker`].
    fn wait(&mut self, max: Duration) -> Option<NetEvent>;
    fn waker(&self) -> Waker;
}

pub trait System: Send {
    fn reboot(&mut self) -> Result<(), String>;
    fn power_off(&mut self) -> Result<(), String>;
    fn check_update(&mut self) -> Result<Option<UpdateInfo>, eink_core::Say>;
    fn install_update(&mut self, v: &UpdateInfo) -> Result<(), eink_core::Say>;
    /// Merkt das Zurücksetzen vor und startet neu; gelöscht wird beim nächsten
    /// Start durch [`apply_pending_reset`], bevor jemand die Dateien öffnet.
    fn factory_reset(&mut self, keep_photos: bool) -> Result<(), String>;
}
