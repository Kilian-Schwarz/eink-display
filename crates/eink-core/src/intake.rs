//! Aufnahme eines Bilds: höchstens [`EDGE`] Punkte lang, richtig herum, ohne
//! Standort und so klein gepackt, wie es dem Panel nichts ausmacht.
//!
//! Fotos werden JPEG, Zeichnungen, Schrift und Transparenz bleiben PNG. Was
//! schon passt, wird nicht neu gerechnet, nur von Zusatzangaben befreit.

use std::collections::HashMap;
use std::io::Cursor;

use jiff::civil::DateTime;
use jiff::tz::{Offset, TimeZone};
use jiff::Timestamp;

use crate::decode::{decode_image, image_size, thumbnail, Decoded, ImageError};

/// Wie `EDGE` in `prepare.js`: doppelte Breite des Displays, also Reserve für
/// enge Ausschnitte.
pub const EDGE: u32 = 1600;
const THUMB: u32 = 300;
const QUALITY: u8 = 90;
/// So viel Speicher darf das Dekodieren kosten. Der Dienst hat 150 MB, das
/// Gerät 512 MB.
const MAX_MEMORY: u64 = 90 << 20;
/// Byte je Pixel, ab denen ein JPEG unnötig fein gespeichert ist.
const DENSE: f64 = 0.8;

/// Ein aufgenommenes Bild.
#[derive(Clone, Debug)]
pub struct Intake {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
    pub thumb: Vec<u8>,
    pub taken: Option<Taken>,
    /// Im Mittel sehr dunkel.
    pub dark: bool,
}

/// Aufnahmezeit laut Kamera, oft ohne Zeitzone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    pub time: DateTime,
    pub offset: Option<Offset>,
}

impl Taken {
    /// Ohne eigene Angabe gilt die Zeitzone des Rahmens.
    pub fn at(self, zone: &str) -> Option<Timestamp> {
        let zone = match self.offset {
            Some(o) => TimeZone::fixed(o),
            None => TimeZone::get(zone).or_else(|_| TimeZone::get("Europe/Berlin")).ok()?,
        };
        Some(self.time.to_zoned(zone).ok()?.timestamp())
    }
}

/// Wie [`decode_image`], aber mit der Speichergrenze des Hochladens; große PNG
/// kommen gleich verkleinert an.
pub(crate) fn decode_small(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let (w, h, mime) = image_size(bytes)?;
    if mime == "image/png" {
        return read_png(bytes).map(|(image, _)| image);
    }
    if memory(bytes, w, h) > MAX_MEMORY {
        return Err(ImageError::TooLarge);
    }
    decode_image(bytes)
}

pub fn intake(bytes: Vec<u8>) -> Result<Intake, ImageError> {
    let (w, h, mime) = image_size(&bytes)?;
    if w == 0 || h == 0 {
        return Err(ImageError::Broken);
    }
    let exif = if mime == "image/jpeg" { read_exif(&bytes) } else { Exif::default() };
    if mime == "image/png" {
        let (image, alpha) = read_png(&bytes)?;
        let shrunk = image.width.max(image.height) < w.max(h);
        return Ok(finish_png(&bytes, image, alpha, shrunk));
    }
    if memory(&bytes, w, h) > MAX_MEMORY {
        return Err(ImageError::TooLarge);
    }
    let mut image = decode_image(&bytes)?;
    let turned = exif.orientation > 1;
    let shrunk = w.max(h) > EDGE;
    if shrunk || turned {
        // Das Original wird hier nicht mehr gebraucht.
        drop(bytes);
        image = turn(shrink(image), exif.orientation);
        let new = jpeg(&image)?;
        return Ok(done(new, "image/jpeg", &image, exif.taken));
    }
    let plain = strip_jpeg(&bytes).unwrap_or(bytes);
    if plain.len() as f64 > f64::from(w) * f64::from(h) * DENSE {
        let new = jpeg(&image)?;
        if new.len() * 5 < plain.len() * 4 {
            return Ok(done(new, "image/jpeg", &image, exif.taken));
        }
    }
    Ok(done(plain, "image/jpeg", &image, exif.taken))
}

/// Ob ein Bild im Bestand seitlich liegt. Der Rahmen zeigte es bisher so, also
/// darf es niemand still drehen.
pub fn is_turned(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8]) && read_exif(bytes).orientation > 1
}

fn done(bytes: Vec<u8>, mime: &'static str, image: &Decoded, taken: Option<Taken>) -> Intake {
    let sum: u64 = image
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| (u64::from(p[0]) * 299 + u64::from(p[1]) * 587 + u64::from(p[2]) * 114) / 1000)
        .sum();
    Intake {
        bytes,
        mime,
        width: image.width,
        height: image.height,
        thumb: thumbnail(image, THUMB),
        taken,
        dark: sum / (u64::from(image.width) * u64::from(image.height)) < 60,
    }
}

fn shrink(image: Decoded) -> Decoded {
    let (w, h) = target(image.width, image.height);
    let Ok(view) = eink_image::RgbView::new(
        &image.rgb,
        image.width as usize,
        [0, 0, image.width as usize, image.height as usize],
    ) else {
        return image;
    };
    match eink_image::resize(view, w as usize, h as usize) {
        Ok(r) if (w, h) != (image.width, image.height) => {
            Decoded { width: w, height: h, rgb: r.data, graphic: image.graphic }
        }
        _ => image,
    }
}

fn target(w: u32, h: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= EDGE {
        return (w, h);
    }
    let scale = |v: u32| ((u64::from(v) * u64::from(EDGE) + u64::from(long) / 2) / u64::from(long)).max(1) as u32;
    (scale(w), scale(h))
}

/// Dreht und spiegelt nach der EXIF-Angabe 2..=8.
fn turn(src: Decoded, orientation: u16) -> Decoded {
    if !(2..=8).contains(&orientation) {
        return src;
    }
    let (w, h) = (src.width as usize, src.height as usize);
    let (tw, th) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut rgb = Vec::with_capacity(src.rgb.len());
    for y in 0..th {
        for x in 0..tw {
            let (sx, sy) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            rgb.extend_from_slice(&src.rgb[(sy * w + sx) * 3..][..3]);
        }
    }
    Decoded { width: tw as u32, height: th as u32, rgb, graphic: src.graphic }
}

fn jpeg(image: &Decoded) -> Result<Vec<u8>, ImageError> {
    let mut out = Vec::new();
    let mut e = jpeg_encoder::Encoder::new(&mut out, QUALITY);
    e.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    e.set_optimized_huffman_tables(true);
    let size = |v: u32| u16::try_from(v).map_err(|_| ImageError::TooLarge);
    e.encode(&image.rgb, size(image.width)?, size(image.height)?, jpeg_encoder::ColorType::Rgb)
        .map_err(|_| ImageError::Broken)?;
    Ok(out)
}

/// Geschätzter Bedarf beim Dekodieren eines JPEG. Progressive Bilder halten
/// alle Koeffizienten im Speicher.
fn memory(bytes: &[u8], w: u32, h: u32) -> u64 {
    let mut each = 3.0;
    for (marker, data) in segments(bytes) {
        if marker == 0xc2 && data.len() > 6 {
            let parts: Vec<(f64, f64)> = data[6..]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|c| (f64::from(c[1] >> 4), f64::from(c[1] & 15)))
                .collect();
            let most = |f: fn(&(f64, f64)) -> f64| parts.iter().map(f).fold(1.0, f64::max);
            let area = most(|p| p.0) * most(|p| p.1);
            each += 2.0 * parts.iter().map(|p| p.0 * p.1 / area).sum::<f64>();
        }
    }
    (f64::from(w) * f64::from(h) * each) as u64 + bytes.len() as u64
}

// --- PNG ---

/// Liest zeilenweise und verkleinert große Bilder dabei, damit nie das ganze
/// Original im Speicher liegt. Zweiter Wert: Farben mit Deckkraft, falls das
/// Bild durchsichtige Stellen hat.
fn read_png(bytes: &[u8]) -> Result<(Decoded, Option<Vec<u8>>), ImageError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|_| ImageError::Broken)?;
    let (w, h) = (reader.info().width, reader.info().height);
    let interlaced = reader.info().interlaced;
    let (color, _) = reader.output_color_type();
    let n = color.samples();
    if interlaced && u64::from(w) * u64::from(h) * n as u64 > MAX_MEMORY / 2 {
        return Err(ImageError::TooLarge);
    }
    if u64::from(w) * u64::from(h) > 200_000_000 {
        return Err(ImageError::TooLarge);
    }
    let (w, h) = (w as usize, h as usize);
    // Ganzzahlig vorab, sodass noch mindestens die Zielgröße übrig bleibt.
    let k = (w.max(h) / EDGE as usize).max(1);
    let (bw, bh) = (w.div_ceil(k), h.div_ceil(k));
    let mut rgba = Vec::with_capacity(bw * bh * 4);
    let mut sums = vec![[0u32; 5]; bw];
    let whole = if interlaced {
        let size = reader.output_buffer_size().ok_or(ImageError::TooLarge)?;
        let mut buf = vec![0; size];
        reader.next_frame(&mut buf).map_err(|_| ImageError::Broken)?;
        Some(buf)
    } else {
        None
    };
    let mut clear = false;
    for y in 0..h {
        let row;
        let line: &[u8] = match &whole {
            Some(all) => &all[y * w * n..][..w * n],
            None => {
                row = reader.next_row().map_err(|_| ImageError::Broken)?.ok_or(ImageError::Broken)?;
                &row.data()[..w * n]
            }
        };
        for (x, p) in line.chunks_exact(n).enumerate() {
            let (c, a) = match *p {
                [v] => ([v; 3], 255),
                [v, a] => ([v; 3], a),
                [r, g, b] => ([r, g, b], 255),
                [r, g, b, a] => ([r, g, b], a),
                _ => return Err(ImageError::Broken),
            };
            clear |= a < 255;
            let s = &mut sums[x / k];
            for (s, v) in s.iter_mut().zip(c) {
                // Nach Deckkraft gewichtet, sonst bluten unsichtbare Farben ein.
                *s += u32::from(v) * u32::from(a);
            }
            s[3] += u32::from(a);
            s[4] += 1;
        }
        if (y + 1) % k == 0 || y + 1 == h {
            for s in &mut sums {
                let a = s[3].max(1);
                rgba.extend([s[0], s[1], s[2]].map(|v| ((v + a / 2) / a) as u8));
                rgba.push(((s[3] + s[4] / 2) / s[4]) as u8);
                *s = [0; 5];
            }
        }
    }
    drop(whole);
    if !clear {
        let rgb = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        drop(rgba);
        let image = Decoded { width: bw as u32, height: bh as u32, rgb, graphic: false };
        return Ok((shrink(image), None));
    }
    let (tw, th) = target(bw as u32, bh as u32);
    let rgba = average(&rgba, (bw, bh), (tw as usize, th as usize));
    let rgb = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]].map(|v| on_white(v, p[3])))
        .collect();
    Ok((Decoded { width: tw, height: th, rgb, graphic: true }, Some(rgba)))
}

fn on_white(v: u8, a: u8) -> u8 {
    let (v, a) = (u32::from(v), u32::from(a));
    ((v * a + 255 * (255 - a) + 127) / 255) as u8
}

/// Kastenfilter für Bilder mit Deckkraft.
fn average(src: &[u8], (w, h): (usize, usize), (tw, th): (usize, usize)) -> Vec<u8> {
    if (w, h) == (tw, th) {
        return src.to_vec();
    }
    let mut out = Vec::with_capacity(tw * th * 4);
    for ty in 0..th {
        for tx in 0..tw {
            let (mut c, mut a, mut n) = ([0u32; 3], 0u32, 0u32);
            for y in ty * h / th..((ty + 1) * h).div_ceil(th) {
                for p in src[(y * w + tx * w / tw) * 4..(y * w + ((tx + 1) * w).div_ceil(tw)) * 4].as_chunks::<4>().0 {
                    for (c, &v) in c.iter_mut().zip(p) {
                        *c += u32::from(v) * u32::from(p[3]);
                    }
                    a += u32::from(p[3]);
                    n += 1;
                }
            }
            out.extend(c.map(|v| ((v + a / 2) / a.max(1)) as u8));
            out.push(((a + n / 2) / n) as u8);
        }
    }
    out
}

fn finish_png(old: &[u8], image: Decoded, alpha: Option<Vec<u8>>, shrunk: bool) -> Intake {
    let (w, h) = (image.width, image.height);
    let keep = |new: Vec<u8>| {
        // Unverändert groß: das Original gewinnt, wenn es schon kleiner ist.
        let old = (!shrunk).then(|| strip_png(old)).flatten();
        match old {
            Some(old) if old.len() <= new.len() => old,
            _ => new,
        }
    };
    if let Some(rgba) = alpha {
        let new = keep(encode_png(w, h, png::ColorType::Rgba, png::BitDepth::Eight, None, &rgba));
        return done(new, "image/png", &image, None);
    }
    if let Some(new) = few_colors_png(&image) {
        return done(keep(new), "image/png", &image, None);
    }
    let photo = jpeg(&image).ok();
    // Flächen und Kanten: verlustfrei, solange es nicht ausufert.
    if photo.is_none() || flat(&image) > 0.5 {
        let new = keep(encode_png(w, h, png::ColorType::Rgb, png::BitDepth::Eight, None, &image.rgb));
        if photo.as_ref().is_none_or(|p| new.len() <= p.len() * 3) {
            return done(new, "image/png", &image, None);
        }
    }
    done(photo.unwrap_or_default(), "image/jpeg", &image, None)
}

/// Anteil gleicher Nachbarn: hoch bei Zeichnungen, niedrig bei Fotos.
fn flat(image: &Decoded) -> f64 {
    let px = image.rgb.as_chunks::<3>().0;
    let same = px.windows(2).filter(|p| p[0] == p[1]).count();
    same as f64 / px.len() as f64
}

/// Bis 256 Farben: Palette mit so wenigen Bits wie möglich.
fn few_colors_png(image: &Decoded) -> Option<Vec<u8>> {
    let mut index: HashMap<[u8; 3], u8> = HashMap::new();
    let mut palette = Vec::new();
    let mut pixels = Vec::with_capacity(image.rgb.len() / 3);
    for p in image.rgb.as_chunks::<3>().0 {
        let i = match index.get(p) {
            Some(&i) => i,
            None => {
                let i = u8::try_from(index.len()).ok()?;
                index.insert(*p, i);
                palette.extend(p);
                i
            }
        };
        pixels.push(i);
    }
    let (depth, bits) = match index.len() {
        ..=2 => (png::BitDepth::One, 1),
        3..=4 => (png::BitDepth::Two, 2),
        5..=16 => (png::BitDepth::Four, 4),
        _ => (png::BitDepth::Eight, 8),
    };
    let packed: Vec<u8> = pixels
        .chunks(image.width as usize)
        .flat_map(|row| {
            row.chunks(8 / bits).map(move |group| {
                group.iter().enumerate().fold(0, |b, (i, v)| b | v << (8 - bits * (i + 1)))
            })
        })
        .collect();
    Some(encode_png(image.width, image.height, png::ColorType::Indexed, depth, Some(palette), &packed))
}

fn encode_png(
    w: u32,
    h: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    palette: Option<Vec<u8>>,
    data: &[u8],
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(color);
    e.set_depth(depth);
    e.set_compression(png::Compression::High);
    e.set_filter(if palette.is_some() { png::Filter::NoFilter } else { png::Filter::Adaptive });
    if let Some(p) = palette {
        e.set_palette(p);
    }
    e.write_header()
        .and_then(|mut w| w.write_image_data(data))
        .expect("PNG in den Speicher schreiben");
    out
}

/// Nur die Teile, die zum Bild gehören; Texte und EXIF können Ort und Namen
/// enthalten.
fn strip_png(bytes: &[u8]) -> Option<Vec<u8>> {
    const KEEP: [&[u8; 4]; 9] =
        [b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND", b"gAMA", b"cHRM", b"sRGB", b"iCCP"];
    let mut out = bytes.get(..8)?.to_vec();
    let mut at = 8;
    loop {
        let len = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        let whole = bytes.get(at..at.checked_add(len)?.checked_add(12)?)?;
        let kind = &whole[4..8];
        if KEEP.iter().any(|k| *k == kind) {
            out.extend(whole);
        }
        if kind == b"IEND" {
            return Some(out);
        }
        at += whole.len();
    }
}

// --- JPEG ---

/// Die Abschnitte vor den Bilddaten.
fn segments(bytes: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut at = 2;
    std::iter::from_fn(move || {
        while bytes.get(at) == Some(&0xff) && bytes.get(at + 1) == Some(&0xff) {
            at += 1;
        }
        if bytes.get(at) != Some(&0xff) {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        let len = usize::from(u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]));
        let data = bytes.get(at + 4..at + 2 + len)?;
        at += 2 + len;
        Some((marker, data))
    })
}

/// Entfernt EXIF, XMP, Kommentare und alles hinter dem Bild (Vorschaubilder,
/// kurze Filme). Die Bilddaten bleiben Byte für Byte.
fn strip_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0xff, 0xd8];
    let mut at = 2;
    loop {
        while bytes.get(at) == Some(&0xff) && bytes.get(at + 1) == Some(&0xff) {
            at += 1;
        }
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        if marker == 0xd9 {
            out.extend([0xff, 0xd9]);
            return Some(out);
        }
        let len = usize::from(u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]));
        let segment = bytes.get(at..at + 2 + len)?;
        let icc = marker == 0xe2 && segment.get(4..).is_some_and(|d| d.starts_with(b"ICC_PROFILE"));
        // APP0 (JFIF) und APP14 (Adobe) sagen, wie die Farben zu lesen sind.
        let keep = !matches!(marker, 0xe1..=0xed | 0xef | 0xfe) || icc;
        if keep {
            out.extend(segment);
        }
        at += segment.len();
        if marker == 0xda {
            let from = at;
            while !(bytes.get(at) == Some(&0xff)
                && !matches!(bytes.get(at + 1)?, 0 | 0xd0..=0xd7 | 0xff))
            {
                if at >= bytes.len() {
                    return None;
                }
                at += 1;
            }
            out.extend(&bytes[from..at]);
        }
    }
}

struct Exif {
    orientation: u16,
    taken: Option<Taken>,
}

impl Default for Exif {
    fn default() -> Self {
        Exif { orientation: 1, taken: None }
    }
}

/// Beschädigte Angaben halten das Foto nicht auf.
fn read_exif(bytes: &[u8]) -> Exif {
    segments(bytes)
        .find_map(|(m, d)| (m == 0xe1).then(|| d.strip_prefix(b"Exif\0\0"))?)
        .map(parse_exif)
        .unwrap_or_default()
}

fn parse_exif(t: &[u8]) -> Exif {
    let little = t.starts_with(b"II");
    let u16_at = |o: usize| {
        let b = t.get(o..o.checked_add(2)?)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let u32_at = |o: usize| {
        let b = t.get(o..o.checked_add(4)?)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize)
    };
    // Stelle des Eintrags mit dieser Nummer.
    let find = |dir: Option<usize>, tag: u16| {
        let dir = dir?;
        let n = usize::from(u16_at(dir)?);
        (0..n).map(|i| dir + 2 + i * 12).find(|&e| u16_at(e) == Some(tag))
    };
    let text = |entry: Option<usize>| {
        let e = entry?;
        let len = u32_at(e + 4)?;
        let from = if len > 4 { u32_at(e + 8)? } else { e + 8 };
        std::str::from_utf8(t.get(from..from.checked_add(len)?)?).ok()
    };
    let first = u32_at(4);
    let sub = find(first, 0x8769).and_then(|e| u32_at(e + 8));
    let when = text(find(sub, 0x9003)).or_else(|| text(find(first, 0x0132)));
    let time = when.and_then(|w| {
        let w = w.trim_end_matches('\0');
        DateTime::strptime("%Y:%m:%d %H:%M:%S", w).ok().filter(|t| t.year() > 1970)
    });
    let offset = text(find(sub, 0x9011)).and_then(|o| {
        let o = o.trim_end_matches('\0');
        let (h, m) = o.get(1..)?.split_once(':')?;
        let s = (h.parse::<i32>().ok()? * 60 + m.parse::<i32>().ok()?) * 60;
        Offset::from_seconds(if o.starts_with('-') { -s } else { s }).ok()
    });
    Exif {
        orientation: find(first, 0x0112).and_then(|e| u16_at(e + 8)).unwrap_or(1),
        taken: time.map(|time| Taken { time, offset }),
    }
}
