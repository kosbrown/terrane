//! Lava Flow (`landform.lava_flow`): lava runs down from the vents, spreads, cools and stops.
//!
//! **Method** (own implementation from published physics). Lava is a Bingham fluid: it moves only
//! where it is thicker than a critical thickness, `yield strength / (density g sin slope)`
//! (Hulme 1974, "The interpretation of lava flow morphology", Geophys. J. R. Astr. Soc. 39). On a
//! grid, every cell passes lava to its lower neighbours by the difference of the lava surfaces,
//! with the flow of a Bingham sheet, `1 - 1.5 r + 0.5 r^3` with `r` = critical thickness over
//! thickness (Miyamoto and Sasaki 1997, Computers and Geosciences 23; Vicari et al. 2007,
//! Environmental Modelling and Software 22). Cooling raises the yield strength: with the distance
//! from the vent, so that a flow stops at its length, and with the time the lava stands still, so
//! that the edges freeze first. When the vent dries up, the middle drains and the frozen edges
//! stay as levees.
//!
//! - `prepare` at S on the world plus the 5 % margin. The solve runs on blocks of pixels of S of
//!   about an eighth of the flow width, so the picture depends little on S. Time is in units of
//!   the speed of free lava (1 m per unit): only the final shape counts. Uneven ground and an
//!   uneven yield strength, both world-locked noise, make the flows split and join. Lava only
//!   moves from a higher surface to a lower one, and no volume is made or lost: what leaves the
//!   grid or stops at the water is in the [`Budget`].
//! - A crater whose gap goes down to its floor holds no lava lake, and the first flow would close
//!   it like a dam. There the lava covers the floor behind the flow up to the way out (when
//!   Crater lake is above 0). Like a lava lake, this lava is not in the volume of the flows.
//! - Lakes stop the lava like the sea ([`lakes`]): a priority flood before the solve finds them, and
//!   one after it finds where the water is then.
//! - Tile phase, pointwise per pixel: the thickness, distance, heat and bed of the solve are
//!   sampled with a cubic B-spline at a point shifted by fine noise (uneven edges), the thickness
//!   gets a steep front, fills the small hollows of the fine ground and carries ropes and blocks.
//!
//! **Determinism.** The outflow of each cell is computed from the state at the start of a step in
//! fixed chunks; the transfers are added in cell order on one thread. Same bits for every thread
//! count.

use crate::common::num;
use crate::landform::wpos;
use glam::DVec2;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx, Quality};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::NoiseKey;
use terrane_core::ops::distance::edt_banded;
use terrane_core::ops::flow::priority_flood::{Grid, Outlets, priority_flood};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::ops::{fmath, hash, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::framework::SIM_RES;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

mod lakes;
use lakes::{After, Before};
pub use lakes::{Pool, PoolKind, Pools};

/// Salts of the noise layers and random numbers.
const SALT_GROUND: u32 = 0x4c56_0001;
const SALT_YIELD: u32 = 0x4c56_0002;
const SALT_EDGE_X: u32 = 0x4c56_0003;
const SALT_EDGE_Y: u32 = 0x4c56_0004;
const SALT_BLOCKS: u32 = 0x4c56_0005;
const SALT_ROPES: u32 = 0x4c56_0006;
const SALT_VENTS: u32 = 0x4c56_0007;
const SALT_STEAM: u32 = 0x4c56_0008;

/// The slope (tangent) on which a flow has about the thickness of the setting.
const REFERENCE_SLOPE: f64 = 0.2;
/// Added to every slope in the critical thickness, so that lava on flat ground stays bounded.
const FLAT_SLOPE: f64 = 0.06;
/// Cells across the width of a flow in the solve.
const CELLS_PER_WIDTH: f64 = 8.0;
/// A flow is at least this many cells wide.
const MIN_CELLS_PER_WIDTH: f64 = 2.5;
/// Most cells along the length of a flow in the solve.
const MAX_CELLS_PER_LENGTH: f64 = 500.0;
/// Courant number of a step (free lava moves this share of a cell).
const COURANT: f64 = 0.5;
/// A cell passes at most this share of a surface difference to a neighbour in one step, so four
/// neighbours together never raise a cell above the lowest of them.
const MAX_LEVEL_SHARE: f64 = 0.2;
/// Lava thinner than this times its critical thickness stands still (it would creep on for ever).
const MOVES_FROM: f64 = 1.03;
/// Height of the uneven ground of the solve: in flow thicknesses, and at most in flow widths.
const BUMP_THICKNESS: f64 = 4.0;
const BUMP_WIDTH: f64 = 0.25;
/// The volume of a flow as a share of length x width x thickness.
const VOLUME_SHARE: f64 = 0.9;
/// Flows with more than this ratio of length to width get more lava.
const SLENDER: f64 = 25.0;
/// The feed of a vent: thickness that leaves it per unit of time and width, as a share of the
/// flow thickness.
const FEED_SHARE: f64 = 0.2;
/// Lava this many times thicker than the setting runs over the rim into a crater.
const DAM: f64 = 5.0;
/// Random places tried for the start of each flow.
const TRIES: i64 = 16;
/// Heat of a lava lake: it has a thin crust, so it is cooler than the vent of a flow.
const LAKE_HEAT: f32 = 0.7;
/// A crater is open when the lowest gap is at most this share of the height of its rim above the
/// floor: no lava lake fits in, and the lava that closes the gap also covers the floor. Between
/// the two values the level of the floor goes over to that of a lake.
const OPEN_GAP: [f32; 2] = [0.1, 0.15];
/// Two thirds of the rim of an open crater are at least this share of its middle height. On a
/// slope, which is no crater, the lower side of a vents mask has no rim. In a valley, which is
/// no crater either, the ground around the mask is higher than its edge ([`around_height`]).
const WALLS: f64 = 0.3;
/// Cells around a lava floor that get its level too, so that the fine ground draws its shore.
const SHORE_CELLS: usize = 2;
/// Lava under the sea level ages this many times faster with the distance.
const SEA_COOLING: f64 = 5.0;
/// New land in the sea: where the water is at most this deep, in flow thicknesses and in flow
/// widths (the smaller one).
const SHELF_THICKNESS: f64 = 7.0;
const SHELF_WIDTH: f64 = 0.33;
/// Farthest new land from the old shore, in flow widths.
const SHELF_REACH: f64 = 1.2;
/// The frozen lava in the sea stands this far above the water, in flow thicknesses.
const FREEBOARD: f64 = 0.15;
/// Lava on the new land runs as if it were this much softer, so that the land stays low.
const SHELF_SOFT: f32 = 0.35;
/// Height of the uneven ground on the new land, as a share of that on old land.
const SHELF_BUMPS: f64 = 0.12;
/// A vent on the sea bed gives this share of the lava: a small heap.
const PILLOW_VOLUME: f64 = 0.12;
/// Around such a vent lava runs on the sea bed up to this distance, in flow widths.
const PILLOW_REACH: f64 = 2.0;
/// Width of the band at the water in which lava goes from hot to cold, in flow widths.
const QUENCH: f64 = 0.8;
/// This band is at least so many pixels wide, so that narrow flows have a dark edge, too.
const QUENCH_PX: f64 = 8.0;
/// The steam lies on the rock up to this distance from the water, in widths of a narrow flow. At
/// wide flows it grows ever more slowly and stays below `STEAM_REACH * STEAM_HALF`, so it is
/// always a line.
const STEAM_REACH: f64 = 0.6;
/// The flow width at which the steam reaches half of that limit (m).
const STEAM_HALF: f64 = 200.0;
/// The steam on the rock is at least so many pixels wide.
const STEAM_PX: f64 = 3.5;
/// Over the water the steam reaches this share of its way on the rock. It is short, because the
/// Water layer of the 3D view draws the water over the colors: only steam on the rock shows there.
const STEAM_WATER: f64 = 0.5;
/// Heat of the lava from which there is some steam, and from which there is all of it.
const STEAM_HEAT: [f32; 2] = [0.18, 0.42];
/// Lava on the new land of a lake with less slope than this (tangent) is level.
const LEVEL_SLOPE: f64 = 1e-8;
/// Longest time after the last feed, in units of the length.
const SETTLE: f64 = 8.0;
/// Most steps of one run.
const MAX_STEPS: u32 = 30_000;
/// Cells per parallel chunk of the solve.
const CHUNK_CELLS: usize = 2048;
/// The cells that move are put in memory order again after this many steps (speed only).
const SORT_EVERY: u32 = 8;
/// In place of a neighbour past the edge of the grid.
const OUTSIDE: usize = usize::MAX;
/// Rows per parallel chunk of the tile phase.
const CHUNK_ROWS: usize = 16;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "flows",
        "Flows",
        ParamKind::Int {
            min: 1,
            max: 24,
            default: 8,
        },
    )
    .group("Flow")
    .help("How many lava flows start at the vents. The first one starts at the lowest gap of the rim."),
    num(
        "length",
        "Length",
        (10.0, 200_000.0),
        (500.0, 12_000.0),
        5000.0,
        Unit::Metres,
    )
    .group("Flow")
    .help("How far the longest flows run before they are too cold to move, in meters. Narrow flows, and flows on gentle ground, stop earlier.")
    .mutation(0.2),
    num(
        "width",
        "Width",
        (2.0, 20_000.0),
        (50.0, 1500.0),
        300.0,
        Unit::Metres,
    )
    .group("Flow")
    .help("Width of a flow near its vent, in meters. Flows get wider on gentle ground and narrower on steep ground. Thick lava spreads, so narrow flows also need a low Thickness. A lower Width gives less lava and shorter flows.")
    .mutation(0.2),
    num(
        "thickness",
        "Thickness",
        (0.1, 1000.0),
        (2.0, 60.0),
        25.0,
        Unit::Metres,
    )
    .group("Flow")
    .help("Usual thickness of a flow on a slope of about 11 degrees, in meters. Lava lies thicker on gentle ground, in hollows and at the end of a flow, and thinner on steep ground.")
    .mutation(0.2),
    num("runny", "Runny", (0.0, 1.0), (0.0, 1.0), 0.5, Unit::Ratio)
        .group("Flow")
        .help("0 gives stiff lava with thick, short flows. 1 gives runny lava with thin, long flows."),
    num(
        "crater_lake",
        "Crater lake",
        (0.0, 1.0),
        (0.0, 1.0),
        0.3,
        Unit::Ratio,
    )
    .group("Surface")
    .help("How high lava fills the craters of the vents. 1 fills them up to the lowest gap of the rim, so the lake meets the flow there. If the gap goes down to the floor, any value above 0 only fills the hollows behind the flow with lava. Needs the Vents input."),
    ParamSpec::new(
        "stop_at_sea",
        "Stop at water",
        ParamKind::Bool { default: true },
    )
    .group("Flow")
    .help("Lava that runs into the sea or a lake turns to rock at the shore and makes a little new land. A crater full of lava stays as it is. Hollows that can hold a lake count as lakes, also without Water Bodies. Off: the lava runs on, also under the water."),
    num(
        "roughness",
        "Roughness",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::Ratio,
    )
    .group("Surface")
    .help("Ropes and blocks on the lava. Runny lava gets more ropes, stiff lava gets more blocks. 0 is smooth."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Flow")
        .help("Changes where the flows start and how they split."),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: 4096,
            default: 0,
        },
    )
    .group("Simulation")
    .help("Pixels across the world for the flow of the lava. Only flows narrower than 2.5 pixels need more. 0 uses the build setting."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Lets lava run down from the vents of a volcano. The flows spread, split and join, get \
           raised edges and stop when they are cold. Connect the Crater output of a Volcano to \
           Vents. Without it the lava starts at the highest point of the ground.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("vents", "Vents", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("lava", "Lava", PortKind::Mask),
        OutputSpec::new("heat", "Heat", PortKind::Mask),
        OutputSpec::new("lava_thickness", "Lava thickness", PortKind::Height),
        OutputSpec::new("steam", "Steam", PortKind::Mask),
    ],
    locality: Locality::Global {
        base_res: 512,
        default_res: 1024,
        max_res: 4096,
    },
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 1800.0,
        mem_layers: 7,
    },
    // up to 119 bytes per cell of the solve (test `the_declared_memory_covers_the_solve`)
    prepare_layers: 30,
    // the cells, the lake, the shore and the pool of each cell (same test)
    state_layers: 13,
    impl_version: 2,
    ..NodeSpec::new("landform.lava_flow", "Lava Flow", "landform")
};

/// The settings of the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub flows: u32,
    /// Metres, with the effect of `runny`.
    pub length: f64,
    pub width: f64,
    /// Metres on [`REFERENCE_SLOPE`], with the effect of `runny`.
    pub thickness: f64,
    pub runny: f64,
    pub crater_lake: f64,
    pub roughness: f64,
    /// Lava stops at the shore of the sea and of lakes. Off, it runs on under the water.
    pub stop_at_sea: bool,
    pub seed: u64,
}

impl Settings {
    /// Reads the parameters; `node_seed` is `ctx.seed()`.
    pub fn from_params(p: &Params, node_seed: u64) -> Result<Self, NodeError> {
        let runny = p.float("runny")?.clamp(0.0, 1.0);
        // 0.5 keeps the length and the thickness of the settings
        let stretch = fmath::powf64(4.0, runny - 0.5);
        Ok(Settings {
            flows: p.int("flows")?.clamp(1, 24) as u32,
            length: p.float("length")?.max(1.0) * stretch.sqrt(),
            width: p.float("width")?.max(0.1),
            thickness: p.float("thickness")?.max(0.01) / stretch,
            runny,
            crater_lake: p.float("crater_lake")?.clamp(0.0, 1.0),
            roughness: p.float("roughness")?.clamp(0.0, 1.0),
            stop_at_sea: p.bool("stop_at_sea")?,
            seed: hash::combine_seeds(node_seed, p.seed("seed")?),
        })
    }
}

/// A gradient-noise plan; `amp` of the sum is about 1.
fn plan(
    seed: u64,
    salt: u32,
    mode: FbmMode,
    period: f64,
    octaves: u32,
) -> Result<FbmPlan, NodeError> {
    Fbm::new(
        NoiseKey::new(seed, salt),
        Basis::Gradient,
        mode,
        period.max(1e-3) as f32,
        octaves,
        2.0,
        0.5,
    )?
    .plan()
}

// ---------------------------------------------------------------------------------------------
// The solver.

/// One vent: where lava comes out and how much.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// The cells it feeds.
    pub cells: Vec<u32>,
    /// Lava volume (m^3).
    pub volume: f64,
    /// Volume per unit of time.
    pub rate: f64,
    /// Time it starts.
    pub start: f64,
    /// Age of the lava at the vent (share of the length); short flows start older.
    pub age: f64,
}

/// The ground of a solve: `w x h` cells of `cell` metres.
#[derive(Clone, Debug)]
pub struct Ground {
    pub w: usize,
    pub h: usize,
    pub cell: f64,
    /// Bed height, uneven ground included (m).
    pub bed: Vec<f64>,
    /// Critical thickness on [`REFERENCE_SLOPE`] of fresh lava (m).
    pub critical: Vec<f32>,
    /// The inside of the craters: lava stays out of these cells ([`Ground::dam`]).
    pub wall: Vec<bool>,
    /// Lava thicker than this at a crater spills into it, so it never piles up in a corner of
    /// the vents mask (m).
    pub dam: f64,
    /// The world sea level.
    pub sea: f64,
    /// How lava behaves in each cell.
    pub zone: Vec<Zone>,
    /// Lava that freezes in the cell before any can run over it (m): the new land in shallow sea.
    /// 0 outside the shelf zones.
    pub fill: Vec<f32>,
    /// Length of the longest flows (m).
    pub length: f64,
    /// Lava stays soft where more than about this thickness of lava passed (m).
    pub warm: f64,
}

/// How lava behaves in a cell of the solve ([`sea_zones`], [`lakes::lake_zones`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Zone {
    /// On land. Where the uneven ground goes below the sea level, lava ages [`SEA_COOLING`]
    /// times faster. With Stop at water off, every cell is of this kind.
    #[default]
    Land,
    /// A hollow below the sea level that the sea does not reach: dry ground.
    Hollow,
    /// Shallow sea by the shore: lava freezes until it stands a little above the water, and
    /// later lava runs over it.
    Shelf,
    /// Sea past the new land: lava that gets here breaks up and is lost.
    Deep,
    /// Sea around a vent on the sea bed: the lava runs on the sea bed and ages
    /// [`SEA_COOLING`] times faster.
    Pillow,
    /// As [`Zone::Shelf`], in a lake.
    LakeShelf,
    /// As [`Zone::Deep`], in a lake.
    LakeDeep,
}

impl Zone {
    fn is_sea(self) -> bool {
        matches!(self, Zone::Shelf | Zone::Deep | Zone::Pillow)
    }

    fn is_lake(self) -> bool {
        matches!(self, Zone::LakeShelf | Zone::LakeDeep)
    }
}

/// Where the volume went (m^3).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Budget {
    pub fed: f64,
    /// Lava that left the grid at its edges.
    pub left: f64,
    /// Lava that was lost in the sea or a lake past the new land.
    pub water: f64,
}

/// The state of the lava.
#[derive(Clone, Debug, PartialEq)]
pub struct Lava {
    /// Thickness (m).
    pub thick: Vec<f64>,
    /// Mean distance from the vent as a share of the length.
    pub dist: Vec<f64>,
    /// Mean time the lava stood still (1 = frozen edge).
    pub still: Vec<f64>,
    /// Largest thickness of the run (m).
    pub peak: Vec<f64>,
    /// Thickness that passed through the cell over the run (m).
    pub passed: Vec<f64>,
    pub budget: Budget,
    pub steps: u32,
    /// Nothing moved any more at the end.
    pub at_rest: bool,
}

/// What a cell passes to its west, east, south and north neighbour in one step, and how far
/// along the flow each of these moves is.
#[derive(Clone, Copy, Default)]
struct Outflow {
    vol: [f64; 4],
    step: [f64; 4],
    /// Speed as a share of free lava.
    speed: f64,
    /// [`Lava::still`] at the start of the step.
    still: f64,
}

/// The growth of the critical thickness with the distance and with standing.
#[inline]
fn stiffness(dist: f64, still: f64) -> f64 {
    let d = dist.min(1.0);
    1.0 + 0.3 * d * d
        + 10.0 * fmath::smoothstep(0.85, 1.15, dist as f32) as f64
        + 4.0 * still.min(1.0)
}

impl Ground {
    /// The neighbours of cell `i`: west, east, south, north ([`OUTSIDE`] past the edge).
    #[inline]
    fn neighbours(&self, i: usize) -> [usize; 4] {
        // a 32-bit division is much faster than a 64-bit one
        let x = (i as u32 % self.w as u32) as usize;
        [
            if x > 0 { i - 1 } else { OUTSIDE },
            if x + 1 < self.w { i + 1 } else { OUTSIDE },
            if i >= self.w { i - self.w } else { OUTSIDE },
            if i + self.w < self.bed.len() {
                i + self.w
            } else {
                OUTSIDE
            },
        ]
    }

    /// The height of the surface that lava beside cell `i` runs to. Shallow sea that is not
    /// filled yet counts as full: the lava stands in the water.
    #[inline]
    fn surface(&self, l: &Lava, i: usize) -> [f64; 2] {
        [self.bed[i], l.thick[i].max(f64::from(self.fill[i]))]
    }

    /// The outflow of cell `i` in a step of `dt`; `still` is how long it stood so far.
    #[inline]
    fn outflow(&self, l: &Lava, i: usize, still: f64, dt: f64) -> Outflow {
        let mut o = Outflow {
            still,
            ..Outflow::default()
        };
        let t = l.thick[i] - f64::from(self.fill[i]);
        if t <= 0.0 {
            return o;
        }
        let level = self.bed[i] + l.thick[i];
        let mut drop = [0.0f64; 4];
        let sides = self.neighbours(i);
        for (k, d) in drop.iter_mut().enumerate() {
            let j = sides[k];
            *d = if j != OUTSIDE {
                let [bed, thick] = self.surface(l, j);
                let lower = level - bed - thick;
                if self.wall[j] && !self.wall[i] {
                    lower.min(t - self.dam).max(0.0)
                } else {
                    lower.max(0.0)
                }
            } else {
                // past the edge the ground goes on at the same slope, at most 45 degrees
                match sides[k ^ 1] {
                    OUTSIDE => 0.0,
                    b => {
                        let [bed, thick] = self.surface(l, b);
                        (bed + thick - level).clamp(0.0, self.cell)
                    }
                }
            };
        }
        let gx = drop[0].max(drop[1]) / self.cell;
        let gy = drop[2].max(drop[3]) / self.cell;
        let slope = (gx * gx + gy * gy).sqrt();
        // a level pool on a lake: rounding errors would keep it awake for ever
        if slope <= 0.0 || (slope < LEVEL_SLOPE && self.zone[i].is_lake()) {
            return o;
        }
        let crit = self.critical[i] as f64
            * stiffness(l.dist[i], still)
            * ((REFERENCE_SLOPE + FLAT_SLOPE) / (slope + FLAT_SLOPE));
        if t <= crit * MOVES_FROM {
            return o;
        }
        let r = crit / t;
        o.speed = 1.0 - 1.5 * r + 0.5 * r * r * r;
        let q = t * o.speed * dt / self.cell;
        let mut sum = 0.0;
        for (k, d) in drop.iter().enumerate() {
            let n = d / self.cell / slope;
            o.vol[k] = (q * n).min(MAX_LEVEL_SHARE * d);
            o.step[k] = n * self.cell / self.length;
            sum += o.vol[k];
        }
        if sum > t - crit {
            let f = (t - crit) / sum;
            o.vol.iter_mut().for_each(|v| *v *= f);
        }
        o
    }
}

/// Runs the lava until every source is empty and nothing moves. `tick(progress)` runs before
/// every step; its error (cancel) stops the run.
///
/// # Errors
/// The error of `tick`.
pub fn simulate(
    g: &Ground,
    sources: &[Source],
    mut tick: impl FnMut(f32) -> Result<(), NodeError>,
) -> Result<Lava, NodeError> {
    let n = g.w * g.h;
    let mut l = Lava {
        thick: vec![0.0; n],
        dist: vec![0.0; n],
        still: vec![0.0; n],
        peak: vec![0.0; n],
        passed: vec![0.0; n],
        budget: Budget::default(),
        steps: 0,
        at_rest: false,
    };
    let area = g.cell * g.cell;
    let dt = COURANT * g.cell;
    let feed_end = sources
        .iter()
        .map(|s| s.start + s.volume / s.rate.max(1e-30))
        .fold(0.0, f64::max);
    // the slow last part takes a few times as long as free lava needs
    let end = feed_end + SETTLE * g.length;
    // lava that stands this long is a frozen edge
    let freeze = 0.15 * g.length;
    let mut left: Vec<f64> = sources.iter().map(|s| s.volume).collect();
    // The cells that can move in this step. Lava at rest is left out until lava comes to it or
    // leaves a neighbour; `seen` is the last step a cell was looked at.
    let mut awake: Vec<u32> = Vec::new();
    let mut next: Vec<u32> = Vec::new();
    let mut listed = vec![false; n];
    let mut seen = vec![0u32; n];
    // inflow of the step: thickness, and thickness times distance and standing
    let mut gain = vec![[0.0f64; 3]; n];
    let mut time = 0.0;
    while time < end && l.steps < MAX_STEPS {
        tick((time / end) as f32)?;
        l.steps += 1;
        let step = l.steps;
        let out: Vec<Vec<Outflow>> = par::map_chunks(awake.len(), CHUNK_CELLS, |r| {
            awake[r]
                .iter()
                .map(|&c| {
                    let i = c as usize;
                    let slept = f64::from(step - 1 - seen[i]);
                    g.outflow(&l, i, l.still[i] + slept * dt / freeze, dt)
                })
                .collect()
        });
        next.clear();
        let mut wake = |c: usize| {
            if !listed[c] {
                listed[c] = true;
                next.push(c as u32);
            }
        };
        for (s, left) in sources.iter().zip(&mut left) {
            if time + dt <= s.start || *left <= 0.0 || s.cells.is_empty() {
                continue;
            }
            let v = (s.rate * dt).min(*left);
            *left -= v;
            l.budget.fed += v;
            let t = v / area / s.cells.len() as f64;
            for &c in &s.cells {
                let c = c as usize;
                gain[c][0] += t;
                gain[c][1] += t * s.age;
                wake(c);
            }
        }
        for (&c, o) in awake.iter().zip(out.iter().flatten()) {
            let i = c as usize;
            let mut sum = 0.0;
            let sides = g.neighbours(i);
            for (side, &j) in sides.iter().enumerate() {
                let v = o.vol[side];
                if v <= 0.0 {
                    continue;
                }
                sum += v;
                if j == OUTSIDE {
                    l.budget.left += v * area;
                    continue;
                }
                let cooling = match g.zone[j] {
                    Zone::Land if g.bed[j] < g.sea => SEA_COOLING,
                    Zone::Pillow => SEA_COOLING,
                    _ => 1.0,
                };
                gain[j][0] += v;
                gain[j][1] += v * (l.dist[i] + o.step[side] * cooling);
                gain[j][2] += v * o.still;
            }
            // where much lava passed, the ground is hot and the lava stays soft: it drains
            let slow = (1.0 - (12.0 * o.speed).min(1.0)) / (1.0 + l.passed[i] / g.warm);
            l.still[i] = o.still + slow * dt / freeze;
            seen[i] = step;
            if sum > 0.0 {
                l.thick[i] -= sum;
                l.passed[i] += sum;
                wake(i);
                sides
                    .into_iter()
                    .filter(|j| *j != OUTSIDE)
                    .for_each(&mut wake);
            }
        }
        std::mem::swap(&mut awake, &mut next);
        for &c in &awake {
            let c = c as usize;
            listed[c] = false;
            let [v, vd, vs] = gain[c];
            if v > 0.0 && matches!(g.zone[c], Zone::Deep | Zone::LakeDeep) {
                l.budget.water += v * area;
                gain[c] = [0.0; 3];
            } else if v > 0.0 {
                // the frozen part below does not mix with the lava that runs over it
                let t = (l.thick[c] - f64::from(g.fill[c])).max(0.0);
                let all = t + v;
                // the time asleep counts for the lava that was here
                let slept = f64::from(step - seen[c]) * dt / freeze;
                l.still[c] = ((l.still[c] + slept) * t + vs) / all;
                seen[c] = step;
                l.dist[c] = (l.dist[c] * t + vd) / all;
                l.thick[c] += v;
                l.peak[c] = l.peak[c].max(l.thick[c]);
                gain[c] = [0.0; 3];
            }
        }
        awake.retain(|&c| l.thick[c as usize] > 0.0);
        if step.is_multiple_of(SORT_EVERY) {
            awake.sort_unstable();
        }
        time += dt;
        l.at_rest = awake.is_empty() && time > feed_end;
        if l.at_rest {
            break;
        }
    }
    Ok(l)
}

// ---------------------------------------------------------------------------------------------
// The vents.

/// The craters: the cells of the vents mask in connected groups.
struct Craters {
    /// Cells of the mask that hold the lava back. The way out through a gap in the rim is not
    /// among them.
    wall: Vec<bool>,
    /// Lake level per cell; NaN where there is no lake.
    lake: Vec<f64>,
    /// The lowest place inside the mask where a full lake runs over.
    spill: Option<usize>,
    /// Per cell how open its crater is ([`OPEN_GAP`]) and the level of its lake. Empty when no
    /// crater is open.
    open: Vec<[f32; 2]>,
}

/// Groups the cells of the vents mask. In each group a lake would rise from the floor until it
/// runs over at the lowest gap of the rim; it is filled up to `share` of that height.
fn craters(w: usize, h: usize, bed: &[f64], inside: &[bool], share: f64) -> Craters {
    let n = w * h;
    let mut c = Craters {
        wall: inside.to_vec(),
        lake: vec![f64::NAN; n],
        spill: None,
        open: Vec::new(),
    };
    // cells to the edge of the mask; 0 is not seen yet
    let mut depth = vec![0u32; n];
    let mut lowest = f64::INFINITY;
    let mut group: Vec<usize> = Vec::new();
    let mut seen = vec![false; n];
    let mut flood = vec![false; n];
    for s in 0..n {
        if seen[s] || !inside[s] {
            continue;
        }
        group.clear();
        group.push(s);
        seen[s] = true;
        let mut k = 0;
        while k < group.len() {
            for j in around(w, h, group[k]) {
                if inside[j] && !seen[j] {
                    seen[j] = true;
                    group.push(j);
                }
            }
            k += 1;
        }
        let Some(floor) = crater_floor(w, h, bed, inside, &group, &mut depth) else {
            // the whole world is a vent
            continue;
        };
        let o = overflow(w, h, bed, inside, floor, &mut flood);
        let low = o.basin.iter().map(|&i| bed[i]).fold(o.level, f64::min);
        let level = low + share * (o.level - low);
        // at the edge of the mask there is no way out to open
        if let Some(i) = o.spill.filter(|&i| depth[i] > 1) {
            let mut rim: Vec<f64> = group
                .iter()
                .filter(|&&i| depth[i] == 1)
                .map(|&i| bed[i])
                .collect();
            rim.sort_unstable_by(f64::total_cmp);
            // a third of the rim is lower than `side`, half of it is lower than `crest`
            let [side, crest] = [rim.len() / 3, rim.len() / 2].map(|k| rim[k] - low);
            let gap = ((o.level - low) / crest) as f32;
            let walls = crest > 0.0 && side > WALLS * crest;
            if share > 0.0
                && walls
                && gap < OPEN_GAP[1]
                && around_height(w, h, bed, &group, &depth) <= rim[rim.len() / 2]
            {
                c.open.resize(n, [0.0; 2]);
                let open = 1.0 - fmath::smoothstep(OPEN_GAP[0], OPEN_GAP[1], gap);
                group.iter().for_each(|&i| c.open[i] = [open, level as f32]);
            }
            if o.level < lowest {
                (lowest, c.spill) = (o.level, Some(i));
            }
            // the way out: everything below the lake level on the far side of the gap
            o.basin.iter().for_each(|&i| flood[i] = true);
            let mut way = vec![i];
            c.wall[i] = false;
            while let Some(i) = way.pop() {
                for j in around(w, h, i) {
                    if c.wall[j] && !flood[j] && bed[j] <= o.level {
                        c.wall[j] = false;
                        way.push(j);
                    }
                }
            }
            o.basin.iter().for_each(|&i| flood[i] = false);
        }
        if share > 0.0 && o.level > low {
            for &i in group.iter().filter(|i| c.wall[**i]) {
                c.lake[i] = level;
            }
        }
    }
    c
}

/// Covers the floor of the open craters with lava, so that no empty hollow stays behind the
/// flows that close the way out: in each hollow that a flow touches the lava rises until it is
/// level with the way out. `top` is the ground with the lava of the flows, `thick` that lava.
fn floor_open_craters(
    r: Region,
    c: &mut Craters,
    top: &[f32],
    thick: &[f64],
) -> Result<(), NodeError> {
    if c.open.is_empty() {
        return Ok(());
    }
    let grid = Grid::of(&r)?;
    let flood = priority_flood(top, grid, &Outlets::EDGES)?;
    // per hollow: its cells in an open crater, how open that is, and the level of its lake
    let mut hollows = vec![(0u32, [0.0f32; 2]); flood.lakes.len()];
    for (o, &id) in c.open.iter().zip(&flood.lake) {
        if id != 0 && o[0] > 0.0 {
            let h = &mut hollows[id as usize - 1];
            h.0 += 1;
            if o[0] > h.1[0] {
                h.1 = *o;
            }
        }
    }
    let mut ring: Vec<u32> = Vec::new();
    let mut level = vec![f64::NAN; top.len()];
    for (l, (cells, [open, lake])) in flood.lakes.iter().zip(hollows) {
        // a wide hollow outside, with only an end of it in the crater, is no crater floor
        if cells == 0 || 2 * cells < l.cells {
            continue;
        }
        // never above its own way out: a hollow lower in the gap may lie far below the lake
        let full = f64::from((lake + open * (l.level - lake)).min(l.level));
        let first = ring.len();
        let mut k = first;
        let mut touched = false;
        ring.push(l.entry);
        level[l.entry as usize] = full;
        while k < ring.len() {
            let i = ring[k];
            for n in (0..8).filter_map(|d| grid.neighbour(i, d)) {
                touched |= thick[n as usize] > 0.0;
                if flood.lake[n as usize] == l.id && level[n as usize].is_nan() {
                    level[n as usize] = full;
                    ring.push(n);
                }
            }
            k += 1;
        }
        if !touched {
            for i in ring.drain(first..) {
                level[i as usize] = f64::NAN;
            }
        }
    }
    // the shore: only cells that stand higher than the floor
    let mut from = 0;
    for _ in 0..SHORE_CELLS {
        let end = ring.len();
        for k in from..end {
            let i = ring[k];
            let l = level[i as usize];
            for n in (0..8).filter_map(|d| grid.neighbour(i, d)) {
                if level[n as usize].is_nan() && f64::from(top[n as usize]) >= l {
                    level[n as usize] = l;
                    ring.push(n);
                }
            }
        }
        from = end;
    }
    for i in ring {
        // a lava lake keeps its level (`max` drops the NaN of a cell without a lake)
        let i = i as usize;
        c.lake[i] = c.lake[i].max(level[i]);
    }
    Ok(())
}

/// The middle height of the ground around a group of vent cells, as far from its edge as the
/// edge is from its middle. Around a crater it is lower than the rim; the sides of a valley go on
/// upwards. `depth` holds the cells to the edge of the group.
fn around_height(w: usize, h: usize, bed: &[f64], group: &[usize], depth: &[u32]) -> f64 {
    let mut seen = vec![false; bed.len()];
    group.iter().for_each(|&i| seen[i] = true);
    let radius = group.iter().map(|&i| depth[i]).max().unwrap_or(0);
    let mut ring: Vec<usize> = (group.iter().copied()).filter(|&i| depth[i] == 1).collect();
    for _ in 0..radius {
        let mut next = Vec::new();
        for j in ring.iter().flat_map(|&i| around(w, h, i)) {
            if !seen[j] {
                seen[j] = true;
                next.push(j);
            }
        }
        // the end of the grid
        if next.is_empty() {
            break;
        }
        ring = next;
    }
    let mut z: Vec<f64> = ring.iter().map(|&i| bed[i]).collect();
    z.sort_unstable_by(f64::total_cmp);
    z.get(z.len() / 2).copied().unwrap_or(f64::INFINITY)
}

/// The lowest cell of a group that is not near its edge. `None` when the group has no edge.
/// `depth` is 0 in the group.
fn crater_floor(
    w: usize,
    h: usize,
    bed: &[f64],
    inside: &[bool],
    group: &[usize],
    depth: &mut [u32],
) -> Option<usize> {
    let mut ring: Vec<usize> = group
        .iter()
        .copied()
        .filter(|&i| around(w, h, i).any(|j| !inside[j]))
        .collect();
    ring.iter().for_each(|&i| depth[i] = 1);
    let mut k = 0;
    while k < ring.len() {
        let i = ring[k];
        k += 1;
        for j in around(w, h, i) {
            if inside[j] && depth[j] == 0 {
                depth[j] = depth[i] + 1;
                ring.push(j);
            }
        }
    }
    let middle = depth[*ring.last()?].div_ceil(2);
    ring.into_iter()
        .filter(|&i| depth[i] >= middle)
        .min_by(|&a, &b| bed[a].total_cmp(&bed[b]).then(a.cmp(&b)))
}

/// Where a lake that rises from a crater floor runs over.
struct Overflow {
    level: f64,
    /// The highest cell on the way out; `None` when it is outside the mask.
    spill: Option<usize>,
    /// The cells under the full lake.
    basin: Vec<usize>,
}

/// Floods the ground from `floor`, lowest cell first, until the water leaves the mask. `flood` is
/// false everywhere before and after.
fn overflow(
    w: usize,
    h: usize,
    bed: &[f64],
    inside: &[bool],
    floor: usize,
    flood: &mut [bool],
) -> Overflow {
    // whole numbers in the order of the heights
    let key = |i: usize| {
        let b = (bed[i] + 0.0).to_bits() as i64;
        b ^ (((b >> 63) as u64) >> 1) as i64
    };
    let mut open = BinaryHeap::from([Reverse((key(floor), floor))]);
    let mut marked = vec![floor];
    flood[floor] = true;
    let mut o = Overflow {
        level: f64::NEG_INFINITY,
        spill: None,
        basin: Vec::new(),
    };
    let mut under = 0;
    while let Some(Reverse((_, i))) = open.pop() {
        if bed[i] > o.level {
            o.level = bed[i];
            o.spill = inside[i].then_some(i);
            under = o.basin.len();
        }
        if !inside[i] {
            break;
        }
        o.basin.push(i);
        for j in around(w, h, i) {
            if !flood[j] {
                flood[j] = true;
                marked.push(j);
                open.push(Reverse((key(j), j)));
            }
        }
    }
    o.basin.truncate(under);
    marked.into_iter().for_each(|i| flood[i] = false);
    o
}

/// The up to four neighbours of cell `i`.
fn around(w: usize, h: usize, i: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [
        (x > 0).then(|| i - 1),
        (x + 1 < w).then(|| i + 1),
        (y > 0).then(|| i - w),
        (y + 1 < h).then(|| i + w),
    ]
    .into_iter()
    .flatten()
}

/// The start points of the flows (cell coordinates): just outside the rim of the craters, the
/// first at its lowest gap, the others spread along the rim with a liking for low places.
/// `None` when the mask has no cell. `spill` is where a crater runs over, inside its mask: the
/// first flow starts there. `reach` is how far out the crest may lie (cells).
fn rim_starts(
    w: usize,
    h: usize,
    bed: &[f64],
    inside: &[bool],
    spill: Option<usize>,
    s: &Settings,
    (reach, cell): (usize, f64),
) -> Option<Vec<[f64; 2]>> {
    // (cell outside, crest height, direction out)
    let mut rim: Vec<(usize, f64)> = Vec::new();
    let mut all: Vec<(usize, f64)> = Vec::new();
    let mut any = false;
    for i in 0..w * h {
        if !inside[i] {
            continue;
        }
        any = true;
        for j in around(w, h, i).filter(|j| !inside[*j]) {
            // walk out over the crest
            let (dx, dy) = (
                j as i64 % w as i64 - i as i64 % w as i64,
                j as i64 / w as i64 - i as i64 / w as i64,
            );
            let (mut top, mut at) = (bed[i].max(bed[j]), j);
            let (mut x, mut y) = (j as i64 % w as i64, j as i64 / w as i64);
            for _ in 0..reach {
                (x, y) = (x + dx, y + dy);
                if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                    break;
                }
                let c = y as usize * w + x as usize;
                if inside[c] {
                    break;
                }
                if bed[c] > top {
                    (top, at) = (bed[c], c);
                }
            }
            all.push((at, top));
            if around(w, h, at).any(|c| !inside[c] && bed[c] < bed[at]) {
                rim.push((at, top));
            }
        }
    }
    if !any {
        return None;
    }
    if rim.is_empty() {
        rim = all;
    }
    if rim.is_empty() {
        // the whole world is a vent: the highest point
        return Some(vec![summit(w, h, bed)]);
    }
    let lo = rim.iter().map(|r| r.1).fold(f64::INFINITY, f64::min);
    let hi = rim.iter().map(|r| r.1).fold(f64::NEG_INFINITY, f64::max);
    let place = |i: usize| [(i % w) as f64, (i / w) as f64];
    let (mut box_lo, mut box_hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for r in &rim {
        let p = place(r.0);
        for a in 0..2 {
            box_lo[a] = box_lo[a].min(p[a]);
            box_hi[a] = box_hi[a].max(p[a]);
        }
    }
    let closest = |p: [f64; 2]| {
        let mut best = (f64::INFINITY, 0);
        for (i, r) in rim.iter().enumerate() {
            let q = place(r.0);
            let d = (q[0] - p[0]) * (q[0] - p[0]) + (q[1] - p[1]) * (q[1] - p[1]);
            if d < best.0 {
                best = (d, i);
            }
        }
        best.1
    };
    let range = (hi - lo).max(3.0 * s.thickness).max(8.0 * cell);
    // the lowest gap; on an even rim a random side, the same one at every resolution
    let equal = (0.4 * s.thickness).max(0.25 * cell);
    let first = spill.unwrap_or_else(|| {
        let u = |r| hash::hash_unit(s.seed, SALT_VENTS, 0, 0, r) as f64;
        let p = [
            box_lo[0] + u(0) * (box_hi[0] - box_lo[0]),
            box_lo[1] + u(1) * (box_hi[1] - box_lo[1]),
        ];
        let size = fmath::hypot64(box_hi[0] - box_lo[0], box_hi[1] - box_lo[1]).max(1.0);
        let mut best = (f64::INFINITY, rim[0].0);
        for r in &rim {
            let q = place(r.0);
            let far = fmath::hypot64(q[0] - p[0], q[1] - p[1]) / size;
            let score = (r.1 - lo) / equal + far;
            if score < best.0 {
                best = (score, r.0);
            }
        }
        best.1
    });
    let mut starts = vec![place(first)];
    let mut near: Vec<f64> = vec![f64::INFINITY; rim.len()];
    for k in 1..s.flows {
        let last = starts[starts.len() - 1];
        let mut far = 0.0f64;
        for (d, r) in near.iter_mut().zip(&rim) {
            let p = place(r.0);
            *d = d.min(fmath::hypot64(p[0] - last[0], p[1] - last[1]));
            far = far.max(*d);
        }
        // the rim closest to a random point, not close to the others
        let mut best = (f64::NEG_INFINITY, first);
        for t in 0..TRIES {
            let u = |r| hash::hash_unit(s.seed, SALT_VENTS, k as i64, t, r) as f64;
            let p = [
                box_lo[0] + u(0) * (box_hi[0] - box_lo[0]),
                box_lo[1] + u(1) * (box_hi[1] - box_lo[1]),
            ];
            let c = closest(p);
            // the steps of the grid are no low places
            let low = (hi - rim[c].1 - 0.75 * cell).max(0.0) / range;
            let score = near[c].min(0.4 * far) / far.max(1.0) + 0.5 * low + 0.15 * u(2);
            if score > best.0 {
                best = (score, rim[c].0);
            }
        }
        starts.push(place(best.1));
    }
    Some(starts)
}

/// The highest cell; on level ground the one closest to the middle.
fn summit(w: usize, h: usize, bed: &[f64]) -> [f64; 2] {
    let mid = [(w as f64 - 1.0) * 0.5, (h as f64 - 1.0) * 0.5];
    let off = |i: usize| {
        let (dx, dy) = ((i % w) as f64 - mid[0], (i / w) as f64 - mid[1]);
        dx * dx + dy * dy
    };
    let best = (0..w * h).fold(0, |a, b| {
        if bed[b] > bed[a] || (bed[b] == bed[a] && off(b) < off(a)) {
            b
        } else {
            a
        }
    });
    [(best % w) as f64, (best / w) as f64]
}

/// The start points without a vents mask: around the highest point.
fn summit_starts(w: usize, h: usize, bed: &[f64], s: &Settings, cell: f64) -> Vec<[f64; 2]> {
    let c = summit(w, h, bed);
    let turn = hash::hash_unit(s.seed, SALT_VENTS, 0, 0, 1) as f64;
    let ring = if s.flows > 1 {
        0.6 * s.width / cell
    } else {
        0.0
    };
    (0..s.flows)
        .map(|k| {
            let jitter = hash::hash_unit(s.seed, SALT_VENTS, k as i64, 0, 2) as f64 - 0.5;
            let a = std::f64::consts::TAU * (turn + (k as f64 + 0.6 * jitter) / s.flows as f64);
            let (sin, cos) = fmath::sin_cos64(a);
            [
                (c[0] + ring * cos).clamp(0.0, w as f64 - 1.0),
                (c[1] + ring * sin).clamp(0.0, h as f64 - 1.0),
            ]
        })
        .collect()
}

/// The sources at the start points: each feeds the cells within half a width.
fn sources(g: &Ground, s: &Settings, starts: &[[f64; 2]]) -> Vec<Source> {
    starts
        .iter()
        .enumerate()
        .map(|(k, p)| {
            let rnd = |t: u32| hash::hash_unit(s.seed, SALT_VENTS, k as i64, 1, t) as f64;
            // the first flow is a long one
            let reach = if k == 0 { 1.0 } else { 0.55 + 0.45 * rnd(3) };
            let width = s.width * (0.65 + 0.55 * rnd(4));
            let rad = (0.24 * width / g.cell).max(0.5);
            let span = rad.ceil() as i64;
            let (cx, cy) = (p[0].round() as i64, p[1].round() as i64);
            let (mut cells, mut walled) = (Vec::new(), Vec::new());
            for y in cy - span..=cy + span {
                for x in cx - span..=cx + span {
                    if x < 0 || y < 0 || x >= g.w as i64 || y >= g.h as i64 {
                        continue;
                    }
                    let (dx, dy) = (x as f64 - p[0], y as f64 - p[1]);
                    let c = y as usize * g.w + x as usize;
                    if dx * dx + dy * dy <= rad * rad {
                        let to = if g.wall[c] { &mut walled } else { &mut cells };
                        to.push(c as u32);
                    }
                }
            }
            if cells.is_empty() {
                // the start is inside a vent: the lava comes up there
                cells = walled;
            }
            if cells.is_empty() {
                let c = cy.clamp(0, g.h as i64 - 1) as usize * g.w
                    + cx.clamp(0, g.w as i64 - 1) as usize;
                cells.push(c as u32);
            }
            // a narrow flow leaves more of its lava in its long edges
            let edges = fmath::powf64(s.length / s.width / SLENDER, 0.6).clamp(1.0, 3.0);
            let volume = VOLUME_SHARE * edges * reach * s.length * width * s.thickness;
            Source {
                cells,
                volume,
                rate: FEED_SHARE * width * s.thickness,
                start: 1.2 * s.length * rnd(5) * k.min(1) as f64,
                age: 1.0 - reach,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The sea.

/// The cells of the sea: below `level` and joined to the edge of the grid through such cells, as
/// Water Bodies finds its sea.
fn sea_cells(grid: Grid, ground: &[f32], level: f32) -> Vec<bool> {
    let mut sea = vec![false; ground.len()];
    let mut open: Vec<u32> = (0..ground.len() as u32)
        .filter(|&i| grid.is_edge(i) && ground[i as usize] < level)
        .collect();
    open.iter().for_each(|&i| sea[i as usize] = true);
    while let Some(i) = open.pop() {
        for j in (0..8).filter_map(|k| grid.neighbour(i, k)) {
            if !sea[j as usize] && ground[j as usize] < level {
                sea[j as usize] = true;
                open.push(j);
            }
        }
    }
    sea
}

/// A field on `r` that is 1 where `seed` holds, and the distance to those cells (m, at most
/// `band`).
fn distance_to(r: Region, band: f64, seed: impl Fn(usize) -> bool) -> Result<Vec<f32>, NodeError> {
    let v: Vec<f32> = (0..r.w as usize * r.h as usize)
        .map(|i| f32::from(u8::from(seed(i))))
        .collect();
    let mask = Field::from_vec(FieldKind::Mask, r, 1, &v)?;
    Ok(edt_banded(&mask, r, 0.5, band.max(r.px))?.data().to_vec())
}

/// Splits the ground below the sea level into zones, and makes the vents on the sea bed small.
/// `ground` is the smooth ground. Cells above the sea level stay as they are.
///
/// The new land ends where the water is deeper than the lava can fill, or far from the old
/// shore; both limits change along the shore with the uneven yield strength, so the edge has
/// lobes.
fn sea_zones(
    r: Region,
    s: &Settings,
    ground: &[f32],
    g: &mut Ground,
    sources: &mut [Source],
) -> Result<(), NodeError> {
    let level = g.sea as f32;
    if !ground.iter().any(|h| *h < level) {
        return Ok(());
    }
    let sea = sea_cells(Grid::of(&r)?, ground, level);
    for (i, h) in ground.iter().enumerate() {
        if *h < level && !sea[i] {
            g.zone[i] = Zone::Hollow;
        }
    }
    if !sea.contains(&true) {
        return Ok(());
    }
    for src in sources {
        let wet = src.cells.iter().filter(|&&c| sea[c as usize]).count();
        if 2 * wet <= src.cells.len() {
            continue;
        }
        src.volume *= PILLOW_VOLUME;
        let first = src.cells[src.cells.len() / 2] as i64;
        let (w, h) = (g.w as i64, g.h as i64);
        let (cx, cy) = (first % w, first / w);
        let reach = PILLOW_REACH * s.width / r.px;
        let n = reach.ceil() as i64;
        for y in (cy - n).max(0)..=(cy + n).min(h - 1) {
            for x in (cx - n).max(0)..=(cx + n).min(w - 1) {
                let (dx, dy) = ((x - cx) as f64, (y - cy) as f64);
                let i = (y * w + x) as usize;
                if sea[i] && dx * dx + dy * dy <= reach * reach {
                    g.zone[i] = Zone::Pillow;
                }
            }
        }
    }
    let reach = SHELF_REACH * s.width;
    // twice the reach holds the longest lobes
    let shore = distance_to(r, 2.0 * reach, |i| !sea[i])?;
    let deepest = (SHELF_THICKNESS * s.thickness).min(SHELF_WIDTH * s.width);
    let freeboard = FREEBOARD * s.thickness;
    for i in (0..ground.len()).filter(|&i| sea[i]) {
        if g.zone[i] == Zone::Pillow {
            continue;
        }
        let depth = g.sea - f64::from(ground[i]);
        // 1 on the mean
        let lobe = f64::from(g.critical[i]) / (0.3 * s.thickness);
        let out = f64::from(shore[i]) / reach;
        if depth / deepest + out * out <= lobe.min(1.8) {
            g.zone[i] = Zone::Shelf;
            g.fill[i] = (depth + freeboard) as f32;
            let ground = f64::from(ground[i]);
            g.bed[i] = ground + SHELF_BUMPS * (g.bed[i] - ground);
            g.critical[i] *= SHELF_SOFT;
        } else {
            g.zone[i] = Zone::Deep;
            g.bed[i] = g.sea;
        }
    }
    Ok(())
}

/// A cell of the solve at the water.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct ShoreCell {
    /// Distance to the water (m, at most [`Shore::band`]).
    pub dist: f32,
    /// Strength of the steam (0..1).
    pub steam: f32,
    /// The level of the nearest water (m).
    pub level: f32,
    /// [`AT_SEA`], [`AT_LAKE`] and [`CALM`].
    pub flags: u32,
}

/// In the sea or in a cell beside it.
const AT_SEA: u32 = 1;
/// In a lake or in a cell beside it.
const AT_LAKE: u32 = 2;
/// A lake runs out over the lava here: no ropes and blocks, so that its level stays.
const CALM: u32 = 4;

/// Where lava meets water, on the grid of the solve.
#[derive(Clone)]
pub struct Shore {
    /// The world sea level (m).
    pub level: f32,
    pub cells: Arc<Vec<ShoreCell>>,
    /// The width of the ground at the water in which the lava cools (m).
    pub band: f32,
    /// The lakes at the lava.
    pub pools: Option<Arc<Pools>>,
}

/// How far the steam lies on the rock, for a flow `width` (m).
fn steam_reach(width: f64) -> f64 {
    STEAM_REACH * width / (1.0 + width / STEAM_HALF)
}

/// The shore after the lava stopped; `None` when no lava is near water. `top` is the height of
/// the ground with the lava and the lava lakes, `lava` the heat of the lava, `after` the lakes.
fn shore_of(
    r: Region,
    s: &Settings,
    g: &Ground,
    top: &[f32],
    lava: impl Fn(usize) -> Option<f32>,
    after: Option<After>,
) -> Result<Option<Shore>, NodeError> {
    let (pools, wet, calm) = match after {
        Some(a) => (Some(a.pools), a.wet, a.calm),
        None => (None, Vec::new(), Vec::new()),
    };
    let grid = Grid::of(&r)?;
    let level = g.sea as f32;
    let beside = |i: usize, f: &dyn Fn(usize) -> bool| {
        f(i) || (0..8).any(|k| grid.neighbour(i as u32, k).is_some_and(|j| f(j as usize)))
    };
    let n = g.zone.len();
    let mut near: Vec<bool> = if g.zone.iter().any(|z| z.is_sea()) {
        (0..n).map(|i| beside(i, &|j| g.zone[j].is_sea())).collect()
    } else {
        vec![false; n]
    };
    let at_sea = (0..n).any(|i| near[i] && beside(i, &|j| lava(j).is_some()));
    if !at_sea {
        if pools.is_none() {
            return Ok(None);
        }
        near.fill(false);
    }
    let lake = |i: usize| wet.get(i).copied().unwrap_or(0);
    let water = |i: usize| (at_sea && g.zone[i].is_sea() && top[i] < level) || lake(i) != 0;
    let band = (QUENCH * s.width).max(QUENCH_PX * r.px) + 0.5 * r.px;
    let dist = distance_to(r, band, water)?;
    // where the steam lies is drawn per pixel ([`steam_at`]); here only how hot the lava is there
    let full = 1.3 * steam_reach(s.width) + r.px;
    let reach = full + 2.0 * r.px;
    let mut steam = vec![0.0f32; n];
    let (w, h) = (g.w as i64, g.h as i64);
    let m = (reach / r.px).ceil() as i64;
    for i in (0..n).filter(|&i| !water(i)) {
        let Some(heat) = lava(i) else {
            continue;
        };
        let hot = fmath::smoothstep(STEAM_HEAT[0], STEAM_HEAT[1], heat);
        if hot <= 0.0 || !beside(i, &water) {
            continue;
        }
        let (cx, cy) = (i as i64 % w, i as i64 / w);
        for y in (cy - m).max(0)..=(cy + m).min(h - 1) {
            for x in (cx - m).max(0)..=(cx + m).min(w - 1) {
                let (dx, dy) = ((x - cx) as f64, (y - cy) as f64);
                let d = (dx * dx + dy * dy).sqrt() * r.px;
                let v = hot * (1.0 - fmath::smoothstep(full as f32, reach as f32, d as f32));
                let c = &mut steam[(y * w + x) as usize];
                *c = c.max(v);
            }
        }
    }
    let mut cells: Vec<ShoreCell> = (0..n)
        .map(|i| ShoreCell {
            dist: dist[i],
            steam: steam[i],
            level,
            flags: if near[i] { AT_SEA } else { 0 },
        })
        .collect();
    let Some(found) = pools else {
        return Ok(Some(Shore {
            level,
            cells: Arc::new(cells),
            band: band as f32,
            pools: None,
        }));
    };
    // the nearest water of each cell: the sea (0) or a lake, as far as the new land reaches
    let mut owner: Vec<Option<u16>> = (0..n).map(|i| water(i).then(|| lake(i))).collect();
    let mut ring: Vec<u32> = (0..n as u32)
        .filter(|i| owner[*i as usize].is_some())
        .collect();
    for _ in 0..m.max((2.0 * SHELF_REACH * s.width / r.px).ceil() as i64) {
        let mut next = Vec::new();
        for &i in &ring {
            for j in (0..8).filter_map(|k| grid.neighbour(i, k)) {
                if owner[j as usize].is_none() {
                    owner[j as usize] = owner[i as usize];
                    next.push(j);
                }
            }
        }
        ring = next;
    }
    for i in 0..n {
        if calm[i] {
            cells[i].flags |= CALM;
        }
        if let Some(p) = owner[i].filter(|p| *p != 0) {
            cells[i].level = found.table[usize::from(p) - 1].level;
            if beside(i, &|j| lake(j) != 0 || g.zone[j].is_lake()) {
                cells[i].flags |= AT_LAKE;
            }
        }
    }
    Ok(Some(Shore {
        level,
        cells: Arc::new(cells),
        band: band as f32,
        pools: (!found.table.is_empty()).then(|| Arc::new(found)),
    }))
}

// ---------------------------------------------------------------------------------------------
// Prepare.

/// The `prepare` result: the lava on the grid of the solve.
#[derive(Clone)]
pub struct LavaState {
    pub region: Region,
    /// Thickness (m), heat (0..1), distance from the vent (m), smooth bed (m), largest
    /// thickness of the run (m) and strength of the ropes (0..1) per cell.
    pub cells: Arc<Vec<[f32; 6]>>,
    /// Lake weight (1 in a crater with a lake) and weight times lake level.
    pub lake: Option<Arc<Vec<[f32; 2]>>>,
    /// Where lava meets water.
    pub shore: Option<Shore>,
    pub budget: Budget,
    pub volume_m3: f64,
    pub steps: u32,
    /// The lava had stopped at the end of the run.
    pub at_rest: bool,
}

impl SimState for LavaState {
    fn bytes(&self) -> u64 {
        let lake = self.lake.as_ref().map_or(0, |l| l.len() * 8);
        let shore = self.shore.as_ref().map_or(0, |s| {
            s.cells.len() * size_of::<ShoreCell>() + s.pools.as_ref().map_or(0, |p| p.id.len() * 2)
        });
        (self.cells.len() * 24 + lake + shore) as u64
    }
}

/// The grid of the solve: blocks of pixels of `r`, about an eighth of the flow width.
fn solve_region(r: Region, s: &Settings) -> Region {
    let k = (s.width / (CELLS_PER_WIDTH * r.px))
        .floor()
        .max((s.length / (MAX_CELLS_PER_LENGTH * r.px)).ceil())
        .clamp(1.0, (r.w.min(r.h) as f64 / 16.0).max(1.0).floor()) as i64;
    let [x, y] = r.world_px();
    let (x0, y0) = (x.div_euclid(k), y.div_euclid(k));
    let x1 = (x + r.w as i64).div_euclid(k) + i64::from((x + r.w as i64).rem_euclid(k) > 0);
    let y1 = (y + r.h as i64).div_euclid(k) + i64::from((y + r.h as i64).rem_euclid(k) > 0);
    Region::on_grid(r.px * k as f64, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
}

/// `f` on `r` with non-finite values as 0.
fn finite_on(f: &Field, r: Region) -> Field {
    let mut c = Field::new(f.kind, f.region);
    let ch = f.channels.max(1) as usize;
    for (o, v) in c.data_mut().iter_mut().zip(f.data().iter().step_by(ch)) {
        *o = if v.is_finite() { *v } else { 0.0 };
    }
    if f.region == r {
        return c;
    }
    let filter = if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::Bilinear
    };
    resample(&c, r, filter)
}

/// The ground on its own grid.
fn ground_at_s(ctx: &PrepareCtx) -> Result<Field, NodeError> {
    let f = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    Ok(finite_on(f, f.region))
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let mut s = Settings::from_params(ctx.p(), ctx.seed())?;
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let r = solve_region(hf.region, &s);
    let (w, h) = (r.w as usize, r.h as usize);
    let narrow = s.width < MIN_CELLS_PER_WIDTH * r.px;
    s.width = s.width.max(MIN_CELLS_PER_WIDTH * r.px);
    let smooth = finite_on(hf, r);
    let bed: Vec<f64> = smooth.data().iter().map(|v| *v as f64).collect();
    let inside: Option<Vec<bool>> = ctx
        .field("vents")
        .map(|f| finite_on(f, r).data().iter().map(|v| *v >= 0.5).collect());
    if narrow && ctx.quality() != Quality::Draft {
        ctx.warn(format!(
            "Lava Flow: Width is too small for this Length and Simulation resolution. The flows \
             are {:.0} m wide.",
            s.width
        ));
    }
    ctx.cancelled()?;
    let reach = (0.6 * s.width / r.px).ceil() as usize;
    let (starts, mut craters) = match inside {
        None => (Some(summit_starts(w, h, &bed, &s, r.px)), None),
        Some(m) => {
            let c = craters(w, h, &bed, &m, s.crater_lake);
            let starts = rim_starts(w, h, &bed, &m, c.spill, &s, (reach, r.px));
            (starts, Some(c))
        }
    };
    let mut ground = uneven_ground(r, &s, &bed, craters.as_ref(), ctx.world().sea_level as f64)?;
    let mut src = match &starts {
        Some(p) => sources(&ground, &s, p),
        None => {
            ctx.warn("Lava Flow: the Vents mask is empty, so there is no lava.".into());
            Vec::new()
        }
    };
    let sea = ctx.world().sea_level;
    let mut before = None;
    if s.stop_at_sea {
        sea_zones(r, &s, smooth.data(), &mut ground, &mut src)?;
        if !src.is_empty() {
            let fine = ground_at_s(ctx)?;
            let vents = ctx.field("vents").map(|f| {
                let v = finite_on(f, fine.region);
                v.data().iter().map(|v| *v >= 0.5).collect()
            });
            let b = Before::find(&fine, vents, sea, (r, &s, &src))?;
            lakes::lake_zones(&b, r, &s, smooth.data(), &mut ground)?;
            before = Some(b);
            ctx.cancelled()?;
        }
    }
    let lava = {
        let c = &*ctx;
        simulate(&ground, &src, |t| {
            c.progress(t);
            c.cancelled()
        })?
    };
    if let Some(c) = &mut craters {
        let top: Vec<f32> = (smooth.data().iter().zip(&lava.thick))
            .map(|(b, t)| b + *t as f32)
            .collect();
        floor_open_craters(r, c, &top, &lava.thick)?;
    }
    let through = VOLUME_SHARE * s.length * s.thickness / r.px;
    let volume_m3 = lava.thick.iter().sum::<f64>() * r.px * r.px;
    ctx.stat("lava_volume_m3", volume_m3);
    ctx.stat("steps", lava.steps as f64);
    let cells = (0..w * h)
        .map(|i| {
            [
                lava.thick[i] as f32,
                heat_of(&lava, i, through),
                (lava.dist[i] * s.length) as f32,
                smooth.data()[i],
                lava.peak[i] as f32,
                rope_strength(&ground, &lava, i),
            ]
        })
        .collect();
    let lake = craters
        .filter(|c| c.lake.iter().any(|l| l.is_finite()))
        .map(|c| {
            Arc::new(
                c.lake
                    .iter()
                    .map(|l| {
                        if l.is_finite() {
                            [1.0, *l as f32]
                        } else {
                            [0.0; 2]
                        }
                    })
                    .collect(),
            )
        });
    let mut st = LavaState {
        region: r,
        cells: Arc::new(cells),
        lake,
        shore: None,
        budget: lava.budget,
        volume_m3,
        steps: lava.steps,
        at_rest: lava.at_rest,
    };
    drop(lava);
    if !s.stop_at_sea {
        return Ok(GlobalState::new(st));
    }
    ctx.cancelled()?;
    let after = match before {
        Some(b) if volume_m3 > 0.0 || st.lake.is_some() => {
            let drawn = lakes::draw(&st, &s, &ground_at_s(ctx)?)?;
            ctx.cancelled()?;
            lakes::after(&b, r, &s, sea, &src, drawn)?
        }
        _ => None,
    };
    ctx.cancelled()?;
    let level = |i: usize| st.lake.as_ref().map_or([0.0; 2], |l| l[i]);
    let top: Vec<f32> = (st.cells.iter().enumerate())
        .map(|(i, c)| match level(i) {
            [0.0, _] => c[3] + c[0],
            [_, l] => (c[3] + c[0]).max(l),
        })
        .collect();
    let heat = |i: usize| {
        let c = st.cells[i];
        if level(i)[0] > 0.0 {
            Some(c[1].max(LAKE_HEAT))
        } else {
            (c[0] > 0.0).then_some(c[1])
        }
    };
    st.shore = shore_of(r, &s, &ground, &top, heat, after)?;
    Ok(GlobalState::new(st))
}

/// Ropes need one direction of flow: they fade where lava of different distances meets, because
/// the distance changes too fast there.
fn rope_strength(g: &Ground, l: &Lava, i: usize) -> f32 {
    if l.thick[i] <= 0.0 {
        return 0.0;
    }
    let sides = g.neighbours(i);
    let change = |a: usize, b: usize| {
        let side = |k: usize| match sides[k] {
            OUTSIDE => 0.0,
            j if l.thick[j] <= 0.0 => 0.0,
            j => (l.dist[j] - l.dist[i]).abs(),
        };
        side(a).max(side(b)) * g.length / g.cell
    };
    let (x, y) = (change(0, 1), change(2, 3));
    1.0 - fmath::smoothstep(1.3, 2.4, (x * x + y * y).sqrt() as f32)
}

/// Heat of cell `i`: high near the vent and where much lava passed (the middle of a flow).
fn heat_of(l: &Lava, i: usize, through: f64) -> f32 {
    if l.thick[i] <= 0.0 {
        return 0.0;
    }
    let along = 1.0 - 0.75 * fmath::smoothstep(0.1, 1.15, l.dist[i] as f32);
    let core = fmath::saturate((l.passed[i] / through) as f32 * 1.6).sqrt();
    along * (0.25 + 0.75 * core)
}

/// The ground of the solve: the bed with uneven ground on it, and an uneven yield strength.
fn uneven_ground(
    r: Region,
    s: &Settings,
    bed: &[f64],
    craters: Option<&Craters>,
    sea: f64,
) -> Result<Ground, NodeError> {
    let (w, h) = (r.w as usize, r.h as usize);
    let bumps = plan(s.seed, SALT_GROUND, FbmMode::Standard, 2.6 * s.width, 2)?;
    let yields = plan(s.seed, SALT_YIELD, FbmMode::Standard, 0.9 * s.width, 2)?;
    // Bumps steeper than this hold thick pools of lava, and stop narrow flows early.
    let rise = (BUMP_THICKNESS * s.thickness).min(BUMP_WIDTH * s.width);
    let rows: Vec<Vec<(f64, f32)>> = par::map_chunks(h, CHUNK_ROWS, |rows| {
        let mut out = Vec::with_capacity(rows.len() * w);
        for y in rows {
            for x in 0..w {
                let p = wpos(r.pixel_center(x as i64, y as i64));
                let b = bed[y * w + x] + rise * bumps.eval(p) as f64;
                let k = fmath::exp(0.8 * yields.eval(p)) * 0.3 * s.thickness as f32;
                out.push((b, k));
            }
        }
        out
    });
    let (bed, critical) = rows.into_iter().flatten().unzip();
    Ok(Ground {
        w,
        h,
        cell: r.px,
        bed,
        critical,
        wall: craters.map_or_else(|| vec![false; w * h], |c| c.wall.clone()),
        dam: DAM * s.thickness,
        sea,
        zone: vec![Zone::Land; w * h],
        fill: vec![0.0; w * h],
        length: s.length,
        warm: 0.05 * s.length * s.thickness / r.px,
    })
}

// ---------------------------------------------------------------------------------------------
// Tile phase.

/// Cubic B-spline weights of the four taps around fraction `t`.
#[inline]
fn bspline(t: f32) -> [f32; 4] {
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

/// The lava at one point: thickness, heat, distance and smooth bed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sample {
    thick: f32,
    heat: f32,
    dist: f32,
    bed: f32,
    rope: f32,
}

/// The water at one point ([`Shore`]).
struct AtWater {
    /// In the sea or right beside it: lava below the sea level is under water.
    at_sea: bool,
    sea: f32,
    /// The level of the lake that is here or right beside.
    lake: Option<f32>,
    /// The level of the nearest water.
    level: f32,
    /// 1 where there are no ropes and blocks.
    calm: f32,
    /// Distance to the water (m, at most [`Shore::band`]).
    dist: f32,
    steam: f32,
}

impl LavaState {
    /// The cell under a world point and the fractions towards the next one.
    #[inline]
    fn locate(&self, p: DVec2) -> (i64, i64, f32, f32) {
        let q = (p - self.region.origin) / self.region.px - DVec2::splat(0.5);
        let f = q.floor();
        (
            f.x as i64,
            f.y as i64,
            (q.x - f.x) as f32,
            (q.y - f.y) as f32,
        )
    }

    #[inline]
    fn index(&self, x: i64, y: i64) -> usize {
        let (w, h) = (self.region.w as i64, self.region.h as i64);
        (y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize
    }

    /// True when lava is near `p` (within the reach of the samples of the tile phase).
    fn near_lava(&self, p: DVec2) -> bool {
        let (i, j, _, _) = self.locate(p);
        (-2..=3).any(|b| (-2..=3).any(|a| self.cells[self.index(i + a, j + b)][0] > 0.0))
    }

    /// The largest thickness of the run at a world point: the outline of the lava.
    fn outline(&self, p: DVec2) -> f32 {
        let (i, j, tx, ty) = self.locate(p);
        let (wx, wy) = (bspline(tx), bspline(ty));
        let mut v = 0.0f32;
        for (b, wyb) in wy.iter().enumerate() {
            for (a, wxa) in wx.iter().enumerate() {
                v += wxa * wyb * self.cells[self.index(i - 1 + a as i64, j - 1 + b as i64)][4];
            }
        }
        v
    }

    /// The smooth sample at a world point. Heat and distance are means over the lava only.
    fn sample(&self, p: DVec2) -> Sample {
        let (i, j, tx, ty) = self.locate(p);
        let (wx, wy) = (bspline(tx), bspline(ty));
        let mut s = Sample::default();
        let mut wet = 0.0f32;
        for (b, wyb) in wy.iter().enumerate() {
            for (a, wxa) in wx.iter().enumerate() {
                let g = wxa * wyb;
                let c = self.cells[self.index(i - 1 + a as i64, j - 1 + b as i64)];
                s.thick += g * c[0];
                s.bed += g * c[3];
                if c[0] > 0.0 {
                    wet += g;
                    s.heat += g * c[1];
                    s.dist += g * c[2];
                    s.rope += g * c[5];
                }
            }
        }
        if wet > 0.0 {
            s.heat /= wet;
            s.dist /= wet;
            s.rope /= wet;
        }
        s
    }

    /// Near water: what it does at a world point. `None` away from it.
    fn at_water(&self, p: DVec2) -> Option<AtWater> {
        let shore = self.shore.as_ref()?;
        let (i, j, tx, ty) = self.locate(p);
        let (wx, wy) = (bspline(tx), bspline(ty));
        let (mut flags, mut v, mut calm) = (0, [0.0f32; 2], 0.0f32);
        // levels are never mixed: the cell with the most weight counts
        let mut lake = (0.0, None);
        for (b, wyb) in wy.iter().enumerate() {
            for (a, wxa) in wx.iter().enumerate() {
                let c = &shore.cells[self.index(i - 1 + a as i64, j - 1 + b as i64)];
                let g = wxa * wyb;
                flags |= c.flags;
                v[0] += g * c.dist;
                v[1] += g * c.steam;
                if c.flags & CALM != 0 {
                    calm += g;
                }
                if c.flags & AT_LAKE != 0 && g > lake.0 {
                    lake = (g, Some(c.level));
                }
            }
        }
        let here = self.index(i + i64::from(tx >= 0.5), j + i64::from(ty >= 0.5));
        (flags != 0 || v[0] < shore.band || v[1] > 0.0).then(|| AtWater {
            at_sea: flags & AT_SEA != 0,
            sea: shore.level,
            lake: lake.1,
            level: shore.cells[here].level,
            // all of it a little before all cells are calm, so that it is exactly 1
            calm: fmath::smoothstep(0.0, 0.9, calm),
            dist: v[0],
            steam: v[1],
        })
    }

    /// The slope (tangent) of the smooth top of the lava over `px` metres.
    fn top_slope(&self, p: DVec2, px: f64) -> f32 {
        let top = |x: f64, y: f64| {
            let s = self.sample(p + DVec2::new(x, y));
            s.bed + s.thick
        };
        let (gx, gy) = (top(px, 0.0) - top(-px, 0.0), top(0.0, px) - top(0.0, -px));
        (gx * gx + gy * gy).sqrt() / (2.0 * px) as f32
    }

    /// The depth of the lava lake at a world point over ground at height `bed`.
    fn lake_depth(&self, p: DVec2, bed: f32) -> f32 {
        let Some(lake) = &self.lake else { return 0.0 };
        let (i, j, tx, ty) = self.locate(p);
        let (mut sum, mut level) = (0.0f32, 0.0f32);
        for (b, wy) in [1.0 - ty, ty].into_iter().enumerate() {
            for (a, wx) in [1.0 - tx, tx].into_iter().enumerate() {
                let c = lake[self.index(i + a as i64, j + b as i64)];
                sum += wx * wy * c[0];
                level += wx * wy * c[1];
            }
        }
        if sum < 0.5 {
            return 0.0;
        }
        (level / sum - bed).max(0.0)
    }
}

/// The noise of the tile phase.
struct Surface {
    edge: [FbmPlan; 2],
    blocks: FbmPlan,
    ropes: FbmPlan,
    steam: FbmPlan,
    /// Ropes: distance between two (m), and their strength.
    rope_gap: f32,
    rope: f32,
    block: f32,
    shift: f64,
    /// Metres per pixel, and the width of the band at the water where the lava gets cold (m).
    px: f64,
    quench: f32,
    /// How far the steam lies on the rock (m).
    steam_reach: f32,
    /// Lava this thick counts as lava for the steam on the water (m).
    some_lava: f32,
}

/// Octaves of noise of `period` that pixels of `px` can show, 1 to `most`.
fn octaves(period: f64, px: f64, most: u32) -> u32 {
    let mut n = 1;
    while n < most && period / f64::from(1u32 << n) > 2.5 * px {
        n += 1;
    }
    n
}

impl Surface {
    fn new(s: &Settings, cell: f64, px: f64) -> Result<Self, NodeError> {
        let edge = 0.45 * s.width;
        let block = 0.16 * s.width;
        let gap = 0.13 * s.width;
        let wisp = 2.5 * steam_reach(s.width).max(STEAM_PX * px);
        let shows = |size: f64| fmath::smoothstep(1.5, 4.0, (size / px) as f32);
        let strength = (s.roughness * s.thickness) as f32;
        let runny = s.runny as f32;
        let o = octaves(edge, px, 5);
        Ok(Surface {
            edge: [
                plan(s.seed, SALT_EDGE_X, FbmMode::Standard, edge, o)?,
                plan(s.seed, SALT_EDGE_Y, FbmMode::Standard, edge, o)?,
            ],
            blocks: plan(
                s.seed,
                SALT_BLOCKS,
                FbmMode::Standard,
                block,
                octaves(block, px, 5),
            )?,
            ropes: plan(s.seed, SALT_ROPES, FbmMode::Standard, 0.5 * s.width, 2)?,
            steam: plan(
                s.seed,
                SALT_STEAM,
                FbmMode::Standard,
                wisp,
                octaves(wisp, px, 3),
            )?,
            rope_gap: gap as f32,
            rope: strength * shows(gap) * (0.05 + 0.07 * runny),
            block: strength * shows(block) * (0.5 - 0.3 * runny),
            shift: 0.9 * cell,
            px,
            quench: (QUENCH * s.width).max(QUENCH_PX * px) as f32,
            some_lava: 0.1 * s.thickness as f32,
            steam_reach: steam_reach(s.width).max(STEAM_PX * px) as f32,
        })
    }
}

/// The steam at a point `above` the water (m) with the lava mask `rock`: thick at the line of
/// the water, thin and torn away from it.
fn steam_at(st: &LavaState, f: &Surface, p: DVec2, a: &AtWater, above: f32, rock: f32) -> f32 {
    // the line of the water is finer than the cells of the solve: the slope gives the distance
    let cell = st.region.px;
    let slope = st.top_slope(p, f.px.max(0.5 * cell)).max(0.02);
    let line = above.abs() / slope;
    let n = f.steam.eval(wpos(p));
    let reach = f.steam_reach * (0.8 + 1.1 * n).clamp(0.35, 1.3);
    let fade = if above >= 0.0 {
        // low places on the new land are no shore
        let d = line.clamp(0.0, (a.dist - 0.5 * cell as f32).max(0.0));
        let d = d.max(a.dist - 1.5 * cell as f32);
        rock * (1.0 - fmath::smoothstep(0.2 * reach, reach, d))
    } else {
        // lava lies under the water here: no steam along the bare coast beside a flow
        let lava = fmath::saturate(st.sample(p).thick / f.some_lava);
        lava * (1.0 - fmath::smoothstep(0.0, STEAM_WATER as f32 * reach, line))
    };
    fmath::saturate(a.steam * (1.05 + 1.3 * n)) * fade
}

/// Thickness, lava, heat and steam at one world point over ground at `bed`.
fn lava_at(st: &LavaState, s: &Settings, f: &Surface, p: DVec2, bed: f32) -> [f32; 4] {
    let lake = st.lake_depth(p, bed);
    let water = st.at_water(p);
    let mut out = [0.0f32; 4];
    if st.near_lava(p) {
        let q = wpos(p);
        let d = DVec2::new(f.edge[0].eval(q) as f64, f.edge[1].eval(q) as f64) * 2.0 * f.shift;
        let line = st.outline(p + d.clamp(DVec2::splat(-f.shift), DVec2::splat(f.shift)));
        let t = s.thickness as f32;
        // a steep, round front: from nothing to the full thickness over a short way
        let e = fmath::saturate((line - 0.05 * t) / (0.22 * t));
        if e > 0.0 {
            let c = st.sample(p);
            let round = (e * (2.0 - e)).sqrt();
            let mut v = c.thick * round;
            // the surface is smoother than the ground: it fills hollows and thins over knobs
            v += round * (c.bed - bed).clamp(-0.7 * v, 1.2 * v);
            let even = v;
            let front = water.as_ref().map_or(round, |a| round * (1.0 - a.calm));
            if f.rope > 0.0 {
                let phase = c.dist / f.rope_gap + 1.6 * f.ropes.eval(q);
                v += front * f.rope * c.rope * fmath::sin(std::f32::consts::TAU * phase);
            }
            if f.block > 0.0 {
                v += front * f.block * f.blocks.eval(q);
            }
            if let Some(a) = &water {
                // ropes and blocks make no puddles on the new land, and no way out of a lake
                for level in [a.at_sea.then_some(a.sea), a.lake].into_iter().flatten() {
                    let above = bed + even - level;
                    if above > 0.0 {
                        v = v.max(even - 0.7 * above);
                    }
                }
            }
            let v = v.max(0.0);
            let mask = fmath::smoothstep(0.0, 0.6, e);
            out = [v, mask, c.heat * mask * (0.35 + 0.65 * round), 0.0];
        }
    }
    if lake > 0.0 {
        let mask = fmath::saturate(lake / (0.1 * s.thickness as f32));
        out = [
            out[0].max(lake),
            out[1].max(mask),
            out[2].max(LAKE_HEAT * mask),
            0.0,
        ];
    }
    let pools = st.shore.as_ref().and_then(|s| s.pools.as_ref());
    let (pool, way_out) = pools.map_or((None, false), |l| l.at(p));
    let rock = out[1];
    let drowned = pool.is_some_and(|l| l.cut(bed, &mut out));
    if way_out {
        out[1] = out[1].min(lakes::WEAK);
    }
    if let Some(a) = water {
        let above = bed + out[0] - a.sea;
        if a.at_sea {
            // the line of the water is soft over one pixel
            let dry = if out[1] <= 0.0 || above.abs() > 4.0 * f.px as f32 {
                f32::from(u8::from(above >= 0.0))
            } else {
                let soft = (st.top_slope(p, f.px) * f.px as f32).max(0.01);
                fmath::saturate(0.5 + above / soft)
            };
            out[1] *= dry;
            out[2] *= dry;
        }
        // the water ends half a cell before the middle of the first dry cell
        let half = 0.5 * st.region.px as f32;
        let band = st.shore.as_ref().map_or(0.0, |s| s.band - half);
        let quench = f.quench.min(band);
        out[2] *= fmath::smoothstep(0.35 * quench, quench, a.dist - half);
        // behind a dam the ground is lower than the lake, but not under water
        let shore = drowned || a.level == a.sea || bed + out[0] >= a.level;
        if a.steam > 0.0 && shore {
            let above = match pool {
                Some(l) if drowned => bed + out[0] - l.line,
                _ => bed + out[0] - a.level,
            };
            out[3] = steam_at(st, f, p, &a, above, rock);
        }
    }
    out
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let mut s = Settings::from_params(ctx.p(), ctx.seed())?;
    let st = ctx
        .global::<LavaState>()
        .ok_or_else(|| NodeError::Contract("landform.lava_flow: no prepare state".into()))?
        .clone();
    let cell = st.region.px;
    s.width = s.width.max(MIN_CELLS_PER_WIDTH * cell);
    let hin = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let bed = finite_on(hin, r);
    let surface = Surface::new(&s, cell, r.px)?;
    // coarse pixels take the mean of several points
    let sub = (r.px / cell).ceil().clamp(1.0, 8.0) as i64;
    let w = r.w as usize;
    let flag = ctx.cancel_handle();
    let stopped = || {
        flag.as_ref()
            .is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed))
    };
    let rows: Vec<Vec<[f32; 4]>> = par::map_chunks(r.h as usize, CHUNK_ROWS, |rows| {
        let mut out = Vec::with_capacity(rows.len() * w);
        for y in rows {
            if stopped() {
                break;
            }
            for x in 0..w {
                let b = bed.data()[y * w + x];
                let c = r.pixel_center(x as i64, y as i64);
                let mut sum = [0.0f32; 4];
                for j in 0..sub {
                    for i in 0..sub {
                        let o = DVec2::new(i as f64 + 0.5, j as f64 + 0.5) / sub as f64;
                        let v = lava_at(&st, &s, &surface, c + (o - 0.5) * r.px, b);
                        sum.iter_mut().zip(v).for_each(|(s, v)| *s += v);
                    }
                }
                let k = 1.0 / (sub * sub) as f32;
                out.push(sum.map(|s| s * k));
            }
        }
        out
    });
    ctx.cancelled()?;
    let v: Vec<[f32; 4]> = rows.into_iter().flatten().collect();
    let height: Vec<f32> = bed.data().iter().zip(&v).map(|(b, v)| b + v[0]).collect();
    let pick = |k: usize| -> Vec<f32> { v.iter().map(|v| v[k]).collect() };
    ctx.stat("lava_volume_m3", st.volume_m3);
    ctx.set("height", Field::from_vec(FieldKind::Height, r, 1, &height)?);
    ctx.set(
        "lava_thickness",
        Field::from_vec(FieldKind::Height, r, 1, &pick(0))?,
    );
    ctx.set("lava", Field::from_vec(FieldKind::Mask, r, 1, &pick(1))?);
    ctx.set("heat", Field::from_vec(FieldKind::Mask, r, 1, &pick(2))?);
    ctx.set("steam", Field::from_vec(FieldKind::Mask, r, 1, &pick(3))?);
    Ok(())
}

/// Lava Flow.
pub struct LavaFlow;

impl Node for LavaFlow {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: 128,
            sim_res: (64, 128),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
    fn eval_only_params(&self) -> &'static [&'static str] {
        &["roughness"]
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
    use terrane_core::ctx::MemBackend;
    use terrane_core::eval::threads::EvalPool;
    use terrane_core::params::ParamValue;
    use terrane_core::world::WorldInfo;

    pub(super) const RIM: f64 = 700.0;

    /// A steep cone with a crater in the middle of the default world: rim at 3000 m, a gap in
    /// the south, flanks of about 30 degrees that get gentle at the foot.
    pub(super) fn cone(x: f64, y: f64) -> f64 {
        let (dx, dy) = (x - 8192.0, y - 8192.0);
        let d = (dx * dx + dy * dy).sqrt();
        let flank = |d: f64| 2600.0 * fmath::exp64(-d / 3000.0) + 100.0;
        let gap = if dy < 0.0 && dx.abs() < 150.0 {
            60.0 * (1.0 - (d - RIM).abs() / RIM).max(0.0)
        } else {
            0.0
        };
        let u = (d / RIM).min(1.0);
        flank(d.max(RIM)) - 250.0 * (1.0 - u * u) - gap
    }

    pub(super) fn whole(res: u32) -> Region {
        let r = WorldInfo::default().grid_region(res);
        let m = (res / 20) as i64;
        Region::on_grid(r.px, -m, -m, res + 2 * m as u32, res + 2 * m as u32)
    }

    pub(super) fn field(kind: FieldKind, r: Region, f: impl Fn(f64, f64) -> f64) -> Field {
        Field::from_fn(kind, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            f(p.x, p.y) as f32
        })
    }

    pub(super) fn crater(x: f64, y: f64) -> f64 {
        let (dx, dy) = (x - 8192.0, y - 8192.0);
        f64::from(u8::from(dx * dx + dy * dy < RIM * RIM))
    }

    /// The state for `height` (and `vents`) at `res` pixels across the world.
    pub(super) fn state(
        res: u32,
        p: &Params,
        height: impl Fn(f64, f64) -> f64,
        vents: Option<&dyn Fn(f64, f64) -> f64>,
    ) -> LavaState {
        let r = whole(res);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", field(FieldKind::Height, r, height));
        if let Some(v) = vents {
            b = b.input("vents", field(FieldKind::Mask, r, v));
        }
        let g = b.run_prepare(&LavaFlow).unwrap();
        g.get::<LavaState>().unwrap().clone()
    }

    /// The outputs of the tile phase on `r`.
    pub(super) fn tile(
        st: &LavaState,
        p: &Params,
        r: Region,
        height: impl Fn(f64, f64) -> f64,
    ) -> [Vec<f32>; 6] {
        let bed = field(FieldKind::Height, r, height);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", bed.clone())
            .global(GlobalState::new(st.clone()));
        b.run(&LavaFlow).unwrap();
        b.validate_outputs().unwrap();
        let get = |id: &str| b.output_field(id).unwrap().data().to_vec();
        let out = [
            bed.data().to_vec(),
            get("height"),
            get("lava"),
            get("heat"),
            get("lava_thickness"),
            get("steam"),
        ];
        assert!(out[1..].iter().flatten().all(|v| v.is_finite()));
        for m in [&out[2], &out[3], &out[5]] {
            assert!(m.iter().all(|v| (0.0..=1.0).contains(v)));
        }
        out
    }

    fn float(id: &str, v: f64) -> Params {
        Params::new().with(id, ParamValue::Float(v))
    }

    fn wet(st: &LavaState) -> Vec<bool> {
        st.cells.iter().map(|c| c[0] > 0.0).collect()
    }

    #[test]
    fn spec_is_valid_and_runny_trades_thickness_for_length() {
        assert!(SPEC.validate().is_ok());
        let get = |v| {
            let p = Params::normalize(SPEC.params, &float("runny", v)).unwrap();
            Settings::from_params(&p, 0).unwrap()
        };
        let (stiff, mid, thin) = (get(0.0), get(0.5), get(1.0));
        assert_eq!((mid.length, mid.thickness), (5000.0, 25.0));
        assert!(stiff.length < mid.length && mid.length < thin.length);
        assert!(stiff.thickness > mid.thickness && mid.thickness > thin.thickness);
    }

    #[test]
    fn volume_is_kept_and_the_flows_stop() {
        let st = state(256, &Params::new(), cone, Some(&crater));
        let b = st.budget;
        assert!(b.fed > 0.0);
        let off = (st.volume_m3 + b.left - b.fed).abs() / b.fed;
        assert!(off < 1e-9, "relative volume error {off}");
        // no lava far past the length
        assert!(st.at_rest, "still moving after {} steps", st.steps);
        let far = st.cells.iter().map(|c| c[2]).fold(0.0, f32::max);
        assert!(far > 2500.0 && far < 1.3 * 5000.0, "{far}");
        let reach = st.region.rect();
        assert!(reach.size().x > 16_000.0 && b.left == 0.0);
    }

    /// The arrays of one cell that live at the same time, by their types.
    #[test]
    fn the_declared_memory_covers_the_solve() {
        use std::mem::size_of;
        fn each<T>(_: &[T]) -> usize {
            size_of::<T>()
        }
        let g = Ground {
            w: 0,
            h: 0,
            cell: 1.0,
            bed: vec![],
            critical: vec![],
            wall: vec![],
            dam: 0.0,
            sea: 0.0,
            zone: vec![],
            fill: vec![],
            length: 1.0,
            warm: 1.0,
        };
        let c = Craters {
            wall: vec![],
            lake: vec![],
            spill: None,
            open: vec![],
        };
        let l = simulate(&g, &[], |_| Ok(())).unwrap();
        let lava = [&l.thick, &l.dist, &l.still, &l.peak, &l.passed].map(|v| each(v));
        let sea = each(&g.zone) + each(&g.fill);
        let ground = each(&g.bed) + each(&g.critical) + each(&g.wall) + sea;
        let craters = each(&c.wall) + each(&c.lake) + each(&c.open);
        // the smooth ground and its copy in f64
        let kept =
            lava.iter().sum::<usize>() + ground + craters + size_of::<f32>() + size_of::<f64>();
        // the lake and the vent flag of each pixel of S
        let kept = kept + size_of::<u16>() + size_of::<bool>();
        // `gain`, `seen` and `listed` of `simulate`; after it, the cells of the state
        let work = size_of::<[f64; 3]>() + size_of::<u32>() + size_of::<bool>();
        let state = size_of::<[f32; 6]>();
        let declared = 4 * usize::from(SPEC.prepare_layers);
        let need = kept + work.max(state);
        assert!(
            (need..=need + 8).contains(&declared),
            "{declared} for {need}"
        );
        let held = state + size_of::<[f32; 2]>() + size_of::<ShoreCell>() + size_of::<u16>();
        let declared = 4 * usize::from(SPEC.state_layers);
        assert!(
            (held..held + 4).contains(&declared),
            "{declared} for {held}"
        );
    }

    #[test]
    fn a_solve_comes_to_rest() {
        let (w, h) = (40, 200);
        let g = Ground {
            w,
            h,
            cell: 20.0,
            bed: (0..w * h)
                .map(|i| 0.3 * 20.0 * (h - i / w) as f64)
                .collect(),
            critical: vec![5.0; w * h],
            wall: vec![false; w * h],
            dam: 100.0,
            sea: f64::NEG_INFINITY,
            zone: vec![Zone::Land; w * h],
            fill: vec![0.0; w * h],
            length: 1500.0,
            warm: 50.0,
        };
        let src = [Source {
            cells: vec![(5 * w + 20) as u32, (5 * w + 21) as u32],
            volume: 1.5e6,
            rate: 600.0,
            start: 0.0,
            age: 0.0,
        }];
        let l = simulate(&g, &src, |_| Ok(())).unwrap();
        // started again from the same settings, nothing differs
        assert_eq!(l, simulate(&g, &src, |_| Ok(())).unwrap());
        assert!(l.at_rest);
        // no lava on ground higher than the lava surface at the vent ever was
        let vent = src[0].cells[0] as usize;
        let level = g.bed[vent] + l.peak[vent];
        assert!((0..w * h).all(|i| l.thick[i] <= 0.0 || g.bed[i] < level));
        let low = (0..w * h).rfind(|&i| l.thick[i] > 0.0).unwrap() / w;
        assert!((40..=110).contains(&low), "{low}");
    }

    #[test]
    fn cancel_stops_the_solve() {
        let g = Ground {
            w: 8,
            h: 8,
            cell: 10.0,
            bed: vec![0.0; 64],
            critical: vec![1.0; 64],
            wall: vec![false; 64],
            dam: 100.0,
            sea: 0.0,
            zone: vec![Zone::Land; 64],
            fill: vec![0.0; 64],
            length: 100.0,
            warm: 1.0,
        };
        let src = [Source {
            cells: vec![27],
            volume: 1e5,
            rate: 10.0,
            start: 0.0,
            age: 0.0,
        }];
        let r = simulate(&g, &src, |t| {
            if t > 0.1 {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }

    #[test]
    fn lava_starts_at_the_rim_and_never_runs_uphill() {
        let st = state(256, &float("crater_lake", 0.0), cone, Some(&crater));
        let (r, w) = (st.region, st.region.w as usize);
        // the ground gets lower away from the rim: lava stays below the crest
        let crest = cone(8192.0 + RIM, 8192.0) + 150.0;
        let mut lowest = f64::INFINITY;
        for (i, c) in st.cells.iter().enumerate().filter(|(_, c)| c[0] > 0.0) {
            let p = r.pixel_center((i % w) as i64, (i / w) as i64);
            assert!(crater(p.x, p.y) < 0.5, "lava ran back into the crater");
            assert!(f64::from(c[3] + c[0]) < crest);
            lowest = lowest.min(f64::from(c[3]));
        }
        assert!(lowest < crest - 700.0);
        // the first flow is at the gap in the south
        let gap = r.world_px();
        let at = |x: f64, y: f64| {
            let i = (x / r.px).floor() as i64 - gap[0];
            let j = (y / r.px).floor() as i64 - gap[1];
            st.cells[st.index(i, j)][0]
        };
        assert!((1..6).any(|k| at(8192.0, 8192.0 - RIM - f64::from(k) * r.px) > 0.0));
    }

    #[test]
    fn crater_lake_is_level_and_fills_to_the_gap() {
        let (p, full) = (float("crater_lake", 0.5), float("crater_lake", 1.0));
        let area = Region::on_grid(20.0, 360, 360, 100, 100);
        let mut levels = Vec::new();
        for p in [&p, &full] {
            let st = state(256, p, cone, Some(&crater));
            let [bed, height, lava, heat, ..] = tile(&st, p, area, cone);
            let mid = 50 * 100 + 50;
            assert_eq!((lava[mid], heat[mid]), (1.0, LAKE_HEAT));
            assert!(height[mid] > bed[mid]);
            assert!((height[mid] - height[mid + 5]).abs() < 0.01);
            levels.push(height[mid]);
        }
        assert!(levels[1] > levels[0]);
        // not over the rim
        assert!(f64::from(levels[1]) < cone(8192.0 + RIM, 8192.0));
    }

    #[test]
    fn scattered_or_full_vents_never_pile_up_lava() {
        let area = Region::on_grid(64.0, 40, 40, 176, 176);
        let speckle = |share: f32| {
            move |x: f64, y: f64| {
                let (i, j) = ((x / 64.0).floor() as i64, (y / 64.0).floor() as i64);
                f64::from(u8::from(hash::hash_unit(9, 1, i, j, 0) < share))
            }
        };
        let p = Params::new();
        let masks: [&dyn Fn(f64, f64) -> f64; 4] =
            [&|_, _| 1.0, &speckle(0.99), &speckle(0.5), &speckle(0.05)];
        for (k, vents) in masks.into_iter().enumerate() {
            let st = state(256, &p, cone, Some(vents));
            assert!(st.volume_m3 > 0.0, "mask {k}");
            let [.., thick, _] = tile(&st, &p, area, cone);
            let top = thick.iter().copied().fold(0.0, f32::max);
            assert!(top < 10.0 * 25.0, "mask {k}: {top} m of lava");
        }
    }

    #[test]
    fn a_full_lake_runs_over_where_the_first_flow_starts() {
        // a crater with a deep gap in the south: the way out begins inside the mask
        let open = |x: f64, y: f64| {
            let (dx, dy) = (x - 8192.0, y - 8192.0);
            if dy < 0.0 && dx.abs() < 200.0 {
                cone(x, y).min(cone(8192.0, 8192.0) + 90.0 + 0.3 * (dy + 350.0).min(0.0))
            } else {
                cone(x, y)
            }
        };
        let p = Params::new()
            .with("crater_lake", ParamValue::Float(1.0))
            .with("flows", ParamValue::Int(1));
        let st = state(512, &p, open, Some(&crater));
        let line = Region::on_grid(16.0, 512, 440, 1, 72);
        let [_, _, lava, ..] = tile(&st, &p, line, open);
        // no bare ground between the lake and the flow
        assert!(lava.iter().all(|v| *v > 0.5), "{lava:?}");
    }

    /// [`cone`] with a flat crater floor and a gap in the south that goes down to it. The
    /// floor falls 8 m from the gap to the far wall.
    fn open_cone(x: f64, y: f64) -> f64 {
        let (dx, dy) = (x - 8192.0, y - 8192.0);
        let floor = cone(8192.0, 8192.0) + 20.0 - 0.01 * dy.max(-400.0);
        let h = cone(x, y).max(floor);
        let out = 0.05 * (dy + 400.0).min(0.0);
        if dy < 0.0 && dx.abs() < 250.0 {
            h.min(floor + out)
        } else {
            h
        }
    }

    #[test]
    fn a_flow_that_closes_an_open_crater_covers_its_floor() {
        // the crater and the start of the flow, in pixels of 16 m
        let area = Region::on_grid(16.0, 448, 400, 128, 160);
        let grid = Grid::of(&area).unwrap();
        // the hollow behind the flow: its share of the crater and its depth
        let hollow = |height: &[f32]| {
            let f = priority_flood(height, grid, &Outlets::EDGES).unwrap();
            let (mut all, mut deep, mut most) = (0, 0, 0.0f32);
            for (i, (a, b)) in f.filled.iter().zip(height).enumerate() {
                let p = area.pixel_center((i % 128) as i64, (i / 128) as i64);
                if crater(p.x, p.y) > 0.5 {
                    all += 1;
                    deep += usize::from(a - b > 1.0);
                    most = most.max(a - b);
                }
            }
            (deep as f64 / all as f64, most)
        };
        let run = |res: u32, lake: f64, seed: u64| {
            let p = float("crater_lake", lake)
                .with("flows", ParamValue::Int(2))
                .with("seed", ParamValue::Seed(seed));
            let st = state(res, &p, open_cone, Some(&crater));
            assert!(st.budget.fed > 0.0 && st.volume_m3 <= st.budget.fed * (1.0 + 1e-9));
            tile(&st, &p, area, open_cone)
        };
        let mid = 112 * 128 + 64;
        for seed in [0, 1] {
            let mut levels = Vec::new();
            for res in [512, 1024] {
                // without a lake the plug leaves an empty bowl
                let [_, height, ..] = run(res, 0.0, seed);
                let (share, depth) = hollow(&height);
                assert!(share > 0.1 && depth > 20.0, "{res}: {share} {depth}");
                for lake in [0.05, 1.0] {
                    let [bed, height, lava, _, thick, _] = run(res, lake, seed);
                    let (share, depth) = hollow(&height);
                    assert!(share < 0.02 && depth < 5.0, "{res} {lake}: {share} {depth}");
                    assert!(lava[mid] > 0.99 && (height[mid] - height[mid + 9]).abs() < 0.01);
                    // no higher than the lava of the flow, and nowhere a spire
                    assert!(height[mid] - bed[mid] < 5.0 * 25.0);
                    assert!(thick.iter().all(|t| *t < 10.0 * 25.0));
                    levels.push(height[mid] - bed[mid]);
                }
            }
            let (lo, hi) =
                (levels.iter().copied()).fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(v), b.max(v)));
            assert!(hi - lo < 15.0, "{levels:?}");
        }
    }

    #[test]
    fn a_lava_floor_never_stands_above_its_own_way_out() {
        // a gap that falls 5 m per cell, with a lava dam across it: a hollow lies behind the
        // dam, far below the level of the crater
        let r = Region::on_grid(16.0, 0, 0, 40, 40);
        let n = 40 * 40;
        let dam = |i: usize| i / 40 == 12;
        let top: Vec<f32> = (0..n)
            .map(|i| {
                let walls = 30.0 * ((i % 40) as f32 - 20.0).abs();
                100.0 + 5.0 * (i / 40) as f32 + walls + if dam(i) { 22.0 } else { 0.0 }
            })
            .collect();
        let thick: Vec<f64> = (0..n).map(|i| if dam(i) { 22.0 } else { 0.0 }).collect();
        let filled = priority_flood(&top, Grid::of(&r).unwrap(), &Outlets::EDGES)
            .unwrap()
            .filled;
        // open and half open, the lake of the crater above and below the hollow
        for (open, lake) in [(1.0, 300.0), (0.5, 300.0), (1.0, 50.0)] {
            let mut c = Craters {
                wall: vec![true; n],
                lake: vec![f64::NAN; n],
                spill: None,
                open: vec![[open, lake]; n],
            };
            floor_open_craters(r, &mut c, &top, &thick).unwrap();
            let mut floor = 0;
            for (i, l) in c.lake.iter().enumerate().filter(|(_, l)| l.is_finite()) {
                assert!(*l <= f64::from(filled[i]), "{l} over {}", filled[i]);
                floor += usize::from(*l > f64::from(top[i]) + 1.0);
            }
            assert!(floor > 3, "{floor}");
        }
    }

    #[test]
    fn only_a_gap_down_to_the_floor_opens_a_crater() {
        for res in [256, 512] {
            let r = whole(res);
            let open = |h: fn(f64, f64) -> f64, share: f64| {
                let bed: Vec<f64> = (field(FieldKind::Height, r, h).data().iter())
                    .map(|v| f64::from(*v))
                    .collect();
                let mask = field(FieldKind::Mask, r, crater);
                let inside: Vec<bool> = mask.data().iter().map(|v| *v > 0.5).collect();
                craters(r.w as usize, r.h as usize, &bed, &inside, share).open
            };
            assert!(open(cone, 0.3).is_empty());
            assert!(open(open_cone, 0.0).is_empty());
            // a vent on a slope or on level ground has no walls
            assert!(open(|x, y| 0.3 * x + 0.1 * y, 0.3).is_empty());
            assert!(open(|_, _| 50.0, 0.3).is_empty());
            // the sides of a valley are walls too, but the ground behind them goes on upwards
            assert!(open(|x, y| 0.02 * y + 0.35 * (x - 8192.0).abs(), 0.3).is_empty());
            assert!(open(|x, y| 0.15 * y + 0.35 * (x - 8192.0).abs(), 0.3).is_empty());
            assert!(open(open_cone, 0.3).iter().any(|o| o[0] > 0.99));
        }
    }

    #[test]
    fn a_narrow_width_gives_narrow_flows_or_a_notice() {
        let run = |res: u32, width: f64| {
            let r = whole(res);
            let mut b = MemBackend::new(&SPEC, r)
                .with_params(&float("width", width))
                .unwrap()
                .input("height", field(FieldKind::Height, r, cone))
                .input("vents", field(FieldKind::Mask, r, crater));
            let g = b.run_prepare(&LavaFlow).unwrap();
            let volume = g.get::<LavaState>().unwrap().volume_m3;
            (volume, b.warnings().len())
        };
        let (wide, narrow) = (run(512, 160.0), run(512, 90.0));
        assert_eq!((wide.1, narrow.1), (0, 0));
        assert!(narrow.0 < 0.9 * wide.0);
        assert_eq!(run(256, 60.0).1, 1);
    }

    #[test]
    fn the_document_seed_changes_the_lava() {
        let p = Params::normalize(SPEC.params, &Params::new()).unwrap();
        let seed = |s| Settings::from_params(&p, s).unwrap().seed;
        assert_ne!(seed(1), seed(2));
    }

    #[test]
    fn heat_falls_with_the_distance_and_to_the_edges() {
        let st = state(256, &float("crater_lake", 0.0), cone, Some(&crater));
        let mean = |lo: f32, hi: f32| {
            let v: Vec<f32> = st
                .cells
                .iter()
                .filter(|c| c[0] > 0.0 && c[2] >= lo && c[2] < hi)
                .map(|c| c[1])
                .collect();
            v.iter().sum::<f32>() / v.len().max(1) as f32
        };
        assert!(mean(0.0, 1000.0) > mean(3000.0, 9000.0) + 0.15);
        let w = st.region.w as usize;
        let (mut edge, mut inner) = ((0.0, 0), (0.0, 0));
        for (i, c) in st.cells.iter().enumerate().filter(|(_, c)| c[0] > 0.0) {
            let free = around(w, st.region.h as usize, i).any(|j| st.cells[j][0] <= 0.0);
            let t = if free { &mut edge } else { &mut inner };
            *t = (t.0 + f64::from(c[1]), t.1 + 1);
        }
        assert!(inner.0 / f64::from(inner.1) > edge.0 / f64::from(edge.1) + 0.1);
    }

    #[test]
    fn no_vents_starts_at_the_top_and_an_empty_mask_gives_no_lava() {
        let hill = |x: f64, y: f64| {
            let (dx, dy) = (x - 6000.0, y - 9000.0);
            2000.0 - 0.25 * (dx * dx + dy * dy).sqrt()
        };
        let p = Params::new();
        let st = state(256, &p, hill, None);
        assert!(st.volume_m3 > 0.0 && st.lake.is_none());
        let top = st.sample(DVec2::new(6000.0, 9000.0)).thick
            + st.sample(DVec2::new(6150.0, 9150.0)).thick
            + st.sample(DVec2::new(5850.0, 8850.0)).thick;
        assert!(top > 0.0);

        let st = state(256, &p, hill, Some(&|_, _| 0.0));
        assert_eq!(st.volume_m3, 0.0);
        let area = Region::on_grid(64.0, 60, 100, 80, 80);
        let [bed, height, lava, heat, thick, steam] = tile(&st, &p, area, hill);
        assert_eq!(bed, height);
        assert!(
            [lava, heat, thick, steam]
                .iter()
                .flatten()
                .all(|v| *v == 0.0)
        );
    }

    #[test]
    fn flat_ground_gets_a_round_heap() {
        let p = Params::new().with("flows", ParamValue::Int(1));
        let st = state(256, &p, |_, _| 100.0, None);
        let r = st.region;
        let mut far = 0.0f64;
        for (i, _) in wet(&st).iter().enumerate().filter(|(_, w)| **w) {
            let p = r.pixel_center((i % r.w as usize) as i64, (i / r.w as usize) as i64);
            far = far.max((p - DVec2::splat(8192.0)).length());
        }
        let deepest = st.cells.iter().map(|c| c[0]).fold(0.0, f32::max);
        assert!(far > 200.0 && far < 3000.0, "{far}");
        assert!(deepest > 10.0 && deepest < 250.0, "{deepest}");
    }

    #[test]
    fn ground_under_the_sea_level_stops_the_lava_early() {
        let p = Params::new();
        let deep = |x: f64, y: f64| cone(x, y) - 5000.0;
        let far = |st: &LavaState| {
            wet(st).iter().filter(|w| **w).count() as f64 * st.region.px * st.region.px
        };
        let (dry, sea) = (
            state(256, &p, cone, Some(&crater)),
            state(256, &p, deep, Some(&crater)),
        );
        assert!(sea.volume_m3 > 0.0);
        assert!(far(&sea) < 0.8 * far(&dry));
        tile(&sea, &p, Region::on_grid(64.0, 90, 90, 70, 70), deep);
    }

    /// [`cone`] in the sea: the shore is about 3500 m from the middle, with a slope of 15 degrees.
    pub(super) fn isle(x: f64, y: f64) -> f64 {
        cone(x, y) - 900.0
    }

    pub(super) fn with_sea(on: bool) -> Params {
        Params::new()
            .with("stop_at_sea", ParamValue::Bool(on))
            .with("length", ParamValue::Float(9000.0))
    }

    #[test]
    fn lava_stops_at_the_sea_and_makes_a_little_land() {
        let area = Region::on_grid(32.0, 40, 40, 432, 432);
        let look = |on: bool| {
            let p = with_sea(on);
            let st = state(512, &p, isle, Some(&crater));
            let b = st.budget;
            let off = (st.volume_m3 + b.left + b.water - b.fed).abs() / b.fed;
            assert!(off < 1e-9, "relative volume error {off}");
            assert!(st.at_rest);
            (b, tile(&st, &p, area, isle))
        };
        let (old, [_, _, lava, _, _, steam]) = look(false);
        let (bed, wet) = (field(FieldKind::Height, area, isle), 32.0 * 32.0);
        let drowned = |lava: &[f32], top: &[f32]| {
            let n = (lava.iter().zip(top)).filter(|(l, h)| **l > 0.5 && **h < 0.0);
            n.count() as f64 * wet
        };
        assert!(old.water == 0.0 && steam.iter().all(|v| *v == 0.0));
        assert!(drowned(&lava, bed.data()) > 300_000.0);

        let (new, [bed, height, lava, heat, thick, steam]) = look(true);
        assert!(new.water > 0.0);
        let (mut land, mut tall, mut hot) = (0, 0.0f32, 0);
        for i in 0..bed.len() {
            let h = height[i];
            if h < 0.0 {
                // only the soft edge of the last pixel
                assert!(lava[i] <= 0.5 && heat[i] < 0.2, "{} at {h}", lava[i]);
            }
            if bed[i] < 0.0 && h > 0.0 {
                land += 1;
                tall = tall.max(h);
                // no column of lava in deep water
                assert!(bed[i] > -250.0 && thick[i] < 300.0);
                // no holes in the new land (thin lava is the soft outline of the flow)
                assert!(lava[i] >= 0.5 || thick[i] < 10.0, "{} at {h}", lava[i]);
            }
            hot += usize::from(steam[i] > 0.3);
        }
        assert!(land > 60, "{land} pixels of new land");
        assert!(tall < 4.0 * 25.0, "{tall}");
        assert!(hot > 30, "{hot} pixels of steam");
        // steam only near a shore with lava
        for (i, v) in steam.iter().enumerate().filter(|(_, v)| **v > 0.0) {
            let (x, y) = ((i % 432) as i64, (i / 432) as i64);
            let near = (-9..=9).any(|b| {
                (-9..=9).any(|a| {
                    let (x, y) = (x + a, y + b);
                    (0..432).contains(&x)
                        && (0..432).contains(&y)
                        && lava[(y * 432 + x) as usize] > 0.5
                })
            });
            assert!(near && height[i] < 120.0, "steam {v} far from the shore");
        }
    }

    /// Lava in the sea of [`isle`] with this width and thickness, in pixels of 16 m.
    fn shore(width: f64, thickness: f64) -> (LavaState, Params, [Vec<f32>; 6]) {
        let p = with_sea(true)
            .with("width", ParamValue::Float(width))
            .with("thickness", ParamValue::Float(thickness))
            .with("length", ParamValue::Float(11_000.0))
            .with("runny", ParamValue::Float(1.0));
        let st = state(1024, &p, isle, Some(&crater));
        let out = tile(&st, &p, Region::on_grid(16.0, 200, 200, 624, 624), isle);
        (st, p, out)
    }

    /// True when `f` holds for a pixel at most `m` pixels from pixel `i` of [`shore`].
    fn within(i: usize, m: i64, f: impl Fn(usize) -> bool) -> bool {
        let (x, y) = ((i % 624) as i64, (i / 624) as i64);
        (-m..=m).any(|b| {
            (-m..=m).any(|a| {
                let (x, y) = (x + a, y + b);
                let inside = (0..624).contains(&x) && (0..624).contains(&y);
                inside && a * a + b * b <= m * m && f((y * 624 + x) as usize)
            })
        })
    }

    #[test]
    fn the_steam_is_a_line_on_the_rock_for_each_width() {
        for (width, thickness) in [(330.0, 22.0), (900.0, 40.0)] {
            let (_, _, [_, height, lava, _, _, steam]) = shore(width, thickness);
            let (mut all, mut wet, mut deep, mut far) = (0, 0, 0, 0);
            for i in (0..steam.len()).filter(|i| steam[*i] > 0.1) {
                all += 1;
                wet += usize::from(height[i] < 0.0);
                deep += usize::from(height[i] < -10.0);
                // 6 pixels are 96 m, also for flows of 900 m
                let line = |j: usize| (height[j] < 0.0) != (height[i] < 0.0);
                far += usize::from(!within(i, 6, line) || !within(i, 7, |j| lava[j] > 0.5));
            }
            assert!(all > 150, "{all} pixels of steam at {width} m");
            assert!(50 * far < all, "{far} of {all} pixels far from the shore");
            // the Water layer of the 3D view hides steam over deep water
            assert!(2 * wet < all && 4 * deep < all, "{wet} and {deep} of {all}");
        }
    }

    #[test]
    fn narrow_flows_get_a_dark_edge_and_steam_too() {
        let (_, _, [_, height, lava, heat, _, steam]) = shore(80.0, 8.0);
        let mut hot = 0;
        for i in (0..lava.len()).filter(|i| height[*i] >= 0.0 && lava[*i] > 0.5) {
            if !within(i, 2, |j| height[j] < 0.0) {
                continue;
            }
            assert!(heat[i] < 0.3, "heat {} at the water", heat[i]);
            if within(i, 8, |j| heat[j] > 0.5) {
                hot += 1;
                assert!(within(i, 3, |j| steam[j] > 0.3), "no steam");
            }
        }
        assert!(hot > 50, "{hot} pixels of hot shore");
    }

    #[test]
    fn the_lava_cools_to_the_water_without_a_step() {
        let (st, p, _) = shore(330.0, 22.0);
        let mut s = Settings::from_params(&Params::defaults(SPEC.params), 0).unwrap();
        s.width = p.float("width").unwrap();
        let quench = Surface::new(&s, st.region.px, 16.0).unwrap().quench;
        let (mut last, mut ends) = (None, 0);
        for i in 0..624 * 624 {
            let q = DVec2::new(16.0 * (200 + i % 624) as f64, 16.0 * (200 + i / 624) as f64);
            let here = st.at_water(q).map(|a| a.dist);
            if i % 624 > 0
                && let (Some(d), None) | (None, Some(d)) = (last, here)
            {
                ends += 1;
                assert!(d >= 0.9 * quench, "the sea ends at {d} of {quench} m");
            }
            last = here;
        }
        assert!(ends > 100, "{ends}");
    }

    #[test]
    fn the_sea_changes_nothing_when_no_lava_gets_there() {
        // short flows on a high cone: the sea is far away
        let high = |x: f64, y: f64| cone(x, y) - 200.0;
        let area = Region::on_grid(64.0, -5, -5, 266, 266);
        let run = |on: bool| {
            let p = with_sea(on).with("length", ParamValue::Float(2500.0));
            let st = state(256, &p, high, Some(&crater));
            assert!(st.shore.is_none() && st.volume_m3 > 0.0);
            tile(&st, &p, area, high)
        };
        let (off, on) = (run(false), run(true));
        assert!(off[0].iter().any(|h| *h < 0.0));
        for (a, b) in off.iter().zip(&on) {
            assert!(a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits()));
        }
    }

    #[test]
    fn a_small_hollow_below_the_sea_level_is_land() {
        // too small for a lake (see `lakes` for a large one)
        let pit = |x: f64, y: f64| {
            let (dx, dy) = (x - 8192.0, y - 5000.0);
            if dx * dx + dy * dy < 65.0 * 65.0 {
                -30.0
            } else {
                cone(x, y)
            }
        };
        let p = with_sea(true);
        let st = state(1024, &p, pit, Some(&crater));
        assert!(st.shore.is_none() && st.budget.water == 0.0);
        let low = |c: &&[f32; 6]| c[0] > 0.0 && c[3] < 200.0;
        assert!(st.cells.iter().any(|c| low(&c)));
    }

    #[test]
    fn a_vent_on_the_sea_bed_makes_a_small_heap() {
        let p = with_sea(true).with("flows", ParamValue::Int(1));
        for (depth, island) in [(600.0, false), (20.0, true)] {
            let st = state(256, &p, |_, _| -depth, None);
            let b = st.budget;
            assert!(b.fed > 0.0 && (st.volume_m3 + b.water - b.fed).abs() < 1e-9 * b.fed);
            let most = st.cells.iter().map(|c| c[0]).fold(0.0, f32::max);
            assert!(most > 5.0 && most < 300.0, "{most}");
            let area = Region::on_grid(32.0, 200, 200, 112, 112);
            let [_, height, lava, heat, ..] = tile(&st, &p, area, |_, _| -depth);
            assert_eq!(height.iter().any(|h| *h > 0.0), island, "{depth}");
            assert_eq!(lava.iter().any(|m| *m > 0.6), island);
            assert!(island || heat.iter().all(|m| *m == 0.0));
        }
    }

    #[test]
    fn the_shore_has_the_same_bits_in_tiles_and_for_every_thread_count() {
        let p = with_sea(true);
        let run = |threads: u32| {
            let pool = EvalPool::new("lava-test", threads, 0).unwrap();
            pool.install(|| {
                let st = state(256, &p, isle, Some(&crater));
                let all = tile(&st, &p, Region::on_grid(16.0, 200, 200, 620, 620), isle);
                let part = tile(&st, &p, Region::on_grid(16.0, 391, 233, 300, 77), isle);
                (all, part)
            })
        };
        let (all, part) = run(1);
        assert!(all[5].iter().any(|v| *v > 0.3));
        for (a, b) in all.iter().zip(&part) {
            for y in 0..77 {
                assert_eq!(a[(y + 33) * 620 + 191..][..300], b[y * 300..][..300]);
            }
        }
        assert!(run(3) == (all, part));
    }

    #[test]
    fn nan_ground_gives_finite_results() {
        let p = Params::new();
        let holes = |x: f64, y: f64| {
            if (x / 700.0) as i64 % 5 == 0 {
                f64::NAN
            } else {
                cone(x, y)
            }
        };
        let st = state(
            128,
            &p,
            holes,
            Some(&|x, y| if x < 3000.0 { f64::NAN } else { crater(x, y) }),
        );
        assert!(st.cells.iter().flatten().all(|v| v.is_finite()));
        let r = Region::on_grid(100.0, 50, 50, 60, 60);
        let mut b = MemBackend::new(&SPEC, r)
            .input("height", field(FieldKind::Height, r, holes))
            .global(GlobalState::new(st));
        b.run(&LavaFlow).unwrap();
        for id in ["height", "lava", "heat", "lava_thickness", "steam"] {
            assert!(
                b.output_field(id)
                    .unwrap()
                    .data()
                    .iter()
                    .all(|v| v.is_finite())
            );
        }
    }

    #[test]
    fn the_picture_depends_little_on_the_resolution() {
        let p = float("crater_lake", 0.0);
        let area = Region::on_grid(64.0, 40, 40, 176, 176);
        let mask = |res| {
            let st = state(res, &p, cone, Some(&crater));
            let [_, _, lava, ..] = tile(&st, &p, area, cone);
            lava.iter().map(|v| *v > 0.5).collect::<Vec<bool>>()
        };
        let (a, b) = (mask(512), mask(1024));
        let both = a.iter().zip(&b).filter(|(a, b)| **a && **b).count() as f64;
        let any = a.iter().zip(&b).filter(|(a, b)| **a || **b).count() as f64;
        assert!(both / any > 0.6, "{}", both / any);
    }

    #[test]
    fn tiles_equal_the_whole() {
        let p = Params::new();
        let st = state(256, &p, cone, Some(&crater));
        let all = tile(&st, &p, Region::on_grid(16.0, 440, 380, 120, 90), cone);
        let part = tile(&st, &p, Region::on_grid(16.0, 475, 411, 40, 33), cone);
        assert!(all[2].iter().any(|v| *v > 0.5));
        for (a, b) in all.iter().zip(&part) {
            for y in 0..33 {
                assert_eq!(a[(y + 31) * 120 + 35..][..40], b[y * 40..][..40]);
            }
        }
    }
}
