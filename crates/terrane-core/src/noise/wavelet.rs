//! Wavelet noise: band-limited noise from a tile of filtered random coefficients (HL22).
//!
//! Owner: HL22. Coordinates: [`super::value`]; the octave plan: [`super::fbm`].
//!
//! Method (Cook and DeRose 2005, "Wavelet noise", ACM Transactions on Graphics 24(3),
//! SIGGRAPH, sections 3 and 4 and the code of its appendix, rewritten):
//! 1. A periodic tile `R` of [`TILE_SIZE`]^2 random coefficients, here hashed from the key.
//! 2. Its coarse part: down-sampled by the quadratic B-spline analysis filter (the paper's 32
//!    coefficients `a_k`, [`ANALYSIS_HALF`]) and up-sampled again by the refinement filter
//!    `p_k` ([`REFINE`]), along x and then along y. The noise coefficients are
//!    `N = R - coarse(R)`: what the half-resolution B-spline cannot hold, so `N` carries no
//!    power below half of the tile's top frequency band.
//! 3. A copy shifted by an odd number of cells is added, which evens out the variance between
//!    even and odd coefficients (the paper's last step).
//! 4. The noise at a point is the quadratic B-spline of `N` (3 x 3 coefficients), whose
//!    spectrum is the band `[1/4, 1/2]` cycles per cell (wavelengths of 2 to 4 cells).
//!
//! The coefficients are scaled to unit root mean square once. Octaves follow the fBm plan
//! (key offsets and amplitudes), all on the one tile as in the paper; the lattice cell is half
//! the octave period, so the wavelengths lie between one and two periods. The sum is normalised
//! by the amplitudes and limited by [`soft_limit`] like Gabor noise.

use std::fmt;
use std::sync::Arc;

use super::exponential::soft_limit;
use super::fbm::FbmPlan;
use super::gabor::OUTPUT_SCALE;
use super::value::{Freq, INV_2_24, LOff, Lac, NoiseKey, WPos, lattice_axis};
use crate::ops::hash;

/// Cells along each side of the coefficient tile (the paper's size; the tile repeats every
/// 128 cells, 64 octave periods).
pub const TILE_SIZE: usize = 128;
/// `TILE_SIZE - 1`, to wrap cells into the tile (a power of two, so `&` is the modulo).
const TILE_MASK: i64 = TILE_SIZE as i64 - 1;
/// The analysis filter of the quadratic B-spline (Cook and DeRose 2005, appendix `aCoeffs`):
/// the first 16 of the 32 symmetric coefficients `a_{-16} .. a_{-1}`; `a_{k} = a_{-1-k}`. The
/// paper lists the second half with two rounding differences in the last digit; the mirror of
/// the first half is used so the filter is exactly symmetric.
pub const ANALYSIS_HALF: [f32; 16] = [
    0.000_334, -0.001_528, 0.000_410, 0.003_545, -0.000_938, -0.008_233, 0.002_172, 0.019_120,
    -0.005_040, -0.044_412, 0.011_655, 0.103_311, -0.025_936, -0.243_780, 0.033_979, 0.655_340,
];
/// Half the length of the analysis filter.
const ANALYSIS_RADIUS: i64 = 16;
/// The refinement filter of the quadratic B-spline (the paper's `pCoeffs`).
pub const REFINE: [f32; 4] = [0.25, 0.75, 0.75, 0.25];
/// One over the standard deviation of one octave: the B-spline evaluation of unit-RMS
/// coefficients keeps a deviation of about 0.44 (1.09 to 1.17 times 1 / 2.55 measured for 4
/// keys on 16384 points each; test `one_octave_has_about_unit_deviation`).
pub const WAVELET_UNIT_GAIN: f32 = 2.28;
/// Salt of the tile coefficients (the node key's salt is mixed with it).
const TILE_SALT: u32 = 0x3A7E_17E5;

/// The band-limited noise coefficients of one key, `TILE_SIZE` x `TILE_SIZE`, rows of x.
#[derive(Clone, PartialEq)]
pub struct WaveletTile {
    coefficients: Vec<f32>,
}

impl fmt::Debug for WaveletTile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WaveletTile({TILE_SIZE} x {TILE_SIZE})")
    }
}

impl WaveletTile {
    /// The tile of `key` (steps 1 to 3 and the unit scaling); about 1 ms.
    pub fn new(key: NoiseKey) -> Self {
        let tile_key = key.with_salt(key.salt ^ TILE_SALT);
        let mut random: Vec<f32> = (0..TILE_SIZE * TILE_SIZE)
            .map(|i| {
                hash::to_signed(tile_key.hash2((i % TILE_SIZE) as i64, (i / TILE_SIZE) as i64))
            })
            .collect();
        let coarse = coarse_part(&random);
        for (r, c) in random.iter_mut().zip(&coarse) {
            *r -= c;
        }
        let mut coefficients = add_odd_shift(&random);
        scale_to_unit_rms(&mut coefficients);
        Self { coefficients }
    }

    /// The coefficient at tile cell `(x, y)` (wrapped).
    #[inline]
    fn at(&self, x: i64, y: i64) -> f32 {
        self.coefficients[((y & TILE_MASK) as usize) * TILE_SIZE + (x & TILE_MASK) as usize]
    }

    /// Step 4: the quadratic B-spline of the coefficients at the lattice position given by
    /// its weights along x and y ([`spline_weights`]).
    pub fn eval(&self, x: &SplineAxis, y: &SplineAxis) -> f32 {
        let (mid_x, wx) = x;
        let (mid_y, wy) = y;
        let mut sum = 0.0f32;
        for (dy, wy) in wy.iter().enumerate() {
            let y = mid_y.wrapping_add(dy as i64 - 1);
            let mut row = 0.0f32;
            for (dx, wx) in wx.iter().enumerate() {
                row += wx * self.at(mid_x.wrapping_add(dx as i64 - 1), y);
            }
            sum += wy * row;
        }
        sum
    }
}

/// The B-spline weights along one lattice axis: the middle cell and the weights of the cells
/// `mid - 1, mid, mid + 1`.
pub type SplineAxis = (i64, [f32; 3]);

/// One octave of a wavelet plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveletOctave {
    /// Cycles of the lattice per metre (twice the octave frequency).
    pub freq: Freq,
    pub off: LOff<2>,
    pub amp: f32,
}

impl WaveletOctave {
    /// The spline weights along axis `a` (0: x, 1: y) at the world coordinate `q` (Q32.32):
    /// the lattice cell and fraction (value steps 5 to 7, with the octave offset).
    #[inline]
    pub fn axis(&self, a: usize, q: i64) -> SplineAxis {
        let (cell, frac) = lattice_axis(q, self.freq);
        let (frac, carry) = frac.overflowing_add(self.off.frac[a]);
        let cell = cell
            .wrapping_add(self.off.cell[a])
            .wrapping_add(carry as i64);
        spline_weights(cell, (frac >> 8) as f32 * INV_2_24)
    }

    /// The unit-deviation term of this octave at `w`, from the spline weights along y.
    #[inline]
    fn term(&self, tile: &WaveletTile, x_q: i64, y: &SplineAxis) -> f32 {
        WAVELET_UNIT_GAIN * tile.eval(&self.axis(0, x_q), y)
    }
}

/// Wavelet noise, ready to evaluate.
#[derive(Clone, Debug, PartialEq)]
pub struct WaveletPlan {
    pub tile: Arc<WaveletTile>,
    pub octaves: Vec<WaveletOctave>,
    /// `1 / sum a_k`.
    pub norm: f32,
}

impl WaveletPlan {
    /// The plan with the octave offsets and amplitudes of `plan` (basis, mode and fade bias
    /// are not used) on `tile`.
    pub fn new(plan: &FbmPlan, tile: Arc<WaveletTile>) -> Self {
        Self {
            tile,
            octaves: plan
                .octaves
                .iter()
                .map(|o| WaveletOctave {
                    freq: o.freq.scaled(Lac::TWO),
                    off: o.off,
                    amp: o.amp,
                })
                .collect(),
            norm: plan.norm,
        }
    }

    /// The value at `w`, in `(-1, 1)`.
    pub fn eval(&self, w: WPos) -> f32 {
        let mut v = 0.0f32;
        for o in &self.octaves {
            v += o.amp * o.term(&self.tile, w.x, &o.axis(1, w.y));
        }
        self.finish(v)
    }

    /// The values at many positions: `out[i] = self.eval(ps[i])`, the same bits, filled up to
    /// the shorter length. Octave by octave; the weights along y are kept while the positions
    /// stay on one row.
    pub fn eval_many(&self, ps: &[WPos], out: &mut [f32]) {
        let n = ps.len().min(out.len());
        let (ps, out) = (&ps[..n], &mut out[..n]);
        out.fill(0.0);
        for o in &self.octaves {
            let mut row: Option<(i64, SplineAxis)> = None;
            for (p, v) in ps.iter().zip(out.iter_mut()) {
                let y = match row {
                    Some((y_q, y)) if y_q == p.y => y,
                    _ => {
                        let y = o.axis(1, p.y);
                        row = Some((p.y, y));
                        y
                    }
                };
                *v += o.amp * o.term(&self.tile, p.x, &y);
            }
        }
        for v in out.iter_mut() {
            *v = self.finish(*v);
        }
    }

    /// The normalised, limited value of an octave sum.
    #[inline]
    fn finish(&self, sum: f32) -> f32 {
        soft_limit(OUTPUT_SCALE * (sum * self.norm))
    }
}

/// The weights of the quadratic B-spline at `cell + t` along one axis, for the cells
/// `mid - 1, mid, mid + 1` (`mid = ceil(cell + t - 1/2)`; Cook and DeRose 2005, appendix).
#[inline]
fn spline_weights(cell: i64, t: f32) -> SplineAxis {
    let (mid, s) = if t > 0.5 {
        (cell.wrapping_add(1), 1.5 - t)
    } else {
        (cell, 0.5 - t)
    };
    let low = 0.5 * s * s;
    let high = 0.5 * (1.0 - s) * (1.0 - s);
    (mid, [low, 1.0 - low - high, high])
}

/// Step 2: the tile down-sampled and up-sampled along x, then the result along y.
fn coarse_part(tile: &[f32]) -> Vec<f32> {
    let n = TILE_SIZE;
    let mut along_x = vec![0.0f32; n * n];
    for (row, out) in tile.chunks(n).zip(along_x.chunks_mut(n)) {
        upsample(&downsample(row), out);
    }
    let mut both = vec![0.0f32; n * n];
    let mut column = vec![0.0f32; n];
    let mut smoothed = vec![0.0f32; n];
    for x in 0..n {
        for (y, c) in column.iter_mut().enumerate() {
            *c = along_x[y * n + x];
        }
        upsample(&downsample(&column), &mut smoothed);
        for (y, s) in smoothed.iter().enumerate() {
            both[y * n + x] = *s;
        }
    }
    both
}

/// The analysis coefficient `a_j` for `j` in `-16..16`.
#[inline]
fn analysis_tap(j: i64) -> f32 {
    let k = (j + ANALYSIS_RADIUS) as usize;
    if k < ANALYSIS_HALF.len() {
        ANALYSIS_HALF[k]
    } else {
        ANALYSIS_HALF[2 * ANALYSIS_HALF.len() - 1 - k]
    }
}

/// Periodic down-sampling: `to[i] = sum_j a_j from[(2 i + j) mod n]`, `n / 2` values.
fn downsample(from: &[f32]) -> Vec<f32> {
    let n = from.len() as i64;
    (0..n / 2)
        .map(|i| {
            (-ANALYSIS_RADIUS..ANALYSIS_RADIUS)
                .map(|j| analysis_tap(j) * from[(2 * i + j).rem_euclid(n) as usize])
                .sum()
        })
        .collect()
}

/// Periodic up-sampling to `to.len()` values: `to[i] = sum_k p_{i - 2 k} from[k]` over the
/// two coarse values `k = i / 2, i / 2 + 1` that reach `i`.
fn upsample(from: &[f32], to: &mut [f32]) {
    let half = from.len();
    for (i, t) in to.iter_mut().enumerate() {
        let k = i / 2;
        let odd = i - 2 * k;
        *t = REFINE[2 + odd] * from[k % half] + REFINE[odd] * from[(k + 1) % half];
    }
}

/// Step 3: the tile plus itself shifted by `TILE_SIZE / 2 + 1` (odd) cells along both axes.
fn add_odd_shift(tile: &[f32]) -> Vec<f32> {
    let n = TILE_SIZE;
    let shift = n / 2 + 1;
    (0..n * n)
        .map(|i| {
            let (x, y) = (i % n, i / n);
            tile[i] + tile[((y + shift) % n) * n + (x + shift) % n]
        })
        .collect()
}

/// Scale the values to a root mean square of 1 (no-op for an all-zero tile).
fn scale_to_unit_rms(values: &mut [f32]) {
    let mean_square = values.iter().map(|v| v * v).sum::<f32>() / values.len() as f32;
    if mean_square > 0.0 {
        let scale = 1.0 / mean_square.sqrt();
        for v in values.iter_mut() {
            *v *= scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::fbm::{Basis, Fbm, FbmMode};
    use crate::noise::gabor::tests::{fbm_plan, power_spectrum, sample_grid, signed_bin};

    fn plan(period_m: f32, octaves: u32, seed: u64) -> WaveletPlan {
        let fbm = fbm_plan(period_m, octaves, seed);
        WaveletPlan::new(&fbm, Arc::new(WaveletTile::new(NoiseKey::new(seed, 0x77))))
    }

    /// One octave without the limiter: the unit-deviation term.
    fn one_octave(p: &WaveletPlan, w: WPos) -> f32 {
        let o = &p.octaves[0];
        o.term(&p.tile, w.x, &o.axis(1, w.y))
    }

    #[test]
    fn analysis_filter_is_symmetric_and_keeps_constants() {
        let taps: Vec<f32> = (-ANALYSIS_RADIUS..ANALYSIS_RADIUS)
            .map(analysis_tap)
            .collect();
        for k in 0..taps.len() {
            assert_eq!(taps[k], taps[taps.len() - 1 - k]);
        }
        assert!((taps.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        // a constant tile has no fine part: down then up gives it back
        let ones = vec![1.0f32; 64];
        let mut back = vec![0.0f32; 64];
        upsample(&downsample(&ones), &mut back);
        assert!(back.iter().all(|v| (v - 1.0).abs() < 1e-4));
    }

    #[test]
    fn spline_weights_sum_to_one_and_are_continuous_at_the_switch() {
        for i in 0..=64 {
            let t = i as f32 / 64.0;
            let (_, w) = spline_weights(10, t.min(0.999_999));
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        }
        // at t = 1/2 the two branches give the same values at the same cells
        let (mid_a, a) = spline_weights(3, 0.5);
        let (mid_b, b) = spline_weights(3, 0.500_000_06);
        assert_eq!((mid_a, mid_b), (3, 4));
        assert!((a[2] - b[1]).abs() < 1e-6 && (a[1] - b[0]).abs() < 1e-6 && b[2] < 1e-6);
    }

    #[test]
    fn axis_follows_the_lattice_position_with_the_octave_offset() {
        use crate::noise::value::lattice2;
        let p = plan(300.0, 3, 4);
        for o in &p.octaves {
            for w in [
                WPos::from_metres(-1234, 567),
                WPos::from_metres(98_765, -4321),
            ] {
                let l = lattice2(w, o.freq).offset(&o.off);
                let t = l.t();
                assert_eq!(o.axis(0, w.x), spline_weights(l.cell[0], t[0]));
                assert_eq!(o.axis(1, w.y), spline_weights(l.cell[1], t[1]));
            }
        }
    }

    #[test]
    fn tiles_depend_on_the_key_only() {
        let a = WaveletTile::new(NoiseKey::new(1, 2));
        assert_eq!(a, WaveletTile::new(NoiseKey::new(1, 2)));
        assert_ne!(a, WaveletTile::new(NoiseKey::new(2, 2)));
        let rms = (a.coefficients.iter().map(|v| v * v).sum::<f32>() / 16_384.0).sqrt();
        assert!((rms - 1.0).abs() < 1e-3);
    }

    #[test]
    fn one_octave_has_about_unit_deviation() {
        for seed in 0..6 {
            let p = plan(64.0, 1, seed);
            let values = sample_grid(128, 3, |w| one_octave(&p, w));
            let mean = values.iter().sum::<f32>() / values.len() as f32;
            let var =
                values.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / values.len() as f32;
            assert!((0.85..1.15).contains(&var.sqrt()), "{seed}: {}", var.sqrt());
        }
    }

    #[test]
    fn many_positions_give_the_bits_of_one_position() {
        let p = plan(500.0, 8, 3);
        let ps: Vec<WPos> = (0..200)
            .map(|i| WPos::from_metres(-300 + 9 * i, 77 + (i / 60) * 5))
            .collect();
        let mut many = vec![0.0; ps.len()];
        p.eval_many(&ps, &mut many);
        for (w, v) in ps.iter().zip(&many) {
            assert_eq!(v.to_bits(), p.eval(*w).to_bits());
            assert!(*v > -1.0 && *v < 1.0);
        }
    }

    /// The share of the power below `f_max` bins (radial) of one octave of a noise.
    fn low_power_share(values: &[f32], n: usize, f_max: f32) -> f32 {
        let power = power_spectrum(values, n);
        let (mut low, mut total) = (0.0f32, 0.0f32);
        for (i, p) in power.iter().enumerate() {
            let (fx, fy) = (signed_bin(i % n, n), signed_bin(i / n, n));
            total += p;
            if (fx * fx + fy * fy).sqrt() < f_max {
                low += p;
            }
        }
        low / total
    }

    /// Band limit (Cook and DeRose 2005, figure 7): one octave has its power in the band of
    /// 1/4 to 1/2 cycles per cell. Cells of 8 pixels on 128 pixels: the band is 4 to 8 bins.
    /// Below 2 bins (1/8 cycle per cell) wavelet noise keeps little power, and much less than
    /// value noise on the same cells.
    #[test]
    fn one_octave_is_band_limited() {
        const N: usize = 128;
        let (mut wavelet, mut value) = (0.0f32, 0.0f32);
        for seed in 0..3 {
            let p = plan(64.0, 1, seed);
            wavelet += low_power_share(&sample_grid(N as u32, 4, |w| one_octave(&p, w)), N, 2.0);
            // value noise of 32 m cells (period 32 m): the same lattice as the wavelet octave
            let v = Fbm::new(
                NoiseKey::new(seed, 5),
                Basis::Value,
                FbmMode::Standard,
                32.0,
                1,
                2.0,
                0.5,
            )
            .unwrap()
            .plan()
            .unwrap();
            value += low_power_share(&sample_grid(N as u32, 4, |w| v.eval(w)), N, 2.0);
        }
        println!(
            "power below 1/8 cycle per cell: wavelet {wavelet:.4}, value {value:.4} (sum of 3)"
        );
        assert!(wavelet < 0.03 * 3.0, "{wavelet}");
        assert!(wavelet < 0.25 * value, "{wavelet} {value}");
    }
}
