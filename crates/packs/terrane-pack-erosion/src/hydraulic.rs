//! Hydraulic Erosion and Cut Deepen: Global nodes on the stream-power solve (plan 3.11).
//!
//! - `prepare` ([`crate::stream`]): stream power with deposition on a pyramid from the base
//!   level 512 to S, receivers inherited level by level, relaxation after each level. Cut
//!   Deepen: no deposition, two collapse steps after every iteration. With `preserve_volume`
//!   (Hydraulic Erosion) every deposit is scaled so the total deposit equals the total wear;
//!   `volume_delta` (m^3) is always reported. The state keeps the input and the change at S,
//!   the drainage area, the flow direction, wear, deposit, sediment and soil flux.
//! - Tile phase on the world pixel grid. At the pixel size of S (and for every engine level
//!   that is not the final one) the result is `input + change`, sampled on the world lattice.
//!   On a final level finer than S the node runs its own local pyramid at 4x and 1x of the
//!   request pixel size (`align_px` 4), each level: (a) `input + change`, where the state
//!   (input, change, drainage area, flow direction) is sampled with a cubic B-spline (smooth at
//!   16x, no crosses around one-pixel channels); where the change is a deposit `d`, the
//!   deposit fills the fine hollows first: `max(input, coarse surface - (2 m)^2 / d)`, so thin
//!   deposits fill only the deepest hollows and thick ones bury the detail; in channels
//!   (`channel` of the drainage area) the coarse surface replaces the detail;
//!   (b) 8 Jacobi steps of guided incision
//!   with the frozen discharge ([`crate::incise`]); (c) at 1x only, droplet detail in batched
//!   rounds hashed by world cell with a soft brush ([`crate::droplets`], Hydraulic Erosion
//!   only); (d) 8 steps of
//!   the talus relaxation (Cut Deepen: collapse at the wall angle). The coarse level's change
//!   is carried to the fine level bilinearly. The node does not read `ctx.parent`: a parent
//!   covers only its own region, and the local steps need a halo, so every level is rebuilt
//!   from the state (whole world) and the node's own input.
//! - Hillslope creep (HR4, Hydraulic Erosion only): `creep` (K, m^2 per year, 0 = off) and
//!   `critical_slope` (Sc) run the nonlinear creep law of Roering et al. (1999, 2001) between
//!   the channels in every iteration of the solve ([`crate::creep`]); one iteration is
//!   [`CREEP_YEARS_PER_ITERATION`] years of creep. With `creep` 0 the result is unchanged.

use crate::common::{
    Cancel, angle, box_down, channel, crop_vec, field_of, finite_copy, flag, flow_mask, input, int,
    local_levels, mask_on, mask_set, metres, number, onto, onto_linear, onto_smooth, same_px,
    sim_res_param, soft_mask, tan_deg, up_linear,
};
use crate::creep::CreepCfg;
use crate::droplets::{self, DropCfg};
use crate::incise::incise;
use crate::stream::{self, StreamCfg, StreamIn};
use crate::talus::{self, Grid};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState, StructuralTest};
use terrane_core::ops::{fmath, hash};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// `K dt` per iteration at erosion strength 1.
pub const KDT_PER_STRENGTH: f64 = 0.015;
/// Base level of the solve (pixels across the world, plan 2.5 item 3).
pub const BASE_RES: u32 = 512;
/// Jacobi steps of guided incision per local level (plan 3.11 (b)).
pub const INCISION_STEPS: u32 = 8;
/// Relaxation steps per local level (plan 3.11 (d)).
pub const THERMAL_STEPS: u32 = 8;
/// Relaxation steps after each level of the solve.
pub const SOLVE_THERMAL_STEPS: u32 = 8;
/// Deposit (m) from which the deposit level reaches the coarse surface (within this depth).
pub const DAMP_DEPTH_M: f32 = 2.0;
/// Sediment flux per unit width (m^2 per iteration) that gives a sediment mask of 0.63.
pub const SEDIMENT_SCALE: f32 = 20.0;
/// Flow mask above which a pixel counts as a stream (rule 4 structural test).
pub const STREAM_THRESHOLD: f32 = 0.5;
/// Model time of one solve iteration for the hillslope creep (years).
pub const CREEP_YEARS_PER_ITERATION: f64 = 10_000.0;
/// Most creep steps per solve iteration.
pub const CREEP_MAX_STEPS: u32 = 32;
/// Local pyramid factors of the tile phase.
const LEVELS: [u32; 2] = [4, 1];

/// The two variants of this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Hydraulic,
    CutDeepen,
}

const SEED: ParamSpec = ParamSpec::new("seed", "Seed", ParamKind::Seed)
    .help("Changes the random choices of the flow routing and the droplets.");

static HYDRO_PARAMS: &[ParamSpec] = &[
    int("iterations", "Iterations", 1, 200, 24)
        .group("Solve")
        .help("Erosion steps of the large-scale solve. More steps cut deeper valleys.")
        .mutation(0.3),
    number("erosion", "Erosion", (0.0, 8.0), (0.2, 3.0), 1.0)
        .group("Solve")
        .help("How fast running water cuts into the ground.")
        .mutation(0.3),
    number("deposition", "Deposition", (0.0, 8.0), (0.0, 3.0), 1.0)
        .group("Solve")
        .help("How much of the carried sediment settles. 0 carries everything away.")
        .mutation(0.3),
    angle("talus", "Talus angle", 38.0)
        .group("Solve")
        .help("Steepest slope loose ground keeps. Steeper slopes slide down.")
        .mutation(0.1),
    number(
        "channel_area",
        "Channel area",
        (0.001, 1000.0),
        (0.05, 5.0),
        0.5,
    )
    .group("Detail")
    .help(
        "Drainage area in square kilometres where a channel starts. Channels keep no added detail.",
    ),
    number("incision", "Incision", (0.0, 8.0), (0.0, 3.0), 1.0)
        .group("Detail")
        .help("Strength of the fine channel cutting above the simulation resolution."),
    number("droplets", "Droplets", (0.0, 1.0), (0.0, 1.0), 0.5)
        .group("Detail")
        .help("Amount of small rills from droplets above the simulation resolution. 0 is off."),
    flag("preserve_volume", "Preserve volume", false)
        .group("Solve")
        .help("Scales the deposits so they hold exactly the worn material."),
    number("creep", "Creep", (0.0, 100.0), (0.0, 1.0), 0.0)
        .group("Solve")
        .help(
            "Soil creep between the channels in square metres per year (one solve step is \
             10,000 years). Rounds the hilltops and keeps the slopes straight below the \
             critical slope. 0 is off.",
        )
        .mutation(0.3),
    angle("critical_slope", "Critical slope", 35.0)
        .group("Solve")
        .help(
            "Slope angle that creeping soil cannot pass: near it the creep grows very fast, \
             so hillsides steepen toward this angle but not beyond.",
        )
        .mutation(0.1),
    metres(
        "mask_depth",
        "Mask depth",
        (0.01, 1000.0),
        (1.0, 100.0),
        20.0,
    )
    .group("Masks")
    .help("Wear or deposit depth that gives a full mask."),
    SEED,
    sim_res_param(),
];

static CUT_PARAMS: &[ParamSpec] = &[
    int("iterations", "Iterations", 1, 200, 24)
        .group("Solve")
        .help("Cutting steps of the large-scale solve.")
        .mutation(0.3),
    number("erosion", "Erosion", (0.0, 8.0), (0.2, 3.0), 1.5)
        .group("Solve")
        .help("How fast running water cuts down.")
        .mutation(0.3),
    angle("wall_angle", "Wall angle", 55.0)
        .group("Solve")
        .help("Steepest wall the cut keeps. Steeper walls collapse.")
        .mutation(0.1),
    number(
        "channel_area",
        "Channel area",
        (0.001, 1000.0),
        (0.05, 5.0),
        0.5,
    )
    .group("Detail")
    .help("Drainage area in square kilometres where a channel starts."),
    number("incision", "Incision", (0.0, 8.0), (0.0, 3.0), 1.0)
        .group("Detail")
        .help("Strength of the fine channel cutting above the simulation resolution."),
    metres(
        "mask_depth",
        "Mask depth",
        (0.01, 1000.0),
        (1.0, 100.0),
        20.0,
    )
    .group("Masks")
    .help("Wear depth that gives a full mask."),
    SEED,
    sim_res_param(),
];

const GLOBAL: Locality = Locality::Global {
    base_res: BASE_RES,
    default_res: 1024,
    max_res: 8192,
};

pub static HYDRO_SPEC: NodeSpec = NodeSpec {
    help: "Rain and rivers wear the ground down and carry the sediment to lower ground. \
           Valleys and river networks form at the simulation resolution. Finer detail is \
           cut in above it.",
    params: HYDRO_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("hardness", "Hardness", PortKind::Mask).optional(),
        InputSpec::new("rain", "Rain", PortKind::Mask).optional(),
        InputSpec::new("area", "Area", PortKind::Mask).optional(),
        InputSpec::new("loose", "Loose", PortKind::Height).optional(),
        InputSpec::new("masks", "Masks", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("flow", "Flow", PortKind::Mask),
        OutputSpec::new("flow_dir", "Flow direction", PortKind::Vector2),
        OutputSpec::new("wear", "Wear", PortKind::Mask),
        OutputSpec::new("deposit", "Deposit", PortKind::Mask),
        OutputSpec::new("sediment", "Sediment", PortKind::Mask),
        OutputSpec::new("soil_flow", "Soil flow", PortKind::Mask),
        OutputSpec::new("masks", "Masks", PortKind::Masks),
    ],
    locality: GLOBAL,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 9_500.0,
        mem_layers: 14,
    },
    // 2: the flow mask of a request finer than S upsamples ln(area) linearly.
    impl_version: 2,
    ..NodeSpec::new("erosion.hydraulic_erosion", "Hydraulic Erosion", "erosion")
};

pub static CUT_SPEC: NodeSpec = NodeSpec {
    help: "Running water cuts down without leaving sediment, and the walls collapse to the \
           wall angle. Makes canyons and gorges.",
    params: CUT_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("hardness", "Hardness", PortKind::Mask).optional(),
        InputSpec::new("rain", "Rain", PortKind::Mask).optional(),
        InputSpec::new("area", "Area", PortKind::Mask).optional(),
        InputSpec::new("masks", "Masks", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("wear", "Wear", PortKind::Mask),
        OutputSpec::new("flow", "Flow", PortKind::Mask),
        OutputSpec::new("masks", "Masks", PortKind::Masks),
    ],
    locality: GLOBAL,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 2_000.0,
        mem_layers: 10,
    },
    // 2: the flow mask of a request finer than S upsamples ln(area) linearly.
    impl_version: 2,
    ..NodeSpec::new("erosion.cut_deepen", "Cut Deepen", "erosion")
};

/// The `prepare` result.
#[derive(Clone)]
pub struct HydroState {
    /// The input at S on the prepare region.
    pub in_s: Arc<Field>,
    /// `output - input` at S.
    pub delta: Arc<Field>,
    /// ln of the drainage area (m^2).
    pub ln_area: Arc<Field>,
    /// Flow direction (2 channels, unit).
    pub dir: Arc<Field>,
    /// Wear and deposit depth (m).
    pub wear: Arc<Field>,
    pub deposit: Arc<Field>,
    /// Sediment mask 0..1.
    pub sediment: Arc<Field>,
    /// Material moved by the relaxation (m).
    pub soil: Arc<Field>,
    /// `K dt` per iteration used by the solve.
    pub kdt: f64,
    /// Volume change of the solve (m^3).
    pub volume_delta: f64,
}

impl SimState for HydroState {
    fn bytes(&self) -> u64 {
        [
            &self.in_s,
            &self.delta,
            &self.ln_area,
            &self.dir,
            &self.wear,
            &self.deposit,
            &self.sediment,
            &self.soil,
        ]
        .iter()
        .map(|f| f.bytes())
        .sum()
    }
}

/// Settings read from the params.
#[derive(Clone, Copy, Debug)]
struct Settings {
    iterations: u32,
    kdt: f64,
    deposition: f64,
    talus: f64,
    ln_ac: f32,
    incision: f32,
    droplets: f32,
    preserve: bool,
    mask_depth: f32,
    seed: u64,
    /// Creep coefficient K (m^2 per year; 0 off) and critical slope (tan).
    creep: f64,
    critical: f64,
}

fn settings(p: &Params, node_seed: u64, v: Variant) -> Result<Settings, NodeError> {
    let seed = hash::combine_seeds(node_seed, p.seed("seed")?);
    let ac_km2 = p.float("channel_area")?.max(1e-6);
    let common = Settings {
        iterations: p.int("iterations")?.clamp(1, 200) as u32,
        kdt: KDT_PER_STRENGTH * p.float("erosion")?.max(0.0),
        deposition: 0.0,
        talus: 1.0,
        ln_ac: fmath::ln64(ac_km2 * 1e6) as f32,
        incision: p.float32("incision")?.max(0.0),
        droplets: 0.0,
        preserve: false,
        mask_depth: p.float32("mask_depth")?.max(1e-3),
        seed,
        creep: 0.0,
        critical: 1.0,
    };
    Ok(match v {
        Variant::Hydraulic => Settings {
            deposition: p.float("deposition")?.max(0.0),
            talus: tan_deg(p.angle_deg("talus")?),
            droplets: p.float32("droplets")?.clamp(0.0, 1.0),
            preserve: p.bool("preserve_volume")?,
            creep: finite_or_zero(p.float("creep")?).clamp(0.0, 100.0),
            critical: tan_deg(p.angle_deg("critical_slope")?.clamp(1.0, 85.0)),
            ..common
        },
        Variant::CutDeepen => Settings {
            talus: tan_deg(p.angle_deg("wall_angle")?),
            ..common
        },
    })
}

fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// The creep settings of the solve: `k` (m^2 per year), `critical` (tan), channel area `ac`
/// (m^2).
pub fn creep_cfg(k: f64, critical: f64, ac: f64) -> CreepCfg {
    CreepCfg {
        k,
        critical,
        years: CREEP_YEARS_PER_ITERATION,
        channel_area: ac,
        max_steps: CREEP_MAX_STEPS,
    }
}

/// Droplet settings of the detail step at amount `a` (0..1).
pub fn drop_cfg(a: f32, seed: u64) -> DropCfg {
    DropCfg {
        spacing: 3.0,
        steps: 12,
        rounds: 1,
        inertia: 0.3,
        capacity: 4.0,
        erode: 0.15 * a,
        deposit: 0.3,
        evaporate: 0.03,
        min_slope: 0.01,
        max_cut: 0.1 * a,
        brush: 2.5,
        loose_only: false,
        seed,
    }
}

/// Halo of the tile phase in pixels.
pub fn halo_px(v: Variant) -> u32 {
    let per = INCISION_STEPS + THERMAL_STEPS;
    let drops = match v {
        Variant::Hydraulic => droplets::halo_px(&drop_cfg(1.0, 0)),
        Variant::CutDeepen => 0,
    };
    LEVELS[0] * (per + 1) + per + drops + 8
}

fn ln_full(world_w: f64) -> f32 {
    fmath::ln64((world_w * world_w / 16.0).max(1e5)) as f32
}

fn prepare_impl(ctx: &mut PrepareCtx, v: Variant) -> Result<GlobalState, NodeError> {
    let s = settings(ctx.p(), ctx.seed(), v)?;
    let h = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?
        .clone();
    let p = h.region;
    let world = ctx.world().clone();
    let sim_res = (world.rect.size().x / p.px).round().max(1.0) as u32;
    let cfg = StreamCfg {
        kdt: s.kdt,
        m: 0.5,
        deposition: s.deposition,
        iterations: s.iterations,
        fine_iterations: (s.iterations / 4).max(2),
        talus: s.talus,
        thermal_iterations: if v == Variant::Hydraulic {
            SOLVE_THERMAL_STEPS
        } else {
            0
        },
        collapse: v == Variant::CutDeepen,
        seed: s.seed,
        base_res: BASE_RES,
        sim_res,
        sea_level: world.sea_level,
    };
    let loose = if v == Variant::Hydraulic {
        ctx.field("loose").cloned()
    } else {
        None
    };
    let (hard, rain, area) = (
        ctx.field("hardness").cloned(),
        ctx.field("rain").cloned(),
        ctx.field("area").cloned(),
    );
    let inp = StreamIn {
        height: &h,
        hardness: hard.as_ref(),
        rain: rain.as_ref(),
        area: area.as_ref(),
        loose: loose.as_ref(),
    };
    let creep = if s.creep > 0.0 {
        creep_cfg(s.creep, s.critical, fmath::exp64(s.ln_ac as f64))
    } else {
        CreepCfg::OFF
    };
    let out = {
        let c = &*ctx;
        stream::solve_with(&inp, &cfg, &creep, &mut |f| {
            c.progress(f);
            c.cancelled()
        })?
    };
    ctx.cancelled()?;
    if creep.is_on() {
        ctx.stat("creep_exported_m3", out.creep_exported);
        if out.creep_saturated {
            ctx.warn(
                "Creep: the creep is too strong for this pixel size and runs slower than asked."
                    .into(),
            );
        }
    }
    let h_in = finite_copy(&h);
    let mut h_out = out.height.clone();
    if s.preserve {
        let wear: f64 = h_out
            .iter()
            .zip(&h_in)
            .map(|(o, i)| (*i - *o).max(0.0) as f64)
            .sum();
        let dep: f64 = h_out
            .iter()
            .zip(&h_in)
            .map(|(o, i)| (*o - *i).max(0.0) as f64)
            .sum();
        if dep > 0.0 {
            let k = wear / dep;
            for (o, i) in h_out.iter_mut().zip(&h_in) {
                if *o > *i {
                    *o = (*i as f64 + (*o - *i) as f64 * k) as f32;
                }
            }
        } else if wear > 0.0 {
            ctx.warn(
                "Preserve volume: nothing was deposited, so the wear could not be kept.".into(),
            );
        }
    }
    let cell = p.px * p.px;
    let volume_delta: f64 = h_out
        .iter()
        .zip(&h_in)
        .map(|(o, i)| (*o - *i) as f64)
        .sum::<f64>()
        * cell;
    ctx.stat("volume_delta", volume_delta);
    ctx.stat("exported_m3", out.exported);
    ctx.stat("levels", out.levels as f64);
    let delta: Vec<f32> = h_out.iter().zip(&h_in).map(|(o, i)| o - i).collect();
    let wear: Vec<f32> = delta.iter().map(|d| (-d).max(0.0)).collect();
    let dep: Vec<f32> = delta.iter().map(|d| d.max(0.0)).collect();
    let sed: Vec<f32> = out
        .sediment
        .iter()
        .map(|q| soft_mask((*q / p.px) as f32, SEDIMENT_SCALE))
        .collect();
    let mut dir = Field::with_channels(FieldKind::Vector2, p, 2);
    for (i, d) in out.dir.iter().enumerate() {
        dir.data_mut()[2 * i] = d[0];
        dir.data_mut()[2 * i + 1] = d[1];
    }
    Ok(GlobalState::new(HydroState {
        in_s: Arc::new(field_of(FieldKind::Height, p, h_in)?),
        delta: Arc::new(field_of(FieldKind::Height, p, delta)?),
        ln_area: Arc::new(field_of(FieldKind::Scalar, p, out.ln_area)?),
        dir: Arc::new(dir),
        wear: Arc::new(field_of(FieldKind::Height, p, wear)?),
        deposit: Arc::new(field_of(FieldKind::Height, p, dep)?),
        sediment: Arc::new(field_of(FieldKind::Mask, p, sed)?),
        soil: Arc::new(field_of(FieldKind::Height, p, out.soil)?),
        kdt: s.kdt,
        volume_delta,
    }))
}

/// Work region, heights and local change of the tile phase.
type LocalResult = (Region, Vec<f32>, Vec<f32>);

/// The heights of the tile phase on the input's padded region: `(height, local change)`;
/// `None` when the fast path applies.
fn local_passes(
    ctx: &EvalCtx,
    st: &HydroState,
    s: &Settings,
    v: Variant,
    hin: &Field,
) -> Result<Option<LocalResult>, NodeError> {
    let r = ctx.region();
    let px_s = st.delta.region.px;
    if same_px(r.px, px_s) || r.px > px_s || !ctx.level().is_final {
        return Ok(None);
    }
    let w = hin.region;
    if !w.contains_region(&r) || !w.is_aligned(LEVELS[0]) {
        return Err(NodeError::Contract(format!(
            "{}: input region {w:?} is not aligned to {} around {r:?}",
            ctx_label(v),
            LEVELS[0]
        )));
    }
    let levels = local_levels(r.px, px_s, &LEVELS);
    let in_w = finite_copy(hin);
    let hard_w = mask_on(ctx.field("hardness"), w, 0.0);
    let area_w = mask_on(ctx.field("area"), w, 1.0);
    let cancel = Cancel::of(ctx);
    let mut prev: Option<(Region, Vec<f32>)> = None;
    let mut last = None;
    for (li, &f) in levels.iter().enumerate() {
        ctx.cancelled()?;
        let (in_j, wj) = box_down(&in_w, w, f)?;
        let (hard_j, _) = box_down(&hard_w, w, f)?;
        let (area_j, _) = box_down(&area_w, w, f)?;
        ctx.cancelled()?;
        // the B-spline copies are the costly part: banded, with a cancel check per band
        let delta = onto_smooth(&st.delta, wj, &cancel)?;
        let ins = onto_smooth(&st.in_s, wj, &cancel)?;
        let ln_a = onto_smooth(&st.ln_area, wj, &cancel)?;
        let dir_f = onto_smooth(&st.dir, wj, &cancel)?;
        ctx.cancelled()?;
        let n = wj.pixel_count() as usize;
        let mut base = Vec::with_capacity(n);
        for (i, inj) in in_j.iter().enumerate() {
            let ch = channel(ln_a.data()[i], s.ln_ac);
            let d = delta.data()[i];
            let surface = ins.data()[i] + d;
            let rough = if v == Variant::Hydraulic && d > 0.0 {
                // the deposit fills the fine hollows first: up to a level that nears the
                // coarse surface as the deposit thickens; higher detail stays visible
                inj.max(surface - DAMP_DEPTH_M * DAMP_DEPTH_M / (d + 1e-3))
            } else {
                inj + d
            };
            // channel beds keep no detail
            base.push(rough + ch * (surface - rough));
        }
        let mut h = base.clone();
        if let Some((pr, pl)) = &prev {
            let up = up_linear(pl, *pr, wj)?;
            for (a, b) in h.iter_mut().zip(&up) {
                *a += *b;
            }
        }
        let g = Grid {
            w: wj.w as usize,
            h: wj.h as usize,
            px: wj.px,
        };
        let sqrt_a: Vec<f32> = ln_a.data().iter().map(|l| fmath::exp(0.5 * l)).collect();
        let kdt: Vec<f32> = (0..n)
            .map(|i| (st.kdt * s.incision as f64) as f32 * (1.0 - 0.8 * hard_j[i]) * area_j[i])
            .collect();
        let dirs: Vec<[f32; 2]> = (0..n)
            .map(|i| [dir_f.data()[2 * i], dir_f.data()[2 * i + 1]])
            .collect();
        ctx.cancelled()?;
        if s.incision > 0.0 {
            h = incise(g, &h, &sqrt_a, &kdt, &dirs, INCISION_STEPS, |_| {
                ctx.cancelled()
            })?;
        }
        if f == 1 && v == Variant::Hydraulic && s.droplets > 0.0 {
            let d =
                droplets::run_with(wj, &h, None, &drop_cfg(s.droplets, s.seed), &cancel, |_| {
                    ctx.cancelled()
                })?;
            h = d.h;
        }
        h = talus::relax(
            g,
            &h,
            s.talus,
            0.2,
            Some(&area_j),
            THERMAL_STEPS,
            None,
            |_| ctx.cancelled(),
        )?;
        let local: Vec<f32> = h.iter().zip(&base).map(|(a, b)| a - b).collect();
        if li + 1 == levels.len() {
            last = Some((wj, h, local));
        } else {
            prev = Some((wj, local));
        }
    }
    Ok(last)
}

fn ctx_label(v: Variant) -> &'static str {
    match v {
        Variant::Hydraulic => HYDRO_SPEC.type_id,
        Variant::CutDeepen => CUT_SPEC.type_id,
    }
}

fn eval_impl(ctx: &mut EvalCtx, v: Variant) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = settings(ctx.p(), ctx.seed(), v)?;
    let st = ctx
        .global::<HydroState>()
        .ok_or_else(|| NodeError::Contract(format!("{}: no prepare state", ctx_label(v))))?
        .clone();
    let hin = input(ctx, "height")?;
    let n = r.pixel_count() as usize;
    let (height, local) = match local_passes(ctx, &st, &s, v, hin)? {
        Some((w, h, local)) => (crop_vec(&h, w, r)?, crop_vec(&local, w, r)?),
        None => {
            let a = onto(hin, r);
            let d = onto(&st.delta, r);
            let h: Vec<f32> = a
                .data()
                .iter()
                .zip(d.data())
                .map(|(x, y)| if x.is_finite() { x + y } else { *y })
                .collect();
            (h, vec![0.0; n])
        }
    };
    let world_w = ctx.world().rect.size().x;
    let lf = ln_full(world_w);
    // Linear, not the B-spline: the B-spline does not pass through the samples and flattened
    // the one-pixel channel peaks of ln(area), so the flow mask of a request finer than S
    // lost most of the streams.
    let ln_a = onto_linear(&st.ln_area, r);
    let flow: Vec<f32> = ln_a.data().iter().map(|l| flow_mask(*l, lf)).collect();
    let wear_s = onto_linear(&st.wear, r);
    let wear: Vec<f32> = (0..n)
        .map(|i| fmath::saturate((wear_s.data()[i].max(0.0) + (-local[i]).max(0.0)) / s.mask_depth))
        .collect();
    ctx.cancelled()?;
    let flow_f = field_of(FieldKind::Mask, r, flow)?;
    let wear_f = field_of(FieldKind::Mask, r, wear)?;
    let height_f = field_of(FieldKind::Height, r, height)?;
    ctx.stat("volume_delta", st.volume_delta);
    match v {
        Variant::Hydraulic => {
            let dep_s = onto_linear(&st.deposit, r);
            let dep: Vec<f32> = (0..n)
                .map(|i| {
                    fmath::saturate((dep_s.data()[i].max(0.0) + local[i].max(0.0)) / s.mask_depth)
                })
                .collect();
            let dep_f = field_of(FieldKind::Mask, r, dep)?;
            let dir_s = onto_linear(&st.dir, r);
            let mut dir = Field::with_channels(FieldKind::Vector2, r, 2);
            for i in 0..n {
                let (x, y) = (dir_s.data()[2 * i], dir_s.data()[2 * i + 1]);
                let l = (x * x + y * y).sqrt();
                if l > 1e-6 {
                    dir.data_mut()[2 * i] = x / l;
                    dir.data_mut()[2 * i + 1] = y / l;
                }
            }
            let sed = onto_linear(&st.sediment, r);
            let sed: Vec<f32> = sed.data().iter().map(|v| v.clamp(0.0, 1.0)).collect();
            let soil = onto_linear(&st.soil, r);
            let soil: Vec<f32> = soil
                .data()
                .iter()
                .map(|v| soft_mask(*v, s.mask_depth))
                .collect();
            let masks = mask_set(
                ctx.masks("masks"),
                r,
                vec![
                    ("wear", wear_f.clone()),
                    ("deposit", dep_f.clone()),
                    ("flow", flow_f.clone()),
                ],
            )?;
            ctx.cancelled()?;
            ctx.set("height", height_f);
            ctx.set("flow", flow_f);
            ctx.set("flow_dir", dir);
            ctx.set("wear", wear_f);
            ctx.set("deposit", dep_f);
            ctx.set("sediment", field_of(FieldKind::Mask, r, sed)?);
            ctx.set("soil_flow", field_of(FieldKind::Mask, r, soil)?);
            ctx.set("masks", masks);
        }
        Variant::CutDeepen => {
            let masks = mask_set(
                ctx.masks("masks"),
                r,
                vec![("wear", wear_f.clone()), ("flow", flow_f.clone())],
            )?;
            ctx.cancelled()?;
            ctx.set("height", height_f);
            ctx.set("wear", wear_f);
            ctx.set("flow", flow_f);
            ctx.set("masks", masks);
        }
    }
    Ok(())
}

fn conformance_cfg(spec: &'static NodeSpec) -> ConformanceCfg {
    ConformanceCfg {
        size: 128,
        structural: Some(StructuralTest::stream_overlap("flow", STREAM_THRESHOLD)),
        ..ConformanceCfg::for_locality(spec.locality)
    }
}

/// Hydraulic Erosion.
pub struct HydraulicErosion;

impl Node for HydraulicErosion {
    fn spec(&self) -> &'static NodeSpec {
        &HYDRO_SPEC
    }
    fn halo_m(&self, _p: &Params, px: f64, _input: &str) -> f64 {
        halo_px(Variant::Hydraulic) as f64 * px
    }
    fn align_px(&self, _p: &Params) -> u32 {
        LEVELS[0]
    }
    fn conformance(&self) -> ConformanceCfg {
        conformance_cfg(&HYDRO_SPEC)
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx, Variant::Hydraulic)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx, Variant::Hydraulic)
    }
}

/// Cut Deepen.
pub struct CutDeepen;

impl Node for CutDeepen {
    fn spec(&self) -> &'static NodeSpec {
        &CUT_SPEC
    }
    fn halo_m(&self, _p: &Params, px: f64, _input: &str) -> f64 {
        halo_px(Variant::CutDeepen) as f64 * px
    }
    fn align_px(&self, _p: &Params) -> u32 {
        LEVELS[0]
    }
    fn conformance(&self) -> ConformanceCfg {
        conformance_cfg(&CUT_SPEC)
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx, Variant::CutDeepen)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx, Variant::CutDeepen)
    }
}
