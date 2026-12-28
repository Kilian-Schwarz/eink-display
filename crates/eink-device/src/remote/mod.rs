//! Fernzugriff: NetBird, Tailscale oder WireGuard hinter einer Schnittstelle.
//!
//! Der Webdienst läuft nicht als root. Alles, was Rechte braucht, erledigt
//! `eink-fernzugriff` (`packaging/fernzugriff/`), gestartet über eine von zwölf
//! festen systemd-Einheiten ([`Job`]). Angaben gehen als geprüfte Datei hinüber,
//! nie als Argument.

pub mod fake;
pub mod net;
mod netbird;
mod systemd;
mod tailscale;
mod wireguard;

use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eink_core::ports::PortError;
use eink_core::{say, RemotePort, RemoteProblem, RemoteProvider, RemoteRequest, RemoteState, RemoteStatus, Say};

pub use net::Interface;
pub use systemd::Systemd;

/// So lange gilt ein Zustand, bevor der Helfer wieder gefragt wird. Jede Frage
/// weckt systemd, D-Bus und polkit, darum auch bei mehreren offenen Browsern
/// höchstens alle zehn Sekunden.
const FRESH: Duration = Duration::from_secs(10);
const NAMES: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Install,
    Connect,
    Disconnect,
    Remove,
}

/// Die einzigen Aufträge, die es gibt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Status,
    Change(RemoteProvider, Task),
}

impl Job {
    pub fn name(self) -> &'static str {
        use RemoteProvider::*;
        use Task::*;
        match self {
            Job::Status => "status",
            Job::Change(Netbird, Install) => "netbird-install",
            Job::Change(Netbird, Connect) => "netbird-connect",
            Job::Change(Netbird, Disconnect) => "netbird-disconnect",
            Job::Change(Netbird, Remove) => "netbird-remove",
            Job::Change(Tailscale, Install) => "tailscale-install",
            Job::Change(Tailscale, Connect) => "tailscale-connect",
            Job::Change(Tailscale, Disconnect) => "tailscale-disconnect",
            Job::Change(Tailscale, Remove) => "tailscale-remove",
            // Steckt schon im System, es gibt nichts zu installieren.
            Job::Change(Wireguard, Install | Connect) => "wireguard-connect",
            Job::Change(Wireguard, Disconnect) => "wireguard-disconnect",
            Job::Change(Wireguard, Remove) => "wireguard-remove",
        }
    }
}

/// Verbindung zum Helfer. Echt: [`Systemd`], Attrappe: [`fake::FakeHelper`].
pub trait Helper: Send + Sync {
    fn available(&self) -> bool;
    /// Blockiert bis zum Ende. `Err` nur, wenn der Auftrag gar nicht lief; wie
    /// er ausging, steht in der Datei `job`.
    fn run(&self, job: Job) -> io::Result<()>;
    /// Bricht einen laufenden Auftrag ab.
    fn stop(&self, job: Job);
    /// Angaben für den nächsten Auftrag; `None` löscht sie.
    fn request(&self, text: Option<&str>) -> io::Result<()>;
    /// `job`, `status`, `netbird.json` oder `tailscale.json`.
    fn read(&self, file: &str) -> Option<String>;
    fn interfaces(&self) -> Vec<Interface>;
}

/// Was ein Anbieter an Eigenem mitbringt.
trait Provider: Sync {
    fn id(&self) -> RemoteProvider;
    /// Prüft die Angaben und macht daraus die Datei für den Helfer.
    fn request(&self, r: &RemoteRequest, lan: &[Interface]) -> Result<String, PortError>;
    /// Liest den Zustand aus den Dateien des Helfers.
    fn read(&self, helper: &dyn Helper, status: &Fields, out: &mut RemoteStatus);
}

const PROVIDERS: [&dyn Provider; 3] = [&netbird::Netbird, &tailscale::Tailscale, &wireguard::Wireguard];

fn provider(id: RemoteProvider) -> &'static dyn Provider {
    match id {
        RemoteProvider::Netbird => &netbird::Netbird,
        RemoteProvider::Tailscale => &tailscale::Tailscale,
        RemoteProvider::Wireguard => &wireguard::Wireguard,
    }
}

/// Zeilen `name=wert`.
struct Fields(HashMap<String, String>);

impl Fields {
    fn parse(text: &str) -> Self {
        Fields(text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.into(), v.into())).collect())
    }

    fn get(&self, key: &str) -> &str {
        self.0.get(key).map_or("", String::as_str)
    }
}

pub(crate) fn invalid(message: Say) -> PortError {
    PortError::new(400, "invalid", message)
}

fn busy() -> PortError {
    PortError::new(409, "busy", say!(de: "Es läuft noch ein Auftrag. Warte, bis er fertig ist.", en: "Another task is still running. Wait until it’s done."))
}

/// Eigener Server: nur https, nur harmlose Zeichen.
fn check_server(server: &str) -> Result<&str, PortError> {
    let server = server.trim().trim_end_matches('/');
    if server.is_empty() {
        return Ok("");
    }
    let bad = || invalid(say!(de: "Die Adresse des Servers beginnt mit https:// und enthält nur Buchstaben, Ziffern, Punkte und Striche.", en: "The server address starts with https:// and contains only letters, numbers, dots and hyphens."));
    let rest = server.strip_prefix("https://").ok_or_else(bad)?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = host.split_once(':').map_or((host, None), |(h, p)| (h, Some(p)));
    let label = |l: &str| {
        !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let ok = server.len() <= 200
        && host.split('.').all(label)
        && port.is_none_or(|p| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|p| p > 0))
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b));
    if ok { Ok(server) } else { Err(bad()) }
}

fn check_key(key: &str) -> Result<&str, PortError> {
    let key = key.trim();
    let ok = key.is_empty()
        || ((8..=256).contains(&key.len())
            && key.as_bytes()[0].is_ascii_alphanumeric()
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)));
    if ok { Ok(key) } else { Err(invalid(say!(de: "Das ist kein Schlüssel. Kopiere ihn vollständig und ohne Leerzeichen.", en: "That isn’t a key. Copy all of it, without spaces."))) }
}

fn request_text(r: &RemoteRequest) -> Result<String, PortError> {
    let mut text = format!("name={}\n", crate::identity::hostname(&r.name).unwrap_or_else(|| "eink".into()));
    for (name, value) in [("server", check_server(&r.server)?), ("key", check_key(&r.key)?)] {
        if !value.is_empty() {
            text += &format!("{name}={value}\n");
        }
    }
    Ok(text)
}

fn explain(code: &str) -> Say {
    match code {
        "no_internet" => say!(de: "Der Anbieter war nicht erreichbar. Prüfe, ob dein Internet geht, und versuche es noch einmal.", en: "The provider couldn’t be reached. Check that your internet works and try again."),
        "signature" => say!(de: "Das Programm des Anbieters ließ sich nicht als echt bestätigen und wurde nicht installiert. Versuche es in ein paar Tagen wieder.", en: "The provider’s program couldn’t be confirmed as genuine and wasn’t installed. Try again in a few days."),
        "clock" => say!(de: "Der Rahmen kennt die Uhrzeit noch nicht. Warte ein paar Minuten und versuche es noch einmal.", en: "The frame doesn’t know the time yet. Wait a few minutes and try again."),
        "space" => say!(de: "Auf der Speicherkarte ist zu wenig Platz. Lösche Fotos, leere den Papierkorb und versuche es noch einmal.", en: "There isn’t enough space on the memory card. Delete some photos, empty the trash and try again."),
        "install_failed" => say!(de: "Die Installation wurde nicht fertig und ist zurückgenommen. Versuche es noch einmal.", en: "The installation didn’t finish and has been undone. Try again."),
        "unsupported" => say!(de: "Das System dieses Rahmens wird vom Anbieter nicht unterstützt.", en: "The provider doesn’t support this frame’s system."),
        "bad_key" => say!(de: "Der Schlüssel stimmt nicht. Erstelle beim Anbieter einen neuen und kopiere ihn vollständig.", en: "That key doesn’t work. Create a new one with the provider and copy all of it."),
        "key_expired" => say!(de: "Der Schlüssel ist abgelaufen oder schon verbraucht. Erstelle beim Anbieter einen neuen.", en: "The key has expired or was already used. Create a new one with the provider."),
        "no_answer" => say!(de: "Der Anbieter hat nicht geantwortet. Prüfe dein Internet und, falls angegeben, die Adresse deines Servers.", en: "The provider didn’t answer. Check your internet and, if you entered one, your server address."),
        "login_timeout" => say!(de: "Die Anmeldung wurde nicht abgeschlossen. Starte sie noch einmal, der Link gilt 10 Minuten.", en: "The sign-in wasn’t finished. Start it again; the link works for 10 minutes."),
        "clash" => say!(de: "Dein Heimnetz benutzt dieselben Adressen wie dieses VPN. Nimm WireGuard oder ändere den Adressbereich im Router.", en: "Your home network uses the same addresses as this VPN. Use WireGuard, or change the address range on your router."),
        "network" => say!(de: "Mit der Verbindung war der Rahmen im Heimnetz gestört. Sie wurde wieder getrennt, zu Hause geht alles wie vorher.", en: "The connection disrupted the frame on your home network. It was disconnected again, and everything at home works as before."),
        "interrupted" => say!(de: "Beim Verbinden fiel der Strom aus. Zur Sicherheit ist der Fernzugriff aus. Verbinde ihn noch einmal.", en: "The power went out while connecting. To be safe, remote access is off. Connect it again."),
        "bad_config" => say!(de: "Mit dieser WireGuard-Datei klappt es nicht. Erstelle sie neu und wähle sie noch einmal aus.", en: "This WireGuard file doesn’t work. Create it again and choose it once more."),
        "foreign" => say!(de: "Dieser Zugang wurde von Hand eingerichtet. Der Rahmen ändert ihn nicht.", en: "This access was set up by hand. The frame won’t change it."),
        "other" => say!(de: "Auf dem Rahmen ist schon ein anderer Fernzugriff eingerichtet.", en: "Another kind of remote access is already set up on the frame."),
        "remove_failed" => say!(de: "Das Entfernen wurde nicht fertig. Versuche es noch einmal.", en: "Removing it didn’t finish. Try again."),
        _ => say!(de: "Das hat nicht geklappt. Starte den Rahmen neu und versuche es noch einmal.", en: "That didn’t work. Restart the frame and try again."),
    }
}

#[derive(Default)]
struct Inner {
    running: Option<Job>,
    /// Weitere Aufträge der Kette nicht mehr beginnen.
    cancelled: bool,
    seen: Option<(Instant, RemoteStatus)>,
    names: Vec<String>,
    /// Der letzte Auftrag ließ sich gar nicht starten.
    refused: bool,
    asked: Option<Instant>,
    /// Zahl der beendeten Aufträge: Eine Antwort von davor gilt nicht mehr.
    done: u32,
}

struct Shared {
    helper: Box<dyn Helper>,
    inner: Mutex<Inner>,
    /// Nur eine Zustandsabfrage zugleich.
    asking: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
pub struct Remote(Arc<Shared>);

impl Remote {
    pub fn new(helper: Box<dyn Helper>) -> Self {
        Remote(Arc::new(Shared { helper, inner: Mutex::default(), asking: Mutex::new(()) }))
    }

    /// Echter Rahmen; `runtime` ist `/run/eink`.
    pub fn system(runtime: &std::path::Path) -> Self {
        Self::new(Box::new(Systemd::new(runtime)))
    }

    fn progress(&self, out: &mut RemoteStatus) {
        let job = Fields::parse(&self.0.helper.read("job").unwrap_or_default());
        out.state = RemoteState::Working;
        // Das Ergebnis des vorigen Auftrags, der neue hat noch nichts gemeldet.
        if !job.get("ergebnis").is_empty() {
            return;
        }
        let step = match job.get("phase") {
            "laden" => "loading",
            "installieren" => "installing",
            "pruefen" => "checking",
            "entfernen" => "removing",
            "trennen" => "disconnecting",
            "anmelden" => {
                let url = job.get("url");
                if url.starts_with("https://") {
                    out.state = RemoteState::Login;
                    out.login_url = Some(url.into());
                }
                "connecting"
            }
            _ => "connecting",
        };
        out.step = Some(step.into());
    }

    fn fetch(&self) -> RemoteStatus {
        let helper = &*self.0.helper;
        let mut out = RemoteStatus { available: helper.available(), ..RemoteStatus::default() };
        if let Err(e) = helper.run(Job::Status) {
            log::warn!("remote access: state unreadable: {e}");
        }
        let status = Fields::parse(&helper.read("status").unwrap_or_default());
        for p in PROVIDERS {
            let id = name(p.id());
            let who = status.get(id);
            if who.is_empty() || who == "fehlt" {
                continue;
            }
            out.provider = Some(p.id());
            out.managed = who == "eigen";
            out.state = RemoteState::Off;
            p.read(helper, &status, &mut out);
            break;
        }
        // Ohne Helfer (Bestandsrahmen) bleibt die Netzwerkkarte als Beleg.
        if out.state == RemoteState::None || (out.address.is_none() && !out.managed) {
            for i in helper.interfaces() {
                let id = match () {
                    () if i.name.starts_with("wt") => RemoteProvider::Netbird,
                    () if i.name.starts_with("tailscale") => RemoteProvider::Tailscale,
                    () => continue,
                };
                if out.provider.is_none_or(|p| p == id) && i.address.is_ipv4() {
                    out.provider = Some(id);
                    out.address = Some(i.address);
                    out.state = RemoteState::Connected;
                }
            }
        }
        let job = Fields::parse(&helper.read("job").unwrap_or_default());
        if lock(&self.0.inner).refused {
            out.problem = Some(RemoteProblem { code: "refused".into(), message: explain("refused") });
        } else if job.get("ergebnis") == "fehler" && out.state != RemoteState::Connected {
            let code = job.get("code");
            if code != "cancelled" {
                out.problem = Some(RemoteProblem { code: code.into(), message: explain(code) });
            }
        }
        out
    }

    fn refresh(&self, max_age: Duration) -> RemoteStatus {
        let _one = lock(&self.0.asking);
        if let Some((at, seen)) = &lock(&self.0.inner).seen {
            if at.elapsed() < max_age {
                return seen.clone();
            }
        }
        let done = lock(&self.0.inner).done;
        let now = self.fetch();
        let mut inner = lock(&self.0.inner);
        if inner.done == done {
            inner.names = now.name.iter().cloned().collect();
            inner.seen = Some((Instant::now(), now.clone()));
        }
        now
    }

    /// Führt die Aufträge nacheinander aus; der erste Fehlschlag beendet sie.
    fn start(&self, jobs: Vec<Job>, request: Option<String>) -> Result<(), PortError> {
        {
            let mut inner = lock(&self.0.inner);
            if inner.running.is_some() {
                return Err(busy());
            }
            inner.running = jobs.first().copied();
            inner.cancelled = false;
            inner.refused = false;
        }
        let me = self.clone();
        let work = move || {
            let helper = &*me.0.helper;
            let last = jobs.len() - 1;
            for (i, job) in jobs.into_iter().enumerate() {
                {
                    let mut inner = lock(&me.0.inner);
                    if inner.cancelled {
                        break;
                    }
                    inner.running = Some(job);
                }
                // Der Schlüssel liegt erst dann im flüchtigen Speicher, wenn er
                // gebraucht wird, und der Helfer löscht ihn beim Lesen.
                let given = if i == last { request.as_deref() } else { None };
                let ran = helper.request(given).and_then(|()| helper.run(job));
                if let Err(e) = &ran {
                    log::error!("remote access: {} did not run: {e}", job.name());
                    lock(&me.0.inner).refused = true;
                }
                let result = Fields::parse(&helper.read("job").unwrap_or_default());
                if ran.is_err() || result.get("ergebnis") != "ok" {
                    break;
                }
            }
            let _ = helper.request(None);
            let mut inner = lock(&me.0.inner);
            inner.running = None;
            inner.seen = None;
            inner.done = inner.done.wrapping_add(1);
        };
        std::thread::Builder::new().name("remote".into()).spawn(work).map_err(|e| {
            log::error!("remote access: {e}");
            lock(&self.0.inner).running = None;
            PortError::unavailable()
        })?;
        Ok(())
    }

    fn managed(&self) -> Result<RemoteStatus, PortError> {
        if !self.0.helper.available() {
            return Err(PortError::new(409, "not_available", say!(de: "Dieser Rahmen kann den Fernzugriff nicht selbst einrichten.", en: "This frame can’t set up remote access by itself.")));
        }
        // Der gemerkte Zustand stammt noch von vor dem laufenden Auftrag.
        if lock(&self.0.inner).running.is_some() {
            return Err(busy());
        }
        let now = self.refresh(FRESH);
        if now.provider.is_some() && !now.managed {
            return Err(PortError::new(409, "foreign", explain("foreign")));
        }
        Ok(now)
    }
}

fn name(p: RemoteProvider) -> &'static str {
    match p {
        RemoteProvider::Netbird => "netbird",
        RemoteProvider::Tailscale => "tailscale",
        RemoteProvider::Wireguard => "wireguard",
    }
}

/// Gültiger Rechnername in Kleinbuchstaben, sonst nichts.
fn clean_name(name: &str) -> Option<String> {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let ok = name.len() <= 253
        && name.contains('.')
        && name.split('.').all(|l| {
            !l.is_empty() && !l.starts_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    ok.then_some(name)
}

impl RemotePort for Remote {
    fn over_tunnel(&self, local: IpAddr) -> bool {
        self.0.helper.interfaces().iter().any(|i| i.tunnel && i.address == local)
    }

    fn knows_host(&self, name: &str) -> bool {
        let name = name.trim_end_matches('.');
        lock(&self.0.inner).names.iter().any(|n| n.eq_ignore_ascii_case(name))
    }

    fn learn_names(&self) {
        {
            let mut inner = lock(&self.0.inner);
            if inner.asked.is_some_and(|at| at.elapsed() < NAMES) {
                return;
            }
            inner.asked = Some(Instant::now());
        }
        self.refresh(FRESH);
    }

    fn status(&self) -> Result<RemoteStatus, PortError> {
        let running = lock(&self.0.inner).running;
        if let Some(job) = running {
            let mut out = RemoteStatus { available: true, managed: true, ..RemoteStatus::default() };
            if let Job::Change(p, _) = job {
                out.provider = Some(p);
            }
            self.progress(&mut out);
            return Ok(out);
        }
        Ok(self.refresh(FRESH))
    }

    fn connect(&self, r: RemoteRequest) -> Result<(), PortError> {
        let now = self.managed()?;
        if now.provider.is_some_and(|p| p != r.provider) {
            return Err(PortError::new(409, "other", explain("other")));
        }
        let lan: Vec<_> = self.0.helper.interfaces().into_iter().filter(|i| !i.tunnel).collect();
        let text = provider(r.provider).request(&r, &lan)?;
        let mut jobs = vec![Job::Change(r.provider, Task::Connect)];
        if now.provider.is_none() && r.provider != RemoteProvider::Wireguard {
            jobs.insert(0, Job::Change(r.provider, Task::Install));
        }
        self.start(jobs, Some(text))
    }

    fn disconnect(&self) -> Result<(), PortError> {
        let running = {
            let mut inner = lock(&self.0.inner);
            match inner.running {
                Some(Job::Change(p, Task::Connect)) => {
                    inner.cancelled = true;
                    Some(Job::Change(p, Task::Connect))
                }
                // Wird nach der Installation wirksam; mittendrin bliebe Halbes.
                Some(Job::Change(_, Task::Install)) => {
                    inner.cancelled = true;
                    return Ok(());
                }
                Some(_) => return Err(busy()),
                None => None,
            }
        };
        if let Some(job) = running {
            self.0.helper.stop(job);
            return Ok(());
        }
        match self.managed()?.provider {
            Some(p) => self.start(vec![Job::Change(p, Task::Disconnect)], None),
            None => Ok(()),
        }
    }

    fn remove(&self) -> Result<(), PortError> {
        match self.managed()?.provider {
            Some(p) => self.start(vec![Job::Change(p, Task::Remove)], None),
            None => Ok(()),
        }
    }
}
