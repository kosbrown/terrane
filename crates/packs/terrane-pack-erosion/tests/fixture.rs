//! N11: the fixture project `tests/fixtures/m2/N11.terrane` (every erosion node in one graph)
//! and the 16x golden of Hydraulic Erosion (plan 9; definition of done of N11: river beds show
//! no re-added noise when the request is 16 times finer than the simulation).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every node
//! at 256 px. The terrain comes from `basic.noise` (a dev-dependency only: packs do not depend
//! on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-erosion --test fixture` rewrites the project and
//! the golden.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_testkit::golden::{Golden, bless_requested};
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N11.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_erosion::register(&mut r);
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

/// The N11 fixture: ridged mountains with rolling hills, and every erosion node on them.
///
/// - Hydraulic Erosion at S = 1024 (valleys, rivers, deposits) and "River Detail", the same
///   node at S = 64, so a 1024 request runs the tile phase at 16x (damped detail, guided
///   incision, droplets).
/// - Thermal Erosion and Talus Apron on the mountains; Debris Settle on the thermal result
///   with its debris as the loose layer; Cut Deepen (canyons) and Rill Lines.
pub fn project() -> Project {
    let mut p = Project::new("N11 erosion nodes");
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", ParamValue::Enum("ridged".into())),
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
        &[("operation", ParamValue::Enum("add".into()))],
    );
    let hydro = node(
        g,
        "erosion.hydraulic_erosion",
        "Hydraulic Erosion",
        [480.0, 0.0],
        &[("sim_res", i(1024))],
    );
    let detail = node(
        g,
        "erosion.hydraulic_erosion",
        "River Detail",
        [480.0, 160.0],
        &[("sim_res", i(64)), ("iterations", i(30))],
    );
    let thermal = node(
        g,
        "erosion.thermal_erosion",
        "Thermal Erosion",
        [480.0, 320.0],
        &[("sim_res", i(512)), ("iterations", i(120))],
    );
    let apron = node(
        g,
        "erosion.talus_apron",
        "Talus Apron",
        [480.0, 480.0],
        &[
            ("sim_res", i(512)),
            ("cliff_angle", ParamValue::Angle(40.0)),
        ],
    );
    let settle = node(
        g,
        "erosion.debris_settle",
        "Debris Settle",
        [720.0, 320.0],
        &[],
    );
    let cut = node(
        g,
        "erosion.cut_deepen",
        "Cut Deepen",
        [480.0, 640.0],
        &[("sim_res", i(1024))],
    );
    let rills = node(g, "erosion.rill_lines", "Rill Lines", [720.0, 0.0], &[]);
    wire(g, mountains, "height", terrain, "a");
    wire(g, hills, "height", terrain, "b");
    wire(g, terrain, "height", hydro, "height");
    wire(g, terrain, "height", detail, "height");
    wire(g, terrain, "height", thermal, "height");
    wire(g, terrain, "height", apron, "height");
    wire(g, thermal, "height", settle, "height");
    wire(g, thermal, "debris", settle, "loose");
    wire(g, terrain, "height", cut, "height");
    wire(g, hydro, "height", rills, "height");
    p
}

fn eval(
    engine: &Engine,
    snap: &GraphSnapshot,
    id: NodeId,
    port: &str,
    res: u32,
    ctx: u32,
    doc: &Project,
) -> Data {
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(ctx)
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

fn label_id(doc: &Project, label: &str) -> NodeId {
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
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let mut checked = 0;
    for (id, n) in &doc.graph.nodes {
        if !n.type_id.starts_with("erosion.") {
            continue;
        }
        let spec = reg.spec(&n.type_id).unwrap();
        for o in spec.outputs {
            let d = eval(&engine, &snap, *id, o.id, 128, 128, &doc);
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
    assert!(checked >= 20, "{checked}");
}

/// Roughness of a height field: mean absolute Laplacian over the pixels where `sel` is true.
fn roughness(h: &Field, sel: &[bool]) -> f64 {
    let (w, hh) = (h.region.w as usize, h.region.h as usize);
    let d = h.data();
    let (mut s, mut n) = (0.0f64, 0usize);
    for y in 1..hh - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if !sel[i] {
                continue;
            }
            let l = d[i - 1] + d[i + 1] + d[i - w] + d[i + w] - 4.0 * d[i];
            s += l.abs() as f64;
            n += 1;
        }
    }
    s / n.max(1) as f64
}

/// Definition of done: at 16x above S, river beds keep no re-added noise. The request is 1024
/// px with S = 64 ("River Detail"). In stream pixels (flow mask above 0.6) the roughness of the
/// added detail must be well below the roughness of the input there and of the slopes.
#[test]
fn river_beds_show_no_readded_noise_at_16x() {
    let doc = project();
    let reg = registry();
    let engine = Engine::new(reg, Budget::new(2 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let id = label_id(&doc, "River Detail");
    let terrain = label_id(&doc, "Terrain");
    let res = 1024;
    let h = eval(&engine, &snap, id, "height", res, 4096, &doc);
    let flow = eval(&engine, &snap, id, "flow", res, 4096, &doc);
    let inp = eval(&engine, &snap, terrain, "height", res, 4096, &doc);
    let (h, flow, inp) = (
        h.as_field().unwrap().clone(),
        flow.as_field().unwrap().clone(),
        inp.as_field().unwrap().clone(),
    );
    let stream: Vec<bool> = flow.data().iter().map(|v| *v > 0.6).collect();
    // slopes: the 30 % of pixels with the least flow (at S = 64 a cell already drains 6.5 ha),
    // without the ground under sediment: lakes have little flow too, but their beds are smooth
    let deposit = eval(&engine, &snap, id, "deposit", res, 4096, &doc);
    let deposit = deposit.as_field().unwrap();
    let mut sorted: Vec<f32> = flow.data().to_vec();
    sorted.sort_by(f32::total_cmp);
    let low = sorted[sorted.len() * 3 / 10];
    let slope: Vec<bool> = (flow.data().iter().zip(deposit.data()))
        .map(|(v, d)| *v <= low && *d < 0.02)
        .collect();
    let n_slope = slope.iter().filter(|s| **s).count();
    assert!(n_slope > 2000, "slope pixels {n_slope}");
    let n_stream = stream.iter().filter(|s| **s).count();
    assert!(n_stream > 2000, "stream pixels {n_stream}");
    let r_bed = roughness(&h, &stream);
    let r_in_bed = roughness(&inp, &stream);
    let r_slope = roughness(&h, &slope);
    println!("roughness: river beds {r_bed:.3} (input there {r_in_bed:.3}), slopes {r_slope:.3}");
    assert!(
        r_bed < 0.5 * r_in_bed,
        "river beds keep the input noise: {r_bed} vs {r_in_bed}"
    );
    assert!(
        r_bed < 0.6 * r_slope,
        "river beds as rough as slopes: {r_bed} vs {r_slope}"
    );
    // the golden (256 px crop of the centre, plan 9 tolerance) and its hillshade
    let c = terrane_core::region::Region::on_grid(h.region.px, 384, 384, 256, 256);
    let crop = h.crop(&c).unwrap();
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    golden
        .check_field("river_detail_16x/height", &crop, 2.0 / 65535.0)
        .unwrap_or_else(|e| panic!("{e}"));
    let hs = hillshade(&crop, ShadeOpts::default());
    let png = encode_png(crop.region.w, crop.region.h, 1, &hs).unwrap();
    golden
        .check_bytes("river_detail_16x/height.hillshade.png", &png)
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = FieldKind::Height;
}
