//! Fotos und Grafiken: Ausschnitt, Tonwerte, Zwischenspeicher.

use std::cell::OnceCell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use eink_core::{AdjustProps, Decoded, MediaView, PanelMode, PanelProfile, PhotoKey, ALBUM_ALL};
use eink_image::{prepare_gray, prepare_rgb, resize, Adjust, RgbView, GRAPHIC};

use crate::canvas::{image_panel, luma, Area, Canvas};
use crate::paint::Pivot;

/// Obergrenze für aufbereitete Bilder im Speicher.
const CACHE_BYTES: usize = 2 << 20;

/// Fassung der Aufbereitung. Neu zählen, wenn dasselbe Foto anders aussehen
/// soll: Dann entstehen auch abgelegte Bilder neu.
const LOOK: u8 = 2;

static CACHE: Mutex<VecDeque<(String, Arc<Ready>)>> = Mutex::new(VecDeque::new());

/// Aufbereitetes Bild in Zielgröße, noch ohne Raster.
struct Ready {
    /// Lage in der Box.
    area: Area,
    data: Vec<u8>,
    graphic: bool,
}

impl Ready {
    /// Lage (4x i32), Grafik ja/nein, Pixel.
    fn pack(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17 + self.data.len());
        for v in [self.area.x, self.area.y, self.area.w, self.area.h] {
            out.extend(v.to_le_bytes());
        }
        out.push(u8::from(self.graphic));
        out.extend_from_slice(&self.data);
        out
    }

    /// `None`, wenn die Ablage beschädigt ist.
    fn unpack(bytes: &[u8], channels: usize) -> Option<Self> {
        let (head, data) = bytes.split_at_checked(17)?;
        let v = |i: usize| i32::from_le_bytes(std::array::from_fn(|k| head[i * 4 + k]));
        let area = Area { x: v(0), y: v(1), w: v(2), h: v(3) };
        let size = |n: i32| usize::try_from(n).ok();
        let pixels = size(area.w)?.checked_mul(size(area.h)?)?.checked_mul(channels)?;
        (pixels == data.len() && head[16] <= 1)
            .then(|| Ready { area, data: data.to_vec(), graphic: head[16] == 1 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Cover,
    Contain,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Auto,
    Photo,
    Graphic,
}

pub struct Spec {
    pub scale: Scale,
    /// Grad im Uhrzeigersinn, vor allem anderen: 0, 90, 180 oder 270.
    pub rotate: u16,
    /// Ausschnitt x, y, b, h in Pixeln des gedrehten Bilds.
    pub crop: Option<[f64; 4]>,
    pub focus: (f64, f64),
    pub adjust: AdjustProps,
    pub sort: Sort,
    /// 0 bis 255.
    pub opacity: u32,
}

/// Bilder eines Renderlaufs.
pub struct Pictures<'a> {
    pub media: &'a dyn MediaView,
    pub panel: &'a PanelProfile,
    all: OnceCell<Vec<PhotoKey>>,
}

impl<'a> Pictures<'a> {
    pub fn new(media: &'a dyn MediaView, panel: &'a PanelProfile) -> Self {
        Pictures { media, panel, all: OnceCell::new() }
    }

    /// Zeichnet `name` in die Box; `false`, wenn es das Bild nicht gibt.
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        name: &str,
        pivot: Pivot,
        size: (i32, i32),
        spec: &Spec,
    ) -> bool {
        let (w, h) = (size.0.clamp(1, 8192), size.1.clamp(1, 8192));
        // Ungedreht reicht der sichtbare Teil: schneller, und die Tonwerte
        // richten sich nach dem, was man sieht.
        let c = canvas.clip();
        let full = Area { x: 0, y: 0, w, h };
        let seen = if pivot.is_upright() {
            Area { x: c.x - pivot.x, y: c.y - pivot.y, ..c }
                .intersect(Area { x: 0, y: 0, w, h })
        } else if full.pixels() > 4 * c.pixels() {
            full.intersect(pivot.window(c))
        } else {
            full
        };
        if seen.is_empty() {
            return true;
        }
        let Some(ready) = self.ready(name, (w, h), seen, spec) else { return false };
        let channels = if canvas.mode() == PanelMode::Color6 { 3 } else { 1 };
        let mask = if ready.graphic { GRAPHIC } else { canvas.photo_number() };
        let area = ready.area;
        let (rw, rh) = (area.w as usize, area.h as usize);
        canvas.add_picture(pivot.bounds(area));
        if pivot.is_upright() {
            for y in 0..rh {
                if spec.opacity == 255 {
                    let row = &ready.data[y * rw * channels..(y + 1) * rw * channels];
                    canvas.picture_row(pivot.x + area.x, pivot.y + area.y + y as i32, row, mask);
                    continue;
                }
                for x in 0..rw {
                    let at = (y * rw + x) * channels;
                    canvas.picture_pixel(
                        pivot.x + area.x + x as i32,
                        pivot.y + area.y + y as i32,
                        &ready.data[at..at + channels],
                        spec.opacity,
                        mask,
                    );
                }
            }
            return true;
        }
        let out = pivot.bounds(area).intersect(canvas.clip());
        for y in out.y..out.y + out.h {
            for x in out.x..out.x + out.w {
                let (u, v) = pivot.back(x as f32 + 0.5, y as f32 + 0.5);
                let (u, v) = (u - area.x as f32, v - area.y as f32);
                if u < 0.0 || v < 0.0 || u >= rw as f32 || v >= rh as f32 {
                    continue;
                }
                let px = sample(&ready.data, (rw, rh), channels, u - 0.5, v - 0.5);
                canvas.picture_pixel(x, y, &px[..channels], spec.opacity, mask);
            }
        }
        true
    }

    fn ready(
        &self,
        name: &str,
        size: (i32, i32),
        seen: Area,
        spec: &Spec,
    ) -> Option<Arc<Ready>> {
        // Ohne Stempel und Hochladezeit wäre ein ausgetauschtes Bild nicht zu
        // erkennen, dann gibt es keinen Zwischenspeicher.
        let stamp = self.media.stamp(name).map(|s| s.to_string()).or_else(|| {
            let all = self.all.get_or_init(|| self.media.album(ALBUM_ALL));
            all.iter().find(|k| k.name == name).map(|k| k.uploaded_at.to_string())
        });
        let key = stamp.map(|stamp| {
            format!(
                "{LOOK}|{name}|{stamp}|{size:?}|{seen:?}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
                spec.rotate,
                spec.scale,
                spec.crop,
                spec.focus,
                spec.adjust,
                spec.sort,
                self.panel.mode,
                self.panel.gray_levels,
            )
        });
        if let Some(key) = &key {
            let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(at) = cache.iter().position(|(k, _)| k == key) {
                let hit = cache.remove(at)?;
                let ready = hit.1.clone();
                cache.push_front(hit);
                return Some(ready);
            }
        }
        let channels = if self.panel.mode == PanelMode::Color6 { 3 } else { 1 };
        let kept = key.as_ref().and_then(|k| Ready::unpack(&self.media.prepared(k)?, channels));
        let ready = Arc::new(match kept {
            Some(r) => r,
            None => {
                let r = prepare(&*self.media.image(name)?, size, seen, spec, self.panel)?;
                if let Some(key) = &key {
                    self.media.keep_prepared(key, &r.pack());
                }
                r
            }
        });
        if let Some(key) = key.filter(|_| ready.data.len() <= CACHE_BYTES) {
            let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
            cache.push_front((key, ready.clone()));
            let mut total = 0;
            cache.retain(|(_, r)| {
                total += r.data.len();
                total <= CACHE_BYTES
            });
        }
        Some(ready)
    }
}

fn prepare(
    img: &Decoded,
    (w, h): (i32, i32),
    seen: Area,
    spec: &Spec,
    panel: &PanelProfile,
) -> Option<Ready> {
    let (iw, ih) = match spec.rotate {
        90 | 270 => (f64::from(img.height), f64::from(img.width)),
        _ => (f64::from(img.width), f64::from(img.height)),
    };
    let (bw, bh) = (f64::from(w), f64::from(h));
    // Quelle: Ausschnitt x, y, b, h im gedrehten Bild.
    let mut src = [0.0, 0.0, iw, ih];
    if let Some([x, y, cw, ch]) = spec.crop {
        let (x, y) = (x.clamp(0.0, iw - 1.0), y.clamp(0.0, ih - 1.0));
        src = [x, y, cw.clamp(1.0, iw - x), ch.clamp(1.0, ih - y)];
    }
    let mut area = Area { x: 0, y: 0, w, h };
    match spec.scale {
        Scale::Stretch => {}
        Scale::Cover => src = cover((iw, ih), src, bw / bh, spec.focus),
        Scale::Contain => {
            let k = (bw / src[2]).min(bh / src[3]);
            area.w = ((src[2] * k).round() as i32).clamp(1, w);
            area.h = ((src[3] * k).round() as i32).clamp(1, h);
            area.x = (w - area.w) / 2;
            area.y = (h - area.h) / 2;
        }
    }
    let cut = area.intersect(seen);
    if cut.is_empty() {
        return Some(Ready { area: Area::default(), data: Vec::new(), graphic: true });
    }
    let (kx, ky) = (src[2] / f64::from(area.w), src[3] / f64::from(area.h));
    let span = |start: f64, k: f64, from: i32, len: i32, full: f64| {
        let a = (start + f64::from(from) * k).round().clamp(0.0, full - 1.0);
        let b = (start + f64::from(from + len) * k).round().clamp(a + 1.0, full);
        (a as usize, (b - a) as usize)
    };
    let (x, cw) = span(src[0], kx, cut.x - area.x, cut.w, iw);
    let (y, ch) = span(src[1], ky, cut.y - area.y, cut.h, ih);
    // Erst verkleinern, dann drehen: weniger Pixel und keine Kopie des Originals.
    let part = unturned(img, spec.rotate, [x, y, cw, ch])?;
    let (tw, th) = match spec.rotate {
        90 | 270 => (cut.h as usize, cut.w as usize),
        _ => (cut.w as usize, cut.h as usize),
    };
    let graphic = match spec.sort {
        Sort::Auto => img.graphic,
        s => s == Sort::Graphic,
    };
    let color = panel.mode == PanelMode::Color6;
    let look = image_panel(panel);
    let a = spec.adjust;
    let adjust = Adjust {
        auto: a.auto,
        brightness: a.brightness,
        contrast: a.contrast,
        sharpness: a.sharpness,
        lift: a.lift,
    };
    let data = if graphic {
        let out = resize(part, tw, th).ok()?.data;
        if color {
            out
        } else {
            out.as_chunks::<3>().0.iter().map(|&p| luma(p)).collect()
        }
    } else if color {
        prepare_rgb(part, tw, th, &adjust, &look).ok()?.data
    } else {
        prepare_gray(part, tw, th, &adjust, &look).ok()?.data
    };
    let data = turned(data, tw, spec.rotate, if color { 3 } else { 1 });
    Some(Ready { area: cut, data, graphic })
}

/// Größter Ausschnitt von `src` im Verhältnis `aspect`, den Fokuspunkt möglichst
/// in der Mitte. Ohne eigenen Ausschnitt dasselbe wie `crop.js` der Oberfläche,
/// sonst stimmt deren Sofortvorschau nicht.
fn cover(full: (f64, f64), src: [f64; 4], aspect: f64, focus: (f64, f64)) -> [f64; 4] {
    let [x, y, w, h] = src;
    let (cw, ch) = if w / h > aspect { (h * aspect, h) } else { (w, w / aspect) };
    let at = |middle: f64, start: f64, len: f64, cut: f64| {
        (middle - cut / 2.0).min(start + len - cut).max(start)
    };
    [at(focus.0 * full.0, x, w, cw), at(focus.1 * full.1, y, h, ch), cw, ch]
}

/// Teil des Originals, der nach der Drehung `rect` ergibt.
fn unturned(img: &Decoded, rotate: u16, rect: [usize; 4]) -> Option<RgbView<'_>> {
    let (iw, ih) = (img.width as usize, img.height as usize);
    let [x, y, w, h] = rect;
    let rect = match rotate {
        90 => [y, ih.checked_sub(x + w)?, h, w],
        180 => [iw.checked_sub(x + w)?, ih.checked_sub(y + h)?, w, h],
        270 => [iw.checked_sub(y + h)?, x, h, w],
        _ => rect,
    };
    RgbView::new(&img.rgb, iw, rect).ok()
}

/// Dreht ein Bild der Breite `w` im Uhrzeigersinn.
fn turned(data: Vec<u8>, w: usize, rotate: u16, channels: usize) -> Vec<u8> {
    let h = data.len() / channels / w;
    let (tw, th) = if matches!(rotate, 90 | 270) { (h, w) } else { (w, h) };
    if rotate == 0 {
        return data;
    }
    let mut out = Vec::with_capacity(data.len());
    for y in 0..th {
        for x in 0..tw {
            let (sx, sy) = match rotate {
                90 => (y, h - 1 - x),
                180 => (w - 1 - x, h - 1 - y),
                _ => (w - 1 - y, x),
            };
            out.extend_from_slice(&data[(sy * w + sx) * channels..][..channels]);
        }
    }
    out
}

/// Bilinear, am Rand wiederholt.
fn sample(data: &[u8], (w, h): (usize, usize), channels: usize, u: f32, v: f32) -> [u8; 3] {
    let (u, v) = (u.clamp(0.0, (w - 1) as f32), v.clamp(0.0, (h - 1) as f32));
    let (x, y) = (u as usize, v as usize);
    let (fx, fy) = (u - x as f32, v - y as f32);
    let (x1, y1) = ((x + 1).min(w - 1), (y + 1).min(h - 1));
    std::array::from_fn(|c| {
        if c >= channels {
            return 0;
        }
        let at = |x: usize, y: usize| f32::from(data[(y * w + x) * channels + c]);
        let top = at(x, y) * (1.0 - fx) + at(x1, y) * fx;
        let bottom = at(x, y1) * (1.0 - fx) + at(x1, y1) * fx;
        (top * (1.0 - fy) + bottom * fy + 0.5) as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        image: (f64, f64),
        #[serde(rename = "box")]
        room: (f64, f64),
        focus: Option<(f64, f64)>,
        crop: [f64; 4],
    }

    /// Werte aus `tests/data/crop.mjs`, gerechnet mit dem Code der Oberfläche.
    #[test]
    fn cover_matches_the_browser() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../tests/data/crop.json")).unwrap();
        assert!(cases.len() >= 100);
        for c in cases {
            let full = [0.0, 0.0, c.image.0, c.image.1];
            let focus = c.focus.unwrap_or((0.5, 0.5));
            let got = cover(c.image, full, c.room.0 / c.room.1, focus);
            let near = got.iter().zip(c.crop).all(|(a, b)| (a - b).abs() < 1e-6);
            assert!(near, "{:?} in {:?}, {focus:?}: {got:?} statt {:?}", c.image, c.room, c.crop);
        }
    }

    #[test]
    fn turning_the_part_equals_a_part_of_the_turned() {
        let (w, h) = (7u32, 5u32);
        let rgb: Vec<u8> = (0..w * h).flat_map(|i| [i as u8, 0, 0]).collect();
        let img = Decoded { width: w, height: h, rgb: rgb.clone(), graphic: false };
        for rotate in [0, 90, 180, 270] {
            let whole = turned(rgb.clone(), w as usize, rotate, 3);
            let full = if rotate % 180 == 90 { h } else { w } as usize;
            // Links oben steht nach 90 Grad im Uhrzeigersinn, was links unten war.
            let corner = [0, 28, 34, 6][usize::from(rotate / 90)];
            assert_eq!(whole[0], corner, "{rotate}");
            let rect = [1, 2, 3, 2];
            let part = unturned(&img, rotate, rect).unwrap();
            let size = if rotate % 180 == 90 { (2, 3) } else { (3, 2) };
            let part = turned(resize(part, size.0, size.1).unwrap().data, size.0, rotate, 3);
            for (i, p) in part.chunks(3).enumerate() {
                let (x, y) = (1 + i % 3, 2 + i / 3);
                assert!(p[0].abs_diff(whole[(y * full + x) * 3]) <= 1, "{rotate} {i}");
            }
        }
    }
}
