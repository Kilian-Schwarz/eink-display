//! Startet den Helfer über feste systemd-Einheiten; die Rechte dafür gibt
//! `packaging/fernzugriff/51-eink-fernzugriff.rules`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{net, Helper, Interface, Job};
use crate::identity::write_private;

const HELPER: &str = "/usr/lib/eink/eink-fernzugriff";
const ANSWERS: &str = "/run/eink-fernzugriff";

pub struct Systemd {
    request: PathBuf,
}

impl Systemd {
    pub fn new(runtime: &Path) -> Self {
        Systemd { request: runtime.join("fernzugriff/auftrag") }
    }
}

fn unit(job: Job) -> String {
    format!("eink-fernzugriff@{}.service", job.name())
}

fn systemctl(verb: &str, job: Job) -> io::Result<bool> {
    let status = Command::new("systemctl")
        .args(["--no-ask-password", "--quiet", verb, &unit(job)])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    Ok(status.success())
}

impl Helper for Systemd {
    fn available(&self) -> bool {
        Path::new(HELPER).is_file()
    }

    fn run(&self, job: Job) -> io::Result<()> {
        if !self.available() {
            return Ok(());
        }
        if systemctl("start", job)? {
            return Ok(());
        }
        // Ein gescheiterter Auftrag nennt den Grund in `job`. Steht dort etwas
        // anderes, lief er gar nicht (Rechte, fehlende Einheit).
        let told = self.read("job").unwrap_or_default();
        let mine = told.lines().any(|l| l.strip_prefix("auftrag=") == Some(job.name()));
        if mine && told.lines().any(|l| l == "ergebnis=fehler") {
            Ok(())
        } else {
            Err(io::Error::other("systemctl start abgelehnt oder gescheitert"))
        }
    }

    fn stop(&self, job: Job) {
        if let Err(e) = systemctl("stop", job) {
            log::error!("Fernzugriff: Abbrechen: {e}");
        }
    }

    fn request(&self, text: Option<&str>) -> io::Result<()> {
        let Some(text) = text else {
            return match fs::remove_file(&self.request) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        };
        if let Some(dir) = self.request.parent() {
            fs::create_dir_all(dir)?;
        }
        write_private(&self.request, text.as_bytes())
    }

    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(Path::new(ANSWERS).join(file)).ok()
    }

    fn interfaces(&self) -> Vec<Interface> {
        net::interfaces()
    }
}
