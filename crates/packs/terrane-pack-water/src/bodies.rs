//! Water Bodies (`water.water_bodies`, plan 3.12): lakes, sea, dam reservoirs, streams and
//! forced lakes from shapes, as a static fill.
//!
//! - `prepare` at the simulation resolution S: the dam is added to the terrain; every closed
//!   curve of `lake_shapes` carves a forced lake at its level (the elevation of its knots, or
//!   the lowest terrain on its outline); the sea is the ground below sea level joined to the
//!   edge; a labelled priority-flood (Barnes et al. 2014, `ops::flow`) with the sea and the
//!   shapes as outlets gives the lake table (each lake at its spill level); lakes shallower or
//!   smaller than the limits are dropped. Receivers (Rho8) and drainage area (weighted by
//!   `rain`) give the stream polylines; the overflow of every lake held by the dam is traced
//!   downstream as a stream; MFD accumulation gives the `flow` map. Its exponent law is the
//!   parameter Flow spread (HR8): Adaptive (default) sets the exponent of each cell from its
//!   steepest downslope gradient (Qin, Zhu, Pei, Li, Zhou and Yang 2007, IJGIS 21(4)), so the
//!   flow keeps together on slopes and spreads on plains; Fixed uses exponent 1.1 everywhere
//!   (Freeman 1991; the result before HR8). Only the `flow` output depends on it.
//! - `eval` (tile phase): the constrained local flood of [`crate::flood`] decides, per fine
//!   pixel, which body it belongs to; forced lakes are pointwise; streams are drawn from their
//!   polylines with a width that grows with the drainage area; the shore distance is a banded
//!   signed distance to the standing water.
//!
//! **Flood** (HR10) chooses the standing water besides the sea and the lake shapes:
//!
//! - *Fill basins* (default): every hollow of the priority-flood fills to its spill level, as
//!   above.
//! - *From point*: only the hollow (priority-flood lake) under the flood point fills, to its
//!   spill level, whatever its size; a point on no hollow gives no lake and a warning.
//! - *Below level*: all ground below the flood level is water, pointwise; with *Only joined to
//!   the edge* only the ground joined to the map edge below the level (a body of the
//!   constrained local flood, like the sea).
//! - *Smooth over mask*: inside the flood mask the water surface is the Laplace surface through
//!   the ground heights on the mask border (solved at S by `ops::laplace`, a multigrid solve);
//!   water where that surface is above the ground. This smooths lakes over rough ground, for
//!   example a painted lake on a noisy plain.
//!
//! **Lava** (optional mask, rules in [`crate::lava`]): a hollow that is a lava crater holds no
//! water, no lake and no stream lies on lava, and running water ends at its edge. The hollows are
//! judged at S on the lakes of the priority-flood (Below level and Smooth over mask: on the pools
//! of their water). A second priority-flood with the lava as outlets then gives the routing, so
//! no water runs over the pass of a dry hollow. The tile phase keeps lava pixels dry. Without
//! lava every output has the same bits as before.
//!
//! **Salt water** is the sea and the salt lakes. With Rainfall and Temperature connected (a year
//! of Climate), a lake that loses more water to the air than flows into it is a salt lake
//! ([`crate::salt`]). Without them every lake is fresh. Drawn lakes and the lakes of Below level
//! and Smooth over mask are always fresh.
//!
//! Reduced (plan): static fill, no time-stepped flow.

use crate::common::{
    band_cover, chaikin, crop_vec, field_of, height_on, input, mask_on, mask_set, metres, number,
    on_region, par_pixels, sim_res_param,
};
use crate::flood::{self, Body, BodyKind, CANDS, Cands, Coarse, DILATE};
use crate::lava::{self, LAVA_INSIDE};
use crate::salt::{drainage_without_salt_lakes, salt_lakes};
use glam::DVec2;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use terrane_core::ctx::{EvalCtx, NO_SEA_NOTICE, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::distance::{halo_px as band_halo_px, signed_edt_banded};
use terrane_core::ops::flow::priority_flood::{Flooded, Grid, NONE, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{
    HashKey, MFD_EXPONENT, MfdExponent, Receivers, Router, mfd_with, route,
};
use terrane_core::ops::flow::stochastic::{Accumulation, StochasticKey};
use terrane_core::ops::flow::streams::{Streams, extract};
use terrane_core::ops::fmath;
use terrane_core::ops::laplace::{self, LaplaceCfg};
use terrane_core::ops::par;
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::ops::sdf::{Polyline, SegmentGrid};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::paths::{PathSet, draw_tolerance};
use terrane_core::region::{DRect, Region};
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Largest shore band in pixels (the halo pays for it).
pub const SHORE_MAX_PX: u32 = 63;
/// Most closed curves of `lake_shapes` that become lakes.
pub const MAX_SHAPES: usize = 64;
/// Horizontal run of a forced lake's shore per metre of depth.
pub const SHAPE_SHORE_RUN: f64 = 6.0;
/// Streams widen up to this factor of the drainage area threshold.
pub const STREAM_Q_MAX: f64 = 256.0;
/// Water types (standard output `water_type`).
pub const TYPE_RIVER: f32 = 1.0;
pub const TYPE_LAKE: f32 = 2.0;
pub const TYPE_SEA: f32 = 3.0;
pub const TYPE_SALT_LAKE: f32 = 4.0;
/// Default flood point: the centre of the default 16,384 m world.
pub const DEFAULT_FLOOD_POINT_M: [f64; 2] = [8192.0, 8192.0];
/// Largest error of the Laplace water surface (metres); finer than the f32 steps of heights of
/// a few thousand metres is not useful.
pub const SURFACE_TOLERANCE_M: f32 = 5e-3;
/// Most V-cycles of the Laplace water surface (the error shrinks by about 0.4 per cycle).
pub const SURFACE_MAX_CYCLES: u32 = 60;
/// A flood mask value at or above this is inside the mask.
pub const MASK_INSIDE: f32 = 0.5;

static SEA_MODES: &[(&str, &str)] = &[
    ("world", "World sea level"),
    ("custom", "Custom level"),
    ("none", "No sea"),
];

static FLOOD_OPTIONS: &[(&str, &str)] = &[
    ("fill", "Fill basins"),
    ("point", "From point"),
    ("level", "Below level"),
    ("mask", "Smooth over mask"),
];

const fn flood_is(id: &'static str) -> Cond {
    Cond::Is {
        param: "flood",
        value: CondValue::Enum(id),
    }
}

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "sea",
        "Sea",
        ParamKind::Enum {
            options: SEA_MODES,
            default: "world",
        },
    )
    .group("Sea")
    .help("Ground below this level and joined to the map edge is sea."),
    metres(
        "sea_level",
        "Sea level",
        (-20_000.0, 20_000.0),
        (-200.0, 1000.0),
        0.0,
    )
    .group("Sea")
    .visible_when(Cond::Is {
        param: "sea",
        value: CondValue::Enum("custom"),
    })
    .help("The sea level when Sea is set to Custom level."),
    ParamSpec::new(
        "flood",
        "Flood",
        ParamKind::Enum {
            options: FLOOD_OPTIONS,
            default: "fill",
        },
    )
    .group("Lakes")
    .help("Which ground holds standing water besides the sea and the lake shapes. Fill basins: every hollow fills up to its lowest pass. From point: only the hollow under the flood point fills, up to its pass. Below level: ground below the flood level is water. Smooth over mask: inside the flood mask the water surface is a smooth surface spanned by the ground on the mask's border."),
    ParamSpec::new(
        "flood_point",
        "Flood point",
        ParamKind::Vec2 {
            default: DEFAULT_FLOOD_POINT_M,
        },
    )
    .group("Lakes")
    .visible_when(flood_is("point"))
    .help("The point whose hollow fills, in world metres (x, y). A point on a slope or a pass fills nothing."),
    metres(
        "flood_level",
        "Flood level",
        (-20_000.0, 20_000.0),
        (-200.0, 1000.0),
        100.0,
    )
    .group("Lakes")
    .visible_when(flood_is("level"))
    .help("Ground below this height is water."),
    ParamSpec::new("flood_edge", "Only joined to the edge", ParamKind::Bool { default: false })
        .group("Lakes")
        .visible_when(flood_is("level"))
        .help("On: only low ground joined to the map edge below the flood level is water; enclosed hollows stay dry. Off: all ground below the level is water."),
    metres(
        "min_depth",
        "Smallest lake depth",
        (0.0, 1000.0),
        (0.0, 10.0),
        0.5,
    )
    .group("Lakes")
    .visible_when(flood_is("fill"))
    .help("Hollows shallower than this stay dry."),
    number(
        "min_area",
        "Smallest lake area",
        (0.0, 1000.0),
        (0.0, 1.0),
        0.02,
    )
    .group("Lakes")
    .visible_when(flood_is("fill"))
    .help("Hollows smaller than this many square kilometres stay dry."),
    metres(
        "shape_depth",
        "Shape lake depth",
        (0.1, 500.0),
        (1.0, 30.0),
        6.0,
    )
    .group("Lakes")
    .help("Depth of the lakes drawn with lake shapes."),
    number(
        "stream_area",
        "Stream start area",
        (0.001, 10_000.0),
        (0.2, 20.0),
        2.0,
    )
    .group("Streams")
    .help("Drainage area in square kilometres where a stream starts."),
    metres(
        "stream_width",
        "Stream width",
        (0.1, 500.0),
        (1.0, 30.0),
        6.0,
    )
    .group("Streams")
    .help("Width of a stream where it starts. Streams widen downstream."),
    metres("stream_depth", "Stream depth", (0.0, 50.0), (0.1, 3.0), 0.8)
        .group("Streams")
        .help("Water depth of a stream where it starts."),
    ParamSpec::new(
        "flow_spread",
        "Flow spread",
        ParamKind::Enum {
            options: FLOW_SPREADS,
            default: "adaptive",
        },
    )
    .group("Streams")
    .help("How water divides among the lower neighbours in the Flow map. Adaptive: the steeper the ground, the more the flow keeps to the steepest way down; on flat ground it spreads widely. Fixed: the same moderate spread everywhere (the result before this option existed)."),
    ParamSpec::new(
        "flow_accumulation",
        "Flow accumulation",
        ParamKind::Enum {
            options: FLOW_ACCUMULATIONS,
            default: "routed",
        },
    )
    .group("Streams")
    .help("How the Flow map adds up the water from upslope. Routed: every cell passes its water on exactly, split among its lower neighbours (smooth; the result before this option existed). Stochastic: water drops start all over the map and each runs down one random way, likelier down steeper ground; the map is their sum. On average it is the same as Routed, with a grainy, braided look that changes with the seed."),
    metres(
        "shore_band",
        "Shore band",
        (1.0, 10_000.0),
        (20.0, 1000.0),
        200.0,
    )
    .group("Shore")
    .help("Shore distance is measured up to this far from the water line."),
    sim_res_param(),
];

/// Options of `flow_spread` (HR8; names in docs/names.md).
static FLOW_SPREADS: &[(&str, &str)] = &[("adaptive", "Adaptive"), ("fixed", "Fixed")];

/// Options of `flow_accumulation` (HL6; names in docs/names.md).
static FLOW_ACCUMULATIONS: &[(&str, &str)] = &[("routed", "Routed"), ("stochastic", "Stochastic")];

pub static SPEC: NodeSpec = NodeSpec {
    // 2: HR8, adaptive MFD exponent of the `flow` output by default.
    // 3: salt lakes, the `salt_water` output and mask.
    impl_version: 3,
    help: "Fills hollows with lakes, low ground by the edge with sea, and draws streams where \
           water collects. Lakes end at their real shore and fill only up to their lowest \
           pass. A dam raises a lake, and its overflow runs on as a stream. Closed lake shapes \
           force a lake inside each shape. Flood picks other ways to place water: the hollow \
           under one point, all ground below a level, or a smooth surface over a painted mask. \
           Connect Lava to keep water off the lava: a hollow with lava at its deepest point or \
           on half of its area stays dry.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("dam", "Dam", PortKind::Height)
            .optional()
            .combine(Combine::Max),
        InputSpec::new("rain", "Rain", PortKind::Mask).optional(),
        InputSpec::new("lake_shapes", "Lake shapes", PortKind::Path).optional(),
        InputSpec::new("flood_mask", "Flood mask", PortKind::Mask).optional(),
        InputSpec::new("rainfall", "Rainfall", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new("snowfall", "Snowfall", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new("temperature", "Temperature", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new("lava", "Lava", PortKind::Mask).optional(),
        InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("water_surface", "Water surface", PortKind::Height),
        OutputSpec::new("water_depth", "Water depth", PortKind::Height),
        OutputSpec::new("water", "Water", PortKind::Mask),
        OutputSpec::new("lakes", "Lakes", PortKind::Mask),
        OutputSpec::new("sea", "Sea", PortKind::Mask),
        OutputSpec::new("streams", "Streams", PortKind::Mask),
        OutputSpec::new("fresh_water", "Fresh water", PortKind::Mask),
        OutputSpec::new("salt_water", "Salt water", PortKind::Mask),
        OutputSpec::new("water_type", "Water type", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("flow", "Flow", PortKind::Mask),
        OutputSpec::new("shore_distance", "Shore distance", PortKind::Scalar),
        OutputSpec::new("lake_id", "Lake id", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Global {
        base_res: 512,
        default_res: 1024,
        max_res: 8192,
    },
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 1300.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 16,
    },
    prepare_layers: 27,
    state_layers: 7,
    ..NodeSpec::new("water.water_bodies", "Water Bodies", "water")
};

/// The `flood` option: which ground holds standing water besides the sea and the shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flood {
    /// Every priority-flood hollow that passes the limits (the behaviour before HR10).
    FillBasins,
    /// Only the hollow under this world point (metres).
    FromPoint(DVec2),
    /// Ground below `level`; with `joined_to_edge` only where joined to the map edge.
    BelowLevel { level: f32, joined_to_edge: bool },
    /// The Laplace surface over the `flood_mask` input.
    SmoothOverMask,
}

impl Flood {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(match p.choice("flood")? {
            "point" => Flood::FromPoint(p.vec2("flood_point")?),
            "level" => Flood::BelowLevel {
                level: p.float32("flood_level")?,
                joined_to_edge: p.bool("flood_edge")?,
            },
            "mask" => Flood::SmoothOverMask,
            _ => Flood::FillBasins,
        })
    }
}

/// Settings read from the params.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub flood: Flood,
    /// `None` = no sea.
    pub sea_level: Option<f32>,
    pub min_depth: f32,
    pub min_area_m2: f64,
    pub shape_depth: f64,
    pub stream_area_m2: f64,
    pub stream_width: f64,
    pub stream_depth: f64,
    pub shore_band: f64,
    /// MFD exponent law of the `flow` output.
    pub flow_spread: MfdExponent,
    /// The `flow` output sums random walks (HL6) instead of the exact MFD accumulation.
    pub stochastic_flow: bool,
}

impl Settings {
    pub fn from_params(p: &Params, world_sea: f32) -> Result<Self, NodeError> {
        let sea_level = match p.choice("sea")? {
            "none" => None,
            "custom" => Some(p.float32("sea_level")?),
            _ => Some(world_sea),
        };
        Ok(Self {
            flood: Flood::from_params(p)?,
            sea_level,
            min_depth: p.float32("min_depth")?.max(0.0),
            min_area_m2: p.float("min_area")?.max(0.0) * 1e6,
            shape_depth: p.float("shape_depth")?.max(0.01),
            stream_area_m2: p.float("stream_area")?.max(1e-6) * 1e6,
            stream_width: p.float("stream_width")?.max(0.01),
            stream_depth: p.float("stream_depth")?.max(0.0),
            shore_band: p.float("shore_band")?.max(1e-3),
            flow_spread: match p.choice("flow_spread")? {
                "fixed" => MfdExponent::Fixed(MFD_EXPONENT),
                _ => MfdExponent::ADAPTIVE,
            },
            stochastic_flow: p.choice("flow_accumulation")? == "stochastic",
        })
    }

    /// Stream width for a drainage area of `q` thresholds.
    pub fn width_at(&self, q: f64) -> f64 {
        self.stream_width * q.clamp(1.0, STREAM_Q_MAX).sqrt()
    }

    /// Stream depth for a drainage area of `q` thresholds.
    pub fn depth_at(&self, q: f64) -> f64 {
        self.stream_depth * fmath::powf64(q.clamp(1.0, STREAM_Q_MAX), 0.25)
    }

    /// The shore band at pixel size `px` (at most [`SHORE_MAX_PX`] pixels).
    pub fn band_at(&self, px: f64) -> f64 {
        self.shore_band.min(SHORE_MAX_PX as f64 * px).max(px * 0.5)
    }
}

/// A forced lake from a closed curve.
pub struct ShapeLake {
    pub grid: SegmentGrid,
    pub level: f32,
}

/// The `prepare` result.
pub struct WaterState {
    pub coarse: Coarse,
    pub shapes: Vec<ShapeLake>,
    /// Which bodies of `coarse` are salt lakes.
    pub salt: Vec<bool>,
    /// Streams and dam overflows, attribute = drainage area in thresholds.
    pub streams: Option<SegmentGrid>,
    /// Flow map at S (0..1).
    pub flow: Arc<Field>,
    /// Statistics.
    pub lakes: usize,
    pub dam_lakes: usize,
    /// Overflow traces of dam lakes (world metres), for tests and statistics.
    pub overflows: Vec<Vec<DVec2>>,
    /// Smooth over mask: the Laplace water surface at S (the ground outside the mask).
    pub flood_surface: Option<Arc<Field>>,
    /// Below level and Smooth over mask with lava: the cells of S in or beside a pool that stays
    /// dry.
    pub dry_pools: Option<Arc<Vec<bool>>>,
    /// Hollows that hold no water because of their lava.
    pub lava_hollows: usize,
}

impl SimState for WaterState {
    fn bytes(&self) -> u64 {
        let n = self.coarse.label.len() as u64;
        n * (4 + 4 * flood::CANDS as u64 + 1 + 4)
            + self.flow.bytes()
            + self.flood_surface.as_ref().map_or(0, |f| f.bytes())
            + self.dry_pools.as_ref().map_or(0, |d| d.len() as u64)
    }
}

/// The shape that holds `p` and its carved bed under terrain `h`: `(index, bed)`.
pub fn shape_bed(shapes: &[ShapeLake], depth: f64, p: DVec2, h: f32) -> Option<(usize, f32)> {
    for (k, s) in shapes.iter().enumerate() {
        if s.grid.inside(p) {
            let d = s.grid.nearest(p).map_or(f64::INFINITY, |n| n.dist);
            let run = depth * SHAPE_SHORE_RUN;
            let t = fmath::smoothstep(0.0, run as f32, d.min(run) as f32) as f64;
            let bed = (h as f64).min(s.level as f64 - depth * t.max(0.02));
            return Some((k, bed as f32));
        }
    }
    None
}

/// The forced lakes of the closed curves of `set`. Their level is the mean knot elevation, or
/// the lowest terrain `h` (on `hr`) along the outline.
fn shape_lakes(set: Option<&PathSet>, h: &Field, depth: f64) -> Result<Vec<ShapeLake>, NodeError> {
    let Some(set) = set else {
        return Ok(Vec::new());
    };
    let tol = draw_tolerance(h.region.px);
    let mut out = Vec::new();
    for c in set.paths.iter().filter(|c| c.closed).take(MAX_SHAPES) {
        let mut pts = c.flatten(tol);
        if pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        if pts.len() < 3 || pts.iter().any(|q| !q.is_finite()) {
            continue;
        }
        let elev: Vec<f32> = c.knots.iter().filter_map(|k| k.elevation).collect();
        let level = if elev.is_empty() {
            let step = 0.5 * h.region.px;
            let mut m = f32::INFINITY;
            let n = pts.len();
            for i in 0..n {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                let k = ((a.distance(b) / step).ceil() as usize).max(1);
                for j in 0..k {
                    let q = a + (b - a) * (j as f64 / k as f64);
                    m = m.min(sample_bilinear(h, q, 0));
                }
            }
            m
        } else {
            elev.iter().sum::<f32>() / elev.len() as f32
        };
        if !level.is_finite() {
            continue;
        }
        let grid = SegmentGrid::new(
            &[Polyline::new(pts, true)],
            (depth * SHAPE_SHORE_RUN).max(1.0),
        )?;
        out.push(ShapeLake { grid, level });
    }
    Ok(out)
}

/// Sea cells: below `level` and 8-connected to the grid edge through such cells.
pub fn sea_cells(h: &[f32], grid: Grid, level: f32) -> Vec<bool> {
    let n = grid.len();
    let mut sea = vec![false; n];
    let mut q = std::collections::VecDeque::new();
    for i in 0..n as u32 {
        if grid.is_edge(i) && h[i as usize] < level {
            sea[i as usize] = true;
            q.push_back(i);
        }
    }
    while let Some(i) = q.pop_front() {
        for k in 0..8 {
            if let Some(j) = grid.neighbour(i, k)
                && !sea[j as usize]
                && h[j as usize] < level
            {
                sea[j as usize] = true;
                q.push_back(j);
            }
        }
    }
    sea
}

/// Cells per chunk of the parallel loops over the cells of S.
const CHUNK: usize = 4096;

/// Resolution (pixels across the world) of the lattice that keys the Rho8 routing numbers: the
/// same lattice as the base level of Hydraulic Erosion, so both find the same main drainage.
const ROUTING_BASE_RES: u32 = 512;

/// Dam height (m) at the outlet of a lake from which the lake counts as held by the dam.
const DAM_MIN_M: f32 = 0.01;

/// Chaikin rounds that smooth the stream and overflow polylines.
const STREAM_CHAIKIN_ROUNDS: u32 = 2;

/// Longest overflow trace of a dam lake, in grid perimeters (a guard against long walks).
const OVERFLOW_TRACE_PERIMETERS: usize = 4;

/// Smallest stream threshold in cells of drainage area.
const MIN_STREAM_CELLS: f64 = 2.0;

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let s = Settings::from_params(ctx.p(), ctx.world().sea_level)?;
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let pr = hf.region;
    let grid = Grid::of(&pr)?;
    let n = grid.len();
    let mut h = height_on(hf, pr);
    let dam = ctx.field("dam").map(|f| height_on(f, pr));
    if let Some(d) = &dam {
        for (a, b) in h.iter_mut().zip(d) {
            *a += b;
        }
    }
    let h_field = Field::from_vec(FieldKind::Height, pr, 1, &h)?;
    let mut shapes = shape_lakes(ctx.paths("lake_shapes"), &h_field, s.shape_depth)?;
    let lava = lava_cells(ctx, pr);
    if let Some(l) = &lava {
        shapes.retain(|shape| !mostly_lava(shape, l, pr, grid));
    }
    ctx.cancelled()?;
    // Forced lakes are carved and act as outlets, together with the sea.
    let mut outlet_mask =
        carve_shape_lakes(&mut h, &shapes, s.shape_depth, (pr, grid), lava.as_deref());
    let sea = match s.sea_level {
        Some(l) => sea_cells(&h, grid, l),
        None => vec![false; n],
    };
    for (o, s) in outlet_mask.iter_mut().zip(&sea) {
        *o |= *s;
    }
    let outlets = Outlets::edges_and_mask(&outlet_mask);
    let flood_surface = flood_surface(ctx, &s, &h, pr)?;
    let fl = priority_flood(&h, grid, &outlets)?;
    ctx.progress(0.3);
    ctx.cancelled()?;
    let world = ctx.world().rect;
    let dry = match &lava {
        Some(l) => lava::dry_pools(&h, l, (&fl.lake, fl.lakes.len()), &fl.filled, grid),
        None => vec![false; fl.lakes.len()],
    };
    let keep = kept_lakes(ctx, &fl, &s, (pr, world), &sea, &dry);
    let mut table = body_table(&fl, &keep, &h, &sea, grid, &s);
    if let Some(d) = &dam {
        for &(b, _, outlet) in &table.deepest {
            table.bodies[(b - 1) as usize].dam = outlet_on_dam(outlet, d, grid);
        }
    }
    let interior = interior_seeds(&table, grid);
    let cand = candidates(&table.label, grid);
    ctx.progress(0.5);
    ctx.cancelled()?;
    // Routing, drainage area and streams. With lava the water runs on its own filled surface,
    // where the lava is an outlet.
    let lava_fill = match &lava {
        Some(l) => {
            let sinks = lava::sinks(&h, l, &fl.lake, &keep, &dry);
            for (o, s) in outlet_mask.iter_mut().zip(sinks) {
                *o |= s;
            }
            Some(priority_flood(&h, grid, &Outlets::edges_and_mask(&outlet_mask))?.filled)
        }
        None => None,
    };
    let outlets = Outlets::edges_and_mask(&outlet_mask);
    let routing = lava_fill.as_deref().unwrap_or(&fl.filled);
    let dry_pools = match &lava {
        Some(l) => dry_pool_cells(&s, &h, l, flood_surface.as_deref(), grid),
        None => None,
    };
    ctx.cancelled()?;
    let mut rain = mask_on(ctx.field("rain"), pr, 1.0);
    if dry.contains(&true) {
        // no stream starts from the ground of a dry hollow
        let rain = rain.get_or_insert_with(|| vec![1.0; n]);
        for (r, &l) in rain.iter_mut().zip(&fl.lake) {
            if l != 0 && dry[(l - 1) as usize] {
                *r = 0.0;
            }
        }
    }
    let res = (ctx.world().rect.size().x / pr.px).round().max(1.0) as u32;
    let factor = (res / ROUTING_BASE_RES).max(1);
    let key = HashKey::for_region(ctx.seed(), &pr, factor);
    let (recv, _) = route(routing, grid, &outlets, &Router::Rho8(key))?;
    let stack = recv.stack()?;
    let salt = salt_bodies(ctx, &table, &recv, &stack, pr);
    let acc = if salt.contains(&true) {
        drainage_without_salt_lakes(&table.label, &salt, &recv.recv, &stack, rain.as_deref())
    } else {
        recv.accumulate(&stack, rain.as_deref())?
    };
    ctx.stat("salt_lakes", salt.iter().filter(|v| **v).count() as f64);
    let thr = (s.stream_area_m2 / (pr.px * pr.px)).max(MIN_STREAM_CELLS) as f32;
    let streams = extract(&recv, &acc, thr, &pr)?;
    ctx.cancelled()?;
    let mut lines = stream_lines(&streams, thr);
    let overflows = dam_overflows(&table, &recv, &acc, thr, pr);
    for pts in &overflows {
        lines.push(pts.line.clone());
    }
    let stream_grid = if lines.is_empty() {
        None
    } else {
        let reach = 0.5 * s.width_at(STREAM_Q_MAX) + pr.px;
        Some(SegmentGrid::new(&lines, reach)?)
    };
    let accumulation = if s.stochastic_flow {
        Accumulation::Stochastic(StochasticKey::for_region(ctx.seed(), &pr))
    } else {
        Accumulation::Routed
    };
    let cancel = ctx.cancel_handle();
    let flow = flow_map(
        routing,
        (&recv, &outlets),
        rain.as_deref(),
        thr,
        (&s, accumulation),
        pr,
        cancel.as_deref(),
    )?;
    let Table { bodies, label, .. } = table;
    let is_dry =
        bodies.is_empty() && shapes.is_empty() && lines.is_empty() && flood_surface.is_none();
    // low ground that no sea reaches is dry too, but the text would not be true for it
    let no_low_ground = |level: f32| !h.iter().any(|v| *v < level);
    if is_dry && s.sea_level.is_some_and(no_low_ground) {
        ctx.warn(NO_SEA_NOTICE.into());
    }
    let lakes = bodies.iter().filter(|b| b.kind == BodyKind::Lake).count();
    let dam_lakes = bodies.iter().filter(|b| b.dam).count();
    ctx.stat("lakes", lakes as f64);
    ctx.stat("dam_lakes", dam_lakes as f64);
    ctx.stat("shape_lakes", shapes.len() as f64);
    let lava_hollows = dry.iter().filter(|d| **d).count();
    if lava.is_some() {
        ctx.stat("lava_hollows", lava_hollows as f64);
    }
    ctx.stat(
        "sea_share",
        sea.iter().filter(|v| **v).count() as f64 / n as f64,
    );
    ctx.progress(1.0);
    Ok(GlobalState::new(WaterState {
        coarse: Coarse {
            region: pr,
            label: Arc::new(label),
            cand: Arc::new(cand),
            interior: Arc::new(interior),
            filled: Arc::new(fl.filled),
            bodies: Arc::new(bodies),
        },
        shapes,
        salt,
        streams: stream_grid,
        flow: Arc::new(Field::from_vec(FieldKind::Mask, pr, 1, &flow)?),
        lakes,
        dam_lakes,
        overflows: overflows.into_iter().map(|o| o.points).collect(),
        flood_surface,
        dry_pools,
        lava_hollows,
    }))
}

/// The lava cells of the `lava` input on `pr`; `None` without the input or without any lava.
fn lava_cells(ctx: &PrepareCtx, pr: Region) -> Option<Vec<bool>> {
    let mask = mask_on(ctx.field("lava"), pr, 0.0)?;
    let cells: Vec<bool> = mask.iter().map(|m| *m >= LAVA_INSIDE).collect();
    cells.contains(&true).then_some(cells)
}

/// True when at least half of the cells inside the lake shape are lava: it holds no lake.
fn mostly_lava(shape: &ShapeLake, lava: &[bool], pr: Region, grid: Grid) -> bool {
    let (mut cells, mut hot) = (0u64, 0u64);
    for (i, &l) in lava.iter().enumerate() {
        let (x, y) = grid.xy(i as u32);
        if shape.grid.inside(pr.pixel_center(x as i64, y as i64)) {
            cells += 1;
            hot += l as u64;
        }
    }
    hot > 0 && 2 * hot >= cells
}

/// Below level (not joined to the edge) and Smooth over mask place their water per pixel. The
/// cells of S whose nearest pool of that water stays dry because of its lava; `None` for the
/// other options and when no pool stays dry.
fn dry_pool_cells(
    s: &Settings,
    h: &[f32],
    lava: &[bool],
    surface: Option<&Field>,
    grid: Grid,
) -> Option<Arc<Vec<bool>>> {
    let level: Vec<f32> = match (s.flood, surface) {
        (
            Flood::BelowLevel {
                level,
                joined_to_edge: false,
            },
            _,
        ) => vec![level; h.len()],
        (Flood::SmoothOverMask, Some(z)) => z.data().to_vec(),
        _ => return None,
    };
    let (pool, n) = lava::pools(h, &level, grid);
    let dry = lava::dry_pools(h, lava, (&pool, n), &level, grid);
    if !dry.contains(&true) {
        return None;
    }
    let near = candidates(&pool, grid);
    let cells = near.iter().map(|c| c[0] != 0 && dry[(c[0] - 1) as usize]);
    Some(Arc::new(cells.collect()))
}

/// Which bodies of `table` are salt lakes ([`crate::salt`]): none without Rainfall and
/// Temperature.
fn salt_bodies(
    ctx: &PrepareCtx,
    table: &Table,
    recv: &Receivers,
    stack: &[u32],
    pr: Region,
) -> Vec<bool> {
    let read = |id: &str| ctx.field(id).map(|f| on_region(f, pr, false));
    let (Some(rain), Some(warmth)) = (read("rainfall"), read("temperature")) else {
        return vec![false; table.bodies.len()];
    };
    let snow = read("snowfall");
    let finite = |v: f32| if v.is_finite() { v as f64 } else { 0.0 };
    let is_lake: Vec<bool> = table
        .bodies
        .iter()
        .map(|b| b.kind == BodyKind::Lake)
        .collect();
    salt_lakes(&table.label, &is_lake, &recv.recv, stack, |i| {
        let snow = snow.as_ref().map_or(0.0, |s| finite(s[i]));
        (finite(rain[i]) + snow, finite(warmth[i]))
    })
}

/// Carve the forced lakes of `shapes` into `h` (on the region and grid `pr`, `grid`), but not
/// into `lava`. Returns the carved cells: they are outlets of the flood.
fn carve_shape_lakes(
    h: &mut [f32],
    shapes: &[ShapeLake],
    depth: f64,
    (pr, grid): (Region, Grid),
    lava: Option<&[bool]>,
) -> Vec<bool> {
    let n = grid.len();
    let mut carved_mask = vec![false; n];
    if shapes.is_empty() {
        return carved_mask;
    }
    let hr: &[f32] = h;
    let carved = par::map_chunks(n, CHUNK, |range| {
        range
            .map(|i| {
                if lava.is_some_and(|l| l[i]) {
                    return None;
                }
                let (x, y) = grid.xy(i as u32);
                let p = pr.pixel_center(x as i64, y as i64);
                shape_bed(shapes, depth, p, hr[i]).map(|(_, b)| b)
            })
            .collect::<Vec<_>>()
    });
    for (i, c) in carved.into_iter().flatten().enumerate() {
        if let Some(b) = c {
            h[i] = b;
            carved_mask[i] = true;
        }
    }
    carved_mask
}

/// The body table of the prepare phase.
struct Table {
    /// The sea (body 1 when there is one), the level body, then the kept lakes in flood order.
    bodies: Vec<Body>,
    /// Body id per cell (index + 1 into `bodies`), 0 for dry cells.
    label: Vec<u32>,
    /// `(body id, deepest cell, outlet cell)` of every kept lake.
    deepest: Vec<(u32, u32, u32)>,
}

/// The body table: the sea, the level body of Below level joined to the edge, and the lakes of
/// the flood `fl` that `keep` keeps, with their cell boxes.
fn body_table(
    fl: &Flooded,
    keep: &[bool],
    h: &[f32],
    sea: &[bool],
    grid: Grid,
    s: &Settings,
) -> Table {
    let n = grid.len();
    let mut bodies: Vec<Body> = Vec::new();
    let mut label = vec![0u32; n];
    if let Some(level) = s.sea_level
        && sea.iter().any(|v| *v)
    {
        let bbox = cell_box(grid, (0..n).filter(|i| sea[*i]));
        bodies.push(Body {
            kind: BodyKind::Sea,
            level,
            bbox,
            dam: false,
        });
        for i in 0..n {
            if sea[i] {
                label[i] = 1;
            }
        }
    }
    add_level_body(&mut bodies, &mut label, h, sea, grid, s.flood);
    let mut lake_body = vec![0u32; fl.lakes.len() + 1];
    let mut deepest = Vec::new();
    for lk in &fl.lakes {
        if !keep[(lk.id - 1) as usize] {
            continue;
        }
        bodies.push(Body {
            kind: BodyKind::Lake,
            level: lk.level,
            bbox: [0; 4],
            dam: false,
        });
        lake_body[lk.id as usize] = bodies.len() as u32;
        deepest.push((bodies.len() as u32, lk.deepest, lk.outlet));
    }
    // the box of a lake holds its cells and its outlet
    let mut boxes = vec![EMPTY_BOX; bodies.len()];
    for (i, lab) in label.iter_mut().enumerate() {
        let l = fl.lake[i];
        if l != 0 {
            let b = lake_body[l as usize];
            if b != 0 {
                *lab = b;
                grow_box(&mut boxes[(b - 1) as usize], grid.xy(i as u32));
            }
        }
    }
    for &(b, _, outlet) in &deepest {
        let bx = &mut boxes[(b - 1) as usize];
        grow_box(bx, grid.xy(outlet));
        bodies[(b - 1) as usize].bbox = *bx;
    }
    Table {
        bodies,
        label,
        deepest,
    }
}

/// True when the dam `dam` (m) is higher than [`DAM_MIN_M`] at the lake outlet or one of its
/// 8 neighbours.
fn outlet_on_dam(outlet: u32, dam: &[f32], grid: Grid) -> bool {
    (0..9).any(|k| {
        let (dx, dy) = (k % 3 - 1, k / 3 - 1);
        let (ox, oy) = grid.xy(outlet);
        let (nx, ny) = (ox as i64 + dx, oy as i64 + dy);
        nx >= 0
            && ny >= 0
            && nx < grid.w as i64
            && ny < grid.h as i64
            && dam[(ny as u32 * grid.w + nx as u32) as usize] > DAM_MIN_M
    })
}

/// Seeds of the flood: cells whose 8 neighbours carry the same label (outside the grid counts
/// as the same), and the deepest cell of every lake.
fn interior_seeds(table: &Table, grid: Grid) -> Vec<bool> {
    let label = &table.label;
    let mut interior: Vec<bool> = par::map_chunks(grid.len(), CHUNK, |range| {
        range
            .map(|i| {
                let l = label[i];
                l != 0
                    && (0..8).all(|k| {
                        grid.neighbour(i as u32, k)
                            .is_none_or(|j| label[j as usize] == l)
                    })
            })
            .collect::<Vec<bool>>()
    })
    .concat();
    for &(_, d, _) in &table.deepest {
        interior[d as usize] = true;
    }
    interior
}

/// Candidates of every cell: the nearest labelled cells within [`DILATE`] cells (Chebyshev),
/// nearest first, lowest id on ties; a cell's own label comes first.
fn candidates(label: &[u32], grid: Grid) -> Vec<Cands> {
    par::map_chunks(grid.len(), CHUNK, |range| {
        range
            .map(|i| {
                let (x, y) = grid.xy(i as u32);
                let mut found: Vec<(i64, u32)> = Vec::new();
                for dy in -DILATE..=DILATE {
                    for dx in -DILATE..=DILATE {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                            continue;
                        }
                        let l = label[(ny as u32 * grid.w + nx as u32) as usize];
                        if l != 0 {
                            let d = dx.abs().max(dy.abs());
                            match found.iter_mut().find(|e| e.1 == l) {
                                Some(e) => e.0 = e.0.min(d),
                                None => found.push((d, l)),
                            }
                        }
                    }
                }
                found.sort_unstable();
                let mut out = [0u32; CANDS];
                for (o, f) in out.iter_mut().zip(found) {
                    *o = f.1;
                }
                out
            })
            .collect::<Vec<Cands>>()
    })
    .concat()
}

/// The smoothed stream polylines, with the discharge in units of the threshold `thr` as their
/// attribute.
fn stream_lines(streams: &Streams, thr: f32) -> Vec<Polyline> {
    let mut lines = Vec::new();
    for l in &streams.lines {
        let q: Vec<f32> = l.discharge.iter().map(|d| d / thr).collect();
        let (pts, q) = chaikin(&l.points, &q, STREAM_CHAIKIN_ROUNDS);
        if pts.len() >= 2 {
            lines.push(Polyline::new(pts, false).with_attrs(q));
        }
    }
    lines
}

/// The overflow of a dam lake: its smoothed trace (world metres) and its stream polyline.
struct Overflow {
    points: Vec<DVec2>,
    line: Polyline,
}

/// The overflow of every lake held by the dam, traced down the receivers from its outlet
/// until it leaves the grid or reaches another body.
fn dam_overflows(
    table: &Table,
    recv: &Receivers,
    acc: &[f32],
    thr: f32,
    pr: Region,
) -> Vec<Overflow> {
    let grid = recv.grid;
    let mut overflows = Vec::new();
    for (bi, b) in table.bodies.iter().enumerate() {
        if !b.dam {
            continue;
        }
        let Some(&(_, _, outlet)) = table.deepest.iter().find(|d| d.0 == bi as u32 + 1) else {
            continue;
        };
        let mut cells = vec![outlet];
        let mut c = outlet;
        while cells.len() < OVERFLOW_TRACE_PERIMETERS * (grid.w + grid.h) as usize {
            let r = recv.recv[c as usize];
            if r == NONE {
                break;
            }
            cells.push(r);
            let l = table.label[r as usize];
            if l != 0 && l != bi as u32 + 1 {
                break;
            }
            c = r;
        }
        if cells.len() < 2 {
            continue;
        }
        let pts: Vec<DVec2> = cells
            .iter()
            .map(|&c| {
                let (x, y) = grid.xy(c);
                pr.pixel_center(x as i64, y as i64)
            })
            .collect();
        let qv = (acc[outlet as usize] / thr).max(1.0);
        let (pts, _) = chaikin(&pts, &[], STREAM_CHAIKIN_ROUNDS);
        let nq = pts.len();
        let line = Polyline::new(pts.clone(), false).with_attrs(vec![qv; nq]);
        overflows.push(Overflow { points: pts, line });
    }
    overflows
}

/// The `flow` map: MFD accumulation (exact or stochastic, HL6) on the filled surface, as
/// `ln(1 + A / thr)` normalised by its largest value. `cancel` stops the stochastic walks.
fn flow_map(
    filled: &[f32],
    (recv, outlets): (&Receivers, &Outlets),
    rain: Option<&[f32]>,
    thr: f32,
    (s, accumulation): (&Settings, Accumulation),
    pr: Region,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<f32>, NodeError> {
    let m = mfd_with(filled, recv, outlets, s.flow_spread, pr.px)?;
    let macc = accumulation.run(&m, rain, cancel)?;
    let top = macc.iter().fold(1.0f32, |a, b| a.max(*b));
    let norm = fmath::ln(1.0 + top / thr).max(1e-6);
    Ok(macc
        .iter()
        .map(|a| fmath::saturate(fmath::ln(1.0 + a / thr) / norm))
        .collect())
}

/// The empty cell box: every cell grows it.
const EMPTY_BOX: [i64; 4] = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];

/// Grow the cell box `b` (`[x0, y0, x1, y1]`, inclusive) to hold cell `(x, y)`.
fn grow_box(b: &mut [i64; 4], (x, y): (u32, u32)) {
    b[0] = b[0].min(x as i64);
    b[1] = b[1].min(y as i64);
    b[2] = b[2].max(x as i64);
    b[3] = b[3].max(y as i64);
}

/// Cell box `[x0, y0, x1, y1]` (inclusive) of `cells`.
fn cell_box(grid: Grid, cells: impl Iterator<Item = usize>) -> [i64; 4] {
    let mut b = EMPTY_BOX;
    for i in cells {
        grow_box(&mut b, grid.xy(i as u32));
    }
    b
}

/// Below level joined to the edge: one body of the cells below the level that are joined to
/// the map edge and are not sea (8-connected at S, like the sea). The other options add none.
fn add_level_body(
    bodies: &mut Vec<Body>,
    label: &mut [u32],
    h: &[f32],
    sea: &[bool],
    grid: Grid,
    flood: Flood,
) {
    let Flood::BelowLevel {
        level,
        joined_to_edge: true,
    } = flood
    else {
        return;
    };
    let joined = sea_cells(h, grid, level);
    let cells: Vec<usize> = (0..h.len()).filter(|&i| joined[i] && !sea[i]).collect();
    if cells.is_empty() {
        return;
    }
    bodies.push(Body {
        kind: BodyKind::Level,
        level,
        bbox: cell_box(grid, cells.iter().copied()),
        dam: false,
    });
    let id = bodies.len() as u32;
    for i in cells {
        label[i] = id;
    }
}

/// Which priority-flood lakes become water bodies, indexed by lake id - 1. The lakes of `dry`
/// (hollows with lava) never do.
fn kept_lakes(
    ctx: &mut PrepareCtx,
    fl: &Flooded,
    s: &Settings,
    (pr, world): (Region, DRect),
    sea: &[bool],
    dry: &[bool],
) -> Vec<bool> {
    let cell_m2 = pr.px * pr.px;
    match s.flood {
        Flood::FillBasins => fl
            .lakes
            .iter()
            .zip(dry)
            .map(|(lk, dry)| {
                !(*dry
                    || lk.max_depth() < s.min_depth
                    || (lk.cells as f64) * cell_m2 < s.min_area_m2)
            })
            .collect(),
        Flood::FromPoint(p) => {
            let mut keep = vec![false; fl.lakes.len()];
            let id = point_lake(fl, (pr, world), sea, p).and_then(|id| {
                if dry[(id - 1) as usize] {
                    Err("lies in a hollow with lava")
                } else {
                    Ok(id)
                }
            });
            match id {
                Ok(id) => keep[(id - 1) as usize] = true,
                Err(why) => ctx.warn(format!(
                    "Water Bodies: the flood point ({:.0} m, {:.0} m) {why}, so no lake fills. \
                     Move the point into a hollow.",
                    p.x, p.y
                )),
            }
            keep
        }
        Flood::BelowLevel { .. } | Flood::SmoothOverMask => vec![false; fl.lakes.len()],
    }
}

/// The priority-flood lake id under world point `p` (on the flood grid `pr` that covers the
/// world rectangle), or why there is none.
fn point_lake(
    fl: &Flooded,
    (pr, world): (Region, DRect),
    sea: &[bool],
    p: DVec2,
) -> Result<u32, &'static str> {
    if !p.is_finite() || !world.contains(p) || !pr.rect().contains(p) {
        return Err("is outside the world");
    }
    let [ix, iy] = pr.world_px();
    let x = ((p.x / pr.px).floor() as i64 - ix).clamp(0, pr.w as i64 - 1);
    let y = ((p.y / pr.px).floor() as i64 - iy).clamp(0, pr.h as i64 - 1);
    let i = (y * pr.w as i64 + x) as usize;
    if sea[i] {
        return Err("is in the sea");
    }
    match fl.lake[i] {
        0 => Err("lies on no hollow (the ground there drains away)"),
        id => Ok(id),
    }
}

/// The fixed values of the Laplace surface: the ground, except that a fixed cell next to the
/// mask takes the lowest ground of its 3 x 3 cells. A simulation cell is coarse: on a sloping
/// border the surface interpolated between the cell centres would stand up to a cell's slope
/// above the fine ground at the mask edge and end there in a wall of water. Lowered border
/// values put the shore where the surface meets the ground, inside the mask.
fn border_heights(h: &[f32], fixed: &[bool], grid: Grid) -> Vec<f32> {
    let lowest_around = |i: usize| -> Option<f32> {
        let mut next_to_mask = false;
        let mut lowest = h[i];
        for k in 0..8 {
            if let Some(j) = grid.neighbour(i as u32, k) {
                next_to_mask |= !fixed[j as usize];
                lowest = lowest.min(h[j as usize]);
            }
        }
        next_to_mask.then_some(lowest)
    };
    par::map_chunks(h.len(), 4096, |range| {
        range
            .map(|i| {
                if fixed[i] {
                    lowest_around(i).unwrap_or(h[i])
                } else {
                    h[i]
                }
            })
            .collect::<Vec<f32>>()
    })
    .concat()
}

/// Smooth over mask: the Laplace surface through the ground `h` on the border of the flood mask
/// (at S; see [`border_heights`]), or `None` with a warning when there is no usable mask.
fn flood_surface(
    ctx: &mut PrepareCtx,
    s: &Settings,
    h: &[f32],
    pr: Region,
) -> Result<Option<Arc<Field>>, NodeError> {
    if s.flood != Flood::SmoothOverMask {
        return Ok(None);
    }
    let Some(mask) = mask_on(ctx.field("flood_mask"), pr, 0.0) else {
        ctx.warn(
            "Water Bodies: Flood is Smooth over mask, but nothing is connected to Flood mask, \
             so no water is added. Connect a mask."
                .into(),
        );
        return Ok(None);
    };
    let fixed: Vec<bool> = mask.iter().map(|m| *m < MASK_INSIDE).collect();
    let why = if fixed.iter().all(|f| *f) {
        Some("is empty")
    } else if !fixed.iter().any(|f| *f) {
        Some("covers the whole map and has no border")
    } else {
        None
    };
    if let Some(why) = why {
        ctx.warn(format!(
            "Water Bodies: the flood mask {why}, so no water is added."
        ));
        return Ok(None);
    }
    let mut surface = border_heights(h, &fixed, Grid::of(&pr)?);
    let cfg = LaplaceCfg {
        tolerance: SURFACE_TOLERANCE_M,
        max_cycles: SURFACE_MAX_CYCLES,
    };
    let cancel = ctx.cancel_handle();
    let report = laplace::solve(pr.w, pr.h, &mut surface, &fixed, &cfg, cancel.as_deref())?;
    ctx.stat("flood_surface_cycles", report.cycles as f64);
    Ok(Some(Arc::new(Field::from_vec(
        FieldKind::Height,
        pr,
        1,
        &surface,
    )?)))
}

/// Halo in pixels of the tile phase: shore band, block and window of the flood.
pub fn halo_px() -> u32 {
    SHORE_MAX_PX + 1 + flood::halo_px()
}

/// The terrain (with the dam) and the forced-lake beds on `hr`: `(bed, shape index + 1)`. The
/// ground stays as it is where there is `lava`.
fn beds(
    ctx: &EvalCtx,
    st: &WaterState,
    s: &Settings,
    hr: Region,
    lava: Option<&[bool]>,
) -> Result<(Vec<f32>, Vec<u32>), NodeError> {
    let mut h = height_on(input(ctx, "height")?, hr);
    if let Some(d) = ctx.field("dam") {
        for (a, b) in h.iter_mut().zip(height_on(d, hr)) {
            *a += b;
        }
    }
    let mut shape = vec![0u32; h.len()];
    if !st.shapes.is_empty() {
        let w = hr.w as usize;
        let res = par::map_chunks(h.len(), 4096, |range| {
            range
                .map(|i| {
                    if lava.is_some_and(|l| l[i]) {
                        return None;
                    }
                    let p = hr.pixel_center((i % w) as i64, (i / w) as i64);
                    shape_bed(&st.shapes, s.shape_depth, p, h[i])
                })
                .collect::<Vec<_>>()
        });
        for (i, v) in res.into_iter().flatten().enumerate() {
            if let Some((k, b)) = v {
                h[i] = b;
                shape[i] = k as u32 + 1;
            }
        }
    }
    Ok((h, shape))
}

/// Per-pixel result of the tile phase.
#[derive(Clone, Copy, Default)]
struct Px {
    surface: f32,
    depth: f32,
    lake: f32,
    sea: f32,
    salt: f32,
    stream: f32,
    kind: f32,
    id: f32,
}

/// The outputs that a refine level below the request leaves at 0, with their field kinds.
const PREVIEW_ZERO_OUTPUTS: &[(&str, FieldKind)] = &[
    ("water_depth", FieldKind::Height),
    ("water", FieldKind::Mask),
    ("lakes", FieldKind::Mask),
    ("sea", FieldKind::Mask),
    ("streams", FieldKind::Mask),
    ("fresh_water", FieldKind::Mask),
    ("salt_water", FieldKind::Mask),
    ("flow", FieldKind::Mask),
    ("water_type", FieldKind::Scalar),
    ("shore_distance", FieldKind::Scalar),
    ("lake_id", FieldKind::Scalar),
];

/// The outputs of a refine level below the request: the height `h` (on the output region) as
/// the height and the water surface, every other output 0.
fn set_preview_outputs(ctx: &mut EvalCtx, h: Vec<f32>) -> Result<(), NodeError> {
    let r = ctx.region();
    let z = vec![0.0f32; r.pixel_count() as usize];
    ctx.set("height", field_of(FieldKind::Height, r, h.clone())?);
    ctx.set("water_surface", field_of(FieldKind::Height, r, h)?);
    for &(id, kind) in PREVIEW_ZERO_OUTPUTS {
        ctx.set(id, field_of(kind, r, z.clone())?);
    }
    let masks = mask_set(ctx.masks("masks"), r, Vec::new())?;
    ctx.set("masks", masks);
    Ok(())
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = Settings::from_params(ctx.p(), ctx.world().sea_level)?;
    let st = ctx
        .global::<WaterState>()
        .ok_or_else(|| NodeError::Contract("water.water_bodies: no prepare state".into()))?;
    let hr = input(ctx, "height")?.region;
    let lava: Option<Vec<bool>> =
        mask_on(ctx.field("lava"), hr, 0.0).map(|m| m.iter().map(|v| *v >= LAVA_INSIDE).collect());
    if !ctx.level().is_final {
        // A refine level below the request: only the height is read later (cheap).
        let (h, _) = beds(ctx, st, &s, hr, lava.as_deref())?;
        return set_preview_outputs(ctx, crop_vec(&h, hr, r)?);
    }
    let band = s.band_at(r.px);
    let bp = band_halo_px(band, r.px) + 1;
    let area = r.expand_px(bp);
    let (bed, shape) = beds(ctx, st, &s, hr, lava.as_deref())?;
    ctx.cancelled()?;
    let cancel = ctx.cancel_handle();
    let mut fw = flood::fine_water(&st.coarse, &bed, hr, area, cancel.as_deref())?;
    ctx.cancelled()?;
    let lava_a = match &lava {
        Some(l) => Some(crop_vec(l, hr, area)?),
        None => None,
    };
    let is_lava = |i: usize| lava_a.as_ref().is_some_and(|l| l[i]);
    let bed_a = crop_vec(&bed, hr, area)?;
    let shape_a = crop_vec(&shape, hr, area)?;
    let bodies = &st.coarse.bodies;
    let n_bodies = bodies.len() as u32;
    // Lava dries every body but the sea, which covers the lava below its level.
    if lava_a.is_some() {
        for (i, b) in fw.body.iter_mut().enumerate() {
            if *b != 0 && is_lava(i) && bodies[(*b - 1) as usize].kind != BodyKind::Sea {
                *b = 0;
            }
        }
    }
    let aw = area.w as usize;
    let px = r.px;
    let [ox, oy] = area.offset_of(&r).map_or([0, 0], |o| o);
    let (ox, oy) = (ox as usize, oy as usize);
    let flood_a = flood_levels(ctx, st, &s, area, &bed_a)?;
    let flood_at = |i: usize| {
        let z = flood_a.as_ref().map(|f| f[i]);
        z.filter(|z| !z.is_nan() && !is_lava(i))
    };
    let flood_id = (n_bodies + 1 + st.shapes.len() as u32) as f32;
    // Standing water on the area (for the shore distance) and per pixel values on `r`.
    let standing: Vec<f32> = (0..bed_a.len())
        .map(|i| {
            if shape_a[i] != 0 || fw.body[i] != 0 || flood_at(i).is_some() {
                1.0
            } else {
                0.0
            }
        })
        .collect();
    let v = par_pixels(r, cancel.as_deref(), "water.water_bodies", |x, y| {
        let ai = (y + oy) * aw + x + ox;
        let b = bed_a[ai];
        let mut v = Px {
            surface: b,
            ..Px::default()
        };
        if shape_a[ai] != 0 {
            let k = (shape_a[ai] - 1) as usize;
            let level = st.shapes[k].level;
            v.surface = level.max(b);
            v.depth = (level - b).max(0.0);
            v.lake = 1.0;
            v.kind = TYPE_LAKE;
            v.id = (n_bodies + 1 + k as u32) as f32;
        } else if fw.body[ai] != 0 {
            let l = fw.body[ai];
            let level = fw.levels[(l - 1) as usize];
            v.surface = level.max(b);
            v.depth = (level - b).max(0.0);
            if bodies[(l - 1) as usize].kind == BodyKind::Sea {
                v.sea = 1.0;
                v.salt = 1.0;
                v.kind = TYPE_SEA;
            } else {
                let salt = st.salt[(l - 1) as usize];
                v.lake = 1.0;
                v.salt = if salt { 1.0 } else { 0.0 };
                v.kind = if salt { TYPE_SALT_LAKE } else { TYPE_LAKE };
                v.id = l as f32;
            }
        } else if let Some(z) = flood_at(ai) {
            v.surface = z;
            v.depth = z - b;
            v.lake = 1.0;
            v.kind = TYPE_LAKE;
            v.id = flood_id;
        } else if let Some(g) = st.streams.as_ref().filter(|_| !is_lava(ai)) {
            let p = r.pixel_center(x as i64, y as i64);
            if let Some(nr) = g.nearest(p) {
                let q = nr.attr as f64;
                let half = 0.5 * s.width_at(q);
                let c = band_cover(nr.dist, half, px);
                if c > 0.0 {
                    v.stream = c;
                    v.depth = (s.depth_at(q) as f32) * c;
                    v.surface = b + v.depth;
                    if c >= 0.5 {
                        v.kind = TYPE_RIVER;
                    }
                }
            }
        }
        v
    })?;
    ctx.cancelled()?;
    let col = |f: &dyn Fn(&Px) -> f32| -> Vec<f32> { v.iter().map(f).collect() };
    let standing_f = field_of(FieldKind::Mask, area, standing)?;
    let shore = signed_edt_banded(&standing_f, r, 0.5, band)?;
    let water = Arc::new(field_of(
        FieldKind::Mask,
        r,
        col(&|q| q.lake.max(q.sea).max(q.stream)),
    )?);
    let depth = Arc::new(field_of(FieldKind::Height, r, col(&|q| q.depth))?);
    let fresh = Arc::new(field_of(
        FieldKind::Mask,
        r,
        col(&|q| (q.lake - q.salt).max(q.stream)),
    )?);
    let salt = Arc::new(field_of(FieldKind::Mask, r, col(&|q| q.salt))?);
    let sea = Arc::new(field_of(FieldKind::Mask, r, col(&|q| q.sea))?);
    let mut flow = on_region(&st.flow, r, false);
    if lava_a.is_some() {
        for (i, f) in flow.iter_mut().enumerate() {
            let ai = (i / r.w as usize + oy) * aw + i % r.w as usize + ox;
            if is_lava(ai) && v[i].sea == 0.0 {
                *f = 0.0;
            }
        }
    }
    let flow = Arc::new(field_of(FieldKind::Mask, r, flow)?);
    let masks = mask_set(
        ctx.masks("masks"),
        r,
        vec![
            ("water", water.clone()),
            ("water_depth", depth.clone()),
            ("fresh_water", fresh.clone()),
            ("salt_water", salt.clone()),
            ("sea", sea.clone()),
            ("flow", flow.clone()),
        ],
    )?;
    ctx.set(
        "height",
        field_of(FieldKind::Height, r, crop_vec(&bed, hr, r)?)?,
    );
    ctx.set(
        "water_surface",
        field_of(FieldKind::Height, r, col(&|q| q.surface))?,
    );
    ctx.set("water_depth", depth);
    ctx.set("water", water);
    ctx.set("lakes", field_of(FieldKind::Mask, r, col(&|q| q.lake))?);
    ctx.set("sea", sea);
    ctx.set("streams", field_of(FieldKind::Mask, r, col(&|q| q.stream))?);
    ctx.set("fresh_water", fresh);
    ctx.set("salt_water", salt);
    ctx.set(
        "water_type",
        field_of(FieldKind::Scalar, r, col(&|q| q.kind))?,
    );
    ctx.set("flow", flow);
    ctx.set("shore_distance", shore.with_unit(Unit::Metres));
    ctx.set("lake_id", field_of(FieldKind::Scalar, r, col(&|q| q.id))?);
    ctx.set("masks", masks);
    Ok(())
}

/// The water surface of the flood options that place water per pixel (Below level not joined
/// to the edge, Smooth over mask) on `area`, NaN where there is none; `None` for the others.
fn flood_levels(
    ctx: &EvalCtx,
    st: &WaterState,
    s: &Settings,
    area: Region,
    bed: &[f32],
) -> Result<Option<Vec<f32>>, NodeError> {
    let w = area.w as usize;
    let per_pixel = |f: &(dyn Fn(usize) -> f32 + Sync)| -> Vec<f32> {
        par::map_chunks(bed.len(), 4096, |range| range.map(f).collect::<Vec<f32>>()).concat()
    };
    let dry = |i: usize| {
        st.dry_pools.as_ref().is_some_and(|d| {
            let c = st.coarse.region;
            let p = area.pixel_center((i % w) as i64, (i / w) as i64);
            let [ox, oy] = c.world_px();
            let x = ((p.x / c.px).floor() as i64 - ox).clamp(0, c.w as i64 - 1);
            let y = ((p.y / c.px).floor() as i64 - oy).clamp(0, c.h as i64 - 1);
            d[(y * c.w as i64 + x) as usize]
        })
    };
    match s.flood {
        Flood::BelowLevel {
            level,
            joined_to_edge: false,
        } => Ok(Some(per_pixel(&|i| {
            if bed[i] < level && !dry(i) {
                level
            } else {
                f32::NAN
            }
        }))),
        Flood::SmoothOverMask => {
            let (Some(surface), Some(mask)) = (
                st.flood_surface.as_deref(),
                mask_on(ctx.field("flood_mask"), area, 0.0),
            ) else {
                return Ok(None);
            };
            Ok(Some(per_pixel(&|i| {
                if mask[i] < MASK_INSIDE || dry(i) {
                    return f32::NAN;
                }
                let p = area.pixel_center((i % w) as i64, (i / w) as i64);
                let z = sample_bilinear(surface, p, 0);
                if z > bed[i] { z } else { f32::NAN }
            })))
        }
        Flood::FillBasins | Flood::FromPoint(_) | Flood::BelowLevel { .. } => Ok(None),
    }
}

/// Water Bodies.
pub struct WaterBodies;

impl Node for WaterBodies {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        // Masks too: on the region of Height, the nodes before this one run only one time
        match input {
            "height" | "masks" | "dam" | "flood_mask" | "lava" => halo_px() as f64 * px,
            _ => 0.0,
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
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    #[test]
    fn flow_spread_is_read() {
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        let s = Settings::from_params(&p, 0.0).unwrap();
        assert_eq!(s.flow_spread, MfdExponent::ADAPTIVE);
        let raw = Params::new().with("flow_spread", ParamValue::Enum("fixed".into()));
        let p = Params::normalize(PARAMS, &raw).unwrap();
        let s = Settings::from_params(&p, 0.0).unwrap();
        assert_eq!(s.flow_spread, MfdExponent::Fixed(MFD_EXPONENT));
        assert_eq!(SPEC.impl_version, 3);
    }

    /// Lava Flow finds the lakes with the start values of this node.
    #[test]
    fn lava_flow_knows_the_lake_limits() {
        use terrane_core::ops::flow::lava_pools::{LAKE_MIN_AREA_KM2, LAKE_MIN_DEPTH_M};
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        let s = Settings::from_params(&p, 0.0).unwrap();
        assert_eq!(s.min_depth, LAKE_MIN_DEPTH_M);
        assert_eq!(s.min_area_m2, LAKE_MIN_AREA_KM2 * 1e6);
    }

    /// HL6: Routed by default (the old Flow map bit for bit); Stochastic is read, and its Flow
    /// map grows downslope like the routed one on a tilted cone.
    #[test]
    fn flow_accumulation_is_read_and_stochastic_flow_grows_downslope() {
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        let s = Settings::from_params(&p, 0.0).unwrap();
        assert!(!s.stochastic_flow);
        let raw = Params::new().with("flow_accumulation", ParamValue::Enum("stochastic".into()));
        let p = Params::normalize(PARAMS, &raw).unwrap();
        let s = Settings::from_params(&p, 0.0).unwrap();
        assert!(s.stochastic_flow);
        let n = 96u32;
        let pr = Region::on_grid(1.0, 0, 0, n, n);
        let grid = Grid::new(n, n).unwrap();
        let h: Vec<f32> = (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as f32 - 48.0, (i / n) as f32 - 48.0);
                100.0 - fmath::hypot(x, y) + 0.01 * x
            })
            .collect();
        let fl = priority_flood(&h, grid, &Outlets::EDGES).unwrap();
        let (recv, _) = route(&fl.filled, grid, &Outlets::EDGES, &Router::D8).unwrap();
        let map = |acc: Accumulation| {
            flow_map(
                &fl.filled,
                (&recv, &Outlets::EDGES),
                None,
                50.0,
                (&s, acc),
                pr,
                None,
            )
            .unwrap()
        };
        let routed = map(Accumulation::Routed);
        let stoch = map(Accumulation::Stochastic(StochasticKey::for_region(3, &pr)));
        assert_ne!(routed, stoch);
        // The map is normalised by its largest value, which single walks make noisy on a small
        // diverging cone, so compare the shape: low near the apex, high at the foot (the means
        // of the raw accumulations are tested in terrane-core tests/flow_stochastic.rs).
        assert!(stoch.iter().all(|v| (0.0..=1.0).contains(v)));
        let ring = |v: &[f32], r0: f32, r1: f32| {
            let cells: Vec<f32> = (0..n * n)
                .filter(|&i| {
                    let r = fmath::hypot((i % n) as f32 - 48.0, (i / n) as f32 - 48.0);
                    (r0..r1).contains(&r)
                })
                .map(|i| v[i as usize])
                .collect();
            cells.iter().sum::<f32>() / cells.len() as f32
        };
        for v in [&routed, &stoch] {
            assert!(ring(v, 4.0, 10.0) < ring(v, 36.0, 46.0));
        }
    }

    /// The preview table names every output except the two heights and the mask set, once.
    #[test]
    fn preview_zero_outputs_cover_the_other_outputs() {
        let mut want: Vec<&str> = SPEC
            .outputs
            .iter()
            .map(|o| o.id)
            .filter(|id| !["height", "water_surface", "masks"].contains(id))
            .collect();
        let mut got: Vec<&str> = PREVIEW_ZERO_OUTPUTS.iter().map(|o| o.0).collect();
        want.sort_unstable();
        got.sort_unstable();
        assert_eq!(got, want);
    }
}
