//! Symbole aus Linien mit ganzzahliger Strichstärke.

use tiny_skia::{LineCap, LineJoin, Path, PathBuilder, Rect, Stroke, Transform};

use crate::raster::{fill, Bitmap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Sun,
    Partly,
    Cloud,
    Overcast,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
    Umbrella,
    Check,
    Warning,
    /// Strichliste, 1 bis 5 Striche; der fünfte liegt quer.
    Tally(u8),
}

/// Gezeichnetes Symbol, Ursprung links oben. Die Teile kommen nur auf dem
/// Farbdisplay in ihrer Farbe darüber.
pub struct Drawn {
    pub ink: Bitmap,
    /// Inneres der Sonne, soweit keine Wolke davor steht.
    pub sun: Bitmap,
    /// Tropfen und Flocken.
    pub rain: Bitmap,
}

/// Zeichnet in ein Raster von 24 mal 24 Einheiten.
struct Sheet {
    size: usize,
    unit: f32,
    line: f32,
    hard: bool,
    ink: Vec<u8>,
    sun: Vec<u8>,
}

impl Sheet {
    fn new(size: u32, hard: bool) -> Self {
        let size = size.clamp(8, 1024) as usize;
        Sheet {
            size,
            unit: size as f32 / 24.0,
            line: (size as f32 / 13.0).round().max(1.0),
            hard,
            ink: vec![0; size * size],
            sun: vec![0; size * size],
        }
    }

    fn merge(&mut self, b: &Bitmap, erase: bool) {
        blend(&mut self.ink, self.size, b, erase);
    }

    fn path(&self, build: impl FnOnce(&mut PathBuilder)) -> Option<Path> {
        let mut b = PathBuilder::new();
        build(&mut b);
        b.finish()?.transform(Transform::from_scale(self.unit, self.unit))
    }

    fn stamp(&mut self, path: Option<Path>, erase: bool) -> Bitmap {
        let b = path.map_or_else(Bitmap::default, |p| fill(&p, self.hard));
        self.merge(&b, erase);
        b
    }

    fn stroke(&mut self, build: impl FnOnce(&mut PathBuilder)) -> Bitmap {
        let stroke = Stroke {
            width: self.line,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let path = self.path(build).and_then(|p| p.stroke(&stroke, 1.0));
        self.stamp(path, false)
    }

    fn fill(&mut self, build: impl FnOnce(&mut PathBuilder)) -> Bitmap {
        let path = self.path(build);
        self.stamp(path, false)
    }

    /// Kreislinie; liefert das leere Innere.
    fn ring(&mut self, cx: f32, cy: f32, r: f32) -> Bitmap {
        self.fill(|b| b.push_circle(cx, cy, r));
        let inner = (r - self.line / self.unit).max(0.1);
        let path = self.path(|b| b.push_circle(cx, cy, inner));
        self.stamp(path, true)
    }

    /// Wolke mit gleichmäßigem Rand; verdeckt, was dahinter liegt.
    fn cloud(&mut self, dx: f32, dy: f32, k: f32) {
        let line = self.line / self.unit;
        for (inset, erase) in [(0.0, false), (line, true)] {
            for (x, y, r) in [(6.6, 13.4, 4.6), (12.0, 9.6, 6.0), (17.8, 13.8, 4.2)] {
                let path = self.path(|b| {
                    b.push_circle(dx + x * k, dy + y * k, (r * k - inset).max(0.1));
                });
                let b = self.stamp(path, erase);
                if !erase {
                    blend(&mut self.sun, self.size, &b, true);
                }
            }
            let (top, bottom) = (dy + 10.0 * k, dy + 18.0 * k - inset);
            let base = Rect::from_ltrb(dx + 6.6 * k, top, dx + 17.8 * k, bottom.max(top + 0.1));
            let path = base.and_then(|r| self.path(|b| b.push_rect(r)));
            let b = self.stamp(path, erase);
            if !erase {
                blend(&mut self.sun, self.size, &b, true);
            }
        }
    }

    fn sun(&mut self, cx: f32, cy: f32, r: f32, from: f32, to: f32) {
        self.stroke(|b| {
            for i in 0..8 {
                let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                b.move_to(cx + c * from, cy + s * from);
                b.line_to(cx + c * to, cy + s * to);
            }
        });
        let inner = self.ring(cx, cy, r);
        blend(&mut self.sun, self.size, &inner, false);
    }

    fn drops(&mut self, at: &[(f32, f32)], len: f32) -> Bitmap {
        self.stroke(|b| {
            for &(x, y) in at {
                b.move_to(x, y);
                b.line_to(x - len * 0.35, y + len);
            }
        })
    }
}

/// Legt eine Form in ein quadratisches Feld oder nimmt sie heraus.
fn blend(field: &mut [u8], size: usize, b: &Bitmap, erase: bool) {
    for (row, line) in b.data.chunks_exact(b.width.max(1)).enumerate() {
        for (col, &v) in line.iter().enumerate() {
            let (x, y) = (b.left + col as i32, b.top + row as i32);
            if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
                continue;
            }
            let p = &mut field[y as usize * size + x as usize];
            *p = if erase { (*p).min(255 - v) } else { (*p).max(v) };
        }
    }
}

pub fn draw(icon: Icon, size: u32, hard: bool) -> Drawn {
    let mut s = Sheet::new(size, hard);
    let mut rain = Bitmap::default();
    match icon {
        Icon::Sun => s.sun(12.0, 12.0, 5.2, 8.2, 10.8),
        Icon::Partly => {
            s.sun(16.2, 8.2, 4.2, 6.2, 7.6);
            s.cloud(0.4, 6.4, 0.86);
        }
        Icon::Cloud => s.cloud(0.0, 1.2, 1.0),
        Icon::Overcast => {
            s.cloud(8.0, 1.0, 0.66);
            s.cloud(0.0, 6.2, 0.86);
        }
        Icon::Fog => {
            s.cloud(1.0, -2.2, 0.9);
            s.stroke(|b| {
                b.move_to(3.5, 18.2);
                b.line_to(20.5, 18.2);
                b.move_to(6.5, 22.0);
                b.line_to(17.5, 22.0);
            });
        }
        Icon::Drizzle => {
            s.cloud(1.0, -1.8, 0.9);
            rain = s.drops(&[(9.4, 17.6), (15.6, 17.6)], 3.2);
        }
        Icon::Rain => {
            s.cloud(1.0, -2.6, 0.9);
            rain = s.drops(&[(7.6, 17.0), (12.9, 17.0), (18.2, 17.0)], 5.4);
        }
        Icon::Snow => {
            s.cloud(1.0, -2.6, 0.9);
            let r = 1.25f32.max(1.0 / s.unit);
            rain = s.fill(|b| {
                for (x, y) in [(7.2, 17.8), (12.0, 21.6), (16.8, 17.8)] {
                    b.push_circle(x, y, r);
                }
            });
        }
        Icon::Thunder => {
            s.cloud(1.0, -2.6, 0.9);
            s.fill(|b| {
                b.move_to(13.4, 14.6);
                for (x, y) in
                    [(8.4, 19.6), (11.4, 19.6), (9.8, 24.0), (15.6, 18.0), (12.6, 18.0)]
                {
                    b.line_to(x, y);
                }
                b.close();
            });
        }
        Icon::Umbrella => {
            s.fill(|b| {
                b.move_to(1.2, 13.4);
                b.cubic_to(1.2, 7.2, 6.0, 2.6, 12.0, 2.6);
                b.cubic_to(18.0, 2.6, 22.8, 7.2, 22.8, 13.4);
                // Drei Bögen am unteren Rand.
                for x in [15.6, 8.4, 1.2] {
                    b.quad_to(x + 3.6, 9.6, x, 13.4);
                }
                b.close();
            });
            s.stroke(|b| {
                b.move_to(12.0, 1.4);
                b.line_to(12.0, 20.0);
                b.cubic_to(12.0, 23.2, 7.4, 23.2, 7.4, 20.0);
            });
        }
        Icon::Check => {
            s.ring(12.0, 12.0, 11.0);
            s.stroke(|b| {
                b.move_to(7.0, 12.4);
                b.line_to(10.6, 16.0);
                b.line_to(17.0, 8.6);
            });
        }
        Icon::Tally(n) => {
            s.line = (size as f32 / 11.0).round().max(1.0);
            s.stroke(|b| {
                // Leicht ungleich, wie von Hand.
                let tops = [(3.4, 2.6, 3.0), (8.4, 1.8, 8.0), (13.4, 2.8, 13.6), (18.6, 2.0, 18.2)];
                // Weniger als vier stehen in der Mitte.
                let dx = 4u8.saturating_sub(n) as f32 * 2.5;
                for &(x, y, foot) in tops.iter().take(usize::from(n)) {
                    b.move_to(x + dx, y);
                    b.line_to(foot + dx, y + 19.4);
                }
                if n > 4 {
                    b.move_to(1.4, 17.4);
                    b.line_to(22.4, 6.4);
                }
            });
        }
        Icon::Warning => {
            s.stroke(|b| {
                b.move_to(12.0, 3.0);
                b.line_to(22.4, 21.0);
                b.line_to(1.6, 21.0);
                b.close();
                b.move_to(12.0, 9.4);
                b.line_to(12.0, 14.4);
                b.move_to(12.0, 17.8);
                b.line_to(12.0, 17.9);
            });
        }
    }
    let whole = |data| Bitmap { left: 0, top: 0, width: s.size, height: s.size, data };
    Drawn { ink: whole(s.ink), sun: whole(s.sun), rain }
}
