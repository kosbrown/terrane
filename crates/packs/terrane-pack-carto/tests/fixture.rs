//! N19: the fixture project `tests/fixtures/m2/N19.terrane` (a Map Sheet in every style on one
//! terrain with sea and marsh).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every Map Sheet at 128 px
//! (finite, in range, not flat). The terrain comes from `basic.noise`, `basic.field_math` and
//! `basic.band_select` (a dev-dependency only: packs do not depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-carto --test fixture` rewrites the project.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_testkit::golden::bless_requested;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N19.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_carto::register(&mut r);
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

fn e(v: &str) -> ParamValue {
    ParamValue::Enum(v.into())
}

/// The labels of the Map Sheets of the fixture (`terrane eval --node <label>`).
pub const SHEETS: &[&str] = &[
    "Topographic Map",
    "Hypsometric Map",
    "Ink Map",
    "Nautical Map",
    "Blueprint Map",
];

/// Ridged mountains plus rolling hills ("Terrain") with ground below sea level along one
/// side, "Marsh" (a band of low ground just above the sea as a water mask), and one Map Sheet per style. The
/// world's height range starts below sea level, so the sea shows. Labels are unique.
pub fn project() -> Project {
    let mut p = Project::new("N19 map sheets");
    p.world.height_range = (-600.0, 2000.0);
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", e("ridged")),
            ("seed", ParamValue::Seed(41)),
            ("period", f(7000.0)),
            ("warp", f(900.0)),
            ("amplitude", f(2200.0)),
            ("base", f(-1100.0)),
        ],
    );
    let hills = node(
        g,
        "basic.noise",
        "Hills",
        [0.0, 160.0],
        &[
            ("seed", ParamValue::Seed(8)),
            ("period", f(2600.0)),
            ("amplitude", f(300.0)),
        ],
    );
    let terrain = node(
        g,
        "basic.field_math",
        "Terrain",
        [240.0, 80.0],
        &[("operation", e("add"))],
    );
    let marsh = node(
        g,
        "basic.band_select",
        "Marsh",
        [480.0, 200.0],
        &[("low", f(0.0)), ("high", f(25.0)), ("falloff", f(10.0))],
    );
    wire(g, mountains, "height", terrain, "a");
    wire(g, hills, "height", terrain, "b");
    wire(g, terrain, "height", marsh, "height");
    let mut y = 0.0;
    for (label, style) in
        SHEETS
            .iter()
            .zip(["topographic", "hypsometric", "ink", "nautical", "blueprint"])
    {
        let mut set = vec![("style", e(style))];
        if style == "blueprint" || style == "nautical" {
            set.push(("grid", ParamValue::Bool(true)));
        }
        if style == "hypsometric" {
            set.push(("interval", f(100.0)));
        }
        let n = node(g, "carto.map_sheet", label, [720.0, y], &set);
        wire(g, terrain, "height", n, "height");
        if style == "topographic" || style == "ink" {
            wire(g, marsh, "mask", n, "water");
        }
        y += 140.0;
    }
    p
}

fn eval(engine: &Engine, snap: &GraphSnapshot, id: NodeId, r: Region, doc: &Project) -> Field {
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(512)
    };
    engine
        .evaluate(
            snap,
            &PortRef::new(id, "color"),
            r,
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|e| panic!("{id:?}: {e:?}"))
        .as_field()
        .unwrap()
        .as_ref()
        .clone()
}

fn find(doc: &Project, label: &str) -> NodeId {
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
    assert_eq!(doc.world, built.world);
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg, Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    for label in SHEETS {
        let c = eval(
            &engine,
            &snap,
            find(&doc, label),
            doc.world.grid_region(128),
            &doc,
        );
        assert!(c.all_finite(), "{label}");
        for ch in 0..4 {
            let (lo, hi) = c.min_max(ch).unwrap();
            assert!(lo >= 0.0 && hi <= 1.0, "{label} {ch}: {lo}..{hi}");
        }
        let (lo, hi) = c.min_max(1).unwrap();
        assert!(hi - lo > 0.2, "{label} is nearly flat: {lo}..{hi}");
    }
}

/// Through the real evaluator (context field from the engine): the 3 x 3 tile layout at odd
/// offsets equals the whole request bit for bit, labels included, for every style.
#[test]
fn map_sheets_are_tile_invariant_through_the_engine() {
    let doc = project();
    let engine = Engine::new(registry(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let g = doc.world.grid_region(512);
    let [gx, gy] = g.world_px();
    let region = Region::on_grid(g.px, gx + 129, gy + 85, 256, 256);
    let tiles = terrane_testkit::cfg::tile_layout(&region);
    for label in SHEETS {
        let id = find(&doc, label);
        let whole = eval(&engine, &snap, id, region, &doc);
        let mut tiled = Field::with_channels(whole.kind, region, whole.channels);
        for t in &tiles {
            tiled.paste(&eval(&engine, &snap, id, *t, &doc)).unwrap();
        }
        assert!(
            whole.bits_eq(&tiled),
            "{label}: tiles differ from the whole request"
        );
    }
}
