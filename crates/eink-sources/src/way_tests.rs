//! Die Namen stehen in einer Tabelle, und jede Verbindung landet auf diesem
//! Rechner: So antwortet auch eine „öffentliche“ Adresse.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use eink_core::{FetchError, Fetcher};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    ConnectionDetails, Connector, DefaultConnector, NextTimeout, Transport,
};

use crate::http::Http;
use crate::tests::{calendar, fetcher, now, Reply, Server, ICS};
use crate::way::{begin, is_home, Guard, Refused};

const WEB: &str = "93.184.215.14";
const WEB6: &str = "2606:2800:21f::1";

#[derive(Debug)]
struct Table;

impl Resolver for Table {
    fn resolve(
        &self,
        uri: &Uri,
        _: &Config,
        _: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let host = uri.host().unwrap().trim_matches(['[', ']']);
        let ips: &[&str] = match host {
            "web.test" => &[WEB],
            "web6.test" => &[WEB6],
            "nas.test" => &["192.168.1.50"],
            "drucker.test" => &["192.168.1.60"],
            "nas6.test" => &["fd00::50"],
            "lokal6.test" => &["fe80::50"],
            "verpackt.test" => &["::ffff:192.168.1.50"],
            "beides.test" => &[WEB, "192.168.1.50"],
            "router6.test" => &["2003:e0:1:2::1"],
            "zwei.test" => &[WEB6, WEB],
            "beides6.test" => &[WEB6, "fd00::50"],
            ip => &[ip],
        };
        let mut out = self.empty();
        for ip in ips {
            let ip = ip.parse().map_err(|_| ureq::Error::HostNotFound)?;
            out.push(SocketAddr::new(ip, uri.port_u16().unwrap_or(80)));
        }
        Ok(out)
    }
}

/// Merkt sich, wohin verbunden würde, und verbindet mit 127.0.0.1.
#[derive(Debug)]
struct Here(DefaultConnector, Arc<Mutex<Vec<IpAddr>>>);

impl Connector<()> for Here {
    type Out = Box<dyn Transport>;

    fn connect(
        &self,
        d: &ConnectionDetails,
        _: Option<()>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        self.1.lock().unwrap().extend(d.addrs.iter().map(|a| a.ip()));
        let mut addrs = d.resolver.empty();
        addrs.push(SocketAddr::from(([127, 0, 0, 1], d.addrs[0].port())));
        let here = ConnectionDetails {
            uri: d.uri,
            addrs,
            config: d.config,
            request_level: d.request_level,
            resolver: d.resolver,
            now: d.now,
            timeout: d.timeout,
            current_time: d.current_time.clone(),
            run_connector: d.run_connector.clone(),
            register_shutdown: d.register_shutdown.clone(),
        };
        self.0.connect(&here, None)
    }
}

/// Ruft `hosts[0]` ab; jeder Rechner leitet zum nächsten weiter, der letzte
/// hat den Kalender. Liefert das Ergebnis und die Zahl der Anfragen.
fn follow(hosts: &'static [&'static str]) -> (Result<(), FetchError>, usize) {
    let (result, asked) = follow_as(hosts, "");
    assert!(asked > 0);
    (result, asked)
}

fn follow_as(hosts: &'static [&'static str], tail: &str) -> (Result<(), FetchError>, usize) {
    let port = Arc::new(Mutex::new(String::new()));
    let known = port.clone();
    let server = Server::new(move |path| {
        let next = path.trim_start_matches('/').parse::<usize>().unwrap() + 1;
        match hosts.get(next) {
            None => Reply::Full(200, "", ICS.into()),
            Some(host) => {
                let port = known.lock().unwrap();
                let to = format!("Location: http://{host}:{port}/{next}\r\n");
                Reply::Full(302, Box::leak(to.into_boxed_str()), Vec::new())
            }
        }
    });
    let number = server.url.rsplit(':').next().unwrap().to_string();
    port.lock().unwrap().clone_from(&number);
    let reached = Arc::new(Mutex::new(Vec::new()));
    let http = Http::with_parts(Here(DefaultConnector::new(), reached.clone()), Table);
    let (_d, f) = fetcher();
    let mut f = f.with_http(http);
    let result = f.fetch(&calendar(format!("http://{}:{number}/0{tail}", hosts[0])), now());
    let asked = server.requests().len();
    assert_eq!(reached.lock().unwrap().is_empty(), asked == 0);
    (result.map(drop), asked)
}

#[test]
fn the_internet_never_leads_home() {
    for home in [
        "nas.test", "nas6.test", "lokal6.test", "verpackt.test", "beides.test", "beides6.test",
        "192.168.1.50", "127.0.0.1", "0.0.0.0", "100.64.0.1", "169.254.1.1", "[::1]", "[::]",
        "[fd00::1]", "[::ffff:10.0.0.1]", "[64:ff9b::c0a8:101]", "[2002:c0a8:101::1]",
    ] {
        for web in ["web.test", "web6.test"] {
            let hosts = Box::leak(Box::new([web, home]));
            assert_eq!(follow(hosts), (Err(FetchError::Invalid), 1), "{web} -> {home}");
        }
    }
    // Auch nicht über Umwege.
    assert_eq!(follow(&["web.test", "web6.test", "nas.test"]), (Err(FetchError::Invalid), 2));
    assert_eq!(follow(&["nas.test", "web.test", "drucker.test"]), (Err(FetchError::Invalid), 2));
}

#[test]
fn other_ways_stay_open() {
    assert_eq!(follow(&["web.test", "web6.test", "web.test"]), (Ok(()), 3));
    assert_eq!(follow(&["nas.test"]), (Ok(()), 1));
    assert_eq!(follow(&["nas.test", "drucker.test", "nas6.test"]), (Ok(()), 3));
    assert_eq!(follow(&["nas.test", "web.test"]), (Ok(()), 2));
}

/// Ein NAS mit IPv4 zu Hause und öffentlicher IPv6 darf auf sich selbst
/// weiterleiten, aber nicht auf andere Geräte.
#[test]
fn one_name_with_both_kinds_of_address() {
    assert_eq!(follow(&["beides.test", "beides.test"]), (Ok(()), 2));
    assert_eq!(follow(&["beides.test", "nas.test"]), (Ok(()), 2));
    assert_eq!(follow(&["beides.test", "drucker.test"]), (Err(FetchError::Invalid), 1));
}

#[test]
fn https_never_becomes_http() {
    let guard = Guard(Table);
    let step = |url: &'static str| {
        guard
            .resolve(&Uri::from_static(url), &Config::default(), NextTimeout::default())
            .map(drop)
            .map_err(|e| match e {
                ureq::Error::Other(e) => *e.downcast::<Refused>().unwrap(),
                e => panic!("{e}"),
            })
    };
    begin(false);
    assert_eq!(step("http://web.test/"), Ok(()));
    assert_eq!(step("https://web.test/"), Ok(()));
    assert_eq!(step("https://web6.test/"), Ok(()));
    assert_eq!(step("http://web.test/"), Err(Refused::Plain));
    // Der nächste Abruf fängt neu an.
    begin(false);
    assert_eq!(step("http://nas.test/"), Ok(()));
}

#[test]
fn borders_of_the_home_ranges() {
    for ip in [
        "0.255.255.255", "10.0.0.0", "100.64.0.0", "100.127.255.255", "127.255.255.255",
        "169.254.0.0", "172.16.0.0", "172.31.255.255", "192.168.255.255", "224.0.0.1",
        "255.255.255.255", "::", "::1", "::10.0.0.1", "::ffff:127.0.0.1", "::ffff:0:10.0.0.1",
        "64:ff9b::a00:1", "64:ff9b:1::1", "2002:a00:1::", "fc00::", "fdff::1", "fe80::1",
        "febf::1", "ff02::1",
    ] {
        assert!(is_home(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "1.1.1.1", "9.255.255.255", "100.63.255.255", "100.128.0.0", "172.15.0.1", "172.32.0.0",
        "192.167.0.1", "223.255.255.255", "::ffff:1.1.1.1", "64:ff9b::101:101", "2002:101:101::",
        "2003:e0::1", WEB6,
    ] {
        assert!(!is_home(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn an_address_from_away_never_reaches_home() {
    let away = |hosts| follow_as(hosts, eink_core::VON_UNTERWEGS);
    let no = Err(FetchError::Invalid);
    for home in ["nas.test", "nas6.test", "beides.test", "beides6.test", "verpackt.test", "127.0.0.1", "192.168.1.50", "[::1]", "[fd00::1]"] {
        assert_eq!(away(Box::leak(Box::new([home]))), (no, 0), "{home}");
        assert_eq!(away(Box::leak(Box::new(["web.test", home]))), (no, 1), "web -> {home}");
    }
    assert_eq!(away(&["web.test", "zwei.test"]), (Ok(()), 2));
    // Eine öffentliche IPv6-Adresse kann nebenan stehen, auch nach einer Umleitung.
    for v6 in ["router6.test", "[2003:e0:1:2::1]", "web6.test"] {
        assert_eq!(away(Box::leak(Box::new([v6]))), (no, 0), "{v6}");
        assert_eq!(away(Box::leak(Box::new(["web.test", v6]))), (no, 1), "web -> {v6}");
    }
}

/// Im Protokoll steht der Grund, damit man „nur IPv6“ von „Heimnetz“ unterscheidet.
#[test]
fn only_ipv6_says_so() {
    let grund = |url: &'static str| {
        begin(true);
        match Guard(Table).resolve(&Uri::from_static(url), &Config::default(), NextTimeout::default()) {
            Err(ureq::Error::Other(e)) => Some(*e.downcast::<Refused>().unwrap()),
            r => r.map(|_| None).unwrap(),
        }
    };
    assert_eq!((grund("https://web6.test/"), grund("https://nas.test/"), grund("https://zwei.test/")), (Some(Refused::V6), Some(Refused::Away), None));
}
