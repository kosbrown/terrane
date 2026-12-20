//! N17: the fixture project `tests/fixtures/m2/N17.terrane` (every color node in one graph).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates the colour output of every
//! color node at 256 px (finite, opaque where expected, not flat). The terrain comes from
//! `basic.*` and `erosion.hydraulic_erosion` (dev-dependencies only: packs do not depend on
//! each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-color --test fixture` rewrites the project.
//!
//! Graph: Mountains + Hills -> Terrain -> Erosion (height, flow).
//! - Natural Colors: Palette Map in Natural mode on the eroded height with its flow.
//! - Height Colors: Palette Map, Gradient mode, a curated relief palette.
//! - Height Flow Lookup: Lookup Map, X = height, Y = flow, two gradients.
//! - Photo Colors: Photo Gradient taking its colours from Natural Colors.
//! - Layers: Color Layers, base Natural Colors, Height Colors (soft light, masked to the high
//!   band by High Ground) and Height Flow Lookup (overlay, 40 %).
//! - Water: Water Tint of Layers with the depth below Sea Level (Constant - height, clamped).

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::{GradientStop, GradientValue, ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_testkit::golden::bless_requested;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N17.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_erosion::register(&mut r);
    terrane_pack_color::register(&mut r);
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

fn wire_slot(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str, slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from, out),
        to: PortRef::new(to, input),
        slot,
    })
    .unwrap();
}

fn wire(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str) {
    wire_slot(g, from, out, to, input, 0);
}

fn f(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

fn e(v: &str) -> ParamValue {
    ParamValue::Enum(v.into())
}

fn hex(s: u32) -> [f32; 4] {
    let c = terrane_color::Rgba::from_u32_rgb(s);
    [c.r, c.g, c.b, 1.0]
}

fn gradient(stops: &[(f32, u32)]) -> ParamValue {
    ParamValue::Gradient(GradientValue {
        stops: stops
            .iter()
            .map(|&(pos, c)| GradientStop { pos, color: hex(c) })
            .collect(),
    })
}

fn layer(blend: &str, opacity: f64) -> Params {
    Params::new()
        .with("blend", e(blend))
        .with("opacity", f(opacity))
        .with("visible", ParamValue::Bool(true))
        .with("solo", ParamValue::Bool(false))
}

/// The N17 fixture: every color node in one small landscape graph (see the module docs).
pub fn project() -> Project {
    let mut p = Project::new("N17 color nodes");
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", e("ridged")),
            ("seed", ParamValue::Seed(23)),
            ("period", f(7000.0)),
            ("warp", f(800.0)),
            ("amplitude", f(2200.0)),
            ("base", f(300.0)),
        ],
    );
    let hills = node(
        g,
        "basic.noise",
        "Hills",
        [0.0, 160.0],
        &[
            ("seed", ParamValue::Seed(5)),
            ("period", f(2500.0)),
            ("amplitude", f(260.0)),
        ],
    );
    let terrain = node(
        g,
        "basic.field_math",
        "Terrain",
        [240.0, 80.0],
        &[("operation", e("add"))],
    );
    let erosion = node(
        g,
        "erosion.hydraulic_erosion",
        "Erosion",
        [480.0, 80.0],
        &[("sim_res", ParamValue::Int(1024))],
    );
    let natural = node(
        g,
        "color.palette_map",
        "Natural Colors",
        [720.0, 0.0],
        &[("mode", e("natural")), ("stream", f(3.0))],
    );
    let heights = node(
        g,
        "color.palette_map",
        "Height Colors",
        [720.0, 160.0],
        &[(
            "palette",
            ParamValue::PaletteRef(Some("cur.relief-green".into())),
        )],
    );
    let lookup = node(
        g,
        "color.lookup_map",
        "Height Flow Lookup",
        [720.0, 320.0],
        &[
            (
                "bottom",
                gradient(&[(0.0, 0x6b5a3e), (0.5, 0xa89a7c), (1.0, 0xf2efe8)]),
            ),
            (
                "top",
                gradient(&[(0.0, 0x2f5a3a), (0.5, 0x3c7f8c), (1.0, 0x9fc6d8)]),
            ),
            ("y_range", e("manual")),
            ("y_low", f(0.0)),
            ("y_high", f(0.5)),
        ],
    );
    let photo = node(
        g,
        "color.photo_gradient",
        "Photo Colors",
        [960.0, 320.0],
        &[("count", ParamValue::Int(7)), ("seed", ParamValue::Seed(3))],
    );
    let high = node(
        g,
        "basic.band_select",
        "High Ground",
        [720.0, 480.0],
        &[
            ("low", f(1400.0)),
            ("high", f(5000.0)),
            ("falloff", f(300.0)),
        ],
    );
    let layers = node(
        g,
        "color.color_layers",
        "Layers",
        [960.0, 80.0],
        &[(
            "layers",
            ParamValue::List(vec![layer("soft_light", 0.6), layer("overlay", 0.4)]),
        )],
    );
    let sea = node(
        g,
        "basic.constant",
        "Sea Level",
        [480.0, 480.0],
        &[("height", f(1050.0))],
    );
    let depth = node(
        g,
        "basic.field_math",
        "Water Depth",
        [720.0, 640.0],
        &[("operation", e("subtract"))],
    );
    let clamp = node(
        g,
        "basic.clamp",
        "Depth",
        [960.0, 640.0],
        &[("low", f(0.0)), ("high", f(4096.0))],
    );
    let water = node(
        g,
        "color.water_tint",
        "Water",
        [1200.0, 80.0],
        &[
            ("water_type", e("lake")),
            ("shore", f(3.0)),
            ("clarity", f(1.5)),
        ],
    );
    wire(g, mountains, "height", terrain, "a");
    wire(g, hills, "height", terrain, "b");
    wire(g, terrain, "height", erosion, "height");
    wire(g, erosion, "height", natural, "value");
    wire(g, erosion, "flow", natural, "flow");
    wire(g, erosion, "height", heights, "value");
    wire(g, erosion, "height", lookup, "x");
    wire(g, erosion, "flow", lookup, "y");
    wire(g, erosion, "height", photo, "value");
    wire(g, natural, "color", photo, "image");
    wire(g, erosion, "height", high, "height");
    wire(g, natural, "color", layers, "base");
    wire_slot(g, heights, "color", layers, "layers", 0);
    wire_slot(g, lookup, "color", layers, "layers", 1);
    wire_slot(g, high, "mask", layers, "layer_masks", 0);
    wire(g, sea, "height", depth, "a");
    wire(g, erosion, "height", depth, "b");
    wire(g, depth, "height", clamp, "height");
    wire(g, layers, "color", water, "color");
    wire(g, clamp, "height", water, "water_depth");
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
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(256)
    };
    let mut checked = 0;
    for (id, n) in &doc.graph.nodes {
        if !n.type_id.starts_with("color.") {
            continue;
        }
        let d = engine
            .evaluate(
                &snap,
                &PortRef::new(*id, "color"),
                doc.world.grid_region(256),
                &opts,
                &CancelToken::new(),
            )
            .unwrap_or_else(|e| panic!("{:?}: {e:?}", n.label));
        let Data::Field(c) = d else {
            panic!("{:?}: not a field", n.label)
        };
        assert!(c.all_finite(), "{:?}", n.label);
        assert_eq!(c.channels, 4);
        // opaque and not one flat colour
        assert!(c.data().chunks(4).all(|p| p[3] > 0.99), "{:?}", n.label);
        let (lo, hi) = c.min_max(1).unwrap();
        assert!(
            hi - lo > 0.02,
            "{:?}: flat green channel {lo}..{hi}",
            n.label
        );
        checked += 1;
    }
    assert_eq!(checked, 6);
}
