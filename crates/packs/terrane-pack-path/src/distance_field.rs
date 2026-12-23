//! `path.distance_field`: distance to the nearest curve in metres. Pointwise.
//!
//! `distance` is the distance from the pixel centre to the nearest point of any curve, capped at
//! `max_distance`. With `signed` it is negative inside closed curves (even-odd rule).
//! `falloff` is `1 - smoothstep(0, max_distance, |distance|)`: 1 on the curve, 0 at the cap.
//! A single knot counts as a point. Every pixel is a function of its world position only.

use crate::common::{CurveIndex, FLATTEN_TOL_M, Query, densify_all, num, render_query};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::PathSet;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    num(
        "max_distance",
        "Max distance",
        (1.0, 100_000.0),
        (100.0, 3000.0),
        1000.0,
        Unit::Metres,
    )
    .help("Distances are capped here, in metres. Larger values are slower on long curves.")
    .mutation(0.3),
    ParamSpec::new("signed", "Signed", ParamKind::Bool { default: false })
        .help("Makes the distance negative inside closed curves."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Distance from every point to the nearest curve, in metres. Falloff goes from 1 on \
           the curve to 0 at the max distance.",
    params: PARAMS,
    inputs: &[InputSpec::new("path", "Path", PortKind::Path)],
    outputs: &[
        OutputSpec::new("distance", "Distance", PortKind::Scalar),
        OutputSpec::new("falloff", "Falloff", PortKind::Mask),
    ],
    locality: Locality::Pointwise,
    cost: NodeCost {
        ns_per_px: 19.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 2,
    },
    ..NodeSpec::new("path.distance_field", "Distance Field", "path")
};

/// Distance Field settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistanceSettings {
    pub max_distance: f64,
    pub signed: bool,
}

impl DistanceSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            max_distance: p.float("max_distance")?.max(1.0),
            signed: p.bool("signed")?,
        })
    }
}

/// The curve index of `set` (`None` for no curve).
pub fn index_for(set: &PathSet, s: &DistanceSettings) -> Result<Option<CurveIndex>, NodeError> {
    let curves: Vec<_> = densify_all(set, FLATTEN_TOL_M)?
        .into_iter()
        .filter(|d| !d.pts.is_empty())
        .collect();
    if curves.is_empty() {
        return Ok(None);
    }
    CurveIndex::new(curves, s.max_distance).map(Some)
}

/// `(distance, falloff)` at `p` (the per-point path).
pub fn value(ix: Option<&CurveIndex>, s: &DistanceSettings, p: DVec2) -> (f32, f32) {
    let q = match ix {
        None => Query {
            inside: false,
            hit: None,
        },
        Some(ix) => ix.query(p),
    };
    value_from(&q, s)
}

/// `(distance, falloff)` from a curve query.
pub fn value_from(q: &Query, s: &DistanceSettings) -> (f32, f32) {
    let m = s.max_distance;
    let d = q.hit.map_or(m, |h| h.near.dist);
    let inside = s.signed && q.inside;
    let fall = 1.0 - fmath::smoothstep(0.0, m as f32, d as f32);
    (if inside { -d as f32 } else { d as f32 }, fall)
}

/// The Distance Field node.
pub struct DistanceField;

impl Node for DistanceField {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = DistanceSettings::from_params(ctx.p())?;
        let set = ctx
            .paths("path")
            .ok_or_else(|| NodeError::MissingInput("path".into()))?;
        let ix = index_for(set, &s)?;
        let mut dist = Field::new(FieldKind::Scalar, r).with_unit(Unit::Metres);
        let mut fall = Field::new(FieldKind::Mask, r);
        match &ix {
            None => {
                ctx.warn("Distance Field: no curve, every distance is the max distance".into());
                dist = Field::filled(FieldKind::Scalar, r, s.max_distance as f32)
                    .with_unit(Unit::Metres);
            }
            Some(ix) => {
                render_query(
                    ctx,
                    r,
                    ix,
                    &mut [&mut dist, &mut fall],
                    |x, _, _, q, rows| {
                        let (d, f) = value_from(&q, &s);
                        rows[0][x] = d;
                        rows[1][x] = f;
                    },
                )?;
            }
        }
        ctx.set("distance", dist);
        ctx.set("falloff", fall);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::paths::{CurveKind, Knot, PathCurve};
    use terrane_core::region::Region;

    fn set(pts: &[(f64, f64)], closed: bool) -> PathSet {
        PathSet {
            paths: vec![PathCurve {
                knots: pts
                    .iter()
                    .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
                    .collect(),
                closed,
                kind: CurveKind::Polyline,
            }],
        }
    }

    #[test]
    fn analytic_distances() {
        let s = DistanceSettings {
            max_distance: 50.0,
            signed: true,
        };
        let sq = set(
            &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)],
            true,
        );
        let ix = index_for(&sq, &s).unwrap().unwrap();
        let (d, f) = value(Some(&ix), &s, DVec2::new(50.0, 10.0));
        assert_eq!(d, -10.0);
        assert!(f > 0.8 && f < 1.0);
        assert_eq!(value(Some(&ix), &s, DVec2::new(130.0, 50.0)).0, 30.0);
        assert_eq!(value(Some(&ix), &s, DVec2::new(500.0, 50.0)), (50.0, 0.0));
        assert_eq!(value(None, &s, DVec2::ZERO), (50.0, 0.0));
        // a point
        let p = set(&[(0.0, 0.0)], false);
        let ix = index_for(&p, &s).unwrap().unwrap();
        assert_eq!(value(Some(&ix), &s, DVec2::new(3.0, 4.0)).0, 5.0);
    }

    #[test]
    fn node_outputs_both_fields() {
        let r = Region::on_grid(2.0, 0, 0, 32, 32);
        let p = Params::defaults(PARAMS).with("max_distance", ParamValue::Float(20.0));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("path", set(&[(0.0, 31.0), (64.0, 31.0)], false));
        b.run(&DistanceField).unwrap();
        let d = b.output_field("distance").unwrap();
        assert_eq!(d.unit, Unit::Metres);
        assert_eq!(d.get(5, 15, 0), Some(0.0));
        assert_eq!(d.get(5, 0, 0), Some(20.0));
        let f = b.output_field("falloff").unwrap();
        assert_eq!(f.get(5, 15, 0), Some(1.0));
    }
}
