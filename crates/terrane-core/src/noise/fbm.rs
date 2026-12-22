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
//! Octave fade (HR7, [`FbmPlan::faded`]): octaves shorter than two pixels of a request fade
//! out and those of one pixel or less are skipped; the faded part of a term becomes its mean
//! ([`FbmPlan::bias`]). Method and papers: the comment above [`FADE_SKIP_PX`].
//!
//! Field rendering goes through `ops::par` bands: every pixel is computed by itself, so the result
//! does not depend on the thread count or the tile split.
//!
//! # Speed (plan 2.3 rule 11: pointwise work at most 100 ns per pixel per core)
//!
//! Two paths give the same bits (tests in `bit_identity` compare both with the scalar code of
//! M0 E3 on random regions):
//!
//! - **Many positions** ([`FbmPlan::eval_many`], with [`render_many`];
//!   `cellular::cellular2_many`, `warp::Warp::apply_many`): octave by octave over chunks of 64
//!   positions; the corners of a lattice cell are hashed once while the positions stay in it
//!   (`value::QuadCache`), the y lattice axis is reused along a row, and the float part runs as
//!   a loop without branches that the compiler vectorises. **Nodes should use this path.**
//! - **One position** ([`FbmPlan::eval`] inside [`render`]): every call computes every corner.
//!
//! Measured with `cargo bench -p terrane-core --bench noise` (criterion, release, 512 x 512,
//! period 128 m at 1 m pixels, 4-core shared VM, 2026-12-18), ns per pixel at 1 thread / 4
//! threads:
//!
//! | Kernel | many positions | one position |
//! |---|---:|---:|
//! | fBm 8 octaves, value | 38 / 12 | 179 / 46 |
//! | fBm 8 octaves, gradient | 48 / 13 | 190 / 51 |
//! | fBm 8 octaves, simplex | 75 / 21 | 231 / 63 |
//! | cellular F1 (period 16 m) | 58 / 16 | 183 / 51 |
//! | warp (4-octave gradient) + fBm 4 | 66 / 18 | 316 / 83 |
//!
//! At this setting (base period 128 pixels) the many-positions path meets the guideline for 8
//! octaves of every basis. The cost grows about linearly with the octave count (about 5 ns per
//! octave and pixel for value noise, 6 for gradient and 9 for simplex noise at 1 thread), so
//! sums of about 12 or more simplex octaves, about 17 or more gradient octaves, or several warp
//! iterations exceed 100 ns per pixel per core: their node docs must say so. The
//! one-position path costs 180-320 ns per pixel (above the guideline); it is meant for scattered
//! single lookups, not for filling fields. Positions far apart (scattered points) gain less from
//! the cache than pixel rows.
//!
//! The gain also depends on the pixel size: it comes from pixels that share a lattice cell, so
//! every octave whose period is shorter than about two pixels gains little. Measured with the
//! same 8-octave sums at 1 thread on the same machine under load (verifier, 2026-12-18; base
//! period 128 pixels took 48 / 60 / 96 ns per pixel then, value / gradient / simplex): base
//! period 16 pixels (8 m pixels at 128 m) 93 / 94 / 142, base period 8 pixels 105 / 105 / 154,
//! base period 4 pixels 119 / 116 / 166, one-position path 225-310 in every case. So at coarse
//! pixel sizes (zoomed-out views, small low-resolution previews) or short periods, 8-octave sums
//! stay above 100 ns per pixel per core, simplex sums clearly: node docs must say so too.

use super::gradient::{dir2, gradient2_dirs, gradient2_h};
use super::simplex::{simplex2_cell, simplex2_corners, simplex2_h, simplex2_kernel_f};
use super::value::{
    Freq, Grid, KeyHash, LOff, LPos2, Lac, NoiseKey, QuadCache, Sample2, WPos, lattice_axis,
    lattice2, value2_h, value2_values,
};
use crate::error::NodeError;
use crate::field::Field;
use crate::ops::hash;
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
        self.sample_h(&KeyHash::new(key), p)
    }

    /// [`Basis::sample`] with a precomputed key state.
    #[inline]
    pub fn sample_h(self, kh: &KeyHash, p: &LPos2) -> Sample2 {
        match self {
            Basis::Value => value2_h(kh, p),
            Basis::Gradient => gradient2_h(kh, p),
            Basis::Simplex => simplex2_h(kh, p),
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
                kh: KeyHash::new(self.key.octave(k)),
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
            bias: 0.0,
        })
    }
}

/// One octave of a plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Octave {
    pub key: NoiseKey,
    /// The hash state of `key` (speed only).
    pub kh: KeyHash,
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

    /// Axis `a` (0: x, 1: y) of [`Octave::lattice`] at the coordinate `q` (Q32.32): the cell
    /// and fraction word of step 5 plus the octave offset of step 6, as `LPos::offset` adds it.
    #[inline]
    pub fn axis(&self, a: usize, q: i64) -> (i64, u32) {
        let (c, f) = lattice_axis(q, self.freq);
        let (f, carry) = f.overflowing_add(self.off.frac[a]);
        (
            c.wrapping_add(self.off.cell[a]).wrapping_add(carry as i64),
            f,
        )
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
    /// Added to the sum before it is normalised: the mean of the octaves that
    /// [`FbmPlan::with_octave_weights`] faded out (0 for a plan from [`Fbm::plan`]).
    pub bias: f32,
}

impl FbmPlan {
    /// The value at `w`.
    pub fn eval(&self, w: WPos) -> f32 {
        self.sum::<false>(w).v
    }

    /// The values at many positions: `out[i] = self.eval(ps[i])`, the same bits, filled up to the
    /// shorter length. Several times faster than [`FbmPlan::eval`] for nearby positions in order
    /// (a row of pixels, or a warped row); see "Speed" in the module docs. The sum keeps the
    /// octave order of `eval`, and every float operation is the same.
    pub fn eval_many(&self, ps: &[WPos], out: &mut [f32]) {
        let n = ps.len().min(out.len());
        let (ps, out) = (&ps[..n], &mut out[..n]);
        out.fill(0.0);
        let damped = self.mode == FbmMode::Damped;
        let mut damp = if damped {
            vec![[0.0f32; 2]; n]
        } else {
            Vec::new()
        };
        let mut buf = Chunk::default();
        for o in &self.octaves {
            let mut st = OctaveState::default();
            for (c, (pc, oc)) in ps.chunks(CHUNK).zip(out.chunks_mut(CHUNK)).enumerate() {
                let m = pc.len();
                match (self.basis, damped) {
                    (Basis::Value, false) => buf.value::<false>(o, &mut st, pc),
                    (Basis::Value, true) => buf.value::<true>(o, &mut st, pc),
                    (Basis::Gradient, false) => buf.gradient::<false>(o, &mut st, pc),
                    (Basis::Gradient, true) => buf.gradient::<true>(o, &mut st, pc),
                    (Basis::Simplex, false) => buf.simplex::<false>(o, &mut st, pc),
                    (Basis::Simplex, true) => buf.simplex::<true>(o, &mut st, pc),
                }
                let sv = &buf.sv[..m];
                let a = o.amp;
                match self.mode {
                    FbmMode::Standard => {
                        for (v, s) in oc.iter_mut().zip(sv) {
                            *v += a * s;
                        }
                    }
                    FbmMode::Ridged => {
                        for (v, s) in oc.iter_mut().zip(sv) {
                            let r = 1.0 - s.abs();
                            *v += a * (2.0 * r * r - 1.0);
                        }
                    }
                    FbmMode::Billow => {
                        for (v, s) in oc.iter_mut().zip(sv) {
                            *v += a * (2.0 * s.abs() - 1.0);
                        }
                    }
                    FbmMode::Damped => {
                        let dc = &mut damp[c * CHUNK..c * CHUNK + m];
                        for (k, (v, dm)) in oc.iter_mut().zip(dc).enumerate() {
                            dm[0] += buf.sd[0][k];
                            dm[1] += buf.sd[1][k];
                            *v += a * sv[k] / (1.0 + dm[0] * dm[0] + dm[1] * dm[1]);
                        }
                    }
                }
            }
        }
        if self.bias != 0.0 {
            for v in out.iter_mut() {
                *v += self.bias;
            }
        }
        for v in out.iter_mut() {
            *v *= self.norm;
        }
    }

    /// Value and derivative per metre at `w`.
    pub fn eval_d(&self, w: WPos) -> Sample2 {
        if self.mode != FbmMode::Damped {
            return self.sum::<true>(w);
        }
        let v = self.sum::<false>(w).v;
        let last = self.octaves.last().map(|o| o.freq.0).unwrap_or(1).max(1);
        // Step: 1/256 of the finest period, in Q32.32 metres (at least one unit).
        let step = (((1u128 << 64) / last as u128) >> 8).clamp(1, 1 << 40) as i64;
        let step_m = step as f32 * super::value::INV_2_32;
        let sv = |q: WPos| self.sum::<false>(q).v;
        let dx = (sv(w.offset(step, 0)) - sv(w.offset(-step, 0))) / (2.0 * step_m);
        let dy = (sv(w.offset(0, step)) - sv(w.offset(0, -step))) / (2.0 * step_m);
        Sample2 { v, d: [dx, dy] }
    }

    /// The sum at `w`; the derivative only when `D` (the value is the same either way: the
    /// derivative terms never feed into it).
    fn sum<const D: bool>(&self, w: WPos) -> Sample2 {
        let mut v = 0.0f32;
        let mut d = [0.0f32; 2];
        let mut damp = [0.0f32; 2];
        for o in &self.octaves {
            let s = self.basis.sample_h(&o.kh, &o.lattice(w));
            let fk = o.freq_f32;
            match self.mode {
                FbmMode::Standard => {
                    v += o.amp * s.v;
                    if D {
                        d[0] += o.amp * s.d[0] * fk;
                        d[1] += o.amp * s.d[1] * fk;
                    }
                }
                FbmMode::Ridged => {
                    let r = 1.0 - s.v.abs();
                    let sg = if s.v < 0.0 { -1.0 } else { 1.0 };
                    v += o.amp * (2.0 * r * r - 1.0);
                    if D {
                        let k = o.amp * -4.0 * r * sg * fk;
                        d[0] += k * s.d[0];
                        d[1] += k * s.d[1];
                    }
                }
                FbmMode::Billow => {
                    let sg = if s.v < 0.0 { -1.0 } else { 1.0 };
                    v += o.amp * (2.0 * s.v.abs() - 1.0);
                    if D {
                        let k = o.amp * 2.0 * sg * fk;
                        d[0] += k * s.d[0];
                        d[1] += k * s.d[1];
                    }
                }
                FbmMode::Damped => {
                    damp[0] += s.d[0];
                    damp[1] += s.d[1];
                    v += o.amp * s.v / (1.0 + damp[0] * damp[0] + damp[1] * damp[1]);
                }
            }
        }
        if self.bias != 0.0 {
            v += self.bias;
        }
        Sample2 {
            v: v * self.norm,
            d: [d[0] * self.norm, d[1] * self.norm],
        }
    }
}

// ---- Octave fade by pixel size (HR7) ------------------------------------------------------
//
// An octave whose period is shorter than about two pixels cannot be shown: point samples of it
// alias into noise that changes with the pixel grid (shimmer when the view zooms) and cost as
// much as a visible octave. The clamping idea of Norton, Rockwood and Skolmoski 1982
// ("Clamping: a method of antialiased textured surfaces by bandwidth limiting in object
// space", SIGGRAPH) replaces such a term by its average value and fades it in over about one
// octave of frequency; Lagae et al. 2010 (procedural noise survey, antialiasing section) and
// Musgrave in Ebert et al. 2003 (fade the highest octave in, stop at the pixel size) describe
// the same for fractal sums. Here an octave of period `P` pixels gets the weight
// `smoothstep(1, 2, P)`: full weight from 2 pixels (the Nyquist period), faded out below and
// skipped at 1 pixel and below. Wider edges (2 and 4 pixels, as first planned) removed more
// visible detail than they removed aliasing: measured against the box-filtered result of a
// 4 or 8 times finer request, they made coarse fBm of roughness 0.5 worse than no fade, while
// 1 and 2 pixels brought every kind and roughness tested 15-75% closer (HR7 handoff). The
// faded part of a term is replaced by the term's mean (0 for the standard sum, a
// constant for the folded ridged and billow terms, `octave_term_mean`), which is what a box
// filter of the fine octave tends to. The weights depend only on the pixel size, so every tile
// of one request uses the same plan.

/// Octaves whose period is at most this many pixels are skipped (weight 0): the pixel size.
pub const FADE_SKIP_PX: u32 = 1;
/// Octaves whose period is at least this many pixels keep their full weight 1: the Nyquist
/// period of the pixel grid.
pub const FADE_FULL_PX: u32 = 2;

/// The mean of the ridged term `2 (1 - |n|)^2 - 1` of one octave, by basis (value, gradient,
/// simplex). Measured over 2^20 positions per basis (test `term_means_match_the_constants`).
pub const RIDGED_TERM_MEAN: [f32; 3] = [-0.1058, 0.1891, -0.2860];
/// The mean of the billow term `2 |n| - 1` of one octave, by basis (value, gradient, simplex).
/// Measured as [`RIDGED_TERM_MEAN`].
pub const BILLOW_TERM_MEAN: [f32; 3] = [-0.2422, -0.5015, -0.0677];

/// The fade weight of an octave of frequency `freq` on pixels of `px_q` metres (Q32.32):
/// `smoothstep(FADE_SKIP_PX, FADE_FULL_PX, P)` with `P` the period in pixels. `P` is found in
/// integers (Q16.16, `2^80 / (freq * px_q)`), so the weight has the same bits on every machine.
pub fn octave_fade_weight(freq: Freq, px_q: u64) -> f32 {
    let cycles_per_px_q64 = freq.0 as u128 * px_q as u128;
    if cycles_per_px_q64 == 0 {
        return 1.0;
    }
    let period_px_q16 = (1u128 << 80) / cycles_per_px_q64;
    let skip = u128::from(FADE_SKIP_PX) << 16;
    let full = u128::from(FADE_FULL_PX) << 16;
    if period_px_q16 <= skip {
        return 0.0;
    }
    if period_px_q16 >= full {
        return 1.0;
    }
    // both below 2^18: exact as f32
    let t = (period_px_q16 - skip) as f32 / (full - skip) as f32;
    t * t * (3.0 - 2.0 * t)
}

/// The mean of one octave's term in mode `mode` (before its amplitude): what the term averages
/// to over an area much larger than its period.
pub fn octave_term_mean(basis: Basis, mode: FbmMode) -> f32 {
    let b = match basis {
        Basis::Value => 0,
        Basis::Gradient => 1,
        Basis::Simplex => 2,
    };
    match mode {
        FbmMode::Standard | FbmMode::Damped => 0.0,
        FbmMode::Ridged => RIDGED_TERM_MEAN[b],
        FbmMode::Billow => BILLOW_TERM_MEAN[b],
    }
}

impl FbmPlan {
    /// The fade weight of every octave on pixels of `px_q` metres (Q32.32), see
    /// [`octave_fade_weight`].
    pub fn octave_fade_weights(&self, px_q: u64) -> Vec<f32> {
        self.octaves
            .iter()
            .map(|o| octave_fade_weight(o.freq, px_q))
            .collect()
    }

    /// The plan with the amplitude of octave `k` times `weights[k]` (clamped to `0..1`; a
    /// missing or non-finite weight is 1). The faded part `(1 - w) a_k` of each term goes to
    /// [`FbmPlan::bias`] times the term's mean; an octave of weight 0 is dropped (not
    /// evaluated). The normalisation stays that of the full sum. With every weight 1 the plan is
    /// unchanged, so it gives the same bits.
    pub fn with_octave_weights(&self, weights: &[f32]) -> FbmPlan {
        let mean = octave_term_mean(self.basis, self.mode);
        let mut bias = self.bias;
        let mut octaves = Vec::with_capacity(self.octaves.len());
        for (k, o) in self.octaves.iter().enumerate() {
            let w = match weights.get(k) {
                Some(w) if w.is_finite() => w.clamp(0.0, 1.0),
                _ => 1.0,
            };
            if w == 1.0 {
                octaves.push(*o);
                continue;
            }
            bias += (1.0 - w) * o.amp * mean;
            if w > 0.0 {
                octaves.push(Octave {
                    amp: o.amp * w,
                    ..*o
                });
            }
        }
        FbmPlan {
            basis: self.basis,
            mode: self.mode,
            octaves,
            norm: self.norm,
            bias,
        }
    }

    /// The plan faded for pixels of `px_q` metres (Q32.32): octaves shorter than
    /// [`FADE_FULL_PX`] pixels fade out, octaves of [`FADE_SKIP_PX`] pixels or less are
    /// skipped.
    pub fn faded(&self, px_q: u64) -> FbmPlan {
        self.with_octave_weights(&self.octave_fade_weights(px_q))
    }
}

/// Positions per chunk of [`FbmPlan::eval_many`]: the chunk buffers stay in the L1 cache.
const CHUNK: usize = 64;

/// The per-octave state of [`FbmPlan::eval_many`]: the corner caches and the lattice row of the
/// last position (positions of a pixel row share their y).
#[derive(Default)]
struct OctaveState {
    values: QuadCache<f32>,
    dirs: QuadCache<[f32; 2]>,
    y: Option<(i64, i64, u32)>,
}

impl OctaveState {
    /// The lattice axis y of `w` in octave `o` (steps 5 and 6), reused while `w.y` repeats.
    #[inline]
    fn y(&mut self, o: &Octave, wy: i64) -> (i64, u32) {
        match self.y {
            Some((y, c, f)) if y == wy => (c, f),
            _ => {
                let (c, f) = o.axis(1, wy);
                self.y = Some((wy, c, f));
                (c, f)
            }
        }
    }
}

/// The f32 fraction of a fraction word (step 7).
#[inline]
fn frac_t(f: u32) -> f32 {
    (f >> 8) as f32 * super::value::INV_2_24
}

/// Chunk buffers of [`FbmPlan::eval_many`], structure of arrays. Each basis fills them in two
/// passes: an integer pass per position (lattice position, cached corners) and a float pass
/// without branches over the whole chunk, which the compiler can run in vector lanes. The float
/// pass calls the same functions as the pointwise basis, so the bits are the same.
struct Chunk {
    t: [[f32; CHUNK]; 2],
    /// Corner data: 4 values (value noise), 8 direction components (gradient: corner `c`,
    /// axis `a` at `2 c + a`), or 6 components of 3 directions plus the triangle in `lower`
    /// (1 for the lower triangle, 0 for the upper one).
    g: [[f32; CHUNK]; 8],
    lower: [f32; CHUNK],
    sv: [f32; CHUNK],
    sd: [[f32; CHUNK]; 2],
}

impl Default for Chunk {
    fn default() -> Self {
        Self {
            t: [[0.0; CHUNK]; 2],
            g: [[0.0; CHUNK]; 8],
            lower: [0.0; CHUNK],
            sv: [0.0; CHUNK],
            sd: [[0.0; CHUNK]; 2],
        }
    }
}

impl Chunk {
    #[inline]
    fn put(&mut self, k: usize, s: Sample2, deriv: bool) {
        self.sv[k] = s.v;
        if deriv {
            self.sd[0][k] = s.d[0];
            self.sd[1][k] = s.d[1];
        }
    }

    fn value<const D: bool>(&mut self, o: &Octave, st: &mut OctaveState, ps: &[WPos]) {
        for (k, w) in ps.iter().take(CHUNK).enumerate() {
            let (cx, fx) = o.axis(0, w.x);
            let (cy, fy) = st.y(o, w.y);
            let c = st.values.get(&o.kh, cx, cy, hash::to_signed);
            self.t[0][k] = frac_t(fx);
            self.t[1][k] = frac_t(fy);
            for (a, v) in c.into_iter().enumerate() {
                self.g[a][k] = v;
            }
        }
        for k in 0..ps.len().min(CHUNK) {
            let c = [self.g[0][k], self.g[1][k], self.g[2][k], self.g[3][k]];
            let s = value2_values(c, [self.t[0][k], self.t[1][k]]);
            self.put(k, s, D);
        }
    }

    fn gradient<const D: bool>(&mut self, o: &Octave, st: &mut OctaveState, ps: &[WPos]) {
        for (k, w) in ps.iter().take(CHUNK).enumerate() {
            let (cx, fx) = o.axis(0, w.x);
            let (cy, fy) = st.y(o, w.y);
            let c = st.dirs.get(&o.kh, cx, cy, dir2);
            self.t[0][k] = frac_t(fx);
            self.t[1][k] = frac_t(fy);
            for (a, d) in c.into_iter().enumerate() {
                self.g[2 * a][k] = d[0];
                self.g[2 * a + 1][k] = d[1];
            }
        }
        for k in 0..ps.len().min(CHUNK) {
            let g = [0, 1, 2, 3].map(|a| [self.g[2 * a][k], self.g[2 * a + 1][k]]);
            let s = gradient2_dirs(g, [self.t[0][k], self.t[1][k]]);
            self.put(k, s, D);
        }
    }

    fn simplex<const D: bool>(&mut self, o: &Octave, st: &mut OctaveState, ps: &[WPos]) {
        for (k, w) in ps.iter().take(CHUNK).enumerate() {
            let (cx, fx) = o.axis(0, w.x);
            let (cy, fy) = st.y(o, w.y);
            let p = LPos2 {
                cell: [cx, cy],
                frac: [fx, fy],
            };
            let (g, lower, x0) = simplex2_corners(&o.kh, &mut st.dirs, &simplex2_cell(&p));
            self.t[0][k] = x0[0];
            self.t[1][k] = x0[1];
            self.lower[k] = if lower { 1.0 } else { 0.0 };
            for (a, d) in g.into_iter().enumerate() {
                self.g[2 * a][k] = d[0];
                self.g[2 * a + 1][k] = d[1];
            }
        }
        for k in 0..ps.len().min(CHUNK) {
            let g = [0, 1, 2].map(|a| [self.g[2 * a][k], self.g[2 * a + 1][k]]);
            let s = simplex2_kernel_f(g, self.lower[k], [self.t[0][k], self.t[1][k]]);
            self.put(k, s, D);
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

/// Fills the single-channel field `out` row by row: `f(ps, row)` receives the pixel centres of
/// one row of its region and writes their values (through `ops::par` bands). With
/// `|ps, row| plan.eval_many(ps, row)` it gives the bits of `render(out, |w| plan.eval(w))`,
/// faster. Errors as [`render`].
pub fn render_many(
    out: &mut Field,
    f: impl Fn(&[WPos], &mut [f32]) + Sync,
) -> Result<(), NodeError> {
    if out.channels != 1 {
        return Err(NodeError::Contract(
            "noise::render_many needs a 1-channel field".into(),
        ));
    }
    let g = Grid::from_region(&out.region)?;
    let w = g.w as usize;
    let xs: Vec<i64> = (0..g.w).map(|x| g.center_of(g.ix0 + x as i64)).collect();
    par::for_rows_mut(out, |rows, band| {
        let mut ps = vec![WPos::default(); w];
        for (ry, row) in rows.zip(band.chunks_mut(w.max(1))) {
            let y = g.center_of(g.iy0 + ry as i64);
            for (p, &x) in ps.iter_mut().zip(&xs) {
                *p = WPos::new(x, y);
            }
            f(&ps, row);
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
    use super::super::value::value2;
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

/// Bit identity of the fast paths (precomputed hash state, cached corners, `eval_many`,
/// `render_many`, `cellular2_many`, `apply_many`) against the scalar code as it was before
/// (copied here verbatim, hashing every lattice point with `NoiseKey::hash2`).
#[cfg(test)]
mod bit_identity {
    use super::super::cellular::{CellSample, SALT_Y as CELL_SALT_Y, cellular2, cellular2_many};
    use super::super::gradient::{dir2, gradient2};
    use super::super::simplex::{G2, SCALE2 as S_SCALE2, simplex2, skew2};
    use super::super::value::{KeyHash, LPos, QuadCache, quintic, value2};
    use super::super::warp::Warp;
    use super::*;
    use crate::eval::threads::EvalPool;
    use crate::field::FieldKind;
    use crate::ops::hash;
    use crate::region::Region;

    // ---- the old scalar code ----

    fn value2_ref(key: NoiseKey, p: &LPos2) -> Sample2 {
        let [cx, cy] = p.cell;
        let [tx, ty] = p.t();
        let cx1 = cx.wrapping_add(1);
        let cy1 = cy.wrapping_add(1);
        let a = hash::to_signed(key.hash2(cx, cy));
        let b = hash::to_signed(key.hash2(cx1, cy));
        let c = hash::to_signed(key.hash2(cx, cy1));
        let d = hash::to_signed(key.hash2(cx1, cy1));
        let (ux, dux) = quintic(tx);
        let (uy, duy) = quintic(ty);
        let k1 = b - a;
        let k2 = c - a;
        let k3 = a - b - c + d;
        Sample2 {
            v: a + k1 * ux + k2 * uy + k3 * ux * uy,
            d: [dux * (k1 + k3 * uy), duy * (k2 + k3 * ux)],
        }
    }

    fn gradient2_ref(key: NoiseKey, p: &LPos2) -> Sample2 {
        let [cx, cy] = p.cell;
        let [tx, ty] = p.t();
        let cx1 = cx.wrapping_add(1);
        let cy1 = cy.wrapping_add(1);
        let g00 = dir2(key.hash2(cx, cy));
        let g10 = dir2(key.hash2(cx1, cy));
        let g01 = dir2(key.hash2(cx, cy1));
        let g11 = dir2(key.hash2(cx1, cy1));
        let n00 = g00[0] * tx + g00[1] * ty;
        let n10 = g10[0] * (tx - 1.0) + g10[1] * ty;
        let n01 = g01[0] * tx + g01[1] * (ty - 1.0);
        let n11 = g11[0] * (tx - 1.0) + g11[1] * (ty - 1.0);
        let (ux, dux) = quintic(tx);
        let (uy, duy) = quintic(ty);
        let k1 = n10 - n00;
        let k2 = n01 - n00;
        let k3 = n00 - n10 - n01 + n11;
        let v = n00 + k1 * ux + k2 * uy + k3 * ux * uy;
        let mut d = [0.0f32; 2];
        for a in 0..2 {
            let ga = g00[a]
                + ux * (g10[a] - g00[a])
                + uy * (g01[a] - g00[a])
                + ux * uy * (g00[a] - g10[a] - g01[a] + g11[a]);
            d[a] = ga;
        }
        d[0] += dux * (k1 + k3 * uy);
        d[1] += duy * (k2 + k3 * ux);
        let sc = super::super::gradient::SCALE2;
        Sample2 {
            v: v * sc,
            d: [d[0] * sc, d[1] * sc],
        }
    }

    fn corner2_ref(g: [f32; 2], x: f32, y: f32) -> (f32, [f32; 2]) {
        let t = 0.5 - x * x - y * y;
        if t <= 0.0 {
            return (0.0, [0.0, 0.0]);
        }
        let t2 = t * t;
        let t4 = t2 * t2;
        let gd = g[0] * x + g[1] * y;
        let k = -8.0 * t2 * t * gd;
        (t4 * gd, [k * x + t4 * g[0], k * y + t4 * g[1]])
    }

    fn small_to_f32_ref(q: i128) -> f32 {
        let s = (q >> 9).clamp(i32::MIN as i128, i32::MAX as i128) as i32;
        s as f32 * (1.0 / 8_388_608.0)
    }

    fn simplex2_ref(key: NoiseKey, p: &LPos2) -> Sample2 {
        let ([i, j], [qx, qy]) = skew2(p);
        let x0 = small_to_f32_ref(qx);
        let y0 = small_to_f32_ref(qy);
        let (i1, j1) = if qx > qy { (1i64, 0i64) } else { (0, 1) };
        let x1 = x0 - i1 as f32 + G2;
        let y1 = y0 - j1 as f32 + G2;
        let x2 = x0 - 1.0 + 2.0 * G2;
        let y2 = y0 - 1.0 + 2.0 * G2;
        let g0 = dir2(key.hash2(i, j));
        let g1 = dir2(key.hash2(i.wrapping_add(i1), j.wrapping_add(j1)));
        let g2 = dir2(key.hash2(i.wrapping_add(1), j.wrapping_add(1)));
        let (n0, d0) = corner2_ref(g0, x0, y0);
        let (n1, d1) = corner2_ref(g1, x1, y1);
        let (n2, d2) = corner2_ref(g2, x2, y2);
        Sample2 {
            v: S_SCALE2 * (n0 + n1 + n2),
            d: [
                S_SCALE2 * (d0[0] + d1[0] + d2[0]),
                S_SCALE2 * (d0[1] + d1[1] + d2[1]),
            ],
        }
    }

    fn feature_point_ref(key: NoiseKey, cx: i64, cy: i64, jitter: f32) -> ([f32; 2], u32) {
        let j = if jitter.is_finite() {
            jitter.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let h = key.hash2(cx, cy);
        let ux = hash::to_unit(h);
        let uy = hash::to_unit(hash::fmix(h ^ CELL_SALT_Y));
        ([0.5 + j * (ux - 0.5), 0.5 + j * (uy - 0.5)], h)
    }

    fn cellular2_ref(key: NoiseKey, p: &LPos2, jitter: f32) -> CellSample {
        let [cx, cy] = p.cell;
        let [tx, ty] = p.t();
        let mut best = (f32::INFINITY, [0.0f32; 2], 0u32, [cx, cy]);
        let mut second = (f32::INFINITY, [0.0f32; 2]);
        for j in -2i64..=2 {
            for i in -2i64..=2 {
                let c = [cx.wrapping_add(i), cy.wrapping_add(j)];
                let (fp, h) = feature_point_ref(key, c[0], c[1], jitter);
                let dv = [i as f32 + fp[0] - tx, j as f32 + fp[1] - ty];
                let d2 = dv[0] * dv[0] + dv[1] * dv[1];
                if d2 < best.0 {
                    second = (best.0, best.1);
                    best = (d2, dv, h, c);
                } else if d2 < second.0 {
                    second = (d2, dv);
                }
            }
        }
        let grad = |d2: f32, dv: [f32; 2]| {
            let d = d2.sqrt();
            if d > 0.0 {
                (d, [-dv[0] / d, -dv[1] / d])
            } else {
                (0.0, [0.0, 0.0])
            }
        };
        let (f1, d1) = grad(best.0, best.1);
        let (f2, d2) = grad(second.0, second.1);
        CellSample {
            f1,
            f2,
            d1,
            d2,
            id: best.2,
            cell: best.3,
        }
    }

    fn basis_ref(b: Basis, key: NoiseKey, p: &LPos2) -> Sample2 {
        match b {
            Basis::Value => value2_ref(key, p),
            Basis::Gradient => gradient2_ref(key, p),
            Basis::Simplex => simplex2_ref(key, p),
        }
    }

    /// The old `FbmPlan::sum` (value and derivative).
    fn sum_ref(p: &FbmPlan, w: WPos) -> Sample2 {
        let mut v = 0.0f32;
        let mut d = [0.0f32; 2];
        let mut damp = [0.0f32; 2];
        for o in &p.octaves {
            let s = basis_ref(p.basis, o.key, &lattice2(w, o.freq).offset(&o.off));
            let fk = o.freq_f32;
            match p.mode {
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
            v: v * p.norm,
            d: [d[0] * p.norm, d[1] * p.norm],
        }
    }

    // ---- inputs ----

    const BASES: [Basis; 3] = [Basis::Value, Basis::Gradient, Basis::Simplex];
    const MODES: [FbmMode; 4] = [
        FbmMode::Standard,
        FbmMode::Ridged,
        FbmMode::Billow,
        FbmMode::Damped,
    ];

    fn rnd(i: u32, salt: u32) -> u32 {
        hash::hash(0x5EED, salt, i as i64, 0, 0)
    }

    /// A random lattice position: cells up to +-2^40 (and near the i64 ends), any fraction.
    fn rnd_lpos(i: u32) -> LPos2 {
        let wide = |a: u32, b: u32| ((a as i64) << 32 | b as i64) >> 23;
        let mut cell = [wide(rnd(i, 1), rnd(i, 2)), wide(rnd(i, 3), rnd(i, 4))];
        if i.is_multiple_of(16) {
            cell[0] = i64::MAX - (rnd(i, 5) % 3) as i64;
        }
        if i % 16 == 1 {
            cell[1] = i64::MIN + (rnd(i, 6) % 3) as i64;
        }
        LPos {
            cell,
            frac: [rnd(i, 7), rnd(i, 8)],
        }
    }

    /// Random regions: pixel sizes 1/16 m to 8 m, corners up to about +-2^29 m (and the 256K far
    /// corner), odd sizes.
    fn rnd_regions() -> Vec<Region> {
        let mut v = vec![
            Region::on_grid(1.0, 0, 0, 67, 5),
            Region::on_grid(0.0625, 262_144 - 70, 262_143 - 4, 70, 4),
        ];
        for i in 0..10u32 {
            let px = [0.0625, 0.25, 0.5, 1.0, 2.0, 3.0, 8.0][(rnd(i, 20) % 7) as usize];
            let lim = (1i64 << 29) / (px as i64).max(1);
            let ix = (rnd(i, 21) as i64 % lim) - lim / 2;
            let iy = (rnd(i, 22) as i64 % lim) - lim / 2;
            v.push(Region::on_grid(
                px,
                ix,
                iy,
                1 + rnd(i, 23) % 90,
                1 + rnd(i, 24) % 6,
            ));
        }
        v
    }

    fn rnd_plan(i: u32, basis: Basis, mode: FbmMode) -> FbmPlan {
        let period = [0.3f32, 1.0, 7.5, 64.0, 128.0, 1000.0][(rnd(i, 30) % 6) as usize];
        let oct = 1 + rnd(i, 31) % 9;
        let lac = [2.0f32, 1.5, 3.25][(rnd(i, 32) % 3) as usize];
        let key = NoiseKey::new(rnd(i, 33) as u64 * 0x1_0001, rnd(i, 34));
        Fbm::new(key, basis, mode, period, oct, lac, 0.55)
            .expect("fbm")
            .plan()
            .expect("plan")
    }

    fn render_ref(p: &FbmPlan, r: Region) -> Field {
        let g = Grid::from_region(&r).expect("grid");
        let mut f = Field::new(FieldKind::Height, r);
        for y in 0..r.h {
            for x in 0..r.w {
                let v = sum_ref(p, g.center(x, y)).v;
                assert!(f.set(x, y, 0, v));
            }
        }
        f
    }

    // ---- the tests ----

    #[test]
    fn key_hash_equals_hash2() {
        for i in 0..20_000u32 {
            let key = NoiseKey {
                seed: (rnd(i, 40) as u64) << 32 | rnd(i, 41) as u64,
                salt: rnd(i, 42),
                round: rnd(i, 43),
            };
            let p = rnd_lpos(i);
            let [cx, cy] = p.cell;
            let kh = KeyHash::new(key);
            assert_eq!(kh.hash2(cx, cy), key.hash2(cx, cy));
            let q = kh.quad(cx, cy);
            assert_eq!(q[0], key.hash2(cx, cy));
            assert_eq!(q[1], key.hash2(cx.wrapping_add(1), cy));
            assert_eq!(q[2], key.hash2(cx, cy.wrapping_add(1)));
            assert_eq!(q[3], key.hash2(cx.wrapping_add(1), cy.wrapping_add(1)));
        }
    }

    #[test]
    fn quad_cache_equals_quad_on_walks() {
        let kh = KeyHash::new(NoiseKey::new(9, 4));
        let mut c = QuadCache::default();
        let (mut cx, mut cy) = (i64::MAX - 40, -3i64);
        for i in 0..20_000u32 {
            // Stay, step east, step anywhere, or jump.
            match rnd(i, 50) % 5 {
                0 => {}
                1 | 2 => cx = cx.wrapping_add(1),
                3 => {
                    cx = cx.wrapping_add((rnd(i, 51) % 5) as i64 - 2);
                    cy = cy.wrapping_add((rnd(i, 52) % 3) as i64 - 1);
                }
                _ => {
                    cx = rnd_lpos(i).cell[0];
                    cy = rnd_lpos(i).cell[1];
                }
            }
            assert_eq!(c.get(&kh, cx, cy, |h| h), kh.quad(cx, cy), "step {i}");
        }
    }

    #[test]
    fn bases_equal_the_old_scalar_code() {
        let bits = |s: Sample2| [s.v.to_bits(), s.d[0].to_bits(), s.d[1].to_bits()];
        for i in 0..20_000u32 {
            let key = NoiseKey::new(rnd(i, 60) as u64, rnd(i, 61)).octave(i % 9);
            let p = rnd_lpos(i);
            assert_eq!(bits(value2(key, &p)), bits(value2_ref(key, &p)));
            assert_eq!(bits(gradient2(key, &p)), bits(gradient2_ref(key, &p)));
            assert_eq!(bits(simplex2(key, &p)), bits(simplex2_ref(key, &p)));
            let jitter = [1.0f32, 0.0, 0.37, f32::NAN, 7.0][(i % 5) as usize];
            let a = cellular2(key, &p, jitter);
            let b = cellular2_ref(key, &p, jitter);
            assert_eq!(a.f1.to_bits(), b.f1.to_bits());
            assert_eq!(a.f2.to_bits(), b.f2.to_bits());
            assert_eq!(a.d1.map(f32::to_bits), b.d1.map(f32::to_bits));
            assert_eq!(a.d2.map(f32::to_bits), b.d2.map(f32::to_bits));
            assert_eq!((a.id, a.cell), (b.id, b.cell));
        }
    }

    #[test]
    fn fbm_paths_equal_the_old_scalar_code_on_random_regions() {
        let mut n = 0u32;
        for basis in BASES {
            for mode in MODES {
                for r in rnd_regions() {
                    n += 1;
                    let p = rnd_plan(n, basis, mode);
                    let want = render_ref(&p, r);
                    let mut a = Field::new(FieldKind::Height, r);
                    render(&mut a, |w| p.eval(w)).expect("render");
                    assert!(a.bits_eq(&want), "eval {basis:?} {mode:?} {r:?}");
                    let mut b = Field::new(FieldKind::Height, r);
                    render_many(&mut b, |ps, row| p.eval_many(ps, row)).expect("render_many");
                    assert!(b.bits_eq(&want), "eval_many {basis:?} {mode:?} {r:?}");
                    // eval_d keeps its bits too (value and derivatives).
                    let g = Grid::from_region(&r).expect("grid");
                    let w = g.center(r.w / 2, r.h / 2);
                    if mode != FbmMode::Damped {
                        let (s, t) = (p.eval_d(w), sum_ref(&p, w));
                        assert_eq!(s.v.to_bits(), t.v.to_bits());
                        assert_eq!(s.d.map(f32::to_bits), t.d.map(f32::to_bits));
                    }
                }
            }
        }
    }

    #[test]
    fn eval_many_on_scattered_points_and_short_outputs() {
        let p = rnd_plan(3, Basis::Simplex, FbmMode::Damped);
        let ps: Vec<WPos> = (0..3000u32)
            .map(|i| {
                let l = rnd_lpos(i);
                WPos::new(l.cell[0] >> 20, l.cell[1] >> 20)
            })
            .collect();
        let mut out = vec![f32::NAN; ps.len()];
        p.eval_many(&ps, &mut out);
        for (w, v) in ps.iter().zip(&out) {
            assert_eq!(v.to_bits(), sum_ref(&p, *w).v.to_bits());
        }
        // A shorter output: only its length is written.
        let mut short = vec![9.0f32; 10];
        p.eval_many(&ps[..20], &mut short);
        assert_eq!(short[..], out[..10]);
        p.eval_many(&[], &mut short);
    }

    #[test]
    fn cellular_many_equals_the_old_scalar_code() {
        let key = NoiseKey::new(77, 5);
        for (k, r) in rnd_regions().into_iter().enumerate() {
            let freq = Freq::from_period_m([16.0f32, 1.0, 0.5, 300.0][k % 4]).expect("freq");
            let jitter = [1.0f32, 0.5, 0.0][k % 3];
            let g = Grid::from_region(&r).expect("grid");
            for y in 0..r.h {
                let ps: Vec<WPos> = (0..r.w).map(|x| g.center(x, y)).collect();
                let mut out = vec![CellSample::default(); ps.len()];
                cellular2_many(key, freq, jitter, &ps, &mut out);
                for (w, a) in ps.iter().zip(&out) {
                    let b = cellular2_ref(key, &lattice2(*w, freq), jitter);
                    assert_eq!(a.f1.to_bits(), b.f1.to_bits());
                    assert_eq!(a.f2.to_bits(), b.f2.to_bits());
                    assert_eq!(a.d1.map(f32::to_bits), b.d1.map(f32::to_bits));
                    assert_eq!(a.d2.map(f32::to_bits), b.d2.map(f32::to_bits));
                    assert_eq!((a.id, a.cell), (b.id, b.cell));
                }
            }
        }
    }

    #[test]
    fn warp_many_equals_apply() {
        let base = Fbm::new(
            NoiseKey::new(4, 1),
            Basis::Gradient,
            FbmMode::Standard,
            64.0,
            4,
            2.0,
            0.5,
        )
        .expect("fbm");
        for it in 1..=3 {
            let warp = Warp::new(&base, 25.0, it).expect("warp");
            for r in rnd_regions() {
                let g = Grid::from_region(&r).expect("grid");
                let ps: Vec<WPos> = (0..r.w).map(|x| g.center(x, r.h - 1)).collect();
                let mut out = vec![WPos::default(); ps.len()];
                warp.apply_many(&ps, &mut out);
                for (w, q) in ps.iter().zip(&out) {
                    assert_eq!(*q, warp.apply(*w));
                }
            }
        }
    }

    #[test]
    fn render_many_is_thread_independent() {
        let p = rnd_plan(11, Basis::Value, FbmMode::Ridged);
        let r = Region::on_grid(0.5, -333, 71, 211, 97);
        let run = |threads: u32| {
            let pool = EvalPool::new("e3-bits", threads, 0).expect("pool");
            pool.install(|| {
                let mut f = Field::new(FieldKind::Height, r);
                render_many(&mut f, |ps, row| p.eval_many(ps, row)).expect("render");
                f
            })
        };
        let a = run(1);
        for t in [2, 3, 4, 7] {
            assert!(a.bits_eq(&run(t)), "{t} threads");
        }
        assert!(a.bits_eq(&render_ref(&p, r)));
        let mut bad = Field::new(FieldKind::Color, r);
        assert!(render_many(&mut bad, |_, _| ()).is_err());
    }
}

#[cfg(test)]
mod octave_fade {
    use super::*;
    use crate::ops::hash;

    const BASES: [Basis; 3] = [Basis::Value, Basis::Gradient, Basis::Simplex];
    const MODES: [FbmMode; 4] = [
        FbmMode::Standard,
        FbmMode::Ridged,
        FbmMode::Billow,
        FbmMode::Damped,
    ];

    fn plan(basis: Basis, mode: FbmMode, octaves: u32) -> FbmPlan {
        Fbm::new(NoiseKey::new(11, 3), basis, mode, 1024.0, octaves, 2.0, 0.5)
            .expect("fbm")
            .plan()
            .expect("plan")
    }

    /// Q32.32 metres.
    fn q(m: f64) -> u64 {
        (m * 4_294_967_296.0) as u64
    }

    /// A position spread over many lattice cells of a 1024 m period.
    fn spread(i: u32) -> WPos {
        WPos::new(
            ((hash::hash(7, 1, i as i64, 0, 0) as i64) << 20) - (1 << 51),
            ((hash::hash(7, 2, i as i64, 0, 0) as i64) << 20) - (1 << 51),
        )
    }

    #[test]
    fn weight_is_a_smoothstep_of_the_period_in_pixels() {
        let f = Freq::from_period_m(64.0).expect("freq");
        // 64 m period on 32 m pixels: 2 pixels, full weight
        assert_eq!(octave_fade_weight(f, q(32.0)), 1.0);
        assert_eq!(octave_fade_weight(f, q(1.0)), 1.0);
        // 1 pixel and below: skipped
        assert_eq!(octave_fade_weight(f, q(64.0)), 0.0);
        assert_eq!(octave_fade_weight(f, q(100.0)), 0.0);
        // 1.5 pixels: half way
        let half = octave_fade_weight(f, q(64.0 / 1.5));
        assert!((half - 0.5).abs() < 1e-4, "{half}");
        // rises with the period
        let mut last = 0.0;
        for px in 1..=64 {
            let w = octave_fade_weight(f, q(64.0 / (1.0 + px as f64 / 64.0)));
            assert!(w >= last && (0.0..=1.0).contains(&w), "{px} {w}");
            last = w;
        }
        assert_eq!(octave_fade_weight(Freq(0), q(1.0)), 1.0);
        assert_eq!(octave_fade_weight(f, 0), 1.0);
    }

    #[test]
    fn all_weights_one_keep_the_plan_and_its_bits() {
        for basis in BASES {
            for mode in MODES {
                let p = plan(basis, mode, 8);
                let w = p.with_octave_weights(&[1.0; 8]);
                assert_eq!(w, p);
                // fine pixels: every octave keeps its weight
                assert_eq!(p.faded(q(0.25)), p);
                let ps: Vec<WPos> = (0..300).map(spread).collect();
                let mut a = vec![0.0; ps.len()];
                let mut b = vec![0.0; ps.len()];
                p.eval_many(&ps, &mut a);
                w.eval_many(&ps, &mut b);
                for (x, y) in a.iter().zip(&b) {
                    assert_eq!(x.to_bits(), y.to_bits());
                }
            }
        }
    }

    #[test]
    fn short_octaves_fade_and_are_skipped() {
        // octave k has a period of 1024 / 2^k m; on 128 m pixels: 8, 4, 2, 1 ... pixels
        let p = plan(Basis::Gradient, FbmMode::Ridged, 8);
        let w = p.octave_fade_weights(q(128.0));
        assert_eq!(&w[..3], &[1.0, 1.0, 1.0]);
        assert!(w[3..].iter().all(|&x| x == 0.0), "{w:?}");
        let f = p.faded(q(128.0));
        assert_eq!(f.octaves.len(), 3);
        assert_eq!(f.norm, p.norm);
        let dropped: f32 = p.octaves[3..].iter().map(|o| o.amp).sum();
        let want = dropped * octave_term_mean(Basis::Gradient, FbmMode::Ridged);
        assert!((f.bias - want).abs() < 1e-6, "{} {want}", f.bias);
        // a partial weight scales the amplitude
        let half = p.with_octave_weights(&[1.0, 0.5]);
        assert_eq!(half.octaves[1].amp, 0.25);
        assert_eq!(half.octaves.len(), 8);
        // bad weights count as 1, weights above 1 as 1
        assert_eq!(p.with_octave_weights(&[f32::NAN, 2.0]), p);
        // the first octave can go too: the plan is its mean
        let none = p.faded(q(2048.0));
        assert!(none.octaves.is_empty());
        let v = none.eval(spread(1));
        assert_eq!(v, none.bias * none.norm);
    }

    #[test]
    fn faded_plans_keep_eval_many_equal_to_eval() {
        for basis in BASES {
            for mode in MODES {
                let p = plan(basis, mode, 10)
                    .with_octave_weights(&[1.0, 1.0, 0.9, 0.6, 0.3, 0.1, 0.0, 0.0, 0.0, 0.0]);
                let ps: Vec<WPos> = (0..200)
                    .map(|i| WPos::new(i64::from(i) << 30, 7 << 31))
                    .collect();
                let mut many = vec![0.0; ps.len()];
                p.eval_many(&ps, &mut many);
                for (w, m) in ps.iter().zip(&many) {
                    assert_eq!(p.eval(*w).to_bits(), m.to_bits(), "{basis:?} {mode:?}");
                    assert_eq!(p.eval_d(*w).v.to_bits(), m.to_bits());
                }
            }
        }
    }

    /// The mean of one octave's term over `n` positions.
    fn measured_mean(basis: Basis, mode: FbmMode, n: u32) -> f64 {
        let p = plan(basis, mode, 1);
        let ps: Vec<WPos> = (0..n).map(spread).collect();
        let mut out = vec![0.0; ps.len()];
        p.eval_many(&ps, &mut out);
        out.iter().map(|&v| f64::from(v)).sum::<f64>() / f64::from(n)
    }

    #[test]
    fn term_means_match_the_constants() {
        for basis in BASES {
            for mode in MODES {
                let m = measured_mean(basis, mode, 1 << 18);
                let c = f64::from(octave_term_mean(basis, mode));
                assert!((m - c).abs() < 4e-3, "{basis:?} {mode:?}: {m} vs {c}");
            }
        }
    }

    /// Prints the means for the constants:
    /// `cargo test -p terrane-core --lib octave_fade::print_term_means -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_term_means() {
        for mode in [FbmMode::Ridged, FbmMode::Billow] {
            let m: Vec<f64> = BASES
                .iter()
                .map(|&b| measured_mean(b, mode, 1 << 20))
                .collect();
            println!("{mode:?}: {m:?}");
        }
    }
}
