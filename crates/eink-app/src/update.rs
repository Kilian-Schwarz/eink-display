//! Updates: Abruf über HTTPS, nächtliche Automatik, Neustart, Gesundmeldung.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eink_core::ports::{DevicePort, HotspotConfig, HotspotStatus, InstalledVersion, PortError, RestoreReport, SetupProgress, UpdateStatus};
use eink_core::{say, Clock, Credentials, NetStatus, Say, Store, UpdateChannel, UpdateInfo};
use eink_device::update::{newer, valid_version, write_file, Config, Fetch, SignedUpdater, Step};
use eink_device::Updater;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use ureq::tls::TlsConfig;
use ureq::Agent;

use crate::engine::lock;
use crate::own::{refused, Own};
use crate::report::{self, Basis, Sent};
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
    if pending.trim() == eink_core::VERSION {
        eink_device::update::confirm_healthy(&root, eink_core::VERSION)?;
        note_installed(&root, eink_core::VERSION, Timestamp::now())?;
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
            .user_agent(format!("eink-device/{}", eink_core::VERSION))
            .max_redirects(5)
            .timeout_resolve(Some(Duration::from_secs(15)))
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(1800)))
            .build();
        Https(config.into())
    }
}

impl Https {
    fn post(&mut self, url: &str, body: &str) -> Sent {
        match self.0.post(url).header("content-type", "application/json").send(body) {
            Ok(_) => Sent::Done,
            Err(ureq::Error::StatusCode(422)) => Sent::Refused,
            Err(_) => Sent::Failed,
        }
    }
}

/// The update service as the recipient of reports.
pub trait Inbox: Send + Sync {
    /// For people, like `update.example`. Empty: there is none.
    fn name(&self) -> String;
    fn post(&self, path: &str, body: &str) -> Sent;
}

struct Service(PathBuf);

impl Service {
    fn bases(&self) -> Vec<String> {
        SignedUpdater::new(config(&self.0), Box::new(Https::new()), Box::new(|| {})).addresses()
    }
}

impl Inbox for Service {
    fn name(&self) -> String {
        let first = self.bases().into_iter().next().unwrap_or_default();
        let host = first.split_once("://").map_or("", |(_, rest)| rest);
        host.split('/').next().unwrap_or("").into()
    }
    /// A refusal counts for all addresses: behind them is the same service.
    fn post(&self, path: &str, body: &str) -> Sent {
        let mut http = Https::new();
        let answers = self.bases().into_iter().map(|b| http.post(&format!("{b}{path}"), body));
        answers.into_iter().find(|a| *a != Sent::Failed).unwrap_or(Sent::Failed)
    }
}

impl Fetch for Https {
    fn open(&mut self, url: &str) -> Result<Box<dyn Read>, Say> {
        let response = self.0.get(url).call().map_err(|e| {
            log::warn!("update server: {e}");
            if matches!(e, ureq::Error::StatusCode(403 | 404)) {
                return say!(de: "Für diesen Rahmen ist noch keine neue Version veröffentlicht.", en: "No new version has been released for this frame yet.");
            }
            say!(de: "Der Updateserver ist gerade nicht erreichbar.", en: "The update server can’t be reached right now.")
        })?;
        Ok(Box::new(response.into_body().into_reader()))
    }
}

/// Für den Durchlauf am Rechner (`packaging/test/`): eigener Schlüssel und
/// eigene Adressen, auch ohne TLS. Gibt es nur in Entwicklungsbauten;
/// `check_elf.py` sucht zusätzlich nach den Namen.
#[cfg(feature = "updatetest")]
mod testweg {
    #[cfg(any(feature = "betrieb", not(debug_assertions)))]
    compile_error!("updatetest must never end up in a build for frames.");

    fn key() -> Option<[u8; 32]> {
        let hex = std::env::var("EINK_TEST_UPDATE_KEY").ok()?;
        let bytes: Option<Vec<u8>> = (0..32).map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).collect();
        bytes?.try_into().ok()
    }

    fn list(name: &str) -> Vec<String> {
        let value = std::env::var(name).unwrap_or_default();
        value.split(',').filter(|a| !a.is_empty()).map(String::from).collect()
    }

    /// Ersetzt Schlüssel und Adressen; ohne gesetzte Variablen bleibt alles aus.
    pub fn apply(config: &mut eink_device::update::Config) {
        config.keys = key().into_iter().collect();
        config.updates = list("EINK_TEST_UPDATE_ADDRESSES");
        config.mirrors = list("EINK_TEST_UPDATE_MIRRORS");
        if config.app.is_empty() {
            (config.app, config.component) = ("eink".into(), "device".into());
        }
        config.insecure = true;
    }

    pub fn configured() -> bool {
        key().is_some() && !list("EINK_TEST_UPDATE_ADDRESSES").is_empty()
    }
}

/// App, Teil, Startadressen und Root-Schlüssel, beim Bau aus der Datei in
/// `EINK_UPDATE_CONFIG` eingesetzt (`build.rs`). Sie stehen nur hier im
/// Endprogramm: Ein Wechsel baut die übrigen Crates nicht neu. Ohne die Datei
/// sucht und installiert der Rahmen keine Updates und meldet nichts.
mod built_in {
    include!(concat!(env!("OUT_DIR"), "/update_config.rs"));
}

/// Ob dieses Programm Updates finden kann.
pub fn configured() -> bool {
    std::hint::black_box(built_in::KEY_LIST);
    !std::hint::black_box(built_in::KEYS).is_empty() && !built_in::UPDATES.is_empty()
}

fn config(root: &Path) -> Config {
    let own = |l: &[&str]| l.iter().map(|s| (*s).to_string()).collect();
    #[allow(unused_mut)]
    let mut c = Config {
        app: built_in::APP.into(),
        component: built_in::COMPONENT.into(),
        keys: std::hint::black_box(built_in::KEYS).to_vec(),
        updates: own(built_in::UPDATES),
        mirrors: own(built_in::MIRRORS),
        ..Config::new(root, eink_core::VERSION)
    };
    #[cfg(feature = "updatetest")]
    testweg::apply(&mut c);
    c
}

type Progress = Box<dyn FnMut(Step) + Send>;
type Make = Box<dyn Fn(&Path, UpdateChannel, Progress) -> Box<dyn Updater> + Send + Sync>;

/// Ohne eingebaute Schlüssel und Adressen findet er nie etwas.
fn signed(root: &Path, channel: UpdateChannel, mut progress: Progress, restart: Box<dyn FnMut() + Send>) -> SignedUpdater {
    let mut config = config(root);
    if channel == UpdateChannel::Preview {
        config = config.preview();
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
    u.by_hand();
    u.clock_reliable(from_network(&eink_core::clock::SystemClock::new()));
    let Some(info) = u.check().map_err(|e| e.en)? else { return Ok(None) };
    u.install(&info).map_err(|e| e.en)?;
    Ok(Some(info.version))
}

/// `eink released`: whether this very program has been released and signed. The
/// scripts that switch a frame over ask this before they install it.
pub fn released() -> Result<(), String> {
    if !configured() && cfg!(not(feature = "updatetest")) {
        return Err("this version doesn’t update itself".into());
    }
    let dir = std::env::temp_dir().join(format!("eink-released-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let ask = |channel| {
        let mut c = config(&dir);
        c.current = "0.0.0-dev".into();
        if channel == UpdateChannel::Preview {
            c = c.preview();
        }
        let mut u = SignedUpdater::new(c, Box::new(Https::new()), Box::new(|| {}));
        u.by_hand();
        u.clock_reliable(from_network(&eink_core::clock::SystemClock::new()));
        u.released(eink_core::VERSION, &std::env::current_exe().map_err(|e| Say::name(e.to_string()))?)
    };
    let done = ask(UpdateChannel::Stable).or_else(|first| ask(UpdateChannel::Preview).map_err(|_| first));
    let _ = std::fs::remove_dir_all(&dir);
    done.map_err(|e| e.en)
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
    inbox: Box<dyn Inbox>,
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
        let enabled = configured();
        #[cfg(feature = "updatetest")]
        let enabled = testweg::configured();
        Self::with(root(), store, clock, seed, enabled, make, Box::new(Service(root())), own)
    }

    /// Mit eigenem Updater und Empfänger, für Tests.
    #[allow(clippy::too_many_arguments)]
    pub fn with(root: PathBuf, store: Store, clock: Arc<dyn Clock>, seed: u64, enabled: bool, make: Make, inbox: Box<dyn Inbox>, own: Own) -> Arc<Self> {
        Arc::new(Updates { root, store, clock, seed, enabled, make, inbox, own, job: Mutex::default(), view: Mutex::default() })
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
        let mut u = (self.make)(&self.root, self.store.prefs().update_channel, Box::new(progress));
        u.clock_reliable(from_network(&*self.clock));
        u
    }

    fn seen(&self) -> Option<Seen> {
        Seen::parse(&std::fs::read_to_string(self.root.join("seen")).ok()?)
    }

    fn failed(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.root.join("failed")).unwrap_or_default();
        let fits = |v: &&str| valid_version(v) && newer(v, eink_core::VERSION);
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

    fn next_try(&self, seen: &Seen, channel: UpdateChannel, urgent: bool) -> Option<Timestamp> {
        let now = self.clock.now();
        let from = if urgent { now.as_second() } else { rollout::from(seen, now.as_second(), channel, self.seed, self.running_since()) };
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
            self.enabled && valid_version(&s.version) && newer(&s.version, eink_core::VERSION) && !failed.contains(&s.version)
        });
        let v = lock(&self.view);
        let notes = v.found.as_ref().filter(|f| seen.as_ref().is_some_and(|s| s.version == f.version));
        UpdateStatus {
            current: eink_core::VERSION.into(),
            notes: notes.map(|f| by_language(&f.notes)).unwrap_or_default(),
            state: v.state.unwrap_or("idle").into(),
            error: v.error.clone(),
            enabled: self.enabled,
            service: if self.enabled { self.inbox.name() } else { String::new() },
            auto: p.auto_update,
            channel: p.update_channel,
            last_check: mtime(&self.root.join("checked")),
            next_try: seen.as_ref().filter(|_| p.auto_update).and_then(|s| self.next_try(s, p.update_channel, notes.is_some_and(|f| f.urgent))),
            available: seen.map(|s| s.version),
            failed,
            history: self.history(),
        }
    }

    /// Fragt den Server und merkt sich, seit wann es die Version gibt.
    fn look(self: &Arc<Self>, by_hand: bool) -> Result<Option<UpdateInfo>, Say> {
        let mut updater = self.updater();
        if by_hand {
            updater.by_hand();
        }
        let found = updater.check()?;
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
            self.look(true).map_err(|e| PortError::new(502, "update_failed", e))?;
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
            let info = known.map_or_else(|| me.look(true), |i| Ok(Some(i)));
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
        let done = self.look(false).and_then(|found| {
            let (Some(info), Some(seen)) = (found, self.seen()) else { return Ok(()) };
            let now = self.clock.now().as_second();
            // Sicherheit und abgelaufene Frist warten nicht.
            if info.urgent || rollout::due(&seen, now, p.update_channel, self.seed, self.running_since()) {
                self.apply(&info)?;
            }
            Ok(())
        });
        if let Err(e) = done {
            log::warn!("nightly update: {}", e.en);
        }
    }

    /// Since when the hint about reporting can be seen, as long as nobody
    /// decided: this program runs, is set up and online. Lies with the data, so
    /// it survives updates and goes with a factory reset. Any decision ends it.
    /// Crashes on the first day are never reported.
    fn hint(&self) -> Option<i64> {
        if !self.enabled || !from_network(&*self.clock) {
            return None;
        }
        let file = self.store.dir().join("usage-notice");
        let ready = self.store.raw_settings().setup_completed || self.store.auth_hash().is_some();
        if !ready || self.store.prefs().usage_reports.is_some() {
            let _ = std::fs::remove_file(file);
            return None;
        }
        let now = self.clock.now().as_second();
        let noted = std::fs::read_to_string(&file).ok().and_then(|t| t.trim().parse().ok()).filter(|t| (1..=now).contains(t));
        if noted.is_none() {
            if let Err(e) = write_file(&file, now.to_string().as_bytes()) {
                log::warn!("usage-notice: {e}");
                return None;
            }
        }
        let since = noted.unwrap_or(now);
        if now - since < report::WAIT {
            report::take_places();
        }
        Some(since)
    }

    /// Counts and errors, unless switched off, and only from a program that
    /// knows the update service. A failed attempt is not repeated before tomorrow.
    fn report(&self, hint: Option<i64>) {
        if !self.enabled {
            return;
        }
        let p = self.store.prefs();
        let old = report::read(&self.root);
        let history: Vec<i64> = self.history().iter().map(|h| h.installed_at.as_second()).collect();
        // Off: the places noted meanwhile go too.
        let places = report::take_places();
        let panel = self.store.panel_record().map(|r| r.display_type).unwrap_or_default();
        let facts = report::Facts {
            app: built_in::APP,
            component: built_in::COMPONENT,
            version: eink_core::VERSION,
            panel: &panel,
            pi: &crate::energy::model(Path::new("/")),
            history: &history,
            failed: &self.failed(),
            places: &places,
        };
        let now = self.clock.now().as_second();
        let (messages, new) = report::today(&Basis::of(&p, hint, now), &old, now, &facts);
        // Before sending: a restart in between must not report twice a day.
        report::save(&self.root, &old, &new);
        let after = report::send(messages, &new, &mut |path, body| self.inbox.post(path, body));
        report::save(&self.root, &new, &after);
    }

    /// Ein Schritt der Automatik: vielleicht nachsehen, dann so lange schlafen.
    /// `last` ist der letzte Blick auf der Uhr, die nie zurückspringt.
    pub fn step(self: &Arc<Self>, last: &mut Option<Duration>) -> Duration {
        const HOUR: Duration = Duration::from_secs(3600);
        if !self.clock.synced() || self.own.offline() {
            return HOUR;
        }
        let hint = self.hint();
        let (slot, tz) = self.night();
        let minute = minute_of(&self.clock.now().to_zoned(tz));
        let mono = self.clock.mono();
        if rollout::tonight(slot, minute) && last.is_none_or(|l| mono.saturating_sub(l) > 12 * HOUR) {
            *last = Some(mono);
            self.tonight();
            self.report(hint);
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

/// Release notes are one text, German first. A line that holds only `---`
/// separates the English part; without it both languages see everything.
pub fn by_language(notes: &str) -> Say {
    let lines: Vec<&str> = notes.lines().collect();
    let part = |l: &[&str]| l.join("\n").trim().to_string();
    match lines.iter().position(|l| l.trim() == "---") {
        Some(at) if !part(&lines[..at]).is_empty() && !part(&lines[at + 1..]).is_empty() => Say { de: part(&lines[..at]), en: part(&lines[at + 1..]) },
        _ => part(&lines).into(),
    }
}

/// The time of a phone runs the display, but proves nothing about a release.
fn from_network(clock: &dyn Clock) -> bool {
    clock.synced() && !clock.from_phone()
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

#[cfg(test)]
mod tests {
    /// Without the file named in EINK_UPDATE_CONFIG the program knows nobody to ask.
    #[test]
    #[cfg(not(feature = "updatetest"))]
    fn a_plain_build_knows_no_address() {
        if option_env!("EINK_UPDATE_CONFIG").is_none() {
            assert!(!super::configured());
            let c = super::config(std::path::Path::new("/nowhere"));
            assert!(c.keys.is_empty() && c.updates.is_empty() && c.mirrors.is_empty());
        }
    }
}
