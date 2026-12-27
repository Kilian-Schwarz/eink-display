//! Bringt Formen, Schrift und Symbole an ihre Stelle, auch gedreht.

use std::collections::HashMap;
use std::rc::Rc;

use qrcodegen::{QrCode, QrCodeEcc};
use tiny_skia::{Path, PathBuilder, Rect, Transform};

use crate::canvas::{luma, Area, Canvas, Rgb, BLACK, THIN, WHITE};
use crate::font::Fonts;
use crate::icon::{self, Drawn, Icon};
use crate::layout::{Mark, Placed};
use crate::raster::{fill, fill_seen, Bitmap};

/// Drehpunkt eines Elements, links oben, und Winkel im Uhrzeigersinn.
#[derive(Clone, Copy, Debug)]
pub struct Pivot {
    pub x: i32,
    pub y: i32,
    turn: Turn,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Turn {
    Quarter(u8),
    /// Sinus und Kosinus.
    Free(f32, f32),
}

impl Pivot {
    pub fn new(x: i32, y: i32, degrees: f64) -> Self {
        let d = degrees.rem_euclid(360.0);
        let quarter = (d / 90.0).round();
        let turn = if (d - quarter * 90.0).abs() < 0.05 {
            Turn::Quarter(quarter as u8 % 4)
        } else {
            let (s, c) = d.to_radians().sin_cos();
            Turn::Free(s as f32, c as f32)
        };
        Pivot { x, y, turn }
    }

    pub fn is_upright(&self) -> bool {
        self.turn == Turn::Quarter(0)
    }

    fn is_free(&self) -> bool {
        matches!(self.turn, Turn::Free(..))
    }

    fn sin_cos(&self) -> (f32, f32) {
        match self.turn {
            Turn::Quarter(0) => (0.0, 1.0),
            Turn::Quarter(1) => (1.0, 0.0),
            Turn::Quarter(2) => (0.0, -1.0),
            Turn::Quarter(_) => (-1.0, 0.0),
            Turn::Free(s, c) => (s, c),
        }
    }

    fn transform(&self) -> Transform {
        let (s, c) = self.sin_cos();
        Transform::from_row(c, s, -s, c, self.x as f32, self.y as f32)
    }

    /// Punkt der Fläche in Koordinaten des Elements.
    pub fn back(&self, x: f32, y: f32) -> (f32, f32) {
        let (s, c) = self.sin_cos();
        let (dx, dy) = (x - self.x as f32, y - self.y as f32);
        (dx * c + dy * s, dy * c - dx * s)
    }

    /// Umschließendes Rechteck auf der Fläche.
    pub fn bounds(&self, a: Area) -> Area {
        let (s, c) = self.sin_cos();
        let corner = |x: i32, y: i32| {
            let (x, y) = (x as f32, y as f32);
            (x * c - y * s, x * s + y * c)
        };
        let p = [
            corner(a.x, a.y),
            corner(a.x + a.w, a.y),
            corner(a.x, a.y + a.h),
            corner(a.x + a.w, a.y + a.h),
        ];
        let low = |f: fn(&(f32, f32)) -> f32| p.iter().map(f).fold(f32::MAX, f32::min).floor();
        let high = |f: fn(&(f32, f32)) -> f32| p.iter().map(f).fold(f32::MIN, f32::max).ceil();
        let (x0, y0) = (low(|p| p.0) as i32, low(|p| p.1) as i32);
        let (x1, y1) = (high(|p| p.0) as i32, high(|p| p.1) as i32);
        Area { x: self.x + x0, y: self.y + y0, w: x1 - x0, h: y1 - y0 }
    }

    /// Wovon in Elementkoordinaten etwas im Bild liegen kann, mit Luft für den
    /// Saum um Schrift.
    pub fn window(&self, clip: Area) -> Area {
        let clip = clip.grown(8);
        let corners = [(0, 0), (clip.w, 0), (0, clip.h), (clip.w, clip.h)]
            .map(|(x, y)| self.back((clip.x + x) as f32, (clip.y + y) as f32));
        let xs = corners.map(|c| c.0);
        let ys = corners.map(|c| c.1);
        let low = |v: [f32; 4]| v.into_iter().fold(f32::MAX, f32::min).floor() as i32 - 2;
        let high = |v: [f32; 4]| v.into_iter().fold(f32::MIN, f32::max).ceil() as i32 + 2;
        let (x, y) = (low(xs), low(ys));
        Area { x, y, w: high(xs) - x, h: high(ys) - y }
    }

    /// Bitmap in Elementkoordinaten zu einer Bitmap um den Drehpunkt.
    fn turned(&self, b: &Bitmap, x: i32, y: i32) -> Bitmap {
        let moved = Bitmap { left: b.left + x, top: b.top + y, ..b.clone() };
        match self.turn {
            Turn::Quarter(n) => moved.quarter_turns(n),
            Turn::Free(..) => {
                let here = Pivot { x: 0, y: 0, ..*self };
                let area = Area {
                    x: moved.left,
                    y: moved.top,
                    w: moved.width as i32,
                    h: moved.height as i32,
                };
                let out = here.bounds(area);
                let mut data = vec![0; (out.w * out.h) as usize];
                for (i, v) in data.iter_mut().enumerate() {
                    let (px, py) = (i as i32 % out.w + out.x, i as i32 / out.w + out.y);
                    let (u, w) = here.back(px as f32 + 0.5, py as f32 + 0.5);
                    let (u, w) = (u.floor() as i32 - moved.left, w.floor() as i32 - moved.top);
                    if u >= 0 && w >= 0 && u < area.w && w < area.h {
                        *v = moved.data[(w * area.w + u) as usize];
                    }
                }
                Bitmap {
                    left: out.x,
                    top: out.y,
                    width: out.w as usize,
                    height: out.h as usize,
                    data,
                }
            }
        }
    }
}

/// Rechteck mit elliptischen Ecken.
fn rounded(a: Area, rx: f32, ry: f32) -> Option<Path> {
    let (x, y, w, h) = (a.x as f32, a.y as f32, a.w as f32, a.h as f32);
    let (rx, ry) = (rx.clamp(0.0, w / 2.0), ry.clamp(0.0, h / 2.0));
    let mut b = PathBuilder::new();
    if rx < 0.5 || ry < 0.5 {
        b.push_rect(Rect::from_xywh(x, y, w, h)?);
        return b.finish();
    }
    // Bézier-Näherung des Viertelkreises.
    let (kx, ky) = (rx * 0.447_715, ry * 0.447_715);
    let (r, t) = (x + w, y + h);
    b.move_to(x + rx, y);
    b.line_to(r - rx, y);
    b.cubic_to(r - kx, y, r, y + ky, r, y + ry);
    b.line_to(r, t - ry);
    b.cubic_to(r, t - ky, r - kx, t, r - rx, t);
    b.line_to(x + rx, t);
    b.cubic_to(x + kx, t, x, t - ky, x, t - ry);
    b.line_to(x, y + ry);
    b.cubic_to(x, y + ky, x + kx, y, x + rx, y);
    b.close();
    b.finish()
}

pub struct ShapeSpec {
    pub fill: Option<Rgb>,
    pub stroke: Option<Rgb>,
    pub stroke_width: i32,
    pub rx: f32,
    pub ry: f32,
}

pub fn shape(canvas: &mut Canvas, pivot: Pivot, (w, h): (i32, i32), spec: &ShapeSpec) {
    if w <= 0 || h <= 0 {
        return;
    }
    let hard = canvas.hard_edges();
    let seen = Some(canvas.clip().grown(8));
    let area = Area { x: 0, y: 0, w, h };
    let form = |a: Area, rx: f32, ry: f32| {
        rounded(a, rx, ry)
            .and_then(|p| p.transform(pivot.transform()))
            .map_or_else(Bitmap::default, |p| fill_seen(&p, hard, seen))
    };
    if let Some(c) = spec.fill {
        if w.min(h) <= THIN {
            let c = canvas.line_ink(c, false, pivot.bounds(area));
            canvas.paint_ink(&form(area, spec.rx, spec.ry), 0, 0, c);
        } else {
            canvas.paint_area(&form(area, spec.rx, spec.ry), 0, 0, c);
        }
    }
    let Some(c) = spec.stroke.filter(|_| spec.stroke_width > 0) else { return };
    // Kontur mittig auf der Kante, bei ungerader Breite innen ein Pixel mehr.
    let (outside, inside) = (spec.stroke_width / 2, spec.stroke_width - spec.stroke_width / 2);
    let grown = |d: i32| Area { x: -d, y: -d, w: w + 2 * d, h: h + 2 * d };
    let mut ring = form(
        grown(outside),
        if spec.rx > 0.0 { spec.rx + outside as f32 } else { 0.0 },
        if spec.ry > 0.0 { spec.ry + outside as f32 } else { 0.0 },
    );
    if w > 2 * inside && h > 2 * inside {
        let hole = form(grown(-inside), spec.rx - inside as f32, spec.ry - inside as f32);
        for (row, line) in hole.data.chunks_exact(hole.width.max(1)).enumerate() {
            let y = hole.top - ring.top + row as i32;
            for (col, &v) in line.iter().enumerate() {
                let x = hole.left - ring.left + col as i32;
                if x >= 0 && y >= 0 && x < ring.width as i32 && y < ring.height as i32 {
                    let p = &mut ring.data[y as usize * ring.width + x as usize];
                    *p = (*p).min(255 - v);
                }
            }
        }
    }
    if spec.stroke_width > THIN {
        canvas.paint_area(&ring, 0, 0, c);
    } else {
        let c = canvas.line_ink(c, false, pivot.bounds(grown(outside)));
        canvas.paint_ink(&ring, 0, 0, c);
    }
}

/// Statt einer Lage: Die Bitmap ist schon gedreht.
const TURNED: i32 = i32::MIN;

/// Eigene Farben für Teile des Inhalts. `None`: Farbe der Schrift.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tints {
    pub header: Option<Rgb>,
    /// Trennlinien und gefüllter Teil von Balken.
    pub accent: Option<Rgb>,
    pub sun: Option<Rgb>,
    pub rain: Option<Rgb>,
}

/// Zeichnet gesetzten Inhalt.
pub struct Pen<'c, 'f, 'm> {
    pub canvas: &'c mut Canvas,
    pub fonts: &'f mut Fonts<'m>,
    pub pivot: Pivot,
    pub color: Rgb,
    /// Ohne Kantenglättung.
    pub hard: bool,
    pub strike: bool,
    pub tints: Tints,
}

impl Pen<'_, '_, '_> {
    pub fn draw(&mut self, placed: &Placed, dx: i32, dy: i32) {
        let ink = placed.ink;
        let region = self.pivot.bounds(Area { x: ink.x + dx, y: ink.y + dy, ..ink });
        self.fonts.pay_pixels(region.intersect(self.canvas.clip()).pixels());
        if self.canvas.is_busy(region) {
            // Heller Saum um dunkle Schrift und umgekehrt.
            let around = if luma(self.color) < 128 { WHITE } else { BLACK };
            let radius = |size: u32| (size as i32 / 14).clamp(1, 4);
            let cost = |size| (2 * radius(size) as u64 + 1).pow(2) / 2;
            self.each(placed, dx, dy, &cost, &mut |canvas, bitmap, x, y, size| {
                let radius = radius(size);
                canvas.clear_around(bitmap, x, y, radius, around);
            });
        }
        let color = self.color;
        self.each(placed, dx, dy, &|_| 1, &mut |canvas, bitmap, x, y, _| {
            canvas.paint_ink(bitmap, x, y, color);
        });
        let Tints { header, accent, .. } = self.tints;
        if let Some(c) = header.filter(|c| *c != color) {
            let marks = placed.headings.iter().flat_map(|r| &placed.marks[r.clone()]);
            let marks = marks.filter(|m| matches!(m, Mark::Glyphs { .. })).cloned().collect();
            self.each(&Placed { marks, ..Default::default() }, dx, dy, &|_| 1, &mut |canvas, b, x, y, _| {
                canvas.paint_ink(b, x, y, c);
            });
        }
        if let Some(c) = accent.filter(|c| *c != color) {
            let window = self.pivot.window(self.canvas.clip());
            for mark in &placed.marks {
                match mark {
                    Mark::Rule(a) => {
                        let a = Area { x: a.x + dx, y: a.y + dy, ..*a }.intersect(window);
                        self.tint(&block(a.w, a.h), a.x, a.y, c);
                    }
                    Mark::Bar { area, .. } if !self.fonts.pay_pixels(3 * area.pixels()) => {}
                    Mark::Bar { area, ratio } => {
                        let b = bar(area.w, area.h, *ratio, false);
                        self.tint(&b, area.x + dx, area.y + dy, c);
                    }
                    _ => {}
                }
            }
        }
        if self.canvas.mode() == eink_core::PanelMode::Color6 {
            self.icons(placed, dx, dy);
        }
    }

    fn each(
        &mut self,
        placed: &Placed,
        dx: i32,
        dy: i32,
        // Aufwand je Bildpunkt.
        cost: &dyn Fn(u32) -> u64,
        put: &mut dyn FnMut(&mut Canvas, &Bitmap, i32, i32, u32),
    ) {
        let pivot = self.pivot;
        let canvas = &mut *self.canvas;
        let clip = canvas.clip();
        let window = pivot.window(clip);
        // Was hier endet, liegt sicher neben dem Bild und kostet nichts.
        let near = |x: i32, y: i32, reach: i32| {
            !Area { x: x - reach, y: y - reach, w: 2 * reach, h: 2 * reach }.intersect(window).is_empty()
        };
        let cut = |a: Area| Area { x: a.x + dx, y: a.y + dy, ..a }.intersect(window);
        let mut stamp = |fonts: &mut Fonts<'_>, b: &Bitmap, x: i32, y: i32, size: u32| {
            let turned;
            let (b, x, y) = if pivot.is_upright() {
                (b, pivot.x + x, pivot.y + y)
            } else if x == TURNED {
                (b, pivot.x, pivot.y)
            } else {
                if !fonts.pay_pixels(4 * b.data.len() as u64) {
                    return;
                }
                turned = pivot.turned(b, x, y);
                (&turned, pivot.x, pivot.y)
            };
            let seen = canvas.seen(b, x, y, 4).pixels();
            if seen > 0 && fonts.pay_pixels(seen * cost(size)) {
                put(canvas, b, x, y, size);
            }
        };
        let here = Pivot { x: 0, y: 0, ..pivot }.transform();
        let mut icons: HashMap<(Icon, u32), Rc<Drawn>> = HashMap::new();
        for mark in &placed.marks {
            match mark {
                Mark::Glyphs { x, y, size, run, .. } => {
                    let (x, y) = (x + dx, y + dy);
                    let reach = (*size as i32).saturating_mul(7).min(1 << 20) + 8;
                    for &(face, id, at) in &run.glyphs {
                        if !near(x + at, y, reach) {
                            continue;
                        }
                        if self.fonts.spent() {
                            return;
                        }
                        if pivot.is_free() {
                            // Schräg hilft kein Pixelraster, also aus dem Umriss.
                            let to = here.pre_translate((x + at) as f32, y as f32);
                            let path = self.fonts.free_outline(face, *size, id);
                            if let Some(p) = path.and_then(|p| p.transform(to)) {
                                let seen = Area { x: clip.x - pivot.x, y: clip.y - pivot.y, ..clip };
                                let b = fill_seen(&p, self.hard, Some(seen.grown(8)));
                                stamp(self.fonts, &b, TURNED, 0, *size);
                            }
                            continue;
                        }
                        let g = self.fonts.glyph(face, *size, id, self.hard);
                        stamp(self.fonts, &g, x + at, y, *size);
                    }
                    if self.strike && run.width > 0 {
                        let h = (*size as i32 / 14).max(1);
                        let top = y - (*size as f32 * 0.28) as i32;
                        let a = Area { x, y: top, w: run.width, h }.intersect(window);
                        stamp(self.fonts, &block(a.w, a.h), a.x, a.y, *size);
                    }
                }
                Mark::Icon { x, y, size, icon } => {
                    let hard = self.hard;
                    if !near(x + dx, y + dy, (*size as i32).min(1 << 20) * 2 + 8) || !icon_cost(self.fonts, *size) {
                        continue;
                    }
                    let drawn = icons
                        .entry((*icon, *size))
                        .or_insert_with(|| Rc::new(icon::draw(*icon, *size, hard)))
                        .clone();
                    stamp(self.fonts, &drawn.ink, x + dx, y + dy, *size / 2);
                }
                Mark::Bar { area, ratio } => {
                    if cut(*area).is_empty() || !self.fonts.pay_pixels(3 * area.pixels()) {
                        continue;
                    }
                    let b = bar(area.w, area.h, *ratio, true);
                    stamp(self.fonts, &b, area.x + dx, area.y + dy, area.h as u32);
                }
                Mark::Rule(a) => {
                    let a = cut(*a);
                    stamp(self.fonts, &block(a.w, a.h), a.x, a.y, 14);
                }
                Mark::Cell { .. } => {}
            }
        }
    }

    fn tint(&mut self, b: &Bitmap, x: i32, y: i32, c: Rgb) {
        if b.data.is_empty() || !self.fonts.pay_pixels(4 * b.data.len() as u64) {
            return;
        }
        let b = self.pivot.turned(b, x, y);
        self.canvas.paint_ink(&b, self.pivot.x, self.pivot.y, c);
    }

    /// Farbe in Wettersymbolen, nur auf dem Farbdisplay.
    fn icons(&mut self, placed: &Placed, dx: i32, dy: i32) {
        let Tints { sun, rain, .. } = self.tints;
        for mark in &placed.marks {
            let Mark::Icon { x, y, size, icon } = mark else { continue };
            if !icon_cost(self.fonts, *size) {
                return;
            }
            let drawn = icon::draw(*icon, *size, self.hard);
            for (b, c) in [(&drawn.sun, sun), (&drawn.rain, rain)] {
                if let Some(c) = c.filter(|_| !b.data.is_empty()) {
                    self.tint(b, x + dx, y + dy, c);
                }
            }
        }
    }
}

fn icon_cost(fonts: &mut Fonts<'_>, size: u32) -> bool {
    fonts.pay_pixels(16 * u64::from(size.min(1024)).pow(2))
}

fn block(w: i32, h: i32) -> Bitmap {
    let (width, height) = (w.max(0) as usize, h.max(0) as usize);
    Bitmap { left: 0, top: 0, width, height, data: vec![255; width * height] }
}

/// Gefüllter Anteil, mit `frame` samt Rahmen darum.
fn bar(w: i32, h: i32, ratio: f32, frame: bool) -> Bitmap {
    let mut b = block(w, h);
    let line = (h / 12).max(1);
    let gap = line + (h / 10).max(1);
    let room = w - 2 * gap;
    let filled = (room as f32 * ratio.clamp(0.0, 1.0)).round() as i32;
    for y in 0..h {
        for x in 0..w {
            let edge = frame && (x < line || y < line || x >= w - line || y >= h - line);
            let inside = y >= gap && y < h - gap && x >= gap && x < gap + filled;
            if !edge && !inside {
                b.data[(y * w + x) as usize] = 0;
            }
        }
    }
    b
}

/// QR-Code als Element: weißer Grund mit zwei Modulen Rand, mittig im Feld.
/// `false`: Das Feld ist zu klein oder der Inhalt zu lang.
pub fn qr_field(canvas: &mut Canvas, content: &str, pivot: Pivot, (w, h): (i32, i32)) -> bool {
    let Ok(code) = QrCode::encode_text(content, QrCodeEcc::Medium) else { return false };
    let (n, side) = (code.size(), w.min(h));
    let k = side / (n + 4);
    if k < 1 {
        return false;
    }
    let (x, y) = ((w - side) / 2, (h - side) / 2);
    let from = (side - k * n) / 2;
    let mut rects = vec![(Area { x, y, w: side, h: side }, WHITE)];
    for my in 0..n {
        let mut mx = 0;
        while mx < n {
            let long = (mx..n).take_while(|&x| code.get_module(x, my)).count() as i32;
            if long > 0 {
                rects.push((Area { x: x + from + mx * k, y: y + from + my * k, w: long * k, h: k }, BLACK));
            }
            mx += long.max(1);
        }
    }
    if !pivot.is_free() {
        // Vierteldrehungen bleiben auf ganzen Pixeln.
        rects.into_iter().for_each(|(a, c)| canvas.fill_pure(pivot.bounds(a), c));
        return true;
    }
    for color in [WHITE, BLACK] {
        let mut b = PathBuilder::new();
        for (a, _) in rects.iter().filter(|r| r.1 == color) {
            if let Some(r) = Rect::from_xywh(a.x as f32, a.y as f32, a.w as f32, a.h as f32) {
                b.push_rect(r);
            }
        }
        if let Some(p) = b.finish().and_then(|p| p.transform(pivot.transform())) {
            canvas.paint_area(&fill(&p, true), 0, 0, color);
        }
    }
    true
}

/// Zeichnet einen QR-Code auf weißen Grund, so groß, wie ganze Pixel je Modul
/// in `room` erlauben. `x`, `y` ist die Ecke des dunklen Teils; vier Module
/// ringsum müssen frei bleiben. Liefert die Kantenlänge.
pub fn qr(canvas: &mut Canvas, content: &str, x: i32, y: i32, room: i32) -> Option<i32> {
    let code = QrCode::encode_text(content, QrCodeEcc::Medium).ok()?;
    let k = (room / code.size()).max(1);
    for my in 0..code.size() {
        for mx in 0..code.size() {
            if code.get_module(mx, my) {
                canvas.fill_pure(Area { x: x + mx * k, y: y + my * k, w: k, h: k }, BLACK);
            }
        }
    }
    Some(code.size() * k)
}
