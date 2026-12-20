//! `basic.frequency_bands`: a band equalizer for heights (Pull).
//!
//! # Method
//!
//! The height is split into frequency bands by a Laplacian pyramid (P. J. Burt and
//! E. H. Adelson, "The Laplacian Pyramid as a Compact Image Code", IEEE Trans. Comm. 31(4),
//! 1983). The pyramid here is not decimated and its scales are anchored in world metres, so a
//! band is the same in every tile and at every preview resolution: with the Gaussian low-pass
//! `LP_k = LP(h, sigma_k)`, `sigma_k = base_scale * 2^k` metres (`k = 0..n`), and `LP_-1 = h`,
//!
//! ```text
//! band_k = LP_(k-1) - LP_k            k = 0..n   (band 0 holds everything finer than base_scale)
//! rest   = LP_(n-1)                              (the broad shape, kept as it is)
//! h      = sum(band_k) + rest
//! out    = h + mask * sum((w_k - 1) * band_k)    (w_k = 1 leaves band k unchanged)
//! ```
//!
//! The change is summed per pixel in f64, so with every weight at 1 the output has the input's
//! bits. A low-pass is computed only when a band next to it has a weight other than 1.
//!
//! # Regions (plan 2.3 Pull, 3.6)
//!
//! A low-pass with sigma up to [`blur::MAX_EXACT_SIGMA_PX`] pixels is the exact Gaussian of the
//! full-resolution input (halo 3 sigma). A coarser one reads the world-aligned level of
//! `blur::low_pass_plan` and is scaled up with Catmull-Rom, as the volume rule does. The node
//! declares the full-resolution region of its finest exact low-pass and one coarse region per
//! LOD low-pass in `input_regions`.

use crate::common::unit01;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::ops::blur::{self, LowPassPlan};
use terrane_core::ops::par;
use terrane_core::params::{Cond, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Most bands a node can have (8 octaves of scale: `base_scale` to `base_scale * 128`).
pub const MAX_BANDS: usize = 8;

/// Highest band weight: a band three times as strong is already a strong exaggeration.
pub const MAX_WEIGHT: f64 = 3.0;

/// A band weight parameter: 0 removes the band, 1 keeps it, up to 3 boosts it.
const fn weight(id: &'static str, label: &'static str, shown_above: f64) -> ParamSpec {
    ParamSpec::float(id, label, 0.0, MAX_WEIGHT, 1.0)
        .group("Weights")
        .visible_when(Cond::Greater {
            param: "bands",
            value: shown_above,
        })
        .mutation(0.15)
}

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "base_scale",
        "Finest Scale",
        ParamKind::Float {
            min: 1.0,
            max: 5000.0,
            soft_min: 10.0,
            soft_max: 1000.0,
            default: 50.0,
            step: 0.0,
            unit: Unit::Metres,
            log: true,
        },
    )
    .mutation(0.2)
    .help("The scale in metres between band 1 and band 2. Band 1 holds the detail finer than this; every further band is twice as coarse as the one before."),
    ParamSpec::new(
        "bands",
        "Bands",
        ParamKind::Int {
            min: 1,
            max: MAX_BANDS as i64,
            default: 6,
        },
    )
    .help("How many bands to split the height into (1 to 8). What is coarser than the last band stays unchanged."),
    weight("band_1", "Band 1", 0.0).help(
        "Weight of the finest band (detail finer than Finest Scale). 0 removes it, 1 keeps it, above 1 sharpens it.",
    ),
    weight("band_2", "Band 2", 1.0).help(
        "Weight of the band from 1 to 2 times Finest Scale. 0 removes it, 1 keeps it, above 1 boosts it.",
    ),
    weight("band_3", "Band 3", 2.0).help(
        "Weight of the band from 2 to 4 times Finest Scale. 0 removes it, 1 keeps it, above 1 boosts it.",
    ),
    weight("band_4", "Band 4", 3.0).help(
        "Weight of the band from 4 to 8 times Finest Scale. 0 removes it, 1 keeps it, above 1 boosts it.",
    ),
    weight("band_5", "Band 5", 4.0).help(
        "Weight of the band from 8 to 16 times Finest Scale. 0 removes it, 1 keeps it, above 1 boosts it.",
    ),
    weight("band_6", "Band 6", 5.0).help(
        "Weight of the band from 16 to 32 times Finest Scale. 0 removes it, 1 keeps it, above 1 boosts it.",
    ),
    weight("band_7", "Band 7", 6.0).help(
        "Weight of the band from 32 to 64 times Finest Scale. 0 removes it, 1 keeps it, above 1 boosts it.",
    ),
    weight("band_8", "Band 8", 7.0).help(
        "Weight of the band from 64 to 128 times Finest Scale. 0 removes it, 1 keeps it, above 1 boosts it.",
    ),
];

/// The weight parameter ids, finest band first.
const WEIGHT_IDS: [&str; MAX_BANDS] = [
    "band_1", "band_2", "band_3", "band_4", "band_5", "band_6", "band_7", "band_8",
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Splits the height into bands of detail, from fine to coarse, and gives each band its own weight: boost the big shapes, soften the middle detail or sharpen the fine detail in one node. The mask fades the change in. Removed is the input minus the result.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("removed", "Removed", PortKind::Scalar),
    ],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 110.0,
        mem_layers: 10,
    },
    ..NodeSpec::new("basic.frequency_bands", "Frequency Bands", "basic")
};

/// The parameters of one Frequency Bands node, checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// `sigma_0` in metres.
    pub base_m: f64,
    /// One weight per band, finest first (1 to [`MAX_BANDS`] entries, each in `0..=3`).
    pub weights: Vec<f64>,
}

/// What one request reads and which low-passes it computes.
#[derive(Clone, Debug, PartialEq)]
pub struct BandsPlan {
    /// The full-resolution height region (the request grown by the largest exact halo).
    pub fine: Region,
    /// `(k, plan)` for every low-pass `LP_k` the result needs, in band order.
    pub low_passes: Vec<(usize, LowPassPlan)>,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Settings, NodeError> {
        let base_m = p.float("base_scale")?;
        if !(base_m.is_finite() && base_m > 0.0) {
            return Err(NodeError::bad_param(
                "base_scale",
                "Frequency Bands: Finest Scale must be a positive number of metres",
            ));
        }
        let bands = p.int("bands")?.clamp(1, MAX_BANDS as i64) as usize;
        let weights = WEIGHT_IDS[..bands]
            .iter()
            .map(|id| {
                let w = p.float(id)?;
                if w.is_finite() {
                    Ok(w.clamp(0.0, MAX_WEIGHT))
                } else {
                    Err(NodeError::bad_param(
                        id,
                        "Frequency Bands: a band weight must be a number from 0 to 3",
                    ))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Settings { base_m, weights })
    }

    /// The standard deviation in metres of the low-pass `LP_k` (`base_scale * 2^k`).
    pub fn sigma_m(&self, k: usize) -> f64 {
        self.base_m * f64::from(1u32 << k.min(30))
    }

    /// True when `LP_k` is needed: band `k` or band `k + 1` has a weight other than 1.
    pub fn needs_low_pass(&self, k: usize) -> bool {
        let changes = |i: usize| self.weights.get(i).is_some_and(|&w| w != 1.0);
        changes(k) || changes(k + 1)
    }

    /// The regions and low-pass paths of the request region `out`.
    pub fn plan(&self, out: Region) -> BandsPlan {
        let low_passes: Vec<(usize, LowPassPlan)> = (0..self.weights.len())
            .filter(|&k| self.needs_low_pass(k))
            .map(|k| (k, blur::low_pass_plan(self.sigma_m(k), out)))
            .collect();
        let max_halo = low_passes
            .iter()
            .filter_map(|(_, plan)| match plan {
                LowPassPlan::Exact { halo_px, .. } => Some(*halo_px),
                LowPassPlan::Lod { .. } => None,
            })
            .max()
            .unwrap_or(0);
        BandsPlan {
            fine: out.expand_px(max_halo),
            low_passes,
        }
    }

    /// The input requests of `out`: the fine height, one coarse height per LOD low-pass and the
    /// mask on `out`.
    pub fn requests(&self, out: Region) -> Vec<InputRequest> {
        let plan = self.plan(out);
        let mut requests = vec![InputRequest {
            input: "height",
            region: plan.fine,
            lod: 0,
        }];
        for (_, low_pass) in &plan.low_passes {
            if let LowPassPlan::Lod { lod, region } = low_pass {
                requests.push(InputRequest {
                    input: "height",
                    region: *region,
                    lod: *lod,
                });
            }
        }
        requests.push(InputRequest {
            input: "mask",
            region: out,
            lod: 0,
        });
        requests
    }
}

/// The result on `out` from a full-resolution height `src` (which must cover the fine region
/// of [`Settings::plan`] and, for coarse bands, the full-resolution area under their LOD
/// regions). Used by tests and tools; the node itself fetches coarse levels.
pub fn equalize(
    s: &Settings,
    src: &Field,
    mask: Option<&Field>,
    out: Region,
) -> Result<(Field, Field), NodeError> {
    let plan = s.plan(out);
    let mut lows: Vec<Option<Field>> = vec![None; s.weights.len()];
    for (k, _) in &plan.low_passes {
        lows[*k] = Some(blur::low_pass(src, out, s.sigma_m(*k))?);
    }
    let h = src.crop(&out)?;
    combine(s, &h, &lows, mask)
}

/// `(height, removed)` on `h`'s region from the low-passes `lows[k]` (`Some` exactly where
/// [`Settings::needs_low_pass`]), all on `h`'s region, and an optional mask covering it.
pub fn combine(
    s: &Settings,
    h: &Field,
    lows: &[Option<Field>],
    mask: Option<&Field>,
) -> Result<(Field, Field), NodeError> {
    let out = h.region;
    let mask = mask.map(|m| m.crop(&out)).transpose()?;
    for (k, low) in lows.iter().enumerate() {
        let wanted = s.needs_low_pass(k);
        if wanted != low.is_some() || low.as_ref().is_some_and(|l| l.region != out) {
            return Err(NodeError::Contract(format!(
                "frequency_bands: low-pass {k} is missing or not on the request region"
            )));
        }
    }
    let mut height = Field::new(FieldKind::Height, out).with_unit(Unit::Metres);
    let mut removed = Field::new(FieldKind::Scalar, out).with_unit(Unit::Metres);
    let w = out.w as usize;
    let low_data: Vec<Option<&[f32]>> = lows.iter().map(|l| l.as_ref().map(Field::data)).collect();
    let mask_data = mask.as_ref().map(|m| m.data());
    par::for_rows_mut_n(&mut [&mut height, &mut removed], |rows, bands| {
        let start = rows.start as usize * w;
        let n = rows.len() * w;
        for i in start..start + n {
            let input = f64::from(h.data()[i]);
            let weight_mask = mask_data.map_or(1.0, |m| f64::from(unit01(m[i])));
            let change = weight_mask * band_change(&s.weights, input, &low_data, i);
            bands[0][i - start] = (input + change) as f32;
            bands[1][i - start] = (-change) as f32;
        }
    });
    Ok((height, removed))
}

/// `sum((w_k - 1) * band_k)` at pixel `i`, with `band_k = LP_(k-1) - LP_k` and `LP_-1 = input`.
fn band_change(weights: &[f64], input: f64, lows: &[Option<&[f32]>], i: usize) -> f64 {
    let mut finer = input;
    let mut change = 0.0;
    for (&w, low) in weights.iter().zip(lows) {
        if let Some(low) = low {
            let coarser = f64::from(low[i]);
            if w != 1.0 {
                change += (w - 1.0) * (finer - coarser);
            }
            finer = coarser;
        }
    }
    change
}

/// The Frequency Bands node.
pub struct FrequencyBands;

impl Node for FrequencyBands {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        match Settings::from_params(p) {
            Ok(s) => InputPlan::Explicit(s.requests(out)),
            Err(_) => InputPlan::Explicit(vec![
                InputRequest {
                    input: "height",
                    region: out,
                    lod: 0,
                },
                InputRequest {
                    input: "mask",
                    region: out,
                    lod: 0,
                },
            ]),
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let s = Settings::from_params(ctx.p())?;
        let out = ctx.region();
        let plan = s.plan(out);
        let fine = ctx.fetch("height", plan.fine)?;
        let mask = if ctx.field("mask").is_some() {
            Some(ctx.fetch("mask", out)?)
        } else {
            None
        };
        let mut lows: Vec<Option<Field>> = vec![None; s.weights.len()];
        for (k, low_pass) in &plan.low_passes {
            ctx.cancelled()?;
            let sigma = s.sigma_m(*k);
            lows[*k] = Some(match low_pass {
                LowPassPlan::Exact { .. } => blur::gaussian(&fine, out, sigma)?,
                LowPassPlan::Lod { region, .. } => {
                    let coarse = ctx.fetch("height", *region)?;
                    blur::low_pass_lod(&coarse, out, sigma)?
                }
            });
        }
        ctx.cancelled()?;
        let h = fine.crop(&out)?;
        let (height, removed) = combine(&s, &h, &lows, mask.as_deref())?;
        ctx.set("height", height);
        if ctx.wants("removed") {
            ctx.set("removed", removed);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::sync::Arc;
    use terrane_core::data::Data;
    use terrane_core::eval::budget::Budget;
    use terrane_core::eval::engine::Engine;
    use terrane_core::eval::request::{CancelToken, EvalOpts};
    use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
    use terrane_core::ops::hash::hash_unit;
    use terrane_core::params::ParamValue;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::golden::Golden;
    use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

    fn settings(base_m: f64, weights: &[f64]) -> Settings {
        Settings {
            base_m,
            weights: weights.to_vec(),
        }
    }

    fn params(base_m: f64, weights: &[f64]) -> Params {
        let mut p = Params::defaults(PARAMS)
            .with("base_scale", ParamValue::Float(base_m))
            .with("bands", ParamValue::Int(weights.len() as i64));
        for (id, w) in WEIGHT_IDS.iter().zip(weights) {
            p = p.with(*id, ParamValue::Float(*w));
        }
        p
    }

    /// White noise in `-1..1` keyed by world pixel.
    fn white_noise(r: Region) -> Field {
        let [ix, iy] = r.world_px();
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            2.0 * hash_unit(5, 0, ix + i64::from(x), iy + i64::from(y), 0) - 1.0
        })
    }

    /// Wavelength in pixels of the test wave of band `j` for a finest scale of 2 px: 4 px for
    /// band 1 (near the Nyquist limit), else `8 * 2^j` px, near the peak of the band's response
    /// (`sigma * omega = pi / 2`). All divide 512, so the test region holds whole periods.
    fn test_wavelength_px(j: usize) -> f64 {
        if j == 0 {
            4.0
        } else {
            8.0 * f64::from(1u32 << j)
        }
    }

    /// One cosine per band, along x for even bands and along y for odd ones.
    fn band_waves(r: Region, bands: usize) -> Field {
        let [ix, iy] = r.world_px();
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            (0..bands)
                .map(|j| {
                    let pos = if j.is_multiple_of(2) {
                        ix + i64::from(x)
                    } else {
                        iy + i64::from(y)
                    };
                    let phase = std::f64::consts::TAU * pos as f64 / test_wavelength_px(j);
                    terrane_core::ops::fmath::cos64(phase) as f32
                })
                .sum()
        })
    }

    /// The amplitude of the test wave of band `j` in `f` (a DFT bin over whole periods).
    fn wave_amplitude(f: &Field, j: usize) -> f64 {
        let r = f.region;
        let [ix, iy] = r.world_px();
        let (mut re, mut im) = (0.0, 0.0);
        for y in 0..r.h {
            for x in 0..r.w {
                let pos = if j.is_multiple_of(2) {
                    ix + i64::from(x)
                } else {
                    iy + i64::from(y)
                };
                let phase = std::f64::consts::TAU * pos as f64 / test_wavelength_px(j);
                let v = f64::from(f.get(x, y, 0).unwrap_or(0.0));
                re += v * terrane_core::ops::fmath::cos64(phase);
                im += v * terrane_core::ops::fmath::sin64(phase);
            }
        }
        2.0 * (re * re + im * im).sqrt() / f64::from(r.w * r.h)
    }

    fn max_abs_diff(a: &Field, b: &Field) -> f32 {
        a.data()
            .iter()
            .zip(b.data())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn defaults_parse_and_keep_every_band() {
        let s = Settings::from_params(&Params::defaults(PARAMS)).unwrap();
        assert_eq!(s.base_m, 50.0);
        assert_eq!(s.weights, vec![1.0; 6]);
        assert!((0..6).all(|k| !s.needs_low_pass(k)));
        assert_eq!(s.sigma_m(3), 400.0);
    }

    #[test]
    fn only_low_passes_next_to_a_changed_band_are_needed() {
        let s = settings(10.0, &[1.0, 1.0, 2.0, 1.0, 1.0]);
        let needed: Vec<usize> = (0..5).filter(|&k| s.needs_low_pass(k)).collect();
        assert_eq!(needed, vec![1, 2]);
        let last = settings(10.0, &[1.0, 1.0, 0.5]);
        assert!(last.needs_low_pass(2) && last.needs_low_pass(1) && !last.needs_low_pass(0));
    }

    #[test]
    fn plan_reads_exact_bands_at_full_resolution_and_coarse_bands_from_a_level() {
        let out = Region::on_grid(4.0, 100, -40, 64, 48);
        // sigmas 40, 80, 160 and 320 m: 10, 20, 40 px exact, 80 px from level 1
        let s = settings(40.0, &[2.0, 2.0, 2.0, 2.0]);
        let plan = s.plan(out);
        assert_eq!(plan.low_passes.len(), 4);
        assert_eq!(plan.fine, out.expand_px(120));
        let reqs = s.requests(out);
        assert_eq!(reqs.len(), 3);
        assert_eq!((reqs[1].input, reqs[1].lod), ("height", 1));
        assert_eq!(reqs[1].region.px, 8.0);
        assert_eq!((reqs[2].input, reqs[2].region), ("mask", out));
        // nothing changed: only the request itself is read
        let same = settings(40.0, &[1.0; 4]);
        assert_eq!(same.plan(out).fine, out);
    }

    #[test]
    fn all_weights_one_return_the_input_bits() {
        let r = Region::on_grid(2.0, 3, 7, 80, 60);
        let s = settings(8.0, &[1.0; 8]);
        let src = white_noise(r.expand_px(10));
        let (h, removed) = equalize(&s, &src, None, r).unwrap();
        assert!(h.bits_eq(&src.crop(&r).unwrap().with_unit(Unit::Metres)));
        assert!(removed.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn bands_and_rest_sum_to_the_input_within_1e_5_of_the_scale() {
        // The split itself: the bands computed through every low-pass, summed with the rest,
        // give the input back.
        let r = Region::on_grid(4.0, -20, 11, 96, 72);
        let s = settings(6.0, &[1.0; 6]);
        let src = Field::from_fn(FieldKind::Height, r.expand_px(300), |x, y, _| {
            1500.0 + 400.0 * libm::sinf(x as f32 * 0.05) * libm::cosf(y as f32 * 0.031)
        });
        let lows: Vec<Option<Field>> = (0..6)
            .map(|k| Some(blur::low_pass(&src, r, s.sigma_m(k)).unwrap()))
            .collect();
        let h = src.crop(&r).unwrap();
        // the sum of the bands and the rest
        let mut sum = lows[5].clone().unwrap();
        let mut finer = h.clone();
        for low in lows.iter().flatten() {
            for ((acc, a), b) in sum.data_mut().iter_mut().zip(finer.data()).zip(low.data()) {
                *acc += a - b;
            }
            finer = low.clone();
        }
        let range = 800.0;
        assert!(max_abs_diff(&sum, &h) <= 1e-5 * range);
        // and the node's own path with every weight 1 is bit-exact
        let (out, _) = equalize(&s, &src, None, r).unwrap();
        assert!(max_abs_diff(&out, &h) <= 1e-5 * range);
    }

    /// The spectral test: a sum of one wave per band, then a weight of 2 on one band. The
    /// power of that band's wave grows; the waves two or more bands away keep their power
    /// within 20 % (the Gaussian bands of a Laplacian pyramid overlap only with their
    /// neighbours).
    #[test]
    fn a_weight_on_one_band_changes_the_power_in_that_band_only() {
        const BANDS: usize = 5;
        let r = Region::on_grid(1.0, 0, 0, 512, 512);
        let src = band_waves(r.expand_px(100), BANDS);
        let input = src.crop(&r).unwrap();
        for k in 0..BANDS {
            let mut weights = vec![1.0; BANDS];
            weights[k] = 2.0;
            let (out, _) = equalize(&settings(2.0, &weights), &src, None, r).unwrap();
            let power_ratio: Vec<f64> = (0..BANDS)
                .map(|j| {
                    let gain = wave_amplitude(&out, j) / wave_amplitude(&input, j);
                    gain * gain
                })
                .collect();
            assert!(power_ratio[k] > 1.9, "band {k}: {power_ratio:?}");
            for (j, q) in power_ratio.iter().enumerate() {
                if j.abs_diff(k) >= 2 {
                    assert!(
                        (q - 1.0).abs() < 0.2,
                        "band {k} changed band {j}: {power_ratio:?}"
                    );
                }
                assert!(*q <= power_ratio[k], "band {k}: {power_ratio:?}");
            }
        }
    }

    #[test]
    fn the_mask_fades_the_change_and_removed_is_input_minus_result() {
        let r = Region::on_grid(2.0, 0, 0, 40, 30);
        let s = settings(4.0, &[0.0, 2.0]);
        let src = white_noise(r.expand_px(40));
        let mask = Field::from_fn(FieldKind::Mask, r, |x, _, _| {
            if x < 10 {
                0.0
            } else if x < 20 {
                f32::NAN
            } else {
                0.5
            }
        });
        let (full, _) = equalize(&s, &src, None, r).unwrap();
        let (h, removed) = equalize(&s, &src, Some(&mask), r).unwrap();
        let input = src.crop(&r).unwrap();
        for y in 0..r.h {
            for x in 0..r.w {
                let (i, o, f) = (
                    input.get(x, y, 0).unwrap(),
                    h.get(x, y, 0).unwrap(),
                    full.get(x, y, 0).unwrap(),
                );
                assert!((removed.get(x, y, 0).unwrap() - (i - o)).abs() < 1e-6);
                if x < 20 {
                    assert_eq!(o, i);
                } else {
                    assert!((o - (i + 0.5 * (f - i))).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn bad_params_are_errors_not_panics() {
        let p = params(10.0, &[1.0]).with("base_scale", ParamValue::Float(f64::NAN));
        assert!(Settings::from_params(&p).is_err());
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let s = settings(1.0, &[2.0]);
        let h = Field::new(FieldKind::Height, r);
        assert!(combine(&s, &h, &[None], None).is_err());
    }

    // ----- through the evaluator -----

    fn registry() -> Arc<Registry> {
        let mut r = Registry::new();
        crate::register(&mut r);
        Arc::new(r)
    }

    /// A graph: fBm Noise into Frequency Bands with `p`.
    fn graph(p: &Params) -> (GraphDoc, NodeId) {
        let mut g = GraphDoc::new();
        let mut noise = NodeDoc::new("basic.noise");
        noise.params.set("seed", ParamValue::Seed(31));
        noise.params.set("period", ParamValue::Float(3000.0));
        noise.params.set("amplitude", ParamValue::Float(1200.0));
        let noise = g.add_node(noise);
        let mut bands = NodeDoc::new("basic.frequency_bands");
        bands.params = p.clone();
        let bands = g.add_node(bands);
        g.connect(Edge {
            from: PortRef::new(noise, "height"),
            to: PortRef::new(bands, "height"),
            slot: 0,
        })
        .unwrap();
        (g, bands)
    }

    fn evaluate(
        e: &Engine,
        g: &GraphDoc,
        n: NodeId,
        port: &str,
        r: Region,
        w: &WorldInfo,
    ) -> Field {
        let opts = EvalOpts {
            world: w.clone(),
            bypass_cache: true,
            ..EvalOpts::build(1024)
        };
        let snap = GraphSnapshot::new(g.clone(), 0);
        let d = e
            .evaluate(&snap, &PortRef::new(n, port), r, &opts, &CancelToken::new())
            .unwrap();
        let Data::Field(f) = d else {
            panic!("not a field")
        };
        (*f).clone()
    }

    /// The three presets of the goldens (and the docs): base scale and band weights.
    fn presets() -> [(&'static str, f64, [f64; 6]); 3] {
        [
            ("big_shapes", 128.0, [1.0, 1.0, 1.0, 1.3, 1.8, 2.2]),
            ("soft_middle", 128.0, [1.0, 1.0, 0.3, 0.2, 0.4, 1.0]),
            ("sharp_detail", 128.0, [2.6, 2.0, 1.4, 1.0, 1.0, 1.0]),
        ]
    }

    /// Goldens of the three presets at 256 px on the default 16,384 m world (64 m pixels: bands
    /// 1-5 are exact, band 6 reads a coarse level). `TERRANE_BLESS=1` rewrites them.
    #[test]
    fn goldens_of_three_presets() {
        let e = Engine::new(registry(), Budget::new(1 << 30));
        let w = WorldInfo::default();
        let r = w.grid_region(256);
        let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
        for (name, base, weights) in presets() {
            let (g, n) = graph(&params(base, &weights));
            let h = evaluate(&e, &g, n, "height", r, &w);
            let removed = evaluate(&e, &g, n, "removed", r, &w);
            assert!(h.all_finite() && removed.all_finite(), "{name}");
            let dir = format!("frequency_bands_{name}");
            let tol = 2.0 / 65535.0;
            golden
                .check_field(&format!("{dir}/height"), &h, tol)
                .unwrap_or_else(|err| panic!("{err}"));
            golden
                .check_field(&format!("{dir}/removed"), &removed, tol)
                .unwrap_or_else(|err| panic!("{err}"));
            let png = encode_png(r.w, r.h, 1, &hillshade(&h, ShadeOpts::default())).unwrap();
            golden
                .check_bytes(&format!("{dir}/height.hillshade.png"), &png)
                .unwrap_or_else(|err| panic!("{err}"));
        }
    }

    /// Definition of done: tiled equals whole within the Pull bound (1e-5 of the range) at
    /// 4,096 px in 2,048 px tiles, with exact and coarse bands.
    #[test]
    fn tiles_of_2048_equal_the_whole_at_4096() {
        let e = Engine::new(registry(), Budget::new(4 << 30));
        let w = WorldInfo::default();
        let whole_region = w.grid_region(4096);
        // 4 m pixels: sigmas 16..512 m are 4..128 px, the last two from coarse levels
        let p = params(16.0, &[1.5, 0.5, 1.5, 0.5, 1.5, 0.5]);
        let (g, n) = graph(&p);
        let whole = evaluate(&e, &g, n, "height", whole_region, &w);
        let (lo, hi) = whole.min_max(0).unwrap();
        let bound = 1e-5 * (hi - lo);
        let tile = 2048;
        let [ox, oy] = whole_region.world_px();
        let mut worst = 0.0f32;
        for ty in 0..2 {
            for tx in 0..2 {
                let t = Region::on_grid(
                    whole_region.px,
                    ox + i64::from(tx * tile),
                    oy + i64::from(ty * tile),
                    tile,
                    tile,
                );
                let part = evaluate(&e, &g, n, "height", t, &w);
                worst = worst.max(max_abs_diff(&part, &whole.crop(&t).unwrap()));
            }
        }
        println!("4096 px in 2048 px tiles: largest difference {worst} m, bound {bound} m");
        assert!(worst <= bound, "tile difference {worst} m, bound {bound} m");
    }

    /// Rule 4 with the presets (the default weights are all 1, so the harness' own coherence
    /// run at the defaults sees the identity): 256 px against 512 px box-filtered, RMS within
    /// 2 % of the range, for `height` and `removed`.
    #[test]
    fn presets_are_coherent_across_resolutions() {
        let e = Engine::new(registry(), Budget::new(1 << 30));
        let w = WorldInfo::default();
        for (name, base, weights) in presets() {
            let (g, n) = graph(&params(base, &weights));
            for port in ["height", "removed"] {
                let lo = evaluate(&e, &g, n, port, w.grid_region(256), &w);
                let hi = evaluate(&e, &g, n, port, w.grid_region(512), &w);
                let down = terrane_testkit::metrics::box_down(&hi, 2).unwrap();
                let diff = terrane_testkit::metrics::field_diff(&lo, &down).unwrap();
                assert!(diff.rel_rms() < 0.02, "{name} `{port}`: {}", diff.rel_rms());
            }
        }
    }

    /// The CLI fixture `tests/fixtures/m25/HR2.terrane` (the three presets at Finest Scale
    /// 32 m on fBm noise) loads and passes the graph check.
    #[test]
    fn cli_fixture_project_loads_and_checks() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/m25/HR2.terrane");
        let doc = terrane_core::project::format::Project::load(&path)
            .unwrap()
            .project;
        let reg = registry();
        assert!(doc.placeholders(&reg).is_empty());
        assert!(doc.graph.check(&reg).is_empty());
        let bands = doc
            .graph
            .nodes
            .values()
            .filter(|n| n.type_id == "basic.frequency_bands")
            .count();
        assert_eq!(bands, 3);
    }

    /// Rules 1-11 on this node alone, in the tier of `TERRANE_TIER` (the pack test runs
    /// every node; this one prints the node's report).
    #[test]
    fn conformance_of_this_node() {
        let report =
            terrane_testkit::conformance::check_node(Arc::new(FrequencyBands), Tier::from_env());
        println!("{}", report.summary());
        assert!(report.is_ok(), "{}", report.summary());
    }

    /// Speed (release: `cargo test --release -p terrane-pack-basic --lib frequency_bands_speed
    /// -- --ignored --nocapture`): best of 3 single-thread runs on 1024 x 1024 pixels of 16 m.
    #[test]
    #[ignore]
    fn frequency_bands_speed() {
        let r = Region::on_grid(16.0, 33, 21, 1024, 1024);
        let pool = terrane_core::eval::threads::EvalPool::new("speed", 1, 0).unwrap();
        for (label, base, weights) in [
            ("6 bands from 50 m changed (2 coarse)", 50.0, vec![1.5; 6]),
            ("8 bands from 50 m changed (4 coarse)", 50.0, vec![1.5; 8]),
            ("band 1 only, 50 m", 50.0, vec![2.0]),
            ("6 bands from 16 m changed (all exact)", 16.0, vec![1.5; 6]),
        ] {
            let s = settings(base, &weights);
            let plan = s.plan(r);
            let fine = white_noise(plan.fine);
            // coarse levels as the evaluator hands them over (made outside the timing)
            let coarse: Vec<Option<Field>> = plan
                .low_passes
                .iter()
                .map(|(_, lp)| match lp {
                    LowPassPlan::Exact { .. } => None,
                    LowPassPlan::Lod { region, .. } => Some(white_noise(*region)),
                })
                .collect();
            let run = || {
                let mut lows: Vec<Option<Field>> = vec![None; s.weights.len()];
                for ((k, lp), c) in plan.low_passes.iter().zip(&coarse) {
                    lows[*k] = Some(match (lp, c) {
                        (_, Some(c)) => blur::low_pass_lod(c, r, s.sigma_m(*k)).unwrap(),
                        _ => blur::gaussian(&fine, r, s.sigma_m(*k)).unwrap(),
                    });
                }
                combine(&s, &fine.crop(&r).unwrap(), &lows, None).unwrap()
            };
            let mut best = f64::MAX;
            for _ in 0..3 {
                let t = std::time::Instant::now();
                let _ = pool.install(run);
                best = best.min(t.elapsed().as_secs_f64());
            }
            println!("{label}: {:.1} ns/px", best * 1e9 / r.pixel_count() as f64);
        }
    }
}
