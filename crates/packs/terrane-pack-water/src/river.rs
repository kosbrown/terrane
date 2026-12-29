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
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::ops::sdf::{Polyline, SegmentGrid};
use terrane_core::params::{ParamKind, ParamSpec, Params};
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
    .help("The river stays inside a band of this width around its start line. 0 has no limit."),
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
        InputSpec::new("masks", "Masks", PortKind::Masks).optional(),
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
        OutputSpec::new("masks", "Masks", PortKind::Masks),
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
    let grid = Grid::of(&r)?;
    let fl = priority_flood(h, grid, &Outlets::EDGES)?;
    let rc = d8(&fl.filled, grid, &Outlets::EDGES)?;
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
    let s = Settings::from_params(ctx.p())?;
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
    let starts = centrelines(ctx, &href, &s)?;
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
        let m = {
            let c = &*ctx;
            meander::migrate(
                start,
                &cfg,
                |q| match &hard {
                    Some(f) => {
                        1.0 - HARDNESS_RESISTANCE * sample_bilinear(f, q, 0).clamp(0.0, 1.0) as f64
                    }
                    None => 1.0,
                },
                |k| {
                    if k % PROGRESS_STEPS == 0 {
                        c.progress((done + k as f32) / total_steps);
                    }
                    c.cancelled()
                },
            )?
        };
        ctx.cancelled()?;
        let ds = (s.width * 0.5)
            .min(pr.px)
            .max(length(&m.centre) / MAX_LINE_SAMPLES);
        let pts = resample(&m.centre, ds);
        if pts.len() < 2 {
            continue;
        }
        let Some(valley) = Valley::of(start, &pts, &m.oxbows, &href, &s, world)? else {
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
                });
            }
        }
        lines.push(Line {
            dir: meander::tangents(&pts),
            bend: bend_of(&pts, s.width).iter().map(|v| *v as f32).collect(),
            points: pts,
            oxbow: false,
        });
        axes.push(valley.axis);
    }
    lines.extend(oxbows);
    let (line_grid, axis_grid) = segment_grids(&lines, &axes, &s)?;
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
    }))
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
        let plain = long_profile(&t, &arc, radius, s.grade);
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
        Some(SegmentGrid::new(&polys, s.bank_edge() + 1.0)?)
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
    let Some(na) = ag.nearest(p) else {
        return none;
    };
    if st.axes.get(na.line as usize).is_none() {
        return none;
    }
    let (plain, floor, dist) = axis_blend(st, ag, p, na.dist);
    let h = h0 as f64;
    let wf = 1.0 - fmath::smoothstep(floor as f32, (floor + s.valley) as f32, dist as f32);
    let plain_mask = wf;
    let wf = wf as f64 * (1.0 - 0.75 * hardness.clamp(0.0, 1.0) as f64);
    let ground = h + (plain - h) * wf;
    let Some(n) = lg.nearest(p) else {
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
    let (wl, depth) = if line.oxbow {
        (plain - 1.25 * s.bank, s.depth * OXBOW_DEPTH)
    } else {
        (plain - s.bank, s.depth)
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
        wl + (ground - wl) * t
    };
    let depth_here = (wl - out).max(0.0);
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
    let s = Settings::from_params(ctx.p())?;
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
    let water = field_of(FieldKind::Mask, r, col(&|q| q.water))?;
    let depth = field_of(FieldKind::Height, r, col(&|q| q.depth))?;
    let wear_f = field_of(FieldKind::Mask, r, wear)?;
    let dep_f = field_of(FieldKind::Mask, r, deposit)?;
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
