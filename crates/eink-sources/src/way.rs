//! Wohin ein Abruf darf: Eine Weiterleitung führt nie aus dem Internet ins
//! Heimnetz und nie von https zu http. Entschieden wird bei der
//! Namensauflösung, also an genau den Adressen, zu denen verbunden wird.

use std::cell::RefCell;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

/// Der bisherige Weg eines Abrufs.
#[derive(Default)]
struct Way {
    /// Adressen des eingetragenen Rechners; leer vor dem ersten Schritt.
    start: Vec<IpAddr>,
    /// Eine Station lag im Internet. Von da an bestimmt sie das Ziel.
    public: bool,
    https: bool,
    /// Die Adresse kam von unterwegs: gar kein Weg ins Heimnetz.
    away: bool,
}

thread_local! {
    // ureq löst Namen im aufrufenden Faden auf, je Schritt genau einmal.
    static WAY: RefCell<Way> = RefCell::default();
}

/// Vor jedem Abruf: Die nächste Adresse ist die eingetragene. `away`: Sie kam
/// von unterwegs, siehe `eink_core::VON_UNTERWEGS`.
pub(crate) fn begin(away: bool) {
    WAY.set(Way { away, ..Way::default() });
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    Home,
    Away,
    V6,
    Plain,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refused::Home => "Weiterleitung aus dem Internet ins Heimnetz abgelehnt",
            Refused::Away => "von unterwegs eingetragene Adresse führt ins Heimnetz, abgelehnt",
            Refused::V6 => "von unterwegs eingetragene Adresse gibt es nur über IPv6, das geht nur zu Hause eingetragen",
            Refused::Plain => "Weiterleitung von https auf unverschlüsseltes http abgelehnt",
        })
    }
}

impl std::error::Error for Refused {}

#[derive(Debug)]
pub(crate) struct Guard<R>(pub R);

impl<R: Resolver> Resolver for Guard<R> {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let https = uri.scheme_str() == Some("https");
        if WAY.with_borrow(|w| w.https && !https) {
            return Err(ureq::Error::Other(Box::new(Refused::Plain)));
        }
        let mut found = self.0.resolve(uri, config, timeout)?;
        WAY.with_borrow_mut(|w| {
            let ips = || found.iter().map(|a| a.ip());
            if w.away && ips().any(is_home) {
                return Err(ureq::Error::Other(Box::new(Refused::Away)));
            }
            if w.away {
                // Geräte zu Hause haben oft auch öffentliche IPv6-Adressen, und
                // an ihnen ist nicht zu erkennen, dass sie nebenan stehen.
                let mut v4 = self.0.empty();
                found.iter().filter(|a| a.is_ipv4()).for_each(|a| v4.push(*a));
                if v4.is_empty() {
                    return Err(ureq::Error::Other(Box::new(Refused::V6)));
                }
                found = v4;
            }
            let ips = || found.iter().map(|a| a.ip());
            if w.start.is_empty() {
                w.start = ips().collect();
            } else if w.public && ips().any(|ip| is_home(ip) && !w.start.contains(&ip)) {
                // Auch bei nur einer Heimadresse unter mehreren: Welche davon
                // antwortet, bestimmt sonst der Zufall. Die des eingetragenen
                // Rechners selbst (NAS mit IPv4 zu Hause und öffentlicher
                // IPv6) bleiben erlaubt.
                return Err(ureq::Error::Other(Box::new(Refused::Home)));
            }
            w.public |= ips().any(|ip| !is_home(ip));
            w.https = https;
            Ok(())
        })?;
        Ok(found)
    }
}

/// Alles, was nicht im Internet liegt. Dieselbe Regel steht in eink-web
/// (`api/share/words.rs`).
pub(crate) fn is_home(ip: IpAddr) -> bool {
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
