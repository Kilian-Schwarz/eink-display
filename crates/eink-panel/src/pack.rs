//! Level indices (one byte per pixel) to panel buffers.

/// 1 bit per pixel, MSB first, 1 = black (level 0).
pub fn pack_mono(pixels: &[u8]) -> Vec<u8> {
    pixels
        .chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0, |acc, (i, &p)| acc | (u8::from(p == 0) << (7 - i)))
        })
        .collect()
}

/// 2 bits per pixel, MSB first, code = level index (0..=3).
pub fn pack_gray4(pixels: &[u8]) -> Vec<u8> {
    pixels
        .chunks(4)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0, |acc, (i, &p)| acc | ((p & 3) << (6 - 2 * i)))
        })
        .collect()
}

/// 4 bits per pixel, first pixel in the high nibble. Level indices 0..=5 map
/// to the panel codes black 0, white 1, yellow 2, red 3, blue 5, green 6.
pub fn pack_color6(pixels: &[u8]) -> Vec<u8> {
    const CODE: [u8; 6] = [0, 1, 2, 3, 5, 6];
    let code = |p: u8| CODE.get(p as usize).copied().unwrap_or(1);
    pixels
        .chunks(2)
        .map(|c| (code(c[0]) << 4) | c.get(1).map_or(0, |&p| code(p)))
        .collect()
}
