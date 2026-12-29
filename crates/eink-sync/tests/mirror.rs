//! „Nur das Gezeigte“: eine Richtung, keine Berührung mit der Sammlung.

use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use std::time::Duration;

use eink_core::*;
use eink_sync::*;
use serde_json::json;

mod common;
use common::*;

/// Zwei gekoppelte Rahmen mit je eigener Seite; 0 gibt vor, 1 folgt.
fn pair() -> Arc<Net> {
    let net = Net::new(2, 7);
    net.couple(0, 1);
    for i in 0..2 {
        assert!(net.start(i));
    }
    net.node(0).unwrap().set_mirror(&id(1), false, &mut net.link(0)).unwrap();
    for (i, d) in net.devices.iter().enumerate() {
        let own = &d.host;
        own.put(&format!("design/nur{i}"), json!({ "v": i }));
        own.put_photo(&format!("nur{i}.jpg"), format!("Foto {i}").as_bytes(), json!({ "v": i }));
    }
    net
}

fn id(i: usize) -> String {
    format!("{:016x}", 0xa0 + i)
}

fn mode(net: &Net, i: usize) -> PeerMode {
    net.node(i).unwrap().frames().peers[0].mode
}

fn keys(net: &Net, i: usize) -> Vec<String> {
    net.devices[i].host.items().unwrap().into_keys().collect()
}

fn got(net: &Net, i: usize) -> Option<String> {
    net.devices[i].host.mirrored(&id(1 - i))
}

fn turn(net: &Arc<Net>, i: usize) -> Outcome {
    net.exchange(i, 1 - i).unwrap()
}

#[test]
fn only_what_is_shown_arrives_and_nothing_else_moves() {
    let net = pair();
    assert_eq!((mode(&net, 0), mode(&net, 1)), (PeerMode::Lead, PeerMode::Follow));
    let before = [keys(&net, 0), keys(&net, 1)];
    let big = vec![7u8; 700_000];
    net.devices[0].host.give("eins", &[&big]);
    assert_eq!(turn(&net, 0), Outcome::Same);
    assert_eq!(got(&net, 1).as_deref(), Some("eins"));
    assert_eq!(net.devices[1].host.mirror_bytes(&big), Some(big.clone()));
    // Dasselbe Foto in einem neuen Stand geht nicht noch einmal hinaus.
    let sent = net.bytes.load(SeqCst);
    net.devices[0].host.give("zwei", &[&big]);
    assert_eq!(turn(&net, 0), Outcome::Same);
    assert_eq!(got(&net, 1).as_deref(), Some("zwei"));
    assert!(net.bytes.load(SeqCst) - sent < 20_000);
    assert_eq!(before, [keys(&net, 0), keys(&net, 1)]);
}

/// Erreicht nur der Folgende den anderen, holt er es sich.
#[test]
fn one_way_is_enough() {
    let net = pair();
    net.up.lock().unwrap().remove(&(0, 1));
    net.devices[0].host.give("eins", &[b"Bild"]);
    assert_eq!(turn(&net, 0), Outcome::Broken);
    assert_eq!(turn(&net, 1), Outcome::Same);
    assert_eq!(got(&net, 1).as_deref(), Some("eins"));
    assert!(net.devices[1].host.mirror_bytes(b"Bild").is_some());
}

/// Mit Abrissen und Neustarts gilt immer ein ganzer Stand.
#[test]
fn cuts_and_restarts_never_leave_half_a_picture() {
    let net = pair();
    let big = vec![3u8; 1_500_000];
    net.devices[0].host.give("alt", &[b"klein"]);
    assert_eq!(turn(&net, 0), Outcome::Same);
    net.devices[0].host.give("neu", &[&big]);
    net.cut_every.store(500_000, SeqCst);
    let mut rounds = 0;
    while got(&net, 1).as_deref() != Some("neu") {
        assert_eq!(got(&net, 1).as_deref(), Some("alt"));
        assert!(net.devices[1].host.mirror_bytes(b"klein").is_some());
        net.stop(1);
        assert!(net.start(1));
        turn(&net, 0);
        rounds += 1;
        assert!(rounds < 30, "kommt nie an");
    }
    assert!(rounds > 1, "kein Abriss geprüft");
    assert_eq!(mode(&net, 1), PeerMode::Follow, "steht auch nach dem Neustart fest");
}

/// Wer folgt, liest und ändert beim Vorgebenden nichts und dreht nichts um.
#[test]
fn a_follower_cannot_reach_the_collection() {
    let net = pair();
    let host = &net.devices[0].host;
    host.give("eins", &[b"gezeigt"]);
    turn(&net, 0);
    let before = host.items().unwrap().into_iter().map(|(k, l)| (k, l.doc)).collect::<Vec<_>>();
    let ask = |from: usize, msg: PeerMsg| net.ask(from, 1 - from, msg);
    let item = Item {
        key: "design/boese".into(),
        stamp: Stamp { ms: 1, by: id(1) },
        past: Past::new(),
        doc: Some(json!({ "v": 1 })),
        blob: None,
    };
    let secret = sha(b"Foto 0");
    let shown = Shown { rev: "x".into(), doc: json!({}), blobs: vec![] };
    for msg in [
        PeerMsg::Changed { items: vec![item.clone()] },
        PeerMsg::Index,
        PeerMsg::Get { keys: vec!["design/nur0".into()] },
        PeerMsg::Blob { sha256: secret.clone(), offset: 0 },
        PeerMsg::Push { sha256: sha(b"neu"), size: 3, offset: 0, data: "bmV1".into() },
        PeerMsg::Sources { keys: vec![], fresh_since: jiff::Timestamp::UNIX_EPOCH },
        PeerMsg::Adopt,
        PeerMsg::Shown { shown: Some(shown), kept: None },
        PeerMsg::Mode { lead: id(1) },
    ] {
        let what = serde_json::to_string(&msg).unwrap();
        assert!(matches!(ask(1, msg), PeerReply::Refused { .. }), "{what}");
    }
    assert!(matches!(ask(1, PeerMsg::Blob { sha256: sha(b"gezeigt"), offset: 0 }), PeerReply::Blob { .. }));
    // Früher Gezeigtes gibt es nicht mehr.
    host.give("zwei", &[b"danach"]);
    assert!(matches!(ask(1, PeerMsg::Blob { sha256: sha(b"gezeigt"), offset: 0 }), PeerReply::Refused { .. }));
    assert_eq!(before, host.items().unwrap().into_iter().map(|(k, l)| (k, l.doc)).collect::<Vec<_>>());
    assert_eq!(mode(&net, 0), PeerMode::Lead);
    // Auch umgekehrt: Der Vorgebende bringt nur, was der andere gerade braucht.
    for msg in [PeerMsg::Index, PeerMsg::Push { sha256: sha(b"neu"), size: 3, offset: 0, data: "bmV1".into() }] {
        assert!(matches!(ask(0, msg), PeerReply::Refused { .. }));
    }
    assert_eq!(net.node(1).unwrap().set_mirror(&id(0), false, &mut net.link(1)), Err(PeerError::Chain));
    // Der Vorgebende darf die Richtung abgeben.
    net.node(0).unwrap().set_mirror(&id(1), true, &mut net.link(0)).unwrap();
    assert_eq!((mode(&net, 0), mode(&net, 1)), (PeerMode::Follow, PeerMode::Lead));
}

/// Eine ältere Fassung liest nur `sync.json`. Dort steht der Partner nicht.
#[test]
fn an_older_version_never_takes_it_for_everything() {
    let net = pair();
    let d = net.devices[1].host.disk();
    let old: SyncFile = serde_json::from_slice(d.sync.as_ref().unwrap()).unwrap();
    assert!(old.peers.is_empty());
    assert!(d.mirrors.is_some());
}

#[test]
fn no_chains_and_no_talk_without_a_new_picture() {
    let net = Net::new(3, 9);
    net.couple(0, 1);
    net.couple(1, 2);
    (0..3).for_each(|i| assert!(net.start(i)));
    net.node(0).unwrap().set_mirror(&id(1), false, &mut net.link(0)).unwrap();
    assert_eq!(net.node(1).unwrap().set_mirror(&id(2), false, &mut net.link(1)), Err(PeerError::Chain));
    assert_eq!(net.node(2).unwrap().set_mirror(&id(1), true, &mut net.link(2)), Err(PeerError::Chain));

    let net = pair();
    net.devices[0].host.give("eins", &[b"Bild"]);
    for _ in 0..4 {
        net.work(0);
        net.work(1);
    }
    let posts = net.posts.load(SeqCst);
    for _ in 0..50 {
        net.node(0).unwrap().given_changed();
        assert!(net.work(0).unwrap() > Duration::from_secs(600));
        net.work(1);
    }
    assert_eq!(net.posts.load(SeqCst), posts);
    net.devices[0].host.give("zwei", &[b"Bild"]);
    net.node(0).unwrap().given_changed();
    net.work(0);
    assert_eq!(net.posts.load(SeqCst) - posts, 1);
    assert_eq!(got(&net, 1).as_deref(), Some("zwei"));
}

/// Leitung, bei der die Nachricht ankommt oder nicht, die Antwort aber nie.
struct Deaf<'a>(&'a mut dyn PeerLink, bool);
impl PeerLink for Deaf<'_> {
    fn post(&mut self, addr: &str, path: &str, from: Option<&str>, body: &[u8], limit: Duration) -> Result<Vec<u8>, LinkError> {
        if self.1 {
            self.0.post(addr, path, from, body, limit)?;
        }
        Err(LinkError::Unreachable)
    }
    fn hello(&mut self, addr: &str) -> Result<FrameCard, LinkError> {
        self.0.hello(addr)
    }
}

/// Der andere hat schon umgestellt, die Antwort ging verloren.
#[test]
fn a_lost_answer_heals_by_itself_and_shows_until_then() {
    let switching = |net: &Arc<Net>, i: usize| net.node(i).unwrap().frames().peers[0].switching;
    let start = || {
        let net = Net::new(2, 7);
        net.couple(0, 1);
        (0..2).for_each(|i| assert!(net.start(i)));
        // Die allererste Nachricht wird immer mit „again“ beantwortet und wirkt noch nicht.
        turn(&net, 0);
        net
    };
    let lost = |net: &Arc<Net>, follow: bool, arrives: bool| {
        let mut link = net.link(0);
        let r = net.node(0).unwrap().set_mirror(&id(1), follow, &mut Deaf(&mut link, arrives));
        assert_eq!(r, Err(PeerError::Unreachable));
    };
    for (follow, mine, theirs) in [(false, PeerMode::Lead, PeerMode::Follow), (true, PeerMode::Follow, PeerMode::Lead)] {
        let net = start();
        lost(&net, follow, true);
        assert_eq!((mode(&net, 0), mode(&net, 1), switching(&net, 0)), (PeerMode::All, theirs, Some(mine)));
        assert!(net.start(0), "Neustart dazwischen");
        assert_eq!(switching(&net, 0), Some(mine));
        turn(&net, 0);
        assert_eq!((mode(&net, 0), mode(&net, 1), switching(&net, 0)), (mine, theirs, None));
    }
    // Kam gar nichts an, bleibt alles beim Alten und der Hinweis verschwindet.
    let net = start();
    lost(&net, false, false);
    turn(&net, 0);
    assert_eq!((mode(&net, 0), mode(&net, 1), switching(&net, 0)), (PeerMode::All, PeerMode::All, None));
    // Auch beim Umdrehen.
    let net = pair();
    lost(&net, true, true);
    assert_eq!((mode(&net, 0), mode(&net, 1)), (PeerMode::Lead, PeerMode::Lead));
    turn(&net, 0);
    assert_eq!((mode(&net, 0), mode(&net, 1), switching(&net, 0)), (PeerMode::Follow, PeerMode::Lead, None));
}

/// Beenden und Wiederaufnehmen macht der Folgende allein, auch ohne Verbindung.
#[test]
fn a_follower_stops_and_resumes_without_the_other() {
    let net = pair();
    net.devices[0].host.give("eins", &[b"eins"]);
    turn(&net, 0);
    let node = |i: usize| net.node(i).unwrap();
    let paused = |i: usize| node(i).frames().peers[0].paused;
    assert_eq!(node(0).set_paused(&id(1), true), Err(PeerError::NotFollowing), "wer vorgibt, folgt nicht");
    assert_eq!(node(1).set_paused(&id(7), true), Err(PeerError::NotFound));
    net.up.lock().unwrap().clear();
    assert_eq!(node(1).set_paused(&id(0), true), Ok(()));
    assert_eq!((paused(1), node(1).leader(), mode(&net, 1)), (true, None, PeerMode::Follow));
    net.stop(1);
    assert!(net.start(1));
    assert!(paused(1), "auch nach dem Neustart");
    net.up.lock().unwrap().extend([(0, 1), (1, 0)]);
    net.devices[0].host.give("zwei", &[b"zwei"]);
    turn(&net, 0);
    turn(&net, 1);
    assert_eq!(got(&net, 1).as_deref(), Some("eins"), "Neues kommt nicht mehr an");
    assert_eq!(mode(&net, 0), PeerMode::Lead, "der andere bleibt verbunden");
    assert_eq!(node(1).set_paused(&id(0), false), Ok(()));
    assert_eq!(node(1).leader(), Some(id(0)));
    turn(&net, 1);
    assert_eq!(got(&net, 1).as_deref(), Some("zwei"));
}

/// Der Folgende erreicht den Vorgebenden nie von selbst, nur umgekehrt.
#[test]
fn the_leader_learns_of_the_end_and_brings_the_picture_back_soon() {
    let net = pair();
    net.devices[0].host.give("eins", &[b"eins"]);
    let node = |i: usize| net.node(i).unwrap();
    let ended = |i: usize| node(i).frames().peers[0].ended;
    turn(&net, 0);
    assert_eq!((got(&net, 1).as_deref(), ended(0)), (Some("eins"), false));
    net.up.lock().unwrap().remove(&(1, 0));

    node(1).set_paused(&id(0), true).unwrap();
    net.work(1);
    net.devices[0].host.give("zwei", &[b"zwei"]);
    node(0).given_changed();
    net.work(0);
    assert!(ended(0) && !ended(1), "nur der Vorgebende meldet es");
    assert_eq!(got(&net, 1).as_deref(), Some("eins"));

    node(1).set_paused(&id(0), false).unwrap();
    net.work(1);
    assert_eq!(got(&net, 1).as_deref(), Some("eins"), "die Gegenprobe: er kommt selbst nicht heran");
    net.advance(301_000);
    net.work(0);
    assert_eq!((got(&net, 1).as_deref(), ended(0)), (Some("zwei"), false));
}

/// Erreicht der Folgende den anderen, erfährt der es sofort.
#[test]
fn the_end_is_told_at_once_when_the_other_can_be_reached() {
    let net = pair();
    let node = |i: usize| net.node(i).unwrap();
    net.devices[0].host.give("eins", &[b"eins"]);
    turn(&net, 0);
    node(1).set_paused(&id(0), true).unwrap();
    net.work(1);
    assert!(node(0).frames().peers[0].ended);
    net.devices[0].host.give("zwei", &[b"zwei"]);
    node(1).set_paused(&id(0), false).unwrap();
    net.work(1);
    assert!(!node(0).frames().peers[0].ended);
    assert_eq!(got(&net, 1).as_deref(), Some("zwei"));
}

fn apart(net: &Net, i: usize) -> (bool, bool, bool) {
    let p = net.node(i).unwrap().frames().peers.remove(0);
    (p.apart, p.paused, p.ended)
}

/// Jeder zeigt seins: Nie steht dabei das Bild des anderen auf dem Display,
/// beide wissen es, auch nach einem Neustart, und von hier geht jede Richtung.
#[test]
fn each_shows_its_own_and_either_may_start_sharing() {
    let net = pair();
    net.devices[0].host.give("eins", &[b"Bild"]);
    let b = net.node(1).unwrap();
    b.set_apart(&id(0), &mut net.link(1)).unwrap();
    for i in [1, 0, 1] {
        turn(&net, i);
    }
    assert_eq!(got(&net, 1), None);
    assert_eq!((apart(&net, 0), apart(&net, 1)), ((true, false, false), (true, false, false)));
    net.stop(1);
    assert!(net.start(1));
    turn(&net, 1);
    assert_eq!((apart(&net, 1), got(&net, 1)), ((true, false, false), None));
    // Auch wer bisher als Folgender geführt wird, darf vorgeben.
    net.node(1).unwrap().set_mirror(&id(0), false, &mut net.link(1)).unwrap();
    assert_eq!((mode(&net, 0), mode(&net, 1)), (PeerMode::Follow, PeerMode::Lead));
    net.devices[1].host.give("zwei", &[b"Neu"]);
    turn(&net, 1);
    assert_eq!(got(&net, 0).as_deref(), Some("zwei"));
    // Danach gilt der alte Schutz wieder: Wer folgt, dreht nichts um.
    let r = net.node(0).unwrap().set_mirror(&id(1), false, &mut net.link(0));
    assert_eq!(r, Err(eink_core::PeerError::Chain));
}

/// Geht die Antwort verloren, darf daraus kein echtes Folgen werden.
#[test]
fn a_lost_answer_still_ends_with_each_showing_its_own() {
    let net = Net::new(2, 9);
    net.couple(0, 1);
    for i in 0..2 {
        assert!(net.start(i));
    }
    net.devices[0].host.give("eins", &[b"Bild"]);
    turn(&net, 1);
    let mut link = net.link(1);
    assert!(net.node(1).unwrap().set_apart(&id(0), &mut Deaf(&mut link, true)).is_err());
    assert!(net.start(1), "Neustart dazwischen");
    turn(&net, 1);
    assert_eq!((mode(&net, 1), got(&net, 1)), (PeerMode::Follow, None));
    for i in [0, 1, 0] {
        turn(&net, i);
    }
    assert_eq!((apart(&net, 0).0, apart(&net, 1).0, got(&net, 1)), (true, true, None));
}

/// Während eines Kontakts stellt jemand um: Der nächste folgt sofort, nicht erst nach Stunden.
#[test]
fn a_change_during_a_contact_is_told_right_away() {
    struct Between(TestLink, Option<Arc<Net>>);
    impl PeerLink for Between {
        fn post(&mut self, addr: &str, path: &str, from: Option<&str>, body: &[u8], limit: Duration) -> Result<Vec<u8>, LinkError> {
            let r = self.0.post(addr, path, from, body, limit);
            if let Some(net) = self.1.take() {
                net.node(1).unwrap().set_apart(&id(0), &mut net.link(1)).unwrap();
            }
            r
        }
        fn hello(&mut self, addr: &str) -> Result<FrameCard, LinkError> {
            self.0.hello(addr)
        }
    }
    let net = pair();
    let b = net.node(1).unwrap();
    b.work(&mut net.link(1), &mut NoFinder);
    b.contact();
    let mut link = Between(TestLink { net: net.clone(), from: 1 }, Some(net.clone()));
    let next = b.work(&mut link, &mut NoFinder);
    assert_eq!((apart(&net, 0).0, apart(&net, 1).0), (false, true));
    assert_eq!(next, Some(Duration::ZERO));
    let next = b.work(&mut link, &mut NoFinder);
    assert!(apart(&net, 0).0);
    assert!(next > Some(Duration::from_secs(60)), "danach ist Ruhe: {next:?}");
}
