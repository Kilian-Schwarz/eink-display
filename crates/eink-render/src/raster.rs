//! Umrisse zu Pixeln: hart in 1 Bit mit Lückenschluss oder mit Deckung.

use crate::canvas::Area;
use tiny_skia::{FillRule, Mask, Path, PathSegment, Point, Transform};

/// Kleine Deckungsfläche, `left`/`top` relativ zum Ursprung (y nach unten).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bitmap {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
    /// 0 leer bis 255 voll, bei hartem Rand nur diese beiden Werte.
    pub data: Vec<u8>,
}

impl Bitmap {
    fn covering(path: &Path, seen: Option<Area>) -> Option<Self> {
        const MAX: f32 = 4096.0;
        let b = path.bounds();
        if !(b.left() > -MAX && b.top() > -MAX && b.right() < MAX && b.bottom() < MAX) {
            return None;
        }
        // Ein Pixel Rand für den Lückenschluss.
        let (left, top) = (b.left().floor() as i32 - 1, b.top().floor() as i32 - 1);
        let (right, bottom) = (b.right().ceil() as i32 + 1, b.bottom().ceil() as i32 + 1);
        let mut a = Area { x: left, y: top, w: right - left, h: bottom - top };
        // Übliche Formen ganz: Geglättete Ränder hängen sonst am Ausschnitt.
        if let Some(seen) = seen.filter(|s| a.pixels() > 4 * s.pixels()) {
            a = a.intersect(seen);
            if a.is_empty() {
                return None;
            }
        }
        let (left, top, width, height) = (a.x, a.y, a.w as usize, a.h as usize);
        Some(Bitmap { left, top, width, height, data: vec![0; width * height] })
    }

    /// Schneidet leere Ränder ab, damit die Maße die bemalte Fläche sind.
    fn trimmed(self) -> Self {
        let rows: Vec<&[u8]> = self.data.chunks_exact(self.width.max(1)).collect();
        let inked = |r: &&[u8]| r.iter().any(|&v| v != 0);
        let Some(y0) = rows.iter().position(inked) else { return Bitmap::default() };
        let y1 = rows.iter().rposition(inked).unwrap_or(y0) + 1;
        let col = |x: usize| rows[y0..y1].iter().any(|r| r[x] != 0);
        let x0 = (0..self.width).find(|&x| col(x)).unwrap_or(0);
        let x1 = (x0..self.width).rfind(|&x| col(x)).unwrap_or(x0) + 1;
        Bitmap {
            left: self.left + x0 as i32,
            top: self.top + y0 as i32,
            width: x1 - x0,
            height: y1 - y0,
            data: rows[y0..y1].iter().flat_map(|r| &r[x0..x1]).copied().collect(),
        }
    }

    /// Verstärkt um `by` Pixel nach rechts, für fett ohne eigene Schrift.
    pub fn widened(&self, by: usize) -> Self {
        if self.data.is_empty() || by == 0 {
            return self.clone();
        }
        let width = self.width + by;
        let mut data = vec![0; width * self.height];
        for (out, row) in data.chunks_exact_mut(width).zip(self.data.chunks_exact(self.width)) {
            for shift in 0..=by {
                for (o, &v) in out[shift..].iter_mut().zip(row) {
                    *o = (*o).max(v);
                }
            }
        }
        Bitmap { width, data, ..*self }
    }

    /// Dreht um Vielfache von 90 Grad im Uhrzeigersinn um den Ursprung.
    pub fn quarter_turns(&self, turns: u8) -> Self {
        let mut b = self.clone();
        for _ in 0..turns % 4 {
            let (w, h) = (b.width, b.height);
            let mut data = vec![0; w * h];
            for y in 0..h {
                for x in 0..w {
                    data[x * h + (h - 1 - y)] = b.data[y * w + x];
                }
            }
            b = Bitmap { left: -(b.top + h as i32), top: b.left, width: h, height: w, data };
        }
        b
    }
}

/// `hard`: jedes Pixel ganz oder gar nicht.
pub fn fill(path: &Path, hard: bool) -> Bitmap {
    fill_seen(path, hard, None)
}

/// Nur, was in `seen` liegt. Der Rand dort muss außer Sicht sein.
pub fn fill_seen(path: &Path, hard: bool, seen: Option<Area>) -> Bitmap {
    let Some(mut out) = Bitmap::covering(path, seen) else { return Bitmap::default() };
    if hard {
        fill_hard(path, &mut out);
    } else if let Some(mut mask) = Mask::new(out.width as u32, out.height as u32) {
        let shift = Transform::from_translate(-out.left as f32, -out.top as f32);
        mask.fill_path(path, FillRule::Winding, true, shift);
        out.data = mask.data().to_vec();
    }
    out.trimmed()
}

struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

/// Pixel zählt, wenn seine Mitte innen liegt. Ist ein Strich zwischen zwei
/// Mitten so dünn, dass er verschwände, bekommt er trotzdem ein Pixel.
fn fill_hard(path: &Path, out: &mut Bitmap) {
    let edges = flatten(path, -out.left as f32, -out.top as f32);
    let (w, h) = (out.width, out.height);
    let mut gaps = Vec::new();
    spans(&edges, h, |y, a, b| {
        let (x0, x1) = centers(a, b, w);
        if x0 < x1 {
            out.data[y * w + x0..y * w + x1].fill(255);
        } else {
            gaps.push((((a + b) / 2.0) as usize, y, true));
        }
    });
    let turned: Vec<Edge> =
        edges.iter().map(|e| Edge { x0: e.y0, y0: e.x0, x1: e.y1, y1: e.x1 }).collect();
    spans(&turned, w, |x, a, b| {
        let (y0, y1) = centers(a, b, h);
        if y0 >= y1 {
            gaps.push((x, ((a + b) / 2.0) as usize, false));
        }
    });
    for (x, y, across) in gaps {
        if x == 0 || y == 0 || x + 1 >= w || y + 1 >= h {
            continue;
        }
        let at = y * w + x;
        let step = if across { 1 } else { w };
        if out.data[at - step] == 0 && out.data[at + step] == 0 {
            out.data[at] = 255;
        }
    }
}

/// Pixel, deren Mitte in `a..=b` liegt. Kleine Zugabe gegen Rundungsreste.
fn centers(a: f32, b: f32, max: usize) -> (usize, usize) {
    const EPS: f32 = 1.0 / 256.0;
    let first = (a - 0.5 - EPS).ceil().max(0.0) as usize;
    let end = ((b - 0.5 - EPS).ceil().max(0.0) as usize).min(max);
    (first.min(end), end)
}

/// Innere Abschnitte je Zeile (Umlaufzahl ungleich 0).
fn spans(edges: &[Edge], rows: usize, mut each: impl FnMut(usize, f32, f32)) {
    let mut hits: Vec<Vec<(f32, i32)>> = vec![Vec::new(); rows];
    for e in edges {
        let (dir, top, bottom) = if e.y0 < e.y1 {
            (1, (e.x0, e.y0), (e.x1, e.y1))
        } else {
            (-1, (e.x1, e.y1), (e.x0, e.y0))
        };
        let from = (top.1 - 0.5).ceil().max(0.0) as usize;
        let to = ((bottom.1 - 0.5).ceil().max(0.0) as usize).min(rows);
        if from >= to {
            continue;
        }
        let slope = (bottom.0 - top.0) / (bottom.1 - top.1);
        for (y, row) in hits.iter_mut().enumerate().take(to).skip(from) {
            row.push((top.0 + (y as f32 + 0.5 - top.1) * slope, dir));
        }
    }
    for (y, row) in hits.iter_mut().enumerate() {
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut winding, mut start) = (0, 0.0);
        for &(x, dir) in row.iter() {
            if winding == 0 {
                start = x;
            }
            winding += dir;
            if winding == 0 {
                each(y, start, x);
            }
        }
    }
}

fn flatten(path: &Path, dx: f32, dy: f32) -> Vec<Edge> {
    let mut edges = Vec::new();
    let mut start = Point::zero();
    let mut at = Point::zero();
    let mut line = |a: Point, b: Point| {
        edges.push(Edge { x0: a.x + dx, y0: a.y + dy, x1: b.x + dx, y1: b.y + dy });
    };
    let steps = |len: f32| (len.sqrt() * 1.5).ceil().clamp(2.0, 48.0) as usize;
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                line(at, start);
                start = p;
                at = p;
            }
            PathSegment::LineTo(p) => {
                line(at, p);
                at = p;
            }
            PathSegment::QuadTo(c, p) => {
                let n = steps(at.distance(c) + c.distance(p));
                let from = at;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let q = Point::from_xy(
                        u * u * from.x + 2.0 * u * t * c.x + t * t * p.x,
                        u * u * from.y + 2.0 * u * t * c.y + t * t * p.y,
                    );
                    line(at, q);
                    at = q;
                }
            }
            PathSegment::CubicTo(c, d, p) => {
                let n = steps(at.distance(c) + c.distance(d) + d.distance(p));
                let from = at;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let (a, b, e, f) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    let q = Point::from_xy(
                        a * from.x + b * c.x + e * d.x + f * p.x,
                        a * from.y + b * c.y + e * d.y + f * p.y,
                    );
                    line(at, q);
                    at = q;
                }
            }
            PathSegment::Close => {
                line(at, start);
                at = start;
            }
        }
    }
    line(at, start);
    edges
}
