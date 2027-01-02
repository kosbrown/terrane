//! N15: the fixture project `tests/fixtures/m2/N15.terrane`: the life nodes on a 2,048 m
//! world of mountains and hills.
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every field output of every
//! life node at 128 px. The terrain and the masks come from the basic pack (a dev-dependency
//! only: packs do not depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-life --test fixture` rewrites the project.
//! Renders: `terrane eval tests/fixtures/m2/N15.terrane --node "<label>" --res 1024 --out x.png`.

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

/// World size of the fixture: 2,048 m, so a 1024 px render has 2 m pixels.
const WORLD_M: f64 = 2048.0;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N15.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_life::register(&mut r);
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

/// The N15 fixture on a 2,048 m world: fBm mountains with hills ("Terrain", about 100-1500 m),
/// a low-ground "Lakes" mask and a high-ground "Snow" mask, and on them
///
/// - "Fragment Scatter" (defaults), "Rock Scatter" (talus), "Channel Rocks" (channel),
///   "Big Blocks" (large blocks on steep ground, rolling far);
/// - "Plant Cover" (temperate, with lakes and snow wired), "Boreal Cover", "Alpine Cover";
/// - "Habitat Layers" (default table, lakes and snow wired);
/// - "Mask Set Merge" (Fragment Scatter + Plant Cover masks) and "Mask Set Split" of it.
pub fn project() -> terrane_core::project::format::Project {
    let mut p = Project::new("N15 life nodes");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(WORLD_M));
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("seed", ParamValue::Seed(17)),
            ("period", f(1800.0)),
            ("octaves", ParamValue::Int(7)),
            ("roughness", f(0.45)),
            ("warp", f(150.0)),
            ("amplitude", f(3470.0)),
            ("base", f(-872.0)),
        ],
    );
    let hills = node(
        g,
        "basic.noise",
        "Hills",
        [0.0, 160.0],
        &[
            ("seed", ParamValue::Seed(4)),
            ("period", f(380.0)),
            ("amplitude", f(40.0)),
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
    let lakes = node(
        g,
        "basic.band_select",
        "Lakes",
        [480.0, 480.0],
        &[
            ("low", f(-1000.0)),
            ("high", f(300.0)),
            ("falloff", f(15.0)),
        ],
    );
    wire(g, terrain, "height", lakes, "height");
    let snow = node(
        g,
        "basic.band_select",
        "Snow",
        [480.0, 640.0],
        &[
            ("low", f(1250.0)),
            ("high", f(5000.0)),
            ("falloff", f(60.0)),
        ],
    );
    wire(g, terrain, "height", snow, "height");

    let frag = node(
        g,
        "life.fragment_scatter",
        "Fragment Scatter",
        [720.0, 0.0],
        &[],
    );
    wire(g, terrain, "height", frag, "height");
    let rock = node(g, "life.rock_scatter", "Rock Scatter", [720.0, 160.0], &[]);
    wire(g, terrain, "height", rock, "height");
    let channel = node(
        g,
        "life.rock_scatter",
        "Channel Rocks",
        [720.0, 320.0],
        &[
            ("setting", e("channel")),
            ("spacing", f(6.0)),
            ("size", f(3.0)),
        ],
    );
    wire(g, terrain, "height", channel, "height");
    let blocks = node(
        g,
        "life.fragment_scatter",
        "Big Blocks",
        [720.0, 480.0],
        &[
            ("spacing", f(14.0)),
            ("size", f(9.0)),
            ("type", e("blocks")),
            ("amount", f(0.8)),
            ("roll", f(120.0)),
            ("friction", f(30.0)),
        ],
    );
    wire(g, terrain, "height", blocks, "height");

    let cover = node(g, "life.plant_cover", "Plant Cover", [960.0, 0.0], &[]);
    wire(g, terrain, "height", cover, "height");
    wire(g, lakes, "mask", cover, "water");
    wire(g, snow, "mask", cover, "snow");
    let boreal = node(
        g,
        "life.plant_cover",
        "Boreal Cover",
        [960.0, 160.0],
        &[("biome", e("boreal")), ("spacing", f(6.0))],
    );
    wire(g, terrain, "height", boreal, "height");
    wire(g, lakes, "mask", boreal, "water");
    let alpine = node(
        g,
        "life.plant_cover",
        "Alpine Cover",
        [960.0, 320.0],
        &[("biome", e("alpine")), ("warmth", f(3.0))],
    );
    wire(g, terrain, "height", alpine, "height");
    wire(g, snow, "mask", alpine, "snow");
    let habitat = node(
        g,
        "life.habitat_layers",
        "Habitat Layers",
        [960.0, 480.0],
        &[],
    );
    wire(g, terrain, "height", habitat, "height");
    wire(g, lakes, "mask", habitat, "water");
    wire(g, snow, "mask", habitat, "snow");

    let collector = node(
        g,
        "life.mask_collector",
        "Mask Set Merge",
        [1200.0, 0.0],
        &[],
    );
    wire(g, frag, "masks", collector, "masks");
    wire(g, cover, "masks", collector, "masks_2");
    let split = node(
        g,
        "life.mask_split",
        "Mask Set Split",
        [1440.0, 0.0],
        &[("key", ParamValue::Text("user.species.beech".into()))],
    );
    wire(g, collector, "masks", split, "masks");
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
        if !n.type_id.starts_with("life.") {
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
            match &d {
                Data::Field(fl) => {
                    assert!(fl.all_finite(), "{:?} `{}`", n.label, o.id);
                    checked += 1;
                }
                Data::Points(p) => assert!(!p.is_empty(), "{:?} has no points", n.label),
                _ => {}
            }
        }
    }
    // 4 fragment nodes x 4 fields, 3 plant covers x 12, habitat 5, split 20
    assert_eq!(checked, 4 * 4 + 3 * 12 + 5 + 20, "{checked}");
}
