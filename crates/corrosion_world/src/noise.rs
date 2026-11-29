//! Seeded 2D simplex noise and fractal helpers.
//!
//! Only IEEE-exact operations (add, mul, floor, comparisons) are used so that
//! every platform produces bit-identical terrain for the same seed. This is a
//! hard requirement: the server and all clients generate the world locally.

use corrosion_shared::rng::Pcg32;

const F2: f32 = 0.366_025_42; // 0.5 * (sqrt(3) - 1)
const G2: f32 = 0.211_324_87; // (3 - sqrt(3)) / 6

/// 12 gradient directions (the 2D projection of the classic 3D set, normalised enough).
const GRAD: [(f32, f32); 12] = [
    (1.0, 1.0),
    (-1.0, 1.0),
    (1.0, -1.0),
    (-1.0, -1.0),
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (0.707, 0.707),
    (-0.707, 0.707),
    (0.707, -0.707),
    (-0.707, -0.707),
];

/// A seeded 2D simplex noise field returning values in roughly `[-1, 1]`.
#[derive(Clone)]
pub struct Simplex2 {
    perm: [u8; 512],
    perm12: [u8; 512],
}

impl Simplex2 {
    pub fn new(seed: u64) -> Self {
        let mut p: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut rng = Pcg32::new(seed);
        for i in (1..256).rev() {
            let j = rng.below(i as u32 + 1) as usize;
            p.swap(i, j);
        }
        let mut perm = [0u8; 512];
        let mut perm12 = [0u8; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
            perm12[i] = perm[i] % 12;
        }
        Self { perm, perm12 }
    }

    /// Single octave of noise in roughly `[-1, 1]`.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let s = (x + y) * F2;
        let i = (x + s).floor();
        let j = (y + s).floor();
        let t = (i + j) * G2;
        let x0 = x - (i - t);
        let y0 = y - (j - t);
        let (i1, j1) = if x0 > y0 { (1usize, 0usize) } else { (0, 1) };
        let x1 = x0 - i1 as f32 + G2;
        let y1 = y0 - j1 as f32 + G2;
        let x2 = x0 - 1.0 + 2.0 * G2;
        let y2 = y0 - 1.0 + 2.0 * G2;
        let ii = (i as i32 & 255) as usize;
        let jj = (j as i32 & 255) as usize;

        let mut n = 0.0;
        let t0 = 0.5 - x0 * x0 - y0 * y0;
        if t0 > 0.0 {
            let g = GRAD[self.perm12[ii + self.perm[jj] as usize] as usize];
            let t2 = t0 * t0;
            n += t2 * t2 * (g.0 * x0 + g.1 * y0);
        }
        let t1 = 0.5 - x1 * x1 - y1 * y1;
        if t1 > 0.0 {
            let g = GRAD[self.perm12[ii + i1 + self.perm[jj + j1] as usize] as usize];
            let t2 = t1 * t1;
            n += t2 * t2 * (g.0 * x1 + g.1 * y1);
        }
        let t2v = 0.5 - x2 * x2 - y2 * y2;
        if t2v > 0.0 {
            let g = GRAD[self.perm12[ii + 1 + self.perm[jj + 1] as usize] as usize];
            let t2 = t2v * t2v;
            n += t2 * t2 * (g.0 * x2 + g.1 * y2);
        }
        70.0 * n
    }

    /// Fractal Brownian motion, normalised to roughly `[-1, 1]`.
    #[inline]
    pub fn fbm(&self, x: f32, y: f32, octaves: u32) -> f32 {
        let mut sum = 0.0;
        let mut amp = 1.0;
        let mut freq = 1.0;
        let mut norm = 0.0;
        for o in 0..octaves {
            // Offset each octave so features do not align at the origin.
            let off = o as f32 * 17.31;
            sum += self.sample(x * freq + off, y * freq - off) * amp;
            norm += amp;
            amp *= 0.5;
            freq *= 2.03;
        }
        sum / norm
    }

    /// Ridged multifractal in `[0, 1]`; produces sharp mountain ridges.
    #[inline]
    pub fn ridged(&self, x: f32, y: f32, octaves: u32) -> f32 {
        let mut sum = 0.0;
        let mut amp = 0.5;
        let mut freq = 1.0;
        let mut weight = 1.0;
        let mut norm = 0.0;
        for o in 0..octaves {
            let off = o as f32 * 31.7;
            let mut n = 1.0 - self.sample(x * freq + off, y * freq + off).abs();
            n *= n;
            n *= weight;
            weight = (n * 2.0).clamp(0.0, 1.0);
            sum += n * amp;
            norm += amp;
            amp *= 0.5;
            freq *= 2.1;
        }
        sum / norm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_deterministic_per_seed() {
        let a = Simplex2::new(42);
        let b = Simplex2::new(42);
        let c = Simplex2::new(43);
        let mut differs = false;
        for i in 0..200 {
            let x = i as f32 * 0.37 - 20.0;
            let y = i as f32 * -0.23 + 5.0;
            assert_eq!(a.sample(x, y).to_bits(), b.sample(x, y).to_bits());
            if a.sample(x, y) != c.sample(x, y) {
                differs = true;
            }
        }
        assert!(differs, "different seeds should give different noise");
    }

    #[test]
    fn noise_range_is_bounded() {
        let n = Simplex2::new(7);
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for i in 0..100_000 {
            let x = (i % 317) as f32 * 0.173;
            let y = (i / 317) as f32 * 0.191;
            let v = n.sample(x, y);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        assert!(lo >= -1.05 && hi <= 1.05, "range {lo}..{hi}");
        assert!(lo < -0.6 && hi > 0.6, "noise should use most of its range: {lo}..{hi}");
        let r = n.ridged(3.3, 4.4, 5);
        assert!((0.0..=1.0).contains(&r));
    }

    #[test]
    fn noise_is_continuous() {
        let n = Simplex2::new(3);
        for i in 0..1000 {
            let x = i as f32 * 0.01;
            let d = (n.sample(x, 1.5) - n.sample(x + 0.001, 1.5)).abs();
            assert!(d < 0.02, "jump of {d} at {x}");
        }
    }
}
