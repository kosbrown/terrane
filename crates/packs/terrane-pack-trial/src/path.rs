//! `trial.path`: the Vector trial node. Output `paths` is the `paths` parameter (curves drawn in
//! the viewport) followed by the curves of the optional `paths` input, every knot moved by up to
//! `jitter` metres (hash of the seed, the curve and the knot index). With neither, `count`
//! closed rings around the world centre are made. The result does not depend on any region.

use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::{combine_seeds, hash, to_signed};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

use crate::common::metres;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "paths",
        "Curves",
        ParamKind::Paths {
            closed: None,
            per_knot: &["width"],
        },
    ),
    ParamSpec::new("seed", "Seed", ParamKind::Seed),
    ParamSpec::new(
        "count",
        "Rings",
        ParamKind::Int {
            min: 1,
            max: 8,
            default: 3,
        },
    ),
    metres("jitter", "Jitter", (0.0, 1000.0), (0.0, 300.0), 80.0),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial Vector node: curves from the parameter, the input or generated rings.",
    params: PARAMS,
    inputs: &[InputSpec::new("paths", "Curves", PortKind::Path).optional()],
    outputs: &[OutputSpec::new("paths", "Curves", PortKind::Path)],
    locality: Locality::Vector,
    primary: Some(("paths", "paths")),
    ..NodeSpec::new("trial.path", "Trial Path", "trial")
};

/// Knots per generated ring.
pub const RING_KNOTS: usize = 12;

/// `count` closed rings around the world centre (radii 10 %, 20 % ... of the world width).
pub fn rings(w: &WorldInfo, count: u32) -> PathSet {
    let c = (w.rect.min + w.rect.max) * 0.5;
    let size = (w.rect.max - w.rect.min).x;
    let paths = (1..=count)
        .map(|k| {
            let rad = size * 0.1 * k as f64;
            let knots = (0..RING_KNOTS)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / RING_KNOTS as f64;
                    let (s, co) = fmath::sin_cos64(a);
                    let mut n = Knot::at(c + DVec2::new(co, s) * rad);
                    n.width = 20.0 * k as f32;
                    n
                })
                .collect();
            PathCurve {
                knots,
                closed: true,
                kind: CurveKind::Polyline,
            }
        })
        .collect();
    PathSet { paths }
}

/// Moves every knot of `ps` by up to `jitter` metres in x and y.
pub fn jittered(mut ps: PathSet, seed: u64, jitter: f64) -> PathSet {
    for (ci, c) in ps.paths.iter_mut().enumerate() {
        for (ki, k) in c.knots.iter_mut().enumerate() {
            let dx = to_signed(hash(seed, 1, ci as i64, ki as i64, 0)) as f64;
            let dy = to_signed(hash(seed, 2, ci as i64, ki as i64, 0)) as f64;
            k.pos += DVec2::new(dx, dy) * jitter;
        }
    }
    ps
}

/// The Vector trial node.
pub struct TrialPath;

impl Node for TrialPath {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let p = ctx.p();
        let seed = combine_seeds(ctx.seed(), p.seed("seed")?);
        let jitter = p.float("jitter")?;
        let mut set = p.paths("paths")?.clone();
        if let Some(i) = ctx.paths("paths") {
            set.paths.extend(i.paths.iter().cloned());
        }
        if set.paths.is_empty() {
            set = rings(ctx.world(), p.int("count")?.clamp(1, 8) as u32);
        }
        ctx.set("paths", jittered(set, seed, jitter));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::{ParamValue, Params};
    use terrane_core::region::Region;

    #[test]
    fn rings_are_closed_and_round() {
        let w = WorldInfo::default();
        let r = rings(&w, 2);
        assert_eq!(r.paths.len(), 2);
        let c = (w.rect.min + w.rect.max) * 0.5;
        for (k, p) in r.paths.iter().enumerate() {
            assert!(p.closed);
            assert_eq!(p.knots.len(), RING_KNOTS);
            for n in &p.knots {
                let d = (n.pos - c).length();
                assert!((d - 1638.4 * (k + 1) as f64).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn jitter_is_bounded_and_deterministic() {
        let w = WorldInfo::default();
        let a = jittered(rings(&w, 1), 5, 10.0);
        let b = jittered(rings(&w, 1), 5, 10.0);
        assert_eq!(a, b);
        for (x, y) in a.paths[0].knots.iter().zip(&rings(&w, 1).paths[0].knots) {
            let d = x.pos - y.pos;
            assert!(d.x.abs() <= 10.0 && d.y.abs() <= 10.0);
        }
        assert_ne!(a, jittered(rings(&w, 1), 6, 10.0));
    }

    #[test]
    fn parameter_and_input_curves_come_first() {
        let r = Region::on_grid(16.0, 0, 0, 4, 4);
        let one = PathSet {
            paths: vec![PathCurve {
                knots: vec![Knot::at(DVec2::ZERO), Knot::at(DVec2::new(5.0, 0.0))],
                closed: false,
                kind: CurveKind::Polyline,
            }],
        };
        let p = Params::defaults(PARAMS)
            .with("paths", ParamValue::Paths(one.clone()))
            .with("jitter", ParamValue::Float(0.0));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("paths", one.clone());
        b.run(&TrialPath).unwrap();
        let out = b.outputs().get("paths").and_then(|d| d.as_paths()).unwrap();
        assert_eq!(out.paths.len(), 2);
        assert_eq!(out.paths[0], one.paths[0]);
        let mut b = MemBackend::new(&SPEC, r);
        b.run(&TrialPath).unwrap();
        let out = b.outputs().get("paths").and_then(|d| d.as_paths()).unwrap();
        assert_eq!(out.paths.len(), 3);
    }
}
