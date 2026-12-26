//! Resampling in linear light: Catmull-Rom widened to the scale factor, with
//! an integer box average in front for strong reductions.

use crate::tables::linear_table;
use crate::RgbView;

/// Weights for the linear channels when reducing to gray. Red and blue count
/// slightly more than in Rec. 709 because saturated colors look brighter than
/// their luminance (Helmholtz-Kohlrausch); a deep blue sky would otherwise
/// collapse to black.
const GRAY: [f32; 3] = [0.26, 0.63, 0.11];

/// Keeps the sums of a cell within `u32`.
const MAX_CELL: usize = 128;

/// Weights with 14 fractional bits, they add up to exactly 1.
struct Tap {
    first: usize,
    weights: Vec<i32>,
}

const UNIT: i32 = 1 << 14;

fn catmull_rom(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

/// `src` samples cover `extent` sample units (the last one possibly partly).
fn taps(src: usize, extent: f32, dst: usize) -> Vec<Tap> {
    let ratio = extent / dst as f32;
    let scale = ratio.max(1.0);
    (0..dst)
        .map(|i| {
            let center = (i as f32 + 0.5) * ratio;
            let first = ((center - 2.0 * scale).floor().max(0.0) as usize).min(src - 1);
            let last = ((center + 2.0 * scale).ceil() as usize).clamp(first + 1, src);
            let mut weights: Vec<f32> = (first..last)
                .map(|s| catmull_rom((s as f32 + 0.5 - center) / scale))
                .collect();
            let sum: f32 = weights.iter().sum();
            if sum.abs() < 1e-3 {
                let even = 1.0 / weights.len() as f32;
                weights.fill(even);
            } else {
                weights.iter_mut().for_each(|w| *w /= sum);
            }
            let mut weights: Vec<i32> =
                weights.iter().map(|w| (w * UNIT as f32).round() as i32).collect();
            let rest = UNIT - weights.iter().sum::<i32>();
            if let Some(largest) = weights.iter_mut().max() {
                *largest += rest;
            }
            Tap { first, weights }
        })
        .collect()
}

/// Scales to `dw` x `dh` and hands over the result row by row: linear light
/// (65535 is 1.0, may overshoot) with `C` interleaved channels. `C` is 1 (gray)
/// or 3 (RGB).
pub(crate) fn resize_linear<const C: usize>(
    src: RgbView<'_>,
    dw: usize,
    dh: usize,
    mut each: impl FnMut(usize, &[i32]),
) {
    let linear = linear_table();
    // For gray, the channel weights are part of the tables.
    let lut: [[u32; 256]; 3] = std::array::from_fn(|c| {
        let weight = if C == 1 { GRAY[c] } else { 1.0 };
        linear.map(|v| (f32::from(v) * weight + 0.5) as u32)
    });
    let (sw, sh) = (src.width, src.height);
    let ratio = (sw as f32 / dw as f32).min(sh as f32 / dh as f32);
    let k = ((ratio / 2.0) as usize).clamp(1, MAX_CELL);
    let (bw, bh) = (sw.div_ceil(k), sh.div_ceil(k));
    let tx = taps(bw, sw as f32 / k as f32, dw);
    let ty = taps(bh, sh as f32 / k as f32, dh);

    // Rows already scaled in width, as many as one output row needs.
    let depth = ty.iter().map(|t| t.weights.len()).max().unwrap_or(1);
    let mut ring = vec![0i32; depth * dw * C];
    let mut ready = 0; // input rows in the ring so far
    let mut sums = vec![[0i32; C]; bw];
    let mut out = vec![0i32; dw * C];
    for (oy, t) in ty.iter().enumerate() {
        // Rows that no output row uses are skipped.
        ready = ready.max(t.first);
        while ready < t.first + t.weights.len() {
            let y0 = ready * k;
            box_row::<C>(src, &lut, k, y0, (y0 + k).min(sh), &mut sums);
            let line = &mut ring[ready % depth * dw * C..][..dw * C];
            for (t, px) in tx.iter().zip(line.as_chunks_mut::<C>().0) {
                let mut acc = [UNIT / 2; C];
                for (s, w) in sums[t.first..t.first + t.weights.len()].iter().zip(&t.weights) {
                    for c in 0..C {
                        acc[c] += s[c] * w;
                    }
                }
                *px = acc.map(|v| v >> 14);
            }
            ready += 1;
        }
        out.fill(UNIT / 2);
        for (i, &w) in t.weights.iter().enumerate() {
            let line = &ring[(t.first + i) % depth * dw * C..][..dw * C];
            for (o, v) in out.iter_mut().zip(line) {
                *o += v * w;
            }
        }
        out.iter_mut().for_each(|v| *v >>= 14);
        each(oy, &out);
    }
}

/// Averages source rows `y0..y1` in cells of `k` columns.
fn box_row<const C: usize>(
    src: RgbView<'_>,
    lut: &[[u32; 256]; 3],
    k: usize,
    y0: usize,
    y1: usize,
    out: &mut [[i32; C]],
) {
    if k == 1 {
        for (o, px) in out.iter_mut().zip(src.row(y0).as_chunks::<3>().0) {
            let v: [i32; 3] = std::array::from_fn(|c| lut[c][usize::from(px[c])] as i32);
            *o = if C == 1 { [v[0] + v[1] + v[2]; C] } else { std::array::from_fn(|c| v[c]) };
        }
        return;
    }
    let mut sums = vec![[0u32; C]; out.len()];
    for y in y0..y1 {
        for (o, cell) in sums.iter_mut().zip(src.row(y).chunks(k * 3)) {
            for px in cell.as_chunks::<3>().0 {
                for c in 0..3 {
                    // Gray: all three channels go into the only sum.
                    o[c % C] += lut[c][usize::from(px[c])];
                }
            }
        }
    }
    let last = sums.len() - 1;
    for (i, (o, sum)) in out.iter_mut().zip(&sums).enumerate() {
        let columns = if i == last { src.width - last * k } else { k };
        let n = (columns * (y1 - y0)) as u32;
        *o = sum.map(|s| (s / n) as i32);
    }
}

pub(crate) fn gray_of(rgb: &[i32; 3]) -> i32 {
    const fn q(w: f32) -> i32 {
        (w * UNIT as f32) as i32
    }
    const W: [i32; 3] = [q(GRAY[0]), UNIT - q(GRAY[0]) - q(GRAY[2]), q(GRAY[2])];
    (rgb[0] * W[0] + rgb[1] * W[1] + rgb[2] * W[2] + UNIT / 2) >> 14
}
