//! Verlustfreiheit: zufällige Folgen aus Änderungen, Löschungen, Trennung,
//! Stromausfall, falscher Uhr und alten Ständen.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;

use serde_json::{json, Value};

mod common;
use common::*;

/// Jede Fassung trägt eine Nummer und alle Nummern, auf denen sie aufbaut.
/// Am Ende muss jede Nummer irgendwo stehen: im Bestand, in dessen Herkunft,
/// unter den unterlegenen Fassungen oder bewusst gelöscht.
struct World {
    net: Arc<Net>,
    rng: Rng,
    next: u64,
    written: BTreeSet<u64>,
    fine: BTreeSet<u64>,
    blobs: bool,
    /// Ältere Karten: Inhalte samt `sync.json`.
    old: Vec<(usize, Disk)>,
    log: Vec<String>,
}

fn part<'a>(key: &str, doc: &'a Value) -> &'a Value {
    if key == "settings" {
        &doc["a"]
    } else if key.starts_with("photo/") {
        &doc["extra"]
    } else {
        doc
    }
}

fn numbers(key: &str, doc: &Value) -> BTreeSet<u64> {
    let p = part(key, doc);
    let hist = p["hist"].as_array().into_iter().flatten().filter_map(Value::as_u64);
    hist.chain(p["v"].as_u64()).collect()
}

impl World {
    fn new(n: usize, seed: u64, blobs: bool) -> World {
        let net = Net::new(n, seed);
        for device in &net.devices[..n] {
            let mut d = device.host.disk();
            for key in ["plan", "active"] {
                d.docs.insert(key.into(), json!({ "v": 0, "hist": [] }));
                d.doubt.insert(key.into());
            }
            d.docs.insert("settings".into(), settings_default());
            d.doubt.insert("settings".into());
        }
        for i in 1..n {
            net.couple(i - 1, i);
        }
        for i in 0..n {
            net.start(i);
        }
        World {
            net,
            rng: Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1),
            next: 1,
            written: BTreeSet::new(),
            fine: BTreeSet::new(),
            blobs,
            old: Vec::new(),
            log: Vec::new(),
        }
    }

    fn collect_lost(&mut self) {
        for d in &self.net.devices {
            // Auch von der Karte: Der Hinweis muss einen Stromausfall überstehen.
            let Some(f) = d.host.disk().sync.as_deref().and_then(|b| serde_json::from_slice::<eink_sync::SyncFile>(b).ok()) else { continue };
            for l in &f.lost {
                self.fine.extend(numbers(&l.key, l.doc.as_ref().unwrap()));
            }
        }
    }

    fn key(&mut self) -> String {
        match self.rng.next(if self.blobs { 10 } else { 7 }) {
            0 => "plan".into(),
            1 => "settings".into(),
            2 => "active".into(),
            3 => format!("album/{}", self.rng.next(2)),
            4 | 5 => format!("design/{}", self.rng.next(3)),
            6 => format!("template/eigene-{}", self.rng.next(2)),
            _ => format!("photo/{}.jpg", self.rng.next(3)),
        }
    }

    fn edit(&mut self, i: usize) {
        let key = self.key();
        let host = self.net.devices[i].host.clone();
        let old = host.disk().docs.get(&key).cloned();
        let v = self.next;
        self.next += 1;
        self.written.insert(v);
        let hist: Vec<u64> = old.as_ref().map(|d| numbers(&key, d)).unwrap_or_default().into_iter().collect();
        let doc = json!({ "v": v, "hist": hist });
        self.log.push(format!("{i}: {key} = {v}"));
        if key == "settings" {
            host.put(&key, json!({ "a": doc, "b": doc }));
        } else if let Some(name) = key.strip_prefix("photo/") {
            // Gleicher Name, je Gerät und Fassung ein anderes Bild.
            if old.is_none() {
                host.put_photo(name, format!("bild {v}").as_bytes(), doc);
            } else {
                host.put(&key, photo(name, doc));
            }
        } else {
            host.put(&key, doc);
        }
    }

    fn delete(&mut self, i: usize) {
        let host = self.net.devices[i].host.clone();
        let keys: Vec<String> = host.disk().docs.keys().filter(|k| k.contains('/')).cloned().collect();
        if keys.is_empty() {
            return;
        }
        let key = keys[self.rng.next(keys.len() as u64) as usize].clone();
        let doc = host.disk().docs[&key].clone();
        self.fine.extend(numbers(&key, &doc));
        host.remove(&key);
        self.log.push(format!("{i}: {key} gelöscht"));
    }

    /// Schaden an der ausgeschalteten Karte. Was nur dort stand, ist weg.
    fn damage(&mut self, i: usize) {
        self.net.stop(i);
        let host = self.net.devices[i].host.clone();
        let keys: Vec<String> = host.disk().docs.keys().cloned().collect();
        let Some(key) = keys.get(self.rng.next(keys.len().max(1) as u64) as usize).cloned() else { return };
        let mut d = host.disk();
        self.fine.extend(numbers(&key, &d.docs[&key]));
        d.files.remove(&key);
        d.docs.remove(&key);
        if !key.contains('/') {
            let doc = if key == "settings" { settings_default() } else { json!({ "v": 0, "hist": [] }) };
            d.docs.insert(key.clone(), doc);
            d.doubt.insert(key.clone());
        }
        self.log.push(format!("{i}: {key} beschädigt"));
    }

    /// Alles, was dieses Gerät kennt, darf durch die Wiederherstellung weichen.
    fn excuse_all(&mut self, i: usize) {
        for (k, d) in &self.net.devices[i].host.disk().docs {
            self.fine.extend(numbers(k, d));
        }
    }

    fn step(&mut self) {
        let n = self.net.devices.len() as u64;
        let i = self.rng.next(n) as usize;
        self.net.advance(self.rng.next(4000) as i64);
        let running = self.net.node(i).is_some();
        match self.rng.next(24) {
            0..=8 if running => {
                self.edit(i);
                if !self.rng.one_in(4) {
                    self.net.touch(i);
                }
            }
            9 | 10 if running => {
                self.delete(i);
                self.net.touch(i);
            }
            11 | 12 => {
                let j = (i + 1) % n as usize;
                let mut up = self.net.up.lock().unwrap();
                for pair in [(i, j), (j, i)] {
                    if !up.remove(&pair) {
                        up.insert(pair);
                    }
                }
            }
            13 => {
                self.log.push(format!("{i}: Strom fällt gleich aus"));
                self.net.devices[i].host.fuse.store(self.rng.next(8) as i64, SeqCst);
            }
            14 => {
                self.log.push(format!("{i}: Neustart"));
                self.net.stop(i);
            }
            15 => {
                let c = &self.net.devices[i].host.clock;
                c.synced.store(self.rng.one_in(2), SeqCst);
                let offsets = [0, 0, -7_200_000, 7_200_000, 86_400_000 * 400, -86_400_000 * 9000];
                c.offset.store(offsets[self.rng.next(6) as usize], SeqCst);
            }
            16 if self.rng.one_in(3) => self.damage(i),
            // Nur im Betrieb: Halb Geschriebenes gibt es nie ohne seinen Auftrag.
            17 if running => {
                let d = self.net.devices[i].host.disk().clone();
                self.old.push((i, d));
            }
            18 if !self.old.is_empty() && self.rng.one_in(3) => {
                let (i, old) = self.old[self.rng.next(self.old.len() as u64) as usize].clone();
                self.net.stop(i);
                self.excuse_all(i);
                let host = &self.net.devices[i].host;
                if self.rng.one_in(2) {
                    // Sicherung: Inhalte alt, sync.json bleibt, Fehlendes fehlt.
                    let mut d = host.disk();
                    d.docs = old.docs;
                    d.files = old.files;
                    d.doubt = old.doubt;
                    d.journal = None;
                    self.log.push(format!("{i}: Sicherung eingespielt"));
                } else {
                    *host.disk() = old;
                    self.log.push(format!("{i}: alte Karte"));
                }
            }
            _ => {
                let j = if i > 0 && self.rng.one_in(2) { i - 1 } else { (i + 1) % n as usize };
                self.net.exchange(i, j);
            }
        }
        for i in 0..n as usize {
            if self.net.node(i).is_none() && self.rng.one_in(3) {
                self.net.start(i);
            }
        }
        self.collect_lost();
    }

    fn settle(&mut self) {
        let n = self.net.devices.len();
        *self.net.up.lock().unwrap() = (0..n).flat_map(|a| (0..n).map(move |b| (a, b))).collect();
        self.net.loss.store(0, SeqCst);
        for i in 0..n {
            self.net.devices[i].host.fuse.store(-1, SeqCst);
            if self.net.node(i).is_none() {
                self.net.start(i);
            }
        }
        for _ in 0..12 {
            self.net.advance(5000);
            for i in 1..n {
                self.net.exchange(i - 1, i);
                self.net.exchange(i, i - 1);
                self.collect_lost();
            }
            let first = self.net.node(0).unwrap().digest();
            if (1..n).all(|i| self.net.node(i).unwrap().digest() == first) {
                return;
            }
        }
    }

    fn check(&self, seed: u64) {
        let disks: Vec<Disk> = self.net.devices.iter().map(|d| d.host.disk().clone()).collect();
        let story = || format!("Saat {seed}\n{}", self.log.join("\n"));
        for d in &disks[1..] {
            assert_eq!(
                self.net.node(0).unwrap().digest(),
                self.net.node(disks.len() - 1).unwrap().digest(),
                "{}",
                story()
            );
            assert_eq!(disks[0].docs, d.docs, "{}", story());
            assert_eq!(disks[0].files, d.files, "{}", story());
        }
        let mut have = self.fine.clone();
        for (k, doc) in &disks[0].docs {
            have.extend(numbers(k, doc));
            if k == "settings" {
                assert_eq!(doc["a"], doc["b"], "halbe Einstellungen: {}", story());
            }
        }
        let missing: Vec<&u64> = self.written.difference(&have).collect();
        assert!(missing.is_empty(), "verschwunden: {missing:?}\n{}", story());
    }
}

fn sequences(range: std::ops::Range<u64>, nodes: usize, steps: usize, blobs: bool) {
    // Andere Folgen als sonst: SAAT_AB=1000000
    let shift = std::env::var("SAAT_AB").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    for seed in range.map(|s| s + shift) {
        let mut w = World::new(nodes, seed + 1, blobs);
        w.net.loss.store(if seed % 3 == 0 { 6 } else { 0 }, SeqCst);
        for _ in 0..steps {
            w.step();
        }
        w.settle();
        w.check(seed);
    }
}

macro_rules! parts {
    ($($name:ident $from:literal $nodes:literal;)*) => { $(
        #[test]
        fn $name() {
            sequences($from..$from + 2500, $nodes, 24, false);
        }
    )* };
}

// Zusammen 10.000 Folgen, aufgeteilt, damit sie nebeneinander laufen.
parts! {
    three_frames_a 0 3;
    three_frames_b 10_000 3;
    three_frames_c 20_000 3;
    two_frames 30_000 2;
}

/// Eine Folge nachvollziehen: `SAAT=20019,3,plan` (Saat, Rahmen, Inhalt),
/// mit Bildern `SAAT=50127,2,photo/2.jpg,b`.
#[test]
fn trace() {
    let Ok(wish) = std::env::var("SAAT") else { return };
    let p: Vec<&str> = wish.split(',').collect();
    let (seed, n) = (p[0].parse::<u64>().unwrap(), p[1].parse().unwrap());
    let mut w = World::new(n, seed + 1, p.len() > 3);
    w.net.loss.store(if seed % 3 == 0 { 6 } else { 0 }, SeqCst);
    let show = |w: &World, what: &str| {
        eprintln!("-- {what} {:?}", w.log.last());
        for d in &w.net.devices {
            let disk = d.host.disk();
            let f: Value = serde_json::from_slice(disk.sync.as_deref().unwrap_or(b"{}")).unwrap();
            let on = d.node.lock().unwrap().is_some();
            let lost: Vec<String> = f["lost"].as_array().into_iter().flatten().map(|l| format!("{}:{}", l["key"], l["doc"])).collect();
            eprintln!("   {} an={on} {:?} zweifel={} | {} | last {} lost {lost:?}", d.host.name, disk.docs.get(p[2]).map(|d| d.to_string()), disk.doubt.contains(p[2]), f["entries"][p[2]], f["last_ms"]);
        }
    };
    for i in 0..24 {
        w.step();
        show(&w, &i.to_string());
    }
    w.settle();
    show(&w, "Ende");
    w.check(seed);
}

#[test]
fn with_pictures() {
    sequences(50_000..50_250, 2, 24, true);
}

#[test]
fn with_pictures_three_frames() {
    sequences(60_000..60_150, 3, 24, true);
}

/// Jede Reihenfolge derselben Nachrichten führt zum selben Ergebnis.
#[test]
fn order_does_not_matter() {
    use eink_core::{Item, Stamp};
    use eink_sync::{digest, merge, Entry, Merge};
    let mut rng = Rng(99);
    for _ in 0..300 {
        let items: Vec<Item> = (0..6)
            .map(|i| Item {
                key: ["plan", "design/a"][rng.next(2) as usize].into(),
                stamp: Stamp { ms: 10 + rng.next(3) as i64, by: format!("{:016x}", i) },
                past: Default::default(),
                doc: (!rng.one_in(4)).then(|| json!(i)),
                blob: None,
            })
            .collect();
        let play = |order: &[usize]| {
            let mut e: BTreeMap<String, Entry> = BTreeMap::new();
            for &i in order {
                let t = &items[i];
                if let Merge::Take { .. } = merge(e.get(&t.key), t) {
                    e.insert(t.key.clone(), Entry {
                        stamp: t.stamp.clone(),
                        past: Default::default(),
                        seen: t.doc.as_ref().map_or(String::new(), Value::to_string),
                        blob: None,
                        blob_modified: None,
                        deleted: t.doc.is_none(),
                        pending: false,
                    });
                }
            }
            (digest(&e, 1), e)
        };
        let mut order: Vec<usize> = (0..6).chain(0..6).collect();
        let expected = play(&order);
        for _ in 0..20 {
            for i in (1..order.len()).rev() {
                order.swap(i, rng.next(i as u64 + 1) as usize);
            }
            assert_eq!(play(&order), expected);
        }
    }
}
