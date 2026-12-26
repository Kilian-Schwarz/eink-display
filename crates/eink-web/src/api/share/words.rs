//! Private Angaben in sichtbarem Text: WLAN-Codes und Adressen.

use std::net::IpAddr;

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

/// Führt eine Adresse ins Heimnetz? Im Zweifel ja.
pub(super) fn is_home(url: &str) -> bool {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let name = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if name.contains(['@', '\\', '%', '[']) || !name.is_ascii() {
        return true;
    }
    let name = name.split(':').next().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    // 127.1 und 0x7f.1 sind auch Adressen; ein öffentlicher Name endet nie auf eine Zahl.
    let numeric = name.rsplit('.').next().is_none_or(|l| l.is_empty() || l.starts_with(|c: char| c.is_ascii_digit()));
    name == "fritz.box" || local_host(&name, &[]) || numeric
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
                    if !is_home(&host) {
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
