//! `path.path_offset`: parallel curves. Vector.
//!
//! Every curve is flattened and each vertex moves sideways by `distance` metres (positive: to
//! the left of the drawing direction; on a closed curve drawn anticlockwise that is inwards).
//! The vertex direction is the mean of the two segment normals, lengthened by `1 / cos` of half
//! the turn angle so straight parts stay exactly `distance` apart; the factor is capped at
//! [`MITER_LIMIT`]. With `scale_by_width` the distance is multiplied by the knot width. Loops
//! that appear on tight inner bends are not removed. `sides` = both gives the left and the right
//! curve (left first). Knot values are carried over; the output curves are polylines.

use crate::common::{Dense, FLATTEN_TOL_M, densify, num, to_curve};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::{PathCurve, PathSet};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Longest a corner vertex may move, in units of `distance`.
pub const MITER_LIMIT: f64 = 4.0;

static PARAMS: &[ParamSpec] = &[
    num(
        "distance",
        "Distance",
        (-100_000.0, 100_000.0),
        (-500.0, 500.0),
        100.0,
        Unit::Metres,
    )
    .help("How far to move the curve, in metres. Positive moves it to the left of its direction.")
    .mutation(0.3),
    ParamSpec::new(
        "sides",
        "Sides",
        ParamKind::Enum {
            options: &[("one", "One side"), ("both", "Both sides")],
            default: "one",
        },
    )
    .help("One side gives one moved curve. Both sides gives a curve on each side."),
    ParamSpec::new(
        "scale_by_width",
        "Scale by knot width",
        ParamKind::Bool { default: false },
    )
    .help("Multiply the distance by each knot's width, so wide knots move further."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes curves parallel to the input curves, a set distance to the side. Use it for \
           banks, road edges or rings around an area.",
    params: PARAMS,
    inputs: &[InputSpec::new("path", "Path", PortKind::Path)],
    outputs: &[OutputSpec::new("path", "Path", PortKind::Path)],
    locality: Locality::Vector,
    primary: Some(("path", "path")),
    cost: NodeCost {
        ns_per_px: 0.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("path.path_offset", "Path Offset", "path")
};

/// Offset settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffsetSettings {
    pub distance: f64,
    pub both: bool,
    pub scale_by_width: bool,
}

impl OffsetSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            distance: p.float("distance")?,
            both: p.choice("sides")? == "both",
            scale_by_width: p.bool("scale_by_width")?,
        })
    }
}

/// Unit left normal of the segment `a -> b` (zero for a zero-length segment).
fn left(a: DVec2, b: DVec2) -> DVec2 {
    let d = b - a;
    let l = d.length();
    if l > 0.0 {
        DVec2::new(-d.y, d.x) / l
    } else {
        DVec2::ZERO
    }
}

/// One curve moved by `dist` (times the knot width with `scale_by_width`).
pub fn offset_curve(d: &Dense, dist: f64, scale_by_width: bool) -> PathCurve {
    let n = d.pts.len();
    let mut moved = d.clone();
    if n >= 2 {
        // normals of the segments (closing one included)
        let segs = d.segments();
        let normals: Vec<DVec2> = (0..segs)
            .map(|i| left(d.pts[i], d.pts[(i + 1) % n]))
            .collect();
        for i in 0..n {
            let prev = if i > 0 {
                Some(normals[i - 1])
            } else if d.closed {
                Some(normals[segs - 1])
            } else {
                None
            };
            let next = if i < segs { Some(normals[i]) } else { None };
            let dir = match (prev, next) {
                (Some(a), Some(b)) => {
                    let m = a + b;
                    let ml = m.length();
                    if ml < 1e-12 {
                        // a full turn back: use the incoming normal
                        a
                    } else {
                        let u = m / ml;
                        let c = u.dot(b).max(1.0 / MITER_LIMIT);
                        u / c
                    }
                }
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => DVec2::ZERO,
            };
            let s = if scale_by_width {
                dist * d.width[i] as f64
            } else {
                dist
            };
            moved.pts[i] = d.pts[i] + dir * s;
        }
    }
    to_curve(&moved)
}

/// Every curve of `set` moved.
pub fn offset_set(set: &PathSet, s: &OffsetSettings) -> Result<PathSet, NodeError> {
    let mut out = PathSet::default();
    for c in &set.paths {
        let d = densify(c, FLATTEN_TOL_M)?;
        out.paths
            .push(offset_curve(&d, s.distance, s.scale_by_width));
        if s.both {
            out.paths
                .push(offset_curve(&d, -s.distance, s.scale_by_width));
        }
    }
    let finite = out
        .paths
        .iter()
        .flat_map(|c| &c.knots)
        .all(|k| k.pos.is_finite());
    if !finite {
        return Err(NodeError::Failed("offset gave a non-finite point".into()));
    }
    Ok(out)
}

/// The Path Offset node.
pub struct PathOffset;

impl Node for PathOffset {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let s = OffsetSettings::from_params(ctx.p())?;
        let set = ctx
            .paths("path")
            .ok_or_else(|| NodeError::MissingInput("path".into()))?;
        let out = offset_set(set, &s)?;
        ctx.set("path", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::paths::{CurveKind, Knot};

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

    #[test]
    fn straight_line_moves_left() {
        let d = densify(&curve(&[(0.0, 0.0), (100.0, 0.0)], false), 0.1).unwrap();
        let o = offset_curve(&d, 5.0, false);
        assert_eq!(o.knots[0].pos, DVec2::new(0.0, 5.0));
        assert_eq!(o.knots[1].pos, DVec2::new(100.0, 5.0));
        let r = offset_curve(&d, -5.0, false);
        assert_eq!(r.knots[1].pos, DVec2::new(100.0, -5.0));
    }

    #[test]
    fn square_corners_keep_the_distance() {
        // anticlockwise square: left is inwards
        let d = densify(
            &curve(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], true),
            0.1,
        )
        .unwrap();
        let o = offset_curve(&d, 1.0, false);
        assert!(o.closed);
        let want = [(1.0, 1.0), (9.0, 1.0), (9.0, 9.0), (1.0, 9.0)];
        for (k, w) in o.knots.iter().zip(want) {
            assert!(
                (k.pos - DVec2::new(w.0, w.1)).length() < 1e-12,
                "{:?}",
                k.pos
            );
        }
        let out = offset_curve(&d, -1.0, false);
        assert!((out.knots[0].pos - DVec2::new(-1.0, -1.0)).length() < 1e-12);
    }

    #[test]
    fn width_scaling_both_sides_and_miter_limit() {
        let mut c = curve(&[(0.0, 0.0), (100.0, 0.0)], false);
        c.knots[1].width = 3.0;
        let s = OffsetSettings {
            distance: 2.0,
            both: true,
            scale_by_width: true,
        };
        let o = offset_set(&PathSet { paths: vec![c] }, &s).unwrap();
        assert_eq!(o.paths.len(), 2);
        assert_eq!(o.paths[0].knots[1].pos, DVec2::new(100.0, 6.0));
        assert_eq!(o.paths[1].knots[1].pos, DVec2::new(100.0, -6.0));
        // a hairpin: the corner moves at most MITER_LIMIT * distance
        let d = densify(&curve(&[(0.0, 0.0), (100.0, 0.0), (0.0, 1.0)], false), 0.1).unwrap();
        let h = offset_curve(&d, 1.0, false);
        assert!(h.knots[1].pos.distance(DVec2::new(100.0, 0.0)) <= MITER_LIMIT + 1e-9);
        // knot values come along
        assert_eq!(h.knots.len(), 3);
    }
}
