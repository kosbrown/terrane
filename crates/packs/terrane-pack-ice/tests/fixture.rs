//! N14: the fixture project `tests/fixtures/m2/N14.terrane` (every ice node in one graph).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every ice
//! node at 128 px. The terrain comes from `basic.noise` (a dev-dependency only: packs do not
//! depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-ice --test fixture` rewrites the project.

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
use terrane_core::project::format::Project;
use terrane_core::region::DRect;
use terrane_core::registry::Registry;
use terrane_testkit::golden::bless_requested;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N14.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_ice::register(&mut r);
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

/// The N14 fixture on a 16 km world (heights 0 to 4000 m, sea level 0).
///
/// - "Mountains" (ridged noise, 300 to about 3300 m) under "Ice Flow" (S 256, equilibrium
///   line 2000 m) and "Ice Carve" (S 256, 30 % above the line, 4 epochs).
/// - "Valley Glacier": Ice Flow at S 128 on the same mountains, so a 1024 request runs the
///   tile phase at 8x (B-spline ice surface on the fine bed, crevasses).
/// - "Coast" (fBm around sea level) under "Pack Ice".
pub fn project() -> Project {
    let mut p = Project::new("N14 ice nodes");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(16_384.0));
    p.world.height_range = (-200.0, 4000.0);
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", ParamValue::Enum("ridged".into())),
            ("seed", ParamValue::Seed(31)),
            ("period", f(7000.0)),
            ("octaves", i(7)),
            ("amplitude", f(3000.0)),
            ("base", f(300.0)),
        ],
    );
    let flow = node(
        g,
        "ice.ice_flow",
        "Ice Flow",
        [260.0, 0.0],
        &[("sim_res", i(256)), ("ela", f(2000.0))],
    );
    let valley = node(
        g,
        "ice.ice_flow",
        "Valley Glacier",
        [260.0, 160.0],
        &[
            ("sim_res", i(128)),
            ("ela", f(1900.0)),
            ("crevasse_spacing", f(40.0)),
        ],
    );
    let carve = node(
        g,
        "ice.ice_carve",
        "Ice Carve",
        [260.0, 320.0],
        &[("sim_res", i(256))],
    );
    let coast = node(
        g,
        "basic.noise",
        "Coast",
        [0.0, 480.0],
        &[
            ("seed", ParamValue::Seed(7)),
            ("period", f(6000.0)),
            ("amplitude", f(160.0)),
            ("base", f(-80.0)),
        ],
    );
    let pack = node(g, "ice.pack_ice", "Pack Ice", [260.0, 480.0], &[]);
    wire(g, mountains, "height", flow, "height");
    wire(g, mountains, "height", valley, "height");
    wire(g, mountains, "height", carve, "height");
    wire(g, coast, "height", pack, "height");
    p
}

fn eval(
    engine: &Engine,
    snap: &GraphSnapshot,
    id: NodeId,
    port: &str,
    res: u32,
    doc: &Project,
) -> Data {
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(res)
    };
    engine
        .evaluate(
            snap,
            &PortRef::new(id, port),
            doc.world.grid_region(res),
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|e| panic!("{id:?} `{port}`: {e:?}"))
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
    assert_eq!(doc.world, built.world);
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let mut checked = 0;
    for (id, n) in &doc.graph.nodes {
        if !n.type_id.starts_with("ice.") {
            continue;
        }
        let spec = reg.spec(&n.type_id).unwrap();
        for o in spec.outputs {
            let d = eval(&engine, &snap, *id, o.id, 128, &doc);
            match &d {
                Data::Field(fl) => {
                    assert!(fl.all_finite(), "{:?} `{}`", n.label, o.id);
                    checked += 1;
                }
                Data::Masks(m) => assert!(!m.is_empty(), "{:?} `{}`", n.label, o.id),
                _ => {}
            }
        }
    }
    assert!(checked >= 19, "{checked}");
}
