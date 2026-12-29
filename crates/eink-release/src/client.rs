//! Update client rules without any IO: envelope check, numbers, stagger, selection,
//! interim steps, interfaces, release notes filter, streaming package check.
//!
//! This file is self-contained and may be copied into other repositories
//! (MIT OR Apache-2.0). Dependencies: serde, serde_json, ed25519-compact.
//! SHA-256 is handed in by the caller. Test data: testdata/vectors.json.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};

pub const RELEASE_PREFIX: &[u8] = b"mysvc/release/1\n";
/// Statement of a root key that server keys may sign releases of one app.
pub const DELEGATION_PREFIX: &[u8] = b"mysvc/delegation/1\n";
pub const MAX_MANIFEST: usize = 16 * 1024;
pub const MAX_DELEGATION: usize = 8 * 1024;
pub const MAX_SERVER_KEYS: usize = 4;
/// In a delegation: every app that knows the root key, or every component.
pub const ANY: &str = "*";
/// How far the clocks of device and release computer may differ, in seconds.
pub const DELEGATION_TOLERANCE: u64 = 86_400;
pub const MAX_RESPONSE: usize = 128 * 1024;
/// Staged, full, and the newest full security release below the full one.
pub const MAX_OFFERS: usize = 3;
pub const MAX_LOCATIONS: usize = 8;
pub const MAX_NOTES_CHARS: usize = 4000;
pub const MAX_STEPS: usize = 10;
pub const CHANNELS: [&str; 3] = ["internal", "beta", "stable"];
pub const KINDS: [&str; 3] = ["feature", "fix", "security"];
pub const PACKAGE_KINDS: [&str; 2] = ["update", "install"];
pub const TARGETS: [(&str, &str); 6] = [
    ("wordpress", "all"),
    ("linux", "armv6"),
    ("linux", "aarch64"),
    ("linux", "x86_64"),
    ("macos", "universal"),
    ("windows", "x86_64"),
];

/// Public keys of RFC 8032 section 7.1. Their secret halves are public knowledge.
pub const WELL_KNOWN_KEYS: [&str; 5] = [
    "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
    "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
    "278117fc144c72340f67d0f2316e8386ceffbf2b2428c9c51fef7c597f1d426e",
    "ec172b93ad5e563bf4932c70e1245034c35467ef2efd4d64ebf819683467e2bf",
];

pub type Sha256Fn = fn(&[u8]) -> [u8; 32];

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Lower case hex only.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let t = text.as_bytes();
    if t.len() != N * 2 {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = digit(t[2 * i])? * 16 + digit(t[2 * i + 1])?;
    }
    Some(out)
}

/// First 8 bytes of SHA-256 over the 32 key bytes, as 16 hex digits. A hint, not trust.
pub fn key_id(public: &[u8; 32], sha256: Sha256Fn) -> String {
    hex(&sha256(public)[..8])
}

pub fn is_well_known_key(public: &[u8; 32]) -> bool {
    let h = hex(public);
    WELL_KNOWN_KEYS.contains(&h.as_str())
}

/// Why something was not accepted. `code()` is the shared name in vectors.json.
/// The order of the variants is the order of the checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    Envelope,
    UnknownKey,
    TestKey,
    Signature,
    /// The delegation is damaged, was withdrawn or replaced, or no longer names this key.
    Delegation,
    Manifest,
    Schema,
    Critical,
    /// The delegation does not cover this app, component, channel or kind.
    DelegationScope,
    App,
    Component,
    Platform,
    Arch,
    PackageKind,
    Channel,
    NumberMismatch,
    NotNewer,
    Blocked,
    OsMin,
    RuntimeMin,
    /// The newest known delegation has run out or has not begun. Never final: a newer
    /// delegation or a corrected clock ends it. Do not block the version.
    DelegationTime,
    /// The clock is not reliable and this release needs one. Try again later, remember nothing.
    Clock,
    Staged,
    /// Needs a license this installation does not have, or one that covers newer releases.
    License,
    Step,
}

impl Reject {
    pub fn code(self) -> &'static str {
        match self {
            Self::Envelope => "envelope",
            Self::UnknownKey => "unknown_key",
            Self::TestKey => "test_key",
            Self::Signature => "signature",
            Self::Delegation => "delegation",
            Self::Manifest => "manifest",
            Self::Schema => "schema",
            Self::Critical => "critical",
            Self::DelegationScope => "delegation_scope",
            Self::App => "app",
            Self::Component => "component",
            Self::Platform => "platform",
            Self::Arch => "arch",
            Self::PackageKind => "package_kind",
            Self::Channel => "channel",
            Self::NumberMismatch => "number_mismatch",
            Self::NotNewer => "not_newer",
            Self::Blocked => "blocked",
            Self::OsMin => "os_min",
            Self::RuntimeMin => "runtime_min",
            Self::DelegationTime => "delegation_time",
            Self::Clock => "clock",
            Self::Staged => "staged",
            Self::License => "license",
            Self::Step => "step",
        }
    }

    /// True if the source is faulty (treat like an outage), false if it simply has nothing for us.
    pub fn is_fault(self) -> bool {
        (self as u8) <= (Self::DelegationScope as u8) || self == Self::DelegationTime
    }
}

/// Checks `signature` over `prefix` + the raw bytes of `text`. Read `text` only after `Ok`.
#[allow(clippy::too_many_arguments)]
pub fn verify_signed(
    prefix: &[u8],
    text: &str,
    max_len: usize,
    id: &str,
    signature: &str,
    keys: &[[u8; 32]],
    allow_test_keys: bool,
    sha256: Sha256Fn,
) -> Result<(), Reject> {
    if text.len() > max_len {
        return Err(Reject::Envelope);
    }
    let key = keys
        .iter()
        .find(|k| key_id(k, sha256) == id)
        .ok_or(Reject::UnknownKey)?;
    if !allow_test_keys && is_well_known_key(key) {
        return Err(Reject::TestKey);
    }
    let sig = unhex::<64>(signature).ok_or(Reject::Signature)?;
    let mut message = Vec::with_capacity(prefix.len() + text.len());
    message.extend_from_slice(prefix);
    message.extend_from_slice(text.as_bytes());
    ed25519_compact::PublicKey::new(*key)
        .verify(&message, &ed25519_compact::Signature::new(sig))
        .map_err(|_| Reject::Signature)
}

/// `x.y.z`, `x.y.z-(dev|alpha|beta|rc)[.]N` or the build form `YYYYMMDD.HHMM`.
pub fn number_of(version: &str) -> Option<u64> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if version.len() > 32 {
        return None;
    }
    if let Some((day, time)) = version.split_once('.')
        && day.len() == 8
        && time.len() == 4
        && digits(day)
        && digits(time)
        && !day.starts_with('0')
    {
        return format!("{day}{time}").parse().ok();
    }
    let part = |s: &str, max: u64| -> Option<u64> {
        if !digits(s) || (s.len() > 1 && s.starts_with('0')) {
            return None;
        }
        s.parse().ok().filter(|v| *v <= max)
    };
    let (core, pre) = match version.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (version, None),
    };
    let mut it = core.split('.');
    let x = part(it.next()?, 9999)?;
    let y = part(it.next()?, 999)?;
    let z = part(it.next()?, 999)?;
    if it.next().is_some() {
        return None;
    }
    let stage = match pre {
        None => 9999,
        Some(p) => {
            let (base, rest) = [("dev", 0), ("alpha", 2000), ("beta", 4000), ("rc", 6000)]
                .iter()
                .find_map(|(n, b)| p.strip_prefix(n).map(|r| (*b, r)))?;
            let n = match rest.strip_prefix('.') {
                Some(r) => part(r, 1999)?,
                None if rest.is_empty() => 0,
                None => part(rest, 1999)?,
            };
            base + n
        }
    };
    Some(((x * 1000 + y) * 1000 + z) * 10000 + stage)
}

/// Stagger lot 0..=99. The secret is generated locally and never sent.
pub fn lot(secret: &str, number: u64, sha256: Sha256Fn) -> u8 {
    let h = sha256(format!("{secret}:{number}").as_bytes());
    (u16::from_be_bytes([h[0], h[1]]) % 100) as u8
}

/// Release notes are unsigned text. `None` means: show only a generic "new version" text.
pub fn filter_notes(input: &str) -> Option<String> {
    if input.chars().take(MAX_NOTES_CHARS + 1).count() > MAX_NOTES_CHARS {
        return None;
    }
    let clean: String = input
        .chars()
        .filter(|&c| {
            c == '\n'
                || !(c.is_control()
                    || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                        | '\u{2060}'..='\u{2069}' | '\u{feff}'))
        })
        .collect();
    let lower = clean.to_ascii_lowercase();
    if lower.contains("://") || lower.contains("www.") || lower.contains('@') {
        return None;
    }
    let mut run = 0;
    for c in clean.chars() {
        match c {
            '0'..='9' => run += 1,
            ' ' | '/' | '-' => {}
            _ => run = 0,
        }
        if run > 6 {
            return None;
        }
    }
    Some(clean)
}

pub fn is_slug(s: &str) -> bool {
    (2..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn is_file_name(s: &str) -> bool {
    (1..=100).contains(&s.len())
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Name of a plain text that belongs to a version.
pub fn is_text_name(s: &str) -> bool {
    is_file_name(s) && !s.starts_with('.') && s.len() > 4 && s.ends_with(".txt")
}

/// https only; `allow_http` is meant for tests.
pub fn is_allowed_url(url: &str, allow_http: bool) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://").filter(|_| allow_http));
    let Some(rest) = rest else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= 2000
        && !host.is_empty()
        && !host.starts_with(':')
        && !host.contains(['@', '\\'])
        && url.bytes().all(|b| b.is_ascii_graphic())
}

/// Named interfaces: name -> [from, to].
pub type Interfaces = BTreeMap<String, [u32; 2]>;

/// First interface name whose ranges do not overlap. Unknown peers are no conflict.
pub fn interface_conflict(
    provides: &Interfaces,
    requires: &Interfaces,
    peer_provides: &Interfaces,
    peer_requires: &Interfaces,
) -> Option<String> {
    let clash = |mine: &Interfaces, theirs: &Interfaces| {
        mine.iter()
            .find(|(n, a)| {
                theirs
                    .get(*n)
                    .is_some_and(|b| a[0].max(b[0]) > a[1].min(b[1]))
            })
            .map(|(n, _)| n.clone())
    };
    clash(requires, peer_provides).or_else(|| clash(provides, peer_requires))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u64,
    pub app: String,
    pub component: String,
    pub platform: String,
    pub arch: String,
    pub package_kind: String,
    pub version: String,
    pub number: u64,
    pub min_number: u64,
    pub channels: Vec<String>,
    pub kind: String,
    pub created: String,
    pub file_name: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_min: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_min: Option<String>,
    #[serde(default)]
    pub provides: Interfaces,
    #[serde(default)]
    pub requires: Interfaces,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub critical: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_sha256: Option<String>,
}

/// Unix seconds of `created` (`2026-12-28T10:00:00Z`).
pub fn created_unix(created: &str) -> Option<u64> {
    let b = created.as_bytes();
    let shape = b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    let part = |from: usize, to: usize| created.get(from..to)?.parse::<u64>().ok();
    let (y, m, d) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let (h, min, s) = (part(11, 13)?, part(14, 16)?, part(17, 19)?);
    if y < 1970 || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 59
    {
        return None;
    }
    // Days since 1970, years starting in March so that the leap day comes last.
    let y = if m <= 2 { y - 1 } else { y };
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = (y * 365 + y / 4 - y / 100 + y / 400 + doy).checked_sub(719_468)?;
    Some(days * 86_400 + h * 3600 + min * 60 + s)
}

impl Manifest {
    /// Field shapes. Does not check platform/arch against `TARGETS` and not the number rule.
    pub fn well_formed(&self) -> bool {
        is_slug(&self.app)
            && is_slug(&self.component)
            && PACKAGE_KINDS.contains(&self.package_kind.as_str())
            && KINDS.contains(&self.kind.as_str())
            && !self.channels.is_empty()
            && self.channels.len() <= CHANNELS.len()
            && self.channels.iter().all(|c| CHANNELS.contains(&c.as_str()))
            && is_file_name(&self.file_name)
            && self.size > 0
            && self.size < (1 << 53)
            && unhex::<32>(&self.sha256).is_some()
            && self
                .notes_sha256
                .as_ref()
                .is_none_or(|h| unhex::<32>(h).is_some())
            && self.min_number < self.number
            && self
                .provides
                .values()
                .chain(self.requires.values())
                .all(|r| r[0] <= r[1])
    }
}

/// What a client checks of a delegation. The signed text also names who may approve releases on
/// the server; that is no business of the client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delegation {
    pub schema: u64,
    /// One app, or `ANY`.
    pub app: String,
    /// Rises with every delegation of a root, whatever app it names. The highest one replaces
    /// all others, so one for a single app also takes that app out of an older one for all.
    pub number: u64,
    /// Unix seconds. The root vouches that it is at least this late.
    pub created: u64,
    pub not_before: u64,
    pub not_after: u64,
    /// Public keys that may sign releases. Empty: everything withdrawn.
    pub server_keys: Vec<String>,
    /// Names, or `ANY`.
    pub components: Vec<String>,
    pub channels: Vec<String>,
    pub kinds: Vec<String>,
    /// Rules a client must know. Not empty: this client is too old for the delegation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub critical: Vec<String>,
}

impl Delegation {
    pub fn well_formed(&self) -> bool {
        const MAX: u64 = 1 << 53;
        (self.app == ANY || is_slug(&self.app))
            && self.number > 0
            && self.number < MAX
            && self.created < MAX
            && self.not_after < MAX
            && self.not_before <= self.not_after
            && self.server_keys.len() <= MAX_SERVER_KEYS
            && self.server_keys.iter().all(|k| unhex::<32>(k).is_some())
    }

    pub fn is_for(&self, app: &str) -> bool {
        self.app == ANY || self.app == app
    }

    pub fn covers(&self, m: &Manifest) -> bool {
        self.critical.is_empty()
            && self.is_for(&m.app)
            && self
                .components
                .iter()
                .any(|c| c == ANY || *c == m.component)
            && m.channels.iter().all(|c| self.channels.contains(c))
            && self.kinds.contains(&m.kind)
    }

    /// Only the present counts. `created` of a manifest is written by whoever holds the server
    /// key, so it proves nothing, and interim steps may be older than the delegation.
    pub fn in_period(&self, now: u64) -> bool {
        // A clock that is late or was turned back does not revive an old delegation.
        let now = now.max(self.created);
        now >= self.not_before.saturating_sub(DELEGATION_TOLERANCE)
            && now <= self.not_after.saturating_add(DELEGATION_TOLERANCE)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedDelegation {
    pub delegation: String,
    pub key_id: String,
    pub signature: String,
}

/// Checks a delegation against the root keys. `Ok` says nothing about period and coverage.
pub fn open_delegation(
    signed: &SignedDelegation,
    app: &str,
    roots: &[[u8; 32]],
    allow_test_keys: bool,
    sha256: Sha256Fn,
) -> Result<Delegation, Reject> {
    verify_signed(
        DELEGATION_PREFIX,
        &signed.delegation,
        MAX_DELEGATION,
        &signed.key_id,
        &signed.signature,
        roots,
        allow_test_keys,
        sha256,
    )?;
    let d: Delegation = serde_json::from_str(&signed.delegation).map_err(|_| Reject::Delegation)?;
    if d.schema != 1 || !d.well_formed() {
        return Err(Reject::Delegation);
    }
    if !d.is_for(app) {
        return Err(Reject::DelegationScope);
    }
    Ok(d)
}

/// One entry of an update response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub manifest: String,
    pub key_id: String,
    pub signature: String,
    #[serde(default = "hundred")]
    pub percent: u8,
    /// Unix seconds. From then on the stagger no longer applies.
    #[serde(default)]
    pub required_from: Option<u64>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub locations: Vec<String>,
    /// The server hands this package out only with a license (`PATH_LICENSE_PACKAGE`). A hint,
    /// not signed: without it the download answers `license_required`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub licensed: bool,
    /// Set by `parse_response` from the response, if the offer does not bring its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<SignedDelegation>,
}

fn hundred() -> u8 {
    100
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateResponse {
    pub schema: u64,
    pub offers: Vec<Offer>,
    /// The newest delegation of the app, also without offers: this is how a withdrawal arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<SignedDelegation>,
}

pub fn parse_response(body: &[u8]) -> Result<Vec<Offer>, Reject> {
    if body.len() > MAX_RESPONSE {
        return Err(Reject::Envelope);
    }
    let r: UpdateResponse = serde_json::from_slice(body).map_err(|_| Reject::Envelope)?;
    if r.schema != 1
        || r.offers.len() > MAX_OFFERS
        || r.offers.iter().any(|o| o.locations.len() > MAX_LOCATIONS)
    {
        return Err(Reject::Envelope);
    }
    let common = r.delegation;
    Ok(r.offers
        .into_iter()
        .map(|mut o| {
            o.delegation = o.delegation.or_else(|| common.clone());
            o
        })
        .collect())
}

/// What this installation is.
#[derive(Debug, Clone)]
pub struct Client {
    pub app: String,
    pub component: String,
    pub platform: String,
    pub arch: String,
    pub channel: String,
    /// `number_of(installed version)`
    pub own_number: u64,
    /// Public root keys built into the program, any number: [active, reserve, ...].
    pub keys: Vec<[u8; 32]>,
    /// The newest delegation seen so far, the only thing to keep between runs (see `learn`). It
    /// holds the highest number and the latest time vouched for by a root; the clock of the
    /// device is never kept. `None` (first run, lost file): updates go on, protection starts anew.
    pub delegation: Option<SignedDelegation>,
    /// The time may be wrong (no clock battery, not synchronised yet). Releases signed by a
    /// server key then give `Reject::Clock`; those signed by a root key are not affected.
    pub clock_unreliable: bool,
    /// Only for tests: accept the RFC 8032 example keys.
    pub allow_test_keys: bool,
    /// Local random secret for the stagger lot.
    pub secret: String,
    pub os_version: Option<String>,
    pub runtime_version: Option<String>,
    /// Numbers that were rolled back locally and must not come again.
    pub blocked: Vec<u64>,
    /// Show notes only if their hash is signed.
    pub require_signed_notes: bool,
    /// Licensed component without a usable license: only security releases are
    /// offered. Step files are not affected, they only lead to such a release.
    pub security_only: bool,
    /// Every feature and fix release of this part needs a license. Offers with the hint
    /// `licensed` do in any case.
    pub licensed: bool,
    /// `License::updates_until` of a usable license: releases created later that need a license
    /// are not offered. Security releases, free offers and step files are never affected.
    pub updates_until: Option<u64>,
    pub sha256: Sha256Fn,
}

/// An offer that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub manifest: Manifest,
    pub offer: Offer,
    /// Filtered notes; `None` means generic text.
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Install(Box<Checked>),
    /// The interim step with this number is needed first.
    Step(u64),
    /// Nothing to do; the reason of the first rejected offer, if any.
    Nothing(Option<Reject>),
}

fn dotted(v: &str) -> Option<[u64; 4]> {
    let mut out = [0u64; 4];
    for (i, p) in v.split('.').enumerate() {
        *out.get_mut(i)? = p.parse().ok()?;
    }
    Some(out)
}

/// False if `own` is known and lower than `min`, or `min` is unreadable.
fn meets(own: Option<&str>, min: Option<&str>) -> bool {
    match (own, min) {
        (_, None) | (None, _) => true,
        (Some(o), Some(m)) => match (dotted(o.split('-').next().unwrap_or("")), dotted(m)) {
            (Some(o), Some(m)) => o >= m,
            _ => false,
        },
    }
}

impl Client {
    fn open(&self, signed: &SignedDelegation) -> Result<Delegation, Reject> {
        open_delegation(
            signed,
            &self.app,
            &self.keys,
            self.allow_test_keys,
            self.sha256,
        )
    }

    /// Keeps `signed` if it is genuine and newer than what is known.
    fn take(&mut self, signed: &SignedDelegation) -> bool {
        let known = self.delegation.as_ref().and_then(|d| self.open(d).ok());
        let newer = self
            .open(signed)
            .is_ok_and(|d| known.is_none_or(|k| d.number > k.number));
        if newer {
            self.delegation = Some(signed.clone());
        }
        newer
    }

    /// Call with the body of every answer, also of mirrors and step files, before choosing.
    /// True: `delegation` changed, store it now. Without this a withdrawn key comes back with an
    /// old answer. Learns nothing while the clock is not reliable.
    pub fn learn(&mut self, body: &[u8]) -> bool {
        if self.clock_unreliable || body.len() > MAX_RESPONSE {
            return false;
        }
        let Ok(r) = serde_json::from_slice::<UpdateResponse>(body) else {
            return false;
        };
        let offers = r.offers.iter().take(MAX_OFFERS);
        let mut changed = false;
        for d in offers
            .filter_map(|o| o.delegation.as_ref())
            .chain(&r.delegation)
        {
            changed |= self.take(d);
        }
        changed
    }

    /// The same client with the newest delegation out of `offers`.
    fn informed(&self, offers: &[Offer]) -> Client {
        let mut c = self.clone();
        for d in offers.iter().filter_map(|o| o.delegation.as_ref()) {
            if c.delegation.as_ref() != Some(d) {
                c.take(d);
            }
        }
        c
    }

    /// Signature by a root key, or by a server key that the newest delegation names.
    /// Returns that delegation; coverage and period are still to be checked.
    fn signed_by(&self, offer: &Offer) -> Result<Option<Delegation>, Reject> {
        let verify = |keys: &[[u8; 32]]| {
            verify_signed(
                RELEASE_PREFIX,
                &offer.manifest,
                MAX_MANIFEST,
                &offer.key_id,
                &offer.signature,
                keys,
                self.allow_test_keys,
                self.sha256,
            )
        };
        match verify(&self.keys) {
            Err(Reject::UnknownKey) => {}
            other => return other.map(|()| None),
        }
        let brought = offer.delegation.as_ref().map(|d| self.open(d));
        let known = self.delegation.as_ref().and_then(|d| self.open(d).ok());
        let newest = match (known, &brought) {
            (Some(k), Some(Ok(b))) if b.number > k.number => Some(b.clone()),
            (None, Some(Ok(b))) => Some(b.clone()),
            (k, _) => k,
        };
        if let Some(d) = newest {
            let keys: Vec<[u8; 32]> = d.server_keys.iter().filter_map(|k| unhex(k)).collect();
            match verify(&keys) {
                Err(Reject::UnknownKey) => {}
                other => return other.map(|()| Some(d)),
            }
        }
        // A delegation of an unknown root is no fault: an interim step may bring that root.
        Err(match brought {
            None | Some(Err(Reject::UnknownKey)) => Reject::UnknownKey,
            Some(Err(Reject::TestKey)) => Reject::TestKey,
            Some(Err(Reject::DelegationScope)) => Reject::DelegationScope,
            Some(_) => Reject::Delegation,
        })
    }

    /// Checks one offer. `step` is set when the offer comes from a step file.
    pub fn check(&self, offer: &Offer, now: u64, step: Option<u64>) -> Result<Checked, Reject> {
        let delegated = self.signed_by(offer)?;
        let m: Manifest = serde_json::from_str(&offer.manifest).map_err(|_| Reject::Manifest)?;
        if m.schema != 1 {
            return Err(Reject::Schema);
        }
        if !m.critical.is_empty() {
            return Err(Reject::Critical);
        }
        if !m.well_formed() {
            return Err(Reject::Manifest);
        }
        if delegated.as_ref().is_some_and(|d| !d.covers(&m)) {
            return Err(Reject::DelegationScope);
        }
        let same = |a: &str, b: &str, r| if a == b { Ok(()) } else { Err(r) };
        same(&m.app, &self.app, Reject::App)?;
        same(&m.component, &self.component, Reject::Component)?;
        same(&m.platform, &self.platform, Reject::Platform)?;
        same(&m.arch, &self.arch, Reject::Arch)?;
        same(&m.package_kind, "update", Reject::PackageKind)?;
        if !m.channels.contains(&self.channel) {
            return Err(Reject::Channel);
        }
        if number_of(&m.version) != Some(m.number) || step.is_some_and(|n| n != m.number) {
            return Err(Reject::NumberMismatch);
        }
        if m.number <= self.own_number {
            return Err(Reject::NotNewer);
        }
        if self.blocked.contains(&m.number) {
            return Err(Reject::Blocked);
        }
        if !meets(self.os_version.as_deref(), m.os_min.as_deref()) {
            return Err(Reject::OsMin);
        }
        if !meets(self.runtime_version.as_deref(), m.runtime_min.as_deref()) {
            return Err(Reject::RuntimeMin);
        }
        if let Some(d) = delegated {
            if self.clock_unreliable {
                return Err(Reject::Clock);
            }
            if !d.in_period(now) {
                return Err(Reject::DelegationTime);
            }
        }
        let due = offer.required_from.is_some_and(|t| now >= t);
        if step.is_none()
            && !due
            && offer.percent < 100
            && lot(&self.secret, m.number, self.sha256) >= offer.percent
        {
            return Err(Reject::Staged);
        }
        // Last, so that `License` means: nothing else stands in the way.
        if step.is_none() && self.security_only && m.kind != "security" {
            return Err(Reject::License);
        }
        if step.is_none()
            && (offer.licensed || self.licensed)
            && m.kind != "security"
            && let Some(until) = self.updates_until
            // An unreadable time cannot prove that the license covers it.
            && created_unix(&m.created).is_none_or(|t| t > until)
        {
            return Err(Reject::License);
        }
        let notes_ok = match &m.notes_sha256 {
            Some(h) => *h == hex(&(self.sha256)(offer.notes.as_bytes())),
            None => !self.require_signed_notes,
        };
        let notes = if notes_ok {
            filter_notes(&offer.notes)
        } else {
            None
        };
        Ok(Checked {
            manifest: m,
            offer: offer.clone(),
            notes,
        })
    }

    /// Drops every offer that does not apply here (signature, part, platform, channel,
    /// license, system versions, stagger), then picks the highest number. Offers may
    /// come from several sources.
    pub fn select(&self, offers: &[Offer], now: u64, step: Option<u64>) -> Outcome {
        let known = self.informed(offers);
        let mut best: Option<Checked> = None;
        let mut reason = None;
        let mut hint = None;
        for offer in offers {
            match known.check(offer, now, step) {
                Ok(c) => {
                    if best
                        .as_ref()
                        .is_none_or(|b| c.manifest.number > b.manifest.number)
                    {
                        best = Some(c);
                    }
                }
                Err(e) => {
                    reason.get_or_insert(e);
                    // Unverified, used only to decide which step file to fetch.
                    if e == Reject::UnknownKey
                        && let Ok(m) = serde_json::from_str::<Manifest>(&offer.manifest)
                        && m.min_number > self.own_number
                        && m.min_number < m.number
                    {
                        hint.get_or_insert(m.min_number);
                    }
                }
            }
        }
        match (best, hint) {
            (Some(c), _) if c.manifest.min_number > self.own_number => {
                Outcome::Step(c.manifest.min_number)
            }
            (Some(c), _) => Outcome::Install(Box::new(c)),
            (None, Some(n)) if step.is_none_or(|s| n < s) => Outcome::Step(n),
            _ => Outcome::Nothing(reason),
        }
    }

    /// `resolve` for offers that may need a license. `usable`: a valid license is there.
    /// `refused`: the server did not hand out the package last time, whatever the reason; then a
    /// security release, which needs no license, goes first instead of failing again.
    pub fn resolve_licensed(
        &self,
        offers: &[Offer],
        now: u64,
        usable: bool,
        refused: bool,
        mut fetch_step: impl FnMut(u64) -> Option<Vec<Offer>>,
    ) -> Outcome {
        let licensed = offers.iter().any(|o| o.licensed);
        if (licensed && !usable) || refused {
            let mut careful = self.clone();
            careful.security_only = true;
            let outcome = careful.resolve(offers, now, &mut fetch_step);
            if (licensed && !usable) || matches!(outcome, Outcome::Install(_)) {
                return outcome;
            }
        }
        self.resolve(offers, now, fetch_step)
    }

    /// Follows interim steps (at most `MAX_STEPS`, only downwards). Never returns `Step`.
    pub fn resolve(
        &self,
        offers: &[Offer],
        now: u64,
        mut fetch_step: impl FnMut(u64) -> Option<Vec<Offer>>,
    ) -> Outcome {
        let known = self.informed(offers);
        let mut outcome = known.select(offers, now, None);
        let mut last = u64::MAX;
        for _ in 0..MAX_STEPS {
            let Outcome::Step(n) = outcome else {
                break;
            };
            if n >= last {
                return Outcome::Nothing(Some(Reject::Step));
            }
            last = n;
            let Some(step_offers) = fetch_step(n) else {
                return Outcome::Nothing(Some(Reject::Step));
            };
            outcome = known.select(&step_offers, now, Some(n));
            match outcome {
                Outcome::Nothing(Some(Reject::Clock | Reject::DelegationTime)) => return outcome,
                Outcome::Nothing(_) => return Outcome::Nothing(Some(Reject::Step)),
                _ => {}
            }
        }
        match outcome {
            Outcome::Step(_) => Outcome::Nothing(Some(Reject::Step)),
            o => o,
        }
    }
}

/// Incremental SHA-256 handed in by the caller.
pub trait Digest256 {
    fn update(&mut self, data: &[u8]);
    fn finish(self) -> [u8; 32];
}

#[derive(Debug)]
pub enum PackageError {
    Io(std::io::Error),
    TooLong,
    TooShort,
    Hash,
}

impl std::fmt::Display for PackageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io: {e}"),
            Self::TooLong => f.write_str("package longer than signed size"),
            Self::TooShort => f.write_str("package shorter than signed size"),
            Self::Hash => f.write_str("package checksum mismatch"),
        }
    }
}

impl std::error::Error for PackageError {}

/// Copies at most `size` bytes (reads at most `size + 1`) and checks size and SHA-256.
/// Unpack only after `Ok`.
pub fn copy_package(
    reader: impl Read,
    mut writer: impl Write,
    size: u64,
    sha256_hex: &str,
    mut digest: impl Digest256,
) -> Result<(), PackageError> {
    let mut reader = reader.take(size.saturating_add(1));
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(PackageError::Io(e)),
        };
        total += n as u64;
        if total > size {
            return Err(PackageError::TooLong);
        }
        digest.update(&buf[..n]);
        writer.write_all(&buf[..n]).map_err(PackageError::Io)?;
    }
    if total < size {
        return Err(PackageError::TooShort);
    }
    if hex(&digest.finish()) != sha256_hex {
        return Err(PackageError::Hash);
    }
    writer.flush().map_err(PackageError::Io)
}

/// Public paths below an update or mirror base address.
pub fn current_path(
    app: &str,
    component: &str,
    platform: &str,
    arch: &str,
    channel: &str,
) -> String {
    format!("/v1/current/{app}/{component}/{platform}/{arch}/{channel}.json")
}
pub fn previous_path(
    app: &str,
    component: &str,
    platform: &str,
    arch: &str,
    channel: &str,
) -> String {
    format!("/v1/previous/{app}/{component}/{platform}/{arch}/{channel}.json")
}
pub fn step_path(
    app: &str,
    component: &str,
    platform: &str,
    arch: &str,
    channel: &str,
    number: u64,
) -> String {
    format!("/v1/step/{app}/{component}/{platform}/{arch}/{channel}/{number}.json")
}
pub fn package_path(sha256_hex: &str) -> String {
    format!("/v1/packages/{sha256_hex}")
}
pub fn addresses_path(app: &str) -> String {
    format!("/v1/addresses/{app}.json")
}
