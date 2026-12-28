//! Eine Verbindung: ICE, DTLS und SCTP von str0m, darüber [`Kanal`].

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eink_tunnel::direkt::{Anfrage, Antwort, SEKUNDEN};
use eink_tunnel::login::{hex, random, unhex};
use str0m::channel::{ChannelConfig, ChannelId};
use str0m::config::{DtlsCert, DtlsVersion, Fingerprint};
use str0m::crypto::CryptoProvider;
use str0m::ice::IceCreds;
use str0m::{Candidate, Event, Input, Output, Rtc, RtcConfig};
use tokio::sync::Notify;

use crate::kanal::{Kanal, GROSS, RAND};
use crate::{dienst, Fristen, Zweck};

/// So viel liegt höchstens ungesendet im Kanal.
const PUFFER: usize = 64 << 10;
/// Zeit für die letzten Nachrichten und den Abschied.
const ABSCHIED: Duration = Duration::from_secs(2);

pub struct Verbindung {
    pub id: String,
    pub sitzung: String,
    pub adressen: Vec<IpAddr>,
    rtc: Rtc,
    kanal_id: ChannelId,
    kanal: Kanal,
    offen: bool,
    /// Bis dahin muss der Kanal offen sein, danach: bis dahin gilt sie.
    beginn: Instant,
    bis: Instant,
    zuletzt: Instant,
    wecker: Instant,
    schluss: Option<Instant>,
    wartend: Option<Vec<u8>>,
    /// Was sie nur zu sagen hat, dann endet sie.
    gruss: Option<Vec<u8>>,
}

impl Verbindung {
    #[allow(clippy::too_many_arguments)]
    pub fn neu(
        krypto: Arc<CryptoProvider>, zertifikat: DtlsCert, a: &Anfrage, sitzung: String, zweck: Zweck, adressen: Vec<IpAddr>, port: u16, fristen: &Fristen, melder: Arc<Notify>,
    ) -> Result<Self, String> {
        let text = |e: &dyn std::fmt::Display| e.to_string();
        let jetzt = Instant::now();
        let id = hex(&random::<8>().map_err(|e| text(&e))?);
        let eigen = IceCreds { ufrag: hex(&random::<4>().map_err(|e| text(&e))?), pass: hex(&random::<16>().map_err(|e| text(&e))?) };
        let mut rtc = RtcConfig::new()
            .set_crypto_provider(krypto)
            .set_dtls_cert(zertifikat)
            .set_dtls_version(DtlsVersion::Dtls12)
            .set_local_ice_credentials(eigen)
            .set_ice_lite(true)
            .set_sctp_max_message_size((GROSS + RAND) as u32)
            .set_sctp_max_buffered_amount(PUFFER + 2 * (GROSS + RAND))
            .clear_codecs()
            .clear_extension_map()
            .build(jetzt);
        for ip in &adressen {
            let c = Candidate::host(SocketAddr::new(*ip, port), "udp").map_err(|e| text(&e))?;
            rtc.add_local_candidate(c);
        }
        let mut api = rtc.direct_api();
        api.set_ice_controlling(false);
        api.set_remote_ice_credentials(IceCreds { ufrag: a.ufrag.clone(), pass: a.pwd.clone() });
        let abdruck = unhex::<32>(&a.abdruck).ok_or("fingerprint")?;
        api.set_remote_fingerprint(Fingerprint { hash_func: "sha-256".into(), bytes: abdruck.to_vec() });
        api.start_dtls(false).map_err(|e| text(&e))?;
        api.start_sctp(false);
        let kanal_id = api.create_data_channel(ChannelConfig { label: "eink".into(), negotiated: Some(0), ..Default::default() });
        let (d, gruss) = match zweck {
            Zweck::Dienst(d) => (d, None),
            // Kommt nie dran: `ereignis` gibt dem Kanal hier nichts.
            Zweck::Gruss(t) => (dienst(|_| async { hyper::Response::new(http_body_util::Empty::new()) }), Some(t)),
        };
        Ok(Verbindung {
            id, sitzung, adressen, rtc, kanal_id, kanal: Kanal::neu(d, melder), offen: false,
            beginn: jetzt, bis: jetzt + fristen.gilt, zuletzt: jetzt, wecker: jetzt, schluss: None, wartend: None, gruss,
        })
    }

    pub fn antwort(&mut self, port: u16) -> Antwort {
        let api = self.rtc.direct_api();
        let eigen = api.local_ice_credentials();
        Antwort {
            id: self.id.clone(),
            ufrag: eigen.ufrag,
            pwd: eigen.pass,
            abdruck: hex(&api.local_dtls_fingerprint().bytes),
            adressen: self.adressen.iter().map(|ip| SocketAddr::new(*ip, port).to_string()).collect(),
            sekunden: SEKUNDEN,
        }
    }

    pub fn gruesst(&self) -> bool {
        self.gruss.is_some()
    }

    pub fn verlaengern(&mut self, jetzt: Instant, fristen: &Fristen) {
        self.bis = jetzt + fristen.gilt;
    }

    pub fn lebt(&self) -> bool {
        self.rtc.is_alive()
    }

    pub fn nimmt(&self, eingang: &Input) -> bool {
        self.rtc.accepts(eingang)
    }

    pub fn herein(&mut self, eingang: Input) {
        self.zuletzt = Instant::now();
        if let Err(e) = self.rtc.handle_input(eingang) {
            // Ein einzelnes kaputtes Paket darf jeder schicken, der die Adresse des Browsers fälscht.
            log::debug!("direct connection {}: {e}", self.id);
        }
        // Gleich weiter, auch wenn sonst nichts anläge.
        self.wecker = self.zuletzt;
    }

    fn schliessen(&mut self, jetzt: Instant, warum: &str) {
        if self.schluss.is_none() {
            log::info!("direct connection {}: {warum}", self.id);
            self.schluss = Some(jetzt + ABSCHIED);
            if self.rtc.close().is_err() {
                self.rtc.disconnect();
            }
        }
    }

    /// Schickt, was ansteht, und sagt, wann es weitergeht.
    pub fn antreiben(&mut self, jetzt: Instant, fristen: &Fristen, mut senden: impl FnMut(&[u8], SocketAddr)) -> Instant {
        let frist = if self.gruesst() {
            self.beginn + if self.offen { fristen.gegruesst } else { fristen.gruss }
        } else if self.offen { self.bis.min(self.zuletzt + fristen.still) } else { self.bis.min(self.beginn + fristen.oeffnen) };
        if jetzt >= frist {
            self.schliessen(jetzt, "time is up");
        }
        if self.schluss.is_some_and(|s| jetzt >= s) {
            self.rtc.disconnect();
        }
        if jetzt >= self.wecker && self.rtc.is_alive() && self.rtc.handle_input(Input::Timeout(jetzt)).is_err() {
            self.rtc.disconnect();
        }
        let mut sofort = 0;
        while self.rtc.is_alive() {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(t)) => {
                    if self.fuellen(jetzt) {
                        continue;
                    }
                    // Fällig ist fällig: Der Wecker ginge erst nach ein bis zwei Millisekunden,
                    // und das bei jedem Schub.
                    if t <= jetzt && sofort < 8 {
                        sofort += 1;
                        if self.rtc.handle_input(Input::Timeout(jetzt)).is_err() {
                            self.rtc.disconnect();
                        }
                        continue;
                    }
                    self.wecker = t.max(jetzt + Duration::from_millis(1));
                    return self.wecker.min(self.schluss.unwrap_or(frist));
                }
                Ok(Output::Transmit(t)) => senden(&t.contents, t.destination),
                Ok(Output::Event(e)) => self.ereignis(e, jetzt),
                Err(e) => {
                    log::info!("direct connection {}: {e}", self.id);
                    self.rtc.disconnect();
                }
            }
        }
        jetzt
    }

    fn ereignis(&mut self, e: Event, jetzt: Instant) {
        if self.schluss.is_some() {
            return;
        }
        let regel = match e {
            Event::ChannelOpen(id, _) if id == self.kanal_id => {
                log::info!("direct connection {}: channel open", self.id);
                self.offen = true;
                if self.gruss.is_some() {
                    self.wartend = self.gruss.clone();
                    // Ab hier zählt `gegruesst`.
                    self.beginn = jetzt;
                }
                Ok(())
            }
            Event::ChannelData(_) if self.gruesst() => Err("only a greeting here"),
            Event::ChannelData(d) if d.id == self.kanal_id && d.binary => self.kanal.herein(&d.data, jetzt),
            Event::ChannelOpen(..) | Event::ChannelData(_) => Err("another channel"),
            Event::ChannelClose(_) => Err("closed by the browser"),
            Event::IceConnectionStateChange(z) => {
                log::debug!("direct connection {}: ICE {z:?}", self.id);
                Ok(())
            }
            Event::Connected => {
                log::debug!("direct connection {}: encrypted", self.id);
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(warum) = regel {
            self.schliessen(jetzt, warum);
        }
    }

    /// Gibt dem Kanal Nachrichten, solange Platz ist. `true`: Es kam etwas dazu.
    fn fuellen(&mut self, jetzt: Instant) -> bool {
        if !self.offen || self.schluss.is_some() {
            return false;
        }
        let mut neu = false;
        loop {
            let Some(mut k) = self.rtc.channel(self.kanal_id) else { return neu };
            let voll = k.buffered_amount();
            if voll >= PUFFER {
                return neu;
            }
            let Some(text) = self.wartend.take().or_else(|| self.kanal.heraus()) else {
                if self.kanal.abgemeldet && voll == 0 {
                    self.schliessen(jetzt, "signed out");
                    return true;
                }
                return neu;
            };
            match k.write(true, &text) {
                Ok(true) => neu = true,
                Ok(false) => {
                    self.wartend = Some(text);
                    return neu;
                }
                Err(e) => {
                    log::info!("direct connection {}: {e}", self.id);
                    self.rtc.disconnect();
                    return neu;
                }
            }
        }
    }
}
