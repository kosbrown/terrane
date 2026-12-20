//! `path.path_resample`: even knot spacing. Vector.
//!
//! Every curve is flattened (Bezier curves within [`FLATTEN_TOL_M`]) and walked by arc length.
//! New knots sit every `spacing` metres (or `count` knots per curve), so the segments have equal
//! length; the last segment of an open curve ends on its last point. Width, strength, elevation
//! and the extra knot values are interpolated by arc length. The output curves are polylines.

use crate::common::{Dense, FLATTEN_TOL_M, densify, num};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::Node;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::paths::{CurveKind, PathCurve, PathSet};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Most knots one curve may get.
pub const MAX_KNOTS: usize = 100_000;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: &[("spacing", "Spacing"), ("count", "Count")],
            default: "spacing",
        },
    )
    .help("Place knots a fixed distance apart, or give each curve a fixed number of knots."),
    num(
        "spacing",
        "Spacing",
        (0.5, 100_000.0),
        (20.0, 1000.0),
        100.0,
        Unit::Metres,
    )
    .help("Distance between knots in metres. The ends of open curves are kept.")
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("spacing"),
    })
    .mutation(0.3),
    ParamSpec::new(
        "count",
        "Count",
        ParamKind::Int {
            min: 2,
            max: 10_000,
            default: 16,
        },
    )
    .help("Number of knots per curve.")
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("count"),
    }),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Puts knots at even distances along each curve. Use it before Path Offset, or to give \
           a hand-drawn curve regular knots.",
    params: PARAMS,
    inputs: &[InputSpec::new("path", "Path", PortKind::Path)],
    outputs: &[OutputSpec::new("path", "Path", PortKind::Path)],
    locality: Locality::Vector,
    primary: Some(("path", "path")),
    cost: NodeCost {
        ns_per_px: 0.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("path.path_resample", "Path Resample", "path")
};

/// How many segments a curve of `len` metres gets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Spacing(f64),
    Count(u32),
}

impl Step {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(match p.choice("mode")? {
            "count" => Step::Count(p.int("count")?.clamp(2, 10_000) as u32),
            _ => Step::Spacing(p.float("spacing")?.max(0.5)),
        })
    }
}

/// One curve resampled.
pub fn resample_curve(d: &Dense, step: Step) -> PathCurve {
    let mut out = PathCurve {
        knots: Vec::new(),
        closed: d.closed,
        kind: CurveKind::Polyline,
    };
    if d.pts.len() < 2 {
        out.knots = (0..d.pts.len()).map(|i| d.knot(i)).collect();
        return out;
    }
    let len = d.length();
    let segs = match step {
        Step::Spacing(s) => ((len / s).round() as usize).max(1),
        // closed: `count` knots means `count` segments; open: `count - 1`
        Step::Count(c) => {
            if d.closed {
                c as usize
            } else {
                c as usize - 1
            }
        }
    }
    .clamp(if d.closed { 3 } else { 1 }, MAX_KNOTS);
    let knots = if d.closed { segs } else { segs + 1 };
    out.knots = (0..knots)
        .map(|k| d.at_arc(len * k as f64 / segs as f64))
        .collect();
    out
}

/// Every curve of `set` resampled.
pub fn resample_set(set: &PathSet, step: Step) -> Result<PathSet, NodeError> {
    let mut out = PathSet::default();
    for c in &set.paths {
        out.paths
            .push(resample_curve(&densify(c, FLATTEN_TOL_M)?, step));
    }
    Ok(out)
}

/// The Path Resample node.
pub struct PathResample;

impl Node for PathResample {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let step = Step::from_params(ctx.p())?;
        let set = ctx
            .paths("path")
            .ok_or_else(|| NodeError::MissingInput("path".into()))?;
        let out = resample_set(set, step)?;
        ctx.set("path", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;
    use terrane_core::paths::Knot;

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
    fn open_line_gets_even_spacing_and_keeps_ends() {
        let mut c = curve(&[(0.0, 0.0), (100.0, 0.0), (100.0, 50.0)], false);
        c.knots[0].elevation = Some(0.0);
        c.knots[2].elevation = Some(150.0);
        let d = densify(&c, 0.1).unwrap();
        let r = resample_curve(&d, Step::Spacing(10.0));
        assert_eq!(r.knots.len(), 16);
        assert_eq!(r.knots[0].pos, DVec2::ZERO);
        assert!((r.knots[15].pos - DVec2::new(100.0, 50.0)).length() < 1e-9);
        for w in r.knots.windows(2) {
            // straight parts: exactly 10 m; the corner cuts one segment short
            let l = w[0].pos.distance(w[1].pos);
            assert!(l <= 10.0 + 1e-9 && l > 7.0, "{l}");
        }
        // elevation by arc length: at arc 50 -> 50
        assert!((r.knots[5].elevation.unwrap() - 50.0).abs() < 1e-3);
    }

    #[test]
    fn closed_count_and_short_curves() {
        let c = curve(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], true);
        let d = densify(&c, 0.1).unwrap();
        let r = resample_curve(&d, Step::Count(8));
        assert!(r.closed);
        assert_eq!(r.knots.len(), 8);
        assert!((r.knots[1].pos - DVec2::new(5.0, 0.0)).length() < 1e-9);
        assert!((r.knots[7].pos - DVec2::new(0.0, 5.0)).length() < 1e-9);
        // a closed curve keeps at least 3 knots
        assert_eq!(resample_curve(&d, Step::Spacing(1000.0)).knots.len(), 3);
        let one = densify(&curve(&[(1.0, 1.0)], false), 0.1).unwrap();
        assert_eq!(resample_curve(&one, Step::Spacing(5.0)).knots.len(), 1);
        let set = PathSet {
            paths: vec![c, curve(&[(0.0, 0.0), (0.0, 30.0)], false)],
        };
        let r = resample_set(&set, Step::Count(4)).unwrap();
        assert_eq!(r.paths[1].knots.len(), 4);
        assert!((r.paths[1].knots[1].pos.y - 10.0).abs() < 1e-9);
    }
}
