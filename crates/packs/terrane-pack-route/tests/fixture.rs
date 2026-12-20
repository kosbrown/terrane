//! N04: the fixture project `tests/fixtures/m2/N04.terrane` (Route Grade in one graph) and a run
//! of the action Assist route on its terrain.
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every Route
//! Grade node at 128 px. The terrain comes from `basic.noise` and the curves from `path.path`
//! (dev-dependencies only: packs do not depend on each other at run time).
//!
//! The landscape: "Hills" (fBm noise, 1,200 m), then three roads in a chain: "Mountain Road" (a
//! long winding Bezier road across the hills), "Pass Road" (a polyline with sharp corners,
//! rounded with a 120 m radius, both ends and the top of the pass pinned to knot elevations,
//! the span from knot 3 to knot 4 with no earthwork) and "Ring Road" (a closed loop).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-route --test fixture` rewrites the project.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::ctx::{MemBackend, ViewInfo};
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::ActionResult;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_pack_route::assist::ACTION_ID;
use terrane_pack_route::grade::{RouteGrade, SPEC};
use terrane_testkit::golden::bless_requested;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N04.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_path::register(&mut r);
    terrane_pack_route::register(&mut r);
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

/// Smooth handles through the knots (Catmull-Rom tangents / 6), rounded to centimetres.
fn smooth(mut c: PathCurve) -> PathCurve {
    let n = c.knots.len();
    let pos: Vec<DVec2> = c.knots.iter().map(|k| k.pos).collect();
    for i in 0..n {
        let prev = if i > 0 {
            pos[i - 1]
        } else if c.closed {
            pos[n - 1]
        } else {
            pos[i]
        };
        let next = if i + 1 < n {
            pos[i + 1]
        } else if c.closed {
            pos[0]
        } else {
            pos[i]
        };
        let t = ((next - prev) / 6.0 * 100.0).round() / 100.0;
        c.knots[i].handle_out = t;
        c.knots[i].handle_in = -t;
    }
    c.kind = CurveKind::Bezier;
    c
}

fn curve(pts: &[(f64, f64)], closed: bool, kind: CurveKind) -> PathCurve {
    PathCurve {
        knots: pts
            .iter()
            .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
            .collect(),
        closed,
        kind,
    }
}

fn paths(c: Vec<PathCurve>) -> ParamValue {
    ParamValue::Paths(PathSet { paths: c })
}

/// The N04 fixture project.
pub fn project() -> Project {
    let mut p = Project::new("N04 route nodes");
    let g = &mut p.graph;
    let hills = node(
        g,
        "basic.noise",
        "Hills",
        [0.0, 0.0],
        &[
            ("seed", ParamValue::Seed(11)),
            ("period", f(8000.0)),
            ("octaves", ParamValue::Int(6)),
            ("roughness", f(0.5)),
            ("amplitude", f(1200.0)),
            ("base", f(100.0)),
        ],
    );
    let mountain = smooth(curve(
        &[
            (1200.0, 2000.0),
            (3600.0, 4200.0),
            (5200.0, 3600.0),
            (7400.0, 6400.0),
            (9800.0, 6900.0),
            (11800.0, 9800.0),
            (14600.0, 11200.0),
        ],
        false,
        CurveKind::Bezier,
    ));
    let mountain_line = node(
        g,
        "path.path",
        "Mountain Road Line",
        [0.0, 160.0],
        &[("paths", paths(vec![mountain]))],
    );
    let mountain_road = node(
        g,
        "route.route_grade",
        "Mountain Road",
        [260.0, 0.0],
        &[
            ("width", f(12.0)),
            ("shoulder", f(2.0)),
            ("max_grade", f(8.0)),
            ("smooth_length", f(400.0)),
            ("max_influence", f(400.0)),
        ],
    );
    wire(g, hills, "height", mountain_road, "height");
    wire(g, mountain_line, "path", mountain_road, "route");
    let mut pass = curve(
        &[
            (2500.0, 12500.0),
            (5000.0, 13600.0),
            (6200.0, 11400.0),
            (8600.0, 12300.0),
            (9400.0, 14600.0),
        ],
        false,
        CurveKind::Polyline,
    );
    pass.knots[0].elevation = Some(PASS_START_M);
    pass.knots[1].elevation = Some(PASS_TOP_M);
    pass.knots[4].elevation = Some(PASS_END_M);
    pass.knots[2].attrs[0] = 1.0; // the span from knot 3 to knot 4: no earthwork
    let pass_line = node(
        g,
        "path.path",
        "Pass Road Line",
        [0.0, 320.0],
        &[("paths", paths(vec![pass]))],
    );
    let pass_road = node(
        g,
        "route.route_grade",
        "Pass Road",
        [520.0, 0.0],
        &[
            ("width", f(7.0)),
            ("max_grade", f(6.0)),
            ("corner_round", f(120.0)),
            ("smooth_length", f(250.0)),
            ("follow", f(0.6)),
            ("cut_slope", f(55.0)),
            ("fill_slope", f(30.0)),
            ("ditch_depth", f(1.0)),
            ("max_influence", f(350.0)),
        ],
    );
    wire(g, mountain_road, "height", pass_road, "height");
    wire(g, pass_line, "path", pass_road, "route");
    let ring = smooth(curve(
        &[
            (11000.0, 2600.0),
            (13600.0, 2200.0),
            (14800.0, 4300.0),
            (13200.0, 6200.0),
            (10800.0, 5200.0),
        ],
        true,
        CurveKind::Bezier,
    ));
    let ring_line = node(
        g,
        "path.path",
        "Ring Road Line",
        [0.0, 480.0],
        &[("paths", paths(vec![ring]))],
    );
    let ring_road = node(
        g,
        "route.route_grade",
        "Ring Road",
        [780.0, 0.0],
        &[
            ("width", f(9.0)),
            ("max_grade", f(10.0)),
            ("crossfall", f(3.0)),
            ("max_influence", f(300.0)),
        ],
    );
    wire(g, pass_road, "height", ring_road, "height");
    wire(g, ring_line, "path", ring_road, "route");
    p
}

/// Knot elevations of the Pass Road ends (metres).
const PASS_START_M: f32 = 780.0;
const PASS_TOP_M: f32 = 870.0;
const PASS_END_M: f32 = 700.0;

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

fn load() -> Project {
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
    doc
}

#[test]
fn fixture_project_loads_checks_and_evaluates() {
    let doc = load();
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let mut checked = 0;
    for (id, n) in &doc.graph.nodes {
        if !n.type_id.starts_with("route.") {
            continue;
        }
        let spec = reg.spec(&n.type_id).unwrap();
        for o in spec.outputs {
            match eval(&engine, &doc, *id, o.id, 128, 128) {
                Data::Field(fl) => {
                    assert!(fl.all_finite(), "{:?} `{}`", n.label, o.id);
                    checked += 1;
                }
                Data::Paths(p) => {
                    assert!(!p.is_empty(), "{:?} `{}`", n.label, o.id);
                    assert!(p.paths[0].knots.iter().all(|k| k.elevation.is_some()));
                }
                _ => {}
            }
        }
    }
    assert_eq!(checked, 15);
    // the pass road keeps its pinned ends within 1 cm in the solved centre line
    let pass = label_id(&doc, "Pass Road");
    let Data::Paths(ro) = eval(&engine, &doc, pass, "route_out", 128, 512) else {
        panic!("route_out is not a path");
    };
    let k = &ro.paths[0].knots;
    assert!((k[0].elevation.unwrap() - PASS_START_M).abs() < 0.01);
    assert!((k.last().unwrap().elevation.unwrap() - PASS_END_M).abs() < 0.01);
    // grade of the solved centre line of every road within 0.1 % of its limit
    for (label, limit) in [("Mountain Road", 0.08), ("Ring Road", 0.10)] {
        let id = label_id(&doc, label);
        let Data::Paths(ro) = eval(&engine, &doc, id, "route_out", 128, 512) else {
            panic!("route_out");
        };
        for w in ro.paths[0].knots.windows(2) {
            let run = w[0].pos.distance(w[1].pos);
            let rise = (w[1].elevation.unwrap() - w[0].elevation.unwrap()).abs() as f64;
            // f32 elevations: allow 1 mm of rounding
            assert!(
                rise <= limit * 1.001 * run + 1e-3,
                "{label}: {rise} over {run}"
            );
        }
    }
}

#[test]
fn assist_route_returns_a_simplified_path_between_two_knots() {
    let doc = load();
    let reg = registry();
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let hills = label_id(&doc, "Hills");
    let Data::Field(h) = eval(&engine, &doc, hills, "height", 256, 256) else {
        panic!("height");
    };
    let mountain = project()
        .graph
        .nodes
        .values()
        .find(|n| n.label.as_deref() == Some("Mountain Road Line"))
        .and_then(|n| match n.params.get("paths") {
            Some(ParamValue::Paths(p)) => Some(p.clone()),
            _ => None,
        })
        .unwrap();
    let params = Params::new()
        .with("assist_from", ParamValue::Int(2))
        .with("assist_to", ParamValue::Int(5));
    let mut b = MemBackend::new(&SPEC, doc.world.grid_region(256))
        .with_world(doc.world.clone())
        .with_params(&params)
        .unwrap()
        .input("height", h.clone())
        .input("route", mountain.clone());
    let res = b
        .run_action(&RouteGrade, ACTION_ID, ViewInfo::default(), None)
        .unwrap();
    let ActionResult::Paths(out) = res else {
        panic!("not a Paths result");
    };
    let old = &mountain.paths[0].knots;
    let new = &out.paths[0].knots;
    // knots 1 and 5..7 are kept, the stretch from knot 2 to knot 5 is replaced
    assert_eq!(new[0], old[0]);
    assert_eq!(new[1].pos, old[1].pos);
    let k5 = new.iter().position(|k| k.pos == old[4].pos).unwrap();
    assert_eq!(&new[k5 + 1..], &old[5..]);
    let inner = k5 - 1;
    // simplified: far fewer knots than cells along the way
    assert!((1..40).contains(&inner), "{inner} new knots");
    assert!(new.iter().all(|k| k.pos.is_finite()));
}
