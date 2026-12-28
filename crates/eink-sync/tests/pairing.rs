//! Koppeln, Beitritt und der Umschlag, auch gegen Angreifer im Netz.

use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use std::time::Duration;

use eink_core::*;
use eink_sync::*;
use serde_json::json;

mod common;
use common::*;

fn doc(v: u64) -> Doc {
    json!({ "v": v, "hist": [] })
}

/// Zwei fremde Rahmen mit eigenen Inhalten; 0 zeigt den Code, 1 fragt an.
fn strangers() -> Arc<Net> {
    let net = Net::new(2, 5);
    for i in 0..2 {
        let h = &net.devices[i].host;
        let base = 100 * (i as u64 + 1);
        for (n, key) in ["design/a", "plan", "active", "album/x"].iter().enumerate() {
            h.put(key, doc(base + n as u64));
        }
        h.put(&format!("design/nur{i}"), doc(base + 10));
        h.put("settings", json!({ "a": doc(base + 5), "b": doc(base + 5) }));
        h.put("hass", json!({ "base_url": "", "token": "" }));
        h.put("override", json!({ "over": { "show": { "hold": true } }, "set_at": null }));
        h.put_photo("gleich.jpg", format!("anderes Bild {i}").as_bytes(), doc(base + 11));
        h.put_photo(&format!("eigen{i}.jpg"), format!("Bild {i}").as_bytes(), doc(base + 12));
        net.start(i);
    }
    net.devices[1].host.put("hass", json!({ "base_url": "http://ha", "token": "t" }));
    net
}

fn ask(net: &Arc<Net>) -> Arc<Node> {
    let b = net.node(1).unwrap();
    let to = net.devices[0].host.id.clone();
    net.node(0).unwrap().allow(true);
    // Der Testlink kennt nur Kennungen, `:80` hängt das Koppeln an.
    let r = b.pair(&to, false, &mut PortLink(net.link(1))).unwrap();
    assert!(matches!(r, Pairing::Waiting { .. }));
    b
}

struct PortLink(TestLink);
impl PeerLink for PortLink {
    fn post(&mut self, a: &str, p: &str, f: Option<&str>, b: &[u8], l: Duration) -> Result<Vec<u8>, LinkError> {
        self.0.post(a.trim_end_matches(":80"), p, f, b, l)
    }
    fn hello(&mut self, a: &str) -> Result<FrameCard, LinkError> {
        self.0.hello(a.trim_end_matches(":80"))
    }
}

fn code(net: &Net) -> String {
    net.devices[0].host.code.lock().unwrap().clone().expect("Code auf dem Display")
}

fn coupled() -> Arc<Net> {
    let net = strangers();
    let b = ask(&net);
    let r = b.pair_code(&code(&net), &mut PortLink(net.link(1))).unwrap();
    let Pairing::Choose { id: _, mine, theirs, name } = r else { panic!("{r:?}") };
    let theirs = theirs.expect("Anzahl bekannt");
    assert_eq!((mine.pages, mine.photos, theirs.pages, theirs.photos), (2, 2, 2, 2));
    assert_eq!(name, "Rahmen 0");
    assert!(net.devices[0].host.code.lock().unwrap().is_none(), "Display zeigt wieder das Bild");
    net
}

fn work(net: &Arc<Net>, i: usize) {
    if let Some(n) = net.node(i) {
        net.guard(i, || n.work(&mut PortLink(net.link(i)), &mut NoFinder));
    }
}

fn run_until_same(net: &Arc<Net>) {
    for _ in 0..60 {
        for i in 0..2 {
            if net.node(i).is_none() {
                net.start(i);
            }
            work(net, i);
        }
        net.advance(5000);
        let (Some(a), Some(b)) = (net.node(0), net.node(1)) else { continue };
        if a.frames().peers.len() == 1 && b.frames().peers.len() == 1 && a.digest() == b.digest() {
            return;
        }
    }
    panic!("nicht gleich geworden: {:?} {:?}", net.node(0).unwrap().frames(), net.node(1).unwrap().frames());
}

/// `winner` behält alles; vom anderen bleiben Fotos und der Zugang.
fn check_joined(net: &Net, winner: usize, before: &Disk) {
    let loser = 1 - winner;
    let (w, l) = (net.devices[winner].host.disk().clone(), net.devices[loser].host.disk().clone());
    assert_eq!(w.docs, l.docs);
    assert_eq!(w.files, l.files);
    for (k, d) in &before.docs {
        if k == "override" {
            assert!(w.docs[k]["over"].is_null(), "Pause endet auf beiden");
        } else if k == "hass" && winner == 0 {
            assert_eq!(w.docs[k]["token"], "t", "Zugang bleibt erhalten");
        } else {
            assert_eq!(&w.docs[k], d, "{k} des Gewinners unverändert");
        }
    }
    assert!(!w.docs.contains_key(&format!("design/nur{loser}")), "eigene Seiten weichen");
    let all: Vec<&Vec<u8>> = w.files.values().collect();
    for i in 0..2 {
        assert!(all.contains(&&format!("anderes Bild {i}").into_bytes()));
        assert!(all.contains(&&format!("Bild {i}").into_bytes()));
    }
    let album = &w.docs[&format!("album/von-{}", net.devices[loser].host.id)];
    assert_eq!(album["name"], format!("Von Rahmen {loser}"));
    assert_eq!(album["photos"].as_array().unwrap().len(), 2, "{album}");
    let backup = l.backup.expect("vorher gesichert");
    assert!(backup.contains_key(&format!("design/nur{loser}")));
    assert!(w.backup.is_none());
}

#[test]
fn joining_keeps_both_sets_of_photos() {
    for (keep, winner) in [(Keep::Theirs, 0), (Keep::Mine, 1)] {
        let net = coupled();
        let before = net.devices[winner].host.disk().clone();
        // Vor der Wahl wird nichts abgeglichen.
        work(&net, 0);
        work(&net, 1);
        assert_eq!(net.devices[winner].host.disk().docs, before.docs);
        net.node(1).unwrap().pair_keep(keep, &mut PortLink(net.link(1))).unwrap();
        run_until_same(&net);
        check_joined(&net, winner, &before);
        // Danach ganz normaler Gleichlauf.
        net.devices[1].host.put("plan", doc(900));
        net.node(1).unwrap().local_change(true);
        work(&net, 1);
        assert_eq!(net.devices[0].host.disk().docs["plan"]["v"], 900);
    }
}

/// Stromausfall an jeder einzelnen Schreibstelle, auf beiden Seiten.
#[test]
fn joining_survives_power_cuts_everywhere() {
    for (keep, winner) in [(Keep::Theirs, 0), (Keep::Mine, 1)] {
        for victim in 0..2 {
            let mut cut = 0;
            loop {
                let net = coupled();
                let before = net.devices[winner].host.disk().clone();
                net.devices[victim].host.fuse.store(cut, SeqCst);
                let kept = net
                    .guard(1, || net.node(1).unwrap().pair_keep(keep, &mut PortLink(net.link(1))))
                    .is_some_and(|r| r.is_ok());
                if !kept {
                    for i in 0..2 {
                        if net.node(i).is_none() {
                            net.start(i);
                        }
                    }
                    let b = net.node(1).unwrap();
                    if matches!(b.frames().pairing, Some(Pairing::Choose { .. })) {
                        b.pair_keep(keep, &mut PortLink(net.link(1))).unwrap();
                    }
                }
                run_until_same(&net);
                let survived = net.devices[victim].host.fuse.swap(-1, SeqCst) >= 0;
                check_joined(&net, winner, &before);
                if survived {
                    break;
                }
                cut += 1;
            }
            assert!(cut > 3, "{cut} Schreibstellen auf Seite {victim}");
        }
    }
}

/// Stromausfall an jeder Schreibstelle eines gewöhnlichen Übernehmens.
#[test]
fn taking_survives_power_cuts_everywhere() {
    for victim in 0..2 {
        let mut cut = 0;
        loop {
            let net = Net::new(2, 3);
            net.couple(0, 1);
            net.start(0);
            net.start(1);
            for h in [0, 1] {
                net.devices[h].host.put("plan", doc(0));
            }
            net.touch(0);
            net.touch(1);
            net.exchange(0, 1);
            let h = &net.devices[0].host;
            h.put_photo("p.jpg", b"Bild", doc(1));
            h.put("settings", json!({ "a": doc(2), "b": doc(2) }));
            h.put("plan", doc(3));
            h.put("design/a", doc(4));
            net.devices[1].host.put("plan", doc(5));
            net.touch(1);
            net.advance(10);
            net.devices[victim].host.fuse.store(cut, SeqCst);
            net.touch(0);
            for _ in 0..6 {
                for i in 0..2 {
                    if net.node(i).is_none() {
                        net.start(i);
                    }
                }
                net.advance(5000);
                net.exchange(0, 1);
                net.exchange(1, 0);
            }
            let survived = net.devices[victim].host.fuse.swap(-1, SeqCst) >= 0;
            let (a, b) = (net.devices[0].host.disk().clone(), net.devices[1].host.disk().clone());
            assert_eq!(a.docs, b.docs, "Stelle {cut}");
            assert_eq!(a.files, b.files);
            assert_eq!(a.docs["settings"], json!({ "a": doc(2), "b": doc(2) }));
            assert_eq!(a.docs["photo/p.jpg"], photo("p.jpg", doc(1)));
            assert_eq!(a.docs["design/a"], doc(4));
            // Eine der beiden Planfassungen gilt, die andere ist aufgehoben.
            let plan = a.docs["plan"]["v"].as_u64().unwrap();
            let lost: Vec<u64> = [0, 1]
                .iter()
                .flat_map(|i| net.node(*i).unwrap().frames().lost)
                .filter_map(|l| l.doc?["v"].as_u64())
                .collect();
            assert!([3, 5].contains(&plan) && lost.contains(&(8 - plan)), "Plan {plan}, verloren {lost:?}");
            if survived {
                break;
            }
            cut += 1;
        }
        // Wer nur abgibt, schreibt allein `sync.json`.
        assert!(cut >= [1, 3][victim], "{cut} Schreibstellen auf Seite {victim}");
    }
}

#[test]
fn wrong_code_three_times() {
    let net = strangers();
    let b = ask(&net);
    let mut link = PortLink(net.link(1));
    let good = code(&net);
    let bad = if good == "0000 0000" { "11111111" } else { "00000000" };
    assert_eq!(b.pair_code("123", &mut link), Err(PeerError::WrongCode { left: 3 }), "Tippfehler kostet nichts");
    assert_eq!(b.pair_code(bad, &mut link), Err(PeerError::WrongCode { left: 2 }));
    assert_eq!(b.pair_code(bad, &mut link), Err(PeerError::WrongCode { left: 1 }));
    assert_eq!(b.pair_code(bad, &mut link), Err(PeerError::WrongCode { left: 0 }));
    assert_eq!(b.pair_code(&good, &mut link), Err(PeerError::Expired), "auch der richtige gilt nicht mehr");
    assert!(net.devices[0].host.code.lock().unwrap().is_none());
    assert!(!net.node(0).unwrap().coupled() && !b.coupled());
    assert!(net.devices[0].host.disk().sync.is_none(), "nichts gespeichert");
}

#[test]
fn codes_expire_and_are_rare() {
    let net = strangers();
    let mut link = PortLink(net.link(1));
    let b = ask(&net);
    let good = code(&net);
    net.advance(10 * 60 * 1000 + 1);
    assert_eq!(b.pair_code(&good, &mut link), Err(PeerError::Expired));
    work(&net, 0);
    assert!(net.devices[0].host.code.lock().unwrap().is_none(), "Display zeigt wieder das Bild");
    for _ in 0..2 {
        ask(&net);
        b.pair_cancel(&mut link);
        assert!(net.devices[0].host.code.lock().unwrap().is_none());
    }
    let to = net.devices[0].host.id.clone();
    net.node(0).unwrap().allow(true);
    assert_eq!(b.pair(&to, false, &mut link), Err(PeerError::TooMany), "höchstens 3 je Stunde");
    net.advance(3600 * 1000);
    for _ in 0..3 {
        ask(&net);
        b.pair_cancel(&mut link);
    }
    net.advance(3600 * 1000);
    net.node(0).unwrap().allow(true);
    assert_eq!(b.pair(&to, false, &mut link), Err(PeerError::TooMany), "höchstens 6 am Tag");
    // Wer am Rahmen steht, kann ihn neu starten und gleich koppeln.
    net.start(0);
    ask(&net);
}

#[test]
fn one_code_at_a_time() {
    let net = strangers();
    ask(&net);
    let mut card = net.devices[1].host.card();
    card.id = "00000000000000ff".into();
    let start = |card: &FrameCard, pk: &str| PairRequest::Start { proto: 1, from: card.clone(), pk: pk.into() };
    let a = net.node(0).unwrap();
    assert_eq!(a.on_pair(start(&card, &"09".repeat(32))), Err(PeerError::TooMany));
    net.advance(601_000);
    a.allow(true);
    // Schlüssel, die jedes Ergebnis auf null zwingen, unbrauchbare Angaben.
    assert_eq!(a.on_pair(start(&card, &"00".repeat(32))), Err(PeerError::Unknown));
    assert_eq!(a.on_pair(start(&card, "kurz")), Err(PeerError::Unknown));
    let own = FrameCard { id: net.devices[0].host.id.clone(), ..card.clone() };
    assert_eq!(a.on_pair(start(&own, &"09".repeat(32))), Err(PeerError::Unknown), "sich selbst");
    let odd = FrameCard { id: "../../etc/passwd".into(), ..card.clone() };
    assert_eq!(a.on_pair(start(&odd, &"09".repeat(32))), Err(PeerError::Unknown));
    let old = PairRequest::Start { proto: 7, from: card, pk: "09".repeat(32) };
    assert_eq!(a.on_pair(old), Err(PeerError::NeedsUpdate));
}

/// Jemand sitzt dazwischen und verändert, was er will: Es kommt nie zu einer
/// Kopplung, auch nicht mit dem richtigen Code.
#[test]
fn tampering_with_the_exchange_fails() {
    struct Evil(PortLink, &'static str);
    impl PeerLink for Evil {
        fn post(&mut self, a: &str, p: &str, f: Option<&str>, b: &[u8], l: Duration) -> Result<Vec<u8>, LinkError> {
            let mut body: Doc = serde_json::from_slice(b).unwrap();
            let start = body["step"] == "start";
            match self.1 {
                "name_b" if start => body["from"]["name"] = "Fremd".into(),
                "id_b" if start => body["from"]["id"] = "00000000000000ee".into(),
                "pk_b" if start => body["pk"] = "09".repeat(32).into(),
                "proof_b" if !start => {
                    let p = body["proof"].as_str().unwrap().replace('a', "b").replace('1', "2");
                    body["proof"] = p.into();
                }
                _ => {}
            }
            let r = self.0.post(a, p, f, &serde_json::to_vec(&body).unwrap(), l)?;
            let mut r: Doc = serde_json::from_slice(&r).unwrap();
            match self.1 {
                "name_a" if start => r["me"]["name"] = "Fremd".into(),
                "id_a" if start => r["me"]["id"] = "00000000000000ee".into(),
                "pk_a" if start => r["pk"] = "09".repeat(32).into(),
                "session" if start => r["session"] = "00".repeat(16).into(),
                // Rollen vertauscht: der eigene Beweis zurückgespiegelt.
                "mirror" if !start => r["proof"] = body["proof"].clone(),
                "proof_a" if !start => r["proof"] = "00".repeat(32).into(),
                _ => {}
            }
            Ok(serde_json::to_vec(&r).unwrap())
        }
        fn hello(&mut self, a: &str) -> Result<FrameCard, LinkError> {
            self.0.hello(a)
        }
    }
    for what in ["name_b", "id_b", "pk_b", "proof_b", "name_a", "id_a", "pk_a", "session", "mirror", "proof_a"] {
        let net = strangers();
        let b = net.node(1).unwrap();
        let mut evil = Evil(PortLink(net.link(1)), what);
        net.node(0).unwrap().allow(true);
        b.pair(&net.devices[0].host.id, false, &mut evil).unwrap();
        let r = b.pair_code(&code(&net), &mut evil);
        assert!(r.is_err(), "{what}: {r:?}");
        assert!(!b.coupled(), "{what}");
        let a = net.node(0).unwrap();
        // Nach dem gültigen Beweis von B vertraut A bereits, gibt aber nichts her.
        assert!(!a.coupled() || ["mirror", "proof_a"].contains(&what), "{what}");
        assert!(a.frames().peers.is_empty(), "{what}");
    }
}

/// Was ein Rahmen auf eine Anfrage geantwortet hat.
fn told(key: &[u8; 32], from: &str, to: &str, request: &[u8], reply: &[u8]) -> serde_json::Value {
    let aad = [b"res", to.as_bytes(), from.as_bytes(), &request[..12]].concat();
    serde_json::from_slice(&open(key, &aad, reply).unwrap()).unwrap()
}

/// Die Kennung, die `to` in Anfragen von `from` erwartet.
fn run_of(node: &eink_sync::Node, key: &[u8; 32], from: &str, to: &str) -> String {
    let msg = json!({ "proto": 1, "digest": "", "msg": { "type": "index" } }).to_string();
    let request = seal(key, &[b"req", from.as_bytes(), to.as_bytes()].concat(), msg.as_bytes());
    let reply = told(key, from, to, &request, &node.on_message(from, &request).unwrap());
    assert_eq!(reply["reply"]["code"], "again");
    reply["run"].as_str().unwrap().to_string()
}

/// Einmal gilt, zweimal nicht; eine liegen gebliebene Nachricht verfällt, und
/// nichts davon ändert Adresse oder „zuletzt gehört“.
#[test]
fn a_message_counts_once_and_not_for_long() {
    let net = Net::new(2, 1);
    net.couple(0, 1);
    net.start(0);
    net.start(1);
    let (a, b) = (net.devices[0].host.id.clone(), net.devices[1].host.id.clone());
    let (node, key) = (net.node(0).unwrap(), [0x11; 32]);
    let send = |run: &str, addr: &str, kind: &str| {
        let msg = json!({ "proto": 1, "digest": "", "addr": addr, "run": run, "msg": { "type": kind } }).to_string();
        seal(&key, &[b"req", b.as_bytes(), a.as_bytes()].concat(), msg.as_bytes())
    };
    let code = |m: &[u8]| told(&key, &b, &a, m, &node.on_message(&b, m).unwrap())["reply"]["code"].clone();
    let run = run_of(&node, &key, &b, &a);
    let index = send(&run, "", "index");
    assert!(code(&index).is_null());
    assert_eq!(code(&index), "again");
    let bye = send(&run, "", "bye");
    net.advance(601_000);
    assert_eq!(code(&bye), "again");
    assert!(node.coupled(), "ein altes Tschüss trennt nicht");
    let before = serde_json::to_string(&node.frames()).unwrap();
    assert_eq!(code(&send(&run, "10.9.9.9:80", "index")), "again");
    assert_eq!(serde_json::to_string(&node.frames()).unwrap(), before);
    let run = run_of(&node, &key, &b, &a);
    assert!(code(&send(&run, "", "bye")).is_null());
    assert!(!node.coupled());
}

#[test]
fn envelopes_bind_sender_receiver_and_request() {
    let net = Net::new(3, 1);
    net.couple(0, 1);
    net.couple(1, 2);
    for i in 0..3 {
        net.start(i);
    }
    let (a, b) = (net.devices[0].host.id.clone(), net.devices[1].host.id.clone());
    let node = net.node(1).unwrap();
    let key = [0x11; 32];
    let aad = |x: &str, y: &str| [b"req", x.as_bytes(), y.as_bytes()].concat();
    let run = run_of(&node, &key, &a, &b);
    let msg = json!({ "proto": 1, "digest": "", "run": run, "msg": { "type": "index" } }).to_string();
    let good = seal(&key, &aad(&a, &b), msg.as_bytes());
    let reply = node.on_message(&a, &good).unwrap();

    // Antwort passt nur zu dieser Anfrage und nur in dieser Richtung.
    let res = |x: &str, y: &str, n: &[u8]| [b"res", x.as_bytes(), y.as_bytes(), &n[..12]].concat();
    assert!(open(&key, &res(&b, &a, &good), &reply).is_some());
    let other = seal(&key, &aad(&a, &b), msg.as_bytes());
    assert!(open(&key, &res(&b, &a, &other), &reply).is_none(), "alte Antwort auf neue Anfrage");
    assert!(open(&key, &res(&a, &b, &good), &reply).is_none(), "vertauschte Rollen");
    assert!(open(&key, &aad(&a, &b), &reply).is_none(), "Antwort als Anfrage");

    // Einheitlich "unbekannt", egal warum.
    let c = net.devices[2].host.id.clone();
    let stranger = "00000000000000ff";
    assert_eq!(node.on_message(&c, &good), Err(PeerError::Unknown), "Anfrage unter fremdem Namen");
    assert_eq!(node.on_message(stranger, &good), Err(PeerError::Unknown));
    assert_eq!(node.on_message(&a, &seal(&[0x12; 32], &aad(&a, &b), msg.as_bytes())), Err(PeerError::Unknown));
    assert_eq!(node.on_message(&a, &seal(&key, &aad(&b, &a), msg.as_bytes())), Err(PeerError::Unknown));
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1;
        assert_eq!(node.on_message(&a, &bad), Err(PeerError::Unknown), "Byte {i}");
        assert_eq!(node.on_message(&a, &good[..i]), Err(PeerError::Unknown), "Länge {i}");
    }
}

/// Mitgeschnittene Nachrichten noch einmal gesendet ändern nichts.
#[test]
fn replayed_messages_have_no_effect() {
    struct Tape(PortLink, Vec<Vec<u8>>);
    impl PeerLink for Tape {
        fn post(&mut self, a: &str, p: &str, f: Option<&str>, b: &[u8], l: Duration) -> Result<Vec<u8>, LinkError> {
            if p.ends_with("/x") {
                self.1.push(b.to_vec());
            }
            self.0.post(a, p, f, b, l)
        }
        fn hello(&mut self, a: &str) -> Result<FrameCard, LinkError> {
            self.0.hello(a)
        }
    }
    let net = coupled();
    let (a, b) = (net.node(0).unwrap(), net.node(1).unwrap());
    let mut tape = Tape(PortLink(net.link(1)), Vec::new());
    // Dazu gehört "Übernimm meine Inhalte", das gefährlichste von allen.
    b.pair_keep(Keep::Mine, &mut tape).unwrap();
    run_until_same(&net);
    let to = net.devices[0].host.id.clone();
    for v in [500, 501, 502] {
        net.devices[1].host.put("plan", doc(v));
        net.devices[1].host.put("design/neu", doc(v));
        assert_eq!(b.exchange(&to, &mut tape), Outcome::Same);
        net.advance(1000);
    }
    net.devices[0].host.put("design/nur-hier", doc(600));
    net.touch(0);
    work(&net, 0);
    let before = net.devices[0].host.disk().clone();
    let from = net.devices[1].host.id.clone();
    let key: [u8; 32] = {
        let disk = net.devices[0].host.disk();
        let file: SyncFile = serde_json::from_slice(disk.sync.as_ref().unwrap()).unwrap();
        unhex(&file.peers[0].key).unwrap()
    };
    for m in &tape.1 {
        let reply = a.on_message(&from, m).unwrap();
        assert_eq!(told(&key, &from, &to, m, &reply)["reply"]["code"], "again");
        work(&net, 0);
    }
    assert!(tape.1.len() >= 4);
    assert_eq!(net.devices[0].host.disk().docs, before.docs);
    assert!(a.frames().pairing.is_none());

    // Alt auch nach neuem Koppeln: Der Schlüssel ist ein anderer.
    b.unpair(&to, &mut tape);
    assert!(!a.coupled() && !b.coupled());
    assert_eq!(a.on_message(&from, &tape.1[0]), Err(PeerError::Unknown));
    assert_eq!(net.devices[0].host.disk().docs, before.docs, "Trennen löscht nichts");
}

#[test]
fn secrets_stay_out_of_debug_output() {
    let net = coupled();
    let file: SyncFile = serde_json::from_slice(net.devices[0].host.disk().sync.as_ref().unwrap()).unwrap();
    let key = file.peers[0].key.clone();
    assert_eq!(key.len(), 64);
    assert!(!format!("{file:?}").contains(&key));
    let item = Item {
        key: "hass".into(),
        stamp: Stamp::default(),
        past: Default::default(),
        doc: Some(json!({ "token": "streng-geheim" })),
        blob: None,
    };
    assert!(!format!("{item:?}").contains("geheim"));
}

#[test]
fn no_space_changes_nothing() {
    let net = coupled();
    let before = net.devices[1].host.disk().docs.clone();
    net.devices[1].host.free.store(1 << 20, SeqCst);
    let b = net.node(1).unwrap();
    assert_eq!(b.pair_keep(Keep::Theirs, &mut PortLink(net.link(1))), Err(PeerError::NoSpace));
    net.devices[0].host.free.store(1 << 20, SeqCst);
    assert_eq!(b.pair_keep(Keep::Mine, &mut PortLink(net.link(1))), Err(PeerError::NoSpace));
    assert_eq!(net.devices[1].host.disk().docs, before);
}

/// "Übernimm meine Inhalte" gilt nur direkt nach dem Koppeln.
#[test]
fn adopt_is_refused_later() {
    let net = Net::new(2, 1);
    net.couple(0, 1);
    net.devices[0].host.put("design/a", doc(1));
    net.start(0);
    net.start(1);
    let (a, b) = (net.devices[0].host.id.clone(), net.devices[1].host.id.clone());
    let aad = [b"req", b.as_bytes(), a.as_bytes()].concat();
    let node = net.node(0).unwrap();
    let run = run_of(&node, &[0x11; 32], &b, &a);
    let msg = json!({ "proto": 1, "digest": "", "run": run, "msg": { "type": "adopt" } }).to_string();
    let request = seal(&[0x11; 32], &aad, msg.as_bytes());
    let reply = node.on_message(&b, &request).unwrap();
    assert_eq!(told(&[0x11; 32], &b, &a, &request, &reply)["reply"]["code"], "late");
    assert!(node.frames().pairing.is_none());
    work(&net, 0);
    assert!(net.devices[0].host.disk().docs.contains_key("design/a"));
}

#[test]
fn only_someone_who_was_let_in_gets_a_code() {
    let net = strangers();
    let (a, b) = (net.node(0).unwrap(), net.node(1).unwrap());
    let to = net.devices[0].host.id.clone();
    let mut link = PortLink(net.link(1));
    let dark = || net.devices[0].host.code.lock().unwrap().is_none();
    let card = net.devices[1].host.card();
    let start = PairRequest::Start { proto: 1, from: card, pk: "09".repeat(32) };
    assert_eq!(a.on_pair(start.clone()), Err(PeerError::NotAllowed));
    assert!(dark());
    assert_eq!((a.allow(true), a.frames().allowed_s), (600, 600));
    net.advance(599_000);
    assert_eq!(a.frames().allowed_s, 1);
    net.advance(1_000);
    assert_eq!((a.frames().allowed_s, a.on_pair(start.clone())), (0, Err(PeerError::NotAllowed)));
    // Zurückgenommen gilt auch ein schon gezeigter Code nicht mehr.
    ask(&net);
    let shown = code(&net);
    a.allow(false);
    assert!(dark());
    assert_eq!(b.pair_code(&shown, &mut link), Err(PeerError::Expired));
    // Ein neues Passwort schließt die Tür ebenso.
    ask(&net);
    a.renew();
    assert!(dark());
    assert_eq!(a.on_pair(start.clone()), Err(PeerError::NotAllowed));
    // Einmal erlaubt ist ein Rahmen, nicht mehrere.
    ask(&net);
    b.pair_code(&code(&net), &mut link).unwrap();
    assert_eq!((a.frames().allowed_s, a.on_pair(start)), (0, Err(PeerError::NotAllowed)));
    let _ = to;
}

fn keys(net: &Net, i: usize) -> Vec<serde_json::Value> {
    let f: serde_json::Value = serde_json::from_slice(net.devices[i].host.disk().sync.as_ref().unwrap()).unwrap();
    f["peers"].as_array().unwrap().clone()
}

/// Kopplung aus der Zeit vor den Schlüsselwechseln.
fn old_pair() -> Arc<Net> {
    let net = Net::new(3, 9);
    net.couple(0, 1);
    net.couple(0, 2);
    net.couple(1, 2);
    for i in 0..3 {
        let host = &net.devices[i].host;
        let mut f: serde_json::Value = serde_json::from_slice(host.disk().sync.as_ref().unwrap()).unwrap();
        for p in f["peers"].as_array_mut().unwrap() {
            ["renew", "pending", "mine"].iter().for_each(|k| drop(p.as_object_mut().unwrap().remove(*k)));
        }
        host.disk().sync = Some(serde_json::to_vec(&f).unwrap());
        net.start(i);
    }
    net
}

#[test]
fn a_new_password_or_a_parting_changes_the_keys() {
    let net = old_pair();
    let old = json!("11".repeat(32));
    assert_eq!(net.exchange(0, 1), Some(Outcome::Same), "bestehende Kopplungen gelten weiter");
    assert!(keys(&net, 0).iter().all(|p| p["key"] == old));
    net.node(0).unwrap().renew();
    assert_eq!(net.exchange(0, 1), Some(Outcome::Same));
    let (mine, theirs) = (keys(&net, 0)[0]["key"].clone(), keys(&net, 1)[0]["key"].clone());
    assert_eq!(mine, theirs);
    assert_ne!(mine, old);
    assert!(keys(&net, 0)[0].get("pending").is_none() && keys(&net, 1)[0].get("pending").is_none());
    // Wer nur den alten Schlüssel hat, kommt nicht mehr hinein.
    let (a, id) = (net.node(0).unwrap(), net.devices[1].host.id.clone());
    let sealed = eink_sync::seal(&[0x11; 32], &eink_sync::crypto::request_aad(&id, &net.devices[0].host.id), b"{}");
    assert!(matches!(a.on_message(&id, &sealed), Err(PeerError::Unknown)));
    // Trennen von 2 erneuert den Schlüssel mit 1.
    a.unpair(&net.devices[2].host.id, &mut net.link(0));
    assert_eq!(net.exchange(0, 1), Some(Outcome::Same));
    assert_ne!(keys(&net, 0)[0]["key"], mine);
    assert_eq!(keys(&net, 0)[0]["key"], keys(&net, 1)[0]["key"]);
}

/// Stromausfall an jeder Stelle des Wechsels, auf beiden Seiten.
#[test]
fn changing_keys_survives_power_cuts() {
    use std::sync::atomic::Ordering::SeqCst;
    for who in 0..2 {
        for cut in 0..8 {
            let net = old_pair();
            net.node(0).unwrap().renew();
            net.devices[who].host.fuse.store(cut, SeqCst);
            net.exchange(0, 1);
            net.devices[who].host.fuse.store(-1, SeqCst);
            net.start(who);
            let mut last = None;
            for _ in 0..3 {
                last = (net.exchange(1, 0), net.exchange(0, 1)).into();
            }
            assert_eq!(last, Some((Some(Outcome::Same), Some(Outcome::Same))), "{who} {cut}");
            assert_eq!(keys(&net, 0)[0]["key"], keys(&net, 1)[0]["key"], "{who} {cut}");
        }
    }
}

#[test]
fn a_deadly_job_is_not_repeated_forever() {
    for (tries, done) in [(2, true), (3, false)] {
        let net = old_pair();
        net.stop(0);
        let step = json!({ "key": "design/neu", "doc": { "v": 1 }, "blob": null, "entry": null });
        net.devices[0].host.disk().journal = Some(serde_json::to_vec(&json!({ "seq": 99, "steps": [step], "tries": tries })).unwrap());
        net.start(0);
        assert_eq!(net.devices[0].host.disk().docs.contains_key("design/neu"), done, "{tries}");
    }
    // Der Versuch steht auf der Karte, bevor er beginnt.
    let net = old_pair();
    net.stop(0);
    let step = json!({ "key": "design/neu", "doc": { "v": 1 }, "blob": null, "entry": null });
    net.devices[0].host.disk().journal = Some(serde_json::to_vec(&json!({ "seq": 99, "steps": [step] })).unwrap());
    net.devices[0].host.fuse.store(1, std::sync::atomic::Ordering::SeqCst);
    net.start(0);
    let kept: serde_json::Value = serde_json::from_slice(net.devices[0].host.disk().journal.as_ref().unwrap()).unwrap();
    assert_eq!(kept["tries"], 1);
}

/// Umbenannt oder mit anderem Display: Der Partner erfährt es beim nächsten
/// Kontakt. Und wer noch nichts hat, wird auch dann gezählt, wenn ein Dritter
/// schon gleich ist.
#[test]
fn three_frames_count_and_learn_for_themselves() {
    let net = Net::new(3, 11);
    for (a, b) in [(0, 1), (0, 2), (1, 2)] {
        net.couple(a, b);
    }
    (0..3).for_each(|i| assert!(net.start(i)));
    for (a, b) in [(0, 1), (0, 2), (1, 2), (0, 1), (0, 2)] {
        assert_eq!(net.exchange(a, b), Some(Outcome::Same));
    }
    *net.devices[0].host.renamed.lock().unwrap() = Some("Neuer Name".into());
    net.devices[0].host.put("plan", doc(5));
    assert_eq!(net.exchange(0, 1), Some(Outcome::Same));
    let of = |i: usize, id: usize| {
        let f = net.node(i).unwrap().frames();
        f.peers.into_iter().find(|p| p.card.id == net.devices[id].host.id).unwrap()
    };
    assert_eq!(of(1, 0).card.name, "Neuer Name");
    assert_ne!(of(2, 0).card.name, "Neuer Name");
    net.stop(2);
    net.exchange(0, 2);
    assert_eq!((of(0, 1).waiting, of(0, 2).waiting), (0, 1), "der dritte hat den Plan noch nicht");
    net.start(2);
    assert_eq!(net.exchange(0, 2), Some(Outcome::Same));
    assert_eq!(of(0, 2).waiting, 0);
}
