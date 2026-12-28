//! Sitzungen zu Hause, Ratenbegrenzung, Passwort. Unterwegs gilt nichts davon,
//! dort führt [`crate::gaeste`] einen eigenen Topf.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use eink_core::{Store, StoreError};
use jiff::Timestamp;
use tokio::sync::Semaphore;

use crate::guard::Remote;
use crate::http::{blocking, ApiError, ApiResult};

const DAY_S: u64 = 24 * 3600;
/// So lange gilt eine Anmeldung, wenn niemand den Rahmen benutzt.
const SESSION_S: u64 = 180 * DAY_S;
const RENEW_S: u64 = 7 * DAY_S;
const FILE: &str = "sessions.json";
const MAX_SESSIONS: usize = 32;
const ATTEMPTS: u32 = 5;
const WINDOW: Duration = Duration::from_secs(60);
/// Für alle Adressen zusammen: ein Vorrat, der sich langsam wieder füllt. Wer
/// sich seit dem Start schon angemeldet hat, zählt nicht mit; alle anderen
/// warten höchstens Sekunden, niemand ist für Minuten ausgesperrt.
const SHARED: u32 = 20;
const REFILL: Duration = Duration::from_secs(3);
/// So lange wie der Code auf dem Display.
const PAID: Duration = Duration::from_secs(15 * 60);
/// So lange gilt der QR-Code nach der Einrichtung: höchstens 4 Minuten
/// Verbinden, 10 Minuten auf dem Display, etwas Luft.
const START: Duration = Duration::from_secs(16 * 60);
const MAX_KNOWN: usize = 64;
pub const COOKIE: &str = "eink_session";

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Eine Anmeldung. `id` ist die Prüfsumme des Schlüssels aus dem Cookie: Wer
/// die Datei liest, kann sich damit nicht anmelden.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Session {
    id: String,
    /// Sekunden seit 1970. Wanduhr, weil die Anmeldung Neustarts übersteht.
    expires: u64,
    /// Entstanden, als der Rahmen die Uhrzeit nicht kannte: `expires` sagt
    /// nichts. Gilt, bis die Uhr gestellt ist, und bekommt dann ihre Frist.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    undated: bool,
    /// Aus der ersten Fassung: über die alte Zentrale entstanden, gilt nirgends mehr.
    #[serde(default, skip_serializing)]
    away: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SessionFile {
    version: u32,
    /// Prüfsumme des Passwort-Hashes. Passt sie nicht mehr, wurde das Passwort
    /// geändert oder zurückgesetzt, und keine Anmeldung gilt mehr.
    password: String,
    sessions: Vec<Session>,
}

#[derive(Default)]
struct Attempts {
    by_address: HashMap<IpAddr, (Duration, u32)>,
    /// Bis hierhin ist der gemeinsame Vorrat verbraucht.
    busy_until: Duration,
    /// Adressen mit geglückter Anmeldung, jüngste zuletzt.
    known: Vec<IpAddr>,
}

/// Ein Anschluss hat bei IPv6 ein ganzes /64, jede Adresse daraus ist dieselbe.
/// Lokale Adressen (`fe80::`) teilen sich alle Geräte, sie zählen einzeln.
fn counted(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) if v6.segments()[0] & 0xffc0 != 0xfe80 => {
            let s = v6.segments();
            IpAddr::from([s[0], s[1], s[2], s[3], 0, 0, 0, 0])
        }
        ip => ip,
    }
}

pub struct Sessions {
    store: Store,
    /// Älteste zuerst.
    live: Mutex<Vec<Session>>,
    /// Zeiten hier sind `Clock::mono`.
    attempts: Mutex<Attempts>,
    /// bcrypt kostet auf dem Pi spürbar Rechenzeit: nie zwei zugleich.
    hashing: Arc<Semaphore>,
    /// Prüfsumme des Codes, den das Gerät schon angenommen hat, solange das
    /// neue Passwort noch nicht gespeichert ist, und bis wann er so gilt.
    paid: Mutex<Option<(String, Duration)>>,
    /// Prüfsumme des Geheimnisses aus dem QR-Code nach der Einrichtung und bis
    /// wann es gilt. Nur im Speicher, gilt genau einmal.
    start: Mutex<Option<(String, Duration)>>,
}

impl Sessions {
    pub fn new(store: Store) -> Self {
        let live = std::fs::read(store.dir().join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<SessionFile>(&b).ok())
            .filter(|f| f.version == 1 && store.auth_hash().is_some_and(|h| f.password == digest(&h)))
            .map(|f| f.sessions.into_iter().filter(|s| !s.away).collect())
            .unwrap_or_default();
        Sessions {
            store,
            live: Mutex::new(live),
            attempts: Mutex::default(),
            hashing: Arc::new(Semaphore::new(1)),
            paid: Mutex::default(),
            start: Mutex::default(),
        }
    }

    /// Misslingt das Schreiben, gilt die Anmeldung bis zum nächsten Neustart.
    fn save(&self, live: &[Session]) {
        let file = SessionFile {
            version: 1,
            password: self.store.auth_hash().map(|h| digest(&h)).unwrap_or_default(),
            sessions: live.to_vec(),
        };
        if let Err(e) = write_secret(&self.store.dir().join(FILE), &file) {
            log::warn!("Anmeldungen nicht gespeichert: {e}");
        }
    }

    pub fn create(&self, now: Timestamp, synced: bool) -> io::Result<String> {
        let token = new_token()?;
        let now = seconds(now);
        let mut live = lock(&self.live);
        live.retain(|s| s.undated || s.expires > now);
        let extra = (live.len() + 1).saturating_sub(MAX_SESSIONS);
        live.drain(..extra);
        live.push(Session { id: digest(&token), expires: now + SESSION_S, undated: !synced, away: false });
        self.save(&live);
        Ok(token)
    }

    /// Verlängert die Anmeldung bei Gebrauch, schreibt aber höchstens einmal je
    /// Woche. Nur mit bekannter Uhrzeit: Nach einem Stromausfall geht sie erst
    /// falsch, und ein Sprung soll niemanden abmelden oder für immer anmelden.
    pub fn check(&self, headers: &HeaderMap, now: Timestamp, synced: bool) -> bool {
        let now = seconds(now);
        let mut live = lock(&self.live);
        for token in tokens(headers) {
            let id = digest(token);
            let Some(s) = live.iter_mut().find(|s| s.id == id) else { continue };
            if !s.undated && s.expires <= now {
                continue;
            }
            let due = now + SESSION_S >= s.expires + RENEW_S;
            // Zu weit in der Zukunft: angelegt, als die Uhr falsch vorging.
            let ahead = s.expires > now + SESSION_S + RENEW_S;
            if synced && (due || ahead || s.undated) {
                s.expires = now + SESSION_S;
                s.undated = false;
                self.save(&live);
            }
            return true;
        }
        false
    }

    pub fn end(&self, headers: &HeaderMap) {
        let gone: Vec<String> = tokens(headers).map(digest).collect();
        let mut live = lock(&self.live);
        live.retain(|s| !gone.contains(&s.id));
        self.save(&live);
    }

    pub fn end_all(&self) {
        let mut live = lock(&self.live);
        live.clear();
        self.save(&live);
        *lock(&self.paid) = None;
        *lock(&self.start) = None;
    }

    /// Neues Geheimnis für die erste Anmeldung; das vorige gilt nicht mehr.
    pub fn new_start(&self, now: Duration) -> io::Result<String> {
        let start = new_token()?;
        *lock(&self.start) = Some((digest(&start), now + START));
        Ok(start)
    }

    /// Die Einrichtung hat eins ausgegeben, und noch niemand hat es benutzt.
    pub fn start_open(&self, now: Duration) -> bool {
        lock(&self.start).as_ref().is_some_and(|(_, until)| now < *until)
    }

    /// Löst das Geheimnis ein. Ein falsches verbraucht es nicht.
    pub fn take_start(&self, start: &str, now: Duration) -> bool {
        let mut slot = lock(&self.start);
        let right = slot.as_ref().is_some_and(|(id, until)| now < *until && *id == digest(start));
        if right {
            *slot = None;
        }
        right
    }

    pub fn pay_code(&self, code: &str, now: Duration) {
        *lock(&self.paid) = Some((digest(code), now + PAID));
    }

    pub fn code_paid(&self, code: &str, now: Duration) -> bool {
        lock(&self.paid).as_ref().is_some_and(|(id, until)| now < *until && *id == digest(code))
    }

    pub fn end_others(&self, headers: &HeaderMap) {
        *lock(&self.start) = None;
        let keep: Vec<String> = tokens(headers).map(digest).collect();
        let mut live = lock(&self.live);
        live.retain(|s| keep.contains(&s.id));
        self.save(&live);
    }

    /// Zählt einen Versuch; 429 ab dem sechsten innerhalb einer Minute.
    pub fn attempt(&self, from: Remote, now: Duration) -> Result<(), u64> {
        let whole = |left: Duration| left.as_secs() + u64::from(left.subsec_nanos() > 0);
        let ip = counted(from.ip);
        let mut a = lock(&self.attempts);
        a.by_address.retain(|_, (start, _)| now.saturating_sub(*start) < WINDOW);
        if let Some((start, n)) = a.by_address.get(&ip) {
            if *n >= ATTEMPTS {
                return Err(whole((*start + WINDOW).saturating_sub(now)));
            }
        }
        if !a.known.contains(&ip) {
            let next = a.busy_until.max(now) + REFILL;
            let ahead = next - now;
            if ahead > REFILL * SHARED {
                return Err(whole(ahead - REFILL * SHARED));
            }
            a.busy_until = next;
        }
        a.by_address.entry(ip).or_insert((now, 0)).1 += 1;
        Ok(())
    }

    /// Nach einer geglückten Anmeldung: Diese Adresse gehört zum Haushalt.
    pub fn forgive(&self, from: Remote) {
        let ip = counted(from.ip);
        let mut a = lock(&self.attempts);
        a.by_address.remove(&ip);
        a.known.retain(|k| *k != ip);
        if a.known.len() >= MAX_KNOWN {
            a.known.remove(0);
        }
        a.known.push(ip);
    }

    pub async fn verify(&self, password: String, hash: String) -> ApiResult<bool> {
        let _turn = self.hashing.clone().acquire_owned().await.map_err(ApiError::internal)?;
        blocking(move || bcrypt::verify(password, &hash).unwrap_or(false)).await
    }

    pub async fn hash(&self, password: String, cost: u32) -> ApiResult<String> {
        let _turn = self.hashing.clone().acquire_owned().await.map_err(ApiError::internal)?;
        blocking(move || bcrypt::hash(password, cost))
            .await?
            .map_err(ApiError::internal)
    }
}

pub fn too_many(wait_s: u64) -> Response {
    let mut response = axum::response::IntoResponse::into_response(ApiError::old(
        StatusCode::TOO_MANY_REQUESTS,
        "too many attempts, retry later",
    ));
    response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(wait_s));
    response
}

/// bcrypt wertet nur 72 Bytes aus; Längeres würde still abgeschnitten.
pub fn check_new_password(password: &str) -> ApiResult<()> {
    if password.is_empty() {
        return Err(ApiError::old(StatusCode::BAD_REQUEST, "password must not be empty"));
    }
    if password.len() > 72 {
        return Err(ApiError::old(StatusCode::BAD_REQUEST, "password too long (max 72 bytes)"));
    }
    Ok(())
}

/// Erstes Passwort aus `EINK_ADMIN_PASSWORD`; ein vorhandenes gewinnt.
pub fn bootstrap_password(store: &Store, password: &str, cost: u32) {
    if password.is_empty() || store.auth_hash().is_some() {
        return;
    }
    let result = bcrypt::hash(password, cost)
        .map_err(|e| e.to_string())
        .and_then(|h| match store.set_auth_hash(&h, true) {
            Ok(()) | Err(StoreError::Conflict) => Ok(()),
            Err(e) => Err(e.to_string()),
        });
    if let Err(e) = result {
        log::error!("Passwort aus EINK_ADMIN_PASSWORD nicht übernommen: {e}");
    }
}

pub fn cookie(value: &str, max_age: u64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}={value}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// Browser erlauben höchstens 400 Tage. Wann Schluss ist, entscheidet der Server.
pub const COOKIE_AGE: u64 = 400 * DAY_S;

pub(crate) fn seconds(t: Timestamp) -> u64 {
    u64::try_from(t.as_second()).unwrap_or(0)
}

pub(crate) fn digest(text: &str) -> String {
    let sum = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    sum.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn write_secret<T: serde::Serialize>(path: &Path, file: &T) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let mut f = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(&serde_json::to_vec(file)?)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

fn tokens(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .filter(|(name, value)| *name == COOKIE && !value.is_empty())
        .map(|(_, value)| value)
}

/// 256 Bit Zufall als Text.
pub(crate) fn new_token() -> io::Result<String> {
    let mut raw = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut raw)?;
    Ok(base64url(&raw))
}

fn base64url(data: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..=c.len() {
            out.push(ABC[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

pub fn base64(data: &[u8]) -> String {
    let mut out = base64url(data).replace('-', "+").replace('_', "/");
    while !out.len().is_multiple_of(4) {
        out.push('=');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_home(ip: IpAddr) -> Remote {
        Remote { ip, away: false }
    }

    fn sessions(name: &str) -> (Sessions, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("eink-auth-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        (Sessions::new(Store::open(&dir).unwrap()), dir)
    }

    #[test]
    fn many_addresses_share_one_budget_and_the_owner_gets_in() {
        let (s, dir) = sessions("viele");
        let at = Duration::from_secs;
        let owner = IpAddr::from([192, 168, 7, 9]);
        s.attempt(at_home(owner), at(0)).unwrap();
        s.forgive(at_home(owner));
        let stranger = |n: u32| IpAddr::from([10, 1, (n >> 8) as u8, n as u8]);
        let tried = (0..1000).filter(|&n| s.attempt(at_home(stranger(n)), at(1)).is_ok()).count();
        assert_eq!(tried, 19, "einer der zwanzig ging an den Besitzer");
        // Der Besitzer merkt davon nichts, ein neues Gerät wartet Sekunden.
        assert!(s.attempt(at_home(owner), at(1)).is_ok());
        let new = IpAddr::from([192, 168, 7, 10]);
        assert!(s.attempt(at_home(new), at(1)).unwrap_err() <= 3);
        assert!(s.attempt(at_home(new), at(4)).is_ok());
        let hour = (0..3600).filter(|&n| s.attempt(at_home(stranger(n)), at(100 + u64::from(n))).is_ok()).count();
        assert!(hour <= 1220, "{hour}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_ipv6_network_counts_as_one() {
        let (s, dir) = sessions("v6");
        let from = |n: u16| IpAddr::from([0x2001, 0xdb8, 1, 2, 9, 9, 9, n]);
        assert_eq!((0..20).filter(|&n| s.attempt(at_home(from(n)), Duration::ZERO).is_ok()).count(), 5);
        let local = |n: u16| IpAddr::from([0xfe80, 0, 0, 0, 0, 0, 0, n]);
        assert_eq!((0..6).filter(|&n| s.attempt(at_home(local(n)), Duration::ZERO).is_ok()).count(), 6);
        let _ = std::fs::remove_dir_all(dir);
    }
}
