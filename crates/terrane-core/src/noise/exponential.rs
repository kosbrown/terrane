//! Exponential noise: gradient noise whose gradient sizes follow an exponential distribution,
//! summed as an fBm (HR12).
//!
//! Owner: HR12. Coordinates: [`super::value`]; the octave plan: [`super::fbm`].
//!
//! Method (after Parberry 2015, "Modeling real-world terrain with exponentially distributed
//! noise", JCGT 4(2)): the slopes of real terrain are close to exponentially distributed, many
//! gentle slopes and a long tail of steep ones, while the slopes of plain gradient noise cluster
//! around a typical value. Here every lattice corner keeps the unit direction of
//! [`super::gradient::dir2`] (top 4 bits of its hash) and scales it by a size taken from
//! [`MAGNITUDES`] with 8 other bits of the same hash (bits 20..27). The table holds the 256
//! quantiles `-ln(1 - (i + 0.5) / 256)` of the exponential distribution with mean 1, so the sizes
//! follow that distribution and their mean is about 1, as for unit gradients. The table is
//! computed once with `ops::fmath` (libm), so it is the same on every machine.
//!
//! The octaves are summed as the standard fBm of [`super::fbm`] (same keys, octave offsets and
//! amplitudes) and normalised by the sum of the amplitudes. Large sizes can push a sum past
//! `[-1, 1]`, so the result goes through the smooth limit `x / sqrt(1 + x^2)` ([`soft_limit`]),
//! which is nearly linear for the usual values (`|x| < 0.4`) and keeps the result in `(-1, 1)`
//! without flat tops.

use std::sync::LazyLock;

use super::damped::{CHUNK, ChunkSampler, Corners, OctaveCache};
use super::fbm::{FbmPlan, Octave};
use super::gradient::{dir2, gradient2_dirs};
use super::value::{Sample2, WPos};
use crate::ops::fmath;

/// Number of gradient sizes in the table (8 bits of the corner hash).
pub const TABLE_LEN: usize = 256;
/// Shift of the hash bits that choose the size (bits 20..27; the direction uses bits 28..31).
pub const SIZE_SHIFT: u32 = 20;

/// The gradient sizes: the quantiles `-ln(1 - (i + 0.5) / 256)` of the exponential distribution
/// with mean 1, in increasing order.
pub static MAGNITUDES: LazyLock<[f32; TABLE_LEN]> = LazyLock::new(|| {
    let mut t = [0.0f32; TABLE_LEN];
    for (i, m) in t.iter_mut().enumerate() {
        let p = (i as f32 + 0.5) / TABLE_LEN as f32;
        *m = -fmath::ln(1.0 - p);
    }
    t
});

/// The gradient of a corner with hash `h`: its unit direction times its size.
#[inline]
pub fn exp_dir(h: u32) -> [f32; 2] {
    exp_dir_with(exponential_sizes(), h)
}

/// The size table [`MAGNITUDES`] (forced once; hold the reference in loops).
#[inline]
pub fn exponential_sizes() -> &'static [f32; TABLE_LEN] {
    &MAGNITUDES
}

/// [`exp_dir`] with the size table passed in (`sizes` must be [`MAGNITUDES`]).
#[inline]
pub fn exp_dir_with(sizes: &[f32; TABLE_LEN], h: u32) -> [f32; 2] {
    let d = dir2(h);
    let m = sizes[((h >> SIZE_SHIFT) & 0xFF) as usize];
    [d[0] * m, d[1] * m]
}

/// The smooth limit `x / sqrt(1 + x^2)`: odd, increasing, slope 1 at 0, in `(-1, 1)`.
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    x / (1.0 + x * x).sqrt()
}

/// An fBm of exponential gradient noise, ready to evaluate. Built from an [`FbmPlan`], whose
/// basis and mode are ignored (the basis is always exponential gradient noise, the sum standard).
#[derive(Clone, Debug, PartialEq)]
pub struct ExponentialPlan {
    pub octaves: Vec<Octave>,
    /// `1 / sum a_k`.
    pub norm: f32,
}

impl ExponentialPlan {
    /// The plan with the octaves of `plan`.
    pub fn new(plan: &FbmPlan) -> Self {
        Self {
            octaves: plan.octaves.clone(),
            norm: plan.norm,
        }
    }

    /// The value at `w`, in `(-1, 1)`.
    pub fn eval(&self, w: WPos) -> f32 {
        let mut v = 0.0f32;
        for o in &self.octaves {
            v += o.amp * octave_sample(o, w).v;
        }
        soft_limit(v * self.norm)
    }

    /// The values at many positions: `out[i] = self.eval(ps[i])`, the same bits, filled up to
    /// the shorter length. Octave by octave through a [`ChunkSampler`] (corners cached while the
    /// positions stay in one lattice cell), so rows of pixels are the fast case.
    pub fn eval_many(&self, ps: &[WPos], out: &mut [f32]) {
        let n = ps.len().min(out.len());
        let (ps, out) = (&ps[..n], &mut out[..n]);
        out.fill(0.0);
        let mut sampler = ChunkSampler::default();
        for o in &self.octaves {
            let mut cache = OctaveCache::default();
            for (pc, oc) in ps.chunks(CHUNK).zip(out.chunks_mut(CHUNK)) {
                sampler.sample::<false>(Corners::Exponential, o, &mut cache, pc);
                for (v, s) in oc.iter_mut().zip(sampler.values()) {
                    *v += o.amp * s;
                }
            }
        }
        for v in out.iter_mut() {
            *v = soft_limit(*v * self.norm);
        }
    }
}

/// One octave of exponential gradient noise at `w` (derivative per lattice unit).
#[inline]
fn octave_sample(o: &Octave, w: WPos) -> Sample2 {
    let p = o.lattice(w);
    gradient2_dirs(o.kh.quad(p.cell[0], p.cell[1]).map(exp_dir), p.t())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::noise::fbm::{Basis, Fbm, FbmMode};
    use crate::noise::value::{Grid, NoiseKey};
    use crate::region::Region;

    fn fbm(octaves: u32) -> Fbm {
        Fbm::new(
            NoiseKey::new(7, 3),
            Basis::Gradient,
            FbmMode::Standard,
            64.0,
            octaves,
            2.0,
            0.5,
        )
        .unwrap()
    }

    #[test]
    fn table_is_the_exponential_quantiles() {
        let t = &*MAGNITUDES;
        assert!(t.windows(2).all(|w| w[0] < w[1]));
        let mean = t.iter().sum::<f32>() / TABLE_LEN as f32;
        assert!((mean - 1.0).abs() < 0.01, "mean {mean}");
        // median of Exp(1) is ln 2
        let median = 0.5 * (t[127] + t[128]);
        assert!((median - core::f32::consts::LN_2).abs() < 0.01);
        assert!(t[0] > 0.0 && t[TABLE_LEN - 1] < 6.3);
    }

    #[test]
    fn soft_limit_is_odd_increasing_and_bounded() {
        assert_eq!(soft_limit(0.0), 0.0);
        assert_eq!(soft_limit(-0.3), -soft_limit(0.3));
        assert!((soft_limit(0.1) - 0.1).abs() < 1e-3);
        let mut last = -1.0;
        for i in -100..=100 {
            let v = soft_limit(i as f32 * 0.1);
            assert!(v > last && v.abs() < 1.0);
            last = v;
        }
    }

    #[test]
    fn many_equals_one_by_one() {
        let plan = ExponentialPlan::new(&fbm(6).plan().unwrap());
        let r = Region::on_grid(3.0, -50, 17, 97, 5);
        let g = Grid::from_region(&r).unwrap();
        for y in 0..r.h {
            let ps: Vec<WPos> = (0..r.w).map(|x| g.center(x, y)).collect();
            let mut out = vec![0.0; ps.len()];
            plan.eval_many(&ps, &mut out);
            for (p, v) in ps.iter().zip(&out) {
                assert_eq!(v.to_bits(), plan.eval(*p).to_bits());
            }
        }
    }

    /// Slope magnitudes of one octave on a fine grid (lattice units).
    fn slopes(dir: impl Fn(u32) -> [f32; 2]) -> Vec<f32> {
        let o = fbm(1).plan().unwrap().octaves[0];
        let r = Region::on_grid(1.0, 0, 0, 512, 512);
        let g = Grid::from_region(&r).unwrap();
        let mut out = Vec::new();
        for y in (0..r.h).step_by(2) {
            for x in (0..r.w).step_by(2) {
                let p = o.lattice(g.center(x, y));
                let c = o.kh.quad(p.cell[0], p.cell[1]).map(&dir);
                let s = gradient2_dirs(c, p.t());
                out.push((s.d[0] * s.d[0] + s.d[1] * s.d[1]).sqrt());
            }
        }
        out
    }

    fn coefficient_of_variation(v: &[f32]) -> f32 {
        let n = v.len() as f32;
        let mean = v.iter().sum::<f32>() / n;
        let var = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n;
        var.sqrt() / mean
    }

    /// The paper's claim: slopes of terrain are about exponentially distributed (the histogram
    /// falls from its first bins and has a long tail; standard deviation about equal to the
    /// mean). Plain gradient noise has a hump away from 0 and a short tail. Measured on one
    /// octave: coefficient of variation 0.69 (plain 0.40; a pure exponential has 1, the
    /// blend of four corner gradients averages the sizes), histogram in half-mean bins
    /// 17235, 20712, 14508, 7663, 3034, 1269, 714, 401 (plain: 8317, 22569, 28217, 6054, 379,
    /// 0, 0, 0).
    #[test]
    fn slope_histogram_has_the_exponential_shape() {
        let exp = slopes(exp_dir);
        let plain = slopes(dir2);
        let cv_exp = coefficient_of_variation(&exp);
        let cv_plain = coefficient_of_variation(&plain);
        assert!((0.6..1.2).contains(&cv_exp), "exponential cv {cv_exp}");
        assert!(
            cv_plain < 0.5 && cv_exp > 1.5 * cv_plain,
            "{cv_exp} {cv_plain}"
        );
        // histogram in 8 bins up to 4 x the mean: falling after its peak in the first two
        // bins, and a heavier tail than plain gradient noise
        let hist = |v: &[f32]| {
            let mean = v.iter().sum::<f32>() / v.len() as f32;
            let mut h = [0usize; 8];
            for x in v {
                h[((x / (0.5 * mean)) as usize).min(7)] += 1;
            }
            h
        };
        let he = hist(&exp);
        let hp = hist(&plain);
        let peak = (0..8).max_by_key(|&i| he[i]).unwrap();
        assert!(peak <= 1, "{he:?}");
        assert!(he[2..].windows(2).all(|w| w[0] >= w[1]), "{he:?}");
        assert!(
            he[5] + he[6] + he[7] > 4 * (hp[5] + hp[6] + hp[7]),
            "{he:?} {hp:?}"
        );
    }
}
