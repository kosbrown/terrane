//! Stream-power erosion with deposition on hierarchical routing: the `prepare` of Hydraulic
//! Erosion and Cut Deepen (plan 2.5 item 3, plan 3.11).
//!
//! **Levels.** The solve starts at a base level of at most `base_res` pixels across the world
//! (512) and doubles the resolution up to the simulation resolution S. The base level is the
//! same world lattice for every S that halves down to it, and its random routing numbers
//! (Rho8) are keyed on base-level world cells, so the main drainage is the same network at
//! S = 1024 and S = 4096. Every finer level starts from its own input plus the upsampled change
//! of the level below, and inherits the receivers of the level below
//! (`ops::flow::routing::inherit`): its streams are refined only locally.
//!
//! **One iteration** (Braun and Willett 2013; deposition after Davy and Lague 2009 and Yuan et
//! al. 2019, explicit in the sediment flux):
//!
//! 1. Route: base level: labelled priority-flood plus the integer flat pass (no epsilon), then
//!    Rho8 receivers of the filled surface; finer levels: inherited receivers.
//! 2. Drainage area `A` (m^2, weighted by the rain mask) by the stack accumulation.
//! 3. Implicit stream power (`n = 1`), receivers first:
//!    `h_i' = (h_i + F h_r') / (1 + F)`, `F = K dt A^m / d` when `h_i > h_r'`. `K dt` is
//!    dimensionless for `m = 0.5`, so the law does not depend on the pixel size. Standing water
//!    (a cell more than 1 cm below the flood level) does not cut.
//! 4. Deposition, donors first: the sediment flux `Qs` (m^3) arriving from the donors; the
//!    cell keeps `G Qs / A` metres of it, then adds its own wear to the flux. In lakes of the
//!    flood (cells below the flood level before the step) everything arriving settles up to
//!    the lake level, spread over the whole bed of the lake in proportion to the depth
//!    ([`spread_in_lakes`]: the routing across a lake is a line, not a place where sand
//!    settles); elsewhere a deposit never rises above half the way to the lowest donor
//!    (no new pits). What reaches an outlet leaves the map.
//!
//! The drainage area reported for lake cells is one cell: routing across a flat lake runs in
//! parallel lines that are not channels (the flow mask and the tile phase use this area).
//!
//! After the iterations of each level, `thermal_iterations` steps of the one-layer talus
//! relaxation. Cut Deepen sets `G = 0` and runs two collapse steps after every iteration.
//!
//! **Hillslope creep** (HR4, [`solve_with`] and [`crate::creep`]): with a creep coefficient
//! `K > 0`, every iteration ends (after the deposition, before the collapse) with the explicit
//! steps of the nonlinear creep law of Roering et al. (1999) on the cells whose drainage area is
//! below the channel area; outlets (edge and sea) take what creeps into them. With `K = 0`
//! nothing of this runs and the result is the same bits as [`solve`].
//!
//! **Bedrock floor and painted outlets** (HR9, [`solve_ext`] and [`StreamExtra`]): with a
//! bedrock field, no step cuts a cell below its floor `min(bedrock, input)` (the bedrock never
//! lifts the ground): the stream-power step clamps `h' = max(h', floor)`, the start of every
//! finer level is clamped, the creep and the relaxation move nothing out of a cell at its
//! floor and clamp after every step. Deposits may cover the bedrock. With an outlet mask,
//! cells above [`OUTLET_THRESHOLD`] are outlets of the priority-flood and of the creep,
//! together with the grid edge and the sea. Without both the result is the same bits as
//! [`solve_with`].
//!
//! **Tectonic uplift** (HL4, [`StreamExtra::uplift`]): with an uplift mask every iteration
//! first raises each cell by `U dt` (the mask times [`Uplift::total_m`] divided by the number of
//! iterations of all levels), then routes and erodes. Together with step 3 this is the implicit
//! stream-power equation with uplift of Braun and Willett (2013, with `n = 1`):
//! `h_i' = (h_i + U dt + F h_r') / (1 + F)`; at steady state `U dt = F (h_i - h_r)`, the
//! slope-area relation `S = (U / K)^(1/n) A^(-m/n)` with `K = K dt / dt`. Outlets (the grid edge,
//! the sea and the painted outlets) are the base level and do not rise. The bedrock floor stays
//! where it was (uplifted ground above it is erodible). Users paint where land rises and the
//! ridges and valleys come out of the solve, as in the uplift-driven terrain of Cordonnier et
//! al. (2016) and Schott et al. (2023, ACM TOG 42(5)). Without the mask nothing of this runs and
//! the result is the same bits as before.
//!
//! **Random receivers per iteration** (HL5, [`StreamExtra::routing`] =
//! [`Routing::RandomPerIteration`]; after Schott, Paris, Fournier, Guerin and Galin 2023, ACM
//! TOG 42(5), "Large-scale terrain authoring through interactive erosion simulation"): in every
//! iteration but the last of a level, step 1 routes as usual and then every cell picks one
//! strictly lower neighbour of the filled surface at random, with the probability of the MFD
//! graph (`tan(slope)^p` times the contour length, Freeman 1991 and Quinn et al. 1991,
//! `p` = [`RANDOM_EXPONENT`]); flat cells and outlets keep their receiver. On a finer level the
//! choice is limited to the corridor of the inherited routing (the cell's own parent cell and
//! that cell's receiver): free choices there carve channels across the parent network, which
//! the inherited routing of the last iteration then reads as lakes. The drainage area of
//! one iteration is then that of a random single-flow graph whose expectation is the MFD
//! accumulation (each choice is independent of the area arriving at the cell), so over the
//! iterations the channels follow multiple-flow routing and lose the straight grid-aligned runs
//! of single-receiver routing. The random number of a cell is a hash of (seed, level, iteration,
//! world cell of the level's lattice, [`RandomKey`]): the level's lattice refines the base-level
//! lattice, so the number depends on the base-level world cell, the cell's place inside it, the
//! level and the iteration, never on the prepare region, the tile or the thread. The last
//! iteration of every level routes as [`Routing::Single`] (Rho8 at the base level, inherited
//! receivers above), so the receivers handed to the next level and to the outputs keep the
//! stable structure of plan 2.5 item 3. With [`Routing::Single`] (the default) nothing of this
//! runs and the result is the same bits as before.
//!
//! **Sequential by nature** (plan 2.9): the flood, the stack and both stack passes follow one
//! global order on the calling thread; routing, the relaxation and the resampling use
//! `ops::par`. The result does not depend on the thread count.

use crate::common::{
    D8_LEN, HARDNESS_RESISTANCE, RELAX_RATE, bedrock_on, clamp_to_floor, finite_copy, floor_of,
    relax_with_floor,
};
use crate::creep::{self, CreepCfg, CreepGrid};
use crate::talus;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::flow::priority_flood::{Grid, NONE, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{HashKey, MFD_EXPONENT, Receivers, Router, inherit, route};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::ops::{fmath, hash, par};
use terrane_core::region::Region;

/// Settings of the solve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamCfg {
    /// `K dt` per iteration (dimensionless for `m = 0.5`).
    pub kdt: f64,
    /// Area exponent `m`.
    pub m: f64,
    /// Deposition coefficient `G` (0: no deposition).
    pub deposition: f64,
    /// Iterations at the base level.
    pub iterations: u32,
    /// Iterations at every finer level.
    pub fine_iterations: u32,
    /// Rest slope (tan) of the relaxation after each level.
    pub talus: f64,
    /// Relaxation steps after each level.
    pub thermal_iterations: u32,
    /// Cut Deepen: two collapse steps at `talus` after every iteration.
    pub collapse: bool,
    /// Seed of the Rho8 numbers.
    pub seed: u64,
    /// Resolution of the base level (pixels across the world).
    pub base_res: u32,
    /// Simulation resolution S (pixels across the world) of the input grid.
    pub sim_res: u32,
    /// Cells at or below this height are outlets (the sea).
    pub sea_level: f32,
}

/// Inputs of the solve, all on the prepare region at S.
#[derive(Clone, Copy)]
pub struct StreamIn<'a> {
    pub height: &'a Field,
    pub hardness: Option<&'a Field>,
    pub rain: Option<&'a Field>,
    pub area: Option<&'a Field>,
    pub loose: Option<&'a Field>,
}

/// Mask value above which a cell of the outlet mask is an outlet (HR9).
pub const OUTLET_THRESHOLD: f32 = 0.5;

/// Optional extras of the solve (HR9), on the prepare region at S or any grid that covers it.
#[derive(Clone, Copy, Default)]
pub struct StreamExtra<'a> {
    /// Bedrock heights (m): no step cuts below `min(bedrock, input)`. Non-finite: no floor.
    pub bedrock: Option<&'a Field>,
    /// Outlet mask: cells above [`OUTLET_THRESHOLD`] are outlets.
    pub outlets: Option<&'a Field>,
    /// Tectonic uplift (HL4).
    pub uplift: Option<Uplift<'a>>,
    /// How each iteration picks the receivers (HL5).
    pub routing: Routing,
}

/// How the iterations of the solve pick the receiver of a cell (HL5; option names in
/// docs/names.md).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Routing {
    /// Single receiver: Rho8 at the base level, inherited receivers above (the result before
    /// HL5).
    #[default]
    Single,
    /// Random per iteration: every iteration but the last of a level picks one lower neighbour
    /// per cell at random, weighted like MFD routing.
    RandomPerIteration,
}

/// MFD exponent `p` of the random receiver choice (HL5): the usual exponent of Freeman (1991),
/// the same as the MFD accumulation of `ops::flow`, so the mean drainage area over the
/// iterations is that accumulation.
pub const RANDOM_EXPONENT: f64 = MFD_EXPONENT;

/// Hash salt of the random receivers (HL5); the level is added to it.
pub const RANDOM_RECEIVER_SALT: u32 = 0x524e_4452; // "RNDR"

/// Cells per chunk of the parallel random receiver choice.
const RANDOM_CHUNK: usize = 1 << 14;

/// The random numbers of one iteration of the random receiver choice (HL5): a hash of the seed,
/// the level, the iteration and the world cell of the level's lattice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RandomKey {
    pub seed: u64,
    /// World cell of grid cell (0, 0) on the level's lattice.
    pub origin: [i64; 2],
    /// Level above the base level (0 at the base).
    pub level: u32,
    /// Iteration within the level.
    pub iteration: u32,
}

impl RandomKey {
    /// The key of iteration `iteration` of level `level` on a grid covering `region`.
    pub fn for_region(seed: u64, region: &Region, level: u32, iteration: u32) -> Self {
        Self {
            seed,
            origin: region.world_px(),
            level,
            iteration,
        }
    }

    /// The random number in `[0, 1)` of grid cell `(x, y)`.
    pub fn u(&self, x: u32, y: u32) -> f64 {
        hash::hash_unit(
            self.seed,
            RANDOM_RECEIVER_SALT.wrapping_add(self.level),
            self.origin[0] + x as i64,
            self.origin[1] + y as i64,
            self.iteration,
        ) as f64
    }
}

/// MFD contour length of a cardinal neighbour in pixels (Quinn, Beven, Chevallier and Planchon
/// 1991), as in `ops::flow::routing`.
const CONTOUR_CARDINAL: f64 = 0.5;

/// MFD contour length of a diagonal neighbour in pixels (Quinn et al. 1991).
const CONTOUR_DIAGONAL: f64 = std::f64::consts::SQRT_2 / 4.0;

/// Random receivers of the filled surface `filled` (HL5). A cell with strictly lower neighbours
/// that `allowed(cell, neighbour)` admits takes one of them at random, neighbour `k` with the
/// probability `w_k / sum w`, `w_k = tan_k^p L_k` (the MFD weights of Freeman 1991 with the
/// contour lengths `L` of Quinn et al. 1991, `p` = [`RANDOM_EXPONENT`]), using the number
/// `key.u` of the cell. Every other cell keeps its receiver in `fallback` (outlets and flats).
/// Every random receiver is strictly lower, and the fallback has no cycle on a flat, so the
/// graph has no cycle. Parallel per chunk of cells; the result does not depend on the thread
/// count.
pub fn random_receivers(
    filled: &[f32],
    fallback: &Receivers,
    allowed: &(impl Fn(u32, u32) -> bool + Sync),
    key: RandomKey,
) -> Receivers {
    let grid = fallback.grid;
    let chunks = par::map_chunks(grid.len(), RANDOM_CHUNK, |r| {
        r.map(|i| {
            let c = i as u32;
            let own = fallback.recv[i];
            if own == NONE {
                return NONE;
            }
            let (x, y) = grid.xy(c);
            pick_lower(filled, grid, c, allowed, key.u(x, y)).unwrap_or(own)
        })
        .collect::<Vec<u32>>()
    });
    Receivers {
        grid,
        recv: chunks.concat(),
    }
}

/// The strictly lower neighbour of cell `c` that the number `u` in `[0, 1)` picks from the MFD
/// weights of the allowed lower neighbours ([`random_receivers`]); `None` without one.
fn pick_lower(
    filled: &[f32],
    grid: Grid,
    c: u32,
    allowed: &impl Fn(u32, u32) -> bool,
    u: f64,
) -> Option<u32> {
    let zc = filled[c as usize] as f64;
    let mut cand = [(NONE, 0.0f64); 8];
    let mut m = 0usize;
    let mut sum = 0.0f64;
    for (k, &len) in D8_LEN.iter().enumerate() {
        let Some(nb) = grid.neighbour(c, k) else {
            continue;
        };
        let dz = zc - filled[nb as usize] as f64;
        if dz <= 0.0 || !allowed(c, nb) {
            continue;
        }
        let contour = if len > 1.0 {
            CONTOUR_DIAGONAL
        } else {
            CONTOUR_CARDINAL
        };
        let w = fmath::powf64(dz / len, RANDOM_EXPONENT) * contour;
        cand[m] = (nb, w);
        m += 1;
        sum += w;
    }
    if m == 0 || !(sum > 0.0 && sum.is_finite()) {
        return None;
    }
    let target = u * sum;
    let mut cum = 0.0f64;
    for &(nb, w) in &cand[..m] {
        cum += w;
        if target < cum {
            return Some(nb);
        }
    }
    Some(cand[m - 1].0)
}

/// Tectonic uplift of the solve (HL4).
#[derive(Clone, Copy)]
pub struct Uplift<'a> {
    /// Where the land rises (0..1), on any grid that covers the prepare region.
    pub mask: &'a Field,
    /// Uplift over the whole solve (m) where the mask is 1: the uplift rate times the duration.
    pub total_m: f64,
}

/// Result of the solve on the prepare region.
#[derive(Clone, Debug)]
pub struct StreamOut {
    pub region: Region,
    pub height: Vec<f32>,
    /// Natural log of the drainage area in m^2.
    pub ln_area: Vec<f32>,
    /// Unit vector (east, north) to the receiver; 0 at outlets.
    pub dir: Vec<[f32; 2]>,
    /// Sediment flux leaving each cell in the last iteration (m^3).
    pub sediment: Vec<f64>,
    /// Material moved by the relaxation (m).
    pub soil: Vec<f32>,
    /// Sediment that left through outlets over all iterations (m^3).
    pub exported: f64,
    /// Soil that crept into outlets over all iterations (m^3; 0 without creep).
    pub creep_exported: f64,
    /// True when the creep ran with fewer steps than its coefficient asks (see
    /// [`crate::creep::CreepPlan::saturated`]).
    pub creep_saturated: bool,
    /// Uplift over the whole solve (m) per cell; `None` without uplift (HL4).
    pub uplift: Option<Vec<f32>>,
    /// Number of levels.
    pub levels: u32,
}

/// The factor between the base level and S: the largest power of two `f <= 64` with
/// `sim_res / f >= base_res` not exceeded by more than a factor 2.
pub fn base_factor(sim_res: u32, base_res: u32) -> u32 {
    let mut f = 1u32;
    while f < 64 && sim_res / f > base_res.max(1) {
        f *= 2;
    }
    f
}

/// The base region: the cells of the coarse grid (pixel size `p.px * f`) that lie wholly
/// inside `p`.
pub fn inner_coarse(p: &Region, f: u32) -> Region {
    let fi = f.max(1) as i64;
    let [ix, iy] = p.world_px();
    let x0 = -((-ix).div_euclid(fi));
    let y0 = -((-iy).div_euclid(fi));
    let x1 = (ix + p.w as i64).div_euclid(fi);
    let y1 = (iy + p.h as i64).div_euclid(fi);
    Region::on_grid(
        p.px * fi as f64,
        x0,
        y0,
        (x1 - x0).max(1) as u32,
        (y1 - y0).max(1) as u32,
    )
}

fn values_on(f: &Field, r: Region) -> Vec<f32> {
    finite_copy(&resample(f, r, Filter::Area))
}

/// Bedrock values on a level region (area average, as the input); non-finite: no floor.
fn bedrock_on_area(f: &Field, r: Region) -> Vec<f32> {
    bedrock_on(&resample(f, r, Filter::Area), r)
}

fn mask_or(f: Option<&Field>, r: Region, d: f32) -> Vec<f32> {
    match f {
        Some(f) => values_on(f, r).iter().map(|v| v.clamp(0.0, 1.0)).collect(),
        None => vec![d; r.pixel_count() as usize],
    }
}

/// Water depth (m) of a filled depression from which a cell counts as a lake.
const LAKE_DEPTH: f32 = 0.01;

/// One level's working data.
struct Level {
    region: Region,
    input: Vec<f32>,
    h: Vec<f32>,
    recv: Receivers,
    soil: Vec<f32>,
    /// Uplift so far (m) per cell; empty without uplift (HL4).
    uplift: Vec<f32>,
}

/// Run the solve. `cancel(progress)` is called before every iteration and between its steps
/// (route, drainage area, stream power, deposition, collapse), so a cancel stops within one step.
pub fn solve(
    inp: &StreamIn,
    cfg: &StreamCfg,
    cancel: &mut dyn FnMut(f32) -> Result<(), NodeError>,
) -> Result<StreamOut, NodeError> {
    solve_with(inp, cfg, &CreepCfg::OFF, cancel)
}

/// Soil creep above a floor: [`creep::run`] step by step, where a cell at its floor (bare
/// rock) neither gives nor takes soil, and `h = max(h, floor)` after every step.
#[allow(clippy::too_many_arguments)]
fn creep_floored(
    g: CreepGrid,
    h: &mut [f32],
    hill: &[bool],
    fixed: &[bool],
    area: &[f32],
    cfg: &CreepCfg,
    floor: &[f32],
    mut cancel: impl FnMut() -> Result<(), NodeError>,
) -> Result<f64, NodeError> {
    let plan = cfg.plan(g.px);
    if plan.steps == 0 || plan.c0 <= 0.0 {
        return Ok(0.0);
    }
    let mut hd: Vec<f64> = h.iter().map(|v| *v as f64).collect();
    let mut exported = 0.0;
    for _ in 0..plan.steps {
        cancel()?;
        let wt: Vec<f32> = (0..hd.len())
            .map(|i| {
                if hd[i] > floor[i] as f64 {
                    area[i]
                } else {
                    0.0
                }
            })
            .collect();
        let (n, e) = creep::step(g, &hd, hill, fixed, Some(&wt), plan.c0, cfg.critical)?;
        hd = n;
        for (v, f) in hd.iter_mut().zip(floor) {
            let f = *f as f64;
            if *v < f {
                *v = f;
            }
        }
        exported += e;
    }
    for (o, v) in h.iter_mut().zip(&hd) {
        *o = *v as f32;
    }
    Ok(exported)
}

/// [`solve`] with nonlinear hillslope creep between the channels (`creep`; off with `K = 0`).
/// `cancel` is also asked before every creep step.
pub fn solve_with(
    inp: &StreamIn,
    cfg: &StreamCfg,
    creep_cfg: &CreepCfg,
    cancel: &mut dyn FnMut(f32) -> Result<(), NodeError>,
) -> Result<StreamOut, NodeError> {
    solve_ext(inp, cfg, creep_cfg, &StreamExtra::default(), cancel)
}

/// [`solve_with`] with a bedrock floor and painted outlets (HR9, [`StreamExtra`]).
pub fn solve_ext(
    inp: &StreamIn,
    cfg: &StreamCfg,
    creep_cfg: &CreepCfg,
    extra: &StreamExtra,
    cancel: &mut dyn FnMut(f32) -> Result<(), NodeError>,
) -> Result<StreamOut, NodeError> {
    let (base, k) = base_level(&inp.height.region, cfg);
    let eroding_iterations = cfg.iterations + k * cfg.fine_iterations;
    let solver = Solver {
        inp: *inp,
        cfg: *cfg,
        creep: *creep_cfg,
        extra: *extra,
        uplift_per_iteration: extra
            .uplift
            .map_or(0.0, |u| u.total_m / eroding_iterations.max(1) as f64),
    };
    let mut run = Run {
        cancel,
        done: 0,
        total: (cfg.iterations + k * cfg.fine_iterations).max(1) as f32,
        exported: 0.0,
        creep_exported: 0.0,
        creep_saturated: false,
        sediment: Vec::new(),
        last_area: Vec::new(),
    };
    let mut prev: Option<Level> = None;
    for l in 0..=k {
        prev = Some(solver.run_level(base.refine(1 << l), l, prev.as_ref(), &mut run)?);
    }
    let fin = prev.ok_or_else(|| NodeError::Failed("stream: no level".into()))?;
    paste_finest(inp.height, &fin, run, k + 1)
}

/// Share of the way to the lowest donor up to which a deposit outside a lake may rise, so a
/// deposit never makes a new pit.
const DEPOSIT_DONOR_SHARE: f64 = 0.5;

/// Loose-layer depth (m) at which the erodibility boost of the loose layer is full.
const LOOSE_SATURATION_M: f32 = 10.0;

/// Erodibility gain of a full loose layer: `K dt` grows up to `1 + LOOSE_BOOST` times.
const LOOSE_BOOST: f64 = 2.0;

/// Collapse steps after every iteration of Cut Deepen.
const COLLAPSE_STEPS: u32 = 2;

/// Smallest drainage area (m^2) before the logarithm of the `ln_area` output.
const MIN_AREA_M2: f64 = 1e-6;

/// The settings and inputs of one solve.
struct Solver<'a> {
    inp: StreamIn<'a>,
    cfg: StreamCfg,
    creep: CreepCfg,
    extra: StreamExtra<'a>,
    /// Uplift `U dt` (m) of one iteration where the uplift mask is 1 (HL4).
    uplift_per_iteration: f64,
}

/// The running state of the solve over all levels: the progress, the cancel check and the
/// results that are not per level.
struct Run<'c> {
    cancel: &'c mut dyn FnMut(f32) -> Result<(), NodeError>,
    /// Iterations started so far, out of `total`.
    done: u32,
    total: f32,
    /// Sediment that left through outlets (m^3).
    exported: f64,
    /// Soil that crept into outlets (m^3).
    creep_exported: f64,
    creep_saturated: bool,
    /// Sediment flux of the last iteration (m^3).
    sediment: Vec<f64>,
    /// Drainage area of the last iteration (m^2), one cell in lakes.
    last_area: Vec<f32>,
}

impl Run<'_> {
    /// Report the progress and ask the caller whether to stop.
    fn check(&mut self) -> Result<(), NodeError> {
        (self.cancel)(self.done as f32 / self.total)
    }
}

/// The fixed inputs of one level, on the level region.
struct LevelInputs {
    region: Region,
    grid: Grid,
    input: Vec<f32>,
    /// Bedrock floor `min(bedrock, input)` (HR9).
    floor: Option<Vec<f32>>,
    /// Erodibility mask (the Area input).
    area: Vec<f32>,
    /// `K dt` per cell.
    kdt: Vec<f64>,
    /// Weight of the drainage area: rain times the cell area (m^2).
    weight: Vec<f32>,
    /// Outlets of the routing besides the grid edge: the sea and the painted outlets.
    sea: Vec<bool>,
    /// Outlets of the creep: the grid edge and `sea` (empty when the creep is off).
    creep_fixed: Vec<bool>,
    /// Uplift `U dt` (m) of one iteration per cell, 0 at outlets; `None` without uplift (HL4).
    uplift: Option<Vec<f32>>,
    key: HashKey,
}

impl LevelInputs {
    fn cell_area(&self) -> f64 {
        self.region.px * self.region.px
    }

    fn outlets(&self) -> Outlets<'_> {
        Outlets::edges_and_mask(&self.sea)
    }

    fn floor(&self) -> Option<&[f32]> {
        self.floor.as_deref()
    }
}

/// The routing of one iteration: receivers, their stack, the filled surface and the
/// drainage area.
struct Flow<'a> {
    recv: &'a Receivers,
    stack: Vec<u32>,
    filled: &'a [f32],
    acc: Vec<f32>,
}

/// The base region and the number of finer levels above it. With a base smaller than 4 cells
/// across, the solve runs on the prepare region alone.
fn base_level(p: &Region, cfg: &StreamCfg) -> (Region, u32) {
    let f = base_factor(cfg.sim_res, cfg.base_res);
    let base = inner_coarse(p, f);
    if base.w < 4 || base.h < 4 {
        (*p, 0)
    } else {
        (base, f.trailing_zeros())
    }
}

impl Solver<'_> {
    /// One level: the iterations, then the relaxation.
    fn run_level(
        &self,
        region: Region,
        l: u32,
        prev: Option<&Level>,
        run: &mut Run,
    ) -> Result<Level, NodeError> {
        let lv = self.level_inputs(region, l)?;
        let mut h = level_start(prev, &lv.input, region)?;
        // the upsampled change never starts below the floor (HR9)
        if let Some(fl) = lv.floor() {
            clamp_to_floor(&mut h, fl);
        }
        let mut recv = Receivers {
            grid: lv.grid,
            recv: vec![NONE; lv.grid.len()],
        };
        let mut soil = level_soil(prev, region)?;
        let mut uplifted = if lv.uplift.is_some() {
            level_uplift(prev, region)?
        } else {
            Vec::new()
        };
        run.creep_saturated |= self.creep.is_on() && self.creep.plan(region.px).saturated;
        let iters = if l == 0 {
            self.cfg.iterations
        } else {
            self.cfg.fine_iterations
        };
        for it in 0..iters.max(1) {
            run.check()?;
            run.done += 1;
            if it < iters
                && let Some(u) = &lv.uplift
            {
                uplift_step(&mut h, &mut uplifted, u);
            }
            let filled;
            (recv, filled) = if self.random_iteration(it, iters) {
                let key = RandomKey::for_region(self.cfg.seed, &region, l, it);
                random_route_step(prev, &h, &lv, key)?
            } else {
                route_step(prev, &h, &lv)?
            };
            if it >= iters {
                break;
            }
            h = self.erode_iteration(&lv, &recv, &filled, &h, &mut soil, run)?;
        }
        if self.cfg.thermal_iterations > 0 {
            h = relax_with_floor(
                talus::Grid::of(region),
                &h,
                self.cfg.talus,
                RELAX_RATE,
                None,
                self.cfg.thermal_iterations,
                lv.floor(),
                Some(&mut soil),
                |_| run.check(),
            )?;
        }
        Ok(Level {
            region,
            input: lv.input,
            h,
            recv,
            soil,
            uplift: uplifted,
        })
    }

    /// True when iteration `it` of a level with `iters` iterations routes at random (HL5):
    /// with [`Routing::RandomPerIteration`], every iteration but the last.
    fn random_iteration(&self, it: u32, iters: u32) -> bool {
        self.extra.routing == Routing::RandomPerIteration && it + 1 < iters
    }

    fn level_inputs(&self, region: Region, l: u32) -> Result<LevelInputs, NodeError> {
        let grid = Grid::of(&region)?;
        let n = grid.len();
        let cell = region.px * region.px;
        let input = values_on(self.inp.height, region);
        let floor = self
            .extra
            .bedrock
            .map(|b| floor_of(&bedrock_on_area(b, region), &input));
        let hard = mask_or(self.inp.hardness, region, 0.0);
        let rain = mask_or(self.inp.rain, region, 1.0);
        let area = mask_or(self.inp.area, region, 1.0);
        let loose: Vec<f32> = match self.inp.loose {
            Some(f) => values_on(f, region).iter().map(|v| v.max(0.0)).collect(),
            None => vec![0.0; n],
        };
        let kdt = erodibility(self.cfg.kdt, &hard, &area, &loose);
        let weight: Vec<f32> = rain.iter().map(|r| (*r as f64 * cell) as f32).collect();
        let mut sea: Vec<bool> = input.iter().map(|v| *v <= self.cfg.sea_level).collect();
        if let Some(o) = self.extra.outlets {
            // painted outlets (HR9) join the sea
            for (s, v) in sea.iter_mut().zip(values_on(o, region)) {
                *s |= v > OUTLET_THRESHOLD;
            }
        }
        let creep_fixed = if self.creep.is_on() {
            edge_or(&sea, grid.w as usize, grid.h as usize)
        } else {
            Vec::new()
        };
        let uplift = self.extra.uplift.map(|u| {
            let fixed = edge_or(&sea, grid.w as usize, grid.h as usize);
            uplift_rates(
                &mask_or(Some(u.mask), region, 0.0),
                &fixed,
                self.uplift_per_iteration,
            )
        });
        Ok(LevelInputs {
            region,
            grid,
            input,
            floor,
            area,
            kdt,
            weight,
            sea,
            creep_fixed,
            uplift,
            key: HashKey::for_region(self.cfg.seed, &region, 1 << l),
        })
    }

    /// Steps 2 to 5 of one iteration, then the collapse of Cut Deepen. Returns the new heights.
    fn erode_iteration(
        &self,
        lv: &LevelInputs,
        recv: &Receivers,
        filled: &[f32],
        h: &[f32],
        soil: &mut [f32],
        run: &mut Run,
    ) -> Result<Vec<f32>, NodeError> {
        run.check()?;
        // 2. drainage area
        let stack = recv.stack()?;
        let acc = recv.accumulate(&stack, Some(&lv.weight))?;
        let flow = Flow {
            recv,
            stack,
            filled,
            acc,
        };
        run.check()?;
        let mut hn = stream_power_step(lv, &flow, h, self.cfg.m);
        run.check()?;
        let sediment = deposition_step(lv, &flow, h, &mut hn, self.cfg.deposition, run);
        // 5. nonlinear hillslope creep between the channels (HR4)
        if self.creep.is_on() {
            let hill: Vec<bool> = flow
                .acc
                .iter()
                .map(|a| (*a as f64) < self.creep.channel_area)
                .collect();
            let exported = creep_with_floor(
                CreepGrid::of(lv.region),
                &mut hn,
                &hill,
                &lv.creep_fixed,
                &lv.area,
                &self.creep,
                lv.floor(),
                || run.check(),
            )?;
            run.creep_exported += exported;
        }
        let mut acc = flow.acc;
        clamp_lake_area(&mut acc, filled, h, lv.cell_area());
        if self.cfg.collapse {
            run.check()?;
            hn = relax_with_floor(
                talus::Grid::of(lv.region),
                &hn,
                self.cfg.talus,
                RELAX_RATE,
                Some(&lv.area),
                COLLAPSE_STEPS,
                lv.floor(),
                Some(soil),
                |_| run.check(),
            )?;
        }
        run.sediment = sediment;
        run.last_area = acc;
        Ok(hn)
    }
}

/// The start heights of a level: its own input plus the upsampled change of the level below.
fn level_start(prev: Option<&Level>, input: &[f32], region: Region) -> Result<Vec<f32>, NodeError> {
    let Some(pl) = prev else {
        return Ok(input.to_vec());
    };
    let d: Vec<f32> = pl.h.iter().zip(&pl.input).map(|(a, b)| a - b).collect();
    let df = Field::from_vec(FieldKind::Scalar, pl.region, 1, &d)?;
    let up = resample(&df, region, Filter::CatmullRom);
    Ok(input.iter().zip(up.data()).map(|(a, b)| a + b).collect())
}

/// The relaxed material of the level below, on this level.
fn level_soil(prev: Option<&Level>, region: Region) -> Result<Vec<f32>, NodeError> {
    let Some(pl) = prev else {
        return Ok(vec![0.0f32; region.pixel_count() as usize]);
    };
    let sf = Field::from_vec(FieldKind::Scalar, pl.region, 1, &pl.soil)?;
    Ok(finite_copy(&resample(&sf, region, Filter::Bilinear)))
}

/// The uplift of the levels below so far, on this level (bilinear: the mask is 0..1 and a
/// cubic would overshoot); zero on the base level.
fn level_uplift(prev: Option<&Level>, region: Region) -> Result<Vec<f32>, NodeError> {
    match prev {
        None => Ok(vec![0.0f32; region.pixel_count() as usize]),
        Some(pl) => {
            let uf = Field::from_vec(FieldKind::Scalar, pl.region, 1, &pl.uplift)?;
            Ok(finite_copy(&resample(&uf, region, Filter::Bilinear)))
        }
    }
}

/// Uplift `U dt` (m) of one iteration per cell: `per_iteration` times the mask, 0 on the
/// outlets `fixed` (the base level does not rise).
fn uplift_rates(mask: &[f32], fixed: &[bool], per_iteration: f64) -> Vec<f32> {
    mask.iter()
        .zip(fixed)
        .map(|(m, f)| {
            if *f {
                0.0
            } else {
                (*m as f64 * per_iteration) as f32
            }
        })
        .collect()
}

/// The uplift of one iteration (HL4): raises `h` by `u` and adds it to the running total
/// `uplifted` (when that is kept).
fn uplift_step(h: &mut [f32], uplifted: &mut [f32], u: &[f32]) {
    for (v, d) in h.iter_mut().zip(u) {
        *v += *d;
    }
    for (t, d) in uplifted.iter_mut().zip(u) {
        *t += *d;
    }
}

/// `K dt` per cell: the hardness resists, the erodibility mask scales and a loose layer
/// boosts.
fn erodibility(kdt: f64, hard: &[f32], area: &[f32], loose: &[f32]) -> Vec<f64> {
    (0..hard.len())
        .map(|i| {
            let ls = fmath::saturate(loose[i] / LOOSE_SATURATION_M) as f64;
            kdt.max(0.0)
                * (1.0 - HARDNESS_RESISTANCE * hard[i] as f64)
                * area[i] as f64
                * (1.0 + LOOSE_BOOST * ls)
        })
        .collect()
}

/// True on the grid edge of a `w x h` grid and where `mask` is set.
fn edge_or(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    (0..mask.len())
        .map(|i| {
            let (x, y) = (i % w, i / w);
            mask[i] || x == 0 || y == 0 || x + 1 == w || y + 1 == h
        })
        .collect()
}

/// True when a cell lies more than [`LAKE_DEPTH`] below the flood level `filled`.
fn is_lake(filled: f32, h: f32) -> bool {
    filled > h + LAKE_DEPTH
}

/// Step 1: route. The base level floods and routes; a finer level inherits the receivers of
/// the level below. Returns the receivers and the filled surface.
fn route_step(
    prev: Option<&Level>,
    h: &[f32],
    lv: &LevelInputs,
) -> Result<(Receivers, Vec<f32>), NodeError> {
    let outlets = lv.outlets();
    let router = Router::Rho8(lv.key);
    match prev {
        None => {
            let fl = priority_flood(h, lv.grid, &outlets)?;
            let recv = route(&fl.filled, lv.grid, &outlets, &router)?.0;
            Ok((recv, fl.filled))
        }
        Some(pl) => {
            let inh = inherit(h, &lv.region, &outlets, &pl.recv, &pl.region, &router)?;
            Ok((inh.receivers, inh.flood.filled))
        }
    }
}

/// Step 1 with random receivers (HL5). The base level floods the heights, routes the flats
/// (Rho8) and lets every cell pick a lower neighbour at random; a finer level runs the
/// inherited routing of [`route_step`] and lets every cell pick at random among the lower
/// neighbours that the inheritance allows (its own parent cell and that cell's receiver), so
/// the random channels stay in the corridor of the parent network that the last iteration
/// inherits. Returns the receivers and the filled surface.
fn random_route_step(
    prev: Option<&Level>,
    h: &[f32],
    lv: &LevelInputs,
    key: RandomKey,
) -> Result<(Receivers, Vec<f32>), NodeError> {
    let (fallback, filled) = route_step(prev, h, lv)?;
    let recv = match prev {
        None => random_receivers(&filled, &fallback, &|_, _| true, key),
        Some(pl) => {
            let corridor = Corridor::new(lv.grid, pl)?;
            random_receivers(&filled, &fallback, &|c, n| corridor.allows(c, n), key)
        }
    };
    Ok((recv, filled))
}

/// The corridor of hierarchical routing (`ops::flow::routing::inherit`): a cell of a finer level
/// may drain only into a cell of its own parent cell or of that parent cell's receiver.
struct Corridor<'a> {
    grid: Grid,
    parent: &'a Receivers,
    factor: u32,
}

impl<'a> Corridor<'a> {
    /// The corridor of a level on `grid` whose parent level is `pl`.
    fn new(grid: Grid, pl: &'a Level) -> Result<Self, NodeError> {
        let factor = grid.w / pl.recv.grid.w.max(1);
        if factor == 0 || pl.recv.grid.w * factor != grid.w || pl.recv.grid.h * factor != grid.h {
            return Err(NodeError::Contract(
                "stream: a level is not its parent refined".into(),
            ));
        }
        Ok(Self {
            grid,
            parent: &pl.recv,
            factor,
        })
    }

    /// The parent cell of cell `i`.
    fn block(&self, i: u32) -> u32 {
        let (x, y) = self.grid.xy(i);
        self.parent.grid.index(x / self.factor, y / self.factor)
    }

    /// True when cell `c` may drain into cell `n`.
    fn allows(&self, c: u32, n: u32) -> bool {
        let (bc, bn) = (self.block(c), self.block(n));
        bc == bn || self.parent.recv[bc as usize] == bn
    }
}

/// Step 3: implicit stream power, receivers first. Returns the new heights.
fn stream_power_step(lv: &LevelInputs, flow: &Flow, h: &[f32], m: f64) -> Vec<f32> {
    let px = lv.region.px;
    let mut hn = h.to_vec();
    for &c in &flow.stack {
        let c = c as usize;
        let r = flow.recv.recv[c];
        if r == NONE {
            continue;
        }
        let hc = h[c] as f64;
        let hr = hn[r as usize] as f64;
        // standing water in a lake does not cut
        if hc <= hr || lv.kdt[c] <= 0.0 || is_lake(flow.filled[c], h[c]) {
            continue;
        }
        let kdir = lv.grid.direction(c as u32, r).unwrap_or(0);
        let d = px * D8_LEN[kdir];
        let a = flow.acc[c].max(0.0) as f64;
        let am = if m == 0.5 {
            a.sqrt()
        } else {
            fmath::powf64(a, m)
        };
        let fk = lv.kdt[c] * am / d;
        hn[c] = ((hc + fk * hr) / (1.0 + fk)) as f32;
        if let Some(fl) = lv.floor() {
            // no cut below the bedrock (HR9)
            hn[c] = hn[c].max(fl[c]);
        }
    }
    hn
}

/// Step 4: deposition, donors first. Raises `hn` by the deposits, adds what reaches an outlet
/// to `run.exported` and returns the sediment flux leaving each cell (m^3).
fn deposition_step(
    lv: &LevelInputs,
    flow: &Flow,
    h: &[f32],
    hn: &mut [f32],
    deposition: f64,
    run: &mut Run,
) -> Vec<f64> {
    let n = h.len();
    let cell = lv.cell_area();
    let mut qs_in = vec![0.0f64; n];
    let mut sed = vec![0.0f64; n];
    let mut in_lakes = vec![0.0f32; n];
    for &c in flow.stack.iter().rev() {
        let c = c as usize;
        let e = (h[c] - hn[c]).max(0.0) as f64;
        // only the arriving sediment settles here; the cell's own wear leaves
        let mut qs = qs_in[c];
        if deposition > 0.0 && qs > 0.0 && lv.area[c] > 0.0 {
            let dep = deposit_at(lv, flow, c, h, hn, qs, deposition);
            hn[c] += dep as f32;
            if is_lake(flow.filled[c], h[c]) {
                in_lakes[c] = dep as f32;
            }
            qs = (qs - dep * cell).max(0.0);
        }
        qs += e * cell;
        sed[c] = qs;
        let r = flow.recv.recv[c];
        if r == NONE {
            run.exported += qs;
        } else {
            qs_in[r as usize] += qs;
        }
    }
    spread_in_lakes(lv, flow.filled, h, hn, &in_lakes);
    sed
}

/// Spread the deposits `dep` (m) of the lake cells over the bed of their lake: each cell takes
/// the same share of its water depth, times the area mask. So the lake keeps its volume of
/// sediment, its shore and the shape of its bed. Without this the sediment fills only the line
/// that the routing takes across the lake, and that line stands as a wall in the water.
fn spread_in_lakes(lv: &LevelInputs, filled: &[f32], h: &[f32], hn: &mut [f32], dep: &[f32]) {
    let mut seen = vec![false; h.len()];
    let mut lake: Vec<u32> = Vec::new();
    for start in 0..h.len() {
        if dep[start] <= 0.0 || seen[start] {
            continue;
        }
        lake.clear();
        lake.push(start as u32);
        seen[start] = true;
        let mut next = 0;
        while let Some(&c) = lake.get(next) {
            next += 1;
            for k in 0..8 {
                let Some(j) = lv.grid.neighbour(c, k) else {
                    continue;
                };
                let i = j as usize;
                let same_level = (filled[i] - filled[c as usize]).abs() < LAKE_DEPTH;
                if !seen[i] && same_level && is_lake(filled[i], h[i]) {
                    seen[i] = true;
                    lake.push(j);
                }
            }
        }
        let mut volume = 0.0_f64;
        for &c in &lake {
            hn[c as usize] -= dep[c as usize];
            volume += f64::from(dep[c as usize]);
        }
        let share = lake_share(lv, filled, hn, &lake, volume);
        for &c in &lake {
            let c = c as usize;
            let part = (share * f64::from(lv.area[c])).min(1.0);
            hn[c] += (part * room_at(lv, filled, hn, c)) as f32;
        }
    }
}

/// The share of its water depth that a cell of `lake` with the area mask 1 takes, so that the
/// lake takes `volume` (the sum of the deposits, m). A cell with the mask `a` takes `a` times
/// that share, at most its whole depth: a soft mask fades out in the lake too. What the full
/// cells cannot take goes to the others, so the share can be above 1.
fn lake_share(lv: &LevelInputs, filled: &[f32], hn: &[f32], lake: &[u32], volume: f64) -> f64 {
    let mut share = 0.0_f64;
    loop {
        // the cells that are full with this share stay full with every larger one
        let (mut full, mut open) = (0.0_f64, 0.0_f64);
        for &c in lake {
            let c = c as usize;
            let (a, room) = (f64::from(lv.area[c]), room_at(lv, filled, hn, c));
            if share * a >= 1.0 {
                full += room;
            } else {
                open += a * room;
            }
        }
        if open <= 0.0 {
            return share;
        }
        let next = (volume - full) / open;
        if next <= share {
            return share;
        }
        share = next;
    }
}

/// The depth (m) that sediment can fill at the lake cell `c`: 0 outside the area mask.
fn room_at(lv: &LevelInputs, filled: &[f32], hn: &[f32], c: usize) -> f64 {
    if lv.area[c] > 0.0 {
        f64::from(filled[c] - hn[c]).max(0.0)
    } else {
        0.0
    }
}

/// The deposit (m) that settles at cell `c` from the arriving flux `qs` (m^3): all of it in a
/// lake, up to the lake level; elsewhere `G Qs / A`, at most [`DEPOSIT_DONOR_SHARE`] of the
/// way to the lowest donor.
fn deposit_at(
    lv: &LevelInputs,
    flow: &Flow,
    c: usize,
    h: &[f32],
    hn: &[f32],
    qs: f64,
    deposition: f64,
) -> f64 {
    let cell = lv.cell_area();
    let lake = is_lake(flow.filled[c], h[c]);
    let cap = if lake {
        (flow.filled[c] - hn[c]) as f64
    } else {
        donor_cap(lv, flow, c, hn)
    };
    let frac = if lake {
        1.0
    } else {
        (deposition * lv.area[c] as f64 * cell / (flow.acc[c] as f64).max(cell)).min(1.0)
    };
    (frac * qs / cell).min(cap).max(0.0)
}

/// The highest deposit (m) at cell `c` outside a lake: [`DEPOSIT_DONOR_SHARE`] of the way up
/// to its lowest donor; 0 without donors.
fn donor_cap(lv: &LevelInputs, flow: &Flow, c: usize, hn: &[f32]) -> f64 {
    let mut md = f32::INFINITY;
    for k in 0..8 {
        if let Some(j) = lv.grid.neighbour(c as u32, k)
            && flow.recv.recv[j as usize] == c as u32
        {
            md = md.min(hn[j as usize]);
        }
    }
    if md.is_finite() {
        ((md - hn[c]) as f64 * DEPOSIT_DONOR_SHARE).max(0.0)
    } else {
        0.0
    }
}

/// Lakes route in parallel lines that carry no channel downstream: their drainage area is one
/// cell (`cell` m^2).
fn clamp_lake_area(acc: &mut [f32], filled: &[f32], h: &[f32], cell: f64) {
    for (c, a) in acc.iter_mut().enumerate() {
        if is_lake(filled[c], h[c]) {
            *a = a.min(cell as f32);
        }
    }
}

/// [`creep::run`] without a floor, [`creep_floored`] with one.
#[allow(clippy::too_many_arguments)]
fn creep_with_floor(
    g: CreepGrid,
    h: &mut [f32],
    hill: &[bool],
    fixed: &[bool],
    area: &[f32],
    cfg: &CreepCfg,
    floor: Option<&[f32]>,
    cancel: impl FnMut() -> Result<(), NodeError>,
) -> Result<f64, NodeError> {
    match floor {
        None => creep::run(g, h, hill, fixed, Some(area), cfg, cancel),
        Some(fl) => creep_floored(g, h, hill, fixed, area, cfg, fl, cancel),
    }
}

/// The finest level onto the prepare region (the region of `height_in`); unchanged outside
/// the finest level.
fn paste_finest(
    height_in: &Field,
    fin: &Level,
    run: Run,
    levels: u32,
) -> Result<StreamOut, NodeError> {
    let p = height_in.region;
    let n = p.pixel_count() as usize;
    let mut height = finite_copy(height_in);
    let mut ln_area = vec![fmath::ln64(p.px * p.px) as f32; n];
    let mut dir = vec![[0.0f32; 2]; n];
    let mut sed_out = vec![0.0f64; n];
    let mut soil = vec![0.0f32; n];
    let mut uplift = (!fin.uplift.is_empty()).then(|| vec![0.0f32; n]);
    let [ox, oy] = p.offset_of(&fin.region).ok_or_else(|| {
        NodeError::Contract("stream: the finest level is not inside the prepare region".into())
    })?;
    let fw = fin.region.w as usize;
    let grid = fin.recv.grid;
    for (i, hv) in fin.h.iter().enumerate() {
        let (x, y) = (i % fw, i / fw);
        let o = (oy as usize + y) * p.w as usize + ox as usize + x;
        height[o] = *hv;
        if let Some(a) = run.last_area.get(i) {
            ln_area[o] = fmath::ln64((*a as f64).max(MIN_AREA_M2)) as f32;
        }
        if let Some(s) = run.sediment.get(i) {
            sed_out[o] = *s;
        }
        soil[o] = fin.soil[i];
        if let (Some(u), Some(f)) = (uplift.as_mut(), fin.uplift.get(i)) {
            u[o] = *f;
        }
        let r = fin.recv.recv[i];
        if r != NONE
            && let Some(k) = grid.direction(i as u32, r)
        {
            let d = crate::common::D8[k];
            let l = D8_LEN[k] as f32;
            dir[o] = [d.0 as f32 / l, d.1 as f32 / l];
        }
    }
    Ok(StreamOut {
        region: p,
        height,
        ln_area,
        dir,
        sediment: sed_out,
        soil,
        exported: run.exported,
        creep_exported: run.creep_exported,
        creep_saturated: run.creep_saturated,
        uplift,
        levels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never(_: f32) -> Result<(), NodeError> {
        Ok(())
    }

    /// A tilted, bumpy plane: valleys form along the slope.
    pub fn terrain(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (xf, yf) = (x as f32, y as f32);
            200.0
                + yf * 3.0
                + 25.0 * fmath::sin(xf * 0.31) * fmath::cos(yf * 0.17)
                + 10.0 * fmath::sin(xf * 0.07 + yf * 0.11)
        })
    }

    fn cfg(sim_res: u32) -> StreamCfg {
        StreamCfg {
            kdt: 0.003,
            m: 0.5,
            deposition: 1.0,
            iterations: 12,
            fine_iterations: 3,
            talus: 0.8,
            thermal_iterations: 2,
            collapse: false,
            seed: 7,
            base_res: 32,
            sim_res,
            sea_level: -1e9,
        }
    }

    #[test]
    fn base_factor_and_inner_region() {
        assert_eq!(base_factor(512, 512), 1);
        assert_eq!(base_factor(1024, 512), 2);
        assert_eq!(base_factor(4096, 512), 8);
        assert_eq!(base_factor(100, 512), 1);
        let p = Region::on_grid(1.0, -5, -3, 70, 66);
        let b = inner_coarse(&p, 4);
        assert_eq!(b.world_px(), [-1, 0]);
        assert!(p.contains_region(&b.refine(4)));
    }

    #[test]
    fn erodes_valleys_and_deposits_with_levels() {
        let p = Region::on_grid(8.0, -3, -3, 70, 70);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let out = solve(&inp, &cfg(64), &mut never).unwrap();
        assert_eq!(out.levels, 2);
        assert_eq!(out.height.len(), 70 * 70);
        assert!(out.height.iter().all(|v| v.is_finite()));
        let wear: f64 = out
            .height
            .iter()
            .zip(h.data())
            .map(|(a, b)| (*b - *a).max(0.0) as f64)
            .sum();
        let dep: f64 = out
            .height
            .iter()
            .zip(h.data())
            .map(|(a, b)| (*a - *b).max(0.0) as f64)
            .sum();
        assert!(wear > 10.0, "wear {wear}");
        assert!(dep > 0.0, "deposit {dep}");
        let big = out.ln_area.iter().cloned().fold(f32::MIN, f32::max);
        assert!(big > fmath::ln(500.0 * 8.0 * 8.0), "largest area {big}");
        assert!(out.dir.iter().any(|d| d[0] != 0.0 || d[1] != 0.0));
        // no deposition (one level, so no upsampled change): only wear
        let c = StreamCfg {
            deposition: 0.0,
            thermal_iterations: 0,
            ..cfg(32)
        };
        let o2 = solve(&inp, &c, &mut never).unwrap();
        assert!(
            o2.height.iter().zip(h.data()).all(|(a, b)| *a <= *b + 1e-3),
            "no deposit without deposition"
        );
    }

    /// The solve asks `cancel` between the steps of every iteration (route, drainage area,
    /// stream power, deposition, collapse), not only once per iteration.
    #[test]
    fn cancel_is_asked_between_the_steps_of_an_iteration() {
        let p = Region::on_grid(8.0, 0, 0, 66, 66);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let count = |c: &StreamCfg| {
            let mut n = 0u32;
            solve(&inp, c, &mut |_| {
                n += 1;
                Ok(())
            })
            .unwrap();
            n
        };
        let plain = StreamCfg {
            thermal_iterations: 0,
            ..cfg(64)
        };
        let collapse = StreamCfg {
            collapse: true,
            ..plain
        };
        let iters = plain.iterations.max(1);
        // 4 checks per plain iteration, 5 (+ one per collapse step) with the collapse
        assert!(count(&plain) >= 4 * iters, "{}", count(&plain));
        assert!(count(&collapse) >= 7 * iters, "{}", count(&collapse));
    }

    /// HR4: creep off gives the bits of `solve`; creep on smooths the hillslopes (smaller
    /// Laplacian roughness away from the channels), exports soil at the edge, and gives the same
    /// bits for 1 and 4 threads.
    #[test]
    fn creep_off_is_the_same_bits_and_creep_on_smooths_hillslopes() {
        let p = Region::on_grid(8.0, -3, -3, 70, 70);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = cfg(64);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let plain = solve(&inp, &c, &mut never).unwrap();
        let off = solve_with(&inp, &c, &CreepCfg::OFF, &mut never).unwrap();
        assert_eq!(bits(&plain.height), bits(&off.height));
        assert_eq!(off.creep_exported, 0.0);
        let cc = CreepCfg {
            k: 0.02,
            critical: 0.7,
            years: 10_000.0,
            channel_area: 50.0 * 64.0,
            max_steps: 32,
        };
        let go = || solve_with(&inp, &c, &cc, &mut never).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let on = pool(1).install(go);
        let on4 = pool(4).install(go);
        assert_eq!(bits(&on.height), bits(&on4.height));
        assert!(on.height.iter().all(|v| v.is_finite()));
        assert!(on.creep_exported > 0.0, "{}", on.creep_exported);
        let rough = |v: &[f32]| {
            let w = 70usize;
            let mut s = 0.0f64;
            let mut n = 0;
            for y in 2..68 {
                for x in 2..68 {
                    let i = y * w + x;
                    if (on.ln_area[i] as f64) < fmath::ln64(cc.channel_area) {
                        let l = v[i - 1] + v[i + 1] + v[i - w] + v[i + w] - 4.0 * v[i];
                        s += l.abs() as f64;
                        n += 1;
                    }
                }
            }
            s / n.max(1) as f64
        };
        let (r_off, r_on) = (rough(&off.height), rough(&on.height));
        assert!(r_on < 0.8 * r_off, "roughness {r_on} vs {r_off}");
    }

    #[test]
    fn same_bits_for_1_and_4_threads_and_cancel() {
        let p = Region::on_grid(8.0, 0, 0, 66, 66);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let go = || solve(&inp, &cfg(64), &mut never).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let a = pool(1).install(go);
        let b = pool(4).install(go);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&a.height), bits(&b.height));
        assert_eq!(bits(&a.ln_area), bits(&b.ln_area));
        let mut n = 0;
        let r = solve(&inp, &cfg(64), &mut |_| {
            n += 1;
            if n > 3 {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }

    /// HR9: with a bedrock 3 m below the input no cell drops more than 3 m (without it some
    /// do), and deposits still rise above it.
    #[test]
    fn bedrock_floor_holds() {
        let p = Region::on_grid(8.0, -3, -3, 70, 70);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = StreamCfg {
            kdt: 0.01,
            ..cfg(64)
        };
        let bed = Field::from_fn(FieldKind::Height, p, |x, y, _| {
            h.get(x, y, 0).unwrap_or(0.0) - 3.0
        });
        let extra = StreamExtra {
            bedrock: Some(&bed),
            outlets: None,
            uplift: None,
            routing: Routing::Single,
        };
        let cc = CreepCfg {
            k: 0.02,
            critical: 0.7,
            years: 10_000.0,
            channel_area: 50.0 * 64.0,
            max_steps: 32,
        };
        let drop = |o: &StreamOut| {
            o.height
                .iter()
                .zip(h.data())
                .map(|(a, b)| b - a)
                .fold(f32::MIN, f32::max)
        };
        let free = solve_with(&inp, &c, &cc, &mut never).unwrap();
        assert!(
            drop(&free) > 3.5,
            "the test needs deeper cuts: {}",
            drop(&free)
        );
        let go = || solve_ext(&inp, &c, &cc, &extra, &mut never).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let held = pool(1).install(go);
        let held4 = pool(4).install(go);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&held.height), bits(&held4.height));
        assert!(drop(&held) <= 3.0 + 1e-3, "dropped {}", drop(&held));
        assert!(held.height.iter().zip(h.data()).any(|(a, b)| a > b));
        // the default extras give the bits of solve_with
        let none = solve_ext(&inp, &c, &cc, &StreamExtra::default(), &mut never).unwrap();
        assert_eq!(bits(&none.height), bits(&free.height));
    }

    /// The sediment of a lake covers its bed: no wall stands where the routing crosses it
    /// (owner's report of 2026-12-30: straight dark lines and dry holes in a lake). With the
    /// sediment on the routing line only, the walls were 7.6 m and 11.6 m high.
    #[test]
    fn sediment_covers_the_bed_of_a_lake_without_walls() {
        const N: usize = 128;
        let p = Region::on_grid(8.0, 0, 0, N as u32, N as u32);
        let bumps = terrain(p);
        // a round hollow in rough ground that slopes down to the east
        for (depth, tilt, rough) in [(150.0_f32, 1.5_f32, 0.06_f32), (300.0, 3.0, 0.3)] {
            let ground = Field::from_fn(FieldKind::Height, p, |x, y, _| {
                let (dx, dy) = (x as f32 - 60.0, y as f32 - 64.0);
                let hollow = depth * fmath::exp(-(dx * dx + dy * dy) / 800.0);
                400.0 - tilt * x as f32 - hollow + rough * bumps.data()[y as usize * N + x as usize]
            });
            let inp = StreamIn {
                height: &ground,
                hardness: None,
                rain: None,
                area: None,
                loose: None,
            };
            let c = StreamCfg {
                kdt: 0.015,
                iterations: 30,
                base_res: 128,
                ..cfg(N as u32)
            };
            let out = solve(&inp, &c, &mut never).unwrap();
            let raised = |x: usize, y: usize| out.height[y * N + x] - ground.data()[y * N + x];
            let (mut most, mut wall) = (0.0_f32, 0.0_f32);
            for y in 54..74 {
                for x in 50..70 {
                    let around =
                        raised(x - 1, y) + raised(x + 1, y) + raised(x, y - 1) + raised(x, y + 1);
                    most = most.max(raised(x, y));
                    wall = wall.max(raised(x, y) - around / 4.0);
                }
            }
            assert!(most > 10.0, "the lake gets sediment: {most} m");
            assert!(wall < 1.0, "a wall of {wall} m stands in the lake");
        }
    }

    /// A soft area mask that ends in a lake fades out there, and the lake keeps its sediment.
    /// With the same share for every cell in the mask, the step along the edge of the soft mask
    /// was 15.0 m, nearly that of the hard one (16.2 m).
    #[test]
    fn a_soft_area_mask_fades_out_in_a_lake() {
        const N: usize = 128;
        /// The first column outside the mask; it crosses the middle of the lake.
        const EDGE: usize = 60;
        let p = Region::on_grid(8.0, 0, 0, N as u32, N as u32);
        let bumps = terrain(p);
        let ground = Field::from_fn(FieldKind::Height, p, |x, y, _| {
            let (dx, dy) = (x as f32 - 60.0, y as f32 - 64.0);
            let hollow = 300.0 * fmath::exp(-(dx * dx + dy * dy) / 800.0);
            400.0 - 1.5 * x as f32 - hollow + 0.06 * bumps.data()[y as usize * N + x as usize]
        });
        // the mean step (m) of the change across the edge of the mask, and all that was added
        let run = |ramp: f32| {
            let area = Field::from_fn(FieldKind::Mask, p, |x, _, _| {
                ((EDGE as f32 - x as f32) / ramp).clamp(0.0, 1.0)
            });
            let inp = StreamIn {
                height: &ground,
                hardness: None,
                rain: None,
                area: Some(&area),
                loose: None,
            };
            let c = StreamCfg {
                kdt: 0.015,
                iterations: 30,
                base_res: 128,
                ..cfg(N as u32)
            };
            let out = solve(&inp, &c, &mut never).unwrap();
            let raised = |i: usize| out.height[i] - ground.data()[i];
            let step = |y: usize| (raised(y * N + EDGE - 1) - raised(y * N + EDGE)).abs();
            let mean = (44..84).map(step).sum::<f32>() / 40.0;
            let added: f32 = (0..N * N).map(|i| raised(i).max(0.0)).sum();
            (mean, added)
        };
        let (soft, added) = run(20.0);
        let (hard, _) = run(1.0);
        assert!(added > 20_000.0, "the lake keeps its sediment: {added} m");
        assert!(
            hard > 10.0,
            "sediment reaches the edge of the mask: {hard} m"
        );
        assert!(
            soft < 0.5 * hard,
            "a wall at a soft edge: {soft} m, {hard} m"
        );
    }

    /// HR9: a closed bowl drains into a painted outlet in its centre: the drainage area there
    /// becomes large, where without the outlet the bowl is a lake.
    #[test]
    fn painted_outlet_drains_a_closed_basin() {
        let p = Region::on_grid(8.0, 0, 0, 64, 64);
        let bowl = Field::from_fn(FieldKind::Height, p, |x, y, _| {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            100.0 + 0.05 * (dx * dx + dy * dy) + 2.0 * fmath::sin(x as f32 * 0.9)
        });
        let mask = Field::from_fn(FieldKind::Mask, p, |x, y, _| {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            if dx * dx + dy * dy < 9.0 { 1.0 } else { 0.0 }
        });
        let inp = StreamIn {
            height: &bowl,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = StreamCfg {
            iterations: 4,
            thermal_iterations: 0,
            ..cfg(32)
        };
        let extra = StreamExtra {
            bedrock: None,
            outlets: Some(&mask),
            uplift: None,
            routing: Routing::Single,
        };
        let closed = solve(&inp, &c, &mut never).unwrap();
        let open = solve_ext(&inp, &c, &CreepCfg::OFF, &extra, &mut never).unwrap();
        // the largest area of the cells next to the outlet
        let ring = |o: &StreamOut| {
            (0..64 * 64)
                .filter(|i| {
                    let (dx, dy) = ((i % 64) as f32 - 31.5, (i / 64) as f32 - 31.5);
                    let r2 = dx * dx + dy * dy;
                    (9.0..30.0).contains(&r2)
                })
                .map(|i| o.ln_area[i])
                .fold(f32::MIN, f32::max)
        };
        let cell = fmath::ln(64.0);
        assert!(ring(&closed) <= cell + 1e-3, "closed: {}", ring(&closed));
        assert!(ring(&open) > cell + 3.0, "open: {}", ring(&open));
        // directions point into the outlet, which has none
        let centre = 32 * 64 + 32;
        assert_eq!(open.dir[centre], [0.0, 0.0]);
    }
    /// A flat, slightly rough plateau 2 m above its open edges (HL4 tests).
    fn plateau(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (xf, yf) = (x as f32, y as f32);
            2.0 + 0.3 * fmath::sin(xf * 0.7) * fmath::cos(yf * 0.53)
        })
    }

    /// The receiver of cell `i` on a `w`-wide grid from the flow direction; `None` at outlets.
    fn receiver_of(dir: [f32; 2], i: usize, w: usize) -> Option<(usize, f64)> {
        let step = |v: f32| (v > 0.3) as i64 - (v < -0.3) as i64;
        let (dx, dy) = (step(dir[0]), step(dir[1]));
        if dx == 0 && dy == 0 {
            return None;
        }
        let (x, y) = ((i % w) as i64 + dx, (i / w) as i64 + dy);
        let len = if dx != 0 && dy != 0 {
            std::f64::consts::SQRT_2
        } else {
            1.0
        };
        Some((y as usize * w + x as usize, len))
    }

    /// Median of `v` (sorted in place); 0 for an empty slice.
    fn median(v: &mut [f64]) -> f64 {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    }

    /// Least-squares slope of `y` over `x`.
    fn fit_slope(points: &[(f64, f64)]) -> f64 {
        let n = points.len() as f64;
        let (mx, my) = points
            .iter()
            .fold((0.0, 0.0), |(a, b), (x, y)| (a + x / n, b + y / n));
        let (sxy, sxx) = points.iter().fold((0.0, 0.0), |(a, b), (x, y)| {
            (a + (x - mx) * (y - my), b + (x - mx) * (x - mx))
        });
        sxy / sxx
    }

    /// HL4 definition of done: with uniform uplift a synthetic catchment reaches the steady
    /// slope-area relation `S = (U / K)^(1/n) A^(-m/n)` (Braun and Willett 2013; here `n = 1`,
    /// `U / K = U dt / K dt`) within 5 %: the median slope of every drainage-area class (powers
    /// of two, at least 5 cells) is within 5 % of the relation, the fitted exponent of
    /// `ln S` over `ln A` is within 5 % of `-m`, and 99 % of the single cells are within 5 %.
    /// A few cells near divides keep alternating between two Rho8 receivers of nearly equal
    /// slope, so they settle into a two-step cycle around the relation instead of on it.
    #[test]
    fn uniform_uplift_reaches_the_steady_slope_area_relation() {
        let (w, px) = (48usize, 8.0);
        let p = Region::on_grid(px, 0, 0, w as u32, w as u32);
        let h = plateau(p);
        let ones = Field::from_fn(FieldKind::Mask, p, |_, _, _| 1.0);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = StreamCfg {
            kdt: 0.1,
            deposition: 0.0,
            iterations: 1500,
            thermal_iterations: 0,
            base_res: 64,
            ..cfg(w as u32)
        };
        let u_dt = 0.5;
        let extra = StreamExtra {
            uplift: Some(Uplift {
                mask: &ones,
                total_m: u_dt * c.iterations as f64,
            }),
            ..StreamExtra::default()
        };
        let out = solve_ext(&inp, &c, &CreepCfg::OFF, &extra, &mut never).unwrap();
        assert_eq!(out.levels, 1);
        // (drainage area m^2, slope) of every cell with a receiver
        let cells: Vec<(f64, f64)> = (0..w * w)
            .filter_map(|i| {
                let (r, len) = receiver_of(out.dir[i], i, w)?;
                let slope = (out.height[i] - out.height[r]) as f64 / (px * len);
                Some((fmath::exp64(out.ln_area[i] as f64), slope))
            })
            .collect();
        assert!(cells.len() > (w - 2) * (w - 2) * 9 / 10, "cells that drain");
        let ratio = |(a, s): (f64, f64)| s / (u_dt / c.kdt * fmath::powf64(a, -c.m));
        let off = cells
            .iter()
            .filter(|x| (ratio(**x) - 1.0).abs() > 0.05)
            .count();
        println!("{} cells, {off} off by more than 5 %", cells.len());
        assert!(off * 100 <= cells.len(), "{off} cells off");
        let cell = px * px;
        let mut class = 1.0;
        while class * cell <= cells.iter().map(|x| x.0).fold(0.0, f64::max) {
            let mut r: Vec<f64> = cells
                .iter()
                .filter(|(a, _)| (class..2.0 * class).contains(&(a / cell + 1e-6)))
                .map(|x| ratio(*x))
                .collect();
            if r.len() >= 5 {
                let m = median(&mut r);
                println!(
                    "area {class} to {} cells: {} cells, median ratio {m:.4}",
                    2.0 * class,
                    r.len()
                );
                assert!((m - 1.0).abs() < 0.05, "area class {class}: {m}");
            }
            class *= 2.0;
        }
        let logs: Vec<(f64, f64)> = cells
            .iter()
            .filter(|(_, s)| *s > 0.0)
            .map(|(a, s)| (fmath::ln64(*a), fmath::ln64(*s)))
            .collect();
        let exponent = fit_slope(&logs);
        println!("fitted exponent {exponent:.4} (expected {})", -c.m);
        assert!((exponent / -c.m - 1.0).abs() < 0.05, "{exponent}");
        // the land rose: mountains grew out of the 2 m plateau
        let relief = out.height.iter().cloned().fold(f32::MIN, f32::max);
        assert!(relief > 20.0, "relief {relief}");
        let up = out.uplift.as_ref().unwrap();
        assert_eq!(up[w + 1], (u_dt * c.iterations as f64) as f32);
        assert_eq!(up[0], 0.0, "the edge is the base level");
    }

    /// HL4: a painted uplift ridge rises above the plain over several levels, the uplift is
    /// reported, and 1 and 4 threads give the same bits; without the mask the result is the
    /// bits of `solve_ext` without uplift.
    #[test]
    fn painted_uplift_ridge_rises_and_threads_agree() {
        let p = Region::on_grid(8.0, 0, 0, 66, 66);
        let h = plateau(p);
        let ridge = Field::from_fn(FieldKind::Mask, p, |x, _, _| {
            fmath::saturate(1.0 - (x as f32 - 33.0).abs() / 8.0)
        });
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = cfg(64);
        let extra = StreamExtra {
            uplift: Some(Uplift {
                mask: &ridge,
                total_m: 300.0,
            }),
            ..StreamExtra::default()
        };
        let go = || solve_ext(&inp, &c, &CreepCfg::OFF, &extra, &mut never).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let a = pool(1).install(go);
        let b = pool(4).install(go);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&a.height), bits(&b.height));
        assert_eq!(a.levels, 2);
        assert!(a.height.iter().all(|v| v.is_finite()));
        let at = |x: usize| a.height[33 * 66 + x] - h.data()[33 * 66 + x];
        assert!(at(33) > 100.0, "the ridge rose by {}", at(33));
        assert!(at(5).abs() < 5.0, "the plain stays: {}", at(5));
        let up = a.uplift.as_ref().unwrap();
        assert!(
            (250.0..=300.0).contains(&up[33 * 66 + 33]),
            "{}",
            up[33 * 66 + 33]
        );
        let plain = solve(&inp, &c, &mut never).unwrap();
        let none = solve_ext(
            &inp,
            &c,
            &CreepCfg::OFF,
            &StreamExtra::default(),
            &mut never,
        )
        .unwrap();
        assert_eq!(bits(&plain.height), bits(&none.height));
        assert!(none.uplift.is_none());
    }

    /// A cone: `peak` metres at the centre, falling 1 m per metre outward (HL5 tests).
    fn cone(w: u32) -> (Grid, Vec<f32>) {
        let g = Grid::new(w, w).unwrap();
        let c = (w as f32 - 1.0) / 2.0;
        let z = (0..g.len() as u32)
            .map(|i| {
                let (x, y) = g.xy(i);
                let (dx, dy) = (x as f32 - c, y as f32 - c);
                500.0 - (dx * dx + dy * dy).sqrt()
            })
            .collect();
        (g, z)
    }

    /// Iterations of the HL5 cone test: the Monte Carlo error of the mean falls like
    /// `1 / sqrt(iterations)` (measured worst cell of a 41 px cone: 9.1 % at 4000, 4.7 % at
    /// 16,000; 31 px cone: 2.5 % at 32,000).
    const CONE_ITERATIONS: u32 = 32_000;

    /// HL5 definition of done: on a cone the mean drainage area of the random receivers over
    /// the iterations is within 5 % of the MFD accumulation in every cell (its expectation is
    /// that accumulation exactly, since every cell's choice is independent of the flow it
    /// receives); 1 and 4 threads draw the same receivers.
    #[test]
    fn random_receivers_average_to_the_mfd_accumulation_on_a_cone() {
        use terrane_core::ops::flow::routing::mfd;
        let w = 31u32;
        let (g, z) = cone(w);
        let outlets = Outlets::EDGES;
        let fl = priority_flood(&z, g, &outlets).unwrap();
        let region = Region::on_grid(1.0, -7, 3, w, w);
        let flat = route(&fl.filled, g, &outlets, &Router::D8).unwrap().0;
        let graph = mfd(&fl.filled, &flat, &outlets, RANDOM_EXPONENT).unwrap();
        let all = |_: u32, _: u32| true;
        let want = graph.accumulate(&graph.order().unwrap(), None).unwrap();
        let mut sum = vec![0.0f64; g.len()];
        for it in 0..CONE_ITERATIONS {
            let key = RandomKey::for_region(5, &region, 0, it);
            let r = random_receivers(&fl.filled, &flat, &all, key);
            let acc = r.accumulate(&r.stack().unwrap(), None).unwrap();
            for (s, a) in sum.iter_mut().zip(&acc) {
                *s += *a as f64;
            }
        }
        let worst = sum
            .iter()
            .zip(&want)
            .map(|(s, m)| (s / CONE_ITERATIONS as f64 / *m as f64 - 1.0).abs())
            .fold(0.0, f64::max);
        let rim = want.iter().cloned().fold(0.0, f32::max);
        println!("worst relative error {worst:.4}, largest MFD area {rim} cells");
        assert!(worst < 0.05, "mean discharge off by {worst}");
        let key = RandomKey::for_region(5, &region, 2, 9);
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let one = pool(1).install(|| random_receivers(&fl.filled, &flat, &all, key));
        let four = pool(4).install(|| random_receivers(&fl.filled, &flat, &all, key));
        assert_eq!(one, four);
    }

    /// The random number of a cell depends on its world cell, the level and the iteration, not
    /// on the grid that holds it (HL5).
    #[test]
    fn random_key_is_keyed_on_world_cells() {
        let a = RandomKey::for_region(3, &Region::on_grid(4.0, 10, 20, 8, 8), 1, 5);
        let b = RandomKey::for_region(3, &Region::on_grid(4.0, 12, 19, 8, 8), 1, 5);
        assert_eq!(a.u(4, 2).to_bits(), b.u(2, 3).to_bits());
        let other_it = RandomKey { iteration: 6, ..a };
        let other_level = RandomKey { level: 2, ..a };
        assert_ne!(a.u(4, 2), other_it.u(4, 2));
        assert_ne!(a.u(4, 2), other_level.u(4, 2));
        assert!((0.0..1.0).contains(&a.u(0, 0)));
    }

    /// Lengths of the straight runs of a channel network: maximal chains of channel cells
    /// (drainage area at least `min_ln_area`) that step in the same direction.
    fn straight_runs(o: &StreamOut, w: usize, min_ln_area: f32) -> Vec<usize> {
        let n = o.dir.len();
        let channel = |i: usize| o.ln_area[i] >= min_ln_area;
        let next: Vec<Option<usize>> = (0..n)
            .map(|i| receiver_of(o.dir[i], i, w).map(|r| r.0))
            .collect();
        let same = |a: usize, b: usize| o.dir[a] == o.dir[b];
        // a run continues into cell r from a channel donor with the same direction
        let mut continued = vec![false; n];
        for (i, nx) in next.iter().enumerate() {
            if let Some(r) = *nx
                && channel(i)
                && channel(r)
                && same(i, r)
            {
                continued[r] = true;
            }
        }
        let mut runs = Vec::new();
        for i in (0..n).filter(|&i| channel(i) && !continued[i] && next[i].is_some()) {
            let (mut c, mut len) = (i, 1);
            while let Some(r) = next[c]
                && channel(r)
                && same(c, r)
            {
                c = r;
                len += 1;
            }
            runs.push(len);
        }
        runs
    }

    /// Share of runs of at least `len` cells.
    fn long_share(runs: &[usize], len: usize) -> f64 {
        runs.iter().filter(|r| **r >= len).count() as f64 / runs.len().max(1) as f64
    }

    /// The straight runs of the channels with Single receiver and with Random per iteration on
    /// a tilted, bumpy plane (130 px of 8 m, S = 128) with the base level at `base_res`;
    /// checks that the random solve is deterministic and gives the same bits for 1 and 4
    /// threads. Prints the histograms.
    fn runs_single_and_random(base_res: u32, seed: u64) -> (Vec<usize>, Vec<usize>) {
        let w = 130usize;
        let p = Region::on_grid(8.0, -3, -3, w as u32, w as u32);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = StreamCfg {
            kdt: 0.01,
            iterations: 40,
            fine_iterations: 6,
            base_res,
            seed,
            ..cfg(128)
        };
        let single = solve(&inp, &c, &mut never).unwrap();
        let extra = StreamExtra {
            routing: Routing::RandomPerIteration,
            ..StreamExtra::default()
        };
        let go = || solve_ext(&inp, &c, &CreepCfg::OFF, &extra, &mut never).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let random = pool(1).install(go);
        let random4 = pool(4).install(go);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&random.height), bits(&random4.height));
        assert_eq!(bits(&random.ln_area), bits(&random4.ln_area));
        assert!(random.height.iter().all(|v| v.is_finite()));
        assert_ne!(bits(&random.height), bits(&single.height));
        // channels: at least 30 cells of drainage area
        let min_ln = fmath::ln64(30.0 * 64.0) as f32;
        let (rs, rr) = (
            straight_runs(&single, w, min_ln),
            straight_runs(&random, w, min_ln),
        );
        let mut hist = [[0usize; 2]; 9];
        for (k, runs) in [&rs, &rr].iter().enumerate() {
            for r in runs.iter() {
                hist[(*r).min(8)][k] += 1;
            }
        }
        println!("base level {base_res}, seed {seed}: run length, single, random");
        for (len, row) in hist.iter().enumerate().skip(1) {
            println!(
                "{len:>2}{}: {:>5} {:>5}",
                if len == 8 { "+" } else { " " },
                row[0],
                row[1]
            );
        }
        (rs, rr)
    }

    /// Mean of run lengths.
    fn mean_run(r: &[usize]) -> f64 {
        r.iter().sum::<usize>() as f64 / r.len().max(1) as f64
    }

    /// HL5 definition of done: the channels of Random per iteration have shorter straight runs
    /// than those of Single receiver (mean and the share of runs of 4 cells or more), on one
    /// level (the base level at S, every choice free) and on four levels (the finer levels
    /// choose within the inherited corridor).
    #[test]
    fn random_receivers_shorten_the_straight_runs() {
        for base_res in [128, 32] {
            // one seed alone is too small a sample: the runs of six seeds together
            let (mut rs, mut rr) = (Vec::new(), Vec::new());
            for seed in 2..8 {
                let (s, r) = runs_single_and_random(base_res, seed);
                rs.extend(s);
                rr.extend(r);
            }
            println!(
                "base level {base_res}: mean {:.3} vs {:.3}; runs >= 4: {:.3} vs {:.3}",
                mean_run(&rs),
                mean_run(&rr),
                long_share(&rs, 4),
                long_share(&rr, 4)
            );
            assert!(
                mean_run(&rr) < mean_run(&rs),
                "mean straight run did not fall"
            );
            assert!(
                long_share(&rr, 4) < long_share(&rs, 4),
                "long runs did not fall"
            );
        }
    }
}
