//! River Channel (`water.river_channel`, plan 3.12): a meandering river cut into the terrain.
//!
//! - `prepare` (vector work at the simulation resolution S): one centreline per open curve of
//!   the `guide` input, or without a guide the main valley of the terrain (the stem with the
//!   largest drainage area, traced upstream from its outlet). Each line is oriented downhill,
//!   migrated by [`crate::meander`] (meanders, neck cutoffs kept as oxbows). The levels come
//!   from the **valley axis** (the smoothed start line): the terrain (or the `reference` input)
//!   sampled along the axis, smoothed, made monotone downstream and blended towards a concave
//!   graded profile. **The floodplain level is stored per axis vertex; the water level is the
//!   floodplain level minus the bank height**, so loops that lie side by side share one flat
//!   floodplain. The floodplain half-width per axis vertex covers the farthest loop.
//! - `eval` (tile phase): for each pixel the nearest centreline point (distance, side, arc
//!   position) gives a parabolic bed shifted towards the outer bank of the bend, banks rising
//!   to the stored floodplain level, a flat floodplain and a blend back to the terrain over the
//!   valley width. Oxbows get a shallower bed and a lower water level. Nothing is read from
//!   neighbouring pixels, so the halo is 0 and tiles equal the whole result bit for bit.
//!
//! Reduced (plan): one channel per guide curve, no braiding.

use crate::common::{
    arc_lengths, chaikin, field_of, flag, height_on, input, int, length, lerp_at, mask_on,
    mask_set, metres, number, par_pixels, sim_res_param,
};
use crate::meander::{self, MeanderCfg, resample, sinuosity};
use glam::DVec2;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::flow::priority_flood::{Grid, NONE, Outlets, priority_flood};
use terrane_core::ops::flow::routing::d8;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::{hash, to_unit};
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::ops::sdf::{Polyline, SegmentGrid};
use terrane_core::params::{ParamKind, ParamSpec, Params, StartValue};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet, draw_tolerance};
use terrane_core::region::{DRect, Region};
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Most guide curves that become channels.
pub const MAX_CHANNELS: usize = 16;
/// Water depth that gives a full `water` mask, metres.
pub const WATER_MASK_DEPTH: f32 = 0.5;
/// Depth of an oxbow as a share of the channel depth.
pub const OXBOW_DEPTH: f64 = 0.6;
/// Bank width in channel widths (the slope from the water line up to the floodplain).
pub const BANK_WIDTHS: f64 = 0.5;
/// Largest shift of the deepest point towards the outer bank, as a share of the half-width.
pub const MAX_SHIFT: f64 = 0.6;
/// A main stem ends upstream where its drainage area falls below this share of the outlet's.
pub const STEM_HEAD_SHARE: f32 = 0.02;
/// Salt of the per-channel meander seed.
const SALT_CHANNEL: u32 = 0x7213_0000;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Channel")
        .help("Changes the small bends the meanders grow from."),
    metres("width", "Width", (1.0, 2000.0), (10.0, 200.0), 40.0)
        .group("Channel")
        .help("Width of the river at the water line.")
        .mutation(0.2),
    metres("depth", "Depth", (0.1, 100.0), (1.0, 12.0), 4.0)
        .group("Channel")
        .help("Depth of the river in the middle of the bed.")
        .mutation(0.2),
    number("asymmetry", "Outer bank shift", (0.0, 1.0), (0.0, 1.0), 0.6)
        .group("Channel")
        .help("How far the deepest part moves to the outer side of a bend."),
    int("meander_steps", "Meander steps", 0, 3000, 1000)
        .group("Meanders")
        .help("Steps of bend growth. More steps give bigger loops and more cutoffs.")
        .start(StartValue::Int(400))
        .mutation(0.3),
    number("migration", "Migration rate", (0.0, 0.3), (0.02, 0.15), 0.1)
        .group("Meanders")
        .help("How far a bend moves in one step."),
    metres(
        "belt",
        "Belt width",
        (0.0, 100_000.0),
        (200.0, 4000.0),
        2000.0,
    )
    .group("Meanders")
    .help("The river stays inside a band of this width around its start line. 0 has no limit.")
    .start(StartValue::Float(500.0)),
    number("wander", "Initial wander", (0.0, 4.0), (0.0, 2.0), 0.5)
        .group("Meanders")
        .help("Size of the first small bends, in river widths."),
    flag("cutoffs", "Cutoffs", true)
        .group("Meanders")
        .help("Loops that touch are cut off and left as oxbow lakes."),
    metres("bank_height", "Bank height", (0.0, 50.0), (0.5, 6.0), 2.0)
        .group("Valley")
        .help("Height of the floodplain above the water."),
    metres(
        "floodplain",
        "Floodplain width",
        (0.0, 20_000.0),
        (0.0, 1500.0),
        300.0,
    )
    .group("Valley")
    .help("Width of the flat ground on each side of the river."),
    metres(
        "valley",
        "Valley blend",
        (1.0, 20_000.0),
        (50.0, 2000.0),
        500.0,
    )
    .group("Valley")
    .help("Distance over which the floodplain blends back into the terrain."),
    number("grade", "Graded profile", (0.0, 1.0), (0.0, 1.0), 0.5)
        .group("Valley")
        .help("0 follows the lowest terrain along the river. 1 cuts a smooth concave profile."),
    metres("max_cut", "Deepest cut", (0.0, 1000.0), (0.0, 100.0), 0.0)
        .group("Valley")
        .help("The river follows the ground and does not cut deeper than this, except where a guide crosses a high rim. 0 is the river of older projects.")
        // A file without the value keeps the river of the versions up to 1.1.3.
        .start(StartValue::Float(30.0)),
    metres("mask_depth", "Mask depth", (0.01, 1000.0), (0.5, 50.0), 5.0)
        .group("Masks")
        .help("Cut or fill depth that gives a full wear or deposit mask."),
    sim_res_param(),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Cuts a meandering river with banks and a floodplain into the terrain. The river \
           follows the guide curve, or the main valley when there is no guide. Bends grow \
           over many steps, and loops that touch are cut off as oxbow lakes.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("guide", "Guide", PortKind::Path).optional(),
        InputSpec::new("reference", "Reference", PortKind::Height)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new("hardness", "Hardness", PortKind::Mask).optional(),
        InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("water_depth", "Water depth", PortKind::Height),
        OutputSpec::new("water", "Water", PortKind::Mask),
        OutputSpec::new("direction", "Direction", PortKind::Vector2),
        OutputSpec::new("floodplain", "Floodplain", PortKind::Mask),
        OutputSpec::new("oxbows", "Oxbows", PortKind::Mask),
        OutputSpec::new("wear", "Wear", PortKind::Mask),
        OutputSpec::new("deposit", "Deposit", PortKind::Mask),
        OutputSpec::new("path", "Path", PortKind::Path),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Global {
        base_res: 512,
        default_res: 1024,
        max_res: 8192,
    },
    primary: Some(("height", "height")),
    impl_version: 2,
    cost: NodeCost {
        ns_per_px: 3900.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 10,
    },
    ..NodeSpec::new("water.river_channel", "River Channel", "water")
};

/// Settings read from the params.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub seed: u64,
    pub width: f64,
    pub depth: f64,
    pub asymmetry: f64,
    pub steps: u32,
    pub migration: f64,
    pub belt: f64,
    pub wander: f64,
    pub cutoffs: bool,
    pub bank: f64,
    pub floodplain: f64,
    pub valley: f64,
    pub grade: f64,
    pub mask_depth: f32,
    pub max_cut: f64,
    /// The sea level of the world, metres.
    pub sea: f64,
}

impl Settings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            seed: p.seed("seed")?,
            width: p.float("width")?.max(0.01),
            depth: p.float("depth")?.max(0.0),
            asymmetry: p.float("asymmetry")?.clamp(0.0, 1.0),
            steps: p.int("meander_steps")?.clamp(0, 3000) as u32,
            migration: p.float("migration")?.clamp(0.0, 0.3),
            belt: p.float("belt")?.max(0.0),
            wander: p.float("wander")?.clamp(0.0, 4.0),
            cutoffs: p.bool("cutoffs")?,
            bank: p.float("bank_height")?.max(0.0),
            floodplain: p.float("floodplain")?.max(0.0),
            valley: p.float("valley")?.max(1.0),
            grade: p.float("grade")?.clamp(0.0, 1.0),
            mask_depth: p.float32("mask_depth")?.max(1e-3),
            max_cut: p.float("max_cut")?.max(0.0),
            sea: f64::NEG_INFINITY,
        })
    }

    /// Half-width of the channel.
    pub fn half(&self) -> f64 {
        0.5 * self.width
    }

    /// Distance from the axis where the flat floodplain starts.
    pub fn bank_edge(&self) -> f64 {
        self.half() + BANK_WIDTHS * self.width
    }

    /// Distance from the axis where the floodplain ends (the valley blend starts).
    pub fn plain_edge(&self) -> f64 {
        self.bank_edge() + self.floodplain
    }

    /// Reach of the node from a centreline.
    pub fn reach(&self) -> f64 {
        self.plain_edge() + self.valley
    }
}

/// The valley axis of one channel: the start line (guide or main valley), smoothed. The
/// floodplain level and the half-width of the valley floor are stored per vertex, so the floor
/// is a smooth function of the position along the valley (no steps between meander loops).
#[derive(Clone, Debug)]
pub struct Axis {
    pub points: Vec<DVec2>,
    /// Floodplain level per vertex (metres).
    pub plain: Vec<f32>,
    /// Half-width of the flat valley floor per vertex (metres): the meanders, banks and
    /// floodplain.
    pub floor: Vec<f32>,
}

/// One stored channel line: the river or an oxbow.
#[derive(Clone, Debug)]
pub struct Line {
    pub points: Vec<DVec2>,
    /// True for an oxbow (a loop that was cut off).
    pub oxbow: bool,
    /// Signed curvature times width per vertex (positive: bend to the left).
    pub bend: Vec<f32>,
    /// Unit flow direction per vertex.
    pub dir: Vec<DVec2>,
    /// Floodplain level per vertex, never rising along the line (empty: use the axis).
    pub plain: Vec<f32>,
    /// How far the level is below the ground per vertex, metres.
    pub cut: Vec<f32>,
}

/// The `prepare` result.
pub struct RiverState {
    pub axes: Vec<Axis>,
    pub lines: Vec<Line>,
    /// Nearest-point query of the axes (`None` without lines).
    pub axis_grid: Option<SegmentGrid>,
    /// Nearest-point query of the channels and oxbows, reach = bank edge.
    pub line_grid: Option<SegmentGrid>,
    /// The centrelines as curves (the `path` output).
    pub paths: Arc<PathSet>,
    /// Sinuosity and cutoffs per channel (for statistics and tests).
    pub sinuosity: Vec<f64>,
    pub cutoffs: Vec<usize>,
    /// Lake level per cell (NaN: no lake).
    pub lakes: Option<Field>,
}

impl SimState for RiverState {
    fn bytes(&self) -> u64 {
        let l: usize = self.lines.iter().map(|l| l.points.len()).sum();
        let a: usize = self.axes.iter().map(|l| l.points.len()).sum();
        (l as u64 * 48 + a as u64 * 24) * 3
    }
}

/// The main valley of `h` (cells of `r`): the stem with the largest drainage area, traced from
/// its outlet upstream while the area stays above [`STEM_HEAD_SHARE`] of the outlet's; returned
/// upstream to downstream in world metres, corners cut.
pub fn main_stem(h: &[f32], r: Region) -> Result<Vec<DVec2>, NodeError> {
    stem_to(h, r, &Outlets::EDGES)
}

/// [`main_stem`] with the outlets `outlets`.
fn stem_to(h: &[f32], r: Region, outlets: &Outlets) -> Result<Vec<DVec2>, NodeError> {
    let grid = Grid::of(&r)?;
    let fl = priority_flood(h, grid, outlets)?;
    let rc = d8(&fl.filled, grid, outlets)?;
    let acc = rc.accumulate(&rc.stack()?, None)?;
    let mut best: Option<u32> = None;
    for i in 0..grid.len() as u32 {
        if rc.recv[i as usize] == NONE && best.is_none_or(|b| acc[i as usize] > acc[b as usize]) {
            best = Some(i);
        }
    }
    let Some(out) = best else {
        return Ok(Vec::new());
    };
    let donors = rc.donors();
    let stop = acc[out as usize] * STEM_HEAD_SHARE;
    let mut cells = vec![out];
    let mut c = out;
    loop {
        let mut next: Option<u32> = None;
        for &d in donors.of(c) {
            if next.is_none_or(|n| acc[d as usize] > acc[n as usize]) {
                next = Some(d);
            }
        }
        match next {
            Some(n) if acc[n as usize] >= stop && cells.len() <= grid.len() => {
                cells.push(n);
                c = n;
            }
            _ => break,
        }
    }
    cells.reverse();
    let pts: Vec<DVec2> = cells
        .iter()
        .map(|&c| {
            let (x, y) = grid.xy(c);
            r.pixel_center(x as i64, y as i64)
        })
        .collect();
    Ok(chaikin(&pts, &[], 3).0)
}

/// Moving average of `v` over `radius` vertices on each side (window shrinks at the ends).
fn moving_average(v: &[f64], radius: usize) -> Vec<f64> {
    let n = v.len();
    let mut pre = vec![0.0; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + v[i];
    }
    (0..n)
        .map(|i| {
            let a = i.saturating_sub(radius);
            let b = (i + radius + 1).min(n);
            (pre[b] - pre[a]) / (b - a) as f64
        })
        .collect()
}

/// The floodplain level along a line from terrain samples `t` (one per vertex, upstream
/// first): smoothed over `radius` vertices, made non-increasing downstream, and blended by
/// `grade` towards the concave profile `z_end + (z_0 - z_end) (1 - s/L)^2`, never above the
/// monotone level.
pub fn long_profile(t: &[f64], arc: &[f64], radius: usize, grade: f64) -> Vec<f64> {
    let n = t.len();
    if n == 0 {
        return Vec::new();
    }
    let sm = moving_average(t, radius);
    let mut cm = Vec::with_capacity(n);
    let mut m = f64::INFINITY;
    for v in &sm {
        m = m.min(*v);
        cm.push(m);
    }
    let total = arc.last().copied().unwrap_or(0.0).max(1e-9);
    let (z0, z1) = (cm[0], cm[n - 1]);
    (0..n)
        .map(|i| {
            let u = 1.0 - (arc[i] / total).clamp(0.0, 1.0);
            let g = z1 + (z0 - z1) * u * u;
            (cm[i] + (g - cm[i]) * grade).min(cm[i])
        })
        .collect()
}

fn reference_field<'a>(ctx: &'a PrepareCtx) -> Option<&'a Field> {
    ctx.field("reference").or_else(|| ctx.field("height"))
}

/// Margin of the meander bounds around the world, as a share of the larger world side.
const BOUNDS_MARGIN: f64 = 0.05;

/// Most samples along a resampled centreline or valley axis: the spacing grows on very long
/// lines so their cost stays bounded.
const MAX_LINE_SAMPLES: f64 = 20_000.0;

/// Chaikin rounds that smooth a centreline into the valley axis.
const AXIS_CHAIKIN_ROUNDS: u32 = 3;

/// The valley floor half-width is spread along the axis over this many channel widths.
const FLOOR_SPREAD_WIDTHS: f64 = 4.0;

/// Passes of the `1/4, 1/2, 1/4` kernel over the bend (curvature times width) of a channel.
const BEND_SMOOTH_PASSES: usize = 4;

/// Share of the migration rate that hardness 1 resists.
const HARDNESS_RESISTANCE: f64 = 0.9;

/// The meander reports its progress every this many steps.
const PROGRESS_STEPS: u32 = 16;

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let mut s = Settings::from_params(ctx.p())?;
    s.sea = f64::from(ctx.world().sea_level);
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let pr = hf.region;
    let world = ctx.world().rect;
    // Terrain used for the levels and the route: the reference when given.
    let rf = reference_field(ctx).unwrap_or(hf);
    let href = Field::from_vec(FieldKind::Height, pr, 1, &height_on(rf, pr))?;
    let hard = mask_on(ctx.field("hardness"), pr, 0.0)
        .map(|v| Field::from_vec(FieldKind::Mask, pr, 1, &v))
        .transpose()?;
    let gentle = s.max_cut > 0.0;
    let guided = ctx.paths("guide").is_some_and(|g| !g.paths.is_empty());
    let mut starts = Vec::new();
    let ground = if gentle {
        let g = Ground::of(&href, s.sea)?;
        starts = if guided {
            centrelines(ctx, &href, &s)?
        } else {
            vec![g.main_valley(&href, &s)?]
        };
        for p in &mut starts {
            if p.len() >= 2 {
                let reach = if guided {
                    (0.5 * s.belt).max(4.0 * pr.px)
                } else {
                    VALLEY_REACH * pr.rect().size().max_element() / f64::from(VALLEY_RES)
                };
                *p = to_the_sea(route_near(p, &href, &g, reach)?, &href, s.sea);
                *p = smooth_line(p, s.width);
            }
        }
        starts.retain(|p| p.len() >= 2);
        Some(g)
    } else {
        starts.extend(centrelines(ctx, &href, &s)?);
        None
    };
    let mut over = 0.0f64;
    let mut lakes = vec![f32::NAN; href.data().len()];
    let bounds =
        DRect::new(world.min, world.max).grow(BOUNDS_MARGIN * world.size().x.max(world.size().y));
    let total_steps = (s.steps as usize * starts.len()).max(1) as f32;
    let mut axes = Vec::new();
    let mut lines = Vec::new();
    let mut oxbows = Vec::new();
    let mut sinu = Vec::new();
    let mut cuts = Vec::new();
    let mut paths = PathSet::default();
    for (ci, start) in starts.iter().enumerate() {
        let cfg = MeanderCfg {
            width: s.width,
            steps: s.steps,
            rate: s.migration,
            belt: s.belt,
            wander: s.wander,
            cutoffs: s.cutoffs,
            cutoff_widths: 1.0,
            seed: s.seed,
            salt: SALT_CHANNEL + ci as u32,
            bounds,
        };
        let done = (ci as u32 * s.steps) as f32;
        let mut axis_lakes = vec![f32::NAN; if gentle { lakes.len() } else { 0 }];
        let level = match &ground {
            Some(f) => {
                let mut l = GentleLevel::of(start, &href, f, &s)?;
                if let Some(l) = &mut l {
                    l.lakes(&href, &s, &mut axis_lakes)?;
                }
                l
            }
            None => None,
        };
        let soft = level
            .as_ref()
            .map(|l| l.soft(&href, &axis_lakes, &s))
            .transpose()?;
        let m = {
            let c = &*ctx;
            let bent = match (&level, &soft) {
                (Some(l), Some(f)) => Some(l.bends(start, f, &s, cfg.salt)),
                _ => None,
            };
            let mut m = meander::migrate(
                bent.as_ref().unwrap_or(start),
                &MeanderCfg {
                    // the small bends are there already
                    wander: if gentle { 0.0 } else { cfg.wander },
                    ..cfg
                },
                |q| {
                    let h = match &hard {
                        Some(f) => {
                            1.0 - HARDNESS_RESISTANCE
                                * sample_bilinear(f, q, 0).clamp(0.0, 1.0) as f64
                        }
                        None => 1.0,
                    };
                    h * soft
                        .as_ref()
                        .map_or(1.0, |f| sample_bilinear(f, q, 0) as f64)
                },
                |k| {
                    if k % PROGRESS_STEPS == 0 {
                        c.progress((done + k as f32) / total_steps);
                    }
                    c.cancelled()
                },
            )?;
            if gentle {
                // a loop that is cut off is filled again: no old arms beside the river
                m.oxbows.clear();
                m.centre = round_line(&m.centre, s.width);
                if let (Some(l), Some(g)) = (&level, &ground) {
                    m.centre = l.back_to_the_valley(start, m.centre, &href, g, &s)?;
                }
            }
            m
        };
        ctx.cancelled()?;
        let ds = (s.width * 0.5)
            .min(pr.px)
            .max(length(&m.centre) / MAX_LINE_SAMPLES);
        let pts = resample(&m.centre, ds);
        if pts.len() < 2 {
            continue;
        }
        let Some(valley) = Valley::of(start, &pts, &m.oxbows, &href, &s, world, level.as_ref())?
        else {
            continue;
        };
        sinu.push(sinuosity(&pts));
        cuts.push(m.cutoffs());
        paths.paths.push(valley.elevation_curve(&pts, &s));
        for o in m.oxbows {
            let o = resample(&o, ds);
            if o.len() >= 2 {
                let n = o.len();
                oxbows.push(Line {
                    dir: vec![DVec2::ZERO; n],
                    bend: vec![0.0; n],
                    points: o,
                    oxbow: true,
                    plain: Vec::new(),
                    cut: Vec::new(),
                });
            }
        }
        let mut plain: Vec<f32> = Vec::new();
        let mut cut = Vec::new();
        if let Some(f) = &ground {
            // the same fit on the river itself: the bends are not on the valley line
            let mut l = GentleLevel::along(pts.clone(), &href, f, &s);
            l.lakes(&href, &s, &mut lakes)?;
            plain = l.plain.iter().map(|v| *v as f32).collect();
            over = over.max(l.over);
            cut = (pts.iter().zip(&plain))
                .map(|(q, v)| (sample_bilinear(&href, *q, 0) - v).max(0.0))
                .collect();
        }
        lines.push(Line {
            plain,
            cut,
            dir: meander::tangents(&pts),
            bend: bend_of(&pts, s.width).iter().map(|v| *v as f32).collect(),
            points: pts,
            oxbow: false,
        });
        axes.push(valley.axis);
    }
    lines.extend(oxbows);
    let (line_grid, axis_grid) = segment_grids(&lines, &axes, &s)?;
    if guided && over > 1.0 {
        ctx.warn(format!(
            "The guide crosses a rim. The river cuts {over:.0} m deeper than Deepest cut."
        ));
    }
    if let Some(v) = sinu.first() {
        ctx.stat("sinuosity", *v);
    }
    ctx.stat("cutoffs", cuts.iter().sum::<usize>() as f64);
    ctx.stat("channels", sinu.len() as f64);
    Ok(GlobalState::new(RiverState {
        axes,
        lines,
        axis_grid,
        line_grid,
        paths: Arc::new(paths),
        sinuosity: sinu,
        cutoffs: cuts,
        lakes: gentle
            .then(|| Field::from_vec(FieldKind::Height, pr, 1, &lakes))
            .transpose()?,
    }))
}

/// Rise per metre of the walls of a cut (about 35 degrees).
const WALL_SLOPE: f64 = 0.7;
/// Smallest fall of the river, metres per metre.
const MIN_FALL: f64 = 1e-4;

/// The non-increasing row with the smallest sum of `|l - t|`: isotonic regression by pooling
/// adjacent violators, with the median of each block.
fn falling_fit(t: &[f64]) -> Vec<f64> {
    let median = |v: &[f64]| v[(v.len() - 1) / 2];
    let mut blocks: Vec<Vec<f64>> = Vec::new();
    for x in t {
        let mut b = vec![*x];
        while let Some(a) = blocks.last() {
            if median(a) >= median(&b) {
                break;
            }
            b.extend(blocks.pop().unwrap_or_default());
            b.sort_by(f64::total_cmp);
        }
        blocks.push(b);
    }
    blocks
        .iter()
        .flat_map(|b| std::iter::repeat_n(median(b), b.len()))
        .collect()
}

/// The level of the river along its valley line, with the smallest cut and fill.
struct GentleLevel {
    axis: Vec<DVec2>,
    plain: Vec<f64>,
    /// How far the river must cut below the setting (a guide over a rim), metres.
    over: f64,
}

impl GentleLevel {
    fn of(
        start: &[DVec2],
        href: &Field,
        ground: &Ground,
        s: &Settings,
    ) -> Result<Option<Self>, NodeError> {
        // the same axis as `Valley::of`
        let px = href.region.px;
        let da = s.width.max(0.5 * px).max(length(start) / MAX_LINE_SAMPLES);
        let axis = resample(&chaikin(start, &[], AXIS_CHAIKIN_ROUNDS).0, da);
        if axis.len() < 2 {
            return Ok(None);
        }
        Ok(Some(Self::along(axis, href, ground, s)))
    }

    /// The level along `axis`, upstream first.
    fn along(axis: Vec<DVec2>, href: &Field, ground: &Ground, s: &Settings) -> Self {
        let arc = arc_lengths(&axis);
        let n = axis.len();
        let row = |f: &Field| -> Vec<f64> {
            axis.iter()
                .zip(&arc)
                .map(|(q, a)| sample_bilinear(f, *q, 0) as f64 + MIN_FALL * a)
                .collect()
        };
        let (t, spill) = (row(href), row(&ground.filled));
        // The bed is below the level by the bank and the depth.
        let cut = (s.max_cut - s.bank - s.depth).max(0.0);
        let mut plain = falling_fit(&t);
        let mut low = f64::NEG_INFINITY;
        for i in (0..n).rev() {
            low = low.max(t[i] - cut);
            plain[i] = plain[i].max(low);
        }
        let (mut high, mut over) = (f64::INFINITY, 0.0f64);
        for i in 0..n {
            high = high.min(spill[i]);
            plain[i] = plain[i].min(high);
            over = over.max(t[i] - cut - plain[i]);
            plain[i] -= MIN_FALL * arc[i];
        }
        Self { axis, plain, over }
    }

    /// The lakes: the connected ground below the water, where the hollow is deeper than the bed.
    /// Each lake has the level of its outlet. A lake whose water would run into lower water of
    /// the river stands only as high as the pass between them, and the river goes down with it.
    fn lakes(&mut self, href: &Field, s: &Settings, out: &mut [f32]) -> Result<(), NodeError> {
        let g = Grid::of(&href.region)?;
        let h = href.data();
        let mut seen = vec![0u32; h.len()];
        // from the outlet up: the first cell of a hollow that is found has its lowest level
        for i in (0..self.axis.len()).rev() {
            let c = cell_of(&href.region, self.axis[i]) as u32;
            let mut level = (self.plain[i] - s.bank) as f32;
            let id = i as u32 + 1;
            if seen[c as usize] != 0 || h[c as usize] >= level {
                continue;
            }
            let (mut cells, runs_off) = flood(h, g, c, level, &mut seen, id);
            if runs_off {
                let deepest = lowest(h, &cells);
                let (pass, below) = fill_to_the_pass(h, g, deepest, level, &seen, id);
                if is_lake(h, g, &below, pass, href.region.px, s) {
                    for a in &cells {
                        seen[*a as usize] = 0;
                    }
                    for a in &below {
                        seen[*a as usize] = id;
                    }
                    (level, cells) = (pass, below);
                    // from the place where the river comes into the lake; above it nothing changes
                    let first = (self.axis.iter())
                        .position(|q| seen[cell_of(&href.region, *q)] == id)
                        .unwrap_or(i);
                    for v in &mut self.plain[first..] {
                        *v = v.min(f64::from(pass) + s.bank);
                    }
                } else {
                    continue;
                }
            } else if !is_lake(h, g, &cells, level, href.region.px, s) {
                continue;
            }
            for a in &cells {
                out[*a as usize] = level;
                // one cell more, so the shore follows the ground of a finer view
                for d in 0..8 {
                    if let Some(b) = g.neighbour(*a, d) {
                        let o = &mut out[b as usize];
                        *o = o.max(level);
                    }
                }
            }
        }
        Ok(())
    }

    /// How easily a bend grows at each cell: 1 on low ground, 0 where the bank is as high as the
    /// limit, and 0 in a lake.
    fn soft(&self, href: &Field, lakes: &[f32], s: &Settings) -> Result<Field, NodeError> {
        let r = href.region;
        let reach = if s.belt > 0.0 {
            0.5 * s.belt + 2.0 * r.px
        } else {
            f64::INFINITY
        };
        let grid = SegmentGrid::new(
            &[Polyline::new(self.axis.clone(), false)],
            reach.min(r.rect().size().length()),
        )?;
        let w = r.w as usize;
        let v = par_pixels(r, None, "water.river_channel", |x, y| {
            let i = y * w + x;
            let q = r.pixel_center(x as i64, y as i64);
            let Some(n) = grid.nearest(q).filter(|_| !lakes[i].is_finite()) else {
                return 0.0f32;
            };
            let k = n.segment as usize;
            let b = self.plain[(k + 1).min(self.plain.len() - 1)];
            let l = self.plain[k] + (b - self.plain[k]) * n.t;
            let bank = (href.data()[i] as f64 - l).abs();
            (1.0 - bank / (s.bank + s.depth).max(0.1)).clamp(0.0, 1.0) as f32
        })?;
        Field::from_vec(FieldKind::Mask, r, 1, &v)
    }
}

/// The cells below `level` that are connected to `c`, marked with `id` in `seen`. True when
/// their water runs off: they are at the edge or beside lower water that was found earlier.
fn flood(h: &[f32], g: Grid, c: u32, level: f32, seen: &mut [u32], id: u32) -> (Vec<u32>, bool) {
    seen[c as usize] = id;
    let (mut cells, mut runs_off) = (vec![c], false);
    let mut k = 0;
    while k < cells.len() {
        let a = cells[k];
        k += 1;
        runs_off |= g.is_edge(a);
        for b in (0..8).filter_map(|d| g.neighbour(a, d)) {
            if h[b as usize] >= level {
                continue;
            }
            let v = &mut seen[b as usize];
            runs_off |= *v != 0 && *v != id;
            if *v == 0 {
                *v = id;
                cells.push(b);
            }
        }
    }
    (cells, runs_off)
}

/// The lowest of `cells`; of equal ones the first.
fn lowest(h: &[f32], cells: &[u32]) -> u32 {
    let first = |a: u32, b: &u32| {
        if h[*b as usize] < h[a as usize] {
            *b
        } else {
            a
        }
    };
    cells.iter().fold(cells[0], first)
}

/// The water that rises from `c` until it runs off (see [`flood`]) or is at `level`: its level
/// and the cells below it. Only cells that `id` marks in `seen` can hold it.
fn fill_to_the_pass(
    h: &[f32],
    g: Grid,
    c: u32,
    level: f32,
    seen: &[u32],
    id: u32,
) -> (f32, Vec<u32>) {
    // the lowest cell first; the cell number makes equal heights come in one order
    let key = |a: u32| {
        // the bits of a float, changed so that they sort as the numbers do
        let b = h[a as usize].to_bits() as i32;
        std::cmp::Reverse((b ^ ((b >> 31) as u32 >> 1) as i32, a))
    };
    let mut todo = std::collections::BinaryHeap::from([key(c)]);
    let mut met = std::collections::HashSet::from([c]);
    let (mut water, mut cells) = (f32::NEG_INFINITY, Vec::new());
    while let Some(std::cmp::Reverse((_, a))) = todo.pop() {
        water = water.max(h[a as usize]);
        if g.is_edge(a) || seen[a as usize] != id {
            cells.retain(|b| h[*b as usize] < water);
            return (water, cells);
        }
        cells.push(a);
        for b in (0..8).filter_map(|d| g.neighbour(a, d)) {
            if h[b as usize] < level && met.insert(b) {
                todo.push(key(b));
            }
        }
    }
    (level, cells)
}

/// True if the ground `cells` below `level` is a lake: deeper than the river, and one deep part is
/// large. A group of pits beside the river is no lake.
fn is_lake(h: &[f32], g: Grid, cells: &[u32], level: f32, px: f64, s: &Settings) -> bool {
    let below = |a: u32| f64::from(level - h[a as usize]) > s.depth;
    let side = LAKE_WIDTHS * s.width / px;
    let least = (side * side).max(1.0);
    let deep: std::collections::HashSet<u32> =
        cells.iter().copied().filter(|a| below(*a)).collect();
    let mut counted = std::collections::HashSet::new();
    let mut part = Vec::new();
    for a in cells.iter().copied().filter(|a| deep.contains(a)) {
        if !counted.insert(a) {
            continue;
        }
        part.clear();
        part.push(a);
        let mut k = 0;
        while k < part.len() {
            let a = part[k];
            for b in (0..8).filter_map(|d| g.neighbour(a, d)) {
                if deep.contains(&b) && counted.insert(b) {
                    part.push(b);
                }
            }
            k += 1;
        }
        if part.len() as f64 >= least {
            return true;
        }
    }
    false
}

/// The main valley is found on at most this many cells across the world, so a preview and a
/// build find the same one.
const VALLEY_RES: u32 = 512;
/// The way through the valley may leave the line of the coarse cells by this many of them.
const VALLEY_REACH: f64 = 6.0;
/// Two parts of a river keep at least this distance, in river widths.
const CLEAR_WIDTHS: f64 = 1.5;
/// The smallest radius of a bend, in river widths.
const BEND_RADIUS_WIDTHS: f64 = 2.0;
/// A lake is at least as large as a square with this side, in river widths.
const LAKE_WIDTHS: f64 = 4.0;
/// Length of the small bends in river widths, the mean and the change on each side.
const BEND_WIDTHS: [f64; 2] = [12.0, 2.5];

/// The ground with its hollows filled, and how much of it drains through each cell.
struct Ground {
    filled: Field,
    area: Vec<f32>,
    /// Cells at or below the sea level.
    sea: Vec<bool>,
}

/// The cells of `h` in the sea. None on a map that is all sea.
fn sea_cells(h: &[f32], sea: f64) -> Vec<bool> {
    let v: Vec<bool> = h.iter().map(|z| f64::from(*z) <= sea).collect();
    if v.iter().all(|x| *x) {
        vec![false; h.len()]
    } else {
        v
    }
}

impl Ground {
    fn of(href: &Field, sea: f64) -> Result<Self, NodeError> {
        let r = href.region;
        let g = Grid::of(&r)?;
        let sea = sea_cells(href.data(), sea);
        let out = Outlets::edges_and_mask(&sea);
        let fl = priority_flood(href.data(), g, &out)?;
        let rc = d8(&fl.filled, g, &out)?;
        let area = rc.accumulate(&rc.stack()?, None)?;
        Ok(Self {
            filled: Field::from_vec(FieldKind::Height, r, 1, &fl.filled)?,
            area,
            sea,
        })
    }

    fn cell(&self, q: DVec2) -> usize {
        cell_of(&self.filled.region, q)
    }

    /// The main valley, from a spring that is not in a hollow down to the sea or the map edge.
    fn main_valley(&self, href: &Field, s: &Settings) -> Result<Vec<DVec2>, NodeError> {
        let r = href.region;
        let k = (r.w.min(r.h) / VALLEY_RES).max(1);
        let c = r.coarsen(k);
        let (w, cw) = (r.w as usize, c.w as usize);
        // the mean of the cells; a block at the edge can be smaller
        let mut sum = vec![(0.0f64, 0u32); cw * c.h as usize];
        let off = [
            r.world_px()[0] - c.world_px()[0] * i64::from(k),
            r.world_px()[1] - c.world_px()[1] * i64::from(k),
        ];
        for (i, z) in href.data().iter().enumerate() {
            let x = ((i % w) as i64 + off[0]) as usize / k as usize;
            let y = ((i / w) as i64 + off[1]) as usize / k as usize;
            let a = &mut sum[y * cw + x];
            *a = (a.0 + f64::from(*z), a.1 + 1);
        }
        let h: Vec<f32> = sum
            .iter()
            .map(|(z, n)| (z / f64::from((*n).max(1))) as f32)
            .collect();
        let sea = sea_cells(&h, s.sea);
        let mut p = stem_to(&h, c, &Outlets::edges_and_mask(&sea))?;
        let dry = |q: &DVec2| {
            let i = self.cell(*q);
            f64::from(self.filled.data()[i] - href.data()[i]) <= s.depth
        };
        let first = p.iter().position(dry).unwrap_or(0);
        if p.len() - first > 8 {
            p.drain(..first);
        }
        Ok(p)
    }
}

fn cell_of(r: &Region, q: DVec2) -> usize {
    let [ix, iy] = r.world_px();
    let x = ((q.x / r.px).floor() as i64 - ix).clamp(0, i64::from(r.w) - 1);
    let y = ((q.y / r.px).floor() as i64 - iy).clamp(0, i64::from(r.h) - 1);
    (y * i64::from(r.w) + x) as usize
}

/// `p` up to the place where it meets the sea.
fn to_the_sea(mut p: Vec<DVec2>, href: &Field, sea: f64) -> Vec<DVec2> {
    let wet = |q: &DVec2| f64::from(sample_bilinear(href, *q, 0)) <= sea;
    let Some(land) = p.iter().position(|q| !wet(q)) else {
        return p;
    };
    if let Some(k) = p[land..].iter().position(wet) {
        p.truncate(land + k + 1);
    }
    p
}

/// `p` without the steps of the cells, at a spacing of half a width.
fn smooth_line(p: &[DVec2], width: f64) -> Vec<DVec2> {
    let mut p = resample(p, (0.5 * width).max(length(p) / MAX_LINE_SAMPLES));
    for _ in 0..2 {
        let n = p.len();
        p = (0..n)
            .map(|i| {
                let k = i.min(n - 1 - i).min(3);
                p[i - k..=i + k].iter().sum::<DVec2>() / (2 * k + 1) as f64
            })
            .collect();
    }
    round_line(&p, width)
}

/// `p` without loops and without bends that are tighter than [`BEND_RADIUS_WIDTHS`].
fn round_line(p: &[DVec2], width: f64) -> Vec<DVec2> {
    let gap = CLEAR_WIDTHS * width;
    let mut p = without_loops(p, gap);
    for _ in 0..3 {
        // A short way across a loop has two corners, so it is rounded too.
        let q = without_loops(&round_bends(&p, width), gap);
        let same = q.len() == p.len();
        p = q;
        if same {
            break;
        }
    }
    p
}

/// `p` where each bend that is too tight is smoothed until its radius is large enough.
fn round_bends(p: &[DVec2], width: f64) -> Vec<DVec2> {
    let ds = (0.25 * width).max(length(p) / MAX_LINE_SAMPLES);
    let mut p = resample(p, ds);
    let n = p.len();
    let radius = BEND_RADIUS_WIDTHS * width;
    let spread = (radius / ds).ceil() as usize;
    let mut hot = vec![0.0f64; n];
    for round in 0..600 {
        // look for tight bends now and then: smoothing is slow
        if round % 8 == 0 {
            hot.fill(0.0);
            let mut tight = false;
            for i in 2..n.saturating_sub(2) {
                let (a, b, c) = (p[i - 2], p[i], p[i + 2]);
                let area = (b - a).perp_dot(c - b).abs();
                let sides = a.distance(b) * b.distance(c) * c.distance(a);
                // the radius of the circle through the three points
                if sides < 2.0 * area * radius || (b - a).dot(c - b) < 0.0 {
                    tight = true;
                    let from = i.saturating_sub(spread);
                    for (k, v) in hot[from..(i + spread + 1).min(n)].iter_mut().enumerate() {
                        let far = (from + k).abs_diff(i) as f64 / (spread + 1) as f64;
                        *v = v.max(1.0 - far);
                    }
                }
            }
            if !tight {
                break;
            }
        }
        let old = p.clone();
        for i in 1..n.saturating_sub(1) {
            p[i] = old[i] + ((old[i - 1] + old[i + 1]) * 0.5 - old[i]) * hot[i];
        }
    }
    p
}

/// True if the pieces `a`-`b` and `c`-`d` cross.
fn cross(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let side = |a: DVec2, b: DVec2, q: DVec2| (b - a).perp_dot(q - a);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

/// The pairs `i < j` of vertices that are nearer than `gap`, but far apart along the line: for each
/// `i` the last `j`.
fn near_pairs(p: &[DVec2], gap: f64) -> Vec<Option<usize>> {
    let arc = arc_lengths(p);
    let cell = |q: DVec2| ((q.x / gap).floor() as i64, (q.y / gap).floor() as i64);
    let mut map: std::collections::HashMap<(i64, i64), Vec<usize>> = Default::default();
    for (i, q) in p.iter().enumerate() {
        map.entry(cell(*q)).or_default().push(i);
    }
    (p.iter().enumerate())
        .map(|(i, q)| {
            let (x, y) = cell(*q);
            (-1..=1)
                .flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
                .filter_map(|c| map.get(&c))
                .flatten()
                .copied()
                .filter(|&j| {
                    (j > i && arc[j] - arc[i] > 4.0 * gap && q.distance(p[j]) < gap)
                        || (j > i + 1 && j + 1 < p.len() && cross(*q, p[i + 1], p[j], p[j + 1]))
                })
                .max()
        })
        .collect()
}

/// `p` with a short way where it comes back nearer than `gap` to itself: it never crosses itself.
fn without_loops(p: &[DVec2], gap: f64) -> Vec<DVec2> {
    let mut p = p.to_vec();
    // a short way can be near to another part, so look again
    for _ in 0..16 {
        let near = near_pairs(&p, gap);
        if near.iter().all(Option::is_none) {
            break;
        }
        let mut out = Vec::with_capacity(p.len());
        let mut i = 0;
        while i < p.len() {
            out.push(p[i]);
            i = near[i].unwrap_or(i + 1);
        }
        p = out;
    }
    p
}

impl GentleLevel {
    /// `line` where a bend that climbs a wall, and so needs a cut that is too deep, moves back to
    /// the valley line `start`.
    fn back_to_the_valley(
        &self,
        start: &[DVec2],
        line: Vec<DVec2>,
        href: &Field,
        ground: &Ground,
        s: &Settings,
    ) -> Result<Vec<DVec2>, NodeError> {
        let reach = (s.belt + 4.0 * s.width).max(8.0 * href.region.px);
        let grid = SegmentGrid::new(&[Polyline::new(start.to_vec(), false)], reach)?;
        let ds = (0.25 * s.width).max(length(&line) / MAX_LINE_SAMPLES);
        let mut line = line;
        for _ in 0..6 {
            let l = Self::along(resample(&line, ds), href, ground, s);
            if l.over <= self.over + 1.0 {
                break;
            }
            let cut = s.max_cut - s.bank - s.depth + self.over + 0.5;
            let high: Vec<f64> = (l.axis.iter().zip(&l.plain))
                .map(|(q, v)| {
                    f64::from(u8::from(f64::from(sample_bilinear(href, *q, 0)) - v > cut))
                })
                .collect();
            let n = l.axis.len();
            let spread = (3.0 * s.width / ds).ceil() as usize;
            let mut pull = vec![0.0f64; n];
            for i in (0..n).filter(|i| high[*i] > 0.0) {
                pull[i.saturating_sub(spread)..(i + spread + 1).min(n)].fill(0.7);
            }
            let pull = moving_average(&pull, spread);
            let back: Vec<DVec2> = (l.axis.iter().zip(&pull))
                .map(|(q, k)| {
                    let Some(c) = grid.nearest(*q) else { return *q };
                    let a = start[c.segment as usize];
                    let b = start[(c.segment as usize + 1).min(start.len() - 1)];
                    *q + (a + (b - a) * c.t - *q) * *k
                })
                .collect();
            line = round_line(&back, s.width);
        }
        Ok(line)
    }

    /// Small bends on the valley line `p`: Initial wander river widths to each side, 10 to
    /// 14 widths long, none where the bank is high or the river is steep.
    fn bends(&self, p: &[DVec2], soft: &Field, s: &Settings, salt: u32) -> Vec<DVec2> {
        let ds = (0.25 * s.width).max(length(p) / MAX_LINE_SAMPLES);
        let p = resample(p, ds);
        let n = p.len();
        let arc = arc_lengths(&p);
        let total = arc[n - 1];
        // a smooth random value in -1..1 that changes over `len` metres
        let noise = |at: f64, len: f64, k: i64| {
            let x = at / len;
            let v = |i: f64| f64::from(to_unit(hash(s.seed, salt, i as i64, k, 0))) * 2.0 - 1.0;
            let t = x - x.floor();
            let t = t * t * (3.0 - 2.0 * t);
            v(x.floor()) * (1.0 - t) + v(x.floor() + 1.0) * t
        };
        let tan = meander::tangents(&p);
        let side: Vec<DVec2> = tan.iter().map(|t| DVec2::new(-t.y, t.x)).collect();
        let a = s.wander * s.width;
        let own = arc_lengths(&self.axis);
        let mut phase = std::f64::consts::TAU * f64::from(to_unit(hash(s.seed, salt, -1, 2, 0)));
        let mut wave = Vec::with_capacity(n);
        let mut size = Vec::with_capacity(n);
        for i in 0..n {
            if i > 0 {
                let len = BEND_WIDTHS[0] + BEND_WIDTHS[1] * noise(arc[i], 25.0 * s.width, 0);
                phase += std::f64::consts::TAU * (arc[i] - arc[i - 1]) / (len * s.width);
            }
            wave.push(fmath::sin_cos64(phase).0);
            // the fall of the water over about ten widths
            let at = |x: f64| {
                let x = (x / total).clamp(0.0, 1.0) * own[own.len() - 1];
                let j = own.partition_point(|v| *v < x).min(own.len() - 1);
                self.plain[j]
            };
            let half = 5.0 * s.width;
            let fall = (at(arc[i] - half) - at(arc[i] + half)) / (2.0 * half);
            let calm = 1.0 - f64::from(fmath::smoothstep(0.01, 0.05, fall as f32));
            let low = [-1.0, -0.5, 0.0, 0.5, 1.0]
                .iter()
                .map(|k| f64::from(sample_bilinear(soft, p[i] + side[i] * (k * a), 0)))
                .fold(1.0, f64::min);
            let end = (arc[i].min(total - arc[i]) / (5.0 * s.width)).clamp(0.0, 1.0);
            let vary = 0.7 + 0.3 * noise(arc[i], 15.0 * s.width, 1);
            // half of the largest bank still has most of the bend
            size.push(a * calm * fmath::smoothstep(0.0, 0.5, low as f32) as f64 * end * vary);
        }
        let spread = ((3.0 * s.width) / ds).ceil() as usize;
        size = moving_average(&size, spread);
        let gap = CLEAR_WIDTHS * s.width;
        let mut q = p.clone();
        for _ in 0..8 {
            q = (0..n)
                .map(|i| p[i] + side[i] * (size[i] * wave[i]))
                .collect();
            let near = near_pairs(&q, gap);
            if near.iter().all(Option::is_none) {
                break;
            }
            let mut keep = vec![1.0f64; n];
            for (i, j) in near
                .iter()
                .enumerate()
                .filter_map(|(i, j)| j.map(|j| (i, j)))
            {
                for c in [i, j] {
                    for v in &mut keep[c.saturating_sub(spread)..(c + spread + 1).min(n)] {
                        *v = 0.4;
                    }
                }
            }
            let keep = moving_average(&keep, spread);
            for (v, k) in size.iter_mut().zip(keep) {
                *v *= k;
            }
        }
        without_loops(&q, gap)
    }
}

/// The way from the first to the last point of `guide` along the channels of the ground, at
/// most `reach` metres from it. Dijkstra on the cells of the filled ground: a cell that drains much
/// ground is cheap, and one metre up costs as much as [`CLIMB_COST`] metres of way.
fn route_near(
    guide: &[DVec2],
    href: &Field,
    ground: &Ground,
    reach: f64,
) -> Result<Vec<DVec2>, NodeError> {
    use std::cmp::Reverse;
    const CLIMB_COST: f64 = 100.0;
    let r = href.region;
    let g = Grid::of(&r)?;
    let filled = ground.filled.data();
    let grid = SegmentGrid::new(
        &[Polyline::new(guide.to_vec(), false)],
        reach.max(2.0 * r.px),
    )?;
    // the lowest cell near an end: the end of a coarse line can be beside the channel
    let end = |q: DVec2| {
        let c = cell_of(&r, q) as u32;
        let (x, y) = g.xy(c);
        let k = (reach / r.px / 2.0).floor().min(8.0) as i64;
        let sea = ground.sea[c as usize];
        let edge = g.is_edge(c);
        let mut best = c;
        for dy in -k..=k {
            for dx in -k..=k {
                let (a, b) = (i64::from(x) + dx, i64::from(y) + dy);
                if a < 0 || b < 0 || a >= i64::from(r.w) || b >= i64::from(r.h) {
                    continue;
                }
                let d = g.index(a as u32, b as u32);
                // an end at the sea or the edge stays there
                if ground.sea[d as usize] == sea
                    && g.is_edge(d) == edge
                    && ground.area[d as usize] > ground.area[best as usize]
                {
                    best = d;
                }
            }
        }
        best
    };
    let (a, b) = (end(guide[0]), end(guide[guide.len() - 1]));
    let most = libm::log1p(f64::from(ground.area.iter().fold(1.0f32, |x, y| x.max(*y))));
    let mut cost = vec![f64::INFINITY; filled.len()];
    let mut from = vec![NONE; filled.len()];
    let mut todo = std::collections::BinaryHeap::new();
    cost[a as usize] = 0.0;
    todo.push(Reverse((0u64, a)));
    while let Some(Reverse((k, c))) = todo.pop() {
        if c == b {
            break;
        }
        if k > (cost[c as usize] * 1000.0) as u64 {
            continue;
        }
        let (x, y) = g.xy(c);
        let p = r.pixel_center(x as i64, y as i64);
        for d in 0..8 {
            let Some(n) = g.neighbour(c, d) else { continue };
            let (nx, ny) = g.xy(n);
            let q = r.pixel_center(nx as i64, ny as i64);
            let Some(near) = grid.nearest(q) else {
                continue;
            };
            let off = near.dist / reach.max(r.px);
            let up = (filled[n as usize] - filled[c as usize]).max(0.0) as f64;
            let dry = 1.0 - libm::log1p(f64::from(ground.area[n as usize])) / most;
            let step = p.distance(q) * (1.0 + 8.0 * dry + off * off) + CLIMB_COST * up;
            let t = cost[c as usize] + step;
            if t < cost[n as usize] {
                cost[n as usize] = t;
                from[n as usize] = c;
                todo.push(Reverse(((t * 1000.0) as u64, n)));
            }
        }
    }
    let mut cells = vec![b];
    let mut c = b;
    while from[c as usize] != NONE {
        c = from[c as usize];
        cells.push(c);
    }
    if c != a {
        return Ok(guide.to_vec());
    }
    cells.reverse();
    let pts: Vec<DVec2> = cells
        .iter()
        .map(|&c| {
            let (x, y) = g.xy(c);
            r.pixel_center(x as i64, y as i64)
        })
        .collect();
    Ok(chaikin(&pts, &[], 3).0)
}

/// The centrelines of the channels: the open guide curves, or else the main valley of `href`;
/// each oriented downhill.
fn centrelines(ctx: &PrepareCtx, href: &Field, s: &Settings) -> Result<Vec<Vec<DVec2>>, NodeError> {
    let pr = href.region;
    let tol = draw_tolerance(pr.px.min(s.width));
    let mut starts: Vec<Vec<DVec2>> = ctx
        .paths("guide")
        .map(|g| {
            g.paths
                .iter()
                .filter(|c| !c.closed)
                .map(|c| c.flatten(tol))
                .filter(|p| p.len() >= 2 && p.iter().all(|q| q.is_finite()) && length(p) > 0.0)
                .take(MAX_CHANNELS)
                .collect()
        })
        .unwrap_or_default();
    if starts.is_empty() {
        let stem = main_stem(href.data(), pr)?;
        if stem.len() >= 2 {
            starts.push(stem);
        }
    }
    // downhill: the mean terrain of the first tenth is not below that of the last tenth
    for p in &mut starts {
        let k = (p.len() / 10).max(1);
        let mean = |q: &[DVec2]| {
            q.iter()
                .map(|x| sample_bilinear(href, *x, 0) as f64)
                .sum::<f64>()
                / q.len() as f64
        };
        if mean(&p[..k]) < mean(&p[p.len() - k..]) {
            p.reverse();
        }
    }
    Ok(starts)
}

/// The valley of one channel: its axis with the floodplain level and the floor half-width,
/// and the segment grid of the axis alone.
struct Valley {
    axis: Axis,
    /// The floodplain level per axis vertex, before the f32 rounding of `axis.plain`.
    plain: Vec<f64>,
    axis_one: SegmentGrid,
}

impl Valley {
    /// The valley of the channel that started as `start` and ended as `pts` with `oxbows`, on
    /// the terrain `href`; `None` when the axis is too short.
    fn of(
        start: &[DVec2],
        pts: &[DVec2],
        oxbows: &[Vec<DVec2>],
        href: &Field,
        s: &Settings,
        world: DRect,
        level: Option<&GentleLevel>,
    ) -> Result<Option<Valley>, NodeError> {
        let px = href.region.px;
        // The valley axis and its long profile.
        let da = s.width.max(0.5 * px).max(length(start) / MAX_LINE_SAMPLES);
        let axis = resample(&chaikin(start, &[], AXIS_CHAIKIN_ROUNDS).0, da);
        if axis.len() < 2 {
            return Ok(None);
        }
        let arc = arc_lengths(&axis);
        let t: Vec<f64> = axis
            .iter()
            .map(|q| sample_bilinear(href, *q, 0) as f64)
            .collect();
        let radius = ((2.0 * px).max(3.0 * s.width) / da).ceil() as usize;
        let plain = match level {
            Some(l) => l.plain.clone(),
            None => long_profile(&t, &arc, radius, s.grade),
        };
        let axis_one = SegmentGrid::new(
            &[Polyline::new(axis.clone(), false)],
            world.size().x.max(world.size().y) * 2.0,
        )?;
        let spread = ((FLOOR_SPREAD_WIDTHS * s.width) / da).ceil() as usize;
        let floor = floor_half_width(&axis_one, axis.len(), pts, oxbows, spread, s);
        Ok(Some(Valley {
            axis: Axis {
                points: axis,
                plain: plain.iter().map(|v| *v as f32).collect(),
                floor,
            },
            plain,
            axis_one,
        }))
    }

    /// The floodplain level at `q`, linear along the nearest axis segment.
    fn plain_at(&self, q: DVec2) -> f64 {
        let plain = &self.plain;
        self.axis_one.nearest(q).map_or(plain[0], |n| {
            let a = plain[n.segment as usize];
            let b = plain[(n.segment as usize + 1).min(plain.len() - 1)];
            a + (b - a) * n.t
        })
    }

    /// The channel `pts` as a path with the bed elevation and width in its knots.
    fn elevation_curve(&self, pts: &[DVec2], s: &Settings) -> PathCurve {
        PathCurve {
            knots: pts
                .iter()
                .map(|q| Knot {
                    elevation: Some((self.plain_at(*q) - s.bank) as f32),
                    width: s.width as f32,
                    corner: true,
                    ..Knot::at(*q)
                })
                .collect(),
            closed: false,
            kind: CurveKind::Polyline,
        }
    }
}

/// Floor half-width along an axis of `n` vertices (its segment grid `axis_one`): the largest
/// offset of the channel `pts` and its `oxbows` from the axis, spread over `spread` vertices,
/// plus the bank edge and the floodplain.
fn floor_half_width(
    axis_one: &SegmentGrid,
    n: usize,
    pts: &[DVec2],
    oxbows: &[Vec<DVec2>],
    spread: usize,
    s: &Settings,
) -> Vec<f32> {
    let mut off = vec![0.0f64; n];
    for q in pts.iter().chain(oxbows.iter().flatten()) {
        if let Some(nr) = axis_one.nearest(*q) {
            let j = (nr.segment as usize + usize::from(nr.t > 0.5)).min(n - 1);
            off[j] = off[j].max(nr.dist);
        }
    }
    let mut floor = vec![0.0f64; n];
    for (j, f) in floor.iter_mut().enumerate() {
        let a = j.saturating_sub(spread);
        let b = (j + spread).min(n - 1);
        *f = off[a..=b].iter().fold(0.0f64, |x, y| x.max(*y));
    }
    let smooth = moving_average(&floor, spread);
    floor
        .iter()
        .zip(&smooth)
        .map(|(a, b)| (a.max(*b) + s.bank_edge() + s.floodplain) as f32)
        .collect()
}

/// The bend of a channel: its curvature times the channel width, smoothed.
fn bend_of(pts: &[DVec2], width: f64) -> Vec<f64> {
    let mut bend: Vec<f64> = meander::curvature(pts).iter().map(|c| c * width).collect();
    for _ in 0..BEND_SMOOTH_PASSES {
        meander::smooth3(&mut bend);
    }
    bend
}

/// The segment grids of the lines (reach: the bank edge) and of the axes (reach: the widest
/// floor plus the valley), `None` without lines or axes.
fn segment_grids(
    lines: &[Line],
    axes: &[Axis],
    s: &Settings,
) -> Result<(Option<SegmentGrid>, Option<SegmentGrid>), NodeError> {
    let line_grid = if lines.is_empty() {
        None
    } else {
        let polys: Vec<Polyline> = lines
            .iter()
            .map(|l| Polyline::new(l.points.clone(), false))
            .collect();
        Some(SegmentGrid::new(
            &polys,
            s.bank_edge() + 1.0 + s.max_cut / WALL_SLOPE,
        )?)
    };
    let axis_grid = if axes.is_empty() {
        None
    } else {
        let polys: Vec<Polyline> = axes
            .iter()
            .map(|a| Polyline::new(a.points.clone(), false))
            .collect();
        let reach = axes
            .iter()
            .flat_map(|a| a.floor.iter())
            .fold(0.0f32, |x, y| x.max(*y)) as f64
            + s.valley
            + 1.0;
        Some(SegmentGrid::new(&polys, reach)?)
    };
    Ok((line_grid, axis_grid))
}

/// The values of one pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pixel {
    pub height: f32,
    pub depth: f32,
    pub water: f32,
    pub dir: [f32; 2],
    pub plain: f32,
    pub oxbow: f32,
}

/// Floodplain level, valley-floor half-width and distance at `p`, blended over every axis
/// segment that is nearly as close as the nearest one (`dmin`).
///
/// Taking the values of the nearest segment alone leaves a seam on the inner side of each bend,
/// where the nearest segment jumps to another part of the axis. A soft minimum over the near
/// segments makes the three values continuous: a segment's weight falls from 1 at `dmin` to 0
/// at `dmin + band`, and the band grows with the distance from the axis.
fn axis_blend(st: &RiverState, ag: &SegmentGrid, p: DVec2, dmin: f64) -> (f64, f64, f64) {
    let band = (0.5 * dmin + 1.0).min((ag.max_dist() - dmin).max(1e-3));
    let (mut sw, mut sp, mut sf, mut sd) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for n in ag.within(p, dmin + band) {
        let Some(axis) = st.axes.get(n.line as usize) else {
            continue;
        };
        let u = (1.0 - (n.dist - dmin) / band).clamp(0.0, 1.0);
        let w = u * u * (3.0 - 2.0 * u);
        if w <= 0.0 {
            continue;
        }
        let i = n.segment as usize;
        sw += w;
        sp += w * lerp_at(&axis.plain, i, n.t) as f64;
        sf += w * lerp_at(&axis.floor, i, n.t) as f64;
        sd += w * n.dist;
    }
    if sw <= 0.0 {
        return (0.0, 0.0, f64::INFINITY);
    }
    (sp / sw, sf / sw, sd / sw)
}

/// The river at world point `p` over terrain `h0` (pure: the same in every tile).
pub fn pixel(st: &RiverState, s: &Settings, p: DVec2, h0: f32, hardness: f32) -> Pixel {
    let none = Pixel {
        height: h0,
        ..Pixel::default()
    };
    let (Some(ag), Some(lg)) = (&st.axis_grid, &st.line_grid) else {
        return none;
    };
    let lake = st.lakes.as_ref().map_or(f32::NAN, |f| {
        let [ix, iy] = f.region.world_px();
        f.get_clamped(
            (p.x / f.region.px).floor() as i64 - ix,
            (p.y / f.region.px).floor() as i64 - iy,
            0,
        )
    });
    let in_lake = h0 < lake;
    let lake_pixel = |height: f32| {
        let depth = lake - height;
        Pixel {
            height,
            depth,
            water: fmath::saturate(depth / WATER_MASK_DEPTH),
            ..Pixel::default()
        }
    };
    let Some(na) = ag.nearest(p) else {
        return if in_lake { lake_pixel(h0) } else { none };
    };
    if st.axes.get(na.line as usize).is_none() {
        return none;
    }
    let (plain, floor, dist) = axis_blend(st, ag, p, na.dist);
    let h = h0 as f64;
    let wf = 1.0 - fmath::smoothstep(floor as f32, (floor + s.valley) as f32, dist as f32);
    let plain_mask = wf;
    let wf = wf as f64 * (1.0 - 0.75 * hardness.clamp(0.0, 1.0) as f64);
    let ground = if s.max_cut > 0.0 {
        // Only ground that is near the level of the river becomes flat. The rest keeps its form.
        let x = h - plain;
        let near = 1.0
            - fmath::smoothstep(
                (0.5 * s.bank) as f32,
                (2.0 * s.bank + 0.01) as f32,
                x.abs() as f32,
            ) as f64;
        h - 0.7 * x * wf * near
    } else {
        h + (plain - h) * wf
    };
    let ground = if in_lake { h } else { ground };
    let near_line = lg.nearest(p);
    if in_lake && near_line.is_none_or(|n| n.dist >= s.half()) {
        return lake_pixel(h0);
    }
    let Some(n) = near_line else {
        return Pixel {
            height: ground as f32,
            plain: plain_mask,
            ..Pixel::default()
        };
    };
    let Some(line) = st.lines.get(n.line as usize) else {
        return none;
    };
    let i = n.segment as usize;
    let plain = if line.plain.is_empty() {
        plain
    } else {
        lerp_at(&line.plain, i, n.t) as f64
    };
    let gentle = s.max_cut > 0.0;
    let (wl, depth) = if line.oxbow {
        (plain - 1.25 * s.bank, s.depth * OXBOW_DEPTH)
    } else {
        let wl = plain - s.bank;
        // at the coast the bank goes down to the sea
        (if gentle { wl.max(plain.min(s.sea)) } else { wl }, s.depth)
    };
    let half = s.half();
    let d = n.dist;
    let y = n.side * d;
    let out = if d < half {
        // Parabolic bed, deepest point shifted to the outer bank (right of a left bend).
        let bend = lerp_at(&line.bend, i, n.t) as f64;
        let c = -s.asymmetry * MAX_SHIFT * half * (bend * 1.5).clamp(-1.0, 1.0);
        let u = if y >= c {
            (y - c) / (half - c)
        } else {
            (c - y) / (half + c)
        };
        let u = u.clamp(0.0, 1.0);
        wl - depth * (1.0 - u * u)
    } else {
        // Bank: from the water line up to the ground around.
        let t = fmath::smoothstep(half as f32, s.bank_edge() as f32, d as f32) as f64;
        // The walls of a cut take away as much ground as the river at their foot, and less
        // with the distance. A natural valley wall keeps its form, because nothing is cut there.
        let ground = if line.cut.is_empty() {
            ground
        } else {
            let c = lerp_at(&line.cut, i, n.t) as f64 - WALL_SLOPE * (d - s.bank_edge()).max(0.0);
            ground.min((ground - c.max(0.0)).max(plain))
        };
        // The bank closes a pit beside the river, so the water stays in its bed.
        let ground = if gentle {
            let edge = s.bank_edge();
            let far = edge + s.width.min(s.max_cut / WALL_SLOPE);
            let fill = 1.0 - fmath::smoothstep(edge as f32, far as f32, d as f32) as f64;
            ground + (plain - ground).max(0.0) * fill
        } else {
            ground
        };
        let out = wl + (ground - wl) * t;
        if gentle && !line.cut.is_empty() {
            // a steep valley gets a steeper wall, not a deeper cut
            let river = lerp_at(&line.cut, i, n.t) as f64 + s.bank + s.depth;
            out.max(h - s.max_cut.max(river))
        } else {
            out
        }
    };
    if in_lake {
        return lake_pixel(out.min(h) as f32);
    }
    let depth_here = if gentle && d >= half {
        0.0
    } else {
        (wl - out).max(0.0)
    };
    let water = fmath::saturate(depth_here as f32 / WATER_MASK_DEPTH);
    let dir = if line.oxbow || water <= 0.0 {
        [0.0, 0.0]
    } else {
        let a = line.dir[i];
        let b = line.dir[(i + 1).min(line.dir.len() - 1)];
        let v = (a + (b - a) * n.t).normalize_or_zero();
        [v.x as f32 * water, v.y as f32 * water]
    };
    Pixel {
        height: out as f32,
        depth: depth_here as f32,
        water,
        dir,
        plain: plain_mask,
        oxbow: if line.oxbow { water } else { 0.0 },
    }
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let mut s = Settings::from_params(ctx.p())?;
    s.sea = f64::from(ctx.world().sea_level);
    let st = ctx
        .global::<RiverState>()
        .ok_or_else(|| NodeError::Contract("water.river_channel: no prepare state".into()))?;
    let h0 = height_on(input(ctx, "height")?, r);
    let hard = mask_on(ctx.field("hardness"), r, 0.0);
    let cancel = ctx.cancel_handle();
    let w = r.w as usize;
    let px = par_pixels(r, cancel.as_deref(), "water.river_channel", |x, y| {
        let i = y * w + x;
        let p = r.pixel_center(x as i64, y as i64);
        let hd = hard.as_ref().map_or(0.0, |v| v[i]);
        pixel(st, &s, p, h0[i], hd)
    })?;
    ctx.cancelled()?;
    let n = px.len();
    let col = |f: &dyn Fn(&Pixel) -> f32| -> Vec<f32> { px.iter().map(f).collect() };
    let height = col(&|q| q.height);
    let md = s.mask_depth;
    let wear: Vec<f32> = (0..n)
        .map(|i| fmath::saturate((h0[i] - height[i]) / md))
        .collect();
    let deposit: Vec<f32> = (0..n)
        .map(|i| fmath::saturate((height[i] - h0[i]) / md))
        .collect();
    let mut dir = Vec::with_capacity(n * 2);
    for q in &px {
        dir.extend_from_slice(&q.dir);
    }
    let water = Arc::new(field_of(FieldKind::Mask, r, col(&|q| q.water))?);
    let depth = Arc::new(field_of(FieldKind::Height, r, col(&|q| q.depth))?);
    let wear_f = Arc::new(field_of(FieldKind::Mask, r, wear)?);
    let dep_f = Arc::new(field_of(FieldKind::Mask, r, deposit)?);
    let masks = mask_set(
        ctx.masks("masks"),
        r,
        vec![
            ("water", water.clone()),
            ("water_depth", depth.clone()),
            ("fresh_water", water.clone()),
            ("wear", wear_f.clone()),
            ("deposit", dep_f.clone()),
        ],
    )?;
    let paths = st.paths.clone();
    ctx.set("height", field_of(FieldKind::Height, r, height)?);
    ctx.set("water_depth", depth);
    ctx.set("water", water);
    ctx.set(
        "direction",
        Field::from_vec(FieldKind::Vector2, r, 2, &dir)?,
    );
    ctx.set(
        "floodplain",
        field_of(FieldKind::Mask, r, col(&|q| q.plain))?,
    );
    ctx.set("oxbows", field_of(FieldKind::Mask, r, col(&|q| q.oxbow))?);
    ctx.set("wear", wear_f);
    ctx.set("deposit", dep_f);
    ctx.set("path", paths);
    ctx.set("masks", masks);
    Ok(())
}

/// River Channel.
pub struct RiverChannel;

impl Node for RiverChannel {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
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

    #[test]
    fn long_profile_is_monotone_and_never_above_the_terrain_minimum() {
        let t = vec![100.0, 90.0, 95.0, 80.0, 85.0, 70.0, 75.0, 60.0];
        let arc: Vec<f64> = (0..8).map(|i| i as f64 * 10.0).collect();
        for grade in [0.0, 0.5, 1.0] {
            let z = long_profile(&t, &arc, 0, grade);
            for w in z.windows(2) {
                assert!(w[1] <= w[0], "{z:?}");
            }
            let mut m = f64::INFINITY;
            for (a, b) in t.iter().zip(&z) {
                m = m.min(*a);
                assert!(*b <= m + 1e-9);
            }
        }
    }

    #[test]
    fn main_stem_of_a_tilted_valley_runs_downhill() {
        let r = Region::on_grid(10.0, 0, 0, 64, 64);
        // A V-shaped valley along x = 32, falling towards y = 0.
        let h: Vec<f32> = (0..64 * 64)
            .map(|i| {
                let (x, y) = ((i % 64) as f32, (i / 64) as f32);
                (x - 31.5).abs() * 2.0 + y * 0.5
            })
            .collect();
        let s = main_stem(&h, r).unwrap();
        assert!(s.len() > 10);
        assert!(s[0].y > s[s.len() - 1].y, "{:?} {:?}", s[0], s[s.len() - 1]);
        for q in &s {
            assert!((q.x - 320.0).abs() < 15.0, "{q:?}");
        }
    }
}
