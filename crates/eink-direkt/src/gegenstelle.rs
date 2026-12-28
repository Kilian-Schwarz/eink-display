//! Ein Browser für Tests: str0m als voller ICE-Teilnehmer, der auch Unfug schickt.

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eink_tunnel::direkt::{Anfrage, Antwort};
use eink_tunnel::login::{hex, unhex};
use str0m::channel::{ChannelConfig, ChannelId};
use str0m::config::{DtlsVersion, Fingerprint};
use str0m::ice::IceCreds;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;

pub use crate::kanal::{ABBRUCH, ANFANG, ENDE, GROSS, KOPF, PLATZ, STUECK, ZUGLEICH};

pub struct Browser {
    rtc: Rtc,
    pub udp: UdpSocket,
    kanal: Option<ChannelId>,
    pub offen: bool,
    pub zu: bool,
    /// Zuletzt ein Paket vom Rahmen.
    pub gehoert: Option<Instant>,
    pub eingang: VecDeque<(u8, u32, Vec<u8>)>,
    hinaus: VecDeque<Vec<u8>>,
    platz: BTreeMap<u32, u64>,
    pub nr: u32,
}

#[derive(Debug, Default)]
pub struct Ergebnis {
    pub status: u64,
    pub kopf: serde_json::Value,
    pub inhalt: Vec<u8>,
}

impl Ergebnis {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.inhalt).unwrap_or_default()
    }
}

impl Browser {
    pub async fn neu() -> (Browser, Anfrage) {
        Self::an(Ipv4Addr::LOCALHOST.into()).await
    }

    pub async fn an(ip: IpAddr) -> (Browser, Anfrage) {
        let udp = UdpSocket::bind((ip, 0)).await.unwrap();
        let mut rtc = RtcConfig::new()
            .set_crypto_provider(Arc::new(crate::krypto::anbieter()))
            .set_dtls_cert(crate::krypto::zertifikat().unwrap())
            .set_dtls_version(DtlsVersion::Dtls12)
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host(udp.local_addr().unwrap(), "udp").unwrap());
        let mut api = rtc.direct_api();
        api.set_ice_controlling(true);
        let c = api.local_ice_credentials();
        let a = Anfrage { ufrag: c.ufrag, pwd: c.pass, abdruck: hex(&api.local_dtls_fingerprint().bytes) };
        (Browser { rtc, udp, kanal: None, offen: false, zu: false, gehoert: None, eingang: VecDeque::new(), hinaus: VecDeque::new(), platz: BTreeMap::new(), nr: 0 }, a)
    }

    pub fn antwort(&mut self, a: &Antwort) {
        for z in &a.adressen {
            self.rtc.add_remote_candidate(Candidate::host(z.parse::<SocketAddr>().unwrap(), "udp").unwrap());
        }
        let mut api = self.rtc.direct_api();
        api.set_remote_ice_credentials(IceCreds { ufrag: a.ufrag.clone(), pass: a.pwd.clone() });
        api.set_remote_fingerprint(Fingerprint { hash_func: "sha-256".into(), bytes: unhex::<32>(&a.abdruck).unwrap().to_vec() });
        api.start_dtls(true).unwrap();
        api.start_sctp(true);
        self.kanal = Some(api.create_data_channel(ChannelConfig { label: "eink".into(), negotiated: Some(0), ..Default::default() }));
    }

    /// Läuft, bis `fertig` gilt. `false`: Die Zeit war um.
    pub async fn bis(&mut self, frist: Duration, fertig: impl Fn(&Browser) -> bool) -> bool {
        let ende = Instant::now() + frist;
        let mut puffer = vec![0; 2048];
        loop {
            let (mut wecker, mut sofort) = (ende, 0);
            while self.rtc.is_alive() {
                match self.rtc.poll_output() {
                    Ok(Output::Timeout(t)) => {
                        wecker = wecker.min(t);
                        if self.nachlegen() {
                            continue;
                        }
                        if t > Instant::now() || sofort >= 8 {
                            break;
                        }
                        sofort += 1;
                        let _ = self.rtc.handle_input(Input::Timeout(Instant::now()));
                    }
                    Ok(Output::Transmit(t)) => {
                        let _ = self.udp.try_send_to(&t.contents, t.destination);
                    }
                    Ok(Output::Event(Event::ChannelOpen(..))) => self.offen = true,
                    Ok(Output::Event(Event::ChannelClose(_))) => self.zu = true,
                    Ok(Output::Event(Event::ChannelData(d))) => self.nachricht(&d.data),
                    Ok(Output::Event(_)) => {}
                    Err(_) => self.rtc.disconnect(),
                }
            }
            self.zu |= !self.rtc.is_alive();
            if fertig(self) {
                return true;
            }
            if Instant::now() >= ende || !self.rtc.is_alive() {
                return false;
            }
            let eingang = tokio::select! {
                r = self.udp.recv_from(&mut puffer) => match r {
                    Ok((n, von)) => {
                        self.gehoert = Some(Instant::now());
                        let Ok(contents) = puffer[..n].try_into() else { continue };
                        Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source: von, destination: self.udp.local_addr().unwrap(), contents })
                    }
                    Err(_) => continue,
                },
                () = tokio::time::sleep_until(wecker.max(Instant::now() + Duration::from_micros(200)).into()) => Input::Timeout(Instant::now()),
            };
            if self.rtc.handle_input(eingang).is_err() {
                self.rtc.disconnect();
            }
        }
    }

    fn nachricht(&mut self, d: &[u8]) {
        let nr = u32::from_be_bytes(d[1..5].try_into().unwrap());
        if d[0] == PLATZ {
            *self.platz.entry(nr).or_insert(ANFANG) += u64::from(u32::from_be_bytes(d[5..].try_into().unwrap()));
        }
        self.eingang.push_back((d[0], nr, d[5..].to_vec()));
    }

    fn nachlegen(&mut self) -> bool {
        let Some(id) = self.kanal.filter(|_| self.offen) else { return false };
        let (Some(m), Some(mut k)) = (self.hinaus.front(), self.rtc.channel(id)) else { return false };
        if !k.write(true, m).unwrap_or(false) {
            return false;
        }
        self.hinaus.pop_front();
        true
    }

    /// Eine Nachricht, wie sie dasteht.
    pub fn roh(&mut self, m: Vec<u8>) {
        self.hinaus.push_back(m);
    }

    pub fn schicken(&mut self, art: u8, nr: u32, inhalt: &[u8]) {
        let mut m = vec![art];
        m.extend(nr.to_be_bytes());
        m.extend(inhalt);
        self.roh(m);
    }

    pub fn kopf(&mut self, m: &str, p: &str, typ: Option<&str>, laenge: usize) -> u32 {
        self.nr += 1;
        let mut k = serde_json::json!({ "m": m, "p": p });
        if let Some(t) = typ {
            k["t"] = t.into();
            k["l"] = laenge.into();
        }
        self.schicken(KOPF, self.nr, k.to_string().as_bytes());
        self.nr
    }

    /// Schickt den Inhalt mit Rücksicht auf PLATZ, ohne ENDE.
    pub async fn inhalt(&mut self, nr: u32, b: &[u8]) {
        let mut weg = 0u64;
        for t in b.chunks(GROSS) {
            weg += t.len() as u64;
            let gut = |s: &Browser| s.platz.get(&nr).copied().unwrap_or(ANFANG) >= weg || s.eingang.iter().any(|(a, n, _)| *n == nr && *a != PLATZ);
            if !self.bis(Duration::from_secs(20), gut).await {
                return;
            }
            self.schicken(STUECK, nr, t);
        }
    }

    pub async fn abholen(&mut self, nr: u32) -> Option<Ergebnis> {
        let fertig = |s: &Browser| s.eingang.iter().any(|(a, n, _)| *n == nr && matches!(*a, ENDE | ABBRUCH));
        self.bis(Duration::from_secs(20), fertig).await;
        let mut e = Ergebnis::default();
        let mut ganz = false;
        self.eingang.retain(|(a, n, b)| {
            if *n != nr {
                return true;
            }
            match *a {
                KOPF => {
                    e.kopf = serde_json::from_slice(b).unwrap();
                    e.status = e.kopf["s"].as_u64().unwrap();
                }
                STUECK => e.inhalt.extend(b),
                ENDE => ganz = true,
                _ => {}
            }
            false
        });
        ganz.then_some(e)
    }

    pub async fn fragen(&mut self, m: &str, p: &str, typ: Option<&str>, b: &[u8]) -> Option<Ergebnis> {
        let nr = self.kopf(m, p, typ, b.len());
        self.inhalt(nr, b).await;
        self.schicken(ENDE, nr, &[]);
        self.abholen(nr).await
    }
}
