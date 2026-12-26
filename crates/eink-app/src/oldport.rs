//! Die alte Adresse mit `:5000` führt auf die neue ohne Port. Hier wird nur
//! umgeleitet, nie ein Inhalt ausgeliefert: Die Anmeldung gilt am Ziel.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

pub const OLD_PORT: u16 = 5000;
const PATIENCE: Duration = Duration::from_secs(2);
const MAX_HEAD: usize = 8 << 10;

/// `EINK_OLD_PORT`: leer oder `1` = an, `0` oder `aus` = aus.
pub fn enabled(value: &str) -> bool {
    !matches!(value.trim(), "0" | "aus" | "off" | "false" | "no")
}

pub fn run(listener: TcpListener) {
    for c in listener.incoming() {
        match c {
            Ok(mut c) => {
                let _ = answer(&mut c);
            }
            // Etwa zu viele offene Dateien: nicht im Kreis drehen.
            Err(_) => std::thread::sleep(Duration::from_secs(1)),
        }
    }
}

fn answer(c: &mut TcpStream) -> std::io::Result<()> {
    let end = Instant::now() + PATIENCE;
    c.set_write_timeout(Some(PATIENCE))?;
    let (mut head, mut buf) = (Vec::new(), [0; 1024]);
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < MAX_HEAD {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        c.set_read_timeout(Some(left))?;
        match c.read(&mut buf)? {
            0 => return Ok(()),
            n => head.extend_from_slice(&buf[..n]),
        }
    }
    let (status, location) = match target(&String::from_utf8_lossy(&head)) {
        Some(to) => ("308 Permanent Redirect", format!("Location: {to}\r\n")),
        None => ("400 Bad Request", String::new()),
    };
    // Nicht merken: Wer die Umleitung abschaltet, soll nicht am Browser scheitern.
    write!(c, "HTTP/1.1 {status}\r\n{location}Cache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

/// Gleicher Name, gleicher Pfad, ohne Port.
fn target(head: &str) -> Option<String> {
    let mut lines = head.split("\r\n");
    let path = lines.next()?.split(' ').nth(1)?;
    let host = lines.find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case("host").then(|| v.trim())
    })?;
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.ends_with(']') => name,
        _ => host,
    };
    let known = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_[]:".contains(&b));
    let clean = path.starts_with('/') && path.bytes().all(|b| b.is_ascii_graphic());
    (known && clean).then(|| format!("http://{name}{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_name_and_path_but_not_the_port() {
        let t = |host: &str, path: &str| target(&format!("GET {path} HTTP/1.1\r\nhost: {host}\r\n\r\n"));
        assert_eq!(t("eink.local:5000", "/designer?a=1").as_deref(), Some("http://eink.local/designer?a=1"));
        assert_eq!(t("192.0.2.7:5000", "/").as_deref(), Some("http://192.0.2.7/"));
        assert_eq!(t("[fd00::1]:5000", "/").as_deref(), Some("http://[fd00::1]/"));
        assert_eq!(t("[fd00::1]", "/").as_deref(), Some("http://[fd00::1]/"));
        assert_eq!(t("a@b:5000", "/"), None);
        assert_eq!(t("eink.local", "http://fremd.example/"), None);
        assert_eq!(target("GET / HTTP/1.1\r\n\r\n"), None);
    }

    #[test]
    fn answers_with_a_redirect_and_nothing_else() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = l.local_addr().unwrap();
        std::thread::spawn(move || run(l));
        let mut c = TcpStream::connect(to).unwrap();
        c.write_all(b"GET /settings HTTP/1.1\r\nHost: rahmen:5000\r\n\r\n").unwrap();
        let mut s = String::new();
        c.read_to_string(&mut s).unwrap();
        assert!(s.starts_with("HTTP/1.1 308 ") && s.contains("Location: http://rahmen/settings\r\n"), "{s}");
        assert!(s.ends_with("\r\n\r\n"), "{s}");
    }

    #[test]
    fn can_be_switched_off() {
        assert!(enabled("") && enabled("1"));
        assert!(!enabled("0") && !enabled("aus"));
    }
}
