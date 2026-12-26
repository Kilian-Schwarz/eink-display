//! Reduction to panel levels: error diffusion for photos, nearest level for
//! graphics, regular patterns for gray areas.

use crate::inks::{settle, Inks, DARK, LIGHT};
use crate::tables::srgb_to_linear;
use crate::{Error, GrayImage, Panel, RgbImage};

/// Mask value for text, lines and solid areas: never dithered.
pub const GRAPHIC: u8 = 0;
/// Mask value for gray areas shown as a regular dot pattern.
pub const PATTERN: u8 = 255;

/// Dither method for photo pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dither {
    /// Best choice for the panel.
    #[default]
    Auto,
    /// Floyd-Steinberg, serpentine, threshold modulated with blue noise.
    FloydSteinberg,
    /// Sierra, serpentine, threshold modulated with blue noise.
    Sierra,
    /// Atkinson: more contrast, but loses detail in shadows and highlights.
    Atkinson,
    /// Blue-noise threshold matrix without error diffusion.
    BlueNoise,
}

/// Panel image: one level index per pixel, in the panel's driver order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Indexed {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Indexed {
    /// One gray byte per pixel for the preview (use with gray panels).
    pub fn preview_gray(&self, panel: &Panel) -> Vec<u8> {
        let table = self.table(panel);
        self.data.iter().map(|&i| table[i as usize][1]).collect()
    }

    /// Three bytes per pixel for the preview, works for every panel.
    pub fn preview_rgb(&self, panel: &Panel) -> Vec<u8> {
        let table = self.table(panel);
        self.data.iter().flat_map(|&i| table[i as usize]).collect()
    }

    fn table(&self, panel: &Panel) -> Vec<[u8; 3]> {
        (0..256).map(|i| panel.preview(i.min(panel.len() - 1))).collect()
    }
}

/// Linear light as fixed point; `ONE` is panel white.
const ONE: i32 = 1 << 16;

static BLUE_NOISE: &[u8; 4096] = include_bytes!("blue_noise_64.bin");

const BAYER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Threshold offset in -127..=128 from the blue-noise tile.
#[inline]
fn noise(x: usize, y: usize) -> i32 {
    i32::from(BLUE_NOISE[(y & 63) * 64 + (x & 63)]) - 127
}

struct Kernel {
    /// (dx for left-to-right rows, dy, weight)
    taps: &'static [(i32, usize, i32)],
    shift: u32,
}

const FLOYD_STEINBERG: Kernel =
    Kernel { taps: &[(1, 0, 7), (-1, 1, 3), (0, 1, 5), (1, 1, 1)], shift: 4 };
const ATKINSON: Kernel =
    Kernel { taps: &[(1, 0, 1), (2, 0, 1), (-1, 1, 1), (0, 1, 1), (1, 1, 1), (0, 2, 1)], shift: 3 };
const SIERRA: Kernel = Kernel {
    taps: &[
        (1, 0, 5),
        (2, 0, 3),
        (-2, 1, 2),
        (-1, 1, 4),
        (0, 1, 5),
        (1, 1, 4),
        (2, 1, 2),
        (-1, 2, 2),
        (0, 2, 3),
        (1, 2, 2),
    ],
    shift: 5,
};
/// Used by the matrix method: nothing is passed on.
const NONE: Kernel = Kernel { taps: &[], shift: 0 };

/// Strength of the threshold noise in 1/256 of the gap between two levels.
/// Sparse dots close to a level line up in rows without strong noise; between
/// two levels weak noise is enough and leaves fine detail intact.
struct Noise {
    sparse: i32,
    dense: i32,
}

fn method(dither: Dither) -> (Kernel, Noise) {
    match dither {
        Dither::Auto | Dither::FloydSteinberg => (FLOYD_STEINBERG, Noise { sparse: 136, dense: 40 }),
        Dither::Sierra => (SIERRA, Noise { sparse: 136, dense: 40 }),
        Dither::Atkinson => (ATKINSON, Noise { sparse: 40, dense: 40 }),
        Dither::BlueNoise => (NONE, Noise { sparse: 256, dense: 256 }),
    }
}

/// sRGB byte to the space in which dots add up.
fn mixing_table(panel: &Panel) -> [i32; 256] {
    std::array::from_fn(|i| mixing(panel, srgb_to_linear(i as f32 / 255.0)))
}

fn mixing(panel: &Panel, linear: f32) -> i32 {
    (linear.powf(1.0 / panel.dot_gain) * ONE as f32 + 0.5) as i32
}

/// Reduces a gray canvas to the levels of a gray panel.
///
/// `mask` has one byte per pixel: [`GRAPHIC`], [`PATTERN`] or 1..=254 as the
/// number of a photo. Dither error never crosses from one mask value to
/// another.
pub fn quantize_gray(
    image: &GrayImage,
    mask: &[u8],
    panel: &Panel,
    dither: Dither,
) -> Result<Indexed, Error> {
    if !panel.gray {
        return Err(Error::Panel);
    }
    let (w, h) = (image.width, image.height);
    if image.data.len() != w * h || mask.len() != w * h {
        return Err(Error::Size);
    }
    let table = mixing_table(panel);
    let levels: Vec<i32> = panel.linear.iter().map(|c| mixing(panel, c[0])).collect();
    let tones = table.map(|v| settled(&levels, v));
    let nearest: [u8; 256] = std::array::from_fn(|v| {
        let distance = |c: &[u8; 3]| (i32::from(c[1]) - v as i32).abs();
        // Ties go to the lighter level.
        (0..panel.len()).rev().min_by_key(|&i| distance(&panel.nominal[i])).unwrap_or(0) as u8
    });
    let (kernel, strength) = method(dither);

    let photo = Photo::new(&levels, &tones, &strength);
    let fast = matches!(dither, Dither::Auto | Dither::FloydSteinberg);

    let mut out = vec![0u8; w * h];
    let mut errors = Errors::<1>::new(w);
    for y in 0..h {
        let reverse = y % 2 == 1;
        let row = &image.data[y * w..(y + 1) * w];
        let regions = &mask[y * w..(y + 1) * w];
        let done = &mut out[y * w..(y + 1) * w];
        let mut used = false;
        // Stretches with the same mask value. Error never crosses their ends
        // within the row, so their order does not matter.
        let mut from = 0;
        for run in regions.chunk_by(|a, b| a == b) {
            let (region, to) = (run[0], from + run.len());
            match region {
                GRAPHIC => {
                    let pairs = done[from..to].iter_mut().zip(&row[from..to]);
                    pairs.for_each(|(o, &v)| *o = nearest[usize::from(v)]);
                }
                PATTERN => {
                    for x in from..to {
                        done[x] = pattern_level(&levels, table[usize::from(row[x])], x, y) as u8;
                    }
                }
                _ => {
                    used = true;
                    let whole = (from.saturating_sub(1), (to + 1).min(w));
                    let below = y + 1 < h
                        && mask[(y + 1) * w..][whole.0..whole.1].iter().all(|&m| m == region);
                    if fast && below {
                        errors.floyd_steinberg(&photo, row, done, from, to, y);
                    } else {
                        for i in 0..to - from {
                            let x = if reverse { to - 1 - i } else { from + i };
                            let (index, error) = photo.level(row[x], errors.get(x)[0], x, y);
                            errors.spread(&kernel, [error], x, y, reverse, |nx, ny| {
                                ny < h && mask[ny * w + nx] == region
                            });
                            done[x] = index;
                        }
                    }
                }
            }
            from = to;
        }
        errors.next_row(used);
    }
    Ok(Indexed { width: w, height: h, data: out })
}

/// Everything about a photo pixel that depends on its value alone.
struct Photo {
    tones: [i32; 256],
    /// Lower end of each pair of levels, its upper end and the middle.
    steps: Vec<(i32, i32, i32)>,
    /// Strength of the noise per pair of levels.
    reach: Vec<[i32; 256]>,
}

impl Photo {
    fn new(levels: &[i32], tones: &[i32; 256], strength: &Noise) -> Self {
        let pairs = || levels.windows(2).map(|p| (p[0], p[1]));
        let reach = |(low, high): (i32, i32)| {
            tones.map(|tone| {
                let gap = high - low;
                let distance = (tone - low).abs().min((tone - high).abs());
                // Exactly on a level the passed-on error alone never reaches the
                // threshold, so the area stays free of dots.
                if distance == 0 {
                    0
                } else {
                    (gap * strength.sparse - distance * 270).max(gap * strength.dense) >> 8
                }
            })
        };
        Photo {
            tones: *tones,
            steps: pairs().map(|(low, high)| (low, high, low + (high - low) / 2)).collect(),
            reach: pairs().map(reach).collect(),
        }
    }

    /// Level for a pixel and the error that is left.
    #[inline]
    fn level(&self, value: u8, error: i32, x: usize, y: usize) -> (u8, i32) {
        let value = usize::from(value);
        let v = (self.tones[value] + error).clamp(0, ONE);
        let mut low = 0;
        while low + 1 < self.steps.len() && v >= self.steps[low].1 {
            low += 1;
        }
        let (dark, light, middle) = self.steps[low];
        let threshold = middle + ((self.reach[low][value] * noise(x, y)) >> 8);
        if v >= threshold {
            (low as u8 + 1, v - light)
        } else {
            (low as u8, v - dark)
        }
    }
}

/// Moves tones close to a level onto it: a few lone dots in a white cloud or a
/// dark tree look like dirt, not like a shade.
fn settled(levels: &[i32], v: i32) -> i32 {
    let mut low = 0;
    while low + 2 < levels.len() && v >= levels[low + 1] {
        low += 1;
    }
    let gap = (levels[low + 1] - levels[low]) as f32;
    let share = (v - levels[low]) as f32 / gap;
    // A dark gray close to black: what counts is the light, not the share.
    let none = DARK.0.max(if low == 0 { 0.00085 * ONE as f32 / gap } else { 0.0 });
    let dark = (none, none * DARK.1 / DARK.0);
    let share = if share < 0.5 { settle(share, dark) } else { 1.0 - settle(1.0 - share, LIGHT) };
    levels[low] + (share * gap + 0.5) as i32
}

/// Regular 4x4 pattern between the two levels around `v`.
fn pattern_level(levels: &[i32], v: i32, x: usize, y: usize) -> usize {
    let mut low = 0;
    while low + 2 < levels.len() && v >= levels[low + 1] {
        low += 1;
    }
    let gap = levels[low + 1] - levels[low];
    let part = ((v - levels[low]) * 16 + gap / 2) / gap;
    // Dark grays keep at least one dot in 16, so they differ from black.
    let part = if part == 0 && (v - levels[low]) * 80 > gap { 1 } else { part };
    low + usize::from(part > BAYER[y & 3][x & 3])
}

/// Reduces an RGB canvas to the colors of a panel. The mask works as in
/// [`quantize_gray`]. Also accepts gray panels, but converts nothing: reduce
/// the canvas to gray first for best results.
pub fn quantize_rgb(
    image: &RgbImage,
    mask: &[u8],
    panel: &Panel,
    dither: Dither,
) -> Result<Indexed, Error> {
    let (w, h) = (image.width, image.height);
    if image.data.len() != w * h * 3 || mask.len() != w * h {
        return Err(Error::Size);
    }
    let table = mixing_table(panel);
    let colors: Vec<[i32; 3]> =
        panel.linear.iter().map(|c| c.map(|v| mixing(panel, v))).collect();
    let nearest = |v: [i32; 3], inks: u8| {
        let distance = |c: &[i32; 3]| -> i32 {
            (0..3).map(|k| (v[k] - c[k]) >> 4).map(|d| d * d).sum()
        };
        let allowed = (0..colors.len()).filter(|&i| i > 7 || inks >> i & 1 == 1);
        allowed.min_by_key(|&i| distance(&colors[i])).unwrap_or(0)
    };
    let one = ONE as f32;
    let shares = colors.iter().map(|c| c.map(|v| v as f32 / one)).collect::<Vec<_>>();
    let inks = Inks::new(panel, &shares, &table.map(|v| v as f32 / one));
    let (kernel, strength) = method(dither);

    let mut out = vec![0u8; w * h];
    let mut errors = Errors::<3>::new(w);
    for y in 0..h {
        let reverse = y % 2 == 1;
        for i in 0..w {
            let x = if reverse { w - 1 - i } else { i };
            let at = y * w + x;
            let px = [image.data[at * 3], image.data[at * 3 + 1], image.data[at * 3 + 2]];
            out[at] = match mask[at] {
                GRAPHIC => nearest_nominal(&panel.nominal, px),
                PATTERN if inks.is_some() => {
                    let rank = (BAYER[y & 3][x & 3] as f32 + 0.5) / 16.0;
                    let color = px.map(|v| table[usize::from(v)] as f32 / one);
                    inks.as_ref().map_or(0, |k| k.pattern(&k.mix(px, color), rank)) as u8
                }
                PATTERN => {
                    let offset = (BAYER[y & 3][x & 3] * 2 - 15) * (ONE / 32);
                    nearest(px.map(|v| table[v as usize] + offset), u8::MAX) as u8
                }
                region => {
                    let mut e = errors.get(x);
                    let mut color = px.map(|v| table[v as usize]);
                    let mut allowed = u8::MAX;
                    if let Some(inks) = &inks {
                        let mix = inks.mix(px, color.map(|v| v as f32 / one));
                        color = mix.color.map(|v| (v * one + 0.5) as i32);
                        allowed = mix.inks;
                        if inks.is_neutral(allowed) {
                            // Black and white cannot settle a tint from next door.
                            e = [(e[0] + e[1] + e[2]) / 3; 3];
                        }
                    }
                    let v: [i32; 3] = std::array::from_fn(|k| (color[k] + e[k]).clamp(0, ONE));
                    let offset = -noise(x, y) * (strength.sparse + strength.dense) / 4;
                    let index = nearest(v.map(|c| c + offset), allowed);
                    let error = std::array::from_fn(|k| v[k] - colors[index][k]);
                    errors.spread(&kernel, error, x, y, reverse, |nx, ny| {
                        ny < h && mask[ny * w + nx] == region
                    });
                    index as u8
                }
            };
        }
        errors.next_row(true);
    }
    Ok(Indexed { width: w, height: h, data: out })
}

fn nearest_nominal(colors: &[[u8; 3]], px: [u8; 3]) -> u8 {
    let distance = |c: &[u8; 3]| -> i32 {
        (0..3).map(|k| (i32::from(px[k]) - i32::from(c[k])).pow(2)).sum()
    };
    (0..colors.len()).min_by_key(|&i| distance(&colors[i])).unwrap_or(0) as u8
}

/// Rolling error buffer for the current and the next two rows.
struct Errors<const C: usize> {
    rows: [Vec<[i32; C]>; 3],
}

impl<const C: usize> Errors<C> {
    fn new(width: usize) -> Self {
        Errors { rows: std::array::from_fn(|_| vec![[0; C]; width]) }
    }

    #[inline]
    fn get(&self, x: usize) -> [i32; C] {
        self.rows[0][x]
    }

    #[inline]
    fn spread(
        &mut self,
        kernel: &Kernel,
        error: [i32; C],
        x: usize,
        y: usize,
        reverse: bool,
        allowed: impl Fn(usize, usize) -> bool,
    ) {
        for &(dx, dy, weight) in kernel.taps {
            let nx = x as i32 + if reverse { -dx } else { dx };
            if nx < 0 || nx as usize >= self.rows[0].len() || !allowed(nx as usize, y + dy) {
                continue;
            }
            let cell = &mut self.rows[dy][nx as usize];
            for c in 0..C {
                cell[c] += (error[c] * weight) >> kernel.shift;
            }
        }
    }

    /// `used`: the finished row held errors.
    fn next_row(&mut self, used: bool) {
        if used {
            self.rows[0].fill([0; C]);
        }
        self.rows.rotate_left(1);
    }
}

impl Errors<1> {
    /// Same result as [`Errors::spread`] with [`FLOYD_STEINBERG`] for a stretch
    /// whose neighbors below all belong to the same photo.
    fn floyd_steinberg(
        &mut self,
        photo: &Photo,
        row: &[u8],
        out: &mut [u8],
        from: usize,
        to: usize,
        y: usize,
    ) {
        let [here, below, _] = &mut self.rows;
        let width = below.len();
        let mut ahead = 0;
        let mut step = |x: usize, behind: usize, next: usize| {
            let (index, e) = photo.level(row[x], here[x][0] + ahead, x, y);
            out[x] = index;
            ahead = (e * 7) >> 4;
            if behind < width {
                below[behind][0] += (e * 3) >> 4;
            }
            below[x][0] += (e * 5) >> 4;
            if next < width {
                below[next][0] += e >> 4;
            }
        };
        // `wrapping_sub` turns the pixel left of the image into a large number.
        if y % 2 == 1 {
            (from..to).rev().for_each(|x| step(x, x + 1, x.wrapping_sub(1)));
        } else {
            (from..to).for_each(|x| step(x, x.wrapping_sub(1), x + 1));
        }
    }
}
