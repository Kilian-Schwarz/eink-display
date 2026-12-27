//! Private Angaben in sichtbarem Text: WLAN-Codes und Adressen.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::sync::{mpsc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::guard::local_host;

/// Ein WLAN-Code, gleich wie geschrieben: `WIFI:T:WPA;S:…`.
pub(super) fn is_wifi(s: &str) -> bool {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    s.match_indices("wifi:").any(|(at, m)| {
        let rest = &s[at + m.len()..];
        rest.split(';').any(|p| ["s:", "p:", "t:", "h:"].iter().any(|k| p.starts_with(k)))
    })
}

/// Zerlegt `schema://name:port/pfad` oder `name/pfad`. Liefert den Text davor
/// und den Namen des Rechners; `None`: keine Adresse.
fn address(word: &str) -> Option<(&str, String)> {
    let (before, rest, scheme) = match word.find("://") {
        Some(at) => {
            let start = word[..at]
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c)))
                .map_or(0, |i| i + word[i..].chars().next().map_or(1, char::len_utf8));
            (&word[..start], &word[at + 3..], at > start)
        }
        None => {
            let start = word.find(|c: char| !"(<[{\"'„“‚»«".contains(c))?;
            (&word[..start], &word[start..], false)
        }
    };
    let end = rest.find(['/', '?', '#', '\\', '>', '"', '“', ',']).unwrap_or(rest.len());
    let (login, host) = rest[..end].rsplit_once('@').map_or((false, &rest[..end]), |(_, h)| (true, h));
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (h, true),
        _ => (host, false),
    };
    let host = host.trim_end_matches(['.', ',', ';', ':', '!', ')', '}']).to_lowercase();
    let tail = rest[end..].starts_with(['/', '?', '#', '\\']);
    let ip = host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok();
    // „oma.fotos“ ist ein Satzfehler, „oma.fotos/x“ eine Adresse.
    let named = host.rsplit_once('.').is_some_and(|(name, end)| {
        !name.is_empty() && end.chars().count() >= 2 && end.chars().all(char::is_alphabetic)
    });
    let home = named && local_host(&host, &[]);
    let found = scheme || ip || home || (named && (tail || port || (login && tail))) || (port && tail && host.contains(|c: char| c.is_ascii_alphabetic()));
    found.then_some((before, host))
}

/// Ob irgendwo im Text eine Adresse steht.
pub(super) fn is_address(s: &str) -> bool {
    s.split_whitespace().any(|w| address(w).is_some())
}

/// Führt eine Adresse ins Heimnetz? Im Zweifel ja. Löst den Namen auf und
/// kann deshalb einige Sekunden dauern.
pub(super) fn is_home(url: &str) -> bool {
    // Tests fragen keinen echten Namensdienst.
    #[cfg(test)]
    let look_up = super::tests::look_up;
    static LOOKUPS: Mutex<Option<Lookups>> = Mutex::new(None);
    match public_name(url) {
        None => true,
        Some(name) => LOOKUPS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(Lookups::new)
            .leads_home(name, look_up),
    }
}

/// Der Rechnername, wenn er nicht schon selbst nach Heimnetz aussieht.
pub(super) fn public_name(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let name = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if name.contains(['@', '\\', '%', '[']) || !name.is_ascii() {
        return None;
    }
    let name = name.split(':').next().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    // 127.1 und 0x7f.1 sind auch Adressen; ein öffentlicher Name endet nie auf eine Zahl.
    let numeric = name.rsplit('.').next().is_none_or(|l| l.is_empty() || l.starts_with(|c: char| c.is_ascii_digit()));
    (name != "fritz.box" && !local_host(&name, &[]) && !numeric).then_some(name)
}

/// Aufgelöste Namen. Eine fremde Datei kann beliebig viele nennen, darum
/// sind Zahl und Wartezeit begrenzt; was darüber geht, gilt als Heimnetz.
pub(super) struct Lookups {
    since: Instant,
    spent: Duration,
    names: HashMap<String, bool>,
}

impl Lookups {
    /// So lange gilt ein Ergebnis, damit Prüfen und Einlesen dasselbe sagen.
    const KEEP: Duration = Duration::from_secs(300);
    const WAIT: Duration = Duration::from_secs(3);
    const BUDGET: Duration = Duration::from_secs(8);
    const NAMES: usize = 200;

    pub fn new() -> Self {
        Lookups { since: Instant::now(), spent: Duration::ZERO, names: HashMap::new() }
    }

    /// `look_up` liefert `None`, wenn die Zeit nicht reicht, und nichts für
    /// einen unbekannten Namen: Der führt nirgendwohin.
    pub fn leads_home(&mut self, name: String, look_up: impl Fn(&str, Duration) -> Option<Vec<IpAddr>>) -> bool {
        if self.since.elapsed() > Self::KEEP {
            *self = Self::new();
        }
        if let Some(home) = self.names.get(&name) {
            return *home;
        }
        let left = Self::BUDGET.saturating_sub(self.spent);
        if left.is_zero() || self.names.len() >= Self::NAMES {
            return true;
        }
        let start = Instant::now();
        let home = look_up(&name, left.min(Self::WAIT)).is_none_or(|ips| ips.into_iter().any(home_ip));
        self.spent += start.elapsed();
        self.names.insert(name, home);
        home
    }
}

/// `getaddrinfo` kennt kein Zeitlimit, darum ein eigener Faden.
pub(super) fn look_up(name: &str, wait: Duration) -> Option<Vec<IpAddr>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let name = name.to_string();
    let work = move || {
        let found = (name.as_str(), 0).to_socket_addrs().map(|a| a.map(|a| a.ip()).collect());
        let _ = tx.send(found.unwrap_or_default());
    };
    std::thread::Builder::new().spawn(work).ok()?;
    rx.recv_timeout(wait).ok()
}

/// Alles, was nicht im Internet liegt. Dieselbe Regel steht in eink-sources
/// (`way.rs`).
pub(super) fn home_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => home_v4(v4),
        IpAddr::V6(v6) => home_v6(v6),
    }
}

fn home_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 0
        || ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || (a == 100 && b & 0xc0 == 64)
        // Multicast, reserviert, Rundruf
        || a >= 224
}

fn home_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let v4 = |hi: u16, lo: u16| home_v4(Ipv4Addr::from(u32::from(hi) << 16 | u32::from(lo)));
    match s {
        // ::, ::1 und die alte Form ::a.b.c.d; ::ffff:a.b.c.d; ::ffff:0:a.b.c.d
        [0, 0, 0, 0, 0, 0, hi, lo]
        | [0, 0, 0, 0, 0, 0xffff, hi, lo]
        | [0, 0, 0, 0, 0xffff, 0, hi, lo]
        // NAT64
        | [0x64, 0xff9b, 0, 0, 0, 0, hi, lo] => v4(hi, lo),
        // NAT64 mit örtlichem Präfix
        [0x64, 0xff9b, 1, ..] => true,
        // 6to4
        [0x2002, hi, lo, ..] => v4(hi, lo),
        // fc00::/7, fe80::/10 und fec0::/10, ff00::/8
        [a, ..] => a & 0xfe00 == 0xfc00 || a & 0xff80 == 0xfe80 || a & 0xff00 == 0xff00,
    }
}

/// Säubert Text; kennt die WLAN-Angaben der Seite.
#[derive(Default)]
pub(super) struct Words {
    pub ssids: Vec<String>,
    pub passwords: Vec<String>,
    /// Name aus dem Gruß dieses Elements.
    pub person: String,
    /// Der Rahmen setzt in diesem Text `{name}` ein; sonst entfällt der Name.
    pub greeting: bool,
}

impl Words {
    /// Steht das WLAN-Passwort oder allein der WLAN-Name da?
    pub fn reveals(&self, s: &str) -> bool {
        self.passwords.iter().any(|p| s.contains(p.as_str())) || self.ssids.iter().any(|n| s.trim() == n)
    }

    pub fn clean(&self, s: &str) -> String {
        if is_wifi(s) || self.reveals(s) {
            return String::new();
        }
        let mut out = String::with_capacity(s.len());
        for piece in s.split_inclusive(char::is_whitespace) {
            let word = piece.trim_end();
            match address(word) {
                None => out.push_str(piece),
                Some((before, host)) => {
                    out.push_str(before);
                    // Nur nach dem Namen: Text zu säubern soll nichts abfragen.
                    if public_name(&host).is_some() {
                        out.push_str(&host);
                    }
                    out.push_str(&piece[word.len()..]);
                }
            }
        }
        if self.person.is_empty() { out } else { without_name(&out, &self.person, self.greeting) }
    }
}

/// Ersetzt den Namen, wo er als ganzes Wort steht, durch `{name}` oder
/// nimmt ihn mit dem Komma davor heraus.
fn without_name(text: &str, name: &str, slot: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(name) {
        let end = at + name.len();
        let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let inside = letter(rest[..at].chars().next_back().or_else(|| out.chars().next_back())) || letter(rest[end..].chars().next());
        out.push_str(&rest[..at]);
        rest = &rest[end..];
        if inside {
            out.push_str(name);
        } else if slot {
            out.push_str("{name}");
        } else {
            out.truncate(out.trim_end_matches([' ', ',']).len());
            if out.is_empty() {
                rest = rest.trim_start_matches([' ', ',']);
            }
        }
    }
    out + rest
}
