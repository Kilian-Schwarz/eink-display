use crate::tables::{linear_to_srgb, srgb_to_linear};
use crate::Error;

/// What a panel can show: its levels in driver index order and how they
/// really look.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    /// Color as addressed by a designer (`#FF0000`); decides graphics.
    pub(crate) nominal: Vec<[u8; 3]>,
    /// Appearance in linear light, scaled so that the panel's black is 0 and
    /// its white is 1.
    pub(crate) linear: Vec<[f32; 3]>,
    pub(crate) gray: bool,
    pub(crate) dot_gain: f32,
}

impl Panel {
    /// Black (index 0) and white (index 1).
    pub fn mono() -> Self {
        Self::build(vec![[0; 3], [255; 3]], &[[0; 3], [255; 3]])
    }

    /// Gray panel from measured levels, ordered from dark to light and given
    /// as sRGB gray values. Only the relation between them matters:
    /// `[40, 90, 150, 215]` is treated as black, two grays and white.
    ///
    /// Fails for fewer than 2 or more than 16 levels or if they do not rise.
    pub fn gray(levels: &[u8]) -> Result<Self, Error> {
        if !(2..=16).contains(&levels.len()) || levels.windows(2).any(|p| p[0] >= p[1]) {
            return Err(Error::Panel);
        }
        let seen: Vec<_> = levels.iter().map(|&v| [v; 3]).collect();
        let mut panel = Self::build(Vec::new(), &seen);
        // Graphics keep their thresholds, however dark the two grays turn out:
        // a pale line must not vanish and gray text must not turn pale.
        panel.nominal = match levels.len() {
            4 => [0, 75, 188, 255].map(|v| [v; 3]).to_vec(),
            n => (0..n).map(|i| panel.preview(i)).collect(),
        };
        Ok(panel)
    }

    /// Four evenly spaced grays, a placeholder until the panel is measured.
    pub fn gray4() -> Self {
        Self::gray(&[0, 85, 170, 255]).expect("levels rise")
    }

    /// Waveshare epd7in3e: black, white, red, yellow, green, blue.
    pub fn spectra6() -> Self {
        Self::build(
            vec![[0; 3], [255; 3], [255, 0, 0], [255, 255, 0], [0, 255, 0], [0, 0, 255]],
            &[
                [0x19, 0x1e, 0x21],
                [0xe8, 0xe8, 0xe8],
                [0xb2, 0x13, 0x18],
                [0xef, 0xde, 0x44],
                [0x12, 0x5f, 0x20],
                [0x21, 0x57, 0xba],
            ],
        )
    }

    /// Sets the dot gain (Yule-Nielsen factor, 1.0..=3.0). 1.0 means that dots
    /// mix purely by area. Larger values assume that dots on the real panel
    /// look bigger or lighter than their area and set fewer white dots.
    pub fn with_dot_gain(mut self, factor: f32) -> Self {
        self.dot_gain = if factor.is_finite() { factor.clamp(1.0, 3.0) } else { 1.0 };
        self
    }

    fn build(nominal: Vec<[u8; 3]>, seen: &[[u8; 3]]) -> Self {
        let linear: Vec<[f32; 3]> =
            seen.iter().map(|c| c.map(|v| srgb_to_linear(f32::from(v) / 255.0))).collect();
        let luminance = |c: &[f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let black = linear.iter().map(luminance).fold(f32::MAX, f32::min);
        let white = linear.iter().map(luminance).fold(f32::MIN, f32::max);
        let gray = seen.iter().all(|c| c[0] == c[1] && c[1] == c[2]);
        let linear = linear
            .iter()
            .map(|c| c.map(|v| ((v - black) / (white - black)).clamp(0.0, 1.0)))
            .collect();
        Panel { nominal, linear, gray, dot_gain: 1.0 }
    }

    /// Number of levels or colors.
    #[allow(clippy::len_without_is_empty)] // never empty
    pub fn len(&self) -> usize {
        self.linear.len()
    }

    /// `true` if all levels are gray.
    pub fn is_gray(&self) -> bool {
        self.gray
    }

    /// sRGB color of a level for the screen, with panel white shown as 255.
    pub(crate) fn preview(&self, index: usize) -> [u8; 3] {
        self.linear[index].map(|v| (linear_to_srgb(v) * 255.0 + 0.5) as u8)
    }
}
