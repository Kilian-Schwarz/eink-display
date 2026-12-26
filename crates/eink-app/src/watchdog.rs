//! Lebenszeichen an systemd: Bleibt ein Faden hängen, bleibt das Zeichen aus,
//! und systemd beendet und startet den Dienst. `eink-launch` zählt mit und
//! fällt nach mehreren Malen auf die vorige Version zurück.
//!
//! Ein Faden meldet `busy`, bevor er
//! etwas anfängt, und `idle`, wenn er wieder wartet. Warten darf beliebig lange
//! dauern, darum weckt hier nichts die Fäden auf.
//!
//! Die Überwachung schaltet das Programm selbst ein (`WATCHDOG_USEC`). Die Unit
//! hat bewusst kein `WatchdogSec`: Eine Version ohne Lebenszeichen würde sonst
//! ständig abgeschossen.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Ohne Lebenszeichen startet systemd den Dienst nach dieser Zeit neu.
pub const LIMIT: Duration = Duration::from_secs(3600);
/// Drei Aufwachvorgänge je Stunde.
pub const EVERY: Duration = Duration::from_secs(1200);

const IDLE: u64 = u64::MAX;

#[derive(Clone)]
pub struct Beat {
    name: &'static str,
    start: Instant,
    /// Millisekunden seit `start`, bis zu denen der Auftrag fertig sein muss.
    deadline: Arc<AtomicU64>,
    done: Arc<AtomicU64>,
}

impl Beat {
    pub fn new(name: &'static str) -> Self {
        Beat { name, start: Instant::now(), deadline: Arc::new(AtomicU64::new(IDLE)), done: Arc::default() }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Ein Auftrag beginnt und dauert höchstens `max`.
    pub fn busy(&self, max: Duration) {
        let at = (self.start.elapsed() + max).as_millis() as u64;
        self.deadline.store(at.min(IDLE - 1), Ordering::Relaxed);
    }

    /// Auftrag fertig, der Faden wartet auf den nächsten.
    pub fn idle(&self) {
        self.deadline.store(IDLE, Ordering::Relaxed);
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn late(&self) -> bool {
        self.start.elapsed().as_millis() as u64 > self.deadline.load(Ordering::Relaxed)
    }

    /// Hat der Faden schon einen Auftrag geschafft und hängt er nicht?
    pub fn proven(&self) -> bool {
        self.done.load(Ordering::Relaxed) > 0 && !self.late()
    }
}

/// Meldet sich, solange kein Faden hängt und `extra` (die Weboberfläche) in
/// Ordnung ist. Läuft bis zum Prozessende in einem eigenen Faden.
pub fn run(beats: Vec<Beat>, mut extra: impl FnMut() -> Result<(), String>) {
    if notify(&format!("WATCHDOG_USEC={}\nWATCHDOG=1", LIMIT.as_micros())).is_err() {
        return;
    }
    loop {
        std::thread::sleep(EVERY);
        let late: Vec<_> = beats.iter().filter(|b| b.late()).map(|b| b.name).collect();
        if !late.is_empty() {
            log::error!("hängt: {}", late.join(", "));
        } else if let Err(e) = extra() {
            log::error!("Weboberfläche antwortet nicht: {e}");
        } else {
            let _ = notify("WATCHDOG=1");
        }
    }
}

/// Eine Nachricht an `NOTIFY_SOCKET`; ohne systemd ein Fehler.
pub fn notify(message: &str) -> std::io::Result<()> {
    let to = std::env::var_os("NOTIFY_SOCKET").ok_or(std::io::ErrorKind::NotFound)?;
    send(&to, message)
}

fn send(to: &std::ffi::OsStr, message: &str) -> std::io::Result<()> {
    use std::os::unix::net::UnixDatagram;
    let socket = UnixDatagram::unbound()?;
    #[cfg(target_os = "linux")]
    {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::ffi::OsStrExt;
        if let Some(name) = to.as_bytes().strip_prefix(b"@") {
            let addr = std::os::unix::net::SocketAddr::from_abstract_name(name)?;
            return socket.send_to_addr(message.as_bytes(), &addr).map(drop);
        }
    }
    socket.send_to(message.as_bytes(), to).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_is_fine_and_a_stuck_job_is_not() {
        let b = Beat::new("panel");
        assert!(!b.late() && !b.proven());
        b.busy(Duration::from_millis(20));
        assert!(!b.late());
        std::thread::sleep(Duration::from_millis(60));
        assert!(b.late() && !b.proven());
        b.idle();
        std::thread::sleep(Duration::from_millis(30));
        assert!(!b.late() && b.proven());
    }

    #[test]
    fn message_arrives_at_the_socket() {
        let path = std::env::temp_dir().join(format!("eink-notify-{}", std::process::id()));
        let server = std::os::unix::net::UnixDatagram::bind(&path).unwrap();
        send(path.as_os_str(), "WATCHDOG=1").unwrap();
        let mut buf = [0; 64];
        let n = server.recv(&mut buf).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(&buf[..n], b"WATCHDOG=1");
    }
}
