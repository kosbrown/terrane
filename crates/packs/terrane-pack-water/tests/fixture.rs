//! N12: the fixture project `tests/fixtures/m2/N12.terrane` (both water nodes in one graph).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every water
//! node at 128 px. The terrain comes from `basic.noise` and the curves from `path.path`
//! (dev-dependencies only: packs do not depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-water --test fixture` rewrites the project.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_testkit::golden::bless_requested;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N12.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_path::register(&mut r);
    terrane_pack_water::register(&mut r);
    Arc::new(r)
}

fn node(
    g: &mut GraphDoc,
    type_id: &str,
    label: &str,
    pos: [f32; 2],
    set: &[(&str, ParamValue)],
) -> NodeId {
    let mut n = NodeDoc::new(type_id);
    n.label = Some(label.to_string());
    n.pos = pos;
    for (k, v) in set {
        n.params.set(*k, v.clone());
    }
    g.add_node(n)
}

fn wire(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str) {
    g.connect(Edge {
        from: PortRef::new(from, out),
        to: PortRef::new(to, input),
        slot: 0,
    })
    .unwrap();
}

fn f(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

fn i(v: i64) -> ParamValue {
    ParamValue::Int(v)
}

fn curve(points: &[[f64; 2]], closed: bool, kind: CurveKind) -> PathCurve {
    PathCurve {
        knots: points
            .iter()
            .map(|p| Knot {
                corner: kind == CurveKind::Polyline,
                ..Knot::at(DVec2::new(p[0], p[1]))
            })
            .collect(),
        closed,
        kind,
    }
}

fn paths(c: Vec<PathCurve>) -> ParamValue {
    ParamValue::Paths(PathSet { paths: c })
}

/// An ellipse as a closed polyline.
fn ellipse(c: [f64; 2], r: [f64; 2], n: usize) -> Vec<[f64; 2]> {
    (0..n)
        .map(|k| {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            let (s, co) = terrane_core::ops::fmath::sin_cos64(a);
            [c[0] + r[0] * co, c[1] + r[1] * s]
        })
        .collect()
}

/// Labels of the nodes the definition of done and the renders use.
pub const RIVER: &str = "River Channel";
pub const BODIES: &str = "Water Bodies";
pub const FINE_LAKES: &str = "Fine Lakes";

/// The N12 fixture on the default 16 km world.
///
/// - "Hills" (fBm) with a drawn "River Guide" from the north-west to the south-east:
///   "River Channel" (S 512) cuts a meandering river with a floodplain and oxbows.
/// - "Lake Country" (fBm with low ground below sea level in the south): "Water Bodies" (S 256)
///   with sea, lakes, streams, a "Dam" across a valley (Constant x Region Mask of the
///   "Dam Wall" curve) and a forced lake inside "Lake Shape"; "Fine Lakes" is the same node at
///   S 64, so a 1024 request runs the constrained flood at 16x.
pub fn project() -> Project {
    let mut p = Project::new("N12 water nodes");
    let g = &mut p.graph;
    let hills = node(
        g,
        "basic.noise",
        "Hills",
        [0.0, 0.0],
        &[
            ("seed", ParamValue::Seed(3)),
            ("period", f(9000.0)),
            ("octaves", i(5)),
            ("roughness", f(0.45)),
            ("amplitude", f(1400.0)),
            ("base", f(100.0)),
        ],
    );
    let guide = node(
        g,
        "path.path",
        "River Guide",
        [0.0, 160.0],
        &[(
            "paths",
            paths(vec![curve(
                &[
                    [1200.0, 14500.0],
                    [5000.0, 10500.0],
                    [9500.0, 8200.0],
                    [15200.0, 2500.0],
                ],
                false,
                CurveKind::Polyline,
            )]),
        )],
    );
    let river = node(
        g,
        "water.river_channel",
        RIVER,
        [260.0, 80.0],
        &[
            ("sim_res", i(512)),
            ("width", f(70.0)),
            ("depth", f(5.0)),
            ("meander_steps", i(1400)),
            ("belt", f(2600.0)),
            ("floodplain", f(350.0)),
            ("valley", f(900.0)),
        ],
    );
    wire(g, hills, "height", river, "height");
    wire(g, guide, "path", river, "guide");

    let country = node(
        g,
        "basic.noise",
        "Lake Country",
        [0.0, 360.0],
        &[
            ("seed", ParamValue::Seed(11)),
            ("period", f(6000.0)),
            ("octaves", i(4)),
            ("roughness", f(0.45)),
            ("amplitude", f(1000.0)),
            ("base", f(-260.0)),
        ],
    );
    let wall = node(
        g,
        "path.path",
        "Dam Wall",
        [0.0, 520.0],
        &[(
            "paths",
            paths(vec![curve(
                &[
                    [6300.0, 6560.0],
                    [8300.0, 6560.0],
                    [8300.0, 6660.0],
                    [6300.0, 6660.0],
                ],
                true,
                CurveKind::Polyline,
            )]),
        )],
    );
    let dam_mask = node(g, "path.region_mask", "Dam Mask", [220.0, 520.0], &[]);
    let dam_top = node(
        g,
        "basic.constant",
        "Dam Top",
        [220.0, 640.0],
        &[("height", f(60.0))],
    );
    let dam = node(
        g,
        "basic.field_math",
        "Dam",
        [440.0, 560.0],
        &[("operation", ParamValue::Enum("multiply".into()))],
    );
    let shape = node(
        g,
        "path.path",
        "Lake Shape",
        [220.0, 760.0],
        &[(
            "paths",
            paths(vec![curve(
                &ellipse([4200.0, 4800.0], [900.0, 550.0], 24),
                true,
                CurveKind::Polyline,
            )]),
        )],
    );
    let bodies = node(
        g,
        "water.water_bodies",
        BODIES,
        [660.0, 400.0],
        &[("sim_res", i(256))],
    );
    let fine = node(
        g,
        "water.water_bodies",
        FINE_LAKES,
        [660.0, 640.0],
        &[("sim_res", i(64)), ("min_area", f(0.05))],
    );
    wire(g, wall, "path", dam_mask, "path");
    wire(g, dam_top, "height", dam, "a");
    wire(g, dam_mask, "mask", dam, "b");
    for b in [bodies, fine] {
        wire(g, country, "height", b, "height");
        wire(g, dam, "height", b, "dam");
        wire(g, shape, "path", b, "lake_shapes");
    }
    p
}

pub fn eval(engine: &Engine, doc: &Project, id: NodeId, port: &str, res: u32, ctx: u32) -> Data {
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(ctx)
    };
    engine
        .evaluate(
            &snap,
            &PortRef::new(id, port),
            doc.world.grid_region(res),
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|e| panic!("{id:?} `{port}`: {e:?}"))
}

pub fn label_id(doc: &Project, label: &str) -> NodeId {
    *doc.graph
        .nodes
        .iter()
        .find(|(_, n)| n.label.as_deref() == Some(label))
        .unwrap()
        .0
}

#[test]
fn fixture_project_loads_checks_and_evaluates() {
    let path = project_path();
    let built = project();
    if bless_requested() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(&path).unwrap();
    }
    let loaded = Project::load(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (TERRANE_BLESS=1 writes it)", path.display()));
    let doc = loaded.project;
    assert_eq!(
        doc.graph, built.graph,
        "the file differs from the built project"
    );
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let mut checked = 0;
    for (id, n) in &doc.graph.nodes {
        if !n.type_id.starts_with("water.") {
            continue;
        }
        let spec = reg.spec(&n.type_id).unwrap();
        for o in spec.outputs {
            let d = eval(&engine, &doc, *id, o.id, 128, 128);
            match &d {
                Data::Field(fl) => {
                    assert!(fl.all_finite(), "{:?} `{}`", n.label, o.id);
                    checked += 1;
                }
                Data::Masks(m) => assert!(!m.is_empty(), "{:?} `{}`", n.label, o.id),
                Data::Paths(p) => assert!(!p.is_empty(), "{:?} `{}`", n.label, o.id),
                _ => {}
            }
        }
    }
    assert!(checked >= 30, "{checked}");
}
