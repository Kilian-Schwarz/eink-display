//! Photo preparation: scaling, automatic tone curve, local contrast, sharpening.

use crate::resize::{gray_of, resize_linear};
use crate::tables::{linear_to_srgb, srgb_to_linear, Encode, FULL};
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
/// The brightest parts are stretched up to here. Going all the way to white
/// would burn out skies and bright faces.
const HIGHLIGHT: f32 = 0.96;
/// Brightness the subject should reach at least (the one number to turn if
/// photos look too dark or too bright on the panel), and the one above which
/// the whole photo counts as very bright.
const SUBJECT_LOW: f32 = 0.63;
const SUBJECT_HIGH: f32 = 0.75;
/// Dots of black and white look darker on the panel than their share of white:
/// 50 % white dots reach about 35 % of the paper white on the epd7in5_V2
/// (Yule-Nielsen factor, measured on a photographed test chart, 1.3 to 1.8).
/// With four grays the measured levels already contain it.
const DOT_GAIN: f32 = 1.0;
const DOT_GAIN_MONO: f32 = 1.5;

/// Local contrast: gain for detail, and the contrast (as variance) up to which
/// a structure counts as detail.
#[derive(Clone, Copy)]
struct Local {
    detail: f32,
    eps: f32,
}

const LOCAL: Local = Local { detail: 1.35, eps: 0.02 };
/// Black-and-white dither swallows far more detail, faces need the extra help.
const LOCAL_MONO: Local = Local { detail: 1.6, eps: 0.035 };

/// Side of the cells in which a photo is measured, in pixels.
const STEP: usize = 4;

/// Mean and variance per cell, 1.0 is white.
struct Cells {
    w: usize,
    h: usize,
    mean: Vec<f32>,
    var: Vec<f32>,
}

impl Cells {
    fn new(plane: &[i16], w: usize, h: usize) -> Self {
        let (sw, sh) = (w.div_ceil(STEP), h.div_ceil(STEP));
        let mut mean = Vec::with_capacity(sw * sh);
        let mut var = Vec::with_capacity(sw * sh);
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
                let m = s as f32 / (n as f32 * one);
                mean.push(m);
                var.push((q as f32 * 16.0 / (n as f32 * one * one) - m * m).max(0.0));
            }
        }
        Cells { w: sw, h: sh, mean, var }
    }
}

/// Smooth step from 0 at `a` to 1 at `b`.
fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What the automatic mode does to a photo.
struct Tone {
    black: f32,
    stretch: f32,
    /// Below 1 lifts the subject.
    gamma: f32,
    /// Tones well below stay black, so that lifting does not wash out hair and
    /// dark clothes.
    toe: f32,
    dot_gain: f32,
    /// 0..=1, how much the shadows consist of noise.
    noise: f32,
    /// 0..=1, 0 for drawings, codes and screenshots, which stay as they are.
    strength: f32,
}

impl Tone {
    /// Strictly rising, so dark areas never end up brighter than light ones.
    fn curve(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        let shadow = x * x / (x * x + self.toe * self.toe);
        let lifted = if self.gamma < 1.0 {
            // Towards the highlights back to the identity, otherwise bright
            // faces wash out.
            x + shadow * (1.0 - 0.7 * x * x) * (x.powf(self.gamma) - x)
        } else {
            x.powf(self.gamma)
        };
        let dots = linear_to_srgb(srgb_to_linear(lifted).powf(1.0 / self.dot_gain));
        lifted + shadow * (dots - lifted)
    }
}

fn analyse(plane: &[i16], cells: &Cells, lift: u8, dot_gain: f32) -> Tone {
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
    let strength = 1.0 - drawing(&hist, plane.len(), cells);
    let noise = shadow_noise(cells);

    let (low, mut high) = (percentile(0.005), percentile(0.995));
    // Small but bright lights: a night, not an underexposed photo.
    let lights = percentile(0.999);
    high += (lights - high) * step(0.6, 0.85, lights) * (1.0 - step(0.25, 0.5, high));
    let white = high.max(HIGHLIGHT);
    // Noise is stretched along, so it sets a limit of its own.
    let most = (0.03 / noise.max(0.001)).clamp(1.3, MAX_STRETCH);
    let mut stretch = (white / (high - low).max(0.01)).clamp(1.0, most);
    // If the stretch is limited, keep the image centered in its own range.
    let mut black = ((low + high - white / stretch) / 2.0).clamp(0.0, 1.0 - 1.0 / stretch);
    // A subject against the light needs its darkest tones, a deeper black would
    // only take away what the curve then has to bring back.
    let (key, bright) = subject(cells, black, stretch);
    black *= step(0.08, 0.3, key).max(1.0 - step(0.25, 0.5, bright));
    stretch = stretch.min((white / (high - black).max(0.01)).max(1.0));
    stretch = 1.0 + (stretch - 1.0) * strength;
    black *= strength;

    let (key, bright) = subject(cells, black, stretch);
    let key = key.clamp(0.03, 0.97);
    let target = key.clamp(SUBJECT_LOW, SUBJECT_HIGH);
    // Not all the way: 0.9 keeps some of the mood.
    let gamma = (target.ln() / key.ln()).powf(0.9 * f32::from(lift.min(100)) / 50.0);
    Tone {
        black,
        stretch,
        gamma: 1.0 + (gamma.clamp(0.5, 1.15) - 1.0) * strength,
        // Against a bright background even near black can be the subject.
        toe: (0.16 * (1.0 - step(0.25, 0.5, bright))).max(0.02),
        dot_gain: 1.0 + (dot_gain - 1.0) * strength,
        noise: step(0.012, 0.03, noise * stretch),
        strength,
    }
}

/// 0..=1, whether this is a drawing, code or screenshot saved as a photo: two
/// tones cover most of it and the rest is hard edges instead of texture.
fn drawing(hist: &[u32; 1024], pixels: usize, cells: &Cells) -> f32 {
    let active = cells.var.iter().filter(|&&v| v > 3e-5).count();
    if active * 50 < cells.var.len() {
        return 0.0;
    }
    let hard = cells.var.iter().filter(|&&v| v > 1e-2).count() as f32 / active as f32;
    let mut coarse: Vec<u32> = hist.chunks(16).map(|c| c.iter().sum()).collect();
    let mut tones = 0;
    for _ in 0..2 {
        let around = |i: usize| i.saturating_sub(1)..(i + 2).min(64);
        let sum = |i: usize| coarse[around(i)].iter().sum::<u32>();
        let top = (0..64).max_by_key(|&i| sum(i)).unwrap_or(0);
        tones += sum(top);
        coarse[around(top)].fill(0);
    }
    step(0.35, 0.5, hard) * step(0.5, 0.65, tones as f32 / pixels as f32)
}

/// Standard deviation in the calmest of the dark cells.
fn shadow_noise(cells: &Cells) -> f32 {
    let dark = cells.mean.iter().zip(&cells.var).filter(|(&m, _)| m < 0.35);
    let mut var: Vec<f32> = dark.map(|(_, &v)| v).collect();
    if var.len() * 30 < cells.var.len() {
        return 0.0;
    }
    let at = var.len() / 5;
    var.select_nth_unstable_by(at, f32::total_cmp).1.sqrt()
}

/// Brightness of the subject after stretching, and the share of bright cells.
///
/// The middle counts more than the corners. Skies and white or black backdrops
/// hardly count, they would hide a face in the shade.
fn subject(cells: &Cells, black: f32, stretch: f32) -> (f32, f32) {
    let level = |m: f32| ((m - black) * stretch).clamp(0.0, 1.0);
    let bright = cells.mean.iter().filter(|&&m| level(m) > 0.75).count();
    let bright = bright as f32 / cells.mean.len() as f32;
    // Black hair, clothes and night skies are meant to be dark, unless the
    // scene is so bright that they are probably backlit.
    let dark_weight = 0.15 + 0.85 * step(0.25, 0.5, bright);
    let (mut sum, mut total) = (0.0, 0.0);
    let rows = cells.mean.chunks_exact(cells.w).zip(cells.var.chunks_exact(cells.w));
    for (y, (means, vars)) in rows.enumerate() {
        let dy = (y as f32 + 0.5) / cells.h as f32 - 0.5;
        for (x, (&m, &var)) in means.iter().zip(vars).enumerate() {
            let dx = (x as f32 + 0.5) / cells.w as f32 - 0.5;
            let m = level(m);
            let mut weight = (1.15 - 1.76 * (dx * dx + dy * dy)).clamp(0.3, 1.0);
            weight *= 1.0 - 0.9 * step(0.62, 0.9, m);
            weight *= dark_weight + (1.0 - dark_weight) * step(0.06, 0.2, m);
            if var < 2e-5 {
                weight *= (1.0 - step(0.9, 0.96, m)) * step(0.02, 0.06, m);
            }
            sum += weight * m;
            total += weight;
        }
    }
    // Nothing but backdrop: leave it alone.
    (if total > 0.0 { sum / total } else { 0.6 }, bright)
}

fn enhance(plane: &mut [i16], w: usize, h: usize, adjust: &Adjust, panel: &Panel) {
    let mut crisp = 1.0;
    if adjust.auto {
        let (dot_gain, local) =
            if panel.len() == 2 { (DOT_GAIN_MONO, LOCAL_MONO) } else { (DOT_GAIN, LOCAL) };
        let cells = Cells::new(plane, w, h);
        let tone = analyse(plane, &cells, adjust.lift, dot_gain);
        if tone.strength > 0.0 {
            let (black, stretch) = (fixed(tone.black), (tone.stretch * 4096.0) as i32);
            for v in plane.iter_mut() {
                *v = short(((i32::from(*v) - black) * stretch) >> 12);
            }
            local_tone(plane, w, cells, &tone, local);
        }
        crisp = tone.strength * (1.0 - 0.6 * tone.noise);
    }
    if adjust.brightness != 0 || adjust.contrast != 0 {
        manual_curve(plane, adjust);
    }
    let sharpness = f32::from(adjust.sharpness.clamp(-100, 100)) / 100.0;
    // Up to twice as weak, but only 1.6 times as strong: beyond, grain wins.
    let factor = 1.0 + sharpness * if sharpness > 0.0 { 0.6 } else { 1.0 };
    let amount = match (adjust.auto, panel.len()) {
        (false, _) => sharpness.max(0.0) * 1.2,
        (true, 2) => 1.1 * crisp * factor,
        (true, _) => 0.45 * crisp * factor,
    };
    if amount > 0.0 {
        sharpen(plane, w, h, amount);
    }
}

fn manual_curve(plane: &mut [i16], adjust: &Adjust) {
    // The ends of the sliders must still give a usable picture.
    const REACH: f32 = 0.7;
    let gamma = (-REACH * f32::from(adjust.brightness.clamp(-100, 100)) / 100.0).exp2();
    let slope = (REACH * f32::from(adjust.contrast.clamp(-100, 100)) / 100.0).exp2();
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
fn local_tone(plane: &mut [i16], w: usize, cells: Cells, tone: &Tone, local: Local) {
    let curve = Curve::new(FULL, |x| tone.curve(x));
    // Detail follows the slope of the curve, within limits: never weaker than
    // the original, never so strong that grain takes over. Noisy shadows are
    // the exception, there it is held back.
    const GAIN: i32 = 1 << 12;
    let gain = Curve::new(GAIN, |x| {
        let x = x.clamp(0.01, 0.99);
        let slope = ((tone.curve(x + 0.01) - tone.curve(x - 0.01)) / 0.02).clamp(1.0, 2.0);
        let noise = tone.noise * (1.0 - step(0.25, 0.5, x));
        let detail = 1.0 + (slope * local.detail - 1.0) * tone.strength;
        detail * (1.0 - noise) + 0.7 * noise
    });

    // The stretch is linear, so the cells can follow without a second pass.
    let Cells { w: sw, h: sh, mean, var } = cells;
    let h = plane.len() / w;
    let mean: Vec<f32> = mean.iter().map(|m| (m - tone.black) * tone.stretch).collect();
    let square = var.iter().zip(&mean).map(|(v, m)| v * tone.stretch * tone.stretch + m * m);
    let (mut square, mut mean): (Vec<f32>, _) = (square.collect(), mean);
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
            let new = curve.get(base) + (((value - base) * gain.get(base)) >> 12);
            // Light areas must not glow where they touch dark ones.
            let most = curve.get(value) + FULL / 200 + (FULL - value.min(FULL)) / 8;
            *v = soft_clip(new.min(most)) as i16;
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
