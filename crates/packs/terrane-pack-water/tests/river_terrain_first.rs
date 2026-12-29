//! The river of a set Deepest cut follows the ground.
#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, MemBackend, PrepareCtx};
use terrane_core::error::NodeError;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, GlobalState, Node};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_water::river::{Line, RiverChannel, RiverState};
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::check_node;

/// The start values of a new node; Meander steps is 400 (`the_values_of_a_new_node`).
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

/// A ridge of 60 m across the way from the north to the south.
fn ridge(x: f64, y: f64) -> f64 {
    let d = (y - 4096.0) / 500.0;
    100.0 + 0.01 * y + 60.0 * (1.0 - d * d).max(0.0) + ((x - 4096.0) / 1000.0).abs()
}

/// Two hollows of 40 m on the way to the south. The ground between them is at 303 m, but a
/// side way at 295 m joins them.
fn two_hollows(x: f64, y: f64) -> f64 {
    let (dx, far) = ((x - 4096.0).abs(), |cy: f64| {
        ((x - 4096.0) * (x - 4096.0) + (y - cy) * (y - cy)).sqrt()
    });
    let slope = 0.02 * (y - 2000.0).min(0.0) + 0.01 * (y - 6500.0).max(0.0) + dx / 1000.0;
    let rim = if (4000.0..4400.0).contains(&y) {
        303.0
    } else {
        300.0
    };
    let bowl = |cy: f64| {
        let q = far(cy) / 600.0;
        260.0 + 60.0 * q * q
    };
    let ends = (3300.0..5100.0).contains(&y) && (x - 5200.0).abs() < 100.0;
    let sides =
        (4096.0..5300.0).contains(&x) && ((y - 3400.0).abs() < 100.0 || (y - 5000.0).abs() < 100.0);
    let side_way = if ends || sides { 295.0 } else { f64::INFINITY };
    (rim + slope)
        .min(side_way)
        .min(bowl(3400.0))
        .min(bowl(5000.0))
}

fn run(f: fn(f64, f64) -> f64, s: u32, set: &[(&str, f64)]) -> GlobalState {
    run_with(f, s, set, None).0
}

/// The river and its notices; `guide` in the metres of the test grounds.
fn run_with(
    f: fn(f64, f64) -> f64,
    s: u32,
    set: &[(&str, f64)],
    guide: Option<&[(f64, f64)]>,
) -> (GlobalState, Vec<String>) {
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
    let mut b = MemBackend::new(RiverChannel.spec(), r)
        .with_params(&p)
        .unwrap()
        .input("height", h);
    if let Some(points) = guide {
        let at = |(x, y): &(f64, f64)| world.rect.min + DVec2::new(*x, *y) / k;
        let mut set = PathSet::default();
        set.paths.push(PathCurve {
            closed: false,
            kind: CurveKind::Polyline,
            knots: points.iter().map(|p| Knot::at(at(p))).collect(),
        });
        b = b.input("guide", set);
    }
    let mut b = b.with_world(world);
    let g = b.run_prepare(&RiverChannel).unwrap();
    (g, b.warnings().to_vec())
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

/// The upper water would run through the side way into the lower lake, so it stands as high as
/// the side way. Before, there was no upper lake, and the river crossed the hollow on a dam.
#[test]
fn a_lake_beside_a_lower_lake_is_as_high_as_the_pass_between_them() {
    let way = [(4096.0, 8000.0), (4096.0, 4000.0), (4096.0, 100.0)];
    let set = [("max_cut", 10.0), ("belt", 500.0)];
    let (g, _) = run_with(two_hollows, 512, &set, Some(&way));
    let st = state(&g);
    let lakes = st.lakes.as_ref().unwrap();
    let world = WorldInfo::default();
    let k = 8192.0 / world.rect.size().x;
    let level = |y: f64| {
        let q = world.rect.min + DVec2::new(4096.0, y) / k;
        f64::from(terrane_core::ops::resample::sample_bilinear(lakes, q, 0))
    };
    let (upper, lower) = (level(5000.0), level(3400.0));
    assert!(
        (upper - 295.0).abs() < 0.5,
        "the upper lake is at {upper} m"
    );
    assert!(
        lower < upper && lower > 290.0,
        "the lower lake is at {lower} m"
    );
    // the river has the level of the lake on its way through it, and falls after it
    let line = &st.lines[0];
    let near = |y: f64| {
        let q = world.rect.min + DVec2::new(4096.0, y) / k;
        let far = |i: &usize| line.points[*i].distance_squared(q);
        let i = (0..line.points.len()).min_by(|a, b| far(a).total_cmp(&far(b)));
        f64::from(line.plain[i.unwrap()]) - 2.0
    };
    assert!(
        (near(5000.0) - upper).abs() < 0.1,
        "river {} m",
        near(5000.0)
    );
    assert!(line.plain.windows(2).all(|w| w[1] <= w[0]));
}

#[test]
fn a_guide_leads_the_river_through_a_rim_with_a_notice() {
    let way = [(4096.0, 7600.0), (4096.0, 600.0)];
    let (g, notes) = run_with(ridge, 256, &NEW, Some(&way));
    let line = &state(&g).lines[0];
    let k = 8192.0 / WorldInfo::default().rect.size().x;
    let world = WorldInfo::default().rect.min;
    for p in &line.points {
        let x = (p.x - world.x) * k;
        assert!((x - 4096.0).abs() < 400.0, "{x} is far from the guide");
    }
    let most = line.cut.iter().fold(0.0f32, |a, b| a.max(*b));
    assert!(most > 31.0, "cut {most}");
    let text = format!(
        "The guide crosses a rim. The river cuts {:.0} m deeper than Deepest cut.",
        // down to the bed: the bank and the depth are below the level of the line
        f64::from(most) + 2.0 + 4.0 - 30.0
    );
    assert_eq!(notes, [text]);
    // a limit above the rim needs no notice
    let (_, notes) = run_with(ridge, 256, &[("max_cut", 200.0), NEW[1]], Some(&way));
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn the_values_of_a_new_node() {
    let new = terrane_core::graph::fresh_params(RiverChannel.spec());
    let want = (Params::new().with("meander_steps", ParamValue::Int(400)))
        .with("max_cut", ParamValue::Float(NEW[0].1))
        .with("belt", ParamValue::Float(NEW[1].1));
    assert_eq!(new, want);
    // a file without the values is an older project
    let old = Params::defaults(RiverChannel.spec().params);
    assert_eq!(old.get("max_cut"), Some(&ParamValue::Float(0.0)));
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
