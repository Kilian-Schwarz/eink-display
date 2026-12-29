//! Der Weg über den Server: gleich verlustfrei wie im WLAN, und ein böser
//! Server kann nichts lesen, fälschen, wiederholen oder verspätet abliefern.

use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eink_core::*;
use eink_sync::*;
use serde_json::json;

mod common;
use common::*;

/// Was der Server mit Anfrage und Antwort macht.
type Tut = Box<dyn FnMut(&Node, &str, &[u8]) -> Option<Vec<u8>> + Send>;

struct FarLink {
    direct: TestLink,
    net: Arc<Net>,
    from: usize,
    lost: bool,
    server: Tut,
    seen: Arc<Mutex<Vec<Vec<u8>>>>,
}

fn honest() -> Tut {
    Box::new(|n, from, b| n.on_message_far(from, b).ok())
}

impl FarLink {
    fn new(net: &Arc<Net>, from: usize, server: Tut) -> Self {
        FarLink { direct: net.link(from), net: net.clone(), from, lost: false, server, seen: Arc::default() }
    }
}

impl PeerLink for FarLink {
    fn post(&mut self, addr: &str, path: &str, from: Option<&str>, body: &[u8], limit: Duration) -> Result<Vec<u8>, LinkError> {
        let r = self.direct.post(addr, path, from, body, limit);
        self.lost = r.is_err();
        r
    }
    fn hello(&mut self, addr: &str) -> Result<FrameCard, LinkError> {
        self.direct.hello(addr)
    }
    fn far(&self, _: &str) -> bool {
        self.lost
    }
    fn post_far(&mut self, _: &str, body: &[u8], _: Duration) -> Result<Vec<u8>, LinkError> {
        let node = self.net.node(1 - self.from).ok_or(LinkError::Unreachable)?;
        self.seen.lock().unwrap().push(body.to_vec());
        let back = (self.server)(&node, &id(self.from), body).ok_or(LinkError::Unreachable)?;
        self.seen.lock().unwrap().push(back.clone());
        Ok(back)
    }
}

fn id(i: usize) -> String {
    format!("{:016x}", 0xa0 + i)
}

fn apart() -> Arc<Net> {
    let net = Net::new(2, 7);
    net.couple(0, 1);
    assert!(net.start(0) && net.start(1));
    net.up.lock().unwrap().clear();
    net
}

fn has(net: &Net, i: usize, key: &str) -> bool {
    net.devices[i].host.items().unwrap().contains_key(key)
}

fn turn(net: &Arc<Net>, link: &mut FarLink) -> Outcome {
    net.node(link.from).unwrap().exchange(&id(1 - link.from), link)
}

fn way(net: &Net, i: usize) -> Option<Way> {
    net.node(i).unwrap().frames().peers[0].way
}

#[test]
fn both_directions_cross_and_direct_comes_back() {
    let net = apart();
    net.devices[0].host.put("design/a", json!({ "v": 1 }));
    net.devices[0].host.put_photo("see.jpg", &vec![7; 600 << 10], json!({ "v": 1 }));
    net.devices[1].host.put("design/b", json!({ "v": 2 }));
    let mut l = FarLink::new(&net, 0, honest());
    assert_eq!(turn(&net, &mut l), Outcome::Same);
    assert!(has(&net, 1, "design/a") && has(&net, 0, "design/b"));
    assert_eq!((way(&net, 0), way(&net, 1)), (Some(Way::Internet), Some(Way::Internet)));
    let photo = sha(&vec![7; 600 << 10]);
    assert!(net.devices[1].host.items().unwrap().values().any(|i| i.blob.as_ref().is_some_and(|b| std::fs::read(&b.path).is_ok_and(|b| sha(&b) == photo))));

    // Wieder im selben WLAN: ab da direkt, nichts wird noch einmal übertragen.
    net.up.lock().unwrap().extend([(0, 1), (1, 0)]);
    l.lost = false;
    let (far, bytes) = (l.seen.lock().unwrap().len(), net.bytes.load(SeqCst));
    assert_eq!(turn(&net, &mut l), Outcome::Same);
    assert_eq!((l.seen.lock().unwrap().len(), way(&net, 0)), (far, Some(Way::Wifi)));
    assert!(net.bytes.load(SeqCst) - bytes < 20_000);
}

#[test]
fn what_is_only_for_home_waits_for_the_home_network() {
    let net = apart();
    net.devices[0].host.put("design/wetter", json!({ "v": 1 }));
    net.devices[0].host.put("design/kalender", json!({ "adresse": "geheim" }));
    net.devices[1].host.put("design/tuer", json!({ "code": "geheim" }));
    let mut l = FarLink::new(&net, 0, honest());
    assert_eq!(turn(&net, &mut l), Outcome::Same);
    assert!(has(&net, 1, "design/wetter") && !has(&net, 1, "design/kalender") && !has(&net, 0, "design/tuer"));
    assert_eq!(net.node(0).unwrap().frames().peers[0].held, 2);
    // Auch in der anderen Richtung und auf ausdrückliche Nachfrage nicht.
    net.advance(5_000);
    let mut back = FarLink::new(&net, 1, honest());
    assert_eq!(turn(&net, &mut back), Outcome::Same);
    assert!(!has(&net, 1, "design/kalender") && !has(&net, 0, "design/tuer"));

    net.up.lock().unwrap().extend([(0, 1), (1, 0)]);
    l.lost = false;
    assert_eq!(turn(&net, &mut l), Outcome::Same);
    assert!(has(&net, 1, "design/kalender") && has(&net, 0, "design/tuer"));
    assert_eq!(net.node(0).unwrap().frames().peers[0].held, 0);
}

#[test]
fn the_server_reads_nothing_and_every_changed_byte_is_noticed() {
    let net = apart();
    net.devices[0].host.put("design/klartext", json!({ "v": "Sommerfest" }));
    let mut l = FarLink::new(&net, 0, honest());
    assert_eq!(turn(&net, &mut l), Outcome::Same);
    for b in l.seen.lock().unwrap().iter() {
        let s = String::from_utf8_lossy(b);
        assert!(!s.contains("Sommerfest") && !s.contains("klartext") && !s.contains("proto"));
    }
    net.devices[0].host.put("design/neu", json!({ "v": 1 }));
    let mut n = 0;
    let request = Box::new(move |node: &Node, from: &str, b: &[u8]| {
        n += 1;
        let mut b = b.to_vec();
        let at = n * 37 % b.len();
        b[at] ^= 1;
        node.on_message_far(from, &b).ok()
    });
    assert_eq!(turn(&net, &mut FarLink::new(&net, 0, request)), Outcome::Broken);
    let reply = Box::new(|node: &Node, from: &str, b: &[u8]| {
        let mut r = node.on_message_far(from, b).ok()?;
        *r.last_mut()? ^= 1;
        Some(r)
    });
    assert_eq!(turn(&net, &mut FarLink::new(&net, 0, reply)), Outcome::Broken);
    // Spiegeln: die eigene Anfrage als Antwort.
    let mirror = Box::new(|_: &Node, _: &str, b: &[u8]| Some(b.to_vec()));
    assert_eq!(turn(&net, &mut FarLink::new(&net, 0, mirror)), Outcome::Broken);
    // Danach geht es ohne Schaden weiter.
    assert_eq!(turn(&net, &mut FarLink::new(&net, 0, honest())), Outcome::Same);
    assert!(has(&net, 1, "design/neu"));
}

#[test]
fn a_kept_back_message_is_worthless_later_and_on_the_other_way() {
    let net = apart();
    net.devices[0].host.put("design/a", json!({ "v": 1 }));
    let kept: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let k = kept.clone();
    let hold = Box::new(move |node: &Node, from: &str, b: &[u8]| {
        // Beim ersten Mal erfährt der Rahmen die Kennung, danach verschwindet alles.
        let mut k = k.lock().unwrap();
        k.push(b.to_vec());
        (k.len() == 1).then(|| node.on_message_far(from, b).ok())?
    });
    assert_eq!(turn(&net, &mut FarLink::new(&net, 0, hold)), Outcome::Broken);
    assert!(kept.lock().unwrap().len() >= 2);
    assert!(!has(&net, 1, "design/a"));

    let mut l = FarLink::new(&net, 0, honest());
    assert_eq!(turn(&net, &mut l), Outcome::Same);
    net.devices[1].host.put("design/a", json!({ "v": 2 }));
    assert_eq!(turn(&net, &mut FarLink::new(&net, 1, honest())), Outcome::Same);

    let node = net.node(1).unwrap();
    let before = net.devices[1].host.items().unwrap().len();
    let all: Vec<_> = kept.lock().unwrap().iter().chain(l.seen.lock().unwrap().iter()).cloned().collect();
    let heard = node.frames().peers[0].last_ok;
    net.advance(5_000);
    for b in &all {
        for r in [node.on_message_far(&id(0), b), node.on_message(&id(0), b)].into_iter().flatten() {
            // Beantwortet wird es nur verschlüsselt mit „noch einmal“; gelten tut es nicht.
            assert!(r.len() < 2_000);
        }
        // Vom falschen Absender erst recht nicht.
        assert!(node.on_message_far(&id(1), b).is_err());
    }
    assert_eq!(net.devices[1].host.items().unwrap().len(), before);
    assert_eq!(node.frames().peers[0].last_ok, heard);
}

#[test]
fn an_unpaired_frame_names_no_place_and_gets_nothing() {
    let net = apart();
    let (a, b) = (net.node(0).unwrap(), net.node(1).unwrap());
    assert_eq!(a.places()[0].1, b.places()[0].1);
    assert_ne!(&a.places()[0].1[..], &[0x11; 16][..]);
    // Der Abschied kommt auch über den Server an.
    let mut l = FarLink::new(&net, 0, honest());
    assert!(a.unpair(&id(1), &mut l));
    assert!(a.places().is_empty() && b.places().is_empty());
    assert!(b.on_message_far(&id(0), &l.seen.lock().unwrap()[0]).is_err());
}

#[test]
fn a_break_in_the_middle_of_a_photo_goes_on_where_it_stopped() {
    let net = apart();
    let photo = vec![9; 2 << 20];
    net.devices[0].host.put_photo("berg.jpg", &photo, json!({ "v": 1 }));
    let mut n = 0;
    let cut = Box::new(move |node: &Node, from: &str, b: &[u8]| {
        n += 1;
        (n <= 7).then(|| node.on_message_far(from, b).ok())?
    });
    let mut l = FarLink::new(&net, 0, cut);
    assert_eq!(turn(&net, &mut l), Outcome::Broken);
    let first: usize = l.seen.lock().unwrap().iter().map(Vec::len).sum();
    assert!(first > 700_000, "{first}");
    // Weiter im WLAN: Nur der Rest geht noch hinüber.
    net.up.lock().unwrap().extend([(0, 1), (1, 0)]);
    let bytes = net.bytes.load(SeqCst);
    assert_eq!(net.exchange(0, 1), Some(Outcome::Same));
    let rest = (net.bytes.load(SeqCst) - bytes) as usize;
    assert!(rest < photo.len() * 4 / 3 - 600_000, "{rest}");
    assert!(net.devices[1].host.items().unwrap().values().any(|i| i.blob.as_ref().is_some_and(|b| std::fs::read(&b.path).is_ok_and(|b| b == photo))));
}
