//! Small helpers shared by the erosion nodes: parameter builders, input access, sampling of a
//! simulation state on the world lattice, masks and the local pyramid of the tile phase.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::MaskSet;
use terrane_core::ops::fmath;
use terrane_core::ops::par;
use terrane_core::ops::pyramid::downsample;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;
use terrane_core::spec::framework::SIM_RES;

/// Relative tolerance for "the same pixel size".
pub const PX_EPS: f64 = 1e-9;

/// A float spec in metres with a hard range `min..max` and a soft (slider and random) range.
pub const fn metres(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit: Unit::Metres,
            log: false,
        },
    )
}

/// A plain float spec with a soft range.
pub const fn number(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit: Unit::None,
            log: false,
        },
    )
}

/// An int spec.
pub const fn int(
    id: &'static str,
    label: &'static str,
    min: i64,
    max: i64,
    default: i64,
) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Int { min, max, default })
}

/// An angle spec in degrees.
pub const fn angle(id: &'static str, label: &'static str, default: f64) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Angle { default })
}

/// A bool spec.
pub const fn flag(id: &'static str, label: &'static str, default: bool) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Bool { default })
}

/// The `sim_res` parameter every Global node of the pack declares (0 = the build setting).
pub const fn sim_res_param() -> ParamSpec {
    int(SIM_RES, "Simulation resolution", 0, 8192, 0)
        .group("Simulation")
        .help("Pixels across the world for the large-scale solve. 0 uses the build setting.")
}

/// The field of a required input, or `MissingInput`.
pub fn input<'a>(ctx: &'a EvalCtx, id: &str) -> Result<&'a Field, NodeError> {
    ctx.field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))
}

/// True when `a` and `b` are the same pixel size.
#[inline]
pub fn same_px(a: f64, b: f64) -> bool {
    (a - b).abs() <= PX_EPS * a.abs().max(b.abs())
}

/// `tan` of an angle in degrees, clamped to 0..89 degrees.
pub fn tan_deg(deg: f64) -> f64 {
    fmath::tan64(fmath::to_radians64(deg.clamp(0.0, 89.0)))
}

/// Unit vector (east, north) of a compass direction in degrees clockwise from north.
pub fn compass(deg: f64) -> [f64; 2] {
    let (s, c) = fmath::sin_cos64(fmath::to_radians64(deg));
    [s, c]
}

/// A field on `r`: channel 0 of `f` brought onto `r` (an edge-clamped exact copy on the same
/// grid; area average when coarser; Catmull-Rom when finer). Every pixel depends only on its
/// world position, so the result is the same in every tile.
pub fn onto(f: &Field, r: Region) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::CatmullRom
    };
    resample(f, r, filter)
}

/// Cubic B-spline weights of the four taps around fraction `t`.
#[inline]
fn bspline(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    let u = 1.0 - t;
    [
        u * u * u / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ]
}

/// The cancel flag of a request, readable inside parallel bands.
#[derive(Clone, Debug, Default)]
pub struct Cancel(pub Option<Arc<AtomicBool>>);

impl Cancel {
    /// The flag of `ctx`'s request.
    pub fn of(ctx: &EvalCtx) -> Cancel {
        Cancel(ctx.cancel_handle())
    }

    /// True once the request is cancelled.
    #[inline]
    pub fn is_set(&self) -> bool {
        self.0.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// `Err(Cancelled)` once the request is cancelled.
    pub fn check(&self) -> Result<(), NodeError> {
        if self.is_set() {
            Err(NodeError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Like [`onto`] but a cubic B-spline when finer: smooth (no facets of a bilinear, no
/// crosses or overshoot of Catmull-Rom around one-pixel features) at a large refinement.
/// World-anchored per pixel (the same value in every tile); edges extend the source.
///
/// Bands of rows run in parallel (the same bits for every thread count); every band checks
/// `cancel` first, so a cancelled request stops within one band (`NodeError::Cancelled`).
pub fn onto_smooth(f: &Field, r: Region, cancel: &Cancel) -> Result<Field, NodeError> {
    if cancel.is_set() {
        return Err(NodeError::Cancelled);
    }
    if same_px(f.region.px, r.px) || r.px > f.region.px {
        return Ok(onto(f, r));
    }
    let mut out = Field::with_channels(f.kind, r, f.channels);
    let (fo, ro) = (f.region.origin, r.origin);
    let s = r.px / f.region.px;
    let tap = |p: f64| {
        let i = p.floor();
        (i as i64, bspline(p - i))
    };
    let xs: Vec<(i64, [f64; 4])> = (0..r.w)
        .map(|x| tap((ro.x - fo.x) / f.region.px + (x as f64 + 0.5) * s - 0.5))
        .collect();
    let ch = f.channels as usize;
    let w = r.w as usize;
    let stopped = AtomicBool::new(false);
    par::for_rows_mut(&mut out, |rows, band| {
        if cancel.is_set() {
            stopped.store(true, Ordering::Relaxed);
            return;
        }
        for (k, y) in rows.enumerate() {
            let (j0, wy) = tap((ro.y - fo.y) / f.region.px + (y as f64 + 0.5) * s - 0.5);
            for (x, (i0, wx)) in xs.iter().enumerate() {
                for c in 0..ch {
                    let mut v = 0.0f64;
                    for (b, wyb) in wy.iter().enumerate() {
                        for (a, wxa) in wx.iter().enumerate() {
                            let g =
                                f.get_clamped(i0 - 1 + a as i64, j0 - 1 + b as i64, c as u8) as f64;
                            v += wyb * wxa * g;
                        }
                    }
                    band[(k * w + x) * ch + c] = v as f32;
                }
            }
        }
    });
    if stopped.load(Ordering::Relaxed) || cancel.is_set() {
        return Err(NodeError::Cancelled);
    }
    Ok(out)
}

/// Like [`onto`] but bilinear when finer (no overshoot: masks, directions, depths).
pub fn onto_linear(f: &Field, r: Region) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::Bilinear
    };
    resample(f, r, filter)
}

/// An optional mask input on `r` (0..1), or `default` everywhere when it is not connected.
pub fn mask_on(f: Option<&Field>, r: Region, default: f32) -> Vec<f32> {
    match f {
        Some(f) => onto_linear(f, r)
            .data()
            .iter()
            .map(|v| {
                if v.is_finite() {
                    v.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect(),
        None => vec![default; r.pixel_count() as usize],
    }
}

/// An optional depth input on `r` (metres, at least 0), or zero when not connected.
pub fn depth_on(f: Option<&Field>, r: Region) -> Vec<f32> {
    match f {
        Some(f) => onto_linear(f, r)
            .data()
            .iter()
            .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
            .collect(),
        None => vec![0.0; r.pixel_count() as usize],
    }
}

/// Channel 0 of `f` with non-finite values replaced by 0.
pub fn finite_copy(f: &Field) -> Vec<f32> {
    f.data()
        .iter()
        .step_by(f.channels.max(1) as usize)
        .map(|v| if v.is_finite() { *v } else { 0.0 })
        .collect()
}

/// A field of `kind` on `r` from values (one channel).
pub fn field_of(kind: FieldKind, r: Region, v: Vec<f32>) -> Result<Field, NodeError> {
    Field::from_vec(kind, r, 1, &v)
}

/// Crop `v` (one value per pixel of `from`) to `to`.
pub fn crop_vec(v: &[f32], from: Region, to: Region) -> Result<Vec<f32>, NodeError> {
    let [ox, oy] = from
        .offset_of(&to)
        .ok_or_else(|| NodeError::Contract(format!("crop: {to:?} is not inside {from:?}")))?;
    let (fw, tw) = (from.w as usize, to.w as usize);
    let mut out = Vec::with_capacity(to.pixel_count() as usize);
    for y in 0..to.h as usize {
        let s = (oy as usize + y) * fw + ox as usize;
        out.extend_from_slice(&v[s..s + tw]);
    }
    Ok(out)
}

/// Box-downsample one channel of values on `r` by `factor` (`r` aligned to `factor`).
pub fn box_down(v: &[f32], r: Region, factor: u32) -> Result<(Vec<f32>, Region), NodeError> {
    if factor <= 1 {
        return Ok((v.to_vec(), r));
    }
    let f = Field::from_vec(FieldKind::Scalar, r, 1, v)?;
    let d = downsample(&f, factor)?;
    let reg = d.region;
    Ok((d.data().to_vec(), reg))
}

/// Bilinear (finer) copy of values on `from` onto `to`.
pub fn up_linear(v: &[f32], from: Region, to: Region) -> Result<Vec<f32>, NodeError> {
    let f = Field::from_vec(FieldKind::Scalar, from, 1, v)?;
    Ok(onto_linear(&f, to).data().to_vec())
}

/// `1 - exp(-v / scale)` for `v >= 0`: a 0..1 mask that never saturates hard.
#[inline]
pub fn soft_mask(v: f32, scale: f32) -> f32 {
    if v.is_nan() || scale.is_nan() || v <= 0.0 || scale <= 0.0 {
        return 0.0;
    }
    1.0 - fmath::exp(-v / scale)
}

/// Channel mask from the natural log of the drainage area (m^2): 0 below `ln_ac`, 1 above
/// `ln_ac + ln 16`, smooth in between.
#[inline]
pub fn channel(ln_a: f32, ln_ac: f32) -> f32 {
    fmath::smoothstep(ln_ac, ln_ac + 2.772_588_7, ln_a)
}

/// Flow mask of the drainage area: 0 at 1 ha, 1 at `a_full` m^2, logarithmic in between.
#[inline]
pub fn flow_mask(ln_a: f32, ln_full: f32) -> f32 {
    const LN_HA: f32 = 9.210_340_4; // ln 1e4
    if ln_full.is_nan() || ln_full <= LN_HA {
        return 0.0;
    }
    fmath::saturate((ln_a - LN_HA) / (ln_full - LN_HA))
}

/// The pass-through masks of an optional `masks` input, cropped to `r`, plus `extra`.
pub fn mask_set(
    input: Option<&MaskSet>,
    r: Region,
    extra: Vec<(&'static str, Field)>,
) -> Result<MaskSet, NodeError> {
    let mut out = MaskSet::default();
    if let Some(m) = input {
        for (k, f) in &m.maps {
            let c = if f.region == r {
                f.clone()
            } else {
                Arc::new(onto_linear(f, r))
            };
            out.maps.insert(k.clone(), c);
        }
    }
    for (k, f) in extra {
        out.insert(k, Arc::new(f))?;
    }
    Ok(out)
}

/// The pixel distance of D8 neighbour `k` in pixels (1 or sqrt 2).
pub const D8_LEN: [f64; 8] = [
    1.0,
    1.0,
    1.0,
    1.0,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
];

/// D8 offsets (E, N, W, S, NE, NW, SW, SE), the order of `ops::flow`.
pub const D8: [(i32, i32); 8] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
];

/// The levels of the local pyramid of a tile phase: pixel sizes `px * f` for `f` in
/// `factors` (coarse first) that are finer than the simulation pixel size `px_s`.
pub fn local_levels(px: f64, px_s: f64, factors: &[u32]) -> Vec<u32> {
    factors
        .iter()
        .copied()
        .filter(|f| *f == 1 || px * (*f as f64) < px_s * (1.0 - 1e-6))
        .collect()
}

// ---- HR9: bedrock floor -------------------------------------------------------------------

/// The automatic bedrock of Hydraulic Erosion (HR9, own design): the height minus a soil depth
/// that grows with the elevation above the sea and falls to zero on slopes steeper than the
/// cliff angle, so cliffs are bare rock and stay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoBedrock {
    /// Soil depth at sea level (m).
    pub depth: f64,
    /// Extra soil depth per metre above the sea (m per m).
    pub rise: f64,
    /// Cliff angle (radians): no soil at or above it.
    pub cliff: f64,
    /// Width of the fade below the cliff angle (radians).
    pub fade: f64,
    /// Sea level (m).
    pub sea_level: f64,
}

impl AutoBedrock {
    /// The soil depth (m) at height `z` on a slope of gradient `s` (rise over run).
    pub fn soil(&self, z: f64, s: f64) -> f64 {
        let theta = fmath::atan2_64(s.abs(), 1.0);
        let lo = (self.cliff - self.fade).max(0.0);
        let t = if theta >= self.cliff {
            1.0
        } else if theta <= lo {
            0.0
        } else {
            let u = (theta - lo) / (self.cliff - lo).max(1e-9);
            u * u * (3.0 - 2.0 * u)
        };
        let base = self.depth + self.rise * (z - self.sea_level).max(0.0);
        if base.is_finite() {
            base.max(0.0) * (1.0 - t)
        } else {
            0.0
        }
    }

    /// The bedrock of heights `h` (`w` x `hh` cells of `px` metres): `h - soil`. The slope
    /// takes per axis the steeper of the two one-sided differences (so the rim and the foot of
    /// a cliff are bare rock too); every cell depends only on its 3 x 3 neighbourhood, so a tile with a one-pixel halo gives the same bits as the whole.
    /// Non-finite heights give no floor (`-inf`).
    pub fn bedrock(&self, h: &[f32], w: usize, hh: usize, px: f64) -> Vec<f32> {
        let at = |x: usize, y: usize| h[y * w + x] as f64;
        let mut out = Vec::with_capacity(h.len());
        for y in 0..hh {
            let (y0, y1) = (y.saturating_sub(1), (y + 1).min(hh.saturating_sub(1)));
            for x in 0..w {
                let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w.saturating_sub(1)));
                let z = at(x, y);
                if !z.is_finite() {
                    out.push(f32::NEG_INFINITY);
                    continue;
                }
                // the steeper of the two one-sided differences per axis: the rim and the foot
                // of a cliff count as cliff too
                let d = |a: f64, b: f64| if (a - b).is_nan() { 0.0 } else { (a - b).abs() };
                let dx = d(at(x1, y), z).max(d(z, at(x0, y))) / px;
                let dy = d(at(x, y1), z).max(d(z, at(x, y0))) / px;
                let s = fmath::hypot64(dx, dy);
                let s = if s.is_finite() { s } else { f64::INFINITY };
                out.push((z - self.soil(z, s)) as f32);
            }
        }
        out
    }
}

/// Bedrock values of `f` on `r` (as [`onto`]); non-finite values give no floor (`-inf`).
pub fn bedrock_on(f: &Field, r: Region) -> Vec<f32> {
    onto(f, r)
        .data()
        .iter()
        .step_by(f.channels.max(1) as usize)
        .map(|v| if v.is_finite() { *v } else { f32::NEG_INFINITY })
        .collect()
}

/// The floor `min(bedrock, height)` of every cell: the bedrock never lifts the ground.
pub fn floor_of(bedrock: &[f32], height: &[f32]) -> Vec<f32> {
    bedrock
        .iter()
        .zip(height)
        .map(|(b, z)| {
            if b.is_nan() {
                f32::NEG_INFINITY
            } else {
                b.min(*z)
            }
        })
        .collect()
}

/// `h = max(h, floor)` in place.
pub fn clamp_to_floor(h: &mut [f32], floor: &[f32]) {
    for (v, f) in h.iter_mut().zip(floor) {
        if *v < *f {
            *v = *f;
        }
    }
}

/// Share of `K dt` that a cell of hardness 1 (the Hardness mask) resists: hard rock erodes at a
/// fifth of the rate. The solve ([`crate::stream`]) and the tile phase of the hydraulic nodes
/// must use the same value, so their streams agree.
pub const HARDNESS_RESISTANCE: f64 = 0.8;

/// Rate of the talus relaxation inside the hydraulic nodes (the share of the excess over the
/// talus slope that moves per step, see [`crate::talus::relax`]).
pub const RELAX_RATE: f64 = 0.2;

/// Name of the relaxation loop of the tile phase for the offload (GP7,
/// `terrane_core::node::offload`). Its job: state `h`; inputs the area weights and, with a
/// floor, the floor; constants [`relax_consts`]; one step of [`relax_with_floor`] per job step.
pub const RELAX_LOOP: &str = "erosion.relax";

/// Constants of the relaxation loop on grid `g`: 1 with a floor (0 without), then the talus
/// drops `t[k]` (m) and the weights `wr[k]` of the 8 neighbours in [`D8`] order
/// ([`crate::talus::relax_weights`]), 17 values. The CPU loop computes in f64.
pub fn relax_consts(g: crate::talus::Grid, talus: f64, rate: f64, floor: bool) -> Vec<f32> {
    let (t, wr) = crate::talus::relax_weights(g, talus, rate);
    let mut c = vec![if floor { 1.0 } else { 0.0 }];
    c.extend(t.iter().chain(&wr).map(|v| *v as f32));
    c
}

/// [`crate::talus::relax`] without a floor, [`relax_floored`] with one.
#[allow(clippy::too_many_arguments)]
pub fn relax_with_floor(
    g: crate::talus::Grid,
    h: &[f32],
    talus: f64,
    rate: f64,
    area: Option<&[f32]>,
    iterations: u32,
    floor: Option<&[f32]>,
    flow: Option<&mut [f32]>,
    cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Vec<f32>, NodeError> {
    match floor {
        None => crate::talus::relax(g, h, talus, rate, area, iterations, flow, cancel),
        Some(fl) => relax_floored(g, h, talus, rate, area, iterations, fl, flow, cancel),
    }
}

/// [`crate::talus::relax`] above a floor: one step at a time, cells at their floor (bare rock)
/// send nothing (they still receive), and after every step `h = max(h, floor)`. The clamp
/// only acts where a cell sent more than its loose layer; it adds that little material back.
#[allow(clippy::too_many_arguments)]
pub fn relax_floored(
    g: crate::talus::Grid,
    h: &[f32],
    talus: f64,
    rate: f64,
    area: Option<&[f32]>,
    iterations: u32,
    floor: &[f32],
    mut flow: Option<&mut [f32]>,
    mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Vec<f32>, NodeError> {
    if floor.len() != h.len() || area.is_some_and(|a| a.len() != h.len()) {
        return Err(NodeError::Contract("relax_floored: sizes differ".into()));
    }
    let mut cur = h.to_vec();
    for it in 0..iterations {
        let wgt: Vec<f32> = (0..cur.len())
            .map(|i| {
                if cur[i] > floor[i] {
                    area.map_or(1.0, |a| a[i])
                } else {
                    0.0
                }
            })
            .collect();
        cur = crate::talus::relax(
            g,
            &cur,
            talus,
            rate,
            Some(&wgt),
            1,
            flow.as_deref_mut(),
            |_| cancel(it),
        )?;
        clamp_to_floor(&mut cur, floor);
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The B-spline copy of the reference: one pixel at a time, in row order.
    fn smooth_reference(f: &Field, r: Region) -> Vec<f32> {
        let (fo, ro) = (f.region.origin, r.origin);
        let s = r.px / f.region.px;
        let tap = |p: f64| {
            let i = p.floor();
            (i as i64, bspline(p - i))
        };
        let ch = f.channels as usize;
        let mut out = vec![0.0f32; r.pixel_count() as usize * ch];
        for y in 0..r.h {
            let (j0, wy) = tap((ro.y - fo.y) / f.region.px + (y as f64 + 0.5) * s - 0.5);
            for x in 0..r.w {
                let (i0, wx) = tap((ro.x - fo.x) / f.region.px + (x as f64 + 0.5) * s - 0.5);
                for c in 0..ch {
                    let mut v = 0.0f64;
                    for (b, wyb) in wy.iter().enumerate() {
                        for (a, wxa) in wx.iter().enumerate() {
                            let g = f.get_clamped(i0 - 1 + a as i64, j0 - 1 + b as i64, c as u8);
                            v += wyb * wxa * g as f64;
                        }
                    }
                    out[(y as usize * r.w as usize + x as usize) * ch + c] = v as f32;
                }
            }
        }
        out
    }

    /// The banded B-spline copy gives the reference bits for 1 and 4 threads (one and two
    /// channels), and stops with `Cancelled` once the request's flag is set.
    #[test]
    fn onto_smooth_is_banded_exact_and_cancellable() {
        use terrane_core::eval::threads::EvalPool;
        let src = Region::on_grid(32.0, -3, 5, 23, 19);
        let dst = Region::on_grid(4.0, -20, 44, 150, 101);
        for ch in [1u8, 2] {
            let f = Field::from_fn(FieldKind::Scalar, src, |x, y, c| {
                fmath::sin(x as f32 * 0.7 + c as f32) * 10.0 + fmath::cos(y as f32 * 0.4) * 3.0
            });
            let f = if ch == 1 {
                f
            } else {
                let mut g = Field::with_channels(FieldKind::Vector2, src, 2);
                for (i, v) in f.data().iter().enumerate() {
                    g.data_mut()[2 * i] = *v;
                    g.data_mut()[2 * i + 1] = -0.5 * *v + 1.0;
                }
                g
            };
            let want: Vec<u32> = smooth_reference(&f, dst)
                .iter()
                .map(|v| v.to_bits())
                .collect();
            for t in [1, 4] {
                let pool = EvalPool::new("smooth-test", t, 0).unwrap();
                let got = pool
                    .install(|| onto_smooth(&f, dst, &Cancel::default()))
                    .unwrap();
                let bits: Vec<u32> = got.data().iter().map(|v| v.to_bits()).collect();
                assert_eq!(bits, want, "{ch} channels, {t} threads");
            }
        }
        let f = Field::from_fn(FieldKind::Scalar, src, |x, _, _| x as f32);
        let flag = Arc::new(AtomicBool::new(true));
        assert!(matches!(
            onto_smooth(&f, dst, &Cancel(Some(flag))),
            Err(NodeError::Cancelled)
        ));
    }

    #[test]
    fn param_builders_and_angles() {
        let m = metres("a", "A", (0.0, 10.0), (1.0, 5.0), 2.0);
        assert!(matches!(
            m.kind,
            ParamKind::Float {
                unit: Unit::Metres,
                ..
            }
        ));
        assert!(matches!(
            number("n", "N", (0.0, 1.0), (0.0, 1.0), 0.5).kind,
            ParamKind::Float { .. }
        ));
        assert!(matches!(int("i", "I", 0, 4, 1).kind, ParamKind::Int { .. }));
        assert!(matches!(
            flag("b", "B", true).kind,
            ParamKind::Bool { default: true }
        ));
        assert!(matches!(
            angle("t", "T", 30.0).kind,
            ParamKind::Angle { .. }
        ));
        assert_eq!(sim_res_param().id, SIM_RES);
        assert!((tan_deg(45.0) - 1.0).abs() < 1e-12);
        assert!(tan_deg(120.0).is_finite());
        let c = compass(90.0);
        assert!((c[0] - 1.0).abs() < 1e-12 && c[1].abs() < 1e-12);
        assert!(same_px(2.0, 2.0) && !same_px(2.0, 2.001));
    }

    #[test]
    fn masks_and_channels() {
        assert_eq!(soft_mask(0.0, 1.0), 0.0);
        assert_eq!(soft_mask(f32::NAN, 1.0), 0.0);
        assert!((soft_mask(1e9, 1.0) - 1.0).abs() < 1e-6);
        assert_eq!(channel(0.0, 10.0), 0.0);
        assert_eq!(channel(20.0, 10.0), 1.0);
        assert_eq!(flow_mask(0.0, 20.0), 0.0);
        assert_eq!(flow_mask(30.0, 20.0), 1.0);
        assert_eq!(flow_mask(30.0, 1.0), 0.0);
    }

    #[test]
    fn sampling_is_world_anchored() {
        let s = Region::on_grid(4.0, -3, 2, 20, 18);
        let f = Field::from_fn(FieldKind::Height, s, |x, y, _| (x * 3 + y) as f32);
        let a = Region::on_grid(1.0, -10, 9, 40, 30);
        let b = Region::on_grid(1.0, 0, 15, 12, 10);
        let fa = onto(&f, a);
        let fb = onto(&f, b);
        assert!(fa.crop(&b).unwrap().bits_eq(&fb));
        // same grid: exact copy, clamped outside
        let c = onto(&f, Region::on_grid(4.0, -5, 2, 4, 1));
        assert_eq!(c.data(), &[0.0, 0.0, 0.0, 3.0]);
        assert_eq!(mask_on(None, b, 0.5).len(), 120);
        assert!(depth_on(Some(&f), b).iter().all(|v| *v >= 0.0));
        let v: Vec<f32> = (0..16).map(|i| i as f32).collect();
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let (d, dr) = box_down(&v, r, 2).unwrap();
        assert_eq!(dr, Region::on_grid(2.0, 0, 0, 2, 2));
        assert_eq!(d, vec![2.5, 4.5, 10.5, 12.5]);
        let cr = crop_vec(&v, r, Region::on_grid(1.0, 1, 1, 2, 2)).unwrap();
        assert_eq!(cr, vec![5.0, 6.0, 9.0, 10.0]);
        assert!(crop_vec(&v, r, Region::on_grid(1.0, 3, 3, 2, 2)).is_err());
        let up = up_linear(&d, dr, r).unwrap();
        assert_eq!(up.len(), 16);
        assert_eq!(
            finite_copy(&Field::filled(FieldKind::Height, r, f32::NAN)),
            vec![0.0; 16]
        );
    }

    #[test]
    fn local_level_factors() {
        assert_eq!(local_levels(1.0, 16.0, &[4, 2, 1]), vec![4, 2, 1]);
        assert_eq!(local_levels(4.0, 16.0, &[4, 2, 1]), vec![2, 1]);
        assert_eq!(local_levels(16.0, 16.0, &[4, 2, 1]), vec![1]);
    }

    #[test]
    fn mask_set_passes_through_and_adds() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let mut m = MaskSet::default();
        m.insert(
            "snow",
            Arc::new(Field::filled(FieldKind::Mask, r.expand_px(2), 1.0)),
        )
        .unwrap();
        let out = mask_set(Some(&m), r, vec![("wear", Field::new(FieldKind::Mask, r))]).unwrap();
        assert_eq!(out.get("snow").unwrap().region, r);
        assert!(out.get("wear").is_some());
        assert!(mask_set(None, r, vec![("bad key", Field::new(FieldKind::Mask, r))]).is_err());
    }

    fn auto() -> AutoBedrock {
        AutoBedrock {
            depth: 10.0,
            rise: 0.01,
            cliff: fmath::to_radians64(45.0),
            fade: fmath::to_radians64(10.0),
            sea_level: 0.0,
        }
    }

    /// HR9: the soil is `depth` at sea level on flat ground, grows with the elevation, thins
    /// over the fade and is zero at and above the cliff angle.
    #[test]
    fn auto_soil_rises_with_elevation_and_is_zero_on_cliffs() {
        let a = auto();
        assert!((a.soil(0.0, 0.0) - 10.0).abs() < 1e-12);
        assert!((a.soil(1000.0, 0.0) - 20.0).abs() < 1e-9);
        assert!(
            (a.soil(-50.0, 0.0) - 10.0).abs() < 1e-12,
            "no less soil below the sea"
        );
        let t = |deg: f64| fmath::tan64(fmath::to_radians64(deg));
        assert!((a.soil(0.0, t(34.0)) - 10.0).abs() < 1e-9);
        let mid = a.soil(0.0, t(40.0));
        assert!(mid > 0.0 && mid < 10.0, "{mid}");
        assert_eq!(a.soil(0.0, t(45.5)), 0.0);
        assert_eq!(a.soil(0.0, f64::INFINITY), 0.0);
        assert_eq!(a.soil(f64::INFINITY, 0.0), 0.0);
    }

    /// HR9: the automatic bedrock of a tile with a one-pixel ring equals the whole grid's.
    #[test]
    fn auto_bedrock_of_a_tile_with_a_ring_equals_the_whole() {
        let (w, h) = (40usize, 30usize);
        let z: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                300.0 + 40.0 * fmath::sin(x * 0.4) + 25.0 * y + if x > 20.0 { 60.0 } else { 0.0 }
            })
            .collect();
        let whole = auto().bedrock(&z, w, h, 8.0);
        let (x0, y0, tw, th) = (9usize, 7usize, 17usize, 12usize);
        let sub: Vec<f32> = (0..(tw + 2) * (th + 2))
            .map(|i| z[(y0 - 1 + i / (tw + 2)) * w + x0 - 1 + i % (tw + 2)])
            .collect();
        let part = auto().bedrock(&sub, tw + 2, th + 2, 8.0);
        for y in 0..th {
            for x in 0..tw {
                let a = whole[(y0 + y) * w + x0 + x];
                let b = part[(y + 1) * (tw + 2) + x + 1];
                assert_eq!(a.to_bits(), b.to_bits(), "({x}, {y})");
            }
        }
        assert!(whole.iter().zip(&z).all(|(b, z)| b <= z));
        let nan = auto().bedrock(&[f32::NAN, 1.0, 2.0, 3.0], 2, 2, 1.0);
        assert_eq!(nan[0], f32::NEG_INFINITY);
        assert!(nan[1..].iter().all(|v| v.is_finite()));
    }

    /// HR9: floors never lift the ground; the floored relaxation keeps every cell at or above
    /// its floor and bare rock (a cell at its floor) sends nothing.
    #[test]
    fn floored_relaxation_keeps_bare_rock() {
        assert_eq!(
            floor_of(&[5.0, f32::NAN, f32::NEG_INFINITY], &[3.0, 2.0, 1.0]),
            vec![3.0, f32::NEG_INFINITY, f32::NEG_INFINITY]
        );
        let g = crate::talus::Grid {
            w: 12,
            h: 12,
            px: 1.0,
        };
        // a 10 m wall at x = 6 with 2 m of loose ground on the high side
        let h: Vec<f32> = (0..144)
            .map(|i| if i % 12 >= 6 { 10.0 } else { 0.0 })
            .collect();
        let floor: Vec<f32> = h.iter().map(|v| (v - 2.0).max(0.0)).collect();
        let out = relax_floored(g, &h, 0.8, 0.2, None, 20, &floor, None, never).unwrap();
        assert!(out.iter().zip(&floor).all(|(a, f)| a >= f));
        // the wall stands: its foot rose by what slid off, its top is at most 2 m lower
        for y in 0..12 {
            assert!(out[y * 12 + 6] >= 8.0, "{}", out[y * 12 + 6]);
        }
        let plain = crate::talus::relax(g, &h, 0.8, 0.2, None, 20, None, never).unwrap();
        assert!(
            plain[6] < 8.0,
            "the plain relaxation cuts the wall: {}",
            plain[6]
        );
        assert!(relax_floored(g, &h, 0.8, 0.2, None, 1, &floor[1..], None, never).is_err());
    }

    /// The tile phase works in f32: the cast keeps the value it always had there.
    #[test]
    fn hardness_resistance_in_f32_is_the_f32_literal() {
        assert_eq!(HARDNESS_RESISTANCE as f32, 0.8f32);
    }

    /// With a floor the helper is [`relax_floored`]; without one it is the plain relaxation.
    #[test]
    fn relax_with_floor_dispatches_on_the_floor() {
        let g = crate::talus::Grid::of(Region::on_grid(1.0, 0, 0, 8, 8));
        let h: Vec<f32> = (0..64)
            .map(|i| if i % 8 >= 4 { 6.0 } else { 0.0 })
            .collect();
        let floor = vec![1.0f32; 64];
        let plain = crate::talus::relax(g, &h, 0.8, RELAX_RATE, None, 5, None, never).unwrap();
        let none = relax_with_floor(g, &h, 0.8, RELAX_RATE, None, 5, None, None, never).unwrap();
        assert_eq!(plain, none);
        let floored = relax_floored(g, &h, 0.8, RELAX_RATE, None, 5, &floor, None, never).unwrap();
        let some =
            relax_with_floor(g, &h, 0.8, RELAX_RATE, None, 5, Some(&floor), None, never).unwrap();
        assert_eq!(floored, some);
    }

    fn never(_: u32) -> Result<(), NodeError> {
        Ok(())
    }
}
