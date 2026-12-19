//! Noise helpers of the form3d pack: a 3D fractal sum of the core gradient noise (positions in
//! f64 metres turned into the core's Q32.32 fixed point), and a periodic 2D value noise for
//! the tileable patterns.
//!
//! Both are pure functions of the position and the key: no state, the same bits on every thread.

use terrane_core::error::NodeError;
use terrane_core::noise::gradient::gradient3;
use terrane_core::noise::value::{Freq, LOff, Lac, NoiseKey, WPos3, lattice3, quintic};
use terrane_core::ops::hash;

/// The most octaves of a [`Fbm3`].
pub const MAX_OCTAVES3: u32 = 12;

/// How the octaves of a [`Fbm3`] are combined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode3 {
    /// Plain sum.
    Standard,
    /// Sharp crests: `(1 - |n|)^2` per octave.
    Ridged,
    /// Round bumps: `|n|` per octave.
    Billow,
}

impl Mode3 {
    /// The mode of an option id (`fbm`, `ridged`, `billow`).
    pub fn from_id(id: &str) -> Result<Self, NodeError> {
        match id {
            "fbm" => Ok(Mode3::Standard),
            "ridged" => Ok(Mode3::Ridged),
            "billow" => Ok(Mode3::Billow),
            other => Err(NodeError::bad_param(
                "mode",
                format!("unknown mode `{other}`"),
            )),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Oct {
    key: NoiseKey,
    freq: Freq,
    off: LOff<3>,
    amp: f32,
}

/// A 3D fractal sum of gradient noise. [`Fbm3::eval`] gives a value in `[-1, 1]`.
#[derive(Clone, Debug)]
pub struct Fbm3 {
    mode: Mode3,
    octs: Vec<Oct>,
    norm: f32,
}

/// A position in metres (f64) as Q32.32 fixed point (rounded; saturating far outside the
/// +-2^31 m range the core noise supports).
#[inline]
pub fn q32(m: f64) -> i64 {
    if m.is_finite() {
        (m * 4_294_967_296.0).round() as i64
    } else {
        0
    }
}

/// A 3D position in metres as a [`WPos3`].
#[inline]
pub fn wpos3(x: f64, y: f64, z: f64) -> WPos3 {
    WPos3 {
        x: q32(x),
        y: q32(y),
        z: q32(z),
    }
}

impl Fbm3 {
    /// A sum with the first period `period_m` metres, `octaves` (clamped to
    /// 1..=[`MAX_OCTAVES3`]), lacunarity in `[1.5, 4]` and gain in `[0, 1]`.
    pub fn new(
        key: NoiseKey,
        mode: Mode3,
        period_m: f64,
        octaves: u32,
        lacunarity: f64,
        gain: f64,
    ) -> Result<Self, NodeError> {
        if !(period_m.is_finite() && period_m > 0.0) {
            return Err(NodeError::bad_param("period", "must be positive"));
        }
        let freq = Freq::from_period_m(period_m as f32)?;
        let lac = Lac::from_f32(lacunarity.clamp(1.5, 4.0) as f32)?;
        let gain = gain.clamp(0.0, 1.0) as f32;
        let n = octaves.clamp(1, MAX_OCTAVES3);
        let mut octs = Vec::with_capacity(n as usize);
        let (mut f, mut a, mut sum) = (freq, 1.0f32, 0.0f32);
        for k in 0..n {
            octs.push(Oct {
                key: key.octave(k),
                freq: f,
                off: LOff::for_octave(key, k),
                amp: a,
            });
            sum += a;
            f = f.scaled(lac);
            a *= gain;
        }
        Ok(Self {
            mode,
            octs,
            norm: if sum > 0.0 { 1.0 / sum } else { 0.0 },
        })
    }

    /// Number of octaves.
    pub fn octaves(&self) -> usize {
        self.octs.len()
    }

    /// The sum at `p`, in `[-1, 1]`.
    pub fn eval(&self, p: WPos3) -> f32 {
        let mut s = 0.0f32;
        for o in &self.octs {
            let l = lattice3(p, o.freq).offset(&o.off);
            let n = gradient3(o.key, &l).v.clamp(-1.0, 1.0);
            s += o.amp
                * match self.mode {
                    Mode3::Standard => n,
                    Mode3::Ridged => {
                        let r = 1.0 - n.abs();
                        r * r
                    }
                    Mode3::Billow => n.abs(),
                };
        }
        let v = s * self.norm;
        let v = match self.mode {
            Mode3::Standard => v,
            Mode3::Ridged | Mode3::Billow => 2.0 * v - 1.0,
        };
        v.clamp(-1.0, 1.0)
    }
}

/// Periodic 2D value noise at tile coordinates `(u, v)` (one tile = `[0, 1)`, any real value
/// allowed) with `n` lattice cells across the tile: corner values are hashed from the cell
/// index modulo `n`, so the noise repeats exactly with period 1. Value in `[-1, 1]`.
pub fn pvalue(key: NoiseKey, u: f64, v: f64, n: u32) -> f32 {
    let n = n.max(1) as i64;
    let x = u * n as f64;
    let y = v * n as f64;
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = ((x - fx) as f32, (y - fy) as f32);
    let ix = (fx as i64).rem_euclid(n);
    let iy = (fy as i64).rem_euclid(n);
    let ix1 = (ix + 1) % n;
    let iy1 = (iy + 1) % n;
    let h = |a: i64, b: i64| hash::to_signed(key.hash2(a, b));
    let (a, b, c, d) = (h(ix, iy), h(ix1, iy), h(ix, iy1), h(ix1, iy1));
    let (ux, _) = quintic(tx.clamp(0.0, 1.0));
    let (uy, _) = quintic(ty.clamp(0.0, 1.0));
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

/// A periodic fractal sum of [`pvalue`]: `octaves` octaves with `n, 2n, 4n, ...` cells and gain
/// 0.5. Value in `[-1, 1]`; repeats exactly with period 1.
pub fn pfbm(key: NoiseKey, u: f64, v: f64, n: u32, octaves: u32) -> f32 {
    let mut s = 0.0f32;
    let mut a = 1.0f32;
    let mut sum = 0.0f32;
    let mut cells = n.max(1);
    for k in 0..octaves.clamp(1, 8) {
        s += a * pvalue(key.octave(k), u, v, cells);
        sum += a;
        a *= 0.5;
        cells = cells.saturating_mul(2);
    }
    (s / sum).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn fbm3_is_bounded_and_deterministic() {
        for mode in [Mode3::Standard, Mode3::Ridged, Mode3::Billow] {
            let f = Fbm3::new(NoiseKey::new(7, 3), mode, 100.0, 5, 2.0, 0.5).unwrap();
            assert_eq!(f.octaves(), 5);
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for i in 0..2000 {
                let p = wpos3(
                    i as f64 * 3.7 - 900.0,
                    i as f64 * 1.3,
                    (i % 17) as f64 * 11.0,
                );
                let v = f.eval(p);
                assert!((-1.0..=1.0).contains(&v));
                assert_eq!(v.to_bits(), f.eval(p).to_bits());
                lo = lo.min(v);
                hi = hi.max(v);
            }
            assert!(hi - lo > 0.3, "{mode:?}: {lo}..{hi}");
        }
    }

    #[test]
    fn fbm3_rejects_bad_settings() {
        assert!(Fbm3::new(NoiseKey::new(1, 1), Mode3::Standard, 0.0, 3, 2.0, 0.5).is_err());
        assert!(Fbm3::new(NoiseKey::new(1, 1), Mode3::Standard, f64::NAN, 3, 2.0, 0.5).is_err());
        assert!(Mode3::from_id("ridged").is_ok());
        assert!(Mode3::from_id("x").is_err());
    }

    #[test]
    fn fixed_point_positions() {
        assert_eq!(q32(1.0), 1 << 32);
        assert_eq!(q32(-0.5), -(1 << 31));
        assert_eq!(q32(f64::NAN), 0);
        let p = wpos3(1.0, 2.0, 3.0);
        assert_eq!(p.z, 3 << 32);
    }

    #[test]
    fn periodic_noise_repeats_exactly() {
        let k = NoiseKey::new(99, 5);
        for i in 0..200 {
            let u = i as f64 * 0.013 - 0.7;
            let v = i as f64 * 0.007 + 0.1;
            let a = pfbm(k, u, v, 4, 3);
            assert!((-1.0..=1.0).contains(&a));
            // a shift by one whole tile gives the same cells and the same fractions
            let b = pfbm(k, u + 1.0, v - 1.0, 4, 3);
            assert!((a - b).abs() < 1e-5, "{a} {b}");
        }
        // continuous across the tile edge
        let e = 1e-7;
        assert!((pvalue(k, 1.0 - e, 0.3, 5) - pvalue(k, 0.0, 0.3, 5)).abs() < 1e-3);
    }
}
