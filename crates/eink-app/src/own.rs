//! Betrieb nur mit eigenem Hotspot: Dann gibt es kein Internet und nichts wird
//! abgerufen.

use std::sync::{Arc, OnceLock};

use eink_core::ports::{DevicePort, PortError};
use eink_core::{say, RemotePort, RemoteRequest, RemoteStatus};

#[derive(Clone)]
pub struct Own(Arc<OnceLock<Arc<dyn DevicePort>>>);

impl Own {
    /// Steht erst fest, wenn die Geräteverwaltung läuft ([`Own::set`]).
    pub fn pending() -> Own {
        Own(Arc::default())
    }

    /// Immer am Netz.
    pub fn never() -> Own {
        Own::of(Arc::new(eink_core::ports::NoPort))
    }

    pub fn of(device: Arc<dyn DevicePort>) -> Own {
        let own = Own::pending();
        own.set(device);
        own
    }

    pub fn set(&self, device: Arc<dyn DevicePort>) {
        let _ = self.0.set(device);
    }

    /// Läuft sicher im eigenen Hotspot.
    pub fn sure(&self) -> bool {
        self.0.get().is_some_and(|d| d.own_hotspot())
    }

    /// Nichts abrufen; auch solange noch unbekannt ist, welcher Betrieb gilt.
    pub fn offline(&self) -> bool {
        self.0.get().is_none_or(|d| d.own_hotspot())
    }
}

pub fn refused() -> PortError {
    PortError::new(409, "offline", say!(de: "Der Rahmen läuft mit eigenem Hotspot und hat kein Internet.", en: "The frame runs on its own hotspot and has no internet."))
}

/// Fernzugriff, der ohne Internet nichts Neues beginnt.
pub struct Remote {
    pub inner: Arc<dyn RemotePort>,
    pub own: Own,
}

impl RemotePort for Remote {
    fn over_tunnel(&self, local: std::net::IpAddr) -> bool {
        self.inner.over_tunnel(local)
    }
    fn knows_host(&self, name: &str) -> bool {
        self.inner.knows_host(name)
    }
    fn learn_names(&self) {
        if !self.own.offline() {
            self.inner.learn_names();
        }
    }
    fn status(&self) -> Result<RemoteStatus, PortError> {
        self.inner.status()
    }
    fn connect(&self, request: RemoteRequest) -> Result<(), PortError> {
        if self.own.offline() {
            return Err(refused());
        }
        self.inner.connect(request)
    }
    fn disconnect(&self) -> Result<(), PortError> {
        self.inner.disconnect()
    }
    fn remove(&self) -> Result<(), PortError> {
        self.inner.remove()
    }
}
