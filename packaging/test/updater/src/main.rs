//! testupdater ORDNER VERSION [SCHRITT]
//!
//! Sucht und installiert wie der Rahmen (derselbe `SignedUpdater`), mit
//! Adressen und Schlüsseln aus der Umgebung: `T_UPDATES`, `T_MIRRORS`,
//! `T_KEYS` (je mit Komma getrennt), `T_APP`, `T_COMPONENT`, `T_ARCH`,
//! `T_CHANNEL` (`beta`), `T_HAND=1` (wie „von Hand gesucht“). Abgerufen wird
//! mit `curl`, also auch gegen einen echten Server mit TLS. Kommt nie auf
//! einen Rahmen.
//!
//! SCHRITT (0 bis 8) beendet den Prozess nach diesem Schritt ohne Aufräumen,
//! wie ein gezogener Stecker. Ende: 0 installiert, 3 nichts Neues, 1 Fehler.

use std::io::{Cursor, Read};
use std::path::Path;
use std::process::Command;

use eink_core::Say;
use eink_device::update::{Config, Fetch, SignedUpdater, STEPS};
use eink_device::Updater;

struct Curl;

impl Fetch for Curl {
    fn open(&mut self, url: &str) -> Result<Box<dyn Read>, Say> {
        let out = Command::new("curl")
            .args(["-fsS", "--max-time", "2", "--speed-limit", "1", "--", url])
            .output()
            .map_err(|e| Say::from(e.to_string()))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string().into());
        }
        Ok(Box::new(Cursor::new(out.stdout)))
    }
}

fn env(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.into())
}

fn list(name: &str) -> Vec<String> {
    env(name, "").split(',').filter(|a| !a.is_empty()).map(String::from).collect()
}

fn key(hex: &str) -> [u8; 32] {
    let mut key = [0u8; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("Schlüssel");
    }
    key
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut config = Config::new(Path::new(&a[1]), &a[2]);
    config.keys = list("T_KEYS").iter().map(|k| key(k)).collect();
    config.updates = list("T_UPDATES");
    config.mirrors = list("T_MIRRORS");
    config.app = env("T_APP", "eink");
    config.component = env("T_COMPONENT", "device");
    config.arch = env("T_ARCH", "x86_64");
    if env("T_CHANNEL", "") == "beta" {
        config = config.preview();
    }
    config.insecure = env("T_HTTP", "") == "1";
    let mut u = SignedUpdater::new(config, Box::new(Curl), Box::new(|| {}));
    if env("T_HAND", "") == "1" {
        u.by_hand();
    }
    if let Some(at) = a.get(3) {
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
