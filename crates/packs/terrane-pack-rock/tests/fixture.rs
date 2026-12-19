//! N07: the fixture project `tests/fixtures/m2/N07.terrane`: both rock nodes on a mountain
//! terrain, a rock outcrop (Rock Masses then Gully Carve), Gully Carve masked to the high
//! ground, and the three rock presets as Rock Layers + Rock Joints chains.
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every rock
//! and surface node at 128 px. The terrain, the mask and the preset nodes come from the basic
//! and surface packs (dev-dependencies only: packs do not depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-rock --test fixture` rewrites the project.
//! Renders: `terrane eval tests/fixtures/m2/N07.terrane --node "<label>" --res 1024 --out x.png`.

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
use terrane_pack_rock::presets::PRESETS;
use terrane_testkit::golden::bless_requested;

/// World size of the fixture: 4,096 m, so a 1024 px render has 4 m pixels.
const WORLD_M: f64 = 4096.0;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N07.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_surface::register(&mut r);
    terrane_pack_rock::register(&mut r);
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

/// The N07 fixture on a 4,096 m world: ridged mountains with hills ("Terrain"), and on them
///
/// - "Rock Masses" and "Gully Carve" with their default settings;
/// - "Outcrop Masses" (large, tall rock masses) followed by "Outcrop Gullies";
/// - "Masked Gullies": Gully Carve only on the high ground (a Band Select mask);
/// - each rock preset as its two labelled surface nodes ("Sandstone Layers" -> "Sandstone
///   Joints", "Limestone Layers" -> "Limestone Joints", "Tilted Layers" -> "Layer Joints").
pub fn project() -> Project {
    let mut p = Project::new("N07 rock nodes");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(WORLD_M));
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", ParamValue::Enum("ridged".into())),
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
        &[("operation", ParamValue::Enum("add".into()))],
    );
    wire(g, mountains, "height", terrain, "a");
    wire(g, hills, "height", terrain, "b");
    let high = node(
        g,
        "basic.band_select",
        "High Ground",
        [480.0, 640.0],
        &[
            ("low", f(650.0)),
            ("high", f(5000.0)),
            ("falloff", f(120.0)),
        ],
    );
    wire(g, terrain, "height", high, "height");
    let masses = node(g, "rock.rock_masses", "Rock Masses", [720.0, 0.0], &[]);
    wire(g, terrain, "height", masses, "height");
    let gully = node(g, "rock.gully_carve", "Gully Carve", [720.0, 160.0], &[]);
    wire(g, terrain, "height", gully, "height");
    let outcrop = node(
        g,
        "rock.rock_masses",
        "Outcrop Masses",
        [720.0, 320.0],
        &[
            ("spacing", f(600.0)),
            ("density", f(0.7)),
            ("size", f(0.45)),
            ("height", f(140.0)),
            ("facets", ParamValue::Int(9)),
            ("blend", f(15.0)),
        ],
    );
    wire(g, terrain, "height", outcrop, "height");
    let outcrop_g = node(
        g,
        "rock.gully_carve",
        "Outcrop Gullies",
        [960.0, 320.0],
        &[
            ("spacing", f(50.0)),
            ("depth", f(5.0)),
            ("flow_scale", f(40.0)),
            ("min_slope", f(20.0)),
        ],
    );
    wire(g, outcrop, "height", outcrop_g, "height");
    let masked = node(g, "rock.gully_carve", "Masked Gullies", [720.0, 640.0], &[]);
    wire(g, terrain, "height", masked, "height");
    wire(g, high, "mask", masked, "mask");
    for (k, preset) in PRESETS.iter().enumerate() {
        let patch = preset.patch_for(g).unwrap();
        let first = g.next_id;
        patch.apply(g).unwrap();
        let y = 800.0 + 160.0 * k as f32;
        for (s, id) in (first..g.next_id).enumerate() {
            if let Some(n) = g.nodes.get_mut(&NodeId(id)) {
                n.pos = [720.0 + 240.0 * s as f32, y];
            }
        }
        wire(g, terrain, "height", NodeId(first), "height");
    }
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
        if !(n.type_id.starts_with("rock.") || n.type_id.starts_with("surface.")) {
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
    // 5 rock nodes with 2 outputs each; 3 presets of Rock Layers (4) and Rock Joints (3)
    assert_eq!(checked, 5 * 2 + 3 * 7, "{checked}");
}
