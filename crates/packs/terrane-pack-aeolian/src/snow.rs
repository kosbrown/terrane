//! Snow Cover (`aeolian.snow_cover`): where snow lies (plan 3.13).
//!
//! - `prepare` at S on the world plus the 5 % margin, in this order:
//!   1. Deposit ([`deposit`]): Snowfall times an altitude ramp around the snow line, a slope
//!      factor that falls to 0 at the slope limit, and a multi-scale concavity factor (after
//!      Fearing 2000: hollows collect snow, ridges and knobs lose it). The concavity of a scale
//!      `s` is `(blur_s(h) - h) / s`; three scales from Concavity scale down, averaged.
//!   2. Avalanches: snow on ground steeper than the slope limit runs down the steepest descent
//!      until the ground is clearly flatter ([`runout`]); then layered relaxation: snow
//!      whose surface is steeper than the slope limit slides down ([`crate::relax`],
//!      `Rule::Talus`); the bed does not move. The snow gained by both is
//!      `avalanche_deposit`.
//!   3. Degree-day melt with an aspect term: `melt = DDF * days * max(0, T)` with
//!      `T = temperature + LAPSE * (snow line - h)` and a factor `1 + aspect * facing`, where
//!      `facing` is the slope-weighted alignment of the downslope direction with the sun.
//!   4. Softness: diffusion of the snow depth (`Rule::Diffuse`), not across ground steeper
//!      than the slope limit. It keeps the snow volume.
//! - Tile phase on the world pixel grid: the snow depth at S, upsampled with a cubic B-spline
//!   (no negative snow), on the height input. On the final level finer than S the node runs
//!   `detail` relaxation steps at the slope limit and `detail` softness steps on the fine
//!   pixels, so fine steep spots shed their snow. Halo `2 * detail + 3` pixels.

use crate::common::{
    angle, crop_vec, field_of, finite_copy, input, int, mask_on, mask_set, metres, number,
    onto_linear, onto_smooth, same_px, sim_res_param, soft_mask, tan_deg,
};
use crate::relax::{self, Grid, Rule};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::{blur, fmath, gradient, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Degree-day factor: metres of snow melted per degree and day.
pub const DDF: f32 = 0.012;
/// Temperature lapse rate in degrees per metre.
pub const LAPSE: f32 = 0.0065;
/// Gain of the concavity term.
pub const CONCAVITY_GAIN: f32 = 6.0;
/// Hollows collect at most this many times the snowfall.
pub const MAX_CONCAVITY_FACTOR: f32 = 3.0;
/// Share of the excess moved per relaxation step.
pub const TALUS_RATE: f32 = 0.125;
/// Share of the depth difference moved per softness step.
pub const SOFT_RATE: f32 = 0.1;
/// Softness steps at most at S.
pub const MAX_SOFT_STEPS: u32 = 256;
/// Detail steps at most (keeps the halo small).
pub const MAX_DETAIL: u32 = 12;
/// Concavity scales (the scale halves from one to the next).
pub const SCALES: u32 = 3;

static PARAMS: &[ParamSpec] = &[
    metres("snowfall", "Snowfall", (0.0, 100.0), (0.5, 8.0), 3.0)
        .group("Deposit")
        .help("Snow depth that falls on flat ground well above the snow line.")
        .mutation(0.3),
    metres(
        "snow_line",
        "Snow line",
        (-10_000.0, 10_000.0),
        (0.0, 3000.0),
        1200.0,
    )
    .group("Deposit")
    .help("Height where half of the snowfall stays.")
    .mutation(0.2),
    metres(
        "transition",
        "Transition",
        (1.0, 5000.0),
        (50.0, 1000.0),
        400.0,
    )
    .group("Deposit")
    .help("Height band over which the snow fades out below the snow line."),
    angle("slope_limit", "Slope limit", 40.0)
        .group("Deposit")
        .help("Steepest slope snow keeps. Steeper snow slides down.")
        .mutation(0.1),
    number("concavity", "Concavity", (0.0, 2.0), (0.0, 1.5), 0.7)
        .group("Deposit")
        .help("How much more snow hollows collect, and how much less ridges keep."),
    metres(
        "concavity_scale",
        "Concavity scale",
        (1.0, 5000.0),
        (50.0, 800.0),
        240.0,
    )
    .group("Deposit")
    .help("Size of the largest hollows and ridges that count. Two smaller scales are added."),
    int("iterations", "Iterations", 0, 400, 60)
        .group("Slide")
        .help("Steps of sliding at the simulation resolution. More steps let snow slide further.")
        .mutation(0.3),
    ParamSpec::new(
        "temperature",
        "Temperature",
        ParamKind::Float {
            min: -50.0,
            max: 50.0,
            soft_min: -10.0,
            soft_max: 10.0,
            default: 0.0,
            step: 0.0,
            unit: Unit::None,
            log: false,
        },
    )
    .group("Melt")
    .help("Mean temperature in degrees C at the snow line on thaw days. It rises downhill."),
    int("melt_days", "Melt days", 0, 365, 20)
        .group("Melt")
        .help("Days of thaw. 0 turns melting off."),
    number("aspect", "Aspect", (0.0, 1.0), (0.0, 1.0), 0.6)
        .group("Melt")
        .help("How much faster snow melts on slopes that face the sun."),
    angle("sun_azimuth", "Sun azimuth", 180.0)
        .group("Melt")
        .help("Direction of the sun, in degrees clockwise from north. 180 is south."),
    metres("softness", "Softness", (0.0, 2000.0), (0.0, 120.0), 30.0)
        .group("Shape")
        .help("Rounds the snow cover over this distance. The amount of snow stays the same."),
    int("detail", "Detail steps", 0, MAX_DETAIL as i64, 4)
        .group("Shape")
        .help("Sliding steps on fine pixels above the simulation resolution. 0 adds no detail."),
    metres("mask_depth", "Mask depth", (0.01, 1000.0), (0.2, 5.0), 1.0)
        .group("Masks")
        .help("Snow depth that gives a full snow mask."),
    sim_res_param(),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Covers the terrain with snow. Snow falls above the snow line, collects in hollows, \
           slides off slopes that are too steep and melts on warm, sunny slopes.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("snowfall", "Snowfall", PortKind::Mask).optional(),
        InputSpec::new("area", "Area", PortKind::Mask).optional(),
        InputSpec::new("masks", "Masks", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("snow_depth", "Snow depth", PortKind::Height),
        OutputSpec::new("snow", "Snow", PortKind::Mask),
        OutputSpec::new("melt_water", "Melt water", PortKind::Height),
        OutputSpec::new("avalanche_deposit", "Avalanche deposit", PortKind::Mask),
        OutputSpec::new("masks", "Masks", PortKind::Masks),
    ],
    locality: Locality::Global {
        base_res: 512,
        default_res: 1024,
        max_res: 8192,
    },
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 400.0,
        mem_layers: 8,
    },
    impl_version: 1,
    ..NodeSpec::new("aeolian.snow_cover", "Snow Cover", "aeolian")
};

/// Settings read from the params.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub snowfall: f32,
    pub snow_line: f32,
    pub transition: f32,
    pub slope_tan: f32,
    pub concavity: f32,
    pub concavity_scale: f64,
    pub iterations: u32,
    pub temperature: f32,
    pub melt_days: f32,
    pub aspect: f32,
    /// Unit vector towards the sun (east, north).
    pub sun: [f32; 2],
    pub softness: f64,
    pub detail: u32,
    pub mask_depth: f32,
}

/// The settings of the node from its params.
pub fn settings(p: &Params) -> Result<Settings, NodeError> {
    let (s, c) = fmath::sin_cos64(fmath::to_radians64(p.angle_deg("sun_azimuth")?));
    Ok(Settings {
        snowfall: p.float32("snowfall")?.clamp(0.0, 100.0),
        snow_line: p.float32("snow_line")?,
        transition: p.float32("transition")?.max(1.0),
        slope_tan: tan_deg(p.angle_deg("slope_limit")?.clamp(1.0, 85.0)) as f32,
        concavity: p.float32("concavity")?.clamp(0.0, 2.0),
        concavity_scale: p.float("concavity_scale")?.clamp(1.0, 5000.0),
        iterations: p.int("iterations")?.clamp(0, 400) as u32,
        temperature: p.float32("temperature")?.clamp(-50.0, 50.0),
        melt_days: p.int("melt_days")?.clamp(0, 365) as f32,
        aspect: p.float32("aspect")?.clamp(0.0, 1.0),
        sun: [s as f32, c as f32],
        softness: p.float("softness")?.clamp(0.0, 2000.0),
        detail: detail_of(p),
        mask_depth: p.float32("mask_depth")?.max(1e-3),
    })
}

fn detail_of(p: &Params) -> u32 {
    p.int("detail")
        .map_or(MAX_DETAIL, |d| d.clamp(0, MAX_DETAIL as i64) as u32)
}

/// The `prepare` result on the prepare region at S.
#[derive(Clone)]
pub struct SnowState {
    /// Final snow depth (m).
    pub snow: Arc<Field>,
    /// Snow gained by sliding (m).
    pub avalanche: Arc<Field>,
    /// Snow melted (m).
    pub melt: Arc<Field>,
    /// Snow volume after the deposit, after sliding and melt, and at the end (m^3).
    pub volume_deposit: f64,
    pub volume_melted: f64,
    pub volume_out: f64,
}

impl SimState for SnowState {
    fn bytes(&self) -> u64 {
        self.snow.bytes() + self.avalanche.bytes() + self.melt.bytes()
    }
    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "snow" => Some(&self.snow),
            "avalanche" => Some(&self.avalanche),
            "melt" => Some(&self.melt),
            _ => None,
        }
    }
}

/// Horn gradient (dz/dx east, dz/dy north) of one-channel values on `r`, edge-clamped.
fn grad(h: &[f32], r: Region) -> Result<Vec<[f32; 2]>, NodeError> {
    let f = field_of(FieldKind::Height, r, h.to_vec())?;
    let g = gradient::gradient(&f, r)?;
    Ok(g.data().chunks_exact(2).map(|c| [c[0], c[1]]).collect())
}

/// Multi-scale concavity of `h` on `r`: the mean over [`SCALES`] scales `s` (from `scale`
/// down by halves, at least half a pixel) of `(blur_s(h) - h) / s`. Positive in hollows.
pub fn concavity(h: &[f32], r: Region, scale: f64) -> Result<Vec<f32>, NodeError> {
    let f = field_of(FieldKind::Height, r, h.to_vec())?;
    let mut acc = vec![0.0f32; h.len()];
    let mut n = 0;
    for k in 0..SCALES {
        let s = scale / f64::from(1u32 << k);
        if s < 0.5 * r.px {
            break;
        }
        let b = blur::gaussian(&f, r, s)?;
        let inv = (1.0 / s) as f32;
        for ((a, bv), hv) in acc.iter_mut().zip(b.data()).zip(h) {
            *a += (bv - hv) * inv;
        }
        n += 1;
    }
    if n > 0 {
        let k = 1.0 / n as f32;
        acc.iter_mut().for_each(|a| *a *= k);
    }
    Ok(acc)
}

/// The snow deposit (m) on `r` before sliding: snowfall x altitude x slope x concavity x
/// snowfall mask x area mask.
pub fn deposit(
    s: &Settings,
    h: &[f32],
    g: &[[f32; 2]],
    conc: &[f32],
    snowfall: &[f32],
    area: &[f32],
) -> Vec<f32> {
    let lo = s.snow_line - 0.5 * s.transition;
    let hi = s.snow_line + 0.5 * s.transition;
    (0..h.len())
        .map(|i| {
            let alt = fmath::smoothstep(lo, hi, h[i]);
            let slope = (g[i][0] * g[i][0] + g[i][1] * g[i][1]).sqrt();
            let sf = 1.0 - fmath::smoothstep(0.6 * s.slope_tan, s.slope_tan, slope);
            let cf =
                (1.0 + s.concavity * CONCAVITY_GAIN * conc[i]).clamp(0.0, MAX_CONCAVITY_FACTOR);
            (s.snowfall * alt * sf * cf * snowfall[i] * area[i]).max(0.0)
        })
        .collect()
}

/// Melt (m of snow) at height `h` with gradient `g`.
pub fn melt(s: &Settings, h: f32, g: [f32; 2]) -> f32 {
    if s.melt_days <= 0.0 {
        return 0.0;
    }
    let t = s.temperature + LAPSE * (s.snow_line - h);
    if t <= 0.0 {
        return 0.0;
    }
    let slope = (g[0] * g[0] + g[1] * g[1]).sqrt();
    let facing = if slope > 0.0 {
        // downslope direction is -g; weight by the slope (up to 45 degrees)
        -(g[0] * s.sun[0] + g[1] * s.sun[1]) / slope * slope.min(1.0)
    } else {
        0.0
    };
    (DDF * s.melt_days * t * (1.0 + s.aspect * facing)).max(0.0)
}

/// Neighbours (dx, dy, length in pixels) of the run-out.
const N8: [(i64, i64, f32); 8] = [
    (1, 0, 1.0),
    (0, 1, 1.0),
    (-1, 0, 1.0),
    (0, -1, 1.0),
    (1, 1, std::f32::consts::SQRT_2),
    (-1, 1, std::f32::consts::SQRT_2),
    (-1, -1, std::f32::consts::SQRT_2),
    (1, -1, std::f32::consts::SQRT_2),
];
/// Avalanche snow runs on until the ground is flatter than this share of the slope limit.
pub const RUNOUT_SHARE: f32 = 0.6;
/// A run-out path ends after this many cells.
pub const MAX_RUNOUT: usize = 4096;

/// Avalanche run-out on a `w x h` grid of `px` metres: snow on a cell whose bed is steeper
/// than `tan` towards its steepest lower neighbour follows the steepest descent of the bed
/// until the ground is flatter than [`RUNOUT_SHARE`] of `tan` (or a pit), and is added there. The snow
/// volume is kept exactly up to float rounding (every amount is added once, in cell order).
pub fn runout(
    w: usize,
    h: usize,
    px: f32,
    bed: &[f32],
    snow: &[f32],
    tan: f32,
    check: impl Fn() -> Result<(), NodeError>,
) -> Result<Vec<f32>, NodeError> {
    let n = w * h;
    if bed.len() != n || snow.len() != n {
        return Err(NodeError::Contract("runout: sizes".into()));
    }
    // receiver of every cell: its steepest lower neighbour when steeper than `tan`
    let recv: Vec<u32> = par::map_chunks(h, 16, |rows| {
        let mut out = Vec::with_capacity(rows.len() * w);
        for y in rows {
            for x in 0..w {
                let i = y * w + x;
                // steepest lower neighbour; steep cells always pass on, others only while
                // the ground is steeper than the run-out slope
                let mut best = (u32::MAX, 0.0f32);
                for (dx, dy, l) in N8 {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    let s = (bed[i] - bed[j]) / (l * px);
                    if s > best.1 {
                        best = (j as u32, s);
                    }
                }
                out.push(if best.1 > RUNOUT_SHARE * tan {
                    best.0
                } else {
                    u32::MAX
                });
            }
        }
        out
    })
    .into_iter()
    .flatten()
    .collect();
    check()?;
    let steep = |i: usize| -> bool {
        let r = recv[i];
        r != u32::MAX && {
            let (x, y) = (i % w, i / w);
            let (rx, ry) = (r as usize % w, r as usize / w);
            let l = if x != rx && y != ry {
                std::f32::consts::SQRT_2
            } else {
                1.0
            };
            (bed[i] - bed[r as usize]) / (l * px) > tan
        }
    };
    let dest: Vec<u32> = par::map_chunks(n, 4096, |cells| {
        cells
            .map(|i| {
                let mut c = i;
                if snow[i] > 0.0 && steep(i) {
                    for _ in 0..MAX_RUNOUT {
                        let r = recv[c];
                        if r == u32::MAX {
                            break;
                        }
                        c = r as usize;
                    }
                }
                c as u32
            })
            .collect::<Vec<u32>>()
    })
    .into_iter()
    .flatten()
    .collect();
    check()?;
    let mut out = vec![0.0f32; n];
    for i in 0..n {
        out[dest[i] as usize] += snow[i];
    }
    Ok(out)
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let s = settings(ctx.p())?;
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let r = hf.region;
    let h = finite_copy(hf);
    let fall = mask_on(ctx.field("snowfall"), r, 1.0);
    let area = mask_on(ctx.field("area"), r, 1.0);
    let g = grad(&h, r)?;
    let conc = if s.concavity > 0.0 {
        concavity(&h, r, s.concavity_scale)?
    } else {
        vec![0.0; h.len()]
    };
    ctx.cancelled()?;
    let dep = deposit(&s, &h, &g, &conc, &fall, &area);
    let cell = r.px * r.px;
    let vol = |v: &[f32]| v.iter().map(|x| *x as f64).sum::<f64>() * cell;
    let volume_deposit = vol(&dep);
    let (w, hh) = (r.w as usize, r.h as usize);
    let mut snow = runout(w, hh, r.px as f32, &h, &dep, s.slope_tan, || {
        ctx.cancelled()
    })?;
    let total = (s.iterations + 1) as f32;
    {
        let c = &*ctx;
        let step = std::cell::Cell::new(0u32);
        relax::relax(
            Grid {
                w,
                h: hh,
                px: r.px as f32,
            },
            &h,
            &mut snow,
            Rule::Talus {
                tan: s.slope_tan,
                rate: TALUS_RATE,
            },
            s.iterations,
            || {
                step.set(step.get() + 1);
                c.progress(step.get() as f32 / total);
                c.cancelled()
            },
        )?;
    }
    let aval: Vec<f32> = snow
        .iter()
        .zip(&dep)
        .map(|(a, d)| (a - d).max(0.0))
        .collect();
    let mut melted = vec![0.0f32; snow.len()];
    for i in 0..snow.len() {
        let m = melt(&s, h[i], g[i]).min(snow[i]);
        melted[i] = m;
        snow[i] -= m;
    }
    let volume_melted = vol(&melted);
    let steps = relax::diffuse_steps(s.softness / r.px, SOFT_RATE, MAX_SOFT_STEPS);
    relax::relax(
        Grid {
            w,
            h: hh,
            px: r.px as f32,
        },
        &h,
        &mut snow,
        Rule::Diffuse {
            rate: SOFT_RATE,
            tan: s.slope_tan,
        },
        steps,
        || ctx.cancelled(),
    )?;
    let volume_out = vol(&snow);
    ctx.stat("snow_volume_m3", volume_out);
    ctx.stat("melt_volume_m3", volume_melted);
    Ok(GlobalState::new(SnowState {
        snow: Arc::new(field_of(FieldKind::Height, r, snow)?),
        avalanche: Arc::new(field_of(FieldKind::Height, r, aval)?),
        melt: Arc::new(field_of(FieldKind::Height, r, melted)?),
        volume_deposit,
        volume_melted,
        volume_out,
    }))
}

/// Halo of the tile phase in pixels for `detail` steps.
pub fn halo_px(detail: u32) -> u32 {
    2 * detail + 3
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = settings(ctx.p())?;
    let st = ctx
        .global::<SnowState>()
        .ok_or_else(|| NodeError::Contract("aeolian.snow_cover: no prepare state".into()))?
        .clone();
    let hin = input(ctx, "height")?;
    let w = hin.region;
    if !w.contains_region(&r) {
        return Err(NodeError::Contract(format!(
            "aeolian.snow_cover: input region {w:?} does not cover {r:?}"
        )));
    }
    let bed = finite_copy(hin);
    let mut snow: Vec<f32> = onto_smooth(&st.snow, w)
        .data()
        .iter()
        .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .collect();
    let px_s = st.snow.region.px;
    let finer = !same_px(r.px, px_s) && r.px < px_s;
    if finer && ctx.level().is_final && s.detail > 0 {
        let (ww, wh) = (w.w as usize, w.h as usize);
        relax::relax(
            Grid {
                w: ww,
                h: wh,
                px: w.px as f32,
            },
            &bed,
            &mut snow,
            Rule::Talus {
                tan: s.slope_tan,
                rate: TALUS_RATE,
            },
            s.detail,
            || ctx.cancelled(),
        )?;
        relax::relax(
            Grid {
                w: ww,
                h: wh,
                px: w.px as f32,
            },
            &bed,
            &mut snow,
            Rule::Diffuse {
                rate: SOFT_RATE,
                tan: s.slope_tan,
            },
            s.detail,
            || ctx.cancelled(),
        )?;
    }
    let snow = crop_vec(&snow, w, r)?;
    let bed = crop_vec(&bed, w, r)?;
    let height: Vec<f32> = bed.iter().zip(&snow).map(|(b, d)| b + d).collect();
    let mask: Vec<f32> = snow
        .iter()
        .map(|d| fmath::saturate(d / s.mask_depth))
        .collect();
    let aval: Vec<f32> = onto_linear(&st.avalanche, r)
        .data()
        .iter()
        .map(|v| soft_mask(*v, s.mask_depth))
        .collect();
    let melt: Vec<f32> = onto_linear(&st.melt, r)
        .data()
        .iter()
        .map(|v| v.max(0.0))
        .collect();
    let depth_f = field_of(FieldKind::Height, r, snow)?;
    let mask_f = field_of(FieldKind::Mask, r, mask)?;
    let masks = mask_set(
        ctx.masks("masks"),
        r,
        vec![("snow", mask_f.clone()), ("snow_depth", depth_f.clone())],
    )?;
    ctx.stat("snow_volume_m3", st.volume_out);
    ctx.cancelled()?;
    ctx.set("height", field_of(FieldKind::Height, r, height)?);
    ctx.set("snow_depth", depth_f);
    ctx.set("snow", mask_f);
    ctx.set("melt_water", field_of(FieldKind::Height, r, melt)?);
    ctx.set("avalanche_deposit", field_of(FieldKind::Mask, r, aval)?);
    ctx.set("masks", masks);
    Ok(())
}

/// Snow Cover.
pub struct SnowCover;

impl Node for SnowCover {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        if input == "height" {
            halo_px(detail_of(p)) as f64 * px
        } else {
            0.0
        }
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: 128,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::params::ParamValue;

    fn s() -> Settings {
        settings(&Params::defaults(PARAMS)).unwrap()
    }

    #[test]
    fn deposit_follows_altitude_slope_and_concavity() {
        let s = s();
        let h = [0.0, 1200.0, 3000.0, 3000.0, 3000.0, 3000.0];
        let flat = [0.0, 0.0];
        let steep = [2.0, 0.0];
        let g = [flat, flat, flat, steep, flat, flat];
        let conc = [0.0, 0.0, 0.0, 0.0, 0.05, -0.05];
        let ones = [1.0; 6];
        let d = deposit(&s, &h, &g, &conc, &ones, &ones);
        assert_eq!(d[0], 0.0);
        assert!((d[1] - 0.5 * s.snowfall).abs() < 1e-5);
        assert!((d[2] - s.snowfall).abs() < 1e-5);
        assert_eq!(d[3], 0.0);
        assert!(d[4] > d[2] && d[5] < d[2]);
        let half = [0.5; 6];
        let e = deposit(&s, &h, &g, &conc, &half, &ones);
        assert!((e[2] - 0.5 * d[2]).abs() < 1e-5);
    }

    #[test]
    fn runout_moves_snow_off_steep_ground_and_keeps_volume() {
        let (w, h) = (20usize, 5usize);
        // steep (45 degrees) for x < 10, flat beyond
        let bed: Vec<f32> = (0..w * h)
            .map(|i| (10.0 - (i % w) as f32).max(0.0))
            .collect();
        let snow = vec![1.0f32; w * h];
        let out = runout(w, h, 1.0, &bed, &snow, 0.84, || Ok(())).unwrap();
        let sum: f32 = out.iter().sum();
        assert!((sum - 100.0).abs() < 1e-3);
        for y in 0..h {
            for x in 0..10 {
                assert_eq!(out[y * w + x], 0.0, "{x} {y}");
            }
        }
        assert!(out[2 * w + 10] >= 10.0);
        assert!(runout(2, 2, 1.0, &[0.0; 3], &[0.0; 4], 1.0, || Ok(())).is_err());
    }

    #[test]
    fn melt_is_warmer_low_and_on_sunny_slopes() {
        let mut s = s();
        assert_eq!(melt(&s, 5000.0, [0.0, 0.0]), 0.0);
        let low = melt(&s, 200.0, [0.0, 0.0]);
        assert!(low > 0.0);
        // south-facing: downslope to the south, height grows to the north (dz/dy > 0)
        let south = melt(&s, 200.0, [0.0, 0.5]);
        let north = melt(&s, 200.0, [0.0, -0.5]);
        assert!(south > low && low > north, "{south} {low} {north}");
        s.melt_days = 0.0;
        assert_eq!(melt(&s, 200.0, [0.0, 0.0]), 0.0);
    }

    #[test]
    fn concavity_is_positive_in_hollows() {
        let r = Region::on_grid(10.0, 0, 0, 41, 41);
        let h: Vec<f32> = (0..41 * 41)
            .map(|i| {
                let (x, y) = ((i % 41) as f32 - 20.0, (i / 41) as f32 - 20.0);
                (x * x + y * y) * 0.5
            })
            .collect();
        let c = concavity(&h, r, 60.0).unwrap();
        assert!(c[20 * 41 + 20] > 0.0);
        let neg: Vec<f32> = h.iter().map(|v| -v).collect();
        let c = concavity(&neg, r, 60.0).unwrap();
        assert!(c[20 * 41 + 20] < 0.0);
        let p = Params::defaults(PARAMS).with("detail", ParamValue::Int(99));
        assert_eq!(detail_of(&p), MAX_DETAIL);
        assert_eq!(halo_px(4), 11);
    }
}
