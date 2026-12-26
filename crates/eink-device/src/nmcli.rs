//! `NetControl` über das Programm `nmcli`.
//!
//! Annahmen über seine Ausgaben stammen aus den Quellen von NetworkManager
//! 1.42.4 (Bookworm) und 1.52.1 (Trixie), nicht vom Gerät. Drei davon prägen
//! den Code:
//!
//! - Namen von WLANs kommen als Hexzahlen (`SSID-HEX`). So stören weder
//!   Doppelpunkte noch Zeilenumbrüche noch fremde Zeichensätze.
//! - `LC_ALL=C.UTF-8`: englische Meldungen, aber Umlaute bleiben heil. Mit `C`
//!   ersetzt GLib sie.
//! - Bei falschem Passwort fragt NetworkManager erneut nach, und `nmcli`
//!   antwortet aus `passwd-file` endlos dasselbe. Deshalb liest [`Exec::watch`]
//!   die Zustände mit und bricht nach der zweiten Nachfrage ab.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eink_core::{ConnectError, Credentials, NetError, NetEvent, NetMode, NetStatus, Wifi};

use crate::identity::private_file;
use crate::netlink::Watch;
use crate::setup::{NEEDS_USER, WEP_ONLY, WPA3_ONLY};
use crate::{NetControl, Waker, HOTSPOT_IP};

/// Profil des Hotspots und des laufenden Versuchs. Beide verbinden nie von selbst.
const HOTSPOT: &str = "eink-hotspot";
const ATTEMPT: &str = "eink-neu";
const PSK: &str = "802-11-wireless-security.psk";
/// Gesamtdauer eines Verbindungsversuchs.
const CONNECT: u64 = 60;
const MAX_NETWORKS: usize = 40;
/// Liest dnsmasq bei jedem Start des Hotspots (`dhcp-optsfile`), und zwar ohne
/// root-Rechte: Die Datei muss für alle lesbar sein.
const DHCP: &str = "hotspot-dhcp";
/// Ohne Router und DNS nutzen Handys weiter ihr Mobilfunknetz. Android bekommt
/// beides, sonst nimmt es das WLAN womöglich nicht an.
const DHCP_OWN: &str = "tag:!android,option:router\ntag:!android,option:dns-server\n";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub code: i32,
    pub out: Vec<u8>,
    pub err: String,
}

/// Ausführung von `nmcli`, im Test durch Aufzeichnungen ersetzt.
pub trait Exec: Send {
    fn run(&mut self, args: &[OsString], limit: Duration) -> io::Result<Output>;
    /// Wie `run`, liest dabei die Zustände von `iface` mit. Sagt `stop` zu
    /// einer Zeile ja, wird abgebrochen: `None`.
    fn watch(
        &mut self,
        args: &[OsString],
        iface: &str,
        limit: Duration,
        stop: &mut dyn FnMut(&str) -> bool,
    ) -> io::Result<Option<Output>>;
    /// `iw dev <iface> station dump`; `None`, wenn es `iw` nicht gibt.
    fn stations(&mut self, iface: &str) -> Option<String>;
    fn pause(&mut self, d: Duration);
}

pub struct RealExec;

fn nmcli(args: &[OsString]) -> Command {
    let mut c = Command::new("nmcli");
    c.args(args)
        .env("LC_ALL", "C.UTF-8")
        .env_remove("LANGUAGE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}

/// Beendet das Programm auf jedem Weg aus der Funktion.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn drain(from: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = from.take(1 << 20).read_to_end(&mut all);
        let _ = tx.send(all);
    });
    rx
}

impl Exec for RealExec {
    fn run(&mut self, args: &[OsString], limit: Duration) -> io::Result<Output> {
        let mut never = |_: &str| false;
        execute(args, None, limit, &mut never)?.ok_or_else(|| io::ErrorKind::TimedOut.into())
    }

    fn watch(
        &mut self,
        args: &[OsString],
        iface: &str,
        limit: Duration,
        stop: &mut dyn FnMut(&str) -> bool,
    ) -> io::Result<Option<Output>> {
        execute(args, Some(iface), limit, stop)
    }

    fn stations(&mut self, iface: &str) -> Option<String> {
        ["iw", "/usr/sbin/iw"].iter().find_map(|program| {
            let out = Command::new(program)
                .args(["dev", iface, "station", "dump"])
                .stdin(Stdio::null())
                .output()
                .ok()?;
            out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
        })
    }

    fn pause(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

fn execute(
    args: &[OsString],
    iface: Option<&str>,
    limit: Duration,
    stop: &mut dyn FnMut(&str) -> bool,
) -> io::Result<Option<Output>> {
    let end = Instant::now() + limit;
    let (tx, lines) = mpsc::channel::<String>();
    let mut monitor = None;
    if let Some(iface) = iface {
        let mut child = Reaped(nmcli(&["device".into(), "monitor".into(), iface.into()]).spawn()?);
        if let Some(out) = child.0.stdout.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        return;
                    }
                }
            });
        }
        monitor = Some(child);
        // Der Beobachter muss vor dem ersten Zustandswechsel angemeldet sein.
        std::thread::sleep(Duration::from_millis(1500));
    }
    let mut child = Reaped(nmcli(args).spawn()?);
    let (Some(out), Some(err)) = (child.0.stdout.take(), child.0.stderr.take()) else {
        return Err(io::ErrorKind::BrokenPipe.into());
    };
    let (out, err) = (drain(out), drain(err));
    let slice = Duration::from_millis(if monitor.is_some() { 200 } else { 60_000 });
    let out = loop {
        while let Ok(line) = lines.try_recv() {
            if stop(&line) {
                return Ok(None);
            }
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match out.recv_timeout(left.min(slice)) {
            Ok(all) => break all,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break Vec::new(),
        }
    };
    // Letzte Zustände noch werten, sie kommen knapp vor dem Ende.
    while let Ok(line) = lines.try_recv() {
        if stop(&line) {
            return Ok(None);
        }
    }
    let err = err.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let code = child.0.wait()?.code().unwrap_or(-1);
    Ok(Some(Output { code, out, err: String::from_utf8_lossy(&err).into_owned() }))
}

/// Zerlegt eine Zeile von `nmcli -t`; `\:` und `\\` sind Zeichen, kein Trenner.
pub fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        let last = out.last_mut().expect("nie leer");
        match c {
            '\\' => last.extend(chars.next()),
            ':' => out.push(String::new()),
            _ => last.push(c),
        }
    }
    out
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub raw: Vec<u8>,
    pub signal: u8,
    /// Wie `nmcli` sie nennt: `WPA2 WPA3`, leer = offen.
    pub security: String,
    pub active: bool,
}

impl Seen {
    /// Zur Anzeige. Router mit alten Zeichensätzen liefern kein UTF-8.
    pub fn ssid(&self) -> String {
        match std::str::from_utf8(&self.raw) {
            Ok(s) => s.into(),
            Err(_) => self.raw.iter().map(|b| char::from(*b)).collect(),
        }
    }

    fn has(&self, word: &str) -> bool {
        self.security.split(' ').any(|w| w == word)
    }

    fn secured(&self) -> bool {
        !self.security.is_empty() && !self.has("OWE") && !self.has("OWE-TM")
    }
}

/// `-f ACTIVE,SSID-HEX,SIGNAL,SECURITY device wifi list`
pub fn parse_wifi(out: &str) -> Vec<Seen> {
    out.lines()
        .filter_map(|line| {
            let f = fields(line);
            let [active, ssid, signal, security] = f.as_slice() else { return None };
            let raw = unhex(ssid).filter(|r| r.iter().any(|b| *b != 0))?;
            Some(Seen {
                raw,
                signal: signal.trim().parse::<u8>().unwrap_or(0).min(100),
                security: security.trim().into(),
                active: active == "yes",
            })
        })
        .collect()
}

/// Ein Eintrag je Name, das stärkste Signal zuerst.
pub fn to_list(seen: &[Seen], own: Option<&str>) -> Vec<Wifi> {
    let mut list: Vec<Wifi> = Vec::new();
    for s in seen {
        let ssid = s.ssid();
        if own == Some(ssid.as_str()) {
            continue;
        }
        match list.iter_mut().find(|w| w.ssid == ssid) {
            Some(w) => {
                w.signal = w.signal.max(s.signal);
                w.secured |= s.secured();
            }
            None => list.push(Wifi { ssid, signal: s.signal, secured: s.secured() }),
        }
    }
    list.sort_by(|a, b| b.signal.cmp(&a.signal).then_with(|| a.ssid.cmp(&b.ssid)));
    list.truncate(MAX_NETWORKS);
    list
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Zahl aus `NMDeviceState`: 30 getrennt, 40..=90 im Aufbau, 100 verbunden.
    pub state: u32,
    pub connection: String,
    pub ip: Option<Ipv4Addr>,
}

/// `-f GENERAL.STATE,GENERAL.CONNECTION,IP4.ADDRESS device show <iface>`.
/// Mehrzeilig, hier maskiert `nmcli` Doppelpunkte nicht.
pub fn parse_device(out: &str) -> DeviceInfo {
    let mut d = DeviceInfo::default();
    for line in out.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        match key {
            "GENERAL.STATE" => {
                let digits: String = value.trim().chars().take_while(char::is_ascii_digit).collect();
                d.state = digits.parse().unwrap_or(0);
            }
            "GENERAL.CONNECTION" => d.connection = value.into(),
            _ if key.starts_with("IP4.ADDRESS") && d.ip.is_none() => {
                d.ip = value.trim().split('/').next().and_then(|a| a.parse().ok());
            }
            _ => {}
        }
    }
    d
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub uuid: String,
    pub used: u64,
    pub name: String,
}

/// `-f UUID,TYPE,TIMESTAMP,NAME connection show`: gespeicherte WLANs, zuletzt
/// benutzte zuerst, ohne die eigenen Hilfsprofile.
pub fn parse_profiles(out: &str) -> Vec<Profile> {
    let mut list: Vec<Profile> = out
        .lines()
        .filter_map(|line| {
            let f = fields(line);
            let [uuid, kind, used, name] = f.as_slice() else { return None };
            let wifi = matches!(kind.as_str(), "802-11-wireless" | "wifi");
            (wifi && name != HOTSPOT && name != ATTEMPT).then(|| Profile {
                uuid: uuid.clone(),
                used: used.trim().parse().unwrap_or(0),
                name: name.clone(),
            })
        })
        .collect();
    list.sort_by_key(|p| std::cmp::Reverse(p.used));
    list
}

/// Deutet die Fehlermeldung von `nmcli connection up`.
pub fn classify(code: i32, err: &str) -> ConnectError {
    let has = |parts: &[&str]| parts.iter().any(|p| err.contains(p));
    if has(&["Secrets were required", "secrets"]) {
        ConnectError::WrongPassword
    } else if has(&["network could not be found", "access point"]) {
        ConnectError::NotFound
    } else if has(&["IP configuration", "DHCP", "IP address"]) {
        ConnectError::NoAddress
    } else if code == 3 || has(&["Timeout expired", "supplicant"]) {
        ConnectError::Timeout
    } else {
        ConnectError::Other(brief(err))
    }
}

/// Erste Zeile fürs Protokoll. Die zweite nennt nur einen `journalctl`-Aufruf.
fn brief(err: &str) -> String {
    err.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("ohne Meldung").chars().take(200).collect()
}

/// Zählt, wie oft NetworkManager nach dem Passwort fragt. Die erste Frage ist
/// normal (das Profil enthält noch keins), jede weitere heißt abgelehnt.
#[derive(Default)]
pub struct Asked(u32);

impl Asked {
    /// Zeile von `nmcli device monitor`. `true` nach zwei Ablehnungen; eine
    /// allein kann auch schlechter Empfang sein.
    pub fn line(&mut self, line: &str) -> bool {
        if line.ends_with("connecting (need authentication)") {
            self.0 += 1;
        }
        self.0 >= 3
    }

    fn refused(&self) -> bool {
        self.0 >= 2
    }
}

/// Inhalt für `passwd-file`: Rückstriche maskieren, Leerzeichen am Rand als
/// Oktalzahl, sonst schneidet `nmcli` sie ab.
pub fn secret_line(password: &str) -> Option<String> {
    if password.chars().any(char::is_control) {
        return None;
    }
    let inner = password.trim_matches(' ');
    let lead = password.len() - password.trim_start_matches(' ').len();
    let trail = if inner.is_empty() { 0 } else { password.len() - lead - inner.len() };
    Some(format!(
        "{PSK}:{}{}{}\n",
        "\\040".repeat(lead),
        inner.replace('\\', "\\\\"),
        "\\040".repeat(trail)
    ))
}

/// Kanal 1, 6 oder 11, fest je Name. Ohne Angabe wählt NetworkManager nach dem
/// Namen aus 1, 6, 11 und 13 (`ensure_hotspot_frequency`); 13 sehen Geräte mit
/// amerikanischer Einstellung nicht, und Fassung 1.42 prüft nicht, ob der Rahmen
/// dort überhaupt senden darf.
pub fn hotspot_channel(ssid: &str) -> u8 {
    [1, 6, 11][ssid.bytes().fold(0usize, |h, b| (h * 31 + usize::from(b)) % 9973) % 3]
}

/// Datei mit dem Passwort, nur für den eigenen Benutzer, weg nach Gebrauch.
struct Secret(PathBuf);

impl Secret {
    fn new(dir: &Path, password: &str) -> io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let line = secret_line(password).ok_or(io::ErrorKind::InvalidInput)?;
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("eink-secret-{}-{n}", std::process::id()));
        // Rest eines getöteten Vorgängers mit derselben Prozessnummer.
        let _ = std::fs::remove_file(&path);
        let mut f = private_file(&path)?;
        let me = Secret(path);
        f.write_all(line.as_bytes())?;
        Ok(me)
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.0) {
            log::warn!("Passwortdatei nicht gelöscht: {e}");
        }
    }
}

pub struct NmCli<E: Exec = RealExec> {
    exec: E,
    iface: String,
    /// Flüchtiger Ordner für Passwortdateien, am Gerät unter `/run`.
    runtime: PathBuf,
    watch: Watch,
    /// Letzte Suche: Anzeigename zu echten Bytes und Verschlüsselung.
    seen: HashMap<String, Seen>,
    /// Hotspot-Profil, das schon angelegt ist.
    hotspot: Option<(String, String)>,
    radio_off: bool,
}

impl NmCli<RealExec> {
    /// `runtime`: `$RUNTIME_DIRECTORY` des Dienstes.
    pub fn new(iface: &str, runtime: &Path) -> io::Result<Self> {
        Self::with_exec(RealExec, iface, runtime)
    }
}

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

fn net_error(what: &str, o: &Output) -> NetError {
    NetError(format!("{what}: {} (Code {})", brief(&o.err), o.code))
}

impl<E: Exec> NmCli<E> {
    pub fn with_exec(exec: E, iface: &str, runtime: &Path) -> io::Result<Self> {
        Ok(NmCli {
            exec,
            iface: iface.into(),
            runtime: runtime.into(),
            watch: Watch::new(iface)?,
            seen: HashMap::new(),
            hotspot: None,
            radio_off: false,
        })
    }

    pub fn exec(&mut self) -> &mut E {
        &mut self.exec
    }

    fn raw(&mut self, list: &[&str], limit: u64) -> Result<Output, NetError> {
        let limit = Duration::from_secs(limit);
        self.exec.run(&args(list), limit).map_err(|e| NetError(format!("nmcli {}: {e}", list[0])))
    }

    fn ok(&mut self, what: &str, list: &[&str], limit: u64) -> Result<String, NetError> {
        let o = self.raw(list, limit)?;
        if o.code != 0 {
            return Err(net_error(what, &o));
        }
        Ok(String::from_utf8_lossy(&o.out).into_owned())
    }

    /// Nach [`NetControl::radio_off`] braucht die Karte einen Moment.
    fn radio_on(&mut self) {
        if !self.radio_off {
            return;
        }
        if let Err(e) = self.ok("Funk einschalten", &["radio", "wifi", "on"], 20) {
            log::warn!("{e}");
            return;
        }
        self.radio_off = false;
        let iface = self.iface.clone();
        for _ in 0..10 {
            // Ab 30 (getrennt) nimmt sie Aufträge an.
            if self.device(&iface).is_ok_and(|d| d.state >= 30) {
                break;
            }
            self.exec.pause(Duration::from_secs(1));
        }
    }

    fn write_dhcp(&self, own: bool) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let path = self.runtime.join(DHCP);
        let tmp = self.runtime.join("hotspot-dhcp.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut f = private_file(&tmp)?;
        f.write_all(if own { DHCP_OWN } else { "" }.as_bytes())?;
        f.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        std::fs::rename(&tmp, &path)
    }

    fn device(&mut self, iface: &str) -> Result<DeviceInfo, NetError> {
        let f = "GENERAL.STATE,GENERAL.CONNECTION,IP4.ADDRESS";
        self.ok("Zustand", &["-t", "-f", f, "device", "show", iface], 20).map(|o| parse_device(&o))
    }

    fn wifi_list(&mut self, rescan: bool) -> Result<Vec<Seen>, NetError> {
        let iface = self.iface.clone();
        let (rescan, limit) = if rescan { ("yes", 30) } else { ("no", 15) };
        let f = "ACTIVE,SSID-HEX,SIGNAL,SECURITY";
        let list = ["-t", "-f", f, "device", "wifi", "list", "ifname", &iface, "--rescan", rescan];
        let seen = parse_wifi(&self.ok("Suche", &list, limit)?);
        for s in &seen {
            let entry = self.seen.entry(s.ssid()).or_insert_with(|| s.clone());
            if s.signal >= entry.signal || rescan == "yes" {
                *entry = s.clone();
            }
        }
        Ok(seen)
    }

    fn fresh_scan(&mut self) -> Result<Vec<Seen>, NetError> {
        self.radio_on();
        self.seen.clear();
        let first = self.wifi_list(true)?;
        if !first.is_empty() {
            return Ok(first);
        }
        // Direkt nach dem Hotspot ist die erste Suche oft leer.
        self.exec.pause(Duration::from_secs(3));
        self.wifi_list(true)
    }

    fn profiles(&mut self) -> Result<Vec<Profile>, NetError> {
        let list = ["-t", "-f", "UUID,TYPE,TIMESTAMP,NAME", "connection", "show"];
        self.ok("Gespeicherte WLANs", &list, 20).map(|o| parse_profiles(&o))
    }

    /// Fehlt das Profil, ist das Ziel schon erreicht.
    fn delete(&mut self, name: &str) {
        if let Err(e) = self.raw(&["connection", "delete", "id", name], 20) {
            log::warn!("{e}");
        }
    }

    /// Adresse über WLAN oder, falls vorhanden, Kabel.
    fn reachable(&mut self) -> Result<Option<IpAddr>, NetError> {
        let iface = self.iface.clone();
        let d = self.device(&iface)?;
        if d.state == 100 && d.connection != HOTSPOT {
            if let Some(ip) = d.ip {
                return Ok(Some(ip.into()));
            }
        }
        Ok(self.cable()?.map(IpAddr::from))
    }

    fn cable(&mut self) -> Result<Option<Ipv4Addr>, NetError> {
        let out = self.ok("Geräte", &["-t", "-f", "DEVICE,TYPE,STATE", "device", "status"], 20)?;
        for line in out.lines() {
            let f = fields(line);
            if let [name, kind, state] = f.as_slice() {
                if kind == "ethernet" && state == "connected" {
                    return Ok(self.device(name)?.ip);
                }
            }
        }
        Ok(None)
    }

    fn up(&mut self, profile: &str, secret: Option<&Secret>, wait: u64, asked: &mut Asked) -> io::Result<Option<Output>> {
        let wait_s = wait.to_string();
        let iface = self.iface.clone();
        let mut list = args(&["-w", &wait_s, "connection", "up", "id", profile, "ifname", &iface]);
        if let Some(s) = secret {
            list.push("passwd-file".into());
            list.push(s.0.clone().into());
        }
        let limit = Duration::from_secs(wait + 10);
        self.exec.watch(&list, &iface, limit, &mut |line| asked.line(line))
    }

    fn attempt(&mut self, c: &Credentials) -> Result<IpAddr, ConnectError> {
        let other = |e: NetError| ConnectError::Other(e.0);
        let password = c.password.as_deref().filter(|p| !p.is_empty());
        if let Err(e) = self.fresh_scan() {
            log::warn!("{e}");
        }
        let seen = self.seen.get(&c.ssid).cloned();
        if let Some(s) = &seen {
            if s.has("802.1X") {
                return Err(ConnectError::Other(NEEDS_USER.into()));
            }
            if s.has("WEP") {
                return Err(ConnectError::Other(WEP_ONLY.into()));
            }
            if s.secured() && password.is_none() {
                return Err(ConnectError::WrongPassword);
            }
        }
        let ssid = seen.as_ref().map_or_else(|| c.ssid.clone().into_bytes(), |s| s.raw.clone());
        // Von Hand eingetippt und nicht gefunden: vielleicht verborgen.
        let hidden = if c.hidden || seen.is_none() { "yes" } else { "no" };
        let mut add = args(&[
            "connection", "add", "type", "wifi", "con-name", ATTEMPT, "ifname", "*",
            "autoconnect", "no", "ssid",
        ]);
        add.push(OsString::from_vec(ssid));
        add.extend(args(&[
            "802-11-wireless.hidden", hidden,
            // Ohne Adresse im Heimnetz wäre die Verbindung nutzlos.
            "ipv4.may-fail", "no",
            "ipv4.dhcp-timeout", "30",
            "connection.auth-retries", "2",
        ]));
        if password.is_some() {
            // `wpa-psk` nimmt auch WPA3, falls das Funkmodul es kann.
            add.extend(args(&["802-11-wireless-security.key-mgmt", "wpa-psk"]));
            // Sonst drückt NetworkManager nebenbei die WPS-Taste.
            add.extend(args(&["802-11-wireless-security.wps-method", "1"]));
        }
        let o = self.exec.run(&add, Duration::from_secs(20)).map_err(|e| ConnectError::Other(e.to_string()))?;
        if o.code != 0 {
            return Err(other(net_error("Profil anlegen", &o)));
        }
        let secret = password
            .map(|p| Secret::new(&self.runtime, p))
            .transpose()
            .map_err(|e| ConnectError::Other(format!("Passwortdatei: {e}")))?;
        let mut asked = Asked::default();
        let result = self.up(ATTEMPT, secret.as_ref(), CONNECT, &mut asked);
        drop(secret);
        let failed = match result {
            Ok(Some(o)) if o.code == 0 => None,
            Ok(None) => Some(ConnectError::WrongPassword),
            Ok(Some(o)) => match classify(o.code, &o.err) {
                ConnectError::Timeout if asked.refused() => Some(ConnectError::WrongPassword),
                e => Some(e),
            },
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                Some(if asked.refused() { ConnectError::WrongPassword } else { ConnectError::Timeout })
            }
            Err(e) => Some(ConnectError::Other(e.to_string())),
        };
        if let Some(e) = failed {
            let only_wpa3 = seen.is_some_and(|s| s.has("WPA3") && !s.has("WPA2") && !s.has("WPA1"));
            return Err(if only_wpa3 { ConnectError::Other(WPA3_ONLY.into()) } else { e });
        }
        let iface = self.iface.clone();
        let d = self.device(&iface).map_err(other)?;
        d.ip.map(IpAddr::from).ok_or(ConnectError::NoAddress)
    }

    /// Das gelungene Profil behalten und Vorgänger desselben WLANs entfernen,
    /// sonst konkurriert ein altes Passwort mit dem neuen.
    fn adopt(&mut self, c: &Credentials) {
        let name = format!("eink: {}", c.ssid);
        let old: Vec<String> = match self.profiles() {
            Ok(list) => list.into_iter().filter(|p| p.name == name).map(|p| p.uuid).collect(),
            Err(e) => {
                log::warn!("{e}");
                Vec::new()
            }
        };
        let modify = [
            "connection", "modify", "id", ATTEMPT, "connection.id", &name,
            "connection.autoconnect", "yes", "connection.auth-retries", "-1",
        ];
        let mut kept = self.ok("Profil übernehmen", &modify, 20);
        if kept.is_err() {
            self.exec.pause(Duration::from_secs(2));
            kept = self.ok("Profil übernehmen", &modify, 20);
        }
        if let Err(e) = kept {
            // Verbunden ist der Rahmen trotzdem, nur nicht nach dem Neustart.
            log::error!("{e}");
            return;
        }
        for uuid in old {
            if let Err(e) = self.ok("Altes Profil", &["connection", "delete", "uuid", &uuid], 20) {
                log::warn!("{e}");
            }
        }
        if c.password.as_deref().is_some_and(|p| !p.is_empty()) {
            let show = ["-t", "-s", "-g", PSK, "connection", "show", "id", &name];
            match self.ok("Passwort prüfen", &show, 20) {
                Ok(p) if p.trim_end_matches('\n').is_empty() => {
                    log::error!("WLAN-Passwort wurde nicht gespeichert: Rechte für settings.modify.system fehlen");
                }
                Ok(_) => {}
                Err(e) => log::warn!("{e}"),
            }
        }
    }
}

impl<E: Exec> NetControl for NmCli<E> {
    fn prepare(&mut self) -> Result<(), NetError> {
        self.delete(ATTEMPT);
        self.delete(HOTSPOT);
        self.hotspot = None;
        // Der Schalter überlebt den Neustart, ein Rahmen in Ruhe also auch.
        self.radio_off = true;
        self.radio_on();
        if self.radio_off {
            return Err(NetError("Der Funk lässt sich nicht einschalten".into()));
        }
        Ok(())
    }

    fn status(&mut self) -> Result<NetStatus, NetError> {
        let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
        let iface = self.iface.clone();
        let d = self.device(&iface)?;
        let mut s = NetStatus { mode: NetMode::Offline, ssid: None, ip: None, signal: None, name };
        if d.state == 100 && d.connection == HOTSPOT {
            s.mode = NetMode::Hotspot;
            s.ssid = self.hotspot.as_ref().map(|h| h.0.clone());
            s.ip = Some(HOTSPOT_IP.into());
        } else if let (100, Some(ip)) = (d.state, d.ip) {
            s.mode = NetMode::Online;
            s.ip = Some(ip.into());
            if let Some(a) = self.wifi_list(false)?.iter().find(|a| a.active) {
                (s.ssid, s.signal) = (Some(a.ssid()), Some(a.signal));
            }
        } else if let Some(ip) = self.cable()? {
            s.mode = NetMode::Online;
            s.ip = Some(ip.into());
        }
        Ok(s)
    }

    fn scan(&mut self) -> Result<Vec<Wifi>, NetError> {
        let own = self.hotspot.as_ref().map(|h| h.0.clone());
        self.fresh_scan().map(|seen| to_list(&seen, own.as_deref()))
    }

    fn hotspot_start(&mut self, ssid: &str, password: &str, own: bool) -> Result<(), NetError> {
        // Jemand anders kann ihn ausgeschaltet haben.
        self.radio_off = true;
        self.radio_on();
        if let Err(e) = self.write_dhcp(own) {
            log::warn!("{DHCP} nicht geschrieben: {e}");
        }
        let wanted = (ssid.to_string(), password.to_string());
        if self.hotspot.as_ref() != Some(&wanted) {
            self.delete(HOTSPOT);
            self.hotspot = None;
            let address = format!("{HOTSPOT_IP}/24");
            let iface = self.iface.clone();
            let channel = hotspot_channel(ssid).to_string();
            #[rustfmt::skip]
            let add = [
                "connection", "add", "type", "wifi", "con-name", HOTSPOT, "ifname", &iface,
                "autoconnect", "no", "ssid", ssid,
                "802-11-wireless.mode", "ap", "802-11-wireless.band", "bg",
                "802-11-wireless.channel", &channel,
                "802-11-wireless.powersave", "2",
                "802-11-wireless-security.key-mgmt", "wpa-psk",
                "802-11-wireless-security.proto", "rsn",
                "802-11-wireless-security.pairwise", "ccmp",
                "802-11-wireless-security.group", "ccmp",
                "802-11-wireless-security.pmf", "1",
                "802-11-wireless-security.wps-method", "1",
                "ipv4.method", "shared", "ipv4.addresses", &address,
                "ipv6.method", "disabled",
            ];
            self.ok("Hotspot anlegen", &add, 20)?;
        }
        let secret = Secret::new(&self.runtime, password).map_err(|e| NetError(format!("Passwortdatei: {e}")))?;
        let result = self.up(HOTSPOT, Some(&secret), 30, &mut Asked::default());
        drop(secret);
        let failed = match result {
            Ok(Some(o)) if o.code == 0 => {
                self.hotspot = Some(wanted);
                return Ok(());
            }
            Ok(Some(o)) => net_error("Hotspot", &o),
            Ok(None) => NetError("Hotspot: Passwort nicht angenommen".into()),
            Err(e) => NetError(format!("Hotspot: {e}")),
        };
        // Beim nächsten Mal mit frischem Profil.
        self.delete(HOTSPOT);
        self.hotspot = None;
        Err(failed)
    }

    fn hotspot_stop(&mut self) -> Result<(), NetError> {
        let o = self.raw(&["-w", "15", "connection", "down", "id", HOTSPOT], 25)?;
        // 10: war nicht aktiv.
        if o.code == 0 || o.code == 10 {
            Ok(())
        } else {
            Err(net_error("Hotspot beenden", &o))
        }
    }

    fn radio_off(&mut self) -> Result<(), NetError> {
        self.radio_off = true;
        self.ok("Funk ausschalten", &["radio", "wifi", "off"], 20).map(drop)
    }

    fn park_known(&mut self, park: bool) -> Result<(), NetError> {
        const KEY: &str = "connection.autoconnect";
        let value = if park { "no" } else { "yes" };
        // Nur ändern, was nötig ist: Jede Änderung schreibt auf die Karte.
        let out = self.ok("Bekannte WLANs", &["-t", "-f", "UUID,AUTOCONNECT", "connection", "show"], 20)?;
        let done: Vec<String> = out
            .lines()
            .map(fields)
            .filter(|f| f.get(1).is_some_and(|v| v == value))
            .map(|mut f| f.swap_remove(0))
            .collect();
        let mut result = Ok(());
        for p in self.profiles()?.into_iter().filter(|p| !done.contains(&p.uuid)) {
            if let Err(e) = self.ok("Bekanntes WLAN", &["connection", "modify", "uuid", &p.uuid, KEY, value], 20) {
                result = Err(e);
            }
        }
        result
    }

    fn hotspot_clients(&mut self) -> u32 {
        let iface = self.iface.clone();
        let out = self.exec.stations(&iface).unwrap_or_default();
        out.lines().filter(|l| l.starts_with("Station ")).count() as u32
    }

    fn connect(&mut self, c: &Credentials) -> Result<IpAddr, ConnectError> {
        self.delete(ATTEMPT);
        let result = self.attempt(c);
        match &result {
            Ok(_) => self.adopt(c),
            Err(e) => {
                log::warn!("Verbindung gescheitert: {e:?}");
                self.delete(ATTEMPT);
            }
        }
        result
    }

    fn retry_known(&mut self) -> Result<Option<IpAddr>, NetError> {
        self.radio_on();
        if let Some(ip) = self.reachable()? {
            return Ok(Some(ip));
        }
        let iface = self.iface.clone();
        // NetworkManager ist vielleicht selbst schon dabei.
        for _ in 0..15 {
            if !(40..100).contains(&self.device(&iface)?.state) {
                break;
            }
            self.exec.pause(Duration::from_secs(2));
        }
        if let Some(ip) = self.reachable()? {
            return Ok(Some(ip));
        }
        if let Err(e) = self.wifi_list(true) {
            log::info!("{e}");
        }
        // Von Hand gestartet: hebt auch eine Sperre auf, die NetworkManager
        // nach mehreren Fehlschlägen verhängt.
        for p in self.profiles()?.into_iter().take(3) {
            let o = self.raw(&["-w", "25", "connection", "up", "uuid", &p.uuid, "ifname", &iface], 35);
            match o {
                Ok(o) if o.code != 0 => log::info!("{}", net_error("Bekanntes WLAN", &o)),
                Err(e) => log::info!("{e}"),
                Ok(_) => {
                    if let Some(ip) = self.reachable()? {
                        return Ok(Some(ip));
                    }
                }
            }
        }
        self.reachable()
    }

    fn has_known(&mut self) -> Result<bool, NetError> {
        Ok(!self.profiles()?.is_empty())
    }

    fn forget_known(&mut self) -> Result<(), NetError> {
        let mut result = Ok(());
        for p in self.profiles()? {
            if let Err(e) = self.ok("WLAN vergessen", &["connection", "delete", "uuid", &p.uuid], 20) {
                result = Err(e);
            }
        }
        result
    }

    fn powersave(&mut self, on: bool) -> Result<(), NetError> {
        const KEY: &str = "802-11-wireless.powersave";
        let iface = self.iface.clone();
        let active = self.device(&iface)?;
        let value = if on { "3" } else { "2" };
        for p in self.profiles()? {
            let now = self.ok("Stromsparen", &["-t", "-g", KEY, "connection", "show", "uuid", &p.uuid], 20)?;
            if now.trim_start().starts_with(value) {
                continue;
            }
            self.ok("Stromsparen", &["connection", "modify", "uuid", &p.uuid, KEY, value], 20)?;
            if active.state == 100 && active.connection == p.name {
                // Wirkt erst mit einer neuen Verbindung.
                self.ok("Stromsparen", &["-w", "45", "connection", "up", "uuid", &p.uuid], 55)?;
            }
        }
        Ok(())
    }

    fn set_name(&mut self, name: &str) -> Result<(), NetError> {
        self.ok("Name", &["general", "hostname", name], 20).map(drop)
    }

    fn wait(&mut self, max: Duration) -> Option<NetEvent> {
        self.watch.wait(max)
    }

    fn waker(&self) -> Waker {
        self.watch.waker()
    }
}

/// Aufruf als Text, für Tests und Fehlersuche.
pub fn shown(args: &[OsString]) -> String {
    args.iter().map(|a| OsStr::to_string_lossy(a)).collect::<Vec<_>>().join(" ")
}
