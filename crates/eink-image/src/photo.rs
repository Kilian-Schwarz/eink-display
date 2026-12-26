//! Photo preparation: scaling, automatic tone curve, local contrast, sharpening.

use crate::resize::{gray_of, resize_linear};
use crate::tables::{Encode, FULL};
use crate::{Error, GrayImage, Panel, RgbImage, RgbView};

/// User-facing photo settings. `Adjust::default()` is the automatic mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adjust {
    /// Automatic tone curve, local contrast and sharpening. With `false` only
    /// the explicit settings below apply.
    pub auto: bool,
    /// -100..=100, 0 is neutral.
    pub brightness: i8,
    /// -100..=100, 0 is neutral.
    pub contrast: i8,
    /// -100..=100, 0 is neutral (auto: matched to the panel, -100 turns it off).
    pub sharpness: i8,
    /// 0..=100, how strongly auto mode corrects the midtones of dark (or very
    /// bright) photos. 50 is the default, 0 keeps the original mood.
    pub lift: u8,
}

impl Default for Adjust {
    fn default() -> Self {
        Adjust { auto: true, brightness: 0, contrast: 0, sharpness: 0, lift: 50 }
    }
}

impl Adjust {
    /// Scale only, leave the tones as they are.
    pub fn original() -> Self {
        Adjust { auto: false, ..Self::default() }
    }
}

/// Scales `src` to `width` x `height` and prepares it for a gray panel.
///
/// The whole input is stretched to the target size; crop first for a "cover"
/// fit. Flatten transparency before calling.
pub fn prepare_gray<'a>(
    src: impl Into<RgbView<'a>>,
    width: usize,
    height: usize,
    adjust: &Adjust,
    panel: &Panel,
) -> Result<GrayImage, Error> {
    check(width, height)?;
    let encode = Encode::new();
    let mut plane = Vec::with_capacity(width * height);
    resize_linear::<1>(src.into(), width, height, |_, row| {
        plane.extend(row.iter().map(|&v| encode.get(v)));
    });
    enhance(&mut plane, width, height, adjust, panel);
    let data = plane.iter().map(|&v| to_byte(i32::from(v))).collect();
    Ok(GrayImage { width, height, data })
}

/// Like [`prepare_gray`] for color panels.
pub fn prepare_rgb<'a>(
    src: impl Into<RgbView<'a>>,
    width: usize,
    height: usize,
    adjust: &Adjust,
    panel: &Panel,
) -> Result<RgbImage, Error> {
    check(width, height)?;
    let encode = Encode::new();
    let mut rgb: Vec<[i16; 3]> = Vec::with_capacity(width * height);
    let mut before = Vec::with_capacity(width * height);
    resize_linear::<3>(src.into(), width, height, |_, row| {
        for p in row.as_chunks::<3>().0 {
            before.push(encode.get(gray_of(p)));
            rgb.push(p.map(|v| encode.get(v)));
        }
    });
    let mut after = before.clone();
    enhance(&mut after, width, height, adjust, panel);
    // Inks are paler than the source, hence a little extra saturation.
    let saturation = if adjust.auto { 1.15 } else { 1.0 };
    let mut data = Vec::with_capacity(rgb.len() * 3);
    for ((p, &y0), &y1) in rgb.iter().zip(&before).zip(&after) {
        let (y0, y1) = (f32::from(y0), f32::from(y1));
        let gain = (y1 / y0.max(0.004 * FULL as f32)).min(2.5) * saturation;
        data.extend(p.map(|v| to_byte((y1 + (f32::from(v) - y0) * gain) as i32)));
    }
    Ok(RgbImage { width, height, data })
}

/// Plain high-quality scaling for icons and other non-photo images.
pub fn resize<'a>(
    src: impl Into<RgbView<'a>>,
    width: usize,
    height: usize,
) -> Result<RgbImage, Error> {
    check(width, height)?;
    let encode = Encode::new();
    let mut data = Vec::with_capacity(width * height * 3);
    resize_linear::<3>(src.into(), width, height, |_, row| {
        data.extend(row.iter().map(|&v| to_byte(i32::from(encode.get(v)))));
    });
    Ok(RgbImage { width, height, data })
}

fn check(width: usize, height: usize) -> Result<(), Error> {
    // Panels are far below this; it keeps size arithmetic from overflowing.
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return Err(Error::Size);
    }
    Ok(())
}

fn to_byte(v: i32) -> u8 {
    ((v.clamp(0, FULL) * 255 + FULL / 2) >> 14) as u8
}

/// `v` as fixed point, 1.0 is [`FULL`].
fn fixed(v: f32) -> i32 {
    (v * FULL as f32).round() as i32
}

/// Largest stretch of the tonal range; more would only amplify noise.
const MAX_STRETCH: f32 = 2.6;
/// Midtones between these limits count as well exposed and stay untouched.
/// With only black and white, dark areas consist of a few scattered dots that
/// cannot carry any detail, so the lower limit is higher there.
const MID_LOW: f32 = 0.42;
const MID_LOW_MONO: f32 = 0.60;
const MID_HIGH: f32 = 0.72;

/// Local contrast: gain for detail, and the contrast (as variance) up to which
/// a structure counts as detail.
#[derive(Clone, Copy)]
struct Local {
    detail: f32,
    eps: f32,
}

const LOCAL: Local = Local { detail: 1.4, eps: 0.02 };
/// Black-and-white dither swallows far more detail, faces need the extra help.
const LOCAL_MONO: Local = Local { detail: 1.7, eps: 0.035 };

struct Tone {
    black: f32,
    stretch: f32,
    gamma: f32,
}

fn analyse(plane: &[i16], lift: u8, mid_low: f32) -> Tone {
    const BINS: usize = 1024;
    let mut hist = [0u32; BINS];
    for &v in plane {
        hist[((i32::from(v).clamp(0, FULL) * (BINS as i32 - 1)) >> 14) as usize] += 1;
    }
    let percentile = |p: f32| {
        let limit = (plane.len() as f32 * p) as u32;
        let mut sum = 0;
        for (i, &n) in hist.iter().enumerate() {
            sum += n;
            if sum > limit {
                return i as f32 / (BINS - 1) as f32;
            }
        }
        1.0
    };
    let (low, high) = (percentile(0.005), percentile(0.995));
    let range = (high - low).clamp(1.0 / MAX_STRETCH, 1.0);
    // If the stretch is limited, keep the image centered in its own range.
    let black = ((low + high - range) / 2.0).clamp(0.0, 1.0 - range);
    let stretch = 1.0 / range;

    let sum: i64 = plane.iter().map(|&v| i64::from(v)).sum();
    let mean = sum as f32 / plane.len() as f32 / FULL as f32;
    let key = ((0.6 * percentile(0.5) + 0.4 * mean - black) * stretch).clamp(0.02, 0.98);
    let target = key.clamp(mid_low, MID_HIGH);
    // Going the full way would turn night into day; 0.8 keeps some mood.
    let gamma = (target.ln() / key.ln()).powf(0.8 * f32::from(lift.min(100)) / 50.0);
    Tone { black, stretch, gamma: gamma.clamp(0.35, 1.8) }
}

fn enhance(plane: &mut [i16], w: usize, h: usize, adjust: &Adjust, panel: &Panel) {
    if adjust.auto {
        let (mid_low, local) =
            if panel.len() == 2 { (MID_LOW_MONO, LOCAL_MONO) } else { (MID_LOW, LOCAL) };
        let tone = analyse(plane, adjust.lift, mid_low);
        let (black, stretch) = (fixed(tone.black), (tone.stretch * 4096.0) as i32);
        for v in plane.iter_mut() {
            *v = short(((i32::from(*v) - black) * stretch) >> 12);
        }
        local_tone(plane, w, h, tone.gamma, local);
    }
    if adjust.brightness != 0 || adjust.contrast != 0 {
        manual_curve(plane, adjust);
    }
    let sharpness = f32::from(adjust.sharpness.clamp(-100, 100)) / 100.0;
    let amount = match (adjust.auto, panel.len()) {
        (false, _) => sharpness.max(0.0) * 1.5,
        (true, 2) => 1.1 * (1.0 + sharpness),
        (true, _) => 0.45 * (1.0 + sharpness),
    };
    if amount > 0.0 {
        sharpen(plane, w, h, amount);
    }
}

fn manual_curve(plane: &mut [i16], adjust: &Adjust) {
    let gamma = (-f32::from(adjust.brightness.clamp(-100, 100)) / 100.0).exp2();
    let slope = (f32::from(adjust.contrast.clamp(-100, 100)) / 100.0).exp2();
    let curve = Curve::new(FULL, |x| {
            let x = x.powf(gamma);
            // Symmetric S-curve: keeps black, middle and white in place.
            let half = |t: f32| 0.5 * (2.0 * t).powf(slope);
            if slope < 1.0 {
                0.5 + (x - 0.5) * slope
            } else if x < 0.5 {
                half(x)
            } else {
                1.0 - half(1.0 - x)
            }
        });
    plane.iter_mut().for_each(|v| *v = curve.get(i32::from(*v)) as i16);
}

/// Function over 0..=1 in 256 steps with linear interpolation.
struct Curve([i16; 258]);

impl Curve {
    fn new(one: i32, f: impl Fn(f32) -> f32) -> Self {
        let at = |i: usize| (f((i as f32 / 256.0).min(1.0)) * one as f32).round() as i16;
        Curve(std::array::from_fn(at))
    }

    #[inline]
    fn get(&self, v: i32) -> i32 {
        let v = v.clamp(0, FULL);
        let i = (v >> 6) as usize;
        let (a, b) = (i32::from(self.0[i]), i32::from(self.0[i + 1]));
        a + (((b - a) * (v & 63)) >> 6)
    }
}

#[inline]
fn short(v: i32) -> i16 {
    v.clamp(-0x8000, 0x7fff) as i16
}

/// Applies the midtone curve to an edge-preserving base layer (fast guided
/// filter) and puts the fine detail back at least at its original strength,
/// so that a lifted background does not flatten faces and fabric.
fn local_tone(plane: &mut [i16], w: usize, h: usize, gamma: f32, local: Local) {
    const STEP: usize = 4;
    const HIGHLIGHTS: f32 = 0.7;

    // Lifting is aimed at shadows and midtones. Towards the highlights the
    // curve returns to the identity, otherwise bright faces wash out.
    let tone = |x: f32| {
        let keep = if gamma < 1.0 { HIGHLIGHTS * x * x } else { 0.0 };
        x.powf(gamma) * (1.0 - keep) + x * keep
    };
    let curve = Curve::new(FULL, tone);
    // Detail follows the slope of the curve, within limits: never weaker than
    // the original, never so strong that shadow noise takes over.
    const GAIN: i32 = 1 << 12;
    let gain = Curve::new(GAIN, |x| {
        let x = x.clamp(0.01, 0.99);
        local.detail * ((tone(x + 0.01) - tone(x - 0.01)) / 0.02).clamp(1.0, 2.2)
    });

    let (sw, sh) = (w.div_ceil(STEP), h.div_ceil(STEP));
    let mut mean = vec![0f32; sw * sh];
    let mut square = vec![0f32; sw * sh];
    for sy in 0..sh {
        for sx in 0..sw {
            let (mut s, mut q, mut n) = (0i32, 0i32, 0i32);
            for y in sy * STEP..((sy + 1) * STEP).min(h) {
                for &v in &plane[y * w + sx * STEP..y * w + ((sx + 1) * STEP).min(w)] {
                    let v = i32::from(v);
                    s += v;
                    q += (v >> 2) * (v >> 2); // 16 of them stay below 2^31
                    n += 1;
                }
            }
            let one = FULL as f32;
            mean[sy * sw + sx] = s as f32 / (n as f32 * one);
            square[sy * sw + sx] = q as f32 * 16.0 / (n as f32 * one * one);
        }
    }
    let radius = (w.min(h) / (STEP * 18)).max(1);
    let mut scratch = vec![0f32; sw * sh];
    box_blur(&mut mean, &mut scratch, sw, sh, radius);
    box_blur(&mut square, &mut scratch, sw, sh, radius);
    // Guided filter coefficients: base = a * v + b.
    let (mut a, mut b) = (square, mean);
    for (a, b) in a.iter_mut().zip(b.iter_mut()) {
        let variance = (*a - *b * *b).max(0.0);
        *a = variance / (variance + local.eps);
        *b *= 1.0 - *a;
    }
    box_blur(&mut a, &mut scratch, sw, sh, radius);
    box_blur(&mut b, &mut scratch, sw, sh, radius);

    let base: Vec<(i32, i32)> = a.iter().zip(&b).map(|(&a, &b)| (fixed(a), fixed(b))).collect();

    // Between the cells, with weights in eighths; they are exact for STEP 4.
    let position = |i: usize, n: usize| {
        let p = (2 * i as i32 + 1 - STEP as i32).clamp(0, (n as i32 - 1) * 8);
        let lo = (p >> 3) as usize;
        (lo, (lo + 1).min(n - 1), p & 7)
    };
    let columns: Vec<_> = (0..w).map(|x| position(x, sw)).collect();
    let mut rows = vec![(0, 0); sw];
    for (y, line) in plane.chunks_exact_mut(w).enumerate() {
        let (y0, y1, fy) = position(y, sh);
        for (x, r) in rows.iter_mut().enumerate() {
            let (p, q) = (base[y0 * sw + x], base[y1 * sw + x]);
            *r = (p.0 * 8 + (q.0 - p.0) * fy, p.1 * 8 + (q.1 - p.1) * fy);
        }
        for (v, &(x0, x1, fx)) in line.iter_mut().zip(&columns) {
            let (l, r) = (rows[x0], rows[x1]);
            let a = (l.0 * 8 + (r.0 - l.0) * fx) >> 6;
            let b = (l.1 * 8 + (r.1 - l.1) * fx) >> 6;
            let value = i32::from(*v);
            let base = ((a * value) >> 14) + b;
            *v = soft_clip(curve.get(base) + (((value - base) * gain.get(base)) >> 12)) as i16;
        }
    }
}

/// Bends values above 0.9 towards 1 instead of cutting them off. White itself
/// ends up close enough to panel white to stay free of dots.
#[inline]
fn soft_clip(v: i32) -> i32 {
    const KNEE: i32 = FULL / 10 * 9;
    const WIDTH: i32 = FULL * 14 / 100;
    if v <= KNEE {
        return v.max(0);
    }
    let t = ((v - KNEE).min(WIDTH) << 14) / WIDTH;
    KNEE + (((FULL - KNEE) * ((t * (2 * FULL - t)) >> 14)) >> 14)
}

/// Unsharp mask with a 3x3 binomial kernel. The change per pixel is limited,
/// which avoids visible halos along hard edges.
fn sharpen(plane: &mut [i16], w: usize, h: usize, amount: f32) {
    const LIMIT: i32 = FULL * 14 / 100;
    let amount = (amount * 256.0).round() as i32;
    let blur_row = |src: &[i16], out: &mut [i32]| {
        let at = |x: usize| i32::from(src[x]);
        out[0] = 3 * at(0) + at(1.min(w - 1));
        out[w - 1] = at(w.saturating_sub(2)) + 3 * at(w - 1);
        for (o, s) in out[1..].iter_mut().zip(src.windows(3)) {
            *o = i32::from(s[0]) + 2 * i32::from(s[1]) + i32::from(s[2]);
        }
    };
    let mut above = vec![0; w];
    blur_row(&plane[..w], &mut above);
    let mut here = above.clone();
    let mut below = vec![0; w];
    for y in 0..h {
        let next = (y + 1).min(h - 1);
        if next == y {
            below.copy_from_slice(&here);
        } else {
            blur_row(&plane[next * w..(next + 1) * w], &mut below);
        }
        let rows = above.iter().zip(&here).zip(&below);
        for (v, ((a, m), b)) in plane[y * w..(y + 1) * w].iter_mut().zip(rows) {
            let value = i32::from(*v);
            // Sixteenths of the difference to the blurred value.
            let edge = (((value * 16 - (a + 2 * m + b)) >> 2) * amount) >> 10;
            *v = (value + edge.clamp(-LIMIT, LIMIT)).clamp(0, FULL) as i16;
        }
        std::mem::swap(&mut above, &mut here);
        std::mem::swap(&mut here, &mut below);
    }
}

/// Box blur with edge clamping by shrinking windows, two running-sum passes.
fn box_blur(data: &mut [f32], tmp: &mut [f32], w: usize, h: usize, r: usize) {
    blur_lines(data, tmp, w, h, r);
    blur_lines(tmp, data, h, w, r);
}

/// Blurs along rows and writes the transposed result.
fn blur_lines(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    for (y, row) in src.chunks_exact(w).enumerate() {
        let mut sum: f32 = row[..r.min(w)].iter().sum();
        let mut count = r.min(w);
        for x in 0..w {
            if x + r < w {
                sum += row[x + r];
                count += 1;
            }
            if x > r {
                sum -= row[x - r - 1];
                count -= 1;
            }
            dst[x * h + y] = sum / count as f32;
        }
    }
}
