//! Helpers shared by the path nodes: parameter specs, dense curves with per-knot values, a
//! nearest-curve index over `ops::sdf`, and a row renderer with cancel checks.

use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::ops::par;
use terrane_core::ops::sdf::{Nearest, Polyline, SegmentGrid};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::region::Region;

/// A float spec with a hard range `min..max`, a soft (slider and random) range, a default and a
/// unit.
pub const fn num(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit,
            log: false,
        },
    )
}

/// Flattening tolerance of the path nodes in metres (fine enough for 0.25 m pixels; the curve
/// geometry does not depend on the request, so tiles agree).
pub const FLATTEN_TOL_M: f64 = 0.1;

/// A curve flattened to a polyline, with the knot values interpolated at every vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dense {
    pub pts: Vec<DVec2>,
    /// Arc length at every vertex (metres from the first vertex).
    pub arc: Vec<f64>,
    pub width: Vec<f32>,
    pub strength: Vec<f32>,
    /// `None` when no knot of the curve has an elevation.
    pub elevation: Option<Vec<f32>>,
    pub attrs: Vec<[f32; 4]>,
    /// Closed: the last vertex joins the first (it is not repeated).
    pub closed: bool,
    /// Index of the vertex of each knot.
    pub knot_vertex: Vec<usize>,
}

impl Dense {
    /// Total length, the closing segment included.
    pub fn length(&self) -> f64 {
        let last = self.arc.last().copied().unwrap_or(0.0);
        match (self.closed, self.pts.first(), self.pts.last()) {
            (true, Some(a), Some(b)) if self.pts.len() > 2 => last + a.distance(*b),
            _ => last,
        }
    }

    /// Number of segments (the closing one included).
    pub fn segments(&self) -> usize {
        let n = self.pts.len();
        if self.closed && n > 2 {
            n
        } else {
            n.saturating_sub(1)
        }
    }

    /// The knot values at vertex `i`, as a knot at the vertex with zero handles.
    pub fn knot(&self, i: usize) -> Knot {
        let mut k = Knot::at(self.pts[i]);
        k.width = self.width[i];
        k.strength = self.strength[i];
        k.elevation = self.elevation.as_ref().map(|e| e[i]);
        k.attrs = self.attrs[i];
        k
    }

    /// The values at arc length `s` along the curve (clamped to the curve; wraps on closed
    /// curves), as a knot without handles.
    pub fn at_arc(&self, s: f64) -> Knot {
        let n = self.pts.len();
        if n == 0 {
            return Knot::at(DVec2::ZERO);
        }
        if n == 1 {
            return self.knot(0);
        }
        let total = self.length();
        let s = if self.closed && total > 0.0 {
            s.rem_euclid(total)
        } else {
            s.clamp(0.0, total)
        };
        // segment i joins vertex i and (i + 1) % n, starting at arc[i]
        let i = match self.arc.partition_point(|&a| a <= s) {
            0 => 0,
            k => (k - 1).min(self.segments() - 1),
        };
        let j = (i + 1) % n;
        let a0 = self.arc[i];
        let a1 = if j == 0 { total } else { self.arc[j] };
        let t = if a1 > a0 {
            ((s - a0) / (a1 - a0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.lerp_knot(i, j, t)
    }

    /// Values between vertex `i` and `j` at `t`.
    pub fn lerp_knot(&self, i: usize, j: usize, t: f64) -> Knot {
        let tf = t as f32;
        let l = |a: f32, b: f32| a + (b - a) * tf;
        let mut k = Knot::at(self.pts[i].lerp(self.pts[j], t));
        k.width = l(self.width[i], self.width[j]);
        k.strength = l(self.strength[i], self.strength[j]);
        k.elevation = self.elevation.as_ref().map(|e| l(e[i], e[j]));
        for c in 0..4 {
            k.attrs[c] = l(self.attrs[i][c], self.attrs[j][c]);
        }
        k
    }
}

/// Elevation of every knot: knots without one are filled linearly by arc length between the
/// nearest knots that have one (constant before the first and after the last). `None` when no
/// knot has one.
fn filled_elevations(knots: &[Knot], arc: &[f64]) -> Option<Vec<f32>> {
    let known: Vec<(f64, f32)> = knots
        .iter()
        .zip(arc)
        .filter_map(|(k, &a)| k.elevation.map(|e| (a, e)))
        .collect();
    let first = *known.first()?;
    let last = *known.last()?;
    Some(
        knots
            .iter()
            .zip(arc)
            .map(|(k, &a)| {
                if let Some(e) = k.elevation {
                    return e;
                }
                if a <= first.0 {
                    return first.1;
                }
                if a >= last.0 {
                    return last.1;
                }
                let j = known.partition_point(|&(ka, _)| ka <= a);
                let (a0, e0) = known[j - 1];
                let (a1, e1) = known[j];
                let t = if a1 > a0 {
                    ((a - a0) / (a1 - a0)) as f32
                } else {
                    0.0
                };
                e0 + (e1 - e0) * t
            })
            .collect(),
    )
}

/// Flattens `c` within `tol` metres. Every segment between two knots is flattened alone, so the
/// knot values are interpolated linearly by arc length inside each segment.
pub fn densify(c: &PathCurve, tol: f64) -> Result<Dense, NodeError> {
    let n = c.knots.len();
    if !knots_finite(c) {
        return Err(NodeError::Failed("a path knot is not finite".into()));
    }
    let mut d = Dense {
        closed: c.closed && n > 2,
        ..Dense::default()
    };
    if n == 0 {
        return Ok(d);
    }
    let segs = if d.closed { n } else { n - 1 };
    let pieces = segment_pieces(c, segs, tol);
    let knot_arc = knot_arcs(&pieces, d.closed, n);
    let elev = filled_elevations(&c.knots, &knot_arc);
    let mut el = Vec::new();
    let mut push = |d: &mut Dense, p: DVec2, arc: f64, ka: usize, kb: usize, t: f32| {
        let (a, b) = (&c.knots[ka], &c.knots[kb]);
        let l = |x: f32, y: f32| x + (y - x) * t;
        d.pts.push(p);
        d.arc.push(arc);
        d.width.push(l(a.width, b.width));
        d.strength.push(l(a.strength, b.strength));
        if let Some(e) = &elev {
            el.push(l(e[ka], e[kb]));
        }
        let mut at = [0.0; 4];
        for (k, v) in at.iter_mut().enumerate() {
            *v = l(a.attrs[k], b.attrs[k]);
        }
        d.attrs.push(at);
    };
    push(&mut d, c.knots[0].pos, 0.0, 0, 0, 0.0);
    d.knot_vertex.push(0);
    for (i, p) in pieces.iter().enumerate() {
        let j = (i + 1) % n;
        let seg_len = piece_length(p);
        let mut run = 0.0;
        let last = p.len() - 1;
        for k in 1..p.len() {
            run += p[k - 1].distance(p[k]);
            if d.closed && i == segs - 1 && k == last {
                break; // the closing segment ends on the first vertex
            }
            let t = if seg_len > 0.0 {
                (run / seg_len) as f32
            } else {
                1.0
            };
            push(&mut d, p[k], knot_arc[i] + run, i, j, t);
        }
        if !(d.closed && i == segs - 1) {
            d.knot_vertex.push(d.pts.len() - 1);
        }
    }
    d.elevation = elev.map(|_| el);
    Ok(d)
}

/// True when every value of every knot of `c` is finite.
fn knots_finite(c: &PathCurve) -> bool {
    c.knots.iter().all(|k| {
        k.pos.is_finite()
            && k.handle_in.is_finite()
            && k.handle_out.is_finite()
            && k.width.is_finite()
            && k.strength.is_finite()
            && k.elevation.is_none_or(f32::is_finite)
    })
}

/// The flattened pieces of the first `segs` segments of `c` (within `tol` metres): the
/// segment's start and the points after it, its end included.
fn segment_pieces(c: &PathCurve, segs: usize, tol: f64) -> Vec<Vec<DVec2>> {
    let n = c.knots.len();
    let mut pieces: Vec<Vec<DVec2>> = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = c.knots[i];
        let b = c.knots[(i + 1) % n];
        let pts = match c.kind {
            CurveKind::Polyline => vec![a.pos, b.pos],
            CurveKind::Bezier => {
                let mut ka = Knot::at(a.pos);
                ka.handle_out = a.handle_out;
                let mut kb = Knot::at(b.pos);
                kb.handle_in = b.handle_in;
                let one = PathCurve {
                    knots: vec![ka, kb],
                    closed: false,
                    kind: CurveKind::Bezier,
                };
                let f = one.flatten(tol);
                if f.len() < 2 { vec![a.pos, b.pos] } else { f }
            }
        };
        pieces.push(pts);
    }
    pieces
}

/// The length of a flattened piece.
fn piece_length(p: &[DVec2]) -> f64 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// The arc length at each of the `n` knots from the flattened `pieces`; an open curve's last
/// knot is at the full length.
fn knot_arcs(pieces: &[Vec<DVec2>], closed: bool, n: usize) -> Vec<f64> {
    let mut knot_arc = vec![0.0f64; n];
    let mut acc = 0.0;
    for (i, p) in pieces.iter().enumerate() {
        knot_arc[i] = acc;
        acc += piece_length(p);
    }
    if !closed && n > 1 {
        knot_arc[n - 1] = acc;
    }
    knot_arc
}

/// Every curve of `set`, flattened.
pub fn densify_all(set: &PathSet, tol: f64) -> Result<Vec<Dense>, NodeError> {
    set.paths.iter().map(|c| densify(c, tol)).collect()
}

/// A dense curve back as a polyline curve (one knot per vertex, no handles).
pub fn to_curve(d: &Dense) -> PathCurve {
    PathCurve {
        knots: (0..d.pts.len()).map(|i| d.knot(i)).collect(),
        closed: d.closed,
        kind: CurveKind::Polyline,
    }
}

/// The nearest point of a set of dense curves, through `ops::sdf::SegmentGrid`. Curve `i` is
/// polyline `i` of the grid; a single knot is given a zero-length segment so it counts as a
/// point.
pub struct CurveIndex {
    pub curves: Vec<Dense>,
    pub grid: SegmentGrid,
    pub any_closed: bool,
    /// Every segment, in the grid's order (for the block search).
    segs: Vec<Seg>,
    /// The segments of closed curves (for the even-odd rule), in the grid's direction.
    closed_segs: Vec<(DVec2, DVec2)>,
}

/// One segment as the grid stores it.
#[derive(Clone, Copy, Debug)]
struct Seg {
    a: DVec2,
    b: DVec2,
    line: u32,
    index: u32,
    arc0: f64,
}

/// What a pixel needs from the curves: the even-odd inside flag and the nearest point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Query {
    pub inside: bool,
    pub hit: Option<Hit>,
}

/// Edge of a [`Blocks`] block in pixels.
pub const BLOCK_EDGE_PX: u32 = 16;

/// The segments near each block of [`BLOCK_EDGE_PX`] x [`BLOCK_EDGE_PX`] pixels of a region:
/// every segment within the search radius of any pixel of the block (a superset), sorted by
/// distance from the block centre. The nearest point of a pixel is found among them, with the
/// same arithmetic and tie rule (lower segment index) as `ops::sdf::SegmentGrid::nearest`, and
/// the search stops once the remaining segments are farther away for certain.
pub struct Blocks {
    bw: u32,
    /// `(distance of the segment from the block centre, segment index)`.
    lists: Vec<Vec<(f64, u32)>>,
    half_diag: f64,
}

impl Blocks {
    /// True if a segment may lie within the search radius of pixel `(x, y)`.
    #[inline]
    pub fn may_hit(&self, x: u32, y: u32) -> bool {
        !self.list(x, y).is_empty()
    }

    #[inline]
    fn list(&self, x: u32, y: u32) -> &[(f64, u32)] {
        &self.lists[(y / BLOCK_EDGE_PX * self.bw + x / BLOCK_EDGE_PX) as usize]
    }
}

/// The x positions where a ray at height `y` crosses the closed segments, sorted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowCrossings(Vec<f64>);

impl RowCrossings {
    /// Even-odd rule: an odd number of crossings right of `x` (strictly greater).
    #[inline]
    pub fn inside(&self, x: f64) -> bool {
        let right = self.0.len() - self.0.partition_point(|&c| c <= x);
        right % 2 == 1
    }
}

/// A nearest point with the curve values there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub near: Nearest,
    /// The nearest point is the start or end of an open curve and `p` lies beyond it.
    pub beyond_end: bool,
}

/// Squared distance from `p` to segment `ab` and the parameter of the nearest point (the
/// arithmetic of `ops::sdf`).
#[inline]
fn point_segment(p: DVec2, a: DVec2, b: DVec2) -> (f64, f64) {
    let ab = b - a;
    let l2 = ab.length_squared();
    let t = if l2 > 0.0 {
        ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = a + ab * t;
    (p.distance_squared(q), t)
}

impl CurveIndex {
    /// Builds the index with search radius `max_dist` (metres, > 0).
    pub fn new(curves: Vec<Dense>, max_dist: f64) -> Result<Self, NodeError> {
        let lines: Vec<Polyline> = curves
            .iter()
            .map(|d| {
                let mut pts = d.pts.clone();
                if pts.len() == 1 {
                    pts.push(pts[0]);
                }
                Polyline::new(pts, d.closed)
            })
            .collect();
        let grid = SegmentGrid::new(&lines, max_dist)?;
        let any_closed = curves.iter().any(|c| c.closed);
        let mut segs = Vec::new();
        let mut closed_segs = Vec::new();
        for (li, (l, c)) in lines.iter().zip(&curves).enumerate() {
            let n = l.points.len();
            let count = if l.closed && n > 2 {
                n
            } else {
                n.saturating_sub(1)
            };
            let mut arc = 0.0;
            for i in 0..count {
                let (a, b) = (l.points[i], l.points[(i + 1) % n]);
                segs.push(Seg {
                    a,
                    b,
                    line: li as u32,
                    index: i as u32,
                    arc0: arc,
                });
                arc += a.distance(b);
                if c.closed {
                    closed_segs.push((a, b));
                }
            }
        }
        Ok(Self {
            curves,
            grid,
            any_closed,
            segs,
            closed_segs,
        })
    }

    /// The inside flag and nearest point at `p` (the per-point path; renders use
    /// [`CurveIndex::row_crossings`] and [`CurveIndex::blocks`], which give the same values).
    pub fn query(&self, p: DVec2) -> Query {
        Query {
            inside: self.inside(p),
            hit: self.nearest(p),
        }
    }

    /// Crossings of the closed segments with the ray at height `y` (the rule of
    /// `ops::sdf::SegmentGrid::inside`, with the same arithmetic).
    pub fn row_crossings(&self, y: f64) -> RowCrossings {
        let mut xs: Vec<f64> = self
            .closed_segs
            .iter()
            .filter(|(a, b)| (a.y <= y) != (b.y <= y))
            .map(|(a, b)| a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y))
            .collect();
        xs.sort_by(f64::total_cmp);
        RowCrossings(xs)
    }

    /// The segments near every block of `r`.
    pub fn blocks(&self, r: &Region) -> Blocks {
        let bw = r.w.div_ceil(BLOCK_EDGE_PX).max(1);
        let bh = r.h.div_ceil(BLOCK_EDGE_PX).max(1);
        let mut lists: Vec<Vec<(f64, u32)>> = vec![Vec::new(); (bw * bh) as usize];
        let reach = self.grid.max_dist() + r.px;
        let piece = (BLOCK_EDGE_PX as f64 * r.px).max(reach);
        let o = r.origin;
        let rect = r.rect();
        for (si, s) in self.segs.iter().enumerate() {
            let (a, b) = (s.a, s.b);
            let lo = a.min(b) - DVec2::splat(reach);
            let hi = a.max(b) + DVec2::splat(reach);
            if hi.x < rect.min.x || hi.y < rect.min.y || lo.x > rect.max.x || lo.y > rect.max.y {
                continue;
            }
            let pieces = (a.distance(b) / piece).ceil().clamp(1.0, 1.0e6) as u32;
            for k in 0..pieces {
                let p0 = a.lerp(b, k as f64 / pieces as f64);
                let p1 = a.lerp(b, (k + 1) as f64 / pieces as f64);
                let lo = (p0.min(p1) - DVec2::splat(reach) - o) / r.px;
                let hi = (p0.max(p1) + DVec2::splat(reach) - o) / r.px;
                if hi.x < 0.0 || hi.y < 0.0 || lo.x > r.w as f64 || lo.y > r.h as f64 {
                    continue;
                }
                let bx0 = (lo.x.max(0.0) as u32 / BLOCK_EDGE_PX).min(bw - 1);
                let by0 = (lo.y.max(0.0) as u32 / BLOCK_EDGE_PX).min(bh - 1);
                let bx1 = ((hi.x.min(r.w as f64) as u32) / BLOCK_EDGE_PX).min(bw - 1);
                let by1 = ((hi.y.min(r.h as f64) as u32) / BLOCK_EDGE_PX).min(bh - 1);
                for by in by0..=by1 {
                    for bx in bx0..=bx1 {
                        let l = &mut lists[(by * bw + bx) as usize];
                        if l.last().map(|e| e.1) != Some(si as u32) {
                            l.push((0.0, si as u32));
                        }
                    }
                }
            }
        }
        let e = BLOCK_EDGE_PX as f64 * r.px;
        let lists: Vec<Vec<(f64, u32)>> = par::map_chunks(lists.len(), 16, |range| {
            range
                .map(|bi| {
                    let (bx, by) = (bi as u32 % bw, bi as u32 / bw);
                    let c = o + DVec2::new((bx as f64 + 0.5) * e, (by as f64 + 0.5) * e);
                    let mut l: Vec<(f64, u32)> = lists[bi]
                        .iter()
                        .map(|&(_, si)| {
                            let s = &self.segs[si as usize];
                            (point_segment(c, s.a, s.b).0.sqrt(), si)
                        })
                        .collect();
                    l.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
                    l
                })
                .collect::<Vec<_>>()
        })
        .into_iter()
        .flatten()
        .collect();
        Blocks {
            bw,
            lists,
            half_diag: 0.5 * e * std::f64::consts::SQRT_2,
        }
    }

    /// The nearest point of pixel `(x, y)` at `p` among the block's segments: the same result
    /// as [`CurveIndex::nearest`].
    pub fn nearest_in(&self, blocks: &Blocks, x: u32, y: u32, p: DVec2) -> Option<Hit> {
        let mut best: Option<(f64, u32, f64)> = None; // (dist^2, seg, t)
        for &(dc, si) in blocks.list(x, y) {
            if let Some((bd, _, _)) = best {
                let lb = dc - blocks.half_diag;
                if lb > 0.0 && lb - 1e-6 * (1.0 + dc) > bd.sqrt() {
                    break;
                }
            }
            let s = &self.segs[si as usize];
            let (d2, t) = point_segment(p, s.a, s.b);
            let better = match best {
                None => true,
                Some((bd, bs, _)) => d2 < bd || (d2 == bd && si < bs),
            };
            if better {
                best = Some((d2, si, t));
            }
        }
        let (d2, si, t) = best?;
        let dist = d2.sqrt();
        if dist > self.grid.max_dist() {
            return None;
        }
        let s = &self.segs[si as usize];
        let dir = s.b - s.a;
        let cross = dir.perp_dot(p - s.a);
        let near = Nearest {
            dist,
            arc: s.arc0 + t * dir.length(),
            side: if cross > 0.0 {
                1.0
            } else if cross < 0.0 {
                -1.0
            } else {
                0.0
            },
            line: s.line,
            segment: s.index,
            t,
            attr: 0.0,
        };
        Some(self.hit(near, p))
    }

    /// The nearest curve point within the search radius.
    pub fn nearest(&self, p: DVec2) -> Option<Hit> {
        let near = self.grid.nearest(p)?;
        Some(self.hit(near, p))
    }

    /// A grid result with the end test.
    fn hit(&self, near: Nearest, p: DVec2) -> Hit {
        let c = &self.curves[near.line as usize];
        let n = c.pts.len();
        let seg = near.segment as usize;
        let mut beyond_end = false;
        if !c.closed && n >= 2 {
            if seg == 0 && near.t <= 0.0 {
                let dir = c.pts[1] - c.pts[0];
                beyond_end = dir.dot(p - c.pts[0]) < 0.0;
            }
            if seg == n - 2 && near.t >= 1.0 {
                let dir = c.pts[n - 1] - c.pts[n - 2];
                beyond_end |= dir.dot(p - c.pts[n - 1]) > 0.0;
            }
        }
        Hit { near, beyond_end }
    }

    /// The curve values at a hit.
    pub fn knot(&self, h: &Hit) -> Knot {
        let c = &self.curves[h.near.line as usize];
        let i = h.near.segment as usize;
        let n = c.pts.len();
        if n == 1 {
            return c.knot(0);
        }
        c.lerp_knot(i, (i + 1) % n, h.near.t)
    }

    /// Even-odd inside test of the closed curves.
    pub fn inside(&self, p: DVec2) -> bool {
        self.any_closed && self.grid.inside(p)
    }
}

/// Rows per cancel check: about 2^17 pixels per block (at least one band).
const BLOCK_PX: u64 = 1 << 17;

/// Fills `outs` (all on `r`, one channel each) row by row: `row(y, rows)` gets the row index in
/// `r` and one row slice per output. Checks `ctx.cancelled()` between blocks of rows and reports
/// progress.
pub fn render_rows(
    ctx: &EvalCtx,
    r: Region,
    outs: &mut [&mut Field],
    row: impl Fn(u32, &mut [&mut [f32]]) + Sync,
) -> Result<(), NodeError> {
    let block_rows = ((BLOCK_PX / r.w.max(1) as u64) as u32).clamp(par::BAND_ROWS, 4096);
    let [ix, iy] = r.world_px();
    let mut y0 = 0u32;
    let w = r.w as usize;
    while y0 < r.h {
        ctx.cancelled()?;
        let bh = block_rows.min(r.h - y0);
        let br = Region::on_grid(r.px, ix, iy + y0 as i64, r.w, bh);
        let mut blocks: Vec<Field> = outs
            .iter()
            .map(|o| Field::new(o.kind, br).with_unit(o.unit))
            .collect();
        let mut refs: Vec<&mut Field> = blocks.iter_mut().collect();
        par::for_rows_mut_n(&mut refs, |rows, bands| {
            for (k, y) in rows.enumerate() {
                let mut rs: Vec<&mut [f32]> = bands
                    .iter_mut()
                    .map(|b| &mut b[k * w..(k + 1) * w])
                    .collect();
                row(y0 + y, &mut rs);
            }
        });
        for (o, b) in outs.iter_mut().zip(&blocks) {
            o.paste(b)?;
        }
        y0 += bh;
        ctx.progress(y0 as f32 / r.h as f32);
    }
    ctx.cancelled()
}

/// Fills `outs` pixel by pixel from the curve query of each pixel: `pixel(x, y, p, q, rows)`
/// with `q` the inside flag and nearest point at the pixel centre `p`. The inside flag comes from
/// one crossing list per row and the nearest-point search is skipped in blocks no segment can
/// reach, which gives the same values as [`CurveIndex::query`].
pub fn render_query(
    ctx: &EvalCtx,
    r: Region,
    ix: &CurveIndex,
    outs: &mut [&mut Field],
    pixel: impl Fn(usize, u32, DVec2, Query, &mut [&mut [f32]]) + Sync,
) -> Result<(), NodeError> {
    let blocks = ix.blocks(&r);
    render_rows(ctx, r, outs, |y, rows| {
        let py = centre(&r, 0, y).y;
        let cross = if ix.any_closed {
            ix.row_crossings(py)
        } else {
            RowCrossings::default()
        };
        for x in 0..r.w {
            let p = centre(&r, x, y);
            let q = Query {
                inside: ix.any_closed && cross.inside(p.x),
                hit: ix.nearest_in(&blocks, x, y, p),
            };
            pixel(x as usize, y, p, q, rows);
        }
    })
}

/// The world position of pixel `(x, y)` of `r` (pixel centre).
#[inline]
pub fn centre(r: &Region, x: u32, y: u32) -> DVec2 {
    r.pixel_center(x as i64, y as i64)
}

/// The field of input `id` on exactly `r` (crops a padded input).
pub fn input_on(ctx: &EvalCtx, id: &str, r: &Region) -> Result<Option<Field>, NodeError> {
    match ctx.field(id) {
        None => Ok(None),
        Some(f) if f.region == *r => Ok(Some(f.clone())),
        Some(f) => f.crop(r).map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pts: &[(f64, f64)], closed: bool, kind: CurveKind) -> PathCurve {
        PathCurve {
            knots: pts
                .iter()
                .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
                .collect(),
            closed,
            kind,
        }
    }

    #[test]
    fn num_spec_has_soft_range_and_unit() {
        let s = num("h", "H", (0.0, 10.0), (2.0, 5.0), 3.0, Unit::Metres);
        assert!(matches!(
            s.kind,
            ParamKind::Float {
                soft_min: 2.0,
                soft_max: 5.0,
                unit: Unit::Metres,
                ..
            }
        ));
    }

    #[test]
    fn densify_polyline_interpolates_knot_values() {
        let mut c = line(
            &[(0.0, 0.0), (10.0, 0.0), (10.0, 20.0)],
            false,
            CurveKind::Polyline,
        );
        c.knots[0].width = 2.0;
        c.knots[1].width = 4.0;
        c.knots[2].width = 8.0;
        c.knots[0].elevation = Some(100.0);
        c.knots[2].elevation = Some(400.0);
        let d = densify(&c, 0.1).unwrap();
        assert_eq!(d.pts.len(), 3);
        assert_eq!(d.arc, vec![0.0, 10.0, 30.0]);
        assert_eq!(d.knot_vertex, vec![0, 1, 2]);
        // the middle knot's elevation is filled by arc length: 100 + 300 * 10 / 30
        let e = d.elevation.as_ref().unwrap();
        assert!((e[1] - 200.0).abs() < 1e-4);
        let k = d.at_arc(20.0);
        assert!((k.width - 6.0).abs() < 1e-6);
        assert!((k.pos - DVec2::new(10.0, 10.0)).length() < 1e-12);
        assert!((k.elevation.unwrap() - 300.0).abs() < 1e-3);
        assert_eq!(d.length(), 30.0);
        assert_eq!(d.at_arc(-5.0).pos, DVec2::ZERO);
        assert_eq!(d.at_arc(99.0).pos, DVec2::new(10.0, 20.0));
    }

    #[test]
    fn densify_closed_and_bezier() {
        let sq = line(
            &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            true,
            CurveKind::Polyline,
        );
        let d = densify(&sq, 0.1).unwrap();
        assert!(d.closed);
        assert_eq!(d.pts.len(), 4);
        assert_eq!(d.segments(), 4);
        assert_eq!(d.length(), 40.0);
        // wraps
        assert!((d.at_arc(45.0).pos - DVec2::new(5.0, 0.0)).length() < 1e-12);
        assert!((d.at_arc(35.0).pos - DVec2::new(0.0, 5.0)).length() < 1e-12);
        // Bezier quarter circle: many vertices, length close to pi/2 r
        let k = 0.552_284_749_8 * 100.0;
        let mut a = Knot::at(DVec2::new(100.0, 0.0));
        a.handle_out = DVec2::new(0.0, k);
        let mut b = Knot::at(DVec2::new(0.0, 100.0));
        b.handle_in = DVec2::new(k, 0.0);
        b.width = 3.0;
        let q = PathCurve {
            knots: vec![a, b],
            closed: false,
            kind: CurveKind::Bezier,
        };
        let d = densify(&q, 0.01).unwrap();
        assert!(d.pts.len() > 10);
        assert!((d.length() - std::f64::consts::FRAC_PI_2 * 100.0).abs() < 0.1);
        assert!(d.elevation.is_none());
        assert_eq!(*d.width.last().unwrap(), 3.0);
        assert_eq!(d.knot_vertex, vec![0, d.pts.len() - 1]);
        // round trip as a polyline curve
        let c = to_curve(&d);
        assert_eq!(c.knots.len(), d.pts.len());
    }

    #[test]
    fn densify_rejects_non_finite_and_handles_tiny_curves() {
        let mut c = line(&[(0.0, 0.0), (1.0, 0.0)], false, CurveKind::Polyline);
        c.knots[1].width = f32::NAN;
        assert!(densify(&c, 0.1).is_err());
        let one = line(&[(3.0, 4.0)], false, CurveKind::Bezier);
        let d = densify(&one, 0.1).unwrap();
        assert_eq!(d.pts, vec![DVec2::new(3.0, 4.0)]);
        assert_eq!(d.at_arc(5.0).pos, DVec2::new(3.0, 4.0));
        assert!(densify(&PathCurve::default(), 0.1).unwrap().pts.is_empty());
    }

    #[test]
    fn index_finds_points_ends_and_inside() {
        let open = densify(
            &line(&[(0.0, 0.0), (100.0, 0.0)], false, CurveKind::Polyline),
            0.1,
        )
        .unwrap();
        let point = densify(&line(&[(500.0, 500.0)], false, CurveKind::Polyline), 0.1).unwrap();
        let sq = densify(
            &line(
                &[(200.0, 0.0), (300.0, 0.0), (300.0, 100.0), (200.0, 100.0)],
                true,
                CurveKind::Polyline,
            ),
            0.1,
        )
        .unwrap();
        let ix = CurveIndex::new(vec![open, point, sq], 50.0).unwrap();
        let h = ix.nearest(DVec2::new(50.0, 10.0)).unwrap();
        assert_eq!(h.near.dist, 10.0);
        assert!(!h.beyond_end);
        let e = ix.nearest(DVec2::new(-10.0, 0.0)).unwrap();
        assert!(e.beyond_end);
        let e = ix.nearest(DVec2::new(110.0, 3.0)).unwrap();
        assert!(e.beyond_end);
        let p = ix.nearest(DVec2::new(503.0, 504.0)).unwrap();
        assert_eq!(p.near.line, 1);
        assert_eq!(p.near.dist, 5.0);
        assert!(ix.inside(DVec2::new(250.0, 50.0)));
        assert!(!ix.inside(DVec2::new(150.0, 50.0)));
        assert!(ix.nearest(DVec2::new(1000.0, 1000.0)).is_none());
        let k = ix.knot(&h);
        assert_eq!(k.width, 1.0);
    }

    #[test]
    fn row_crossings_and_blocks_agree_with_the_point_queries() {
        let mut curve = line(
            &[
                (13.0, 7.0),
                (90.0, 20.0),
                (70.0, 95.0),
                (40.0, 60.0),
                (5.0, 80.0),
            ],
            true,
            CurveKind::Polyline,
        );
        curve.knots[2].handle_in = DVec2::new(10.0, 5.0);
        let open = line(&[(100.0, 100.0), (180.0, 130.0)], false, CurveKind::Bezier);
        let curves = vec![densify(&curve, 0.1).unwrap(), densify(&open, 0.1).unwrap()];
        for reach in [0.7, 6.0, 40.0] {
            let ix = CurveIndex::new(curves.clone(), reach).unwrap();
            let r = Region::on_grid(0.75, -7, -3, 260, 190);
            let blocks = ix.blocks(&r);
            for y in 0..r.h {
                let cross = ix.row_crossings(centre(&r, 0, y).y);
                for x in 0..r.w {
                    let p = centre(&r, x, y);
                    let q = ix.query(p);
                    assert_eq!(cross.inside(p.x), q.inside, "{p}");
                    if !blocks.may_hit(x, y) {
                        assert!(q.hit.is_none(), "{p} reach {reach}");
                    }
                    assert_eq!(ix.nearest_in(&blocks, x, y, p), q.hit, "{p} reach {reach}");
                }
            }
        }
    }
}
