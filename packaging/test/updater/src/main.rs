//! testupdater ORDNER VERSION PORT SCHLÜSSELHEX [SCHRITT]
//!
//! Sucht und installiert wie der Rahmen. SCHRITT (0 bis 8) beendet den Prozess
//! nach diesem Schritt ohne Aufräumen, wie ein gezogener Stecker.
//! Ende: 0 installiert, 3 nichts Neues, 1 Fehler (Text auf stderr).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

use eink_device::update::{Config, Fetch, SignedUpdater, STEPS};
use eink_core::Say;
use eink_device::Updater;

/// `https://github.com/…` landet auf 127.0.0.1.
struct Local(u16);

struct Body {
    from: BufReader<TcpStream>,
    left: u64,
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let want = buf.len().min(self.left as usize);
        if want == 0 {
            return Ok(0);
        }
        match self.from.read(&mut buf[..want])? {
            0 => Err(io::ErrorKind::UnexpectedEof.into()),
            n => {
                self.left -= n as u64;
                Ok(n)
            }
        }
    }
}

impl Fetch for Local {
    fn open(&mut self, url: &str) -> Result<Box<dyn Read>, Say> {
        let path = url.strip_prefix("https://github.com/").ok_or("fremde Adresse")?;
        let go = || -> io::Result<(u16, Body)> {
            let mut s = TcpStream::connect(("127.0.0.1", self.0))?;
            s.set_read_timeout(Some(Duration::from_secs(2)))?;
            write!(s, "GET /{path} HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
            let mut from = BufReader::new(s);
            let mut line = String::new();
            from.read_line(&mut line)?;
            let status = line.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
            let mut left = 0;
            loop {
                line.clear();
                from.read_line(&mut line)?;
                let l = line.trim().to_ascii_lowercase();
                if l.is_empty() {
                    break;
                }
                if let Some(n) = l.strip_prefix("content-length:") {
                    left = n.trim().parse().unwrap_or(0);
                }
            }
            Ok((status, Body { from, left }))
        };
        match go().map_err(|e| Say::from(e.to_string()))? {
            (200, body) => Ok(Box::new(body)),
            (code, _) => Err(format!("http status: {code}").into()),
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let hex = &a[4];
    let mut key = [0u8; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("Schlüssel");
    }
    let mut config = Config::new(Path::new(&a[1]), &a[2]);
    config.key = Some(key);
    config.target = "test".into();
    config.manifest_url = "https://github.com/update-test.json".into();
    let port = a[3].parse().expect("Port");
    let mut u = SignedUpdater::new(config, Box::new(Local(port)), Box::new(|| {}));
    if let Some(at) = a.get(5) {
        let at = STEPS[at.parse::<usize>().expect("Schritt")];
        u.cut = Box::new(move |s| {
            if s == at {
                std::process::abort();
            }
            false
        });
    }
    let code = match u.check() {
        Ok(None) => 3,
        Ok(Some(info)) => match u.install(&info) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{}", e.de);
                1
            }
        },
        Err(e) => {
            eprintln!("{}", e.de);
            1
        }
    };
    std::process::exit(code);
}
