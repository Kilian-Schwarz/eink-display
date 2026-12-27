//! Zeichenfläche: Farbe und Maske je Pixel, am Ende Panelstufen.

use eink_core::{Cell, Frame, PanelMode, PanelProfile, Rect};
use eink_image::{
    quantize_gray, quantize_rgb, Dither, GrayImage, Panel, RgbImage, GRAPHIC, PATTERN,
};

use crate::raster::Bitmap;

pub type Rgb = [u8; 3];

pub const BLACK: Rgb = [0; 3];
pub const WHITE: Rgb = [255; 3];

/// Farben, die das Farbdisplay ohne Raster kann.
const PURE: [Rgb; 6] = [BLACK, WHITE, [255, 0, 0], [255, 255, 0], [0, 255, 0], [0, 0, 255]];

/// Bis zu dieser Breite ist eine Fläche eine Linie. Ein Punktmuster würde sie
/// zerreißen.
pub const THIN: i32 = 8;

pub fn luma(c: Rgb) -> u8 {
    ((u32::from(c[0]) * 54 + u32::from(c[1]) * 183 + u32::from(c[2]) * 19 + 128) / 256) as u8
}

/// `#RGB` oder `#RRGGBB`. `None` bei `transparent` und Unlesbarem.
pub fn parse_color(text: &str) -> Option<Rgb> {
    let hex = text.trim().strip_prefix('#')?;
    let digits: Vec<u8> =
        hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    match digits[..] {
        [r, g, b] => Some([r * 17, g * 17, b * 17]),
        [a, b, c, d, e, f] | [a, b, c, d, e, f, _, _] => {
            Some([a * 16 + b, c * 16 + d, e * 16 + f])
        }
        _ => None,
    }
}

/// Rechteck mit Vorzeichen, darf aus der Fläche ragen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn intersect(self, o: Area) -> Area {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = ((self.x + self.w).min(o.x + o.w), (self.y + self.h).min(o.y + o.h));
        Area { x, y, w: (r - x).max(0), h: (b - y).max(0) }
    }

    pub fn union(self, o: Area) -> Area {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        let (r, b) = ((self.x + self.w).max(o.x + o.w), (self.y + self.h).max(o.y + o.h));
        Area { x, y, w: r - x, h: b - y }
    }

    /// Nach allen Seiten größer.
    pub fn grown(self, by: i32) -> Area {
        Area { x: self.x - by, y: self.y - by, w: self.w + 2 * by, h: self.h + 2 * by }
    }

    pub fn pixels(self) -> u64 {
        self.w.max(0) as u64 * self.h.max(0) as u64
    }

    pub fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    fn has(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Was sich ändern kann, auf dem fertigen Bild.
pub struct Areas {
    pub live: Vec<Rect>,
    pub data: Vec<Rect>,
    pub cells: Vec<Cell>,
}

pub struct Canvas {
    mode: PanelMode,
    w: i32,
    h: i32,
    /// 1 Kanal bei Grau, 3 bei Farbe.
    channels: usize,
    px: Vec<u8>,
    mask: Vec<u8>,
    /// Hier darf gezeichnet werden.
    clip: Area,
    pictures: Vec<Area>,
    live: Vec<Area>,
    data: Vec<Area>,
    cells: Vec<(Area, u8)>,
    photos: u8,
    light_gray: u8,
}

impl Canvas {
    pub fn new(panel: &PanelProfile, background: Rgb) -> Self {
        let (w, h) = (panel.width.max(1) as i32, panel.height.max(1) as i32);
        let channels = if panel.mode == PanelMode::Color6 { 3 } else { 1 };
        let n = w as usize * h as usize;
        let mut c = Canvas {
            mode: panel.mode,
            w,
            h,
            channels,
            px: vec![255; n * channels],
            mask: vec![GRAPHIC; n],
            clip: Area { x: 0, y: 0, w, h },
            pictures: Vec::new(),
            live: Vec::new(),
            data: Vec::new(),
            cells: Vec::new(),
            photos: 0,
            light_gray: gray_levels(panel)[2],
        };
        c.fill_rect(c.clip, background);
        c
    }

    pub fn mode(&self) -> PanelMode {
        self.mode
    }

    pub fn size(&self) -> (i32, i32) {
        (self.w, self.h)
    }

    pub fn set_clip(&mut self, clip: Area) {
        self.clip = clip.intersect(Area { x: 0, y: 0, w: self.w, h: self.h });
    }

    pub fn clip(&self) -> Area {
        self.clip
    }

    /// Ränder ohne Zwischentöne.
    pub fn hard_edges(&self) -> bool {
        self.mode != PanelMode::Gray4
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        self.clip.has(x, y).then(|| y as usize * self.w as usize + x as usize)
    }

    fn put(&mut self, i: usize, c: Rgb, mask: u8) {
        self.mask[i] = mask;
        if self.channels == 1 {
            self.px[i] = luma(c);
        } else {
            self.px[i * 3..i * 3 + 3].copy_from_slice(&c);
        }
    }

    /// Farbe einer Fläche und ob sie ein Punktmuster braucht.
    fn area_ink(&self, c: Rgb) -> (Rgb, u8) {
        if self.mode == PanelMode::Color6 {
            let near = |p: &&Rgb| p.iter().zip(&c).all(|(a, b)| a.abs_diff(*b) <= 20);
            return match PURE.iter().find(near) {
                Some(p) => (*p, GRAPHIC),
                None => (c, PATTERN),
            };
        }
        match luma(c) {
            0..=16 => (BLACK, GRAPHIC),
            240..=255 => (WHITE, GRAPHIC),
            v => ([v; 3], PATTERN),
        }
    }

    /// Farbe für Schrift und Linien, immer ohne Punktmuster. `pure`: nur
    /// Schwarz oder Weiß.
    pub fn line_ink(&self, c: Rgb, pure: bool, behind: Area) -> Rgb {
        let v = luma(c);
        let gray = c.iter().max().zip(c.iter().min()).is_none_or(|(a, b)| a - b <= 40);
        match self.mode {
            _ if v >= 240 => WHITE,
            PanelMode::Color6 if !gray && !pure => c,
            _ if v < 128 => BLACK,
            // Mitteltöne: was sich vom Untergrund abhebt. Dunkelgrau ist auf
            // dem Panel kaum von Schwarz zu unterscheiden, Hellgrau auf Weiß
            // zu blass; Grau gibt es deshalb nur hell auf dunkel.
            _ if self.is_dark(behind) => match self.mode {
                PanelMode::Gray4 if !pure => [self.light_gray; 3],
                _ => WHITE,
            },
            _ => BLACK,
        }
    }

    fn is_dark(&self, a: Area) -> bool {
        let a = a.intersect(self.clip);
        let (mut dark, mut all) = (0, 0);
        for y in (a.y..a.y + a.h).step_by(3) {
            for x in (a.x..a.x + a.w).step_by(3) {
                let i = (y * self.w + x) as usize * self.channels;
                let v = if self.channels == 1 {
                    self.px[i]
                } else {
                    luma([self.px[i], self.px[i + 1], self.px[i + 2]])
                };
                all += 1;
                dark += u32::from(v < 128);
            }
        }
        dark * 2 > all
    }

    pub fn fill_rect(&mut self, a: Area, c: Rgb) {
        let (c, mask) = self.area_ink(c);
        self.fill_with(a, c, mask);
    }

    /// Gefüllt ohne Punktmuster.
    pub fn fill_pure(&mut self, a: Area, c: Rgb) {
        self.fill_with(a, c, GRAPHIC);
    }

    fn fill_with(&mut self, a: Area, c: Rgb, mask: u8) {
        let a = a.intersect(self.clip);
        if a.is_empty() {
            return;
        }
        let gray = luma(c);
        for y in a.y..a.y + a.h {
            let from = (y * self.w + a.x) as usize;
            let row = from..from + a.w as usize;
            self.mask[row.clone()].fill(mask);
            if self.channels == 1 {
                self.px[row].fill(gray);
            } else {
                self.px[row.start * 3..row.end * 3].as_chunks_mut::<3>().0.fill(c);
            }
        }
    }

    /// Fläche mit eigener Form; Zwischentöne als Punktmuster.
    pub fn paint_area(&mut self, shape: &Bitmap, x: i32, y: i32, c: Rgb) {
        let (c, mask) = self.area_ink(c);
        self.paint(shape, x, y, c, mask);
    }

    /// Schrift, Linien, Symbole.
    pub fn paint_ink(&mut self, shape: &Bitmap, x: i32, y: i32, c: Rgb) {
        self.paint(shape, x, y, c, GRAPHIC);
    }

    /// Teil von `b` an dieser Stelle, der höchstens `by` neben dem Bild liegt.
    pub fn seen(&self, b: &Bitmap, x: i32, y: i32, by: i32) -> Area {
        let (left, top) = (x + b.left, y + b.top);
        let a = Area { x: left, y: top, w: b.width as i32, h: b.height as i32 };
        let a = a.intersect(self.clip.grown(by));
        Area { x: a.x - left, y: a.y - top, ..a }
    }

    fn paint(&mut self, b: &Bitmap, x: i32, y: i32, c: Rgb, mask: u8) {
        let s = self.seen(b, x, y, 0);
        if s.is_empty() {
            return;
        }
        let (rows, cols) = (s.h as usize, s.w as usize);
        for (row, line) in b.data.chunks_exact(b.width).enumerate().skip(s.y as usize).take(rows) {
            for (col, &a) in line.iter().enumerate().skip(s.x as usize).take(cols) {
                if a == 0 {
                    continue;
                }
                let at = (x + b.left + col as i32, y + b.top + row as i32);
                let Some(i) = self.index(at.0, at.1) else { continue };
                if a == 255 {
                    self.put(i, c, mask);
                } else if self.channels == 1 {
                    self.px[i] = mixed(self.px[i], luma(c), a);
                    self.mask[i] = GRAPHIC;
                } else if a >= 128 {
                    self.put(i, c, mask);
                }
            }
        }
    }

    /// Ob unter `a` ein Foto oder Punktmuster liegt.
    pub fn is_busy(&self, a: Area) -> bool {
        let a = a.intersect(self.clip);
        !a.is_empty() && (a.y..a.y + a.h).any(|y| {
            let row = (y * self.w + a.x) as usize;
            self.mask[row..row + a.w as usize].iter().any(|&m| m != GRAPHIC)
        })
    }

    /// Räumt Raster rund um eine Form frei, damit Schrift darauf lesbar ist.
    pub fn clear_around(&mut self, b: &Bitmap, x: i32, y: i32, radius: i32, c: Rgb) {
        let s = self.seen(b, x, y, radius);
        if s.is_empty() {
            return;
        }
        let (rows, cols) = (s.h as usize, s.w as usize);
        for (row, line) in b.data.chunks_exact(b.width).enumerate().skip(s.y as usize).take(rows) {
            for (col, &a) in line.iter().enumerate().skip(s.x as usize).take(cols) {
                if a < 128 {
                    continue;
                }
                let at = (x + b.left + col as i32, y + b.top + row as i32);
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        if dx * dx + dy * dy > radius * radius + 1 {
                            continue;
                        }
                        if let Some(i) = self.index(at.0 + dx, at.1 + dy) {
                            if self.mask[i] != GRAPHIC {
                                self.put(i, c, GRAPHIC);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Feld für ein tickendes Element, auf 8 Pixel ausgerichtet. Bilder und
    /// Raster darunter werden zu `field`, reines Schwarz und Weiß (Rahmen,
    /// Flächen) bleibt stehen. Hängt nicht von der Uhrzeit ab.
    pub fn add_live(&mut self, a: Area, field: Rgb) {
        let a = self.aligned(a);
        if a.is_empty() {
            return;
        }
        for y in a.y..a.y + a.h {
            for x in a.x..a.x + a.w {
                let i = (y * self.w + x) as usize;
                let p = &self.px[i * self.channels..(i + 1) * self.channels];
                let pure = p.iter().all(|&v| v == 0) || p.iter().all(|&v| v == 255);
                if !pure || self.mask[i] != GRAPHIC || self.pictures.iter().any(|p| p.has(x, y)) {
                    self.put(i, field, GRAPHIC);
                }
            }
        }
        self.live.push(a);
    }

    /// Auf die Fläche beschränkt und auf 8 Pixel ausgerichtet.
    fn aligned(&self, a: Area) -> Area {
        let a = a.intersect(self.clip);
        if a.is_empty() {
            return Area { x: 0, y: 0, w: 0, h: 0 };
        }
        let x = a.x & !7;
        let right = ((a.x + a.w + 7) & !7).min(self.w);
        Area { x, w: right - x, ..a }
    }

    /// Feld eines Widgets mit wechselndem Inhalt. Was darunter liegt, bleibt.
    pub fn add_data(&mut self, a: Area) {
        self.data.push(self.aligned(a));
    }

    /// Platz einer Ziffer der Uhr.
    pub fn add_cell(&mut self, a: Area, unit: u8) {
        self.cells.push((a.intersect(self.clip), unit));
    }

    /// Nächste freie Fotonummer für die Maske.
    pub fn photo_number(&mut self) -> u8 {
        self.photos = if self.photos >= 254 { 1 } else { self.photos + 1 };
        self.photos
    }

    pub fn add_picture(&mut self, a: Area) {
        self.pictures.push(a);
    }

    /// Deckende Zeile eines Bilds ab `x`.
    pub fn picture_row(&mut self, x: i32, y: i32, data: &[u8], mask: u8) {
        let n = (data.len() / self.channels) as i32;
        let a = Area { x, y, w: n, h: 1 }.intersect(self.clip);
        if a.is_empty() {
            return;
        }
        let (from, skip, n) = ((y * self.w + a.x) as usize, (a.x - x) as usize, a.w as usize);
        let k = self.channels;
        self.px[from * k..(from + n) * k].copy_from_slice(&data[skip * k..(skip + n) * k]);
        self.mask[from..from + n].fill(mask);
    }

    /// Ein Bildpunkt mit Deckkraft; `v` hat so viele Kanäle wie die Fläche.
    pub fn picture_pixel(&mut self, x: i32, y: i32, v: &[u8], opacity: u32, mask: u8) {
        let Some(i) = self.index(x, y) else { return };
        let under = &mut self.px[i * self.channels..(i + 1) * self.channels];
        for (u, &v) in under.iter_mut().zip(v) {
            *u = ((u32::from(*u) * (255 - opacity) + u32::from(v) * opacity + 127) / 255) as u8;
        }
        self.mask[i] = mask;
    }

    /// Graue Flächen auf dem Farbdisplay als Punkte aus Schwarz und Weiß.
    /// Nach nächster Farbe gemischt bekämen sie einen Farbstich.
    fn dot_grays(&mut self) {
        const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
        if self.channels != 3 {
            return;
        }
        for i in 0..self.mask.len() {
            if self.mask[i] != PATTERN {
                continue;
            }
            let c = [self.px[i * 3], self.px[i * 3 + 1], self.px[i * 3 + 2]];
            let (low, high) = (c.iter().min().unwrap_or(&0), c.iter().max().unwrap_or(&0));
            if high - low <= 24 {
                let (x, y) = (i % self.w as usize, i / self.w as usize);
                let share = (f32::from(luma(c)) / 255.0).powf(2.2) * 16.0;
                let white = f32::from(BAYER[y % 4][x % 4]) + 0.5 < share;
                self.put(i, if white { WHITE } else { BLACK }, GRAPHIC);
            }
        }
    }

    pub fn finish(mut self, panel: &PanelProfile) -> (Frame, Areas) {
        let (w, h) = (self.w as usize, self.h as usize);
        self.dot_grays();
        let dither = if panel.atkinson { Dither::Atkinson } else { Dither::Auto };
        let look = image_panel(panel);
        let result = if self.channels == 3 {
            RgbImage::from_raw(w, h, self.px)
                .and_then(|img| quantize_rgb(&img, &self.mask, &look, dither))
        } else {
            GrayImage::from_raw(w, h, self.px)
                .and_then(|img| quantize_gray(&img, &self.mask, &look, dither))
        };
        let mut pixels = match result {
            Ok(r) => r.data,
            Err(e) => {
                log::error!("Bild nicht in Panelstufen umgesetzt: {e}");
                let white = if panel.mode == PanelMode::Gray4 { 3 } else { 1 };
                vec![white; w * h]
            }
        };
        match panel.mode {
            PanelMode::Color6 => {
                pixels.iter_mut().for_each(|p| *p = COLOR_ORDER[usize::from(*p)]);
            }
            PanelMode::Gray4 => {
                for a in &self.live {
                    for y in a.y..a.y + a.h {
                        let row = (y * self.w + a.x) as usize;
                        for p in &mut pixels[row..row + a.w as usize] {
                            *p = if *p >= 2 { 3 } else { 0 };
                        }
                    }
                }
            }
            PanelMode::Mono => {}
        }
        let rect = |a: &Area| Rect { x: a.x as u32, y: a.y as u32, w: a.w as u32, h: a.h as u32 };
        let mut live: Vec<Rect> = self.live.iter().map(rect).collect();
        let mut data: Vec<Rect> = self.data.iter().map(rect).collect();
        let mut cells: Vec<Cell> =
            self.cells.iter().map(|(a, unit)| Cell { rect: rect(a), unit: *unit }).collect();
        if panel.rotate180 {
            pixels.reverse();
            for r in live.iter_mut().chain(&mut data).chain(cells.iter_mut().map(|c| &mut c.rect)) {
                r.x = w as u32 - r.x - r.w;
                r.y = h as u32 - r.y - r.h;
            }
        }
        (Frame { width: w as u32, height: h as u32, mode: panel.mode, pixels }, Areas { live, data, cells })
    }
}

/// Von `eink-image` (Rot, Gelb, Grün, Blau ab 2) nach `eink-panel` (Gelb, Rot,
/// Blau, Grün ab 2).
pub const COLOR_ORDER: [u8; 6] = [0, 1, 3, 2, 5, 4];

/// Das Panel in der Sprache von `eink-image`.
pub fn image_panel(panel: &PanelProfile) -> Panel {
    match panel.mode {
        PanelMode::Mono => Panel::mono(),
        PanelMode::Gray4 => {
            Panel::gray(&gray_levels(panel)).unwrap_or_else(|_| Panel::gray4())
        }
        PanelMode::Color6 => Panel::spectra6(),
    }
}

/// Am epd7in5_V2 mit geladener Wellenform gemessen, als sRGB-Grauwerte.
const MEASURED_GRAY: [u8; 4] = [0, 40, 146, 255];

fn gray_levels(panel: &PanelProfile) -> [u8; 4] {
    panel.gray_levels.filter(|l| Panel::gray(l).is_ok()).unwrap_or(MEASURED_GRAY)
}

/// Kantenglättung in linearem Licht: Halb gedeckt wirkt halb so hell.
fn mixed(under: u8, over: u8, cover: u8) -> u8 {
    let linear = |v: u8| (f32::from(v) / 255.0).powf(2.2);
    let a = f32::from(cover) / 255.0;
    let v = linear(under) * (1.0 - a) + linear(over) * a;
    (v.powf(1.0 / 2.2) * 255.0 + 0.5) as u8
}
