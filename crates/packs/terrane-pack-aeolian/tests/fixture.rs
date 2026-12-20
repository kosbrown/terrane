//! N13: the fixture project `tests/fixtures/m2/N13.terrane` (both aeolian nodes in one graph).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every
//! aeolian node at 128 px. The terrain comes from `basic.noise` (a dev-dependency only: packs
//! do not depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-aeolian --test fixture` rewrites the project.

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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N13.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_aeolian::register(&mut r);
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

/// The N13 fixture on an 8 km world.
///
/// - "Desert Floor" (gentle fBm) under "Wind Sand" (S 1024, west wind) and "Dune Detail"
///   (the same node at S 256 with a south-west wind and wider ripples, so a 1024 request runs
///   the tile phase at 4x and shows ripples).
/// - "Mountains" (ridged noise) under "Snow Cover" (S 1024) and "Snow Detail" (S 128: the
///   tile phase at 8x with detail steps).
pub fn project() -> Project {
    let mut p = Project::new("N13 aeolian nodes");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(8192.0));
    p.world.height_range = (0.0, 3000.0);
    let g = &mut p.graph;
    let floor = node(
        g,
        "basic.noise",
        "Desert Floor",
        [0.0, 0.0],
        &[
            ("seed", ParamValue::Seed(11)),
            ("period", f(3000.0)),
            ("amplitude", f(50.0)),
            ("base", f(120.0)),
        ],
    );
    let sand = node(
        g,
        "aeolian.wind_sand",
        "Wind Sand",
        [260.0, 0.0],
        &[("sim_res", i(1024))],
    );
    let detail = node(
        g,
        "aeolian.wind_sand",
        "Dune Detail",
        [260.0, 160.0],
        &[
            ("sim_res", i(256)),
            ("wind_from", ParamValue::Angle(225.0)),
            ("hop_length", f(64.0)),
            ("ripple_spacing", f(40.0)),
            ("ripple_height", f(0.6)),
        ],
    );
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 320.0],
        &[
            ("kind", ParamValue::Enum("ridged".into())),
            ("seed", ParamValue::Seed(23)),
            ("period", f(5000.0)),
            ("octaves", i(5)),
            ("warp", f(400.0)),
            ("amplitude", f(1800.0)),
            ("base", f(300.0)),
        ],
    );
    let snow = node(
        g,
        "aeolian.snow_cover",
        "Snow Cover",
        [260.0, 320.0],
        &[("sim_res", i(1024)), ("snow_line", f(1300.0))],
    );
    let snow_detail = node(
        g,
        "aeolian.snow_cover",
        "Snow Detail",
        [260.0, 480.0],
        &[
            ("sim_res", i(128)),
            ("detail", i(8)),
            ("snow_line", f(1300.0)),
        ],
    );
    wire(g, floor, "height", sand, "height");
    wire(g, floor, "height", detail, "height");
    wire(g, mountains, "height", snow, "height");
    wire(g, mountains, "height", snow_detail, "height");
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
        if !n.type_id.starts_with("aeolian.") {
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
    assert!(checked >= 18, "{checked}");
}
