//! `eink.local`: Im Heimnetz antwortet unter diesem Namen immer ein Rahmen.
//!
//! avahi läuft ohnehin und meldet schon den eigenen Namen des Rahmens. Hier wird
//! es über D-Bus um einen zweiten gebeten, ohne root und ohne Zusatzpaket. Der
//! Eintrag gilt, solange die Verbindung steht: Endet das Programm, ist er weg.
//! Hat ihn schon ein anderer, lehnt avahi ab, und der Rahmen fragt später
//! wieder. Fehlt avahi, gibt es den Namen nicht, sonst ändert sich nichts.
//!
//! `EINK_HOME_NAME=0` schaltet es ab.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv6Addr};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use eink_core::peer::HOME_NAME;

const SOCKET: &str = "/run/dbus/system_bus_socket";
/// So schnell folgt der Name einer neuen Adresse.
const TICK: Duration = Duration::from_secs(30);
/// Pause, solange ein anderer den Namen hat.
const TAKEN: Duration = Duration::from_secs(120);
const REPLY: Duration = Duration::from_secs(5);
const MAX_MESSAGE: usize = 64 << 10;

const AVAHI: &str = "org.freedesktop.Avahi";
const SERVER: &str = "org.freedesktop.Avahi.Server";
const GROUP: &str = "org.freedesktop.Avahi.EntryGroup";
/// `AVAHI_PUBLISH_NO_REVERSE`: Rückwärts heißt die Adresse weiter wie der Rahmen.
const NO_REVERSE: u32 = 16;

pub fn enabled(set: &str) -> bool {
    set.trim() != "0"
}

/// Läuft bis zum Ende des Programms. `own` erfährt den Namen, unter dem avahi
/// nur diesen Rahmen führt; dorthin leitet `eink.local` weiter.
pub fn run(address: impl Fn() -> Option<IpAddr>, own: impl Fn(Option<String>)) {
    let mut name = Name::default();
    let begin = Instant::now();
    loop {
        name.six = ipv6(&std::fs::read_to_string("/proc/net/if_inet6").unwrap_or_default());
        name.tick(Path::new(SOCKET), address(), begin.elapsed());
        own(name.own.clone());
        std::thread::sleep(TICK);
    }
}

#[derive(Default)]
struct Name {
    held: Option<(Entry, IpAddr, Option<Ipv6Addr>)>,
    /// Kommt zur IPv4-Adresse dazu: Ohne Antwort auf die Frage danach warten macOS und
    /// andere 5 s. Der Rahmen lehnt dort sofort ab, der Browser nimmt gleich IPv4.
    six: Option<Ipv6Addr>,
    not_before: Duration,
    said: &'static str,
    /// Hostname samt `.local`. Hatte ihn schon ein anderer, hängt avahi `-2` an.
    own: Option<String>,
}

impl Name {
    fn tick(&mut self, socket: &Path, address: Option<IpAddr>, now: Duration) {
        let address = address.filter(|a| matches!(a, IpAddr::V4(v4) if v4.is_private() || v4.is_link_local()));
        self.own = None;
        if let Some((entry, at, six)) = &mut self.held {
            let state = if Some(*at) == address && *six == self.six { entry.state() } else { Ok(State::Gone) };
            match state {
                Ok(State::Ours) => {
                    self.own = entry.own_name();
                    return self.say("zeigt auf diesen Rahmen");
                }
                Ok(State::Pending) => return,
                Ok(State::Taken) => {
                    self.not_before = now + TAKEN;
                    self.say("hat schon ein anderes Gerät");
                }
                // Neue Adresse, avahi neu gestartet: gleich noch einmal.
                Ok(State::Gone) | Err(_) => {}
            }
            self.held = None;
        }
        let Some(address) = address.filter(|_| now >= self.not_before) else { return };
        match Entry::publish(socket, address, self.six) {
            Ok(entry) => self.held = Some((entry, address, self.six)),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                self.not_before = now + TAKEN;
                self.say("hat schon ein anderes Gerät");
            }
            Err(e) => {
                log::debug!("{HOME_NAME}: {e}");
                self.say("gibt es hier nicht, avahi antwortet nicht");
            }
        }
    }

    /// Nur Wechsel ins Protokoll.
    fn say(&mut self, what: &'static str) {
        if self.said != what {
            self.said = what;
            log::info!("{HOME_NAME} {what}");
        }
    }
}

#[derive(Debug, PartialEq)]
enum State {
    Pending,
    Ours,
    Taken,
    Gone,
}

/// Aus `/proc/net/if_inet6`: Adresse, Index, Präfix, Bereich, Merker, Name. Eine
/// dauerhafte Adresse von LAN oder WLAN, sonst die nur im eigenen Netz gültige.
fn ipv6(table: &str) -> Option<Ipv6Addr> {
    const PASSING: u8 = 0x01 | 0x20 | 0x40; // wechselnd, veraltet, noch ungeprüft
    let mut all: Vec<_> = table.lines().filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let [address, _, _, scope, flags, name] = f[..] else { return None };
        let good = ["eth", "en", "wl"].iter().any(|k| name.starts_with(k)) && matches!(scope, "00" | "20");
        (good && u8::from_str_radix(flags, 16).ok()? & PASSING == 0).then_some(())?;
        Some((scope, name, Ipv6Addr::from(u128::from_str_radix(address, 16).ok()?)))
    }).collect();
    all.sort();
    all.first().map(|x| x.2)
}

/// Ein Eintrag bei avahi samt der Verbindung, an der er hängt.
struct Entry {
    bus: Bus,
    path: String,
}

impl Entry {
    fn publish(socket: &Path, address: IpAddr, six: Option<Ipv6Addr>) -> io::Result<Entry> {
        let mut bus = Bus::open(socket)?;
        let reply = bus.call(AVAHI, "/", SERVER, "EntryGroupNew", "", &[])?;
        let path = First(&reply).string().filter(|p| p.starts_with('/')).ok_or_else(broken)?;
        for a in [Some(address), six.map(IpAddr::V6)].into_iter().flatten() {
            let mut body = Vec::new();
            // Alle Schnittstellen, IPv4 wie IPv6 als Weg der Antwort.
            put_u32(&mut body, u32::MAX);
            put_u32(&mut body, u32::MAX);
            put_u32(&mut body, NO_REVERSE);
            put_string(&mut body, HOME_NAME);
            put_string(&mut body, &a.to_string());
            bus.call(AVAHI, &path, GROUP, "AddAddress", "iiuss", &body)?;
        }
        bus.call(AVAHI, &path, GROUP, "Commit", "", &[])?;
        Ok(Entry { bus, path })
    }

    fn own_name(&mut self) -> Option<String> {
        let reply = self.bus.call(AVAHI, "/", SERVER, "GetHostNameFqdn", "", &[]).ok()?;
        plain(&First(&reply).string()?)
    }

    fn state(&mut self) -> io::Result<State> {
        let reply = self.bus.call(AVAHI, &self.path, GROUP, "GetState", "", &[])?;
        Ok(match First(&reply).u32().ok_or_else(broken)? {
            0 | 1 => State::Pending,
            2 => State::Ours,
            3 => State::Taken,
            _ => State::Gone,
        })
    }
}

/// Nur ein einfacher Rechnername: Er steht gleich in einer Umleitung.
fn plain(name: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    let host = name.strip_suffix(".local")?;
    let good = (1..=63).contains(&host.len()) && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    (good && name != HOME_NAME).then_some(name)
}

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unverständliche Antwort")
}

// --- D-Bus, nur das Nötigste -------------------------------------------------

struct Bus {
    socket: UnixStream,
    serial: u32,
}

impl Bus {
    fn open(path: &Path) -> io::Result<Bus> {
        let mut socket = UnixStream::connect(path)?;
        socket.set_read_timeout(Some(REPLY))?;
        socket.set_write_timeout(Some(REPLY))?;
        // SAFETY: liest nur die eigene Kennung.
        let uid = unsafe { libc::geteuid() }.to_string();
        let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
        socket.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
        let mut line = Vec::new();
        while !line.ends_with(b"\r\n") {
            let mut b = [0];
            socket.read_exact(&mut b)?;
            line.push(b[0]);
            if line.len() > 512 {
                return Err(broken());
            }
        }
        if !line.starts_with(b"OK ") {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        socket.write_all(b"BEGIN\r\n")?;
        let mut bus = Bus { socket, serial: 0 };
        let dbus = "org.freedesktop.DBus";
        bus.call(dbus, "/org/freedesktop/DBus", dbus, "Hello", "", &[])?;
        Ok(bus)
    }

    /// Körper der Antwort. Signale dazwischen werden übergangen.
    fn call(&mut self, to: &str, path: &str, interface: &str, member: &str, signature: &str, body: &[u8]) -> io::Result<Vec<u8>> {
        self.serial += 1;
        // Aufruf, avahi dafür nicht eigens starten (Flag 2), Fassung 1.
        let mut m = vec![b'l', 1, 2, 1];
        put_u32(&mut m, body.len() as u32);
        put_u32(&mut m, self.serial);
        put_u32(&mut m, 0);
        for (code, kind, value) in [(1, b'o', path), (2, b's', interface), (3, b's', member), (6, b's', to)] {
            pad(&mut m, 8);
            m.extend([code, 1, kind, 0]);
            put_string(&mut m, value);
        }
        if !signature.is_empty() {
            pad(&mut m, 8);
            m.extend([8, 1, b'g', 0, signature.len() as u8]);
            m.extend(signature.as_bytes());
            m.push(0);
        }
        let fields = (m.len() - 16) as u32;
        m[12..16].copy_from_slice(&fields.to_le_bytes());
        pad(&mut m, 8);
        m.extend(body);
        self.socket.write_all(&m)?;

        let end = Instant::now() + REPLY;
        while Instant::now() < end {
            let (kind, fields, body) = self.message()?;
            let (to, error) = answer_to(&fields).ok_or_else(broken)?;
            match kind {
                2 if to == self.serial => return Ok(body),
                3 if to == self.serial => {
                    let taken = error.ends_with(".CollisionError");
                    let kind = if taken { io::ErrorKind::AddrInUse } else { io::ErrorKind::Other };
                    return Err(io::Error::new(kind, format!("{member}: {error}")));
                }
                _ => {}
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    /// Art, Kopffelder, Körper.
    fn message(&mut self) -> io::Result<(u8, Vec<u8>, Vec<u8>)> {
        let mut head = [0u8; 16];
        self.socket.read_exact(&mut head)?;
        let word = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]) as usize;
        let (body, fields) = (word(4), word(12));
        // Der Bus läuft auf demselben Gerät, also in derselben Bytefolge.
        if head[0] != b'l' || body > MAX_MESSAGE || fields > MAX_MESSAGE {
            return Err(broken());
        }
        let mut rest = vec![0; fields.next_multiple_of(8) + body];
        self.socket.read_exact(&mut rest)?;
        let body = rest.split_off(fields.next_multiple_of(8));
        rest.truncate(fields);
        Ok((head[1], rest, body))
    }
}

/// Worauf sich eine Nachricht bezieht und der Name eines Fehlers.
fn answer_to(fields: &[u8]) -> Option<(u32, String)> {
    let (mut serial, mut error) = (0, String::new());
    let mut at = 0;
    while at < fields.len() {
        let code = fields[at];
        // Eine Art je Feld, ein Zeichen lang.
        if *fields.get(at + 1)? != 1 {
            return None;
        }
        let kind = *fields.get(at + 2)?;
        at += 4;
        let long = |at: usize| Some(u32::from_le_bytes(fields.get(at..at + 4)?.try_into().ok()?));
        match kind {
            b'u' => {
                if code == 5 {
                    serial = long(at)?;
                }
                at += 4;
            }
            b's' | b'o' => {
                let n = long(at)? as usize;
                let text = fields.get(at + 4..(at + 4).checked_add(n)?)?;
                if code == 4 {
                    error = String::from_utf8_lossy(text).into_owned();
                }
                at += 5 + n;
            }
            b'g' => at += 2 + usize::from(*fields.get(at)?),
            _ => return None,
        }
        at = at.next_multiple_of(8);
    }
    Some((serial, error))
}

fn pad(m: &mut Vec<u8>, to: usize) {
    m.resize(m.len().next_multiple_of(to), 0);
}

fn put_u32(m: &mut Vec<u8>, n: u32) {
    pad(m, 4);
    m.extend(n.to_le_bytes());
}

fn put_string(m: &mut Vec<u8>, s: &str) {
    put_u32(m, s.len() as u32);
    m.extend(s.as_bytes());
    m.push(0);
}

/// Erster Wert eines Körpers.
struct First<'a>(&'a [u8]);

impl First<'_> {
    fn u32(&self) -> Option<u32> {
        Some(u32::from_le_bytes(self.0.get(..4)?.try_into().ok()?))
    }

    fn string(&self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.0.get(4..4usize.checked_add(n)?)?.to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    type Calls = Vec<(String, Vec<u8>)>;

    /// Spielt Bus und avahi. Merkt sich die Aufrufe; `state` ist die Antwort auf GetState.
    struct Fake {
        path: PathBuf,
        calls: Arc<Mutex<Calls>>,
        state: Arc<AtomicU32>,
        open: Arc<AtomicU32>,
    }

    fn reply(kind: u8, to: u32, error: &str, sig: &str, body: &[u8]) -> Vec<u8> {
        let mut m = vec![b'l', kind, 1, 1];
        put_u32(&mut m, body.len() as u32);
        put_u32(&mut m, 77);
        put_u32(&mut m, 0);
        m.extend([5, 1, b'u', 0]);
        put_u32(&mut m, to);
        pad(&mut m, 8);
        m.extend([7, 1, b's', 0]);
        put_string(&mut m, "org.freedesktop.DBus");
        if !error.is_empty() {
            pad(&mut m, 8);
            m.extend([4, 1, b's', 0]);
            put_string(&mut m, error);
        }
        if !sig.is_empty() {
            pad(&mut m, 8);
            m.extend([8, 1, b'g', 0, sig.len() as u8]);
            m.extend(sig.as_bytes());
            m.push(0);
        }
        let n = (m.len() - 16) as u32;
        m[12..16].copy_from_slice(&n.to_le_bytes());
        pad(&mut m, 8);
        m.extend(body);
        m
    }

    impl Fake {
        fn new(refuse: Option<&'static str>) -> Fake {
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::SeqCst);
            // Kurz, ein Pfad darf nur gut 100 Zeichen haben.
            let path = std::env::temp_dir().join(format!("eink-bus-{}-{n}", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path).unwrap();
            let f = Fake { path, calls: Arc::default(), state: Arc::new(AtomicU32::new(1)), open: Arc::default() };
            let (calls, state, open) = (f.calls.clone(), f.state.clone(), f.open.clone());
            std::thread::spawn(move || {
                for s in listener.incoming() {
                    let (calls, state, open) = (calls.clone(), state.clone(), open.clone());
                    open.fetch_add(1, Ordering::SeqCst);
                    std::thread::spawn(move || {
                        let _ = serve(s.unwrap(), refuse, &calls, &state);
                        open.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            });
            f
        }

        fn names(&self) -> Vec<String> {
            self.calls.lock().unwrap().drain(..).map(|c| c.0).collect()
        }

        fn closed(&self) {
            let end = Instant::now() + REPLY;
            while self.open.load(Ordering::SeqCst) > 0 {
                assert!(Instant::now() < end, "Verbindung bleibt offen");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn serve(mut s: UnixStream, refuse: Option<&str>, calls: &Mutex<Calls>, state: &AtomicU32) -> io::Result<()> {
        let mut greeting = Vec::new();
        while !greeting.ends_with(b"\r\n") {
            let mut b = [0];
            s.read_exact(&mut b)?;
            greeting.push(b[0]);
        }
        assert!(greeting.starts_with(b"\0AUTH EXTERNAL 3"));
        s.write_all(b"OK 1234\r\n")?;
        let mut begin = [0; 7];
        s.read_exact(&mut begin)?;
        assert_eq!(&begin, b"BEGIN\r\n");
        let mut bus = Bus { socket: s, serial: 0 };
        for serial in 1.. {
            let (kind, fields, body) = bus.message()?;
            assert_eq!(kind, 1);
            let text = String::from_utf8_lossy(&fields).into_owned();
            let member = ["Hello", "EntryGroupNew", "AddAddress", "Commit", "GetState", "GetHostNameFqdn"].into_iter().find(|m| text.contains(m)).unwrap();
            calls.lock().unwrap().push((member.into(), body));
            // Ein Signal zwischendurch darf nicht stören.
            bus.socket.write_all(&reply(4, 0, "", "", &[]))?;
            let mut out = Vec::new();
            let answer = match member {
                m if refuse == Some(m) => reply(3, serial, "org.freedesktop.Avahi.CollisionError", "", &[]),
                "EntryGroupNew" => {
                    put_string(&mut out, "/Client1/EntryGroup1");
                    reply(2, serial, "", "o", &out)
                }
                "GetHostNameFqdn" => {
                    put_string(&mut out, "Kueche-2.local");
                    reply(2, serial, "", "s", &out)
                }
                "GetState" => {
                    put_u32(&mut out, state.load(Ordering::SeqCst));
                    reply(2, serial, "", "i", &out)
                }
                _ => reply(2, serial, "", "", &[]),
            };
            bus.socket.write_all(&answer)?;
        }
        Ok(())
    }

    const S: Duration = Duration::from_secs(1);

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    #[test]
    fn both_kinds_of_address_are_announced() {
        let table = "fe800000000000006a16087c04091875 02 40 20 80    wlan0\n00000000000000000000000000000001 01 80 10 80       lo\n\
            20010db8000000010000000000000009 02 40 00 01    wlan0\n20010db8000000010000000000000005 02 40 00 00    wlan0\n\
            fd000000000000000000000000000001 07 40 00 80      wt0\nkaputt\n";
        assert_eq!(ipv6(table), Some("2001:db8:0:1::5".parse().unwrap()));
        assert_eq!(ipv6(table.lines().next().unwrap()), Some("fe80::6a16:87c:409:1875".parse().unwrap()));
        assert_eq!(ipv6(""), None);

        let f = Fake::new(None);
        let mut n = Name { six: ipv6(table), ..Name::default() };
        n.tick(&f.path, ip("192.168.1.20"), S);
        assert!(f.calls.lock().unwrap()[3].1.ends_with(b"2001:db8:0:1::5\0"));
        assert_eq!(f.names(), ["Hello", "EntryGroupNew", "AddAddress", "AddAddress", "Commit"]);
        // Neue IPv6-Adresse: neu anmelden, sonst liefe der Browser erst ins Leere.
        n.six = None;
        n.tick(&f.path, ip("192.168.1.20"), 31 * S);
        assert_eq!(f.names(), ["Hello", "EntryGroupNew", "AddAddress", "Commit"]);
    }

    #[test]
    fn follows_the_address_and_gives_way() {
        let f = Fake::new(None);
        let mut n = Name::default();
        n.tick(&f.path, None, S);
        n.tick(&f.path, ip("8.8.8.8"), S);
        n.tick(&f.path, ip("100.64.0.3"), S);
        assert!(f.names().is_empty(), "ohne Heimnetz kein Name");

        n.tick(&f.path, ip("192.168.1.20"), 2 * S);
        let body = f.calls.lock().unwrap()[2].1.clone();
        let mut want = vec![0xff; 8];
        want.extend([16, 0, 0, 0, 10, 0, 0, 0]);
        want.extend(b"eink.local\0\0");
        want.extend([12, 0, 0, 0]);
        want.extend(b"192.168.1.20\0");
        assert_eq!(body, want);
        assert_eq!(f.names(), ["Hello", "EntryGroupNew", "AddAddress", "Commit"]);

        f.state.store(2, Ordering::SeqCst);
        n.tick(&f.path, ip("192.168.1.20"), 32 * S);
        assert_eq!(f.names(), ["GetState", "GetHostNameFqdn"], "läuft, nichts Neues");
        assert_eq!(n.own.as_deref(), Some("kueche-2.local"));
        // Anderes WLAN: alte Verbindung zu, neue Adresse sofort.
        n.tick(&f.path, ip("10.0.0.7"), 62 * S);
        assert_eq!(f.names(), ["Hello", "EntryGroupNew", "AddAddress", "Commit"]);

        // Ein anderer Rahmen war schneller: Namen abgeben, später wieder fragen.
        f.state.store(3, Ordering::SeqCst);
        n.tick(&f.path, ip("10.0.0.7"), 92 * S);
        assert!(n.held.is_none() && n.own.is_none());
        f.closed();
        assert_eq!(f.names(), ["GetState"]);
        n.tick(&f.path, ip("10.0.0.7"), 122 * S);
        assert!(f.names().is_empty(), "nicht ständig");
        f.state.store(2, Ordering::SeqCst);
        n.tick(&f.path, ip("10.0.0.7"), 212 * S);
        n.tick(&f.path, ip("10.0.0.7"), 242 * S);
        assert_eq!(n.said, "zeigt auf diesen Rahmen", "der andere ist weg, dieser übernimmt");
        // Kein Netz mehr.
        n.tick(&f.path, None, 272 * S);
        f.closed();
    }

    #[test]
    fn the_name_may_already_be_taken_on_this_device() {
        let f = Fake::new(Some("AddAddress"));
        let mut n = Name::default();
        n.tick(&f.path, ip("10.0.0.7"), S);
        assert_eq!((n.not_before, n.held.is_none()), (121 * S, true));
        f.closed();
    }

    #[test]
    fn only_a_plain_own_name_is_passed_on() {
        assert_eq!(plain("eink-display-2.local").as_deref(), Some("eink-display-2.local"));
        for bad in ["eink.local", "EINK.local", ".local", "a.b.local", "boese.example", "a/b.local", "a\r\nx.local", "a@.local", ""] {
            assert_eq!(plain(bad), None, "{bad}");
        }
    }

    #[test]
    fn without_avahi_nothing_happens() {
        let mut n = Name::default();
        n.tick(Path::new("/gibt/es/nicht"), ip("10.0.0.7"), S);
        assert!(n.held.is_none());
        assert!(enabled("") && enabled("1") && !enabled("0"));
    }

    #[test]
    fn survives_garbage() {
        let mut seed = 9u64;
        for i in 0..20_000usize {
            let bytes: Vec<u8> = (0..i % 90)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    [seed as u8, 1, b's', b'u', b'g', 0][(seed >> 9) as usize % 6]
                })
                .collect();
            let _ = answer_to(&bytes);
            let _ = First(&bytes).string();
        }
    }
}
