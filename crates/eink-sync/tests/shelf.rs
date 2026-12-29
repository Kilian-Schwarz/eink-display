//! Beim anderen Rahmen stöbern: nur Sichtbares, nur mit Erlaubnis, und nichts
//! von dem glauben, was er schickt.

use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

use eink_core::*;
use eink_sync::*;
use serde_json::json;

mod common;
use common::*;

fn id(i: usize) -> String {
    format!("{:016x}", 0xa0 + i)
}

fn pair() -> Arc<Net> {
    let net = Net::new(2, 7);
    net.couple(0, 1);
    assert!(net.start(0) && net.start(1));
    *net.devices[1].host.look.lock().unwrap() = Some(true);
    net
}

fn put(net: &Net, name: &str, bytes: &[u8]) {
    let store = net.devices[1].host.store();
    std::fs::write(store.dir().join("uploaded_images").join(name), bytes).unwrap();
}

fn say(net: &Arc<Net>, kind: &str, more: serde_json::Value) -> PeerReply {
    let mut m = json!({ "type": kind, "what": "photos" });
    m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    net.ask(0, 1, serde_json::from_value(m).unwrap())
}

fn refused(r: &PeerReply, with: &str) -> bool {
    matches!(r, PeerReply::Refused { code } if code == with)
}

/// Antwortet mit gültigem Schlüssel, was die Prüfung will.
struct Liar<F>(F, u32);

impl<F: FnMut(PeerMsg) -> PeerReply + Send> PeerLink for Liar<F> {
    fn post(&mut self, _: &str, _: &str, _: Option<&str>, body: &[u8], _: Duration) -> Result<Vec<u8>, LinkError> {
        use eink_sync::crypto::{reply_aad, request_aad};
        self.1 += 1;
        let key = [0x11; 32];
        let env: Envelope = serde_json::from_slice(&open(&key, &request_aad(&id(0), &id(1)), body).unwrap()).unwrap();
        let reply = ReplyEnvelope {
            proto: 2, can: 2, card: None, digest: String::new(), showing: None, blocked: false, paused: false, apart: false,
            run: "x".into(), shelf: None, reply: (self.0)(env.msg),
        };
        Ok(seal(&key, &reply_aad(&id(1), &id(0), body), &serde_json::to_vec(&reply).unwrap()))
    }
    fn hello(&mut self, _: &str) -> Result<FrameCard, LinkError> {
        Err(LinkError::Unreachable)
    }
}

/// Alles über den Server, ohne Fehler.
struct Far(Arc<Net>, u32);

impl PeerLink for Far {
    fn post(&mut self, _: &str, _: &str, _: Option<&str>, _: &[u8], _: Duration) -> Result<Vec<u8>, LinkError> {
        Err(LinkError::Unreachable)
    }
    fn hello(&mut self, _: &str) -> Result<FrameCard, LinkError> {
        Err(LinkError::Unreachable)
    }
    fn far(&self, _: &str) -> bool {
        true
    }
    fn post_far(&mut self, _: &str, body: &[u8], _: Duration) -> Result<Vec<u8>, LinkError> {
        self.1 += 1;
        self.0.node(1).unwrap().on_message_far(&id(0), body).map_err(|_| LinkError::Unreachable)
    }
}

#[test]
fn hidden_deleted_and_bundled_photos_do_not_exist_for_others() {
    let net = pair();
    let store = net.devices[1].host.store().clone();
    for n in ["offen.jpg", "geheim.jpg", "weg.jpg"] {
        put(&net, n, n.as_bytes());
    }
    let bundled = "bundled-mountain-lake.jpg";
    put(&net, bundled, b"x");
    store.edit_photos(|b| b.photos.entry("geheim.jpg".into()).or_default().hidden = true).unwrap();
    store.trash_image("weg.jpg", "2027-01-01T00:00:00Z".parse().unwrap()).unwrap();
    std::fs::write(store.dir().join("zugang.jpg"), b"geheim").unwrap();
    std::os::unix::fs::symlink(store.dir().join("zugang.jpg"), store.dir().join("uploaded_images/link.jpg")).unwrap();

    let PeerReply::Shelf { list, .. } = say(&net, "look", json!({ "page": 0 })) else { panic!() };
    assert!(list.iter().all(|p| !["geheim.jpg", "weg.jpg", bundled].contains(&p.id.as_str())), "{list:?}");
    assert!(list.iter().any(|p| p.id == "offen.jpg"));
    let sum = |n: &str| sha(n.as_bytes());
    for n in ["geheim.jpg", "weg.jpg", bundled, "link.jpg", "../zugang.jpg", "../uploaded_images/offen.jpg", "/etc/passwd", "", ".", "offen.jpg/", "trash/weg.jpg"] {
        assert!(refused(&say(&net, "open", json!({ "id": n })), "gone"), "{n}");
        assert!(refused(&say(&net, "piece", json!({ "id": n, "sha256": sum(n), "offset": 0 })), "gone"), "{n}");
        assert!(matches!(say(&net, "peek", json!({ "ids": [n] })), PeerReply::Peeks { found } if found.is_empty()), "{n}");
    }
    // Die Prüfsumme muss zu diesem Foto gehören, der Versatz hinein zeigen.
    assert!(matches!(say(&net, "piece", json!({ "id": "offen.jpg", "sha256": sum("offen.jpg"), "offset": 0 })), PeerReply::Blob { end: true, .. }));
    for (s, o) in [(sum("geheim.jpg"), 0), ("".into(), 0), (sum("offen.jpg"), 9), (sum("offen.jpg"), u64::MAX)] {
        assert!(refused(&say(&net, "piece", json!({ "id": "offen.jpg", "sha256": s, "offset": o })), "gone"));
    }
    // Ausgeblendet, während jemand kopiert: ab da ist es weg.
    store.edit_photos(|b| b.photos.entry("offen.jpg".into()).or_default().hidden = true).unwrap();
    assert!(refused(&say(&net, "piece", json!({ "id": "offen.jpg", "sha256": sum("offen.jpg"), "offset": 0 })), "gone"));
}

#[test]
fn nothing_without_permission_and_unknown_kinds_need_an_update() {
    let net = pair();
    put(&net, "see.jpg", b"see");
    let look = &net.devices[1].host.look;
    for off in [None, Some(false)] {
        *look.lock().unwrap() = off;
        for (k, m) in [("look", json!({ "page": 0 })), ("peek", json!({ "ids": ["see.jpg"] })), ("open", json!({ "id": "see.jpg" })),
            ("piece", json!({ "id": "see.jpg", "sha256": sha(b"see"), "offset": 0 }))]
        {
            assert!(refused(&say(&net, k, m), "closed"), "{k}");
        }
        assert_eq!(net.node(0).unwrap().look(&id(1), "photos", 0, &mut net.link(0)), Err(PeerError::Closed));
        assert_eq!(net.node(0).unwrap().frames().peers[0].shelf, Some(ShelfState::Closed));
    }
    *look.lock().unwrap() = Some(true);
    assert!(refused(&net.ask(0, 1, PeerMsg::Look { what: "designs".into(), page: 0 }), "bad_message"));
    assert!(net.node(0).unwrap().look(&id(1), "photos", 0, &mut net.link(0)).is_ok());
    assert_eq!(net.node(0).unwrap().frames().peers[0].shelf, Some(ShelfState::Open));

    // Ein älterer Rahmen.
    let mut old = Liar(|_| PeerReply::Refused { code: "bad_message".into() }, 0);
    let me = net.node(0).unwrap();
    assert_eq!(me.look(&id(1), "photos", 0, &mut old), Err(PeerError::NeedsUpdate));
    assert_eq!(me.open_photo(&id(1), "photos", "a.jpg", &mut old), Err(PeerError::NeedsUpdate));
    assert_eq!(me.frames().peers[0].shelf, Some(ShelfState::NeedsUpdate));
    assert_eq!(me.look(&"00000000000000ff".into(), "photos", 0, &mut old), Err(PeerError::Unknown));
}

#[test]
fn thousands_of_photos_come_page_by_page() {
    let net = pair();
    for i in 0..2_450 {
        put(&net, &format!("bild {i}.jpg"), b"klein");
    }
    let me = net.node(0).unwrap();
    let mut all = std::collections::BTreeSet::new();
    let mut page = 0;
    let total = loop {
        let (list, total) = me.look(&id(1), "photos", page, &mut net.link(0)).unwrap();
        assert!(list.len() <= SHELF_PAGE);
        if list.is_empty() {
            break total;
        }
        all.extend(list.into_iter().map(|p| p.id));
        page += 1;
    };
    assert_eq!((all.len(), total, page), (2_450, 2_450, 13));
    assert!(me.look(&id(1), "photos", u32::MAX, &mut net.link(0)).unwrap().0.is_empty());
}

#[test]
fn a_photo_continues_after_a_break_and_stops_when_the_switch_goes_off() {
    let net = pair();
    let big: Vec<u8> = (0..1_500_000u32).map(|i| (i * 7 % 251) as u8).collect();
    put(&net, "gross.jpg", &big);
    let me = net.node(0).unwrap();
    let mut far = Far(net.clone(), 0);
    let o = me.open_photo(&id(1), "photos", "gross.jpg", &mut far).unwrap();
    assert_eq!((o.size, o.sha256.clone()), (big.len() as u64, sha(&big)));

    let asked = AtomicU32::new(0);
    let twice = || asked.fetch_add(1, SeqCst) < 2;
    assert_eq!(me.fetch_photo(&id(1), "photos", "gross.jpg", &o, &mut far, &twice), Ok(None));
    *net.devices[1].host.look.lock().unwrap() = Some(false);
    assert_eq!(me.fetch_photo(&id(1), "photos", "gross.jpg", &o, &mut far, &|| true), Err(PeerError::Closed));
    *net.devices[1].host.look.lock().unwrap() = Some(true);

    // Der Rest direkt, ohne die ersten zwei Stücke noch einmal.
    let before = net.bytes.load(SeqCst);
    let path = me.fetch_photo(&id(1), "photos", "gross.jpg", &o, &mut net.link(0), &|| true).unwrap().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), big);
    assert!(net.bytes.load(SeqCst) - before < 1_500_000);
    me.drop_part(&o.sha256);
    assert!(!path.exists());

    net.devices[0].host.free.store(100 << 20, SeqCst);
    assert_eq!(me.fetch_photo(&id(1), "photos", "gross.jpg", &o, &mut far, &|| true), Err(PeerError::NoSpace));
}

#[test]
fn over_the_internet_two_at_once_do_not_disturb_each_other() {
    let net = pair();
    net.up.lock().unwrap().clear();
    put(&net, "gross.jpg", &vec![9; 3 << 20]);
    net.devices[1].host.put("design/a", json!({ "v": 1 }));
    let me = net.node(0).unwrap();
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                let mut far = Far(net.clone(), 0);
                for _ in 0..30 {
                    me.look(&id(1), "photos", 0, &mut far).unwrap();
                }
                // Ein abgelehnter Versuch wäre eine Anfrage mehr; die erste lernt die Kennung.
                assert!(far.1 <= 31, "{}", far.1);
            });
        }
        s.spawn(|| {
            let mut far = Far(net.clone(), 0);
            let o = me.open_photo(&id(1), "photos", "gross.jpg", &mut far).unwrap();
            assert!(me.fetch_photo(&id(1), "photos", "gross.jpg", &o, &mut far, &|| true).unwrap().is_some());
        });
        s.spawn(|| assert_eq!(me.exchange(&id(1), &mut Far(net.clone(), 0)), Outcome::Same));
    });
}

#[test]
fn a_lying_partner_gets_nowhere() {
    let net = pair();
    let me = net.node(0).unwrap();
    let photo = |n: &str, size: u64| ShelfPhoto {
        id: n.into(), title: "a\u{0}b".repeat(400), width: 1, height: 1, size, added: "2027-01-01T00:00:00Z".parse().unwrap(), here: true, ..ShelfPhoto::default()
    };
    let list: Vec<_> = ["../../auth.json", "/etc/passwd", "a/b.jpg", "x.svg", "", "..", "a\n.jpg", "bundled-mountain-lake.jpg"]
        .iter().map(|n| photo(n, 5)).chain([photo("leer.jpg", 0), photo("riesig.jpg", u64::MAX), photo("gut.jpg", 5), photo("gut.jpg", 5)])
        .chain((0..1000).map(|i| photo(&format!("{i}.jpg"), 5))).collect();
    let mut liar = Liar(|_| PeerReply::Shelf { list: list.clone(), total: u32::MAX }, 0);
    let (got, total) = me.look(&id(1), "photos", 0, &mut liar).unwrap();
    assert!(got.len() <= SHELF_PAGE && total <= 100_000);
    assert_eq!(got.iter().filter(|p| p.id == "gut.jpg").count(), 1);
    assert!(got.iter().all(|p| p.size == 5 && !p.here && !p.id.contains('/') && !p.title.contains('\0') && p.title.chars().count() <= 200));
    assert!(got.iter().all(|p| p.id == "gut.jpg" || p.id.trim_end_matches(".jpg").parse::<u32>().is_ok()), "{got:?}");

    // Vorschaubilder: nur gefragte, nur Bilder, und nicht endlos.
    let png = crypto::base64(b"\x89PNG\r\n\x1a\nrest");
    let mut liar = Liar(|_| PeerReply::Peeks { found: vec![
        ("fremd.jpg".into(), png.clone()), ("a.jpg".into(), png.clone()), ("a.jpg".into(), png.clone()),
        ("b.jpg".into(), crypto::base64(b"<svg onload=x>")), ("c.jpg".into(), "%%%".into()),
    ] }, 0);
    let found = me.peek(&id(1), "photos", &["a.jpg", "b.jpg", "c.jpg", "d.jpg"].map(String::from), &mut liar).unwrap();
    assert_eq!(found.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["a.jpg"]);
    assert!(liar.1 <= 4);

    for (sha256, size) in [("../../auth".to_string(), 5), ("a".repeat(64), 0), ("a".repeat(64), u64::MAX), ("A".repeat(64), 5), (String::new(), 5)] {
        let mut liar = Liar(|_| PeerReply::Opened { sha256: sha256.clone(), size, doc: json!({}) }, 0);
        assert_eq!(me.open_photo(&id(1), "photos", "a.jpg", &mut liar), Err(PeerError::Io));
    }

    // Falscher Inhalt, zu viel, nichts, etwas ganz anderes: endet und lässt nichts liegen.
    let o = Opened { sha256: sha(b"richtig"), size: 7, extra: PhotoExtra::default() };
    for data in [&b"falsch!"[..], b"viel zu viel", b"", b"r"] {
        let mut liar = Liar(|_| PeerReply::Blob { data: crypto::base64(data), end: true }, 0);
        assert_eq!(me.fetch_photo(&id(1), "photos", "a.jpg", &o, &mut liar, &|| true), Err(PeerError::Io));
        assert!(liar.1 < 10, "{}", liar.1);
        me.drop_part(&o.sha256);
    }
    assert_eq!(me.fetch_photo(&id(1), "photos", "a.jpg", &o, &mut Liar(|_| PeerReply::Ok, 0), &|| true), Err(PeerError::Io));
    assert_eq!(std::fs::read_dir(net.devices[0].host.part_dir()).map_or(0, |d| d.count()), 0);
}

/// Pläne und Alben, wie sie nur ein böswilliger oder kaputter Rahmen schickt.
#[test]
fn a_hostile_plan_is_cut_down_to_what_makes_sense() {
    let net = pair();
    let me = net.node(0).unwrap();
    let part = |kind: &str, id: &str| json!({ "kind": kind, "id": id });
    let entry = |id: &str, parts: serde_json::Value, more: serde_json::Value| {
        let mut e = json!({ "id": id, "name": "x\u{0007}y".repeat(200), "enabled": true, "when": {}, "parts": parts });
        e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<ShelfEntry>(e).unwrap()
    };
    let many: Vec<_> = (0..5000).map(|i| part("photo", &format!("a{i}.jpg"))).collect();
    let bad = vec![
        entry("leer", json!([]), json!({})),
        entry("viele", json!(many), json!({ "every_minutes": 60 })),
        entry("ohne-takt", json!([part("all", ""), part("all", "")]), json!({})),
        entry("schleife", json!([part("playlist", "p-1")]), json!({ "every_minutes": 60 })),
        entry("pfad", json!([part("photo", "../../auth.json")]), json!({})),
        entry("seite", json!([part("page", "../x")]), json!({})),
        entry("vorlage", json!([part("page", "eigene-1")]), json!({})),
        entry("mitgeliefert", json!([part("photo", "bundled-mountain-lake.jpg")]), json!({})),
        entry("sonderalbum", json!([part("album", "erinnerungen:erinnerungen")]), json!({})),
        entry("alle", json!([part("album", "alle")]), json!({})),
        entry("grund", json!([{ "kind": "photo", "id": "", "lacks": "<script>" }]), json!({})),
        entry(&"x".repeat(5000), json!([part("all", "")]), json!({})),
    ];
    let good = entry("gut", json!([{ "kind": "photo", "id": "a.jpg", "gaps": ["calendar", "böse"], "title": "t".repeat(9000), "size": u64::MAX, "count": u32::MAX }]), json!({}));
    let all: Vec<_> = bad.into_iter().chain([good]).collect();
    let mut liar = Liar(move |_| PeerReply::Plan { entries: all.clone(), more: false }, 0);
    let got = me.look_plan(&id(1), &mut liar).unwrap();
    assert_eq!(got.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["gut"]);
    let p = &got[0].parts[0];
    assert!(p.title.len() <= 200 && p.size < u64::MAX && p.count < u32::MAX && p.gaps == ["calendar"]);
    assert!(got[0].name.chars().count() <= 80 && !got[0].name.contains('\u{7}'));

    // „Es kommen noch welche“ ohne Ende.
    let one = entry("x", json!([part("all", "")]), json!({}));
    let mut endless = Liar(move |_| PeerReply::Plan { entries: vec![one.clone(); 5000], more: true }, 0);
    assert!(me.look_plan(&id(1), &mut endless).unwrap().len() <= MAX_SHELF_ENTRIES);
    assert!(endless.1 <= 6, "{}", endless.1);
    let mut empty = Liar(|_| PeerReply::Plan { entries: vec![], more: true }, 0);
    assert_eq!((me.look_plan(&id(1), &mut empty), empty.1), (Ok(vec![]), 1));
    let mut wrong = Liar(|_| PeerReply::Ok, 0);
    assert_eq!(me.look_plan(&id(1), &mut wrong), Err(PeerError::Io));
    let mut old = Liar(|_| PeerReply::Refused { code: "bad_message".into() }, 0);
    assert_eq!(me.look_plan(&id(1), &mut old), Err(PeerError::NeedsUpdate));
    assert_eq!(me.look(&id(1), "albums", 0, &mut old), Err(PeerError::NeedsUpdate));

    let album = |i: &str, size: u64| ShelfPhoto { id: i.into(), size, count: u32::MAX, ..ShelfPhoto::default() };
    let list: Vec<_> = [("a-1", 5), ("a-1", 5), ("alle", 5), ("erinnerungen", 5), ("a:b", 5), ("../x", 5), ("a-2", 0), ("a-3", u64::MAX)].map(|(i, s)| album(i, s)).into();
    let mut liar = Liar(move |_| PeerReply::Shelf { list: list.clone(), total: u32::MAX }, 0);
    let (got, _) = me.look(&id(1), "albums", 0, &mut liar).unwrap();
    assert_eq!(got.iter().map(|p| (p.id.as_str(), p.count)).collect::<Vec<_>>(), [("a-1", 100_000)]);
}

#[test]
fn plan_and_albums_need_the_switch_and_only_answer_to_a_look() {
    let net = pair();
    let ask = |kind: &str, what: &str, more: serde_json::Value| {
        let mut m = json!({ "type": kind, "what": what });
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        net.ask(0, 1, serde_json::from_value(m).unwrap())
    };
    assert!(matches!(ask("look", "plan", json!({ "page": u32::MAX })), PeerReply::Plan { more: false, .. }));
    assert!(matches!(ask("look", "album:../../x", json!({ "page": u32::MAX })), PeerReply::Shelf { .. }));
    for what in ["plan", "albums", "album:a-1"] {
        assert!(refused(&ask("open", what, json!({ "id": "a-1" })), "bad_message"), "{what}");
        assert!(refused(&ask("peek", what, json!({ "ids": ["a-1"] })), "bad_message"), "{what}");
        assert!(refused(&ask("piece", what, json!({ "id": "a-1", "sha256": "", "offset": 0 })), "bad_message"), "{what}");
    }
    *net.devices[1].host.look.lock().unwrap() = Some(false);
    for what in ["plan", "albums", "album:a-1"] {
        assert!(refused(&ask("look", what, json!({ "page": 0 })), "closed"), "{what}");
    }
}
