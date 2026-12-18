//! `trial.points`: the Points trial producer. Points are not region-bound (contract 3.5): the
//! node makes one jittered point per world cell of `spacing` metres over the whole world (cells
//! in row order, south to north, west to east), whatever the request region; `z` is the input
//! height sampled bilinearly from the whole-world context field (`context_inputs`), so every
//! request gives the same set. Also a Pointwise `density` mask: the input height as a fraction of
//! the world's height range.

use crate::common::{input, metres};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::hash::{combine_seeds, hash, to_unit};
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::points::{Point, PointSet};
use terrane_core::region::DRect;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    metres("spacing", "Spacing", (20.0, 5000.0), (100.0, 800.0), 300.0),
    ParamSpec::new("seed", "Seed", ParamKind::Seed),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial Points producer: jittered points on world cells, with a density mask.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    context_inputs: &["height"],
    outputs: &[
        OutputSpec::new("points", "Points", PortKind::Points),
        OutputSpec::new("density", "Density", PortKind::Mask),
    ],
    ..NodeSpec::new("trial.points", "Trial Points", "trial")
};

/// Most points one request may make.
pub const MAX_POINTS: usize = 1 << 22;

/// The points of the world rectangle `world` (see the module doc); `z` is `height` (the
/// whole-world context height) sampled bilinearly at the point.
pub fn scatter(
    world: DRect,
    height: &Field,
    spacing: f64,
    seed: u64,
) -> Result<PointSet, NodeError> {
    if !(spacing.is_finite() && spacing > 0.0) {
        return Err(NodeError::bad_param("spacing", format!("{spacing} m")));
    }
    let c0x = (world.min.x / spacing).floor() as i64;
    let c0y = (world.min.y / spacing).floor() as i64;
    let c1x = (world.max.x / spacing).ceil() as i64;
    let c1y = (world.max.y / spacing).ceil() as i64;
    let cells = (c1x - c0x).max(0) as u128 * (c1y - c0y).max(0) as u128;
    if cells > MAX_POINTS as u128 {
        return Err(NodeError::bad_param(
            "spacing",
            format!("{cells} cells in the world (at most {MAX_POINTS})"),
        ));
    }
    let mut set = PointSet::default();
    for cy in c0y..c1y {
        for cx in c0x..c1x {
            let jx = to_unit(hash(seed, 11, cx, cy, 0)) as f64;
            let jy = to_unit(hash(seed, 12, cx, cy, 0)) as f64;
            let pos = DVec2::new((cx as f64 + jx) * spacing, (cy as f64 + jy) * spacing);
            if pos.x < world.min.x
                || pos.y < world.min.y
                || pos.x >= world.max.x
                || pos.y >= world.max.y
            {
                continue;
            }
            let mut p = Point::at([pos.x, pos.y]);
            p.z = sample_bilinear(height, pos, 0);
            p.yaw = 360.0 * to_unit(hash(seed, 13, cx, cy, 0));
            p.scale = 0.5 + to_unit(hash(seed, 14, cx, cy, 0));
            p.class = (hash(seed, 15, cx, cy, 0) % 4) as u16;
            set.push(p);
        }
    }
    Ok(set)
}

/// The Points trial node.
pub struct TrialPoints;

impl Node for TrialPoints {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let h = input(ctx, "height")?.crop(&r)?;
        if ctx.wants("points") {
            let seed = combine_seeds(ctx.seed(), ctx.p().seed("seed")?);
            let coarse = ctx
                .coarse("height")
                .ok_or_else(|| NodeError::MissingInput("height (context)".into()))?;
            let pts = scatter(ctx.world().rect, coarse, ctx.p().float("spacing")?, seed)?;
            ctx.set("points", pts);
        }
        if ctx.wants("density") {
            let (lo, span) = (
                ctx.world().height_range.0,
                ctx.world().height_span().max(f32::MIN_POSITIVE),
            );
            let mut d = Field::new(FieldKind::Mask, r);
            let hv = h.data();
            let w = r.w as usize;
            par::for_rows_mut(&mut d, |rows, vals| {
                for (j, y) in rows.enumerate() {
                    for x in 0..w {
                        let v = hv[y as usize * w + x];
                        vals[j * w + x] = fmath::saturate((v - lo) / span);
                    }
                }
            });
            ctx.set("density", d);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::region::Region;

    #[test]
    fn one_point_per_world_cell_whatever_the_region() {
        let r = Region::on_grid(10.0, 0, 0, 100, 100); // 1000 m square
        let h = Field::filled(FieldKind::Height, r, 5.0);
        let p = scatter(r.rect(), &h, 100.0, 1).unwrap();
        assert_eq!(p.len(), 100);
        assert!(p.is_consistent());
        assert!(p.z.iter().all(|z| *z == 5.0));
        assert!(p.pos.iter().all(|q| (0.0..1000.0).contains(&q[0])));
        assert_eq!(p, scatter(r.rect(), &h, 100.0, 1).unwrap());
        assert_ne!(p, scatter(r.rect(), &h, 100.0, 2).unwrap());
        assert!(scatter(r.rect(), &h, 0.001, 1).is_err(), "too many cells");
        assert!(scatter(r.rect(), &h, 0.0, 1).is_err());
        // through the node: two regions give the same set
        let run = |q: Region| {
            let mut b = MemBackend::new(&SPEC, q)
                .input("height", Field::filled(FieldKind::Height, q, 5.0))
                .coarse_input("height", h.clone());
            b.run(&TrialPoints).unwrap();
            b.output("points")
                .and_then(|d| d.as_points().cloned())
                .unwrap()
        };
        let a = run(Region::on_grid(10.0, 0, 0, 10, 10));
        assert!(!a.is_empty());
        assert_eq!(a, run(Region::on_grid(10.0, 40, 50, 20, 10)));
        // without the context field the node says so
        let q = Region::on_grid(10.0, 0, 0, 4, 4);
        let mut b = MemBackend::new(&SPEC, q).input("height", Field::new(FieldKind::Height, q));
        assert!(b.run(&TrialPoints).is_err());
    }

    #[test]
    fn density_is_the_height_fraction() {
        let r = Region::on_grid(16.0, 0, 0, 8, 8);
        let h = Field::filled(FieldKind::Height, r, 1024.0);
        let mut b = MemBackend::new(&SPEC, r)
            .input("height", h.clone())
            .coarse_input("height", h);
        b.run(&TrialPoints).unwrap();
        let d = b.output_field("density").unwrap();
        assert!(d.data().iter().all(|v| (*v - 0.25).abs() < 1e-6));
    }
}
