//! Koppeln und Umschlag nach Vertrag 11.5. Alles aus `ring`, dazu bcrypt.

use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, agreement, digest, hkdf, hmac};

pub const NONCE: usize = 12;
/// bcrypt-Kosten für den Code. Fest, weil beide Seiten dasselbe rechnen.
const COST: u32 = 10;
const INFO: &[u8] = b"eink-gleichlauf-1";

/// Verschlüsselt; die 12 zufälligen Bytes der Nonce stehen davor.
///
/// # Panics
/// Wenn das Betriebssystem keinen Zufall liefert. Ohne ihn wäre die
/// Verschlüsselung wertlos.
pub fn seal(key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let nonce: [u8; NONCE] = random();
    let mut out = Vec::with_capacity(NONCE + plain.len() + 16);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(plain);
    let tag = cipher(key)
        .seal_in_place_separate_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(aad),
            &mut out[NONCE..],
        )
        .expect("Nachricht passt in den Speicher");
    out.extend_from_slice(tag.as_ref());
    out
}

/// `None` bei falschem Schlüssel, anderen Zusatzdaten oder jeder Änderung.
pub fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, body) = sealed.split_first_chunk::<NONCE>()?;
    let mut body = body.to_vec();
    let nonce = aead::Nonce::assume_unique_for_key(*nonce);
    let len = cipher(key).open_in_place(nonce, aead::Aad::from(aad), &mut body).ok()?.len();
    body.truncate(len);
    Some(body)
}

fn cipher(key: &[u8; 32]) -> aead::LessSafeKey {
    let key = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, key).expect("32 Byte");
    aead::LessSafeKey::new(key)
}

/// Kennungen sind immer 16 Zeichen lang, die Verkettung ist also eindeutig.
pub fn request_aad(from: &str, to: &str) -> Vec<u8> {
    [b"req", from.as_bytes(), to.as_bytes()].concat()
}

/// Bindet die Antwort an genau diese Anfrage.
pub fn reply_aad(from: &str, to: &str, request: &[u8]) -> Vec<u8> {
    let nonce = &request[..request.len().min(NONCE)];
    [b"res", from.as_bytes(), to.as_bytes(), nonce].concat()
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    SystemRandom::new().fill(&mut b).expect("Zufall vom Betriebssystem");
    b
}

/// 8 Ziffern, jede Folge gleich wahrscheinlich.
pub fn new_code() -> String {
    const RANGE: u32 = 100_000_000;
    loop {
        let n = u32::from_be_bytes(random());
        if n < u32::MAX - u32::MAX % RANGE {
            return format!("{:08}", n % RANGE);
        }
    }
}

/// Einmalschlüssel einer Kopplung.
pub struct Once {
    private: agreement::EphemeralPrivateKey,
    pub public: [u8; 32],
}

impl Once {
    pub fn new() -> Option<Once> {
        let private = agreement::EphemeralPrivateKey::generate(&agreement::X25519, &SystemRandom::new()).ok()?;
        let public = private.compute_public_key().ok()?.as_ref().try_into().ok()?;
        Some(Once { private, public })
    }

    /// `None` bei einem Schlüssel, der jedes Ergebnis auf null zwingt.
    pub fn agree(self, theirs: &[u8; 32]) -> Option<[u8; 32]> {
        let theirs = agreement::UnparsedPublicKey::new(&agreement::X25519, theirs);
        agreement::agree_ephemeral(self.private, &theirs, |k| k.try_into().ok()).ok()?
    }
}

/// Wer koppelt mit wem. B fragt an, A zeigt den Code.
pub struct Transcript<'a> {
    pub proto: u32,
    pub id_b: &'a str,
    pub name_b: &'a str,
    pub pk_b: &'a [u8; 32],
    pub id_a: &'a str,
    pub name_a: &'a str,
    pub pk_a: &'a [u8; 32],
    pub session: &'a str,
}

impl Transcript<'_> {
    /// SHA-256 über alle Felder, vor jedem seine Länge als u32 (big endian).
    pub fn hash(&self) -> [u8; 32] {
        let proto = self.proto.to_be_bytes();
        let fields: [&[u8]; 8] = [
            &proto,
            self.id_b.as_bytes(),
            self.name_b.as_bytes(),
            self.pk_b,
            self.id_a.as_bytes(),
            self.name_a.as_bytes(),
            self.pk_a,
            self.session.as_bytes(),
        ];
        let mut h = digest::Context::new(&digest::SHA256);
        for f in fields {
            h.update(&(f.len() as u32).to_be_bytes());
            h.update(f);
        }
        h.finish().as_ref().try_into().expect("SHA-256 hat 32 Byte")
    }
}

/// Gemeinsames Geheimnis samt eingetipptem Code.
pub struct Proofs {
    k0: [u8; 32],
    t: [u8; 32],
    c: [u8; 24],
}

impl Proofs {
    /// Rechnet eine bcrypt-Runde, auf kleinen Geräten also Sekunden.
    pub fn new(k0: [u8; 32], t: [u8; 32], code: &str) -> Proofs {
        let salt = *t.first_chunk::<16>().expect("32 Byte");
        // Mit abschließender Null wie jede bcrypt-Umsetzung.
        let c = bcrypt::bcrypt(COST, salt, &[code.as_bytes(), &[0]].concat());
        Proofs { k0, t, c }
    }

    fn message(&self, role: &[u8; 1]) -> Vec<u8> {
        [&role[..], &self.t, &self.c].concat()
    }

    /// `role` ist `b"b"` für den Anfragenden, `b"a"` für den mit dem Code.
    pub fn make(&self, role: &[u8; 1]) -> [u8; 32] {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.k0);
        hmac::sign(&key, &self.message(role)).as_ref().try_into().expect("32 Byte")
    }

    /// Vergleicht in gleichbleibender Zeit.
    pub fn check(&self, role: &[u8; 1], proof: &[u8]) -> bool {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.k0);
        hmac::verify(&key, &self.message(role), proof).is_ok()
    }

    pub fn key(&self) -> [u8; 32] {
        let mut out = [0; 32];
        let ikm = [&self.k0[..], &self.c].concat();
        hkdf::Salt::new(hkdf::HKDF_SHA256, &self.t)
            .extract(&ikm)
            .expand(&[INFO], hkdf::HKDF_SHA256)
            .and_then(|okm| okm.fill(&mut out))
            .expect("32 Byte sind zulässig");
        out
    }
}

/// Nächster gemeinsamer Schlüssel: Wer nur den alten kennt, kennt ihn nicht,
/// und wer sich dazwischensetzt, müsste schon den alten haben. `a` stößt an.
pub fn renewed(old: &[u8; 32], fresh: &[u8; 32], a: &str, b: &str) -> [u8; 32] {
    let mut out = [0; 32];
    hkdf::Salt::new(hkdf::HKDF_SHA256, old)
        .extract(fresh)
        .expand(&[b"eink-gleichlauf-neu", a.as_bytes(), b.as_bytes()], hkdf::HKDF_SHA256)
        .and_then(|okm| okm.fill(&mut out))
        .expect("32 Byte sind zulässig");
    out
}

/// Name, unter dem sich zwei gekoppelte Rahmen am Server finden. Aus ihm folgt
/// nichts über den Schlüssel.
pub fn place(key: &[u8; 32]) -> [u8; 16] {
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), b"eink-gleichlauf-ort-1");
    *tag.as_ref().first_chunk().expect("32 Byte")
}

pub fn sha256(bytes: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, bytes).as_ref())
}

/// Prüfsumme einer Datei, stückweise gelesen.
pub fn sha256_file(path: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = digest::Context::new(&digest::SHA256);
    let mut buf = vec![0; 64 << 10];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(hex(h.finish().as_ref())),
            n => h.update(&buf[..n]),
        }
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// Gerätekennung: 16 Hexzeichen aus SHA-256("eink" | Seriennummer).
pub fn device_id(serial: &str) -> String {
    sha256(format!("eink{serial}").as_bytes())[..16].into()
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn unbase64(s: &str) -> Option<Vec<u8>> {
    let s = s.as_bytes();
    if !s.len().is_multiple_of(4) {
        return None;
    }
    let pad = s.iter().rev().take_while(|&&b| b == b'=').count();
    if pad > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    for c in s[..s.len() - pad].chunks(4) {
        let mut n = 0u32;
        for &b in c {
            let v = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            n = n << 6 | u32::from(v);
        }
        n <<= 6 * (4 - c.len());
        out.extend_from_slice(&n.to_be_bytes()[1..c.len()]);
    }
    Some(out)
}
