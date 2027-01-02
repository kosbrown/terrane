//! Water Flow (`water.water_flow`, HL30, M5): time-stepped shallow water on the terrain with
//! the virtual pipe model. Global node: `prepare` runs the whole simulation at S on the CPU;
//! the tile phase samples the result.
//!
//! **Method.** Every cell holds a water depth; every pair of side-by-side cells is joined by a
//! virtual pipe that carries a flow (O'Brien and Hodgins 1995, "Dynamic simulation of
//! splashing fluids", Computer Animation; Mei, Decaudin and Hu 2007, "Fast hydraulic erosion
//! simulation and visualization on GPU", Pacific Graphics; Stava et al. 2008, "Interactive
//! terrain modeling using hydraulic erosion", SCA). The pipe state is the velocity on the face
//! between the two cells (a staggered grid). One step of length `dt`:
//!
//! 1. **Pipe acceleration.** The water-level difference accelerates the pipe:
//!    `u += -dt g (eta_high - eta_low) / l` (Mei et al. 2007, eq. 1, with the pipe's
//!    cross-section equal to the water depth at the face, as in the local inertial form of
//!    Bates, Horritt and Fewtrell 2010, "A simple inertial formulation of the shallow water
//!    equations", Journal of Hydrology 387). A pipe carries nothing when the water on both
//!    sides is below the higher bed (the sill).
//! 2. **Momentum advection.** The pipe model of Mei et al. has no advection of momentum, and
//!    without it a flood front on dry ground moves too slowly. The step adds the
//!    momentum-conservative upwind advection of Stelling and Duinmeijer 2003 ("A staggered
//!    conservative scheme for every Froude number in rapidly varied shallow water flows",
//!    Int. J. Numer. Meth. Fluids 43), along the pipe and across it.
//! 3. **Friction.** Manning's law, implicit at the new velocity: `u (1 + dt g n^2 |u| /
//!    h^(4/3)) = u*`, with `u*` the velocity after steps 1 and 2. Bates et al. 2010 (eq. 8) take
//!    `|u|` from the old step; the predicted `|u*|` in its place (the first version) made the
//!    friction grow with `dt`, so thin sheet flow on a coarse grid (long steps) was many times
//!    too slow. The implicit form gives Manning's velocity in the steady state for every
//!    `dt`. No pipe is faster than [`MAX_SPEED_M_PER_S`].
//! 4. **Volume.** The volume through a pipe is `h* u l dt`, with `h*` the upwind water level
//!    above the sill (Stelling and Duinmeijer 2003). When the outflows of a cell add up to more
//!    than its water, all its outflows are scaled down by the same factor `K` (Mei et al. 2007,
//!    eq. 3), so no depth goes below zero. Each pipe volume leaves one cell and enters the
//!    other, so the total volume changes only by rain, infiltration, the sea and open edges.
//! 5. **Sources and sinks.** Rain adds depth (weighted by the rain mask); infiltration removes
//!    depth; with the sea on, cells below the world sea level keep their water at the sea
//!    level and take any water that reaches them; with open edges, water leaves the map at its
//!    edges and never comes in.
//!
//! The time step follows the Courant condition `dt = C l / max(|u| + sqrt(g h))` over all
//! pipes, capped at [`MAX_DT_S`], until the simulated time reaches the duration. The state is
//! in f64, so the volume is kept to about 1e-12 relative per thousand steps.
//!
//! **Determinism.** Every pass computes each cell or pipe from the state at the start of the
//! pass only, in fixed chunks of rows (`ops::par`), and the volume sums are folded in chunk
//! order. The result has the same bits for every thread count.
//!
//! **Tile phase.** Depth, velocity and the highest depth of the run are sampled from the state
//! at S (bilinear when finer, area average when coarser): a pure function of the world
//! position, so tiles equal the whole result. The water surface is the input height plus the
//! depth.

use crate::common::{
    field_of, flag, height_on, input, int, mask_on, mask_set, metres, number, same_px,
};
use std::ops::Range;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::framework::SIM_RES;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Gravity (m/s^2).
pub const GRAVITY: f64 = 9.81;
/// Water depth (m) below which a cell counts as dry and a pipe carries nothing. Small enough
/// that a light rain still starts to flow, large enough to stop f64 rounding noise.
pub const DRY_DEPTH_M: f64 = 1e-6;
/// Courant number of the time step. The explicit 2D scheme is stable up to about 0.5; 0.4
/// leaves room for the speed growing within a step.
pub const COURANT: f64 = 0.4;
/// Longest time step (s), used while the water is still or absent (rain on dry ground).
pub const MAX_DT_S: f64 = 30.0;
/// Fastest water (m/s). Floods on steep beds reach about 10 to 20 m/s; the cap keeps a
/// nearly frictionless run on a steep slope from shrinking the time step without bound.
pub const MAX_SPEED_M_PER_S: f64 = 30.0;
/// Smallest depth (m) in the friction term, so a thin film does not divide by zero.
pub const FRICTION_MIN_DEPTH_M: f64 = 1e-3;
/// Most steps of one run. A run that needs more stops at the duration reached and warns.
pub const MAX_STEPS: u32 = 200_000;
/// Rows of cells (or faces) per parallel chunk. Fixed, so the bits do not depend on threads.
const CHUNK_ROWS: usize = 8;
/// Millimetres per hour to metres per second.
const MM_PER_HOUR_TO_M_PER_S: f64 = 1.0 / 3_600_000.0;

// ---------------------------------------------------------------------------------------------
// The solver.

/// The simulation grid: `width x height` cells of `cell_m` metres. Cell `(x, y)` is
/// `y * width + x`; row `y` grows with the world y axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    pub cell_m: f64,
}

impl Grid {
    /// Number of cells.
    pub fn cells(&self) -> usize {
        self.width * self.height
    }

    /// Index of cell `(x, y)`.
    #[inline]
    pub fn cell(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }

    /// Index of the x-face `k` of row `y`: the face between cells `(k - 1, y)` and `(k, y)`.
    /// Faces `0` and `width` are the west and east edges.
    #[inline]
    fn x_face(&self, k: usize, y: usize) -> usize {
        y * (self.width + 1) + k
    }

    /// Index of the y-face `j` of column `x`: the face between cells `(x, j - 1)` and `(x, j)`.
    /// Faces `0` and `height` are the south and north edges.
    #[inline]
    fn y_face(&self, x: usize, j: usize) -> usize {
        j * self.width + x
    }

    /// Area of one cell (m^2).
    fn cell_area(&self) -> f64 {
        self.cell_m * self.cell_m
    }

    /// The values on the west, east, south and north faces of cell `(x, y)`.
    #[inline]
    fn face_volumes(&self, x: usize, y: usize, x_faces: &[f64], y_faces: &[f64]) -> [f64; 4] {
        [
            x_faces[self.x_face(x, y)],
            x_faces[self.x_face(x + 1, y)],
            y_faces[self.y_face(x, y)],
            y_faces[self.y_face(x, y + 1)],
        ]
    }

    /// The volume cell `(x, y)` sent out of the map through its edge faces, given the volumes
    /// through its west, east, south and north faces (+ is east or north).
    fn edge_outflow(&self, x: usize, y: usize, [west, east, south, north]: [f64; 4]) -> f64 {
        let mut out = 0.0;
        if x == 0 {
            out -= west;
        }
        if x + 1 == self.width {
            out += east;
        }
        if y == 0 {
            out -= south;
        }
        if y + 1 == self.height {
            out += north;
        }
        out
    }
}

/// The settings of one run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowCfg {
    /// Simulated time (s).
    pub duration_s: f64,
    /// Rain (m/s) where the rain weight is 1.
    pub rain_m_per_s: f64,
    /// Infiltration (m/s).
    pub loss_m_per_s: f64,
    /// Manning's roughness `n` (s/m^(1/3)); 0 is frictionless.
    pub manning_n: f64,
    /// Water leaves the map at its edges (else the edges are walls).
    pub open_edges: bool,
}

/// The ground under the water: bed height, rain weight and sea cells.
#[derive(Clone, Debug)]
pub struct Ground {
    /// Bed height per cell (m).
    bed: Vec<f64>,
    /// Rain weight per cell (0..1); `None` = 1 everywhere.
    rain_weight: Option<Vec<f64>>,
    /// The sea level, when cells below it are sea.
    sea_level: Option<f64>,
    /// True for the cells below the sea level.
    sea: Vec<bool>,
}

impl Ground {
    /// The ground of bed heights `bed`; with `sea_level`, the cells below it are sea.
    pub fn new(bed: Vec<f64>, rain_weight: Option<Vec<f64>>, sea_level: Option<f64>) -> Self {
        let sea = bed
            .iter()
            .map(|b| sea_level.is_some_and(|s| *b < s))
            .collect();
        Ground {
            bed,
            rain_weight,
            sea_level,
            sea,
        }
    }

    /// Bed height per cell (m).
    pub fn bed(&self) -> &[f64] {
        &self.bed
    }

    /// True when cell `i` is sea.
    pub fn is_sea(&self, i: usize) -> bool {
        self.sea[i]
    }

    /// The fixed depth of a sea cell.
    fn sea_depth(&self, i: usize) -> f64 {
        self.sea_level.map_or(0.0, |s| (s - self.bed[i]).max(0.0))
    }
}

/// The state of the water.
#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    /// Depth per cell (m).
    pub depth: Vec<f64>,
    /// Velocity on the x-faces (m/s, + is east), `(width + 1) * height`.
    pub u: Vec<f64>,
    /// Velocity on the y-faces (m/s, + is north), `width * (height + 1)`.
    pub v: Vec<f64>,
    /// Flow per metre of face on the x-faces in the last step (m^2/s).
    pub qx: Vec<f64>,
    /// Flow per metre of face on the y-faces in the last step (m^2/s).
    pub qy: Vec<f64>,
    /// The highest depth of each cell over the run (m).
    pub max_depth: Vec<f64>,
    /// The fastest signal of the state, `max |u| + sqrt(g h_max)` (m/s), for the time step.
    pub fastest_m_per_s: f64,
}

impl Flow {
    /// Still water of `depth` (sea cells get their sea depth).
    pub fn still(grid: Grid, ground: &Ground, mut depth: Vec<f64>) -> Self {
        for (i, d) in depth.iter_mut().enumerate() {
            *d = if ground.is_sea(i) {
                ground.sea_depth(i)
            } else if d.is_finite() {
                d.max(0.0)
            } else {
                0.0
            };
        }
        let x_faces = (grid.width + 1) * grid.height;
        let y_faces = grid.width * (grid.height + 1);
        let deepest = (0..depth.len())
            .filter(|&i| !ground.is_sea(i))
            .fold(0.0, |m: f64, i| m.max(depth[i]));
        Flow {
            fastest_m_per_s: (GRAVITY * deepest).sqrt(),
            max_depth: depth.clone(),
            depth,
            u: vec![0.0; x_faces],
            v: vec![0.0; y_faces],
            qx: vec![0.0; x_faces],
            qy: vec![0.0; y_faces],
        }
    }

    /// Total water volume in the cells (m^3), sea cells left out.
    pub fn volume(&self, grid: Grid, ground: &Ground) -> f64 {
        let depth: f64 = (0..self.depth.len())
            .filter(|&i| !ground.is_sea(i))
            .map(|i| self.depth[i])
            .sum();
        depth * grid.cell_area()
    }

    /// The velocity at the centre of cell `(x, y)`: the mean of its two faces on each axis.
    pub fn cell_velocity(&self, grid: Grid, x: usize, y: usize) -> [f64; 2] {
        let east = 0.5 * (self.u[grid.x_face(x, y)] + self.u[grid.x_face(x + 1, y)]);
        let north = 0.5 * (self.v[grid.y_face(x, y)] + self.v[grid.y_face(x, y + 1)]);
        [east, north]
    }
}

/// Volumes that entered or left the water over a run (m^3).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VolumeBudget {
    pub rain_m3: f64,
    pub infiltration_m3: f64,
    /// Water that left through open edges.
    pub edge_outflow_m3: f64,
    /// Water the sea gave (+) or took (-) to keep its level.
    pub sea_exchange_m3: f64,
}

impl VolumeBudget {
    fn add(mut self, o: VolumeBudget) -> Self {
        self.rain_m3 += o.rain_m3;
        self.infiltration_m3 += o.infiltration_m3;
        self.edge_outflow_m3 += o.edge_outflow_m3;
        self.sea_exchange_m3 += o.sea_exchange_m3;
        self
    }

    /// The change of the water volume the sources and sinks explain.
    pub fn net_m3(&self) -> f64 {
        self.rain_m3 - self.infiltration_m3 - self.edge_outflow_m3 + self.sea_exchange_m3
    }
}

/// What a run did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowReport {
    pub steps: u32,
    /// Simulated time reached (s).
    pub time_s: f64,
    pub budget: VolumeBudget,
    /// The run stopped at [`MAX_STEPS`] before the duration.
    pub hit_step_limit: bool,
}

/// Runs the water for `cfg.duration_s` seconds from still water of `depth`. `tick(progress)`
/// runs before every step; its error (cancel) stops the run.
///
/// # Errors
/// `NodeError::Failed` when a map has the wrong size; the error of `tick`.
pub fn simulate(
    grid: Grid,
    ground: &Ground,
    depth: Vec<f64>,
    cfg: &FlowCfg,
    mut tick: impl FnMut(f32) -> Result<(), NodeError>,
) -> Result<(Flow, FlowReport), NodeError> {
    check_sizes(grid, ground, &depth)?;
    let mut flow = Flow::still(grid, ground, depth);
    let mut report = FlowReport {
        steps: 0,
        time_s: 0.0,
        budget: VolumeBudget::default(),
        hit_step_limit: false,
    };
    let duration = cfg.duration_s.max(0.0);
    while duration - report.time_s > 1e-9 * duration.max(1.0) {
        tick((report.time_s / duration) as f32)?;
        if report.steps >= MAX_STEPS {
            report.hit_step_limit = true;
            break;
        }
        let stepper = Stepper {
            grid,
            ground,
            cfg,
            flow: &flow,
        };
        let dt = stepper.time_step().min(duration - report.time_s);
        let (next, budget) = stepper.step(dt);
        flow = next;
        report.budget = report.budget.add(budget);
        report.time_s += dt;
        report.steps += 1;
    }
    Ok((flow, report))
}

fn check_sizes(grid: Grid, ground: &Ground, depth: &[f64]) -> Result<(), NodeError> {
    let n = grid.cells();
    let rain_ok = ground.rain_weight.as_ref().is_none_or(|r| r.len() == n);
    if ground.bed.len() != n || depth.len() != n || !rain_ok || n == 0 {
        return Err(NodeError::Failed(format!(
            "Water Flow: the bed, depth and rain maps need {n} cells each"
        )));
    }
    Ok(())
}

/// One cell at the end of a pipe.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PipeEnd {
    bed: f64,
    depth: f64,
    sea: bool,
}

impl PipeEnd {
    fn level(&self) -> f64 {
        self.bed + self.depth
    }
}

/// The flows and velocities around a face on one axis, for the momentum advection of
/// Stelling and Duinmeijer (2003): the flow through the low side and the high side of the
/// face's control volume and the velocity of the next face on each side.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stencil {
    flux_low: f64,
    vel_low: f64,
    flux_high: f64,
    vel_high: f64,
}

impl Stencil {
    /// No flow (edge faces).
    const STILL: Stencil = Stencil {
        flux_low: 0.0,
        vel_low: 0.0,
        flux_high: 0.0,
        vel_high: 0.0,
    };

    /// `(q u)_high - (q u)_low - u (q_high - q_low)` with the upwind velocity on each side:
    /// the momentum-conservative advection times the cell size and the depth.
    fn momentum_flux(&self, vel: f64) -> f64 {
        let upwind_low = if self.flux_low > 0.0 {
            self.vel_low
        } else {
            vel
        };
        let upwind_high = if self.flux_high > 0.0 {
            vel
        } else {
            self.vel_high
        };
        self.flux_high * (upwind_high - vel) - self.flux_low * (upwind_low - vel)
    }
}

/// The constants of one step.
#[derive(Clone, Copy, Debug, PartialEq)]
struct StepConsts {
    dt: f64,
    cell_m: f64,
    manning_n: f64,
}

/// The new velocity of a pipe from `low` to `high` (steps 1 to 3 of the module doc).
fn pipe_velocity(
    (low, high): (PipeEnd, PipeEnd),
    vel: f64,
    along: Stencil,
    across: Stencil,
    k: StepConsts,
) -> f64 {
    let StepConsts {
        dt,
        cell_m,
        manning_n,
    } = k;
    if low.sea && high.sea {
        return 0.0;
    }
    let sill = low.bed.max(high.bed);
    if low.level().max(high.level()) - sill <= DRY_DEPTH_M {
        return 0.0;
    }
    let mean_depth = 0.5 * (low.depth + high.depth);
    let advection = if mean_depth > DRY_DEPTH_M {
        (along.momentum_flux(vel) + across.momentum_flux(vel)) / (cell_m * mean_depth)
    } else {
        0.0
    };
    let slope = (high.level() - low.level()) / cell_m;
    let raw = vel - dt * (GRAVITY * slope + advection);
    let upwind = if raw >= 0.0 { low } else { high };
    let face_depth = upwind.level() - sill;
    if face_depth <= DRY_DEPTH_M {
        return 0.0;
    }
    let raw = raw.clamp(-MAX_SPEED_M_PER_S, MAX_SPEED_M_PER_S);
    if manning_n == 0.0 {
        return raw;
    }
    let h = face_depth.max(FRICTION_MIN_DEPTH_M);
    let a = dt * GRAVITY * manning_n * manning_n / (h * cube_root(h));
    implicit_friction(raw, a)
}

/// The velocity `v` with `v (1 + a |v|) = raw`: Manning friction taken implicitly at the new
/// velocity. In the friction-dominated steady state this gives Manning's velocity
/// `|v| v = -S h^(4/3) / n^2` for every time step. The form `2 raw / (1 + sqrt(1 + 4 a |raw|))`
/// has no cancellation for small `a`.
fn implicit_friction(raw: f64, a: f64) -> f64 {
    2.0 * raw / (1.0 + (1.0 + 4.0 * a * raw.abs()).sqrt())
}

/// The cube root of `x > 0` to about 1e-10 relative: a first guess from the exponent bits,
/// then three Newton steps. Plain IEEE arithmetic, so the same on every machine, and much
/// faster than libm's `cbrt`, which took a sixth of the run time in the friction term.
fn cube_root(x: f64) -> f64 {
    /// Bias of the first guess: the bits of `x` divided by 3 plus this give `x^(1/3)` within a
    /// few per cent (the exponent divided by 3, rebiased).
    const CBRT_BITS: u64 = 0x2A9F_7893_782D_A1CE;
    let mut y = f64::from_bits(x.to_bits() / 3 + CBRT_BITS);
    for _ in 0..3 {
        y -= (y * y * y - x) / (3.0 * y * y);
    }
    y
}

/// The volume (m^3, + toward `high`) a pipe of velocity `vel` carries in one step (step 4,
/// before the scaling).
fn pipe_volume((low, high): (PipeEnd, PipeEnd), vel: f64, k: StepConsts) -> f64 {
    if vel == 0.0 {
        return 0.0;
    }
    let upwind = if vel > 0.0 { low } else { high };
    let face_depth = upwind.level() - low.bed.max(high.bed);
    if face_depth <= DRY_DEPTH_M {
        return 0.0;
    }
    face_depth * vel * k.cell_m * k.dt
}

/// Which end of an edge face is outside the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    /// Not an edge face.
    Inside,
    /// The low end (west or south) is outside: only negative velocities leave the map.
    Low,
    /// The high end (east or north) is outside.
    High,
}

impl Edge {
    fn of(k: usize, last: usize) -> Self {
        if k == 0 {
            Edge::Low
        } else if k == last {
            Edge::High
        } else {
            Edge::Inside
        }
    }

    /// Only outward velocities stay.
    fn outward(self, vel: f64) -> f64 {
        match self {
            Edge::Inside => vel,
            Edge::Low => vel.min(0.0),
            Edge::High => vel.max(0.0),
        }
    }
}

/// One time step over the state `flow`.
struct Stepper<'a> {
    grid: Grid,
    ground: &'a Ground,
    cfg: &'a FlowCfg,
    flow: &'a Flow,
}

/// A pipe after step 3: its velocity and the volume it would carry before the scaling.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pipe {
    vel: f64,
    volume: f64,
}

/// The volumes the pipes carry after the scaling of step 4.
struct Moved<'a> {
    grid: Grid,
    x_pipes: &'a [Pipe],
    y_pipes: &'a [Pipe],
    /// The outflow factor `K` of each cell.
    scale: &'a [f64],
}

impl Moved<'_> {
    /// A pipe's volume times the factor of its upwind cell (Mei et al. 2007, eq. 3). The
    /// step computes it once per pipe, so what one cell loses the other gains exactly.
    fn scaled(&self, volume: f64, low: Option<usize>, high: Option<usize>) -> f64 {
        let upwind = if volume > 0.0 { low } else { high };
        volume * upwind.map_or(1.0, |c| self.scale[c])
    }

    /// The volume through x-face `k` of row `y` (+ is east).
    fn x(&self, k: usize, y: usize) -> f64 {
        let g = self.grid;
        let low = (k > 0).then(|| g.cell(k - 1, y));
        let high = (k < g.width).then(|| g.cell(k, y));
        self.scaled(self.x_pipes[g.x_face(k, y)].volume, low, high)
    }

    /// The volume through y-face `j` of column `x` (+ is north).
    fn y(&self, x: usize, j: usize) -> f64 {
        let g = self.grid;
        let low = (j > 0).then(|| g.cell(x, j - 1));
        let high = (j < g.height).then(|| g.cell(x, j));
        self.scaled(self.y_pipes[g.y_face(x, j)].volume, low, high)
    }
}

/// The cells after a step, with what came and went.
struct CellUpdate {
    depth: Vec<f64>,
    max_depth: Vec<f64>,
    budget: VolumeBudget,
    /// The deepest water outside the sea (m).
    deepest_m: f64,
}

impl Stepper<'_> {
    fn consts(&self, dt: f64) -> StepConsts {
        StepConsts {
            dt,
            cell_m: self.grid.cell_m,
            manning_n: self.cfg.manning_n,
        }
    }

    fn end(&self, i: usize) -> PipeEnd {
        PipeEnd {
            bed: self.ground.bed[i],
            depth: self.flow.depth[i],
            sea: self.ground.sea[i],
        }
    }

    /// The two ends of a face between cells `low` and `high`; on an edge face only the cell
    /// inside the map is read. An open edge has a dry ghost cell at the bed of the inside
    /// cell; a closed edge, and the edge of a sea cell, has no pipe.
    fn ends(&self, edge: Edge, low: usize, high: usize) -> Option<(PipeEnd, PipeEnd)> {
        let ghost = |inside: PipeEnd| -> Option<PipeEnd> {
            (self.cfg.open_edges && !inside.sea).then_some(PipeEnd {
                depth: 0.0,
                ..inside
            })
        };
        match edge {
            Edge::Inside => Some((self.end(low), self.end(high))),
            Edge::Low => ghost(self.end(high)).map(|g| (g, self.end(high))),
            Edge::High => ghost(self.end(low)).map(|g| (self.end(low), g)),
        }
    }

    /// The Courant time step of the state.
    fn time_step(&self) -> f64 {
        let fastest = self.flow.fastest_m_per_s;
        if fastest > 0.0 {
            (COURANT * self.grid.cell_m / fastest).min(MAX_DT_S)
        } else {
            MAX_DT_S
        }
    }

    /// The new pipe on x-face `k` of row `y`.
    fn x_pipe(&self, k: usize, y: usize, dt: f64) -> Pipe {
        let g = self.grid;
        let edge = Edge::of(k, g.width);
        let low = g.cell(k.max(1) - 1, y);
        let high = g.cell(k.min(g.width - 1), y);
        let Some(ends) = self.ends(edge, low, high) else {
            return Pipe::default();
        };
        let f = self.flow;
        let i = g.x_face(k, y);
        let vel = f.u[i];
        let (along, across) = if edge == Edge::Inside {
            let corner = |j: usize| 0.5 * (f.qy[g.y_face(k - 1, j)] + f.qy[g.y_face(k, j)]);
            let along = Stencil {
                flux_low: 0.5 * (f.qx[i - 1] + f.qx[i]),
                vel_low: f.u[i - 1],
                flux_high: 0.5 * (f.qx[i] + f.qx[i + 1]),
                vel_high: f.u[i + 1],
            };
            let across = Stencil {
                flux_low: corner(y),
                vel_low: if y > 0 { f.u[g.x_face(k, y - 1)] } else { vel },
                flux_high: corner(y + 1),
                vel_high: if y + 1 < g.height {
                    f.u[g.x_face(k, y + 1)]
                } else {
                    vel
                },
            };
            (along, across)
        } else {
            (Stencil::STILL, Stencil::STILL)
        };
        let k = self.consts(dt);
        let vel = edge.outward(pipe_velocity(ends, vel, along, across, k));
        Pipe {
            vel,
            volume: pipe_volume(ends, vel, k),
        }
    }

    /// The new pipe on y-face `j` of column `x`.
    fn y_pipe(&self, x: usize, j: usize, dt: f64) -> Pipe {
        let g = self.grid;
        let edge = Edge::of(j, g.height);
        let low = g.cell(x, j.max(1) - 1);
        let high = g.cell(x, j.min(g.height - 1));
        let Some(ends) = self.ends(edge, low, high) else {
            return Pipe::default();
        };
        let f = self.flow;
        let i = g.y_face(x, j);
        let vel = f.v[i];
        let (along, across) = if edge == Edge::Inside {
            let corner = |k: usize| 0.5 * (f.qx[g.x_face(k, j - 1)] + f.qx[g.x_face(k, j)]);
            let along = Stencil {
                flux_low: 0.5 * (f.qy[g.y_face(x, j - 1)] + f.qy[i]),
                vel_low: f.v[g.y_face(x, j - 1)],
                flux_high: 0.5 * (f.qy[i] + f.qy[g.y_face(x, j + 1)]),
                vel_high: f.v[g.y_face(x, j + 1)],
            };
            let across = Stencil {
                flux_low: corner(x),
                vel_low: if x > 0 { f.v[i - 1] } else { vel },
                flux_high: corner(x + 1),
                vel_high: if x + 1 < g.width { f.v[i + 1] } else { vel },
            };
            (along, across)
        } else {
            (Stencil::STILL, Stencil::STILL)
        };
        let k = self.consts(dt);
        let vel = edge.outward(pipe_velocity(ends, vel, along, across, k));
        Pipe {
            vel,
            volume: pipe_volume(ends, vel, k),
        }
    }

    /// One step of length `dt`: the next state and the volumes that came and went.
    fn step(&self, dt: f64) -> (Flow, VolumeBudget) {
        let g = self.grid;
        let x_pipes = par_grid(g.width + 1, g.height, |k, y| self.x_pipe(k, y, dt));
        let y_pipes = par_grid(g.width, g.height + 1, |x, j| self.y_pipe(x, j, dt));
        let scale = par_grid(g.width, g.height, |x, y| {
            self.outflow_scale(x, y, &x_pipes, &y_pipes)
        });
        let moved = Moved {
            grid: g,
            x_pipes: &x_pipes,
            y_pipes: &y_pipes,
            scale: &scale,
        };
        let x_moved = par_grid(g.width + 1, g.height, |k, y| moved.x(k, y));
        let y_moved = par_grid(g.width, g.height + 1, |x, j| moved.y(x, j));
        let cells = self.update_cells(&x_moved, &y_moved, dt);
        let per_width =
            |volumes: &[f64]| -> Vec<f64> { volumes.iter().map(|v| v / (g.cell_m * dt)).collect() };
        let (qx, qy) = (per_width(&x_moved), per_width(&y_moved));
        let velocities = |pipes: &[Pipe]| -> Vec<f64> { pipes.iter().map(|p| p.vel).collect() };
        let (u, v) = (velocities(&x_pipes), velocities(&y_pipes));
        let fastest_pipe = u.iter().chain(&v).fold(0.0, |m: f64, s| m.max(s.abs()));
        let next = Flow {
            u,
            v,
            qx,
            qy,
            depth: cells.depth,
            max_depth: cells.max_depth,
            fastest_m_per_s: fastest_pipe + (GRAVITY * cells.deepest_m).sqrt(),
        };
        (next, cells.budget)
    }

    /// The factor `K` (at most 1) that brings the outflow of cell `(x, y)` within its water.
    fn outflow_scale(&self, x: usize, y: usize, x_pipes: &[Pipe], y_pipes: &[Pipe]) -> f64 {
        let g = self.grid;
        let i = g.cell(x, y);
        if self.ground.sea[i] {
            return 1.0;
        }
        let out = (-x_pipes[g.x_face(x, y)].volume).max(0.0)
            + x_pipes[g.x_face(x + 1, y)].volume.max(0.0)
            + (-y_pipes[g.y_face(x, y)].volume).max(0.0)
            + y_pipes[g.y_face(x, y + 1)].volume.max(0.0);
        let water = self.flow.depth[i] * g.cell_area();
        if out > water { water / out } else { 1.0 }
    }

    /// The cells after the pipe volumes, rain, infiltration and the sea, with the volumes of
    /// the sources and sinks summed in chunk order.
    fn update_cells(&self, x_moved: &[f64], y_moved: &[f64], dt: f64) -> CellUpdate {
        let g = self.grid;
        let chunks = par::map_chunks(g.height, CHUNK_ROWS, |rows: Range<usize>| {
            let mut part = CellUpdate {
                depth: Vec::with_capacity(rows.len() * g.width),
                max_depth: Vec::with_capacity(rows.len() * g.width),
                budget: VolumeBudget::default(),
                deepest_m: 0.0,
            };
            for y in rows {
                for x in 0..g.width {
                    let faces = g.face_volumes(x, y, x_moved, y_moved);
                    let d = self.cell_depth(x, y, faces, dt, &mut part.budget);
                    let i = g.cell(x, y);
                    if !self.ground.sea[i] {
                        part.deepest_m = part.deepest_m.max(d);
                    }
                    part.max_depth.push(self.flow.max_depth[i].max(d));
                    part.depth.push(d);
                }
            }
            part
        });
        let mut all = CellUpdate {
            depth: Vec::with_capacity(g.cells()),
            max_depth: Vec::with_capacity(g.cells()),
            budget: VolumeBudget::default(),
            deepest_m: 0.0,
        };
        for part in chunks {
            all.depth.extend_from_slice(&part.depth);
            all.max_depth.extend_from_slice(&part.max_depth);
            all.budget = all.budget.add(part.budget);
            all.deepest_m = all.deepest_m.max(part.deepest_m);
        }
        all
    }

    /// The depth of cell `(x, y)` after the step (steps 4 and 5 of the module doc), given the
    /// scaled volumes through its west, east, south and north faces.
    fn cell_depth(
        &self,
        x: usize,
        y: usize,
        faces: [f64; 4],
        dt: f64,
        budget: &mut VolumeBudget,
    ) -> f64 {
        let g = self.grid;
        let area = g.cell_area();
        let i = g.cell(x, y);
        let [west, east, south, north] = faces;
        let flowed = self.flow.depth[i] + (west - east + south - north) / area;
        if self.ground.sea[i] {
            let fixed = self.ground.sea_depth(i);
            budget.sea_exchange_m3 += (fixed - flowed) * area;
            return fixed;
        }
        budget.edge_outflow_m3 += g.edge_outflow(x, y, faces);
        let weight = self.ground.rain_weight.as_ref().map_or(1.0, |w| w[i]);
        let rain = self.cfg.rain_m_per_s * weight * dt;
        let wet = flowed.max(0.0) + rain;
        let loss = (self.cfg.loss_m_per_s * dt).min(wet);
        budget.rain_m3 += rain * area;
        budget.infiltration_m3 += loss * area;
        wet - loss
    }
}

/// `value(x, y)` for every item of a `row_len x rows` array, in parallel chunks of
/// [`CHUNK_ROWS`] rows.
fn par_grid<T: Copy + Send>(
    row_len: usize,
    rows: usize,
    value: impl Fn(usize, usize) -> T + Sync,
) -> Vec<T> {
    let chunks = par::map_chunks(rows, CHUNK_ROWS, |ys: Range<usize>| {
        let mut out = Vec::with_capacity(ys.len() * row_len);
        for y in ys {
            out.extend((0..row_len).map(|x| value(x, y)));
        }
        out
    });
    let mut all = Vec::with_capacity(rows * row_len);
    for c in chunks {
        all.extend_from_slice(&c);
    }
    all
}

// ---------------------------------------------------------------------------------------------
// The node.

/// Rain rate default (mm/h): a cloudburst, so streams form within the default duration.
const DEFAULT_RAIN_MM_PER_H: f64 = 50.0;
/// Manning roughness default (s/m^(1/3)): natural channels with some stones and weeds
/// (Chow 1959, "Open-channel hydraulics", table 5-6).
const DEFAULT_MANNING_N: f64 = 0.035;
/// Simulation resolution default: the run time grows with the cube of S, so the node does not
/// follow the build or preview setting (S 512 takes minutes, S 1024 most of an hour).
pub const DEFAULT_SIM_RES: i64 = 256;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "duration",
        "Duration",
        ParamKind::Float {
            min: 0.0,
            max: 172_800.0,
            soft_min: 60.0,
            soft_max: 3600.0,
            default: 1800.0,
            step: 0.0,
            unit: Unit::Seconds,
            log: false,
        },
    )
    .group("Simulation")
    .help("Simulated time in seconds. Longer runs let the water travel further and settle in the hollows.")
    .mutation(0.3),
    number("rain_rate", "Rain rate", (0.0, 1000.0), (0.0, 100.0), DEFAULT_RAIN_MM_PER_H)
        .group("Water")
        .help("Rain in millimetres per hour. The rain mask, when wired, scales it per pixel.")
        .mutation(0.3),
    metres("initial_depth", "Initial depth", (0.0, 1000.0), (0.0, 2.0), 0.0)
        .group("Water")
        .help("Water depth at the start, in metres. With the water mask wired, the depth is this value times the mask; else it is the same everywhere."),
    number("infiltration", "Infiltration", (0.0, 1000.0), (0.0, 50.0), 0.0)
        .group("Water")
        .help("Water that soaks into the ground, in millimetres per hour. It removes water everywhere at this rate."),
    number("roughness", "Roughness", (0.0, 0.5), (0.01, 0.1), DEFAULT_MANNING_N)
        .group("Water")
        .help("Manning's roughness of the ground. 0.01 is smooth rock, 0.035 a natural stream bed, 0.1 dense brush. Rougher ground slows the water."),
    flag("open_edges", "Open edges", true)
        .group("Edges")
        .help("On: water leaves the map at its edges. Off: the edges are walls and the water stays."),
    flag("sea", "Sea at sea level", true)
        .group("Edges")
        .help("On: ground below the world sea level is sea. The sea keeps its level and takes the water that reaches it."),
    metres("wet_depth", "Wet depth", (0.001, 100.0), (0.01, 1.0), 0.05)
        .group("Masks")
        .help("Water depth that gives a full water mask, in metres. Thinner water gives a partial mask."),
    int(SIM_RES, "Simulation resolution", 0, 8192, DEFAULT_SIM_RES)
        .group("Simulation")
        .help("Pixels across the world for the solve. The run time grows with the cube of this value. 0 uses the build setting."),
];

/// A whole run at S costs about 100 ns per cell and step on 4 cores, and finer grids also need
/// shorter steps, so the default S is low; the largest is 4096 (about 2 GB of state, estimate:
/// 16 f64 values per cell).
const GLOBAL: Locality = Locality::Global {
    base_res: 128,
    default_res: 256,
    max_res: 4096,
};

pub static SPEC: NodeSpec = NodeSpec {
    help: "Lets water flow over the terrain for a set time: rain and the starting water run \
           downhill, fill hollows, form streams and leave at open edges or into the sea. \
           Gives the water depth, its velocity, a water mask and a mask of every place the \
           water reached. The volume of water is kept exactly, apart from the rain, the \
           infiltration, the sea and the edges.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("rain", "Rain", PortKind::Mask).optional(),
        InputSpec::new("water", "Water", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("water_surface", "Water surface", PortKind::Height),
        OutputSpec::new("water_depth", "Water depth", PortKind::Height),
        OutputSpec::new("velocity", "Velocity", PortKind::Vector2),
        OutputSpec::new("water", "Water", PortKind::Mask),
        OutputSpec::new("wetted", "Wetted", PortKind::Mask),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: GLOBAL,
    primary: Some(("height", "water_surface")),
    // Measured (CLI release build, 4 cores shared with other builds): the default run (S 256,
    // 1800 s, hills of 8 km) takes about 4 s, 60 us per cell of S; deep water costs more.
    cost: NodeCost {
        ns_per_px: 60_000.0,
        mem_layers: 16,
    },
    ..NodeSpec::new("water.water_flow", "Water Flow", "water")
};

/// The settings of the node, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub duration_s: f64,
    pub rain_mm_per_h: f64,
    pub initial_depth_m: f64,
    pub infiltration_mm_per_h: f64,
    pub manning_n: f64,
    pub open_edges: bool,
    pub sea: bool,
    pub wet_depth_m: f64,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Settings {
            duration_s: non_negative(p, "duration")?,
            rain_mm_per_h: non_negative(p, "rain_rate")?,
            initial_depth_m: non_negative(p, "initial_depth")?,
            infiltration_mm_per_h: non_negative(p, "infiltration")?,
            manning_n: non_negative(p, "roughness")?,
            open_edges: p.bool("open_edges")?,
            sea: p.bool("sea")?,
            wet_depth_m: non_negative(p, "wet_depth")?.max(1e-6),
        })
    }

    /// The solver settings.
    pub fn flow_cfg(&self) -> FlowCfg {
        FlowCfg {
            duration_s: self.duration_s,
            rain_m_per_s: self.rain_mm_per_h * MM_PER_HOUR_TO_M_PER_S,
            loss_m_per_s: self.infiltration_mm_per_h * MM_PER_HOUR_TO_M_PER_S,
            manning_n: self.manning_n,
            open_edges: self.open_edges,
        }
    }
}

/// A parameter that must be finite and 0 or more.
fn non_negative(p: &Params, id: &str) -> Result<f64, NodeError> {
    let v = p.float(id)?;
    if v.is_finite() && v >= 0.0 {
        Ok(v)
    } else {
        Err(NodeError::bad_param(
            id,
            format!("Water Flow: `{id}` must be 0 or more, got {v}"),
        ))
    }
}

/// The `prepare` result: the water at S.
#[derive(Clone)]
pub struct WaterFlowState {
    /// Depth at the end of the run (m).
    pub depth: Arc<Field>,
    /// Velocity at the cell centres at the end of the run (m/s, east and north).
    pub velocity: Arc<Field>,
    /// Highest depth of the run (m).
    pub max_depth: Arc<Field>,
    pub report: FlowReport,
}

impl SimState for WaterFlowState {
    fn bytes(&self) -> u64 {
        self.depth.bytes() + self.velocity.bytes() + self.max_depth.bytes()
    }

    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "depth" => Some(&self.depth),
            "velocity" => Some(&self.velocity),
            "max_depth" => Some(&self.max_depth),
            _ => None,
        }
    }
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let s = Settings::from_params(ctx.p())?;
    let height = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let r = height.region;
    let grid = Grid {
        width: r.w as usize,
        height: r.h as usize,
        cell_m: r.px,
    };
    let to_f64 = |v: Vec<f32>| -> Vec<f64> { v.into_iter().map(f64::from).collect() };
    let ground = Ground::new(
        to_f64(height_on(height, r)),
        mask_on(ctx.field("rain"), r, 0.0).map(to_f64),
        s.sea.then(|| f64::from(ctx.world().sea_level)),
    );
    let start: Vec<f64> = match mask_on(ctx.field("water"), r, 0.0) {
        Some(m) => m
            .into_iter()
            .map(|w| f64::from(w) * s.initial_depth_m)
            .collect(),
        None => vec![s.initial_depth_m; grid.cells()],
    };
    let (flow, report) = {
        let c = &*ctx;
        simulate(grid, &ground, start, &s.flow_cfg(), |progress| {
            c.progress(progress);
            c.cancelled()
        })?
    };
    if report.hit_step_limit {
        ctx.warn(format!(
            "Water Flow: stopped after {MAX_STEPS} steps at {:.0} s of {:.0} s. Use a shorter duration or a lower simulation resolution.",
            report.time_s, s.duration_s
        ));
    }
    ctx.stat("steps", f64::from(report.steps));
    ctx.stat("time_s", report.time_s);
    ctx.stat("volume_m3", flow.volume(grid, &ground));
    ctx.stat("rain_m3", report.budget.rain_m3);
    ctx.stat("edge_outflow_m3", report.budget.edge_outflow_m3);
    ctx.stat("sea_exchange_m3", report.budget.sea_exchange_m3);
    Ok(GlobalState::new(state_of(grid, r, &flow, report)?))
}

/// The state fields (f32) of a finished run.
fn state_of(
    grid: Grid,
    r: Region,
    flow: &Flow,
    report: FlowReport,
) -> Result<WaterFlowState, NodeError> {
    let to_f32 = |v: &[f64]| -> Vec<f32> { v.iter().map(|d| *d as f32).collect() };
    let mut velocity = Vec::with_capacity(2 * grid.cells());
    for y in 0..grid.height {
        for x in 0..grid.width {
            let [east, north] = flow.cell_velocity(grid, x, y);
            velocity.extend([east as f32, north as f32]);
        }
    }
    Ok(WaterFlowState {
        depth: Arc::new(field_of(FieldKind::Height, r, to_f32(&flow.depth))?),
        velocity: Arc::new(Field::from_vec(FieldKind::Vector2, r, 2, &velocity)?),
        max_depth: Arc::new(field_of(FieldKind::Height, r, to_f32(&flow.max_depth))?),
        report,
    })
}

/// A state field on region `r`: exact on the same grid, bilinear when finer, area average
/// when coarser.
fn sample(f: &Field, r: Region) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::Bilinear
    };
    resample(f, r, filter)
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = Settings::from_params(ctx.p())?;
    let st = ctx
        .global::<WaterFlowState>()
        .ok_or_else(|| NodeError::Contract("Water Flow: no prepare state".into()))?
        .clone();
    let ground = height_on(input(ctx, "height")?, r);
    let depth: Vec<f32> = sample(&st.depth, r)
        .data()
        .iter()
        .map(|d| d.max(0.0))
        .collect();
    let max_depth = sample(&st.max_depth, r);
    let mask = |d: f32| fmath::saturate(d / s.wet_depth_m as f32);
    let water: Vec<f32> = depth.iter().map(|d| mask(*d)).collect();
    let wetted: Vec<f32> = max_depth.data().iter().map(|d| mask(*d)).collect();
    let surface: Vec<f32> = ground.iter().zip(&depth).map(|(g, d)| g + d).collect();
    let velocity = sample(&st.velocity, r);
    let water_f = Arc::new(field_of(FieldKind::Mask, r, water)?);
    let wetted_f = field_of(FieldKind::Mask, r, wetted)?;
    let depth_f = Arc::new(field_of(FieldKind::Height, r, depth)?);
    let masks = mask_set(
        None,
        r,
        vec![("water", water_f.clone()), ("water_depth", depth_f.clone())],
    )?;
    ctx.cancelled()?;
    ctx.stat("steps", f64::from(st.report.steps));
    ctx.set("water_surface", field_of(FieldKind::Height, r, surface)?);
    ctx.set("water_depth", depth_f);
    ctx.set("velocity", velocity);
    ctx.set("water", water_f);
    ctx.set("wetted", wetted_f);
    ctx.set("masks", masks);
    Ok(())
}

/// Water Flow.
pub struct WaterFlow;

impl Node for WaterFlow {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn conformance(&self) -> ConformanceCfg {
        // Small sizes: every run is a whole simulation of up to an hour at S.
        ConformanceCfg {
            size: 64,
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

    fn closed(duration_s: f64, manning_n: f64) -> FlowCfg {
        FlowCfg {
            duration_s,
            rain_m_per_s: 0.0,
            loss_m_per_s: 0.0,
            manning_n,
            open_edges: false,
        }
    }

    fn dry_ground(bed: Vec<f64>) -> Ground {
        Ground::new(bed, None, None)
    }

    fn run(grid: Grid, ground: &Ground, depth: Vec<f64>, cfg: &FlowCfg) -> (Flow, FlowReport) {
        simulate(grid, ground, depth, cfg, |_| Ok(())).expect("run")
    }

    /// A dam break on a flat dry bed: one metre of still water west of the middle of a
    /// channel 1200 cells of 0.5 m long and 3 cells wide, after `t` seconds.
    fn dam_break(t: f64) -> (Grid, Flow) {
        let grid = Grid {
            width: DAM_CELLS,
            height: 3,
            cell_m: DAM_CELL_M,
        };
        let ground = dry_ground(vec![0.0; grid.cells()]);
        let depth = (0..grid.cells())
            .map(|i| {
                if i % DAM_CELLS < DAM_CELLS / 2 {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        let (flow, _) = run(grid, &ground, depth, &closed(t, 0.0));
        (grid, flow)
    }

    const DAM_CELLS: usize = 1200;
    const DAM_CELL_M: f64 = 0.5;

    /// Distance (m) from the dam to the last cell of the middle row deeper than `depth`.
    fn front_m(grid: Grid, flow: &Flow, depth: f64) -> f64 {
        let last = (0..grid.width)
            .rev()
            .find(|&x| flow.depth[grid.cell(x, 1)] > depth)
            .unwrap_or(0);
        (last + 1 - grid.width / 2) as f64 * grid.cell_m
    }

    /// Ritter (1892): the speed of the contour of depth `eps h0` of a dam break on a dry bed:
    /// `h = (2 c0 - x/t)^2 / 9g`, so `x/t = c0 (2 - 3 sqrt(eps))`; the front itself is `2 c0`.
    fn ritter_contour_speed(eps: f64) -> f64 {
        GRAVITY.sqrt() * (2.0 - 3.0 * eps.sqrt())
    }

    #[test]
    fn dam_break_front_moves_at_the_ritter_speed() {
        let (t1, t2) = (20.0, 40.0);
        let (grid, early) = dam_break(t1);
        let (_, late) = dam_break(t2);
        for eps in [1e-2, 1e-3] {
            let speed = (front_m(grid, &late, eps) - front_m(grid, &early, eps)) / (t2 - t1);
            let ritter = ritter_contour_speed(eps);
            println!(
                "contour {eps}: {speed:.3} m/s, Ritter {ritter:.3} m/s ({:+.1} %); front 2 c0 = {:.3} m/s",
                100.0 * (speed / ritter - 1.0),
                2.0 * GRAVITY.sqrt()
            );
            assert!(
                (speed / ritter - 1.0).abs() < 0.10,
                "contour {eps}: {speed} against {ritter}"
            );
        }
        let at_dam = late.depth[grid.cell(DAM_CELLS / 2, 1)];
        assert!(
            (at_dam - 4.0 / 9.0).abs() < 0.01,
            "depth at the dam {at_dam}, Ritter 4/9"
        );
    }

    /// Ritter (1892): the depth of a dam break of one metre on a dry bed at `x` metres from
    /// the dam after `t` seconds.
    fn ritter_depth(x: f64, t: f64) -> f64 {
        let c0 = GRAVITY.sqrt();
        let xi = (x / t).clamp(-c0, 2.0 * c0);
        fmath::powi64(2.0 * c0 - xi, 2) / (9.0 * GRAVITY)
    }

    #[test]
    fn dam_break_profile_follows_ritter() {
        let t = 40.0;
        let (grid, flow) = dam_break(t);
        let dam = (DAM_CELLS / 2) as f64 * DAM_CELL_M;
        let squares: f64 = (0..DAM_CELLS)
            .map(|x| {
                let at = (x as f64 + 0.5) * DAM_CELL_M - dam;
                fmath::powi64(flow.depth[grid.cell(x, 1)] - ritter_depth(at, t), 2)
            })
            .sum();
        let rms = (squares / DAM_CELLS as f64).sqrt();
        assert!(rms < 0.005, "rms {rms} m against Ritter");
        // For the figure of the handoff note (docs/dev/m5/hl30-dam-break.png).
        if let Ok(path) = std::env::var("TERRANE_HL30_PROFILE") {
            let rows: String = (0..DAM_CELLS)
                .map(|x| {
                    let at = (x as f64 + 0.5) * DAM_CELL_M - dam;
                    let depth = flow.depth[grid.cell(x, 1)];
                    format!("{at},{depth},{}\n", ritter_depth(at, t))
                })
                .collect();
            std::fs::write(path, rows).expect("profile file");
        }
    }

    /// A 64 x 64 grid of 10 m cells with hills and hollows.
    fn bumpy() -> (Grid, Vec<f64>) {
        let grid = Grid {
            width: 64,
            height: 64,
            cell_m: 10.0,
        };
        let bed = (0..grid.cells())
            .map(|i| {
                let (x, y) = ((i % 64) as f64, (i / 64) as f64);
                20.0 * fmath::sin64(x * 0.21) * fmath::cos64(y * 0.17) + 0.3 * x
            })
            .collect();
        (grid, bed)
    }

    /// Two metres of water on a square of the bumpy grid, nothing elsewhere.
    fn water_square(grid: Grid) -> Vec<f64> {
        (0..grid.cells())
            .map(|i| {
                let (x, y) = (i % grid.width, i / grid.width);
                if (10..30).contains(&x) && (20..44).contains(&y) {
                    2.0
                } else {
                    0.0
                }
            })
            .collect()
    }

    #[test]
    fn volume_is_kept_without_sources_and_sinks() {
        let (grid, bed) = bumpy();
        let ground = dry_ground(bed);
        let start = water_square(grid);
        let before = Flow::still(grid, &ground, start.clone()).volume(grid, &ground);
        let (flow, report) = run(grid, &ground, start, &closed(1800.0, DEFAULT_MANNING_N));
        let after = flow.volume(grid, &ground);
        let error = (after - before).abs() / before;
        println!("{} steps, relative volume error {error:.2e}", report.steps);
        assert!(report.steps > 100);
        assert!(error < 1e-6, "relative volume error {error}");
        assert!(flow.depth.iter().all(|d| *d >= 0.0));
    }

    #[test]
    fn volume_budget_explains_rain_infiltration_sea_and_edges() {
        let (grid, bed) = bumpy();
        let rain_weight = (0..grid.cells()).map(|i| (i % 3) as f64 / 2.0).collect();
        let ground = Ground::new(bed, Some(rain_weight), Some(-10.0));
        let start = water_square(grid);
        let before = Flow::still(grid, &ground, start.clone()).volume(grid, &ground);
        let cfg = FlowCfg {
            duration_s: 1800.0,
            rain_m_per_s: 50.0 * MM_PER_HOUR_TO_M_PER_S,
            loss_m_per_s: 5.0 * MM_PER_HOUR_TO_M_PER_S,
            manning_n: DEFAULT_MANNING_N,
            open_edges: true,
        };
        let (flow, report) = run(grid, &ground, start, &cfg);
        let b = report.budget;
        assert!(b.rain_m3 > 0.0 && b.infiltration_m3 > 0.0);
        assert!(b.edge_outflow_m3 > 0.0 && b.sea_exchange_m3 < 0.0);
        let after = flow.volume(grid, &ground);
        let turnover = before + b.rain_m3;
        let error = (after - before - b.net_m3()).abs() / turnover;
        assert!(error < 1e-6, "budget error {error}");
    }

    #[test]
    fn still_lake_stays_still() {
        let grid = Grid {
            width: 32,
            height: 32,
            cell_m: 5.0,
        };
        let bed: Vec<f64> = (0..grid.cells())
            .map(|i| {
                let (x, y) = ((i % 32) as f64 - 15.5, (i / 32) as f64 - 15.5);
                0.05 * (x * x + y * y)
            })
            .collect();
        let level = 6.0;
        let start = bed.iter().map(|b| (level - b).max(0.0)).collect();
        let ground = dry_ground(bed);
        let (flow, _) = run(grid, &ground, start, &closed(600.0, DEFAULT_MANNING_N));
        assert!(flow.u.iter().chain(&flow.v).all(|v| *v == 0.0));
        for (d, b) in flow.depth.iter().zip(&ground.bed) {
            if *d > 0.0 {
                assert!((b + d - level).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn rain_gathers_in_the_valley_and_leaves_at_the_edge() {
        // A valley along y, sloping down to the south edge.
        let grid = Grid {
            width: 48,
            height: 48,
            cell_m: 20.0,
        };
        let bed = (0..grid.cells())
            .map(|i| {
                let (x, y) = ((i % 48) as f64, (i / 48) as f64);
                2.0 * (x - 23.5).abs() + 0.5 * y
            })
            .collect();
        let ground = dry_ground(bed);
        let cfg = FlowCfg {
            duration_s: 3600.0,
            rain_m_per_s: 30.0 * MM_PER_HOUR_TO_M_PER_S,
            open_edges: true,
            ..closed(0.0, DEFAULT_MANNING_N)
        };
        let (flow, report) = run(grid, &ground, vec![0.0; grid.cells()], &cfg);
        let valley = flow.depth[grid.cell(23, 10)];
        let slope = flow.depth[grid.cell(5, 10)];
        assert!(valley > 10.0 * slope, "valley {valley} m, slope {slope} m");
        let [_, north] = flow.cell_velocity(grid, 23, 10);
        assert!(north < 0.0, "the stream flows south: {north}");
        assert!(report.budget.edge_outflow_m3 > 0.0);
    }

    #[test]
    fn sea_keeps_its_level() {
        let (grid, bed) = bumpy();
        let ground = Ground::new(bed, None, Some(0.0));
        let (flow, _) = run(
            grid,
            &ground,
            water_square(grid),
            &closed(600.0, DEFAULT_MANNING_N),
        );
        for (i, b) in ground.bed.iter().enumerate() {
            if *b < 0.0 {
                assert_eq!(flow.depth[i], -b);
            }
        }
    }

    #[test]
    fn same_bits_for_every_thread_count() {
        use terrane_core::eval::threads::EvalPool;
        let (grid, bed) = bumpy();
        let ground = Ground::new(bed, None, Some(-5.0));
        let cfg = FlowCfg {
            duration_s: 900.0,
            rain_m_per_s: 40.0 * MM_PER_HOUR_TO_M_PER_S,
            open_edges: true,
            ..closed(0.0, DEFAULT_MANNING_N)
        };
        let result = |threads: u32| {
            let pool = EvalPool::new("t-pipes", threads, 0).expect("pool");
            pool.install(|| run(grid, &ground, water_square(grid), &cfg))
        };
        let one = result(1);
        for threads in [2, 4, 7] {
            assert_eq!(result(threads), one, "{threads} threads");
        }
    }

    #[test]
    fn cancel_stops_the_run() {
        let (grid, bed) = bumpy();
        let ground = dry_ground(bed);
        let mut ticks = 0;
        let r = simulate(
            grid,
            &ground,
            water_square(grid),
            &closed(600.0, 0.03),
            |_| {
                ticks += 1;
                if ticks > 3 {
                    Err(NodeError::Cancelled)
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }

    #[test]
    fn cube_root_matches_libm() {
        for x in [1e-3, 0.0123, 0.5, 1.0, 2.0, 7.7, 123.4, 1e4] {
            let (fast, exact) = (cube_root(x), fmath::cbrt64(x));
            assert!(
                (fast / exact - 1.0).abs() < 1e-12,
                "{x}: {fast} against {exact}"
            );
        }
    }

    #[test]
    fn wrong_map_size_is_an_error() {
        let (grid, bed) = bumpy();
        let ground = dry_ground(bed);
        let r = simulate(grid, &ground, vec![0.0; 3], &closed(1.0, 0.0), |_| Ok(()));
        assert!(matches!(r, Err(NodeError::Failed(_))));
    }

    // ---- the node

    use terrane_core::ctx::{LevelInfo, MemBackend};
    use terrane_core::eval::global::prepare_region;
    use terrane_core::params::ParamValue;
    use terrane_core::world::WorldInfo;

    #[test]
    fn the_default_solve_is_at_s_256_in_previews_and_builds() {
        // the app's preview cap (512) and the build's context (1024 to 4096) would make the
        // default run take minutes to hours: the node's own default caps S
        use terrane_core::ctx::Quality;
        use terrane_core::eval::global::sim_res;
        use terrane_core::eval::request::EvalOpts;
        let p = Params::defaults(SPEC.params);
        let none = Params::new();
        let preview = EvalOpts {
            quality: Quality::Preview,
            context_res: 1024,
            preview_sim_res: Some(512),
            ..EvalOpts::default()
        };
        for opts in [preview, EvalOpts::build(1024), EvalOpts::build(4096)] {
            assert_eq!(sim_res(&SPEC, &p, &none, &opts), Some(256));
        }
        let finer = p.clone().with(SIM_RES, ParamValue::Int(1024));
        assert_eq!(
            sim_res(&SPEC, &finer, &none, &EvalOpts::build(4096)),
            Some(1024)
        );
    }

    /// A 2 km world with a valley falling to the south.
    fn world() -> WorldInfo {
        WorldInfo {
            rect: terrane_core::region::DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(2048.0)),
            height_range: (0.0, 300.0),
            ..WorldInfo::default()
        }
    }

    fn valley(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            (0.08 * (p.x - 1024.0).abs() + 0.05 * p.y + 5.0 * fmath::sin64(p.x * 0.01)) as f32
        })
    }

    fn node_params() -> Params {
        Params::defaults(SPEC.params)
            .with("duration", ParamValue::Float(3600.0))
            .with("rain_rate", ParamValue::Float(60.0))
    }

    fn prepared() -> GlobalState {
        let w = world();
        let pr = prepare_region(&w, 64);
        let mut b = MemBackend::new(&SPEC, pr)
            .with_world(w)
            .with_params(&node_params())
            .expect("params")
            .input("height", valley(pr));
        b.run_prepare(&WaterFlow).expect("prepare")
    }

    fn tile(g: &GlobalState, r: Region) -> MemBackend {
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(world())
            .with_params(&node_params())
            .expect("params")
            .input("height", valley(r))
            .global(g.clone())
            .with_level(LevelInfo::FINAL);
        b.run(&WaterFlow).expect("eval");
        b
    }

    fn at(f: &Field, x: u32, y: u32, c: u8) -> f32 {
        f.get(x, y, c).expect("inside the field")
    }

    fn out(b: &MemBackend, id: &str) -> Arc<Field> {
        b.output_field(id)
            .cloned()
            .unwrap_or_else(|| panic!("no `{id}`"))
    }

    #[test]
    fn node_tiles_equal_the_whole_region() {
        let g = prepared();
        let whole = Region::on_grid(8.0, 0, 0, 256, 256);
        let w = tile(&g, whole);
        for (ix, iy) in [(0, 0), (128, 0), (0, 128), (128, 128)] {
            let r = Region::on_grid(8.0, ix, iy, 128, 128);
            let t = tile(&g, r);
            for id in [
                "water_surface",
                "water_depth",
                "velocity",
                "water",
                "wetted",
            ] {
                let a = out(&t, id);
                let b = out(&w, id);
                for y in 0..128 {
                    for x in 0..128 {
                        let (wx, wy) = (x + ix as u32, y + iy as u32);
                        for c in 0..a.channels {
                            assert_eq!(
                                at(&a, x, y, c).to_bits(),
                                at(&b, wx, wy, c).to_bits(),
                                "{id} at {wx}, {wy}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn node_gives_a_stream_in_the_valley() {
        let g = prepared();
        let r = Region::on_grid(16.0, 0, 0, 128, 128);
        let b = tile(&g, r);
        let depth = out(&b, "water_depth");
        let surface = out(&b, "water_surface");
        let ground = valley(r);
        let (mid, side) = (at(&depth, 64, 64, 0), at(&depth, 20, 64, 0));
        assert!(mid > 5.0 * side.max(1e-4), "valley {mid} m, side {side} m");
        assert_eq!(at(&surface, 64, 64, 0), at(&ground, 64, 64, 0) + mid);
        assert!(at(&out(&b, "wetted"), 64, 64, 0) >= at(&out(&b, "water"), 64, 64, 0));
        assert!(at(&out(&b, "velocity"), 64, 64, 1) < 0.0, "flows south");
        assert!(b.validate_outputs().is_ok());
    }

    /// The friction step gives Manning's velocity `h^(2/3) S^(1/2) / n` in the steady state of
    /// a uniform slope, for short and long time steps alike.
    #[test]
    fn friction_gives_the_manning_velocity_for_every_time_step() {
        let (h, slope, n): (f64, f64, f64) = (0.01, 0.03, DEFAULT_MANNING_N);
        let manning = cube_root(h * h) * slope.sqrt() / n;
        for dt in [0.05, 1.0, 25.0] {
            let a = dt * GRAVITY * n * n / (h * cube_root(h));
            let mut v = 0.0;
            for _ in 0..10_000 {
                v = implicit_friction(v + dt * GRAVITY * slope, a);
            }
            assert!(
                (v / manning - 1.0).abs() < 1e-6,
                "dt {dt}: {v} m/s against Manning {manning} m/s"
            );
        }
    }

    /// A meandering valley that slopes south, with a side valley from the north-east, on a
    /// square of 1280 m sampled with `cells` cells per side (structural rule 4).
    fn meander(cells: usize) -> (Grid, Ground) {
        let cell_m = 1280.0 / cells as f64;
        let grid = Grid {
            width: cells,
            height: cells,
            cell_m,
        };
        let bed = (0..grid.cells())
            .map(|i| {
                let x = ((i % cells) as f64 + 0.5) * cell_m;
                let y = ((i / cells) as f64 + 0.5) * cell_m;
                let main = (x - 640.0 - 150.0 * fmath::sin64(y / 300.0)).abs();
                let side = (x - 0.8 * y - 400.0).abs();
                0.03 * y + 0.05 * main.min(side + 6.0)
            })
            .collect();
        (grid, Ground::new(bed, None, None))
    }

    /// Plan 2.3 rule 4 for a simulation (structural): the streams (depth above 5 cm) at S 64,
    /// dilated by 2 cells, cover at least 80 % of the streams at S 128, as for erosion. With
    /// the first friction step (friction from the predicted velocity) the coarse grid took
    /// steps of about 20 s, its sheet flow was too slow and only 43 % were covered; now
    /// about 100 %.
    #[test]
    fn streams_at_64_cover_the_streams_at_128() {
        let cfg = FlowCfg {
            duration_s: 1800.0,
            rain_m_per_s: 30.0 * MM_PER_HOUR_TO_M_PER_S,
            open_edges: true,
            ..closed(0.0, DEFAULT_MANNING_N)
        };
        let stream = |cells: usize| {
            let (grid, ground) = meander(cells);
            let (flow, _) = run(grid, &ground, vec![0.0; grid.cells()], &cfg);
            flow.depth.iter().map(|d| *d > 0.05).collect::<Vec<bool>>()
        };
        let (coarse, fine) = (stream(64), stream(128));
        let near_coarse = |x: usize, y: usize| {
            let (cx, cy) = ((x / 2) as i64, (y / 2) as i64);
            (-2..=2).any(|dy| {
                (-2..=2).any(|dx| {
                    let (nx, ny) = (cx + dx, cy + dy);
                    (0..64).contains(&nx)
                        && (0..64).contains(&ny)
                        && coarse[(ny * 64 + nx) as usize]
                })
            })
        };
        let wet: Vec<usize> = (0..fine.len()).filter(|i| fine[*i]).collect();
        let covered = wet
            .iter()
            .filter(|i| near_coarse(*i % 128, *i / 128))
            .count();
        let share = covered as f64 / wet.len().max(1) as f64;
        println!(
            "{} stream cells at S 128, {:.1} % covered",
            wet.len(),
            100.0 * share
        );
        assert!(wet.len() > 200, "too few stream cells: {}", wet.len());
        assert!(share >= 0.8, "coverage {share}");
    }

    #[test]
    fn negative_parameters_are_refused() {
        let p = node_params().with("duration", ParamValue::Float(-1.0));
        let e = Settings::from_params(&p).expect_err("negative duration");
        assert!(e.to_string().contains("duration"), "{e}");
    }
}
