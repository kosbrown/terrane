//! N18: the fixture project `tests/fixtures/m2/N18.terrane` (both weather nodes in one graph).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every
//! weather node at 128 px. Terrain and colour come from `basic.noise`, `erosion.*` and
//! `color.palette_map` (dev-dependencies only: packs do not depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-weather --test fixture` rewrites the project.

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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N18.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_erosion::register(&mut r);
    terrane_pack_color::register(&mut r);
    terrane_pack_weather::register(&mut r);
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

/// The N18 fixture on an 8 km world.
///
/// - "Mountains" (ridged noise) -> "Erosion" (hydraulic, S 512) -> "Rock Colors" (Palette Map,
///   Natural mode with the erosion flow).
/// - "Pigment Transport" (S 1024) moves the rock colours with the erosion wear and deposit;
///   "Pigment Detail" is the same node at S 256 (the tile phase at 4x at 1024 px).
/// - "Mineral Staining" (iron, S 1024) on the transported colours; "Copper Streaks" (copper,
///   S 256, long streaks).
/// - "Salt Flats" (carbonate) on "Lowland", a gentle noise with closed hollows: salt rings and
///   crust.
pub fn project() -> Project {
    let mut p = Project::new("N18 weather nodes");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(8192.0));
    p.world.height_range = (0.0, 3000.0);
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", ParamValue::Enum("ridged".into())),
            ("seed", ParamValue::Seed(23)),
            ("period", f(4000.0)),
            ("octaves", i(6)),
            ("warp", f(400.0)),
            ("amplitude", f(1600.0)),
            ("base", f(300.0)),
        ],
    );
    let erosion = node(
        g,
        "erosion.hydraulic_erosion",
        "Erosion",
        [240.0, 0.0],
        &[("sim_res", i(512))],
    );
    let colors = node(
        g,
        "color.palette_map",
        "Rock Colors",
        [480.0, 0.0],
        &[("mode", ParamValue::Enum("natural".into()))],
    );
    let pigment = node(
        g,
        "weather.pigment_transport",
        "Pigment Transport",
        [720.0, 0.0],
        &[("sim_res", i(1024))],
    );
    let detail = node(
        g,
        "weather.pigment_transport",
        "Pigment Detail",
        [720.0, 160.0],
        &[("sim_res", i(256)), ("pickup", f(0.6))],
    );
    let iron = node(
        g,
        "weather.mineral_staining",
        "Mineral Staining",
        [960.0, 0.0],
        &[("sim_res", i(1024))],
    );
    let copper = node(
        g,
        "weather.mineral_staining",
        "Copper Streaks",
        [960.0, 160.0],
        &[
            ("sim_res", i(256)),
            ("preset", ParamValue::Enum("copper".into())),
            ("streak_length", f(500.0)),
            ("patch_size", f(60.0)),
            ("coverage", f(0.3)),
            ("streak_spacing", f(30.0)),
        ],
    );
    let lowland = node(
        g,
        "basic.noise",
        "Lowland",
        [0.0, 320.0],
        &[
            ("seed", ParamValue::Seed(7)),
            ("period", f(2500.0)),
            ("amplitude", f(60.0)),
            ("base", f(200.0)),
        ],
    );
    let salt = node(
        g,
        "weather.mineral_staining",
        "Salt Flats",
        [240.0, 320.0],
        &[
            ("sim_res", i(1024)),
            ("preset", ParamValue::Enum("carbonate".into())),
            ("amount", f(0.3)),
            ("ring_spacing", f(2.0)),
            ("rings", i(5)),
            ("crust_slope", ParamValue::Angle(1.0)),
            ("min_depth", f(2.0)),
        ],
    );
    wire(g, mountains, "height", erosion, "height");
    wire(g, erosion, "height", colors, "value");
    wire(g, erosion, "flow", colors, "flow");
    for n in [pigment, detail] {
        wire(g, colors, "color", n, "color");
        wire(g, erosion, "height", n, "height");
        wire(g, erosion, "wear", n, "wear");
        wire(g, erosion, "deposit", n, "deposit");
    }
    wire(g, pigment, "color", iron, "color");
    wire(g, erosion, "height", iron, "height");
    wire(g, colors, "color", copper, "color");
    wire(g, erosion, "height", copper, "height");
    wire(g, lowland, "height", salt, "height");
    p
}

fn eval(engine: &Engine, snap: &GraphSnapshot, id: NodeId, port: &str, doc: &Project) -> Data {
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(128)
    };
    engine
        .evaluate(
            snap,
            &PortRef::new(id, port),
            doc.world.grid_region(128),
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
        if !n.type_id.starts_with("weather.") {
            continue;
        }
        let spec = reg.spec(&n.type_id).unwrap();
        for o in spec.outputs {
            if let Data::Field(fl) = eval(&engine, &snap, *id, o.id, &doc) {
                assert!(fl.all_finite(), "{:?} `{}`", n.label, o.id);
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 2 * 2 + 3 * 3);
}
