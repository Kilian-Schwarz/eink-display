//! PNG und JPEG lesen. Drehungen aus EXIF wendet schon der Browser beim
//! Hochladen an.

use std::collections::HashSet;
use std::fmt;
use std::io::Cursor;

use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

/// Größte Bildfläche, die dekodiert wird. Darüber reicht der Speicher des Pi
/// Zero nicht sicher.
pub const MAX_PIXELS: u64 = 24_000_000;

/// Bis zu so vielen Farben gilt ein Bild als Grafik.
const FEW_COLORS: usize = 32;

/// Bild in voller Größe, Transparenz auf Weiß gelegt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    /// 3 Bytes je Pixel.
    pub rgb: Vec<u8>,
    /// Transparent oder höchstens 32 Farben, also eher Logo als Foto.
    pub graphic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    /// Weder PNG noch JPEG.
    Unknown,
    Broken,
    TooLarge,
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ImageError::Unknown => "neither PNG nor JPEG",
            ImageError::Broken => "image file is damaged",
            ImageError::TooLarge => "image has too many pixels",
        })
    }
}

impl std::error::Error for ImageError {}

/// Breite, Höhe und MIME-Typ, ohne die Pixel zu lesen.
pub fn image_size(bytes: &[u8]) -> Result<(u32, u32, &'static str), ImageError> {
    if is_png(bytes) {
        let reader = png::Decoder::new(Cursor::new(bytes))
            .read_info()
            .map_err(|_| ImageError::Broken)?;
        let info = reader.info();
        Ok((info.width, info.height, "image/png"))
    } else if is_jpeg(bytes) {
        let mut d = JpegDecoder::new(ZCursor::new(bytes));
        d.decode_headers().map_err(|_| ImageError::Broken)?;
        let (w, h) = d.dimensions().ok_or(ImageError::Broken)?;
        Ok((w as u32, h as u32, "image/jpeg"))
    } else {
        Err(ImageError::Unknown)
    }
}

pub fn decode_image(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let (width, height, mime) = image_size(bytes)?;
    if width == 0 || height == 0 {
        return Err(ImageError::Broken);
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ImageError::TooLarge);
    }
    let (rgb, transparent) = if mime == "image/png" {
        decode_png(bytes)?
    } else {
        (decode_jpeg(bytes)?, false)
    };
    if rgb.len() != width as usize * height as usize * 3 {
        return Err(ImageError::Broken);
    }
    let graphic = transparent || few_colors(&rgb);
    Ok(Decoded {
        width,
        height,
        rgb,
        graphic,
    })
}

fn is_png(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn is_jpeg(b: &[u8]) -> bool {
    b.starts_with(&[0xff, 0xd8, 0xff])
}

fn decode_jpeg(bytes: &[u8]) -> Result<Vec<u8>, ImageError> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    JpegDecoder::new_with_options(ZCursor::new(bytes), options)
        .decode()
        .map_err(|_| ImageError::Broken)
}

fn decode_png(bytes: &[u8]) -> Result<(Vec<u8>, bool), ImageError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|_| ImageError::Broken)?;
    let size = reader.output_buffer_size().ok_or(ImageError::TooLarge)?;
    let mut buf = vec![0; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|_| ImageError::Broken)?;
    buf.truncate(info.buffer_size());

    let mut transparent = false;
    let mut on_white = |v: u8, a: u8| {
        transparent |= a < 255;
        let (v, a) = (u32::from(v), u32::from(a));
        ((v * a + 255 * (255 - a) + 127) / 255) as u8
    };
    let rgb = match info.color_type {
        png::ColorType::Rgb => buf,
        png::ColorType::Grayscale => buf.iter().flat_map(|&v| [v; 3]).collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [on_white(p[0], p[1]); 3])
            .collect(),
        png::ColorType::Rgba => {
            let mut out = Vec::with_capacity(buf.len() / 4 * 3);
            for p in buf.as_chunks::<4>().0 {
                out.extend([
                    on_white(p[0], p[3]),
                    on_white(p[1], p[3]),
                    on_white(p[2], p[3]),
                ]);
            }
            out
        }
        png::ColorType::Indexed => return Err(ImageError::Broken),
    };
    Ok((rgb, transparent))
}

/// Verkleinert mit einem Kastenfilter auf höchstens `max` Pixel Kantenlänge
/// und schreibt ein PNG. Kleinere Bilder behalten ihre Größe.
pub(crate) fn thumbnail(src: &Decoded, max: u32) -> Vec<u8> {
    let (w, h) = (src.width as usize, src.height as usize);
    let long = w.max(h);
    let limit = (max as usize).min(long);
    let (tw, th) = ((w * limit / long).max(1), (h * limit / long).max(1));
    let mut out = Vec::with_capacity(tw * th * 3);
    for ty in 0..th {
        let ys = ty * h / th..((ty + 1) * h).div_ceil(th);
        for tx in 0..tw {
            let xs = tx * w / tw..((tx + 1) * w).div_ceil(tw);
            let mut sum = [0u64; 3];
            for y in ys.clone() {
                let row = &src.rgb[(y * w + xs.start) * 3..(y * w + xs.end) * 3];
                for p in row.as_chunks::<3>().0 {
                    for (s, &v) in sum.iter_mut().zip(p) {
                        *s += u64::from(v);
                    }
                }
            }
            let n = (ys.len() * xs.len()) as u64;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, tw as u32, th as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(&out))
        .expect("PNG in den Speicher schreiben");
    bytes
}

/// Dreht ein Bild im Uhrzeigersinn um 90, 180 oder 270 Grad und gibt es als
/// PNG zurück. Für Vorschaubilder: `None`, wenn es nicht lesbar ist.
pub fn rotated_png(bytes: &[u8], degrees: u16) -> Option<Vec<u8>> {
    let src = decode_image(bytes).ok()?;
    let (w, h) = (src.width as usize, src.height as usize);
    let (tw, th) = if degrees % 180 == 90 { (h, w) } else { (w, h) };
    let mut rgb = vec![0; src.rgb.len()];
    for (i, p) in src.rgb.as_chunks::<3>().0.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        let (tx, ty) = match degrees % 360 {
            90 => (h - 1 - y, x),
            180 => (w - 1 - x, h - 1 - y),
            270 => (y, w - 1 - x),
            _ => (x, y),
        };
        rgb[(ty * tw + tx) * 3..][..3].copy_from_slice(p);
    }
    let turned = Decoded { width: tw as u32, height: th as u32, rgb, graphic: src.graphic };
    Some(thumbnail(&turned, turned.width.max(turned.height)))
}

fn few_colors(rgb: &[u8]) -> bool {
    let mut seen = HashSet::new();
    let mut last = None;
    for p in rgb.as_chunks::<3>().0 {
        if last != Some(p) {
            last = Some(p);
            if seen.insert(p) && seen.len() > FEW_COLORS {
                return false;
            }
        }
    }
    true
}
