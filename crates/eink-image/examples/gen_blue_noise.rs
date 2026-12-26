//! Regenerates `src/blue_noise_64.bin` (void-and-cluster, 64x64, toroidal).
//!
//! `cargo run --release -p eink-image --example gen_blue_noise -- <out.bin>`

const N: usize = 64;
const LEN: usize = N * N;

struct Field {
    kernel: Vec<f64>,
    energy: Vec<f64>,
    on: Vec<bool>,
}

impl Field {
    fn toggle(&mut self, p: usize, value: bool) {
        self.on[p] = value;
        let sign = if value { 1.0 } else { -1.0 };
        let (px, py) = (p % N, p / N);
        for (i, e) in self.energy.iter_mut().enumerate() {
            let dx = (i % N + N - px) % N;
            let dy = (i / N + N - py) % N;
            *e += sign * self.kernel[dy * N + dx];
        }
    }

    /// Tightest cluster among set pixels, or largest void among unset ones.
    fn extreme(&self, cluster: bool) -> usize {
        let mut best = usize::MAX;
        for i in 0..LEN {
            if self.on[i] == cluster
                && (best == usize::MAX
                    || (cluster && self.energy[i] > self.energy[best])
                    || (!cluster && self.energy[i] < self.energy[best]))
            {
                best = i;
            }
        }
        best
    }
}

fn main() {
    let out = std::env::args().nth(1).expect("output path");
    let kernel = (0..LEN)
        .map(|i| {
            let d = |v: usize| v.min(N - v) as f64;
            (-(d(i % N).powi(2) + d(i / N).powi(2)) / (2.0 * 1.9 * 1.9)).exp()
        })
        .collect();
    let mut f = Field { kernel, energy: vec![0.0; LEN], on: vec![false; LEN] };

    // Start: 10 % pseudo-random points, relaxed until void and cluster agree.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let ones = LEN / 10;
    let mut placed = 0;
    while placed < ones {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let p = (seed >> 20) as usize % LEN;
        if !f.on[p] {
            f.toggle(p, true);
            placed += 1;
        }
    }
    loop {
        let c = f.extreme(true);
        f.toggle(c, false);
        let v = f.extreme(false);
        f.toggle(v, true);
        if v == c {
            break;
        }
    }

    let mut rank = vec![0usize; LEN];
    let start = f.on.clone();
    for r in (0..ones).rev() {
        let c = f.extreme(true);
        f.toggle(c, false);
        rank[c] = r;
    }
    for (p, _) in start.iter().enumerate().filter(|(_, &s)| s) {
        f.toggle(p, true);
    }
    for r in ones..LEN {
        let v = f.extreme(false);
        f.toggle(v, true);
        rank[v] = r;
    }
    let bytes: Vec<u8> = rank.iter().map(|r| (r * 256 / LEN) as u8).collect();
    std::fs::write(out, bytes).expect("write");
}
