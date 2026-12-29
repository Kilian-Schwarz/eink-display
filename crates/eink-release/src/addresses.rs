//! Signed address document (F26 to F28) and the pure state of the address list.
//! Only a validly signed document with a higher number changes the list.
use serde::{Deserialize, Serialize};

use crate::client::{self, Reject};

pub const ADDRESSES_PREFIX: &[u8] = b"mysvc/addresses/1\n";
pub const MAX_ADDRESSES_DOC: usize = 8 * 1024;
pub const MAX_PER_LIST: usize = 8;
const MAX_FALLBACK: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressDoc {
    pub schema: u64,
    pub app: String,
    pub number: u64,
    pub updates: Vec<String>,
    pub mirrors: Vec<String>,
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedAddresses {
    pub addresses: String,
    pub key_id: String,
    pub signature: String,
}

/// What a client stores. Start configuration: number 0 and no previous addresses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressState {
    #[serde(default)]
    pub number: u64,
    pub updates: Vec<String>,
    #[serde(default)]
    pub mirrors: Vec<String>,
    /// Fallback until one of the new update addresses has answered once.
    #[serde(default)]
    pub previous_updates: Vec<String>,
    #[serde(default)]
    pub previous_mirrors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressError {
    Signature(Reject),
    Document,
    App,
    Stale,
    Url,
}

impl AddressError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Signature(r) => r.code(),
            Self::Document => "document",
            Self::App => "app",
            Self::Stale => "stale",
            Self::Url => "url",
        }
    }
}

/// Verifies first, parses afterwards.
pub fn open(
    signed: &SignedAddresses,
    keys: &[[u8; 32]],
    allow_test_keys: bool,
) -> Result<AddressDoc, AddressError> {
    client::verify_signed(
        ADDRESSES_PREFIX,
        &signed.addresses,
        MAX_ADDRESSES_DOC,
        &signed.key_id,
        &signed.signature,
        keys,
        allow_test_keys,
        crate::sha256,
    )
    .map_err(AddressError::Signature)?;
    let d: AddressDoc =
        serde_json::from_str(&signed.addresses).map_err(|_| AddressError::Document)?;
    if d.schema != 1 {
        return Err(AddressError::Signature(Reject::Schema));
    }
    Ok(d)
}

fn merged(first: &[String], second: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for u in first.iter().chain(second) {
        if out.len() < MAX_FALLBACK && !out.contains(u) {
            out.push(u.clone());
        }
    }
    out
}

impl AddressState {
    /// Takes over a verified document. The old addresses stay as fallback.
    pub fn apply(
        &self,
        doc: &AddressDoc,
        app: &str,
        allow_http: bool,
    ) -> Result<AddressState, AddressError> {
        if doc.app != app {
            return Err(AddressError::App);
        }
        if doc.number <= self.number {
            return Err(AddressError::Stale);
        }
        if doc.updates.is_empty()
            || doc.updates.len() > MAX_PER_LIST
            || doc.mirrors.len() > MAX_PER_LIST
        {
            return Err(AddressError::Document);
        }
        if !doc
            .updates
            .iter()
            .chain(&doc.mirrors)
            .all(|u| client::is_allowed_url(u, allow_http))
        {
            return Err(AddressError::Url);
        }
        Ok(AddressState {
            number: doc.number,
            updates: doc.updates.clone(),
            mirrors: doc.mirrors.clone(),
            // Keep what was confirmed before even if the list changes twice in a row.
            previous_updates: merged(&self.previous_updates, &self.updates),
            previous_mirrors: merged(&self.previous_mirrors, &self.mirrors),
        })
    }

    /// Call after `address` answered with an offer signed for this app, part and platform. An
    /// empty or foreign answer proves nothing and must not drop the old addresses.
    pub fn confirmed(&self, address: &str) -> AddressState {
        let mut s = self.clone();
        if s.updates.iter().any(|u| u == address) {
            s.previous_updates.clear();
        }
        if s.mirrors.iter().any(|u| u == address) {
            s.previous_mirrors.clear();
        }
        s
    }

    /// Order in which to try update addresses.
    pub fn update_candidates(&self) -> Vec<String> {
        merged(&self.updates, &self.previous_updates)
    }

    pub fn mirror_candidates(&self) -> Vec<String> {
        merged(&self.mirrors, &self.previous_mirrors)
    }
}
