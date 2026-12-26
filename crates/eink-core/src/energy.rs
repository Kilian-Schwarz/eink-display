//! Stromverbrauch, geschätzt aus dem Tagesprotokoll (`diary.json`). Der Pi kann
//! seinen Strom nicht messen: Grundwerte je Gerät, dazu Laufzeit, Rechenzeit
//! und Bildwechsel. Die Zahlen sind Messungen und Herstellerangaben.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Diary;

/// Bezeichnungen im Tagesprotokoll. Sekunden, `PLUG_MWH` Milliwattstunden.
pub const ON_S: &str = "energy_on_s";
/// Rechenzeit, umgelegt auf alle Kerne: 60 = eine Minute Volllast.
pub const CPU_S: &str = "energy_cpu_s";
/// Zeit mit abgeschaltetem WLAN-Stromsparen.
pub const FAST_S: &str = "energy_fast_s";
/// Zeit, für die eine Steckdose gemessen hat, und was sie gemessen hat.
pub const PLUG_S: &str = "energy_plug_s";
pub const PLUG_MWH: &str = "energy_plug_mwh";
/// Takte einer Uhr mit Sekunden, in `panel_partial` mitgezählt.
pub const SECOND_TICKS: &str = "clock_seconds";

/// Haushaltsstrom im Mittel, BDEW-Strompreisanalyse 10/2026.
pub const DEFAULT_PRICE_CT: f64 = 37.3;

/// Netzteil nach den Mindestwerten der EU-Verordnung 2019/1782 für 5 V, 2,5 A.
const SUPPLY_EFFICIENCY: f64 = 0.80;
const SUPPLY_IDLE_W: f64 = 0.10;
/// Annahme: So viel braucht der ganze Funkchip, mehr kann Dösen nicht sparen.
const FAST_WIFI_W: f64 = 0.10;
/// 26,4 mW über 5 s laut Waveshare, großzügig gerundet.
const REFRESH_WH: f64 = 0.000_05;
/// Rechenzeit je Uhrtakt auf dem Zero W (Seitenaufbau kalt 1,3 bis 2,9 s).
const TICK_CPU_S: f64 = 3.0;
/// Uhr mit Sekunden, je Takt. Annahmen, am Rahmen nicht gemessen: 0,4 s Bild
/// mit 26,4 mW samt Spannungswandler, großzügig gerundet; übertragen werden
/// nur wenige Kilobyte.
const SECOND_WH: f64 = 0.000_01;
const SECOND_CPU_S: f64 = 0.06;
/// Anteil von NetBird auf dem Zero W: 87 s in 3,5 h.
const VPN_CPU_SHARE: f64 = 0.007;
/// Ein ruhiger Rahmen rechnet weit weniger.
const BUSY_CPU_SHARE: f64 = 0.10;
const HOURS_PER_YEAR: f64 = 8766.0;
const RECENT_DAYS: usize = 7;

/// Leistung der Platine an 5 V, ohne Netzteil.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Board {
    /// Leerlauf mit WLAN, ohne Monitor.
    pub idle_w: f64,
    /// Zusätzlich bei Volllast aller Kerne.
    pub cpu_w: f64,
}

impl Board {
    /// Nach `/proc/device-tree/model`. Ohne belegte Werte `None`.
    pub fn of(model: &str) -> Option<Board> {
        let board = |idle_w, cpu_w| Some(Board { idle_w, cpu_w });
        let m = model.trim_end_matches('\0');
        match m {
            _ if m.starts_with("Raspberry Pi Zero W") => board(0.55, 0.55),
            _ if m.starts_with("Raspberry Pi Zero 2 W") => board(0.6, 1.9),
            _ if m.starts_with("Raspberry Pi 3 Model B Plus") => None,
            _ if m.starts_with("Raspberry Pi 3 Model B") => board(1.25, 2.4),
            _ if m.starts_with("Raspberry Pi 4 Model B") => board(2.6, 3.6),
            _ if m.starts_with("Raspberry Pi 5") => board(3.0, 3.8),
            _ => None,
        }
    }
}

/// `eink.json`, Feld `energy`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergyPrefs {
    /// Cent je Kilowattstunde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_ct: Option<f64>,
    /// Zähler einer Steckdose in Home Assistant.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub plug: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured: Option<Measured>,
}

/// Eigener Messwert, der die Schätzung eicht.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    pub watts: f64,
    /// An der Steckdose (mit Netzteil) oder am USB-Kabel.
    pub at_plug: bool,
    /// Gemessen durch geschätzt, zum Zeitpunkt des Eintragens.
    #[serde(default = "one")]
    pub factor: f64,
}

fn one() -> f64 {
    1.0
}

impl EnergyPrefs {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn valid(&self) -> bool {
        self.price_ct.is_none_or(|p| (0.0..=500.0).contains(&p))
            && self.plug.len() <= 255
            && self.measured.is_none_or(|m| (0.05..=30.0).contains(&m.watts) && (0.01..=100.0).contains(&m.factor))
    }
}

/// Was außer dem Tagesprotokoll zählt.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub model: String,
    pub vpn: bool,
    pub fast_wifi: bool,
    /// Läuft mit eigenem Hotspot. Dafür gibt es keine Messung, die Grundwerte
    /// gelten für den Betrieb im WLAN.
    pub own_hotspot: bool,
    pub price_ct: Option<f64>,
    /// Heutiger Tag am Ort des Rahmens.
    pub today: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Period {
    /// `2027-03-01`, `2027-03` oder `2027`.
    pub key: String,
    pub wh: f64,
    /// So lange lief der Rahmen; der Rest ist nicht aufgezeichnet.
    pub hours: f64,
    /// Anteil, den eine Steckdose gemessen hat, 0 bis 1.
    pub measured: f64,
}

/// Mittlere Leistung an der Steckdose in Watt, nach Ursache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Parts {
    pub idle: f64,
    pub cpu: f64,
    pub wifi: f64,
    pub panel: f64,
    pub supply: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tip {
    pub id: &'static str,
    /// Ersparnis im Jahr.
    pub kwh_year: f64,
    /// Etwa Uhrtakte am Tag oder Prozent Rechenzeit.
    pub amount: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub today: String,
    pub model: String,
    /// `false`: Für dieses Gerät gibt es keine Grundwerte und keine Messung.
    pub known: bool,
    /// Eigener Hotspot: `watts` ist der Wert für das WLAN, der Funk ist nicht gemessen.
    pub own_hotspot: bool,
    pub since: Option<String>,
    pub watts: Option<f64>,
    /// Entfällt, wenn eine Steckdose misst oder kein Grundwert bekannt ist.
    pub parts: Option<Parts>,
    pub year_kwh: Option<f64>,
    pub price_ct: f64,
    pub price_is_default: bool,
    pub prefs: EnergyPrefs,
    pub days: Vec<Period>,
    pub months: Vec<Period>,
    pub years: Vec<Period>,
    pub tips: Vec<Tip>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Sum {
    on: f64,
    cpu: f64,
    fast: f64,
    plug_s: f64,
    plug_wh: f64,
    refreshes: f64,
    ticks: f64,
    seconds: f64,
}

impl Sum {
    fn of(events: &BTreeMap<String, crate::DiaryEvent>) -> Sum {
        let n = |k: &str| events.get(k).map_or(0.0, |e| e.n as f64);
        Sum {
            on: n(ON_S),
            cpu: n(CPU_S),
            fast: n(FAST_S),
            plug_s: n(PLUG_S),
            plug_wh: n(PLUG_MWH) / 1000.0,
            refreshes: n("panel_full") + (n("panel_partial") - n(SECOND_TICKS)).max(0.0),
            ticks: (n("panel_partial") - n(SECOND_TICKS)).max(0.0),
            seconds: n(SECOND_TICKS),
        }
    }

    fn add(&mut self, o: &Sum) {
        self.on += o.on;
        self.cpu += o.cpu;
        self.fast += o.fast;
        self.plug_s += o.plug_s;
        self.plug_wh += o.plug_wh;
        self.refreshes += o.refreshes;
        self.ticks += o.ticks;
        self.seconds += o.seconds;
    }

    /// Mittlere Leistung an der Steckdose, ungeeicht.
    fn parts(&self, b: &Board) -> Parts {
        let share = |s: f64| if self.on > 0.0 { (s / self.on).min(1.0) } else { 0.0 };
        let mut p = Parts {
            idle: b.idle_w,
            cpu: b.cpu_w * share(self.cpu),
            wifi: FAST_WIFI_W * share(self.fast),
            panel: if self.on > 0.0 { (self.refreshes * REFRESH_WH + self.seconds * SECOND_WH) * 3600.0 / self.on } else { 0.0 },
            supply: 0.0,
        };
        let board = p.idle + p.cpu + p.wifi + p.panel;
        p.supply = at_plug(board) - board;
        p
    }

    fn measured(&self) -> f64 {
        if self.on > 0.0 { (self.plug_s / self.on).min(1.0) } else { 0.0 }
    }
}

impl Parts {
    pub fn total(&self) -> f64 {
        self.idle + self.cpu + self.wifi + self.panel + self.supply
    }

    fn times(self, f: f64) -> Parts {
        Parts { idle: self.idle * f, cpu: self.cpu * f, wifi: self.wifi * f, panel: self.panel * f, supply: self.supply * f }
    }
}

fn at_plug(board_w: f64) -> f64 {
    board_w / SUPPLY_EFFICIENCY + SUPPLY_IDLE_W
}

/// Zusätzlicher Strom an der Steckdose für so viele Uhrtakte, geschätzt.
pub fn extra_wh(ticks: f64, seconds: bool, b: &Board) -> f64 {
    let (panel, cpu_s) = if seconds { (SECOND_WH, SECOND_CPU_S) } else { (REFRESH_WH, TICK_CPU_S) };
    ticks * (panel + b.cpu_w * cpu_s / 3600.0) / SUPPLY_EFFICIENCY
}

struct Model {
    board: Option<Board>,
    measured: Option<Measured>,
}

impl Model {
    /// Geschätzte Leistung an der Steckdose.
    fn watts(&self, s: &Sum) -> Option<f64> {
        match (&self.board, self.measured) {
            (Some(b), m) => Some(s.parts(b).total() * m.map_or(1.0, |m| m.factor)),
            (None, Some(m)) => Some(if m.at_plug { m.watts } else { at_plug(m.watts) }),
            (None, None) => None,
        }
    }

    fn wh(&self, s: &Sum) -> Option<f64> {
        let rest = 1.0 - s.measured();
        match self.watts(s) {
            Some(w) => Some(s.plug_wh + w * rest * s.on / 3600.0),
            // Ohne Grundwert zählt nur, was ganz gemessen ist.
            None if rest < 0.1 => Some(s.plug_wh),
            None => None,
        }
    }

    fn period(&self, key: &str, s: &Sum) -> Option<Period> {
        (s.on > 0.0).then_some(())?;
        Some(Period { key: key.into(), wh: self.wh(s)?, hours: s.on / 3600.0, measured: s.measured() })
    }
}

/// Die letzten Tage mit Aufzeichnung. Reichen sie nicht für einen Tag, zählt
/// der Leerlauf.
fn recent(diary: &Diary) -> Sum {
    let mut sum = Sum::default();
    let days = diary.periods.iter().rev().filter(|(k, _)| k.len() == 10).map(|(_, e)| Sum::of(e));
    for s in days.filter(|s| s.on > 0.0).take(RECENT_DAYS) {
        sum.add(&s);
    }
    sum
}

/// Trägt einen eigenen Messwert ein: Er gilt für den Rahmen, wie er in den
/// letzten Tagen lief.
pub fn calibrate(diary: &Diary, model: &str, watts: f64, plug: bool) -> Measured {
    let target = if plug { watts } else { at_plug(watts) };
    let factor = Board::of(model).map_or(1.0, |b| target / recent(diary).parts(&b).total());
    Measured { watts, at_plug: plug, factor }
}

pub fn report(diary: &Diary, prefs: &EnergyPrefs, facts: &Facts) -> Report {
    let board = Board::of(&facts.model);
    let model = Model { board, measured: prefs.measured };
    let mut months: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut years: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut days = Vec::new();
    let mut since: Option<&str> = None;
    for (key, events) in &diary.periods {
        let sum = Sum::of(events);
        let (Some(year), true) = (key.get(..4), sum.on > 0.0) else { continue };
        since.get_or_insert(key);
        years.entry(year).or_default().add(&sum);
        if let Some(month) = key.get(..7) {
            months.entry(month).or_default().add(&sum);
        }
        if key.len() == 10 {
            days.extend(model.period(key, &sum));
        }
    }
    let list = |m: &BTreeMap<&str, Sum>| m.iter().filter_map(|(k, s)| model.period(k, s)).collect::<Vec<_>>();
    let last = recent(diary);
    let measured = last.measured();
    let known = board.is_some() || prefs.measured.is_some() || measured >= 0.9;
    let watts = if last.on > 0.0 {
        model.wh(&last).map(|wh| wh * 3600.0 / last.on)
    } else {
        model.watts(&last)
    };
    let factor = prefs.measured.map_or(1.0, |m| m.factor);
    Report {
        today: facts.today.clone(),
        model: facts.model.trim_end_matches('\0').into(),
        known,
        own_hotspot: facts.own_hotspot,
        since: since.map(Into::into),
        watts,
        parts: board.filter(|_| measured < 0.1).map(|b| last.parts(&b).times(factor)),
        year_kwh: watts.map(|w| w * HOURS_PER_YEAR / 1000.0),
        price_ct: facts.price_ct.unwrap_or(DEFAULT_PRICE_CT),
        price_is_default: facts.price_ct.is_none(),
        prefs: prefs.clone(),
        days: days.split_off(days.len().saturating_sub(31)),
        months: list(&months),
        years: list(&years),
        tips: board.map(|b| tips(&b, &last, facts, factor)).unwrap_or_default(),
    }
}

/// Größtes zuerst.
fn tips(b: &Board, last: &Sum, facts: &Facts, factor: f64) -> Vec<Tip> {
    let kwh = |board_w: f64| board_w / SUPPLY_EFFICIENCY * factor * HOURS_PER_YEAR / 1000.0;
    let mut out = Vec::new();
    if facts.fast_wifi {
        out.push(Tip { id: "fast_wifi", kwh_year: kwh(FAST_WIFI_W), amount: 0.0 });
    }
    // Erst nach einem halben Tag aussagekräftig.
    if last.on >= 12.0 * 3600.0 {
        let share = last.cpu / last.on;
        if share > BUSY_CPU_SHARE {
            out.push(Tip { id: "busy", kwh_year: kwh(b.cpu_w * share), amount: share * 100.0 });
        }
        let ticks = last.ticks * 86_400.0 / last.on;
        if ticks >= 20.0 {
            out.push(Tip { id: "clock", kwh_year: kwh(b.cpu_w * ticks * TICK_CPU_S / 86_400.0), amount: ticks });
        }
    }
    if facts.vpn {
        out.push(Tip { id: "vpn", kwh_year: kwh(b.cpu_w * VPN_CPU_SHARE), amount: 0.0 });
    }
    out.sort_by(|a, b| b.kwh_year.total_cmp(&a.kwh_year));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiaryEvent;

    const ZERO: &str = "Raspberry Pi Zero W Rev 1.1\0";

    fn diary(rows: &[(&str, &[(&str, u64)])]) -> Diary {
        let mut d = Diary::default();
        for (key, events) in rows {
            let e = events.iter().map(|(k, n)| ((*k).into(), DiaryEvent { n: *n, note: String::new() }));
            d.periods.insert((*key).into(), e.collect());
        }
        d
    }

    fn zero() -> Facts {
        Facts { model: ZERO.into(), ..Facts::default() }
    }

    #[test]
    fn a_quiet_zero_needs_about_seven_kwh_a_year() {
        let r = report(&Diary::default(), &EnergyPrefs::default(), &zero());
        assert!((r.watts.unwrap() - 0.7875).abs() < 1e-9);
        assert!((6.8..7.0).contains(&r.year_kwh.unwrap()));
        assert!(r.since.is_none() && r.days.is_empty() && r.months.is_empty());
        let p = r.parts.unwrap();
        assert!((p.total() - r.watts.unwrap()).abs() < 1e-9);
    }

    #[test]
    fn time_without_power_is_a_gap_not_a_zero() {
        let d = diary(&[
            ("2027-03-01", &[(ON_S, 86_400)]),
            ("2027-03-02", &[("start", 1)]),
            ("2027-03-04", &[(ON_S, 43_200)]),
        ]);
        let r = report(&d, &EnergyPrefs::default(), &zero());
        let keys: Vec<_> = r.days.iter().map(|d| (d.key.as_str(), d.hours)).collect();
        assert_eq!(keys, [("2027-03-01", 24.0), ("2027-03-04", 12.0)]);
        assert!((r.days[0].wh - 2.0 * r.days[1].wh).abs() < 1e-9);
        assert!((r.months[0].hours - 36.0).abs() < 1e-9);
        assert!((r.watts.unwrap() - 0.7875).abs() < 1e-9, "Lücken drücken den Mittelwert nicht");
    }

    #[test]
    fn old_months_and_years_still_count() {
        let d = diary(&[
            ("2026", &[(ON_S, 1000)]),
            ("2027-01", &[(ON_S, 2000)]),
            ("2027-02-01", &[(ON_S, 3000)]),
        ]);
        let r = report(&d, &EnergyPrefs::default(), &zero());
        assert_eq!(r.since.as_deref(), Some("2026"));
        assert_eq!(r.months.len(), 2);
        assert_eq!(r.years.len(), 2);
        assert!((r.years[1].hours * 3600.0 - 5000.0).abs() < 1e-6);
    }

    #[test]
    fn own_measurement_scales_every_day() {
        let d = diary(&[("2027-03-01", &[(ON_S, 86_400), (CPU_S, 8_640)])]);
        for (watts, plug, want) in [(1.2, true, 1.2), (0.5, false, 0.725)] {
            let prefs = EnergyPrefs { measured: Some(calibrate(&d, ZERO, watts, plug)), ..EnergyPrefs::default() };
            assert!(prefs.valid());
            let r = report(&d, &prefs, &zero());
            assert!((r.watts.unwrap() - want).abs() < 1e-9);
            assert!((r.days[0].wh - want * 24.0).abs() < 1e-9);
            assert!((r.parts.unwrap().total() - want).abs() < 1e-9);
        }
    }

    #[test]
    fn unknown_board_says_so_until_somebody_measures() {
        let d = diary(&[("2027-03-01", &[(ON_S, 86_400)])]);
        let facts = Facts { model: "Banane".into(), ..Facts::default() };
        let r = report(&d, &EnergyPrefs::default(), &facts);
        assert!(!r.known && r.watts.is_none() && r.days.is_empty());
        let prefs = EnergyPrefs { measured: Some(calibrate(&d, "Banane", 2.0, true)), ..EnergyPrefs::default() };
        let r = report(&d, &prefs, &facts);
        assert!(r.known && (r.days[0].wh - 48.0).abs() < 1e-9);
    }

    #[test]
    fn plug_replaces_the_estimate_only_where_it_measured() {
        let d = diary(&[
            ("2027-03-01", &[(ON_S, 86_400), (PLUG_S, 86_400), (PLUG_MWH, 24_000)]),
            ("2027-03-02", &[(ON_S, 86_400), (PLUG_S, 43_200), (PLUG_MWH, 12_000)]),
        ]);
        let r = report(&d, &EnergyPrefs::default(), &zero());
        assert!((r.days[0].wh - 24.0).abs() < 1e-9 && r.days[0].measured == 1.0);
        assert!((r.days[1].wh - (12.0 + 0.7875 * 12.0)).abs() < 1e-9 && r.days[1].measured == 0.5);
    }

    #[test]
    fn tips_name_only_what_applies() {
        assert!(report(&Diary::default(), &EnergyPrefs::default(), &zero()).tips.is_empty());
        let d = diary(&[("2027-03-01", &[(ON_S, 86_400), (CPU_S, 40_000), ("panel_partial", 204)])]);
        let r = report(&d, &EnergyPrefs::default(), &Facts { vpn: true, fast_wifi: true, ..zero() });
        let ids: Vec<_> = r.tips.iter().map(|t| t.id).collect();
        // 204 Uhrtakte sind 612 s Rechenzeit am Tag (0,708 %), das VPN braucht 0,7 %.
        assert_eq!(ids, ["busy", "fast_wifi", "clock", "vpn"], "Größtes zuerst");
        assert!(r.tips[2].kwh_year < 0.1, "die Uhr kostet kaum Strom: {:?}", r.tips);
        // Mit weniger Uhrtakten tauschen die beiden den Platz.
        let d = diary(&[("2027-03-01", &[(ON_S, 86_400), ("panel_partial", 100)])]);
        let r = report(&d, &EnergyPrefs::default(), &Facts { vpn: true, ..zero() });
        assert_eq!(r.tips.iter().map(|t| t.id).collect::<Vec<_>>(), ["vpn", "clock"]);
    }

    #[test]
    fn nonsense_is_refused() {
        let with = |price_ct, watts| EnergyPrefs {
            price_ct,
            measured: Some(Measured { watts, at_plug: true, factor: 1.0 }),
            ..EnergyPrefs::default()
        };
        assert!(with(Some(30.0), 1.0).valid());
        assert!(!with(Some(-1.0), 1.0).valid() && !with(None, f64::NAN).valid() && !with(None, 300.0).valid());
    }
}
