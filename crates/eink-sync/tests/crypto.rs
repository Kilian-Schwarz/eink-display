//! Feste Testvektoren. Die Werte für t, bcrypt, Beweise und Schlüssel stammen
//! aus einer zweiten, unabhängigen Umsetzung (Python, nur hashlib und hmac).

use eink_sync::crypto::*;
use eink_sync::{open, seal};

const PK_B: [u8; 32] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
];
const PK_A: [u8; 32] = [
    32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60,
    61, 62, 63,
];
const T: &str = "64934c7b5be0da78f57927861cbec7c9b82bb2ed7b4cb9f293cc7d3285461a23";
const K0: &str = "d1a5ac9a015fac2ef7b341673635512a1511f41fe37d111b267f039eec5d4f58";

fn transcript() -> Transcript<'static> {
    Transcript {
        proto: 1,
        id_b: "00000000000000b0",
        name_b: "Küche",
        pk_b: &PK_B,
        id_a: "00000000000000a0",
        name_a: "Wohnzimmer (Farbe)",
        pk_a: &PK_A,
        session: "0123456789abcdef0123456789abcdef",
    }
}

#[test]
fn transcript_covers_every_field() {
    assert_eq!(hex(&transcript().hash()), T);
    let variants = [
        Transcript { proto: 2, ..transcript() },
        Transcript { id_b: "00000000000000b1", ..transcript() },
        Transcript { name_b: "Kuche", ..transcript() },
        Transcript { pk_b: &PK_A, ..transcript() },
        Transcript { id_a: "00000000000000a1", ..transcript() },
        Transcript { name_a: "Wohnzimmer", ..transcript() },
        Transcript { pk_a: &PK_B, ..transcript() },
        Transcript { session: "x", ..transcript() },
        // Längen davor: Zeichen lassen sich nicht zwischen Feldern verschieben.
        Transcript { id_b: "00000000000000b0K", name_b: "üche", ..transcript() },
        Transcript { id_b: "00000000000000a0", name_b: "Wohnzimmer (Farbe)", pk_b: &PK_A, id_a: "00000000000000b0", name_a: "Küche", pk_a: &PK_B, ..transcript() },
    ];
    let mut seen = std::collections::HashSet::from([T.to_string()]);
    for v in variants {
        assert!(seen.insert(hex(&v.hash())));
    }
}

#[test]
fn proofs_and_key() {
    let p = Proofs::new(unhex(K0).unwrap(), unhex(T).unwrap(), "48271935");
    let (b, a) = (p.make(b"b"), p.make(b"a"));
    assert_eq!(hex(&b), "cdd81acdaf7076a4062ee568f63faee1f5ad2831abe89d71f3c65da0a584cfff");
    assert_eq!(hex(&a), "03c752299865886279d76727708a51d5dfd22d7fccf8ba0b408c99524bbc5d29");
    assert_eq!(hex(&p.key()), "7db666e7ce3e9056e8053d76a12c948cf484fa075b9b5a978a6832ad51c3cb42");
    assert!(p.check(b"b", &b) && p.check(b"a", &a));
    assert!(!p.check(b"a", &b) && !p.check(b"b", &a), "Rollen sind nicht austauschbar");
    assert!(!p.check(b"b", &b[..31]) && !p.check(b"b", &[]));

    let wrong = Proofs::new(unhex(K0).unwrap(), unhex(T).unwrap(), "48271936");
    assert!(!wrong.check(b"b", &b));
    assert_ne!(wrong.key(), p.key());
}

/// RFC 7748, 6.1 prüft `ring` selbst; hier: beide Seiten kommen zum selben
/// Geheimnis, und Schlüssel kleiner Ordnung werden abgelehnt.
#[test]
fn x25519() {
    let (a, b) = (Once::new().unwrap(), Once::new().unwrap());
    let (pa, pb) = (a.public, b.public);
    assert_ne!(pa, pb);
    assert_eq!(a.agree(&pb).unwrap(), b.agree(&pa).unwrap());
    let mut one = [0; 32];
    one[0] = 1;
    for bad in [[0; 32], one] {
        assert!(Once::new().unwrap().agree(&bad).is_none());
    }
}

/// RFC 8439, 2.8.2.
#[test]
fn chacha20_poly1305() {
    let key: [u8; 32] = unhex("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f").unwrap();
    let aad: [u8; 12] = unhex("50515253c0c1c2c3c4c5c6c7").unwrap();
    let nonce: [u8; 12] = unhex("070000004041424344454647").unwrap();
    let body: [u8; 114] = unhex(
        "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d63dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b3692ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc3ff4def08e4b7a9de576d26586cec64b6116",
    )
    .unwrap();
    let tag: [u8; 16] = unhex("1ae10b594f09e26a7e902ecbd0600691").unwrap();
    let sealed = [&nonce[..], &body, &tag].concat();
    let plain = open(&key, &aad, &sealed).unwrap();
    assert_eq!(
        plain,
        b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it."
    );
    assert!(open(&key, b"anders", &sealed).is_none());
}

#[test]
fn nonces_never_repeat() {
    let key = [7; 32];
    let mut seen = std::collections::HashSet::new();
    for _ in 0..10_000 {
        let s = seal(&key, b"", b"x");
        assert_eq!(s.len(), 12 + 1 + 16);
        assert!(seen.insert(s[..12].to_vec()));
    }
}

#[test]
fn codes_and_encodings() {
    let mut firsts = std::collections::HashSet::new();
    for _ in 0..2000 {
        let c = new_code();
        assert!(c.len() == 8 && c.bytes().all(|b| b.is_ascii_digit()));
        firsts.insert(c.as_bytes()[0]);
    }
    assert_eq!(firsts.len(), 10, "auch führende Nullen");

    for (raw, text) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
        assert_eq!(base64(raw.as_bytes()), text);
        assert_eq!(unbase64(text).unwrap(), raw.as_bytes());
    }
    let all: Vec<u8> = (0..=255).collect();
    assert_eq!(unbase64(&base64(&all)).unwrap(), all);
    for bad in ["Zg", "Zg=", "Z===", "Zm9?", "=Zg=", "Zg==Zg=="] {
        assert!(unbase64(bad).is_none(), "{bad}");
    }
    assert!(unhex::<2>("+1+2").is_none());
    assert_eq!(device_id("10000000abcdef01"), "c565c6945909cfbb");
    assert!(valid_id(&device_id("x")) && !valid_id("00000000000000A0") && !valid_id("../../../../etc"));
}
