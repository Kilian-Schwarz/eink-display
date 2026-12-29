//! Gerät mit eigenem Hotspot; alles Übrige erledigt `FakeDevice`.

use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use eink_core::net::{Credentials, NetStatus};
use eink_core::ports::*;

pub const CODE: &str = "482715";

pub struct TestDevice {
    inner: FakeDevice,
    own: AtomicBool,
    state: Mutex<HotspotStatus>,
    used: AtomicUsize,
    /// `None`: abgelaufen oder verbraucht.
    code: Mutex<Option<&'static str>>,
    /// Geheimnis für den QR-Code nach dem Verbinden und die erste Seite.
    pub start: Mutex<Option<String>>,
    pub template: Mutex<Option<String>>,
    /// Der Code steht auf dem Display.
    pub shown: AtomicBool,
}

impl Default for TestDevice {
    fn default() -> Self {
        TestDevice {
            inner: FakeDevice::default(),
            own: AtomicBool::new(false),
            state: Mutex::new(HotspotStatus {
                own: false,
                config: HotspotConfig {
                    ssid: "Paper Pictures".into(),
                    password: "sonne-regal-4827".into(),
                    times: HotspotTimes::Daily { from: 1020, to: 1260 },
                },
                trial_s: None,
                home_known: true,
                problem: None,
                sending: true,
            }),
            used: AtomicUsize::new(0),
            code: Mutex::new(Some(CODE)),
            start: Mutex::default(),
            template: Mutex::default(),
            shown: AtomicBool::new(false),
        }
    }
}

impl std::ops::Deref for TestDevice {
    type Target = FakeDevice;
    fn deref(&self) -> &FakeDevice {
        &self.inner
    }
}

impl TestDevice {
    /// Eigener Betrieb, auch auf Probe.
    pub fn set_own(&self, on: bool) {
        self.own.store(on, Ordering::SeqCst);
        self.state.lock().unwrap().own = on;
        self.inner.set_hotspot(on);
    }

    /// Noch nie im Heimnetz gewesen, wie frisch ausgepackt.
    pub fn set_new(&self) {
        self.state.lock().unwrap().home_known = false;
    }

    pub fn used(&self) -> usize {
        self.used.load(Ordering::SeqCst)
    }

    pub fn expire_code(&self) {
        *self.code.lock().unwrap() = None;
    }

    pub fn set_problem(&self, problem: Option<&'static str>) {
        self.state.lock().unwrap().problem = problem;
    }

    pub fn hotspot_calls(&self) -> Vec<String> {
        self.inner.calls()
    }
}

impl DevicePort for TestDevice {
    fn hotspot_active(&self) -> bool {
        self.inner.hotspot_active()
    }
    fn own_hotspot(&self) -> bool {
        self.own.load(Ordering::SeqCst)
    }
    fn hotspot_status(&self) -> Result<HotspotStatus, PortError> {
        Ok(self.state.lock().unwrap().clone())
    }
    fn set_hotspot(&self, wanted: HotspotConfig) -> Result<(), PortError> {
        self.set_own(true);
        let mut now = self.state.lock().unwrap();
        (now.config, now.own, now.trial_s) = (wanted, false, Some(600));
        Ok(())
    }
    fn leave_hotspot(&self) -> Result<(), PortError> {
        self.set_own(false);
        Ok(())
    }
    fn show_hotspot(&self) -> Result<(), PortError> {
        Ok(())
    }
    fn hotspot_used(&self) {
        self.used.fetch_add(1, Ordering::SeqCst);
        let mut now = self.state.lock().unwrap();
        if now.trial_s.take().is_some() {
            now.own = true;
        }
    }
    fn take_reset_code(&self, code: &str) -> Result<(), PortError> {
        let mut now = self.code.lock().unwrap();
        if *now == Some(code) {
            *now = None;
            return Ok(());
        }
        Err(PortError::new(400, "wrong_code", "Der Code stimmt nicht oder ist abgelaufen."))
    }
    fn status(&self) -> Result<NetStatus, PortError> {
        self.inner.status()
    }
    fn setup_progress(&self) -> Result<SetupProgress, PortError> {
        self.inner.setup_progress()
    }
    fn rescan(&self) -> Result<(), PortError> {
        self.inner.rescan()
    }
    fn reset_code_shown(&self) -> bool {
        self.shown.load(Ordering::SeqCst)
    }
    fn sign_in_with(&self, start: String) {
        *self.start.lock().unwrap() = Some(start);
    }
    fn connect(&self, wifi: Credentials, template: Option<String>) -> Result<(), PortError> {
        *self.template.lock().unwrap() = template.clone();
        self.inner.connect(wifi, template)
    }
    fn open_hotspot(&self) -> Result<(), PortError> {
        self.inner.open_hotspot()
    }
    fn update_status(&self) -> Result<UpdateStatus, PortError> {
        self.inner.update_status()
    }
    fn check_update(&self) -> Result<UpdateStatus, PortError> {
        self.inner.check_update()
    }
    fn install_update(&self) -> Result<(), PortError> {
        self.inner.install_update()
    }
    fn reboot(&self) -> Result<(), PortError> {
        self.inner.reboot()
    }
    fn power_off(&self) -> Result<(), PortError> {
        self.inner.power_off()
    }
    fn factory_reset(&self, keep_photos: bool) -> Result<(), PortError> {
        self.inner.factory_reset(keep_photos)
    }
    fn backup(&self) -> Result<Box<dyn Read + Send>, PortError> {
        self.inner.backup()
    }
    fn restore(&self, tar: &mut dyn Read) -> Result<RestoreReport, PortError> {
        self.inner.restore(tar)
    }
}
