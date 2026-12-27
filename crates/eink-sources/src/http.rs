//! Der eine Weg ins Netz: nur http und https, begrenzte Weiterleitungen,
//! begrenzte Größe. Protokolliert werden nur Art und Rechnername, denn Pfad und
//! Parameter von Kalender- und Feed-Adressen sind oft selbst das Kennwort.

use std::io::{self, Read};
use std::sync::Arc;
use std::time::Duration;

use eink_core::FetchError;
use ureq::config::Config;
use ureq::tls::TlsConfig;
use ureq::unversioned::resolver::{DefaultResolver, Resolver};
use ureq::unversioned::transport::{Connector, DefaultConnector};
use ureq::Agent;

use crate::way::{self, Guard, Refused};

const USER_AGENT: &str = concat!("eink-display/", env!("CARGO_PKG_VERSION"));
const MAX_REDIRECTS: u32 = 5;

/// Grenzen eines Abrufs.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub(crate) resolve: Duration,
    /// Verbindungsaufbau samt TLS.
    pub(crate) connect: Duration,
    /// Warten auf die ersten Antwortzeilen.
    pub(crate) response: Duration,
    /// Alles zusammen, Weiterleitungen und Download inbegriffen.
    pub(crate) total: Duration,
}

/// Großzügig, weil der Pi Zero schon für den TLS-Aufbau Sekunden braucht: Mit
/// 10 s für alles kam ein großer Kalender nie an.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub resolve: Duration,
    pub connect: Duration,
    pub response: Duration,
    pub total_calendar: Duration,
    pub total_web: Duration,
    /// Geräte im eigenen Netz (Home Assistant).
    pub total_lan: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        let s = Duration::from_secs;
        Timeouts {
            resolve: s(15),
            connect: s(30),
            response: s(30),
            total_calendar: s(120),
            total_web: s(60),
            total_lan: s(30),
        }
    }
}

impl Timeouts {
    fn limits(&self, total: Duration) -> Limits {
        Limits {
            resolve: self.resolve,
            connect: self.connect,
            response: self.response,
            total,
        }
    }

    pub(crate) fn calendar(&self) -> Limits {
        self.limits(self.total_calendar)
    }

    pub(crate) fn web(&self) -> Limits {
        self.limits(self.total_web)
    }

    pub(crate) fn lan(&self) -> Limits {
        self.limits(self.total_lan)
    }
}

pub(crate) struct Request<'a> {
    /// Für die Logzeile.
    pub what: &'static str,
    /// Schon geprüft, siehe [`user_url`].
    pub url: &'a str,
    pub limit: u64,
    pub limits: Limits,
    pub bearer: Option<&'a str>,
    /// Keine Weiterleitung: Die Anfrage erreicht nur den
    /// eingestellten Rechner.
    pub pinned: bool,
    /// Von unterwegs eingetragen: nur öffentliche Ziele.
    pub away: bool,
}

pub(crate) struct Body {
    pub bytes: Vec<u8>,
    /// Die Länge war angekündigt, ein Abbruch wäre also aufgefallen.
    pub length_known: bool,
}

pub(crate) struct Http {
    agent: Agent,
}

impl Http {
    pub fn new() -> Self {
        Self::with_parts(DefaultConnector::new(), DefaultResolver::default())
    }

    /// Eigene Verbindung und Namensauflösung, für Tests.
    pub(crate) fn with_parts(connector: impl Connector, resolver: impl Resolver) -> Self {
        // `ring` kennt keine Post-Quanten-Verfahren; die Alternative
        // `aws-lc-rs` baut für den Pi Zero deutlich größer (Vertrag 1.3).
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let config = Config::builder()
            .tls_config(tls)
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            .max_redirects(MAX_REDIRECTS)
            // Ein Proxy aus der Umgebung löste die Namen selbst auf, an der
            // Prüfung in `way` vorbei.
            .proxy(None)
            .build();
        Http {
            agent: Agent::with_parts(config, connector, Guard(resolver)),
        }
    }

    pub fn get(&self, r: &Request<'_>) -> Result<Body, FetchError> {
        self.send(r).map_err(|(error, reason)| {
            log::warn!(
                "Abruf {} von {} fehlgeschlagen: {reason}",
                r.what,
                origin(r.url)
            );
            error
        })
    }

    /// Antwort als Strom, für große Listen aus dem eigenen Netz. Nie eine
    /// Weiterleitung. Mit `json` ein POST.
    pub(crate) fn stream(
        &self,
        r: &Request<'_>,
        json: Option<&[u8]>,
    ) -> Result<impl Read, (FetchError, String)> {
        way::begin(r.away);
        let auth = r.bearer.map(|t| format!("Bearer {t}")).unwrap_or_default();
        let response = match json {
            None => self
                .agent
                .get(r.url)
                .header("Authorization", &auth)
                .config()
                .timeout_global(Some(r.limits.total))
                .timeout_connect(Some(r.limits.connect))
                .max_redirects(0)
                .max_redirects_will_error(false)
                .build()
                .call(),
            Some(body) => self
                .agent
                .post(r.url)
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .config()
                .timeout_global(Some(r.limits.total))
                .timeout_connect(Some(r.limits.connect))
                .max_redirects(0)
                .max_redirects_will_error(false)
                .build()
                .send(body),
        }
        .map_err(|e| describe(&e))?;
        match response.status().as_u16() {
            200..=299 => Ok(response.into_body().into_reader().take(r.limit)),
            s @ (401 | 403) => Err((FetchError::Unauthorized, format!("Anmeldung abgelehnt (HTTP {s})"))),
            s => Err((FetchError::Http(s), format!("HTTP {s}"))),
        }
    }

    fn send(&self, r: &Request<'_>) -> Result<Body, (FetchError, String)> {
        way::begin(r.away);
        let mut request = self.agent.get(r.url);
        if let Some(token) = r.bearer {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let mut config = request
            .config()
            .timeout_resolve(Some(r.limits.resolve))
            .timeout_connect(Some(r.limits.connect))
            .timeout_recv_response(Some(r.limits.response))
            .timeout_global(Some(r.limits.total));
        if r.pinned {
            config = config.max_redirects(0).max_redirects_will_error(false);
        }
        let response = config.build().call().map_err(|e| describe(&e))?;

        let status = response.status().as_u16();
        match status {
            200..=299 => {}
            401 | 403 => {
                return Err((
                    FetchError::Unauthorized,
                    format!("Anmeldung abgelehnt (HTTP {status})"),
                ))
            }
            _ => return Err((FetchError::Http(status), format!("HTTP {status}"))),
        }

        let body = response.into_body();
        let announced = body.content_length();
        let too_large = || {
            (
                FetchError::TooLarge,
                format!("Antwort größer als {} MB", r.limit >> 20),
            )
        };
        if announced.is_some_and(|n| n > r.limit) {
            return Err(too_large());
        }
        // Die Grenze gilt für die entpackten Bytes.
        let mut bytes = Vec::with_capacity(announced.unwrap_or(0) as usize);
        body.into_reader()
            .take(r.limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| describe_io(&e))?;
        if bytes.len() as u64 > r.limit {
            return Err(too_large());
        }
        Ok(Body {
            bytes,
            length_known: announced.is_some(),
        })
    }
}

/// Fehlertexte von ureq werden nie ausgegeben, sie können die Adresse nennen.
fn describe(e: &ureq::Error) -> (FetchError, String) {
    use ureq::Error as E;
    use ureq::Timeout as T;
    let offline = |reason: &str| (FetchError::Offline, reason.to_string());
    let invalid = |reason: &str| (FetchError::Invalid, reason.to_string());
    match e {
        E::Timeout(T::Resolve) => offline("Zeitlimit bei der Namensauflösung"),
        E::Timeout(T::Connect) => offline("Zeitlimit beim Verbindungsaufbau"),
        E::Timeout(T::RecvResponse) => offline("Zeitlimit, der Server antwortet nicht"),
        E::Timeout(T::RecvBody) => offline("Zeitlimit beim Herunterladen"),
        E::Timeout(_) => offline("Zeitlimit für den ganzen Abruf"),
        E::HostNotFound => offline("Rechnername unbekannt"),
        E::ConnectionFailed => offline("keine Verbindung"),
        E::Io(e) => describe_io(e),
        E::Tls(_) | E::Rustls(_) | E::Pem(_) => {
            offline("sichere Verbindung (Zertifikat) abgelehnt")
        }
        E::TooManyRedirects | E::RedirectFailed => {
            invalid("zu viele oder ungültige Weiterleitungen")
        }
        E::Other(e) if e.is::<Refused>() => invalid(&e.to_string()),
        E::BadUri(_) | E::Http(_) => invalid("ungültige Adresse"),
        _ => offline("Übertragung abgebrochen"),
    }
}

fn describe_io(e: &io::Error) -> (FetchError, String) {
    if let Some(inner) = e.get_ref().and_then(|i| i.downcast_ref::<ureq::Error>()) {
        return describe(inner);
    }
    let reason = match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "Zeitlimit beim Herunterladen",
        // rustls meldet ein abgelehntes Zertifikat als InvalidData.
        io::ErrorKind::InvalidData => "Verbindung oder Zertifikat fehlerhaft",
        io::ErrorKind::ConnectionRefused => "Verbindung abgelehnt",
        _ => "Übertragung abgebrochen",
    };
    (FetchError::Offline, reason.to_string())
}

/// Prüft eine vom Menschen eingegebene Adresse: `webcal` wird zu `https`, sonst
/// sind nur `http` und `https` erlaubt.
pub(crate) fn user_url(raw: &str) -> Result<String, FetchError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(FetchError::NotConfigured);
    }
    let (scheme, rest) = raw.split_once("://").ok_or(FetchError::Invalid)?;
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "webcal" | "webcals" | "https" => "https",
        "http" => "http",
        _ => return Err(FetchError::Invalid),
    };
    let rest = rest.split('#').next().unwrap_or_default();
    if rest.is_empty() || rest.starts_with('/') {
        return Err(FetchError::Invalid);
    }
    let mut url = format!("{scheme}://");
    for b in rest.bytes() {
        // Leerzeichen und Umlaute, wie sie beim Abtippen entstehen.
        if b.is_ascii_graphic() {
            url.push(char::from(b));
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(url)
}

/// Ob die gespeicherte Adresse von unterwegs kam. Vor [`user_url`] fragen, das
/// den Zusatz abschneidet.
pub(crate) fn from_away(raw: &str) -> bool {
    raw.trim().ends_with(eink_core::VON_UNTERWEGS)
}

/// `https://rechner:port` ohne Anmeldedaten, Pfad und Parameter.
pub(crate) fn origin(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return "?".to_string();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{host}")
}
