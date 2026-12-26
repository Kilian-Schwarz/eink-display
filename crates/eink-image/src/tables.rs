//! Lookup tables for the sRGB transfer function. `powf` is only ever called
//! while building a table, never per pixel.

pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// 8-bit sRGB to linear light in 0..=65535.
pub(crate) fn linear_table() -> [u16; 256] {
    std::array::from_fn(|i| (srgb_to_linear(i as f32 / 255.0) * 65535.0 + 0.5) as u16)
}

/// 1.0 in the encoded planes. `i16` leaves room for overshoot up to 2.
pub(crate) const FULL: i32 = 1 << 14;

/// Linear light (65535 is 1.0) to sRGB (`FULL` is 1.0): fine steps in the
/// shadows, coarser ones above. Integers, because the ARM11 in the Pi Zero is
/// slow at floating point.
pub(crate) struct Encode {
    shadows: Vec<u16>,
    rest: Vec<u16>,
}

const SHADOWS: i32 = 4096;

impl Encode {
    pub(crate) fn new() -> Self {
        let table = |n: i32, step: i32| {
            let at = |i: i32| (i * step) as f32 + (step - 1) as f32 / 2.0;
            let encoded = |i| linear_to_srgb(at(i) / 65535.0) * FULL as f32 + 0.5;
            let mut t: Vec<u16> = (0..n).map(|i| encoded(i) as u16).collect();
            if step > 4 {
                t[n as usize - 1] = FULL as u16;
            } else {
                t[0] = 0;
            }
            t
        };
        Encode { shadows: table(SHADOWS / 4, 4), rest: table(65536 / 32, 32) }
    }

    /// Values outside 0..=65535 are clamped.
    #[inline]
    pub(crate) fn get(&self, linear: i32) -> i16 {
        let v = linear.clamp(0, 65535);
        let table = if v < SHADOWS { &self.shadows[(v >> 2) as usize] } else { &self.rest[(v >> 5) as usize] };
        *table as i16
    }
}
