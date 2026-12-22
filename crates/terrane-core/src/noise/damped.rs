//! Derivative-damped fractal sums (HR12): damped ridged and damped turbulence.
//!
//! Owner: HR12. Coordinates: [`super::value`]; the octave plan (keys, frequencies, offsets,
//! amplitudes): [`super::fbm`].
//!
//! Both sums carry, per position, the slope `D` of the octaves summed so far: the sum of
//! `a_k * dt_k`, where `dt_k` is the derivative of octave `k`'s term per lattice unit of that
//! octave. An octave's term is divided by `1 + D . D`, so detail fades where the sum is already
//! steep and steep flanks stay clean, as erosion leaves them (the derivative damping of
//! de Carpentier and Bidarra 2009, "Interactive GPU-based procedural heightfield brushes", and
//! de Carpentier's article on procedural extensions of the same work). `D` holds only the
//! earlier octaves: octave `k` is damped by octaves `0..k`. The existing [`super::fbm::FbmMode::Damped`]
//! is the same idea on the plain fBm.
//!
//! - [`DampedForm::Ridged`]: the term is the ridge `r^2`, `r = 1 - |n|`, so crests at `n = 0`
//!   are sharp. Each term is also multiplied by a weight that follows the sum's own ridges
//!   (`w_0 = 1`, `w_{k+1} = min(1, WEIGHT_GAIN * r_k^2 * w_k)`, the weighting of Musgrave's
//!   ridged multifractal, Musgrave 1994 in "Texturing and Modeling"): detail stays on the ridges
//!   and the valleys stay smooth. The sum of the terms (in `[0, 1]` after normalising) is mapped
//!   to `[-1, 1]` as `2 s - 1`.
//! - [`DampedForm::Turbulence`]: the term is the billow `2 |n| - 1`, and octave `k` is evaluated
//!   at the position moved by `OFFSET_PER_SLOPE * D` lattice units of the first octave (the
//!   domain offset by the accumulated derivative of the same sources), which bends the fine
//!   detail along the slopes. Values in `[-1, 1]`.
//!
//! The slope added per octave is `2 r dn` (ridge) or `2 dn` (billow): the size of the term's
//! derivative (`-2 r sign(n) dn`, `2 sign(n) dn`) without the sign of `n`. The true derivative
//! flips at every crease `n = 0`, so a damping or offset driven by it would jump there and tear
//! steps into the finer octaves; without the sign `D` is continuous and so is the sum. The offset is a world displacement in metres, converted
//! to fixed point (`metres_to_q32`), so the sum stays a function of the world position: tiles
//! equal the whole bit for bit.
//!
//! [`DampedPlan::eval_many`] (chunks of positions, octave by octave, through a [`ChunkSampler`])
//! gives the bits of [`DampedPlan::eval`] (per position, [`Basis::sample_h`]): both add the
//! octaves with the same function.

use super::exponential::{exp_dir_with, exponential_sizes};
use super::fbm::{Basis, FbmPlan, Octave};
use super::gradient::{dir2, gradient2_dirs};
use super::simplex::{simplex2_cell, simplex2_corners, simplex2_kernel_f};
use super::value::{INV_2_24, LPos2, QuadCache, Sample2, WPos, value2_values};
use crate::ops::hash;

/// Domain offset of damped turbulence: first-octave lattice units per unit of accumulated slope.
/// Chosen by eye on renders at 1024 px (small enough that the pattern does not fold over; the
/// sources use values of the same order).
pub const OFFSET_PER_SLOPE: f32 = 0.03;
/// Strength of the damping: an octave's term is divided by `1 + DAMPING * D . D`. With 1, the
/// slope of the first octave alone (up to about 5 per lattice unit) leaves almost no detail on
/// any flank; 0.25 halves the detail at a slope of 2. Chosen by eye on renders at 1024 px.
pub const DAMPING: f32 = 0.25;
/// Gain of the ridge weight of damped ridged (Musgrave 1994 uses 2 in his ridged multifractal).
pub const WEIGHT_GAIN: f32 = 2.0;

/// Which damped sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DampedForm {
    /// Ridges `(1 - |n|)^2`, weighted by the ridges so far.
    Ridged,
    /// Billows `2 |n| - 1` with a domain offset along the accumulated slope.
    Turbulence,
}

/// The running state of one position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DampedState {
    /// The sum of the terms so far (before normalising).
    pub sum: f32,
    /// The accumulated slope `D` (per lattice unit of each octave, times its amplitude; the
    /// sign of the folded noise left out, module docs).
    pub slope: [f32; 2],
    /// The ridge weight (ridged only; 1 for turbulence).
    pub weight: f32,
}

impl Default for DampedState {
    fn default() -> Self {
        Self {
            sum: 0.0,
            slope: [0.0; 2],
            weight: 1.0,
        }
    }
}

/// A damped sum, ready to evaluate.
#[derive(Clone, Debug, PartialEq)]
pub struct DampedPlan {
    pub form: DampedForm,
    pub basis: Basis,
    pub octaves: Vec<Octave>,
    /// `1 / sum a_k`.
    pub norm: f32,
    /// Metres of domain offset per unit of accumulated slope (turbulence only).
    pub offset_m: f32,
}

impl DampedPlan {
    /// The plan with the basis and octaves of `plan` (its mode is ignored).
    pub fn new(plan: &FbmPlan, form: DampedForm) -> Self {
        let first_freq = plan.octaves.first().map(|o| o.freq_f32).unwrap_or(1.0);
        let period_m = if first_freq > 0.0 {
            1.0 / first_freq
        } else {
            0.0
        };
        Self {
            form,
            basis: plan.basis,
            octaves: plan.octaves.clone(),
            norm: plan.norm,
            offset_m: OFFSET_PER_SLOPE * period_m,
        }
    }

    /// The value at `w`, in `[-1, 1]` (per position; no caches).
    pub fn eval(&self, w: WPos) -> f32 {
        let mut st = DampedState::default();
        for o in &self.octaves {
            let at = self.position(w, st.slope);
            let s = self.basis.sample_h(&o.kh, &o.lattice(at));
            self.add_octave(o.amp, s, &mut st);
        }
        self.finish(st.sum)
    }

    /// The values at many positions: `out[i] = self.eval(ps[i])`, the same bits, filled up to
    /// the shorter length. Chunk by chunk and octave by octave through a [`ChunkSampler`], so
    /// rows of pixels are the fast case; the states are kept as arrays so that the octave
    /// terms run in vector lanes.
    pub fn eval_many(&self, ps: &[WPos], out: &mut [f32]) {
        let n = ps.len().min(out.len());
        let mut sampler = ChunkSampler::default();
        let mut caches = vec![OctaveCache::default(); self.octaves.len()];
        let mut moved = [WPos::default(); CHUNK];
        let mut sum = [0.0f32; CHUNK];
        let mut slope = [[0.0f32; CHUNK]; 2];
        let mut weight = [0.0f32; CHUNK];
        for (pc, oc) in ps[..n].chunks(CHUNK).zip(out[..n].chunks_mut(CHUNK)) {
            let m = pc.len();
            let start = DampedState::default();
            sum.fill(start.sum);
            slope[0].fill(start.slope[0]);
            slope[1].fill(start.slope[1]);
            weight.fill(start.weight);
            for (o, cache) in self.octaves.iter().zip(caches.iter_mut()) {
                for (k, (mv, w)) in moved.iter_mut().zip(pc).enumerate() {
                    *mv = self.position(*w, [slope[0][k], slope[1][k]]);
                }
                sampler.sample::<true>(Corners::Basis(self.basis), o, cache, &moved[..m]);
                for k in 0..m.min(CHUNK) {
                    let mut st = DampedState {
                        sum: sum[k],
                        slope: [slope[0][k], slope[1][k]],
                        weight: weight[k],
                    };
                    self.add_octave(o.amp, sampler.get(k), &mut st);
                    sum[k] = st.sum;
                    slope[0][k] = st.slope[0];
                    slope[1][k] = st.slope[1];
                    weight[k] = st.weight;
                }
            }
            for (v, s) in oc.iter_mut().zip(&sum) {
                *v = self.finish(*s);
            }
        }
    }

    /// Where the next octave is evaluated: `w`, moved along the accumulated slope for
    /// turbulence.
    #[inline]
    fn position(&self, w: WPos, slope: [f32; 2]) -> WPos {
        match self.form {
            DampedForm::Ridged => w,
            DampedForm::Turbulence => w.offset(
                metres_to_q32(self.offset_m * slope[0]),
                metres_to_q32(self.offset_m * slope[1]),
            ),
        }
    }

    /// Adds an octave with amplitude `amp` and basis sample `s` (taken at
    /// [`DampedPlan::position`]) to the state.
    #[inline(always)]
    fn add_octave(&self, amp: f32, s: Sample2, st: &mut DampedState) {
        let [dx, dy] = st.slope;
        let damp = 1.0 / (1.0 + DAMPING * (dx * dx + dy * dy));
        let k = match self.form {
            DampedForm::Ridged => {
                let r = 1.0 - s.v.abs();
                let ridge = r * r;
                st.sum += amp * st.weight * ridge * damp;
                st.weight = (WEIGHT_GAIN * ridge * st.weight).min(1.0);
                amp * 2.0 * r
            }
            DampedForm::Turbulence => {
                st.sum += amp * (2.0 * s.v.abs() - 1.0) * damp;
                amp * 2.0
            }
        };
        st.slope = [dx + k * s.d[0], dy + k * s.d[1]];
    }

    /// The normalised value of a finished sum.
    #[inline]
    fn finish(&self, sum: f32) -> f32 {
        let v = sum * self.norm;
        match self.form {
            DampedForm::Ridged => 2.0 * v - 1.0,
            DampedForm::Turbulence => v,
        }
    }
}

/// A displacement in metres as Q32.32: `m * 2^32` truncated toward zero (exact in f32 up to
/// the truncation; saturating; NaN gives 0). Cheaper than [`WPos::displaced`], which rounds
/// down through `floor`; the offsets of damped turbulence are small, so the range is no limit.
#[inline]
fn metres_to_q32(m: f32) -> i64 {
    (m * 4_294_967_296.0) as i64
}

/// Positions per chunk of a [`ChunkSampler`]: the buffers stay in the L1 cache.
pub const CHUNK: usize = 64;

/// The lattice corners an octave reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corners {
    /// The corners of a basis ([`Basis::sample_h`]).
    Basis(Basis),
    /// Gradient corners with exponential sizes ([`super::exponential::exp_dir`]).
    Exponential,
}

/// The corners and y axis of one octave kept between calls of [`ChunkSampler::sample`]. One
/// cache belongs to one octave and one [`Corners`] kind.
#[derive(Clone, Copy, Debug, Default)]
pub struct OctaveCache {
    values: QuadCache<f32>,
    dirs: QuadCache<[f32; 2]>,
    /// The last `(w.y, cell, fraction)` of the y axis.
    y: Option<(i64, i64, u32)>,
}

impl OctaveCache {
    /// Lattice cell and fraction word of `w` in octave `o` (steps 5 and 6), the y axis kept
    /// while `w.y` repeats.
    #[inline]
    fn axes(&mut self, o: &Octave, w: WPos) -> ([i64; 2], [u32; 2]) {
        let (cx, fx) = o.axis(0, w.x);
        let (cy, fy) = match self.y {
            Some((y, c, f)) if y == w.y => (c, f),
            _ => {
                let (c, f) = o.axis(1, w.y);
                self.y = Some((w.y, c, f));
                (c, f)
            }
        };
        ([cx, cy], [fx, fy])
    }
}

/// Samples one octave at up to [`CHUNK`] positions: an integer pass per position (lattice
/// position, corners kept while the positions stay in one lattice cell, the y axis kept while
/// it repeats) and then a float pass without branches over the chunk, which the compiler can
/// vectorise. The float pass calls the functions of the per-position bases, so the bits are
/// those of [`Basis::sample_h`] at `o.lattice(w)` (or of exponential gradient noise there).
/// The same scheme as the many-positions path of [`super::fbm`].
pub struct ChunkSampler {
    t: [[f32; CHUNK]; 2],
    /// Corner data: 4 values, 8 direction components (corner `c`, axis `a` at `2 c + a`), or 6
    /// components of 3 simplex directions with the triangle in `lower`.
    g: [[f32; CHUNK]; 8],
    lower: [f32; CHUNK],
    /// Values and (when asked for) derivatives of the last chunk, structure of arrays.
    v: [f32; CHUNK],
    d: [[f32; CHUNK]; 2],
}

impl Default for ChunkSampler {
    fn default() -> Self {
        Self {
            t: [[0.0; CHUNK]; 2],
            g: [[0.0; CHUNK]; 8],
            lower: [0.0; CHUNK],
            v: [0.0; CHUNK],
            d: [[0.0; CHUNK]; 2],
        }
    }
}

impl ChunkSampler {
    /// Samples octave `o` with `corners` at the first [`CHUNK`] positions of `ps`, with the
    /// cache of that octave; read the results with [`ChunkSampler::get`] (with `D`, values and
    /// derivatives) or [`ChunkSampler::values`] (values only).
    pub fn sample<const D: bool>(
        &mut self,
        corners: Corners,
        o: &Octave,
        cache: &mut OctaveCache,
        ps: &[WPos],
    ) {
        let ps = &ps[..ps.len().min(CHUNK)];
        match corners {
            Corners::Basis(Basis::Value) => self.value::<D>(o, cache, ps),
            Corners::Basis(Basis::Gradient) => self.gradient::<D>(o, cache, ps, dir2),
            Corners::Basis(Basis::Simplex) => self.simplex::<D>(o, cache, ps),
            Corners::Exponential => {
                let sizes = exponential_sizes();
                self.gradient::<D>(o, cache, ps, |h| exp_dir_with(sizes, h))
            }
        }
    }

    /// The sample of position `k` of the last [`ChunkSampler::sample`].
    #[inline]
    pub fn get(&self, k: usize) -> Sample2 {
        Sample2 {
            v: self.v[k],
            d: [self.d[0][k], self.d[1][k]],
        }
    }

    /// The values of the last [`ChunkSampler::sample`] (one per position).
    #[inline]
    pub fn values(&self) -> &[f32; CHUNK] {
        &self.v
    }

    /// Stores sample `k`; the derivative only when `D`, so that a value-only pass does not
    /// compute it.
    #[inline]
    fn put<const D: bool>(&mut self, k: usize, s: Sample2) {
        self.v[k] = s.v;
        if D {
            self.d[0][k] = s.d[0];
            self.d[1][k] = s.d[1];
        }
    }

    fn value<const D: bool>(&mut self, o: &Octave, cache: &mut OctaveCache, ps: &[WPos]) {
        for (k, w) in ps.iter().enumerate() {
            let (c, f) = cache.axes(o, *w);
            let v = cache.values.get(&o.kh, c[0], c[1], hash::to_signed);
            self.t[0][k] = frac_t(f[0]);
            self.t[1][k] = frac_t(f[1]);
            for (a, x) in v.into_iter().enumerate() {
                self.g[a][k] = x;
            }
        }
        for k in 0..ps.len().min(CHUNK) {
            let c = [self.g[0][k], self.g[1][k], self.g[2][k], self.g[3][k]];
            let s = value2_values(c, [self.t[0][k], self.t[1][k]]);
            self.put::<D>(k, s);
        }
    }

    fn gradient<const D: bool>(
        &mut self,
        o: &Octave,
        cache: &mut OctaveCache,
        ps: &[WPos],
        conv: impl Fn(u32) -> [f32; 2] + Copy,
    ) {
        for (k, w) in ps.iter().enumerate() {
            let (c, f) = cache.axes(o, *w);
            let g = cache.dirs.get(&o.kh, c[0], c[1], conv);
            self.t[0][k] = frac_t(f[0]);
            self.t[1][k] = frac_t(f[1]);
            for (a, d) in g.into_iter().enumerate() {
                self.g[2 * a][k] = d[0];
                self.g[2 * a + 1][k] = d[1];
            }
        }
        for k in 0..ps.len().min(CHUNK) {
            // written out: a `map` closure here is not always inlined, which stops vectorising
            let g = [
                [self.g[0][k], self.g[1][k]],
                [self.g[2][k], self.g[3][k]],
                [self.g[4][k], self.g[5][k]],
                [self.g[6][k], self.g[7][k]],
            ];
            let s = gradient2_dirs(g, [self.t[0][k], self.t[1][k]]);
            self.put::<D>(k, s);
        }
    }

    fn simplex<const D: bool>(&mut self, o: &Octave, cache: &mut OctaveCache, ps: &[WPos]) {
        for (k, w) in ps.iter().enumerate() {
            let (cell, frac) = cache.axes(o, *w);
            let p = LPos2 { cell, frac };
            let (g, lower, x0) = simplex2_corners(&o.kh, &mut cache.dirs, &simplex2_cell(&p));
            self.t[0][k] = x0[0];
            self.t[1][k] = x0[1];
            self.lower[k] = if lower { 1.0 } else { 0.0 };
            for (a, d) in g.into_iter().enumerate() {
                self.g[2 * a][k] = d[0];
                self.g[2 * a + 1][k] = d[1];
            }
        }
        for k in 0..ps.len().min(CHUNK) {
            let g = [
                [self.g[0][k], self.g[1][k]],
                [self.g[2][k], self.g[3][k]],
                [self.g[4][k], self.g[5][k]],
            ];
            let s = simplex2_kernel_f(g, self.lower[k], [self.t[0][k], self.t[1][k]]);
            self.put::<D>(k, s);
        }
    }
}

/// The f32 fraction of a fraction word (step 7; the same as `LPos::t`).
#[inline]
fn frac_t(f: u32) -> f32 {
    (f >> 8) as f32 * INV_2_24
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::noise::fbm::{Fbm, FbmMode};
    use crate::noise::value::{Grid, NoiseKey};
    use crate::region::Region;

    const BASES: [Basis; 3] = [Basis::Value, Basis::Gradient, Basis::Simplex];
    const FORMS: [DampedForm; 2] = [DampedForm::Ridged, DampedForm::Turbulence];

    fn plan(basis: Basis, form: DampedForm, octaves: u32) -> DampedPlan {
        let f = Fbm::new(
            NoiseKey::new(11, 5),
            basis,
            FbmMode::Standard,
            90.0,
            octaves,
            2.0,
            0.5,
        )
        .unwrap();
        DampedPlan::new(&f.plan().unwrap(), form)
    }

    fn row(r: &Region, y: u32) -> Vec<WPos> {
        let g = Grid::from_region(r).unwrap();
        (0..r.w).map(|x| g.center(x, y)).collect()
    }

    #[test]
    fn chunk_sampler_gives_the_bits_of_sample_h() {
        let f = Fbm::new(
            NoiseKey::new(3, 1),
            Basis::Value,
            FbmMode::Standard,
            7.0,
            1,
            2.0,
            0.5,
        );
        let o = f.unwrap().plan().unwrap().octaves[0];
        let r = Region::on_grid(0.5, -20, 3, 150, 3);
        let mut sampler = ChunkSampler::default();
        for basis in BASES {
            let mut cache = OctaveCache::default();
            for y in 0..r.h {
                for ps in row(&r, y).chunks(CHUNK) {
                    sampler.sample::<true>(Corners::Basis(basis), &o, &mut cache, ps);
                    for (k, w) in ps.iter().enumerate() {
                        let a = sampler.get(k);
                        let b = basis.sample_h(&o.kh, &o.lattice(*w));
                        assert_eq!(a.v.to_bits(), b.v.to_bits(), "{basis:?}");
                        assert_eq!(a.d.map(f32::to_bits), b.d.map(f32::to_bits));
                    }
                }
            }
        }
    }

    #[test]
    fn many_equals_one_by_one() {
        let r = Region::on_grid(4.0, -31, 9, 70, 4);
        for basis in BASES {
            for form in FORMS {
                let p = plan(basis, form, 7);
                for y in 0..r.h {
                    let ps = row(&r, y);
                    let mut out = vec![0.0; ps.len()];
                    p.eval_many(&ps, &mut out);
                    for (w, v) in ps.iter().zip(&out) {
                        assert_eq!(v.to_bits(), p.eval(*w).to_bits(), "{basis:?} {form:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn values_stay_in_minus_one_to_one_and_vary() {
        let r = Region::on_grid(2.0, 0, 0, 128, 128);
        for basis in BASES {
            for form in FORMS {
                let p = plan(basis, form, 8);
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                for y in 0..r.h {
                    let ps = row(&r, y);
                    let mut out = vec![0.0; ps.len()];
                    p.eval_many(&ps, &mut out);
                    for v in out {
                        assert!(v.is_finite() && (-1.0..=1.0).contains(&v));
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                }
                assert!(hi - lo > 0.3, "{basis:?} {form:?}: {lo} {hi}");
            }
        }
    }

    /// Mean absolute second difference of a row: a measure of fine detail.
    fn roughness(v: &[f32]) -> f32 {
        let s: f32 = v.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).sum();
        s / (v.len() - 2) as f32
    }

    #[test]
    fn damping_removes_detail_where_the_sum_is_steep() {
        // One octave has no earlier slope: the damped sums equal the undamped forms there.
        let one = plan(Basis::Gradient, DampedForm::Turbulence, 1);
        let w = WPos::from_metres(13, -7);
        let n = Basis::Gradient.sample_h(&one.octaves[0].kh, &one.octaves[0].lattice(w));
        assert_eq!(one.eval(w), 2.0 * n.v.abs() - 1.0);
        // With many octaves, the fine detail of damped turbulence is clearly less than that
        // of plain billow noise with the same octaves.
        let damped = plan(Basis::Gradient, DampedForm::Turbulence, 8);
        let billow = Fbm::new(
            NoiseKey::new(11, 5),
            Basis::Gradient,
            FbmMode::Billow,
            90.0,
            8,
            2.0,
            0.5,
        )
        .unwrap()
        .plan()
        .unwrap();
        let r = Region::on_grid(0.25, 0, 0, 2048, 1);
        let ps = row(&r, 0);
        let mut a = vec![0.0; ps.len()];
        let mut b = vec![0.0; ps.len()];
        damped.eval_many(&ps, &mut a);
        billow.eval_many(&ps, &mut b);
        assert!(
            roughness(&a) < 0.8 * roughness(&b),
            "{} {}",
            roughness(&a),
            roughness(&b)
        );
    }

    #[test]
    fn ridged_valleys_are_smoother_than_its_crests() {
        let p = plan(Basis::Gradient, DampedForm::Ridged, 8);
        let r = Region::on_grid(0.25, 0, 0, 4096, 1);
        let ps = row(&r, 0);
        let mut v = vec![0.0; ps.len()];
        p.eval_many(&ps, &mut v);
        let (lo, hi) = v
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &x| {
                (a.min(x), b.max(x))
            });
        let mid = 0.5 * (lo + hi);
        let (mut low, mut high) = (Vec::new(), Vec::new());
        for w in v.windows(3) {
            let d = (w[0] - 2.0 * w[1] + w[2]).abs();
            if w[1] < mid {
                low.push(d)
            } else {
                high.push(d)
            }
        }
        let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len().max(1) as f32;
        assert!(!low.is_empty() && !high.is_empty());
        assert!(mean(&low) < mean(&high), "{} {}", mean(&low), mean(&high));
    }

    #[test]
    fn far_from_the_origin_stays_finite() {
        let far = WPos::new(i64::MAX / 4, i64::MIN / 4);
        for form in FORMS {
            assert!(plan(Basis::Simplex, form, 8).eval(far).is_finite());
        }
    }
}
