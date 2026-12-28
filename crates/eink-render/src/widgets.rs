//! Inhalt der Elemente: aus Einstellungen, Daten und Zeitpunkt werden Zeilen.

use std::sync::Arc;

use eink_core::{
    Lang, BoxState, Event, EventTime, Fetched, HassState, Props, PropsExt, RenderInput, SourceData,
    SourceKey, SourceView, Weather,
};
use jiff::civil::{date, Date, DateTime};
use jiff::{SignedDuration, Timestamp, ToSpan, Zoned};

use eink_core::people::{Person, PersonKind};
use eink_core::pickups::{self, Pickup, MAX_PICKUPS};
use serde::Deserialize;
use crate::daytime::Greeting;
use crate::words;
use crate::holidays;
use crate::icon::Icon;
use crate::arrange::Form;
use crate::since::{Elapsed, Unit};
use crate::layout::{
    bold, digit_char, icon, text, Beside, Block, Cell, Kind, Piece, Role, Row, Side, Span,
};

/// Ab dem zweiten verpassten Abruf steht der Stand dabei. `eink-app` versucht
/// es 2 Minuten nach dem ersten Fehler wieder.
pub const MISSED_TWICE: SignedDuration = SignedDuration::from_mins(2);

pub struct Context<'a> {
    pub now: Zoned,
    pub lang: Lang,
    pub clock_ok: bool,
    pub quiet: bool,
    /// Panel kann Teilaktualisierung, Uhren dürfen laufen.
    pub live: bool,
    /// Siehe [`RenderInput::seconds`].
    pub seconds: Option<u8>,
    pub sources: &'a dyn SourceView,
}

impl<'a> Context<'a> {
    pub fn new(input: &RenderInput<'a>) -> Self {
        Context {
            now: input.at.clone(),
            lang: input.lang,
            clock_ok: input.clock_ok,
            quiet: input.quiet,
            live: input.panel.live,
            seconds: input.seconds,
            sources: input.sources,
        }
    }
}

#[derive(Default)]
pub struct Filled {
    /// Leer = nichts zu zeigen.
    pub block: Block,
    /// Takt in Minuten, falls das Element mitläuft.
    pub ticks: Option<i64>,
    /// Mögliche Anordnungen, `block` ist dann die erste.
    pub forms: Vec<Form>,
    /// Die Schriftgröße richtet sich nach dem längsten möglichen Inhalt.
    pub even: bool,
    /// Inhalt, dessen Schriftgröße nicht überschritten wird.
    pub like: Option<Block>,
    /// Sätze, die abwechselnd hier stehen und alle gleich groß sein sollen.
    pub peers: Vec<Block>,
    /// Sieht ab hier anders aus.
    pub until: Vec<Timestamp>,
    pub state: Option<BoxState>,
    /// Siehe [`eink_core::view::ElementBox::ends`].
    pub ends: Option<Date>,
}

impl Filled {
    fn block(rows: Vec<Row>) -> Self {
        Filled { block: Block::rows(rows), ..Default::default() }
    }

    fn arranged(forms: Vec<Form>) -> Self {
        let block = forms.first().map(|f| f.block.clone()).unwrap_or_default();
        Filled { block, forms, ..Default::default() }
    }

    fn empty(state: BoxState) -> Self {
        Filled { state: Some(state), ..Default::default() }
    }
}

/// Eingetragene Adresse; `webcal://` ist https.
fn web_address(p: &Props, name: &str) -> Option<String> {
    let raw = p.str_or(name, "");
    let raw = raw.trim();
    let raw = match raw.get(..9) {
        Some(s) if s.eq_ignore_ascii_case("webcal://") => format!("https://{}", &raw[9..]),
        _ => raw.to_string(),
    };
    (!raw.is_empty()).then_some(raw)
}

/// So viele Kalender mischt ein Element höchstens.
const MOST_CALENDARS: usize = 5;

/// Ein Kalender eines Elements.
struct Feed {
    key: SourceKey,
    name: String,
    /// Kürzel vor dem Titel, leer oder ein bis drei Zeichen.
    mark: String,
}

/// Kalender eines Elements. Der erste steht in `icalUrl`, sein Name und Kürzel
/// im ersten Eintrag von `calendars`, die weiteren Kalender danach.
fn feeds(p: &Props) -> Vec<Feed> {
    let list = p.get("calendars").and_then(|v| v.as_array()).map_or(&[][..], Vec::as_slice);
    let none = Props::new();
    let mut all: Vec<Feed> = Vec::new();
    for i in 0..list.len().clamp(1, MOST_CALENDARS) {
        let entry = list.get(i).and_then(|v| v.as_object()).unwrap_or(&none);
        let first = if i == 0 { web_address(p, "icalUrl") } else { None };
        let Some(url) = first.or_else(|| web_address(entry, "icalUrl")) else { continue };
        let key = SourceKey::Calendar { url };
        if all.iter().any(|f| f.key == key) {
            continue;
        }
        let name = entry.str_or("name", "").trim().to_string();
        let mark = entry.str_or("mark", "").trim().chars().take(3).collect::<String>();
        all.push(Feed { key, name, mark: mark.trim_end().into() });
    }
    all
}

/// Quellen eines Elements.
pub fn keys(kind: &str, p: &Props) -> Vec<SourceKey> {
    let url = |name: &str| web_address(p, name);
    match kind {
        "widget_weather" | "widget_forecast" | "widget_umbrella" => {
            // Ohne Ort kein Wetter: Ein fremder Ort sähe richtig aus und wäre falsch.
            let place = [p.f64_or("latitude", f64::NAN), p.f64_or("longitude", f64::NAN)];
            let known = place.iter().all(|v| v.is_finite());
            known.then(|| SourceKey::weather(place[0], place[1])).flatten().into_iter().collect()
        }
        "widget_calendar" => feeds(p).into_iter().map(|f| f.key).collect(),
        // Eine Datei geht vor; dann gibt es nichts abzurufen.
        "widget_pickups" if own_pickups(p).is_empty() => {
            url("icalUrl").map(|url| SourceKey::Calendar { url }).into_iter().collect()
        }
        "widget_news" => url("feedUrl").map(|url| SourceKey::News { url }).into_iter().collect(),
        "widget_custom" => url("url").map(|url| SourceKey::Json { url }).into_iter().collect(),
        "widget_system" => vec![SourceKey::System],
        "widget_hass" => p
            .str_or("entityId", "")
            .split(',')
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .map(|e| SourceKey::Hass { entity: e.into() })
            .collect(),
        "widget_timer" => match p.get("target").and_then(|t| t.as_object()) {
            Some(t) if t.str_or("kind", "") == "calendar" => {
                web_address(t, "icalUrl").map(|url| SourceKey::Calendar { url }).into_iter().collect()
            }
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

pub fn default_size(kind: &str) -> i64 {
    match kind {
        "text" | "widget_custom" | "widget_timer" => 24,
        "widget_clock" => 48,
        "widget_forecast" | "widget_calendar" | "widget_news" | "widget_holidays" | "widget_birthdays" => 13,
        "widget_pickups" => 24,
        "widget_system" => 12,
        _ => 18,
    }
}

pub fn fill(kind: &str, p: &Props, cx: &Context<'_>) -> Filled {
    let mut f = content(kind, p, cx);
    if f.block.is_empty() {
        f.block = Block::default();
        f.forms.clear();
        f.ticks = None;
        if kind != "text" && p.str_or("whenEmpty", "hide") == "text" {
            f.block = Block::lines(&p.str_or("emptyText", ""));
        }
        f.state.get_or_insert(BoxState::Hidden);
    }
    f.block.cap();
    f.peers.iter_mut().chain(&mut f.like).for_each(Block::cap);
    for form in &mut f.forms {
        form.block.cap();
        form.probe.iter_mut().chain(&mut form.stand_in).for_each(Block::cap);
    }
    f
}

/// Inhalt als Text, Zeile für Zeile. `None`: Diese Art hat keinen. Leer: Es
/// gibt gerade nichts zu zeigen (der Ersatztext zählt nicht als Inhalt).
pub fn plain(kind: &str, p: &Props, cx: &Context<'_>) -> Option<String> {
    if !KINDS.contains(&kind) {
        return None;
    }
    let spans = |spans: &[Span]| -> String {
        let bits = spans.iter().map(|s| match &s.piece {
            Piece::Text(t) => t.replace('\u{a0}', " "),
            Piece::Icon(Icon::Tally(n)) => "|".repeat(usize::from(*n)),
            Piece::Icon(_) => String::new(),
            Piece::Widest(all) => all.first().unwrap_or(&"").to_string(),
            Piece::Digit(_, d) => d.to_string(),
            Piece::Bar(part, _) => percent(*part),
        });
        bits.collect::<String>().trim().into()
    };
    let lines = content(kind, p, cx).block.rows.into_iter().filter_map(|r| match r.kind {
        Kind::Line(l) => Some(spans(&l)),
        Kind::Cells(cells) => {
            let cells = cells.iter().map(|c| spans(&c.spans)).filter(|c| !c.is_empty());
            Some(cells.collect::<Vec<_>>().join("  "))
        }
        Kind::Bar(part, label) => Some(label.unwrap_or_else(|| percent(part))),
        Kind::Rule | Kind::Side(_) => None,
    });
    Some(lines.collect::<Vec<_>>().join("\n").trim().into())
}

fn percent(part: f32) -> String {
    format!("{:.0} %", part * 100.0)
}

const KINDS: [&str; 15] = [
    "text", "widget_clock", "widget_weather", "widget_forecast", "widget_calendar",
    "widget_news", "widget_timer", "widget_custom", "widget_system", "widget_hass",
    "widget_progress", "widget_holidays", "widget_umbrella",
    "widget_birthdays", "widget_pickups",
];

fn content(kind: &str, p: &Props, cx: &Context<'_>) -> Filled {
    let mut now = cx.now.clone();
    if let Ok(z) = cx.now.in_tz(p.str_or("timezone", "").trim()) {
        now = z;
    }
    let cx = &Context { now, sources: cx.sources, ..*cx };
    let timed = matches!(
        kind,
        "widget_clock" | "widget_timer" | "widget_calendar" | "widget_progress" | "widget_holidays"
            | "widget_birthdays" | "widget_pickups"
    );
    if timed && !cx.clock_ok {
        Filled::empty(BoxState::Hidden)
    } else {
        match kind {
            "text" => {
                let plain = first(p, &["text", "content"], "");
                let lines = |t: &str| {
                    let mut block = Block::lines(t);
                    block.rows.iter_mut().for_each(|r| r.tidy = true);
                    block
                };
                let Some(greeting) = Greeting::parse(cx.lang, p, plain.clone()) else {
                    return Filled { block: lines(&plain), ..Default::default() };
                };
                let peers = greeting.longest().iter().map(|t| lines(t)).collect();
                if !cx.clock_ok {
                    return Filled { block: lines(&greeting.timeless()), peers, ..Default::default() };
                }
                Filled {
                    block: lines(&greeting.sentence(&cx.now)),
                    peers,
                    until: greeting.next(&cx.now).into_iter().collect(),
                    ..Default::default()
                }
            }
            "widget_clock" => clock(p, cx),
            "widget_weather" => weather(p, cx),
            "widget_forecast" => forecast(p, cx),
            "widget_umbrella" => umbrella(p, cx),
            "widget_calendar" => calendar(p, cx),
            "widget_news" => news(p, cx),
            "widget_timer" => timer(p, cx),
            "widget_custom" => custom(p, cx),
            "widget_system" => system(p, cx),
            "widget_hass" => hass(p, cx),
            "widget_progress" => progress(p, cx),
            "widget_holidays" => holiday(p, cx),
            "widget_birthdays" => birthdays(p, cx),
            "widget_pickups" => bins(p, cx),
            _ => Filled::empty(BoxState::Hidden),
        }
    }
}

fn first(p: &Props, names: &[&str], default: &str) -> String {
    names
        .iter()
        .map(|n| p.str_or(n, "").into_owned())
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| default.into())
}

/// Beginn des nächsten Tages.
pub fn midnight(now: &Zoned) -> Option<Timestamp> {
    now.tomorrow().and_then(|t| t.start_of_day()).ok().map(|z| z.timestamp())
}

/// Ersetzt `%name%`; Unbekanntes bleibt stehen.
fn template(t: &str, values: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    // Viele kurze Platzhalter für lange Werte: Mehr passt auf kein Display.
    while let Some(at) = rest.find('%').filter(|_| out.len() < 64 << 10) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let hit = values.iter().find(|(n, _)| {
            rest[1..].strip_prefix(n).is_some_and(|r| r.starts_with('%'))
        });
        match hit {
            Some((name, value)) => {
                out.push_str(value);
                rest = &rest[name.len() + 2..];
            }
            None => {
                out.push('%');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// Vorlage, in der ein Platzhalter ein Symbol oder Balken ist.
fn template_with(t: &str, values: &[(&str, String)], mark: &str, piece: Piece) -> Vec<Row> {
    template(t, values)
        .split('\n')
        .map(|line| {
            let mut spans = Vec::new();
            for (i, bit) in line.split(mark).enumerate() {
                if i > 0 {
                    spans.push(Span { piece: piece.clone(), scale: 1.2, bold: false });
                }
                if !bit.is_empty() {
                    spans.push(text(bit));
                }
            }
            Row::line(spans)
        })
        .collect()
}

/// Anordnungen einer Liste: eine oder mehrere Spalten, dazu enger gesetzt mit
/// einer Zeile je Eintrag.
fn list_forms(block: Block) -> Vec<Form> {
    let items = block.items();
    let columns = |b: &Block, columns| Block { columns, ..b.clone() };
    let mut tight = block.clone();
    for row in &mut tight.rows {
        if !matches!(row.role, Role::Title) {
            row.gap = if row.role == Role::Heading { row.gap.min(0.2) } else { 0.0 };
        }
        row.max_lines = 1;
    }
    let mut all = vec![Form::new("one", block.clone())];
    if items > 1 {
        all.push(Form::new("two", columns(&block, 2)));
        all.push(Form::new("dense", tight.clone()).rich(0.95));
        all.push(Form::new("two_dense", columns(&tight, 2)).rich(0.95));
    }
    if items > 4 {
        all.push(Form::new("three", columns(&block, 3)));
    }
    all
}

fn labelled(label: &str, value: String) -> Vec<Span> {
    match label.trim() {
        "" => vec![text(value)],
        l => vec![text(format!("{}: ", l.trim_end_matches(':'))), bold(value)],
    }
}

// Quellen

struct Got {
    data: Arc<Fetched>,
    /// Hinweis unter dem Inhalt, wenn neue Daten ausbleiben.
    stale: Option<String>,
    until: Vec<Timestamp>,
}

#[allow(clippy::result_large_err)]
fn fetch(key: &SourceKey, p: &Props, hours: i64, cx: &Context<'_>) -> Result<Got, Filled> {
    let Some(data) = cx.sources.get(key) else {
        return Err(Filled::empty(BoxState::Loading));
    };
    if matches!(data.data, SourceData::None) {
        return Err(Filled::empty(BoxState::Failed));
    }
    let mut got = Got { data, stale: None, until: Vec::new() };
    if !cx.clock_ok {
        // Wie alt der Wert ist, weiß ohne Uhr niemand.
        return if *key == SourceKey::System { Ok(got) } else { Err(Filled::empty(BoxState::Stale)) };
    }
    let now = cx.now.timestamp();
    let hours = p.i64_or("maxAgeHours", hours).clamp(1, 24 * 400);
    let end = got.data.fetched_at.saturating_add(SignedDuration::from_hours(hours));
    match end {
        Ok(end) if now >= end => return Err(Filled::empty(BoxState::Stale)),
        Ok(end) => got.until.push(end),
        Err(_) => {}
    }
    let failing = got.data.failing_since.filter(|_| got.data.error.is_some());
    if let Some(Ok(from)) = failing.map(|t| t.checked_add(MISSED_TWICE)) {
        if now >= from {
            let at = got.data.fetched_at.to_zoned(cx.now.time_zone().clone());
            let time = format!("{:02}:{:02}", at.hour(), at.minute());
            let as_of = cx.lang.pick("Stand", "As of");
            let label = match words::days_between(at.date(), cx.now.date()) {
                0 => format!("{as_of} {time}"),
                1..=6 => format!("{as_of} {} {time}", words::weekday_short(cx.lang, at.date())),
                _ => format!("{as_of} {}", words::day_month(cx.lang, at.date())),
            };
            got.stale = Some(label);
        } else {
            got.until.push(from);
        }
    }
    Ok(got)
}

/// Hinweis unter dem Inhalt.
fn small(note: String) -> Row {
    Row::line(vec![text(note).scaled(0.75)]).gap(0.15)
}

impl Got {
    fn finish(self, mut f: Filled) -> Filled {
        if let Some(note) = self.stale.map(small) {
            if !f.block.is_empty() {
                for form in &mut f.forms {
                    let blocks = [Some(&mut form.block), form.probe.as_mut()];
                    blocks.into_iter().flatten().for_each(|b| b.rows.push(note.clone()));
                }
                f.block.rows.push(note);
            }
            f.state = Some(BoxState::Stale);
        }
        f.until.extend(self.until);
        f
    }
}

// Uhr

const TIME_MARKS: [&str; 5] = ["%HH%", "%hh%", "%MM%", "%SS%", "%AMPM%"];

fn ticks(p: &Props) -> Option<i64> {
    let every = p.i64_or("tickMinutes", 5);
    (every > 0).then_some(every.min(60))
}

fn clock(p: &Props, cx: &Context<'_>) -> Filled {
    let layout = p.str_or("layout", "digital_large");
    let mut shape = p.str_or("customTemplate", "%HH%:%MM%").into_owned();
    let legacy = p.str_or("format", "");
    let mut layout = layout.as_ref();
    if layout == "digital_large" && !legacy.is_empty() && legacy != "HH:mm" {
        shape = legacy_clock(&legacy);
        layout = "custom";
    }
    let has_time = match layout {
        "date_only" => false,
        "custom" => TIME_MARKS.iter().any(|m| shape.contains(m)),
        _ => true,
    };
    let mut f = Filled { until: midnight(&cx.now).into_iter().collect(), ..Default::default() };
    // Ohne Teilaktualisierung flackert jeder Wechsel, dort nur auf Wunsch.
    let every = if cx.live {
        ticks(p)
    } else {
        Some(p.i64_or("colorTickMinutes", 0)).filter(|&t| t > 0).map(|t| t.clamp(15, 60))
    };
    let show_time = has_time && (cx.live || every.is_some()) && !cx.quiet;
    if has_time && !show_time {
        if (cx.live || every.is_some()) && p.str_or("whenQuiet", "date") == "hide" {
            f.state = Some(BoxState::Hidden);
            return f;
        }
        if let Some(forms) = clock_forms(cx.lang, layout, p, &cx.now, None) {
            return Filled { until: f.until, even: true, ..Filled::arranged(forms) };
        }
        f.block.rows = date_instead(cx.lang, layout, &shape, &cx.now);
        f.like = Some(clock_block(cx.lang, layout, &shape, &cx.now, None));
        return f;
    }
    let twelve = layout == "custom" && (shape.contains("%hh%") || shape.contains("%AMPM%") || !shape.contains("%MM%"));
    let seconds = cx.seconds.filter(|_| cx.live && has_time && !twelve);
    if has_time {
        f.ticks = every.or(seconds.map(|_| 1));
    }
    let time = time_text(&cx.now, seconds);
    if let Some(forms) = clock_forms(cx.lang, layout, p, &cx.now, Some(&time)) {
        return Filled { until: f.until, ticks: f.ticks, even: true, ..Filled::arranged(forms) };
    }
    f.block = clock_block(cx.lang, layout, &shape, &cx.now, seconds);
    f
}

/// `14:05`, mit Sekunden `14:05:09` aus lauter gleichen Ziffern in Zellen.
fn time_text(now: &Zoned, seconds: Option<u8>) -> String {
    match seconds {
        None => format!("{:02}:{:02}", now.hour(), now.minute()),
        Some(d) => format!("{}:{}:{}", pair(0, d), pair(2, d), pair(4, d)),
    }
}

fn pair(unit: u8, digit: u8) -> String {
    [digit_char(unit, digit), digit_char(unit + 1, digit)].iter().collect()
}

/// Schreibweise eines Datums, `properties.dateFormat`.
#[derive(Clone, Copy, PartialEq)]
enum Written {
    /// `Freitag, 25. Dezember`
    Long,
    /// `Freitag, 25. Dezember 2026`
    Year,
    /// `Fr, 25. Dez.`
    Short,
    /// `25.12.2026`
    Numeric,
    /// `25.12.`
    Day,
}

impl Written {
    fn of(p: &Props) -> Option<Self> {
        Some(match p.str_or("dateFormat", "auto").as_ref() {
            "long" => Written::Long,
            "long_year" => Written::Year,
            "short" => Written::Short,
            "numeric" => Written::Numeric,
            "day" => Written::Day,
            _ => return None,
        })
    }

    /// Wochentag und Tag. `now`: das heutige Datum, sonst das längste.
    fn parts(self, l: Lang, now: Option<Date>) -> (Option<Piece>, Vec<Piece>) {
        let word = |of: fn(Lang, Date) -> &'static str, all: &'static [&'static str]| match now {
            Some(d) => Piece::Text(of(l, d).into()),
            None => Piece::Widest(all),
        };
        let own = |s: String| Piece::Text(s);
        let (day, month, year) = now.map_or((30, 9, 2000), |d| (d.day(), d.month(), d.year()));
        let numbered = own(format!("{day}{}\u{a0}", l.pick(".", "")));
        let weekday = || word(words::weekday, words::weekdays(l));
        let short = || word(words::month_short, words::months_short(l));
        match self {
            Written::Long => (Some(weekday()), vec![numbered, word(words::month, words::months(l))]),
            Written::Year => (
                Some(weekday()),
                vec![numbered, word(words::month, words::months(l)), own(format!(" {year}"))],
            ),
            Written::Short => {
                (Some(word(words::weekday_short, words::weekdays_short(l))), vec![numbered, short()])
            }
            Written::Numeric => (None, match l {
                Lang::De => vec![own(format!("{day:02}.{month:02}.{year}"))],
                Lang::En => vec![numbered, short(), own(format!("\u{a0}{year}"))],
            }),
            Written::Day => (None, match l {
                Lang::De => vec![own(format!("{day:02}.{month:02}."))],
                Lang::En => vec![numbered, short()],
            }),
        }
    }

    fn line(self, l: Lang, now: Option<Date>, scale: f32) -> Vec<Span> {
        let (weekday, mut day) = self.parts(l, now);
        // `Fri 25 Dec`, but `Friday, 25 December`.
        let between = if self == Written::Short { l.pick(", ", " ") } else { ", " };
        if let Some(w) = weekday {
            day.splice(0..0, [w, Piece::Text(between.into())]);
        }
        day.into_iter().map(|piece| Span { piece, scale, bold: false }).collect()
    }

    /// Wochentag über dem Tag; nur einer davon, wenn es keinen gibt.
    fn lines(self, l: Lang, now: Option<Date>, scale: f32) -> Vec<Row> {
        let (weekday, day) = self.parts(l, now);
        let row = |pieces: Vec<Piece>| {
            let spans = pieces.into_iter().map(|piece| Span { piece, scale, bold: false });
            Row::line(spans.collect()).max_lines(1)
        };
        weekday.map(|w| row(vec![w])).into_iter().chain([row(day)]).collect()
    }
}

/// Anordnungen von Uhrzeit und Datum. Ohne `time` steht statt der Uhrzeit der
/// Tag: Sonst steht dort der Tag und beim Datum der Wochentag.
fn clock_forms(l: Lang, layout: &str, p: &Props, now: &Zoned, time: Option<&str>) -> Option<Vec<Form>> {
    let day = now.date();
    let wanted = Written::of(p);
    let share = p.f64_or("dateScale", f64::NAN) as f32 / 100.0;
    let fixed = share.is_finite().then(|| share.clamp(0.2, 1.0));
    match layout {
        "date_only" => {
            let how = wanted.filter(|w| *w != Written::Numeric)?;
            let form = |name, rows: fn(Lang, Written, Option<Date>) -> Vec<Row>| {
                Form::new(name, Block::rows(rows(l, how, Some(day)))).probe(Block::rows(rows(l, how, None)))
            };
            let mut all = vec![form("line", |l, w, d| vec![Row::line(w.line(l, d, 1.0)).max_lines(1)])];
            if how != Written::Day {
                all.push(form("two_lines", |l, w, d| w.lines(l, d, 1.0)));
            }
            return Some(all);
        }
        "digital_with_date" | "full" => {}
        _ => return None,
    }
    let full = layout == "full";
    let running = time.is_some();
    let time = time.unwrap_or_default().to_owned();
    // Zellen sind für jede Ziffer gleich breit.
    let longest = if time.is_ascii() { "00:00".to_owned() } else { time.clone() };
    // Was an der Stelle von Uhrzeit und Datum steht: heute, längstmöglich und
    // längstmöglich ohne laufende Uhr.
    enum Show {
        Now,
        Longest,
        LongestDay,
    }
    #[allow(clippy::type_complexity)]
    let build = |show: Show, how: Written, make: &dyn Fn(Span, &dyn Fn(f32, bool) -> Vec<Row>) -> Block| {
        let (head, with_time, date) = match show {
            Show::Now if running => (time.clone(), true, Some(day)),
            Show::Now => (words::day_month(l, day), false, Some(day)),
            Show::Longest => (longest.clone(), true, None),
            Show::LongestDay => (l.pick("00.00.", "00\u{a0}May").into(), false, None),
        };
        make(text(head), &|scale, two| {
            if with_time {
                if two {
                    return how.lines(l, date, scale);
                }
                return vec![Row::line(how.line(l, date, scale)).max_lines(1)];
            }
            let piece = date.map_or(Piece::Widest(words::weekdays(l)), |d| {
                Piece::Text(words::weekday(l, d).into())
            });
            vec![Row::line(vec![Span { piece, scale, bold: false }]).max_lines(1)]
        })
    };
    let mut all = Vec::new();
    if full {
        // Alles in einer Zeile, gleich groß; bricht um, wo es nötig ist.
        let line = |date: Option<Date>, tail: Option<String>| {
            let mut spans = wanted.unwrap_or(Written::Year).line(l, date, 1.0);
            if let Some(t) = tail {
                spans.push(text(format!(" · {t}{}", l.pick("\u{a0}Uhr", ""))));
            }
            Block::rows(vec![Row::line(spans)])
        };
        let mut form = Form::new("line", line(Some(day), running.then(|| time.clone())))
            .probe(line(None, Some(longest.clone())));
        if !running {
            form.stand_in = Some(line(None, None));
        }
        all.push(form);
    }
    let formats: Vec<(Written, f32)> = match wanted {
        Some(w) => vec![(w, 1.0)],
        None if full => vec![(Written::Year, 1.0), (Written::Long, 0.95)],
        None => vec![(Written::Long, 1.0), (Written::Short, 0.9)],
    };
    type Make = fn(Span, &dyn Fn(f32, bool) -> Vec<Row>, f32) -> Block;
    let shapes: [(&'static str, &[f32], Make); 4] = [
        ("stacked", &[0.42, 0.55, 0.7], |time, date, r| {
            let mut rows = vec![Row::line(vec![time]).max_lines(1)];
            rows.extend(date(r, false).into_iter().map(|d| d.gap(0.06)));
            Block::rows(rows)
        }),
        ("row", &[1.0, 0.85, 0.7, 0.55, 0.42], |time, date, r| {
            let parts = vec![Block::rows(vec![Row::line(vec![time])]), Block::rows(date(r, false))];
            Block::rows(vec![Row::of(Kind::Side(Side { parts, gap: 0.45, how: Beside::Baseline }))])
        }),
        ("beside", &[0.5, 0.42, 0.34], |time, date, r| {
            let parts = vec![Block::rows(vec![Row::line(vec![time])]), Block::rows(date(r, true))];
            Block::rows(vec![Row::of(Kind::Side(Side { parts, gap: 0.3, how: Beside::Middle }))])
        }),
        ("narrow", &[0.42, 0.55, 0.7], |time, date, r| {
            let mut rows = vec![Row::line(vec![time]).max_lines(1)];
            rows.extend(date(r, true));
            rows[1].gap = 0.1;
            Block::rows(rows)
        }),
    ];
    for (how, rich) in formats {
        for (name, scales, make) in shapes {
            // Zwei Zeilen brauchen einen Wochentag.
            if matches!(name, "beside" | "narrow") && how.parts(l, None).0.is_none() {
                continue;
            }
            let one = fixed.map(|f| [f]);
            for &r in one.as_ref().map_or(scales, |f| &f[..]) {
                let make = |time: Span, date: &dyn Fn(f32, bool) -> Vec<Row>| make(time, date, r);
                let mut form = Form::new(name, build(Show::Now, how, &make))
                    .probe(build(Show::Longest, how, &make))
                    .sizes(1.0, r)
                    .rich(rich);
                if !running {
                    form.stand_in = Some(build(Show::LongestDay, how, &make));
                }
                all.push(form);
            }
        }
    }
    Some(all)
}

fn clock_block(l: Lang, layout: &str, shape: &str, now: &Zoned, seconds: Option<u8>) -> Block {
    let day = now.date();
    let time = time_text(now, seconds);
    let rows = match layout {
        "digital_with_date" => vec![
            Row::line(vec![text(time)]),
            Row::line(vec![text(words::day_and_month(l, day)).scaled(0.42)]).gap(0.06).max_lines(1),
        ],
        "date_only" => vec![Row::line(vec![text(words::numeric(l, day))])],
        "full" => {
            vec![Row::line(vec![text(format!("{} · {time}{}", words::long_date(l, day), l.pick("\u{a0}Uhr", "")))])]
        }
        "custom" => return Block::lines(&clock_text(l, shape, now, seconds)),
        _ => vec![Row::line(vec![text(time)])],
    };
    Block::rows(rows)
}

/// Schreibweise der ersten Version: `YYYY-MM-DD HH:mm`.
fn legacy_clock(format: &str) -> String {
    [
        ("YYYY", "%yyyy%"),
        ("MM", "\u{1}"),
        ("mm", "%MM%"),
        ("\u{1}", "%mm%"),
        ("DD", "%dd%"),
        ("HH", "%HH%"),
        ("ss", "%SS%"),
    ]
    .iter()
    .fold(format.to_string(), |s, (old, new)| {
        // Nur Buchstaben außerhalb schon ersetzter Marken.
        let mut out = String::new();
        for (i, bit) in s.split('%').enumerate() {
            if i > 0 {
                out.push('%');
            }
            out.push_str(&if i % 2 == 0 { bit.replace(old, new) } else { bit.to_string() });
        }
        out
    })
}

/// `%SS%` gibt es nur im Sekundentakt; dann stehen Sekunden auch ohne den
/// Platzhalter hinter den Minuten.
fn clock_text(l: Lang, shape: &str, now: &Zoned, seconds: Option<u8>) -> String {
    let shape = match seconds {
        Some(_) if shape.contains("%SS%") => shape.to_owned(),
        Some(_) => shape.replacen("%MM%", "%MM%:%SS%", 1),
        None => shape.replace(":%SS%", "").replace("%SS%", ""),
    };
    let two = |n: i8| format!("{n:02}");
    let of = |unit: u8, n: i8| seconds.map_or_else(|| two(n), |d| pair(unit, d));
    let day = now.date();
    template(
        &shape,
        &[
            ("HH", of(0, now.hour())),
            ("hh", two((now.hour() + 11) % 12 + 1)),
            ("MM", of(2, now.minute())),
            ("SS", of(4, now.second())),
            ("AMPM", if now.hour() < 12 { "AM" } else { "PM" }.into()),
            ("dd", two(day.day())),
            ("mm", two(day.month())),
            ("yyyy", day.year().to_string()),
            ("WEEKDAY", words::weekday(l, day).into()),
            ("WEEKDAY_SHORT", words::weekday_short(l, day).into()),
            ("MONTH_NAME", words::month(l, day).into()),
        ],
    )
}

/// Datum in der Box einer Uhr, die nicht laufen darf, mit denselben Zeilen.
fn date_instead(l: Lang, layout: &str, shape: &str, now: &Zoned) -> Vec<Row> {
    let day = now.date();
    let short = Row::line(vec![text(words::day_month(l, day))]);
    match layout {
        "digital_with_date" => {
            vec![short, Row::line(vec![text(words::weekday(l, day)).scaled(0.42)]).gap(0.06)]
        }
        "full" => vec![Row::line(vec![text(words::long_date(l, day))])],
        "custom" => {
            let has = |s: &str, marks: &[&str]| marks.iter().any(|m| s.contains(m));
            const DAYS: [&str; 2] = ["%dd%", "%MONTH"];
            let line = |t: &str| {
                if !has(t, &TIME_MARKS) {
                    return clock_text(l, t, now, None);
                }
                // Enthält die Zeile selbst ein Datum, wird es ausgeschrieben.
                // Steht es schon in einer anderen, bleibt der Wochentag.
                if has(t, &DAYS) || t.contains("%WEEKDAY") {
                    words::long_date(l, day)
                } else if has(shape, &DAYS) && !shape.contains("%WEEKDAY") {
                    words::weekday(l, day).into()
                } else {
                    words::day_month(l, day)
                }
            };
            shape.split('\n').map(|t| Row::line(vec![text(line(t))])).collect()
        }
        _ => vec![short],
    }
}

// Wetter

fn weather(p: &Props, cx: &Context<'_>) -> Filled {
    let Some(key) = keys("widget_weather", p).pop() else {
        return Filled::empty(BoxState::Hidden);
    };
    let got = match fetch(&key, p, 6, cx) {
        Ok(g) => g,
        Err(f) => return f,
    };
    let SourceData::Weather(w) = &got.data.data else {
        return Filled::empty(BoxState::Failed);
    };
    let (name, symbol) = words::weather(cx.lang, w.code);
    let degrees = format!("{}\u{a0}°C", words::whole(w.temp));
    let today = if cx.clock_ok {
        w.daily.iter().find(|d| d.date == cx.now.date())
    } else {
        w.daily.first()
    };
    let mut f = Filled::default();
    if cx.clock_ok {
        f.until.extend(midnight(&cx.now));
    }
    let layout = first(p, &["layout", "style"], "compact");
    let small = |s: String| Row::line(vec![text(s).scaled(0.85)]);
    let (mut extra, mut longest) = (Vec::new(), Vec::new());
    let mut lead = None;
    match layout.as_str() {
        "minimal" => {
            f.block.rows = vec![Row::line(vec![text(format!("{}°", words::whole(w.temp)))])];
        }
        "standard" => lead = Some(1.6),
        "detailed" => {
            lead = Some(1.8);
            if let Some(d) = today {
                let range = |a: &str, b: &str| small(cx.lang.pick(format!("Heute {a}° bis {b}°"), format!("Today {a}° to {b}°"))).gap(0.25);
                extra.push(range(&words::whole(d.min), &words::whole(d.max)));
                longest.push(range("\u{2212}00", "\u{2212}00"));
            }
            let (feels, humid) = cx.lang.pick(("Gefühlt", "Feuchte"), ("Feels like", "Humidity"));
            let bits: Vec<(String, String)> = [
                w.feels_like.map(|v| (format!("{feels} {}°", words::whole(v)), format!("{feels} \u{2212}00°"))),
                w.humidity.map(|v| (format!("{humid} {}\u{a0}%", words::whole(v)), format!("{humid} 100 %"))),
                w.wind_kmh.map(|v| (format!("Wind {}\u{a0}km/h", words::whole(v)), "Wind 000 km/h".to_string())),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !bits.is_empty() {
                let line = |all: Vec<&str>| {
                    let all: Vec<_> = all.iter().map(|s| s.replace(' ', "\u{a0}")).collect();
                    small(all.join(" · "))
                };
                extra.push(line(bits.iter().map(|b| b.0.as_str()).collect()));
                longest.push(line(bits.iter().map(|b| b.1.as_str()).collect()));
            }
        }
        "custom" => {
            let shape = p.str_or("customTemplate", "%temperature%°C");
            f.block.rows = template_with(
                &shape,
                &weather_values(w, today.map(|d| (d.min, d.max)), name),
                "\u{1}",
                Piece::Icon(symbol),
            );
        }
        _ => lead = Some(1.0),
    }
    if let Some(lead) = lead {
        let probe = weather_forms(lead, "\u{2212}00\u{a0}°C", words::longest_weather(cx.lang), symbol, &longest);
        f.forms = weather_forms(lead, &degrees, name, symbol, &extra);
        for (form, probe) in f.forms.iter_mut().zip(probe) {
            form.probe = Some(probe.block);
        }
        f.block = f.forms[0].block.clone();
    }
    got.finish(f)
}

/// Symbol, Temperatur und Wetterlage; `extra` steht nur in „ausführlich“.
fn weather_forms(
    lead: f32,
    degrees: &str,
    name: &str,
    symbol: Icon,
    extra: &[Row],
) -> Vec<Form> {
    let temp = |scale: f32| bold(degrees).scaled(scale);
    let named = |scale: f32| Row::line(vec![text(name).scaled(scale)]).max_lines(2);
    let with = |mut rows: Vec<Row>| {
        rows.extend(extra.iter().cloned());
        rows
    };
    let line = |rows: Vec<Row>| Block::rows(rows);
    // Bei „kompakt“ ist die eingestellte Größe die der Temperatur, sonst die
    // der Beschreibung.
    let small = if lead > 1.0 { 1.0 } else { 0.62 };
    let second = if extra.is_empty() { small } else { 0.85 };
    let in_line = Form::new(
        "line",
        line(with(vec![Row::line(vec![
            icon(symbol, 1.35 * lead),
            text("\u{a0}").scaled(lead),
            temp(lead),
            text(format!(" {name}")),
        ])])),
    )
    .sizes(lead, if extra.is_empty() { 1.0 } else { 0.85 });
    let beside = Form::new(
        "beside",
        Block {
            rows: with(vec![Row::line(vec![temp(lead)]), named(small)]),
            aside: Some((symbol, if extra.is_empty() { 1.6875 * lead } else { 3.4 })),
            columns: 1,
        },
    )
    .sizes(lead, second);
    let stacked = Form::new(
        "stacked",
        line(with(vec![
            Row::line(vec![icon(symbol, 1.7 * lead)]),
            Row::line(vec![temp(lead)]),
            named(small),
        ])),
    )
    .sizes(lead, second);
    let bare = Form::new(
        "icon_only",
        line(vec![Row::line(vec![
            icon(symbol, 1.35 * lead),
            text("\u{a0}").scaled(lead),
            temp(lead),
        ])
        .max_lines(1)]),
    )
    .sizes(lead, lead)
    .rich(0.8);
    if !extra.is_empty() {
        let now = Block {
            rows: vec![Row::line(vec![temp(lead)]), named(small)],
            aside: Some((symbol, 1.7 * lead)),
            columns: 1,
        };
        let more = Block::rows(extra.iter().cloned().map(|r| r.gap(0.1)).collect());
        let wide = Kind::Side(Side { parts: vec![now, more], gap: 1.6, how: Beside::Middle });
        let wide = Form::new("wide", line(vec![Row::of(wide)])).sizes(lead, second);
        return vec![beside, wide, stacked, bare.rich(0.7)];
    }
    if lead > 1.0 {
        return vec![beside, in_line, stacked, bare];
    }
    vec![in_line, beside, stacked, bare]
}

fn weather_values(
    w: &Weather,
    today: Option<(f64, f64)>,
    name: &str,
) -> Vec<(&'static str, String)> {
    let or_dash = |v: Option<f64>| v.map_or("–".into(), words::whole);
    vec![
        ("temperature", words::whole(w.temp)),
        ("feels_like", or_dash(w.feels_like)),
        ("description", name.into()),
        ("humidity", or_dash(w.humidity)),
        ("wind_speed", or_dash(w.wind_kmh)),
        ("icon", "\u{1}".into()),
        ("temp_min", or_dash(today.map(|t| t.0))),
        ("temp_max", or_dash(today.map(|t| t.1))),
    ]
}

/// Ab so viel Regen in einer Stunde lohnt der Schirm.
const UMBRELLA_MM: f64 = 0.3;

/// Zeigt nur etwas, wenn heute im Zeitfenster noch Regen kommt.
fn umbrella(p: &Props, cx: &Context<'_>) -> Filled {
    let Some(key) = keys("widget_umbrella", p).pop() else {
        return Filled::empty(BoxState::Hidden);
    };
    // Die Altersgrenze ist hier fest, darum ohne Einstellungen.
    let mut got = match fetch(&key, &Props::new(), 6, cx) {
        Ok(g) => g,
        Err(f) => return f,
    };
    // Für eine zweite Zeile mit dem Stand ist kein Platz.
    if got.stale.take().is_some() {
        got.until.truncate(1);
    }
    let SourceData::Weather(w) = &got.data.data else {
        return Filled::empty(BoxState::Failed);
    };
    let from = p.i64_or("fromHour", 7).clamp(0, 23);
    let to = p.i64_or("toHour", 20).clamp(from + 1, 24);
    let (day, hour) = (cx.now.date(), i64::from(cx.now.hour()));
    // Der Dienst nennt die Menge der Stunde, die zur genannten Uhrzeit endet.
    let wet = |hour: &i64| {
        w.hourly.iter().any(|h| {
            let snow = matches!(h.code, 71..=77 | 85 | 86);
            let start = h.at.checked_sub(1.hour());
            h.rain_mm >= UMBRELLA_MM
                && !snow
                && start.is_ok_and(|s| s.date() == day && i64::from(s.hour()) == *hour)
        })
    };
    let mut f = Filled::default();
    if let Some(first) = (from.max(hour)..to).find(wet) {
        let (when, short, change) = if first > hour {
            let short = cx.lang.pick(format!("ab\u{a0}{first}\u{a0}Uhr"), format!("from\u{a0}{first:02}:00"));
            (format!("{} {short}", cx.lang.pick("Regen", "rain")), short, first)
        } else {
            let end = (hour..to).find(|h| !wet(h)).unwrap_or(to);
            (cx.lang.pick("jetzt\u{a0}Regen", "rain\u{a0}now").to_string(), cx.lang.pick("jetzt", "now").to_string(), end)
        };
        // Das g steht für die Unterlänge von „jetzt“, damit auch sie Platz hat.
        let probe = match cx.lang {
            Lang::De => umbrella_forms(cx.lang, "Regen ab\u{a0}00\u{a0}Uhr", "gb\u{a0}00\u{a0}Uhr"),
            Lang::En => umbrella_forms(cx.lang, "rain from\u{a0}00:00", "from\u{a0}00:00"),
        };
        let forms = umbrella_forms(cx.lang, &when, &short).into_iter().zip(probe);
        f = Filled::arranged(forms.map(|(f, longest)| f.probe(longest.block)).collect());
        f.even = true;
        let at = day.at(change.min(23) as i8, 0, 0, 0).to_zoned(cx.now.time_zone().clone());
        f.until.extend(at.ok().filter(|_| change < 24).map(|z| z.timestamp()));
    }
    f.until.extend(midnight(&cx.now));
    got.finish(f)
}

fn umbrella_forms(l: Lang, when: &str, short: &str) -> Vec<Form> {
    let take = l.pick("Schirm mitnehmen,", "Take an umbrella,");
    let sign = |scale: f32| icon(Icon::Umbrella, scale);
    let rows = || vec![Row::line(vec![text(take)]), Row::line(vec![text(when)])];
    let beside = Block { rows: rows(), aside: Some((Icon::Umbrella, 2.4)), columns: 1 };
    let mut stacked = vec![Row::line(vec![sign(2.4)])];
    stacked.extend(rows());
    // Untrennbar: Passt die Zeile nicht, kommt eine andere Anordnung dran.
    let one_line = |t: String| {
        let t = format!(" {t}").replace(' ', "\u{a0}");
        Block::rows(vec![Row::line(vec![sign(1.35), text(t)])])
    };
    let above = Block::rows(vec![
        Row::line(vec![sign(1.7)]),
        Row::line(vec![text(short)]),
    ]);
    // Die kurze Fassung nur, wenn der ganze Satz zu klein würde.
    vec![
        Form::new("line", one_line(format!("{take} {when}"))),
        Form::new("beside", beside),
        Form::new("stacked", Block::rows(stacked)),
        Form::new("icon_only", one_line(short.into())).sizes(1.0, 0.75).rich(0.68),
        Form::new("icon_only", above).sizes(1.0, 0.75).rich(0.68),
    ]
}

fn forecast(p: &Props, cx: &Context<'_>) -> Filled {
    let Some(key) = keys("widget_forecast", p).pop() else {
        return Filled::empty(BoxState::Hidden);
    };
    let got = match fetch(&key, p, 6, cx) {
        Ok(g) => g,
        Err(f) => return f,
    };
    let SourceData::Weather(w) = &got.data.data else {
        return Filled::empty(BoxState::Failed);
    };
    let days = p.i64_or("days", 3).clamp(1, 16) as usize;
    let today = cx.clock_ok.then(|| cx.now.date());
    let shown = w.daily.iter().filter(|d| today.is_none_or(|t| d.date >= t)).take(days);
    let layout = p.str_or("layout", "vertical");
    let shape = p.str_or("customTemplate", "%day_name%: %temp_min%-%temp_max%°C");
    let shown: Vec<_> = shown.collect();
    let rows = shown
        .iter()
        .flat_map(|d| {
            let (name, symbol) = words::weather(cx.lang, d.code);
            let full = match today {
                Some(t) if t == d.date => cx.lang.pick("Heute", "Today"),
                _ => words::weekday(cx.lang, d.date),
            };
            let (min, max) = (words::whole(d.min), words::whole(d.max));
            match layout.as_ref() {
                "compact_row" => vec![Row::cells(vec![
                    Cell::new(vec![text(words::weekday_short(cx.lang, d.date))]),
                    Cell::new(vec![icon(symbol, 1.1)]),
                    Cell::new(vec![text(format!("{min}/{max}°"))]).right(),
                ])],
                "custom" => template_with(
                    &shape,
                    &[
                        ("day_name", full.into()),
                        ("temp_min", min),
                        ("temp_max", max),
                        ("description", name.into()),
                        ("icon", "\u{1}".into()),
                    ],
                    "\u{1}",
                    Piece::Icon(symbol),
                )
                .into_iter()
                .map(|r| r.role(Role::Item))
                .collect(),
                "detailed_list" => vec![Row::cells(vec![
                    Cell::new(vec![bold(full)]),
                    Cell::new(vec![icon(symbol, 1.25)]),
                    Cell::new(vec![text(format!("{min}°"))]).right(),
                    Cell::new(vec![bold(format!("{max}°"))]).right(),
                    Cell::new(vec![text(name)]).grow(),
                ])
                .gap(0.2)],
                _ => vec![Row::cells(vec![
                    Cell::new(vec![text(full)]),
                    Cell::new(vec![icon(symbol, 1.25)]),
                    Cell::new(vec![text(format!("{min}°"))]).right(),
                    Cell::new(vec![bold(format!("{max}°"))]).right(),
                ])
                .gap(0.1)],
            }
        })
        .collect();
    let mut f = if layout == "custom" || shown.is_empty() {
        Filled::block(rows)
    } else {
        let days: Vec<_> = shown
            .iter()
            .map(|d| {
                let (name, symbol) = words::weather(cx.lang, d.code);
                let now = today == Some(d.date);
                let full = if now { cx.lang.pick("Heute", "Today") } else { words::weekday(cx.lang, d.date) };
                let short = if now { cx.lang.pick("Heute", "Today") } else { words::weekday_short(cx.lang, d.date) };
                Card { full, short, name, symbol, max: words::whole(d.max), min: words::whole(d.min) }
            })
            .collect();
        Filled::arranged(forecast_forms(cx.lang, &layout, Block::rows(rows), &days))
    };
    if cx.clock_ok {
        f.until.extend(midnight(&cx.now));
    }
    got.finish(f)
}

/// Ein Tag der Vorhersage.
#[derive(Clone)]
struct Card {
    full: &'static str,
    short: &'static str,
    name: &'static str,
    symbol: Icon,
    max: String,
    min: String,
}

/// Zeilen untereinander, in Spalten oder je Tag eine Karte.
fn forecast_forms(l: Lang, layout: &str, rows: Block, days: &[Card]) -> Vec<Form> {
    let with_text = layout == "detailed_list";
    let cards = |days: &[Card], full: bool, named: bool| {
        let parts = days.iter().map(|d| {
            let mut rows = vec![
                Row::line(vec![text(if full { d.full } else { d.short }).scaled(0.85)]).max_lines(1),
                Row::line(vec![icon(d.symbol, 1.7)]).gap(0.1),
                Row::line(vec![
                    bold(format!("{}°", d.max)),
                    text("\u{a0}"),
                    text(format!("{}°", d.min)).scaled(0.8),
                ])
                .max_lines(1),
            ];
            if named {
                rows.push(Row::line(vec![text(d.name).scaled(0.62)]).max_lines(2));
            }
            Block::rows(rows)
        });
        let side = Side { parts: parts.collect(), gap: 0.5, how: Beside::Equal };
        Block::rows(vec![Row::of(Kind::Side(side))])
    };
    // Längster Inhalt: überall derselbe, breiteste Tag.
    let widest: Vec<Card> = days
        .iter()
        .map(|d| Card {
            full: l.pick("Donnerstag", "Wednesday"),
            short: if d.short == l.pick("Heute", "Today") { d.short } else { l.pick("Mo", "Wed") },
            name: words::longest_weather(l),
            symbol: d.symbol,
            max: "\u{2212}00".into(),
            min: "\u{2212}00".into(),
        })
        .collect();
    let mut all: Vec<Form> = list_forms(rows)
        .into_iter()
        .filter(|f| !matches!(f.name, "dense" | "two_dense"))
        .map(|f| Form { probe: Some(widest_days(l, &f.block)), ..f })
        .collect();
    let plain = if with_text { 0.85 } else { 1.0 };
    for (name, full, named, rich) in
        [("cards", true, false, plain), ("cards", false, false, plain), ("cards_text", true, true, 1.0),
            ("cards_text", false, true, 1.0)]
    {
        if named && layout == "compact_row" {
            continue;
        }
        all.push(
            Form::new(name, cards(days, full, named))
                .probe(cards(&widest, full, named))
                .sizes(1.0, if named { 0.62 } else { 0.8 })
                .rich(rich),
        );
    }
    if with_text {
        let bare = |b: &Block| {
            let mut b = b.clone();
            for row in &mut b.rows {
                if let Kind::Cells(cells) = &mut row.kind {
                    cells.truncate(4);
                }
            }
            b
        };
        let probe = widest_days(l, &all[0].block);
        let first = Form::new("short", bare(&all[0].block)).probe(bare(&probe)).rich(plain);
        all.push(first);
    }
    all
}

/// Dieselben Zeilen mit dem längsten Wochentag, Wetter und Wert je Spalte.
fn widest_days(l: Lang, b: &Block) -> Block {
    let mut b = b.clone();
    for row in &mut b.rows {
        let Kind::Cells(cells) = &mut row.kind else { continue };
        let short = cells.len() == 3;
        for (i, cell) in cells.iter_mut().enumerate() {
            let Some(span) = cell.spans.first_mut() else { continue };
            span.piece = match (i, &span.piece) {
                (0, _) if short => Piece::Widest(words::weekdays_short(l)),
                (0, _) => Piece::Widest(words::weekdays(l)),
                (2, _) if short => Piece::Text("\u{2212}00/\u{2212}00°".into()),
                (2 | 3, _) => Piece::Text("\u{2212}00°".into()),
                (4, _) => Piece::Text(words::longest_weather(l).into()),
                (_, keep) => keep.clone(),
            };
        }
    }
    b
}

// Kalender

/// Termin, wie er heute gezeigt wird.
struct Shown<'a> {
    /// Tag, unter dem er steht; Laufendes steht unter heute.
    day: Date,
    all_day: bool,
    start: DateTime,
    time: String,
    event: &'a Event,
    /// Kürzel der Kalender, in denen er steht; leer bei nur einem Kalender.
    marks: Vec<String>,
    /// Letzter Kalender, der ihn gebracht hat.
    last: usize,
}

impl Shown<'_> {
    fn mark(&mut self, mark: &str) {
        if !mark.is_empty() && !self.marks.iter().any(|m| m == mark) {
            self.marks.push(mark.into());
        }
    }

    fn title(&self) -> String {
        match self.marks.is_empty() {
            true => self.event.title.clone(),
            false => format!("{} {}", self.marks.join("\u{a0}"), self.event.title),
        }
    }

    fn spans(&self) -> Vec<Span> {
        if self.marks.is_empty() {
            return vec![text(self.event.title.as_str())];
        }
        // Zwischen Kürzel und Titel bricht die Zeile nicht um.
        vec![bold(self.marks.join("\u{a0}")), text(format!("\u{a0}\u{a0}{}", self.event.title))]
    }
}

/// Derselbe Termin in zwei Kalendern.
fn same(a: &Event, b: &Event) -> bool {
    let title = |e: &Event| e.title.trim().to_lowercase();
    a.when == b.when && ((!a.uid.is_empty() && a.uid == b.uid) || title(a) == title(b))
}

/// Was die Abrufe aller Kalender zusammen über das Element sagen.
struct Rest {
    got: Got,
    state: Option<BoxState>,
}

impl Rest {
    fn finish(self, f: Filled) -> Filled {
        let mut f = self.got.finish(f);
        f.state = self.state.or(f.state);
        f
    }
}

type Loaded = (Vec<(String, Arc<Fetched>)>, Rest);

/// Holt die Stände aller Kalender. Fehlt einer, bleiben die übrigen; erst wenn
/// keiner etwas hat, ist das ganze Element leer.
fn load(feeds: &[Feed], p: &Props, cx: &Context<'_>) -> Result<Loaded, BoxState> {
    let many = feeds.len() > 1;
    let (mut loaded, mut whole, mut state) = (Vec::new(), None::<Got>, None);
    let mut notes = Vec::new();
    for feed in feeds {
        let who = [&feed.name, &feed.mark].into_iter().find(|s| !s.is_empty());
        let who = who.map_or(cx.lang.pick("Ein Kalender", "A calendar"), String::as_str);
        let got = fetch(&feed.key, p, 72, cx).map_err(|f| f.state.unwrap_or(BoxState::Failed));
        let got = got.and_then(|g| match g.data.data {
            SourceData::Calendar(_) => Ok(g),
            _ => Err(BoxState::Failed),
        });
        match got {
            Ok(mut got) => {
                loaded.push((if many { feed.mark.clone() } else { String::new() }, got.data.clone()));
                if many {
                    if let Some(since) = got.stale.take() {
                        notes.push(format!("{who}: {since}"));
                        state.get_or_insert(BoxState::Stale);
                    }
                }
                match &mut whole {
                    Some(w) => w.until.append(&mut got.until),
                    None => whole = Some(got),
                }
            }
            Err(e) => {
                if e != BoxState::Loading {
                    notes.push(format!("{who} {}", cx.lang.pick("fehlt gerade", "is missing right now")));
                }
                // Ein Ausfall sagt mehr als ein Abruf, der noch läuft.
                if state.is_none_or(|s| s == BoxState::Loading) {
                    state = Some(e);
                }
            }
        }
    }
    let Some(mut got) = whole else { return Err(state.unwrap_or(BoxState::Hidden)) };
    if !notes.is_empty() {
        got.stale = Some(notes.join(" · "));
    }
    Ok((loaded, Rest { got, state }))
}

fn shown<'a>(l: Lang, event: &'a Event, now: &Zoned) -> Option<(Shown<'a>, Option<Timestamp>)> {
    let today = now.date();
    match event.when {
        EventTime::AllDay { from, to_incl } => {
            if to_incl < today {
                return None;
            }
            let day = from.max(today);
            let time = if to_incl > day {
                format!("{}\u{a0}{}", l.pick("bis", "until"), words::day_month(l, to_incl))
            } else {
                String::new()
            };
            Some((Shown { day, all_day: true, start: from.into(), time, event, marks: Vec::new(), last: 0 }, None))
        }
        EventTime::Timed { start, end } => {
            // Ein Termin ohne Dauer ist nach seiner Minute vorbei.
            let end = end.max(start.saturating_add(SignedDuration::from_mins(1)).unwrap_or(end));
            if end <= now.timestamp() {
                return None;
            }
            let tz = now.time_zone();
            let (from, to) = (start.to_zoned(tz.clone()), end.to_zoned(tz.clone()));
            let clock = |z: &Zoned| format!("{:02}:{:02}", z.hour(), z.minute());
            let time = match () {
                () if from.date() >= today => clock(&from),
                () if to.date() == today => format!("{}\u{a0}{}", l.pick("bis", "until"), clock(&to)),
                () => format!("{}\u{a0}{}", l.pick("bis", "until"), words::day_month(l, to.date())),
            };
            let day = from.date().max(today);
            Some((
                Shown { day, all_day: false, start: from.datetime(), time, event, marks: Vec::new(), last: 0 },
                Some(end),
            ))
        }
    }
}

fn calendar(p: &Props, cx: &Context<'_>) -> Filled {
    let (loaded, rest) = match load(&feeds(p), p, cx) {
        Ok(l) => l,
        Err(state) => return Filled::empty(state),
    };
    let today = cx.now.date();
    let layout = p.str_or("layout", "list");
    let last = today.saturating_add(p.i64_or("daysAhead", 7).clamp(0, 400).days());
    let mut list: Vec<(Shown, Option<Timestamp>)> = Vec::new();
    for (i, (mark, got)) in loaded.iter().enumerate() {
        let SourceData::Calendar(events) = &got.data else { continue };
        // Nur gegen die Kalender davor: Was in einem doppelt steht, bleibt so.
        let before = list.len();
        for (mut s, end) in events.iter().filter_map(|e| shown(cx.lang, e, &cx.now)).filter(|(s, _)| s.day <= last) {
            let twin = list[..before].iter_mut().find(|(t, _)| t.last != i && same(t.event, s.event));
            if let Some((twin, _)) = twin {
                twin.last = i;
                twin.mark(mark);
                continue;
            }
            s.last = i;
            s.mark(mark);
            list.push((s, end));
        }
    }
    list.sort_by(|(a, _), (b, _)| {
        (a.day, !a.all_day, a.start, &a.event.title).cmp(&(
            b.day,
            !b.all_day,
            b.start,
            &b.event.title,
        ))
    });
    let total = list.len();
    let mut most = p.i64_or("maxEvents", 5).clamp(1, 100) as usize;
    if layout == "compact" {
        most = most.min(3);
    }
    list.truncate(most);

    let mut f = Filled::default();
    f.until.extend(midnight(&cx.now));
    f.until.extend(list.iter().filter_map(|(_, end)| *end));
    if list.is_empty() {
        return rest.finish(f);
    }
    let with_time = p.bool_or("showTime", true);
    let title = p.str_or("title", "");
    let rows = &mut f.block.rows;
    if !title.trim().is_empty() && layout != "custom" {
        rows.push(Row::line(vec![bold(title.trim()).scaled(1.1)]).role(Role::Title));
    }
    let head = rows.len();
    match layout.as_ref() {
        "custom" => {
            let next = &list[0].0;
            let when = if next.all_day && next.time.is_empty() {
                cx.lang.pick("ganztägig", "all day").into()
            } else {
                next.time.clone()
            };
            let shape = p.str_or("customTemplate", "%next_event%");
            let filled = template(
                &shape,
                &[
                    ("next_event", next.title()),
                    ("next_time", when),
                    ("next_date", words::near_day(cx.lang, next.day, today)),
                    ("event_count", total.to_string()),
                ],
            );
            f.block = Block::lines(&filled);
        }
        "agenda" => {
            let mut day = None;
            for (s, _) in &list {
                if day != Some(s.day) {
                    let gap = if day.is_some() { 0.45 } else { 0.1 };
                    day = Some(s.day);
                    let label = match words::days_between(today, s.day) {
                        0 | 1 => format!(
                            "{}, {}",
                            words::near_day(cx.lang, s.day, today),
                            words::day_month(cx.lang, s.day)
                        ),
                        _ => format!("{}, {}", words::weekday(cx.lang, s.day), words::day_month(cx.lang, s.day)),
                    };
                    rows.push(Row::line(vec![bold(label)]).role(Role::Heading).gap(gap));
                    rows.push(Row::of(Kind::Rule).role(Role::Heading).gap(0.08));
                }
                let time = if with_time { s.time.as_str() } else { "" };
                let mut row = Row::cells(vec![
                    Cell::new(vec![text(time)]),
                    Cell::new(s.spans()).grow(),
                ]);
                row.sticky = true;
                rows.push(row);
            }
        }
        _ => {
            let mut day = None;
            for (s, _) in &list {
                let time = if with_time { s.time.as_str() } else { "" };
                // Der Tag steht nur beim ersten Termin des Tages.
                let label = match day.replace(s.day) {
                    Some(d) if d == s.day => String::new(),
                    _ => words::near_day(cx.lang, s.day, today),
                };
                let sticky = label.is_empty();
                rows.push(Row {
                    sticky,
                    ..Row::cells(vec![
                        Cell::new(vec![bold(label)]),
                        Cell::new(vec![text(time)]),
                        Cell::new(s.spans()).grow(),
                    ])
                    .gap(if layout == "detailed" { 0.25 } else { 0.05 })
                });
                let place = s.event.location.lines().next().unwrap_or("").trim();
                if layout == "detailed" && !place.is_empty() {
                    let place = text(place).scaled(0.85);
                    rows.push(
                        Row::cells(vec![
                            Cell::default(),
                            Cell::default(),
                            Cell::new(vec![place]).grow(),
                        ])
                        .role(Role::Detail)
                        .max_lines(1),
                    );
                }
            }
        }
    }
    if let Some(row) = f.block.rows.get_mut(head).filter(|_| head > 0) {
        row.gap = row.gap.max(0.25);
    }
    if layout != "custom" {
        f.forms = list_forms(f.block.clone());
    }
    rest.finish(f)
}

// Nachrichten

fn news(p: &Props, cx: &Context<'_>) -> Filled {
    let Some(key) = keys("widget_news", p).pop() else {
        return Filled::empty(BoxState::Hidden);
    };
    let got = match fetch(&key, p, 24, cx) {
        Ok(g) => g,
        Err(f) => return f,
    };
    let SourceData::News(items) = &got.data.data else {
        return Filled::empty(BoxState::Failed);
    };
    let most = p.i64_or("maxItems", 5).clamp(1, 50) as usize;
    let items: Vec<_> =
        items.iter().filter(|i| !i.title.trim().is_empty()).take(most).collect();
    if items.is_empty() {
        return got.finish(Filled::default());
    }
    let layout = p.str_or("layout", "headlines");
    let mut rows = Vec::new();
    let title = p.str_or("title", "");
    if !title.trim().is_empty() && layout != "custom" {
        rows.push(Row::line(vec![bold(title.trim()).scaled(1.1)]).role(Role::Title));
    }
    let with_text = layout == "summary" || p.bool_or("showDescription", false);
    match layout.as_ref() {
        "custom" => {
            let values: Vec<(String, String)> = (1..=10)
                .map(|i| {
                    let t = items.get(i - 1).map_or(String::new(), |n| n.title.clone());
                    (format!("headline_{i}"), t)
                })
                .collect();
            let values: Vec<(&str, String)> =
                values.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
            let shape = p.str_or("customTemplate", "%headline_1%");
            rows = Block::lines(&template(&shape, &values)).rows;
        }
        "single" => {
            rows.push(Row::line(vec![bold(items[0].title.as_str())]).max_lines(4));
            if with_text && !items[0].summary.is_empty() {
                let more = text(items[0].summary.as_str()).scaled(0.8);
                rows.push(Row::line(vec![more]).gap(0.3).max_lines(4));
            }
        }
        _ => {
            for (i, item) in items.iter().enumerate() {
                let gap = if i + rows.len() > 0 { 0.35 } else { 0.0 };
                let head = text(item.title.as_str());
                if with_text && !item.summary.is_empty() {
                    let head = Span { bold: true, ..head };
                    rows.push(Row::line(vec![head]).role(Role::Item).gap(gap).max_lines(2));
                    rows.push(Row::line(vec![text(item.summary.as_str())]).max_lines(2));
                } else {
                    rows.push(
                        Row::cells(vec![
                            Cell::new(vec![bold("•")]),
                            Cell::new(vec![head]).grow(),
                        ])
                        .gap(gap),
                    );
                }
            }
        }
    }
    let block = Block::rows(rows);
    got.finish(match layout.as_ref() {
        "custom" | "single" => Filled { block, ..Default::default() },
        _ => Filled::arranged(list_forms(block)),
    })
}

// Countdown

enum Goal {
    Day(Date),
    Moment(Zoned),
}

impl Goal {
    fn day(&self) -> Date {
        match self {
            Goal::Day(d) => *d,
            Goal::Moment(z) => z.date(),
        }
    }
}

/// Liest `2027-03-01`, `2027-03-01T12:00[:00]`, `01.03.2027`.
fn parse_goal(raw: &str, now: &Zoned) -> Option<Goal> {
    let raw = raw.trim();
    let dotted = || {
        let mut parts = raw.split('.').map(|n| n.trim().parse::<i16>().ok());
        let (d, m, y) = (parts.next()??, parts.next()??, parts.next()??);
        Date::new(y, i8::try_from(m).ok()?, i8::try_from(d).ok()?).ok()
    };
    if raw.len() <= 10 {
        return raw.parse::<Date>().ok().or_else(dotted).map(Goal::Day);
    }
    let at = raw.trim_end_matches('Z').replacen(' ', "T", 1).parse::<DateTime>().ok()?;
    if at == at.date().to_datetime(jiff::civil::Time::midnight()) {
        return Some(Goal::Day(at.date()));
    }
    at.to_zoned(now.time_zone().clone()).ok().map(Goal::Moment)
}

/// Nächster Jahrestag ab heute aus `MM-DD` oder einem vollen Datum.
fn next_yearly(raw: &str, today: Date) -> Option<Date> {
    let raw = raw.trim();
    let mut parts = raw.rsplit('-').map(|n| n.parse::<i8>().ok());
    let (d, m) = (parts.next()??, parts.next()??);
    if !(1..=12).contains(&m) || !(1..=date(2024, m, 1).days_in_month()).contains(&d) {
        return None;
    }
    (0..2).find_map(|i| {
        let y = today.year() + i;
        // Der 29.02. gilt in anderen Jahren am 28.02.
        let day = Date::new(y, m, d).or_else(|_| Date::new(y, m, d - 1)).ok()?;
        (day >= today).then_some(day)
    })
}

fn timer(p: &Props, cx: &Context<'_>) -> Filled {
    let today = cx.now.date();
    let own_label = match p.str_or("label", "").trim() {
        "Countdown" => String::new(),
        l => l.to_string(),
    };
    let fixed = p.str_or("targetDate", "");
    let mut until: Vec<Timestamp> = midnight(&cx.now).into_iter().collect();
    let none = serde_json::Map::new();
    let target = p.get("target").and_then(|t| t.as_object()).unwrap_or(&none);
    if target.str_or("kind", "") == "since" {
        return since(p, target, &own_label, cx);
    }
    let mut state = None;
    let hit: Option<(Goal, String)> = match target.str_or("kind", "date").as_ref() {
        "yearly" => next_yearly(&target.str_or("date", ""), today)
            .map(|d| (Goal::Day(d), own_label.clone())),
        "list" => target
            .get("items")
            .and_then(|i| i.as_array())
            .into_iter()
            .flatten()
            .filter_map(|i| i.as_object())
            .filter_map(|i| {
                let raw = i.str_or("date", "");
                let day = if i.bool_or("yearly", false) {
                    next_yearly(&raw, today)?
                } else {
                    parse_goal(&raw, &cx.now)?.day()
                };
                let title = first(i, &["title"], &own_label);
                (day >= today).then_some((Goal::Day(day), title))
            })
            .min_by_key(|(g, _)| g.day()),
        "calendar" => match calendar_goal(p, target, &own_label, cx) {
            Ok((hit, more)) => {
                until.extend(more);
                hit
            }
            Err(f) => return f,
        },
        _ => {
            let goal = parse_goal(&fixed, &cx.now);
            if goal.is_none() {
                state = Some(BoxState::Failed);
            }
            goal.map(|g| (g, own_label.clone()))
        }
    };
    let ended = |until| {
        let done = p.str_or("finishedText", "");
        let done = if done == "Time's up!" { "" } else { done.trim() };
        let show = match p.str_or("afterEnd", "").as_ref() {
            "hide" => false,
            _ => !done.is_empty(),
        };
        let block = if show { Block::lines(done) } else { Block::default() };
        Filled { block, until, state, ..Default::default() }
    };
    let Some((goal, label)) = hit else { return ended(Vec::new()) };
    let left_days = words::days_between(today, goal.day());
    if left_days < 0 {
        return ended(Vec::new());
    }

    let layout = p.str_or("layout", "countdown_large");
    let mut shape = p.str_or("customTemplate", cx.lang.pick("%days% Tage %hours%:%minutes%", "%days% days %hours%:%minutes%")).into_owned();
    let legacy = p.str_or("format", "");
    let mut layout = layout.as_ref();
    if layout == "countdown_large" && !legacy.is_empty() && legacy != "days" {
        shape = [("D", "%days%"), ("HH", "%hours%"), ("MM", "%minutes%"), (":SS", "")]
            .iter()
            .fold(legacy.into_owned(), |s, (a, b)| s.replacen(a, b, 1));
        layout = "custom";
    }
    let has_time = match layout {
        "days_only" => false,
        "custom" => ["%hours%", "%minutes%", "%total_hours%"].iter().any(|m| shape.contains(m)),
        _ => true,
    };
    if has_time && cx.live && cx.quiet && p.str_or("whenQuiet", "hide") != "date" {
        return Filled { until, state: Some(BoxState::Hidden), ..Default::default() };
    }
    let seconds = match &goal {
        Goal::Moment(z) => z.timestamp().as_second(),
        Goal::Day(d) => {
            d.to_zoned(cx.now.time_zone().clone()).map_or(0, |z| z.timestamp().as_second())
        }
    } - cx.now.timestamp().as_second();
    // Angefangene Minuten zählen: Um 23:59 ist noch eine Minute übrig.
    let minutes = (seconds + 59).div_euclid(60);
    let show_time = has_time && cx.live && !cx.quiet && minutes > 0;
    let mut f = Filled { until, ..Default::default() };
    if minutes > 0 {
        if let Goal::Moment(z) = &goal {
            f.until.push(z.timestamp());
        }
    }
    if show_time {
        f.ticks = ticks(p);
    }
    let (d, h, m) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let in_days = || match left_days {
        0 => cx.lang.pick("Heute", "Today").to_string(),
        n if label.is_empty() && layout != "days_only" => cx.lang.pick(format!("Noch {}", words::days(cx.lang, n)), format!("{} left", words::days(cx.lang, n))),
        n => words::days(cx.lang, n),
    };
    let value = match layout {
        _ if !show_time && layout != "custom" => in_days(),
        "custom" if show_time || (!has_time && left_days > 0) => {
            // Ohne Uhrzeit zählen Kalendertage, sonst volle 24 Stunden.
            let n = if has_time { d } else { left_days };
            let mut shape = shape.replace(":%seconds%", "").replace("%seconds%", "");
            if n == 1 {
                shape = shape.replace("%days% Tage", "%days% Tag").replace("%days% days", "%days% day");
            }
            let filled = template(
                &shape,
                &[
                    ("days", n.to_string()),
                    ("hours", format!("{h:02}")),
                    ("minutes", format!("{m:02}")),
                    ("total_hours", (minutes / 60).to_string()),
                    ("label", label.clone()),
                ],
            );
            f.block = Block::lines(&filled);
            return f;
        }
        "custom" => in_days(),
        "countdown_compact" if d == 0 => format!("{h}\u{a0}h {m:02}\u{a0}min"),
        "countdown_compact" => format!("{d}\u{a0}{} {h}\u{a0}h {m:02}\u{a0}min", cx.lang.pick("T", "d")),
        _ if d == 0 => format!("{h:02}:{m:02}\u{a0}{}", cx.lang.pick("Stunden", "hours")),
        _ => format!("{} {h:02}:{m:02}", words::days(cx.lang, d)),
    };
    if label.is_empty() || layout == "custom" {
        f.block.rows = vec![Row::line(labelled(&label, value))];
        return f;
    }
    // Gemessen mit drei Stellen und Uhrzeit, damit die Anordnung bis zum
    // letzten Tag und auf beiden Displayarten dieselbe bleibt.
    let longest = match layout {
        "days_only" => cx.lang.pick("000\u{a0}Tage", "000\u{a0}days"),
        "countdown_compact" => cx.lang.pick("000\u{a0}T 00\u{a0}h 00\u{a0}min", "000\u{a0}d 00\u{a0}h 00\u{a0}min"),
        _ => cx.lang.pick("000\u{a0}Tage 00:00", "000\u{a0}days 00:00"),
    };
    let line = |value: &str| Block::rows(vec![Row::line(labelled(&label, value.into()))]);
    let above = |value: &str, scale: f32| {
        Block::rows(vec![
            Row::line(vec![text(label.as_str()).scaled(scale)]),
            Row::line(vec![bold(value)]),
        ])
    };
    let line = Form::new("line", line(&value)).probe(line(longest));
    let stacked = |scale| {
        Form::new("stacked", above(&value, scale)).probe(above(longest, scale)).sizes(1.0, scale)
    };
    let forms = if layout == "label_above" {
        vec![stacked(0.6), line]
    } else {
        vec![line, stacked(0.6), stacked(0.45)]
    };
    f.block = forms[0].block.clone();
    f.forms = forms;
    f
}

/// Was ein Zähler an einem Tag zeigt.
#[derive(PartialEq)]
struct Count {
    value: String,
    label: String,
    /// Ganzer Satz statt Zahl und Beschriftung.
    line: Option<String>,
    strokes: i64,
    /// `label` ist der Satz zur runden Zahl.
    praised: bool,
}

/// Zählt ab einem Tag aufwärts, davor abwärts. Wechselt höchstens um
/// Mitternacht und nur, wenn sich wirklich etwas ändert.
fn since(p: &Props, target: &Props, label: &str, cx: &Context<'_>) -> Filled {
    let today = cx.now.date();
    let Some(start) = parse_goal(&target.str_or("date", ""), &cx.now).map(|g| g.day()) else {
        return Filled::empty(BoxState::Failed);
    };
    let unit = Unit::parse(&target.str_or("unit", "days"));
    let round = p.bool_or("milestones", false);
    let praise = p.str_or("milestoneText", "").trim().to_string();
    let layout = p.str_or("layout", "days_only");
    let own = p.str_or("customTemplate", "");
    // Uhrzeiten aus einem früheren Countdown gibt es hier nicht.
    let timed = ["%hours%", "%minutes%", "%seconds%", "%total_hours%"];
    let sentence = match cx.lang {
        Lang::De => "Seit %since% %label%",
        Lang::En if label.is_empty() => "For %since%",
        Lang::En => "%label% for %since%",
    };
    let shape = match layout.as_ref() {
        "since_line" => sentence,
        "custom" if own.trim().is_empty() || timed.iter().any(|t| own.contains(t)) => {
            sentence
        }
        "custom" => own.as_ref(),
        _ => "",
    };
    let digits = shape.contains("%digit_");
    let show = |day: Date| -> Count {
        let e = Elapsed::new(start, day);
        let words = |dative| e.words(cx.lang, unit, dative);
        let mut c = Count {
            value: match (e.ahead, words(false)) {
                (0, Some(w)) => w,
                (0, None) => cx.lang.pick("Erster Tag", "First day").into(),
                (1, _) => cx.lang.pick("Morgen", "Tomorrow").into(),
                (n, _) => format!("In {n}\u{a0}{}", cx.lang.pick("Tagen", "days")),
            },
            label: label.to_string(),
            line: None,
            strokes: 0,
            praised: false,
        };
        let special = e.milestone(cx.lang).filter(|_| round);
        if let Some(m) = &special {
            c.value = format!("{m}!");
            if !praise.is_empty() {
                c.label = praise.clone();
                c.praised = true;
            }
        }
        if layout == "tally" {
            let n = match unit {
                Unit::YearsMonths | Unit::Full => e.years(),
                u => e.count(u),
            };
            c.strokes = if n <= 100 { n } else { 0 };
            if c.strokes > 0 {
                c.value.clear();
            }
        } else if digits || (!shape.is_empty() && special.is_none() && e.days > 0) {
            c.line = Some(count_line(cx.lang, shape, &e, unit, start, label));
        }
        c
    };
    let now = show(today);
    let mut next = today;
    let change = (0..400).find_map(|_| {
        next = next.tomorrow().ok()?;
        (show(next) != now).then_some(next)
    });
    let until = change
        .and_then(|d| d.to_zoned(cx.now.time_zone().clone()).ok())
        .map(|z| z.timestamp())
        .into_iter()
        .collect();
    let mut f = Filled { until, ..Default::default() };
    if let Some(line) = &now.line {
        f.block = Block::lines(line.trim());
        return f;
    }
    let label = now.label.as_str();
    if now.strokes > 0 {
        let mut spans = Vec::new();
        for i in 0..(now.strokes + 4) / 5 {
            if i > 0 {
                spans.push(text(" "));
            }
            spans.push(icon(Icon::Tally((now.strokes - i * 5).min(5) as u8), 1.0));
        }
        f.block.rows = vec![Row::line(spans)];
        if !label.is_empty() {
            f.block.rows.push(Row::line(vec![text(label).scaled(0.5)]));
        }
        return f;
    }
    if label.is_empty() {
        f.block.rows = vec![Row::line(vec![text(now.value)])];
        return f;
    }
    let row = |s| Row::line(vec![s]);
    let small = |scale| row(text(label).scaled(scale));
    let forms = |value: &str| {
        if layout == "label_above" {
            vec![
                ("stacked", 0.6, Block::rows(vec![small(0.6), row(bold(value))])),
                ("line", 1.0, Block::rows(vec![Row::line(labelled(label, value.into()))])),
            ]
        } else {
            let line = Row::line(vec![bold(value), text(format!(" {label}"))]);
            let below = |k| Block::rows(vec![row(bold(value)), small(k)]);
            // Ein eigener Satz steht unter der runden Zahl, wenn Platz ist.
            if now.praised {
                return vec![("stacked", 0.6, below(0.6)), ("line", 1.0, Block::rows(vec![line]))];
            }
            vec![
                ("line", 1.0, Block::rows(vec![line])),
                ("stacked", 0.6, below(0.6)),
                ("stacked", 0.45, below(0.45)),
            ]
        }
    };
    // Gemessen am längsten Stand, damit die Anordnung über Jahre bleibt.
    f.forms = forms(&now.value)
        .into_iter()
        .zip(forms(unit.longest(cx.lang)))
        .map(|((id, scale, block), (_, _, long))| {
            let form = Form::new(id, block).probe(long);
            if scale < 1.0 { form.sizes(1.0, scale) } else { form }
        })
        .collect();
    f.block = f.forms[0].block.clone();
    f
}

/// Setzt die Platzhalter eines Zählers ein. `%digit_1%` ist die letzte Ziffer.
fn count_line(l: Lang, shape: &str, e: &Elapsed, unit: Unit, start: Date, label: &str) -> String {
    let mut shape = shape.to_string();
    for (n, name, many, one, english) in [
        (e.days, "days", "Tage", "Tag", "day"),
        (e.days / 7, "weeks", "Wochen", "Woche", "week"),
        (e.months, "months", "Monate", "Monat", "month"),
        (e.years(), "years", "Jahre", "Jahr", "year"),
        (e.months % 12, "months_left", "Monate", "Monat", "month"),
        (e.rest, "days_left", "Tage", "Tag", "day"),
    ] {
        if n == 1 {
            shape = shape
                .replace(&format!("%{name}% {many}n"), &format!("%{name}% {one}"))
                .replace(&format!("%{name}% {many}"), &format!("%{name}% {one}"))
                .replace(&format!("%{name}% {english}s"), &format!("%{name}% {english}"));
        }
    }
    let count = if e.ahead > 0 { e.ahead } else { e.count(unit) };
    let words = |dative| e.words(l, unit, dative).unwrap_or_default();
    let mut values = vec![
        ("value", words(false)),
        ("since", words(true)),
        ("days", e.days.to_string()),
        ("weeks", (e.days / 7).to_string()),
        ("months", e.months.to_string()),
        ("years", e.years().to_string()),
        ("months_left", (e.months % 12).to_string()),
        ("days_left", e.rest.to_string()),
        ("start", words::numeric(l, start)),
        ("label", label.to_string()),
    ];
    let mut left = count;
    for name in ["digit_1", "digit_2", "digit_3", "digit_4", "digit_5", "digit_6"] {
        values.push((name, (left % 10).to_string()));
        left /= 10;
    }
    template(&shape, &values)
}

type CalendarGoal = (Option<(Goal, String)>, Vec<Timestamp>);

#[allow(clippy::result_large_err)]
fn calendar_goal(
    p: &Props,
    target: &Props,
    label: &str,
    cx: &Context<'_>,
) -> Result<CalendarGoal, Filled> {
    let Some(url) = web_address(target, "icalUrl") else {
        return Err(Filled::empty(BoxState::Hidden));
    };
    let got = fetch(&SourceKey::Calendar { url }, p, 72, cx)?;
    let SourceData::Calendar(events) = &got.data.data else {
        return Err(Filled::empty(BoxState::Failed));
    };
    let wanted = target.str_or("match", "").trim().to_lowercase();
    let today = cx.now.date();
    let hit = events
        .iter()
        .filter(|e| e.title.to_lowercase().contains(&wanted))
        .filter_map(|e| {
            let day = match e.when {
                EventTime::AllDay { from, .. } => from,
                EventTime::Timed { start, .. } => {
                    start.to_zoned(cx.now.time_zone().clone()).date()
                }
            };
            (day >= today).then_some((day, e))
        })
        .min_by_key(|(day, e)| (*day, e.title.clone()));
    let hit = hit.map(|(day, e)| {
        let title = if label.is_empty() { e.title.clone() } else { label.to_string() };
        (Goal::Day(day), title)
    });
    Ok((hit, got.until))
}

// Eigene Daten, System, Home Assistant

fn custom(p: &Props, cx: &Context<'_>) -> Filled {
    let Some(key) = keys("widget_custom", p).pop() else {
        return Filled::empty(BoxState::Hidden);
    };
    let got = match fetch(&key, p, 24, cx) {
        Ok(g) => g,
        Err(f) => return f,
    };
    let SourceData::Json(json) = &got.data.data else {
        return Filled::empty(BoxState::Failed);
    };
    let path = p.str_or("jsonPath", "");
    let value = path.trim().split('.').filter(|s| !s.is_empty()).try_fold(json, |v, key| {
        match v {
            serde_json::Value::Array(a) => key.parse::<usize>().ok().and_then(|i| a.get(i)),
            v => v.get(key),
        }
    });
    let value = match value {
        None | Some(serde_json::Value::Null) => return Filled::empty(BoxState::Failed),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Bool(b)) => if *b { cx.lang.pick("Ja", "Yes") } else { cx.lang.pick("Nein", "No") }.into(),
        Some(serde_json::Value::Number(n)) => words::localized(cx.lang, &n.to_string()),
        Some(other) => other.to_string(),
    };
    let value: String = value.chars().take(200).collect();
    let line = format!("{}{value}{}", p.str_or("prefix", ""), p.str_or("suffix", ""));
    got.finish(Filled { block: Block::lines(&line), ..Default::default() })
}

fn system(p: &Props, cx: &Context<'_>) -> Filled {
    let got = match fetch(&SourceKey::System, p, 24, cx) {
        Ok(g) => g,
        Err(f) => return f,
    };
    let SourceData::System(s) = &got.data.data else {
        return Filled::empty(BoxState::Failed);
    };
    let load = words::localized(cx.lang, &format!("{:.2}", s.load[0]));
    let memory = format!("{}/{}\u{a0}MB", s.mem_used_mb, s.mem_total_mb);
    let heat = s.temp_c.map(|t| format!("{t:.0}\u{a0}°C"));
    let up = match s.uptime_s / 86400 {
        0 => format!("{}\u{a0}h", s.uptime_s / 3600),
        d => words::days(cx.lang, d as i64),
    };
    let labels = p.bool_or("showLabels", true);
    let values = [
        (cx.lang.pick("Last", "Load"), Some(load.clone())),
        (cx.lang.pick("Speicher", "Memory"), Some(memory.clone())),
        (cx.lang.pick("Temperatur", "Temperature"), heat.clone()),
    ];
    let values = values.into_iter().filter_map(|(l, v)| Some((l, v?)));
    let rows = match p.str_or("layout", "vertical").as_ref() {
        "custom" => {
            let shape = p.str_or("customTemplate", "%cpu% | %memory% | %temperature%");
            let filled = template(
                &shape,
                &[
                    ("cpu", load),
                    ("memory", memory),
                    ("temperature", heat.unwrap_or_else(|| "–".into())),
                    ("uptime", up),
                    ("hostname", s.hostname.clone()),
                ],
            );
            Block::lines(&filled).rows
        }
        "horizontal" => {
            let bits: Vec<String> = values
                .map(|(l, v)| if labels { format!("{l}\u{a0}{v}") } else { v })
                .collect();
            vec![Row::line(vec![text(bits.join(" · "))])]
        }
        "compact" => {
            let bits: Vec<String> = values.map(|(_, v)| v).collect();
            vec![Row::line(vec![text(bits.join(" · "))])]
        }
        _ => values
            .map(|(l, v)| {
                let mut cells = Vec::new();
                if labels {
                    cells.push(Cell::new(vec![text(l)]));
                }
                cells.push(Cell::new(vec![bold(v)]));
                Row::cells(cells)
            })
            .collect(),
    };
    if p.str_or("layout", "vertical") == "vertical" {
        return got.finish(Filled::arranged(list_forms(Block::rows(rows))));
    }
    got.finish(Filled::block(rows))
}

fn hass(p: &Props, cx: &Context<'_>) -> Filled {
    let keys = keys("widget_hass", p);
    if keys.is_empty() {
        return Filled::empty(BoxState::Hidden);
    }
    let mut found: Vec<HassState> = Vec::new();
    let mut note = None;
    let mut until = Vec::new();
    let mut missing = None;
    for key in &keys {
        match fetch(key, p, 24, cx) {
            Ok(got) => {
                if let SourceData::Hass(s) = &got.data.data {
                    found.push(s.clone());
                }
                note = got.stale.or(note);
                until.extend(got.until);
            }
            Err(f) => missing = missing.or(f.state),
        }
    }
    if found.is_empty() {
        return Filled::empty(missing.unwrap_or(BoxState::Failed));
    }
    let label = p.str_or("label", "");
    let reading = |s: &HassState| match s.state.trim().parse::<f64>() {
        Ok(_) if s.unit.is_empty() => words::localized(cx.lang, &s.state),
        Ok(_) => format!("{}\u{a0}{}", words::localized(cx.lang, &s.state), s.unit),
        Err(_) => "–".into(),
    };
    let name = |s: &HassState| if s.name.is_empty() { s.entity.clone() } else { s.name.clone() };
    let mode = p.str_or("hassMode", "temperature");
    let several = keys.len() > 1 && mode != "alarm";
    let single = match mode.as_ref() {
        "alarm" => words::alarm(cx.lang, &found[0].state),
        "presence" => words::presence(cx.lang, &found[0].state),
        _ => reading(&found[0]),
    };
    let rows = match mode.as_ref() {
        "alarm" => vec![Row::line(labelled(&label, words::alarm(cx.lang, &found[0].state)))],
        "presence" if keys.len() == 1 => {
            vec![Row::line(labelled(&label, words::presence(cx.lang, &found[0].state)))]
        }
        "presence" => {
            let home: Vec<_> = found.iter().filter(|s| s.state == "home").collect();
            let head = match home.len() {
                0 => cx.lang.pick("Niemand zuhause", "Nobody home").to_string(),
                n => format!("{n} {}", cx.lang.pick("zuhause", "home")),
            };
            let mut rows = vec![Row::line(vec![bold(head)]).role(Role::Title)];
            rows.extend(home.iter().map(|s| Row::line(vec![text(name(s))]).role(Role::Item)));
            rows
        }
        _ if keys.len() == 1 => vec![Row::line(labelled(&label, reading(&found[0])))],
        _ => found
            .iter()
            .map(|s| {
                Row::cells(vec![
                    Cell::new(vec![text(name(s))]),
                    Cell::new(vec![bold(reading(s))]).right(),
                ])
            })
            .collect(),
    };
    let mut forms = if several {
        list_forms(Block::rows(rows))
    } else {
        let mut all = vec![Form::new("line", Block::rows(rows))];
        if !label.trim().is_empty() {
            for scale in [0.6, 0.45] {
                let name = text(label.trim().trim_end_matches(':')).scaled(scale);
                let rows = vec![Row::line(vec![name]), Row::line(vec![bold(single.as_str())])];
                all.push(Form::new("stacked", Block::rows(rows)).sizes(1.0, scale));
            }
        }
        all
    };
    let state = note.is_some().then_some(BoxState::Stale);
    if let Some(note) = note.map(small) {
        forms.iter_mut().for_each(|f| f.block.rows.push(note.clone()));
    }
    Filled { until, state, ..Filled::arranged(forms) }
}

// Fortschritt und Feiertage

fn progress(p: &Props, cx: &Context<'_>) -> Filled {
    let today = cx.now.date();
    let period = p.str_or("period", "year");
    // In ganzen Tagen bzw. Stunden, damit das Bild dazwischen gleich bleibt.
    let (german, english, done, total) = match period.as_ref() {
        "month" => (("Monat", "Tag"), ("Month", "Day"), i32::from(today.day()), i32::from(today.days_in_month())),
        "week" => {
            (("Woche", "Tag"), ("Week", "Day"), i32::from(today.weekday().to_monday_one_offset()), 7)
        }
        "day" => (("Tag", "Stunde"), ("Day", "Hour"), i32::from(cx.now.hour()) + 1, 24),
        _ => (("Jahr", "Tag"), ("Year", "Day"), i32::from(today.day_of_year()), i32::from(today.days_in_year())),
    };
    let (name, unit) = cx.lang.pick(german, english);
    let ratio = (done - 1) as f32 / total as f32;
    let percent = format!("{}\u{a0}%", (done - 1) * 100 / total);
    let of = cx.lang.pick("von", "of");
    let count = format!("{unit} {done} {of} {total}");
    let layout = p.str_or("layout", "bar_percent");
    let full = "100\u{a0}%";
    let bar = |label: Option<&str>| Row::of(Kind::Bar(ratio, label.map(Into::into)));
    let line = |s: &str| Row::line(vec![text(s)]).max_lines(1);
    let forms = match layout.as_ref() {
        "full" => {
            let most = format!("{unit} {total} {of} {total}");
            let with = |p: &str, c: &str| Block::rows(vec![line(c), bar(Some(p)).gap(0.1)]);
            let apart = |p: &str, c: &str, s: f32| {
                let count = Row::line(vec![text(c).scaled(s)]);
                Block::rows(vec![line(p), bar(None).gap(0.1), count.gap(0.1)])
            };
            let mut all = vec![Form::new("line", with(&percent, &count)).probe(with(full, &most))];
            all.extend([0.6, 0.45].map(|s| {
                Form::new("stacked", apart(&percent, &count, s)).probe(apart(full, &most, s)).sizes(1.0, s)
            }));
            all
        }
        "bar" | "percent" | "count" | "custom" => Vec::new(),
        _ => {
            let apart = |p: &str| Block::rows(vec![line(p), bar(None).gap(0.1)]);
            vec![
                Form::new("line", Block::rows(vec![bar(Some(&percent))]))
                    .probe(Block::rows(vec![bar(Some(full))])),
                Form::new("stacked", apart(&percent)).probe(apart(full)),
            ]
        }
    };
    let rows = match layout.as_ref() {
        "bar" => vec![Row::of(Kind::Bar(ratio, None))],
        "percent" => vec![Row::line(vec![text(percent)])],
        "count" => vec![Row::line(vec![text(count)])],
        "custom" => template_with(
            &first(p, &["customTemplate"], "%bar% %percent%"),
            &[
                ("bar", "\u{1}".into()),
                ("percent", percent),
                ("current", done.to_string()),
                ("total", total.to_string()),
                ("remaining", (total - done).to_string()),
                ("period", name.into()),
            ],
            "\u{1}",
            Piece::Bar(ratio, p.i64_or("barWidth", 20).clamp(5, 60) as f32 * 0.5),
        ),
        _ => Vec::new(),
    };
    let mut f = if forms.is_empty() { Filled::block(rows) } else { Filled::arranged(forms) };
    f.until.extend(if period == "day" { next_hour(&cx.now) } else { midnight(&cx.now) });
    f
}

fn next_hour(now: &Zoned) -> Option<Timestamp> {
    let left = 3600 - i64::from(now.minute()) * 60 - i64::from(now.second());
    Timestamp::from_second(now.timestamp().as_second() + left).ok()
}

fn holiday(p: &Props, cx: &Context<'_>) -> Filled {
    let today = cx.now.date();
    let (code, state) = holidays::state(cx.lang, p.str_or("state", "DE").trim());
    let layout = p.str_or("layout", "next_countdown");
    let count = p.i64_or("count", 3).clamp(1, 10) as usize;
    let list = holidays::upcoming(cx.lang, today, code, count);
    let mut f = Filled { until: midnight(&cx.now).into_iter().collect(), ..Default::default() };
    let Some(&(day, name)) = list.first() else { return f };
    let left = words::days_between(today, day);
    let when = match left {
        0 => cx.lang.pick("heute", "today").to_string(),
        1 => cx.lang.pick("morgen", "tomorrow").into(),
        n => format!("in\u{a0}{n}\u{a0}{}", cx.lang.pick("Tagen", "days")),
    };
    let dated = words::with_weekday(cx.lang, words::weekday_short(cx.lang, day), &words::numeric(cx.lang, day));
    if layout == "list" {
        let rows = list
            .iter()
            .map(|&(d, n)| {
                Row::cells(vec![
                    Cell::new(vec![text(words::weekday_short(cx.lang, d))]),
                    Cell::new(vec![text(words::numeric(cx.lang, d))]),
                    Cell::new(vec![bold(n)]).grow(),
                ])
                .gap(0.05)
            })
            .collect();
        return Filled { until: f.until, ..Filled::arranged(list_forms(Block::rows(rows))) };
    }
    f.block.rows = match layout.as_ref() {
        "custom" => {
            let shape = first(p, &["customTemplate"], "%name% (%date%)");
            let filled = template(
                &shape,
                &[
                    ("name", name.into()),
                    ("weekday", words::weekday_short(cx.lang, day).into()),
                    ("date", words::numeric(cx.lang, day)),
                    ("days", left.to_string()),
                    ("state", state.into()),
                ],
            );
            Block::lines(&filled).rows
        }
        _ => {
            let next = layout == "next";
            // Der längste Name im Jahr, damit nicht jeder Feiertag anders aussieht.
            let longest = holidays::upcoming(cx.lang, today, code, 20)
                .into_iter()
                .map(|h| h.1)
                .max_by_key(|n| (n.chars().count(), *n))
                .unwrap_or(name);
            let forms = holiday_forms(name, &dated, (!next).then_some(when.as_str()));
            let day = cx.lang.pick("Mo,\u{a0}00.00.0000", "Wed\u{a0}00\u{a0}May\u{a0}0000");
            let probes =
                holiday_forms(longest, day, (!next).then_some(cx.lang.pick("in\u{a0}000\u{a0}Tagen", "in\u{a0}000\u{a0}days")));
            let forms = forms.into_iter().zip(probes).map(|(f, p)| f.probe(p.block)).collect();
            return Filled { until: f.until, ..Filled::arranged(forms) };
        }
    };
    f
}

/// `people` setzt der Rahmen aus den Einstellungen ein.
pub fn people(p: &Props) -> Vec<Person> {
    let list = p.get("people").and_then(|v| v.as_array()).map_or(&[][..], Vec::as_slice);
    list.iter().filter_map(|v| Person::deserialize(v).ok()).filter(Person::valid).collect()
}

fn birthdays(p: &Props, cx: &Context<'_>) -> Filled {
    let today = cx.now.date();
    let ahead = p.i64_or("daysAhead", 14).clamp(0, 366);
    let count = p.i64_or("count", 3).clamp(1, 10) as usize;
    let ages = p.bool_or("showAge", true);
    let until = midnight(&cx.now).into_iter().collect();
    let mut list: Vec<_> = people(p)
        .into_iter()
        .filter_map(|x| x.next(today).map(|day| (day, x)))
        .filter(|(day, _)| words::days_between(today, *day) <= ahead)
        .collect();
    list.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
    list.truncate(count);
    // Satz, dazu Alter oder Jahre.
    let said = |day: Date, x: &Person| {
        let name = x.name.trim();
        let years = x.years(day).filter(|_| ages).map(|n| match x.kind {
            PersonKind::Birthday => format!("{}\u{a0}{n}", cx.lang.pick("wird", "turns")),
            PersonKind::Anniversary if n == 1 => cx.lang.pick("1\u{a0}Jahr", "1\u{a0}year").into(),
            PersonKind::Anniversary => format!("{n}\u{a0}{}", cx.lang.pick("Jahre", "years")),
        });
        let now = cx.lang.pick("Heute", "Today");
        match (words::days_between(today, day), years) {
            (0, Some(y)) if x.kind == PersonKind::Birthday => (format!("{now}: {name} {y}"), None),
            (0, Some(y)) => (format!("{now}: {name}, {y}"), None),
            (0, None) => (format!("{now}: {name}"), None),
            (1, y) => (format!("{name} {}", cx.lang.pick("morgen", "tomorrow")), y),
            (n, y) => (format!("{name} in\u{a0}{n}\u{a0}{}", cx.lang.pick("Tagen", "days")), y),
        }
    };
    let filled = match &list[..] {
        [] => Filled::default(),
        [(day, x)] => {
            let (title, years) = said(*day, x);
            if *day == today {
                Filled::block(vec![Row::line(vec![bold(title)])])
            } else {
                let dated = words::with_weekday(cx.lang, words::weekday_short(cx.lang, *day), &words::day_month(cx.lang, *day));
                let more = years.map_or(dated.clone(), |y| format!("{y} · {dated}"));
                Filled::arranged(holiday_forms(&title, &more, None))
            }
        }
        _ => {
            let any = list.iter().any(|(day, x)| said(*day, x).1.is_some());
            let rows = list.iter().map(|(day, x)| {
                let (title, years) = said(*day, x);
                let mut cells = vec![Cell::new(vec![bold(title)]).grow()];
                if any {
                    cells.push(Cell::new(vec![text(years.unwrap_or_default())]));
                }
                Row::cells(cells).gap(0.05)
            });
            Filled::arranged(list_forms(Block::rows(rows.collect())))
        }
    };
    Filled { until, ..filled }
}

/// Termine aus einer hochgeladenen Datei.
fn own_pickups(p: &Props) -> Vec<Pickup> {
    let list = p.get("pickups").and_then(|v| v.as_array()).map_or(&[][..], Vec::as_slice);
    let list = list.iter().take(MAX_PICKUPS).filter_map(|v| Pickup::deserialize(v).ok()).collect::<Vec<_>>();
    pickups::tidy(list.iter().map(|x| (x.day, x.title.as_str())))
}

fn bins(p: &Props, cx: &Context<'_>) -> Filled {
    let mut list = own_pickups(p);
    let mut got = None;
    if list.is_empty() {
        let Some(key) = keys("widget_pickups", p).pop() else { return Filled::empty(BoxState::Hidden) };
        // Termine stehen Monate vorher fest, ein Monat ohne Abruf schadet nicht.
        let mut g = match fetch(&key, p, 24 * 30, cx) {
            Ok(g) => g,
            Err(f) => return f,
        };
        let SourceData::Calendar(events) = &g.data.data else { return Filled::empty(BoxState::Failed) };
        list = pickups::pickups(events, cx.now.time_zone());
        // Der Hinweis auf den alten Stand stünde sonst neben der Tonne.
        if g.stale.take().is_some() {
            g.until.truncate(1);
        }
        got = Some(g);
    }
    let (today, zone) = (cx.now.date(), cx.now.time_zone());
    let hour = |day: Date, hour: i64| match hour {
        24.. => day.tomorrow().ok()?.at(0, 0, 0, 0).to_zoned(zone.clone()).ok(),
        h => day.at(h as i8, 0, 0, 0).to_zoned(zone.clone()).ok(),
    };
    let from = hour(today, p.i64_or("fromHour", 12).clamp(0, 23));
    let to = hour(today, p.i64_or("untilHour", 12).clamp(1, 24));
    let (evening, over) = (from.as_ref().is_some_and(|t| cx.now >= *t), to.as_ref().is_some_and(|t| cx.now >= *t));

    let mut days: Vec<(Date, Vec<&str>)> = Vec::new();
    for x in list.iter().filter(|x| x.day >= today) {
        match days.last_mut() {
            Some((day, names)) if *day == x.day => names.push(&x.title),
            _ => days.push((x.day, vec![&x.title])),
        }
    }
    let names = |day: Option<Date>| days.iter().find(|(d, _)| Some(*d) == day).map(|(_, n)| words::and(cx.lang, n));
    let (now, next) = (names(Some(today)), names(today.tomorrow().ok()));
    let as_list = p.str_or("layout", "notice") == "list";
    let mut until: Vec<Timestamp> = midnight(&cx.now).into_iter().collect();
    until.extend(to.filter(|_| now.is_some() && !over).map(|t| t.timestamp()));
    until.extend(from.filter(|_| next.is_some() && !evening && !as_list).map(|t| t.timestamp()));

    let filled = if as_list {
        let count = p.i64_or("count", 4).clamp(1, 10) as usize;
        let rows = days.iter().filter(|(d, _)| *d > today || !over).take(count).map(|(day, names)| {
            Row::cells(vec![
                Cell::new(vec![text(words::weekday_short(cx.lang, *day))]),
                Cell::new(vec![text(words::day_month(cx.lang, *day))]),
                Cell::new(vec![bold(words::and(cx.lang, names))]).grow(),
            ])
            .gap(0.05)
        });
        let block = Block::rows(rows.collect());
        if block.is_empty() { Filled::default() } else { Filled::arranged(list_forms(block)) }
    } else {
        let mut said = Vec::new();
        said.extend(now.filter(|_| !over).map(|n| (cx.lang.pick("Heute", "Today"), n, "")));
        said.extend(next.filter(|_| evening).map(|n| {
            let (when, what) = cx.lang.pick(("Morgen", "rausstellen"), ("Put out for tomorrow", ""));
            (when, n, what)
        }));
        if said.is_empty() { Filled::default() } else { Filled::arranged(bin_forms(&said)) }
    };
    let ends = list.last().map(|x| x.day);
    let filled = Filled { until, ends, ..filled };
    match got {
        Some(g) => g.finish(filled),
        None => filled,
    }
}

/// Je Tag: wann, welche Tonnen, was zu tun ist.
fn bin_forms(said: &[(&str, String, &str)]) -> Vec<Form> {
    let line = said.iter().map(|(when, names, what)| {
        let mut all = vec![text(format!("{when}: ")), bold(names.clone())];
        if !what.is_empty() {
            all.push(text(format!(" {what}")));
        }
        Row::line(all)
    });
    let stacked = |scale: f32| {
        let rows = said.iter().enumerate().flat_map(|(i, (when, names, what))| {
            let head = format!("{when} {what}").trim_end().to_string();
            let gap = if i > 0 { 0.4 } else { 0.0 };
            [Row::line(vec![text(head).scaled(scale)]).gap(gap), Row::line(vec![bold(names.clone())])]
        });
        Block::rows(rows.collect())
    };
    vec![
        Form::new("line", Block::rows(line.collect())),
        Form::new("stacked", stacked(1.0)),
        Form::new("stacked", stacked(0.7)).sizes(1.0, 0.7),
    ]
}

fn holiday_forms(name: &str, dated: &str, when: Option<&str>) -> Vec<Form> {
    let small = |s: &str, scale: f32| Row::line(vec![text(s).scaled(scale)]);
    let both = when.map_or(dated.to_string(), |w| format!("{dated} · {w}"));
    let title = || Row::line(vec![bold(name)]);
    let mut all = vec![Form::new("stacked", Block::rows(vec![title(), small(&both, 1.0)]))];
    all.push(Form::new("stacked", Block::rows(vec![title(), small(&both, 0.7)])).sizes(1.0, 0.7));
    for scale in [1.0, 0.8, 0.62] {
        let parts = vec![Block::rows(vec![title()]), Block::rows(vec![small(&both, scale)])];
        let side = Side { parts, gap: 0.6, how: Beside::Baseline };
        let row = Block::rows(vec![Row::of(Kind::Side(side))]);
        all.push(Form::new("row", row).sizes(1.0, scale));
    }
    if let Some(when) = when {
        for scale in [0.8, 0.62] {
            let rows = vec![title(), small(dated, scale).gap(0.1), small(when, scale)];
            all.push(Form::new("narrow", Block::rows(rows)).sizes(1.0, scale));
        }
    }
    all
}
