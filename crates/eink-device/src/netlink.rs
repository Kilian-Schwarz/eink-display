//! Ereignisse des Kernels zur Netzwerkkarte, ohne NetworkManager zu fragen.

use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eink_core::NetEvent;

use crate::{Waker, HOTSPOT_IP};

const NLMSG_ERROR: u16 = 2;
const RTM_NEWLINK: u16 = 16;
const RTM_DELLINK: u16 = 17;
const RTM_NEWADDR: u16 = 20;
const RTM_DELADDR: u16 = 21;
const IFF_LOWER_UP: u32 = 1 << 16;
const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;
const AF_INET: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raw {
    Link(bool),
    AddrNew(Ipv4Addr),
    AddrGone(Ipv4Addr),
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Liest alle Nachrichten eines Datagramms; Unverständliches wird übergangen.
pub fn parse(mut buf: &[u8], ifindex: u32) -> Vec<Raw> {
    let mut out = Vec::new();
    while let (Some(len), Some(kind)) = (u32_at(buf, 0), u16_at(buf, 4)) {
        let len = len as usize;
        if len < 16 || len > buf.len() || kind == NLMSG_ERROR {
            break;
        }
        if let Some(raw) = message(kind, &buf[16..len], ifindex) {
            out.push(raw);
        }
        buf = buf.get((len + 3) & !3..).unwrap_or(&[]);
    }
    out
}

fn message(kind: u16, body: &[u8], ifindex: u32) -> Option<Raw> {
    // In ifinfomsg und ifaddrmsg steht die Nummer der Karte an derselben Stelle.
    if u32_at(body, 4)? != ifindex {
        return None;
    }
    match kind {
        RTM_NEWLINK => Some(Raw::Link(u32_at(body, 8)? & IFF_LOWER_UP != 0)),
        RTM_DELLINK => Some(Raw::Link(false)),
        RTM_NEWADDR | RTM_DELADDR if body[0] == AF_INET => {
            let ip = address(body.get(8..)?)?;
            Some(if kind == RTM_NEWADDR { Raw::AddrNew(ip) } else { Raw::AddrGone(ip) })
        }
        _ => None,
    }
}

fn address(mut attrs: &[u8]) -> Option<Ipv4Addr> {
    let mut found = None;
    while let (Some(len), Some(kind)) = (u16_at(attrs, 0), u16_at(attrs, 2)) {
        let len = usize::from(len);
        if len < 4 || len > attrs.len() {
            break;
        }
        if let Ok(ip) = <[u8; 4]>::try_from(&attrs[4..len]) {
            match kind {
                IFA_LOCAL => return Some(ip.into()),
                IFA_ADDRESS => found = Some(ip.into()),
                _ => {}
            }
        }
        attrs = attrs.get((len + 3) & !3..).unwrap_or(&[]);
    }
    found
}

/// Macht aus Rohmeldungen die Ereignisse der Zustandsmaschine: nur Wechsel,
/// nichts vom eigenen Hotspot.
#[derive(Default)]
pub struct Filter {
    up: Option<bool>,
    ip: Option<Ipv4Addr>,
}

impl Filter {
    pub fn feed(&mut self, raw: Raw) -> Option<NetEvent> {
        match raw {
            Raw::Link(up) => {
                let was = self.up.replace(up);
                match (was, up) {
                    (Some(false) | None, true) => Some(NetEvent::LinkUp),
                    (Some(true) | None, false) => {
                        self.ip = None;
                        Some(NetEvent::LinkDown)
                    }
                    _ => None,
                }
            }
            Raw::AddrNew(ip) if ip == HOTSPOT_IP || ip.is_link_local() || ip.is_loopback() => None,
            Raw::AddrNew(ip) => {
                self.ip = Some(ip);
                Some(NetEvent::AddressChanged(ip.into()))
            }
            // Adresse weg heißt nicht erreichbar, auch wenn der Funk steht.
            Raw::AddrGone(ip) if self.ip == Some(ip) => {
                self.ip = None;
                Some(NetEvent::LinkDown)
            }
            Raw::AddrGone(_) => None,
        }
    }
}

/// Netlink-Socket samt Weckleitung.
pub struct Watch {
    iface: String,
    filter: Filter,
    ready: std::collections::VecDeque<NetEvent>,
    #[cfg(target_os = "linux")]
    socket: Option<std::os::fd::OwnedFd>,
    wake_rx: UnixStream,
    wake_tx: Arc<UnixStream>,
}

impl Watch {
    pub fn new(iface: &str) -> std::io::Result<Self> {
        let (rx, tx) = UnixStream::pair()?;
        rx.set_nonblocking(true)?;
        tx.set_nonblocking(true)?;
        #[cfg(target_os = "linux")]
        let socket = match open() {
            Ok(s) => Some(s),
            Err(e) => {
                log::warn!("Netlink nicht verfügbar ({e}), Netzwechsel fallen erst verspätet auf");
                None
            }
        };
        Ok(Watch {
            iface: iface.into(),
            filter: Filter::default(),
            ready: Default::default(),
            #[cfg(target_os = "linux")]
            socket,
            wake_rx: rx,
            wake_tx: Arc::new(tx),
        })
    }

    pub fn waker(&self) -> Waker {
        let tx = self.wake_tx.clone();
        // Eine volle Leitung weckt auch so.
        Arc::new(move || drop((&*tx).write(&[1])))
    }

    /// Weckruf zuerst; auf dem Entwicklungsrechner bleibt es dabei.
    fn fds(&self) -> Vec<libc::pollfd> {
        let wake = Some(self.wake_rx.as_raw_fd());
        #[cfg(target_os = "linux")]
        let socket = self.socket.as_ref().map(AsRawFd::as_raw_fd);
        #[cfg(not(target_os = "linux"))]
        let socket = None;
        [wake, socket]
            .into_iter()
            .flatten()
            .map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 })
            .collect()
    }

    pub fn wait(&mut self, max: Duration) -> Option<NetEvent> {
        let end = Instant::now() + max;
        loop {
            if let Some(e) = self.ready.pop_front() {
                return Some(e);
            }
            let left = end.saturating_duration_since(Instant::now());
            // Aufrunden, sonst dreht die Schleife in der letzten Millisekunde.
            let ms = i32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i32::MAX);
            let mut fds = self.fds();
            // SAFETY: `fds` lebt während des Aufrufs, die Länge stimmt.
            let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
            if n < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                std::thread::sleep(left.min(Duration::from_secs(1)));
                return None;
            }
            if n == 0 {
                return None;
            }
            if fds[0].revents != 0 {
                let mut sink = [0u8; 64];
                while matches!(self.wake_rx.read(&mut sink), Ok(n) if n == sink.len()) {}
                return None;
            }
            self.receive();
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn receive(&mut self) {
        let _ = (&self.iface, &mut self.filter);
    }

    #[cfg(target_os = "linux")]
    fn receive(&mut self) {
        let Some(socket) = &self.socket else { return };
        let Ok(name) = std::ffi::CString::new(self.iface.as_str()) else { return };
        // SAFETY: gültige, nullterminierte Zeichenkette.
        let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            // SAFETY: Zeiger und Länge gehören zu `buf`.
            let n = unsafe { libc::recv(socket.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n <= 0 {
                let e = std::io::Error::last_os_error();
                if n < 0 && e.raw_os_error() == Some(libc::ENOBUFS) {
                    // Meldungen verloren: nachsehen lassen.
                    self.ready.push_back(NetEvent::LinkUp);
                    continue;
                }
                return;
            }
            for raw in parse(&buf[..n as usize], index) {
                self.ready.extend(self.filter.feed(raw));
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn open() -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    let check = |r: i32| if r < 0 { Err(std::io::Error::last_os_error()) } else { Ok(r) };
    // SAFETY: gewöhnliche Systemaufrufe; der Deskriptor gehört danach `OwnedFd`.
    unsafe {
        let kind = libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
        let fd = check(libc::socket(libc::AF_NETLINK, kind, libc::NETLINK_ROUTE))?;
        let fd = std::os::fd::OwnedFd::from_raw_fd(fd);
        let mut addr: libc::sockaddr_nl = std::mem::zeroed();
        addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        addr.nl_groups = (libc::RTMGRP_LINK | libc::RTMGRP_IPV4_IFADDR) as u32;
        let len = std::mem::size_of_val(&addr) as libc::socklen_t;
        check(libc::bind(fd.as_raw_fd(), std::ptr::addr_of!(addr).cast(), len))?;
        Ok(fd)
    }
}
