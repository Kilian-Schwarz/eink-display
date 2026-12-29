//! Zwei Rahmen mit echter Ablage, echtem Knoten und echter Verbindung; dazwischen
//! ein kleiner Server, der jede Nachricht vor der Verschlüsselung sieht und
//! stören kann.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::AtomicU32;
use std::time::Instant;

use eink_core::*;
use eink_sync::crypto::{open, reply_aad, request_aad};
use eink_sync::{LinkError, Outcome, PeerLink};
use serde_json::{json, Value};

use super::*;
use crate::own::Own;

pub(crate) const KEY: [u8; 32] = [0x11; 32];
pub(crate) const IDS: [&str; 2] = ["00000000000000a0", "00000000000000a1"];

static SPACE: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

pub(crate) fn little_space(dir: &Path) -> Option<u64> {
    SPACE.lock().unwrap_or_else(PoisonError::into_inner).get(dir).copied()
}

/// Was ein Rahmen beim Stöbern antwortete, vor der Verschlüsselung; Dateistücke entpackt.
pub(crate) static SAID: Mutex<Vec<(PathBuf, Vec<u8>)>> = Mutex::new(Vec::new());

struct NoFetch;
impl Fetcher for NoFetch {
    fn fetch(&mut self, _: &SourceKey, _: jiff::Timestamp) -> Result<SourceData, FetchError> {
        Ok(SourceData::None)
    }
}

/// Bekommt jede Nachricht des Stöberns; `false`: Verbindung weg.
type Hook = Box<dyn FnMut(&Value) -> bool + Send>;

pub(crate) struct Pair {
    dir: PathBuf,
    /// 0 hat die Fotos, 1 holt sie.
    pub(crate) f: [Arc<Sync>; 2],
    hook: Arc<Mutex<Hook>>,
    asked: Arc<Mutex<Vec<Value>>>,
}

impl Drop for Pair {
    fn drop(&mut self) {
        self.f[1].takes.stop();
        SPACE.lock().unwrap().remove(&self.dir.join("1"));
        // Der Faden `sync` schreibt womöglich noch einmal.
        for _ in 0..10 {
            let _ = std::fs::remove_dir_all(&self.dir);
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn answer(mut s: TcpStream, node: &Sync, hook: &Mutex<Hook>, asked: &Mutex<Vec<Value>>) -> Option<()> {
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut b = Vec::new();
    let mut part = [0; 16 << 10];
    let end = loop {
        let n = s.read(&mut part).ok().filter(|n| *n > 0)?;
        b.extend_from_slice(&part[..n]);
        if let Some(at) = b.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8_lossy(&b[..end]).to_ascii_lowercase();
    let field = |k: &str| head.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string());
    let (from, size) = (field("x-eink-peer:")?, field("content-length:")?.parse::<usize>().ok()?);
    while b.len() < end + size {
        let n = s.read(&mut part).ok().filter(|n| *n > 0)?;
        b.extend_from_slice(&part[..n]);
    }
    let me = IDS.iter().find(|i| **i != from)?;
    let plain = open(&KEY, &request_aad(&from, me), &b[end..])?;
    let msg = serde_json::from_slice::<Value>(&plain).ok()?["msg"].take();
    if matches!(msg["type"].as_str(), Some("look" | "peek" | "open" | "piece")) {
        asked.lock().unwrap().push(msg.clone());
        if !hook.lock().unwrap()(&msg) {
            return None;
        }
    }
    let out = node.node().on_message(&from, &b[end..]).ok()?;
    if let Some(plain) = open(&KEY, &reply_aad(me, &from, &b[end..]), &out) {
        let v: Value = serde_json::from_slice(&plain).ok()?;
        let data = v["reply"]["data"].as_str().and_then(eink_sync::crypto::unbase64);
        SAID.lock().unwrap().push((node.store().dir().to_path_buf(), data.unwrap_or(plain)));
    }
    write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len()).ok()?;
    s.write_all(&out).ok()
}

pub(crate) fn frame(dir: &Path, i: usize, addr: [SocketAddr; 2]) -> Arc<Sync> {
    let store = Store::open(dir).unwrap();
    store.edit_prefs(|p| (p.frames_may_look, p.device_name) = (Some(true), ["Oma", "Küche"][i].into())).unwrap();
    let panel = json!({ "model": "waveshare_7in5_v2", "width": 800, "height": 480, "mode": "mono", "rotate180": false, "live": true, "takes_s": 1 });
    let file = json!({ "version": 1, "me": IDS[i], "peers": [{
        "id": IDS[1 - i], "name": (["Küche", "Oma"][i]), "addr": addr[1 - i].to_string(), "key": "11".repeat(32), "panel": panel, "ready": true, "fixed_addr": true, "proto": 2 }] });
    store.set_sync_file(Some(file.to_string().as_bytes())).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let (tx, _) = std::sync::mpsc::channel();
    let shared = crate::engine::Core::new(store.clone(), clock.clone(), 0).shared();
    Sync::new(store, clock, tx, shared, Box::new(NoFetch), 1, 1, Own::never())
}

/// `online`: Beide erreichen sich direkt, und jeder zeigt seins.
pub(crate) fn pair(online: bool) -> Pair {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("eink-o5-take-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&dir);
    let doors = [0, 1].map(|_| TcpListener::bind("127.0.0.1:0").unwrap());
    let addr = [0, 1].map(|i| doors[i].local_addr().unwrap());
    let f = [0, 1].map(|i| {
        let d = dir.join(i.to_string());
        std::fs::create_dir_all(&d).unwrap();
        frame(&d, i, addr)
    });
    let hook: Arc<Mutex<Hook>> = Arc::new(Mutex::new(Box::new(|_| true)));
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    if online {
        for (i, door) in doors.into_iter().enumerate() {
            let (me, hook, asked) = (Arc::downgrade(&f[i]), hook.clone(), asked.clone());
            std::thread::spawn(move || {
                for s in door.incoming().flatten() {
                    let Some(me) = me.upgrade() else { return };
                    let (hook, asked) = (hook.clone(), asked.clone());
                    std::thread::spawn(move || answer(s, &me, &hook, &asked));
                }
            });
        }
        let end = Instant::now() + Duration::from_secs(20);
        while !f.iter().all(|s| s.frames(false).peers[0].apart) {
            let r = f[1].mirror(IDS[0], MirrorWish::Apart);
            assert!(Instant::now() < end, "ließ sich nicht umstellen: {r:?} {:?}", f[1].frames(false).peers);
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Pair { dir, f, hook, asked }
}

/// Rauschen, damit die Datei aus mehreren Stücken besteht.
pub(crate) fn noise(seed: u32, w: u32, h: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    let data: Vec<u8> = (0..w * h * 3)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect();
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&data).unwrap();
    out
}

impl Pair {
    pub(crate) fn photo(&self, i: usize, seed: u32, big: bool) -> String {
        let (w, h) = if big { (700, 500) } else { (60, 40) };
        self.f[i].store().add_image(&format!("bild{seed}.png"), &noise(seed, w, h), self.f[i].now()).unwrap().filename
    }
    pub(crate) fn hook(&self, f: impl FnMut(&Value) -> bool + Send + 'static) {
        *self.hook.lock().unwrap() = Box::new(f);
    }
    fn start(&self, ids: &[&String], show: bool) -> Result<Take, PeerError> {
        self.f[1].take_start(IDS[0], "photos", &ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(), show)
    }
    pub(crate) fn end(&self) -> Take {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let t = self.f[1].takes.state();
            if t.state != TakeState::Running {
                return t;
            }
            assert!(Instant::now() < end, "hängt: {t:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    pub(crate) fn mine(&self) -> Vec<String> {
        self.f[1].store().shelf_photos().into_iter().map(|p| p.id).collect()
    }
    pub(crate) fn space(&self, n: Option<u64>) {
        let mut s = SPACE.lock().unwrap();
        match n {
            Some(n) => s.insert(self.dir.join("1"), n),
            None => s.remove(&self.dir.join("1")),
        };
    }
    fn parts(&self) -> usize {
        let dir = std::fs::read_dir(self.dir.join("1/cache/sync"));
        dir.map_or(0, |d| d.flatten().filter(|e| e.metadata().is_ok_and(|m| m.is_file() && m.len() > 100_000)).count())
    }
}

pub(crate) fn is(m: &Value, kind: &str) -> bool {
    m["type"] == kind
}

#[test]
fn new_known_hidden_and_undone_photos() {
    let p = pair(true);
    let (a, b, hidden) = (p.photo(0, 1, true), p.photo(0, 2, false), p.photo(0, 3, false));
    let store = p.f[0].store();
    store
        .edit_photos(|k| {
            k.photos.entry(a.clone()).or_default().title = "Am See".into();
            k.photos.entry(hidden.clone()).or_default().hidden = true;
        })
        .unwrap();
    // Dasselbe Bild liegt hier unter anderem Namen, dazu ein eigenes.
    let same = p.f[1].store().add_image("anders.png", &noise(2, 60, 40), p.f[1].now()).unwrap().filename;
    let own = p.photo(1, 9, false);
    let gone = "nie-da-00000000.jpg".to_string();

    let t = p.start(&[&a, &b, &a, &hidden, &gone], false).unwrap();
    assert_eq!((t.state, t.total, t.nr, t.name.as_str()), (TakeState::Running, 4, 1, "Oma"));
    let t = p.end();
    assert_eq!((t.state, t.done, t.here, t.failed), (TakeState::Done, 4, 1, 2), "{t:?}");
    assert_eq!(t.added, std::slice::from_ref(&a));
    assert_eq!(p.f[1].store().photo(&a).title, "Am See");
    assert_eq!(std::fs::read(p.dir.join("1/uploaded_images").join(&a)).unwrap(), std::fs::read(p.dir.join("0/uploaded_images").join(&a)).unwrap());
    assert_eq!(p.parts(), 0, "das Stück liegt noch herum");

    // Schon hier: Der andere wird gar nicht erst gefragt.
    p.asked.lock().unwrap().clear();
    p.start(&[&a], false).unwrap();
    let t = p.end();
    assert_eq!((t.nr, t.here, t.added.len()), (2, 1, 0));
    assert!(p.asked.lock().unwrap().is_empty());
    assert_eq!(p.f[1].take_back(), Err(PeerError::NotFound), "davon ist nichts neu");

    // Rückgängig nimmt nur das Neue, und danach kommt es ohne Übertragung zurück.
    p.f[1].store().trash_image(&a, p.f[1].now()).unwrap();
    p.start(&[&a], false).unwrap();
    assert_eq!(p.end().added, std::slice::from_ref(&a));
    assert!(!p.asked.lock().unwrap().iter().any(|m| is(m, "piece")));
    let t = p.f[1].take_back().unwrap();
    assert_eq!((t.state, t.added.len()), (TakeState::Undone, 0));
    let mut left = p.mine();
    left.sort();
    let mut want = [same, own];
    want.sort();
    assert_eq!(left, want);
    assert_eq!(p.f[1].take_back(), Err(PeerError::NotFound));
    assert_eq!(p.f[1].take_again(), Err(PeerError::NotFound));
}

#[test]
fn stopping_keeps_what_is_there_and_goes_on_in_the_middle() {
    let p = pair(true);
    let (a, b, c) = (p.photo(0, 11, false), p.photo(0, 12, true), p.photo(0, 13, false));
    // Nach dem ersten Stück des großen Fotos bricht jemand ab.
    let (s, big) = (p.f[1].clone(), b.clone());
    p.hook(move |m| {
        if is(m, "piece") && m["id"] == json!(big) {
            s.takes.stop.store(true, Ordering::SeqCst);
        }
        true
    });
    p.start(&[&a, &b, &c], false).unwrap();
    assert_eq!(p.f[1].take_start(IDS[0], "photos", std::slice::from_ref(&c), false), Err(PeerError::Busy), "zwei Aufträge zugleich");
    let t = p.end();
    assert_eq!((t.state, t.done, t.error), (TakeState::Stopped, 1, None));
    assert_eq!(t.added, std::slice::from_ref(&a));
    p.hook(|_| true);
    p.asked.lock().unwrap().clear();
    assert_eq!(p.f[1].take_again().unwrap().nr, 2);
    let t = p.end();
    assert_eq!((t.state, t.done, t.total), (TakeState::Done, 3, 3));
    assert_eq!(t.added, [a, b.clone(), c]);
    let first = p.asked.lock().unwrap().iter().find(|m| is(m, "piece") && m["id"] == json!(b)).cloned().unwrap();
    assert!(first["offset"].as_u64() > Some(0), "fing von vorn an: {first}");
    // Alles aus beiden Teilen geht zurück.
    p.f[1].take_back().unwrap();
    assert!(p.mine().is_empty());
}

#[test]
fn a_short_break_is_bridged_and_a_long_one_is_told() {
    let p = pair(true);
    let (a, b) = (p.photo(0, 21, true), p.photo(0, 22, true));
    let mut n = 0;
    p.hook(move |m| {
        n += u32::from(is(m, "piece"));
        !(is(m, "piece") && (2..=3).contains(&n))
    });
    p.start(&[&a], false).unwrap();
    assert_eq!(p.end().state, TakeState::Done);

    p.hook(|m| !is(m, "piece"));
    p.asked.lock().unwrap().clear();
    p.start(&[&b], false).unwrap();
    let t = p.end();
    assert_eq!((t.state, t.done, t.error), (TakeState::Broken, 0, Some(PeerError::Unreachable)));
    assert_eq!(p.asked.lock().unwrap().iter().filter(|m| is(m, "piece")).count(), 1 + RETRY.len());
    // Auch „Weiter“ kann scheitern; ein neuer Auftrag geht trotzdem.
    p.f[1].take_again().unwrap();
    assert_eq!(p.end().state, TakeState::Broken);
    p.hook(|_| true);
    p.start(&[&b], false).unwrap();
    assert_eq!((p.end().state, p.mine().len()), (TakeState::Done, 2));
}

#[test]
fn a_closed_shelf_a_full_card_and_a_lost_partner_break_the_job() {
    let p = pair(true);
    let (a, b) = (p.photo(0, 31, true), p.photo(0, 32, true));
    let other = p.f[0].clone();
    p.hook(move |m| {
        if is(m, "piece") && m["offset"].as_u64() > Some(0) {
            other.store().edit_prefs(|p| p.frames_may_look = Some(false)).unwrap();
        }
        true
    });
    p.start(&[&a, &b], false).unwrap();
    let t = p.end();
    assert_eq!((t.state, t.done, t.error), (TakeState::Broken, 0, Some(PeerError::Closed)));
    p.hook(|_| true);
    p.f[0].store().edit_prefs(|p| p.frames_may_look = Some(true)).unwrap();

    p.space(Some(0));
    assert_eq!(p.start(&[&b], false), Err(PeerError::NoSpace));
    p.space(Some((200 << 20) + 1000));
    p.f[1].take_again().unwrap();
    let t = p.end();
    assert_eq!((t.state, t.done, t.error), (TakeState::Broken, 0, Some(PeerError::NoSpace)));
    p.space(None);
    p.f[1].take_again().unwrap();
    let t = p.end();
    assert_eq!((t.state, t.added.len()), (TakeState::Done, 2));

    // Dort inzwischen getrennt: kein Foto gilt als „nicht zu übernehmen“.
    let c = p.photo(0, 33, false);
    p.hook(|_| false);
    p.start(&[&c], false).unwrap();
    p.end();
    p.f[1].unpair(IDS[0]).unwrap();
    assert_eq!(p.f[1].take_again(), Err(PeerError::NotFound));
    assert_eq!(p.start(&[&c], false), Err(PeerError::NotFound));
    assert_eq!(p.f[1].take_back(), Err(PeerError::NotFound), "von diesem Auftrag kam nichts an");
}

#[test]
fn a_photo_that_vanishes_or_changes_only_costs_itself() {
    let p = pair(true);
    let (a, b, c) = (p.photo(0, 41, true), p.photo(0, 42, true), p.photo(0, 43, false));
    let images = p.dir.join("0/uploaded_images");
    let (x, y) = (images.join(&a), images.join(&b));
    let (na, nb) = (a.clone(), b.clone());
    p.hook(move |m| {
        if is(m, "piece") && m["offset"].as_u64() > Some(0) {
            if m["id"] == json!(na) {
                let _ = std::fs::remove_file(&x);
            } else if m["id"] == json!(nb) {
                std::fs::write(&y, noise(99, 700, 500)).unwrap();
            }
        }
        true
    });
    p.start(&[&a, &b, &c], false).unwrap();
    let t = p.end();
    assert_eq!((t.state, t.done, t.failed), (TakeState::Done, 3, 2), "{t:?}");
    assert_eq!(t.added, std::slice::from_ref(&c));
    assert_eq!(p.mine(), [c]);
}

#[test]
fn show_now_shows_and_undo_takes_it_off_again() {
    let p = pair(true);
    let (a, b) = (p.photo(0, 51, false), p.photo(0, 52, false));
    assert!(p.start(&[&a], true).unwrap().shown);
    let t = p.end();
    assert!(t.shown && t.state == TakeState::Done);
    assert_eq!(p.f[1].shown_photo(), Some(a.clone()));
    assert_eq!(p.f[1].take_back().map(|t| (t.state, t.shown)), Ok((TakeState::Undone, false)));
    assert_eq!(p.f[1].shown_photo(), None);
    // Was nicht kommt, wird nicht gezeigt; die Anzeige bleibt.
    p.start(&[&b], true).unwrap();
    p.end();
    p.f[0].store().trash_image(&a, p.f[0].now()).unwrap();
    p.start(&[&a], true).unwrap();
    let t = p.end();
    // Im Papierkorb hier liegt es noch: von dort kommt es, wenn der andere es noch zeigt.
    assert_eq!((t.shown, t.failed), (false, 1));
    assert_eq!(p.f[1].shown_photo(), Some(b));
}

#[test]
fn nonsense_is_refused_before_anything_starts() {
    let p = pair(true);
    let many: Vec<String> = (0..=MAX_TAKE).map(|i| format!("bild{i}.png")).collect();
    let ask = |what: &str, ids: &[String], show| p.f[1].take_start(IDS[0], what, ids, show);
    for (what, ids, show) in
        [("designs", &many[..1], false), ("photos", &many[..0], false), ("photos", &many[..], false), ("photos", &many[..2], true), ("photos", &["../see.png".into()][..], false)]
    {
        assert_eq!(ask(what, ids, show), Err(PeerError::Invalid), "{what} {}", ids.len());
    }
    assert_eq!(p.f[1].take_start("00000000000000ff", "photos", &many[..1], false), Err(PeerError::NotFound));
    assert_eq!(p.f[1].takes.state(), Take::default());
    assert_eq!(p.f[1].takes.stop().state, TakeState::None);
    assert!(p.asked.lock().unwrap().is_empty());
}

/// Alles über das Internet; schreibt mit, was vor der Verschlüsselung in den Nachrichten steht.
struct Far<'a> {
    to: &'a Sync,
    from: usize,
    seen: Vec<String>,
}

impl PeerLink for Far<'_> {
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
        let (me, other) = (IDS[self.from], IDS[1 - self.from]);
        let back = self.to.node().on_message_far(me, body).map_err(|_| LinkError::Unreachable)?;
        for plain in [open(&KEY, &request_aad(me, other), body), open(&KEY, &reply_aad(other, me, body), &back)] {
            self.seen.push(String::from_utf8(plain.expect("mit dem Schlüssel lesbar")).unwrap());
        }
        Ok(back)
    }
}

/// Dieselbe Verbindung im gemeinsamen WLAN.
struct Near<'a>(&'a Sync, usize);

impl PeerLink for Near<'_> {
    fn post(&mut self, _: &str, _: &str, _: Option<&str>, body: &[u8], _: Duration) -> Result<Vec<u8>, LinkError> {
        self.0.node().on_message(IDS[self.1], body).map_err(|_| LinkError::Unreachable)
    }
    fn hello(&mut self, _: &str) -> Result<FrameCard, LinkError> {
        Err(LinkError::Unreachable)
    }
}

/// Punkt 111: Zugangsdaten gehen nie über das Internet, auch nicht verschlüsselt.
#[test]
fn no_login_details_cross_the_internet_in_either_direction() {
    let p = pair(false);
    let put = |i: usize, id: &str, kind: &str, props: Value| {
        let doc = json!({ "name": id, "elements": [{ "id": "e", "type": kind, "x": 0, "y": 0, "width": 300, "height": 200, "zIndex": 1, "properties": props }] });
        let r = p.f[i].store().sync_apply(&[eink_core::store::Put { key: format!("design/{id}"), doc: Some(doc), blob: None, was: None, keep: false }]);
        assert!(r[0].is_ok(), "{id}");
        p.f[i].changed();
    };
    let secret: [(&str, &str, Value); 9] = [
        ("kalender", "widget_calendar", json!({ "icalUrl": "https://kalender.example/geheim-1/basic" })),
        ("kalender2", "widget_calendar", json!({ "icalUrl": "", "calendars": [{ "name": "Oma", "icalUrl": "kalender.example/geheim-2" }] })),
        ("muell", "widget_pickups", json!({ "icalUrl": "https://entsorger.example/geheim-3" })),
        ("tage", "widget_pickups", json!({ "pickups": [{ "day": "2027-01-04", "title": "geheim-4" }] })),
        ("wlan", "widget_qr", json!({ "wifi": { "ssid": "geheim-5", "password": "geheim-6" } })),
        ("wlan2", "widget_qr", json!({ "content": " WIFI:T:WPA;S:geheim-7;P:geheim-8;;" })),
        ("text", "text", json!({ "content": "Abo: webcal://kalender.example/geheim-9" })),
        ("wert", "widget_custom", json!({ "url": "https://haus.example/api?key=geheim-10", "jsonPath": "a" })),
        ("nachrichten", "widget_news", json!({ "feedUrl": "https://feed.example/geheim-11" })),
    ];
    for (n, (id, kind, props)) in secret.iter().enumerate() {
        put(n % 2, id, kind, props.clone());
    }
    p.f[0]
        .store()
        .set_hass(&HassConfig { base_url: "http://geheim-haus.local:8123".into(), token: "geheim-token".into() })
        .unwrap();
    for i in [0, 1] {
        put(i, &format!("wetter{i}"), "widget_weather", json!({ "latitude": 52.37, "longitude": 9.73, "locationName": "Hannover", "location": "Hannover" }));
        put(i, &format!("text{i}"), "text", json!({ "content": "Suppe" }));
    }
    p.f[0].store().edit_prefs(|k| k.place = Some(serde_json::from_value(json!({ "name": "Hannover", "lat": 52.37, "lon": 9.73 })).unwrap())).unwrap();
    p.f[0].changed();

    let names = |i: usize| p.f[i].store().designs().iter().map(|d| d.id.clone()).collect::<Vec<_>>();
    let mut seen = Vec::new();
    for from in [0, 1, 0, 1] {
        // Beide zugleich: Wer eben gefragt wurde, wartet drei Sekunden.
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let mut far = Far { to: &p.f[1 - from], from, seen: vec![] };
            let r = p.f[from].node().exchange(IDS[1 - from], &mut far);
            seen.append(&mut far.seen);
            if r == Outcome::Same {
                break;
            }
            assert!(r == Outcome::Busy && Instant::now() < end, "{r:?} {:?} {:?}", p.f[from].node().frames().peers, &seen[seen.len().saturating_sub(4)..]);
            std::thread::sleep(Duration::from_millis(300));
        }
        assert_eq!(p.f[from].node().frames().peers[0].held, 10, "neun Seiten und Home Assistant");
    }
    let all = seen.join("\n");
    assert!(all.contains("Suppe") && all.contains("52.37"), "Ort und Wetter gehen überall");
    let at = all.find("geheim").map(|i| all[i.saturating_sub(200)..(i + 100).min(all.len())].to_string());
    assert_eq!(at, None);
    for i in [0, 1] {
        assert!(["wetter0", "wetter1", "text0", "text1"].iter().all(|n| names(i).iter().any(|x| x == n)), "{:?}", names(i));
        assert_eq!(secret.iter().filter(|s| names(i).iter().any(|x| x == s.0)).count(), [5, 4][i]);
    }
    assert!(p.f[1].store().prefs().place.is_some());
    // Auch wer ausdrücklich danach fragt, bekommt nichts.
    let mut ask: Value = serde_json::from_str(all.lines().next().unwrap()).unwrap();
    ask["msg"] = json!({ "type": "get", "keys": ["design/kalender", "design/wetter0", "hass"] });
    let mut got = Value::Null;
    for _ in 0..2 {
        let sealed = eink_sync::seal(&KEY, &request_aad(IDS[0], IDS[1]), ask.to_string().as_bytes());
        let mut far = Far { to: &p.f[1], from: 0, seen: vec![] };
        far.post_far("", &sealed, Duration::ZERO).unwrap();
        got = serde_json::from_str(&far.seen[1]).unwrap();
        ask["run"] = got["run"].clone();
    }
    let items = got["reply"]["items"].as_array().unwrap_or_else(|| panic!("{got}"));
    assert_eq!(items.iter().map(|i| i["key"].as_str().unwrap()).collect::<Vec<_>>(), ["design/wetter0"]);

    // Zurück im gemeinsamen WLAN kommt alles an, der Zähler ist weg.
    let end = Instant::now() + Duration::from_secs(20);
    while p.f[0].node().exchange(IDS[1], &mut Near(&p.f[1], 0)) != Outcome::Same || p.f[0].node().frames().peers[0].held > 0 {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(300));
    }
    for i in [0, 1] {
        assert!(secret.iter().all(|s| names(i).iter().any(|x| x == s.0)));
    }
    assert!(p.f[1].store().hass().is_some_and(|h| h.token == "geheim-token"));
}

pub(crate) fn set_page(p: &Pair, i: usize, name: &str, elements: Value, canvas: Value) -> String {
    let id = p.f[i].store().create_design(name, serde_json::from_value(elements).unwrap(), serde_json::from_value(canvas).unwrap(), jiff::Timestamp::now()).unwrap().id;
    p.f[i].changed();
    id
}

pub(crate) fn el(n: usize, kind: &str, props: Value) -> Value {
    json!({ "id": format!("e{n}"), "type": kind, "x": 0, "y": 0, "width": 300, "height": 200, "zIndex": n, "properties": props })
}

pub(crate) fn flat() -> Value {
    json!({ "width": 800, "height": 480, "background": "#FFFFFF" })
}

impl Pair {
    fn copy(&self, ids: &[&str], show: bool) -> Take {
        let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        self.f[1].take_start(IDS[0], PAGES, &ids, show).unwrap();
        self.end()
    }
}

#[test]
fn no_secret_leaves_with_a_page_in_any_message() {
    let p = pair(true);
    let hide = p.photo(0, 7, false);
    let show = p.photo(0, 8, false);
    p.f[0].store().edit_photos(|b| {
        b.photos.entry(hide.clone()).or_default().hidden = true;
        b.albums.push(Album { id: "a-1".into(), name: "geheim-album".into(), photos: vec![hide.clone(), show.clone()] });
    }).unwrap();
    p.f[0].store().set_hass(&HassConfig { base_url: "http://geheim-haus.local:8123".into(), token: "geheim-token".into() }).unwrap();
    let all = json!([
        el(1, "widget_calendar", json!({ "icalUrl": "https://kalender.example/geheim-1/basic", "calendars": [{ "name": "Oma" }, { "name": "geheim-a", "icalUrl": "kalender.example/geheim-2" }] })),
        el(2, "widget_pickups", json!({ "icalUrl": "https://entsorger.example/geheim-3", "pickups": [{ "day": "2027-01-04", "title": "geheim-4" }] })),
        el(3, "widget_qr", json!({ "wifi": { "ssid": "geheim-5", "password": "geheim-6" } })),
        el(4, "widget_qr", json!({ "content": " WIFI:T:WPA;S:geheim-7;P:geheim-8;;" })),
        el(5, "text", json!({ "content": "Abo: webcal://kalender.example/geheim-9", "text": "WIFI:T:WPA;S:geheim-b;P:geheim-c;;" })),
        el(6, "widget_custom", json!({ "url": "https://haus.example/api?key=geheim-10", "jsonPath": "a" })),
        el(7, "widget_news", json!({ "feedUrl": "https://feed.example/geheim-11" })),
        el(8, "widget_hass", json!({ "entityId": "sensor.geheim_12" })),
        el(9, "shape", json!({ "qrOf": "geheim-13", "fill": "#000000" })),
        el(10, "image", json!({ "src": hide })),
        el(11, "image", json!({ "source": { "kind": "album", "album": "a-1" } })),
        el(12, "text", json!({ "fill": "password", "text": "geheim-14" })),
        el(13, "neu", json!({ "irgendwas": "geheim-15" })),
        el(14, "text", json!({ "text": "Suppe", "unbekannt": "geheim-16" })),
    ]);
    let id = set_page(&p, 0, "Alles", all.clone(), json!({ "width": 800, "height": 480, "background": "#FFFFFF", "notiz": "geheim-17" }));
    let own = p.f[0].store().create_template("Vorlage", "geheim-18", Canvas::default(), serde_json::from_value(all).unwrap(), jiff::Timestamp::now()).unwrap().id;

    let list = p.f[1].look(IDS[0], PAGES, 0).unwrap().list;
    let entry = list.iter().find(|x| x.id == id).unwrap();
    assert!(["calendar", "devices", "wifi", "photo", "feed", "url"].iter().all(|g| entry.gaps.iter().any(|x| x == g)), "{:?}", entry.gaps);
    assert!(list.iter().any(|x| x.id == own && x.template));
    assert!(p.f[1].peek(IDS[0], PAGES, std::slice::from_ref(&id)).unwrap().is_empty(), "kein Bild mit WLAN-Code oder ausgeblendetem Foto");
    let t = p.copy(&[&id, &own], false);
    assert_eq!((t.state, t.added.len(), t.failed), (TakeState::Done, 2, 0), "{t:?}");

    let dir = p.f[0].store().dir().to_path_buf();
    let hidden = std::fs::read(dir.join("uploaded_images").join(&hide)).unwrap();
    let mut whole = Vec::new();
    for (_, b) in SAID.lock().unwrap().iter().filter(|(d, _)| *d == dir) {
        whole.extend_from_slice(b);
    }
    let has = |n: &[u8]| whole.windows(n.len()).any(|w| w == n);
    assert!(has(b"Suppe") && has(b"seite.json"), "die Prüfung sieht den Inhalt");
    assert!(!has(b"geheim"), "{:?}", whole.windows(6).position(|w| w == b"geheim").map(|i| String::from_utf8_lossy(&whole[i.saturating_sub(120)..i + 20]).into_owned()));
    assert!(!has(hide.as_bytes()) && !has(&hidden[hidden.len() / 2..hidden.len() / 2 + 64]), "das ausgeblendete Foto");

    // Drüben steht an jeder Stelle, was noch fehlt.
    let made = p.f[1].store().design(&t.added[0]).unwrap();
    let todo = |n: &str| made.elements.iter().find(|e| e.id == n).and_then(|e| e.properties.get("todo")).and_then(Value::as_str).map(String::from);
    for (n, want) in [("e1", "calendar"), ("e2", "calendar"), ("e3", "wifi"), ("e6", "url"), ("e7", "feed"), ("e8", "devices"), ("e10", "photo")] {
        assert_eq!(todo(n).as_deref(), Some(want), "{n}");
    }
    assert!(made.elements.iter().any(|e| e.kind == "widget_qr" && e.id.starts_with("wlan-")), "der gemalte Code");
    assert_eq!(p.f[1].store().photos().albums.len(), 1);
}

#[test]
fn a_page_brings_its_photo_once_and_undo_leaves_the_rest() {
    let p = pair(true);
    let (a, b) = (p.photo(0, 1, false), p.photo(0, 2, false));
    let one = set_page(&p, 0, "Küche", json!([el(1, "image", json!({ "src": a })), el(2, "image", json!({ "src": b }))]), flat());
    let two = set_page(&p, 0, "Flur", json!([el(1, "image", json!({ "src": a }))]), json!({ "width": 480, "height": 800, "background": "#FF0000" }));
    // Foto a liegt hier schon, dazu eine eigene Seite gleichen Namens.
    assert_eq!((p.start(&[&a], false).unwrap().total, p.end().added.len()), (1, 1));
    let mine = set_page(&p, 1, "Küche", json!([el(1, "text", json!({ "text": "meins" }))]), flat());
    let before = p.f[1].store().design(&mine).unwrap();

    let t = p.copy(&[&one, &two], false);
    assert_eq!((t.state, t.added.len(), t.what.as_str()), (TakeState::Done, 2, "pages"));
    assert_eq!(p.mine().iter().filter(|n| !eink_core::is_bundled(n)).count(), 2, "a nicht doppelt");
    let got = p.f[1].store().design(&t.added[0]).unwrap();
    assert_eq!(got.name, "Küche (2)");
    assert_eq!(p.f[1].store().design(&t.added[1]).unwrap().canvas.width, 480);
    assert!(p.f[1].look(IDS[0], PAGES, 0).unwrap().list.iter().filter(|x| [&one, &two].contains(&&x.id)).all(|x| x.here));
    assert_eq!(p.copy(&[&one], false).here, 1, "schon hier");
    p.f[1].store().delete_design(&t.added[0]).unwrap();
    p.f[1].store().delete_design(&t.added[1]).unwrap();

    let t = p.copy(&[&one], true);
    assert_eq!(p.f[1].shown_page(), Some(t.added[0].clone()));
    assert_eq!(p.f[1].take_back().unwrap().state, TakeState::Undone);
    assert_eq!(p.f[1].shown_page(), None);
    let store = p.f[1].store();
    assert!(store.design(&t.added[0]).is_err());
    assert_eq!(store.design(&mine).unwrap().elements, before.elements);
    assert!(p.mine().contains(&a), "war vorher da");
}

#[test]
fn a_page_changed_or_hidden_while_copying_does_not_leak() {
    let p = pair(true);
    let big = p.photo(0, 3, true);
    let id = set_page(&p, 0, "Groß", json!([el(1, "image", json!({ "src": big }))]), flat());
    let (store, name, mut n) = (p.f[0].store().clone(), big.clone(), 0);
    p.hook(move |m| {
        if is(m, "piece") {
            n += 1;
            if n == 2 {
                store.edit_photos(|b| b.photos.entry(name.clone()).or_default().hidden = true).unwrap();
            }
        }
        true
    });
    let t = p.copy(&[&id], false);
    assert_eq!((t.state, t.failed, t.added.len()), (TakeState::Done, 1, 0));
    assert_eq!(p.parts(), 1, "der Anfang bleibt nur als Teildatei");
    let t = p.copy(&[&id], false);
    assert_eq!((t.added.len(), t.gaps), (1, vec!["photo".to_string()]));
    assert!(p.f[1].take_start(IDS[0], PAGES, &["../auth".into()], false).is_err());
    assert!(p.f[1].take_start(IDS[0], "designs", std::slice::from_ref(&id), false).is_err());
    let t = p.copy(&["design_gibtesnicht"], false);
    assert_eq!(t.failed, 1);
}
