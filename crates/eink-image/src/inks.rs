//! Which inks may mix a color.
//!
//! The nearest ink to a mid gray is red or green rather than black or white,
//! so plain error diffusion sprinkles neutral areas with colored dots. Here
//! every color is first split into shares of at most four inks, with as little
//! colored ink as possible. Shares too small to read as a tint are dropped.

use crate::Panel;

/// Below the first share of an ink its dots stand alone and look like dirt,
/// from the second on the share is exact.
const COLOR: (f32, f32) = (0.035, 0.11);
pub(crate) const DARK: (f32, f32) = (0.012, 0.05);
pub(crate) const LIGHT: (f32, f32) = (0.02, 0.07);

/// Drops small shares and closes the gap again on a straight ramp.
#[inline]
pub(crate) fn settle(share: f32, (none, full): (f32, f32)) -> f32 {
    if share >= full {
        share
    } else {
        ((share - none) * full / (full - none)).max(0.0)
    }
}

/// Cells per channel; the index is the upper part of an sRGB byte. Half as many
/// pick sets with needless ink for muted greens.
const CELLS: usize = 32;

/// Four inks and the matrix from (r, g, b, 1) to their shares.
struct Group {
    inks: [u8; 4],
    share: [[f32; 4]; 4],
}

pub(crate) struct Inks {
    colors: Vec<[f32; 3]>,
    light: Vec<f32>,
    /// Darkest and lightest ink.
    black: usize,
    white: usize,
    /// Inks from light to dark.
    order: Vec<usize>,
    groups: Vec<Group>,
    best: Vec<u8>,
}

/// Color as the inks can show it, and the inks that take part (bit set).
#[derive(Clone, Copy)]
pub(crate) struct Mix {
    pub(crate) color: [f32; 3],
    pub(crate) inks: u8,
    share: [f32; 8],
}

impl Inks {
    /// `colors` and `table` (by sRGB byte) in the space in which dots add up.
    /// `None` for panels without colored inks.
    pub(crate) fn new(panel: &Panel, colors: &[[f32; 3]], table: &[f32; 256]) -> Option<Self> {
        if panel.gray || !(4..=8).contains(&colors.len()) {
            return None;
        }
        let light: Vec<f32> =
            colors.iter().map(|c| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).collect();
        let by_light = |a: &usize, b: &usize| light[*a].total_cmp(&light[*b]);
        let black = (0..colors.len()).min_by(by_light)?;
        let white = (0..colors.len()).max_by(by_light)?;
        let mut order: Vec<usize> = (0..colors.len()).collect();
        order.sort_by(|a, b| light[*b].total_cmp(&light[*a]));
        let mut groups = Vec::new();
        for set in 0u32..1 << colors.len() {
            if set.count_ones() == 4 {
                let mut inks = [0u8; 4];
                let members = (0..colors.len() as u8).filter(|i| set >> i & 1 == 1);
                inks.iter_mut().zip(members).for_each(|(slot, i)| *slot = i);
                let rows = std::array::from_fn(|r| {
                    inks.map(|i| if r < 3 { colors[usize::from(i)][r] } else { 1.0 })
                });
                groups.extend(inverse(rows).map(|share| Group { inks, share }));
            }
        }
        let mut inks = Inks { colors: colors.to_vec(), light, black, white, order, groups, best: vec![] };
        let middle = |cell: usize| table[cell * 8 + 4];
        inks.best = (0..CELLS.pow(3))
            .map(|i| {
                let c = [i / CELLS / CELLS, i / CELLS % CELLS, i % CELLS].map(middle);
                inks.group_for(c)
            })
            .collect();
        (!inks.groups.is_empty()).then_some(inks)
    }

    fn group_for(&self, color: [f32; 3]) -> u8 {
        let cost = |g: &Group| {
            let shares = g.shares(color);
            let outside: f32 = shares.iter().map(|s| (-s).max(0.0)).sum();
            let colored: f32 = shares
                .iter()
                .zip(g.inks)
                .filter(|(_, i)| ![self.black, self.white].contains(&usize::from(*i)))
                .map(|(s, _)| s.max(0.0))
                .sum();
            outside * 50.0 + colored
        };
        let best = (0..self.groups.len())
            .min_by(|&a, &b| cost(&self.groups[a]).total_cmp(&cost(&self.groups[b])));
        best.unwrap_or(0) as u8
    }

    /// `px` as sRGB bytes, `color` the same in mixing space.
    pub(crate) fn mix(&self, px: [u8; 3], color: [f32; 3]) -> Mix {
        let cell = px.iter().fold(0, |at, &v| at * CELLS + usize::from(v >> 3));
        let mut group = &self.groups[usize::from(self.best[cell])];
        let mut shares = group.shares(color);
        // At the edge of a cell its inks may miss the color; then look closer.
        if shares.iter().any(|&s| s < -0.004) {
            group = &self.groups[usize::from(self.group_for(color))];
            shares = group.shares(color);
        }
        let shares = shares.map(|s| s.max(0.0));
        let total: f32 = shares.iter().sum();
        let mut colored = [0f32; 4];
        // What is left for black and white, in area and in light.
        let (mut area, mut light) = (1.0, 0.0);
        for (k, i) in group.inks.map(usize::from).into_iter().enumerate() {
            let share = shares[k] / total;
            light += share * self.light[i];
            if i != self.black && i != self.white {
                colored[k] = settle(share, COLOR);
                area -= colored[k];
                light -= colored[k] * self.light[i];
            }
        }
        let area = area.max(0.0);
        let mut white = light.clamp(0.0, area);
        let mut black = area - white;
        if settle(white, DARK) < white {
            white = settle(white, DARK);
            black = area - white;
        } else if settle(black, LIGHT) < black {
            black = settle(black, LIGHT);
            white = area - black;
        }
        let mut out = Mix { color: [0.0; 3], inks: 0, share: [0.0; 8] };
        let mut add = |i: usize, share: f32| {
            if share > 1e-4 {
                out.inks |= 1 << i;
                out.share[i] = share;
                (0..3).for_each(|c| out.color[c] += share * self.colors[i][c]);
            }
        };
        add(self.black, black);
        add(self.white, white);
        for (i, share) in group.inks.iter().zip(colored) {
            add(usize::from(*i), share);
        }
        out
    }

    /// Ink of a regular pattern: `rank` in 0..1 is the place in the pattern.
    /// From light to dark, so that dots of one ink sit evenly.
    pub(crate) fn pattern(&self, mix: &Mix, rank: f32) -> usize {
        let mut sum = 0.0;
        for &i in &self.order {
            sum += mix.share[i];
            if rank < sum {
                return i;
            }
        }
        // Rounding: the darkest ink that takes part.
        self.order.iter().rev().copied().find(|&i| mix.share[i] > 0.0).unwrap_or(self.white)
    }

    /// Whether only black and white take part.
    pub(crate) fn is_neutral(&self, inks: u8) -> bool {
        inks & !(1 << self.black | 1 << self.white) == 0
    }
}

impl Group {
    #[inline]
    fn shares(&self, c: [f32; 3]) -> [f32; 4] {
        self.share.map(|r| r[0] * c[0] + r[1] * c[1] + r[2] * c[2] + r[3])
    }
}

/// Gauss-Jordan with pivoting; `None` if the inks lie in one plane.
fn inverse(mut m: [[f32; 4]; 4]) -> Option<[[f32; 4]; 4]> {
    let mut out: [[f32; 4]; 4] =
        std::array::from_fn(|r| std::array::from_fn(|c| f32::from(u8::from(r == c))));
    for c in 0..4 {
        let pivot = (c..4).max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs()))?;
        if m[pivot][c].abs() < 1e-4 {
            return None;
        }
        m.swap(c, pivot);
        out.swap(c, pivot);
        let by = 1.0 / m[c][c];
        m[c] = m[c].map(|v| v * by);
        out[c] = out[c].map(|v| v * by);
        for r in (0..4).filter(|&r| r != c) {
            let f = m[r][c];
            for k in 0..4 {
                m[r][k] -= f * m[c][k];
                out[r][k] -= f * out[c][k];
            }
        }
    }
    Some(out)
}
