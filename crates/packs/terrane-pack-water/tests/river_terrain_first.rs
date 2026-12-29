//! The river of a set Deepest cut follows the ground.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, MemBackend, PrepareCtx};
use terrane_core::error::NodeError;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, GlobalState, Node};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_water::river::{Line, RiverChannel, RiverState};
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::check_node;

/// The start values of a new node; Meander steps is 400.
const NEW: [(&str, f64); 2] = [("max_cut", 30.0), ("belt", 500.0)];

fn wave(x: f64) -> f64 {
    fmath::sin_cos64(x).0
}

/// A plain that falls 6 m per km to y = 0, with a wide and shallow winding trough.
fn plain(x: f64, y: f64) -> f64 {
    let mid = 4096.0 + 500.0 * wave(y / 1500.0);
    let off = (x - mid) / 1500.0;
    50.0 + 0.006 * y + 4.0 * (off * off).min(3.0) + 0.3 * wave(x / 170.0)
}

/// An island: the coast is about 2,700 m from the middle.
fn island(x: f64, y: f64) -> f64 {
    let (dx, dy) = (x - 4096.0, y - 4096.0);
    let d = (dx * dx + dy * dy).sqrt();
    300.0 - d / 9.0 + 0.02 * dx.abs()
}

/// A valley with a hollow of 100 m behind a rim.
fn hollow(x: f64, y: f64) -> f64 {
    let c = |cy: f64, r: f64| {
        let d = ((x - 4096.0) * (x - 4096.0) + (y - cy) * (y - cy)).sqrt() / r;
        (1.0 - d * d).max(0.0)
    };
    300.0 + 0.02 * y + ((x - 4096.0) / 100.0).abs() * 4.0 - 100.0 * c(4096.0, 900.0)
}

fn run(f: fn(f64, f64) -> f64, s: u32, set: &[(&str, f64)]) -> GlobalState {
    let world = WorldInfo {
        sea_level: 0.0,
        ..WorldInfo::default()
    };
    let k = 8192.0 / world.rect.size().x;
    let r = prepare_region(&world, s);
    let h = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let c = (r.pixel_center(x as i64, y as i64) - world.rect.min) * k;
        f(c.x, c.y) as f32
    });
    let mut p = Params::defaults(RiverChannel.spec().params)
        .with("sim_res", ParamValue::Int(i64::from(s)))
        .with("meander_steps", ParamValue::Int(400));
    for (id, v) in set {
        p = p.with(*id, ParamValue::Float(*v));
    }
    MemBackend::new(RiverChannel.spec(), r)
        .with_world(world)
        .with_params(&p)
        .unwrap()
        .input("height", h)
        .run_prepare(&RiverChannel)
        .unwrap()
}

fn state(g: &GlobalState) -> &RiverState {
    g.get::<RiverState>().unwrap()
}

fn crossings(l: &Line) -> usize {
    let p = &l.points;
    let side = |a: usize, b: usize, c: usize| (p[b] - p[a]).perp_dot(p[c] - p[a]);
    let mut n = 0;
    for i in 0..p.len() - 1 {
        for j in i + 2..p.len() - 1 {
            if side(i, i + 1, j) * side(i, i + 1, j + 1) < 0.0
                && side(j, j + 1, i) * side(j, j + 1, i + 1) < 0.0
            {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn the_river_falls_and_never_crosses_itself() {
    for f in [plain, island, hollow] {
        for wander in [0.5, 3.0] {
            let g = run(f, 256, &[NEW[0], ("wander", wander), NEW[1]]);
            let lines = &state(&g).lines;
            assert_eq!(lines.len(), 1, "one river and no old arms");
            assert_eq!(crossings(&lines[0]), 0);
            for w in lines[0].plain.windows(2) {
                assert!(w[1] < w[0], "{w:?}");
            }
        }
    }
}

#[test]
fn bends_on_a_plain_are_small() {
    let g = run(plain, 256, &NEW);
    let s = state(&g);
    let len = |p: &[glam::DVec2]| p.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
    let k = len(&s.lines[0].points) / len(&s.axes[0].points);
    assert!((1.05..1.6).contains(&k), "sinuosity {k}");
}

#[test]
fn the_river_of_an_island_ends_at_the_sea() {
    let g = run(island, 256, &NEW);
    let world = WorldInfo::default();
    let l = &state(&g).lines[0].points;
    let c = (l[l.len() - 1] - world.rect.min) * (8192.0 / world.rect.size().x);
    assert!(
        island(c.x, c.y).abs() < 8.0,
        "ends at {} m",
        island(c.x, c.y)
    );
}

#[test]
fn two_resolutions_find_the_same_river() {
    let (a, b) = (run(plain, 256, &NEW), run(plain, 512, &NEW));
    let (a, b) = (&state(&a).lines[0].points, &state(&b).lines[0].points);
    let k = 8192.0 / WorldInfo::default().rect.size().x;
    let mut far: Vec<f64> = a
        .iter()
        .map(|p| {
            b.iter()
                .map(|q| p.distance(*q) * k)
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    far.sort_by(f64::total_cmp);
    assert!(far[far.len() / 2] < 100.0, "middle {}", far[far.len() / 2]);
    assert!(far[far.len() - 1] < 400.0, "most {}", far[far.len() - 1]);
}

#[test]
fn a_hollow_becomes_a_lake_and_the_rim_is_cut_no_deeper_than_the_setting() {
    let g = run(hollow, 256, &NEW);
    let s = state(&g);
    assert!(s.lakes.is_some());
    let most = s.lines[0].cut.iter().fold(0.0f32, |a, b| a.max(*b));
    assert!(most <= 30.5, "cut {most}");
}

/// River Channel with other start values (a test copy of the spec, same type id).
struct With(&'static NodeSpec);

impl Node for With {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        RiverChannel.halo_m(p, px, input)
    }
    fn conformance(&self) -> ConformanceCfg {
        RiverChannel.conformance()
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        RiverChannel.prepare(ctx)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        RiverChannel.eval(ctx)
    }
}

#[test]
fn conformance_terrain_first() {
    let new = |id: &str| match id {
        "max_cut" => Some(30.0),
        "belt" => Some(500.0),
        _ => None,
    };
    let params: Vec<ParamSpec> = (RiverChannel.spec().params.iter())
        .map(|p| {
            let mut p = *p;
            match &mut p.kind {
                ParamKind::Float { default, .. } => *default = new(p.id).unwrap_or(*default),
                ParamKind::Int { default, .. } if p.id == "meander_steps" => *default = 400,
                _ => {}
            }
            p
        })
        .collect();
    let spec = NodeSpec {
        params: Box::leak(params.into_boxed_slice()),
        ..*RiverChannel.spec()
    };
    let r = check_node(Arc::new(With(Box::leak(Box::new(spec)))), Tier::from_env());
    assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
}
