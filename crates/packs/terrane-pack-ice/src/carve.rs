//! Ice Carve (`ice.ice_carve`): glacial valleys from epochs of ice flow and erosion
//! (plan 3.14, v1-reduced).
//!
//! - `prepare` at S (at most 512, 256 by default) on the world plus the 5 % margin. The
//!   equilibrium line is put at the height above which the share `coverage` of the terrain
//!   lies. Then `epochs` times: the shallow ice kernel ([`crate::sia`]) grows and flows the
//!   ice for `years` (continuing from the ice of the epoch before), then the bed is cut.
//!   The shallow ice approximation has no drag from the valley sides, so its sliding speed
//!   peaks sharply in the middle of a valley; `widen` stands in for the missing side
//!   stresses: the sliding speed is averaged inside the ice over that width (a Gaussian
//!   weighted by the ice thickness), so the ice slides as a plug. The cut is
//!   `downcutting * u / u_ref / hardness * p(d) * (FLOOR_SHARE + wall)`: `u_ref` is the
//!   glacier's typical sliding speed (the thickness-weighted mean, so the cut does not depend
//!   on the stiffness of the ice; `u / u_ref` is capped at 2); `p(d)` fades in with the depth
//!   `d` of the cell below the ice surface nearby (abrasion grows with the pressure on the
//!   bed, Hallet 1979); `wall` grows with the height of the cell above the floor of the
//!   trough (the lowest ice-covered bed within `widen`), but never beyond the ice depth.
//!   So walls under the ice are cut back toward the floor while the cut fades out at the
//!   ice edge: the V becomes a U. One epoch cuts at most `3 * downcutting` and a quarter of
//!   the ice depth. A share `moraine` of the eroded rock is laid down in a ring just
//!   outside the ice, mostly at the snouts below the equilibrium line; the rest leaves with
//!   the melt water. This is a geometric stand-in for the physics of trough widening
//!   (side drag and wall abrasion), not a solved model of it.
//! - Tile phase on the world pixel grid, pointwise per pixel (no halo): the change of the
//!   bed at S (cubic B-spline) is added to the fine input, and where the ice wore the rock
//!   the fine bumps of the input are ground away (`polish`).
//!
//! Left out of v1 (stated in the docs): no isostasy, no subglacial water or quarrying law,
//! no ice temperature, no climate cycles inside an epoch, and new valleys come only from the
//! solve at S (at most 512 pixels across the world).

use crate::common::{
    field_of, finite_copy, float_unit, input, int, mask_on, mask_set, metres, number, onto_linear,
    onto_smooth, sim_res_param,
};
use crate::flow::{MARGIN_FADE, MAX_ABLATION, accumulation_scale, solve};
use crate::sia::{Balance, SiaCfg};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::{blur, fmath, par};
use terrane_core::params::{ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// One epoch cuts at most this many times `downcutting`, and at most this share of the ice
/// thickness (the ice must still fill the new trough).
pub const MAX_CUT: f64 = 3.0;
pub const MAX_CUT_SHARE: f64 = 0.25;
/// Ice depth (m) that `flow_depth` = this value gives with temperate ice.
pub const FLOW_DEPTH_REF: f64 = 150.0;
/// Balance gradient (per year) and largest accumulation (m per year) of the carve climate.
pub const GRADIENT: f64 = 0.007;
pub const MAX_ACCUMULATION: f64 = 2.0;
/// Sliding share of the carve flow.
pub const SLIDING: f64 = 1.0;
/// Share of the cut on the floor of a trough.
pub const FLOOR_SHARE: f64 = 0.3;
/// Walls under the ice are cut faster than the floor: by one more share for each
/// `WALL_SHARE * PRESSURE_SHARE * flow_depth` metres they stand above the floor (and below the
/// ice surface), up to `MAX_WALL` more.
pub const WALL_SHARE: f64 = 0.5;
pub const MAX_WALL: f64 = 3.0;
/// The cut fades in with the ice depth from `PRESSURE_SHARE * flow_depth / 4` to
/// `PRESSURE_SHARE * flow_depth` (abrasion grows with the pressure on the bed, Hallet 1979;
/// thin ice barely cuts).
pub const PRESSURE_SHARE: f64 = 0.5;
/// The cut starts to fade in at this share of the full-pressure depth
/// `PRESSURE_SHARE * flow_depth`.
const PRESSURE_FADE_START: f64 = 0.25;
/// A hardness mask of 1 makes the rock `1 + HARDNESS_GAIN` times as hard as the setting.
const HARDNESS_GAIN: f64 = 3.0;
/// A cell counts as under the ice for the trough floor above this ice cover (0..1).
const ICE_COVER_MIN: f64 = 0.5;
/// The plug speed counts at most this many times the glacier's typical speed (a fast
/// outlet does not cut without limit).
const MAX_SPEED_RATIO: f64 = 2.0;
/// The cut reaches full strength where the blurred ice cover is `1 / EDGE_REACH_GAIN`, so it
/// fades out over the edge of the ice.
const EDGE_REACH_GAIN: f64 = 2.0;
/// No cut where the blurred cover is at most this (outside the ice).
const MIN_COVER: f64 = 1e-4;
/// No cut where the blurred ice thickness is at most this, metres (no plug speed).
const MIN_THICKNESS: f64 = 1e-6;
/// Width of the moraine ring outside the ice: the Gaussian sigma, pixels at S.
const MORAINE_RING_PX: f64 = 1.5;
/// Moraine weight above the equilibrium line (1 below): most moraine is laid down at the
/// snouts, where the ice melts.
const ABOVE_ELA_MORAINE_WEIGHT: f64 = 0.25;

static PARAMS: &[ParamSpec] = &[
    int("epochs", "Epochs", 1, 8, 4)
        .group("Glaciation")
        .help("Rounds of ice flow and erosion. More rounds cut deeper, wider valleys.")
        .mutation(0.3),
    float_unit(
        "years",
        "Years per epoch",
        (20.0, 1000.0),
        (50.0, 300.0),
        200.0,
        Unit::Years,
    )
        .group("Glaciation")
        .help("How long the ice flows in each round before the rock is cut."),
    number("coverage", "Coverage", (0.0, 1.0), (0.1, 0.6), 0.3)
        .group("Glaciation")
        .help("Share of the terrain above the equilibrium line, where ice builds up.")
        .mutation(0.2),
    metres("flow_depth", "Flow depth", (20.0, 1000.0), (60.0, 400.0), 250.0)
        .group("Glaciation")
        .help("Typical ice thickness. Thicker ice fills wider valleys. Ice much thinner than the valleys are deep only cuts a notch in their floors."),
    metres("downcutting", "Downcutting", (0.0, 1000.0), (5.0, 120.0), 40.0)
        .group("Erosion")
        .help("Metres of rock cut in one round under thick ice that slides at the glacier's typical speed. Faster ice cuts more.")
        .mutation(0.3),
    number("rock_hardness", "Rock hardness", (0.1, 10.0), (0.3, 3.0), 1.0)
        .group("Erosion")
        .help("Harder rock is cut more slowly. The hardness input makes rock up to 4 times harder."),
    metres("widen", "Widen", (0.0, 3000.0), (0.0, 600.0), 150.0)
        .group("Erosion")
        .help("Makes the ice slide as one block over about this width, so valleys get wide, flat floors."),
    number("moraine", "Moraine", (0.0, 1.0), (0.0, 1.0), 0.4)
        .group("Erosion")
        .help("Share of the cut rock laid down as moraines around the ice, mostly at the snouts."),
    number("polish", "Polish", (0.0, 1.0), (0.0, 1.0), 0.7)
        .group("Detail")
        .help("How much of the fine roughness the ice grinds away where it cut the rock."),
    metres("mask_depth", "Mask depth", (0.01, 1000.0), (1.0, 100.0), 20.0)
        .group("Masks")
        .help("Depth of cut rock, of moraine or of ice that gives a full mask."),
    sim_res_param(),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Carves glacial valleys. Glaciers grow and flow in several rounds and grind the rock \
           where they slide. Valleys become wide and U-shaped, with moraines at their ends. \
           The result is the land after the ice is gone.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("hardness", "Hardness", PortKind::Mask).optional(),
        InputSpec::new("accumulation", "Accumulation", PortKind::Mask).optional(),
        InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("wear", "Wear", PortKind::Mask),
        OutputSpec::new("flow_depth", "Flow depth", PortKind::Height),
        OutputSpec::new("coverage", "Coverage", PortKind::Mask),
        OutputSpec::new("deposit", "Deposit", PortKind::Mask),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Global {
        base_res: 256,
        default_res: 256,
        max_res: 512,
    },
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 24000.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 8,
    },
    impl_version: 1,
    ..NodeSpec::new("ice.ice_carve", "Ice Carve", "ice")
};

/// Settings read from the params.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub epochs: u32,
    pub years: f64,
    pub coverage: f64,
    pub flow_depth: f64,
    pub downcutting: f64,
    pub rock_hardness: f64,
    pub widen: f64,
    pub moraine: f64,
    pub polish: f32,
    pub mask_depth: f32,
}

/// The settings of the node from its params.
pub fn settings(p: &Params) -> Result<Settings, NodeError> {
    Ok(Settings {
        epochs: p.int("epochs")?.clamp(1, 8) as u32,
        years: p.float("years")?.clamp(20.0, 1000.0),
        coverage: p.float("coverage")?.clamp(0.0, 1.0),
        flow_depth: p.float("flow_depth")?.clamp(20.0, 1000.0),
        downcutting: p.float("downcutting")?.clamp(0.0, 1000.0),
        rock_hardness: p.float("rock_hardness")?.clamp(0.1, 10.0),
        widen: p.float("widen")?.clamp(0.0, 3000.0),
        moraine: p.float("moraine")?.clamp(0.0, 1.0),
        polish: p.float32("polish")?.clamp(0.0, 1.0),
        mask_depth: p.float32("mask_depth")?.max(1e-3),
    })
}

/// The flow settings of a carve: temperate ice made stiffer or softer so the ice is about
/// `flow_depth` thick (the SIA thickness for a given flux goes with `A^(-1/5)`).
pub fn flow_cfg(s: &Settings) -> SiaCfg {
    let k = FLOW_DEPTH_REF / s.flow_depth;
    SiaCfg::temperate(fmath::powi64(k, 5), SLIDING, s.years)
}

/// The equilibrium line for a coverage: the height above which the share `coverage` of the
/// values lies (`+inf` for 0).
pub fn ela_for_coverage(h: &[f32], coverage: f64) -> f64 {
    if coverage <= 0.0 || h.is_empty() {
        return f64::INFINITY;
    }
    let mut v: Vec<f32> = h.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return f64::INFINITY;
    }
    v.sort_unstable_by(f32::total_cmp);
    let k = ((1.0 - coverage.min(1.0)) * (v.len() - 1) as f64).round() as usize;
    v[k.min(v.len() - 1)] as f64
}

/// The `prepare` result.
#[derive(Clone)]
pub struct CarveState {
    /// The input at S.
    pub bed0: Arc<Field>,
    /// Change of the bed at S (m; cut and moraine).
    pub delta: Arc<Field>,
    /// Rock cut at S (m).
    pub wear: Arc<Field>,
    /// Moraine laid down at S (m).
    pub deposit: Arc<Field>,
    /// Ice of the last epoch at S (m).
    pub ice: Arc<Field>,
    pub ela: f64,
    pub eroded_m3: f64,
    pub deposited_m3: f64,
}

impl SimState for CarveState {
    fn bytes(&self) -> u64 {
        [
            &self.bed0,
            &self.delta,
            &self.wear,
            &self.deposit,
            &self.ice,
        ]
        .iter()
        .map(|f| f.bytes())
        .sum()
    }
    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "bed0" => Some(&self.bed0),
            "delta" => Some(&self.delta),
            "wear" => Some(&self.wear),
            "deposit" => Some(&self.deposit),
            "ice" => Some(&self.ice),
            _ => None,
        }
    }
}

fn blur_vec(v: &[f64], r: Region, sigma_m: f64) -> Result<Vec<f64>, NodeError> {
    if sigma_m < 0.25 * r.px {
        return Ok(v.to_vec());
    }
    let f = Field::from_vec(
        FieldKind::Scalar,
        r,
        1,
        &v.iter().map(|x| *x as f32).collect::<Vec<_>>(),
    )?;
    let b = blur::gaussian(&f, r, sigma_m)?;
    Ok(b.data().iter().map(|x| *x as f64).collect())
}

/// Square max filter of radius `rad` cells (separable: rows, then columns).
pub fn max_filter(v: &[f64], w: usize, h: usize, rad: usize) -> Vec<f64> {
    if v.len() != w * h || rad == 0 {
        return v.to_vec();
    }
    let rows: Vec<f64> = par::map_chunks(h, par::BAND_ROWS as usize, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w);
        for y in ys {
            let row = &v[y * w..(y + 1) * w];
            for x in 0..w {
                let (a, b) = (x.saturating_sub(rad), (x + rad + 1).min(w));
                out.push(row[a..b].iter().copied().fold(f64::NEG_INFINITY, f64::max));
            }
        }
        out
    })
    .into_iter()
    .flatten()
    .collect();
    par::map_chunks(h, par::BAND_ROWS as usize, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w);
        for y in ys {
            let (a, b) = (y.saturating_sub(rad), (y + rad + 1).min(h));
            for x in 0..w {
                out.push(
                    (a..b)
                        .map(|k| rows[k * w + x])
                        .fold(f64::NEG_INFINITY, f64::max),
                );
            }
        }
        out
    })
    .into_iter()
    .flatten()
    .collect()
}

/// Everything a carve computes at S.
pub struct Carved {
    pub bed: Vec<f64>,
    pub wear: Vec<f64>,
    pub deposit: Vec<f64>,
    pub ice: Vec<f64>,
    pub ela: f64,
    pub steps: u32,
}

/// Runs the epochs on `bed0` (a grid on `r`). `hardness` and `accumulation` are 0..1 maps or
/// `None`. `check(t)` gets the share done (cancel).
pub fn carve(
    s: &Settings,
    r: Region,
    bed0: &[f32],
    hardness: Option<&[f32]>,
    accumulation: Option<&[f32]>,
    mut check: impl FnMut(f64) -> Result<(), NodeError>,
) -> Result<Carved, NodeError> {
    let n = r.pixel_count() as usize;
    if bed0.len() != n {
        return Err(NodeError::Contract("ice.ice_carve: sizes differ".into()));
    }
    let ela = ela_for_coverage(bed0, s.coverage);
    let cfg = flow_cfg(s);
    let hard: Vec<f64> = (0..n)
        .map(|i| s.rock_hardness * (1.0 + HARDNESS_GAIN * hardness.map_or(0.0, |h| h[i] as f64)))
        .collect();
    let mut bed: Vec<f64> = bed0.iter().map(|v| *v as f64).collect();
    let mut wear = vec![0.0f64; n];
    let mut deposit = vec![0.0f64; n];
    let mut ice: Option<Vec<f64>> = None;
    let mut steps = 0u32;
    let e_total = s.epochs.max(1) as f64;
    for e in 0..s.epochs.max(1) {
        let base = e as f64;
        let acc = accumulation_scale(r, &bed, accumulation);
        let bal = Balance {
            ela,
            gradient: GRADIENT,
            max_accumulation: MAX_ACCUMULATION,
            max_ablation: MAX_ABLATION,
            accumulation: Some(&acc),
        };
        let solved = solve(r, &bed, ice.take(), &cfg, &bal, |t| {
            check((base + t) / e_total)
        })?;
        steps += solved.run.steps;
        let cover: Vec<f64> = solved
            .ice
            .iter()
            .map(|h| fmath::smoothstep(MARGIN_FADE.0, MARGIN_FADE.1, *h as f32) as f64)
            .collect();
        // Everything below is a smooth field (Gaussians of the ice), so the cut has no
        // one-cell steps.
        let sig = s.widen.max(r.px);
        let flow = plug_flow(&cover, &solved.ice, &solved.sliding, r, sig)?;
        let trough = trough_near(&bed, &cover, &solved.ice, r, s.widen, sig)?;
        let cut = cut_depth(s, &bed, &solved.ice, &hard, &flow, &trough);
        check((base + 1.0) / e_total)?;
        let weight = moraine_weight(&bed, &cover, ela, r)?;
        let volume: f64 = cut.iter().sum::<f64>() * s.moraine;
        let wsum: f64 = weight.iter().sum();
        for i in 0..n {
            bed[i] -= cut[i];
            wear[i] += cut[i];
            if wsum > 0.0 && volume > 0.0 {
                let d = volume * weight[i] / wsum;
                bed[i] += d;
                deposit[i] += d;
            }
        }
        ice = Some(solved.ice);
    }
    Ok(Carved {
        bed,
        wear,
        deposit,
        ice: ice.unwrap_or_else(|| vec![0.0; n]),
        ela,
        steps,
    })
}

/// The plug flow of one epoch: the sliding speed averaged inside the ice over `sig` metres,
/// weighted by the ice thickness (the shallow ice approximation has no side drag, so its
/// speed peaks sharply in the middle of a valley).
struct PlugFlow {
    /// Blurred ice thickness (times cover).
    thickness: Vec<f64>,
    /// Blurred thickness times sliding speed; `speed / thickness` is the plug speed.
    speed: Vec<f64>,
    /// The glacier's typical sliding speed: the thickness-weighted mean.
    u_ref: f64,
}

fn plug_flow(
    cover: &[f64],
    ice: &[f64],
    sliding: &[f32],
    r: Region,
    sig: f64,
) -> Result<PlugFlow, NodeError> {
    let n = cover.len();
    let wh: Vec<f64> = (0..n).map(|i| cover[i] * ice[i]).collect();
    let wu: Vec<f64> = (0..n).map(|i| wh[i] * sliding[i] as f64).collect();
    let thickness = blur_vec(&wh, r, sig)?;
    let speed = blur_vec(&wu, r, sig)?;
    let (su, sh) = (0..n).fold((0.0f64, 0.0f64), |(a, b), i| (a + wu[i], b + wh[i]));
    let u_ref = if sh > 0.0 && su > 0.0 { su / sh } else { 1.0 };
    Ok(PlugFlow {
        thickness,
        speed,
        u_ref,
    })
}

/// The trough around each cell, from the ice of one epoch.
struct Trough {
    /// The floor: the lowest bed under the ice within `widen`, smoothed.
    floor: Vec<f64>,
    /// Blurred ice surface height (times cover); `surface / cover` is the surface nearby.
    surface: Vec<f64>,
    /// Blurred ice cover.
    cover: Vec<f64>,
}

fn trough_near(
    bed: &[f64],
    cover: &[f64],
    ice: &[f64],
    r: Region,
    widen: f64,
    sig: f64,
) -> Result<Trough, NodeError> {
    let n = bed.len();
    let (w, h) = (r.w as usize, r.h as usize);
    let rad = (widen / r.px).round().max(1.0) as usize;
    let neg: Vec<f64> = (0..n)
        .map(|i| {
            if cover[i] > ICE_COVER_MIN {
                -bed[i]
            } else {
                f64::NEG_INFINITY
            }
        })
        .collect();
    let floor: Vec<f64> = max_filter(&neg, w, h, rad)
        .iter()
        .zip(bed)
        .map(|(v, b)| if v.is_finite() { -v } else { *b })
        .collect();
    let floor = blur_vec(&floor, r, 0.5 * sig)?;
    let ws: Vec<f64> = (0..n).map(|i| cover[i] * (bed[i] + ice[i])).collect();
    Ok(Trough {
        floor,
        surface: blur_vec(&ws, r, 0.5 * sig)?,
        cover: blur_vec(cover, r, 0.5 * sig)?,
    })
}

/// The cut of one epoch per cell (module docs): plug speed, pressure fade-in and the wall
/// share, capped.
fn cut_depth(
    s: &Settings,
    bed: &[f64],
    ice: &[f64],
    hard: &[f64],
    flow: &PlugFlow,
    trough: &Trough,
) -> Vec<f64> {
    let h0 = PRESSURE_SHARE * s.flow_depth;
    (0..bed.len())
        .map(|i| {
            if trough.cover[i] <= MIN_COVER || flow.thickness[i] <= MIN_THICKNESS {
                return 0.0;
            }
            // plug speed, the ice surface and the floor nearby
            let u = flow.speed[i] / flow.thickness[i];
            let surf = trough.surface[i] / trough.cover[i];
            let floor = trough.floor[i].min(bed[i]);
            // pressure: the ice over the cell, or the ice next to a wall below its surface
            let d = ice[i].max(surf - bed[i]).max(0.0);
            let reach = (EDGE_REACH_GAIN * trough.cover[i]).min(1.0);
            let p =
                fmath::smoothstep((PRESSURE_FADE_START * h0) as f32, h0 as f32, d as f32) as f64;
            // walls under the ice are cut back toward the floor; the cut fades out at
            // the edge of the ice, so the cross section turns from a V into a U
            let above = ((bed[i] - floor).min(d) / (WALL_SHARE * h0)).clamp(0.0, MAX_WALL);
            let speed = (u / flow.u_ref).min(MAX_SPEED_RATIO);
            let c = s.downcutting * speed / hard[i] * reach * p * (FLOOR_SHARE + above);
            if c.is_finite() {
                c.clamp(0.0, MAX_CUT * s.downcutting).min(MAX_CUT_SHARE * d)
            } else {
                0.0
            }
        })
        .collect()
}

/// Where the moraine goes: a ring just outside the ice, mostly below the equilibrium line.
fn moraine_weight(bed: &[f64], cover: &[f64], ela: f64, r: Region) -> Result<Vec<f64>, NodeError> {
    let ring = blur_vec(cover, r, MORAINE_RING_PX * r.px)?;
    Ok((0..bed.len())
        .map(|i| {
            let w = ring[i] * (1.0 - cover[i]);
            let below = if bed[i] < ela {
                1.0
            } else {
                ABOVE_ELA_MORAINE_WEIGHT
            };
            (w * below).max(0.0)
        })
        .collect())
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let s = settings(ctx.p())?;
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let r = hf.region;
    let bed0 = finite_copy(hf);
    let hardness = ctx.field("hardness").map(|f| mask_on(Some(f), r, 0.0));
    let acc = ctx.field("accumulation").map(|f| mask_on(Some(f), r, 1.0));
    let c = {
        let cx = &*ctx;
        carve(&s, r, &bed0, hardness.as_deref(), acc.as_deref(), |t| {
            cx.progress(t as f32);
            cx.cancelled()
        })?
    };
    let cell = r.px * r.px;
    let eroded_m3 = c.wear.iter().sum::<f64>() * cell;
    let deposited_m3 = c.deposit.iter().sum::<f64>() * cell;
    ctx.stat("ela_m", if c.ela.is_finite() { c.ela } else { -1.0 });
    ctx.stat("eroded_m3", eroded_m3);
    ctx.stat("deposited_m3", deposited_m3);
    ctx.stat("steps", c.steps as f64);
    let to32 = |v: &[f64]| v.iter().map(|x| *x as f32).collect::<Vec<f32>>();
    let delta: Vec<f32> = c
        .bed
        .iter()
        .zip(&bed0)
        .map(|(b, a)| (*b - *a as f64) as f32)
        .collect();
    Ok(GlobalState::new(CarveState {
        bed0: Arc::new(field_of(FieldKind::Height, r, bed0)?),
        delta: Arc::new(field_of(FieldKind::Height, r, delta)?),
        wear: Arc::new(field_of(FieldKind::Height, r, to32(&c.wear))?),
        deposit: Arc::new(field_of(FieldKind::Height, r, to32(&c.deposit))?),
        ice: Arc::new(field_of(FieldKind::Height, r, to32(&c.ice))?),
        ela: c.ela,
        eroded_m3,
        deposited_m3,
    }))
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = settings(ctx.p())?;
    let st = ctx
        .global::<CarveState>()
        .ok_or_else(|| NodeError::Contract("ice.ice_carve: no prepare state".into()))?
        .clone();
    let hin = finite_copy(&onto_linear(input(ctx, "height")?, r));
    let base = onto_smooth(&st.bed0, r);
    let delta = onto_smooth(&st.delta, r);
    let wear = onto_linear(&st.wear, r);
    let dep = onto_linear(&st.deposit, r);
    let ice = onto_smooth(&st.ice, r);
    ctx.cancelled()?;
    let n = r.pixel_count() as usize;
    let md = s.mask_depth;
    let mut height = Vec::with_capacity(n);
    let mut wear_m = Vec::with_capacity(n);
    let mut dep_m = Vec::with_capacity(n);
    let mut depth = Vec::with_capacity(n);
    let mut cover = Vec::with_capacity(n);
    for (i, &hv) in hin.iter().enumerate().take(n) {
        let wv = wear.data()[i].max(0.0);
        let wm = fmath::saturate(wv / md);
        let ground = s.polish * wm;
        let fine = hv - base.data()[i];
        let h = hv + delta.data()[i] - ground * fine;
        height.push(if h.is_finite() { h } else { 0.0 });
        wear_m.push(wm);
        dep_m.push(fmath::saturate(dep.data()[i].max(0.0) / md));
        let hs = ice.data()[i].max(0.0);
        let c = fmath::smoothstep(MARGIN_FADE.0, MARGIN_FADE.1, hs);
        depth.push(if (c * hs).is_finite() { c * hs } else { 0.0 });
        cover.push(c);
    }
    let depth_f = field_of(FieldKind::Height, r, depth)?;
    let cover_f = field_of(FieldKind::Mask, r, cover)?;
    let wear_f = field_of(FieldKind::Mask, r, wear_m)?;
    let dep_f = field_of(FieldKind::Mask, r, dep_m)?;
    let masks = mask_set(
        ctx.masks("masks"),
        r,
        vec![
            ("ice", cover_f.clone()),
            ("ice_depth", depth_f.clone()),
            ("wear", wear_f.clone()),
            ("deposit", dep_f.clone()),
        ],
    )?;
    ctx.stat("eroded_m3", st.eroded_m3);
    ctx.stat("deposited_m3", st.deposited_m3);
    ctx.cancelled()?;
    ctx.set("height", field_of(FieldKind::Height, r, height)?);
    ctx.set("wear", wear_f);
    ctx.set("flow_depth", depth_f);
    ctx.set("coverage", cover_f);
    ctx.set("deposit", dep_f);
    ctx.set("masks", masks);
    Ok(())
}

/// Ice Carve.
pub struct IceCarve;

impl Node for IceCarve {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: 128,
            sim_res: (32, 64),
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

    #[test]
    fn coverage_gives_the_quantile() {
        let h: Vec<f32> = (0..101).map(|i| i as f32).collect();
        assert_eq!(ela_for_coverage(&h, 0.3), 70.0);
        assert_eq!(ela_for_coverage(&h, 1.0), 0.0);
        assert!(ela_for_coverage(&h, 0.0).is_infinite());
        assert!(ela_for_coverage(&[], 0.5).is_infinite());
        assert!(SPEC.validate().is_ok());
        let s = settings(&Params::defaults(SPEC.params)).unwrap();
        assert_eq!(s.epochs, 4);
        // the default 250 m is stiffer than temperate ice (150 m)
        let want = crate::sia::A_TEMPERATE * fmath::powi64(FLOW_DEPTH_REF / 250.0, 5);
        assert!((flow_cfg(&s).a / want - 1.0).abs() < 1e-9);
        let v: Vec<f64> = (0..20).map(|i| if i == 7 { 5.0 } else { 0.0 }).collect();
        let m = max_filter(&v, 5, 4, 1);
        // cell 7 = (2, 1): its 3 x 3 block is 5
        for (i, x) in m.iter().enumerate() {
            let (cx, cy) = (i % 5, i / 5);
            let near = cx.abs_diff(2) <= 1 && cy.abs_diff(1) <= 1;
            assert_eq!(*x, if near { 5.0 } else { 0.0 }, "{i}");
        }
    }
}
