//! Fertiges Panelbild.

use std::fmt;
use std::str::FromStr;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelMode {
    /// 0 schwarz, 1 weiß.
    Mono,
    /// 0 schwarz bis 3 weiß.
    Gray4,
    /// 0 schwarz, 1 weiß, 2 gelb, 3 rot, 4 blau, 5 grün.
    Color6,
}

impl PanelMode {
    pub fn levels(self) -> u8 {
        match self {
            PanelMode::Mono => 2,
            PanelMode::Gray4 => 4,
            PanelMode::Color6 => 6,
        }
    }

    fn palette(self, look: Look) -> &'static [u8] {
        match (self, look) {
            (PanelMode::Mono, _) => &[0, 0, 0, 255, 255, 255],
            // Am epd7in5_V2 mit geladener Wellenform gemessen.
            (PanelMode::Gray4, Look::Panel) => &[0, 0, 0, 40, 40, 40, 146, 146, 146, 255, 255, 255],
            (PanelMode::Gray4, Look::Nominal) => &[0, 0, 0, 85, 85, 85, 170, 170, 170, 255, 255, 255],
            (PanelMode::Color6, Look::Nominal) => &[
                0, 0, 0, 255, 255, 255, 255, 255, 0, 255, 0, 0, 0, 0, 255, 0, 255, 0,
            ],
            (PanelMode::Color6, Look::Panel) => &[
                0x19, 0x1e, 0x21, 0xe8, 0xe8, 0xe8, 0xef, 0xde, 0x44, 0xb2, 0x13, 0x18, 0x21, 0x57,
                0xba, 0x12, 0x5f, 0x20,
            ],
        }
    }
}

/// Farben beim Umwandeln in ein PNG.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// Wie das Panel wirklich wirkt.
    #[default]
    Panel,
    /// Reine Werte, die der Panel-Treiber erwartet.
    Nominal,
}

/// Ein Byte je Pixel, Stufenindex in der Reihenfolge von `eink_panel::Mode`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub mode: PanelMode,
    pub pixels: Vec<u8>,
}

impl Frame {
    /// Einfarbiges Bild, `level` ist der Stufenindex.
    pub fn filled(width: u32, height: u32, mode: PanelMode, level: u8) -> Self {
        Frame {
            width,
            height,
            mode,
            pixels: vec![level; width as usize * height as usize],
        }
    }

    /// Geänderte Rechtecke gegenüber `old`, `x` und `w` auf 8 Pixel gerundet,
    /// nahe Rechtecke zusammengefasst. Leer = gleich; bei anderem Modus oder
    /// anderen Maßen das ganze Bild.
    pub fn diff(&self, old: &Frame) -> Vec<Rect> {
        if (self.width, self.height, self.mode, self.pixels.len())
            != (old.width, old.height, old.mode, old.pixels.len())
        {
            return vec![Rect {
                x: 0,
                y: 0,
                w: self.width,
                h: self.height,
            }];
        }
        diff::rects(self, old)
    }

    pub fn hash(&self) -> FrameHash {
        let mut h = Fnv::new();
        h.write(&[self.mode.levels()]);
        h.write(&self.width.to_le_bytes());
        h.write(&self.height.to_le_bytes());
        h.write(&self.pixels);
        FrameHash(h.0)
    }

    /// PNG mit Palette und so wenigen Bits je Pixel wie möglich.
    ///
    /// Bricht ab, wenn `pixels` nicht zu `width` und `height` passt.
    pub fn to_png(&self, look: Look) -> Vec<u8> {
        let (w, h) = (self.width as usize, self.height as usize);
        assert_eq!(
            self.pixels.len(),
            w * h,
            "Frame: Pixelzahl passt nicht zu den Maßen"
        );
        let (bits, depth) = match self.mode {
            PanelMode::Mono => (1, png::BitDepth::One),
            PanelMode::Gray4 => (2, png::BitDepth::Two),
            PanelMode::Color6 => (4, png::BitDepth::Four),
        };
        let max = self.mode.levels() - 1;
        let per_byte = 8 / bits;
        let mut packed = Vec::with_capacity(w.div_ceil(per_byte) * h);
        for row in self.pixels.chunks_exact(w.max(1)) {
            for group in row.chunks(per_byte) {
                let mut byte = 0u8;
                for (i, &p) in group.iter().enumerate() {
                    byte |= p.min(max) << (8 - bits * (i + 1));
                }
                packed.push(byte);
            }
        }

        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.width, self.height);
        enc.set_color(png::ColorType::Indexed);
        enc.set_depth(depth);
        enc.set_palette(self.mode.palette(look));
        enc.set_compression(png::Compression::Fast);
        enc.write_header()
            .and_then(|mut w| w.write_image_data(&packed))
            .expect("PNG in den Speicher schreiben");
        out
    }

    /// Halb so breites und hohes PNG, im linearen Licht gemittelt: Ein Raster
    /// aus halb Schwarz wird mittelgrau statt fleckig.
    pub fn to_small_png(&self) -> Vec<u8> {
        let (w, h) = (self.width as usize, self.height as usize);
        assert_eq!(self.pixels.len(), w * h, "Frame: Pixelzahl passt nicht zu den Maßen");
        let (tw, th) = (w / 2, h / 2);
        let color = self.mode == PanelMode::Color6;
        let channels = if color { 3 } else { 1 };
        // Lineare Helligkeit je Stufe und Kanal, 0 bis 1023: vier davon ergeben
        // höchstens 4092.
        let linear: Vec<[u16; 3]> = self
            .mode
            .palette(Look::Panel)
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                c.map(|v| (to_linear(f32::from(v) / 255.0) * 1023.0).round() as u16)
            })
            .collect();
        // Grau in 16 Stufen, Farbe in 8 Bit.
        let steps = if color { 255.0 } else { 15.0 };
        let encoded: Vec<u8> = (0..=4092u16)
            .map(|v| (to_srgb(f32::from(v) / 4092.0) * steps).round() as u8)
            .collect();
        let mut data = Vec::with_capacity(tw * th * channels);
        let mut row = Vec::with_capacity(tw * channels);
        for y in 0..th {
            let (a, b) = (&self.pixels[2 * y * w..][..w], &self.pixels[(2 * y + 1) * w..][..w]);
            row.clear();
            for x in 0..tw {
                let four = [a[2 * x], a[2 * x + 1], b[2 * x], b[2 * x + 1]];
                let four = four.map(|p| linear[usize::from(p).min(linear.len() - 1)]);
                row.extend((0..channels).map(|c| {
                    let sum: usize = four.iter().map(|v| usize::from(v[c])).sum();
                    encoded[sum.min(4092)]
                }));
            }
            if color {
                data.extend_from_slice(&row);
            } else {
                data.extend(row.chunks(2).map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0)));
            }
        }
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, tw as u32, th as u32);
        enc.set_color(if color { png::ColorType::Rgb } else { png::ColorType::Grayscale });
        enc.set_depth(if color { png::BitDepth::Eight } else { png::BitDepth::Four });
        enc.set_compression(png::Compression::Balanced);
        enc.write_header()
            .and_then(|mut w| w.write_image_data(&data))
            .expect("PNG in den Speicher schreiben");
        out
    }

    /// Liest ein PNG aus [`Frame::to_png`] zurück, gleich mit welchen Farben.
    pub fn from_png(bytes: &[u8]) -> Option<Frame> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::IDENTITY);
        let mut reader = decoder.read_info().ok()?;
        let info = reader.info();
        let (width, height) = (info.width, info.height);
        let (bits, mode) = match (info.color_type, info.bit_depth) {
            (png::ColorType::Indexed, png::BitDepth::One) => (1, PanelMode::Mono),
            (png::ColorType::Indexed, png::BitDepth::Two) => (2, PanelMode::Gray4),
            (png::ColorType::Indexed, png::BitDepth::Four) => (4, PanelMode::Color6),
            _ => return None,
        };
        let mut packed = vec![0; reader.output_buffer_size()?];
        reader.next_frame(&mut packed).ok()?;
        let (w, per_byte) = (width as usize, 8 / bits);
        let mut pixels = Vec::with_capacity(w * height as usize);
        for row in packed.chunks_exact(w.div_ceil(per_byte)) {
            pixels.extend(
                (0..w).map(|x| {
                    row[x / per_byte] >> (8 - bits * (x % per_byte + 1)) & ((1 << bits) - 1)
                }),
            );
        }
        pixels.iter().all(|&p| p < mode.levels()).then_some(Frame {
            width,
            height,
            mode,
            pixels,
        })
    }
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn contains(&self, r: &Rect) -> bool {
        r.x >= self.x
            && r.y >= self.y
            && r.x + r.w <= self.x + self.w
            && r.y + r.h <= self.y + self.h
    }

    pub fn area(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }
}

mod diff {
    use super::{Frame, Rect};

    const CELL: usize = 8;
    /// Liegen Änderungen höchstens so viele Zellen auseinander, gehören sie
    /// zusammen: Zwei Teilaktualisierungen dauern länger als eine größere.
    const NEAR: usize = 2;

    /// Bereich in Zellen (Spalte) und Pixeln (Zeile), Enden ausgeschlossen.
    #[derive(Clone, Copy)]
    struct Area {
        x0: usize,
        x1: usize,
        y0: usize,
        y1: usize,
    }

    impl Area {
        fn join(self, o: Area) -> Area {
            Area {
                x0: self.x0.min(o.x0),
                x1: self.x1.max(o.x1),
                y0: self.y0.min(o.y0),
                y1: self.y1.max(o.y1),
            }
        }

        fn near(self, o: Area) -> bool {
            let gap = NEAR * CELL;
            self.x0 < o.x1 + NEAR
                && o.x0 < self.x1 + NEAR
                && self.y0 < o.y1 + gap
                && o.y0 < self.y1 + gap
        }
    }

    pub fn rects(new: &Frame, old: &Frame) -> Vec<Rect> {
        let width = new.width as usize;
        if width == 0 {
            return Vec::new();
        }
        let cols = width.div_ceil(CELL);
        let bands = (new.height as usize).div_ceil(CELL);
        // Je Zelle die geänderten Zeilen.
        let mut cells: Vec<Option<Area>> = vec![None; cols * bands];
        for (y, (a, b)) in new
            .pixels
            .chunks_exact(width)
            .zip(old.pixels.chunks_exact(width))
            .enumerate()
        {
            if a == b {
                continue;
            }
            for (x, (a, b)) in a.chunks(CELL).zip(b.chunks(CELL)).enumerate() {
                if a != b {
                    let here = Area {
                        x0: x,
                        x1: x + 1,
                        y0: y,
                        y1: y + 1,
                    };
                    let cell = &mut cells[y / CELL * cols + x];
                    *cell = Some(cell.map_or(here, |c| c.join(here)));
                }
            }
        }

        let mut areas = Vec::new();
        let mut stack = Vec::new();
        for start in 0..cells.len() {
            let Some(mut area) = cells[start].take() else {
                continue;
            };
            stack.push(start);
            while let Some(i) = stack.pop() {
                let (cx, cy) = (i % cols, i / cols);
                for ny in cy.saturating_sub(NEAR)..(cy + NEAR + 1).min(bands) {
                    for nx in cx.saturating_sub(NEAR)..(cx + NEAR + 1).min(cols) {
                        if let Some(cell) = cells[ny * cols + nx].take() {
                            area = area.join(cell);
                            stack.push(ny * cols + nx);
                        }
                    }
                }
            }
            areas.push(area);
        }

        // Umschließende Rechtecke können sich trotzdem berühren.
        let mut i = 0;
        while i < areas.len() {
            match (i + 1..areas.len()).find(|&j| areas[i].near(areas[j])) {
                Some(j) => {
                    areas[i] = areas[i].join(areas.swap_remove(j));
                    i = 0;
                }
                None => i += 1,
            }
        }

        let mut rects: Vec<Rect> = areas
            .into_iter()
            .map(|a| Rect {
                x: (a.x0 * CELL) as u32,
                y: a.y0 as u32,
                w: ((a.x1 * CELL).min(width) - a.x0 * CELL) as u32,
                h: (a.y1 - a.y0) as u32,
            })
            .collect();
        rects.sort_by_key(|r| (r.y, r.x));
        rects
    }
}

/// FNV-1a mit 128 Bit über Modus, Maße und Pixel. Im JSON und als `ETag`
/// 32 Hexzeichen.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameHash(pub u128);

impl fmt::Display for FrameHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl fmt::Debug for FrameHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FrameHash({self})")
    }
}

impl FromStr for FrameHash {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("32 Hexzeichen erwartet");
        }
        u128::from_str_radix(s, 16)
            .map(FrameHash)
            .map_err(|_| "32 Hexzeichen erwartet")
    }
}

impl Serialize for FrameHash {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for FrameHash {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(de::Error::custom)
    }
}

pub(crate) struct Fnv(pub u128);

impl Fnv {
    pub fn new() -> Self {
        Fnv(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d)
    }

    pub fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 =
                (self.0 ^ u128::from(b)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
        }
    }
}
