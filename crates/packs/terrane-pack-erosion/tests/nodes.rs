//! N11 definition of done, checked on whole node graphs through the engine:
//!
//! - preserve_volume keeps the volume within 1e-4 of the worn volume (at S, over the prepare
//!   region);
//! - Thermal Erosion keeps the mass exactly through `prepare` (outside removal areas);
//! - 1 and 4 threads give the same bits (CPU path) for Hydraulic and Thermal Erosion;
//! - the streams of Hydraulic Erosion at simulation resolution 512 cover at least 80 % of the
//!   main streams at 1024 (stream mask dilated by 2 cells; target of E1b, rule 4 structural).
//!
//! The terrain comes from `basic.noise` (a dev-dependency only).

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::global::prepare_region;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{STREAM_OVERLAP_DILATE, STREAM_OVERLAP_MIN_COVER};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_testkit::metrics::stream_overlap;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_erosion::register(&mut r);
    Arc::new(r)
}

/// Ridged mountains (as in the fixture) and one erosion node with `set` on them.
fn graph(type_id: &str, set: &[(&str, ParamValue)]) -> (Project, NodeId, NodeId) {
    let mut p = Project::new("N11 node checks");
    let g: &mut GraphDoc = &mut p.graph;
    let mut n = NodeDoc::new("basic.noise");
    for (k, v) in [
        ("kind", ParamValue::Enum("ridged".into())),
        ("seed", ParamValue::Seed(23)),
        ("period", ParamValue::Float(7000.0)),
        ("warp", ParamValue::Float(800.0)),
        ("amplitude", ParamValue::Float(2200.0)),
        ("base", ParamValue::Float(300.0)),
    ] {
        n.params.set(k, v);
    }
    let src = g.add_node(n);
    let mut e = NodeDoc::new(type_id);
    for (k, v) in set {
        e.params.set(*k, v.clone());
    }
    let node = g.add_node(e);
    g.connect(Edge {
        from: PortRef::new(src, "height"),
        to: PortRef::new(node, "height"),
        slot: 0,
    })
    .unwrap();
    (p, src, node)
}

fn eval_on(
    doc: &Project,
    id: NodeId,
    port: &str,
    region: Region,
    ctx: u32,
    threads: Option<u32>,
) -> Field {
    let engine = Engine::new(registry(), Budget::new(2 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        threads,
        ..EvalOpts::build(ctx)
    };
    match engine
        .evaluate(
            &snap,
            &PortRef::new(id, port),
            region,
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|e| panic!("`{port}`: {e:?}"))
    {
        Data::Field(f) => (*f).clone(),
        d => panic!("`{port}`: not a field: {d:?}"),
    }
}

/// Sum of `a - b` and of `|a - b|` in pixel heights.
fn sums(a: &Field, b: &Field) -> (f64, f64) {
    a.data()
        .iter()
        .zip(b.data())
        .fold((0.0, 0.0), |(s, m), (x, y)| {
            (s + (*x - *y) as f64, m + (*x - *y).abs() as f64)
        })
}

#[test]
fn preserve_volume_keeps_the_volume_within_1e_4() {
    let s = 512;
    let (doc, src, id) = graph(
        "erosion.hydraulic_erosion",
        &[
            ("sim_res", ParamValue::Int(s)),
            ("preserve_volume", ParamValue::Bool(true)),
        ],
    );
    let p = prepare_region(&doc.world, s as u32);
    let out = eval_on(&doc, id, "height", p, s as u32, None);
    let inp = eval_on(&doc, src, "height", p, s as u32, None);
    let (net, moved) = sums(&out, &inp);
    println!("preserve_volume: net {net:.4} m px, moved {moved:.1} m px");
    assert!(moved > 1000.0, "nothing moved: {moved}");
    assert!(net.abs() <= 1e-4 * moved, "net {net} of moved {moved}");
}

#[test]
fn thermal_erosion_keeps_the_mass_through_prepare() {
    let s = 512;
    let (doc, src, id) = graph(
        "erosion.thermal_erosion",
        &[
            ("sim_res", ParamValue::Int(s)),
            ("iterations", ParamValue::Int(60)),
        ],
    );
    let p = prepare_region(&doc.world, s as u32);
    let out = eval_on(&doc, id, "height", p, s as u32, None);
    let inp = eval_on(&doc, src, "height", p, s as u32, None);
    let (net, moved) = sums(&out, &inp);
    // the kernel is exact in quanta of 1/65536 m; the result is stored as f32 heights
    let n = p.pixel_count() as f64;
    println!("thermal mass: net {net:.6} m px over {n} px, moved {moved:.1} m px");
    assert!(moved > 100.0, "nothing moved: {moved}");
    assert!(
        net.abs() <= n * 2.0 / 65536.0 + 1e-6 * moved,
        "net {net} of moved {moved}"
    );
}

#[test]
fn one_and_four_threads_give_the_same_bits() {
    for (t, set) in [
        (
            "erosion.hydraulic_erosion",
            vec![("sim_res", ParamValue::Int(256))],
        ),
        (
            "erosion.thermal_erosion",
            vec![("sim_res", ParamValue::Int(256))],
        ),
        (
            "erosion.cut_deepen",
            vec![("sim_res", ParamValue::Int(256))],
        ),
        (
            "erosion.talus_apron",
            vec![("sim_res", ParamValue::Int(256))],
        ),
    ] {
        let (doc, _, id) = graph(t, &set);
        // 4x finer than S: the tile phase runs too
        let g = doc.world.grid_region(1024);
        let [gx, gy] = g.world_px();
        let r = Region::on_grid(g.px, gx + 384, gy + 384, 192, 192);
        let a = eval_on(&doc, id, "height", r, 1024, Some(1));
        let b = eval_on(&doc, id, "height", r, 1024, Some(4));
        assert!(a.bits_eq(&b), "{t}: 1 and 4 threads differ");
    }
}

#[test]
fn streams_at_512_cover_the_main_streams_at_1024() {
    let flow = |s: i64| {
        let (doc, _, id) = graph(
            "erosion.hydraulic_erosion",
            &[("sim_res", ParamValue::Int(s))],
        );
        eval_on(
            &doc,
            id,
            "flow",
            doc.world.grid_region(s as u32),
            s as u32,
            None,
        )
    };
    let coarse = flow(512);
    let fine = flow(1024);
    let cover = stream_overlap(&coarse, &fine, 0.5, STREAM_OVERLAP_DILATE).unwrap();
    println!("stream overlap 512 -> 1024: {cover:.3}");
    assert!(cover >= STREAM_OVERLAP_MIN_COVER as f64, "cover {cover}");
}

/// M2 verification: the flow mask of a request finer than S keeps the streams of the result
/// at S. The tile phase upsampled ln(area) with a B-spline, which flattened the one-pixel
/// channel peaks: at 4x S the 99th percentile of the mask fell from 1.0 to 0.4 and the stream
/// pixels (mask above 0.5) from 1.5 % to under 0.1 % of the world. Here: 19 % of the stream
/// cells at S were left with the B-spline, 71 % with the linear upsampling (fine pixel centres
/// lie between the S centres, so a few cells near the 0.5 threshold drop below it).
#[test]
fn flow_mask_finer_than_s_keeps_the_streams() {
    let s = 256u32;
    let (doc, _, id) = graph(
        "erosion.hydraulic_erosion",
        &[("sim_res", ParamValue::Int(i64::from(s)))],
    );
    let at_s = eval_on(&doc, id, "flow", doc.world.grid_region(s), s, None);
    let fine = eval_on(&doc, id, "flow", doc.world.grid_region(4 * s), s, None);
    // Max over each 4 x 4 block of the fine mask, against the mask at S.
    let (w, fw) = (at_s.w() as usize, fine.w() as usize);
    let mut pooled = vec![0.0f32; w * w];
    for (i, v) in fine.data().iter().enumerate() {
        let (x, y) = (i % fw / 4, i / fw / 4);
        pooled[y * w + x] = pooled[y * w + x].max(*v);
    }
    let streams = |v: &[f32]| v.iter().filter(|m| **m > 0.5).count();
    let (n_s, n_fine) = (streams(at_s.data()), streams(&pooled));
    println!("stream cells at S {n_s}, finer (pooled) {n_fine}");
    assert!(n_s > 50, "no streams at S: {n_s}");
    assert!(
        n_fine as f64 >= 0.6 * n_s as f64,
        "finer request lost the streams: {n_fine} of {n_s}"
    );
}
