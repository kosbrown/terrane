//! Paths: Bezier curves with per-knot attributes (plan 2.2).
//!
//! Owner: E0b. Flattening uses `kurbo`: for drawing at `max(0.25 * px, 0.05 m)`
//! ([`draw_tolerance`]), for global work at a fixed 0.5 m ([`GLOBAL_TOLERANCE_M`]).

use crate::region::DRect;
use glam::DVec2;
use kurbo::{BezPath, PathEl, Point};
use serde::{Deserialize, Serialize};

/// Flattening tolerance for global work in metres.
pub const GLOBAL_TOLERANCE_M: f64 = 0.5;

/// Flattening tolerance for drawing at pixel size `px`: `max(0.25 * px, 0.05 m)`.
pub fn draw_tolerance(px: f64) -> f64 {
    (0.25 * px).max(0.05)
}

/// How the knots of a curve are joined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurveKind {
    /// Cubic Bezier segments through the knots with their handles.
    #[default]
    Bezier,
    /// Straight segments; handles are ignored.
    Polyline,
}

/// One knot. Handles are offsets from `pos` in metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Knot {
    pub pos: DVec2,
    pub handle_in: DVec2,
    pub handle_out: DVec2,
    pub elevation: Option<f32>,
    pub width: f32,
    pub strength: f32,
    pub corner: bool,
    pub attrs: [f32; 4],
}

impl Knot {
    /// A knot at `pos` with zero handles, width 1 m and strength 1.
    pub fn at(pos: DVec2) -> Self {
        Self {
            pos,
            handle_in: DVec2::ZERO,
            handle_out: DVec2::ZERO,
            elevation: None,
            width: 1.0,
            strength: 1.0,
            corner: false,
            attrs: [0.0; 4],
        }
    }
}

/// One curve.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PathCurve {
    pub knots: Vec<Knot>,
    pub closed: bool,
    pub kind: CurveKind,
}

/// A set of curves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PathSet {
    pub paths: Vec<PathCurve>,
}

fn pt(v: DVec2) -> Point {
    Point::new(v.x, v.y)
}

impl PathCurve {
    /// The curve as a kurbo path in world metres.
    pub fn to_bez(&self) -> BezPath {
        let mut b = BezPath::new();
        let Some(first) = self.knots.first() else {
            return b;
        };
        b.move_to(pt(first.pos));
        let n = self.knots.len();
        let segs = if self.closed && n > 1 {
            n
        } else {
            n.saturating_sub(1)
        };
        for i in 0..segs {
            let a = &self.knots[i];
            let c = &self.knots[(i + 1) % n];
            match self.kind {
                CurveKind::Polyline => b.line_to(pt(c.pos)),
                CurveKind::Bezier => {
                    b.curve_to(pt(a.pos + a.handle_out), pt(c.pos + c.handle_in), pt(c.pos))
                }
            }
        }
        if self.closed && n > 1 {
            b.close_path();
        }
        b
    }

    /// Flattened points within `tolerance` metres. A closed curve repeats its first point at the end.
    pub fn flatten(&self, tolerance: f64) -> Vec<DVec2> {
        let mut out = Vec::new();
        let mut start = None;
        kurbo::flatten(self.to_bez(), tolerance.max(1e-6), |el| match el {
            PathEl::MoveTo(p) => {
                start = Some(p);
                out.push(DVec2::new(p.x, p.y));
            }
            PathEl::LineTo(p) => out.push(DVec2::new(p.x, p.y)),
            PathEl::ClosePath => {
                if let Some(s) = start {
                    let s = DVec2::new(s.x, s.y);
                    if out.last() != Some(&s) {
                        out.push(s);
                    }
                }
            }
            _ => {}
        });
        out
    }

    /// Length of the flattened curve at `tolerance`.
    pub fn length(&self, tolerance: f64) -> f64 {
        self.flatten(tolerance)
            .windows(2)
            .map(|w| w[0].distance(w[1]))
            .sum()
    }
}

impl PathSet {
    /// Number of curves.
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Bounding box of the control polygon (knots and handles), `None` for no knots. Contains
    /// the curves because Bezier curves lie in the hull of their control points.
    pub fn bounds(&self) -> Option<DRect> {
        let mut it = self.paths.iter().flat_map(|c| {
            c.knots
                .iter()
                .flat_map(|k| [k.pos, k.pos + k.handle_in, k.pos + k.handle_out])
        });
        let first = it.next()?;
        let (min, max) = it.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
        Some(DRect { min, max })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(closed: bool, kind: CurveKind) -> PathCurve {
        PathCurve {
            knots: [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
                .iter()
                .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
                .collect(),
            closed,
            kind,
        }
    }

    #[test]
    fn tolerances() {
        assert_eq!(draw_tolerance(0.0625), 0.05);
        assert_eq!(draw_tolerance(4.0), 1.0);
        assert_eq!(GLOBAL_TOLERANCE_M, 0.5);
    }

    #[test]
    fn polyline_square_length() {
        assert!((square(false, CurveKind::Polyline).length(0.1) - 30.0).abs() < 1e-9);
        let closed = square(true, CurveKind::Polyline);
        let pts = closed.flatten(0.1);
        assert_eq!(pts.first(), pts.last());
        assert!((closed.length(0.1) - 40.0).abs() < 1e-9);
    }

    #[test]
    fn bezier_with_zero_handles_is_straight() {
        assert!((square(false, CurveKind::Bezier).length(0.01) - 30.0).abs() < 1e-6);
    }

    #[test]
    fn bezier_quarter_circle_length() {
        // Standard cubic approximation of a quarter circle of radius 100.
        let k = 0.552_284_749_8 * 100.0;
        let mut a = Knot::at(DVec2::new(100.0, 0.0));
        a.handle_out = DVec2::new(0.0, k);
        let mut b = Knot::at(DVec2::new(0.0, 100.0));
        b.handle_in = DVec2::new(k, 0.0);
        let c = PathCurve {
            knots: vec![a, b],
            closed: false,
            kind: CurveKind::Bezier,
        };
        let len = c.length(0.01);
        let quarter = std::f64::consts::FRAC_PI_2 * 100.0;
        assert!((len - quarter).abs() < 0.1, "{len}");
    }

    #[test]
    fn empty_and_bounds() {
        assert!(PathCurve::default().flatten(1.0).is_empty());
        let s = PathSet {
            paths: vec![square(true, CurveKind::Bezier)],
        };
        assert_eq!(s.len(), 1);
        assert!(!s.is_empty());
        let b = s.bounds().unwrap();
        assert_eq!(b.min, DVec2::ZERO);
        assert_eq!(b.max, DVec2::splat(10.0));
        assert!(PathSet::default().bounds().is_none());
    }

    #[test]
    fn json_round_trip() {
        let mut s = PathSet {
            paths: vec![square(true, CurveKind::Bezier)],
        };
        s.paths[0].knots[1].elevation = Some(12.25);
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<PathSet>(&j).unwrap(), s);
    }
}
