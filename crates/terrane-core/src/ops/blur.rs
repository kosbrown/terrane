//! ops::blur: separable Gaussian blur and the exact/LOD low-pass helper (plan 2.3, 3.1, 3.6).
//!
//! Owner: E2.
//!
//! # The tap table (copied by the WGSL kernel of GP4a)
//!
//! [`gauss_taps`] is the one place the Gaussian weights come from. For a standard deviation of
//! `sigma` pixels:
//!
//! - `radius = ceil(3 * sigma)` (the "Halo 3 sigma" of the plan); `sigma <= 1e-6` gives radius 0.
//! - `w[i] = exp(-i^2 / (2 sigma^2))` for `i = 0..=radius`, computed in f64 with `fmath::exp64`,
//!   divided by `w[0] + 2 * sum(w[1..])` and rounded to f32.
//! - `w[0]` is then set to `1 - 2 * sum(w[1..])` (f64, rounded to f32), so the f32 kernel sums
//!   to 1 as closely as f32 allows. Only the half kernel `w[0..=radius]` is stored; the kernel
//!   is symmetric.
//!
//! The CPU convolution per output value, in f32 and in this order (horizontal pass first, then
//! vertical, each the same 1-D rule):
//!
//! ```text
//! acc = w[0] * x[0]
//! for i in 1..=radius { acc += w[i] * (x[-i] + x[+i]) }
//! ```
//!
//! A GPU kernel that keeps this order gives results within float rounding of the CPU; the CPU is
//! the bit-exact reference.
//!
//! # Edges and tiles
//!
//! Outputs are computed on an output region `out` from a source field on the same world grid.
//! Source pixels outside the source field repeat the nearest edge pixel. If the source covers
//! `out` grown by [`halo_px`] pixels, no edge pixel is repeated and every output value has the
//! same bits as in a whole-field run: tiles equal whole.
//!
//! # Low-pass with a large sigma
//!
//! Up to [`MAX_EXACT_SIGMA_PX`] pixels the low-pass is the exact Gaussian. Above it the plan's LOD
//! rule applies (plan 3.6): blur on the world-aligned level `lod` with pixel size `px * 2^lod`,
//! where `sigma / (px * 2^lod)` lies in `24..=48`, then Catmull-Rom up to `out`.
//! [`low_pass_plan`] says which path and which region to read; [`low_pass_lod`] does the coarse
//! path from a coarse field (a Pull node fetches it), [`low_pass`] does either path from a
//! full-resolution source.

use crate::error::NodeError;
use crate::field::Field;
use crate::ops::{fmath, par, pyramid, resample};
use crate::region::{Region, whole_ratio};

/// Largest sigma in pixels that is blurred exactly at full resolution.
pub const MAX_EXACT_SIGMA_PX: f64 = 48.0;

/// Extra coarse pixels the LOD path reads on every side for the Catmull-Rom upsample.
pub const LOD_UPSAMPLE_MARGIN: u32 = 2;

/// Float noise ignored when the tap radius `3 sigma` is a whole number of pixels, so that
/// `3 * (k / 3.0)` gives radius `k`, not `k + 1`. Changing it changes every blur result.
const TAP_RADIUS_EPS: f64 = 1e-9;

/// The half kernel of a Gaussian: `weights[i]` is the weight of the taps at `-i` and `+i`.
#[derive(Clone, Debug, PartialEq)]
pub struct GaussTaps {
    /// Standard deviation in pixels the table was made for.
    pub sigma_px: f64,
    /// `ceil(3 * sigma_px)`; 0 for no blur.
    pub radius: u32,
    /// `radius + 1` weights; `weights[0] + 2 * sum(weights[1..])` is 1 within f32 rounding.
    pub weights: Vec<f32>,
}

impl GaussTaps {
    /// Sum of the full kernel in f64 (1 within f32 rounding).
    pub fn sum(&self) -> f64 {
        let side: f64 = self.weights.iter().skip(1).map(|&w| w as f64).sum();
        self.weights.first().map_or(0.0, |&w| w as f64) + 2.0 * side
    }
}

/// The tap table for a Gaussian of `sigma_px` pixels (see the module docs for the exact rule).
/// A non-finite or non-positive sigma gives the identity kernel `[1.0]`.
pub fn gauss_taps(sigma_px: f64) -> GaussTaps {
    if !(sigma_px.is_finite() && sigma_px > 1e-6) {
        return GaussTaps {
            sigma_px: 0.0,
            radius: 0,
            weights: vec![1.0],
        };
    }
    let radius = (3.0 * sigma_px - TAP_RADIUS_EPS).ceil().max(0.0) as u32;
    let inv = 1.0 / (2.0 * sigma_px * sigma_px);
    let raw: Vec<f64> = (0..=radius)
        .map(|i| fmath::exp64(-((i as f64) * (i as f64)) * inv))
        .collect();
    let total = raw[0] + 2.0 * raw[1..].iter().sum::<f64>();
    let mut weights: Vec<f32> = raw.iter().map(|w| (w / total) as f32).collect();
    let side: f64 = weights[1..].iter().map(|&w| w as f64).sum();
    weights[0] = (1.0 - 2.0 * side) as f32;
    GaussTaps {
        sigma_px,
        radius,
        weights,
    }
}

/// Halo in pixels of a Gaussian of `sigma_m` metres at pixel size `px`: `ceil(3 sigma / px)`.
pub fn halo_px(sigma_m: f64, px: f64) -> u32 {
    if !(px > 0.0 && px.is_finite()) {
        return 0;
    }
    gauss_taps(sigma_m / px).radius
}

/// Check that `src` and `out` can be combined: same pixel size, non-empty source.
pub(crate) fn check_grid(op: &str, src: &Field, out: &Region) -> Result<(), NodeError> {
    if src.region.is_empty() {
        return Err(NodeError::Contract(format!("{op}: empty source field")));
    }
    if !src.region.same_grid(out) {
        return Err(NodeError::Contract(format!(
            "{op}: source pixel size {} differs from output pixel size {}",
            src.region.px, out.px
        )));
    }
    Ok(())
}

/// Indices into `0..len` for the positions `start + k` (k = 0..n), clamped to the edge.
pub(crate) fn clamped_indices(start: i64, n: usize, len: u32) -> Vec<usize> {
    let hi = len as i64 - 1;
    (0..n as i64)
        .map(|k| (start + k).clamp(0, hi.max(0)) as usize)
        .collect()
}

/// Convolve one row: `dst[x] = sum taps of src[x + radius +- i]` (src is padded by `radius`
/// values on both sides, `ch` interleaved channels).
fn convolve_row(src: &[f32], dst: &mut [f32], taps: &GaussTaps, ch: usize) {
    let r = taps.radius as usize;
    let w0 = taps.weights[0];
    for (k, d) in dst.iter_mut().enumerate() {
        *d = w0 * src[k + r * ch];
    }
    for (i, &wi) in taps.weights.iter().enumerate().skip(1) {
        let lo = &src[(r - i) * ch..];
        let hi = &src[(r + i) * ch..];
        for (k, d) in dst.iter_mut().enumerate() {
            *d += wi * (lo[k] + hi[k]);
        }
    }
}

/// Separable convolution of `src` onto `out` with the same 1-D kernel in x and y.
pub(crate) fn convolve_separable(src: &Field, out: Region, taps: &GaussTaps) -> Field {
    let ch = src.channels as usize;
    let r = taps.radius as i64;
    let [sx, sy] = src.region.world_px();
    let [ox, oy] = out.world_px();
    let w = out.w as usize;
    let cols = clamped_indices(ox - sx - r, w + 2 * r as usize, src.region.w);
    let src_rows = clamped_indices(oy - sy - r, out.h as usize + 2 * r as usize, src.region.h);
    // Horizontal pass onto out's columns, for out's rows grown by r.
    let mid_region = Region::on_grid(out.px, ox, oy - r, out.w, out.h + 2 * r as u32);
    let mut mid = Field::with_channels(src.kind, mid_region, src.channels);
    let row_len = w * ch;
    par::for_rows_mut(&mut mid, |rows, band| {
        let mut padded = vec![0.0f32; (w + 2 * r as usize) * ch];
        for (k, y) in rows.enumerate() {
            let srow = src.row(src_rows[y as usize] as u32);
            for (p, &cx) in padded.chunks_exact_mut(ch.max(1)).zip(&cols) {
                p.copy_from_slice(&srow[cx * ch..cx * ch + ch]);
            }
            convolve_row(&padded, &mut band[k * row_len..(k + 1) * row_len], taps, ch);
        }
    });
    // Vertical pass.
    let mut dst = Field::with_channels(src.kind, out, src.channels);
    dst.unit = src.unit;
    let rr = r as u32;
    par::for_rows_mut(&mut dst, |rows, band| {
        let w0 = taps.weights[0];
        for (k, y) in rows.enumerate() {
            let o = &mut band[k * row_len..(k + 1) * row_len];
            let c = mid.row(y + rr);
            for (d, &v) in o.iter_mut().zip(c) {
                *d = w0 * v;
            }
            for (i, &wi) in taps.weights.iter().enumerate().skip(1) {
                let lo = mid.row(y + rr - i as u32);
                let hi = mid.row(y + rr + i as u32);
                for ((d, &a), &b) in o.iter_mut().zip(lo).zip(hi) {
                    *d += wi * (a + b);
                }
            }
        }
    });
    dst
}

/// Gaussian blur of `src` with standard deviation `sigma_m` metres, written on `out` (same pixel
/// size). Exact at every sigma (no LOD); the halo is [`halo_px`]. All channels are blurred.
pub fn gaussian(src: &Field, out: Region, sigma_m: f64) -> Result<Field, NodeError> {
    check_grid("blur::gaussian", src, &out)?;
    let taps = gauss_taps(sigma_m / out.px);
    Ok(convolve_separable(src, out, &taps))
}

/// Which path the low-pass of a given sigma takes on a given output region.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LowPassPlan {
    /// Exact Gaussian at full resolution; read `region` (= `out` grown by the halo).
    Exact { halo_px: u32, region: Region },
    /// Blur on the world-aligned level `lod` (pixel size `px * 2^lod`); read `region`, a region
    /// of that level (`out` coarsened, grown by the coarse halo and [`LOD_UPSAMPLE_MARGIN`]).
    Lod { lod: u32, region: Region },
}

impl LowPassPlan {
    /// The level to read (0 for the exact path).
    pub fn lod(&self) -> u32 {
        match self {
            LowPassPlan::Exact { .. } => 0,
            LowPassPlan::Lod { lod, .. } => *lod,
        }
    }

    /// The region to read, on the grid of [`LowPassPlan::lod`].
    pub fn region(&self) -> Region {
        match self {
            LowPassPlan::Exact { region, .. } | LowPassPlan::Lod { region, .. } => *region,
        }
    }
}

/// The LOD level for `sigma_px`: the smallest `n` with `sigma_px / 2^n <= 48`. For `n > 0`
/// the coarse sigma lies in `24..=48` pixels.
pub fn lod_for_sigma(sigma_px: f64) -> u32 {
    let mut n = 0u32;
    if !sigma_px.is_finite() {
        return 0;
    }
    while sigma_px / f64::from(1u32 << n) > MAX_EXACT_SIGMA_PX && n < 30 {
        n += 1;
    }
    n
}

/// Decide the low-pass path for `sigma_m` on `out` and the region it reads (plan 3.6).
pub fn low_pass_plan(sigma_m: f64, out: Region) -> LowPassPlan {
    let sigma_px = if out.px > 0.0 { sigma_m / out.px } else { 0.0 };
    let lod = lod_for_sigma(sigma_px);
    if lod == 0 {
        let h = gauss_taps(sigma_px).radius;
        return LowPassPlan::Exact {
            halo_px: h,
            region: out.expand_px(h),
        };
    }
    let f = 1u32 << lod;
    let halo = gauss_taps(sigma_px / f as f64).radius + LOD_UPSAMPLE_MARGIN;
    LowPassPlan::Lod {
        lod,
        region: out.coarsen(f).expand_px(halo),
    }
}

/// The coarse low-pass path: blur `coarse` (pixel size `out.px * 2^lod`, covering
/// [`low_pass_plan`]'s region) by `sigma_m` and bring it onto `out` with Catmull-Rom.
pub fn low_pass_lod(coarse: &Field, out: Region, sigma_m: f64) -> Result<Field, NodeError> {
    if coarse.region.is_empty() || out.is_empty() {
        return Err(NodeError::Contract(
            "blur::low_pass_lod: empty region".into(),
        ));
    }
    let ratio = coarse.region.px / out.px;
    let power_of_two = whole_ratio(ratio).is_some_and(|k| (k as u64).is_power_of_two());
    if !power_of_two {
        return Err(NodeError::Contract(format!(
            "blur::low_pass_lod: coarse pixel size {} is not a power-of-two multiple of {}",
            coarse.region.px, out.px
        )));
    }
    let taps = gauss_taps(sigma_m / coarse.region.px);
    let blurred = convolve_separable(coarse, coarse.region, &taps);
    Ok(resample::resample(
        &blurred,
        out,
        resample::Filter::CatmullRom,
    ))
}

/// Low-pass of `src` (full resolution) by `sigma_m` onto `out`, by the path [`low_pass_plan`]
/// chooses. The exact path edge-clamps like [`gaussian`]. The LOD path box-downsamples the
/// part of `src` under the plan's coarse region, which must lie inside `src` (else a Contract
/// error naming the region): a node reads that region at full resolution or fetches the coarse
/// level itself and calls [`low_pass_lod`].
pub fn low_pass(src: &Field, out: Region, sigma_m: f64) -> Result<Field, NodeError> {
    check_grid("blur::low_pass", src, &out)?;
    match low_pass_plan(sigma_m, out) {
        LowPassPlan::Exact { .. } => gaussian(src, out, sigma_m),
        LowPassPlan::Lod { lod, region } => {
            let fine = region.refine(1 << lod);
            if !src.region.contains_region(&fine) {
                return Err(NodeError::Contract(format!(
                    "blur::low_pass: the LOD path needs the source on {fine:?}"
                )));
            }
            let coarse = pyramid::downsample(&src.crop(&fine)?, 1 << lod)?;
            low_pass_lod(&coarse, out, sigma_m)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::ops::hash::hash_unit;

    fn noise(r: Region, ch: u8) -> Field {
        let [ix, iy] = r.world_px();
        let mut f = Field::with_channels(FieldKind::Scalar, r, ch);
        for y in 0..r.h {
            for x in 0..r.w {
                for c in 0..ch {
                    let v = hash_unit(7, c as u32, ix + x as i64, iy + y as i64, 0);
                    f.set(x, y, c, v);
                }
            }
        }
        f
    }

    #[test]
    fn taps_are_normalised_and_symmetric() {
        for s in [0.3, 0.5, 1.0, 2.5, 7.0, 24.0, 48.0] {
            let t = gauss_taps(s);
            assert_eq!(t.radius, (3.0f64 * s).ceil() as u32);
            assert_eq!(t.weights.len(), t.radius as usize + 1);
            assert!((t.sum() - 1.0).abs() < 1e-6, "sigma {s}: sum {}", t.sum());
            assert!(t.weights.windows(2).all(|w| w[0] >= w[1]));
        }
        let id = gauss_taps(0.0);
        assert_eq!((id.radius, id.weights.clone()), (0, vec![1.0]));
        assert_eq!(gauss_taps(f64::NAN).radius, 0);
        assert_eq!(gauss_taps(-1.0).radius, 0);
        // The table is reproducible: same bits every call.
        assert_eq!(gauss_taps(3.3), gauss_taps(3.3));
    }

    #[test]
    fn halo_is_three_sigma() {
        assert_eq!(halo_px(10.0, 1.0), 30);
        assert_eq!(halo_px(10.0, 2.0), 15);
        assert_eq!(halo_px(0.0, 2.0), 0);
        assert_eq!(halo_px(1.0, 0.0), 0);
    }

    #[test]
    fn impulse_response_is_the_kernel() {
        let r = Region::on_grid(2.0, -20, 5, 41, 41);
        let mut f = Field::new(FieldKind::Height, r);
        f.set(20, 20, 0, 1.0);
        let sigma_m = 6.0; // 3 px
        let out = gaussian(&f, r, sigma_m).unwrap();
        let t = gauss_taps(3.0);
        let mut sum = 0.0f64;
        for y in 0..41u32 {
            for x in 0..41u32 {
                let dx = (x as i64 - 20).unsigned_abs() as usize;
                let dy = (y as i64 - 20).unsigned_abs() as usize;
                let want = if dx <= 9 && dy <= 9 {
                    t.weights[dx] * t.weights[dy]
                } else {
                    0.0
                };
                let got = out.get(x, y, 0).unwrap();
                assert!((got - want).abs() < 1e-7, "({x},{y}) {got} vs {want}");
                sum += got as f64;
            }
        }
        assert!((sum - 1.0).abs() < 1e-5);
        // Analytic Gaussian: the centre weight of a 1-D kernel is about 1 / (sqrt(2 pi) sigma).
        let c = t.weights[0] as f64;
        assert!((c - 1.0 / ((2.0 * std::f64::consts::PI).sqrt() * 3.0)).abs() < 1e-3);
    }

    #[test]
    fn constant_stays_constant_and_channels_are_independent() {
        let r = Region::on_grid(1.0, 0, 0, 30, 20);
        let mut f = Field::with_channels(FieldKind::Scalar, r, 2);
        for y in 0..20 {
            for x in 0..30 {
                f.set(x, y, 0, 5.0);
                f.set(x, y, 1, x as f32);
            }
        }
        let out = gaussian(&f, r, 2.0).unwrap();
        for y in 0..20 {
            for x in 0..30 {
                assert!((out.get(x, y, 0).unwrap() - 5.0).abs() < 1e-5);
            }
            // A linear ramp is kept away from the edges (symmetric kernel).
            for x in 8..22 {
                assert!((out.get(x, y, 1).unwrap() - x as f32).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn whole_equals_tiled_with_halo() {
        let sigma_m = 2.5 * 3.0;
        let px = 3.0;
        let h = halo_px(sigma_m, px);
        let whole_out = Region::on_grid(px, 13, -7, 90, 70);
        let src = noise(whole_out.expand_px(h), 1);
        let whole = gaussian(&src, whole_out, sigma_m).unwrap();
        for (tx, ty, tw, th) in [(13, -7, 31, 23), (44, 16, 33, 25), (77, 40, 26, 23)] {
            let t = Region::on_grid(px, tx, ty, tw, th);
            let s = src.crop(&t.expand_px(h)).unwrap();
            let tile = gaussian(&s, t, sigma_m).unwrap();
            assert!(tile.bits_eq(&whole.crop(&t).unwrap()));
        }
    }

    #[test]
    fn grid_mismatch_is_an_error() {
        let f = Field::new(FieldKind::Height, Region::on_grid(1.0, 0, 0, 4, 4));
        assert!(gaussian(&f, Region::on_grid(2.0, 0, 0, 4, 4), 1.0).is_err());
        let empty = Field::new(FieldKind::Height, Region::on_grid(1.0, 0, 0, 0, 4));
        assert!(gaussian(&empty, Region::on_grid(1.0, 0, 0, 4, 4), 1.0).is_err());
    }

    #[test]
    fn edge_clamp_when_source_is_short() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let f = Field::filled(FieldKind::Height, r, 2.0);
        let out = gaussian(&f, r.expand_px(3), 1.5).unwrap();
        assert!(out.data().iter().all(|v| (v - 2.0).abs() < 1e-5));
    }

    #[test]
    fn lod_choice() {
        assert_eq!(lod_for_sigma(10.0), 0);
        assert_eq!(lod_for_sigma(48.0), 0);
        assert_eq!(lod_for_sigma(49.0), 1);
        assert_eq!(lod_for_sigma(96.0), 1);
        assert_eq!(lod_for_sigma(200.0), 3);
        assert_eq!(lod_for_sigma(f64::INFINITY), 0);
        for s in [49.0, 70.0, 96.5, 150.0, 1000.0] {
            let n = lod_for_sigma(s);
            let c = s / f64::from(1u32 << n);
            assert!((24.0..=48.0).contains(&c), "{s} -> {c}");
        }
    }

    #[test]
    fn low_pass_plan_regions() {
        let out = Region::on_grid(1.0, 100, 50, 64, 64);
        match low_pass_plan(10.0, out) {
            LowPassPlan::Exact { halo_px, region } => {
                assert_eq!(halo_px, 30);
                assert_eq!(region, out.expand_px(30));
            }
            p => panic!("{p:?}"),
        }
        let p = low_pass_plan(100.0, out);
        assert_eq!(p.lod(), 2);
        let r = p.region();
        assert_eq!(r.px, 4.0);
        let halo = gauss_taps(25.0).radius + LOD_UPSAMPLE_MARGIN;
        assert_eq!(r, out.coarsen(4).expand_px(halo));
        assert_eq!(low_pass_plan(10.0, out).lod(), 0);
    }

    #[test]
    fn low_pass_exact_matches_gaussian_and_lod_is_close() {
        // A smooth bump: the LOD path must agree with the exact blur closely.
        let out = Region::on_grid(1.0, 0, 0, 96, 96);
        let sigma = 60.0; // 60 px -> lod 1, coarse sigma 30
        let p = low_pass_plan(sigma, out);
        assert_eq!(p.lod(), 1);
        let src_r = p.region().refine(2).expand_px(4);
        let src = Field::from_fn(FieldKind::Height, src_r, |x, y, _| {
            let c = src_r.pixel_center(x as i64, y as i64);
            let d2 = (c.x - 48.0) * (c.x - 48.0) + (c.y - 48.0) * (c.y - 48.0);
            fmath::exp64(-d2 / (2.0 * 40.0 * 40.0)) as f32 * 100.0
        });
        let lod = low_pass(&src, out, sigma).unwrap();
        let exact = gaussian(&src, out, sigma).unwrap();
        let mut max = 0.0f32;
        for (a, b) in lod.data().iter().zip(exact.data()) {
            max = max.max((a - b).abs());
        }
        assert!(max < 0.5, "max diff {max} of a 100 m bump");
        // Exact path is gaussian itself.
        let small = low_pass(&src, out, 5.0).unwrap();
        assert!(small.bits_eq(&gaussian(&src, out, 5.0).unwrap()));
        // Missing coarse source is a contract error.
        let short = src.crop(&out).unwrap();
        assert!(low_pass(&short, out, sigma).is_err());
        // Wrong coarse grid.
        let bad = Field::new(FieldKind::Height, Region::on_grid(3.0, 0, 0, 10, 10));
        assert!(low_pass_lod(&bad, out, sigma).is_err());
    }

    #[test]
    fn clamped_indices_clamp() {
        assert_eq!(clamped_indices(-2, 6, 3), vec![0, 0, 0, 1, 2, 2]);
    }

    #[test]
    fn same_bits_for_every_thread_count() {
        use crate::eval::threads::EvalPool;
        let r = Region::on_grid(1.0, 0, 0, 200, 150);
        let src = noise(r, 1);
        let base = EvalPool::new("t-blur", 1, 0)
            .unwrap()
            .install(|| gaussian(&src, r, 4.0).unwrap());
        for n in [2, 4, 7] {
            let got = EvalPool::new("t-blur", n, 0)
                .unwrap()
                .install(|| gaussian(&src, r, 4.0).unwrap());
            assert!(got.bits_eq(&base), "{n} threads");
        }
    }
}
