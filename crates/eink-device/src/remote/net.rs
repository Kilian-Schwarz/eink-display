//! Adressen der Netzwerkkarten, ohne ein Programm zu starten.

use std::ffi::CStr;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub address: IpAddr,
    pub prefix: u8,
    /// VPN: Punkt-zu-Punkt-Karte (WireGuard, NetBird, Tailscale, OpenVPN)
    /// oder ZeroTier.
    pub tunnel: bool,
}

/// Alle Adressen; bei einem Fehler keine.
pub fn interfaces() -> Vec<Interface> {
    let mut list = std::ptr::null_mut();
    // SAFETY: getifaddrs legt bei Erfolg eine Liste an, die unten freigegeben wird.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        log::error!("cannot read network interfaces: {}", io::Error::last_os_error());
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = list;
    while !at.is_null() {
        // SAFETY: `at` ist ein Glied der Liste, gültig bis freeifaddrs.
        let entry = unsafe { &*at };
        at = entry.ifa_next;
        // SAFETY: Zeiger aus derselben Liste; `ip` prüft auf null.
        let (Some(address), mask) = (unsafe { ip(entry.ifa_addr) }, unsafe { ip(entry.ifa_netmask) }) else {
            continue;
        };
        // SAFETY: ifa_name ist immer eine Zeichenkette mit Ende.
        let name = unsafe { CStr::from_ptr(entry.ifa_name) }.to_string_lossy().into_owned();
        let flags = entry.ifa_flags as libc::c_int;
        if flags & libc::IFF_LOOPBACK != 0 {
            continue;
        }
        let prefix = match mask {
            Some(IpAddr::V4(m)) => m.to_bits().count_ones() as u8,
            Some(IpAddr::V6(m)) => m.to_bits().count_ones() as u8,
            None => if address.is_ipv4() { 32 } else { 128 },
        };
        let tunnel = flags & libc::IFF_POINTOPOINT != 0 || name.starts_with("zt");
        out.push(Interface { name, address, prefix, tunnel });
    }
    // SAFETY: von getifaddrs, wird danach nicht mehr benutzt.
    unsafe { libc::freeifaddrs(list) };
    out
}

/// # Safety
/// `a` ist null oder zeigt auf eine gültige Adresse passender Länge.
unsafe fn ip(a: *const libc::sockaddr) -> Option<IpAddr> {
    if a.is_null() {
        return None;
    }
    // SAFETY: laut Vorbedingung; read_unaligned verlangt keine Ausrichtung.
    unsafe {
        match i32::from((*a).sa_family) {
            libc::AF_INET => {
                let v4 = a.cast::<libc::sockaddr_in>().read_unaligned();
                Some(Ipv4Addr::from(u32::from_be(v4.sin_addr.s_addr)).into())
            }
            libc::AF_INET6 => {
                let v6 = a.cast::<libc::sockaddr_in6>().read_unaligned();
                Some(Ipv6Addr::from(v6.sin6_addr.s6_addr).into())
            }
            _ => None,
        }
    }
}

/// Ob sich zwei Netze überschneiden.
pub fn overlap(a: IpAddr, a_len: u8, b: IpAddr, b_len: u8) -> bool {
    let len = u32::from(a_len.min(b_len));
    match (a, b) {
        (IpAddr::V4(a), IpAddr::V4(b)) => (a.to_bits() ^ b.to_bits()).checked_shr(32 - len.min(32)).unwrap_or(0) == 0,
        (IpAddr::V6(a), IpAddr::V6(b)) => (a.to_bits() ^ b.to_bits()).checked_shr(128 - len.min(128)).unwrap_or(0) == 0,
        _ => false,
    }
}
