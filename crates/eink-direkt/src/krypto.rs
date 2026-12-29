//! Verschlüsselung für str0m und dimpl aus `ring`, das ohnehin im Programm ist.
//! Nur DTLS 1.2 mit ECDSA P-256; das können alle Browser. Töne und Bilder
//! (SRTP) gibt es hier nicht, dafür lehnt alles ab.

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use dimpl::crypto::{
    check_verify_scheme, Aad, ActiveKeyExchange, Buf, Cipher, CryptoProvider as DtlsKrypto, Dtls12CipherSuite, Dtls13CipherSuite, HashAlgorithm, HashContext, HashProvider,
    HmacProvider, KeyProvider, NamedGroup, Nonce, SecureRandom, SignatureAlgorithm, SignatureVerifier, SigningKey, SupportedDtls12CipherSuite, SupportedDtls13CipherSuite, SupportedKxGroup, TmpBuf,
};
use dimpl::{CryptoError, CryptoOperation};
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::signature::{EcdsaKeyPair, KeyPair, UnparsedPublicKey, ECDSA_P256_SHA256_ASN1, ECDSA_P256_SHA256_ASN1_SIGNING, ECDSA_P256_SHA384_ASN1};
use ring::{aead, agreement, digest, hmac};
use str0m_proto::crypto::dtls::{DtlsCert, DtlsImplError, DtlsInstance, DtlsOutput, DtlsProvider, ProtocolVersion};
use str0m_proto::crypto::{
    AeadAes128GcmCipher, AeadAes256GcmCipher, Aes128CmSha1_80Cipher, CryptoError as Fehler, CryptoProvider, DtlsVersion, Sha1HmacProvider, Sha1Provider, Sha256Provider,
    SrtpProvider, SupportedAeadAes128Gcm, SupportedAeadAes256Gcm, SupportedAes128CmSha1_80,
};

fn kaputt(was: CryptoOperation) -> CryptoError {
    CryptoError::OperationFailed(was)
}

// --- Datensätze ---

struct Satz(aead::LessSafeKey);

impl std::fmt::Debug for Satz {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Satz")
    }
}

impl Cipher for Satz {
    fn encrypt(&mut self, text: &mut Buf, aad: Aad, nonce: Nonce) -> Result<(), CryptoError> {
        let nonce = aead::Nonce::assume_unique_for_key(nonce.0);
        self.0.seal_in_place_append_tag(nonce, aead::Aad::from(&aad.0[..]), text).map_err(|_| kaputt(CryptoOperation::Encrypt))
    }

    fn decrypt(&mut self, text: &mut TmpBuf, aad: Aad, nonce: Nonce) -> Result<(), CryptoError> {
        let nonce = aead::Nonce::assume_unique_for_key(nonce.0);
        let n = self.0.open_in_place(nonce, aead::Aad::from(&aad.0[..]), text.as_mut()).map_err(|_| kaputt(CryptoOperation::Decrypt))?.len();
        text.truncate(n);
        Ok(())
    }
}

/// Verfahren, Schlüssellänge, Länge des festen und des mitgeschickten Teils der Nonce.
#[derive(Debug)]
struct Verfahren(Dtls12CipherSuite, &'static aead::Algorithm, usize, usize);

impl SupportedDtls12CipherSuite for Verfahren {
    fn suite(&self) -> Dtls12CipherSuite {
        self.0
    }
    fn hash_algorithm(&self) -> HashAlgorithm {
        HashAlgorithm::SHA256
    }
    fn key_lengths(&self) -> (usize, usize, usize) {
        (0, self.1.key_len(), self.2)
    }
    fn explicit_nonce_len(&self) -> usize {
        self.3
    }
    fn tag_len(&self) -> usize {
        16
    }
    fn create_cipher(&self, key: &[u8]) -> Result<Box<dyn Cipher>, CryptoError> {
        let key = aead::UnboundKey::new(self.1, key).map_err(|_| kaputt(CryptoOperation::CreateCipher))?;
        Ok(Box::new(Satz(aead::LessSafeKey::new(key))))
    }
}

static CHACHA: Verfahren = Verfahren(Dtls12CipherSuite::ECDHE_ECDSA_CHACHA20_POLY1305_SHA256, &aead::CHACHA20_POLY1305, 12, 0);
static AES: Verfahren = Verfahren(Dtls12CipherSuite::ECDHE_ECDSA_AES128_GCM_SHA256, &aead::AES_128_GCM, 4, 8);

/// DTLS 1.3 spricht hier niemand, aber dimpl nimmt keine Vorgabe ohne.
#[derive(Debug)]
struct Drei;

impl SupportedDtls13CipherSuite for Drei {
    fn suite(&self) -> Dtls13CipherSuite {
        Dtls13CipherSuite::CHACHA20_POLY1305_SHA256
    }
    fn hash_algorithm(&self) -> HashAlgorithm {
        HashAlgorithm::SHA256
    }
    fn key_len(&self) -> usize {
        32
    }
    fn iv_len(&self) -> usize {
        12
    }
    fn tag_len(&self) -> usize {
        16
    }
    fn create_cipher(&self, key: &[u8]) -> Result<Box<dyn Cipher>, CryptoError> {
        CHACHA.create_cipher(key)
    }
    /// Gebraucht werden höchstens die ersten zwei Bytes.
    fn encrypt_sn(&self, key: &[u8], sample: &[u8; 16]) -> [u8; 16] {
        let mut out = [0; 16];
        if let Ok(m) = aead::quic::HeaderProtectionKey::new(&aead::quic::CHACHA20, key).and_then(|k| k.new_mask(sample)) {
            out[..m.len()].copy_from_slice(&m);
        }
        out
    }
}

static VERFAHREN: &[&dyn SupportedDtls12CipherSuite] = &[&CHACHA, &AES];

/// Bei zweien wählt dimpl, was der Browser zuerst nennt, und das ist AES. Einem
/// 32-Bit-ARM wie dem Pi Zero W fehlen dafür die Befehle; er bietet nur ChaCha20
/// an, gleich stark und dort viel billiger. Chromium und Safari können beides.
fn verfahren(nur_chacha: bool) -> &'static [&'static dyn SupportedDtls12CipherSuite] {
    if nur_chacha { &VERFAHREN[..1] } else { VERFAHREN }
}

// --- Schlüsseltausch ---

#[derive(Debug)]
struct Gruppe(NamedGroup, &'static agreement::Algorithm);

struct Tausch {
    gruppe: &'static Gruppe,
    geheim: agreement::EphemeralPrivateKey,
    offen: Buf,
}

impl std::fmt::Debug for Tausch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tausch({:?})", self.gruppe.0)
    }
}

static X25519: Gruppe = Gruppe(NamedGroup::X25519, &agreement::X25519);
static P256: Gruppe = Gruppe(NamedGroup::Secp256r1, &agreement::ECDH_P256);

/// Eigener Typ, weil der Tausch eine Gruppe mit fester Lebensdauer braucht.
#[derive(Debug)]
struct Wahl(&'static Gruppe);

static GRUPPEN: &[&dyn SupportedKxGroup] = &[&Wahl(&X25519), &Wahl(&P256)];

impl SupportedKxGroup for Wahl {
    fn name(&self) -> NamedGroup {
        self.0 .0
    }
    fn start_exchange(&self, mut offen: Buf) -> Result<Box<dyn ActiveKeyExchange>, CryptoError> {
        let geheim = agreement::EphemeralPrivateKey::generate(self.0 .1, &SystemRandom::new()).map_err(|_| kaputt(CryptoOperation::GenerateEphemeralKey))?;
        let mein = geheim.compute_public_key().map_err(|_| kaputt(CryptoOperation::ComputePublicKey))?;
        offen.clear();
        offen.extend_from_slice(mein.as_ref());
        Ok(Box::new(Tausch { gruppe: self.0, geheim, offen }))
    }
}

impl ActiveKeyExchange for Tausch {
    fn pub_key(&self) -> &[u8] {
        &self.offen
    }
    fn complete(self: Box<Self>, fremd: &[u8], out: &mut Buf) -> Result<(), CryptoError> {
        let fremd = agreement::UnparsedPublicKey::new(self.gruppe.1, fremd);
        agreement::agree_ephemeral(self.geheim, &fremd, |s| {
            out.clear();
            out.extend_from_slice(s);
        })
        .map_err(|_| CryptoError::InvalidPublicKey(self.gruppe.0))
    }
    fn group(&self) -> NamedGroup {
        self.gruppe.0
    }
}

// --- Unterschriften ---

struct Schluessel(EcdsaKeyPair);

impl std::fmt::Debug for Schluessel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Schluessel")
    }
}

impl SigningKey for Schluessel {
    fn sign(&mut self, data: &[u8], hash: HashAlgorithm, out: &mut Buf) -> Result<(), CryptoError> {
        if hash != HashAlgorithm::SHA256 {
            return Err(CryptoError::SigningKeyHashMismatch { key_hash: HashAlgorithm::SHA256, requested: hash });
        }
        let s = self.0.sign(&SystemRandom::new(), data).map_err(|_| kaputt(CryptoOperation::Sign))?;
        out.clear();
        out.extend_from_slice(s.as_ref());
        Ok(())
    }
    fn algorithm(&self) -> SignatureAlgorithm {
        SignatureAlgorithm::ECDSA
    }
    fn hash_algorithm(&self) -> HashAlgorithm {
        HashAlgorithm::SHA256
    }
    fn supported_hash_algorithms(&self) -> &[HashAlgorithm] {
        &[HashAlgorithm::SHA256]
    }
}

/// `SubjectPublicKeyInfo` eines P-256-Schlüssels bis vor die 65 Bytes des Punkts.
const SPKI: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

/// Der Schlüssel aus einem Zertifikat. Suchen statt Lesen genügt: Das ganze
/// Zertifikat steht über seinen Abdruck fest, es kann also nur der, der es
/// gemacht hat, etwas hineinschreiben. Mehrdeutiges gilt trotzdem nicht.
fn punkt(zertifikat: &[u8]) -> Option<&[u8]> {
    let mut stellen = zertifikat.windows(SPKI.len()).enumerate().filter(|(_, w)| *w == SPKI).map(|(i, _)| i + SPKI.len());
    let ab = stellen.next()?;
    let p = zertifikat.get(ab..ab + 65)?;
    (stellen.next().is_none() && p[0] == 4).then_some(p)
}

#[derive(Debug)]
struct Ring;

impl KeyProvider for Ring {
    fn load_private_key(&self, der: &[u8]) -> Result<Box<dyn SigningKey>, CryptoError> {
        let k = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, der, &SystemRandom::new()).map_err(|_| CryptoError::InvalidPrivateKey)?;
        Ok(Box::new(Schluessel(k)))
    }
}

impl SignatureVerifier for Ring {
    fn verify_signature(&self, zertifikat: &[u8], data: &[u8], signature: &[u8], hash: HashAlgorithm, sig: SignatureAlgorithm) -> Result<(), CryptoError> {
        let group = NamedGroup::Secp256r1;
        check_verify_scheme(sig, hash, group)?;
        let punkt = punkt(zertifikat).ok_or(CryptoError::UnsupportedPublicKeyAlgorithm)?;
        let art = if hash == HashAlgorithm::SHA256 { &ECDSA_P256_SHA256_ASN1 } else { &ECDSA_P256_SHA384_ASN1 };
        UnparsedPublicKey::new(art, punkt).verify(data, signature).map_err(|_| CryptoError::SignatureVerificationFailed { signature: sig, hash, group })
    }
}

impl SecureRandom for Ring {
    fn fill(&self, buf: &mut [u8]) -> Result<(), CryptoError> {
        SystemRandom::new().fill(buf).map_err(|_| kaputt(CryptoOperation::FillRandom))
    }
}

struct Summe(digest::Context);

impl std::fmt::Debug for Summe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Summe")
    }
}

impl HashContext for Summe {
    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }
    fn clone_and_finalize(&self, out: &mut Buf) {
        out.clear();
        out.extend_from_slice(self.0.clone().finish().as_ref());
    }
}

impl HashProvider for Ring {
    /// Nach anderem als SHA-256 fragt nur ein Verfahren, das wir nicht anbieten;
    /// eine falsche Summe lässt dann den Handschlag scheitern statt das Programm.
    fn create_hash(&self, art: HashAlgorithm) -> Box<dyn HashContext> {
        Box::new(Summe(digest::Context::new(if art == HashAlgorithm::SHA384 { &digest::SHA384 } else { &digest::SHA256 })))
    }
}

impl HmacProvider for Ring {
    fn hmac(&self, hash: HashAlgorithm, key: &[u8], data: &[u8], out: &mut [u8]) -> Result<usize, CryptoError> {
        let art = match hash {
            HashAlgorithm::SHA256 => hmac::HMAC_SHA256,
            HashAlgorithm::SHA384 => hmac::HMAC_SHA384,
            _ => return Err(CryptoError::UnsupportedHmacHash(hash)),
        };
        let tag = hmac::sign(&hmac::Key::new(art, key), data);
        let n = tag.as_ref().len();
        out.get_mut(..n).ok_or(kaputt(CryptoOperation::Sign))?.copy_from_slice(tag.as_ref());
        Ok(n)
    }
}

fn dtls() -> DtlsKrypto {
    DtlsKrypto {
        kx_groups: GRUPPEN,
        signature_verification: &Ring,
        key_provider: &Ring,
        secure_random: &Ring,
        hash_provider: &Ring,
        hmac_provider: &Ring,
        cipher_suites: verfahren(cfg!(target_arch = "arm")),
        dtls13_cipher_suites: &[&Drei],
    }
}

// --- Schnittstelle zu str0m ---

struct Sitzung(dimpl::Dtls);

impl std::fmt::Debug for Sitzung {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sitzung")
    }
}

impl DtlsProvider for Ring {
    fn generate_certificate(&self) -> Option<DtlsCert> {
        zertifikat()
    }

    fn new_dtls(&self, cert: &DtlsCert, now: Instant, _: DtlsVersion, mtu: Option<usize>) -> Result<Box<dyn DtlsInstance>, Fehler> {
        // Die Vorgabe prüft sich beim Bauen selbst (Unterschrift, Schlüsseltausch); einmal je Länge genügt.
        static FERTIG: OnceLock<(usize, Arc<dimpl::Config>)> = OnceLock::new();
        let mtu = mtu.unwrap_or(1150);
        let bauen = || {
            // ICE hat die Adresse schon geprüft, das Plätzchen von DTLS wäre ein Umweg mehr.
            let c = dimpl::Config::builder().use_server_cookie(false).max_queue_rx(64).mtu(mtu).with_crypto_provider(dtls());
            c.build().map(Arc::new).map_err(|e| Fehler::Other(format!("dimpl: {e}")))
        };
        let config = match FERTIG.get() {
            Some((m, c)) if *m == mtu => c.clone(),
            _ => {
                let c = bauen()?;
                let _ = FERTIG.set((mtu, c.clone()));
                c
            }
        };
        Ok(Box::new(Sitzung(dimpl::Dtls::new_12(config, cert.clone(), now))))
    }
}

impl DtlsInstance for Sitzung {
    fn set_active(&mut self, active: bool) {
        self.0.set_active(active);
    }
    fn handle_packet(&mut self, packet: &[u8]) -> Result<(), DtlsImplError> {
        self.0.handle_packet(packet)
    }
    fn poll_output<'a>(&mut self, buf: &'a mut [u8]) -> DtlsOutput<'a> {
        self.0.poll_output(buf)
    }
    fn handle_timeout(&mut self, now: Instant) -> Result<(), DtlsImplError> {
        self.0.handle_timeout(now)
    }
    fn send_application_data(&mut self, data: &[u8]) -> Result<usize, DtlsImplError> {
        self.0.send_application_data(data)
    }
    fn is_active(&self) -> bool {
        self.0.is_active()
    }
    fn protocol_version(&self) -> Option<ProtocolVersion> {
        self.0.protocol_version()
    }
    fn is_closing(&self) -> bool {
        self.0.is_closing()
    }
    fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
    fn close(&mut self) -> Result<(), DtlsImplError> {
        self.0.close()
    }
}

impl Sha1HmacProvider for Ring {
    fn sha1_hmac(&self, key: &[u8], payloads: &[&[u8]]) -> [u8; 20] {
        let mut c = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key));
        payloads.iter().for_each(|p| c.update(p));
        c.sign().as_ref().try_into().expect("SHA-1: 20 Bytes")
    }
}

impl Sha1Provider for Ring {
    fn sha1(&self, data: &[u8]) -> [u8; 20] {
        digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, data).as_ref().try_into().expect("SHA-1: 20 Bytes")
    }
}

impl Sha256Provider for Ring {
    fn sha256(&self, data: &[u8]) -> [u8; 32] {
        digest::digest(&digest::SHA256, data).as_ref().try_into().expect("SHA-256: 32 Bytes")
    }
}

/// Ein Browser darf SRTP anbieten, auch ohne Ton und Bild. Dann legt str0m die
/// Schlüssel an, benutzt sie aber nie; benutzte sie jemand, käme nur ein Fehler.
#[derive(Debug)]
struct Nie;

fn nie<T>() -> Result<T, Fehler> {
    Err(Fehler::Other("no media here".into()))
}

impl Aes128CmSha1_80Cipher for Nie {
    fn encrypt(&mut self, _: &[u8; 16], _: &[u8], _: &mut [u8]) -> Result<(), Fehler> {
        nie()
    }
    fn decrypt(&mut self, _: &[u8; 16], _: &[u8], _: &mut [u8]) -> Result<(), Fehler> {
        nie()
    }
}

macro_rules! gcm {
    ($($art:ident $fabrik:ident $n:literal;)*) => { $(
        impl $art for Nie {
            fn encrypt(&mut self, _: &[u8; 12], _: &[u8], _: &[u8], _: &mut [u8]) -> Result<(), Fehler> { nie() }
            fn decrypt(&mut self, _: &[u8; 12], _: &[&[u8]], _: &[u8], _: &mut [u8]) -> Result<usize, Fehler> { nie() }
        }
        impl $fabrik for Nie {
            fn create_cipher(&self, _: [u8; $n], _: bool) -> Box<dyn $art> { Box::new(Nie) }
        }
    )* };
}
gcm! { AeadAes128GcmCipher SupportedAeadAes128Gcm 16; AeadAes256GcmCipher SupportedAeadAes256Gcm 32; }

impl SupportedAes128CmSha1_80 for Nie {
    fn create_cipher(&self, _: [u8; 16], _: bool) -> Box<dyn Aes128CmSha1_80Cipher> {
        Box::new(Nie)
    }
}

impl SrtpProvider for Nie {
    fn aes_128_cm_sha1_80(&self) -> &'static dyn SupportedAes128CmSha1_80 {
        &Nie
    }
    fn aead_aes_128_gcm(&self) -> &'static dyn SupportedAeadAes128Gcm {
        &Nie
    }
    fn aead_aes_256_gcm(&self) -> &'static dyn SupportedAeadAes256Gcm {
        &Nie
    }
    fn srtp_aes_128_ecb_round(&self, _: &[u8], _: &[u8], out: &mut [u8]) {
        out.fill(0);
    }
    fn srtp_aes_256_ecb_round(&self, _: &[u8], _: &[u8], out: &mut [u8]) {
        out.fill(0);
    }
}

pub fn anbieter() -> CryptoProvider {
    CryptoProvider { srtp_provider: &Nie, sha1_hmac_provider: &Ring, sha1_provider: &Ring, sha256_provider: &Ring, dtls_provider: &Ring }
}

// --- Zertifikat ---

fn der(art: u8, teile: &[&[u8]]) -> Vec<u8> {
    let n: usize = teile.iter().map(|t| t.len()).sum();
    let mut out = vec![art];
    match n {
        0..=127 => out.push(n as u8),
        128..=255 => out.extend([0x81, n as u8]),
        _ => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    teile.iter().for_each(|t| out.extend(*t));
    out
}

/// Selbst unterschrieben, für diesen Programmlauf. Niemand prüft Namen oder
/// Zeiten: Der Browser kennt den Abdruck aus der Aushandlung.
pub fn zertifikat() -> Option<DtlsCert> {
    let zufall = SystemRandom::new();
    let geheim = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &zufall).ok()?;
    let paar = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, geheim.as_ref(), &zufall).ok()?;
    let mut nummer = [0; 16];
    zufall.fill(&mut nummer).ok()?;
    // Positiv und ohne führende Null; Firefox stört sich an gleichen Nummern.
    nummer[0] = nummer[0] & 0x3f | 0x40;
    let ecdsa_sha256 = der(0x30, &[&[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02]]);
    let name = der(0x30, &[&der(0x31, &[&der(0x30, &[&[0x06, 0x03, 0x55, 0x04, 0x03], &der(0x0c, &[b"eink"])])])]);
    // Feste Zeiten: Die Uhr des Rahmens kann nach dem Start falsch gehen.
    let zeit = der(0x30, &[&der(0x17, &[b"250101000000Z"]), &der(0x17, &[b"491231235959Z"])]);
    let inhalt = der(
        0x30,
        &[&[0xa0, 0x03, 0x02, 0x01, 0x02], &der(0x02, &[&nummer]), &ecdsa_sha256, &name, &zeit, &name, &SPKI, paar.public_key().as_ref()],
    );
    let unterschrift = paar.sign(&zufall, &inhalt).ok()?;
    let certificate = der(0x30, &[&inhalt, &ecdsa_sha256, &der(0x03, &[&[0], unterschrift.as_ref()])]);
    Some(DtlsCert { certificate, private_key: geheim.as_ref().to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_offered_proves_itself() {
        // Rechnet Prüfwerte für Summen, Unterschrift und Schlüsseltausch nach.
        dimpl::Config::builder().with_crypto_provider(dtls()).build().unwrap();
    }

    #[test]
    fn a_small_pi_offers_only_what_it_computes_fast() {
        let namen = |nur| verfahren(nur).iter().map(|v| v.suite()).collect::<Vec<_>>();
        assert_eq!(namen(true), [Dtls12CipherSuite::ECDHE_ECDSA_CHACHA20_POLY1305_SHA256]);
        assert_eq!(namen(false).len(), 2);
        dimpl::Config::builder().with_crypto_provider(DtlsKrypto { cipher_suites: verfahren(true), ..dtls() }).build().unwrap();
    }

    #[test]
    fn the_certificate_carries_its_key_once_and_is_never_the_same() {
        let (a, b) = (zertifikat().unwrap(), zertifikat().unwrap());
        assert_ne!(a.certificate, b.certificate);
        let mut key = Ring.load_private_key(&a.private_key).unwrap();
        let mut sig = Buf::new();
        key.sign(b"x", HashAlgorithm::SHA256, &mut sig).unwrap();
        let pruefen = |c: &[u8], d: &[u8]| Ring.verify_signature(c, d, &sig, HashAlgorithm::SHA256, SignatureAlgorithm::ECDSA);
        assert!(pruefen(&a.certificate, b"x").is_ok());
        assert!(pruefen(&a.certificate, b"y").is_err() && pruefen(&b.certificate, b"x").is_err() && pruefen(b"", b"x").is_err());
        let doppelt = [a.certificate.clone(), a.certificate.clone()].concat();
        assert!(pruefen(&doppelt, b"x").is_err());
    }
}
