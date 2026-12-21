//! `path.path_roughen`: makes drawn curves look natural. Vector.
//!
//! Two modes:
//!
//! - **Fractal**: recursive midpoint displacement of the polyline (A. Fournier, D. Fussell and
//!   L. Carpenter, "Computer rendering of stochastic models", CACM 25(6), 1982). The curve is
//!   first sampled at its knots and every `spacing` metres of arc length (a sample closer than a
//!   quarter spacing to a knot is dropped). Each of `levels` rounds puts a new point in the
//!   middle of every segment and moves it across the segment by
//!   `roughness^level x L x h`, `L` the length of the sample segment it descends from and `h`
//!   a hashed value in `[-1, 1)`. As the segments halve at every level, roughness 0.5 keeps the
//!   same jaggedness at every scale (the paper's `2^-H` with `H = 1`); less is smoother at the
//!   small scales, more is wilder. The new point starts from the input curve at the middle arc
//!   length (so a Bezier curve keeps its shape) plus the mean displacement of the two segment
//!   ends.
//! - **Meander**: the curve is split into bends of half a `wavelength` (each bend length varies
//!   by up to `0.8 x variation`), and the points of a bend move sideways by
//!   `A sin(pi u)` (`u` = 0..1 along the bend), the sign alternating from bend to bend and the
//!   amplitude `A` varying by up to `0.8 x variation`. The offset fades in over the first and
//!   out over the last wavelength (a smoothstep), so the ends stay put.
//!
//! Every hashed value is keyed on the arc length from the curve start (in 1/64 m), the curve
//! index and the seed (`ops::hash`), never on a point count, so an edit near the end of a curve
//! leaves its start unchanged. Knot values (width, strength, elevation, attributes) are
//! interpolated by arc length to the new points. The end points of open curves stay fixed.
//!
//! Self-crossing: every new piece (a midpoint, or a bend) is tested against all other segments
//! of the curve (a uniform grid). A piece that would cross or touch is halved up to 4 times;
//! if it still crosses, it stays on the curve as it was before the piece (the chord midpoint,
//! or the unmoved bend). So a curve that does not cross itself never does after roughening. A
//! curve that already crosses itself stays smooth where its parts cross.
//!
//! Roughness 0 (Fractal) or amplitude 0 (Meander) gives the input curves unchanged. Otherwise
//! the output curves are polylines.

use crate::common::{Dense, FLATTEN_TOL_M, densify, num};
use glam::DVec2;
use std::collections::HashMap;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::{combine_seeds, hash, to_signed};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Most points one output curve may get. Longer curves get fewer levels (Fractal) or a longer
/// wavelength (Meander).
pub const MAX_POINTS: usize = 200_000;

/// How often a piece that would cross the curve is halved before it is dropped.
pub const MAX_HALVINGS: u32 = 4;

/// Points per bend in Meander mode (besides the knots inside the bend).
pub const BEND_SAMPLES: usize = 16;

const SALT_FRACTAL: u32 = 0x5246_5241;
const SALT_MEANDER: u32 = 0x524d_4541;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: &[("fractal", "Fractal"), ("meander", "Meander")],
            default: "fractal",
        },
    )
    .help(
        "Fractal adds jagged detail at every scale (rocky shores, ridges, rough roads). \
         Meander adds smooth bends (rivers, trails).",
    ),
    num(
        "roughness",
        "Roughness",
        (0.0, 1.0),
        (0.0, 0.8),
        0.4,
        Unit::Ratio,
    )
    .help(
        "How far new points move sideways. Each level moves them roughness times as far as the \
         level before; 0.5 is equally rough at every scale, less is smoother in the small, \
         more is wilder. 0 gives the input.",
    )
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("fractal"),
    })
    .mutation(0.3),
    ParamSpec::new(
        "levels",
        "Levels",
        ParamKind::Int {
            min: 1,
            max: 8,
            default: 5,
        },
    )
    .help("How many times every segment is split in two. Each level doubles the points.")
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("fractal"),
    }),
    num(
        "spacing",
        "Spacing",
        (1.0, 100_000.0),
        (50.0, 2000.0),
        250.0,
        Unit::Metres,
    )
    .help(
        "Length of the segments before the first level, in metres. The largest bumps are \
         about this long. The knots are always kept.",
    )
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("fractal"),
    })
    .mutation(0.3),
    num(
        "wavelength",
        "Wavelength",
        (10.0, 100_000.0),
        (200.0, 5000.0),
        900.0,
        Unit::Metres,
    )
    .help("Length of one full left-and-right swing, in metres.")
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("meander"),
    })
    .mutation(0.3),
    num(
        "amplitude",
        "Amplitude",
        (0.0, 50_000.0),
        (0.0, 1000.0),
        150.0,
        Unit::Metres,
    )
    .help("How far a bend moves sideways, in metres. 0 gives the input.")
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("meander"),
    })
    .mutation(0.3),
    num(
        "variation",
        "Variation",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::Ratio,
    )
    .help("How much the length and the size of the bends change from bend to bend.")
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("meander"),
    }),
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Change it for another pattern."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes curves look natural: Fractal adds jagged detail at every scale, Meander adds \
           smooth bends. The ends stay fixed, the curves never cross themselves, and editing the \
           end of a curve leaves its start as it was. Use it on a drawn river, road or shore \
           before Profile Sweep or Distance Field.",
    params: PARAMS,
    inputs: &[InputSpec::new("path", "Path", PortKind::Path)],
    outputs: &[OutputSpec::new("path", "Path", PortKind::Path)],
    locality: Locality::Vector,
    primary: Some(("path", "path")),
    cost: NodeCost {
        ns_per_px: 0.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("path.path_roughen", "Path Roughen", "path")
};

/// The roughen mode with its settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Fractal {
        roughness: f64,
        levels: u32,
        spacing: f64,
    },
    Meander {
        wavelength: f64,
        amplitude: f64,
        variation: f64,
    },
}

/// Roughen settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoughenSettings {
    pub mode: Mode,
    /// Node seed combined with the seed parameter.
    pub seed: u64,
}

impl RoughenSettings {
    /// Reads the parameters; `node_seed` is `ctx.seed()`.
    pub fn from_params(p: &Params, node_seed: u64) -> Result<Self, NodeError> {
        let mode = match p.choice("mode")? {
            "fractal" => Mode::Fractal {
                roughness: finite(p.float("roughness")?, "roughness")?.clamp(0.0, 1.0),
                levels: p.int("levels")?.clamp(1, 8) as u32,
                spacing: finite(p.float("spacing")?, "spacing")?.max(1.0),
            },
            "meander" => Mode::Meander {
                wavelength: finite(p.float("wavelength")?, "wavelength")?.max(10.0),
                amplitude: finite(p.float("amplitude")?, "amplitude")?.max(0.0),
                variation: finite(p.float("variation")?, "variation")?.clamp(0.0, 1.0),
            },
            m => return Err(NodeError::bad_param("mode", format!("unknown mode `{m}`"))),
        };
        Ok(Self {
            mode,
            seed: combine_seeds(node_seed, p.seed("seed")?),
        })
    }

    /// True if the settings leave every curve as it is.
    pub fn is_identity(&self) -> bool {
        match self.mode {
            Mode::Fractal { roughness, .. } => roughness <= 0.0,
            Mode::Meander { amplitude, .. } => amplitude <= 0.0,
        }
    }
}

fn finite(v: f64, id: &str) -> Result<f64, NodeError> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(NodeError::bad_param(id, "not a finite number"))
    }
}

/// The hash key of an arc length (1/64 m).
#[inline]
fn arc_key(a: f64) -> i64 {
    (a * 64.0).round() as i64
}

/// Left unit normal of `d` (zero for a zero vector).
#[inline]
fn left_normal(d: DVec2) -> DVec2 {
    let l = d.length();
    if l > 0.0 {
        DVec2::new(-d.y, d.x) / l
    } else {
        DVec2::ZERO
    }
}

// ---------------------------------------------------------------------------------------------
// Segment set with a uniform grid, for the self-crossing test

/// `(b - a) x (c - a)`.
#[inline]
fn orient(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b - a).perp_dot(c - a)
}

/// `p` (collinear with `ab`) lies in the box of `ab`.
#[inline]
fn in_box(a: DVec2, b: DVec2, p: DVec2) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Segments `ab` and `cd` cross or touch.
pub fn segments_meet(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    if ((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0))
        && ((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0))
    {
        return true;
    }
    (o1 == 0.0 && in_box(a, b, c))
        || (o2 == 0.0 && in_box(a, b, d))
        || (o3 == 0.0 && in_box(c, d, a))
        || (o4 == 0.0 && in_box(c, d, b))
}

/// Two segments `v -> p` and `v -> q` that share the vertex `v` overlap (fold back on each
/// other).
pub fn adjacent_overlap(v: DVec2, p: DVec2, q: DVec2) -> bool {
    orient(v, p, q) == 0.0 && (p - v).dot(q - v) > 0.0
}

const NO_VERTEX: u32 = u32::MAX;

/// Segments between vertex ids, with a uniform grid over their boxes.
struct SegSet {
    verts: Vec<DVec2>,
    segs: Vec<[u32; 2]>,
    alive: Vec<bool>,
    cell: f64,
    grid: HashMap<(i64, i64), Vec<u32>>,
}

impl SegSet {
    fn new(verts: Vec<DVec2>, cell: f64) -> Self {
        Self {
            verts,
            segs: Vec::new(),
            alive: Vec::new(),
            cell: if cell.is_finite() && cell > 0.0 {
                cell
            } else {
                1.0
            },
            grid: HashMap::new(),
        }
    }

    fn cells(&self, a: DVec2, b: DVec2) -> (i64, i64, i64, i64) {
        let lo = a.min(b) / self.cell;
        let hi = a.max(b) / self.cell;
        // two segments that meet share the cell of the meeting point
        (
            lo.x.floor() as i64,
            lo.y.floor() as i64,
            hi.x.floor() as i64,
            hi.y.floor() as i64,
        )
    }

    fn add_vertex(&mut self, p: DVec2) -> u32 {
        self.verts.push(p);
        (self.verts.len() - 1) as u32
    }

    fn add_seg(&mut self, u: u32, v: u32) -> u32 {
        let id = self.segs.len() as u32;
        self.segs.push([u, v]);
        self.alive.push(true);
        let (x0, y0, x1, y1) = self.cells(self.verts[u as usize], self.verts[v as usize]);
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.grid.entry((x, y)).or_default().push(id);
            }
        }
        id
    }

    /// True if the chain `pts` (its first point is vertex `ids.0`, its last `ids.1`, the others
    /// are new) crosses or touches itself or any live segment, apart from meeting the
    /// neighbours at its two end vertices.
    fn chain_meets(&self, pts: &[DVec2], ids: (u32, u32)) -> bool {
        let n = pts.len();
        let mut cand: Vec<u32> = Vec::new();
        for j in 0..n.saturating_sub(1) {
            let (a, b) = (pts[j], pts[j + 1]);
            let ia = if j == 0 { ids.0 } else { NO_VERTEX };
            let ib = if j + 2 == n { ids.1 } else { NO_VERTEX };
            // the chain itself
            for k in 0..j {
                let (c, d) = (pts[k], pts[k + 1]);
                let hit = if k + 1 == j {
                    adjacent_overlap(a, b, c)
                } else if k == 0 && j + 2 == n && ids.0 == ids.1 && ids.0 != NO_VERTEX {
                    // a closed chain on one vertex
                    adjacent_overlap(b, a, d)
                } else {
                    segments_meet(a, b, c, d)
                };
                if hit {
                    return true;
                }
            }
            cand.clear();
            let (x0, y0, x1, y1) = self.cells(a, b);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if let Some(l) = self.grid.get(&(x, y)) {
                        cand.extend_from_slice(l);
                    }
                }
            }
            cand.sort_unstable();
            cand.dedup();
            for &s in &cand {
                if !self.alive[s as usize] {
                    continue;
                }
                let [u, v] = self.segs[s as usize];
                let (c, d) = (self.verts[u as usize], self.verts[v as usize]);
                let share_a = ia != NO_VERTEX && (u == ia || v == ia);
                let share_b = ib != NO_VERTEX && (u == ib || v == ib);
                let hit = match (share_a, share_b) {
                    (true, true) => true,
                    (true, false) => {
                        let other = if u == ia { d } else { c };
                        adjacent_overlap(a, b, other)
                    }
                    (false, true) => {
                        let other = if u == ib { d } else { c };
                        adjacent_overlap(b, a, other)
                    }
                    (false, false) => segments_meet(a, b, c, d),
                };
                if hit {
                    return true;
                }
            }
        }
        false
    }
}

/// Grid cell edge for segments of these lengths: twice the mean, at least an eighth of the
/// longest.
fn cell_for(lengths: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut n, mut max) = (0.0, 0usize, 0.0f64);
    for l in lengths {
        sum += l;
        n += 1;
        max = max.max(l);
    }
    if n == 0 {
        return 1.0;
    }
    (2.0 * sum / n as f64).max(max / 8.0).max(1e-6)
}

// ---------------------------------------------------------------------------------------------
// Fractal

/// A point of the output with its arc length on the input curve (for the knot values).
#[derive(Clone, Copy, Debug)]
struct Pt {
    pos: DVec2,
    arc: f64,
    /// The input vertex the point sits on (knots and curve ends), for exact values.
    vertex: Option<usize>,
    /// Fractal: the length of the sample segment (before the first level) that the segment
    /// after this point is part of.
    root: f64,
}

/// The input curve's position at arc length `a`.
#[inline]
fn base_at(d: &Dense, a: f64) -> DVec2 {
    d.at_arc(a).pos
}

/// The arc lengths of the knots (sorted) and their vertex indices.
fn knot_arcs(d: &Dense) -> Vec<(f64, usize)> {
    let mut k: Vec<(f64, usize)> = d.knot_vertex.iter().map(|&v| (d.arc[v], v)).collect();
    k.dedup_by(|b, a| b.0 <= a.0);
    k
}

/// The samples before the first level: the knots and every `spacing` metres (dropped within a
/// quarter spacing of a knot or of the end).
fn fractal_base(d: &Dense, spacing: f64) -> Vec<Pt> {
    let total = d.length();
    let knots = knot_arcs(d);
    let mut stops: Vec<f64> = knots.iter().map(|k| k.0).collect();
    stops.push(total);
    let near_stop = |a: f64| {
        let i = stops.partition_point(|&s| s < a);
        let after = stops.get(i).is_some_and(|&s| s - a < 0.25 * spacing);
        let before = i > 0 && a - stops[i - 1] < 0.25 * spacing;
        after || before
    };
    let mut out: Vec<Pt> = knots
        .iter()
        .map(|&(a, v)| Pt {
            pos: d.pts[v],
            arc: a,
            vertex: Some(v),
            root: 0.0,
        })
        .collect();
    let mut m = 1u64;
    loop {
        let a = m as f64 * spacing;
        if a >= total {
            break;
        }
        if !near_stop(a) {
            out.push(Pt {
                pos: base_at(d, a),
                arc: a,
                vertex: None,
                root: 0.0,
            });
        }
        m += 1;
    }
    out.sort_by(|x, y| x.arc.total_cmp(&y.arc));
    out.dedup_by(|b, a| b.arc <= a.arc);
    out
}

/// The segment set of the polyline through `pts` with its first `segs` edges (`segs` =
/// `pts.len()` for a closed line), and the segment id of every edge.
fn segment_set(pts: Vec<DVec2>, segs: usize) -> (SegSet, Vec<u32>) {
    let n = pts.len();
    let lens = (0..segs).map(|i| pts[i].distance(pts[(i + 1) % n]));
    let cell = cell_for(lens);
    let mut set = SegSet::new(pts, cell);
    let seg_ids: Vec<u32> = (0..segs)
        .map(|i| set.add_seg(i as u32, ((i + 1) % n) as u32))
        .collect();
    (set, seg_ids)
}

/// The first of the scale factors 1, 1/2, 1/4, ... ([`MAX_HALVINGS`] halvings) that `fits`
/// accepts, tried in that order; `None` when none fits.
fn first_free_halving(mut fits: impl FnMut(f64) -> bool) -> Option<f64> {
    let mut f = 1.0;
    for _ in 0..=MAX_HALVINGS {
        if fits(f) {
            return Some(f);
        }
        f *= 0.5;
    }
    None
}

fn fractal(
    d: &Dense,
    curve: u32,
    seed: u64,
    roughness: f64,
    levels: u32,
    spacing: f64,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Vec<Pt>, NodeError> {
    let total = d.length();
    // keep the base sample count within the point budget
    let spacing = spacing.max(total * 4.0 / MAX_POINTS as f64);
    let mut cur = fractal_base(d, spacing);
    let closed = d.closed;
    let nb = cur.len();
    for i in 0..nb {
        if closed || i + 1 < nb {
            cur[i].root = cur[i].pos.distance(cur[(i + 1) % nb].pos);
        }
    }
    let mut lvl = 1u32;
    while lvl <= levels {
        let segs = if closed { cur.len() } else { cur.len() - 1 };
        if cur.len() + segs > MAX_POINTS || segs == 0 {
            break;
        }
        cancel()?;
        let n = cur.len();
        let (mut set, seg_ids) = segment_set(cur.iter().map(|p| p.pos).collect(), segs);
        let scale = fmath::powi64(roughness, lvl as i32);
        let mut next = Vec::with_capacity(n + segs);
        for i in 0..segs {
            let j = (i + 1) % n;
            let (p0, p1) = (cur[i], cur[j]);
            next.push(p0);
            let a1 = if j == 0 { total } else { p1.arc };
            let am = 0.5 * (p0.arc + a1);
            let mid = (p0.pos + p1.pos) * 0.5;
            // the input curve's own bend between the two samples
            let sag = base_at(d, am) - (base_at(d, p0.arc) + base_at(d, a1)) * 0.5;
            let seg = p1.pos - p0.pos;
            let h = hash(
                seed,
                SALT_FRACTAL,
                arc_key(am),
                (curve as i64) << 4 | lvl as i64,
                0,
            );
            let off = scale * p0.root * to_signed(h) as f64;
            let dev = sag + left_normal(seg) * off;
            set.alive[seg_ids[i] as usize] = false;
            let pos = first_free_halving(|f| {
                !set.chain_meets(&[p0.pos, mid + dev * f, p1.pos], (i as u32, j as u32))
            })
            .map_or(mid, |f| mid + dev * f);
            let v = set.add_vertex(pos);
            set.add_seg(i as u32, v);
            set.add_seg(v, j as u32);
            next.push(Pt {
                pos,
                arc: am,
                vertex: None,
                root: p0.root,
            });
            if i % 1024 == 1023 {
                cancel()?;
            }
        }
        if !closed {
            next.push(cur[n - 1]);
        }
        cur = next;
        lvl += 1;
    }
    Ok(cur)
}

// ---------------------------------------------------------------------------------------------
// Meander

/// One bend: start arc, length, signed amplitude.
#[derive(Clone, Copy, Debug)]
struct Bend {
    start: f64,
    len: f64,
    amp: f64,
}

/// Span of the bend lengths and amplitudes at variation 1: each is scaled by `1 + 0.8 v h`
/// with `h` in -1..1 (see the module doc).
const VARIATION_SPAN: f64 = 0.8;

fn bends(total: f64, curve: u32, seed: u64, wavelength: f64, amplitude: f64, v: f64) -> Vec<Bend> {
    // the shortest bend is 0.5 x wavelength x (1 - 0.8 v); keep within the point budget
    let shortest = 0.5 * wavelength * (1.0 - VARIATION_SPAN * v);
    let max_bends = MAX_POINTS / (BEND_SAMPLES + 1);
    let stretch = (total / shortest / max_bends as f64).max(1.0);
    let first_sign = if hash(seed, SALT_MEANDER, 0, curve as i64, 2) & 1 == 0 {
        1.0
    } else {
        -1.0
    };
    let mut out = Vec::new();
    let mut s = 0.0;
    let mut k = 0i64;
    while s < total {
        let hl = to_signed(hash(seed, SALT_MEANDER, k, curve as i64, 0)) as f64;
        let ha = to_signed(hash(seed, SALT_MEANDER, k, curve as i64, 1)) as f64;
        let len = 0.5 * wavelength * stretch * (1.0 + VARIATION_SPAN * v * hl);
        let sign = if k % 2 == 0 { first_sign } else { -first_sign };
        out.push(Bend {
            start: s,
            len,
            amp: sign * amplitude * (1.0 + VARIATION_SPAN * v * ha),
        });
        s += len;
        k += 1;
    }
    out
}

/// Smoothstep of `x` clamped to 0..1, in f64 (the taper of the bends at the ends).
#[inline]
fn smooth01(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn meander(
    d: &Dense,
    curve: u32,
    seed: u64,
    wavelength: f64,
    amplitude: f64,
    variation: f64,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Vec<Pt>, NodeError> {
    let total = d.length();
    let bs = bends(total, curve, seed, wavelength, amplitude, variation);
    let fade = wavelength.min(0.5 * total).max(1e-9);
    let knots = knot_arcs(d);
    // samples: bend starts, BEND_SAMPLES - 1 points inside each bend, and the knots
    let mut pts: Vec<Pt> = knots
        .iter()
        .map(|&(a, v)| Pt {
            pos: d.pts[v],
            arc: a,
            vertex: Some(v),
            root: 0.0,
        })
        .collect();
    let mut bend_of: Vec<(f64, usize)> = Vec::new();
    for (bi, b) in bs.iter().enumerate() {
        for j in 0..BEND_SAMPLES {
            let a = b.start + b.len * j as f64 / BEND_SAMPLES as f64;
            if a >= total {
                break;
            }
            bend_of.push((a, bi));
        }
    }
    for &(a, _) in &bend_of {
        pts.push(Pt {
            pos: base_at(d, a),
            arc: a,
            vertex: None,
            root: 0.0,
        });
    }
    if !d.closed && !knots.iter().any(|k| k.0 >= total) {
        pts.push(Pt {
            pos: d.pts[d.pts.len() - 1],
            arc: total,
            vertex: Some(d.pts.len() - 1),
            root: 0.0,
        });
    }
    // the knot samples first, so a dedup keeps the exact knot vertex
    pts.sort_by(|x, y| {
        x.arc
            .total_cmp(&y.arc)
            .then(y.vertex.is_some().cmp(&x.vertex.is_some()))
    });
    pts.dedup_by(|b, a| b.arc <= a.arc);
    let n = pts.len();
    if n < 2 {
        return Ok(pts);
    }
    let segs = if d.closed { n } else { n - 1 };
    let (mut set, seg_ids) = segment_set(pts.iter().map(|p| p.pos).collect(), segs);
    // which bend each sample is in
    let bend_at = |a: f64| -> usize {
        let i = bs.partition_point(|b| b.start <= a);
        i.saturating_sub(1)
    };
    let mut out: Vec<Pt> = Vec::with_capacity(n);
    // walk the bends: the samples strictly inside bend `bi` move
    let mut i = 0usize;
    while i < n {
        let bi = bend_at(pts[i].arc);
        // run of samples in this bend: i..e (e exclusive)
        let mut e = i + 1;
        while e < n && bend_at(pts[e].arc) == bi {
            e += 1;
        }
        // the first sample of a run is the bend start (offset 0); the chain runs to the next
        // bend start, back to the first sample (closed) or to the end point (open)
        let (end_idx, inner_end) = if e < n {
            (e, e)
        } else if d.closed {
            (0, n)
        } else {
            (n - 1, n - 1)
        };
        if !d.closed && i == n - 1 {
            break;
        }
        out.push(pts[i]);
        let inner: Vec<usize> = ((i + 1)..inner_end).collect();
        let ej = end_idx;
        if !inner.is_empty() {
            let b = bs[bi];
            let moved: Vec<(DVec2, DVec2)> = inner
                .iter()
                .map(|&k| {
                    let a = pts[k].arc;
                    let h = (b.len / BEND_SAMPLES as f64).max(1e-6);
                    let tan = base_at(d, a + h) - base_at(d, a - h);
                    let u = (a - b.start) / b.len;
                    let (s, _) = fmath::sin_cos64(std::f64::consts::PI * u);
                    let taper = smooth01(a / fade) * smooth01((total - a) / fade);
                    (pts[k].pos, left_normal(tan) * b.amp * s * taper)
                })
                .collect();
            let killed = &seg_ids[i..i + inner.len() + 1];
            for &s in killed {
                set.alive[s as usize] = false;
            }
            // the last chain tried is the accepted one
            let mut chain = Vec::with_capacity(inner.len() + 2);
            let accepted = first_free_halving(|f| {
                chain.clear();
                chain.push(pts[i].pos);
                chain.extend(moved.iter().map(|&(p, o)| p + o * f));
                chain.push(pts[ej].pos);
                !set.chain_meets(&chain, (i as u32, ej as u32))
            })
            .is_some();
            if accepted {
                let mut prev = i as u32;
                for (q, &k) in inner.iter().enumerate() {
                    let v = set.add_vertex(chain[q + 1]);
                    set.add_seg(prev, v);
                    prev = v;
                    out.push(Pt {
                        pos: chain[q + 1],
                        ..pts[k]
                    });
                }
                set.add_seg(prev, ej as u32);
            } else {
                for &s in killed {
                    set.alive[s as usize] = true;
                }
                out.extend(inner.iter().map(|&k| pts[k]));
            }
        } else {
            out.extend(inner.iter().map(|&k| pts[k]));
        }
        i = e;
        // after every bend: with an amplitude far above the wavelength one bend can take
        // tens of milliseconds (plan 2.3 rule 5, cancel within 100 ms)
        cancel()?;
    }
    if !d.closed {
        out.push(pts[n - 1]);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Curves

/// One curve roughened. `curve` is its index in the set (part of the hash key).
pub fn roughen_curve(
    c: &PathCurve,
    curve: u32,
    s: &RoughenSettings,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<PathCurve, NodeError> {
    if s.is_identity() {
        return Ok(c.clone());
    }
    let d = densify(c, FLATTEN_TOL_M)?;
    let total = d.length();
    if d.pts.len() < 2 || total.is_nan() || total <= 0.0 || !total.is_finite() {
        return Ok(c.clone());
    }
    let pts = match s.mode {
        Mode::Fractal {
            roughness,
            levels,
            spacing,
        } => fractal(&d, curve, s.seed, roughness, levels, spacing, cancel)?,
        Mode::Meander {
            wavelength,
            amplitude,
            variation,
        } => meander(&d, curve, s.seed, wavelength, amplitude, variation, cancel)?,
    };
    let knots: Vec<Knot> = pts
        .iter()
        .map(|p| {
            let mut k = match p.vertex {
                Some(v) => d.knot(v),
                None => d.at_arc(p.arc),
            };
            k.pos = p.pos;
            k
        })
        .collect();
    Ok(PathCurve {
        knots,
        closed: d.closed,
        kind: CurveKind::Polyline,
    })
}

/// Every curve of `set` roughened.
pub fn roughen_set(
    set: &PathSet,
    s: &RoughenSettings,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<PathSet, NodeError> {
    let mut out = PathSet::default();
    for (i, c) in set.paths.iter().enumerate() {
        cancel()?;
        out.paths.push(roughen_curve(c, i as u32, s, cancel)?);
    }
    Ok(out)
}

/// True if two segments of the polyline `pts` (closed: the last joins the first) cross or
/// touch, apart from neighbours meeting at their shared point (for tests and checks).
pub fn self_crosses(pts: &[DVec2], closed: bool) -> bool {
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let segs = if closed { n } else { n - 1 };
    let lens = (0..segs).map(|i| pts[i].distance(pts[(i + 1) % n]));
    let mut set = SegSet::new(pts.to_vec(), cell_for(lens));
    for i in 0..segs {
        let j = (i + 1) % n;
        if set.chain_meets(&[pts[i], pts[j]], (i as u32, j as u32)) {
            return true;
        }
        set.add_seg(i as u32, j as u32);
    }
    false
}

/// The Path Roughen node.
pub struct PathRoughen;

impl Node for PathRoughen {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let s = RoughenSettings::from_params(ctx.p(), ctx.seed())?;
        let set = ctx
            .paths("path")
            .ok_or_else(|| NodeError::MissingInput("path".into()))?;
        let out = roughen_set(set, &s, &|| ctx.cancelled())?;
        ctx.set("path", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ops::hash::hash_unit;

    fn no_cancel() -> Result<(), NodeError> {
        Ok(())
    }

    fn curve(pts: &[(f64, f64)], closed: bool) -> PathCurve {
        PathCurve {
            knots: pts
                .iter()
                .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
                .collect(),
            closed,
            kind: CurveKind::Polyline,
        }
    }

    fn fractal_s(roughness: f64, levels: u32, spacing: f64, seed: u64) -> RoughenSettings {
        RoughenSettings {
            mode: Mode::Fractal {
                roughness,
                levels,
                spacing,
            },
            seed,
        }
    }

    fn meander_s(wavelength: f64, amplitude: f64, variation: f64, seed: u64) -> RoughenSettings {
        RoughenSettings {
            mode: Mode::Meander {
                wavelength,
                amplitude,
                variation,
            },
            seed,
        }
    }

    fn positions(c: &PathCurve) -> Vec<DVec2> {
        c.knots.iter().map(|k| k.pos).collect()
    }

    /// A long winding open curve of 10 knots.
    fn river() -> PathCurve {
        let pts: Vec<(f64, f64)> = (0..10)
            .map(|i| {
                let x = 1000.0 * i as f64;
                let y = 400.0 * fmath::sin_cos64(i as f64 * 0.9).0;
                (x, y)
            })
            .collect();
        curve(&pts, false)
    }

    #[test]
    fn segment_tests() {
        let p = |x: f64, y: f64| DVec2::new(x, y);
        assert!(segments_meet(p(0., 0.), p(2., 2.), p(0., 2.), p(2., 0.)));
        assert!(!segments_meet(p(0., 0.), p(1., 0.), p(0., 1.), p(1., 1.)));
        // touching at an end point
        assert!(segments_meet(p(0., 0.), p(2., 0.), p(1., 0.), p(1., 5.)));
        // collinear, apart
        assert!(!segments_meet(p(0., 0.), p(1., 0.), p(2., 0.), p(3., 0.)));
        assert!(adjacent_overlap(p(0., 0.), p(2., 0.), p(1., 0.)));
        assert!(!adjacent_overlap(p(0., 0.), p(2., 0.), p(-1., 0.)));
        assert!(!self_crosses(&[p(0., 0.), p(1., 0.), p(1., 1.)], false));
        assert!(self_crosses(
            &[p(0., 0.), p(2., 2.), p(2., 0.), p(0., 2.)],
            false
        ));
        // a closed square is simple; a bow tie is not
        let sq = [p(0., 0.), p(1., 0.), p(1., 1.), p(0., 1.)];
        assert!(!self_crosses(&sq, true));
        assert!(self_crosses(
            &[p(0., 0.), p(1., 1.), p(1., 0.), p(0., 1.)],
            true
        ));
    }

    #[test]
    fn zero_roughness_or_amplitude_gives_the_input() {
        let c = river();
        for s in [fractal_s(0.0, 5, 200.0, 1), meander_s(800.0, 0.0, 0.5, 1)] {
            assert_eq!(roughen_curve(&c, 0, &s, &no_cancel).unwrap(), c);
        }
    }

    #[test]
    fn end_points_stay_and_values_are_interpolated() {
        let mut c = river();
        for (i, k) in c.knots.iter_mut().enumerate() {
            k.width = 1.0 + i as f32;
            k.elevation = Some(100.0 * i as f32);
            k.attrs[2] = i as f32;
        }
        for s in [fractal_s(0.6, 6, 150.0, 3), meander_s(700.0, 300.0, 0.7, 3)] {
            let r = roughen_curve(&c, 0, &s, &no_cancel).unwrap();
            assert!(r.knots.len() > 200, "{}", r.knots.len());
            assert_eq!(r.knots[0], c.knots[0]);
            let (a, b) = (r.knots.last().unwrap(), c.knots.last().unwrap());
            assert_eq!(a.pos, b.pos);
            assert_eq!(a.elevation, b.elevation);
            // values rise along the curve as the knots do
            for w in r.knots.windows(2) {
                assert!(w[1].width >= w[0].width - 1e-5);
                assert!(w[1].elevation.unwrap() >= w[0].elevation.unwrap() - 1e-3);
            }
            assert!(r.knots.iter().all(|k| k.pos.is_finite()));
            // the curve really moved
            let off = r.knots.iter().map(|k| k.pos.y.abs()).fold(0.0f64, f64::max);
            assert!(off > 400.0, "{off}");
            // knots that are kept stay exact (fractal keeps all of them)
            if matches!(s.mode, Mode::Fractal { .. }) {
                for k in &c.knots {
                    assert!(r.knots.iter().any(|q| q.pos == k.pos));
                }
            }
        }
    }

    #[test]
    fn moving_the_last_knot_keeps_the_first_80_percent() {
        let c = river();
        let mut moved = c.clone();
        moved.knots[9].pos += DVec2::new(350.0, -500.0);
        for s in [
            fractal_s(0.5, 5, 180.0, 9),
            fractal_s(0.9, 8, 400.0, 9),
            meander_s(600.0, 250.0, 0.8, 9),
            meander_s(1500.0, 500.0, 0.2, 9),
        ] {
            let a = positions(&roughen_curve(&c, 0, &s, &no_cancel).unwrap());
            let b = positions(&roughen_curve(&moved, 0, &s, &no_cancel).unwrap());
            let keep = a.len().min(b.len()) * 8 / 10;
            assert!(keep > 50);
            assert_eq!(a[..keep], b[..keep], "{s:?}");
            assert_ne!(a, b);
        }
    }

    #[test]
    fn same_result_twice_and_seed_changes_it() {
        let c = river();
        for s in [fractal_s(0.5, 6, 200.0, 4), meander_s(900.0, 200.0, 0.5, 4)] {
            let a = roughen_curve(&c, 0, &s, &no_cancel).unwrap();
            let b = roughen_curve(&c, 0, &s, &no_cancel).unwrap();
            assert_eq!(a, b);
            let s2 = RoughenSettings { seed: 5, ..s };
            assert_ne!(a, roughen_curve(&c, 0, &s2, &no_cancel).unwrap());
            // another curve index gives another pattern
            assert_ne!(a, roughen_curve(&c, 1, &s, &no_cancel).unwrap());
        }
    }

    /// A random simple curve: an x-monotone open polyline or a star-shaped closed one.
    fn random_curve(case: u32) -> PathCurve {
        let u = |k: i64| hash_unit(0xc0ffee, case, k, 0, 0) as f64;
        let n = 3 + (u(0) * 6.0) as usize;
        if case % 3 == 2 {
            let pts: Vec<(f64, f64)> = (0..n)
                .map(|i| {
                    let a = std::f64::consts::TAU * (i as f64 + 0.3 * u(i as i64 + 10)) / n as f64;
                    let r = 300.0 + 900.0 * u(i as i64 + 20);
                    let (s, c) = fmath::sin_cos64(a);
                    (r * c, r * s)
                })
                .collect();
            curve(&pts, true)
        } else {
            let mut x = 0.0;
            let pts: Vec<(f64, f64)> = (0..n)
                .map(|i| {
                    x += 50.0 + 800.0 * u(i as i64 + 10);
                    (x, 1500.0 * (u(i as i64 + 20) - 0.5))
                })
                .collect();
            curve(&pts, false)
        }
    }

    #[test]
    fn no_self_crossing_in_1000_random_cases() {
        let mut moved_cases = 0;
        for case in 0..1000u32 {
            let c = random_curve(case);
            assert!(!self_crosses(&positions(&c), c.closed), "input {case}");
            let u = |k: i64| hash_unit(0xbeef, case, k, 0, 0) as f64;
            let s = if case % 2 == 0 {
                fractal_s(
                    0.3 + 0.7 * u(0),
                    1 + (u(1) * 5.0) as u32,
                    150.0 + 300.0 * u(2),
                    case as u64,
                )
            } else {
                meander_s(
                    150.0 + 1500.0 * u(0),
                    100.0 + 900.0 * u(1),
                    u(2),
                    case as u64,
                )
            };
            let r = roughen_curve(&c, 0, &s, &no_cancel).unwrap();
            let p = positions(&r);
            assert!(!self_crosses(&p, r.closed), "case {case}: {s:?}");
            if p.len() > c.knots.len() {
                moved_cases += 1;
            }
        }
        assert!(moved_cases > 900);
    }

    #[test]
    fn a_tight_hairpin_does_not_cross() {
        // two long parallel legs 30 m apart: big bends must be halved or dropped
        let c = curve(
            &[(0.0, 0.0), (3000.0, 0.0), (3000.0, 30.0), (0.0, 30.0)],
            false,
        );
        for s in [fractal_s(0.9, 6, 300.0, 1), meander_s(400.0, 600.0, 0.5, 1)] {
            let r = roughen_curve(&c, 0, &s, &no_cancel).unwrap();
            assert!(!self_crosses(&positions(&r), false), "{s:?}");
        }
    }

    #[test]
    fn bezier_closed_and_degenerate_curves() {
        let mut b = curve(&[(0.0, 0.0), (2000.0, 0.0)], false);
        b.kind = CurveKind::Bezier;
        b.knots[0].handle_out = DVec2::new(600.0, 900.0);
        b.knots[1].handle_in = DVec2::new(-600.0, 900.0);
        let r = roughen_curve(&b, 0, &fractal_s(0.0001, 4, 200.0, 1), &no_cancel).unwrap();
        // almost no roughness: the points follow the Bezier arc (its top is near y = 675)
        let top = r.knots.iter().map(|k| k.pos.y).fold(0.0f64, f64::max);
        assert!((top - 675.0).abs() < 10.0, "{top}");
        let sq = curve(
            &[(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)],
            true,
        );
        for s in [fractal_s(0.5, 4, 200.0, 2), meander_s(500.0, 80.0, 0.5, 2)] {
            let r = roughen_curve(&sq, 0, &s, &no_cancel).unwrap();
            assert!(r.closed);
            assert_eq!(r.knots[0].pos, DVec2::ZERO);
            assert!(!self_crosses(&positions(&r), true));
        }
        for c in [
            curve(&[], false),
            curve(&[(5.0, 5.0)], false),
            curve(&[(5.0, 5.0), (5.0, 5.0)], false),
        ] {
            let r = roughen_curve(&c, 0, &fractal_s(0.5, 4, 100.0, 1), &no_cancel).unwrap();
            assert_eq!(r, c);
        }
        let mut bad = curve(&[(0.0, 0.0), (1.0, 0.0)], false);
        bad.knots[1].pos.x = f64::NAN;
        assert!(roughen_curve(&bad, 0, &fractal_s(0.5, 4, 100.0, 1), &no_cancel).is_err());
    }

    #[test]
    fn point_budget_and_cancel() {
        // 100 km at 1 m spacing and 8 levels stays within MAX_POINTS
        let c = curve(&[(0.0, 0.0), (100_000.0, 0.0)], false);
        let r = roughen_curve(&c, 0, &fractal_s(0.5, 8, 1.0, 1), &no_cancel).unwrap();
        assert!(r.knots.len() <= MAX_POINTS, "{}", r.knots.len());
        let r = roughen_curve(&c, 0, &meander_s(10.0, 5.0, 1.0, 1), &no_cancel).unwrap();
        assert!(r.knots.len() <= MAX_POINTS + 2, "{}", r.knots.len());
        let stop = || Err(NodeError::Cancelled);
        assert!(matches!(
            roughen_set(
                &PathSet { paths: vec![c] },
                &fractal_s(0.5, 4, 10.0, 1),
                &stop
            ),
            Err(NodeError::Cancelled)
        ));
    }

    /// Meander with an amplitude far above the wavelength (both inside the hard ranges) is
    /// slow, up to tens of ms per bend; cancel must still stop it within 100 ms (rule 5). The
    /// old check every 256 bends took about 2 s on this 14 km line (found by the M2.5 terrain
    /// verifier).
    #[test]
    fn meander_with_tiny_bends_cancels_quickly() {
        use std::cell::Cell;
        use std::time::{Duration, Instant};
        let c = curve(&[(1000.0, 8000.0), (15_000.0, 8000.0)], false);
        let s = meander_s(10.0, 1000.0, 0.5, 1);
        let start = Instant::now();
        let raised: Cell<Option<Instant>> = Cell::new(None);
        let after = Duration::from_millis(20);
        let cancel = || {
            if start.elapsed() < after {
                return Ok(());
            }
            if raised.get().is_none() {
                raised.set(Some(Instant::now()));
            }
            Err(NodeError::Cancelled)
        };
        // the flag counts as raised `after` from the start; the node must notice it soon
        let r = roughen_curve(&c, 0, &s, &cancel);
        let stopped = start.elapsed();
        assert!(matches!(r, Err(NodeError::Cancelled)), "{r:?}");
        assert!(raised.get().is_some());
        let latency = stopped.saturating_sub(after);
        assert!(
            latency < Duration::from_millis(100),
            "cancel latency {latency:?}"
        );
    }

    /// Plan 2.3 rules 1-11 for this node alone (the pack test runs them too), with the report.
    #[test]
    fn conformance_of_this_node() {
        let report = terrane_testkit::conformance::check_node(
            std::sync::Arc::new(PathRoughen),
            terrane_testkit::cfg::Tier::from_env(),
        );
        println!("{}", report.summary());
        assert!(report.is_ok(), "{}", report.summary());
    }

    /// Speeds for the docs (`cargo test -p terrane-pack-path --lib roughen_speed -- --ignored
    /// --nocapture`): a 16 km curve of 10 knots.
    #[test]
    #[ignore]
    fn roughen_speed() {
        let c = river();
        let long = PathCurve {
            knots: c
                .knots
                .iter()
                .map(|k| Knot::at(k.pos * DVec2::new(16.0 / 9.0, 1.0)))
                .collect(),
            ..c
        };
        for (name, s) in [
            (
                "fractal default (250 m, 5 levels)",
                fractal_s(0.4, 5, 250.0, 1),
            ),
            ("fractal 50 m, 8 levels", fractal_s(0.5, 8, 50.0, 1)),
            ("meander default (900 m)", meander_s(900.0, 150.0, 0.5, 1)),
            ("meander 50 m", meander_s(50.0, 10.0, 0.5, 1)),
        ] {
            let t = std::time::Instant::now();
            let r = roughen_curve(&long, 0, &s, &no_cancel).unwrap();
            println!(
                "{name}: {} points, {:.2} ms",
                r.knots.len(),
                t.elapsed().as_secs_f64() * 1e3
            );
        }
    }
}
