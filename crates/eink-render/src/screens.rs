//! Feste Seiten: einzelnes Foto, großes Datum, Einrichtung und Hinweise.

use eink_core::{say, BoxState, Lang, RenderInput, Say, Screen, SourceData, SourceKey};

use crate::canvas::{Area, Canvas, Rgb, BLACK, WHITE};
use crate::font::Fonts;
use crate::holidays;
use crate::icon::Icon;
use crate::layout::{bold, icon, text, Align, Block, Fit, Kind, Row, Setter, Style, Trial, VAlign};
use crate::page::{day_change, spec, Result};
use crate::paint::{qr, Pen, Pivot, Tints};
use crate::photo::Pictures;
use crate::words;

/// Fläche mit Maßen wie auf 800x480, umgerechnet auf das Panel.
struct Sheet<'c, 'f, 'm> {
    canvas: &'c mut Canvas,
    fonts: &'f mut Fonts<'m>,
    k: f32,
    dx: i32,
    dy: i32,
}

impl Sheet<'_, '_, '_> {
    fn area(&self, a: (i32, i32, i32, i32)) -> Area {
        let s = |v: i32| (v as f32 * self.k).round() as i32;
        Area { x: self.dx + s(a.0), y: self.dy + s(a.1), w: s(a.2), h: s(a.3) }
    }

    /// Setzt Zeilen in eine Box, verkleinert bei Bedarf bis 14 Pixel.
    fn put(
        &mut self,
        rows: Vec<Row>,
        at: (i32, i32, i32, i32),
        size: i32,
        align: Align,
        valign: VAlign,
        color: Rgb,
    ) {
        let a = self.area(at);
        let size = ((size as f32 * self.k).round() as u32).max(8);
        let hard = self.canvas.hard_edges();
        let style =
            Style { family: String::new(), bold: false, italic: false, align, valign };
        let mut setter = Setter { fonts: self.fonts, hard, style, least: u32::MAX, rough: false, trial: Trial::No };
        let block = Block::rows(rows);
        let floor = 14.min(size);
        let (placed, ..) = setter.fit(&block, (a.w, a.h), size, floor, Fit::Shrink, false);
        let dy = setter.offset(&placed, a.h);
        let pivot = Pivot::new(a.x, a.y, 0.0);
        Pen { canvas: self.canvas, fonts: self.fonts, pivot, color, hard, strike: false, tints: Tints::default() }
            .draw(&placed, 0, dy);
    }

    fn qr(&mut self, content: &str, at: (i32, i32, i32)) {
        let a = self.area((at.0, at.1, at.2, at.2));
        if qr(self.canvas, content, a.x, a.y, a.w).is_none() {
            log::warn!("QR-Code zu lang");
        }
    }
}

fn sheet<'c, 'f, 'm>(canvas: &'c mut Canvas, fonts: &'f mut Fonts<'m>) -> Sheet<'c, 'f, 'm> {
    let (w, h) = canvas.size();
    let k = (w as f32 / 800.0).min(h as f32 / 480.0);
    let (dx, dy) = ((w as f32 - 800.0 * k) / 2.0, (h as f32 - 480.0 * k) / 2.0);
    Sheet { canvas, fonts, k, dx: dx as i32, dy: dy as i32 }
}

pub fn photo(name: &str, input: &RenderInput<'_>, fonts: &mut Fonts<'_>) -> (Canvas, Result) {
    let mut canvas = Canvas::new(input.panel, WHITE);
    let mut out = Result::default();
    let (w, h) = canvas.size();
    let extra = input.media.photo(name);
    let pictures = Pictures::new(input.media, input.panel);
    let none = serde_json::Map::new();
    let found =
        pictures.draw(&mut canvas, name, Pivot::new(0, 0, 0.0), (w, h), &spec(&none, &extra));
    out.boxes.push(eink_core::ElementBox {
        id: name.into(),
        x: 0,
        y: 0,
        w,
        h,
        font_size: None,
        state: if found { BoxState::Ok } else { BoxState::MissingImage },
        fitted: None,
        ends: None,
    });
    if !found {
        let mut s = sheet(&mut canvas, fonts);
        let rows = vec![
            Row::line(vec![bold(input.lang.pick("Foto nicht gefunden", "Photo not found"))]),
            Row::line(vec![text(name).scaled(0.6)]).gap(0.3).max_lines(1),
        ];
        s.put(rows, (60, 60, 680, 360), 44, Align::Center, VAlign::Middle, BLACK);
        return (canvas, out);
    }
    let caption = extra.caption.trim();
    if !caption.is_empty() {
        let all = Area { x: 0, y: 0, w: canvas.size().0, h: canvas.size().1 };
        label(&mut canvas, fonts, caption, all);
    }
    (canvas, out)
}

/// Bildunterschrift als weißes Schild unten links in `field`. In kleinen Bildern
/// bleibt sie lesbar und rückt dafür näher an den Rand.
pub fn label(canvas: &mut Canvas, fonts: &mut Fonts<'_>, caption: &str, field: Area) {
    let scale = |w: i32, h: i32| (w as f32 / 800.0).min(h as f32 / 480.0);
    let (w, h) = (field.w, field.h);
    let k = scale(w, h).max(scale(canvas.size().0, canvas.size().1) * 0.7);
    let edge = ((24.0 * scale(w, h)).round() as i32).max(4);
    let s = |v: f32| (v * k).round() as i32;
    let hard = canvas.hard_edges();
    let style = Style {
        family: String::new(),
        bold: true,
        italic: false,
        align: Align::Left,
        valign: VAlign::Middle,
    };
    let block = Block::rows(vec![Row::line(vec![text(caption)]).max_lines(2)]);
    let mut setter = Setter { fonts, hard, style, least: u32::MAX, rough: false, trial: Trial::No };
    let room = (w - 2 * (edge + s(16.0)), h / 4);
    let size = s(24.0).max(12) as u32;
    let (placed, ..) = setter.fit(&block, room, size, size * 2 / 3, Fit::Shrink, false);
    let (px, py) = (s(16.0), s(12.0));
    let area = Area {
        x: field.x + edge,
        y: field.y + h - edge - placed.ink.h - 2 * py,
        w: placed.ink.w + 2 * px,
        h: placed.ink.h + 2 * py,
    };
    canvas.fill_pure(area, WHITE);
    let pivot = Pivot::new(area.x, area.y, 0.0);
    Pen { canvas, fonts, pivot, color: BLACK, hard, strike: false, tints: Tints::default() }.draw(
        &placed,
        px - placed.ink.x,
        py - placed.ink.y,
    );
}

/// Was in einem Feld einer übernommenen Seite noch fehlt.
pub fn gap(what: &str, l: eink_core::Lang) -> Option<&'static str> {
    Some(match what {
        "calendar" => l.pick("Hier deinen Kalender eintragen", "Add your calendar here"),
        "devices" | "hass" => l.pick("Hier dein Gerät auswählen", "Choose your device here"),
        "place" => l.pick("Hier fehlt noch dein Ort", "Your place is still missing here"),
        "feed" | "url" => l.pick("Hier eine Internetadresse eintragen", "Add a web address here"),
        "date" => l.pick("Hier dein Datum eintragen", "Add your date here"),
        "wifi" => l.pick("Hier dein WLAN eintragen", "Add your Wi-Fi here"),
        "photo" => l.pick("Hier ein eigenes Foto wählen", "Choose your own photo here"),
        _ => return None,
    })
}

/// Rahmen mit einem kurzen Satz in der Mitte.
pub fn to_fill_in(canvas: &mut Canvas, fonts: &mut Fonts<'_>, words: &str, field: Area) {
    let (w, h) = (field.w, field.h);
    if w < 40 || h < 20 {
        return;
    }
    canvas.fill_pure(field, BLACK);
    canvas.fill_pure(Area { x: field.x + 2, y: field.y + 2, w: w - 4, h: h - 4 }, WHITE);
    let hard = canvas.hard_edges();
    let style = Style { family: String::new(), bold: false, italic: false, align: Align::Center, valign: VAlign::Middle };
    let block = Block::rows(vec![Row::line(vec![text(words)]).max_lines(4)]);
    let mut setter = Setter { fonts, hard, style, least: u32::MAX, rough: false, trial: Trial::No };
    let room = (w - 16, h - 8);
    let size = (canvas.size().1 as f32 / 20.0).round().max(14.0) as u32;
    let (placed, ..) = setter.fit(&block, room, size, 10, Fit::Shrink, false);
    let (ox, oy) = ((w - placed.ink.w) / 2, (h - placed.ink.h) / 2);
    let pivot = Pivot::new(field.x, field.y, 0.0);
    Pen { canvas, fonts, pivot, color: BLACK, hard, strike: false, tints: Tints::default() }.draw(&placed, ox - placed.ink.x, oy - placed.ink.y);
}

/// Großes Datum. Ohne gültige Uhr nur, wie der Rahmen zu erreichen ist.
pub fn builtin(input: &RenderInput<'_>, fonts: &mut Fonts<'_>) -> (Canvas, Result) {
    let mut canvas = Canvas::new(input.panel, WHITE);
    let mut out = Result::default();
    let mut s = sheet(&mut canvas, fonts);
    let (l, mid) = (input.lang, (Align::Center, VAlign::Middle));
    if !input.clock_ok {
        out.used.push(SourceKey::System);
        let host = match input.sources.get(&SourceKey::System).map(|f| f.data.clone()) {
            Some(SourceData::System(i)) if !i.hostname.is_empty() => Some(i.hostname),
            _ => None,
        };
        let mut rows = vec![Row::line(vec![bold(l.pick("Einen Moment bitte", "One moment please"))])];
        rows.push(Row::line(vec![text(l.pick("Der Rahmen wartet auf die Uhrzeit.", "The frame is waiting for the time.")).scaled(0.5)]).gap(0.2));
        if let Some(h) = host {
            let at = format!("http://{}.local", h.trim_end_matches(".local"));
            rows.push(Row::line(vec![bold(at).scaled(0.5)]).gap(0.5));
        }
        s.put(rows, (40, 60, 720, 360), 60, mid.0, mid.1, BLACK);
        return (canvas, out);
    }
    let day = input.at.date();
    let line = |t: &str| vec![Row::line(vec![text(t)])];
    s.put(line(words::weekday(l, day)), (40, 34, 720, 70), 56, mid.0, mid.1, BLACK);
    let number = vec![Row::line(vec![bold(day.day().to_string())])];
    s.put(number, (40, 112, 720, 230), 290, mid.0, mid.1, BLACK);
    let below = format!("{} {}", words::month(l, day), day.year());
    s.put(line(&below), (40, 358, 720, 60), 48, mid.0, mid.1, BLACK);
    if let Some((d, name)) = holidays::upcoming(l, day, "DE", 1).first() {
        if *d == day {
            let name = vec![Row::line(vec![bold(*name)])];
            s.put(name, (40, 424, 720, 36), 26, mid.0, mid.1, BLACK);
        }
    }
    if let Some(at) = day_change(input.at) {
        out.content(at);
    }
    (canvas, out)
}

pub fn screen(which: &Screen, input: &RenderInput<'_>, fonts: &mut Fonts<'_>) -> Canvas {
    let mut canvas = Canvas::new(input.panel, WHITE);
    let mut s = sheet(&mut canvas, fonts);
    let l = input.lang;
    match which {
        Screen::Hotspot { ssid, password, url, problem, own, code, both } => {
            let words = match (code, own) {
                (Some(c), _) => Words::Code(c),
                (None, true) => Words::Own,
                (None, false) => Words::Setup,
            };
            hotspot(&mut s, l, *both, ssid, password, url, problem.as_ref(), words);
        }
        Screen::Connected { url_ip, url_name, start } => connected(&mut s, l, url_ip, url_name, start.as_deref()),
        Screen::Notice { title, lines, qr } => notice(&mut s, l, title, lines, qr.as_deref()),
    }
    canvas
}

/// Wofür der Hotspot gerade da ist.
enum Words<'a> {
    Setup,
    /// Dauerbetrieb ohne Internet.
    Own,
    /// Dreimal eingesteckt: mit dem Code gibt es ein neues Rahmen-Passwort.
    Code(&'a str),
}

#[allow(clippy::too_many_arguments)]
fn hotspot(
    s: &mut Sheet<'_, '_, '_>,
    l: Lang,
    both: bool,
    ssid: &str,
    password: &str,
    url: &str,
    problem: Option<&Say>,
    words: Words<'_>,
) {
    // Before the choice German comes first, English smaller or behind a slash.
    let one = |t: &Say| if both && !t.same() { format!("{} / {}", t.de, t.en) } else { t.get(l).to_string() };
    let (left, mid) = (Align::Left, VAlign::Middle);
    let mut top = 0;
    if let Some(p) = problem {
        let band = s.area((0, 0, 800, 72));
        let band = Area { x: 0, w: s.canvas.size().0, ..band };
        s.canvas.fill_pure(band, BLACK);
        let row = Row::line(vec![icon(Icon::Warning, 1.3), text("\u{a0} "), bold(if both { &p.de } else { p.get(l) })]);
        if both && !p.same() {
            let rows = vec![row.max_lines(1), Row::line(vec![text(p.en.as_str())]).max_lines(1)];
            s.put(rows, (32, 4, 736, 64), 24, left, mid, WHITE);
        } else {
            s.put(vec![row.max_lines(2)], (32, 6, 736, 60), 26, left, mid, WHITE);
        }
        top = 52;
    }
    let code = match words {
        Words::Setup => Some(None),
        Words::Code(c) => Some(Some(c)),
        Words::Own => None,
    };
    if let Some(code) = code {
        return setup(s, l, both, ssid, password, url, top, code);
    }
    let title = say!(de: "Rahmen ohne Internet nutzen", en: "Use the frame without internet");
    let second = say!(de: "Seite öffnen", en: "Open the page");
    let hint = say!(de: "Oder im Browser eingeben:", en: "Or type this in your browser:");
    let title = if both {
        vec![Row::line(vec![bold(title.de)]), Row::line(vec![text(title.en).scaled(0.73)])]
    } else {
        vec![Row::line(vec![bold(title.get(l))])]
    };
    if both {
        s.put(title, if top > 0 { (32, 77, 736, 62) } else { (32, 14, 736, 68) }, 30, left, mid, BLACK);
    } else {
        s.put(title, (32, top + 24, 736, 48), 36, left, mid, BLACK);
    }
    let connect = say!(de: "Handy verbinden", en: "Connect your phone");
    let join = wifi_code(ssid, password);
    let long = password.chars().count() > 24 || ssid.chars().count() > 22;
    let side = if long || problem.is_some() { 176 } else { 206 };
    let steps = [
        (32, "1", connect, join.as_str()),
        (424, "2", second, url),
    ];
    for (x, number, head, code) in steps {
        let badge = s.area((x, top + 90, 40, 40));
        s.canvas.fill_pure(badge, BLACK);
        let row = vec![Row::line(vec![bold(number)])];
        s.put(row, (x, top + 90, 40, 40), 28, Align::Center, mid, WHITE);
        let row = if both {
            vec![Row::line(vec![bold(head.de)]), Row::line(vec![text(head.en).scaled(0.85)])]
        } else {
            vec![Row::line(vec![bold(head.get(l))])]
        };
        s.put(row, (x + 54, top + 90, 290, if both { 52 } else { 40 }), if both { 22 } else { 27 }, left, mid, BLACK);
        s.qr(code, (x, top + 158, side));
    }
    let under = top + 158 + side + 20;
    let place = |x: i32, w: i32| (x, under, w, 472 - under);
    let (few, many) = if long { (1, 3) } else { (1, 1) };
    let mut rows = vec![Row::line(vec![text(format!("{}: ", one(&say!(de: "WLAN", en: "Wi-Fi")))), bold(ssid)]).max_lines(if long { 2 } else { 1 })];
    if !password.is_empty() {
        rows.push(Row::line(vec![text(format!("{}: ", one(&say!(de: "Passwort", en: "Password")))), bold(password)]).max_lines(many));
    }
    s.put(rows, place(32, 360), 24, left, VAlign::Top, BLACK);
    let mut rows = vec![Row::line(vec![bold(url)]).max_lines(2)];
    if both {
        rows.insert(0, Row::line(vec![text(hint.en)]).max_lines(1));
        rows.insert(0, Row::line(vec![text(hint.de)]).max_lines(1));
    } else {
        rows.insert(0, Row::line(vec![text(hint.get(l))]).max_lines(few));
    }
    s.put(rows, place(424, 352), 22, left, VAlign::Top, BLACK);
}

/// Einrichtung: ein einziger QR-Code, daneben drei kurze Schritte. Zwei Codes
/// nebeneinander liest die Kamera durcheinander; die Seite öffnet sich nach dem
/// Verbinden von selbst, sonst steht die Adresse da. Mit `code` (dreimal
/// eingesteckt) öffnet sich die Seite für ein neues Rahmen-Passwort.
#[allow(clippy::too_many_arguments)]
fn setup(s: &mut Sheet<'_, '_, '_>, l: Lang, both: bool, ssid: &str, password: &str, url: &str, top: i32, code: Option<&str>) {
    let (left, mid) = (Align::Left, VAlign::Middle);
    let title = match code {
        None => say!(de: "Rahmen mit dem WLAN verbinden", en: "Connect the frame to Wi-Fi"),
        Some(_) => say!(de: "Passwort vergessen?", en: "Forgot your password?"),
    };
    if both {
        let rows = vec![Row::line(vec![bold(title.de)]), Row::line(vec![text(title.en).scaled(0.8)])];
        s.put(rows, (32, if top > 0 { 76 } else { 14 }, 736, 76), 34, left, mid, BLACK);
    } else {
        s.put(vec![Row::line(vec![bold(title.get(l))])], (32, top + 24, 736, 56), 40, left, mid, BLACK);
    }
    let y = if top > 0 { 162 } else { 102 };
    let side = match (top > 0, password.len() > 40) {
        (true, true) => 200, // darunter braucht das Passwort drei Zeilen
        (false, false) => 270,
        _ => 230,
    };
    s.qr(&wifi_code(ssid, password), (40, y, side));
    let rows = vec![
        Row::line(vec![text(l.pick("WLAN: ", "Wi-Fi: ")), bold(ssid)]).max_lines(3),
        Row::line(vec![text(if both { "Passwort / Password: " } else { l.pick("Passwort: ", "Password: ") }), bold(password)]).max_lines(5),
    ];
    let under = y + side + 22;
    s.put(rows, (32, under, 330, 472 - under), 22, left, VAlign::Top, BLACK);

    let steps = [
        say!(de: "Code mit der Handykamera scannen", en: "Scan the code with your phone camera"),
        say!(de: "Auf dem Handy „Verbinden“ antippen", en: "Tap “Connect” on your phone"),
        match code {
            None => say!(de: "Die Seite öffnet sich von selbst", en: "The page opens by itself"),
            Some(_) => say!(de: "Auf dem Handy diese Zahl eingeben:", en: "Enter this number on your phone:"),
        },
    ];
    let (x, each) = (384, match (top > 0, code) {
        (true, Some(_)) => 58,
        (true, None) | (false, Some(_)) => 72,
        (false, None) => 88,
    });
    for (i, step) in (0i32..).zip(steps) {
        let at = y + i * each;
        let badge = s.area((x, at + 6, 44, 44));
        s.canvas.fill_pure(badge, BLACK);
        s.put(vec![Row::line(vec![bold((i + 1).to_string())])], (x, at + 6, 44, 44), 30, Align::Center, mid, WHITE);
        let rows = if both {
            vec![Row::line(vec![bold(step.de)]).max_lines(1), Row::line(vec![text(step.en)]).max_lines(1)]
        } else {
            vec![Row::line(vec![bold(step.get(l))]).max_lines(2)]
        };
        s.put(rows, (x + 58, at - 6, 344, each.min(68)), if both || each < 60 { 22 } else { 27 }, left, mid, BLACK);
    }
    let none = say!(de: "Keine Seite? Im Browser eingeben:", en: "No page? Type in your browser:");
    let mut rows = vec![];
    if both {
        rows.push(Row::line(vec![text(none.de)]).max_lines(1));
        rows.push(Row::line(vec![text(none.en)]).max_lines(1));
    } else {
        rows.push(Row::line(vec![text(none.get(l))]).max_lines(1));
    }
    rows.push(Row::line(vec![bold(url.trim_start_matches("http://")).scaled(1.2)]).max_lines(1));
    let mut from = y + 3 * each + 6;
    if let Some(code) = code {
        let tall = if top > 0 { 66 } else { 84 };
        s.put(vec![Row::line(vec![bold(code.replace(' ', "\u{a0}"))])], (x + 58, from - 14, 326, tall), 76, left, mid, BLACK);
        from += tall - 6;
    }
    let rule = s.area((x, from - 4, 384, 2));
    s.canvas.fill_pure(rule, BLACK);
    s.put(rows, (x, from + 2, 384, 470 - from), 23, left, mid, BLACK);
}

/// Inhalt, den Handykameras als WLAN erkennen.
pub fn wifi_code(ssid: &str, password: &str) -> String {
    let safe = |v: &str| {
        let mut out = String::new();
        for c in v.chars() {
            if matches!(c, '\\' | ';' | ',' | ':' | '"') {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    if password.is_empty() {
        format!("WIFI:T:nopass;S:{};;", safe(ssid))
    } else {
        format!("WIFI:T:WPA;S:{};P:{};;", safe(ssid), safe(password))
    }
}

fn connected(s: &mut Sheet<'_, '_, '_>, l: Lang, url_ip: &str, url_name: &str, start: Option<&str>) {
    // Mit dem Geheimnis meldet der Code das Handy gleich an. Es steht nur darin.
    let code = start.map_or_else(|| url_ip.to_string(), |c| format!("{url_ip}/login#start={c}"));
    let rows = vec![
        Row::line(vec![icon(Icon::Check, 1.0), text("\u{a0}"), bold(l.pick("Verbunden", "Connected"))]),
        Row::line(vec![bold(l.pick("Handy wieder im eigenen WLAN? Dann Code scannen.", "Phone back on your own Wi-Fi? Then scan the code.")).scaled(0.6)])
            .gap(0.35),
        Row::line(vec![text(l.pick("Oder im Browser:", "Or in your browser:")).scaled(0.4)]).gap(0.7),
        Row::line(vec![text(url_name).scaled(0.4)]).gap(0.1),
        Row::line(vec![text(url_ip).scaled(0.4)]).gap(0.1),
    ];
    s.put(rows, (32, 40, 400, 400), 58, Align::Left, VAlign::Middle, BLACK);
    // Die Adresse mit IP geht auch auf Geräten, die .local nicht auflösen.
    s.qr(&code, (460, 90, 300));
}

fn notice(s: &mut Sheet<'_, '_, '_>, l: Lang, title: &Say, lines: &[Say], code: Option<&str>) {
    let title = title.get(l);
    let width = if code.is_some() { 410 } else { 720 };
    let align = if code.is_some() { Align::Left } else { Align::Center };
    // Kurze Titel wie ein Kopplungscode füllen die Breite, lange bleiben Titel.
    let short = title.chars().count() <= 12;
    let head = if lines.is_empty() { 400 } else if short { 210 } else { 150 };
    let size = if short { 170 } else { 54 };
    // Ein Code in Gruppen bleibt in einer Zeile.
    let title = if short { title.replace(' ', "\u{a0}") } else { title.to_string() };
    let valign = if lines.is_empty() { VAlign::Middle } else { VAlign::Bottom };
    s.put(vec![Row::line(vec![bold(title)])], (40, 40, width, head), size, align, valign, BLACK);
    if !lines.is_empty() {
        let mut rows = vec![];
        if code.is_none() {
            rows.push(Row::of(Kind::Rule));
        }
        rows.extend(lines.iter().map(|t| Row::line(vec![text(t.get(l))]).gap(0.3)));
        let y = 40 + head + 22;
        s.put(rows, (40, y, width, 450 - y), 30, align, VAlign::Top, BLACK);
    }
    if let Some(code) = code {
        s.qr(code, (500, 110, 260));
    }
}
