//! Gabor noise: a sparse convolution of oriented Gabor kernels at hashed impulses (HL22).
//!
//! Owner: HL22. Coordinates: [`super::value`]; the octave plan: [`super::fbm`]. Phasor noise
//! ([`super::phasor`]) shares the impulses and kernels of this module.
//!
//! Method (Lagae, Lefebvre, Drettakis and Dutré 2009, "Procedural noise using sparse Gabor
//! convolution", ACM Transactions on Graphics 28(3), SIGGRAPH): the noise is the sum
//! `sum_i w_i g(x - x_i)` of kernels at random impulses `x_i` with random weights `w_i`. The
//! kernel `g(d) = bell(|d|) cos(2 pi F d . omega_i)` is a wave of frequency `F` along the unit
//! direction `omega_i` under a bell. Its spectrum is a pair of bells around `+-F omega_i`, so
//! the noise is band-limited around the frequency `F` (one over the period), with a bandwidth
//! set by the width of the bell, and it is anisotropic (stripes) when the `omega_i` agree.
//!
//! Choices of this implementation (own design, no code read):
//! - **Lattice.** The cells are as wide as the bell radius `R = period / bandwidth`, so with
//!   the relative bandwidth `b = 1 / (cycles per bell radius)`. Each cell holds
//!   [`IMPULSES_PER_CELL`] impulses at hashed positions (the paper draws a Poisson count; a
//!   fixed count costs the same for every pixel). A pixel sums the impulses of the 3 x 3 cells
//!   around its cell: no other impulse is within one radius. Each octave of the fBm plan gets
//!   its own key, lattice offset and amplitude (as in [`super::fbm`]); the lattice frequency is
//!   the octave frequency times the bandwidth.
//! - **Bell.** `(1 - r^2)^3` for `r = |d| / R < 1`, else 0, instead of the paper's truncated
//!   Gaussian `exp(-pi a^2 |d|^2)`: about `exp(-3 r^2)` near the centre, so nearly the same
//!   shape and spectrum, but it reaches 0 with zero slope and curvature at `R`, so cutting the
//!   kernel there leaves no step in the field.
//! - **Directions.** [`DIRECTION_COUNT`] wave vectors, computed once per plan, spread evenly
//!   over `pi (1 - anisotropy)` radians around the normal of the stripe direction; an impulse
//!   picks one with 8 bits of its hash. Anisotropy 0 gives every orientation (isotropic noise).
//! - **Sine and cosine** come from the polynomial [`sin_cos_turns`] (f32 operations only, the
//!   same on every machine, faster than `libm`).
//!
//! The many-positions path keeps the impulses of the 3 x 3 cells ([`ImpulseWindow`]) while
//! the positions stay in one cell and hashes only the new column after a step east, so rows of
//! pixels hash little; the per-position path builds the same window and gives the same bits.
//! The kernel loop has no branches (the bell is 0 beyond its radius) and sums in fixed partial
//! sums, so the compiler vectorises it without changing the order of the additions.

use super::exponential::soft_limit;
use super::fbm::FbmPlan;
use super::value::{Freq, KeyHash, LOff, LPos2, Lac, WPos, lattice2};
use crate::error::NodeError;
use crate::ops::hash;

/// Impulses in each cell of the bell radius. With 3, about `3 pi = 9.4` kernels overlap at a
/// point: enough for the field to look like noise and not like separate blobs (Lagae et al.
/// 2009 show the look settles from a few kernels per bell area), at a third of the cost of 9.
pub const IMPULSES_PER_CELL: usize = 3;
/// The cells around a pixel whose impulses can reach it (3 x 3).
const WINDOW_CELLS: usize = 9;
/// Impulses of one window.
const WINDOW_LEN: usize = WINDOW_CELLS * IMPULSES_PER_CELL;
/// Partial sums of the kernel loop (the f32 lanes of a 128-bit vector).
const LANES: usize = 4;
/// Slots of a window: [`WINDOW_LEN`] rounded up to whole [`LANES`]; the rest is padding.
const WINDOW_SLOTS: usize = WINDOW_LEN.div_ceil(LANES) * LANES;
/// x of a padding slot: more than one cell from any pixel of the window's cell.
const PAD_X: f32 = 8.0;
/// `1.5 * 2^23`: adding it to an f32 below 2^22 in size rounds to an integer (half to even),
/// which then sits in the low mantissa bits.
const ROUND_MAGIC: f32 = 12_582_912.0;
/// Wave vectors in a plan's table (8 bits of an impulse hash pick one).
pub const DIRECTION_COUNT: usize = 256;
/// The smallest relative bandwidth: a bell radius of 5 periods (long, clean stripes).
pub const MIN_BANDWIDTH: f32 = 0.2;
/// The largest relative bandwidth: a bell radius of half a period (single oriented bumps).
pub const MAX_BANDWIDTH: f32 = 2.0;
/// One over the standard deviation of one Gabor octave: the variance of `sum w g` is
/// `K E[w^2] integral(bell^2 cos^2) = K (1/3) (pi / 7) (1/2) = K pi / 42` per unit cell area
/// (weights uniform in `[-1, 1]`, `integral (1 - r^2)^6 = pi / 7` over the unit disc, `cos^2`
/// averages 1/2), so the gain is `sqrt(42 / (3 pi))` for `K = 3`.
pub const GABOR_UNIT_GAIN: f32 = 2.111_004;
/// Scale of the normalised octave sum before [`soft_limit`]: sums of unit-deviation octaves
/// then use most of `(-1, 1)` without flat tops, like the other kinds of the Noise node.
pub const OUTPUT_SCALE: f32 = 0.4;
/// Step between the impulse hashes of one cell (the golden ratio of 2^32).
const IMPULSE_STEP: u32 = 0x9E37_79B9;
/// Salt of the second hash of an impulse (its weight and direction).
const WEIGHT_SALT: u32 = 0x68E3_1DA4;
/// One over 2^16: turns 16 hash bits into `[0, 1)`.
const INV_2_16: f32 = 1.0 / 65_536.0;
/// Two pi (radians per turn).
const TAU: f32 = std::f32::consts::TAU;

/// The shape of the waves: stripe direction, spread of the directions and relative bandwidth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveShape {
    /// The direction the crests run along, degrees clockwise from north (+y).
    pub direction_deg: f32,
    /// 0: every orientation; 1: every crest along `direction_deg`.
    pub anisotropy: f32,
    /// The bell radius is `period / bandwidth`, in `MIN_BANDWIDTH..=MAX_BANDWIDTH`.
    pub bandwidth: f32,
}

impl WaveShape {
    /// The shape, or an error naming the parameter that is out of range.
    pub fn new(direction_deg: f32, anisotropy: f32, bandwidth: f32) -> Result<Self, NodeError> {
        if !direction_deg.is_finite() {
            return Err(NodeError::bad_param("direction", "must be a finite angle"));
        }
        if !(0.0..=1.0).contains(&anisotropy) {
            return Err(NodeError::bad_param("anisotropy", "must lie in 0..1"));
        }
        if !(MIN_BANDWIDTH..=MAX_BANDWIDTH).contains(&bandwidth) {
            return Err(NodeError::bad_param("bandwidth", "must lie in 0.2..2"));
        }
        Ok(Self {
            direction_deg,
            anisotropy,
            bandwidth,
        })
    }

    /// The bandwidth in Q16.16 (the factor from the octave to the lattice frequency).
    fn bandwidth_q16(&self) -> u32 {
        (self.bandwidth * 65_536.0).round() as u32
    }

    /// The wave vectors in cycles per lattice cell, by direction index: around the normal of
    /// the crest direction, spread over `pi (1 - anisotropy)`, length `1 / bandwidth`.
    fn wave_table(&self) -> Vec<[f32; 2]> {
        let cycles_per_cell = 65_536.0 / self.bandwidth_q16() as f32;
        let spread_turns = 0.5 * (1.0 - self.anisotropy);
        let turns = self.direction_deg / 360.0;
        // whole turns removed: sin_cos_turns needs small arguments
        let crest_turns = turns - turns.floor();
        (0..DIRECTION_COUNT)
            .map(|k| {
                let offset = ((k as f32 + 0.5) / DIRECTION_COUNT as f32 - 0.5) * spread_turns;
                let (sin, cos) = sin_cos_turns(crest_turns + offset);
                // crests along (sin, cos) (x east, y north): the wave runs along (cos, -sin)
                [cos * cycles_per_cell, -sin * cycles_per_cell]
            })
            .collect()
    }
}

/// One octave of a wave plan: the hash state, lattice frequency, offset and amplitude.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveOctave {
    pub kh: KeyHash,
    /// Cycles of the lattice per metre: the octave frequency times the bandwidth.
    pub freq: Freq,
    pub off: LOff<2>,
    pub amp: f32,
}

impl WaveOctave {
    /// The lattice position of `w` in this octave.
    #[inline]
    pub fn lattice(&self, w: WPos) -> LPos2 {
        lattice2(w, self.freq).offset(&self.off)
    }
}

/// The octaves and wave vectors shared by Gabor and phasor noise.
#[derive(Clone, Debug, PartialEq)]
pub struct WavePlan {
    pub octaves: Vec<WaveOctave>,
    /// [`DIRECTION_COUNT`] wave vectors, cycles per lattice cell.
    pub waves: Vec<[f32; 2]>,
    /// `1 / sum a_k`.
    pub norm: f32,
}

impl WavePlan {
    /// The plan with the keys, offsets and amplitudes of the octaves of `plan` (its basis,
    /// mode and fade bias are not used) and the waves of `shape`.
    pub fn new(plan: &FbmPlan, shape: WaveShape) -> Self {
        let bandwidth = Lac(shape.bandwidth_q16());
        Self {
            octaves: plan
                .octaves
                .iter()
                .map(|o| WaveOctave {
                    kh: o.kh,
                    freq: o.freq.scaled(bandwidth),
                    off: o.off,
                    amp: o.amp,
                })
                .collect(),
            waves: shape.wave_table(),
            norm: plan.norm,
        }
    }

    /// `sum_k a_k term(K_k(w))`, with `K_k` the complex kernel sum of octave `k` at `w`.
    pub fn sum(&self, w: WPos, term: impl Fn([f32; 2]) -> f32) -> f32 {
        let mut window = ImpulseWindow::default();
        let mut v = 0.0f32;
        for o in &self.octaves {
            v += o.amp * octave_term(o, &self.waves, &mut window, w, &term);
        }
        v
    }

    /// [`WavePlan::sum`] at many positions, the same bits, filled up to the shorter length.
    pub fn sum_many(&self, ps: &[WPos], out: &mut [f32], term: impl Fn([f32; 2]) -> f32) {
        let n = ps.len().min(out.len());
        let (ps, out) = (&ps[..n], &mut out[..n]);
        out.fill(0.0);
        let mut window = ImpulseWindow::default();
        for o in &self.octaves {
            window.forget();
            for (p, v) in ps.iter().zip(out.iter_mut()) {
                *v += o.amp * octave_term(o, &self.waves, &mut window, *p, &term);
            }
        }
    }
}

/// The term of octave `o` at `w`: the window moved to the cell of `w`, its kernel sum there.
#[inline]
fn octave_term(
    o: &WaveOctave,
    waves: &[[f32; 2]],
    window: &mut ImpulseWindow,
    w: WPos,
    term: &impl Fn([f32; 2]) -> f32,
) -> f32 {
    let l = o.lattice(w);
    window.move_to(o, waves, l.cell);
    term(window.kernel_sum(l.t()))
}

/// Gabor noise, ready to evaluate.
#[derive(Clone, Debug, PartialEq)]
pub struct GaborPlan {
    pub waves: WavePlan,
}

impl GaborPlan {
    /// The plan with the octaves of `plan` and the waves of `shape`.
    pub fn new(plan: &FbmPlan, shape: WaveShape) -> Self {
        Self {
            waves: WavePlan::new(plan, shape),
        }
    }

    /// The value at `w`, in `(-1, 1)`.
    pub fn eval(&self, w: WPos) -> f32 {
        self.finish(self.waves.sum(w, gabor_term))
    }

    /// The values at many positions: `out[i] = self.eval(ps[i])`, the same bits.
    pub fn eval_many(&self, ps: &[WPos], out: &mut [f32]) {
        self.waves.sum_many(ps, out, gabor_term);
        for v in out.iter_mut() {
            *v = self.finish(*v);
        }
    }

    /// The normalised, limited value of an octave sum.
    #[inline]
    fn finish(&self, sum: f32) -> f32 {
        soft_limit(OUTPUT_SCALE * (sum * self.waves.norm))
    }
}

/// The Gabor term of a complex kernel sum: its real part with unit deviation.
#[inline]
fn gabor_term(kernel_sum: [f32; 2]) -> f32 {
    GABOR_UNIT_GAIN * kernel_sum[0]
}

/// The impulses of the 3 x 3 cells around one cell of an octave lattice, with positions
/// relative to the low corner of that cell, as columns of numbers (one slot per impulse, in the
/// order rows of cells, cells of a row, impulses of a cell) so the kernel loop vectorises.
#[derive(Clone, Debug)]
pub struct ImpulseWindow {
    cell: Option<[i64; 2]>,
    x: [f32; WINDOW_SLOTS],
    y: [f32; WINDOW_SLOTS],
    weight: [f32; WINDOW_SLOTS],
    wave_x: [f32; WINDOW_SLOTS],
    wave_y: [f32; WINDOW_SLOTS],
}

impl Default for ImpulseWindow {
    fn default() -> Self {
        // the padding slots stay out of reach (x = PAD_X) with weight 0: they add exact zeros
        Self {
            cell: None,
            x: [PAD_X; WINDOW_SLOTS],
            y: [0.0; WINDOW_SLOTS],
            weight: [0.0; WINDOW_SLOTS],
            wave_x: [0.0; WINDOW_SLOTS],
            wave_y: [0.0; WINDOW_SLOTS],
        }
    }
}

impl ImpulseWindow {
    /// Forget the cell (before another octave uses the window).
    pub fn forget(&mut self) {
        self.cell = None;
    }

    /// Hold the impulses around `cell` of octave `o`: nothing to do if it already does; one
    /// new column of cells after a step east (the usual step along a row of pixels); all nine
    /// cells otherwise. Every path gives the same slots.
    pub fn move_to(&mut self, o: &WaveOctave, waves: &[[f32; 2]], cell: [i64; 2]) {
        let previous = self.cell.replace(cell);
        if previous == Some(cell) {
            return;
        }
        if previous == Some([cell[0].wrapping_sub(1), cell[1]]) {
            self.shift_west();
            self.fill_column(o, waves, cell, 1);
            return;
        }
        for dx in -1..=1 {
            self.fill_column(o, waves, cell, dx);
        }
    }

    /// Move the columns of cells `0` and `1` to `-1` and `0` (positions one cell lower in x;
    /// exact in f32, positions are small integers plus 16-bit fractions).
    fn shift_west(&mut self) {
        for row in 0..3 {
            for column in 0..2 {
                let to = slot(row, column, 0);
                let from = slot(row, column + 1, 0);
                for j in 0..IMPULSES_PER_CELL {
                    self.x[to + j] = self.x[from + j] - 1.0;
                    self.y[to + j] = self.y[from + j];
                    self.weight[to + j] = self.weight[from + j];
                    self.wave_x[to + j] = self.wave_x[from + j];
                    self.wave_y[to + j] = self.wave_y[from + j];
                }
            }
        }
    }

    /// Hash the impulses of the column `dx` (-1, 0, 1) of cells around `cell` into their slots.
    fn fill_column(&mut self, o: &WaveOctave, waves: &[[f32; 2]], cell: [i64; 2], dx: i64) {
        for dy in -1i64..=1 {
            let h =
                o.kh.hash2(cell[0].wrapping_add(dx), cell[1].wrapping_add(dy));
            let first = slot((dy + 1) as usize, (dx + 1) as usize, 0);
            for j in 0..IMPULSES_PER_CELL {
                let step = IMPULSE_STEP.wrapping_mul(j as u32 + 1);
                let position_hash = hash::fmix(h.wrapping_add(step));
                let weight_hash = hash::fmix(position_hash ^ WEIGHT_SALT);
                let wave = waves[(weight_hash >> 24) as usize % waves.len()];
                let i = first + j;
                self.x[i] = dx as f32 + (position_hash & 0xFFFF) as f32 * INV_2_16;
                self.y[i] = dy as f32 + (position_hash >> 16) as f32 * INV_2_16;
                self.weight[i] = (weight_hash & 0xFFFF) as f32 * (2.0 * INV_2_16) - 1.0;
                self.wave_x[i] = wave[0];
                self.wave_y[i] = wave[1];
            }
        }
    }

    /// The complex kernel sum `sum_i w_i bell(|d_i|) exp(2 pi i d_i . k_i)` at the lattice
    /// fraction `t` of the window's cell (`d_i = t - x_i` in cells, `k_i` the wave vector).
    /// Every slot is computed without a branch (the bell is 0 beyond one cell), then summed
    /// in [`LANES`] fixed partial sums.
    pub fn kernel_sum(&self, t: [f32; 2]) -> [f32; 2] {
        let mut re = [0.0f32; WINDOW_SLOTS];
        let mut im = [0.0f32; WINDOW_SLOTS];
        for i in 0..WINDOW_SLOTS {
            let dx = t[0] - self.x[i];
            let dy = t[1] - self.y[i];
            let fall = (1.0 - (dx * dx + dy * dy)).max(0.0);
            let a = self.weight[i] * (fall * fall * fall);
            let (sin, cos) = sin_cos_turns(dx * self.wave_x[i] + dy * self.wave_y[i]);
            re[i] = a * cos;
            im[i] = a * sin;
        }
        [lane_sum(&re), lane_sum(&im)]
    }
}

/// The slot of impulse `j` of the cell in `row` and `column` (0..3) of a window.
#[inline]
const fn slot(row: usize, column: usize, j: usize) -> usize {
    (row * 3 + column) * IMPULSES_PER_CELL + j
}

/// The sum of the slots in a fixed order: [`LANES`] partial sums, then pairs.
#[inline]
fn lane_sum(values: &[f32; WINDOW_SLOTS]) -> f32 {
    let mut partial = [0.0f32; LANES];
    for chunk in values.chunks_exact(LANES) {
        for (p, v) in partial.iter_mut().zip(chunk) {
            *p += v;
        }
    }
    (partial[0] + partial[1]) + (partial[2] + partial[3])
}

/// `(sin 2 pi x, cos 2 pi x)` from f32 operations only, without branches, for `|x| < 2^20`:
/// `x` is rounded to quarter turns (by adding and removing [`ROUND_MAGIC`], which also leaves
/// the quarter count in the low bits), the rest `|r| <= 1/8` turn goes through Taylor
/// polynomials of degree 7 (sine) and 8 (cosine) of `z = 2 pi r` (`|z| <= pi / 4`; errors below
/// 4e-7), and the quarter turns swap and negate the pair.
#[inline]
pub fn sin_cos_turns(x: f32) -> (f32, f32) {
    let biased = x * 4.0 + ROUND_MAGIC;
    let quarters = biased - ROUND_MAGIC;
    let q = biased.to_bits();
    let z = (x - quarters * 0.25) * TAU;
    let z2 = z * z;
    let sin = z * (1.0 + z2 * (-1.0 / 6.0 + z2 * (1.0 / 120.0 + z2 * (-1.0 / 5040.0))));
    let cos = 1.0 + z2 * (-0.5 + z2 * (1.0 / 24.0 + z2 * (-1.0 / 720.0 + z2 * (1.0 / 40_320.0))));
    // quarter turns q mod 4: (sin, cos), (cos, -sin), (-sin, -cos), (-cos, sin)
    let swap = q & 1 != 0;
    let (first, second) = if swap { (cos, sin) } else { (sin, cos) };
    let first_sign = (q & 2) << 30;
    let second_sign = ((q ^ (q >> 1)) & 1) << 31;
    (
        f32::from_bits(first.to_bits() ^ first_sign),
        f32::from_bits(second.to_bits() ^ second_sign),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::noise::fbm::{Basis, Fbm, FbmMode};
    use crate::noise::value::NoiseKey;
    use crate::ops::fmath;

    /// A one- or more-octave fBm plan of `period_m` metres, the base of the wave plans.
    pub(crate) fn fbm_plan(period_m: f32, octaves: u32, seed: u64) -> FbmPlan {
        Fbm::new(
            NoiseKey::new(seed, 0x6AB0),
            Basis::Gradient,
            FbmMode::Standard,
            period_m,
            octaves,
            2.0,
            0.5,
        )
        .unwrap()
        .plan()
        .unwrap()
    }

    /// `n x n` values of `f` on pixels of `px_m` metres from the world origin.
    pub(crate) fn sample_grid(n: u32, px_m: i32, f: impl Fn(WPos) -> f32) -> Vec<f32> {
        let mut out = Vec::with_capacity((n * n) as usize);
        for y in 0..n as i32 {
            for x in 0..n as i32 {
                out.push(f(WPos::from_metres(x * px_m, y * px_m)));
            }
        }
        out
    }

    /// The power spectrum of an `n x n` grid (naive separable DFT, f32), indexed
    /// `[fy * n + fx]` with frequencies in `0..n` cycles per grid (`n - f` is `-f`).
    pub(crate) fn power_spectrum(values: &[f32], n: usize) -> Vec<f32> {
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        let twiddle: Vec<(f32, f32)> = (0..n).map(|k| sin_cos_turns(k as f32 / n as f32)).collect();
        let dft = |input: &[(f32, f32)], stride: usize, out: &mut [(f32, f32)], ostride: usize| {
            for f in 0..n {
                let mut acc = (0.0f32, 0.0f32);
                for x in 0..n {
                    let (s, c) = twiddle[(f * x) % n];
                    let (re, im) = input[x * stride];
                    acc.0 += re * c + im * s;
                    acc.1 += im * c - re * s;
                }
                out[f * ostride] = acc;
            }
        };
        let complex: Vec<(f32, f32)> = values.iter().map(|v| (v - mean, 0.0)).collect();
        let mut rows = vec![(0.0, 0.0); n * n];
        for y in 0..n {
            dft(&complex[y * n..], 1, &mut rows[y * n..], 1);
        }
        let mut both = vec![(0.0, 0.0); n * n];
        for x in 0..n {
            dft(&rows[x..], n, &mut both[x..], n);
        }
        both.iter().map(|(re, im)| re * re + im * im).collect()
    }

    /// The signed frequency of DFT bin `k` of `n`.
    pub(crate) fn signed_bin(k: usize, n: usize) -> f32 {
        if k <= n / 2 {
            k as f32
        } else {
            k as f32 - n as f32
        }
    }

    fn standard_deviation(values: &[f32]) -> f32 {
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        let var = values.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / values.len() as f32;
        var.sqrt()
    }

    #[test]
    fn sin_cos_turns_matches_libm() {
        for i in -4000..4000 {
            let x = i as f32 * 0.002_7;
            let (s, c) = sin_cos_turns(x);
            let (es, ec) = fmath::sin_cos64(f64::from(x) * std::f64::consts::TAU);
            let (es, ec) = (es as f32, ec as f32);
            assert!(
                (s - es).abs() < 2e-6 && (c - ec).abs() < 2e-6,
                "{x}: {s} {c}"
            );
        }
    }

    #[test]
    fn unit_gain_follows_the_variance_formula() {
        let variance = IMPULSES_PER_CELL as f32 * std::f32::consts::PI / 42.0;
        assert!((GABOR_UNIT_GAIN - (1.0 / variance).sqrt()).abs() < 1e-5);
    }

    #[test]
    fn one_octave_has_about_unit_deviation() {
        let shape = WaveShape::new(0.0, 0.0, 0.5).unwrap();
        let plan = WavePlan::new(&fbm_plan(64.0, 1, 3), shape);
        let values = sample_grid(96, 9, |w| plan.sum(w, gabor_term));
        let sd = standard_deviation(&values);
        assert!((0.8..1.25).contains(&sd), "{sd}");
    }

    #[test]
    fn many_positions_give_the_bits_of_one_position() {
        let shape = WaveShape::new(30.0, 0.7, 0.4).unwrap();
        let plan = GaborPlan::new(&fbm_plan(300.0, 6, 8), shape);
        let ps: Vec<WPos> = (0..300)
            .map(|i| WPos::from_metres(-700 + 7 * i, 33 + (i / 50) * 13))
            .collect();
        let mut many = vec![0.0; ps.len()];
        plan.eval_many(&ps, &mut many);
        for (p, v) in ps.iter().zip(&many) {
            assert_eq!(v.to_bits(), plan.eval(*p).to_bits());
        }
    }

    #[test]
    fn values_stay_inside_minus_one_to_one() {
        let shape = WaveShape::new(0.0, 1.0, 2.0).unwrap();
        let plan = GaborPlan::new(&fbm_plan(100.0, 1, 1), shape);
        for v in sample_grid(64, 5, |w| plan.eval(w)) {
            assert!(v.is_finite() && v > -1.0 && v < 1.0, "{v}");
        }
    }

    /// Band limit: with anisotropy 1 the power lies near the two frequencies `+-F` across the
    /// crests (crests along north, so waves along x), within the bell's bandwidth.
    #[test]
    fn anisotropic_power_sits_at_the_period_across_the_crests() {
        const N: usize = 128;
        let period_m = 64.0;
        let px_m = 4;
        let shape = WaveShape::new(0.0, 1.0, 0.5).unwrap();
        let plan = WavePlan::new(&fbm_plan(period_m, 1, 21), shape);
        let values = sample_grid(N as u32, px_m, |w| plan.sum(w, gabor_term));
        let power = power_spectrum(&values, N);
        // F in bins: N pixels of px_m metres hold N px_m / period periods
        let f0 = N as f32 * px_m as f32 / period_m;
        let (mut near, mut total) = (0.0f32, 0.0f32);
        for (i, p) in power.iter().enumerate() {
            let (fx, fy) = (signed_bin(i % N, N), signed_bin(i / N, N));
            total += p;
            // the bell of bandwidth b = 0.5 has spectral radius about b F (beyond it < 2%)
            if (fx.abs() - f0).abs() <= 0.75 * f0 && fy.abs() <= 0.75 * f0 {
                near += p;
            }
        }
        assert!(near > 0.9 * total, "{near} of {total}");
    }

    #[test]
    fn isotropic_power_lies_in_a_ring_around_the_period() {
        const N: usize = 128;
        let period_m = 64.0;
        let shape = WaveShape::new(0.0, 0.0, 0.5).unwrap();
        let plan = WavePlan::new(&fbm_plan(period_m, 1, 5), shape);
        let values = sample_grid(N as u32, 4, |w| plan.sum(w, gabor_term));
        let power = power_spectrum(&values, N);
        let f0 = N as f32 * 4.0 / period_m;
        let (mut ring, mut total, mut x_side) = (0.0f32, 0.0f32, 0.0f32);
        for (i, p) in power.iter().enumerate() {
            let (fx, fy) = (signed_bin(i % N, N), signed_bin(i / N, N));
            total += p;
            if ((fx * fx + fy * fy).sqrt() - f0).abs() <= 0.75 * f0 {
                ring += p;
            }
            if fx.abs() > fy.abs() {
                x_side += p;
            }
        }
        assert!(ring > 0.9 * total, "{ring} of {total}");
        // no preferred direction: about half the power on each side of the diagonals
        assert!(
            (0.35..0.65).contains(&(x_side / total)),
            "{}",
            x_side / total
        );
    }

    #[test]
    fn bad_shapes_are_errors() {
        assert!(WaveShape::new(f32::NAN, 0.5, 0.5).is_err());
        assert!(WaveShape::new(0.0, 1.5, 0.5).is_err());
        assert!(WaveShape::new(0.0, 0.5, 0.1).is_err());
        assert!(WaveShape::new(0.0, 0.5, 2.5).is_err());
        assert!(WaveShape::new(370.0, 0.0, 0.2).is_ok());
    }
}
