//! Attrappe des Helfers: verhält sich wie `eink-fernzugriff`, ohne Pi und Netz.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use eink_core::RemoteProvider;

use super::{Helper, Interface, Job, Task};

#[derive(Default)]
pub struct State {
    pub available: bool,
    pub files: HashMap<String, String>,
    pub interfaces: Vec<Interface>,
    /// Gelaufene Aufträge samt Angaben.
    pub runs: Vec<(&'static str, Option<String>)>,
    /// So oft wurde nach dem Zustand gefragt.
    pub asked: u32,
    pub request: Option<String>,
    /// So geht der genannte Auftrag schief.
    pub fail: HashMap<&'static str, &'static str>,
    /// Der Helfer lässt sich nicht starten.
    pub refuse: bool,
    /// Beim Verbinden mit diesem Link warten, bis [`FakeHelper::proceed`] kommt.
    pub login: Option<String>,
    go: bool,
    stopped: bool,
}

#[derive(Clone, Default)]
pub struct FakeHelper(Arc<(Mutex<State>, Condvar)>);

impl FakeHelper {
    pub fn new() -> Self {
        let me = Self::default();
        me.edit(|s| s.available = true);
        me
    }

    pub fn edit<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.0 .0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn proceed(&self) {
        self.edit(|s| s.go = true);
        self.0 .1.notify_all();
    }

    /// Schreibt den Zustand so, wie der Helfer ihn meldet.
    pub fn set(&self, p: RemoteProvider, who: &str, connected: bool) {
        self.edit(|s| install(s, p, who, connected));
    }

    fn wait(&self) -> bool {
        let state = self.0 .0.lock().unwrap_or_else(PoisonError::into_inner);
        let done = self.0 .1.wait_timeout_while(state, Duration::from_secs(60), |s| !s.go && !s.stopped);
        let (mut state, _) = done.unwrap_or_else(PoisonError::into_inner);
        state.go = false;
        !std::mem::take(&mut state.stopped)
    }
}

fn install(s: &mut State, p: RemoteProvider, who: &str, connected: bool) {
    let name = super::name(p);
    let mut status = format!("{name}={who}\n");
    let json = match p {
        RemoteProvider::Netbird => format!(
            r#"{{"daemonStatus":"{}","netbirdIp":"100.90.1.2/16","fqdn":"kueche.netbird.cloud"}}"#,
            if connected { "Connected" } else { "Idle" }
        ),
        RemoteProvider::Tailscale => format!(
            r#"{{"BackendState":"{}","Self":{{"DNSName":"kueche.tail1234.ts.net.","TailscaleIPs":["100.90.1.2"],"KeyExpiry":"2027-06-23T10:00:00Z"}}}}"#,
            if connected { "Running" } else { "Stopped" }
        ),
        RemoteProvider::Wireguard => {
            if connected {
                status += "wireguard_aktiv=activated\nwireguard_adresse=10.8.0.2/24\nwireguard_empfangen=92\n";
            }
            String::new()
        }
    };
    s.files.insert("status".into(), status);
    s.files.insert(format!("{name}.json"), json);
}

impl Helper for FakeHelper {
    fn available(&self) -> bool {
        self.edit(|s| s.available)
    }

    fn run(&self, job: Job) -> io::Result<()> {
        let Job::Change(p, task) = job else {
            self.edit(|s| s.asked += 1);
            return Ok(());
        };
        let name = job.name();
        let login = self.edit(|s| {
            if s.refuse {
                return Err(io::Error::other("abgelehnt"));
            }
            let given = s.request.take();
            s.runs.push((name, given));
            let login = s.login.clone().filter(|_| task == Task::Connect);
            if let Some(url) = &login {
                s.files.insert("job".into(), format!("auftrag={name}\nphase=anmelden\nurl={url}\n"));
            }
            Ok(login)
        })?;
        let stopped = login.is_some() && !self.wait();
        self.edit(|s| {
            let code = if stopped { Some("cancelled") } else { s.fail.get(name).copied() };
            if let Some(code) = code {
                s.files.insert("job".into(), format!("auftrag={name}\nphase=fertig\nergebnis=fehler\ncode={code}\n"));
                return;
            }
            s.files.insert("job".into(), format!("auftrag={name}\nphase=fertig\nergebnis=ok\n"));
            match task {
                Task::Install | Task::Disconnect => install(s, p, "eigen", false),
                Task::Connect => install(s, p, "eigen", true),
                Task::Remove => {
                    s.files.remove("status");
                }
            }
        });
        Ok(())
    }

    fn stop(&self, _: Job) {
        self.edit(|s| s.stopped = true);
        self.0 .1.notify_all();
    }

    fn request(&self, text: Option<&str>) -> io::Result<()> {
        self.edit(|s| s.request = text.map(Into::into));
        Ok(())
    }

    fn read(&self, file: &str) -> Option<String> {
        self.edit(|s| s.files.get(file).cloned())
    }

    fn interfaces(&self) -> Vec<Interface> {
        self.edit(|s| s.interfaces.clone())
    }
}
