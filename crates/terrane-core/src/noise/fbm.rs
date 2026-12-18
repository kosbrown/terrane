//! Fractal sums of noise (fBm, ridged, billow, derivative-damped) and field rendering.
//!
//! Owner: E3. Coordinates and their fixed-point steps: [`super::value`].
//!
//! Octave `k` evaluates the basis at the lattice position of the world position at frequency
//! `f_q(k)` (step 4: `f_q(k+1) = (f_q(k) * lac_q) >> 16`), plus the octave offset
//! [`LOff::for_octave`] (step 6), with the key `key.octave(k)`. Amplitude `a_k = gain^k` (f32,
//! repeated multiplication). The sum is divided by `sum a_k`, so every mode gives values in about
//! `[-1, 1]`. Derivatives are per metre: the basis derivative times `f_q(k)` as an f32.
//!
//! Modes (n is the basis value of an octave, dn its derivative):
//! - `Standard`: `a n`.
//! - `Ridged`: `a (2 (1 - |n|)^2 - 1)`: sharp crests at `n = 0`.
//! - `Billow`: `a (2 |n| - 1)`: round hills, sharp valleys.
//! - `Damped`: `a n / (1 + D . D)`, where `D` is the sum of `dn` (per octave lattice unit) of the
//!   octaves so far: steep parts get less fine detail (erosion-like). Its derivative is a central
//!   difference with a step of 1/256 of the finest period (documented approximation).
//!
//! Field rendering goes through `ops::par` bands: every pixel is computed by itself, so the result
//! does not depend on the thread count or the tile split.

use super::gradient::gradient2;
use super::simplex::simplex2;
use super::value::{Freq, Grid, LOff, LPos2, Lac, NoiseKey, Sample2, WPos, lattice2, value2};
use crate::error::NodeError;
use crate::field::Field;
use crate::ops::par;

/// The most octaves a sum may have.
pub const MAX_OCTAVES: u32 = 24;

/// The basis noise of a sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Basis {
    Value,
    Gradient,
    Simplex,
}

impl Basis {
    /// The basis noise at a lattice position.
    #[inline]
    pub fn sample(self, key: NoiseKey, p: &LPos2) -> Sample2 {
        match self {
            Basis::Value => value2(key, p),
            Basis::Gradient => gradient2(key, p),
            Basis::Simplex => simplex2(key, p),
        }
    }
}

/// How octaves are combined.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FbmMode {
    Standard,
    Ridged,
    Billow,
    Damped,
}

/// Settings of a fractal sum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fbm {
    pub key: NoiseKey,
    pub basis: Basis,
    pub mode: FbmMode,
    /// Frequency of the first octave.
    pub freq: Freq,
    /// Number of octaves, 1..=[`MAX_OCTAVES`].
    pub octaves: u32,
    pub lac: Lac,
    /// Amplitude factor per octave, finite and in `[0, 4]`.
    pub gain: f32,
}

impl Fbm {
    /// Settings from user values: the period of the first octave in metres, lacunarity in
    /// `[1, 16]`, gain in `[0, 4]`, 1..=24 octaves.
    pub fn new(
        key: NoiseKey,
        basis: Basis,
        mode: FbmMode,
        period_m: f32,
        octaves: u32,
        lacunarity: f32,
        gain: f32,
    ) -> Result<Self, NodeError> {
        let f = Self {
            key,
            basis,
            mode,
            freq: Freq::from_period_m(period_m)?,
            octaves,
            lac: Lac::from_f32(lacunarity)?,
            gain,
        };
        f.check()?;
        Ok(f)
    }

    /// Checks the octave count and gain.
    pub fn check(&self) -> Result<(), NodeError> {
        if !(1..=MAX_OCTAVES).contains(&self.octaves) {
            return Err(NodeError::bad_param("octaves", "must lie in 1..24"));
        }
        if !(self.gain.is_finite() && (0.0..=4.0).contains(&self.gain)) {
            return Err(NodeError::bad_param("gain", "must lie in 0..4"));
        }
        if self.freq.0 == 0 {
            return Err(NodeError::bad_param("period", "frequency 0"));
        }
        Ok(())
    }

    /// The per-octave plan (host work of steps 4 and 6).
    pub fn plan(&self) -> Result<FbmPlan, NodeError> {
        self.check()?;
        let mut octaves = Vec::with_capacity(self.octaves as usize);
        let mut f = self.freq;
        let mut a = 1.0f32;
        let mut sum = 0.0f32;
        for k in 0..self.octaves {
            octaves.push(Octave {
                key: self.key.octave(k),
                freq: f,
                freq_f32: f.to_f32(),
                off: LOff::for_octave(self.key, k),
                amp: a,
            });
            sum += a;
            f = f.scaled(self.lac);
            a *= self.gain;
        }
        Ok(FbmPlan {
            basis: self.basis,
            mode: self.mode,
            octaves,
            norm: if sum > 0.0 { 1.0 / sum } else { 0.0 },
        })
    }
}

/// One octave of a plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Octave {
    pub key: NoiseKey,
    pub freq: Freq,
    pub freq_f32: f32,
    pub off: LOff<2>,
    pub amp: f32,
}

impl Octave {
    /// The lattice position of `w` in this octave (steps 5 and 6).
    #[inline]
    pub fn lattice(&self, w: WPos) -> LPos2 {
        lattice2(w, self.freq).offset(&self.off)
    }
}

/// A ready-to-evaluate fractal sum.
#[derive(Clone, Debug, PartialEq)]
pub struct FbmPlan {
    pub basis: Basis,
    pub mode: FbmMode,
    pub octaves: Vec<Octave>,
    /// `1 / sum a_k`.
    pub norm: f32,
}

impl FbmPlan {
    /// The value at `w`.
    pub fn eval(&self, w: WPos) -> f32 {
        self.sum(w).v
    }

    /// Value and derivative per metre at `w`.
    pub fn eval_d(&self, w: WPos) -> Sample2 {
        if self.mode != FbmMode::Damped {
            return self.sum(w);
        }
        let v = self.sum(w).v;
        let last = self.octaves.last().map(|o| o.freq.0).unwrap_or(1).max(1);
        // Step: 1/256 of the finest period, in Q32.32 metres (at least one unit).
        let step = (((1u128 << 64) / last as u128) >> 8).clamp(1, 1 << 40) as i64;
        let step_m = step as f32 * super::value::INV_2_32;
        let dx = (self.sum(w.offset(step, 0)).v - self.sum(w.offset(-step, 0)).v) / (2.0 * step_m);
        let dy = (self.sum(w.offset(0, step)).v - self.sum(w.offset(0, -step)).v) / (2.0 * step_m);
        Sample2 { v, d: [dx, dy] }
    }

    fn sum(&self, w: WPos) -> Sample2 {
        let mut v = 0.0f32;
        let mut d = [0.0f32; 2];
        let mut damp = [0.0f32; 2];
        for o in &self.octaves {
            let s = self.basis.sample(o.key, &o.lattice(w));
            let fk = o.freq_f32;
            match self.mode {
                FbmMode::Standard => {
                    v += o.amp * s.v;
                    d[0] += o.amp * s.d[0] * fk;
                    d[1] += o.amp * s.d[1] * fk;
                }
                FbmMode::Ridged => {
                    let r = 1.0 - s.v.abs();
                    let sg = if s.v < 0.0 { -1.0 } else { 1.0 };
                    v += o.amp * (2.0 * r * r - 1.0);
                    let k = o.amp * -4.0 * r * sg * fk;
                    d[0] += k * s.d[0];
                    d[1] += k * s.d[1];
                }
                FbmMode::Billow => {
                    let sg = if s.v < 0.0 { -1.0 } else { 1.0 };
                    v += o.amp * (2.0 * s.v.abs() - 1.0);
                    let k = o.amp * 2.0 * sg * fk;
                    d[0] += k * s.d[0];
                    d[1] += k * s.d[1];
                }
                FbmMode::Damped => {
                    damp[0] += s.d[0];
                    damp[1] += s.d[1];
                    v += o.amp * s.v / (1.0 + damp[0] * damp[0] + damp[1] * damp[1]);
                }
            }
        }
        Sample2 {
            v: v * self.norm,
            d: [d[0] * self.norm, d[1] * self.norm],
        }
    }
}

/// Fills the single-channel field `out` with `f` at every pixel centre of its region (through
/// `ops::par` bands). Errors if `out` has more than one channel or its region is not on the
/// fixed-point grid.
pub fn render(out: &mut Field, f: impl Fn(WPos) -> f32 + Sync) -> Result<(), NodeError> {
    if out.channels != 1 {
        return Err(NodeError::Contract(
            "noise::render needs a 1-channel field".into(),
        ));
    }
    let g = Grid::from_region(&out.region)?;
    let w = g.w as usize;
    par::for_rows_mut(out, |rows, band| {
        for (ry, row) in rows.zip(band.chunks_mut(w.max(1))) {
            let y = g.center_of(g.iy0 + ry as i64);
            for (x, v) in row.iter_mut().enumerate() {
                *v = f(WPos::new(g.center_of(g.ix0 + x as i64), y));
            }
        }
    });
    Ok(())
}

/// Fills `out` (1 channel) with values and `deriv` (2 channels, same region) with derivatives
/// per metre of `f`.
pub fn render_d(
    out: &mut Field,
    deriv: &mut Field,
    f: impl Fn(WPos) -> Sample2 + Sync,
) -> Result<(), NodeError> {
    if out.channels != 1 || deriv.channels != 2 || out.region != deriv.region {
        return Err(NodeError::Contract(
            "noise::render_d needs a 1-channel and a 2-channel field on one region".into(),
        ));
    }
    let g = Grid::from_region(&out.region)?;
    let w = g.w as usize;
    par::for_rows_mut_n(&mut [out, deriv], |rows, bands| {
        let (vb, rest) = bands.split_at_mut(1);
        let (vb, db) = (&mut *vb[0], &mut *rest[0]);
        for (i, ry) in rows.enumerate() {
            let y = g.center_of(g.iy0 + ry as i64);
            for x in 0..w {
                let s = f(WPos::new(g.center_of(g.ix0 + x as i64), y));
                vb[i * w + x] = s.v;
                db[(i * w + x) * 2] = s.d[0];
                db[(i * w + x) * 2 + 1] = s.d[1];
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::threads::EvalPool;
    use crate::field::FieldKind;
    use crate::ops::hash;
    use crate::region::Region;

    fn plan(basis: Basis, mode: FbmMode, period: f32, oct: u32) -> FbmPlan {
        Fbm::new(NoiseKey::new(2026, 7), basis, mode, period, oct, 2.0, 0.5)
            .expect("fbm")
            .plan()
            .expect("plan")
    }

    /// Central difference per metre at `w` with a step of `h` Q32.32.
    fn fd(p: &FbmPlan, w: WPos, h: i64) -> [f32; 2] {
        let hm = h as f32 * super::super::value::INV_2_32;
        [
            (p.eval(w.offset(h, 0)) - p.eval(w.offset(-h, 0))) / (2.0 * hm),
            (p.eval(w.offset(0, h)) - p.eval(w.offset(0, -h))) / (2.0 * hm),
        ]
    }

    #[test]
    fn settings_are_checked() {
        let k = NoiseKey::new(1, 1);
        assert!(Fbm::new(k, Basis::Value, FbmMode::Standard, 100.0, 0, 2.0, 0.5).is_err());
        assert!(Fbm::new(k, Basis::Value, FbmMode::Standard, 100.0, 25, 2.0, 0.5).is_err());
        assert!(Fbm::new(k, Basis::Value, FbmMode::Standard, 100.0, 4, 2.0, f32::NAN).is_err());
        assert!(Fbm::new(k, Basis::Value, FbmMode::Standard, -1.0, 4, 2.0, 0.5).is_err());
        assert!(Fbm::new(k, Basis::Value, FbmMode::Standard, 100.0, 4, 0.5, 0.5).is_err());
        let p = plan(Basis::Gradient, FbmMode::Standard, 1024.0, 4);
        assert_eq!(p.octaves.len(), 4);
        assert_eq!(p.octaves[0].freq.0, 1 << 22);
        assert_eq!(p.octaves[3].freq.0, 1 << 25);
        assert_eq!(p.octaves[2].amp, 0.25);
        assert_eq!(p.norm, 1.0 / 1.875);
        assert_eq!(Basis::Simplex.sample(k, &LPos2::default()).v, 0.0);
    }

    #[test]
    fn one_octave_equals_the_basis() {
        let p = plan(Basis::Value, FbmMode::Standard, 64.0, 1);
        let w = WPos::from_metres(100, -37);
        let o = p.octaves[0];
        assert_eq!(p.eval(w), value2(o.key, &o.lattice(w)).v);
    }

    #[test]
    fn derivatives_match_finite_differences() {
        for basis in [Basis::Value, Basis::Gradient, Basis::Simplex] {
            for mode in [
                FbmMode::Standard,
                FbmMode::Ridged,
                FbmMode::Billow,
                FbmMode::Damped,
            ] {
                let p = plan(basis, mode, 256.0, 5);
                let mut bad = 0;
                let n = 300;
                for i in 0..n {
                    let w = WPos::new(
                        ((hash::hash(1, 2, i, 0, 0) as i64) << 12) - (1 << 43),
                        ((hash::hash(1, 3, i, 0, 0) as i64) << 12) - (1 << 43),
                    );
                    let s = p.eval_d(w);
                    let f = fd(&p, w, 1 << 26); // ~16 mm
                    let scale = 1.0 / 16.0; // finest frequency: 16 / 256 m
                    for (fa, da) in f.iter().zip(s.d) {
                        if (fa - da).abs() > 2e-3 * scale + 1e-2 * da.abs() {
                            bad += 1;
                        }
                    }
                }
                // Ridged and billow have creases at n = 0 where the derivative jumps.
                let allowed = if matches!(mode, FbmMode::Ridged | FbmMode::Billow) {
                    6
                } else {
                    0
                };
                assert!(bad <= allowed, "{basis:?} {mode:?}: {bad} mismatches");
            }
        }
    }

    #[test]
    fn ranges() {
        for mode in [
            FbmMode::Standard,
            FbmMode::Ridged,
            FbmMode::Billow,
            FbmMode::Damped,
        ] {
            let p = plan(Basis::Simplex, mode, 50.0, 6);
            for i in 0..2000 {
                let v = p.eval(WPos::new((i * 37) << 28, (-(i * 11)) << 29));
                assert!((-1.0001..=1.0001).contains(&v), "{mode:?} {v}");
            }
        }
    }

    /// Every basis and mode stays inside -1..1 over dense samples near the origin and far away
    /// (one octave shows the basis' own range, several the normalised sum).
    #[test]
    fn ranges_every_basis() {
        for basis in [Basis::Value, Basis::Gradient, Basis::Simplex] {
            for mode in [
                FbmMode::Standard,
                FbmMode::Ridged,
                FbmMode::Billow,
                FbmMode::Damped,
            ] {
                for oct in [1, 4] {
                    let p = plan(basis, mode, 3.0, oct);
                    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                    for i in 0..20_000i64 {
                        let w =
                            WPos::new(i * 0x1234_5679 - (1 << 40), (i * 0x0765_4321) ^ (1 << 33));
                        let v = p.eval(w);
                        assert!(v.is_finite());
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                    assert!(
                        lo >= -1.0001 && hi <= 1.0001,
                        "{basis:?} {mode:?} {oct}: {lo}..{hi}"
                    );
                    // Not degenerate: the samples spread over a good part of the range.
                    assert!(hi - lo > 0.3, "{basis:?} {mode:?} {oct}: {lo}..{hi}");
                }
            }
        }
    }

    fn region_field(r: Region) -> Field {
        Field::new(FieldKind::Height, r)
    }

    #[test]
    fn identical_for_1_and_4_threads_and_tiles() {
        let p = plan(Basis::Gradient, FbmMode::Standard, 300.0, 8);
        let r = Region::on_grid(2.0, -101, 37, 300, 200);
        let run = |threads: u32| {
            let pool = EvalPool::new("e3-test", threads, 0).expect("pool");
            pool.install(|| {
                let mut f = region_field(r);
                render(&mut f, |w| p.eval(w)).expect("render");
                f
            })
        };
        let a = run(1);
        let b = run(4);
        assert!(a.bits_eq(&b));
        assert!(a.all_finite());
        // 3 x 3 tiles at odd sizes equal the whole.
        for (tx, tw) in [(0u32, 97u32), (97, 101), (198, 102)] {
            for (ty, th) in [(0u32, 61u32), (61, 70), (131, 69)] {
                let tr = Region::on_grid(2.0, -101 + tx as i64, 37 + ty as i64, tw, th);
                let mut t = region_field(tr);
                render(&mut t, |w| p.eval(w)).expect("render");
                let whole = a.crop(&tr).expect("crop");
                assert!(t.bits_eq(&whole));
            }
        }
    }

    #[test]
    fn render_d_matches_eval_d() {
        let p = plan(Basis::Simplex, FbmMode::Ridged, 64.0, 3);
        let r = Region::on_grid(1.0, 5, 5, 33, 17);
        let mut v = Field::new(FieldKind::Height, r);
        let mut d = Field::new(FieldKind::Vector2, r);
        render_d(&mut v, &mut d, |w| p.eval_d(w)).expect("render_d");
        let g = Grid::from_region(&r).expect("grid");
        let s = p.eval_d(g.center(7, 9));
        assert_eq!(v.get(7, 9, 0), Some(s.v));
        assert_eq!(d.get(7, 9, 0), Some(s.d[0]));
        assert_eq!(d.get(7, 9, 1), Some(s.d[1]));
        let mut bad = Field::new(FieldKind::Color, r);
        assert!(render(&mut bad, |_| 0.0).is_err());
        assert!(render_d(&mut v.clone(), &mut bad, |w| p.eval_d(w)).is_err());
    }

    /// The far corner of the 256K grid over 16,384 m (px = 1/16 m).
    const FAR: i64 = 262_144 - 2048;

    #[test]
    fn no_banding_at_the_256k_far_corner() {
        // Period 0.5 m = 8 pixels; 4 octaves down to 1 pixel.
        let p = plan(Basis::Gradient, FbmMode::Standard, 0.5, 2);
        let row = |ix0: i64, iy: i64| -> Vec<f32> {
            let r = Region::on_grid(0.0625, ix0, iy, 2048, 1);
            let mut f = region_field(r);
            render(&mut f, |w| p.eval(w)).expect("render");
            f.data().to_vec()
        };
        let stats = |v: &[f32]| {
            let equal = v.windows(2).filter(|w| w[0] == w[1]).count();
            let max2 = v
                .windows(3)
                .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
                .fold(0.0f32, f32::max);
            (equal, max2)
        };
        let (eq_far, d2_far) = stats(&row(FAR, 262_143));
        let (eq_org, d2_org) = stats(&row(0, 0));
        assert_eq!(eq_far, 0, "flat steps at the far corner");
        assert_eq!(eq_org, 0);
        assert!(
            d2_far < 1.5 * d2_org && d2_org < 1.5 * d2_far,
            "{d2_far} vs {d2_org}"
        );
        // The f32 fraction carries the full 24 bits at the far corner: adjacent pixels differ
        // by exactly 1/8 lattice unit.
        let g = Grid::from_region(&Region::on_grid(0.0625, FAR, 0, 2, 1)).expect("grid");
        let o = &p.octaves[0];
        let a = lattice2(g.center(0, 0), o.freq);
        let b = lattice2(g.center(1, 0), o.freq);
        let ta = a.t()[0] + (a.cell[0] - b.cell[0]) as f32;
        assert_eq!(b.t()[0] - ta, 0.125);
    }

    // ---- The documented steps in 32-bit words only (the form of the WGSL port) ----

    /// 32 x 32 -> 64 bit product in 16-bit limbs (`cell_mul_wide` of `gpu::wgsl`).
    fn mul_wide(a: u32, b: u32) -> [u32; 2] {
        let (a0, a1, b0, b1) = (a & 0xffff, a >> 16, b & 0xffff, b >> 16);
        let p00 = a0 * b0;
        let p01 = a0 * b1;
        let p10 = a1 * b0;
        let p11 = a1 * b1;
        let mid = (p00 >> 16) + (p01 & 0xffff) + (p10 & 0xffff);
        let lo = (p00 & 0xffff) | (mid << 16);
        let hi = p11 + (p01 >> 16) + (p10 >> 16) + (mid >> 16);
        [lo, hi]
    }

    /// Adds `v` into `acc` at word `at` with carry (4 words, wrapping).
    fn add_at(acc: &mut [u32; 4], at: usize, v: u32) {
        let mut carry = v;
        for w in acc.iter_mut().skip(at) {
            let (s, c) = w.overflowing_add(carry);
            *w = s;
            carry = c as u32;
            if carry == 0 {
                break;
            }
        }
    }

    fn neg4(a: [u32; 4]) -> [u32; 4] {
        let mut r = a.map(|w| !w);
        add_at(&mut r, 0, 1);
        r
    }

    /// Signed (two words) times unsigned (two words): the 128-bit product in four words.
    fn mul_s64_u64(a: [u32; 2], b: [u32; 2]) -> [u32; 4] {
        let neg = (a[1] >> 31) == 1;
        let mag = if neg {
            let lo = (!a[0]).wrapping_add(1);
            let hi = (!a[1]).wrapping_add((lo == 0) as u32);
            [lo, hi]
        } else {
            a
        };
        let mut r = [0u32; 4];
        for (i, &x) in mag.iter().enumerate() {
            for (j, &y) in b.iter().enumerate() {
                let [lo, hi] = mul_wide(x, y);
                add_at(&mut r, i + j, lo);
                add_at(&mut r, i + j + 1, hi);
            }
        }
        if neg { neg4(r) } else { r }
    }

    fn words(v: i64) -> [u32; 2] {
        hash::cell_words(v)
    }

    fn from_words(w: [u32; 2]) -> i64 {
        ((w[1] as u64) << 32 | w[0] as u64) as i64
    }

    /// Step 2 in words: `((2 i + 1) * px_q) >> 1`.
    fn port_center(i: i64, px_q: u64) -> i64 {
        // 2i + 1 in two words.
        let w = words(i);
        let two_i1 = [(w[0] << 1) | 1, (w[1] << 1) | (w[0] >> 31)];
        let p = mul_s64_u64(two_i1, hash::u64_words(px_q));
        // >> 1 of the low 64 bits plus the bit of word 2.
        let lo = (p[0] >> 1) | (p[1] << 31);
        let hi = (p[1] >> 1) | (p[2] << 31);
        from_words([lo, hi])
    }

    /// Steps 5 and 6 in words.
    fn port_lattice(x_q: i64, f: Freq, off_cell: i64, off_frac: u32) -> (i64, u32) {
        let p = mul_s64_u64(words(x_q), hash::u64_words(f.0));
        let (frac, carry) = p[1].overflowing_add(off_frac);
        let oc = words(off_cell);
        let lo = p[2].wrapping_add(oc[0]);
        let c1 = (lo < p[2]) as u32;
        let lo2 = lo.wrapping_add(carry as u32);
        let c2 = (lo2 < lo) as u32;
        let hi = p[3].wrapping_add(oc[1]).wrapping_add(c1).wrapping_add(c2);
        (from_words([lo2, hi]), frac)
    }

    #[test]
    fn word_steps_reproduce_the_far_corner_values() {
        let px_q = 1u64 << 28; // 1/16 m
        for (basis, mode) in [
            (Basis::Gradient, FbmMode::Standard),
            (Basis::Value, FbmMode::Ridged),
            (Basis::Simplex, FbmMode::Billow),
        ] {
            let p = Fbm::new(
                NoiseKey::new(0xDEAD_BEEF_0042, 3),
                basis,
                mode,
                3.7,
                12,
                1.93,
                0.55,
            )
            .expect("fbm")
            .plan()
            .expect("plan");
            let r = Region::on_grid(0.0625, 262_144 - 16, 262_144 - 16, 16, 16);
            let mut f = region_field(r);
            render(&mut f, |w| p.eval(w)).expect("render");
            for y in 0..16u32 {
                for x in 0..16u32 {
                    let ix = 262_144 - 16 + x as i64;
                    let iy = 262_144 - 16 + y as i64;
                    let wx = port_center(ix, px_q);
                    let wy = port_center(iy, px_q);
                    let mut v = 0.0f32;
                    for o in &p.octaves {
                        let (cx, fx) = port_lattice(wx, o.freq, o.off.cell[0], o.off.frac[0]);
                        let (cy, fy) = port_lattice(wy, o.freq, o.off.cell[1], o.off.frac[1]);
                        let lp = LPos2 {
                            cell: [cx, cy],
                            frac: [fx, fy],
                        };
                        assert_eq!(lp, o.lattice(WPos::new(wx, wy)));
                        let s = basis.sample(o.key, &lp);
                        v += o.amp
                            * match mode {
                                FbmMode::Standard => s.v,
                                FbmMode::Ridged => {
                                    let r = 1.0 - s.v.abs();
                                    2.0 * r * r - 1.0
                                }
                                FbmMode::Billow => 2.0 * s.v.abs() - 1.0,
                                FbmMode::Damped => unreachable!(),
                            };
                    }
                    v *= p.norm;
                    assert_eq!(v.to_bits(), f.get(x, y, 0).unwrap_or(f32::NAN).to_bits());
                }
            }
        }
        // Negative positions take the same word path.
        let f = Freq::from_period_m(3.0).expect("freq");
        for x in [-1i64, -(1 << 40) - 12_345, i64::MIN / 4] {
            let (c, fr) = port_lattice(x, f, -7, 0xFFFF_FFFF);
            let l = lattice2(WPos::new(x, 0), f).offset(&LOff {
                cell: [-7, 0],
                frac: [0xFFFF_FFFF, 0],
            });
            assert_eq!((c, fr), (l.cell[0], l.frac[0]));
            assert_eq!(
                port_center(x / 1024, 3 << 20),
                Grid::new(0, 0, 1, 1, 3 << 20)
                    .expect("g")
                    .center_of(x / 1024)
            );
        }
    }
}
