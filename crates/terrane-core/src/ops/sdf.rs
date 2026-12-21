//! ops::sdf: distance to polylines through a uniform segment grid, and even-odd fill (plan 3.3).
//!
//! Owner: E2.
//!
//! [`SegmentGrid`] stores the segments of a set of polylines in a uniform grid whose cell size is
//! the search radius `max_dist`. A query looks at the 3 x 3 cells around its point, which holds
//! every segment closer than `max_dist`, and returns the nearest one: distance, arc length along
//! its polyline, side and an interpolated per-vertex attribute ([`Nearest`]).
//!
//! Closed polylines also define an area by the **even-odd rule**: a point is inside when a ray
//! towards +x crosses the closed polylines an odd number of times. A segment counts when the
//! ray's height lies in `[min(y0, y1), max(y0, y1))` (half-open, so a shared vertex counts once).
//!
//! Every value is a pure function of the world position, so tiles equal whole (no halo needed).
//! Ties between equally near segments go to the lower segment index.

use crate::error::NodeError;
use crate::field::{Field, FieldKind, Unit};
use crate::ops::par;
use crate::paths::PathSet;
use crate::region::Region;
use glam::DVec2;
use std::collections::HashMap;

/// One polyline in world metres, with an optional attribute per vertex (for example a width).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Polyline {
    pub points: Vec<DVec2>,
    /// Empty, or one value per point.
    pub attrs: Vec<f32>,
    /// Closed: the last point joins the first (it need not repeat it).
    pub closed: bool,
}

impl Polyline {
    /// A polyline without attributes.
    pub fn new(points: Vec<DVec2>, closed: bool) -> Self {
        Self {
            points,
            attrs: Vec::new(),
            closed,
        }
    }

    /// The same polyline with one attribute per point.
    pub fn with_attrs(mut self, attrs: Vec<f32>) -> Self {
        self.attrs = attrs;
        self
    }

    /// The curves of a path set, flattened within `tolerance` metres.
    pub fn from_paths(paths: &PathSet, tolerance: f64) -> Vec<Polyline> {
        paths
            .paths
            .iter()
            .map(|c| {
                let mut pts = c.flatten(tolerance);
                if c.closed && pts.len() > 1 && pts.first() == pts.last() {
                    pts.pop();
                }
                Polyline::new(pts, c.closed)
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: DVec2,
    b: DVec2,
    line: u32,
    /// Index of the segment inside its polyline.
    index: u32,
    /// Arc length of the polyline at `a`.
    arc0: f64,
    attr: [f32; 2],
    closed: bool,
}

/// The nearest segment to a query point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    /// Distance in metres.
    pub dist: f64,
    /// Arc length along the polyline at the nearest point, in metres from its first point.
    pub arc: f64,
    /// +1 left of the segment direction, -1 right, 0 on the line.
    pub side: f64,
    /// Index of the polyline in the input slice.
    pub line: u32,
    /// Index of the segment inside the polyline (segment `i` joins points `i` and `i + 1`).
    pub segment: u32,
    /// Position along the segment, 0..1.
    pub t: f64,
    /// The per-vertex attribute, interpolated at `t` (0 without attributes).
    pub attr: f32,
}

/// Polyline segments in a uniform grid of cell size `max_dist`.
#[derive(Clone, Debug)]
pub struct SegmentGrid {
    max_dist: f64,
    cell: f64,
    segs: Vec<Seg>,
    cells: HashMap<(i64, i64), Vec<u32>>,
    /// Closed segments per horizontal band of height `band_h` (even-odd test).
    band_h: f64,
    bands: HashMap<i64, Vec<u32>>,
}

/// Largest number of cells one segment piece may be split into before the grid gives up.
const MAX_PIECES: f64 = 1.0e7;

/// The most even-odd bands over the extent of the closed lines: a memory cap on the inside test.
const MAX_EVEN_ODD_BANDS: f64 = 65_536.0;

impl SegmentGrid {
    /// Build the grid. `max_dist` (metres, finite, > 0) is the search radius of
    /// [`SegmentGrid::nearest`]. Non-finite points and a wrong attribute count are errors.
    pub fn new(lines: &[Polyline], max_dist: f64) -> Result<Self, NodeError> {
        if !(max_dist.is_finite() && max_dist > 0.0) {
            return Err(NodeError::bad_param(
                "max_dist",
                format!("search radius must be positive and finite, got {max_dist}"),
            ));
        }
        let mut segs = Vec::new();
        for (li, l) in lines.iter().enumerate() {
            if l.points.iter().any(|p| !p.is_finite()) {
                return Err(NodeError::Failed(format!(
                    "polyline {li} has a non-finite point"
                )));
            }
            if !l.attrs.is_empty() && l.attrs.len() != l.points.len() {
                return Err(NodeError::Failed(format!(
                    "polyline {li}: {} attributes for {} points",
                    l.attrs.len(),
                    l.points.len()
                )));
            }
            let n = l.points.len();
            let count = if l.closed && n > 2 {
                n
            } else {
                n.saturating_sub(1)
            };
            let mut arc = 0.0;
            for i in 0..count {
                let j = (i + 1) % n;
                let (a, b) = (l.points[i], l.points[j]);
                let attr = if l.attrs.is_empty() {
                    [0.0, 0.0]
                } else {
                    [l.attrs[i], l.attrs[j]]
                };
                segs.push(Seg {
                    a,
                    b,
                    line: li as u32,
                    index: i as u32,
                    arc0: arc,
                    attr,
                    closed: l.closed && n > 2,
                });
                arc += a.distance(b);
            }
        }
        let cell = max_dist;
        let mut cells: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        let (mut ymin, mut ymax) = (f64::INFINITY, f64::NEG_INFINITY);
        for (si, s) in segs.iter().enumerate() {
            let len = s.a.distance(s.b);
            let pieces = (len / cell).ceil().clamp(1.0, MAX_PIECES) as u32;
            for k in 0..pieces {
                let p0 = s.a.lerp(s.b, k as f64 / pieces as f64);
                let p1 = s.a.lerp(s.b, (k + 1) as f64 / pieces as f64);
                let c0 = (p0.min(p1) / cell).floor();
                let c1 = (p0.max(p1) / cell).floor();
                for cy in c0.y as i64..=c1.y as i64 {
                    for cx in c0.x as i64..=c1.x as i64 {
                        let v = cells.entry((cx, cy)).or_default();
                        if v.last() != Some(&(si as u32)) {
                            v.push(si as u32);
                        }
                    }
                }
            }
            if s.closed {
                ymin = ymin.min(s.a.y.min(s.b.y));
                ymax = ymax.max(s.a.y.max(s.b.y));
            }
        }
        // Even-odd bands: about one band per cell, at most 65,536 bands over the closed extent.
        let band_h = if ymax > ymin {
            cell.max((ymax - ymin) / MAX_EVEN_ODD_BANDS)
        } else {
            cell
        };
        let mut bands: HashMap<i64, Vec<u32>> = HashMap::new();
        for (si, s) in segs.iter().enumerate().filter(|(_, s)| s.closed) {
            let b0 = (s.a.y.min(s.b.y) / band_h).floor() as i64;
            let b1 = (s.a.y.max(s.b.y) / band_h).floor() as i64;
            for b in b0..=b1 {
                bands.entry(b).or_default().push(si as u32);
            }
        }
        Ok(Self {
            max_dist,
            cell,
            segs,
            cells,
            band_h,
            bands,
        })
    }

    /// The search radius.
    pub fn max_dist(&self) -> f64 {
        self.max_dist
    }

    /// Number of segments.
    pub fn len(&self) -> usize {
        self.segs.len()
    }

    /// True if there are no segments.
    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }

    /// The nearest segment to `p` within `max_dist`, `None` if there is none.
    pub fn nearest(&self, p: DVec2) -> Option<Nearest> {
        let c = (p / self.cell).floor();
        let (cx, cy) = (c.x as i64, c.y as i64);
        let mut best: Option<(f64, u32, f64)> = None; // (dist^2, seg, t)
        for dy in -1..=1 {
            for dx in -1..=1 {
                let Some(list) = self.cells.get(&(cx + dx, cy + dy)) else {
                    continue;
                };
                for &si in list {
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
            }
        }
        let (d2, si, t) = best?;
        let dist = d2.sqrt();
        if dist > self.max_dist {
            return None;
        }
        let s = &self.segs[si as usize];
        let dir = s.b - s.a;
        let cross = dir.perp_dot(p - s.a);
        Some(Nearest {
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
            attr: s.attr[0] + (s.attr[1] - s.attr[0]) * t as f32,
        })
    }

    /// Every segment within `radius` of `p` (at most `max_dist` is searched), each once, in
    /// segment order. Use it to blend values of nearby segments without seams where the nearest
    /// segment changes.
    pub fn within(&self, p: DVec2, radius: f64) -> Vec<Nearest> {
        let r = radius.min(self.max_dist);
        let r2 = r * r;
        let c = (p / self.cell).floor();
        let (cx, cy) = (c.x as i64, c.y as i64);
        let mut ids: Vec<u32> = Vec::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                if let Some(list) = self.cells.get(&(cx + dx, cy + dy)) {
                    ids.extend_from_slice(list);
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .filter_map(|si| {
                let s = &self.segs[si as usize];
                let (d2, t) = point_segment(p, s.a, s.b);
                if d2 > r2 {
                    return None;
                }
                let dir = s.b - s.a;
                let cross = dir.perp_dot(p - s.a);
                Some(Nearest {
                    dist: d2.sqrt(),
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
                    attr: s.attr[0] + (s.attr[1] - s.attr[0]) * t as f32,
                })
            })
            .collect()
    }

    /// Even-odd inside test against the closed polylines.
    pub fn inside(&self, p: DVec2) -> bool {
        let b = (p.y / self.band_h).floor() as i64;
        let Some(list) = self.bands.get(&b) else {
            return false;
        };
        let mut odd = false;
        for &si in list {
            let s = &self.segs[si as usize];
            if (s.a.y <= p.y) != (s.b.y <= p.y) {
                let x = s.a.x + (p.y - s.a.y) * (s.b.x - s.a.x) / (s.b.y - s.a.y);
                if x > p.x {
                    odd = !odd;
                }
            }
        }
        odd
    }

    /// Distance to the nearest segment, negative inside closed polylines (even-odd), clamped to
    /// `+-max_dist`.
    pub fn signed_distance(&self, p: DVec2) -> f64 {
        let d = self.nearest(p).map_or(self.max_dist, |n| n.dist);
        if self.inside(p) { -d } else { d }
    }
}

/// Squared distance from `p` to segment `ab` and the parameter `t` of the nearest point.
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

fn per_pixel(out: Region, kind: FieldKind, f: impl Fn(DVec2) -> f32 + Sync) -> Field {
    let mut dst = Field::new(kind, out);
    let w = out.w as usize;
    par::for_rows_mut(&mut dst, |rows, band| {
        for (k, y) in rows.enumerate() {
            for (x, v) in band[k * w..(k + 1) * w].iter_mut().enumerate() {
                *v = f(out.pixel_center(x as i64, y as i64));
            }
        }
    });
    dst
}

/// Distance in metres from each pixel centre of `out` to the nearest segment, `max_dist` where
/// none is within reach. A Scalar field in metres.
pub fn distance_field(grid: &SegmentGrid, out: Region) -> Field {
    let m = grid.max_dist;
    per_pixel(out, FieldKind::Scalar, |p| {
        grid.nearest(p).map_or(m, |n| n.dist) as f32
    })
    .with_unit(Unit::Metres)
}

/// [`SegmentGrid::signed_distance`] at each pixel centre of `out`. A Scalar field in metres.
pub fn signed_distance_field(grid: &SegmentGrid, out: Region) -> Field {
    per_pixel(out, FieldKind::Scalar, |p| grid.signed_distance(p) as f32).with_unit(Unit::Metres)
}

/// Even-odd fill of the closed polylines at the pixel centres of `out`: 1 inside, 0 outside.
pub fn fill_mask(grid: &SegmentGrid, out: Region) -> Field {
    per_pixel(
        out,
        FieldKind::Mask,
        |p| if grid.inside(p) { 1.0 } else { 0.0 },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{Knot, PathCurve};

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    #[test]
    fn point_and_segment_distance() {
        let g = SegmentGrid::new(
            &[Polyline::new(vec![v(0.0, 0.0), v(10.0, 0.0)], false).with_attrs(vec![1.0, 3.0])],
            5.0,
        )
        .unwrap();
        assert_eq!(g.len(), 1);
        let n = g.nearest(v(4.0, 3.0)).unwrap();
        assert_eq!(n.dist, 3.0);
        assert_eq!(n.arc, 4.0);
        assert_eq!(n.side, 1.0);
        assert!((n.t - 0.4).abs() < 1e-12);
        assert!((n.attr - 1.8).abs() < 1e-6);
        let r = g.nearest(v(4.0, -2.0)).unwrap();
        assert_eq!((r.dist, r.side), (2.0, -1.0));
        // Past the end: distance to the end point.
        let e = g.nearest(v(13.0, 4.0)).unwrap();
        assert_eq!(e.dist, 5.0);
        assert_eq!(e.t, 1.0);
        assert_eq!(e.arc, 10.0);
        // Out of reach.
        assert!(g.nearest(v(4.0, 5.5)).is_none());
        // A single point polyline has no segment.
        let p = SegmentGrid::new(&[Polyline::new(vec![v(1.0, 1.0)], false)], 1.0).unwrap();
        assert!(p.is_empty());
        assert!(p.nearest(v(1.0, 1.0)).is_none());
        // Degenerate segment: a point.
        let d =
            SegmentGrid::new(&[Polyline::new(vec![v(1.0, 1.0), v(1.0, 1.0)], false)], 9.0).unwrap();
        assert_eq!(d.nearest(v(4.0, 5.0)).unwrap().dist, 5.0);
    }

    #[test]
    fn long_segments_and_arc_length() {
        let l = Polyline::new(vec![v(-500.0, 0.0), v(500.0, 0.0), v(500.0, 300.0)], false);
        let g = SegmentGrid::new(&[l], 2.0).unwrap();
        assert_eq!(g.max_dist(), 2.0);
        let n = g.nearest(v(123.4, 1.5)).unwrap();
        assert!((n.dist - 1.5).abs() < 1e-12);
        assert!((n.arc - 623.4).abs() < 1e-9);
        let m = g.nearest(v(499.0, 100.0)).unwrap();
        assert_eq!((m.segment, m.side), (1, 1.0));
        assert!((m.arc - 1100.0).abs() < 1e-9);
    }

    #[test]
    fn brute_force_nearest() {
        let pts: Vec<DVec2> = (0..40)
            .map(|i| {
                let a = i as f64 * 0.37;
                v(
                    fmath_cos(a) * (20.0 + i as f64),
                    fmath_sin(a) * (15.0 + 0.5 * i as f64),
                )
            })
            .collect();
        let line = Polyline::new(pts.clone(), false);
        let g = SegmentGrid::new(std::slice::from_ref(&line), 6.0).unwrap();
        for qy in -40..40 {
            for qx in -40..40 {
                let p = v(qx as f64 + 0.25, qy as f64 * 1.1);
                let best = pts
                    .windows(2)
                    .map(|w| point_segment(p, w[0], w[1]).0.sqrt())
                    .fold(f64::INFINITY, f64::min);
                match g.nearest(p) {
                    Some(n) => assert_eq!(n.dist, best),
                    None => assert!(best > 6.0),
                }
            }
        }
    }

    fn fmath_cos(x: f64) -> f64 {
        crate::ops::fmath::cos64(x)
    }
    fn fmath_sin(x: f64) -> f64 {
        crate::ops::fmath::sin64(x)
    }

    #[test]
    fn closed_path_sign_and_fill() {
        let sq = Polyline::new(
            vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)],
            true,
        );
        let g = SegmentGrid::new(&[sq], 3.0).unwrap();
        assert!(g.inside(v(5.0, 5.0)));
        assert!(!g.inside(v(-1.0, 5.0)));
        assert!(!g.inside(v(11.0, 5.0)));
        assert!(!g.inside(v(5.0, 50.0)));
        assert_eq!(g.signed_distance(v(5.0, 9.0)), -1.0);
        assert_eq!(g.signed_distance(v(5.0, 12.0)), 2.0);
        assert_eq!(g.signed_distance(v(5.0, 5.0)), -3.0); // clamped
        assert_eq!(g.signed_distance(v(5.0, 50.0)), 3.0);
        // Fill of the square on a 1 m grid: exactly 100 pixels.
        let r = Region::on_grid(1.0, -5, -5, 20, 20);
        let m = fill_mask(&g, r);
        let n: f32 = m.data().iter().sum();
        assert_eq!(n, 100.0);
        // Even-odd: a hole.
        let outer = Polyline::new(
            vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)],
            true,
        );
        let hole = Polyline::new(
            vec![v(3.0, 3.0), v(7.0, 3.0), v(7.0, 7.0), v(3.0, 7.0)],
            true,
        );
        let gh = SegmentGrid::new(&[outer, hole], 1.0).unwrap();
        assert!(!gh.inside(v(5.0, 5.0)));
        assert!(gh.inside(v(1.0, 5.0)));
        assert_eq!(fill_mask(&gh, r).data().iter().sum::<f32>(), 84.0);
        // Open polylines never fill.
        let open = SegmentGrid::new(
            &[Polyline::new(
                vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)],
                false,
            )],
            1.0,
        )
        .unwrap();
        assert!(!open.inside(v(8.0, 2.0)));
    }

    #[test]
    fn fields_and_tiles() {
        let tri = Polyline::new(vec![v(3.0, 2.0), v(40.0, 9.0), v(15.0, 37.0)], true);
        let g = SegmentGrid::new(&[tri], 8.0).unwrap();
        let out = Region::on_grid(0.75, -4, -3, 70, 60);
        let whole_d = distance_field(&g, out);
        let whole_s = signed_distance_field(&g, out);
        let whole_m = fill_mask(&g, out);
        assert_eq!(whole_d.unit, Unit::Metres);
        for (tx, ty, tw, th) in [(-4, -3, 23, 19), (19, 16, 31, 27), (50, 43, 16, 14)] {
            let t = Region::on_grid(0.75, tx, ty, tw, th);
            assert!(distance_field(&g, t).bits_eq(&whole_d.crop(&t).unwrap()));
            assert!(signed_distance_field(&g, t).bits_eq(&whole_s.crop(&t).unwrap()));
            assert!(fill_mask(&g, t).bits_eq(&whole_m.crop(&t).unwrap()));
        }
        for (d, s) in whole_d.data().iter().zip(whole_s.data()) {
            assert_eq!(d.abs(), s.abs());
        }
    }

    #[test]
    fn errors_and_paths() {
        assert!(SegmentGrid::new(&[], 0.0).is_err());
        assert!(SegmentGrid::new(&[], f64::INFINITY).is_err());
        let bad = Polyline::new(vec![v(0.0, f64::NAN), v(1.0, 1.0)], false);
        assert!(SegmentGrid::new(&[bad], 1.0).is_err());
        let attrs = Polyline::new(vec![v(0.0, 0.0), v(1.0, 1.0)], false).with_attrs(vec![1.0]);
        assert!(SegmentGrid::new(&[attrs], 1.0).is_err());
        let ps = PathSet {
            paths: vec![PathCurve {
                knots: vec![
                    Knot::at(v(0.0, 0.0)),
                    Knot::at(v(4.0, 0.0)),
                    Knot::at(v(4.0, 4.0)),
                ],
                closed: true,
                ..PathCurve::default()
            }],
        };
        let lines = Polyline::from_paths(&ps, 0.1);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].closed);
        assert_eq!(lines[0].points.len(), 3);
        let g = SegmentGrid::new(&lines, 1.0).unwrap();
        assert!(g.inside(v(3.0, 1.0)));
    }
}
