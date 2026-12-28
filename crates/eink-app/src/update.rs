//! Updates: Abruf über HTTPS, nächtliche Automatik, Neustart, Gesundmeldung.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eink_core::ports::{DevicePort, HotspotConfig, HotspotStatus, InstalledVersion, PortError, RestoreReport, SetupProgress, UpdateStatus};
use eink_core::{say, Clock, Credentials, NetStatus, Say, Store, UpdateChannel, UpdateInfo};
use eink_device::update::{newer, valid_version, write_file, Config, Fetch, SignedUpdater, Step};
#[cfg(not(feature = "updatetest"))]
use eink_device::update::PUBLIC_KEY;
use eink_device::Updater;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use ureq::tls::TlsConfig;
use ureq::Agent;

use crate::engine::lock;
use crate::own::{refused, Own};
use crate::rollout::{self, Seen};

/// So viele eingespielte Versionen bleiben in der Liste.
const HISTORY: usize = 20;

/// Programmordner: `EINK_ROOT` (setzt `eink-launch`), sonst `/opt/eink`.
pub fn root() -> PathBuf {
    std::env::var_os("EINK_ROOT").map_or_else(|| "/opt/eink".into(), PathBuf::from)
}

/// Sobald Weboberfläche und Engine arbeiten (frühestens nach 60 s Laufzeit)
/// aufrufen. Bleibt das aus, rollt `eink-launch` eine neue Version zurück.
pub fn confirm_healthy() -> io::Result<()> {
    let root = root();
    // Steht dort eine andere, läuft gerade die Grundversion nach einem Rückfall.
    let pending = std::fs::read_to_string(root.join("pending")).unwrap_or_default();
    if pending.trim() == env!("CARGO_PKG_VERSION") {
        eink_device::update::confirm_healthy(&root, env!("CARGO_PKG_VERSION"))?;
        note_installed(&root, env!("CARGO_PKG_VERSION"), Timestamp::now())?;
    }
    Ok(())
}

/// Hängt an `history` an: `<version> <sekunden>` je Zeile.
fn note_installed(root: &Path, version: &str, at: Timestamp) -> io::Result<()> {
    let old = std::fs::read_to_string(root.join("history")).unwrap_or_default();
    let mut lines: Vec<&str> = old.lines().collect();
    let new = format!("{version} {}", at.as_second());
    lines.push(&new);
    let from = lines.len().saturating_sub(HISTORY);
    write_file(&root.join("history"), (lines[from..].join("\n") + "\n").as_bytes())
}

/// Beendet den Prozess nach kurzer Pause wie `systemctl stop`; der Dienst
/// (`Restart=always`) startet ihn neu. Die Pause lässt die Antwort ankommen.
pub fn restart_soon() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        // SAFETY: Signal an den eigenen Prozess.
        unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
    });
}

struct Https(Agent);

impl Https {
    fn new() -> Self {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder().unversioned_rustls_crypto_provider(Arc::new(provider)).build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .https_only(cfg!(not(feature = "updatetest")))
            .max_redirects(5)
            .timeout_resolve(Some(Duration::from_secs(15)))
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(1800)))
            .build();
        Https(config.into())
    }
}

impl Fetch for Https {
    fn open(&mut self, url: &str) -> Result<Box<dyn Read>, Say> {
        #[cfg(feature = "updatetest")]
        let url = &testweg::url(url);
        let response = self.0.get(url).call().map_err(|e| {
            log::warn!("update server: {e}");
            if matches!(e, ureq::Error::StatusCode(404)) {
                return say!(de: "Für diesen Rahmen ist noch keine neue Version veröffentlicht.", en: "No new version has been released for this frame yet.");
            }
            say!(de: "Der Updateserver ist gerade nicht erreichbar.", en: "The update server can’t be reached right now.")
        })?;
        Ok(Box::new(response.into_body().into_reader()))
    }
}

/// Für den Durchlauf am Rechner (`packaging/test/durchlauf.py`): eigener
/// Schlüssel und ein Server auf diesem Rechner statt GitHub. Gibt es nur in
/// Entwicklungsbauten; `check_elf.py` sucht zusätzlich nach den Namen.
#[cfg(feature = "updatetest")]
mod testweg {
    #[cfg(any(feature = "betrieb", not(debug_assertions)))]
    compile_error!("updatetest must never end up in a build for frames.");

    pub fn key() -> Option<[u8; 32]> {
        let hex = std::env::var("EINK_TEST_UPDATE_KEY").ok()?;
        let bytes: Option<Vec<u8>> = (0..32).map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).collect();
        bytes?.try_into().ok()
    }

    pub fn url(url: &str) -> String {
        let base = std::env::var("EINK_TEST_UPDATE_BASE").unwrap_or_default();
        url.replacen("https://github.com", &base, 1)
    }
}

type Progress = Box<dyn FnMut(Step) + Send>;
type Make = Box<dyn Fn(&Path, UpdateChannel, Progress) -> Box<dyn Updater> + Send + Sync>;

/// Ohne öffentlichen Schlüssel findet er nie etwas.
fn signed(root: &Path, channel: UpdateChannel, mut progress: Progress, restart: Box<dyn FnMut() + Send>) -> SignedUpdater {
    let mut config = Config::new(root, env!("CARGO_PKG_VERSION"));
    if channel == UpdateChannel::Preview {
        config = config.preview();
    }
    #[cfg(feature = "updatetest")]
    {
        config.key = testweg::key();
    }
    let mut u = SignedUpdater::new(config, Box::new(Https::new()), restart);
    u.cut = Box::new(move |step| {
        progress(step);
        false
    });
    u
}

/// `eink update`: suchen und einspielen, ohne Neustart. Den macht der Aufrufer.
pub fn once(channel: UpdateChannel) -> Result<Option<String>, String> {
    let mut u = signed(&root(), channel, Box::new(|_| {}), Box::new(|| {}));
    let Some(info) = u.check().map_err(|e| e.en)? else { return Ok(None) };
    u.install(&info).map_err(|e| e.en)?;
    Ok(Some(info.version))
}

#[derive(Default)]
struct View {
    state: Option<&'static str>,
    error: Option<Say>,
    found: Option<UpdateInfo>,
}

/// Suche, Einspielen und nächtliche Automatik, mit und ohne Geräteverwaltung.
pub struct Updates {
    root: PathBuf,
    store: Store,
    clock: Arc<dyn Clock>,
    seed: u64,
    /// Ein Schlüssel ist eingebaut.
    enabled: bool,
    make: Make,
    own: Own,
    /// Suche und Einspielen nie zugleich.
    job: Mutex<()>,
    view: Mutex<View>,
}

fn mtime(path: &Path) -> Option<Timestamp> {
    std::fs::metadata(path).ok()?.modified().ok()?.try_into().ok()
}

impl Updates {
    pub fn system(store: Store, clock: Arc<dyn Clock>, seed: u64, own: Own) -> Arc<Self> {
        let make: Make = Box::new(|root, channel, progress| Box::new(signed(root, channel, progress, Box::new(restart_soon))));
        #[cfg(not(feature = "updatetest"))]
        let enabled = PUBLIC_KEY.is_some();
        #[cfg(feature = "updatetest")]
        let enabled = testweg::key().is_some();
        Self::with(root(), store, clock, seed, enabled, make, own)
    }

    /// Mit eigenem Updater, für Tests.
    pub fn with(root: PathBuf, store: Store, clock: Arc<dyn Clock>, seed: u64, enabled: bool, make: Make, own: Own) -> Arc<Self> {
        Arc::new(Updates { root, store, clock, seed, enabled, make, own, job: Mutex::default(), view: Mutex::default() })
    }

    fn updater(self: &Arc<Self>) -> Box<dyn Updater> {
        let me = self.clone();
        let progress = move |step| {
            lock(&me.view).state = Some(match step {
                Step::Cleaned => "downloading",
                Step::Downloaded => "verifying",
                Step::Switched => "restarting",
                _ => "installing",
            });
        };
        (self.make)(&self.root, self.store.prefs().update_channel, Box::new(progress))
    }

    fn seen(&self) -> Option<Seen> {
        Seen::parse(&std::fs::read_to_string(self.root.join("seen")).ok()?)
    }

    fn failed(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.root.join("failed")).unwrap_or_default();
        let fits = |v: &&str| valid_version(v) && newer(v, env!("CARGO_PKG_VERSION"));
        text.lines().map(str::trim).filter(fits).map(String::from).collect()
    }

    fn history(&self) -> Vec<InstalledVersion> {
        let text = std::fs::read_to_string(self.root.join("history")).unwrap_or_default();
        let parse = |l: &str| {
            let s = Seen::parse(l)?;
            Some(InstalledVersion { version: s.version, installed_at: Timestamp::from_second(s.first).ok()? })
        };
        text.lines().rev().filter_map(parse).collect()
    }

    fn night(&self) -> (u16, TimeZone) {
        let (s, p) = (self.store.settings(), self.store.prefs());
        let minute = |t: &str| {
            let (h, m) = t.split_once(':')?;
            Some(h.parse::<u16>().ok().filter(|h| *h < 24)? * 60 + m.parse::<u16>().ok().filter(|m| *m < 60)?)
        };
        let quiet = minute(&s.sleep_start).zip(minute(&s.sleep_end));
        (rollout::slot(quiet, self.seed), crate::timezone(&p.timezone))
    }

    fn running_since(&self) -> Option<i64> {
        mtime(&self.root.join("healthy")).map(|t| t.as_second())
    }

    fn next_try(&self, seen: &Seen, channel: UpdateChannel) -> Option<Timestamp> {
        let now = self.clock.now();
        let from = rollout::from(seen, now.as_second(), channel, self.seed, self.running_since());
        let (slot, tz) = self.night();
        let at = Timestamp::from_second(from).ok()?.max(now).to_zoned(tz);
        let wait = rollout::until(slot, minute_of(&at));
        at.checked_add(jiff::Span::new().minutes(wait)).ok().map(|z| z.timestamp())
    }

    pub fn status(&self) -> UpdateStatus {
        let p = self.store.prefs();
        let failed = self.failed();
        // Nach einem Neustart steht nur noch die Version fest, nicht der Text.
        let seen = self.seen().filter(|s| {
            self.enabled && valid_version(&s.version) && newer(&s.version, env!("CARGO_PKG_VERSION")) && !failed.contains(&s.version)
        });
        let v = lock(&self.view);
        let notes = v.found.as_ref().filter(|f| seen.as_ref().is_some_and(|s| s.version == f.version));
        UpdateStatus {
            current: env!("CARGO_PKG_VERSION").into(),
            notes: notes.map(|f| f.notes.chars().take(500).collect()).unwrap_or_default(),
            state: v.state.unwrap_or("idle").into(),
            error: v.error.clone(),
            enabled: self.enabled,
            auto: p.auto_update,
            channel: p.update_channel,
            last_check: mtime(&self.root.join("checked")),
            next_try: seen.as_ref().filter(|_| p.auto_update).and_then(|s| self.next_try(s, p.update_channel)),
            available: seen.map(|s| s.version),
            failed,
            history: self.history(),
        }
    }

    /// Fragt den Server und merkt sich, seit wann es die Version gibt.
    fn look(self: &Arc<Self>) -> Result<Option<UpdateInfo>, Say> {
        let found = self.updater().check()?;
        let path = self.root.join("seen");
        match &found {
            Some(f) => {
                let seen = Seen::update(self.seen(), &f.version, self.clock.now().as_second());
                write_file(&path, seen.line().as_bytes()).map_err(|e| Say::from(e.to_string()))?;
            }
            None => drop(std::fs::remove_file(&path)),
        }
        lock(&self.view).found = found.clone();
        Ok(found)
    }

    pub fn check(self: &Arc<Self>) -> Result<UpdateStatus, PortError> {
        let busy = || PortError::new(409, "busy", say!(de: "Der Rahmen ist gerade mit einem Update beschäftigt.", en: "The frame is busy with an update right now."));
        let _job = self.job.try_lock().map_err(|_| busy())?;
        if self.enabled {
            if self.own.offline() {
                return Err(refused());
            }
            self.look().map_err(|e| PortError::new(502, "update_failed", e))?;
        }
        let mut v = lock(&self.view);
        (v.state, v.error) = (None, None);
        drop(v);
        Ok(self.status())
    }

    fn apply(self: &Arc<Self>, info: &UpdateInfo) -> Result<(), Say> {
        log::info!("updating to {}", info.version);
        lock(&self.view).state = Some("downloading");
        let done = self.updater().install(info);
        let mut v = lock(&self.view);
        (v.state, v.error) = match &done {
            Ok(()) => (Some("restarting"), None),
            Err(e) => (Some("failed"), Some(e.clone())),
        };
        done
    }

    /// Sofort, ohne die Wartezeit. Zurückgenommene Versionen bleiben gesperrt.
    pub fn install(self: &Arc<Self>) -> Result<(), PortError> {
        if !self.enabled || self.status().available.is_none() {
            return Err(PortError::new(409, "no_update", say!(de: "Es gibt keine neue Version.", en: "There’s no new version.")));
        }
        if self.own.offline() {
            return Err(refused());
        }
        drop(self.job.try_lock().map_err(|_| PortError::new(409, "busy", say!(de: "Das Update läuft schon.", en: "The update is already running.")))?);
        {
            let mut v = lock(&self.view);
            (v.state, v.error) = (Some("downloading"), None);
        }
        let me = self.clone();
        let run = move || {
            let _job = lock(&me.job);
            let known = lock(&me.view).found.clone();
            let info = known.map_or_else(|| me.look(), |i| Ok(Some(i)));
            let done = info.and_then(|i| me.apply(&i.ok_or_else(|| say!(de: "Die neue Version wurde zurückgezogen.", en: "The new version has been withdrawn."))?));
            if let Err(e) = done {
                log::error!("update: {}", e.en);
                let mut v = lock(&me.view);
                (v.state, v.error) = (Some("failed"), Some(e));
            }
        };
        let started = std::thread::Builder::new().name("einspielen".into()).spawn(run);
        started.map(drop).map_err(|_| PortError::unavailable())
    }

    /// Genau ein Blick je Nacht. Eingespielt wird nur, was gerade eben noch
    /// angeboten wurde; so wirkt ein Zurückziehen bis zur letzten Minute.
    fn tonight(self: &Arc<Self>) {
        let p = self.store.prefs();
        if !p.auto_update || self.root.join("pending").exists() {
            return;
        }
        let _job = lock(&self.job);
        let done = self.look().and_then(|found| {
            let (Some(info), Some(seen)) = (found, self.seen()) else { return Ok(()) };
            let now = self.clock.now().as_second();
            if rollout::due(&seen, now, p.update_channel, self.seed, self.running_since()) {
                self.apply(&info)?;
            }
            Ok(())
        });
        if let Err(e) = done {
            log::warn!("nightly update: {}", e.en);
        }
    }

    /// Ein Schritt der Automatik: vielleicht nachsehen, dann so lange schlafen.
    /// `last` ist der letzte Blick auf der Uhr, die nie zurückspringt.
    pub fn step(self: &Arc<Self>, last: &mut Option<Duration>) -> Duration {
        const HOUR: Duration = Duration::from_secs(3600);
        if !self.clock.synced() || self.own.offline() {
            return HOUR;
        }
        let (slot, tz) = self.night();
        let minute = minute_of(&self.clock.now().to_zoned(tz));
        let mono = self.clock.mono();
        if rollout::tonight(slot, minute) && last.is_none_or(|l| mono.saturating_sub(l) > 12 * HOUR) {
            *last = Some(mono);
            self.tonight();
        }
        match rollout::until(slot, minute) {
            0 => HOUR,
            n => HOUR.min(Duration::from_secs(u64::from(n) * 60)),
        }
    }

    pub fn run(self: Arc<Self>) {
        let mut last = None;
        // Ohne Schlüssel gibt es nichts zu suchen.
        if !self.enabled {
            return;
        }
        loop {
            std::thread::sleep(self.step(&mut last));
        }
    }
}

fn minute_of(z: &jiff::Zoned) -> u16 {
    z.hour() as u16 * 60 + z.minute() as u16
}

/// Geräteverwaltung (oder ihr Fehlen) mit den Updates daneben. Ohne
/// `eink-launch` gibt es keine: Niemand nähme eine schlechte Version zurück.
pub struct WithUpdates {
    pub device: Arc<dyn DevicePort>,
    pub updates: Option<Arc<Updates>>,
}

impl WithUpdates {
    fn updates(&self) -> Result<&Arc<Updates>, PortError> {
        let text = say!(de: "Dieser Rahmen kann sich nicht selbst aktualisieren.", en: "This frame can’t update itself.");
        self.updates.as_ref().ok_or_else(|| PortError::new(409, "not_managed", text))
    }
}

impl DevicePort for WithUpdates {
    fn update_status(&self) -> Result<UpdateStatus, PortError> {
        Ok(self.updates()?.status())
    }
    fn check_update(&self) -> Result<UpdateStatus, PortError> {
        self.updates()?.check()
    }
    fn install_update(&self) -> Result<(), PortError> {
        self.updates()?.install()
    }
    fn hotspot_active(&self) -> bool {
        self.device.hotspot_active()
    }
    fn status(&self) -> Result<NetStatus, PortError> {
        self.device.status()
    }
    fn setup_progress(&self) -> Result<SetupProgress, PortError> {
        self.device.setup_progress()
    }
    fn rescan(&self) -> Result<(), PortError> {
        self.device.rescan()
    }
    fn reset_code_shown(&self) -> bool {
        self.device.reset_code_shown()
    }
    fn sign_in_with(&self, start: String) {
        self.device.sign_in_with(start);
    }
    fn connect(&self, wifi: Credentials, template: Option<String>) -> Result<(), PortError> {
        self.device.connect(wifi, template)
    }
    fn open_hotspot(&self) -> Result<(), PortError> {
        self.device.open_hotspot()
    }
    fn own_hotspot(&self) -> bool {
        self.device.own_hotspot()
    }
    fn hotspot_status(&self) -> Result<HotspotStatus, PortError> {
        self.device.hotspot_status()
    }
    fn set_hotspot(&self, wanted: HotspotConfig) -> Result<(), PortError> {
        self.device.set_hotspot(wanted)
    }
    fn leave_hotspot(&self) -> Result<(), PortError> {
        self.device.leave_hotspot()
    }
    fn show_hotspot(&self) -> Result<(), PortError> {
        self.device.show_hotspot()
    }
    fn hotspot_used(&self) {
        self.device.hotspot_used();
    }
    fn clock_changed(&self) {
        self.device.clock_changed();
    }
    fn take_reset_code(&self, code: &str) -> Result<(), PortError> {
        self.device.take_reset_code(code)
    }
    fn reboot(&self) -> Result<(), PortError> {
        self.device.reboot()
    }
    fn power_off(&self) -> Result<(), PortError> {
        self.device.power_off()
    }
    fn factory_reset(&self, keep_photos: bool) -> Result<(), PortError> {
        self.device.factory_reset(keep_photos)
    }
    fn backup(&self) -> Result<Box<dyn Read + Send>, PortError> {
        self.device.backup()
    }
    fn restore(&self, tar: &mut dyn Read) -> Result<RestoreReport, PortError> {
        self.device.restore(tar)
    }
}
