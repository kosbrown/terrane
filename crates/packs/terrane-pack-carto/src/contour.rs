//! Vector contours: marching squares, stitching and simplification.
//!
//! [`trace`] runs marching squares on the pixel centres of a height field for a list of
//! levels. A corner is "high" when its value is `>= level`; a crossing lies on every cell edge
//! whose two corners differ, at the linear interpolation of the two values. A saddle cell (two
//! diagonal corners high, two low) is split by the mean of its four corners. Every crossing is
//! computed once per edge, so the two cells that share an edge give the very same point.
//!
//! The segments are **stitched** into polylines by their shared edges: an edge inside the grid
//! has exactly two segments, an edge on the border one. A chain that comes back to its first
//! edge is closed; any other chain starts and ends on the border of the grid. There are no
//! dangling ends inside the grid. Non-finite values count as low.
//!
//! [`simplify`] is Douglas-Peucker with a distance tolerance; it keeps the first and the last
//! point of an open polyline (so open ends stay on the border) and at least three points of a
//! closed one.
//!
//! Everything is deterministic: segments are made in parallel row bands through `ops::par` and
//! concatenated in band order; stitching sorts by (level, edge).

use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::ops::par;

/// Most contour levels [`trace`] accepts.
pub const MAX_LEVELS: usize = 4096;

/// One contour line.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour {
    /// Index into the level list given to [`trace`].
    pub level: usize,
    /// Points in world metres (x east, y north).
    pub points: Vec<[f64; 2]>,
    /// The line is a loop (the last point is not repeated).
    pub closed: bool,
}

impl Contour {
    /// Length in metres (a closed line includes the closing segment).
    pub fn length(&self) -> f64 {
        let mut l = 0.0;
        for w in self.points.windows(2) {
            l += dist(w[0], w[1]);
        }
        if self.closed
            && let (Some(a), Some(b)) = (self.points.last(), self.points.first())
        {
            l += dist(*a, *b);
        }
        l
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dx * dx + dy * dy).sqrt()
}

/// The levels `k * interval` (k integer) strictly inside `lo..=hi`, lowest first.
pub fn levels(lo: f64, hi: f64, interval: f64) -> Result<Vec<f64>, NodeError> {
    if !(interval > 0.0 && interval.is_finite()) {
        return Err(NodeError::bad_param("interval", "must be above 0"));
    }
    if !(lo.is_finite() && hi.is_finite()) || hi < lo {
        return Ok(Vec::new());
    }
    let k0 = (lo / interval).ceil();
    let k1 = (hi / interval).floor();
    if k1 < k0 {
        return Ok(Vec::new());
    }
    if k1 - k0 + 1.0 > MAX_LEVELS as f64 {
        return Err(NodeError::bad_param(
            "interval",
            format!("more than {MAX_LEVELS} contour levels; use a larger interval"),
        ));
    }
    Ok((k0 as i64..=k1 as i64)
        .map(|k| k as f64 * interval)
        .collect())
}

/// The value at `i` as a sortable "is high" test (NaN is low).
#[inline]
fn high(v: f32, level: f32) -> bool {
    v >= level
}

/// A segment: level index and the two edges it joins.
#[derive(Clone, Copy, Debug)]
struct Seg {
    level: u32,
    a: u64,
    b: u64,
}

/// Edge ids: horizontal edge from `(x, y)` to `(x + 1, y)` is `2 (y w + x)`, vertical edge from
/// `(x, y)` to `(x, y + 1)` is `2 (y w + x) + 1`.
#[inline]
fn h_edge(w: u64, x: u64, y: u64) -> u64 {
    2 * (y * w + x)
}
#[inline]
fn v_edge(w: u64, x: u64, y: u64) -> u64 {
    2 * (y * w + x) + 1
}

/// Traces the contours of channel 0 of `f` at `levels` (world metres; see the module docs).
/// `cancel` is polled once per row band.
pub fn trace(
    f: &Field,
    levels: &[f64],
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<Contour>, NodeError> {
    if levels.len() > MAX_LEVELS {
        return Err(NodeError::bad_param("interval", "too many contour levels"));
    }
    if f.w() < 2 || f.h() < 2 || levels.is_empty() {
        return Ok(Vec::new());
    }
    let lv: Vec<f32> = levels.iter().map(|&l| l as f32).collect();
    let segs = march_cells(f, &lv, cancel);
    if cancel() {
        return Err(NodeError::Cancelled);
    }
    let incidence = Incidence::new(&segs);
    let mut out = stitch_chains(f, &segs, &incidence, &lv);
    out.sort_by_key(|c| c.level);
    Ok(out)
}

/// Marching squares: the segments of every cell and level, in row band order.
fn march_cells(f: &Field, lv: &[f32], cancel: &(dyn Fn() -> bool + Sync)) -> Vec<Seg> {
    let (w, h) = (f.w() as usize, f.h() as usize);
    let ch = f.channels.max(1) as usize;
    let data = f.data();
    let at = |x: usize, y: usize| data[(y * w + x) * ch];
    let wu = w as u64;
    let bands = par::map_chunks(h - 1, par::BAND_ROWS as usize, |rows| {
        let mut out = Vec::new();
        if cancel() {
            return out;
        }
        for y in rows {
            for x in 0..w - 1 {
                let corners = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
                let (x, y) = (x as u64, y as u64);
                let edges = [
                    h_edge(wu, x, y),
                    v_edge(wu, x + 1, y),
                    h_edge(wu, x, y + 1),
                    v_edge(wu, x, y),
                ];
                cell_level_segments(corners, edges, lv, &mut out);
            }
        }
        out
    });
    bands.into_iter().flatten().collect()
}

/// The segments of one cell (corners `[v00, v10, v01, v11]`, edges bottom, right, top, left)
/// for every level it crosses.
fn cell_level_segments(corners: [f32; 4], edges: [u64; 4], lv: &[f32], out: &mut Vec<Seg>) {
    let [v00, v10, v01, v11] = corners;
    let (lo, hi) = cell_range(v00, v10, v01, v11);
    // Levels with a crossing: lo < level <= hi (finite corners only; a NaN corner is low, so
    // the range of the finite ones plus "below everything").
    let first = lv.partition_point(|&l| l <= lo);
    for (li, &l) in lv.iter().enumerate().skip(first) {
        if l > hi {
            break;
        }
        cell_segments(corners, l, edges, li as u32, out);
    }
}

/// Which segments touch each (level, edge): incidences sorted by (level, edge, segment).
struct Incidence {
    sorted: Vec<(u32, u64, u32)>,
}

impl Incidence {
    fn new(segs: &[Seg]) -> Self {
        let mut sorted = Vec::with_capacity(segs.len() * 2);
        for (i, s) in segs.iter().enumerate() {
            sorted.push((s.level, s.a, i as u32));
            sorted.push((s.level, s.b, i as u32));
        }
        sorted.sort_unstable();
        Incidence { sorted }
    }

    /// The incidences of one (level, edge).
    fn run(&self, level: u32, edge: u64) -> impl Iterator<Item = &(u32, u64, u32)> {
        let start = self.sorted.partition_point(|e| (e.0, e.1) < (level, edge));
        self.sorted[start..]
            .iter()
            .take_while(move |e| e.0 == level && e.1 == edge)
    }

    /// The other segment on the same (level, edge) as segment `not`, if any.
    fn other(&self, level: u32, edge: u64, not: u32) -> Option<u32> {
        self.run(level, edge).find(|e| e.2 != not).map(|e| e.2)
    }

    /// The number of segments on (level, edge): 1 on the border, 2 inside the grid.
    fn degree(&self, level: u32, edge: u64) -> usize {
        self.run(level, edge).count()
    }
}

/// Joins the segments into polylines by their shared edges. Open chains first (they start at a
/// border edge, degree 1), then loops; both in incidence order, so the result is deterministic.
fn stitch_chains(f: &Field, segs: &[Seg], incidence: &Incidence, lv: &[f32]) -> Vec<Contour> {
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    for pass in 0..2 {
        for &(level, edge, si) in &incidence.sorted {
            if used[si as usize] {
                continue;
            }
            if pass == 0 && incidence.degree(level, edge) != 1 {
                continue;
            }
            let l = lv[level as usize];
            let mut pts = vec![edge_point(f, edge, l)];
            let mut cur = si;
            let mut entry = edge;
            let start_edge = edge;
            let mut closed = false;
            loop {
                used[cur as usize] = true;
                let s = segs[cur as usize];
                let exit = if s.a == entry { s.b } else { s.a };
                if pass == 1 && exit == start_edge {
                    closed = true;
                    break;
                }
                pts.push(edge_point(f, exit, l));
                match incidence.other(level, exit, cur) {
                    Some(n) if !used[n as usize] => {
                        cur = n;
                        entry = exit;
                    }
                    _ => break,
                }
            }
            out.push(Contour {
                level: level as usize,
                points: pts,
                closed,
            });
        }
    }
    out
}

/// The finite min and max of a cell's corners (NaN corners ignored; all NaN gives an empty
/// range).
fn cell_range(a: f32, b: f32, c: f32, d: f32) -> (f32, f32) {
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for v in [a, b, c, d] {
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if lo > hi {
        return (f32::INFINITY, f32::NEG_INFINITY);
    }
    // With a NaN corner (low) a level just above the finite minimum can still cross.
    if [a, b, c, d].iter().any(|v| !v.is_finite()) {
        lo = f32::NEG_INFINITY;
    }
    (lo, hi)
}

/// Segments of one cell. Corners `[v00, v10, v01, v11]`; edges `[bottom, right, top, left]`.
fn cell_segments(v: [f32; 4], l: f32, e: [u64; 4], level: u32, out: &mut Vec<Seg>) {
    let [a, b, c, d] = [high(v[0], l), high(v[1], l), high(v[2], l), high(v[3], l)];
    let bottom = a != b;
    let right = b != d;
    let top = c != d;
    let left = a != c;
    let n = bottom as u8 + right as u8 + top as u8 + left as u8;
    let mut push = |x: u64, y: u64| out.push(Seg { level, a: x, b: y });
    match n {
        2 => {
            let crossed: Vec<u64> = [(bottom, e[0]), (right, e[1]), (top, e[2]), (left, e[3])]
                .iter()
                .filter(|(c, _)| *c)
                .map(|(_, id)| *id)
                .collect();
            push(crossed[0], crossed[1]);
        }
        4 => {
            // Saddle: the centre (mean of the finite corners) decides.
            let fin: Vec<f32> = v.iter().copied().filter(|x| x.is_finite()).collect();
            let mean = if fin.is_empty() {
                f32::NAN
            } else {
                fin.iter().sum::<f32>() / fin.len() as f32
            };
            if high(mean, l) == a {
                // The centre joins v00 and v11: cut off v10 and v01.
                push(e[0], e[1]);
                push(e[3], e[2]);
            } else {
                // Cut off v00 and v11.
                push(e[0], e[3]);
                push(e[1], e[2]);
            }
        }
        _ => {}
    }
}

/// The crossing point of `level` on `edge`, in world metres.
fn edge_point(f: &Field, edge: u64, level: f32) -> [f64; 2] {
    let w = f.w() as u64;
    let ch = f.channels.max(1) as usize;
    let cell = edge / 2;
    let (x, y) = (cell % w, cell / w);
    let (x1, y1) = if edge.is_multiple_of(2) {
        (x + 1, y)
    } else {
        (x, y + 1)
    };
    let d = f.data();
    let va = d[(y * w + x) as usize * ch];
    let vb = d[(y1 * w + x1) as usize * ch];
    let mut t = if va.is_finite() && vb.is_finite() && va != vb {
        ((level - va) / (vb - va)) as f64
    } else if va.is_finite() && !vb.is_finite() {
        // NaN is low: the crossing sits at the finite corner's side.
        0.0
    } else if !va.is_finite() && vb.is_finite() {
        1.0
    } else {
        0.5
    };
    t = t.clamp(0.0, 1.0);
    let r = &f.region;
    let p0 = r.pixel_center(x as i64, y as i64);
    let p1 = r.pixel_center(x1 as i64, y1 as i64);
    [p0.x + (p1.x - p0.x) * t, p0.y + (p1.y - p0.y) * t]
}

/// Douglas-Peucker simplification with tolerance `tol` (metres). Open lines keep both ends;
/// closed lines keep at least three points.
pub fn simplify(c: &Contour, tol: f64) -> Contour {
    let n = c.points.len();
    if tol.is_nan() || tol <= 0.0 || n < 3 {
        return c.clone();
    }
    let pts = &c.points;
    let mut keep = vec![false; n];
    if c.closed {
        // Split at the point farthest from the first one; simplify both halves.
        let far = (1..n)
            .max_by(|&i, &j| {
                dist(pts[0], pts[i])
                    .partial_cmp(&dist(pts[0], pts[j]))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(j.cmp(&i))
            })
            .unwrap_or(n / 2);
        keep[0] = true;
        keep[far] = true;
        dp(pts, 0, far, tol, &mut keep);
        // Second half: far .. n (wrapping to 0).
        let mut ring: Vec<[f64; 2]> = pts[far..].to_vec();
        ring.push(pts[0]);
        let mut k2 = vec![false; ring.len()];
        dp(&ring, 0, ring.len() - 1, tol, &mut k2);
        for (i, k) in k2.iter().enumerate().take(ring.len() - 1) {
            if *k {
                keep[far + i] = true;
            }
        }
        let mut out: Vec<[f64; 2]> = (0..n).filter(|&i| keep[i]).map(|i| pts[i]).collect();
        if out.len() < 3 {
            // Keep a triangle: the first, the farthest and the point farthest from both.
            let third = (1..n)
                .filter(|&i| i != far)
                .max_by(|&i, &j| {
                    let di = seg_dist(pts[i], pts[0], pts[far]);
                    let dj = seg_dist(pts[j], pts[0], pts[far]);
                    di.partial_cmp(&dj)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(j.cmp(&i))
                })
                .unwrap_or(1);
            let mut idx = [0, far, third];
            idx.sort_unstable();
            out = idx.iter().map(|&i| pts[i]).collect();
        }
        Contour {
            level: c.level,
            points: out,
            closed: true,
        }
    } else {
        keep[0] = true;
        keep[n - 1] = true;
        dp(pts, 0, n - 1, tol, &mut keep);
        Contour {
            level: c.level,
            points: (0..n).filter(|&i| keep[i]).map(|i| pts[i]).collect(),
            closed: false,
        }
    }
}

/// Iterative Douglas-Peucker between `a` and `b` (both kept).
fn dp(pts: &[[f64; 2]], a: usize, b: usize, tol: f64, keep: &mut [bool]) {
    let mut stack = vec![(a, b)];
    while let Some((i, j)) = stack.pop() {
        keep[i] = true;
        keep[j] = true;
        if j <= i + 1 {
            continue;
        }
        let mut best = (0.0, i);
        for k in i + 1..j {
            let d = seg_dist(pts[k], pts[i], pts[j]);
            if d > best.0 {
                best = (d, k);
            }
        }
        if best.0 > tol {
            stack.push((best.1, j));
            stack.push((i, best.1));
        }
    }
}

/// Distance from `p` to the segment `a..b`.
pub fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    dist(p, [a[0] + dx * t, a[1] + dy * t])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use proptest::prelude::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    fn never() -> bool {
        false
    }

    /// A cone of height 1000 m at the centre of a 256 px grid of 1 m, falling 10 m per metre.
    fn cone(n: u32) -> Field {
        let r = Region::on_grid(1.0, 0, 0, n, n);
        let c = n as f64 / 2.0;
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (dx, dy) = (x as f64 + 0.5 - c, y as f64 + 0.5 - c);
            (1000.0 - 10.0 * (dx * dx + dy * dy).sqrt()) as f32
        })
    }

    #[test]
    fn levels_are_inside_the_range() {
        assert_eq!(levels(5.0, 31.0, 10.0).unwrap(), vec![10.0, 20.0, 30.0]);
        assert_eq!(levels(10.0, 30.0, 10.0).unwrap(), vec![10.0, 20.0, 30.0]);
        assert_eq!(levels(-25.0, 5.0, 10.0).unwrap(), vec![-20.0, -10.0, 0.0]);
        assert!(levels(1.0, 2.0, 10.0).unwrap().is_empty());
        assert!(levels(f64::NAN, 2.0, 10.0).unwrap().is_empty());
        assert!(levels(0.0, 1.0, 0.0).is_err());
        assert!(levels(0.0, 1e9, 1.0).is_err());
    }

    /// Definition of done: the contours of a cone are closed, one per level, with the length of
    /// the circle (within 0.5 %), and simplification keeps them closed and long enough.
    #[test]
    fn cone_contours_are_closed_with_the_right_count_and_length() {
        let f = cone(256);
        let lv: Vec<f64> = (1..10).map(|k| 100.0 * k as f64).collect();
        // Above the rim (r = 100 m): 0 is at r 100, so levels 100..900 give r 90..10.
        let cs = trace(&f, &lv, &never).unwrap();
        assert_eq!(cs.len(), 9, "one loop per level");
        for (i, c) in cs.iter().enumerate() {
            assert_eq!(c.level, i);
            assert!(c.closed, "level {} is open", lv[i]);
            let r = (1000.0 - lv[i]) / 10.0;
            let want = 2.0 * std::f64::consts::PI * r;
            let got = c.length();
            assert!(
                (got - want).abs() / want < 0.005,
                "level {}: length {got} want {want}",
                lv[i]
            );
            // Every point lies on the circle (within the linear interpolation error).
            for p in &c.points {
                let (dx, dy) = (p[0] - 128.0, p[1] - 128.0);
                let d = (dx * dx + dy * dy).sqrt();
                assert!((d - r).abs() < 0.05, "point {p:?} at {d}, radius {r}");
            }
            let s = simplify(c, 0.25);
            assert!(s.closed && s.points.len() >= 3);
            assert!(s.points.len() < c.points.len());
            assert!((s.length() - want).abs() / want < 0.01);
        }
    }

    #[test]
    fn a_ridge_crossing_the_grid_gives_open_lines_ending_on_the_border() {
        let r = Region::on_grid(2.0, 3, -4, 40, 30);
        let f = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32 * 3.0);
        let cs = trace(&f, &[10.0, 50.0], &never).unwrap();
        assert_eq!(cs.len(), 2);
        for c in &cs {
            assert!(!c.closed);
            assert_eq!(c.points.len(), 30);
            assert!((c.length() - 29.0 * 2.0).abs() < 1e-9);
        }
    }

    #[test]
    fn saddles_and_nan_do_not_dangle() {
        // A checkerboard of saddles and a NaN hole.
        let r = Region::on_grid(1.0, 0, 0, 9, 9);
        let mut f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            if (x + y) % 2 == 0 { 1.0 } else { 0.0 }
        });
        f.set(4, 4, 0, f32::NAN);
        let cs = trace(&f, &[0.5], &never).unwrap();
        check_chains(&f, &cs);
    }

    #[test]
    fn simplify_keeps_open_ends() {
        let c = Contour {
            level: 0,
            points: (0..20).map(|i| [i as f64, 0.01 * (i % 2) as f64]).collect(),
            closed: false,
        };
        let s = simplify(&c, 0.1);
        assert_eq!(s.points, vec![[0.0, 0.0], [19.0, 0.01]]);
        assert_eq!(simplify(&c, 0.0), c);
    }

    /// Every chain is closed, or has both ends on the border of the grid.
    fn check_chains(f: &Field, cs: &[Contour]) {
        let rr = f.region.rect();
        let (x0, y0) = (rr.min.x + 0.5 * f.region.px, rr.min.y + 0.5 * f.region.px);
        let (x1, y1) = (rr.max.x - 0.5 * f.region.px, rr.max.y - 0.5 * f.region.px);
        let on_border = |p: [f64; 2]| {
            (p[0] - x0).abs() < 1e-9
                || (p[0] - x1).abs() < 1e-9
                || (p[1] - y0).abs() < 1e-9
                || (p[1] - y1).abs() < 1e-9
        };
        for c in cs {
            assert!(!c.points.is_empty());
            if !c.closed {
                let a = c.points[0];
                let b = c.points[c.points.len() - 1];
                assert!(on_border(a) && on_border(b), "dangling: {a:?} {b:?}");
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]
        /// No dangling segments on random fields, and the result does not depend on the band
        /// split (traced twice: equal).
        #[test]
        fn random_fields_have_no_dangling_ends(seed in 0u64..10_000, w in 2u32..40, h in 2u32..70) {
            let r = Region::on_grid(1.5, -7, 3, w, h);
            let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
                terrane_core::ops::hash::hash_unit(seed, 1, x as i64, y as i64, 0) * 10.0
            });
            let lv = [2.0, 5.0, 7.5];
            let cs = trace(&f, &lv, &never).unwrap();
            check_chains(&f, &cs);
            prop_assert_eq!(cs, trace(&f, &lv, &never).unwrap());
        }
    }
}
