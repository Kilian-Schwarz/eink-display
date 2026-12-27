//! Zählt Laufzeit und Rechenzeit fürs Tagesprotokoll, daraus schätzt
//! `eink_core::energy` den Stromverbrauch. Es wird nur abgelesen, was der
//! Kernel ohnehin mitzählt, also genügt alle paar Stunden ein Blick.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eink_core::energy::{self, Facts, CPU_S, FAST_S, ON_S, PLUG_MWH, PLUG_S};
use eink_core::source::{SourceData, SourceKey};
use eink_core::{Clock, Fetcher, Store};
use eink_sources::HttpFetcher;
use jiff::civil::Date;
use jiff::{SignedDuration, Zoned};
use serde::{Deserialize, Serialize};

use crate::engine::lock;
use crate::own::Own;

/// So kurz nach dem Einschalten zählt die Zeit davor mit: Dann hat das
/// Programm den Start selbst erlebt.
const BOOT: f64 = 600.0;
/// Mehr zieht kein Rahmen; ein Sprung im Zähler der Steckdose ist kein Verbrauch.
const PLUG_MAX_W: f64 = 60.0;
/// USER_HZ, unter Linux auf allen Geräten 100.
const TICKS: f64 = 100.0;

/// Stand der letzten Ablesung. Liegt in `/run`: übersteht einen Neustart des
/// Dienstes, nicht den des Geräts, genau wie die Zähler des Kernels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Mark {
    up_s: f64,
    cpu_s: f64,
    plug: Option<Plug>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Plug {
    entity: String,
    wh: f64,
    up_s: f64,
}

/// Bruchteile einer Sekunde gehen nicht verloren, sondern kommen beim nächsten
/// Mal dazu.
pub struct Meter {
    store: Store,
    root: PathBuf,
    mark: PathBuf,
    clock: Arc<dyn Clock>,
    own: Own,
    last: Mutex<Option<Mark>>,
}

impl Meter {
    pub fn new(store: Store, clock: Arc<dyn Clock>, own: Own) -> Self {
        let run = std::env::var_os("RUNTIME_DIRECTORY").map_or_else(|| "/run/eink".into(), PathBuf::from);
        Self::at(store, clock, own, "/".into(), run.join("energie.json"))
    }

    fn at(store: Store, clock: Arc<dyn Clock>, own: Own, root: PathBuf, mark: PathBuf) -> Self {
        let last = std::fs::read(&mark).ok().and_then(|b| serde_json::from_slice(&b).ok());
        Meter { store, root, mark, clock, own, last: Mutex::new(last) }
    }

    fn now(&self) -> Zoned {
        self.clock.now().to_zoned(crate::timezone(&self.store.prefs().timezone))
    }

    /// Liest ab und zählt. Ohne gestellte Uhr wäre der Tag geraten; die Zähler
    /// des Kernels laufen weiter, nichts geht verloren.
    pub fn read(&self) {
        if self.clock.synced() {
            self.count(&self.now());
        } else {
            self.begin();
        }
    }

    /// Merkt sich ohne Uhr nur den Anfang. Kommt die Zeit erst Tage später vom
    /// Handy, fehlt sonst alles davor.
    fn begin(&self) {
        let Some((up_s, cpu_s)) = kernel(&self.root) else { return };
        let mut last = lock(&self.last);
        if last.as_ref().is_some_and(|m| m.up_s <= up_s && m.cpu_s <= cpu_s) {
            return;
        }
        let mark = if up_s < BOOT { Mark::default() } else { Mark { up_s, cpu_s, plug: None } };
        self.save(&mark);
        *last = Some(mark);
    }

    fn count(&self, now: &Zoned) {
        let Some((up_s, cpu_s)) = kernel(&self.root) else { return };
        let mut last = lock(&self.last);
        let from = match last.take() {
            Some(m) if m.up_s <= up_s && m.cpu_s <= cpu_s => m,
            _ if up_s < BOOT => Mark::default(),
            // Die Zeit vor dem ersten Start des Programms gehört nicht dazu.
            _ => Mark { up_s, cpu_s, plug: None },
        };
        let (on, cpu) = ((up_s - from.up_s).floor(), (cpu_s - from.cpu_s).floor());
        self.store.leben_an(on as u64);
        // Ein sendender Hotspot kennt kein Stromsparen, die Einstellung ruht dann.
        let fast = self.store.prefs().fast_wifi && !self.own.sure();
        for (day, share) in split(now, on) {
            self.store.count_on(day, ON_S, (on * share).round() as u64);
            self.store.count_on(day, CPU_S, (cpu * share).round() as u64);
            if fast {
                self.store.count_on(day, FAST_S, (on * share).round() as u64);
            }
        }
        let mark = Mark { up_s: from.up_s + on, cpu_s: from.cpu_s + cpu, plug: from.plug };
        self.save(&mark);
        *last = Some(mark);
    }

    fn save(&self, mark: &Mark) {
        // Fehlt der Ordner, zählt nach einem Neustart des Dienstes nur die Zeit seither.
        if let Ok(b) = serde_json::to_vec(mark) {
            let _ = std::fs::write(&self.mark, b);
        }
    }

    /// Dazu die Steckdose, falls eine gewählt ist. Wartet auf das Netz.
    pub fn read_plug(&self) {
        self.read();
        let entity = self.store.prefs().energy.plug;
        if entity.is_empty() || !self.clock.synced() || self.own.offline() {
            return;
        }
        let key = SourceKey::Hass { entity: entity.clone() };
        match HttpFetcher::new(self.store.clone()).fetch(&key, self.clock.now()) {
            Ok(SourceData::Hass(s)) => match watt_hours(&s.state, &s.unit) {
                Some(wh) => self.plug(&entity, wh, &self.now()),
                None => log::warn!("Steckdose: kein Zählerstand in kWh"),
            },
            Ok(_) => {}
            Err(e) => log::warn!("Steckdose: {e:?}"),
        }
    }

    fn plug(&self, entity: &str, wh: f64, now: &Zoned) {
        let mut last = lock(&self.last);
        let Some(mark) = last.as_mut() else { return };
        let up_s = mark.up_s;
        if let Some(old) = mark.plug.take().filter(|p| p.entity == entity) {
            let (span, used) = (up_s - old.up_s, wh - old.wh);
            if span >= 1.0 && used >= 0.0 && used * 3600.0 / span <= PLUG_MAX_W {
                for (day, share) in split(now, span) {
                    self.store.count_on(day, PLUG_S, (span * share).round() as u64);
                    self.store.count_on(day, PLUG_MWH, (used * 1000.0 * share).round() as u64);
                }
            }
        }
        mark.plug = Some(Plug { entity: entity.into(), wh, up_s });
        self.save(mark);
    }

    pub fn report(&self) -> energy::Report {
        self.read();
        let prefs = self.store.prefs();
        let facts = Facts {
            model: model(&self.root),
            vpn: vpn(&self.root),
            fast_wifi: prefs.fast_wifi && !self.own.sure(),
            own_hotspot: self.own.sure(),
            price_ct: prefs.energy.price_ct,
            today: self.now().date().to_string(),
        };
        energy::report(&self.store.diary(), &prefs.energy, &facts)
    }
}

pub fn model(root: &Path) -> String {
    let raw = std::fs::read(root.join("proc/device-tree/model")).unwrap_or_default();
    String::from_utf8_lossy(&raw).trim_end_matches('\0').into()
}

fn vpn(root: &Path) -> bool {
    std::fs::read_dir(root.join("sys/class/net")).is_ok_and(|d| {
        d.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            ["wt", "wg", "tailscale"].iter().any(|p| name.starts_with(p))
        })
    })
}

/// Laufzeit und Rechenzeit seit dem Einschalten; Rechenzeit auf alle Kerne umgelegt.
fn kernel(root: &Path) -> Option<(f64, f64)> {
    let up = std::fs::read_to_string(root.join("proc/uptime")).ok()?;
    let up: f64 = up.split_whitespace().next()?.parse().ok()?;
    let stat = std::fs::read_to_string(root.join("proc/stat")).ok()?;
    let all: Vec<f64> = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    let cores = stat.lines().filter(|l| l.starts_with("cpu") && !l.starts_with("cpu ")).count().max(1);
    // user nice system idle iowait irq softirq steal
    let busy: f64 = all.iter().take(8).enumerate().filter(|(i, _)| !matches!(i, 3 | 4)).map(|(_, v)| v).sum();
    Some((up, busy / TICKS / cores as f64))
}

/// Verteilt die letzten `seconds` auf die Kalendertage, Anteile zusammen 1.
fn split(now: &Zoned, seconds: f64) -> Vec<(Date, f64)> {
    let Ok(span) = SignedDuration::try_from(Duration::from_secs_f64(seconds.max(0.0))) else { return Vec::new() };
    let mut out = Vec::new();
    let (mut end, Ok(begin)) = (now.clone(), now.checked_sub(span)) else { return vec![(now.date(), 1.0)] };
    if span.is_zero() {
        return vec![(now.date(), 1.0)];
    }
    // Eine Obergrenze, falls die Uhr verrückt spielt.
    for _ in 0..400 {
        let day = end.clone();
        let Ok(start) = day.start_of_day() else { break };
        // Um Mitternacht gehört das Stück zum Tag davor.
        let (date, start) = if start == end {
            let Ok(before) = end.checked_sub(SignedDuration::from_secs(1)) else { break };
            let Ok(s) = before.start_of_day() else { break };
            (before.date(), s)
        } else {
            (day.date(), start)
        };
        let start = if start < begin { begin.clone() } else { start };
        out.push((date, end.duration_since(&start).as_secs_f64() / seconds));
        if start <= begin {
            break;
        }
        end = start;
    }
    out
}

fn watt_hours(state: &str, unit: &str) -> Option<f64> {
    let n: f64 = state.trim().parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0)?;
    match unit.trim() {
        "Wh" => Some(n),
        "kWh" => Some(n * 1e3),
        "MWh" => Some(n * 1e6),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bench {
        dir: PathBuf,
        store: Store,
    }

    impl Bench {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("eink-energie-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("data")).unwrap();
            std::fs::create_dir_all(dir.join("proc/device-tree")).unwrap();
            std::fs::create_dir_all(dir.join("sys/class/net/wlan0")).unwrap();
            std::fs::write(dir.join("proc/device-tree/model"), "Raspberry Pi Zero W Rev 1.1\0").unwrap();
            let store = Store::open(&dir.join("data")).unwrap();
            Bench { dir, store }
        }

        /// Laufzeit und Rechenzeit in Sekunden.
        fn kernel(&self, up: u64, cpu: u64) {
            std::fs::write(self.dir.join("proc/uptime"), format!("{up}.50 1.0\n")).unwrap();
            let t = cpu * 100;
            std::fs::write(self.dir.join("proc/stat"), format!("cpu  {t} 0 0 9999 77 0 0 0 0 0\ncpu0 {t} 0 0 9999 77 0 0 0 0 0\nintr 1\n")).unwrap();
        }

        fn meter(&self) -> Meter {
            Meter::at(self.store.clone(), Arc::new(eink_core::SystemClock::new()), Own::never(), self.dir.clone(), self.dir.join("energie.json"))
        }

        fn sum(&self, day: &str, kind: &str) -> u64 {
            self.store.diary().periods.get(day).and_then(|e| e.get(kind)).map_or(0, |e| e.n)
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn at(s: &str) -> Zoned {
        format!("{s}[Europe/Berlin]").parse().unwrap()
    }

    #[test]
    fn a_span_over_midnight_goes_to_both_days() {
        let b = Bench::new("mitternacht");
        b.kernel(300, 100);
        let m = b.meter();
        m.count(&at("2027-03-01T20:00:00"));
        assert_eq!((b.sum("2027-03-01", ON_S), b.sum("2027-03-01", CPU_S)), (300, 100), "kurz nach dem Einschalten zählt alles");
        b.kernel(300 + 6 * 3600, 700);
        m.count(&at("2027-03-02T02:00:00"));
        assert_eq!(b.sum("2027-03-01", ON_S), 300 + 4 * 3600);
        assert_eq!(b.sum("2027-03-02", ON_S), 2 * 3600);
        assert_eq!((b.sum("2027-03-01", CPU_S), b.sum("2027-03-02", CPU_S)), (500, 200));
    }

    #[test]
    fn nothing_is_invented_for_the_time_before() {
        let b = Bench::new("vorher");
        b.kernel(90_000, 5000);
        let m = b.meter();
        m.count(&at("2027-03-01T20:00:00"));
        assert_eq!(b.sum("2027-03-01", ON_S), 0);
        b.kernel(90_600, 5060);
        m.count(&at("2027-03-01T20:10:00"));
        assert_eq!((b.sum("2027-03-01", ON_S), b.sum("2027-03-01", CPU_S)), (600, 60));
    }

    #[test]
    fn restart_of_the_service_counts_on_reboot_starts_new() {
        let b = Bench::new("neustart");
        b.kernel(100, 10);
        b.meter().count(&at("2027-03-01T10:00:00"));
        b.kernel(4000, 50);
        b.meter().count(&at("2027-03-01T11:05:00"));
        assert_eq!((b.sum("2027-03-01", ON_S), b.sum("2027-03-01", CPU_S)), (4000, 50));
        // Neu eingeschaltet: Die Zähler beginnen von vorn.
        b.kernel(200, 20);
        b.meter().count(&at("2027-03-01T15:00:00"));
        assert_eq!((b.sum("2027-03-01", ON_S), b.sum("2027-03-01", CPU_S)), (4200, 70));
    }

    #[test]
    fn a_time_that_comes_late_does_not_lose_the_hours_before() {
        let b = Bench::new("spaet");
        let clock = Arc::new(eink_core::testing::FakeClock::at("2027-03-01T08:00:00+01:00[Europe/Berlin]"));
        clock.set_synced(false);
        let m = Meter::at(b.store.clone(), clock.clone(), Own::never(), b.dir.clone(), b.dir.join("energie.json"));
        b.kernel(300, 10);
        m.read();
        assert!(b.store.diary().periods.is_empty());
        b.kernel(7200, 100);
        clock.set_from_phone("2027-03-05T12:00:00Z".parse().unwrap()).unwrap();
        m.read();
        assert_eq!((b.sum("2027-03-05", ON_S), b.sum("2027-03-05", CPU_S)), (7200, 100));
    }

    #[test]
    fn plug_counts_differences_and_ignores_jumps() {
        let b = Bench::new("steckdose");
        let m = b.meter();
        let step = |up: u64, wh: f64, t: &str| {
            b.kernel(up, 1);
            m.count(&at(t));
            m.plug("sensor.rahmen", wh, &at(t));
        };
        step(100, 5000.0, "2027-03-01T10:00:00");
        assert_eq!(b.sum("2027-03-01", PLUG_S), 0);
        step(3700, 5001.0, "2027-03-01T11:00:00");
        assert_eq!((b.sum("2027-03-01", PLUG_S), b.sum("2027-03-01", PLUG_MWH)), (3600, 1000));
        // Zähler zurückgesetzt, dann Sprung.
        step(7300, 3.0, "2027-03-01T12:00:00");
        step(10_900, 9000.0, "2027-03-01T13:00:00");
        assert_eq!(b.sum("2027-03-01", PLUG_MWH), 1000);
        step(14_500, 9000.5, "2027-03-01T14:00:00");
        assert_eq!((b.sum("2027-03-01", PLUG_S), b.sum("2027-03-01", PLUG_MWH)), (7200, 1500));
    }

    #[test]
    fn split_follows_the_clock_change() {
        let parts = split(&at("2027-03-29T00:00:00"), 23.0 * 3600.0);
        assert_eq!(parts, [("2027-03-28".parse().unwrap(), 1.0)]);
        let total: f64 = split(&at("2027-03-29T05:00:00"), 100.0 * 3600.0).iter().map(|p| p.1).sum();
        assert!((total - 1.0).abs() < 1e-9);
    }

    #[test]
    fn only_a_counter_is_a_counter() {
        assert_eq!(watt_hours("1.5", "kWh"), Some(1500.0));
        assert_eq!(watt_hours("12", "W"), None);
        assert_eq!(watt_hours("unavailable", "kWh"), None);
    }

    #[test]
    fn report_reads_the_board() {
        let b = Bench::new("bericht");
        b.kernel(300, 3);
        let r = b.meter().report();
        assert_eq!(r.model, "Raspberry Pi Zero W Rev 1.1");
        assert!(r.known && r.watts.is_some());
        std::fs::create_dir_all(b.dir.join("sys/class/net/wt0")).unwrap();
        assert!(b.meter().report().tips.iter().any(|t| t.id == "vpn"));
    }
}
