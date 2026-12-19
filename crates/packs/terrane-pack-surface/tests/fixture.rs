//! N06: the fixture project `tests/fixtures/m2/N06.terrane` (every surface node in one graph,
//! and Surface Style in each of its six styles).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every
//! surface node at 128 px. The terrain and the mask come from `basic.noise`, `basic.field_math`
//! and `basic.band_select` (a dev-dependency only: packs do not depend on each other at run
//! time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-surface --test fixture` rewrites the project.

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
use terrane_pack_surface::surface_style::STYLES;
use terrane_testkit::golden::bless_requested;

/// World size of the fixture: 4,096 m, so a 1024 px render has 4 m pixels and the surface
/// detail (layers of 30 m, joints 50 m apart) is resolved.
const WORLD_M: f64 = 4096.0;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N06.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_surface::register(&mut r);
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

/// The N06 fixture on a 4,096 m world: ridged mountains with hills, and on them
///
/// - Rock Layers, Rock Joints, Fine Detail, Deposit Smooth and Step Terraces with their
///   default settings ("Step Terraces" only on the high ground, through a Band Select mask);
/// - one Surface Style per style, labelled "Style <style id>".
pub fn project() -> Project {
    let mut p = Project::new("N06 surface nodes");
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
    wire(g, mountains, "height", terrain, "a");
    wire(g, hills, "height", terrain, "b");
    wire(g, terrain, "height", high, "height");
    let simple = [
        ("surface.rock_layers", "Rock Layers"),
        ("surface.rock_joints", "Rock Joints"),
        ("surface.fine_detail", "Fine Detail"),
        ("surface.deposit_smooth", "Deposit Smooth"),
        ("surface.step_terraces", "Step Terraces"),
    ];
    for (k, (type_id, label)) in simple.iter().enumerate() {
        let n = node(g, type_id, label, [720.0, 160.0 * k as f32], &[]);
        wire(g, terrain, "height", n, "height");
        if *type_id == "surface.step_terraces" {
            wire(g, high, "mask", n, "mask");
        }
    }
    for (k, (style, _)) in STYLES.iter().enumerate() {
        let n = node(
            g,
            "surface.surface_style",
            &format!("Style {style}"),
            [960.0, 160.0 * k as f32],
            &[("style", ParamValue::Enum((*style).into()))],
        );
        wire(g, terrain, "height", n, "height");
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
        if !n.type_id.starts_with("surface.") {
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
    // 11 surface nodes; Rock Layers has 4 outputs and Rock Joints 3
    assert_eq!(checked, 16, "{checked}");
}
