//! Seiten aus einem Design: Elemente in Reihenfolge, Boxen, Gültigkeit.

use eink_core::{
    Lang, fresh_first, memories, BoxState, Design, Element, ElementBox, Fitted, Memories, PanelMode, PhotoExtra, PhotoFit, PhotoKey, Props, PropsExt,
    RenderInput, SourceData, SourceKey, Validity, Weight, ALBUM_ALL,
};
use jiff::{SignedDuration, Timestamp, Zoned};

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::arrange;
use crate::canvas::{luma, parse_color, Area, Canvas, Rgb, BLACK, WHITE};
use crate::daytime;
use crate::font::{Fonts, WORK_ELEMENT, WORK_PAGE};
use crate::layout::{Align, Block, Fit, Mark, Outcome, Role, Setter, Style, Trial, VAlign};
use crate::paint::{qr_field, shape, Pen, Pivot, ShapeSpec, Tints};
use crate::screens::label;
use crate::photo::{Pictures, Scale, Sort, Spec};
use crate::widgets::{default_size, fill, keys, midnight, Context};

/// Innenabstand der Widgets.
const PAD: (f64, f64) = (8.0, 4.0);

/// Listen schrumpfen höchstens auf diesen Anteil, danach „+n weitere“. Zehn
/// winzige Termine liest aus zwei Metern niemand.
const LIST_SHRINK: f64 = 0.75;
/// In Spalten dürfen sie bis hierher, wenn dafür mehr Einträge Platz finden.
const COLUMN_FLOOR: f64 = 16.0;

/// Grundaufwand eines Elements.
const BASE: u64 = 200;

/// So viele Elemente einer Seite werden gezeichnet.
const MAX_ELEMENTS: usize = 2000;

/// Zusatz im Foto, wenn der vorgebende Rahmen es schon gewählt hat.
pub const SHOWN_LINE: &str = "shownLine";

#[derive(Default)]
pub struct Result {
    /// Geleistete Arbeit, siehe [`WORK_PAGE`].
    pub work: u64,
    pub boxes: Vec<ElementBox>,
    pub used: Vec<SourceKey>,
    until: Vec<Validity>,
    /// Wechsel in Widgets. Läuft auf der Seite eine Uhr, warten sie auf deren
    /// nächsten Takt, damit beides zusammen aufs Display kommt.
    data_until: Vec<Timestamp>,
    /// Kürzester Takt einer Uhr in Minuten.
    every: Option<i64>,
    /// Siehe [`eink_core::Rendered::still`].
    pub still: Option<u64>,
    pub photos: Vec<eink_core::DrawnPhoto>,
}

/// So lange warten geänderte Daten höchstens auf die Uhr, in Minuten.
const DATA_STEP: i64 = 5;

impl Result {
    pub fn content(&mut self, at: Timestamp) {
        self.until.push(Validity { at, weight: Weight::Content });
    }

    /// Frühester Zeitpunkt nach `now`; bei Gleichstand zählt der Inhalt.
    pub fn valid_until(&self, now: &Zoned) -> Option<Validity> {
        let data = self.data_until.iter().filter(|at| **at > now.timestamp()).map(|&at| {
            let step = self.every.map(|e| on_step(at, now, e.min(DATA_STEP)));
            match step.flatten().filter(|s| *s != at) {
                Some(at) => Validity { at, weight: Weight::Tick },
                None => Validity { at, weight: Weight::Content },
            }
        });
        self.until
            .iter()
            .copied()
            .chain(data)
            .filter(|v| v.at > now.timestamp())
            .min_by_key(|v| (v.at, v.weight == Weight::Tick))
    }
}

/// Element als Text, auch unter den Namen des alten Editors.
pub fn kind(e: &Element) -> &str {
    known(&e.kind)
}

pub fn known(kind: &str) -> &str {
    match kind {
        "i-text" | "textbox" => "text",
        k => k,
    }
}

/// Sichtbare Elemente von unten nach oben.
pub fn ordered(design: &Design) -> Vec<&Element> {
    let mut list: Vec<_> = design.elements.iter().filter(|e| e.is_visible()).collect();
    list.sort_by_key(|e| e.z_index);
    list
}

/// Zeichenfläche gleichmäßig auf das Panel: Faktor und Versatz.
struct Fitting {
    k: f64,
    x: f64,
    y: f64,
}

pub fn design(d: &Design, input: &RenderInput<'_>, fonts: &mut Fonts<'_>) -> (Canvas, Result) {
    let background = parse_color(&d.canvas.background).unwrap_or(WHITE);
    let mut canvas = Canvas::new(input.panel, background);
    let (pw, ph) = canvas.size();
    let (cw, ch) = (f64::from(d.canvas.width.max(1)), f64::from(d.canvas.height.max(1)));
    let k = (f64::from(pw) / cw).min(f64::from(ph) / ch);
    let to = Fitting {
        k,
        x: ((f64::from(pw) - cw * k) / 2.0).round(),
        y: ((f64::from(ph) - ch * k) / 2.0).round(),
    };
    canvas.set_clip(Area {
        x: to.x as i32,
        y: to.y as i32,
        w: (cw * k).round() as i32,
        h: (ch * k).round() as i32,
    });
    let pictures = Pictures::new(input.media, input.panel);
    let mut out = Result::default();
    let mut albums = Vec::new();
    let color = input.panel.mode == PanelMode::Color6;
    let elements = ordered(d);
    let mut still = DefaultHasher::new();
    format!("{:?}", input.panel).hash(&mut still);
    (input.quiet, input.clock_ok, d.canvas.width, d.canvas.height, &d.canvas.background).hash(&mut still);
    // Only for English, so that German marks stay what they were.
    if input.lang == Lang::En {
        input.lang.hash(&mut still);
    }
    let codes: HashSet<&str> = elements
        .iter()
        .filter(|e| kind(e) == "widget_qr" && !qr_content(&e.properties).is_empty())
        .map(|e| e.id.as_str())
        .collect();
    let mut work = WORK_PAGE;
    let mut weights = HashMap::new();
    for (n, e) in elements.into_iter().enumerate() {
        // Ältere Seiten bringen den QR-Code zusätzlich als Rechtecke mit.
        if codes.contains(e.properties.str_or("qrOf", "").as_ref()) {
            continue;
        }
        let p = &*styled(&e.properties, color);
        // Text, Bilder und Formen melden keine Fläche.
        let fixed = matches!(kind(e), "shape" | "image" | "widget_qr" | "text");
        serde_json::to_string(e).unwrap_or_default().hash(&mut still);
        let shown = match daytime::shown(p, input.at) {
            // Ohne gestellte Uhr ist jede Tageszeit geraten.
            Some((on, until)) if input.clock_ok => {
                until.into_iter().for_each(|at| out.content(at));
                on
            }
            window => window.is_none(),
        };
        let round = |v: f64| v.round().clamp(-20_000.0, 20_000.0) as i32;
        let (x, y) = (round(to.x + e.x * k), round(to.y + e.y * k));
        let size =
            (round(to.x + (e.x + e.width) * k) - x, round(to.y + (e.y + e.height) * k) - y);
        let pivot = Pivot::new(x, y, e.rotation);
        let mut entry = ElementBox {
            id: e.id.clone(),
            x,
            y,
            w: size.0,
            h: size.1,
            font_size: None,
            state: BoxState::Ok,
            fitted: None,
            ends: None,
        };
        if fixed {
            shown.hash(&mut still);
        }
        if !shown {
            if !fixed && input.panel.live {
                canvas.add_data(pivot.bounds(Area { x: 0, y: 0, w: size.0, h: size.1 }));
            }
            entry.state = BoxState::Hidden;
            out.boxes.push(entry);
            continue;
        }
        // Hier ist die Seite längst voll; der Rest kostet nur Zeit.
        if n >= MAX_ELEMENTS || work == 0 {
            entry.state = BoxState::Truncated;
            out.boxes.push(entry);
            continue;
        }
        let share = work.min(WORK_ELEMENT);
        fonts.begin(share);
        // Grundaufwand und, was Form, Bild und QR-Code an Fläche anfassen.
        let area = Area { x: 0, y: 0, w: size.0, h: size.1 };
        let seen = pivot.bounds(area.grown(shape_edge(p, k))).intersect(canvas.clip()).pixels();
        let paid = match kind(e) {
            "shape" => {
                // Eine Kontur braucht zwei Formen und deren Differenz.
                let spec = shape_spec(p, k);
                let fill = if spec.fill.is_some() { 5 } else { 0 };
                let edge = if spec.stroke.is_some() && spec.stroke_width > 0 { 10 } else { 0 };
                fonts.pay_pixels((fill + edge) * seen)
            },
            "image" => fonts.pay_pixels(32 * seen),
            "widget_qr" => fonts.pay(2000 + 35 * qr_content(p).len() as u64),
            k => {
                let all = keys(k, p).into_iter();
                let sum = all.map(|key| *weights.entry(key).or_insert_with_key(|key| weight(input, key))).sum();
                fonts.pay(sum)
            }
        };
        match kind(e) {
            _ if !(paid && fonts.pay(BASE)) => entry.state = BoxState::Truncated,
            "shape" => shape(&mut canvas, pivot, size, &shape_spec(p, k)),
            "image" => {
                let before = out.photos.len();
                entry.state = image(
                    p, pivot, size, input, &pictures, fonts, &mut canvas, &mut albums, &mut out,
                    &mut still,
                );
                let at = d.elements.iter().position(|x| std::ptr::eq(x, e)).unwrap_or(usize::MAX);
                out.photos[before..].iter_mut().for_each(|p| p.element = at);
            }
            "widget_qr" => {
                let content = qr_content(p);
                entry.state = match content.is_empty() {
                    true => BoxState::Hidden,
                    false if qr_field(&mut canvas, &content, pivot, size) => BoxState::Ok,
                    false => BoxState::Truncated,
                };
            }
            k => {
                words(p, k, pivot, size, to.k, input, fonts, &mut canvas, &mut entry, &mut out, &mut still);
            }
        }
        // Aus einer übernommenen Seite: sagt, was hier noch einzutragen ist.
        if entry.state == BoxState::Hidden {
            if let Some(words) = crate::screens::gap(&p.str_or("todo", ""), input.lang) {
                let field = pivot.bounds(Area { x: 0, y: 0, w: size.0, h: size.1 });
                crate::screens::to_fill_in(&mut canvas, fonts, words, field);
                words.hash(&mut still);
            }
        }
        if fonts.spent() {
            entry.state = BoxState::Truncated;
        }
        work -= share - fonts.left();
        out.boxes.push(entry);
    }
    out.still = Some(still.finish());
    out.work = WORK_PAGE - work;
    (canvas, out)
}

/// Inhalt eines QR-Codes: `content`, sonst der WLAN-Zugang aus `wifi`.
fn qr_content(p: &Props) -> String {
    let own = p.str_or("content", "");
    if !own.trim().is_empty() {
        return own.into_owned();
    }
    let Some(wifi) = p.get("wifi").and_then(|w| w.as_object()) else { return String::new() };
    let escaped = |name: &str| -> String {
        let special = |c| matches!(c, '\\' | ';' | ',' | ':' | '"');
        let text = wifi.str_or(name, "");
        text.chars().flat_map(|c| special(c).then_some('\\').into_iter().chain([c])).collect()
    };
    let (ssid, password) = (escaped("ssid"), escaped("password"));
    if ssid.is_empty() {
        return ssid;
    }
    let (kind, password) = match password.is_empty() {
        true => ("nopass", password),
        false => ("WPA", format!("P:{password};")),
    };
    let hidden = if wifi.bool_or("hidden", false) { "H:true;" } else { "" };
    format!("WIFI:T:{kind};S:{ssid};{password}{hidden};")
}

/// Was `onColor` ändern darf: nur das Aussehen. Inhalt, Schriftgröße und
/// Aufteilung bleiben auf beiden Displayarten gleich.
const STYLE: [&str; 8] = [
    "color", "fill", "fillColor", "stroke", "headerColor", "accentColor", "iconColors", "opacity",
];

/// Eigenschaften mit den abweichenden Stilwerten für das Farbdisplay.
fn styled(p: &Props, color: bool) -> Cow<'_, Props> {
    let Some(own) = p.get("onColor").and_then(|v| v.as_object()).filter(|_| color) else {
        return Cow::Borrowed(p);
    };
    let mut p = p.clone();
    for name in STYLE {
        if let Some(v) = own.get(name) {
            p.insert(name.into(), v.clone());
        }
    }
    // Beide Namen meinen dasselbe, der ältere gewinnt sonst.
    if own.contains_key("fillColor") && !own.contains_key("fill") {
        p.remove("fill");
    }
    Cow::Owned(p)
}

/// Farben für Überschriften, Linien, Balken und Wettersymbole.
fn tints(p: &Props, canvas: &Canvas, pure: bool, behind: Area, text: Rgb) -> Tints {
    let of = |c: Option<Rgb>| c.map(|c| canvas.line_ink(c, pure, behind));
    let own = |name: &str| of(parse_color(&p.str_or(name, "")));
    // Blau auf Schwarz wäre kaum zu sehen, Gelb trägt der Rand der Sonne.
    let dark = luma(text) < 128;
    let (mut sun, mut rain) = (Some([255, 255, 0]), dark.then_some([0, 0, 255]));
    match p.get("iconColors") {
        Some(serde_json::Value::Bool(false)) => (sun, rain) = (None, None),
        Some(serde_json::Value::Object(o)) => {
            sun = parse_color(&o.str_or("sun", "")).or(sun);
            rain = parse_color(&o.str_or("rain", "")).or(rain);
        }
        _ => {}
    }
    Tints { header: own("headerColor"), accent: own("accentColor"), sun: of(sun), rain: of(rain) }
}

/// Aufwand, die Daten einer Quelle zu sichten. Wie viel sie liefert, bestimmt
/// ihr Anbieter, und jedes Element geht sie neu durch.
fn weight(input: &RenderInput<'_>, key: &SourceKey) -> u64 {
    let Some(f) = input.sources.get(key) else { return 0 };
    match &f.data {
        SourceData::Calendar(all) => {
            all.iter().map(|e| 5 + (e.title.len() + e.location.len()) as u64 / 16).sum()
        }
        SourceData::News(all) => {
            all.iter().map(|i| 5 + (i.title.len() + i.summary.len()) as u64 / 16).sum()
        }
        _ => 0,
    }
}

/// Wie weit eine Kontur übersteht.
fn shape_edge(p: &Props, k: f64) -> i32 {
    (p.f64_or("strokeWidth", 0.0).max(0.0) * k).min(20_000.0) as i32
}

fn shape_spec(p: &Props, k: f64) -> ShapeSpec {
    let color = |names: [&str; 2]| {
        names.iter().map(|n| p.str_or(n, "").into_owned()).find(|c| !c.is_empty())
    };
    let fill = match color(["fill", "fillColor"]) {
        Some(c) if c == "transparent" => None,
        Some(c) => Some(parse_color(&c).unwrap_or(BLACK)),
        None => Some(parse_color(&p.str_or("color", "")).unwrap_or(BLACK)),
    };
    let stroke = color(["stroke", "stroke"]).filter(|c| c != "transparent");
    let width = p.f64_or("strokeWidth", 0.0).max(0.0) * k;
    let rx = p.f64_or("rx", 0.0).max(0.0) * k;
    ShapeSpec {
        fill,
        stroke: stroke.map(|c| parse_color(&c).unwrap_or(BLACK)),
        stroke_width: if width > 0.0 { (width.round() as i32).max(1) } else { 0 },
        rx: rx as f32,
        ry: (p.f64_or("ry", rx / k).max(0.0) * k) as f32,
    }
}

// Text und Widgets

#[allow(clippy::too_many_arguments)]
fn words(
    p: &Props,
    kind: &str,
    pivot: Pivot,
    size: (i32, i32),
    k: f64,
    input: &RenderInput<'_>,
    fonts: &mut Fonts<'_>,
    canvas: &mut Canvas,
    entry: &mut ElementBox,
    out: &mut Result,
    still: &mut DefaultHasher,
) {
    let filled = fill(
        kind,
        p,
        &Context::new(input),
    );
    for key in keys(kind, p) {
        if !out.used.contains(&key) {
            out.used.push(key);
        }
    }
    entry.ends = filled.ends;
    let is_text = kind == "text";
    let data = !is_text && input.panel.live;
    if is_text {
        format!("{:?}", filled.block).hash(still);
        filled.until.iter().for_each(|at| out.content(*at));
    } else {
        out.data_until.extend(&filled.until);
    }
    if filled.block.is_empty() {
        if data {
            canvas.add_data(pivot.bounds(Area { x: 0, y: 0, w: size.0, h: size.1 }));
        }
        entry.state = filled.state.unwrap_or(BoxState::Hidden);
        return;
    }

    let pad = if is_text { (0, 0) } else { ((PAD.0 * k) as i32, (PAD.1 * k) as i32) };
    let inner = (size.0 - 2 * pad.0, size.1 - 2 * pad.1);
    let wanted = p.f64_or("fontSize", default_size(kind) as f64).clamp(4.0, 1000.0) * k;
    let mut font_size = (wanted.round() as u32).max(4);
    let list = filled.block.rows.iter().any(|r| r.role == Role::Item);
    let floor = match p.get("minFontSize") {
        None if list => (wanted * LIST_SHRINK).round().max(10.0),
        _ => p.f64_or("minFontSize", 10.0).max(4.0),
    } as u32;
    let mode = match p.str_or("fit", "shrink").as_ref() {
        "grow" => Fit::Grow,
        "ellipsis" => Fit::Ellipsis,
        _ => Fit::Shrink,
    };
    let steady = filled.ticks.is_some();
    let live = steady && input.panel.live;
    // Nur reines Schwarz und Weiß lässt sich einzeln aktualisieren.
    let hard = data || canvas.hard_edges();
    let strike = p.bool_or("strikethrough", false);
    let mut setter = Setter { fonts, hard, style: style(p), least: floor, rough: false, trial: Trial::No };
    if list && !p.contains_key("minFontSize") {
        setter.least = floor.min((10.0 * k).round() as u32).max(4);
    }
    let full = p.bool_or("fontFill", false);
    let mode = if full { Fit::Shrink } else { mode };
    if full {
        font_size = (inner.1.clamp(8, 600) as u32 * 3 / 2).max(floor);
    }
    let columns = |b: &Block| match b.columns > 1 && list && !p.contains_key("minFontSize") {
        true => floor.min((COLUMN_FLOOR * k).round() as u32),
        false => floor,
    };
    let measured: Vec<_> = filled
        .forms
        .iter()
        .map(|f| arrange::measure(&mut setter, f, inner, font_size, columns(&f.block), mode))
        .collect();
    let at = arrange::choose(&measured, &p.str_or("arrange", "auto"), !full);
    let form = filled.forms.get(at);
    let block = form.map_or(&filled.block, |f| &f.block);
    let floor = columns(block);
    // Eine Uhr richtet sich immer nach ihrem längsten Inhalt, alles andere nur,
    // wenn die Schrift das Feld füllt. Sonst wechselte sie mit jedem Wert.
    let probe = form.and_then(|f| f.probe.as_ref()).filter(|_| filled.even || full);
    let near = form.map(|_| measured[at].size).or_else(|| {
        let one = arrange::Form::new("", block.clone());
        full.then(|| arrange::measure(&mut setter, &one, inner, font_size, floor, mode).size)
    });
    let stand_in = form.and_then(|f| f.stand_in.as_ref());
    let like = filled.like.as_ref().or(probe.filter(|_| stand_in.is_some()));
    if let Some(clock) = like {
        // Datum statt Uhrzeit: nie größer als die Uhr, die sonst hier steht.
        let clock = clock.neutral();
        font_size =
            setter.fit_as(&clock, Some(&clock), inner, font_size, floor, mode, near.filter(|_| form.is_some())).1;
    }
    let alone = font_size;
    for peer in &filled.peers {
        font_size = setter.fit_as(peer, None, inner, font_size, floor, mode, None).1;
    }
    let neutral = steady.then(|| block.neutral());
    let probe = stand_in.or(probe).or(neutral.as_ref());
    let near = near.filter(|_| like.is_none());
    let (placed, used_size, mut outcome) =
        setter.fit_as(block, probe, inner, font_size, floor, mode, near);
    if outcome == Outcome::Ok && font_size < alone {
        outcome = Outcome::Shrunk;
    }
    if full && outcome == Outcome::Shrunk {
        outcome = Outcome::Ok;
    }
    let small = matches!(outcome, Outcome::Shrunk | Outcome::Truncated) && !full;
    let need = small.then(|| {
        let (w, h) = setter.need(probe.unwrap_or(block), wanted.round() as u32, inner);
        (w + 2 * pad.0, h + 2 * pad.1)
    });
    let area = |w: i32, h: i32| i64::from(w.max(0)) * i64::from(h.max(0));
    entry.fitted = Some(Fitted {
        arrange: form.map_or(String::new(), |f| f.name.into()),
        options: arrange::possible(&measured, at).into_iter().map(Into::into).collect(),
        used: (area(placed.ink.w, placed.ink.h) * 100 / area(inner.0, inner.1).max(1)).min(100)
            as u8,
        need,
    });
    let mut height = inner.1;
    if outcome == Outcome::Grown {
        height = placed.ink.h;
        entry.h = height + 2 * pad.1;
        // Oben bleibt oben, sonst wächst die Box nach beiden Seiten bzw. hoch.
        match setter.style.valign {
            VAlign::Top => {}
            VAlign::Middle => entry.y -= (entry.h - size.1) / 2,
            VAlign::Bottom => entry.y -= entry.h - size.1,
        }
    }
    if live {
        // Das Feld wird Punkt für Punkt freigeräumt.
        let field = Area { x: 0, y: entry.y - pivot.y, w: size.0, h: entry.h };
        setter.fonts.pay_pixels(6 * pivot.bounds(field).intersect(canvas.clip()).pixels());
    }
    if setter.fonts.spent() {
        // Zu aufwendig: lieber leer als eine Seite, die den Rahmen aufhält.
        entry.h = size.1;
        entry.y = pivot.y;
        entry.state = BoxState::Truncated;
        return;
    }
    let dy = pad.1 + setter.offset(&placed, height) + (entry.y - pivot.y);
    entry.font_size = Some(used_size);
    entry.state = match (filled.state, outcome) {
        (Some(s), _) => s,
        (None, Outcome::Ok) => BoxState::Ok,
        (None, Outcome::Shrunk) => BoxState::Shrunk,
        (None, Outcome::Grown) => BoxState::Grown,
        (None, Outcome::Truncated) => BoxState::Truncated,
    };

    let ink = Area { x: placed.ink.x + pad.0, y: placed.ink.y + dy, ..placed.ink };
    let color = parse_color(&p.str_or("color", "#000000")).unwrap_or(BLACK);
    let behind = pivot.bounds(ink);
    let color = canvas.line_ink(color, data, behind);
    let tints = tints(p, canvas, data, behind, color);
    if data {
        let field = Area { x: 0, y: 0, w: size.0, h: size.1 };
        let grown = Area { x: 0, y: entry.y - pivot.y, w: size.0, h: entry.h };
        canvas.add_data(pivot.bounds(field.union(grown).union(ink)));
    }
    if let Some(every) = filled.ticks {
        let mut area = Area { x: 0, y: entry.y - pivot.y, w: size.0, h: entry.h };
        if area.intersect(ink) != ink {
            // Passt selbst in der kleinsten Größe nicht: etwas Luft, damit das
            // Feld nicht mit den Ziffern wandert.
            let roomy = Area { x: ink.x - 4, y: ink.y - 4, w: ink.w + 8, h: ink.h + 8 };
            area = area.union(roomy);
        }
        if live {
            out.every = Some(out.every.map_or(every, |e| e.min(every)));
            canvas.add_live(pivot.bounds(area), if color == WHITE { BLACK } else { WHITE });
        }
        let cells = placed.marks.iter().filter_map(|m| match m {
            Mark::Cell { area, unit } => Some((*area, *unit)),
            _ => None,
        });
        let mut running = false;
        for (a, unit) in cells {
            running = true;
            canvas.add_cell(pivot.bounds(Area { x: a.x + pad.0, y: a.y + dy, ..a }), unit);
        }
        // Mit Sekunden setzt der Aufrufer die Ziffern selbst weiter.
        if let Some(at) = next_tick(input.at, every).filter(|_| !running) {
            out.until.push(Validity { at, weight: Weight::Tick });
        }
    }
    Pen { canvas, fonts, pivot, color, hard, strike, tints }.draw(&placed, pad.0, dy);
}

/// `at` oder die nächste volle Taktminute danach.
fn on_step(at: Timestamp, now: &Zoned, every: i64) -> Option<Timestamp> {
    let before = at.checked_sub(SignedDuration::from_secs(1)).ok()?;
    next_tick(&before.to_zoned(now.time_zone().clone()), every)
}

/// Nächste volle Taktminute.
fn next_tick(now: &Zoned, every: i64) -> Option<Timestamp> {
    let step = every * 60;
    let passed = i64::from(now.minute()) * 60 + i64::from(now.second());
    let left = (step - passed % step).min(3600 - passed);
    Timestamp::from_second(now.timestamp().as_second() + left).ok()
}

fn style(p: &Props) -> Style {
    let bold = p.bool_or("bold", false)
        || matches!(p.str_or("fontWeight", "").as_ref(), "bold" | "600" | "700" | "800" | "900");
    Style {
        family: p.str_or("fontFamily", "").into_owned(),
        bold,
        italic: p.bool_or("italic", false) || p.str_or("fontStyle", "") == "italic",
        align: match p.str_or("textAlign", "left").as_ref() {
            "center" => Align::Center,
            "right" => Align::Right,
            _ => Align::Left,
        },
        valign: match p.str_or("verticalAlign", "top").as_ref() {
            "middle" => VAlign::Middle,
            "bottom" => VAlign::Bottom,
            _ => VAlign::Top,
        },
    }
}

// Bilder

#[allow(clippy::too_many_arguments)]
fn image(
    p: &Props,
    pivot: Pivot,
    size: (i32, i32),
    input: &RenderInput<'_>,
    pictures: &Pictures<'_>,
    fonts: &mut Fonts<'_>,
    canvas: &mut Canvas,
    albums: &mut Vec<String>,
    out: &mut Result,
    still: &mut DefaultHasher,
) -> BoxState {
    let mut names = Vec::new();
    let mut line = String::new();
    if p.get("source").is_none() {
        line = p.str_or(SHOWN_LINE, "").into_owned();
    }
    if let Some(src) = p.get("source").and_then(|s| s.as_object()) {
        let id = src.str_or("album", "").into_owned();
        // Mehrere Bilder aus einem Album auf einer Seite zeigen verschiedene.
        let shift = albums.iter().filter(|a| **a == id).count() as i64;
        let every = src.i64_or("everyMinutes", 180).max(1);
        let mut photos = pictures.media.album(&id);
        albums.push(id.clone());
        let past = Memories::of(&id);
        if let Some(m) = past {
            photos.sort_by(|a, b| a.name.cmp(&b.name));
            // Ohne gestellte Uhr ist jeder Jahrestag geraten.
            let fit = if input.clock_ok { memories(&photos, input.at) } else { Vec::new() };
            if fit.is_empty() {
                photos = pictures.media.album(m.spare);
                if photos.is_empty() {
                    photos = pictures.media.album(ALBUM_ALL);
                }
            } else {
                let keys: Vec<_> = fit.iter().map(|(i, _)| &photos[*i]).collect();
                let (i, text) = &fit[mixed_fresh(&keys, &id, every, shift, input.at)];
                names.push(photos[*i].name.clone());
                if m.line {
                    text.get(input.lang).clone_into(&mut line);
                }
            }
            // Morgen passen andere Fotos.
            out.until.extend(midnight(input.at).filter(|_| input.clock_ok).map(|at| Validity { at, weight: Weight::Content }));
        }
        if names.is_empty() {
            let id = past.map_or(&*id, |m| m.spare);
            names.extend(pick(photos, id, &src.str_or("order", "shuffle"), every, shift, input.at));
        }
        if !names.is_empty() && input.clock_ok {
            out.until.extend(
                next_round(input.at, every)
                    .map(|at| Validity { at, weight: Weight::Content }),
            );
        }
    }
    names.extend(
        ["image", "src"]
            .iter()
            .map(|n| p.str_or(n, "").into_owned())
            .find(|n| !n.is_empty()),
    );
    if names.is_empty() {
        return BoxState::Hidden;
    }
    line.hash(still);
    for (i, name) in names.into_iter().enumerate() {
        let extra = pictures.media.photo(&name);
        (&name, format!("{extra:?}"), pictures.media.stamp(&name)).hash(still);
        if pictures.draw(canvas, &name, pivot, size, &spec(p, &extra)) {
            if i == 0 && !line.is_empty() {
                let field = pivot.bounds(Area { x: 0, y: 0, w: size.0, h: size.1 });
                label(canvas, fonts, &line, field);
            }
            let line = if i == 0 { line } else { String::new() };
            out.photos.push(eink_core::DrawnPhoto { element: 0, name, line });
            return BoxState::Ok;
        }
    }
    BoxState::MissingImage
}

pub fn spec(p: &Props, extra: &PhotoExtra) -> Spec {
    let crop = ["cropX", "cropY", "cropW", "cropH"].map(|n| p.f64_or(n, f64::NAN));
    let crop = (!crop.iter().all(|v| v.is_nan())).then(|| {
        [crop[0], crop[1]].map(|v| if v.is_nan() { 0.0 } else { v }).into_iter().chain(
            [crop[2], crop[3]].map(|v| if v.is_nan() { f64::MAX } else { v }),
        )
    });
    let crop = crop.map(|mut c| std::array::from_fn(|_| c.next().unwrap_or(0.0)));
    let focus = extra.focus.map_or((0.5, 0.5), |f| (f64::from(f.x), f64::from(f.y)));
    let adjust = p
        .get("adjust")
        .and_then(|a| serde_json::from_value(a.clone()).ok())
        .or(extra.adjust)
        .unwrap_or_default();
    Spec {
        scale: match p.str_or("resizeMode", "").as_ref() {
            "free" => Scale::Stretch,
            "contain" => Scale::Contain,
            "" | "cover" if extra.fit == PhotoFit::Contain => Scale::Contain,
            // Der Bestand hält das Seitenverhältnis der Box; weicht sie doch
            // ab, wird beschnitten statt verzerrt.
            _ => Scale::Cover,
        },
        rotate: extra.rotate,
        crop,
        focus: (focus.0.clamp(0.0, 1.0), focus.1.clamp(0.0, 1.0)),
        adjust,
        sort: match p.str_or("imageKind", "auto").as_ref() {
            "photo" => Sort::Photo,
            "graphic" => Sort::Graphic,
            _ => Sort::Auto,
        },
        opacity: (p.f64_or("opacity", 1.0).clamp(0.0, 1.0) * 255.0).round() as u32,
    }
}

/// Minuten der Wanduhr seit 1970, wie in der Planung (Vertrag 4.2).
fn wall_minutes(now: &Zoned) -> i64 {
    (now.timestamp().as_second() + i64::from(now.offset().seconds())).div_euclid(60)
}

fn next_round(now: &Zoned, every: i64) -> Option<Timestamp> {
    let left = every - wall_minutes(now).rem_euclid(every);
    let whole = now.timestamp().as_second().div_euclid(60) * 60;
    Timestamp::from_second(whole + left * 60).ok()
}

/// Foto der laufenden Runde. Zustandslos: nach einem Stromausfall dasselbe.
fn pick(
    mut photos: Vec<PhotoKey>,
    id: &str,
    order: &str,
    every: i64,
    shift: i64,
    now: &Zoned,
) -> Option<String> {
    let n = photos.len() as i64;
    if n == 0 {
        return None;
    }
    let round = wall_minutes(now) / every + shift;
    let at = round.rem_euclid(n) as usize;
    match order {
        "date" => photos.sort_by_key(|k| (k.taken_at.unwrap_or(k.uploaded_at), k.name.clone())),
        "name" | "listed" => photos.sort_by(|a, b| a.name.cmp(&b.name)),
        _ => {
            photos.sort_by(|a, b| a.name.cmp(&b.name));
            let i = mixed_fresh(&photos.iter().collect::<Vec<_>>(), id, every, shift, now);
            return photos.get(i).map(|k| k.name.clone());
        }
    }
    photos.get(at).map(|k| k.name.clone())
}

/// Stelle in der gemischten Reihenfolge, neue Fotos vorab.
fn mixed_fresh(photos: &[&PhotoKey], id: &str, every: i64, shift: i64, now: &Zoned) -> usize {
    let added: Vec<_> = photos
        .iter()
        .map(|k| {
            let round = wall_minutes(&k.uploaded_at.to_zoned(now.time_zone().clone())).div_euclid(every);
            (round, k.uploaded_at.as_millisecond())
        })
        .collect();
    fresh_first(&added, wall_minutes(now).div_euclid(every), shift, |n, round| mixed(id, n, round))
}

/// Stelle in der gemischten Reihenfolge, nie zweimal dieselbe hintereinander.
fn mixed(id: &str, n: usize, round: i64) -> usize {
    let (cycle, at) = (round.div_euclid(n as i64), round.rem_euclid(n as i64) as usize);
    let mut order = shuffled(n, id, cycle);
    if n > 1 && order.first() == shuffled(n, id, cycle - 1).last() {
        order.swap(0, 1);
    }
    order[at]
}

fn shuffled(n: usize, id: &str, cycle: i64) -> Vec<usize> {
    let mut seed = 0xcbf2_9ce4_8422_2325u64;
    for b in id.bytes().chain(cycle.to_le_bytes()) {
        seed = (seed ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut next = || {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let mut order: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        order.swap(i, (next() % (i as u64 + 1)) as usize);
    }
    order
}

/// Tageswechsel, für Seiten ohne Elemente.
pub fn day_change(now: &Zoned) -> Option<Timestamp> {
    midnight(now)
}
