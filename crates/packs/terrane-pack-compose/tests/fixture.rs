//! N08: the fixture project `tests/fixtures/m2/N08.terrane` (every compose node in one graph).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every
//! compose node at 128 px. The terrains come from `basic.noise` and `basic.band_select` (a
//! dev-dependency only: packs do not depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-compose --test fixture` rewrites the project.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params, Transform2D};
use terrane_core::project::format::Project;
use terrane_core::region::DRect;
use terrane_core::registry::Registry;
use terrane_pack_compose::layer_stack::ITEM;
use terrane_testkit::golden::bless_requested;

/// World size of the fixture: 8,192 m, so a 1024 px render has 8 m pixels.
const WORLD_M: f64 = 8192.0;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N08.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_compose::register(&mut r);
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

fn wire(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str, slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from, out),
        to: PortRef::new(to, input),
        slot,
    })
    .unwrap();
}

fn f(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

fn e(s: &str) -> ParamValue {
    ParamValue::Enum(s.into())
}

fn t2(translate: [f64; 2], rotate_deg: f64, scale: [f64; 2]) -> ParamValue {
    ParamValue::Transform2D(Transform2D {
        translate,
        rotate_deg,
        scale,
    })
}

fn item(set: &[(&str, ParamValue)]) -> Params {
    let mut p = Params::defaults(ITEM);
    for (k, v) in set {
        p.set(*k, v.clone());
    }
    p
}

/// The N08 fixture on an 8,192 m world:
///
/// - "Placement": the ridges turned by 45 degrees, shrunk to 0.6 and mirrored at the edges;
/// - "Placement Cut": the ridges turned by -20 degrees, shrunk to 0.5, cut at the world edge,
///   raised by 50 m;
/// - "Layer Stack": hills as the base, the ridges turned by 45 degrees (max, masked to the
///   high ground), domes shrunk to 0.5 (smooth max, cut) and fine grit (add);
/// - "Detail Transfer": the grit's detail on the Layer Stack (Add, slope adapt 1);
/// - "Detail Replace": the ridges' detail replaces the Placement's own (Replace, match 0.5).
pub fn project() -> Project {
    let mut p = Project::new("N08 compose nodes");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(WORLD_M));
    p.world.height_range = (0.0, 2000.0);
    let g = &mut p.graph;
    let ridges = node(
        g,
        "basic.noise",
        "Ridges",
        [0.0, 0.0],
        &[
            ("kind", e("ridged")),
            ("seed", ParamValue::Seed(31)),
            ("period", f(2500.0)),
            ("warp", f(300.0)),
            ("amplitude", f(900.0)),
            ("base", f(100.0)),
        ],
    );
    let hills = node(
        g,
        "basic.noise",
        "Hills",
        [0.0, 160.0],
        &[
            ("seed", ParamValue::Seed(7)),
            ("period", f(1500.0)),
            ("amplitude", f(150.0)),
        ],
    );
    let domes = node(
        g,
        "basic.noise",
        "Domes",
        [0.0, 320.0],
        &[
            ("kind", e("cellular")),
            ("cell_value", e("second")),
            ("seed", ParamValue::Seed(3)),
            ("period", f(3000.0)),
            ("amplitude", f(700.0)),
        ],
    );
    let grit = node(
        g,
        "basic.noise",
        "Grit",
        [0.0, 480.0],
        &[
            ("kind", e("ridged")),
            ("seed", ParamValue::Seed(5)),
            ("period", f(220.0)),
            ("amplitude", f(40.0)),
        ],
    );
    let high = node(
        g,
        "basic.band_select",
        "High Ground",
        [240.0, 640.0],
        &[
            ("low", f(450.0)),
            ("high", f(5000.0)),
            ("falloff", f(150.0)),
        ],
    );
    wire(g, ridges, "height", high, "height", 0);

    let place = node(
        g,
        "compose.placement",
        "Placement",
        [480.0, 0.0],
        &[
            ("transform", t2([1200.0, -800.0], 45.0, [0.6, 0.6])),
            ("edge", e("mirror")),
        ],
    );
    wire(g, ridges, "height", place, "height", 0);
    let cut = node(
        g,
        "compose.placement",
        "Placement Cut",
        [480.0, 160.0],
        &[
            ("transform", t2([-1500.0, 900.0], -20.0, [0.5, 0.5])),
            ("edge", e("cut")),
            ("z_offset", f(50.0)),
        ],
    );
    wire(g, ridges, "height", cut, "height", 0);
    wire(g, high, "mask", cut, "mask", 0);

    let stack = node(
        g,
        "compose.layer_stack",
        "Layer Stack",
        [480.0, 400.0],
        &[(
            "layers",
            ParamValue::List(vec![
                item(&[
                    ("name", ParamValue::Text("Ridges".into())),
                    ("mode", e("max")),
                    ("transform", t2([-1500.0, 1000.0], 45.0, [1.0, 1.0])),
                ]),
                item(&[
                    ("name", ParamValue::Text("Domes".into())),
                    ("mode", e("smooth_max")),
                    ("k", f(120.0)),
                    ("transform", t2([800.0, -600.0], 10.0, [0.5, 0.5])),
                    ("edge", e("cut")),
                    ("opacity", f(0.9)),
                ]),
                item(&[
                    ("name", ParamValue::Text("Grit".into())),
                    ("mode", e("add")),
                    ("z_scale", f(0.5)),
                ]),
            ]),
        )],
    );
    wire(g, hills, "height", stack, "base", 0);
    wire(g, ridges, "height", stack, "layers", 0);
    wire(g, domes, "height", stack, "layers", 1);
    wire(g, grit, "height", stack, "layers", 2);
    wire(g, high, "mask", stack, "layer_masks", 0);

    let dt = node(
        g,
        "compose.detail_transfer",
        "Detail Transfer",
        [720.0, 400.0],
        &[("scale", f(120.0)), ("slope_adapt", f(1.0))],
    );
    wire(g, stack, "height", dt, "target", 0);
    wire(g, grit, "height", dt, "source", 0);
    let dr = node(
        g,
        "compose.detail_transfer",
        "Detail Replace",
        [720.0, 0.0],
        &[
            ("scale", f(150.0)),
            ("mode", e("replace")),
            ("match_amplitude", f(0.5)),
        ],
    );
    wire(g, place, "height", dr, "target", 0);
    wire(g, ridges, "height", dr, "source", 0);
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
        if !n.type_id.starts_with("compose.") {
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
                if o.id == "height" {
                    let (lo, hi) = fl.min_max(0).unwrap();
                    assert!(hi - lo > 10.0, "{:?} is flat: {lo}..{hi}", n.label);
                }
                checked += 1;
            }
        }
    }
    // 2 Placements x 4 outputs, Layer Stack 9, 2 Detail Transfers x 1
    assert_eq!(checked, 19, "{checked}");
}
