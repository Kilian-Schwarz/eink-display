//! Andere Rahmen im Heimnetz, zum Öffnen im Browser. Wer auch immer fragt: Es
//! läuft höchstens eine Suche, höchstens eine je Minute, und niemand wartet.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eink_core::{Neighbour, Neighbours};
use eink_sync::{Finder, PeerLink};

use crate::engine::lock;

const EVERY: Duration = Duration::from_secs(60);
/// So lange gilt der letzte Fund als Antwort. Lang, weil jede Frage nach einem
/// alten Stand sofort neu sucht: Wer weg ist, verschwindet nach Sekunden, und
/// `eink.local` weiß auch nach Wochen gleich, ob es etwas auszuwählen gibt.
const KEEP: Duration = Duration::from_secs(30 * 86400);
const FIND: Duration = Duration::from_secs(3);
/// Wer viele falsche Antworten schickt, beschäftigt den Rahmen nicht länger.
const ASK: Duration = Duration::from_secs(10);
const MAX_ASKED: usize = 16;
const MAX_FRAMES: usize = 8;
const MAX_NAME: usize = 40;

#[derive(Default)]
pub struct Cache(Mutex<State>);

#[derive(Default)]
struct State {
    begun: Option<Duration>,
    running: bool,
    found: Vec<Neighbour>,
    found_at: Duration,
}

impl Cache {
    /// Der letzte Stand, sofort. `look` läuft bei Bedarf in einem eigenen Faden.
    pub fn ask(self: &Arc<Self>, now: Duration, look: impl FnOnce() -> Vec<Neighbour> + Send + 'static) -> Neighbours {
        let mut s = lock(&self.0);
        if now.saturating_sub(s.found_at) > KEEP {
            s.found.clear();
        }
        let due = !s.running && s.begun.is_none_or(|b| now.saturating_sub(b) >= EVERY);
        if due {
            (s.begun, s.running) = (Some(now), true);
        }
        let answer = Neighbours { frames: s.found.clone(), searching: s.running };
        drop(s);
        if due {
            let me = Running(self.clone());
            let begun = std::thread::Builder::new().name("nachbarn".into()).spawn(move || {
                let found = look();
                let mut s = lock(&me.0 .0);
                (s.found, s.found_at) = (found, now);
            });
            if let Err(e) = begun {
                log::warn!("Suche nach Rahmen: {e}");
            }
        }
        answer
    }
}

/// Die Suche endet immer, auch wenn sie abstürzt oder gar nicht erst anläuft.
struct Running(Arc<Cache>);

impl Drop for Running {
    fn drop(&mut self) {
        lock(&self.0 .0).running = false;
    }
}

/// Eine Suche: Wer antwortet, muss sich als Rahmen melden.
pub fn look(me: &str, finder: &mut dyn Finder, link: &mut dyn PeerLink) -> Vec<Neighbour> {
    let mut found: Vec<(String, Neighbour)> = Vec::new();
    let list = finder.find(FIND);
    let begin = Instant::now();
    // Wer beim ersten Mal nicht antwortet, malt vielleicht gerade: am Ende noch einmal.
    let mut open: VecDeque<_> = list.into_iter().map(|a| (a, true)).collect();
    let mut asked = 0;
    while let Some((addr, first)) = open.pop_front() {
        if found.len() >= MAX_FRAMES || asked >= MAX_ASKED || begin.elapsed() >= ASK {
            break;
        }
        let Some(url) = url(addr) else { continue };
        asked += 1;
        let Ok(card) = link.hello(&addr.to_string()) else {
            if first {
                open.push_back((addr, false));
            }
            continue;
        };
        if card.id == me || !eink_sync::crypto::valid_id(&card.id) || found.iter().any(|(id, _)| *id == card.id) {
            continue;
        }
        found.push((card.id, Neighbour { name: name(&card.name), url }));
    }
    let mut out: Vec<Neighbour> = found.into_iter().map(|(_, n)| n).collect();
    out.sort_by(|a, b| (a.name.to_lowercase(), &a.url).cmp(&(b.name.to_lowercase(), &b.url)));
    out
}

/// Nur private IPv4-Adressen und nur http. Adresse und Anschluss sind Zahlen,
/// daraus kann kein anderer Link werden.
fn url(addr: SocketAddr) -> Option<String> {
    let SocketAddr::V4(v4) = addr else { return None };
    if !(v4.ip().is_private() || v4.ip().is_link_local()) || v4.port() == 0 {
        return None;
    }
    Some(if v4.port() == 80 { format!("http://{}", v4.ip()) } else { format!("http://{v4}") })
}

/// Reiner Text: keine Steuerzeichen, nichts Unsichtbares, keine Schreibrichtung.
fn name(s: &str) -> String {
    let hidden = |c: char| {
        c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let clean: String = s.chars().filter(|c| !hidden(*c)).take(MAX_NAME).collect();
    let clean = clean.trim();
    if clean.is_empty() { "Paper Pictures".into() } else { clean.into() }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;

    use eink_core::{FrameCard, PanelInfo, PanelMode};
    use eink_sync::LinkError;

    use super::*;

    /// Letztes Feld: Wer darin steht, antwortet erst beim zweiten Mal.
    struct Net(Vec<&'static str>, HashMap<&'static str, (&'static str, String)>, Vec<String>, Vec<&'static str>);

    struct Found(Vec<SocketAddr>);

    impl Finder for Found {
        fn find(&mut self, _: Duration) -> Vec<SocketAddr> {
            self.0.clone()
        }
    }

    impl PeerLink for Net {
        fn post(&mut self, _: &str, _: &str, _: Option<&str>, _: &[u8], _: Duration) -> Result<Vec<u8>, LinkError> {
            panic!("hier wird nur gefragt")
        }
        fn hello(&mut self, addr: &str) -> Result<FrameCard, LinkError> {
            self.2.push(addr.into());
            if self.3.contains(&addr) && self.2.iter().filter(|a| *a == addr).count() == 1 {
                return Err(LinkError::Unreachable);
            }
            let (id, name) = self.1.get(addr).ok_or(LinkError::Unreachable)?;
            Ok(FrameCard {
                id: (*id).into(),
                name: name.clone(),
                panel: PanelInfo { model: String::new(), width: 1, height: 1, mode: PanelMode::Mono, rotate180: false, live: true, takes_s: 1 },
                addr: "boese.example:80".into(),
                version: String::new(),
                paired: false,
            })
        }
    }

    fn run(net: &mut Net) -> Vec<Neighbour> {
        let mut list = Found(net.0.iter().map(|a| a.parse().unwrap()).collect());
        look("00000000000000aa", &mut list, net)
    }

    #[test]
    fn hostile_answers_give_no_link() {
        let card = |id, name: &str| (id, name.to_string());
        let mut net = Net(
            vec![
                "192.168.1.5:80", "192.168.1.6:8080", "8.8.8.8:80", "127.0.0.1:80", "100.64.0.1:80", "[fd00::1]:80", "0.0.0.0:80",
                "192.168.1.7:80", "192.168.1.8:80", "192.168.1.9:80", "192.168.1.10:0", "192.168.1.11:80",
            ],
            HashMap::from([
                ("192.168.1.5:80", card("00000000000000bb", "<img src=x onerror=alert(1)>\u{202e}\n\0")),
                ("192.168.1.6:8080", card("00000000000000cc", " \u{200b} ")),
                ("8.8.8.8:80", card("00000000000000dd", "fremd")),
                ("127.0.0.1:80", card("00000000000000de", "selbst")),
                ("192.168.1.7:80", card("00000000000000aa", "dieser Rahmen")),
                ("192.168.1.8:80", card("00000000000000bb", "noch einmal")),
                ("192.168.1.9:80", card("javascript:alert(1)", "keine Kennung")),
                ("192.168.1.11:80", card("00000000000000ee", &"ä".repeat(5000))),
            ]),
            Vec::new(),
            Vec::new(),
        );
        let found = run(&mut net);
        let plain: Vec<(&str, &str)> = found.iter().map(|n| (n.name.as_str(), n.url.as_str())).collect();
        assert_eq!(
            plain,
            [
                ("<img src=x onerror=alert(1)>", "http://192.168.1.5"),
                ("Paper Pictures", "http://192.168.1.6:8080"),
                (&*"ä".repeat(MAX_NAME), "http://192.168.1.11"),
            ],
            "Name bleibt Text, die Adresse aus der Auskunft zählt nicht"
        );
        assert!(!net.2.iter().any(|a| a.starts_with('8') || a.starts_with("127") || a.starts_with('[')), "Fremde werden nicht einmal gefragt");
    }

    #[test]
    fn a_busy_frame_is_asked_once_more() {
        let card = |id, name: &str| (id, name.to_string());
        let all = vec!["10.0.0.2:80", "10.0.0.3:80", "10.0.0.4:80"];
        let known = HashMap::from([("10.0.0.2:80", card("00000000000000bb", "Bad")), ("10.0.0.3:80", card("00000000000000cc", "Flur"))]);
        let mut net = Net(all, known, Vec::new(), vec!["10.0.0.2:80"]);
        assert_eq!(run(&mut net).iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Bad", "Flur"]);
        assert_eq!(net.2.len(), 5, "wer gar nicht antwortet, wird genau zweimal gefragt");
    }

    #[test]
    fn a_flood_of_answers_is_cut_off() {
        let all: Vec<&'static str> = (1..200).map(|i| &*Box::leak(format!("10.0.0.{i}:80").into_boxed_str())).collect();
        let mut net = Net(all, HashMap::new(), Vec::new(), Vec::new());
        assert!(run(&mut net).is_empty());
        assert_eq!(net.2.len(), MAX_ASKED);
    }

    #[test]
    fn one_search_a_minute_and_nobody_waits() {
        let cache = Arc::new(Cache::default());
        let count = Arc::new(AtomicU32::new(0));
        let ask = |s: u64, gate: Option<mpsc::Receiver<()>>| {
            let n = count.clone();
            cache.ask(Duration::from_secs(s), move || {
                n.fetch_add(1, Ordering::SeqCst);
                if let Some(g) = gate {
                    let _ = g.recv();
                }
                vec![Neighbour { name: "Flur".into(), url: "http://10.0.0.2".into() }]
            })
        };
        let settled = || {
            while lock(&cache.0).running {
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let (go, gate) = mpsc::channel();
        let first = ask(5, Some(gate));
        assert!(first.frames.is_empty() && first.searching, "Antwort noch vor dem Ende der Suche");
        assert!(ask(500, None).searching, "keine zweite Suche neben der ersten");
        go.send(()).unwrap();
        settled();
        for _ in 0..50 {
            assert_eq!(ask(64, None).frames.len(), 1);
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(ask(65, None).searching);
        settled();
        assert_eq!(count.load(Ordering::SeqCst), 2);
        let old = ask(86400, None);
        assert!(old.frames.len() == 1 && old.searching, "der letzte Stand sofort, die Suche nebenher");
        settled();
        let late = 86400 + KEEP.as_secs();
        assert!(ask(late + 1, None).frames.is_empty(), "sehr Altes verschwindet");
        settled();
        cache.ask(Duration::from_secs(late + 100), || panic!("Suche stürzt ab"));
        settled();
        assert!(ask(late + 200, None).searching, "und die nächste läuft trotzdem");
        settled();
        cache.ask(Duration::from_secs(late + 300), Vec::new);
        settled();
        assert!(ask(late + 301, None).frames.is_empty(), "wer nicht mehr antwortet, ist nach einer Suche weg");
    }
}
