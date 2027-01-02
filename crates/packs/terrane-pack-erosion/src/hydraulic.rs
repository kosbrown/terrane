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
//! - Bedrock floor and painted outlets (HR9, Hydraulic Erosion only, own design):
//!   `bedrock_mode` None (default), Input (the optional `bedrock` input) or From elevation and
//!   slope ([`crate::common::AutoBedrock`]: the height minus a soil depth that rises with the
//!   elevation above the sea and falls to zero above the cliff angle). No step of the solve
//!   and no step of the tile phase (incision, droplets, relaxation) cuts a cell below its floor
//!   `min(bedrock, input)`: `h = max(h, floor)` after every step; deposits may cover it. The
//!   optional `outlets` mask: cells above 0.5 are outlets of the priority-flood, with the map
//!   edge and the sea. With None and no outlets the result is the same bits as before.
//! - Tectonic uplift (HL4, Hydraulic Erosion only): the optional `uplift` mask (0..1) says where
//!   the land rises; `uplift_rate` (m per year) times `duration` (years) is the total uplift
//!   where the mask is 1, spread evenly over the iterations of the solve. The solve is the
//!   implicit stream-power equation with uplift of Braun and Willett (2013), so ridges and
//!   valleys grow out of the painted uplift (Cordonnier et al. 2016; Schott et al. 2023, ACM
//!   TOG 42(5)). The wear and deposit masks, Preserve volume and the deposit detail of the tile
//!   phase measure the change against the uplifted input. Without the input the result is the
//!   same bits as before.
//! - Routing (HL5, Hydraulic Erosion only): Single receiver (default, the result before HL5) or
//!   Random per iteration ([`crate::stream::Routing`]; Schott et al. 2023, ACM TOG 42(5)).
//! - Droplet flow (HL23, Hydraulic Erosion only): Independent (default, the result before
//!   HL23) or Discharge and momentum: the droplet detail runs `river_rounds` rounds with the
//!   persistent discharge and momentum maps of [`crate::droplets::run_rivers`] (after Nicholas
//!   McDonald's particle hydrology articles, 2020 and 2023), seeded with the flow mask and the
//!   flow direction of the solve, so rivers wear wider downstream. The halo grows with the
//!   rounds; [`MAX_RIVER_ROUNDS`] keeps it within the evaluator's halo bound.

use crate::common::{
    AutoBedrock, Cancel, HARDNESS_RESISTANCE, RELAX_LOOP, RELAX_RATE, angle, bedrock_on, box_down,
    channel, clamp_to_floor, crop_vec, field_of, finite_copy, flag, floor_of, flow_mask, input,
    int, local_levels, mask_on, mask_set, metres, number, onto, onto_linear, onto_smooth,
    relax_consts, relax_with_floor, same_px, sim_res_param, soft_mask, tan_deg, up_linear,
};
use crate::creep::CreepCfg;
use crate::droplets::{self, DropCfg, FlowSeed, RiverCfg};
use crate::incise::{INCISE_LOOP, incise, incise_consts};
use crate::stream::{self, Routing, StreamCfg, StreamExtra, StreamIn, StreamOut, Uplift};
use crate::talus::Grid;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::eval::request::DEFAULT_HALO_CAP_PX;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::MaskSet;
use terrane_core::node::offload::{CpuOnly, JacobiJob, TileOffload, on_host, run_jacobi};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState, StructuralTest};
use terrane_core::ops::{fmath, hash};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};
use terrane_core::world::WorldInfo;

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
/// Width of the fade of the automatic soil depth below the cliff angle (degrees).
pub const CLIFF_FADE_DEG: f64 = 10.0;
/// Default uplift rate (m per year): 1 mm per year, a fast-rising range such as the Alps
/// (Braun and Willett 2013 use 0.5 to 2 mm per year in their examples).
pub const UPLIFT_RATE_DEFAULT: f64 = 0.001;
/// Default duration of the uplift (years): with the default rate 1000 m of total uplift.
pub const UPLIFT_DURATION_DEFAULT: f64 = 1_000_000.0;
/// Local pyramid factors of the tile phase.
const LEVELS: [u32; 2] = [4, 1];

/// The two variants of this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Hydraulic,
    CutDeepen,
}

/// Options of `bedrock_mode` (HR9; names in docs/names.md).
static BEDROCK_MODES: &[(&str, &str)] = &[
    ("none", "None"),
    ("input", "Input"),
    ("auto", "From elevation and slope"),
];

/// Options of `routing` (HL5; names in docs/names.md).
static ROUTINGS: &[(&str, &str)] = &[
    ("single", "Single receiver"),
    ("random", "Random per iteration"),
];

/// Options of `droplet_flow` (HL23; names in docs/names.md, proposed).
static DROPLET_FLOWS: &[(&str, &str)] = &[
    ("independent", "Independent"),
    ("rivers", "Discharge and momentum"),
];

/// Most rounds of the river droplets: the largest count whose tile-phase halo stays within the
/// evaluator's halo bound (`DEFAULT_HALO_CAP_PX`, plan 2.2); a test checks both sides.
pub const MAX_RIVER_ROUNDS: u32 = 5;
/// Default rounds of the river droplets.
pub const DEFAULT_RIVER_ROUNDS: u32 = 4;
/// Share of a round's own water that enters the river maps (the rest is memory). McDonald
/// mixes a small share per batch over thousands of batches; with at most five rounds a half
/// share lets the droplets' own rivers show (own tuning on the HL23 fixture).
pub const RIVER_MEMORY_RATE: f32 = 0.5;
/// Own discharge (droplet water per round) at which the droplets' share is one half: about
/// four droplets passing, against about one on open slopes at a spacing of 3 px (own tuning).
pub const RIVER_DISCHARGE_HALF: f32 = 4.0;
/// Push of the mean flow on a droplet that moves the same way (own tuning: higher values let
/// droplets overshoot bends).
pub const RIVER_MOMENTUM_TRANSFER: f32 = 0.5;
/// Capacity gain at full discharge (rivers carry three times the load of sheet flow).
pub const RIVER_ENTRAINMENT: f32 = 2.0;
/// Droplet inertia at full discharge (0.3 on open slopes): less friction in rivers.
pub const RIVER_INERTIA: f32 = 0.7;
/// Brush radius added at full discharge (pixels): the brush grows from 2.5 to 5 px, so a full
/// river is about twice as wide as a rill.
pub const RIVER_WIDEN_PX: f32 = 2.5;

/// Upper end of the Creep slider (m² per year); typed values go up to 100.
pub const CREEP_SLIDER_MAX: f64 = 0.05;

/// Step of the Creep slider (m² per year).
pub const CREEP_STEP: f64 = 0.0005;

const SEED: ParamSpec = ParamSpec::new("seed", "Seed", ParamKind::Seed)
    .help("Changes the random choices of the flow routing and the droplets.");

/// The river maps are built only by droplets that leave their water in them.
const RIVERS: Cond = Cond::All(&[
    Cond::Is {
        param: "droplet_flow",
        value: CondValue::Enum("rivers"),
    },
    Cond::Greater {
        param: "droplets",
        value: 0.0,
    },
]);

/// Creep is the only step that reads the critical slope.
const CREEPS: Cond = Cond::Greater {
    param: "creep",
    value: 0.0,
};

/// The floor is made from the elevation and the slope.
const AUTO_BEDROCK: Cond = Cond::Is {
    param: "bedrock_mode",
    value: CondValue::Enum("auto"),
};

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
    ParamSpec::new(
        "droplet_flow",
        "Droplet flow",
        ParamKind::Enum {
            options: DROPLET_FLOWS,
            default: "independent",
        },
    )
    .group("Detail")
    .help(
        "How the droplets above the simulation resolution move. Independent: every droplet \
         finds its own way. Discharge and momentum: droplets leave their water and direction \
         in maps that later droplets follow, so they gather into rivers that wear wider where \
         more water flows. Slower; needs Droplets above 0.",
    ),
    int(
        "river_rounds",
        "River rounds",
        1,
        MAX_RIVER_ROUNDS as i64,
        DEFAULT_RIVER_ROUNDS as i64,
    )
    .group("Detail")
    .visible_when(RIVERS)
    .help(
        "Discharge and momentum: rounds of droplets that build up the river maps. More rounds \
         give clearer rivers but take longer.",
    ),
    ParamSpec::new(
        "routing",
        "Routing",
        ParamKind::Enum {
            options: ROUTINGS,
            default: "single",
        },
    )
    .group("Solve")
    .help(
        "How water finds its way down in the solve. Single receiver: every cell drains to its \
         steepest neighbour. Random per iteration: every step each cell drains to a lower \
         neighbour picked at random, steeper ones more often, so rivers wander less straight \
         along the pixel grid.",
    ),
    flag("preserve_volume", "Preserve volume", false)
        .group("Solve")
        .help("Scales the deposits so they hold exactly the worn material."),
    // Slider 0 to 0.05 in steps of 0.0005 (shown with 4 decimals): the useful values (0.002 to
    // 0.01 on the default world, docs/nodes/erosion.md) must be visible and reachable by drag;
    // with the generic 0..1 slider (2 decimals, step 0.01) 0.003 showed as "0.00".
    ParamSpec::new(
        "creep",
        "Creep",
        ParamKind::Float {
            min: 0.0,
            max: 100.0,
            soft_min: 0.0,
            soft_max: CREEP_SLIDER_MAX,
            default: 0.0,
            step: CREEP_STEP,
            unit: Unit::None,
            log: false,
        },
    )
    .group("Solve")
    .help(
        "Soil creep between the channels in square metres per year (one solve step is \
         10,000 years). Rounds the hilltops and keeps the slopes straight below the critical \
         slope. 0 is off; 0.002 to 0.01 gives rounded hills on the default world.",
    )
    .mutation(0.3),
    angle("critical_slope", "Critical slope", 35.0)
        .group("Solve")
        .visible_when(CREEPS)
        .help(
            "Slope angle that creeping soil cannot pass: near it the creep grows very fast, \
             so hillsides steepen toward this angle but not beyond.",
        )
        .mutation(0.1),
    ParamSpec::new(
        "bedrock_mode",
        "Bedrock",
        ParamKind::Enum {
            options: BEDROCK_MODES,
            default: "none",
        },
    )
    .group("Bedrock")
    .help(
        "A floor that no erosion cuts below; deposits may cover it. None: no floor. Input: the \
         Bedrock input. From elevation and slope: the height minus a soil depth, with no soil \
         on cliffs, so cliffs stay.",
    ),
    metres("soil_depth", "Soil depth", (0.0, 1000.0), (0.0, 50.0), 10.0)
        .group("Bedrock")
        .visible_when(AUTO_BEDROCK)
        .help(
            "From elevation and slope: depth of the erodible soil at sea level on gentle slopes.",
        ),
    number("soil_rise", "Soil rise", (0.0, 1000.0), (0.0, 50.0), 10.0)
        .group("Bedrock")
        .visible_when(AUTO_BEDROCK)
        .help(
            "From elevation and slope: extra soil depth in metres for every 1000 m above sea \
             level.",
        ),
    angle("cliff_angle", "Cliff angle", 45.0)
        .group("Bedrock")
        .visible_when(AUTO_BEDROCK)
        .help(
            "From elevation and slope: slopes this steep have no soil, so they keep their \
             shape. The soil thins over the 10 degrees below this angle.",
        ),
    ParamSpec::new(
        "uplift_rate",
        "Uplift rate",
        ParamKind::Float {
            min: 0.0,
            max: 0.1,
            soft_min: 0.0,
            soft_max: 0.01,
            default: UPLIFT_RATE_DEFAULT,
            step: 0.0001,
            unit: Unit::None,
            log: false,
        },
    )
    .group("Uplift")
    .help(
        "How fast the land rises where the Uplift input is 1, in metres per year (0.001 is \
         1 mm per year). Only used when the Uplift input is connected.",
    )
    .mutation(0.3),
    ParamSpec::new(
        "duration",
        "Duration",
        ParamKind::Float {
            min: 1000.0,
            max: 100_000_000.0,
            soft_min: 10_000.0,
            soft_max: 10_000_000.0,
            default: UPLIFT_DURATION_DEFAULT,
            step: 0.0,
            unit: Unit::Years,
            log: true,
        },
    )
    .group("Uplift")
    .help(
        "Years of uplift over the whole solve. The land rises by the uplift rate times this \
         time, while the rivers cut it into ridges and valleys.",
    )
    .mutation(0.3),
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
        InputSpec::new("loose", "Loose", PortKind::Height)
            .optional()
            .combine(Combine::Add),
        InputSpec::new("bedrock", "Bedrock", PortKind::Height)
            .optional()
            .combine(Combine::Max),
        InputSpec::new("outlets", "Outlets", PortKind::Mask).optional(),
        InputSpec::new("uplift", "Uplift", PortKind::Mask).optional(),
        InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("flow", "Flow", PortKind::Mask),
        OutputSpec::new("flow_dir", "Flow direction", PortKind::Vector2),
        OutputSpec::new("wear", "Wear", PortKind::Mask),
        OutputSpec::new("deposit", "Deposit", PortKind::Mask),
        OutputSpec::new("sediment", "Sediment", PortKind::Mask),
        OutputSpec::new("soil_flow", "Soil flow", PortKind::Mask),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: GLOBAL,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 9_500.0,
        mem_layers: 14,
    },
    // 2: the flow mask of a request finer than S upsamples ln(area) linearly. 3: the sediment of
    // a lake covers its bed (`prepare` only: the GPU kernel of the tile phase stays the same).
    impl_version: 3,
    mask_maps: 11,
    state_layers: 10,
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
        InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("wear", "Wear", PortKind::Mask),
        OutputSpec::new("flow", "Flow", PortKind::Mask),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: GLOBAL,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 8700.0, // Q1b: measured, docs/perf/final/node-costs.json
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
    /// Uplift over the whole solve (m); `None` without uplift (HL4).
    pub uplift: Option<Arc<Field>>,
    /// `K dt` per iteration used by the solve.
    pub kdt: f64,
    /// Volume change of the solve (m^3).
    pub volume_delta: f64,
    /// The node that made the state (its tile phase differs).
    pub variant: Variant,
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
        .sum::<u64>()
            + self.uplift.as_ref().map_or(0, |f| f.bytes())
    }

    /// The tile phase for the node's GPU kernel (GP7): the incision and relaxation loops go to
    /// `off`.
    fn tile_phase(
        &self,
        ctx: &mut EvalCtx,
        off: &mut dyn TileOffload,
    ) -> Option<Result<(), NodeError>> {
        Some(eval_with(ctx, self.variant, off))
    }
}

/// The bedrock floor of Hydraulic Erosion (HR9).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BedrockMode {
    /// No floor (the default; the result of the node before HR9).
    None,
    /// The `bedrock` input.
    Input,
    /// The height minus a soil depth from elevation and slope.
    Auto(AutoBedrock),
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
    /// Bedrock floor (HR9).
    bedrock: BedrockMode,
    /// Total uplift (m) where the uplift mask is 1: rate times duration (HL4).
    uplift_m: f64,
    /// Receiver choice of the solve (HL5).
    routing: Routing,
    /// How the droplets of the tile phase move (HL23).
    droplet_flow: DropletFlow,
}

/// How the droplets of the tile phase move (HL23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropletFlow {
    /// Every droplet finds its own way (the result before HL23).
    Independent,
    /// River memory: discharge and momentum maps over `rounds` rounds.
    Rivers { rounds: u32 },
}

/// The droplet flow of the params (Hydraulic Erosion).
pub fn droplet_flow(p: &Params) -> Result<DropletFlow, NodeError> {
    Ok(match p.choice("droplet_flow")? {
        "rivers" => DropletFlow::Rivers {
            rounds: p.int("river_rounds")?.clamp(1, MAX_RIVER_ROUNDS as i64) as u32,
        },
        _ => DropletFlow::Independent,
    })
}

/// The bedrock mode of the params (`sea_level` of the world, m).
pub fn bedrock_mode(p: &Params, sea_level: f64) -> Result<BedrockMode, NodeError> {
    Ok(match p.choice("bedrock_mode")? {
        "input" => BedrockMode::Input,
        "auto" => BedrockMode::Auto(AutoBedrock {
            depth: finite_or_zero(p.float("soil_depth")?).clamp(0.0, 1000.0),
            rise: finite_or_zero(p.float("soil_rise")?).clamp(0.0, 1000.0) / 1000.0,
            cliff: fmath::to_radians64(p.angle_deg("cliff_angle")?.clamp(1.0, 89.0)),
            fade: fmath::to_radians64(CLIFF_FADE_DEG),
            sea_level,
        }),
        _ => BedrockMode::None,
    })
}

fn settings(p: &Params, node_seed: u64, v: Variant, sea: f64) -> Result<Settings, NodeError> {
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
        bedrock: BedrockMode::None,
        uplift_m: 0.0,
        routing: Routing::Single,
        droplet_flow: DropletFlow::Independent,
    };
    Ok(match v {
        Variant::Hydraulic => Settings {
            deposition: p.float("deposition")?.max(0.0),
            talus: tan_deg(p.angle_deg("talus")?),
            droplets: p.float32("droplets")?.clamp(0.0, 1.0),
            preserve: p.bool("preserve_volume")?,
            creep: finite_or_zero(p.float("creep")?).clamp(0.0, 100.0),
            critical: tan_deg(p.angle_deg("critical_slope")?.clamp(1.0, 85.0)),
            bedrock: bedrock_mode(p, sea)?,
            uplift_m: finite_or_zero(p.float("uplift_rate")?).clamp(0.0, 0.1)
                * finite_or_zero(p.float("duration")?).clamp(0.0, 1e8),
            routing: match p.choice("routing")? {
                "random" => Routing::RandomPerIteration,
                _ => Routing::Single,
            },
            droplet_flow: droplet_flow(p)?,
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

/// The settings of the river memory of the droplet detail (HL23).
pub fn river_cfg() -> RiverCfg {
    RiverCfg {
        memory_rate: RIVER_MEMORY_RATE,
        discharge_half: RIVER_DISCHARGE_HALF,
        momentum_transfer: RIVER_MOMENTUM_TRANSFER,
        entrainment: RIVER_ENTRAINMENT,
        river_inertia: RIVER_INERTIA,
        widen_px: RIVER_WIDEN_PX,
    }
}

/// Droplet settings of the detail step at amount `a` (0..1) with the river memory of `rounds`
/// rounds (HL23).
pub fn river_drop_cfg(a: f32, seed: u64, rounds: u32) -> DropCfg {
    DropCfg {
        rounds,
        ..drop_cfg(a, seed)
    }
}

/// Halo of the tile phase in pixels (Independent droplets).
pub fn halo_px(v: Variant) -> u32 {
    halo_px_with(v, DropletFlow::Independent)
}

/// Halo of the tile phase in pixels with the droplet flow `flow`: it grows with the rounds of
/// the river droplets.
pub fn halo_px_with(v: Variant, flow: DropletFlow) -> u32 {
    let per = INCISION_STEPS + THERMAL_STEPS;
    let drops = match (v, flow) {
        (Variant::CutDeepen, _) => 0,
        (Variant::Hydraulic, DropletFlow::Independent) => droplets::halo_px(&drop_cfg(1.0, 0)),
        (Variant::Hydraulic, DropletFlow::Rivers { rounds }) => {
            droplets::halo_px_rivers(&river_drop_cfg(1.0, 0, rounds), &river_cfg())
        }
    };
    LEVELS[0] * (per + 1) + per + drops + 8
}

/// The tile-phase halo bound the river rounds are capped to (pixels).
pub const HALO_BOUND_PX: u32 = DEFAULT_HALO_CAP_PX;

/// The flow mask is full at a drainage area of the world area divided by this: a sixteenth of
/// the world, the size of a main river's basin.
const FULL_FLOW_DIVISOR: f64 = 16.0;

/// Smallest full-flow drainage area (m^2, 10 ha), so a small world still has streams.
const MIN_FULL_FLOW_M2: f64 = 1e5;

/// Shortest flow vector (after the resampling) that still has a direction.
const MIN_DIR_LEN: f32 = 1e-6;

/// Natural log of the drainage area (m^2) at which the flow mask is full.
fn ln_full(world_w: f64) -> f32 {
    fmath::ln64((world_w * world_w / FULL_FLOW_DIVISOR).max(MIN_FULL_FLOW_M2)) as f32
}

fn prepare_impl(ctx: &mut PrepareCtx, v: Variant) -> Result<GlobalState, NodeError> {
    let s = settings(ctx.p(), ctx.seed(), v, ctx.world().sea_level as f64)?;
    let h = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?
        .clone();
    let p = h.region;
    let cfg = stream_cfg(&s, v, ctx.world(), p);
    // Cut Deepen has no Loose and no Outlets input
    let extra_input = |ctx: &PrepareCtx, id: &str| {
        if v == Variant::Hydraulic {
            ctx.field(id).cloned()
        } else {
            None
        }
    };
    let loose = extra_input(ctx, "loose");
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
    let bedrock = bedrock_field(ctx, s.bedrock, &h)?;
    let outlets = extra_input(ctx, "outlets");
    let uplift_mask = extra_input(ctx, "uplift");
    let extra = StreamExtra {
        bedrock: bedrock.as_ref(),
        outlets: outlets.as_ref(),
        uplift: uplift_mask
            .as_ref()
            .filter(|_| s.uplift_m > 0.0)
            .map(|mask| Uplift {
                mask,
                total_m: s.uplift_m,
            }),
        routing: s.routing,
    };
    let out = {
        let c = &*ctx;
        stream::solve_ext(&inp, &cfg, &creep, &extra, &mut |f| {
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
    // the change of the erosion is measured against the uplifted input (HL4)
    let h_base = uplifted_input(&h_in, out.uplift.as_deref());
    if let Some(u) = &out.uplift {
        ctx.stat(
            "uplift_m3",
            u.iter().map(|v| *v as f64).sum::<f64>() * p.px * p.px,
        );
    }
    if s.preserve {
        match preserve_volume(&mut h_out, &h_base) {
            None => ctx.warn(
                "Preserve volume: nothing was deposited, so the wear could not be kept.".into(),
            ),
            Some(lift) => {
                if let Some(text) = lift_notice(lift, &h_in, ctx.world().sea_level) {
                    ctx.warn(text);
                }
            }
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
    hydro_state(out, h_in, &h_out, s.kdt, volume_delta, v)
}

/// The input raised by the uplift (HL4); the input itself without uplift.
fn uplifted_input(h_in: &[f32], uplift: Option<&[f32]>) -> Vec<f32> {
    match uplift {
        Some(u) => h_in.iter().zip(u).map(|(h, d)| h + d).collect(),
        None => h_in.to_vec(),
    }
}

/// The settings of the solve for the node settings `s` of variant `v`, on the prepare
/// region `p` of the world `world`.
fn stream_cfg(s: &Settings, v: Variant, world: &WorldInfo, p: Region) -> StreamCfg {
    let sim_res = (world.rect.size().x / p.px).round().max(1.0) as u32;
    StreamCfg {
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
    }
}

/// The bedrock of the solve for the bedrock mode (HR9): the Bedrock input, the automatic
/// bedrock of the heights `h`, or none. Warns when the mode and the input disagree.
fn bedrock_field(
    ctx: &mut PrepareCtx,
    mode: BedrockMode,
    h: &Field,
) -> Result<Option<Field>, NodeError> {
    let bed_in = ctx.field("bedrock").cloned();
    Ok(match mode {
        BedrockMode::None => {
            if bed_in.is_some() {
                ctx.warn(
                    "Bedrock: the Bedrock input is connected but the mode is None, so it is \
                     not used."
                        .into(),
                );
            }
            None
        }
        BedrockMode::Input => {
            if bed_in.is_none() {
                ctx.warn("Bedrock: the mode is Input but the Bedrock input is empty.".into());
            }
            bed_in
        }
        BedrockMode::Auto(a) => {
            let p = h.region;
            let hv = finite_copy(h);
            Some(field_of(
                FieldKind::Height,
                p,
                a.bedrock(&hv, p.w as usize, p.h as usize, p.px),
            )?)
        }
    })
}

/// Preserve volume: scale the deposits of `h_out` (above the input `h_in`) so that they hold
/// the volume of the wear. Returns how far the scale lifts the ground at most, in metres, or
/// `None` when there is wear but no deposit to scale.
fn preserve_volume(h_out: &mut [f32], h_in: &[f32]) -> Option<f32> {
    let wear: f64 = h_out
        .iter()
        .zip(h_in)
        .map(|(o, i)| (*i - *o).max(0.0) as f64)
        .sum();
    let dep: f64 = h_out
        .iter()
        .zip(h_in)
        .map(|(o, i)| (*o - *i).max(0.0) as f64)
        .sum();
    if dep > 0.0 {
        let k = wear / dep;
        let mut lift = 0.0_f32;
        for (o, i) in h_out.iter_mut().zip(h_in) {
            if *o > *i {
                let scaled = (*i as f64 + (*o - *i) as f64 * k) as f32;
                lift = lift.max(scaled - *o);
                *o = scaled;
            }
        }
        Some(lift)
    } else {
        (wear <= 0.0).then_some(0.0)
    }
}

/// A lift by Preserve volume above this part of the height range of the input gets a notice.
const LIFT_NOTICE: f32 = 0.1;

/// The notice when Preserve volume lifts the ground by `lift` metres, much more than erosion
/// does. On an island most of the material goes into the sea, so the little that stays on land
/// is scaled up and the peaks grow. The text names the sea only when the ground reaches it.
fn lift_notice(lift: f32, h_in: &[f32], sea_level: f32) -> Option<String> {
    let low = h_in.iter().copied().fold(f32::INFINITY, f32::min);
    let high = h_in.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if lift <= LIFT_NOTICE * (high - low) {
        return None;
    }
    let mut text = format!("Preserve volume lifts the ground by {lift:.0} m.");
    if low <= sea_level {
        text.push_str(" Much material goes into the sea.");
    }
    Some(text)
}

/// The prepare state from the solve `out`, the input `h_in` and the output `h_out` at S.
fn hydro_state(
    out: StreamOut,
    h_in: Vec<f32>,
    h_out: &[f32],
    kdt: f64,
    volume_delta: f64,
    variant: Variant,
) -> Result<GlobalState, NodeError> {
    let p = out.region;
    let delta: Vec<f32> = h_out.iter().zip(&h_in).map(|(o, i)| o - i).collect();
    // the change of the erosion alone: without the uplift (HL4)
    let eroded: Vec<f32> = match &out.uplift {
        Some(u) => delta.iter().zip(u).map(|(d, u)| d - u).collect(),
        None => delta.clone(),
    };
    let wear: Vec<f32> = eroded.iter().map(|d| (-d).max(0.0)).collect();
    let dep: Vec<f32> = eroded.iter().map(|d| d.max(0.0)).collect();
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
        uplift: match out.uplift {
            Some(u) => Some(Arc::new(field_of(FieldKind::Height, p, u)?)),
            None => None,
        },
        kdt,
        volume_delta,
        variant,
    }))
}

/// The floor `min(bedrock, height)` on `r` for heights `hv` on `r` (HR9), or `None` without a
/// bedrock. `bedrock` is the node's `bedrock` input. The automatic bedrock reads the slope of
/// `src` (heights on a region around `r` with at least a one-pixel ring, so every tile gets the
/// same bits).
fn floor_on(
    bedrock: Option<&Field>,
    mode: BedrockMode,
    src: &Field,
    hv: &[f32],
    r: Region,
) -> Result<Option<Vec<f32>>, NodeError> {
    let bed = match mode {
        BedrockMode::None => return Ok(None),
        BedrockMode::Input => match bedrock {
            Some(b) => bedrock_on(b, r),
            None => return Ok(None),
        },
        BedrockMode::Auto(a) => {
            let g = src.region;
            let b = a.bedrock(&finite_copy(src), g.w as usize, g.h as usize, g.px);
            if g == r {
                b
            } else {
                bedrock_on(&field_of(FieldKind::Height, g, b)?, r)
            }
        }
    };
    Ok(Some(floor_of(&bed, hv)))
}

/// Work region, heights and local change of the tile phase.
type LocalResult = (Region, Vec<f32>, Vec<f32>);

/// The inputs of the tile phase on the work region `w` (read from the context on the
/// evaluation thread).
struct WorkInputs<'a> {
    w: Region,
    height: &'a Field,
    hardness: Option<&'a Field>,
    area: Option<&'a Field>,
    bedrock: Option<&'a Field>,
}

/// One level of the local pyramid, made on the host before its Jacobi loops.
struct Level {
    wj: Region,
    /// `input + change` with the deposit detail (the level's start without the carry).
    base: Vec<f32>,
    /// The start heights: `base` plus the carried change of the coarser level, on the floor.
    h: Vec<f32>,
    floor: Option<Vec<f32>>,
    area: Vec<f32>,
    ln_a: Vec<f32>,
    sqrt_a: Vec<f32>,
    kdt: Vec<f32>,
    dirs: Vec<[f32; 2]>,
}

/// The window values of the input height, hardness, drainage area and bedrock (if any).
type WindowValues = (Vec<f32>, Vec<f32>, Vec<f32>, Option<Vec<f32>>);

/// The set-up of the level of factor `f` (host work): the state sampled on the level, the
/// start heights and the inputs of the incision. `prev` is the coarser level's region and local
/// change.
#[allow(clippy::too_many_arguments)]
fn level_setup(
    st: &HydroState,
    s: &Settings,
    v: Variant,
    inp: &WorkInputs,
    w_vals: &WindowValues,
    f: u32,
    prev: Option<&(Region, Vec<f32>)>,
    cancel: &Cancel,
) -> Result<Level, NodeError> {
    let w = inp.w;
    let (in_w, hard_w, area_w, bed_w) = w_vals;
    let (in_j, wj) = box_down(in_w, w, f)?;
    let (hard_j, _) = box_down(hard_w, w, f)?;
    let (area_j, _) = box_down(area_w, w, f)?;
    cancel.check()?;
    // the B-spline copies are the costly part: banded, with a cancel check per band
    let delta = onto_smooth(&st.delta, wj, cancel)?;
    let ins = onto_smooth(&st.in_s, wj, cancel)?;
    let ln_a = onto_smooth(&st.ln_area, wj, cancel)?;
    let dir_f = onto_smooth(&st.dir, wj, cancel)?;
    let up_f = match &st.uplift {
        Some(u) => Some(onto_smooth(u, wj, cancel)?),
        None => None,
    };
    cancel.check()?;
    let n = wj.pixel_count() as usize;
    let mut base = Vec::with_capacity(n);
    for (i, inj) in in_j.iter().enumerate() {
        let ch = channel(ln_a.data()[i], s.ln_ac);
        let d = delta.data()[i];
        let surface = ins.data()[i] + d;
        let up = up_f.as_ref().map(|u| u.data()[i]);
        let rough = detail_level(*inj, surface, d, up, v == Variant::Hydraulic);
        // channel beds keep no detail
        base.push(rough + ch * (surface - rough));
    }
    let mut h = base.clone();
    if let Some((pr, pl)) = prev {
        let up = up_linear(pl, *pr, wj)?;
        for (a, b) in h.iter_mut().zip(&up) {
            *a += *b;
        }
    }
    // the floor of this level (HR9): no step below `min(bedrock, input)`
    let floor: Option<Vec<f32>> = match s.bedrock {
        BedrockMode::None => None,
        BedrockMode::Input => match bed_w {
            Some(b) => Some(floor_of(&box_down(b, w, f)?.0, &in_j)),
            None => None,
        },
        BedrockMode::Auto(a) => Some(floor_of(
            &a.bedrock(&in_j, wj.w as usize, wj.h as usize, wj.px),
            &in_j,
        )),
    };
    if let Some(fl) = &floor {
        clamp_to_floor(&mut h, fl);
    }
    let sqrt_a: Vec<f32> = ln_a.data().iter().map(|l| fmath::exp(0.5 * l)).collect();
    let kdt: Vec<f32> = (0..n)
        .map(|i| {
            (st.kdt * s.incision as f64) as f32
                * (1.0 - HARDNESS_RESISTANCE as f32 * hard_j[i])
                * area_j[i]
        })
        .collect();
    let dirs: Vec<[f32; 2]> = (0..n)
        .map(|i| [dir_f.data()[2 * i], dir_f.data()[2 * i + 1]])
        .collect();
    Ok(Level {
        wj,
        base,
        h,
        floor,
        area: area_j,
        ln_a: ln_a.data().to_vec(),
        sqrt_a,
        kdt,
        dirs,
    })
}

/// The droplet detail of a full-resolution level (host work), on the level's heights `h`.
fn droplet_detail(
    s: &Settings,
    lv: &Level,
    h: &[f32],
    lf: f32,
    cancel: &Cancel,
) -> Result<Vec<f32>, NodeError> {
    let d = match s.droplet_flow {
        DropletFlow::Independent => droplets::run_with(
            lv.wj,
            h,
            None,
            &drop_cfg(s.droplets, s.seed),
            cancel,
            |_| cancel.check(),
        )?,
        DropletFlow::Rivers { rounds } => {
            let discharge: Vec<f32> = lv.ln_a.iter().map(|l| flow_mask(*l, lf)).collect();
            let seed = FlowSeed {
                discharge: &discharge,
                direction: &unit_dirs(&lv.dirs),
            };
            let cfg = river_drop_cfg(s.droplets, s.seed, rounds);
            droplets::run_rivers(lv.wj, h, &cfg, &river_cfg(), seed, cancel, |_| {
                cancel.check()
            })?
        }
    };
    Ok(d.h)
}

/// The heights of the tile phase on the input's padded region: `(work region, height, local
/// change)`; `None` when the fast path applies. The Jacobi loops (incision and relaxation) go
/// through `off`; all other work runs on the host.
fn local_passes(
    ctx: &EvalCtx,
    st: &HydroState,
    s: &Settings,
    v: Variant,
    hin: &Field,
    off: &mut dyn TileOffload,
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
    let inp = WorkInputs {
        w,
        height: hin,
        hardness: ctx.field("hardness"),
        area: ctx.field("area"),
        bedrock: ctx.field("bedrock"),
    };
    let cancel = Cancel::of(ctx);
    // the flow mask of the solve seeds the river maps of the droplets (HL23)
    let lf = ln_full(ctx.world().rect.size().x);
    let w_vals = on_host(off, || {
        Ok((
            finite_copy(inp.height),
            mask_on(inp.hardness, w, 0.0),
            mask_on(inp.area, w, 1.0),
            // the user's bedrock on the work region (HR9), box-averaged per level like the input
            match (s.bedrock, inp.bedrock) {
                (BedrockMode::Input, Some(b)) => Some(bedrock_on(b, w)),
                _ => None,
            },
        ))
    })?;
    let mut prev: Option<(Region, Vec<f32>)> = None;
    let mut last = None;
    for (li, &f) in levels.iter().enumerate() {
        ctx.cancelled()?;
        let (inp, w_vals, p, cancel) = (&inp, &w_vals, prev.as_ref(), &cancel);
        let lv = on_host(off, || level_setup(st, s, v, inp, w_vals, f, p, cancel))?;
        ctx.cancelled()?;
        let g = Grid::of(lv.wj);
        let mut h = lv.h.clone();
        if s.incision > 0.0 {
            let consts = incise_consts(g);
            let dirs = flat_dirs(&lv.dirs);
            let inputs: [&[f32]; 3] = [&lv.sqrt_a, &lv.kdt, &dirs];
            let job = jacobi_job(INCISE_LOOP, g, &consts, &inputs, INCISION_STEPS);
            run_jacobi(off, &job, &mut h, |cur| {
                incise(
                    g,
                    cur,
                    &lv.sqrt_a,
                    &lv.kdt,
                    &lv.dirs,
                    INCISION_STEPS,
                    |_| cancel.check(),
                )
            })?;
            if let Some(fl) = &lv.floor {
                clamp_to_floor(&mut h, fl);
            }
        }
        if f == 1 && v == Variant::Hydraulic && s.droplets > 0.0 {
            let (lv, cur) = (&lv, &h);
            h = on_host(off, || droplet_detail(s, lv, cur, lf, cancel))?;
            if let Some(fl) = &lv.floor {
                clamp_to_floor(&mut h, fl);
            }
        }
        let consts = relax_consts(g, s.talus, RELAX_RATE, lv.floor.is_some());
        let mut inputs: Vec<&[f32]> = vec![&lv.area];
        if let Some(fl) = &lv.floor {
            inputs.push(fl);
        }
        let job = jacobi_job(RELAX_LOOP, g, &consts, &inputs, THERMAL_STEPS);
        run_jacobi(off, &job, &mut h, |cur| {
            relax_with_floor(
                g,
                cur,
                s.talus,
                RELAX_RATE,
                Some(&lv.area),
                THERMAL_STEPS,
                lv.floor.as_deref(),
                None,
                |_| cancel.check(),
            )
        })?;
        let local: Vec<f32> = h.iter().zip(&lv.base).map(|(a, b)| a - b).collect();
        if li + 1 == levels.len() {
            last = Some((lv.wj, h, local));
        } else {
            prev = Some((lv.wj, local));
        }
    }
    Ok(last)
}

/// The job of loop `id` on grid `g`.
fn jacobi_job<'a>(
    id: &'static str,
    g: Grid,
    consts: &'a [f32],
    inputs: &'a [&'a [f32]],
    steps: u32,
) -> JacobiJob<'a> {
    JacobiJob {
        id,
        w: g.w,
        h: g.h,
        consts,
        inputs,
        steps,
    }
}

/// Flow directions as interleaved values (x, y per cell).
fn flat_dirs(dirs: &[[f32; 2]]) -> Vec<f32> {
    dirs.iter().flat_map(|d| [d[0], d[1]]).collect()
}

/// The flow directions `dirs` as unit vectors (zero where too short to have a direction).
fn unit_dirs(dirs: &[[f32; 2]]) -> Vec<[f32; 2]> {
    dirs.iter()
        .map(|&[x, y]| {
            let l = (x * x + y * y).sqrt();
            if l > MIN_DIR_LEN {
                [x / l, y / l]
            } else {
                [0.0; 2]
            }
        })
        .collect()
}

/// The fine detail of the input `inj` under the coarse `surface = coarse input + d`. A deposit
/// (`deposit_fill`, Hydraulic Erosion) fills the fine hollows first: up to a level that nears
/// the coarse surface as the deposit thickens; higher detail stays visible. With uplift `up`
/// (HL4) the detail rises with the land and only the change beyond the uplift is a deposit.
fn detail_level(inj: f32, surface: f32, d: f32, up: Option<f32>, deposit_fill: bool) -> f32 {
    let Some(up) = up else {
        return if deposit_fill && d > 0.0 {
            inj.max(surface - DAMP_DEPTH_M * DAMP_DEPTH_M / (d + 1e-3))
        } else {
            inj + d
        };
    };
    let deposit = d - up;
    if deposit_fill && deposit > 0.0 {
        (inj + up).max(surface - DAMP_DEPTH_M * DAMP_DEPTH_M / (deposit + 1e-3))
    } else {
        inj + d
    }
}

fn ctx_label(v: Variant) -> &'static str {
    match v {
        Variant::Hydraulic => HYDRO_SPEC.type_id,
        Variant::CutDeepen => CUT_SPEC.type_id,
    }
}

fn eval_impl(ctx: &mut EvalCtx, v: Variant) -> Result<(), NodeError> {
    eval_with(ctx, v, &mut CpuOnly)
}

/// The output fields of the tile phase (Cut Deepen leaves the Hydraulic Erosion only ones
/// out).
struct Outputs {
    height: Field,
    flow: Field,
    wear: Field,
    masks: MaskSet,
    hydraulic: Option<HydraulicOutputs>,
}

/// The outputs only Hydraulic Erosion has.
struct HydraulicOutputs {
    flow_dir: Field,
    deposit: Field,
    sediment: Field,
    soil_flow: Field,
}

/// The tile phase of variant `v`: the CPU `eval` with [`CpuOnly`], the node's GPU kernel with
/// its own offload (GP7, [`SimState::tile_phase`]). The incision and relaxation loops go
/// through `off`; every other step runs on the host, so the result differs from the CPU only
/// by the loops the offload runs.
pub fn eval_with(
    ctx: &mut EvalCtx,
    v: Variant,
    off: &mut dyn TileOffload,
) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = settings(ctx.p(), ctx.seed(), v, ctx.world().sea_level as f64)?;
    let st = ctx
        .global::<HydroState>()
        .ok_or_else(|| NodeError::Contract(format!("{}: no prepare state", ctx_label(v))))?
        .clone();
    let hin = input(ctx, "height")?;
    let lf = ln_full(ctx.world().rect.size().x);
    let local = local_passes(ctx, &st, &s, v, hin, off)?;
    let (bedrock, masks_in) = (ctx.field("bedrock"), ctx.masks("masks"));
    let out = on_host(off, || {
        outputs(&st, &s, v, hin, bedrock, masks_in, local, r, lf)
    })?;
    ctx.stat("volume_delta", st.volume_delta);
    ctx.cancelled()?;
    ctx.set("height", out.height);
    ctx.set("flow", out.flow);
    ctx.set("wear", out.wear);
    ctx.set("masks", out.masks);
    if let Some(o) = out.hydraulic {
        ctx.set("flow_dir", o.flow_dir);
        ctx.set("deposit", o.deposit);
        ctx.set("sediment", o.sediment);
        ctx.set("soil_flow", o.soil_flow);
    }
    Ok(())
}

/// The outputs on the request region `r` from the tile phase's `local` result (host work);
/// `None` is the fast path: `input + change` on the world lattice.
#[allow(clippy::too_many_arguments)]
fn outputs(
    st: &HydroState,
    s: &Settings,
    v: Variant,
    hin: &Field,
    bedrock: Option<&Field>,
    masks_in: Option<&MaskSet>,
    local: Option<LocalResult>,
    r: Region,
    lf: f32,
) -> Result<Outputs, NodeError> {
    let n = r.pixel_count() as usize;
    let (height, local) = match local {
        Some((w, h, local)) => (crop_vec(&h, w, r)?, crop_vec(&local, w, r)?),
        None => {
            let a = onto(hin, r);
            let d = onto(&st.delta, r);
            let mut h: Vec<f32> = a
                .data()
                .iter()
                .zip(d.data())
                .map(|(x, y)| if x.is_finite() { x + y } else { *y })
                .collect();
            if let Some(fl) = floor_on(bedrock, s.bedrock, hin, &finite_copy(&a), r)? {
                clamp_to_floor(&mut h, &fl);
            }
            (h, vec![0.0; n])
        }
    };
    // Linear, not the B-spline: the B-spline does not pass through the samples and flattened
    // the one-pixel channel peaks of ln(area), so the flow mask of a request finer than S
    // lost most of the streams.
    let ln_a = onto_linear(&st.ln_area, r);
    let flow: Vec<f32> = ln_a.data().iter().map(|l| flow_mask(*l, lf)).collect();
    let wear_s = onto_linear(&st.wear, r);
    let wear: Vec<f32> = (0..n)
        .map(|i| fmath::saturate((wear_s.data()[i].max(0.0) + (-local[i]).max(0.0)) / s.mask_depth))
        .collect();
    let flow_f = field_of(FieldKind::Mask, r, flow)?;
    let wear_f = field_of(FieldKind::Mask, r, wear)?;
    let height = field_of(FieldKind::Height, r, height)?;
    Ok(match v {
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
                if l > MIN_DIR_LEN {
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
                masks_in,
                r,
                vec![
                    ("wear", wear_f.clone()),
                    ("deposit", dep_f.clone()),
                    ("flow", flow_f.clone()),
                ],
            )?;
            Outputs {
                height,
                flow: flow_f,
                wear: wear_f,
                masks,
                hydraulic: Some(HydraulicOutputs {
                    flow_dir: dir,
                    deposit: dep_f,
                    sediment: field_of(FieldKind::Mask, r, sed)?,
                    soil_flow: field_of(FieldKind::Mask, r, soil)?,
                }),
            }
        }
        Variant::CutDeepen => {
            let masks = mask_set(
                masks_in,
                r,
                vec![("wear", wear_f.clone()), ("flow", flow_f.clone())],
            )?;
            Outputs {
                height,
                flow: flow_f,
                wear: wear_f,
                masks,
                hydraulic: None,
            }
        }
    })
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
    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        // unreadable params give the largest halo, so no request is ever too small
        let flow = droplet_flow(p).unwrap_or(DropletFlow::Rivers {
            rounds: MAX_RIVER_ROUNDS,
        });
        halo_px_with(Variant::Hydraulic, flow) as f64 * px
    }
    fn align_px(&self, _p: &Params) -> u32 {
        LEVELS[0]
    }
    fn conformance(&self) -> ConformanceCfg {
        conformance_cfg(&HYDRO_SPEC)
    }
    fn eval_only_params(&self) -> &'static [&'static str] {
        &["incision", "mask_depth"]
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
    fn eval_only_params(&self) -> &'static [&'static str] {
        &["incision", "mask_depth"]
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx, Variant::CutDeepen)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx, Variant::CutDeepen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On an island the material that stays on land is little, so Preserve volume makes peaks.
    #[test]
    fn a_large_lift_by_preserve_volume_gives_a_notice() {
        // 90 m of wear and 5 m of deposit: the deposit grows by 85 m
        let h_in = [100.0, 0.0, 50.0];
        let mut out = [10.0, 0.0, 55.0];
        let lift = preserve_volume(&mut out, &h_in);
        assert_eq!((out, lift), ([10.0, 0.0, 140.0], Some(85.0)));
        assert_eq!(
            lift_notice(85.0, &h_in, 0.0).as_deref(),
            Some("Preserve volume lifts the ground by 85 m. Much material goes into the sea.")
        );
        // no ground at the sea: the material leaves over the border
        assert_eq!(
            lift_notice(85.0, &h_in, -5.0).as_deref(),
            Some("Preserve volume lifts the ground by 85 m.")
        );
        // up to 10 % of the height range is no surprise
        assert_eq!(lift_notice(10.0, &h_in, 0.0), None);
        assert_eq!(lift_notice(0.0, &[5.0; 3], 0.0), None);
        // more deposit than wear lowers the ground
        let mut out = [90.0, 0.0, 90.0];
        assert_eq!(preserve_volume(&mut out, &h_in), Some(0.0));
        assert_eq!(out, [90.0, 0.0, 60.0]);
        assert_eq!(preserve_volume(&mut [90.0, 0.0, 50.0], &h_in), None);
    }

    /// The Creep slider shows and reaches the useful values (found in the app: the HR4 fixture's
    /// 0.003 showed as "0.00" on a 0..1 slider with step 0.01).
    #[test]
    fn creep_slider_covers_the_useful_values() {
        let spec = HYDRO_PARAMS
            .iter()
            .find(|p| p.id == "creep")
            .expect("creep parameter");
        let ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step,
            ..
        } = spec.kind
        else {
            panic!("creep is a float");
        };
        assert_eq!(
            (min, max, default),
            (0.0, 100.0, 0.0),
            "range and default unchanged"
        );
        assert_eq!(soft_min, 0.0);
        // the useful range 0.002 ... 0.01 is a fifth of the slider, at least 16 steps
        assert!((0.01..=0.05).contains(&soft_max), "{soft_max}");
        assert!((0.01 - 0.002) / step >= 16.0, "{step}");
        // 0.003 is a slider step, and the step needs at least 3 decimals to show it
        let n = 0.003 / step;
        assert!((n - n.round()).abs() < 1e-9, "{n}");
        assert!(step < 0.001);
    }
}
