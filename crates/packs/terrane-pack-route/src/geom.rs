//! Route geometry: curves flattened per knot span, sharp corners rounded, stations along the
//! centre line, and a uniform segment grid for the nearest centre-line point of a pixel.
//!
//! Everything here is a pure function of the route curves and the settings, never of the request
//! region, so every tile sees the same geometry (tiles equal the whole image bit for bit).

use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;
use terrane_core::paths::{PathCurve, PathSet};

/// Flattening tolerance of the route centre line in metres.
pub const FLATTEN_TOL_M: f64 = 0.1;
/// Corners that turn less than this (degrees, at one point of the flattened line) are not rounded.
pub const ROUND_MIN_TURN_DEG: f64 = 5.0;
/// Rounded corners get one arc piece per this many degrees of turn (at least two pieces).
pub const ROUND_STEP_DEG: f64 = 5.0;
/// A knot whose `attrs[0]` is at least this marks the span after it "no earthwork".
pub const NO_EARTHWORK_ATTR: f32 = 0.5;
/// The segment grid has at most this many cells along a side (the cell grows to fit).
pub const MAX_GRID_SIDE: f64 = 512.0;

/// One route curve as a polyline in world metres.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteLine {
    /// Vertices. A closed line repeats its first vertex at the end.
    pub pts: Vec<DVec2>,
    /// Arc length at each vertex (metres from the first vertex).
    pub arc: Vec<f64>,
    /// Arc length of each knot of the curve (a closed curve adds its first knot again at the end).
    pub knot_arc: Vec<f64>,
    /// Elevation pin of each knot (same length as `knot_arc`).
    pub pins: Vec<Option<f64>>,
    /// "No earthwork" flag of each span (the span after knot `k`; one fewer than `knot_arc`).
    pub no_earthwork: Vec<bool>,
    pub closed: bool,
}

impl RouteLine {
    /// Total length in metres.
    pub fn length(&self) -> f64 {
        self.arc.last().copied().unwrap_or(0.0)
    }

    /// The point at arc length `s` (clamped to the line).
    pub fn at_arc(&self, s: f64) -> DVec2 {
        let n = self.pts.len();
        if n == 0 {
            return DVec2::ZERO;
        }
        if n == 1 || s <= 0.0 {
            return self.pts[0];
        }
        if s >= self.length() {
            return self.pts[n - 1];
        }
        let i = self.arc.partition_point(|&a| a <= s).clamp(1, n - 1);
        let (a0, a1) = (self.arc[i - 1], self.arc[i]);
        let t = if a1 > a0 { (s - a0) / (a1 - a0) } else { 0.0 };
        self.pts[i - 1].lerp(self.pts[i], t)
    }

    /// The span (knot interval) that contains arc length `s`.
    pub fn span_at(&self, s: f64) -> usize {
        let spans = self.no_earthwork.len();
        if spans == 0 {
            return 0;
        }
        self.knot_arc
            .partition_point(|&a| a <= s)
            .saturating_sub(1)
            .min(spans - 1)
    }
}

fn arcs(pts: &[DVec2]) -> Vec<f64> {
    let mut a = Vec::with_capacity(pts.len());
    let mut s = 0.0;
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            s += pts[i - 1].distance(*p);
        }
        a.push(s);
    }
    a
}

fn push_pt(pts: &mut Vec<DVec2>, p: DVec2) {
    if pts.last().is_none_or(|q| q.distance_squared(p) > 1e-18) {
        pts.push(p);
    }
}

/// Flattened vertices and the vertex index of every knot.
pub type Flat = (Vec<DVec2>, Vec<usize>);

/// Flatten `c` per knot span. Returns the vertices and the vertex index of every knot (a closed
/// curve repeats knot 0 at the end). `None` for fewer than two knots or zero length.
pub fn flatten_spans(c: &PathCurve, tol: f64) -> Result<Option<Flat>, NodeError> {
    let n = c.knots.len();
    if c.knots
        .iter()
        .any(|k| !(k.pos.is_finite() && k.handle_in.is_finite() && k.handle_out.is_finite()))
    {
        return Err(NodeError::Failed("route: a knot is not finite".into()));
    }
    if n < 2 {
        return Ok(None);
    }
    let spans = if c.closed { n } else { n - 1 };
    let mut pts = Vec::new();
    let mut knot_idx = vec![0usize];
    for i in 0..spans {
        let a = c.knots[i];
        let b = c.knots[(i + 1) % n];
        let piece = PathCurve {
            knots: vec![a, b],
            closed: false,
            kind: c.kind,
        };
        for p in piece.flatten(tol) {
            push_pt(&mut pts, p);
        }
        knot_idx.push(pts.len() - 1);
    }
    if pts.len() < 2 {
        return Ok(None);
    }
    Ok(Some((pts, knot_idx)))
}

/// Round the corners of a polyline with arcs of radius `radius` (smaller where the neighbouring
/// pieces are short: at most half of each piece is used). Corners that turn less than
/// [`ROUND_MIN_TURN_DEG`] are kept. The first and last vertex are kept (also the closing joint of
/// a closed line). `knot_idx` is moved to the middle of the arc that replaces a knot vertex.
pub fn round_corners(pts: &[DVec2], knot_idx: &[usize], radius: f64) -> (Vec<DVec2>, Vec<usize>) {
    if radius <= 0.0 || pts.len() < 3 {
        return (pts.to_vec(), knot_idx.to_vec());
    }
    let min_turn = fmath::to_radians64(ROUND_MIN_TURN_DEG);
    let mut out = Vec::with_capacity(pts.len());
    let mut map = vec![0usize; pts.len()];
    out.push(pts[0]);
    for v in 1..pts.len() - 1 {
        let (p0, p1, p2) = (pts[v - 1], pts[v], pts[v + 1]);
        let (l1, l2) = (p0.distance(p1), p1.distance(p2));
        let u1 = (p1 - p0) / l1;
        let u2 = (p2 - p1) / l2;
        let turn = fmath::acos64(u1.dot(u2).clamp(-1.0, 1.0));
        if !(turn >= min_turn && turn < std::f64::consts::PI - 1e-6) {
            push_pt(&mut out, p1);
            map[v] = out.len() - 1;
            continue;
        }
        let half_tan = fmath::tan64(turn * 0.5);
        let t = (radius * half_tan).min(0.5 * l1).min(0.5 * l2);
        let r = t / half_tan;
        let a = p1 - u1 * t;
        let left = u1.perp_dot(u2) > 0.0;
        let normal = if left { u1.perp() } else { -u1.perp() };
        let centre = a + normal * r;
        let pieces = ((turn.to_degrees() / ROUND_STEP_DEG).ceil() as usize).max(1) * 2;
        let a0 = a - centre;
        let sign = if left { 1.0 } else { -1.0 };
        for k in 0..=pieces {
            let phi = sign * turn * k as f64 / pieces as f64;
            let (s, c) = fmath::sin_cos64(phi);
            let q = centre + DVec2::new(a0.x * c - a0.y * s, a0.x * s + a0.y * c);
            push_pt(&mut out, q);
            if k == pieces / 2 {
                map[v] = out.len() - 1;
            }
        }
    }
    push_pt(&mut out, pts[pts.len() - 1]);
    map[pts.len() - 1] = out.len() - 1;
    let idx = knot_idx.iter().map(|&i| map[i]).collect();
    (out, idx)
}

/// The route lines of a path set (curves with fewer than two knots are skipped).
pub fn route_lines(set: &PathSet, corner_round: f64) -> Result<Vec<RouteLine>, NodeError> {
    let mut lines = Vec::new();
    for c in &set.paths {
        let Some((pts, idx)) = flatten_spans(c, FLATTEN_TOL_M)? else {
            continue;
        };
        let (pts, idx) = round_corners(&pts, &idx, corner_round);
        let arc = arcs(&pts);
        if arc.last().copied().unwrap_or(0.0) <= 0.0 {
            continue;
        }
        let n = c.knots.len();
        let knot_arc: Vec<f64> = idx.iter().map(|&i| arc[i]).collect();
        let pins = (0..knot_arc.len())
            .map(|k| {
                c.knots[k % n]
                    .elevation
                    .filter(|e| e.is_finite())
                    .map(f64::from)
            })
            .collect();
        let no_earthwork = (0..knot_arc.len() - 1)
            .map(|k| c.knots[k % n].attrs[0] >= NO_EARTHWORK_ATTR)
            .collect();
        lines.push(RouteLine {
            pts,
            arc,
            knot_arc,
            pins,
            no_earthwork,
            closed: c.closed,
        });
    }
    Ok(lines)
}

/// Stations along `line`: every knot is a station and each span is split into equal pieces of at
/// most `ds` metres. Returns the arc lengths and the station index of every knot.
pub fn stations(line: &RouteLine, ds: f64) -> (Vec<f64>, Vec<usize>) {
    let mut s = vec![line.knot_arc.first().copied().unwrap_or(0.0)];
    let mut knots = vec![0usize];
    for w in line.knot_arc.windows(2) {
        let span = w[1] - w[0];
        if span <= 0.0 {
            knots.push(s.len() - 1);
            continue;
        }
        let n = ((span / ds).ceil() as usize).max(1);
        for j in 1..=n {
            s.push(if j == n {
                w[1]
            } else {
                w[0] + span * j as f64 / n as f64
            });
        }
        knots.push(s.len() - 1);
    }
    (s, knots)
}

/// The nearest centre-line point of a query.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Distance in metres.
    pub dist: f64,
    /// Index of the route line.
    pub line: u32,
    /// Arc length along that line.
    pub arc: f64,
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: DVec2,
    b: DVec2,
    line: u32,
    arc0: f64,
}

/// The segments of every route line in a uniform grid (cell at least the search radius), stored
/// compactly (one offset list). A query tests the 3 x 3 cells around its point.
#[derive(Clone, Debug)]
pub struct SegIndex {
    radius: f64,
    cell: f64,
    origin: DVec2,
    nx: i64,
    ny: i64,
    starts: Vec<u32>,
    items: Vec<u32>,
    segs: Vec<Seg>,
}

impl SegIndex {
    /// Build the index with search radius `radius` (> 0).
    pub fn new(lines: &[RouteLine], radius: f64) -> Self {
        let mut segs = Vec::new();
        let (mut lo, mut hi) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
        for (li, l) in lines.iter().enumerate() {
            for i in 0..l.pts.len().saturating_sub(1) {
                let (a, b) = (l.pts[i], l.pts[i + 1]);
                lo = lo.min(a.min(b));
                hi = hi.max(a.max(b));
                segs.push(Seg {
                    a,
                    b,
                    line: li as u32,
                    arc0: l.arc[i],
                });
            }
        }
        let radius = radius.max(1e-6);
        if segs.is_empty() {
            return Self {
                radius,
                cell: radius,
                origin: DVec2::ZERO,
                nx: 0,
                ny: 0,
                starts: vec![0],
                items: Vec::new(),
                segs,
            };
        }
        let ext = (hi - lo).max_element() + 2.0 * radius;
        let cell = radius.max(ext / MAX_GRID_SIDE);
        let origin = lo - DVec2::splat(radius);
        let nx = (((hi.x + radius - origin.x) / cell).floor() as i64 + 1).max(1);
        let ny = (((hi.y + radius - origin.y) / cell).floor() as i64 + 1).max(1);
        let ncell = (nx * ny) as usize;
        let cell_of = |p: DVec2| -> (i64, i64) {
            let c = ((p - origin) / cell).floor();
            ((c.x as i64).clamp(0, nx - 1), (c.y as i64).clamp(0, ny - 1))
        };
        // pass 1 counts, pass 2 fills
        let mut counts = vec![0u32; ncell + 1];
        let visit = |f: &mut dyn FnMut(usize, u32)| {
            for (si, s) in segs.iter().enumerate() {
                let len = s.a.distance(s.b);
                let pieces = ((len / cell).ceil() as usize).max(1);
                let mut last = usize::MAX;
                for k in 0..pieces {
                    let p0 = s.a.lerp(s.b, k as f64 / pieces as f64);
                    let p1 = s.a.lerp(s.b, (k + 1) as f64 / pieces as f64);
                    let (x0, y0) = cell_of(p0.min(p1));
                    let (x1, y1) = cell_of(p0.max(p1));
                    for cy in y0..=y1 {
                        for cx in x0..=x1 {
                            let c = (cy * nx + cx) as usize;
                            if c != last {
                                f(c, si as u32);
                                last = c;
                            }
                        }
                    }
                }
            }
        };
        visit(&mut |c, _| counts[c + 1] += 1);
        for i in 0..ncell {
            counts[i + 1] += counts[i];
        }
        let starts = counts.clone();
        let mut fill = counts;
        let mut items = vec![0u32; starts[ncell] as usize];
        visit(&mut |c, si| {
            items[fill[c] as usize] = si;
            fill[c] += 1;
        });
        Self {
            radius,
            cell,
            origin,
            nx,
            ny,
            starts,
            items,
            segs,
        }
    }

    /// The search radius.
    pub fn radius(&self) -> f64 {
        self.radius
    }

    /// The nearest centre-line point within the radius (ties: the lower segment index).
    pub fn nearest(&self, p: DVec2) -> Option<Hit> {
        if self.segs.is_empty() {
            return None;
        }
        let c = ((p - self.origin) / self.cell).floor();
        if !(c.x.is_finite() && c.y.is_finite()) {
            return None;
        }
        let (cx, cy) = (c.x as i64, c.y as i64);
        if cx < -1 || cy < -1 || cx > self.nx || cy > self.ny {
            return None;
        }
        let mut best: Option<(f64, u32, f64)> = None;
        for y in (cy - 1).max(0)..=(cy + 1).min(self.ny - 1) {
            for x in (cx - 1).max(0)..=(cx + 1).min(self.nx - 1) {
                let c = (y * self.nx + x) as usize;
                let (a, b) = (self.starts[c] as usize, self.starts[c + 1] as usize);
                for &si in &self.items[a..b] {
                    let s = &self.segs[si as usize];
                    let ab = s.b - s.a;
                    let l2 = ab.length_squared();
                    let t = if l2 > 0.0 {
                        ((p - s.a).dot(ab) / l2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let d2 = p.distance_squared(s.a + ab * t);
                    let better = match best {
                        None => true,
                        Some((bd, bs, _)) => d2 < bd || (d2 == bd && si < bs),
                    };
                    if better {
                        best = Some((d2, si, t));
                    }
                }
            }
        }
        let (d2, si, t) = best?;
        let dist = d2.sqrt();
        if dist > self.radius {
            return None;
        }
        let s = &self.segs[si as usize];
        Some(Hit {
            dist,
            line: s.line,
            arc: s.arc0 + t * s.a.distance(s.b),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::paths::{CurveKind, Knot};

    fn poly(pts: &[(f64, f64)], closed: bool) -> PathCurve {
        PathCurve {
            knots: pts
                .iter()
                .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
                .collect(),
            closed,
            kind: CurveKind::Polyline,
        }
    }

    #[test]
    fn flatten_keeps_knots_and_closes() {
        let (pts, idx) = flatten_spans(&poly(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)], true), 0.1)
            .unwrap()
            .unwrap();
        assert_eq!(idx, vec![0, 1, 2, 3]);
        assert_eq!(pts.first(), pts.last());
        assert!(
            flatten_spans(&poly(&[(0.0, 0.0)], false), 0.1)
                .unwrap()
                .is_none()
        );
        let mut bad = poly(&[(0.0, 0.0), (1.0, 0.0)], false);
        bad.knots[1].pos.x = f64::NAN;
        assert!(flatten_spans(&bad, 0.1).is_err());
    }

    #[test]
    fn rounded_corner_has_the_radius_and_keeps_the_knot_on_the_arc() {
        let pts = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(100.0, 0.0),
            DVec2::new(100.0, 100.0),
        ];
        let (out, idx) = round_corners(&pts, &[0, 1, 2], 20.0);
        // centre of the arc at (80, 20): every arc point is 20 m from it
        let c = DVec2::new(80.0, 20.0);
        for p in &out[1..out.len() - 1] {
            assert!((p.distance(c) - 20.0).abs() < 1e-9, "{p}");
        }
        let k = out[idx[1]];
        assert!((k.distance(c) - 20.0).abs() < 1e-9);
        assert_eq!(idx[0], 0);
        assert_eq!(idx[2], out.len() - 1);
        // no rounding at radius 0 or for a gentle bend
        assert_eq!(round_corners(&pts, &[0, 1, 2], 0.0).0, pts);
        let gentle = vec![DVec2::ZERO, DVec2::new(100.0, 0.0), DVec2::new(200.0, 1.0)];
        assert_eq!(round_corners(&gentle, &[0, 1, 2], 50.0).0, gentle);
    }

    #[test]
    fn stations_hit_every_knot() {
        let set = PathSet {
            paths: vec![poly(&[(0.0, 0.0), (100.0, 0.0), (130.0, 0.0)], false)],
        };
        let lines = route_lines(&set, 0.0).unwrap();
        let (s, k) = stations(&lines[0], 16.0);
        assert_eq!(k, vec![0, 7, 9]);
        assert_eq!(s[7], 100.0);
        assert_eq!(*s.last().unwrap(), 130.0);
        assert!(
            s.windows(2)
                .all(|w| w[1] > w[0] && w[1] - w[0] <= 16.0 + 1e-12)
        );
        assert_eq!(lines[0].span_at(50.0), 0);
        assert_eq!(lines[0].span_at(120.0), 1);
        assert_eq!(lines[0].span_at(130.0), 1);
        assert_eq!(lines[0].at_arc(115.0), DVec2::new(115.0, 0.0));
    }

    #[test]
    fn index_matches_brute_force() {
        let set = PathSet {
            paths: vec![
                poly(&[(0.0, 0.0), (400.0, 50.0), (900.0, -300.0)], false),
                poly(&[(200.0, 200.0), (300.0, 200.0), (300.0, 300.0)], true),
            ],
        };
        let lines = route_lines(&set, 25.0).unwrap();
        let ix = SegIndex::new(&lines, 120.0);
        for k in 0..400 {
            let p = DVec2::new(
                -150.0 + (k % 20) as f64 * 60.0,
                -450.0 + (k / 20) as f64 * 45.0,
            );
            let mut best = f64::INFINITY;
            for l in &lines {
                for w in l.pts.windows(2) {
                    let ab = w[1] - w[0];
                    let t = ((p - w[0]).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                    best = best.min(p.distance(w[0] + ab * t));
                }
            }
            match ix.nearest(p) {
                Some(h) => assert!((h.dist - best).abs() < 1e-9 && best <= 120.0),
                None => assert!(best > 120.0, "{p} {best}"),
            }
        }
    }
}
