//! `compose.seamless_tile` (Seamless Tile): makes any field tile in x and y (plan 3.8, package
//! HL20).
//!
//! # Method
//!
//! The world is treated as a torus: the output at world pixel `(i, j)` depends only on
//! `(i mod n_x, j mod n_y)`, where `n_x` and `n_y` are the world's width and height in pixels.
//! So the output repeats exactly, also outside the world, and every request is a function of
//! the world pixel index alone (tile-invariant by construction).
//!
//! Four versions of the input are blended: `f00` the input, `f10` the input moved by half the
//! world in x (`f(i + n_x / 2, j)` with the index taken mod `n_x`), `f01` moved by half in y and
//! `f11` moved in both. A moved version has its own seam in the middle of the world and none at
//! the world edge. With weights `wx` (1 at the left and right edges, 0 in the middle) and `wy`
//! (1 at the bottom and top edges):
//!
//! `out = mix(mix(f00, f10, wx), mix(f01, f11, wx), wy)`
//!
//! At the left and right edges `wx` is 1, so the output there is built only from `f10` and
//! `f11`, which run on smoothly across the edge; in the middle `wx` is 0, so `f10`'s own seam
//! is never seen. The same holds in y. A weight falls from 1 to 0 inside a border band of
//! *Border Width* per cent of the world side; the outer [`PLATEAU_SHARE`] of the band keeps the
//! weight at exactly 1, so the first pixel at an edge carries nothing of the unmoved input.
//!
//! - **Cross-fade**: the weight falls smoothly across the whole band (a straight seam).
//! - **Best cut**: the seam follows a minimum-error cut through the band, after Efros and
//!   Freeman 2001 ("Image Quilting for Texture Synthesis and Transfer", SIGGRAPH): the squared
//!   difference of the two versions that meet there is summed into an error surface, and
//!   dynamic programming finds the path of least error along the edge (one position per row for
//!   the left and right cuts, one per column for the bottom and top cuts, moving at most one
//!   pixel per step). The path must close on itself because the edge wraps round; the closed
//!   path is found by running the search again with both ends fixed at the start and at the end
//!   of the free path and keeping the cheaper one (a common approximation of the circular
//!   shortest path). The weight falls from 1 to 0 across the cut over *Feather*.
//!
//! # Locality
//!
//! Global. `prepare` finds the four cuts at the simulation resolution S (Cross-fade: straight
//! cuts in the middle of the band); the state holds them as distances in metres from the world
//! edge, one per S row or column. `eval` (every level and tile) reads the input at the four
//! moved places of every pixel (declared in `input_regions`: the request mapped onto the world
//! torus, at most four intervals per axis), interpolates the cut positions periodically and
//! blends. Detail of the cut below one S pixel is lost (plan risk 41); the blend itself works at
//! full resolution.

use crate::common::{Cancel, fetch_opt, number};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, InputRequest, Node, SimState};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::{PX_RATIO_EPS, Region};
use terrane_core::spec::{
    Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, framework::SIM_RES,
};
use terrane_core::world::WorldInfo;

/// Mode ids and labels (labels: docs/names.md, "Seamless Tile modes").
const MODES: &[(&str, &str)] = &[("cross_fade", "Cross-fade"), ("best_cut", "Best cut")];

const BEST_CUT: Cond = Cond::Is {
    param: "mode",
    value: CondValue::Enum("best_cut"),
};

/// The field ports: every connected one is tiled with the same weights.
pub const PORTS: [(&str, FieldKind); 4] = [
    ("height", FieldKind::Height),
    ("mask", FieldKind::Mask),
    ("scalar", FieldKind::Scalar),
    ("color", FieldKind::Color),
];

/// Share of the border band, at the world edge, in which the moved versions alone are used
/// (weight exactly 1): the pixel next to an edge then holds nothing of the unmoved input, whose
/// values jump across the edge.
pub const PLATEAU_SHARE: f64 = 0.05;

/// Largest border band in per cent of the world side: two bands must leave the middle of the
/// world (where the moved versions have their own seam) untouched.
pub const MAX_BORDER_PERCENT: f64 = 45.0;

/// Per cent to share.
const PERCENT: f64 = 100.0;

/// Rule 4 bound (RMS of the half resolution against the full one, box-filtered, of the range):
/// the default of the local nodes (contract 5). At one S the cuts are the same at every request
/// resolution.
const COHERENCE_RMS: f32 = 0.02;

/// Largest simulation resolution: the cut search is linear in the band area, so S is cheap; a
/// finer S than this adds nothing a feather of a few metres would show.
const MAX_SIM_RES: u32 = 4096;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: MODES,
            default: "best_cut",
        },
    )
    .ui(UiHint::Dropdown)
    .help(
        "Cross-fade blends the field with a copy moved by half the world across a band at every \
         edge. Best cut joins the two along the path where they differ least, so the join is \
         hard to see; the feather softens it.",
    ),
    number(
        "border",
        "Border Width (%)",
        (2.0, MAX_BORDER_PERCENT),
        (10.0, 30.0),
        20.0,
    )
    .help(
        "Width of the band at every edge in which the field is changed, in per cent of the \
         world width (left and right) or height (bottom and top). Wider bands hide the join \
         better but change more of the field.",
    ),
    number("feather", "Feather (%)", (2.0, 45.0), (5.0, 30.0), 15.0)
        .visible_when(BEST_CUT)
        .help(
            "Half the width of the soft join across the cut, in per cent of the border width. \
             Small values give a sharp join along the cut.",
        ),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: MAX_SIM_RES as i64,
            default: 0,
        },
    )
    .help(
        "Grid size across the world on which the cut is found. 0 uses the project setting. \
         The blend itself works at full resolution.",
    ),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes a field tile: the result repeats in x and y without a seam, so copies of it \
           can be laid side by side. Near every edge the field is replaced by a copy moved by \
           half the world, joined either by a cross-fade or along the path where the two differ \
           least (Best cut). Connect a height, a mask, a scalar map or a colour map; all are \
           tiled with the same join, which is found on the height (or the first connected \
           field).",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
        InputSpec::new("scalar", "Scalar", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("scalar", "Scalar", PortKind::Scalar),
        OutputSpec::new("color", "Color", PortKind::Color),
    ],
    locality: Locality::Global {
        base_res: 256,
        default_res: 1024,
        max_res: MAX_SIM_RES,
    },
    primary: Some(("height", "height")),
    // Four reads and two smoothsteps per pixel and channel; `prepare` at S = 1024 is a few ms.
    cost: NodeCost {
        ns_per_px: 12.0,
        mem_layers: 5,
    },
    ..NodeSpec::new("compose.seamless_tile", "Seamless Tile", "Compose")
};

// ---- settings --------------------------------------------------------------------------------

/// How the moved and the unmoved field are joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    CrossFade,
    BestCut,
}

/// The settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    /// Border band as a share of the world side.
    pub border: f64,
    /// Feather half-width as a share of the border band (Best cut).
    pub feather: f64,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let mode = match p.choice("mode")? {
            "cross_fade" => Mode::CrossFade,
            "best_cut" => Mode::BestCut,
            other => {
                return Err(NodeError::bad_param(
                    "mode",
                    format!("Seamless Tile: unknown mode `{other}`"),
                ));
            }
        };
        let border = share_param(p, "border", MAX_BORDER_PERCENT)?;
        let feather = share_param(p, "feather", MAX_BORDER_PERCENT)?;
        Ok(Settings {
            mode,
            border,
            feather,
        })
    }

    /// The band of one axis whose world side is `side_m` metres.
    pub fn band(&self, side_m: f64) -> Band {
        let width = self.border * side_m;
        let plateau = PLATEAU_SHARE * width;
        let feather = match self.mode {
            // Cross-fade: one smooth fall from the plateau to the inner edge of the band.
            Mode::CrossFade => 0.5 * (width - plateau),
            // Best cut: the cut keeps one feather away from the plateau and from the inner edge.
            Mode::BestCut => (self.feather * width).min(0.5 * (width - plateau)),
        };
        Band {
            near: plateau + feather,
            far: width - feather,
            feather,
        }
    }
}

/// A per-cent parameter `id` as a share, checked to lie in (0, `max_percent`].
fn share_param(p: &Params, id: &str, max_percent: f64) -> Result<f64, NodeError> {
    let v = p.float(id)?;
    if !(v.is_finite() && v > 0.0 && v <= max_percent) {
        return Err(NodeError::bad_param(
            id,
            format!("Seamless Tile: `{id}` must lie above 0 and at most {max_percent} %, got {v}"),
        ));
    }
    Ok(v / PERCENT)
}

/// Where the cut of one edge may lie, in metres from the world edge, and the feather half-width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    /// Nearest cut position (plateau plus one feather).
    pub near: f64,
    /// Farthest cut position (band width less one feather).
    pub far: f64,
    /// Half-width of the soft join across the cut.
    pub feather: f64,
}

impl Band {
    /// The straight cut of Cross-fade: the middle of the allowed range.
    pub fn middle(&self) -> f64 {
        0.5 * (self.near + self.far)
    }
}

// ---- the world torus ---------------------------------------------------------------------------

/// One axis of the world on a pixel grid: world pixel `start` is the first pixel of the world,
/// and the world is `n` pixels long; indices wrap with period `n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    pub start: i64,
    pub n: i64,
}

impl Axis {
    /// The axis of a world from `min_m` over `size_m` metres on a grid of `px` metres
    /// (the same rounding as `WorldInfo::grid_region`).
    pub fn new(min_m: f64, size_m: f64, px: f64) -> Self {
        Axis {
            start: (min_m / px + PX_RATIO_EPS).floor() as i64,
            n: (size_m / px).round().max(1.0) as i64,
        }
    }

    /// The x and y axes of `world` at pixel size `px`.
    pub fn of_world(world: &WorldInfo, px: f64) -> [Axis; 2] {
        let r = world.rect;
        let size = r.size();
        [
            Axis::new(r.min.x, size.x, px),
            Axis::new(r.min.y, size.y, px),
        ]
    }

    /// The position of world pixel `i` in the world, `0..n`.
    #[inline]
    pub fn wrap(&self, i: i64) -> i64 {
        (i - self.start).rem_euclid(self.n)
    }

    /// The moved version's shift: half the world, in pixels.
    #[inline]
    pub fn half(&self) -> i64 {
        self.n / 2
    }

    /// The intervals `[lo, hi)` of wrapped positions that `len` pixels from world pixel `first`
    /// read, unmoved and moved by half the world: sorted, merged, at most four.
    pub fn read_intervals(&self, first: i64, len: i64) -> Vec<(i64, i64)> {
        let mut parts = Vec::with_capacity(4);
        for shift in [0, self.half()] {
            if len >= self.n {
                parts.push((0, self.n));
                continue;
            }
            let lo = self.wrap(first + shift);
            if lo + len <= self.n {
                parts.push((lo, lo + len));
            } else {
                parts.push((lo, self.n));
                parts.push((0, lo + len - self.n));
            }
        }
        merge_intervals(parts)
    }
}

/// Sorts and merges touching or overlapping intervals.
fn merge_intervals(mut parts: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    parts.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(parts.len());
    for (lo, hi) in parts {
        match out.last_mut() {
            Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

/// The input regions a request on `out` reads: every pair of an x and a y interval.
pub fn read_regions(out: &Region, world: &WorldInfo) -> Vec<Region> {
    let [ax, ay] = Axis::of_world(world, out.px);
    let [ix, iy] = out.world_px();
    let xs = ax.read_intervals(ix, i64::from(out.w));
    let ys = ay.read_intervals(iy, i64::from(out.h));
    let mut v = Vec::with_capacity(xs.len() * ys.len());
    for &(y0, y1) in &ys {
        for &(x0, x1) in &xs {
            v.push(Region::on_grid(
                out.px,
                ax.start + x0,
                ay.start + y0,
                (x1 - x0) as u32,
                (y1 - y0) as u32,
            ));
        }
    }
    v
}

// ---- prepare: the cuts -------------------------------------------------------------------------

/// The `prepare` result: the cut of every edge in metres from that edge, one value per S row
/// (left, right) or S column (bottom, top), and the feather half-widths.
#[derive(Clone, Debug, PartialEq)]
pub struct CutState {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub bottom: Vec<f32>,
    pub top: Vec<f32>,
    pub feather_x: f32,
    pub feather_y: f32,
}

impl SimState for CutState {
    fn bytes(&self) -> u64 {
        let n = self.left.len() + self.right.len() + self.bottom.len() + self.top.len();
        (n * std::mem::size_of::<f32>()) as u64
    }
}

/// The world at S as one dense value per pixel (`w * h`, row 0 south), read on the torus.
pub struct TorusGrid {
    pub w: usize,
    pub h: usize,
    pub values: Vec<f32>,
}

impl TorusGrid {
    /// The world part of `f` (the mean of its channels), on the world axes at `f`'s pixel size.
    pub fn from_field(f: &Field, world: &WorldInfo) -> Result<Self, NodeError> {
        let [ax, ay] = Axis::of_world(world, f.region.px);
        let [fx, fy] = f.region.world_px();
        let (dx, dy) = (ax.start - fx, ay.start - fy);
        let fits = dx >= 0
            && dy >= 0
            && dx + ax.n <= i64::from(f.region.w)
            && dy + ay.n <= i64::from(f.region.h);
        if !fits {
            return Err(NodeError::Contract(
                "compose.seamless_tile: the prepare input does not cover the world".into(),
            ));
        }
        let c = f.channels.max(1) as usize;
        let (w, h) = (ax.n as usize, ay.n as usize);
        let mut values = Vec::with_capacity(w * h);
        for y in 0..h {
            let row = f.row((dy as usize + y) as u32);
            for x in 0..w {
                let px = &row[(dx as usize + x) * c..(dx as usize + x + 1) * c];
                values.push(px.iter().sum::<f32>() / c as f32);
            }
        }
        Ok(TorusGrid { w, h, values })
    }

    /// The value at `(x, y)` with both indices taken mod the grid size.
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.values[(y % self.h) * self.w + (x % self.w)]
    }

    /// The four versions `[f00, f10, f01, f11]` at `(x, y)`.
    #[inline]
    fn versions(&self, x: usize, y: usize) -> [f32; 4] {
        let (hx, hy) = (self.w / 2, self.h / 2);
        [
            self.at(x, y),
            self.at(x + hx, y),
            self.at(x, y + hy),
            self.at(x + hx, y + hy),
        ]
    }
}

/// The edges of the world, each with its cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Left,
    Right,
    Bottom,
    Top,
}

impl Edge {
    /// The squared difference of the two versions that meet across this edge's cut at grid
    /// position `(x, y)`: unmoved against moved in x for the left and right edges (in both
    /// rows of the y blend), in y for the bottom and top edges.
    fn error(self, g: &TorusGrid, x: usize, y: usize) -> f64 {
        let [f00, f10, f01, f11] = g.versions(x, y).map(f64::from);
        match self {
            Edge::Left | Edge::Right => (f00 - f10) * (f00 - f10) + (f01 - f11) * (f01 - f11),
            Edge::Bottom | Edge::Top => (f00 - f01) * (f00 - f01) + (f10 - f11) * (f10 - f11),
        }
    }

    /// The grid position of the cut candidate `k` pixels from this edge at step `t` along it.
    fn cell(self, g: &TorusGrid, t: usize, k: usize) -> (usize, usize) {
        match self {
            Edge::Left => (k, t),
            Edge::Right => (g.w - 1 - k, t),
            Edge::Bottom => (t, k),
            Edge::Top => (t, g.h - 1 - k),
        }
    }

    /// Steps along the edge, and the grid length across it.
    fn lengths(self, g: &TorusGrid) -> (usize, usize) {
        match self {
            Edge::Left | Edge::Right => (g.h, g.w),
            Edge::Bottom | Edge::Top => (g.w, g.h),
        }
    }
}

/// Finds the cuts of every edge on `grid` (S pixels of `px` metres).
pub fn find_cuts(
    settings: &Settings,
    grid: Option<&TorusGrid>,
    world: &WorldInfo,
    px: f64,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<CutState, NodeError> {
    let size = world.rect.size();
    let (band_x, band_y) = (settings.band(size.x), settings.band(size.y));
    let [ax, ay] = Axis::of_world(world, px);
    let (nx, ny) = (ax.n as usize, ay.n as usize);
    let mut cut = |edge: Edge, band: &Band, steps: usize| -> Result<Vec<f32>, NodeError> {
        cancelled()?;
        Ok(match (settings.mode, grid) {
            (Mode::BestCut, Some(g)) => best_cut(edge, g, band, px),
            _ => vec![band.middle() as f32; steps],
        })
    };
    Ok(CutState {
        left: cut(Edge::Left, &band_x, ny)?,
        right: cut(Edge::Right, &band_x, ny)?,
        bottom: cut(Edge::Bottom, &band_y, nx)?,
        top: cut(Edge::Top, &band_y, nx)?,
        feather_x: band_x.feather as f32,
        feather_y: band_y.feather as f32,
    })
}

/// The minimum-error cut of `edge` within `band` on `g` (pixels of `px` metres), as distances
/// in metres from the edge, one per step along the edge.
fn best_cut(edge: Edge, g: &TorusGrid, band: &Band, px: f64) -> Vec<f32> {
    let (steps, across) = edge.lengths(g);
    // Candidate k sits at the pixel centre (k + 0.5) px from the edge.
    let first = ((band.near / px - 0.5).ceil().max(0.0) as usize).min(across / 2);
    let last = ((band.far / px - 0.5).floor().max(0.0) as usize).min(across / 2);
    if last <= first {
        return vec![band.middle() as f32; steps];
    }
    let kc = last - first + 1;
    let mut cost = vec![0.0f64; steps * kc];
    for t in 0..steps {
        for k in 0..kc {
            let (x, y) = edge.cell(g, t, first + k);
            cost[t * kc + k] = edge.error(g, x, y);
        }
    }
    closed_min_path(&cost, steps, kc)
        .into_iter()
        .map(|k| ((first + k) as f64 + 0.5) * px)
        .map(|d| d.clamp(band.near, band.far) as f32)
        .collect()
}

/// The path of least summed cost through `cost` (`steps` rows of `kc` candidates), moving at
/// most one candidate per step, that ends where it starts (so it closes round the wrapping
/// edge). Approximation of the circular shortest path: the free path's two ends are tried as
/// the fixed start and end; the cheaper closed path wins (the first on a tie).
pub fn closed_min_path(cost: &[f64], steps: usize, kc: usize) -> Vec<usize> {
    let (_, free) = min_path(cost, steps, kc, None);
    let ends = [free[0], free[steps - 1]];
    let mut best: Option<(f64, Vec<usize>)> = None;
    for end in ends {
        let (total, path) = min_path(cost, steps, kc, Some(end));
        if best.as_ref().is_none_or(|(b, _)| total < *b) {
            best = Some((total, path));
        }
    }
    best.map_or(free, |(_, p)| p)
}

/// Dynamic programming over `cost` (Efros and Freeman 2001): the least summed cost of a path
/// with steps of at most one candidate, and the path. With `fixed = Some(k)` the path starts
/// and ends at `k`. Ties prefer a straight step, then the lower candidate.
fn min_path(cost: &[f64], steps: usize, kc: usize, fixed: Option<usize>) -> (f64, Vec<usize>) {
    let mut acc: Vec<f64> = cost[..kc]
        .iter()
        .enumerate()
        .map(|(k, c)| match fixed {
            Some(f) if f != k => f64::INFINITY,
            _ => *c,
        })
        .collect();
    // from[t * kc + k]: the candidate of step t - 1 the best path to (t, k) came from.
    let mut from = vec![0usize; steps * kc];
    let mut next = vec![0.0f64; kc];
    for t in 1..steps {
        for k in 0..kc {
            let mut best = (acc[k], k);
            for j in [k.wrapping_sub(1), k + 1] {
                if j < kc && acc[j] < best.0 {
                    best = (acc[j], j);
                }
            }
            next[k] = best.0 + cost[t * kc + k];
            from[t * kc + k] = best.1;
        }
        std::mem::swap(&mut acc, &mut next);
    }
    let end = match fixed {
        Some(f) => f,
        None => (0..kc).fold(0, |b, k| if acc[k] < acc[b] { k } else { b }),
    };
    let mut path = vec![0usize; steps];
    path[steps - 1] = end;
    for t in (1..steps).rev() {
        path[t - 1] = from[t * kc + path[t]];
    }
    (acc[end], path)
}

// ---- eval: the blend ---------------------------------------------------------------------------

/// The cut of one edge at the wrapped position `pos` (`0..n`) of a world `n` pixels long:
/// periodic linear interpolation between the S samples.
#[inline]
fn cut_at(cut: &[f32], pos: i64, n: i64) -> f32 {
    let len = cut.len();
    let s = (pos as f64 + 0.5) / n as f64 * len as f64 - 0.5;
    let base = s.floor();
    let t = (s - base) as f32;
    let i0 = (base as i64).rem_euclid(len as i64) as usize;
    let i1 = (i0 + 1) % len;
    cut[i0] + (cut[i1] - cut[i0]) * t
}

/// The weight of the moved version at a pixel `near` metres from one edge and `far` metres from
/// the opposite one, with the cuts `cut_near` and `cut_far` of those edges.
#[inline]
fn edge_weight(near: f32, far: f32, cut_near: f32, cut_far: f32, feather: f32) -> f32 {
    let w = |d: f32, c: f32| 1.0 - fmath::smoothstep(c - feather, c + feather, d);
    w(near, cut_near).max(w(far, cut_far))
}

/// The cut positions and the source lookups along one axis of a request.
struct AxisPlan {
    /// Distance in metres from the low and the high world edge, per request pixel.
    near: Vec<f32>,
    far: Vec<f32>,
    /// The cuts across this axis that the other axis' weight uses at each request pixel
    /// (low and high edge).
    cut_low: Vec<f32>,
    cut_high: Vec<f32>,
    /// (read interval, offset in it) of the unmoved and the moved source, per request pixel.
    src: [Vec<Lookup>; 2],
}

impl AxisPlan {
    /// `len` pixels from world pixel `first` on `axis`, reading `intervals`; `cuts` are the
    /// cuts of the two edges across this axis.
    fn new(
        axis: &Axis,
        px: f64,
        first: i64,
        len: usize,
        intervals: &[(i64, i64)],
        cuts: [&[f32]; 2],
    ) -> Result<Self, NodeError> {
        let mut p = AxisPlan {
            near: Vec::with_capacity(len),
            far: Vec::with_capacity(len),
            cut_low: Vec::with_capacity(len),
            cut_high: Vec::with_capacity(len),
            src: [Vec::with_capacity(len), Vec::with_capacity(len)],
        };
        for i in 0..len {
            let pos = axis.wrap(first + i as i64);
            p.near.push(((pos as f64 + 0.5) * px) as f32);
            p.far.push((((axis.n - pos) as f64 - 0.5) * px) as f32);
            p.cut_low.push(cut_at(cuts[0], pos, axis.n));
            p.cut_high.push(cut_at(cuts[1], pos, axis.n));
            for (s, shift) in [0, axis.half()].into_iter().enumerate() {
                p.src[s].push(locate(intervals, (pos + shift).rem_euclid(axis.n))?);
            }
        }
        Ok(p)
    }
}

/// The interval that holds wrapped position `pos`, and the offset in it.
fn locate(intervals: &[(i64, i64)], pos: i64) -> Result<Lookup, NodeError> {
    intervals
        .iter()
        .position(|&(lo, hi)| pos >= lo && pos < hi)
        .map(|k| (k, (pos - intervals[k].0) as usize))
        .ok_or_else(|| {
            NodeError::Contract(format!(
                "compose.seamless_tile: position {pos} outside the read intervals"
            ))
        })
}

/// A source lookup along one axis: (read interval, offset in it).
type Lookup = (usize, usize);

/// The fields of one port on every read region, `[y interval][x interval]`.
struct Sources {
    fields: Vec<Vec<Arc<Field>>>,
    channels: u8,
    unit: Unit,
}

impl Sources {
    /// The value of channel `c` at the (x, y) lookups.
    #[inline]
    fn at(&self, (kx, ox): Lookup, (ky, oy): Lookup, c: usize) -> f32 {
        let f = &self.fields[ky][kx];
        f.data()[(oy * f.region.w as usize + ox) * self.channels as usize + c]
    }

    /// Channel `c` of `mix(mix(f00, f10, wx), mix(f01, f11, wx), wy)` with the versions read at
    /// the unmoved (`x0`, `y0`) and moved (`x1`, `y1`) lookups. Where both weights are 0 the
    /// moved versions are not read (the middle of the world keeps the input as it is).
    #[inline]
    fn mix(&self, [x0, x1]: [Lookup; 2], [y0, y1]: [Lookup; 2], wx: f32, wy: f32, c: usize) -> f32 {
        let f00 = self.at(x0, y0, c);
        if wx == 0.0 && wy == 0.0 {
            return f00;
        }
        let low = f00 + (self.at(x1, y0, c) - f00) * wx;
        let f01 = self.at(x0, y1, c);
        let high = f01 + (self.at(x1, y1, c) - f01) * wx;
        low + (high - low) * wy
    }
}

/// The fields of input `id` on `regions` (`nx` per y interval), `None` when not connected.
fn fetch_sources(
    ctx: &EvalCtx,
    id: &str,
    regions: &[Region],
    nx: usize,
) -> Result<Option<Sources>, NodeError> {
    let mut flat = Vec::with_capacity(regions.len());
    for r in regions {
        match fetch_opt(ctx, id, *r)? {
            Some(f) => flat.push(f),
            None => return Ok(None),
        }
    }
    let channels = flat[0].channels;
    let unit = flat[0].unit;
    if flat.iter().any(|f| f.channels != channels) {
        return Err(NodeError::Contract(format!(
            "compose.seamless_tile: input `{id}` has fields of different channel counts"
        )));
    }
    let fields = flat.chunks(nx).map(<[Arc<Field>]>::to_vec).collect();
    Ok(Some(Sources {
        fields,
        channels,
        unit,
    }))
}

/// The tiled field of `kind` on `out` from `src` with the per-axis plans.
fn blend(
    kind: FieldKind,
    out: Region,
    src: &Sources,
    plans: &[AxisPlan; 2],
    state: &CutState,
    cancel: &Cancel,
) -> Field {
    let mut f = Field::with_channels(kind, out, src.channels).with_unit(src.unit);
    let w = out.w as usize;
    let c = src.channels as usize;
    let [px_plan, py_plan] = plans;
    par::for_rows_mut(&mut f, |rows, vals| {
        if cancel.is_set() {
            return;
        }
        for (j, y) in rows.enumerate() {
            let y = y as usize;
            let wx_row: Vec<f32> = (0..w)
                .map(|x| {
                    edge_weight(
                        px_plan.near[x],
                        px_plan.far[x],
                        py_plan.cut_low[y],
                        py_plan.cut_high[y],
                        state.feather_x,
                    )
                })
                .collect();
            let sy = [py_plan.src[0][y], py_plan.src[1][y]];
            for x in 0..w {
                let wx = wx_row[x];
                let wy = edge_weight(
                    py_plan.near[y],
                    py_plan.far[y],
                    px_plan.cut_low[x],
                    px_plan.cut_high[x],
                    state.feather_y,
                );
                let sx = [px_plan.src[0][x], px_plan.src[1][x]];
                for ch in 0..c {
                    vals[(j * w + x) * c + ch] = src.mix(sx, sy, wx, wy, ch);
                }
            }
        }
    });
    f
}

// ---- the node ----------------------------------------------------------------------------------

/// [`SeamlessTile`]'s `prepare` with `settings`: the cuts, found on the height (or the first
/// connected field) at S. With nothing connected the cuts are straight.
pub fn prepare_with(ctx: &mut PrepareCtx, settings: &Settings) -> Result<GlobalState, NodeError> {
    let world = ctx.world().clone();
    let source = PORTS.iter().find_map(|(id, _)| ctx.field(id));
    let grid = match source {
        Some(f) => Some(TorusGrid::from_field(f, &world)?),
        None => None,
    };
    let px = source.map_or_else(|| world.px_for_res(1), |f| f.region.px);
    let state = find_cuts(settings, grid.as_ref(), &world, px, || ctx.cancelled())?;
    Ok(GlobalState::new(state))
}

/// The Seamless Tile node.
pub struct SeamlessTile;

impl Node for SeamlessTile {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            coherence_rms: Some(COHERENCE_RMS),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn input_regions(&self, _p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        let regions = read_regions(&out, w);
        InputPlan::Explicit(
            PORTS
                .iter()
                .flat_map(|(id, _)| {
                    regions.iter().map(|r| InputRequest {
                        input: id,
                        region: *r,
                        lod: 0,
                    })
                })
                .collect(),
        )
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let settings = Settings::from_params(ctx.p())?;
        prepare_with(ctx, &settings)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let out = ctx.region();
        let state = ctx
            .global::<CutState>()
            .ok_or_else(|| NodeError::Contract("compose.seamless_tile: no prepare state".into()))?
            .clone();
        let [ax, ay] = Axis::of_world(ctx.world(), out.px);
        let [ix, iy] = out.world_px();
        let xs = ax.read_intervals(ix, i64::from(out.w));
        let ys = ay.read_intervals(iy, i64::from(out.h));
        let plans = [
            AxisPlan::new(
                &ax,
                out.px,
                ix,
                out.w as usize,
                &xs,
                [&state.bottom, &state.top],
            )?,
            AxisPlan::new(
                &ay,
                out.px,
                iy,
                out.h as usize,
                &ys,
                [&state.left, &state.right],
            )?,
        ];
        let regions = read_regions(&out, ctx.world());
        let cancel = Cancel::of(ctx);
        for (id, kind) in PORTS {
            ctx.cancelled()?;
            let f = match fetch_sources(ctx, id, &regions, xs.len())? {
                Some(src) => blend(kind, out, &src, &plans, &state, &cancel),
                None => Field::new(kind, out),
            };
            ctx.set(id, f);
        }
        ctx.cancelled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;

    const WORLD: f64 = 1024.0;

    fn world() -> WorldInfo {
        let mut w = WorldInfo::default();
        w.rect.max = glam::DVec2::splat(WORLD);
        w
    }

    fn params(mode: &str) -> Params {
        let mut p = Params::defaults(PARAMS);
        p.set("mode", terrane_core::params::ParamValue::Enum(mode.into()));
        p
    }

    /// A smooth field that does not tile: a slope plus waves.
    fn ramp(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            (p.x * 0.3 + p.y * 0.1) as f32 + 40.0 * fmath::sin((p.x * 0.02) as f32)
        })
    }

    fn never() -> Result<(), NodeError> {
        Ok(())
    }

    /// Runs prepare at `s` and eval on `out` with a ramp on the height input.
    fn run(mode: &str, s: u32, out: Region) -> Field {
        let w = world();
        let p = params(mode);
        let settings = Settings::from_params(&p).unwrap();
        let sim = w.grid_region(s);
        let grid = TorusGrid::from_field(&ramp(sim), &w).unwrap();
        let state = find_cuts(&settings, Some(&grid), &w, sim.px, never).unwrap();
        let source = w.grid_region((WORLD / out.px).round() as u32);
        let mut b = MemBackend::new(&SPEC, out)
            .with_world(w.clone())
            .with_params(&p)
            .unwrap()
            .global(GlobalState::new(state))
            .fetch_source("height", ramp(source))
            .declare_plan(&SeamlessTile);
        b.run(&SeamlessTile).unwrap();
        b.output_field("height").unwrap().as_ref().clone()
    }

    #[test]
    fn intervals_wrap_and_merge() {
        let a = Axis { start: 0, n: 100 };
        assert_eq!(a.read_intervals(0, 100), vec![(0, 100)]);
        assert_eq!(a.read_intervals(10, 20), vec![(10, 30), (60, 80)]);
        assert_eq!(a.read_intervals(90, 20), vec![(0, 10), (40, 60), (90, 100)]);
        assert_eq!(a.read_intervals(-5, 10), vec![(0, 5), (45, 55), (95, 100)]);
        assert_eq!(a.wrap(-1), 99);
        assert_eq!(a.wrap(250), 50);
    }

    #[test]
    fn closed_path_follows_the_cheap_column_and_closes() {
        // Column 2 is cheap except at one row, where column 3 is.
        let (steps, kc) = (8, 5);
        let mut cost = vec![1.0; steps * kc];
        for t in 0..steps {
            cost[t * kc + 2] = 0.0;
        }
        cost[4 * kc + 2] = 5.0;
        cost[4 * kc + 3] = 0.0;
        let p = closed_min_path(&cost, steps, kc);
        assert_eq!(p, vec![2, 2, 2, 2, 3, 2, 2, 2]);
        assert_eq!(p[0], p[steps - 1]);
        assert!(p.windows(2).all(|w| w[0].abs_diff(w[1]) <= 1));
    }

    #[test]
    fn weight_is_one_at_the_edge_and_zero_inside() {
        let s = Settings::from_params(&params("cross_fade")).unwrap();
        let b = s.band(WORLD);
        let c = b.middle() as f32;
        let f = b.feather as f32;
        assert_eq!(edge_weight(0.5, 1000.0, c, c, f), 1.0);
        assert_eq!(edge_weight(1000.0, 0.5, c, c, f), 1.0);
        assert_eq!(edge_weight(512.0, 512.0, c, c, f), 0.0);
        assert!((b.far + b.feather - 0.2 * WORLD).abs() < 1e-9);
    }

    #[test]
    fn output_repeats_exactly_with_the_world_period() {
        for mode in ["cross_fade", "best_cut"] {
            // 64 px beyond the world on every side at 4 m pixels (world = 256 px).
            let out = Region::on_grid(4.0, -64, -64, 384, 384);
            let f = run(mode, 64, out);
            let n = 256usize;
            for y in 0..out.h as usize {
                for x in 0..out.w as usize - n {
                    let (a, b) = (
                        f.get(x as u32, y as u32, 0),
                        f.get((x + n) as u32, y as u32, 0),
                    );
                    assert_eq!(a, b, "{mode} x {x} y {y}");
                }
            }
            for y in 0..out.h as usize - n {
                assert_eq!(f.row(y as u32), f.row((y + n) as u32), "{mode} row {y}");
            }
        }
    }

    #[test]
    fn the_seam_step_is_no_larger_than_an_inner_step() {
        for mode in ["cross_fade", "best_cut"] {
            let out = Region::on_grid(4.0, 0, 0, 256, 256);
            let f = run(mode, 64, out);
            let step = |x0: u32, x1: u32| {
                (0..256)
                    .map(|y| (f.get(x0, y, 0).unwrap() - f.get(x1, y, 0).unwrap()).abs())
                    .fold(0.0f32, f32::max)
            };
            // Across the wrap (column 255 to column 0) against neighbours inside the world.
            let seam = step(255, 0);
            let inner = (1..255).map(|x| step(x - 1, x)).fold(0.0f32, f32::max);
            assert!(seam <= inner * 1.01, "{mode}: seam {seam} inner {inner}");
            // The input jumps by about 0.3 m/m x 1024 m there.
            assert!(seam < 20.0, "{mode}: seam {seam}");
        }
    }

    #[test]
    fn tiles_equal_the_whole() {
        let whole = Region::on_grid(4.0, -10, -10, 200, 200);
        let f = run("best_cut", 64, whole);
        let tile = Region::on_grid(4.0, 57, 33, 61, 77);
        let t = run("best_cut", 64, tile);
        assert!(f.crop(&tile).unwrap().bits_eq(&t));
    }

    #[test]
    fn declared_regions_cover_every_read() {
        let w = world();
        let out = Region::on_grid(2.0, 400, -30, 100, 90);
        let plan = plan_inputs(&SeamlessTile, &params("best_cut"), out, &w);
        let heights: Vec<_> = plan.iter().filter(|q| q.input == "height").collect();
        // x: [400, 500) and [144, 244); y wraps: [0, 60), [226, 256)... merged per axis.
        let read: u64 = heights.iter().map(|q| q.region.pixel_count()).sum();
        assert!(read <= 4 * out.pixel_count(), "{read}");
        assert!(heights.len() >= 4);
    }

    #[test]
    fn bad_params_are_errors() {
        let mut p = params("best_cut");
        p.set("border", terrane_core::params::ParamValue::Float(80.0));
        assert!(Settings::from_params(&p).is_err());
        let mut p = params("best_cut");
        p.set("mode", terrane_core::params::ParamValue::Enum("x".into()));
        assert!(Settings::from_params(&p).is_err());
    }

    /// Speed of the tile phase and of the cut search (timings for the handoff note, not checks):
    /// `cargo test -p terrane-pack-compose --release --lib seamless_tile_speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn seamless_tile_speed() {
        use std::time::Instant;
        use terrane_core::eval::threads::EvalPool;
        let pool = EvalPool::new("speed", 1, 0).unwrap();
        let w = world();
        let sim = w.grid_region(1024);
        let field = ramp(sim);
        let settings = Settings::from_params(&params("best_cut")).unwrap();
        let t = Instant::now();
        let grid = TorusGrid::from_field(&field, &w).unwrap();
        let state = find_cuts(&settings, Some(&grid), &w, sim.px, never).unwrap();
        println!(
            "prepare at S = 1024: {:.1} ms",
            t.elapsed().as_secs_f64() * 1e3
        );
        let out = Region::on_grid(1.0, 0, 0, 1024, 1024);
        let mut best = f64::MAX;
        for _ in 0..3 {
            let mut b = MemBackend::new(&SPEC, out)
                .with_world(w.clone())
                .with_params(&params("best_cut"))
                .unwrap()
                .global(GlobalState::new(state.clone()))
                .fetch_source("height", ramp(w.grid_region(1024)))
                .declare_plan(&SeamlessTile);
            let t = Instant::now();
            pool.install(|| b.run(&SeamlessTile).unwrap());
            best = best.min(t.elapsed().as_secs_f64());
        }
        println!(
            "eval, 1 thread: {:.1} ns/px",
            best * 1e9 / out.pixel_count() as f64
        );
    }
}
