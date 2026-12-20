//! N11 definition of done, checked on whole node graphs through the engine:
//!
//! - preserve_volume keeps the volume within 1e-4 of the worn volume (at S, over the prepare
//!   region);
//! - Thermal Erosion keeps the mass exactly through `prepare` (outside removal areas);
//! - 1 and 4 threads give the same bits (CPU path) for Hydraulic and Thermal Erosion;
//! - the streams of Hydraulic Erosion at simulation resolution 512 cover at least 80 % of the
//!   main streams at 1024 (stream mask dilated by 2 cells; target of E1b, rule 4 structural).
//!
//! HR4 (nonlinear hillslope creep in Hydraulic Erosion):
//!
//! - `creep` 0 gives the bits of the node without the parameter (the default);
//! - with creep on, 1 and 4 threads give the same bits (tile phase at 4x included), and rule 3b
//!   (tile invariance through the coarse path) passes on the node with creep on by default;
//! - the fixture project `tests/fixtures/m25/HR4.terrane` (with and without creep) and the
//!   golden `hydraulic_creep/height` with its hillshade (convex hilltops between channels).
//!   `TERRANE_BLESS=1` rewrites both.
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

// ---- HR4: nonlinear hillslope creep ------------------------------------------------------

/// Creep coefficient (m^2 per year) of the HR4 fixture and golden.
const FIXTURE_CREEP: f64 = 0.003;

#[test]
fn creep_zero_gives_the_bits_of_the_default() {
    let (doc, _, id) = graph(
        "erosion.hydraulic_erosion",
        &[("sim_res", ParamValue::Int(256))],
    );
    let (doc0, _, id0) = graph(
        "erosion.hydraulic_erosion",
        &[
            ("sim_res", ParamValue::Int(256)),
            ("creep", ParamValue::Float(0.0)),
            ("critical_slope", ParamValue::Angle(20.0)),
        ],
    );
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 128, 128);
    for port in ["height", "flow", "deposit"] {
        let a = eval_on(&doc, id, port, r, 1024, None);
        let b = eval_on(&doc0, id0, port, r, 1024, None);
        assert!(a.bits_eq(&b), "`{port}` changed with creep 0");
    }
}

#[test]
fn creep_one_and_four_threads_give_the_same_bits() {
    let (doc, _, id) = graph(
        "erosion.hydraulic_erosion",
        &[
            ("sim_res", ParamValue::Int(256)),
            ("creep", ParamValue::Float(0.5)),
        ],
    );
    let (plain, _, pid) = graph(
        "erosion.hydraulic_erosion",
        &[("sim_res", ParamValue::Int(256))],
    );
    // 4x finer than S: the tile phase runs too
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 192, 192);
    let a = eval_on(&doc, id, "height", r, 1024, Some(1));
    let b = eval_on(&doc, id, "height", r, 1024, Some(4));
    assert!(a.all_finite());
    assert!(a.bits_eq(&b), "creep: 1 and 4 threads differ");
    let c = eval_on(&plain, pid, "height", r, 1024, None);
    assert!(!a.bits_eq(&c), "creep changed nothing");
}

/// Hydraulic Erosion with creep on by default, for the harness (random sets draw creep too,
/// but set 0 is the default, which is off for the real node).
struct CreepOn;

fn creep_on_spec() -> &'static terrane_core::spec::NodeSpec {
    use terrane_core::params::{ParamKind, ParamSpec};
    static SPEC: std::sync::OnceLock<&'static terrane_core::spec::NodeSpec> =
        std::sync::OnceLock::new();
    SPEC.get_or_init(|| {
        let base = &terrane_pack_erosion::hydraulic::HYDRO_SPEC;
        let params: Vec<ParamSpec> = base
            .params
            .iter()
            .map(|p| {
                let mut p = *p;
                if p.id == "creep"
                    && let ParamKind::Float {
                        ref mut default, ..
                    } = p.kind
                {
                    *default = 0.5;
                }
                p
            })
            .collect();
        let params: &'static [ParamSpec] = Box::leak(params.into_boxed_slice());
        Box::leak(Box::new(terrane_core::spec::NodeSpec { params, ..*base }))
    })
}

impl terrane_core::node::Node for CreepOn {
    fn spec(&self) -> &'static terrane_core::spec::NodeSpec {
        creep_on_spec()
    }
    fn halo_m(&self, p: &terrane_core::params::Params, px: f64, input: &str) -> f64 {
        terrane_pack_erosion::hydraulic::HydraulicErosion.halo_m(p, px, input)
    }
    fn align_px(&self, p: &terrane_core::params::Params) -> u32 {
        terrane_pack_erosion::hydraulic::HydraulicErosion.align_px(p)
    }
    fn conformance(&self) -> terrane_core::node::ConformanceCfg {
        terrane_pack_erosion::hydraulic::HydraulicErosion.conformance()
    }
    fn prepare(
        &self,
        ctx: &mut terrane_core::ctx::PrepareCtx,
    ) -> Result<terrane_core::node::GlobalState, terrane_core::error::NodeError> {
        terrane_pack_erosion::hydraulic::HydraulicErosion.prepare(ctx)
    }
    fn eval(
        &self,
        ctx: &mut terrane_core::ctx::EvalCtx,
    ) -> Result<(), terrane_core::error::NodeError> {
        terrane_pack_erosion::hydraulic::HydraulicErosion.eval(ctx)
    }
}

/// Plan HR4: tile phase rule 3b (and 3a, 2) with creep on in every parameter set.
#[test]
fn creep_passes_rules_2_and_3_of_the_harness() {
    use terrane_testkit::conformance::{Checker, Rule};
    let rep = Checker::new(Arc::new(CreepOn))
        .tier(terrane_testkit::cfg::Tier::from_env())
        .only(&[Rule::Determinism, Rule::TilesA, Rule::TilesB])
        .run();
    println!("{}", rep.summary());
    assert!(rep.is_ok(), "{}", rep.summary());
    assert!(rep.passed(Rule::TilesB), "{}", rep.summary());
}

fn fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m25/HR4.terrane")
}

/// The HR4 fixture: lower ridged mountains (700 m) with the rolling hills of N11, eroded at
/// S = 1024 with 80 iterations at erosion 2.5 without creep ("Hydraulic Erosion") and with
/// creep 0.003 m^2 per year, critical slope 35 degrees ("With Creep"). Creep is a law of
/// soil-mantled hills: on slopes far above the critical slope it smooths whole mountains.
pub fn creep_project() -> Project {
    let mut p = Project::new("HR4 hillslope creep");
    let g = &mut p.graph;
    let mut add = |t: &str, label: &str, pos: [f32; 2], set: &[(&str, ParamValue)]| {
        let mut n = NodeDoc::new(t);
        n.label = Some(label.to_string());
        n.pos = pos;
        for (k, v) in set {
            n.params.set(*k, v.clone());
        }
        g.add_node(n)
    };
    let mountains = add(
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", ParamValue::Enum("ridged".into())),
            ("seed", ParamValue::Seed(23)),
            ("period", ParamValue::Float(7000.0)),
            ("warp", ParamValue::Float(800.0)),
            ("amplitude", ParamValue::Float(700.0)),
            ("base", ParamValue::Float(300.0)),
        ],
    );
    let hills = add(
        "basic.noise",
        "Hills",
        [0.0, 160.0],
        &[
            ("seed", ParamValue::Seed(5)),
            ("period", ParamValue::Float(2500.0)),
            ("amplitude", ParamValue::Float(260.0)),
        ],
    );
    let terrain = add(
        "basic.field_math",
        "Terrain",
        [240.0, 80.0],
        &[("operation", ParamValue::Enum("add".into()))],
    );
    let plain = add(
        "erosion.hydraulic_erosion",
        "Hydraulic Erosion",
        [480.0, 0.0],
        &[
            ("sim_res", ParamValue::Int(1024)),
            ("iterations", ParamValue::Int(80)),
            ("erosion", ParamValue::Float(2.5)),
        ],
    );
    let creep = add(
        "erosion.hydraulic_erosion",
        "With Creep",
        [480.0, 160.0],
        &[
            ("sim_res", ParamValue::Int(1024)),
            ("iterations", ParamValue::Int(80)),
            ("erosion", ParamValue::Float(2.5)),
            ("creep", ParamValue::Float(FIXTURE_CREEP)),
            ("critical_slope", ParamValue::Angle(35.0)),
        ],
    );
    // every wire runs from a `height` output
    let wire = |g: &mut GraphDoc, a: NodeId, b: NodeId, input: &str| {
        g.connect(Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, input),
            slot: 0,
        })
        .unwrap();
    };
    wire(g, mountains, terrain, "a");
    wire(g, hills, terrain, "b");
    wire(g, terrain, plain, "height");
    wire(g, terrain, creep, "height");
    p
}

fn label_id(doc: &Project, label: &str) -> NodeId {
    *doc.graph
        .nodes
        .iter()
        .find(|(_, n)| n.label.as_deref() == Some(label))
        .unwrap()
        .0
}

/// Mean absolute Laplacian (m) over the pixels where `sel` is true.
fn roughness(h: &Field, sel: &[bool]) -> f64 {
    let w = h.region.w as usize;
    let d = h.data();
    let (mut s, mut n) = (0.0f64, 0usize);
    for y in 1..h.region.h as usize - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if sel[i] {
                let l = d[i - 1] + d[i + 1] + d[i - w] + d[i + w] - 4.0 * d[i];
                s += l.abs() as f64;
                n += 1;
            }
        }
    }
    s / n.max(1) as f64
}

/// The fixture file equals the built project; with creep the hillslopes are smoother and the
/// golden (centre crop at 1024 px = S) with its hillshade shows convex hilltops between the
/// channels.
#[test]
fn creep_fixture_and_golden() {
    use terrane_testkit::golden::{Golden, bless_requested};
    use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};
    let path = fixture_path();
    let built = creep_project();
    if bless_requested() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(&path).unwrap();
    }
    let doc = Project::load(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (TERRANE_BLESS=1 writes it)", path.display()))
        .project;
    assert_eq!(
        doc.graph, built.graph,
        "the file differs from the built project"
    );
    let reg = registry();
    assert!(doc.graph.check(&reg).is_empty());
    let res = 1024u32;
    let r = doc.world.grid_region(res);
    let with = eval_on(&doc, label_id(&doc, "With Creep"), "height", r, res, None);
    let without = eval_on(
        &doc,
        label_id(&doc, "Hydraulic Erosion"),
        "height",
        r,
        res,
        None,
    );
    let flow = eval_on(&doc, label_id(&doc, "With Creep"), "flow", r, res, None);
    assert!(with.all_finite());
    // hillslopes: the 40 % of pixels with the least flow
    let mut sorted = flow.data().to_vec();
    sorted.sort_by(f32::total_cmp);
    let low = sorted[sorted.len() * 4 / 10];
    let hill: Vec<bool> = flow.data().iter().map(|v| *v <= low).collect();
    let (r_with, r_without) = (roughness(&with, &hill), roughness(&without, &hill));
    println!("hillslope roughness: with creep {r_with:.3}, without {r_without:.3}");
    assert!(r_with < 0.8 * r_without, "{r_with} vs {r_without}");
    let c = Region::on_grid(with.region.px, 384, 384, 256, 256);
    let crop = with.crop(&c).unwrap();
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    golden
        .check_field("hydraulic_creep/height", &crop, 2.0 / 65535.0)
        .unwrap_or_else(|e| panic!("{e}"));
    let hs = hillshade(&crop, ShadeOpts::default());
    let png = encode_png(crop.region.w, crop.region.h, 1, &hs).unwrap();
    golden
        .check_bytes("hydraulic_creep/height.hillshade.png", &png)
        .unwrap_or_else(|e| panic!("{e}"));
}
