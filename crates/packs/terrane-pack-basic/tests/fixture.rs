//! N01: the fixture project `tests/fixtures/m2/N01.terrane` (every basic node in one graph) and
//! the goldens of every node (plan 9: 256 x 256, tolerance 2/65535 of the range, plus a
//! hillshade PNG of height outputs).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, evaluates every output of every node, and
//! compares the field outputs with `tests/golden/<node label>/<output>.tgf` (and the
//! hillshade `.png` for heights).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-basic --test fixture` rewrites the project and
//! the goldens.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::FieldKind;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_pack_basic::output::{ExportSettings, Format, Layout, Port};
use terrane_testkit::golden::{Golden, bless_requested};
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

/// Golden resolution and tolerance (plan 9).
const GOLDEN_RES: u32 = 256;
const GOLDEN_TOL: f32 = 2.0 / 65535.0;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N01.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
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

/// The N01 fixture: every node of the pack in one small landscape graph.
///
/// Noise (rolling fBm) and Ridged Noise (warped ridges) are joined by Field Math (smooth max);
/// Band Select picks the high band; Mask Blend puts Cell Noise (cellular edge ridges) there;
/// Remap flattens the valleys through a curve; Clamp cuts a smooth floor and top; Blur softens
/// the result, which goes to Output (with the band mask). Constant, Invert, Slope Band and
/// Convert show the remaining nodes.
pub fn project() -> Project {
    let mut p = Project::new("N01 basic nodes");
    let g = &mut p.graph;
    let noise = node(
        g,
        "basic.noise",
        "Noise",
        [0.0, 0.0],
        &[("seed", ParamValue::Seed(11))],
    );
    let ridged = node(
        g,
        "basic.noise",
        "Ridged Noise",
        [0.0, 160.0],
        &[
            ("kind", e("ridged")),
            ("seed", ParamValue::Seed(23)),
            ("period", f(6000.0)),
            ("warp", f(700.0)),
            ("amplitude", f(2200.0)),
        ],
    );
    let cells = node(
        g,
        "basic.noise",
        "Cell Noise",
        [0.0, 320.0],
        &[
            ("kind", e("cellular")),
            ("cell_value", e("edge")),
            ("period", f(2500.0)),
            ("amplitude", f(900.0)),
            ("base", f(1600.0)),
            ("warp", f(300.0)),
        ],
    );
    let constant = node(
        g,
        "basic.constant",
        "Constant",
        [0.0, 480.0],
        &[("height", f(400.0)), ("mask", f(0.5))],
    );
    let math = node(
        g,
        "basic.field_math",
        "Field Math",
        [240.0, 80.0],
        &[("operation", e("smooth_max")), ("smoothness", f(300.0))],
    );
    let band = node(
        g,
        "basic.band_select",
        "Band Select",
        [480.0, 240.0],
        &[
            ("low", f(1900.0)),
            ("high", f(4096.0)),
            ("falloff", f(300.0)),
        ],
    );
    let slope = node(
        g,
        "basic.band_select",
        "Slope Band",
        [480.0, 400.0],
        &[
            ("by", e("slope")),
            ("low_slope", f(12.0)),
            ("high_slope", f(90.0)),
            ("slope_falloff", f(4.0)),
        ],
    );
    let blend = node(
        g,
        "basic.mask_blend",
        "Mask Blend",
        [720.0, 80.0],
        &[("strength", f(0.6))],
    );
    let remap = node(
        g,
        "basic.remap",
        "Remap",
        [960.0, 80.0],
        &[
            ("in_min", f(0.0)),
            ("in_max", f(3000.0)),
            ("out_min", f(0.0)),
            ("out_max", f(3400.0)),
            (
                "curve",
                ParamValue::Curve1D(vec![[0.0, 0.0], [0.4, 0.18], [1.0, 1.0]]),
            ),
        ],
    );
    let clamp = node(
        g,
        "basic.clamp",
        "Clamp",
        [1200.0, 80.0],
        &[
            ("low", f(250.0)),
            ("high", f(3100.0)),
            ("smoothness", f(150.0)),
        ],
    );
    let blur = node(
        g,
        "basic.blur",
        "Blur",
        [1440.0, 80.0],
        &[("radius", f(40.0))],
    );
    let invert = node(g, "basic.invert", "Invert", [240.0, 480.0], &[]);
    let convert = node(g, "basic.convert", "Convert", [720.0, 320.0], &[]);
    let settings = ExportSettings {
        port: Port::Height,
        name: "n01".into(),
        format: Format::Png,
        layout: Layout::Single,
        ..ExportSettings::default()
    };
    let output = node(g, "basic.output", "Output", [1680.0, 80.0], &[]);
    if let Some(n) = g.nodes.get_mut(&output) {
        n.params = settings.to_params();
    }
    wire(g, noise, "height", math, "a");
    wire(g, ridged, "height", math, "b");
    wire(g, math, "height", band, "height");
    wire(g, math, "height", slope, "height");
    wire(g, math, "height", blend, "a");
    wire(g, cells, "height", blend, "b");
    wire(g, band, "mask", blend, "mask");
    wire(g, blend, "height", remap, "height");
    wire(g, remap, "height", clamp, "height");
    wire(g, clamp, "height", blur, "height");
    wire(g, blur, "height", output, "height");
    wire(g, band, "mask", output, "mask");
    wire(g, noise, "height", invert, "height");
    wire(g, slope, "mask", convert, "mask");
    let _ = constant;
    p
}

fn golden_dir(label: &str) -> String {
    label.to_ascii_lowercase().replace(' ', "_")
}

#[test]
fn fixture_project_loads_checks_evaluates_and_matches_goldens() {
    let path = project_path();
    let bless = bless_requested();
    let built = project();
    if bless {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(&path).unwrap();
    }
    let loaded = Project::load(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e} (TERRANE_BLESS=1 writes the fixture project)",
            path.display()
        )
    });
    let doc = loaded.project;
    assert_eq!(
        doc.graph, built.graph,
        "the file differs from the built project"
    );
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    // the Output node's parameters are its export settings
    let out = doc
        .graph
        .nodes
        .values()
        .find(|n| n.type_id == "basic.output")
        .unwrap();
    let spec = reg.spec("basic.output").unwrap();
    let s =
        ExportSettings::from_params(&Params::normalize(spec.params, &out.params).unwrap()).unwrap();
    assert_eq!(s.name, "n01");
    assert!(s.problems().is_empty(), "{:?}", s.problems());

    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(GOLDEN_RES)
    };
    let region = doc.world.grid_region(GOLDEN_RES);
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let mut checked = 0;
    // fields with the same bits as one already stored (pass-throughs) get no golden of their own
    let mut seen: Vec<Arc<terrane_core::field::Field>> = Vec::new();
    for (id, n) in &doc.graph.nodes {
        let spec = reg.spec(&n.type_id).unwrap();
        let label = n.label.clone().unwrap_or_default();
        for o in spec.outputs {
            let d = engine
                .evaluate(
                    &snap,
                    &PortRef::new(*id, o.id),
                    region,
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap_or_else(|e| panic!("{label} `{}`: {e:?}", o.id));
            let Data::Field(fl) = &d else {
                continue;
            };
            assert!(fl.all_finite(), "{label} `{}`", o.id);
            checked += 1;
            // goldens only for single-channel fields that are not uniform (colour outputs and
            // constants are covered by the analytic unit tests; this keeps the files small)
            let uniform = fl.min_max(0).is_some_and(|(lo, hi)| lo == hi);
            if fl.channels != 1
                || uniform
                || seen
                    .iter()
                    .any(|x| x.region == fl.region && x.data() == fl.data())
            {
                continue;
            }
            seen.push(fl.clone());
            let name = format!("{}/{}", golden_dir(&label), o.id);
            golden
                .check_field(&name, fl, GOLDEN_TOL)
                .unwrap_or_else(|e| panic!("{e}"));
            if fl.kind == FieldKind::Height && o.id == "height" {
                let hs = hillshade(fl, ShadeOpts::default());
                let png = encode_png(fl.region.w, fl.region.h, 1, &hs).unwrap();
                golden
                    .check_bytes(&format!("{name}.hillshade.png"), &png)
                    .unwrap_or_else(|e| panic!("{e}"));
            }
        }
    }
    println!(
        "{} nodes, {checked} field outputs evaluated, {} goldens",
        doc.graph.nodes.len(),
        seen.len()
    );
    assert!(checked >= 20);
}
