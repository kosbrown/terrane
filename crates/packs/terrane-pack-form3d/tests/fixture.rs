//! N10: the fixture project `tests/fixtures/m2/N10.terrane`: every form3d node on a
//! 4,096 x 2,048 m world (a 2:1 world, so Sphere Noise maps a whole planet).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every form3d
//! node at 128 px. The terrain comes from the basic pack (dev-dependency only: packs do not
//! depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-form3d --test fixture` rewrites the project.
//! Renders: `terrane eval tests/fixtures/m2/N10.terrane --node "<label>" --res 1024 --out x.png`.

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

/// World of the fixture: 4,096 x 2,048 m, so a 1024 px render has 4 m pixels.
const WORLD: (f64, f64) = (4096.0, 2048.0);

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N10.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_form3d::register(&mut r);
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

/// The N10 fixture:
///
/// - "Terrain": ridged mountains plus hills; "Mesas": a steep noise clamped to flat tops;
/// - "Volume Displace" (defaults) on the terrain, "Cliff Bulges" (3D noise, 30 m) and
///   "Rock Cells" (triplanar cells pattern) on the mesas;
/// - one Pattern node per kind ("Masonry", "Wood Planks", "Wood Rings", "Cracked Cells",
///   "Hex Tiles", "Stripes", "Studs", "Weave"), 512 m tiles;
/// - "Planet" (Sphere Noise, smooth) and "Ridged Planet" (ridged, warped);
/// - "Variant" and "Variant B" (another seed, stronger warp) of the terrain.
pub fn project() -> Project {
    let mut p = Project::new("N10 form3d nodes");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::new(WORLD.0, WORLD.1));
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", e("ridged")),
            ("seed", ParamValue::Seed(31)),
            ("period", f(2500.0)),
            ("warp", f(300.0)),
            ("amplitude", f(900.0)),
            ("base", f(200.0)),
        ],
    );
    let hills = node(
        g,
        "basic.noise",
        "Hills",
        [0.0, 160.0],
        &[
            ("seed", ParamValue::Seed(7)),
            ("period", f(900.0)),
            ("amplitude", f(120.0)),
        ],
    );
    let terrain = node(
        g,
        "basic.field_math",
        "Terrain",
        [240.0, 80.0],
        &[("operation", e("add"))],
    );
    wire(g, mountains, "height", terrain, "a");
    wire(g, hills, "height", terrain, "b");
    let mesa_base = node(
        g,
        "basic.noise",
        "Mesa Base",
        [0.0, 320.0],
        &[
            ("seed", ParamValue::Seed(5)),
            ("period", f(1400.0)),
            ("octaves", ParamValue::Int(3)),
            ("amplitude", f(9000.0)),
            ("base", f(-4000.0)),
        ],
    );
    let mesas = node(
        g,
        "basic.clamp",
        "Mesas",
        [240.0, 320.0],
        &[("low", f(250.0)), ("high", f(520.0))],
    );
    wire(g, mesa_base, "height", mesas, "height");

    let vd = node(
        g,
        "form3d.volume_displace",
        "Volume Displace",
        [480.0, 0.0],
        &[],
    );
    wire(g, terrain, "height", vd, "height");
    let bulges = node(
        g,
        "form3d.volume_displace",
        "Cliff Bulges",
        [480.0, 160.0],
        &[
            ("amplitude", f(30.0)),
            ("scale", f(160.0)),
            ("octaves", ParamValue::Int(4)),
            ("smoothing", f(12.0)),
            ("steep_only", f(0.8)),
        ],
    );
    wire(g, mesas, "height", bulges, "height");
    let cells = node(
        g,
        "form3d.volume_displace",
        "Rock Cells",
        [480.0, 320.0],
        &[
            ("source", e("pattern")),
            ("pattern", e("cells")),
            ("pattern_size", f(240.0)),
            ("count", ParamValue::Int(4)),
            ("amplitude", f(14.0)),
            ("steep_only", f(1.0)),
        ],
    );
    wire(g, mesas, "height", cells, "height");

    let kinds = [
        ("masonry", "Masonry"),
        ("planks", "Wood Planks"),
        ("rings", "Wood Rings"),
        ("cells", "Cracked Cells"),
        ("hex", "Hex Tiles"),
        ("stripes", "Stripes"),
        ("studs", "Studs"),
        ("weave", "Weave"),
    ];
    for (k, (id, label)) in kinds.iter().enumerate() {
        node(
            g,
            "form3d.pattern",
            label,
            [720.0, 160.0 * k as f32],
            &[
                ("pattern", e(id)),
                ("tile_size", f(512.0)),
                (
                    "count",
                    ParamValue::Int(if *id == "masonry" { 10 } else { 6 }),
                ),
                ("depth", f(12.0)),
            ],
        );
    }

    node(
        g,
        "form3d.sphere_noise",
        "Planet",
        [960.0, 0.0],
        &[("period", f(900.0)), ("octaves", ParamValue::Int(8))],
    );
    node(
        g,
        "form3d.sphere_noise",
        "Ridged Planet",
        [960.0, 160.0],
        &[
            ("mode", e("ridged")),
            ("period", f(1200.0)),
            ("octaves", ParamValue::Int(8)),
            ("warp", f(250.0)),
            ("seed", ParamValue::Seed(4)),
        ],
    );

    let v = node(g, "form3d.variant", "Variant", [480.0, 480.0], &[]);
    wire(g, terrain, "height", v, "height");
    let vb = node(
        g,
        "form3d.variant",
        "Variant B",
        [480.0, 640.0],
        &[
            ("seed", ParamValue::Seed(2)),
            ("warp", f(300.0)),
            ("shift", f(700.0)),
        ],
    );
    wire(g, terrain, "height", vb, "height");
    p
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
    assert_eq!(doc.world.rect, built.world.rect);
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(128)
    };
    let mut checked = 0;
    for (id, n) in &doc.graph.nodes {
        if !n.type_id.starts_with("form3d.") {
            continue;
        }
        let spec = reg.spec(&n.type_id).unwrap();
        for o in spec.outputs {
            let d = engine
                .evaluate(
                    &snap,
                    &PortRef::new(*id, o.id),
                    doc.world.grid_region(128),
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap_or_else(|e| panic!("{:?} `{}`: {e:?}", n.label, o.id));
            if let Data::Field(fl) = &d {
                assert!(fl.all_finite(), "{:?} `{}`", n.label, o.id);
                checked += 1;
            }
        }
    }
    // 3 Volume Displace x 2, 8 Pattern x 3, 2 Sphere Noise x 2, 2 Variant x 1
    assert_eq!(checked, 3 * 2 + 8 * 3 + 2 * 2 + 2, "{checked}");
}
