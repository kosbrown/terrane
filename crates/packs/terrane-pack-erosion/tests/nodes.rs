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
//! HR9 (bedrock floor and painted outlets in Hydraulic Erosion):
//!
//! - with bedrock = input - 10 m no cell drops more than 10 m (at S and 4x finer);
//! - in the automatic mode a 65 degree cliff keeps its mean slope within 2 degrees;
//! - a painted outlet drains a closed basin (the flow reaches the mask);
//! - mode None ignores a connected bedrock input; 1 and 4 threads give the same bits;
//! - rules 2, 3a and 3b (tiled = whole) with the automatic mode and with the Input mode and the
//!   outlets in set 0;
//! - the fixture `tests/fixtures/m25/HR9.terrane` and the goldens `hydraulic_bedrock/height`
//!   and `hydraulic_outlets/height` with their hillshades (`TERRANE_BLESS=1` rewrites them).
//!
//! HL4 (tectonic uplift in Hydraulic Erosion):
//!
//! - without the Uplift input (any rate and duration) and with the input but rate 0 the result
//!   is the bits of the default node;
//! - with uplift, 1 and 4 threads give the same bits (tile phase at 4x included); rule 3b with
//!   the uplift runs in `conformance_hydraulic_erosion` (the harness connects every optional
//!   input, so the Uplift input too);
//! - the fixture `tests/fixtures/m3/HL4.terrane` (a low plain with a ridge-shaped uplift mask,
//!   eroded with and without uplift) and the golden `hydraulic_uplift/height` with its
//!   hillshade: the ridge rises by hundreds of metres and is cut into valleys and spurs.
//!   `TERRANE_BLESS=1` rewrites both. The steady slope-area relation is checked on the solve
//!   itself (`stream::tests`).
//!
//! HL5 (random receivers per iteration in Hydraulic Erosion):
//!
//! - `routing` Single receiver gives the bits of the default node (the old goldens pass
//!   unchanged);
//! - with Random per iteration, 1 and 4 threads give the same bits (tile phase at 4x included)
//!   and rules 2, 3a and 3b (tiled = whole) pass with it in set 0;
//! - the fixture `tests/fixtures/m3/HL5.terrane` (the same mountains eroded with both options)
//!   equals the built project (`TERRANE_BLESS=1` rewrites it). The mean discharge on a cone and
//!   the straight runs are checked on the solve itself (`stream::tests`).
//!
//! HL23 (droplets with discharge and momentum maps in Hydraulic Erosion):
//!
//! - Droplet flow Independent gives the bits of the default node (the old goldens pass
//!   unchanged);
//! - the tile-phase halo grows with the river rounds and the most rounds keep it within the
//!   evaluator's halo bound (one more round would not);
//! - with Discharge and momentum, 1 and 4 threads give the same bits (tile phase at 4x), and
//!   rules 2, 3a and 3b (tiled = whole) pass with it at the most rounds in set 0;
//! - the fixture `tests/fixtures/m5/HL23.terrane` and the golden `hydraulic_rivers/height` with
//!   its hillshade: the river beds widen downstream (width measured across the flow per flow
//!   bin) and are wider than with Independent droplets. `TERRANE_BLESS=1` rewrites both.
//!   `HL23_IMAGES=<dir>` writes the review images;
//! - the same rule in every flow bin on rivers that run down a valley without large lakes.
//!
//! The terrain comes from `basic.noise` (a dev-dependency only); the HR9 cliff, bowl and disc
//! and the HL23 valley come from a test-only source node (`test.hr9_shape`).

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
        [480.0, 280.0],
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

// ---- HR9: bedrock floor and painted outlets -----------------------------------------------

/// Test shapes (HR9): `cliff`, a slope rising to the north with a 200 m cliff of 65 degrees at
/// y = 8150..8243 m; `bowl`, a closed basin centred in the world; `disc`, a mask of radius
/// 400 m at the world centre; `valley` (HL23), one long valley that falls to the edge y = 0.
/// Pointwise on world positions.
struct Shape;

static SHAPES: &[(&str, &str)] = &[
    ("cliff", "Cliff"),
    ("bowl", "Bowl"),
    ("disc", "Disc"),
    ("valley", "Valley"),
];

static SHAPE_SPEC: terrane_core::spec::NodeSpec = terrane_core::spec::NodeSpec {
    help: "Test shapes of HR9.",
    params: &[terrane_core::params::ParamSpec::new(
        "shape",
        "Shape",
        terrane_core::params::ParamKind::Enum {
            options: SHAPES,
            default: "cliff",
        },
    )],
    outputs: &[
        terrane_core::spec::OutputSpec::new(
            "height",
            "Height",
            terrane_core::data::PortKind::Height,
        ),
        terrane_core::spec::OutputSpec::new("mask", "Mask", terrane_core::data::PortKind::Mask),
    ],
    ..terrane_core::spec::NodeSpec::new("test.hr9_shape", "HR9 Shape", "test")
};

/// Bottom and height of the test cliff (m) and its slope (65 degrees).
const CLIFF_Y0: f64 = 8150.0;
const CLIFF_RISE: f64 = 200.0;
const CLIFF_TAN: f64 = 2.1445069;

fn shape_height(shape: &str, x: f64, y: f64) -> f64 {
    use terrane_core::ops::fmath::{cos64, sin64};
    match shape {
        "valley" => 100.0 + 0.05 * y + 0.1 * (x - 8192.0).abs(),
        "bowl" => {
            let (dx, dy) = ((x - 8192.0) / 8192.0, (y - 8192.0) / 8192.0);
            200.0 + 800.0 * (dx * dx + dy * dy) + 20.0 * sin64(x / 410.0) * cos64(y / 370.0)
        }
        _ => {
            let step = ((y - CLIFF_Y0) * CLIFF_TAN / CLIFF_RISE).clamp(0.0, 1.0) * CLIFF_RISE;
            300.0 + 0.04 * y + 15.0 * sin64(x / 310.0) * cos64(y / 270.0) + step
        }
    }
}

impl terrane_core::node::Node for Shape {
    fn spec(&self) -> &'static terrane_core::spec::NodeSpec {
        &SHAPE_SPEC
    }
    fn eval(
        &self,
        ctx: &mut terrane_core::ctx::EvalCtx,
    ) -> Result<(), terrane_core::error::NodeError> {
        use terrane_core::field::FieldKind;
        let r = ctx.region();
        let shape = ctx.p().choice("shape")?.to_string();
        let pos = |x: u32, y: u32| {
            (
                r.origin.x + (x as f64 + 0.5) * r.px,
                r.origin.y + (y as f64 + 0.5) * r.px,
            )
        };
        let h = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (wx, wy) = pos(x, y);
            shape_height(&shape, wx, wy) as f32
        });
        let m = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            let (wx, wy) = pos(x, y);
            let (dx, dy) = (wx - 8192.0, wy - 8192.0);
            if dx * dx + dy * dy < 400.0 * 400.0 {
                1.0
            } else {
                0.0
            }
        });
        ctx.set("height", h);
        ctx.set("mask", m);
        Ok(())
    }
}

fn registry_hr9() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_erosion::register(&mut r);
    r.add(Shape);
    Arc::new(r)
}

fn eval_hr9(doc: &Project, id: NodeId, port: &str, region: Region, threads: Option<u32>) -> Field {
    let engine = Engine::new(registry_hr9(), Budget::new(2 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        threads,
        ..EvalOpts::build(1024)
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

fn wire(g: &mut GraphDoc, a: NodeId, out: &str, b: NodeId, input: &str) {
    g.connect(Edge {
        from: PortRef::new(a, out),
        to: PortRef::new(b, input),
        slot: 0,
    })
    .unwrap();
}

/// Ridged mountains (as `graph`), a bedrock 10 m below them (Field Math, subtract 10) on the
/// `bedrock` input, and Hydraulic Erosion with `set`.
fn bedrock_graph(set: &[(&str, ParamValue)]) -> (Project, NodeId, NodeId) {
    let (mut p, src, node) = graph("erosion.hydraulic_erosion", set);
    let g = &mut p.graph;
    let mut m = NodeDoc::new("basic.field_math");
    m.params
        .set("operation", ParamValue::Enum("subtract".into()));
    m.params.set("b_value", ParamValue::Float(10.0));
    let bed = g.add_node(m);
    wire(g, src, "height", bed, "a");
    wire(g, bed, "height", node, "bedrock");
    (p, src, node)
}

/// Largest drop `input - output` (m) over the pixels.
fn largest_drop(out: &Field, inp: &Field) -> f32 {
    out.data()
        .iter()
        .zip(inp.data())
        .map(|(o, i)| i - o)
        .fold(f32::MIN, f32::max)
}

/// Plan HR9: with bedrock = input - 10 m no cell drops more than 10 m, at S and in the tile
/// phase 4x finer than S (incision, droplets, relaxation); without the floor some cells do.
/// The deposits still rise above the input.
#[test]
fn bedrock_ten_metres_below_lets_no_cell_drop_more_than_ten_metres() {
    let set = |mode: &str| {
        vec![
            ("sim_res", ParamValue::Int(256)),
            ("iterations", ParamValue::Int(40)),
            ("erosion", ParamValue::Float(3.0)),
            ("bedrock_mode", ParamValue::Enum(mode.into())),
        ]
    };
    let (held, src, id) = bedrock_graph(&set("input"));
    let (free, _, fid) = bedrock_graph(&set("none"));
    let s = held.world.grid_region(256);
    let g = held.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let fine = Region::on_grid(g.px, gx + 384, gy + 384, 256, 256);
    for (r, what) in [(s, "at S"), (fine, "4x finer")] {
        let inp = eval_on(&held, src, "height", r, 1024, None);
        let out = eval_on(&held, id, "height", r, 1024, None);
        let without = eval_on(&free, fid, "height", r, 1024, None);
        let (d, d0) = (largest_drop(&out, &inp), largest_drop(&without, &inp));
        println!("{what}: largest drop with the floor {d:.4} m, without {d0:.2} m");
        assert!(out.all_finite());
        assert!(d0 > 15.0, "{what}: the test needs deeper cuts ({d0})");
        assert!(d <= 10.0 + 1e-3, "{what}: dropped {d} m");
        let rise = -largest_drop(&inp, &out);
        assert!(rise < 0.0 || rise.is_finite());
        assert!(
            out.data().iter().zip(inp.data()).any(|(o, i)| o > i),
            "{what}: no deposit"
        );
    }
}

/// Slope angle (degrees) of every pixel of `h` (central differences; NaN on the border).
fn angles(h: &Field) -> Vec<f64> {
    let (w, hh) = (h.region.w as usize, h.region.h as usize);
    let d = h.data();
    (0..w * hh)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == hh {
                return f64::NAN;
            }
            let gx = (d[i + 1] - d[i - 1]) as f64 / (2.0 * h.region.px);
            let gy = (d[i + w] - d[i - w]) as f64 / (2.0 * h.region.px);
            terrane_core::ops::fmath::atan2_64(terrane_core::ops::fmath::hypot64(gx, gy), 1.0)
                .to_degrees()
        })
        .collect()
}

/// Mean slope angle (degrees) of `h` over the pixels where `sel` is true.
fn mean_angle(h: &Field, sel: &[bool]) -> f64 {
    let a = angles(h);
    let (s, n) = a
        .iter()
        .zip(sel)
        .filter(|(v, s)| **s && v.is_finite())
        .fold((0.0, 0usize), |(s, n), (v, _)| (s + v, n + 1));
    s / n.max(1) as f64
}

fn cliff_project(mode: &str) -> (Project, NodeId, NodeId) {
    let mut p = Project::new("HR9 cliff");
    let g = &mut p.graph;
    let src = g.add_node(NodeDoc::new("test.hr9_shape"));
    let mut e = NodeDoc::new("erosion.hydraulic_erosion");
    for (k, v) in [
        ("sim_res", ParamValue::Int(1024)),
        ("iterations", ParamValue::Int(40)),
        ("erosion", ParamValue::Float(2.5)),
        ("bedrock_mode", ParamValue::Enum(mode.into())),
    ] {
        e.params.set(k, v);
    }
    let node = g.add_node(e);
    wire(g, src, "height", node, "height");
    (p, src, node)
}

/// Plan HR9: in the automatic mode a 65 degree cliff (above the cliff angle of 45 degrees, so
/// bare rock) keeps its mean slope within 2 degrees, at S and 4x finer; without a floor the
/// rivers and the relaxation cut it back by more.
#[test]
fn auto_bedrock_keeps_a_cliff_within_two_degrees() {
    let (doc, src, id) = cliff_project("auto");
    let (plain, _, pid) = cliff_project("none");
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    // rows around the cliff (y = 8150..8243 m, pixels 509..515 at 16 m)
    let at_s = Region::on_grid(g.px, gx + 256, gy + 480, 512, 64);
    let g4 = doc.world.grid_region(4096);
    let [hx, hy] = g4.world_px();
    let fine = Region::on_grid(g4.px, hx + 1536, hy + 1984, 256, 128);
    for (r, what) in [(at_s, "at S"), (fine, "4x finer")] {
        let inp = eval_hr9(&doc, src, "height", r, None);
        let out = eval_hr9(&doc, id, "height", r, None);
        let without = eval_hr9(&plain, pid, "height", r, None);
        // the cliff core: input slope above 60 degrees
        let sel: Vec<bool> = angles(&inp).iter().map(|a| *a > 60.0).collect();
        let n = sel.iter().filter(|s| **s).count();
        assert!(n > 100, "{what}: cliff pixels {n}");
        let (a_in, a_out, a_free) = (
            mean_angle(&inp, &sel),
            mean_angle(&out, &sel),
            mean_angle(&without, &sel),
        );
        println!(
            "{what}: cliff slope input {a_in:.2}, auto bedrock {a_out:.2}, no floor {a_free:.2} \
             ({n} px)"
        );
        assert!(out.all_finite());
        assert!((a_out - a_in).abs() <= 2.0, "{what}: {a_out} vs {a_in}");
        assert!(
            (a_free - a_in).abs() > 2.0,
            "{what}: the plain node kept it: {a_free}"
        );
    }
}

fn bowl_project(outlets: bool) -> (Project, NodeId, NodeId) {
    let mut p = Project::new("HR9 bowl");
    let g = &mut p.graph;
    let mut s = NodeDoc::new("test.hr9_shape");
    s.params.set("shape", ParamValue::Enum("bowl".into()));
    let src = g.add_node(s);
    let mut e = NodeDoc::new("erosion.hydraulic_erosion");
    e.params.set("sim_res", ParamValue::Int(256));
    let node = g.add_node(e);
    wire(g, src, "height", node, "height");
    if outlets {
        let mut d = NodeDoc::new("test.hr9_shape");
        d.params.set("shape", ParamValue::Enum("disc".into()));
        let disc = g.add_node(d);
        wire(g, disc, "mask", node, "outlets");
    }
    (p, src, node)
}

/// Plan HR9: a painted outlet drains a closed basin: the flow reaches the mask (flow mask
/// above 0.5 next to it), where without it the basin is a lake without streams.
#[test]
fn painted_outlet_drains_a_closed_basin() {
    let (open, _, id) = bowl_project(true);
    let (closed, _, cid) = bowl_project(false);
    let r = open.world.grid_region(256);
    let mask = {
        let (d, _, _) = bowl_project(true);
        let disc = *d
            .graph
            .nodes
            .iter()
            .filter(|(_, n)| n.type_id == "test.hr9_shape")
            .nth(1)
            .unwrap()
            .0;
        eval_hr9(&d, disc, "mask", r, None)
    };
    let f_open = eval_hr9(&open, id, "flow", r, None);
    let f_closed = eval_hr9(&closed, cid, "flow", r, None);
    // the ring of cells within 3 pixels of the outlet
    let w = r.w as usize;
    let near: Vec<bool> = (0..w * w)
        .map(|i| {
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            mask.data()[i] < 0.5
                && (-3..=3).any(|dy| {
                    (-3..=3).any(|dx| {
                        let (u, v) = (x + dx, y + dy);
                        u >= 0
                            && v >= 0
                            && (u as usize) < w
                            && (v as usize) < w
                            && mask.data()[v as usize * w + u as usize] > 0.5
                    })
                })
        })
        .collect();
    let peak = |f: &Field| {
        f.data()
            .iter()
            .zip(&near)
            .filter(|(_, n)| **n)
            .map(|(v, _)| *v)
            .fold(0.0f32, f32::max)
    };
    let (p_open, p_closed) = (peak(&f_open), peak(&f_closed));
    println!("flow next to the outlet: {p_open:.3} with, {p_closed:.3} without");
    assert!(p_open > 0.5, "the flow does not reach the outlet: {p_open}");
    assert!(p_closed < 0.2, "the closed bowl already drains: {p_closed}");
}

/// HR9: `bedrock_mode` None ignores a connected bedrock input (same bits as the node without
/// it), and the floor and the outlets give the same bits for 1 and 4 threads (tile phase at 4x).
#[test]
fn bedrock_none_ignores_the_input_and_threads_give_the_same_bits() {
    let base = || vec![("sim_res", ParamValue::Int(256))];
    let (doc, _, id) = graph("erosion.hydraulic_erosion", &base());
    let (with_in, _, wid) = bedrock_graph(&base());
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 192, 192);
    for port in ["height", "flow"] {
        let a = eval_on(&doc, id, port, r, 1024, None);
        let b = eval_on(&with_in, wid, port, r, 1024, None);
        assert!(a.bits_eq(&b), "`{port}`: mode None used the input");
    }
    for mode in ["input", "auto"] {
        let mut set = base();
        set.push(("bedrock_mode", ParamValue::Enum(mode.into())));
        let (mut d, src, id) = bedrock_graph(&set);
        // a painted outlet from the low ground
        let mut b = NodeDoc::new("basic.band_select");
        b.params.set("low", ParamValue::Float(-1000.0));
        b.params.set("high", ParamValue::Float(500.0));
        let bs = d.graph.add_node(b);
        wire(&mut d.graph, src, "height", bs, "height");
        wire(&mut d.graph, bs, "mask", id, "outlets");
        let one = eval_on(&d, id, "height", r, 1024, Some(1));
        let four = eval_on(&d, id, "height", r, 1024, Some(4));
        assert!(one.all_finite());
        assert!(one.bits_eq(&four), "{mode}: 1 and 4 threads differ");
        let plain = eval_on(&doc, id_of_erosion(&doc), "height", r, 1024, None);
        assert!(!one.bits_eq(&plain), "{mode}: nothing changed");
    }
}

fn id_of_erosion(doc: &Project) -> NodeId {
    *doc.graph
        .nodes
        .iter()
        .find(|(_, n)| n.type_id == "erosion.hydraulic_erosion")
        .unwrap()
        .0
}

/// Hydraulic Erosion with another default for one enum parameter, for the harness (set 0 is
/// the default; the harness connects every optional input, so `bedrock` and `outlets` too).
struct WithDefault(&'static terrane_core::spec::NodeSpec);

fn spec_with(id: &str, value: &'static str) -> &'static terrane_core::spec::NodeSpec {
    use terrane_core::params::{ParamKind, ParamSpec};
    let base = &terrane_pack_erosion::hydraulic::HYDRO_SPEC;
    let params: Vec<ParamSpec> = base
        .params
        .iter()
        .map(|p| {
            let mut p = *p;
            if p.id == id
                && let ParamKind::Enum {
                    ref mut default, ..
                } = p.kind
            {
                *default = value;
            }
            p
        })
        .collect();
    let params: &'static [ParamSpec] = Box::leak(params.into_boxed_slice());
    Box::leak(Box::new(terrane_core::spec::NodeSpec { params, ..*base }))
}

impl terrane_core::node::Node for WithDefault {
    fn spec(&self) -> &'static terrane_core::spec::NodeSpec {
        self.0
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

fn bedrock_rules(mode: &'static str) {
    use terrane_testkit::conformance::{Checker, Rule};
    let rep = Checker::new(Arc::new(WithDefault(spec_with("bedrock_mode", mode))))
        .tier(terrane_testkit::cfg::Tier::from_env())
        .only(&[Rule::Determinism, Rule::TilesA, Rule::TilesB])
        .run();
    println!("{}", rep.summary());
    assert!(rep.is_ok(), "{}", rep.summary());
    assert!(rep.passed(Rule::TilesB), "{}", rep.summary());
}

/// Plan HR9: tiled = whole (rule 3b, with 2 and 3a) with the automatic bedrock in set 0.
#[test]
fn bedrock_auto_passes_rules_2_and_3_of_the_harness() {
    bedrock_rules("auto");
}

/// Plan HR9: tiled = whole (rule 3b, with 2 and 3a) with the bedrock input and the outlet mask
/// connected in set 0.
#[test]
fn bedrock_input_passes_rules_2_and_3_of_the_harness() {
    bedrock_rules("input");
}

fn hr9_fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m25/HR9.terrane")
}

/// Amplitude of the ridged mountains of the HR9 fixture (m).
const FIXTURE_AMPLITUDE: f64 = 1800.0;

/// Upper height of the low ground that the HR9 fixture paints as outlets (m).
const FIXTURE_OUTLET_HIGH: f64 = 1000.0;

/// The HR9 fixture: the terrain of the HR4 fixture with 1800 m ridged mountains
/// eroded at S = 1024 with 80 iterations at erosion 2.5: without extras ("Hydraulic
/// Erosion"), with the automatic bedrock ("With Bedrock"), with a bedrock 10 m below the input
/// ("Bedrock 10 m" -> "With Floor") and with the low ground below 1000 m painted as outlets
/// ("Low Ground" -> "With Outlets").
pub fn bedrock_project() -> Project {
    let mut p = creep_project();
    p.name = "HR9 bedrock floor and painted outlets".into();
    let terrain = label_id(&p, "Terrain");
    let creep = label_id(&p, "With Creep");
    p.graph.remove_node(creep);
    // steeper mountains than HR4: their walls pass the cliff angle
    let mountains = label_id(&p, "Mountains");
    if let Some(n) = p.graph.nodes.get_mut(&mountains) {
        n.params
            .set("amplitude", ParamValue::Float(FIXTURE_AMPLITUDE));
    }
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
    let solve = [
        ("sim_res", ParamValue::Int(1024)),
        ("iterations", ParamValue::Int(80)),
        ("erosion", ParamValue::Float(2.5)),
    ];
    let with = |extra: (&'static str, ParamValue)| {
        let mut v = solve.to_vec();
        v.push(extra);
        v
    };
    let auto = add(
        "erosion.hydraulic_erosion",
        "With Bedrock",
        [480.0, 280.0],
        &with(("bedrock_mode", ParamValue::Enum("auto".into()))),
    );
    let bed = add(
        "basic.field_math",
        "Bedrock 10 m",
        [240.0, 560.0],
        &[
            ("operation", ParamValue::Enum("subtract".into())),
            ("b_value", ParamValue::Float(10.0)),
        ],
    );
    let floor = add(
        "erosion.hydraulic_erosion",
        "With Floor",
        [480.0, 560.0],
        &with(("bedrock_mode", ParamValue::Enum("input".into()))),
    );
    let low = add(
        "basic.band_select",
        "Low Ground",
        [240.0, 840.0],
        &[
            ("low", ParamValue::Float(-1000.0)),
            ("high", ParamValue::Float(FIXTURE_OUTLET_HIGH)),
            ("falloff", ParamValue::Float(0.0)),
        ],
    );
    let outlets = add(
        "erosion.hydraulic_erosion",
        "With Outlets",
        [480.0, 840.0],
        &solve,
    );
    wire(g, terrain, "height", auto, "height");
    wire(g, terrain, "height", bed, "a");
    wire(g, terrain, "height", floor, "height");
    wire(g, bed, "height", floor, "bedrock");
    wire(g, terrain, "height", low, "height");
    wire(g, terrain, "height", outlets, "height");
    wire(g, low, "mask", outlets, "outlets");
    p
}

/// HR9 fixture and goldens: the file equals the built project; "With Floor" drops no cell more
/// than 10 m; the automatic bedrock keeps more steep ground than the plain node; the outlets
/// give more stream pixels; the goldens (centre crops at 1024 px = S) with their hillshades.
/// `TERRANE_BLESS=1` rewrites the fixture and the goldens.
#[test]
fn bedrock_fixture_and_goldens() {
    use terrane_testkit::golden::{Golden, bless_requested};
    use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};
    let path = hr9_fixture_path();
    let built = bedrock_project();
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
    let get = |label: &str, port: &str| eval_on(&doc, label_id(&doc, label), port, r, res, None);
    let input = get("Terrain", "height");
    let plain = get("Hydraulic Erosion", "height");
    let auto = get("With Bedrock", "height");
    let floor = get("With Floor", "height");
    let outlets = get("With Outlets", "height");
    let lo = input.data().iter().cloned().fold(f32::MAX, f32::min);
    let outlet_px = input
        .data()
        .iter()
        .filter(|v| (**v as f64) < FIXTURE_OUTLET_HIGH)
        .count();
    println!("input lowest {lo:.1} m, {outlet_px} px below the outlet height");
    for f in [&auto, &floor, &outlets] {
        assert!(f.all_finite());
    }
    let d = largest_drop(&floor, &input);
    println!("With Floor: largest drop {d:.4} m");
    assert!(d <= 10.0 + 1e-3, "{d}");
    let steep = |f: &Field| angles(f).iter().filter(|a| **a > 45.0).count();
    let (s_in, s_plain, s_auto) = (steep(&input), steep(&plain), steep(&auto));
    println!("pixels steeper than 45 degrees: input {s_in}, plain {s_plain}, bedrock {s_auto}");
    let top = input.data().iter().cloned().fold(f32::MIN, f32::max);
    let soil = 10.0 + 10.0 * top.max(0.0) / 1000.0;
    let (d_auto, d_plain) = (largest_drop(&auto, &input), largest_drop(&plain, &input));
    println!(
        "largest drop: bedrock {d_auto:.2} m (soil at most {soil:.1} m), plain {d_plain:.1} m"
    );
    assert!(d_auto <= soil + 1e-2, "{d_auto} vs {soil}");
    assert!(d_plain > soil, "{d_plain}");
    // bare rock: the cliffs of the input stay (they wear away without the floor)
    let kept = |f: &Field| {
        let (a, b) = (angles(&input), angles(f));
        a.iter()
            .zip(&b)
            .filter(|(x, y)| **x > 50.0 && **y > 48.0)
            .count()
    };
    let (k_plain, k_auto) = (kept(&plain), kept(&auto));
    println!("input cliffs (above 50 degrees) still above 48: plain {k_plain}, bedrock {k_auto}");
    assert!(k_auto > k_plain, "{k_auto} vs {k_plain}");
    // the outlets drain the low ground: no sediment-filled lake there (the plain node fills
    // its closed basins up to the spill level)
    let low = get("Low Ground", "mask");
    let fill = |f: &Field| {
        let (s, n) = f
            .data()
            .iter()
            .zip(input.data())
            .zip(low.data())
            .filter(|(_, m)| **m > 0.5)
            .fold((0.0f64, 0usize), |(s, n), ((o, i), _)| {
                (s + (o - i) as f64, n + 1)
            });
        s / n.max(1) as f64
    };
    let (f_plain, f_out) = (fill(&plain), fill(&outlets));
    println!("mean change on the low ground: plain {f_plain:.2} m, with outlets {f_out:.2} m");
    assert!(f_out < f_plain - 5.0, "{f_out} vs {f_plain}");
    let c = Region::on_grid(r.px, 384, 384, 256, 256);
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    for (name, f) in [
        ("hydraulic_bedrock", &auto),
        ("hydraulic_outlets", &outlets),
    ] {
        let crop = f.crop(&c).unwrap();
        golden
            .check_field(&format!("{name}/height"), &crop, 2.0 / 65535.0)
            .unwrap_or_else(|e| panic!("{e}"));
        let hs = hillshade(&crop, ShadeOpts::default());
        let png = encode_png(crop.region.w, crop.region.h, 1, &hs).unwrap();
        golden
            .check_bytes(&format!("{name}/height.hillshade.png"), &png)
            .unwrap_or_else(|e| panic!("{e}"));
    }
}

// ---- HL4: tectonic uplift ----------------------------------------------------------------

/// Total uplift of the HL4 fixture where the mask is 1 (m): 1 mm per year for 1 million years.
const FIXTURE_UPLIFT_RATE: f64 = 0.001;
const FIXTURE_UPLIFT_YEARS: f64 = 1_000_000.0;

/// Ridged noise height (m, of 1000) above which the HL4 fixture's ridge mask is full, and the
/// width of its soft edge (m).
const RIDGE_LOW: f64 = 850.0;
const RIDGE_FALLOFF: f64 = 250.0;

fn hl4_fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m3/HL4.terrane")
}

/// The HL4 fixture: a low rolling plain ("Plain") and a ridge-shaped uplift mask ("Ridge",
/// a band of one-octave ridged noise, standing in for a painted mask), eroded at S = 1024 with
/// 80 iterations at erosion 2.5 without uplift ("Hydraulic Erosion") and with the ridge rising
/// 1 mm per year for 1 million years ("With Uplift").
pub fn uplift_project() -> Project {
    let mut p = Project::new("HL4 uplift-driven mountain growth");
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
    let plain = add(
        "basic.noise",
        "Plain",
        [0.0, 0.0],
        &[
            ("seed", ParamValue::Seed(11)),
            ("period", ParamValue::Float(3000.0)),
            ("amplitude", ParamValue::Float(60.0)),
            ("base", ParamValue::Float(100.0)),
        ],
    );
    let ridge_noise = add(
        "basic.noise",
        "Ridge Noise",
        [0.0, 280.0],
        &[
            ("kind", ParamValue::Enum("ridged".into())),
            ("seed", ParamValue::Seed(4)),
            ("octaves", ParamValue::Int(1)),
            ("period", ParamValue::Float(14000.0)),
            ("warp", ParamValue::Float(1200.0)),
            ("amplitude", ParamValue::Float(1000.0)),
            ("base", ParamValue::Float(0.0)),
        ],
    );
    let ridge = add(
        "basic.band_select",
        "Ridge",
        [240.0, 280.0],
        &[
            ("low", ParamValue::Float(RIDGE_LOW)),
            ("high", ParamValue::Float(5000.0)),
            ("falloff", ParamValue::Float(RIDGE_FALLOFF)),
        ],
    );
    let solve = [
        ("sim_res", ParamValue::Int(1024)),
        ("iterations", ParamValue::Int(80)),
        ("erosion", ParamValue::Float(2.5)),
    ];
    let without = add(
        "erosion.hydraulic_erosion",
        "Hydraulic Erosion",
        [480.0, 0.0],
        &solve,
    );
    let mut set = solve.to_vec();
    set.push(("uplift_rate", ParamValue::Float(FIXTURE_UPLIFT_RATE)));
    set.push(("duration", ParamValue::Float(FIXTURE_UPLIFT_YEARS)));
    let with = add(
        "erosion.hydraulic_erosion",
        "With Uplift",
        [480.0, 280.0],
        &set,
    );
    wire(g, plain, "height", without, "height");
    wire(g, plain, "height", with, "height");
    wire(g, ridge_noise, "height", ridge, "height");
    wire(g, ridge, "mask", with, "uplift");
    p
}

/// Without the Uplift input the rate and duration change nothing; with the input and rate 0
/// the result is the bits of the default node.
#[test]
fn uplift_off_gives_the_bits_of_the_default() {
    let (doc, _, id) = graph(
        "erosion.hydraulic_erosion",
        &[("sim_res", ParamValue::Int(256))],
    );
    let (unwired, _, uid) = graph(
        "erosion.hydraulic_erosion",
        &[
            ("sim_res", ParamValue::Int(256)),
            ("uplift_rate", ParamValue::Float(0.005)),
            ("duration", ParamValue::Float(3e6)),
        ],
    );
    let (mut zero, src, zid) = graph(
        "erosion.hydraulic_erosion",
        &[
            ("sim_res", ParamValue::Int(256)),
            ("uplift_rate", ParamValue::Float(0.0)),
        ],
    );
    let mut b = NodeDoc::new("basic.band_select");
    b.params.set("low", ParamValue::Float(500.0));
    let bs = zero.graph.add_node(b);
    wire(&mut zero.graph, src, "height", bs, "height");
    wire(&mut zero.graph, bs, "mask", zid, "uplift");
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 128, 128);
    for port in ["height", "flow", "wear", "deposit"] {
        let a = eval_on(&doc, id, port, r, 1024, None);
        let b = eval_on(&unwired, uid, port, r, 1024, None);
        let c = eval_on(&zero, zid, port, r, 1024, None);
        assert!(a.bits_eq(&b), "`{port}` changed without the input");
        assert!(a.bits_eq(&c), "`{port}` changed with rate 0");
    }
}

/// With uplift, 1 and 4 threads give the same bits, also 4x finer than S (tile phase).
#[test]
fn uplift_one_and_four_threads_give_the_same_bits() {
    let mut doc = uplift_project();
    let with = label_id(&doc, "With Uplift");
    if let Some(n) = doc.graph.nodes.get_mut(&with) {
        n.params.set("sim_res", ParamValue::Int(256));
        n.params.set("iterations", ParamValue::Int(24));
    }
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 192, 192);
    let a = eval_on(&doc, with, "height", r, 1024, Some(1));
    let b = eval_on(&doc, with, "height", r, 1024, Some(4));
    assert!(a.all_finite());
    assert!(a.bits_eq(&b), "uplift: 1 and 4 threads differ");
}

/// HL4 fixture and golden: the file equals the built project; under the ridge the land rises
/// by hundreds of metres and is cut into valleys (a wide spread of heights and streams on the
/// ridge), the plain away from the ridge stays within a few metres of the plain without
/// uplift; the wear and deposit masks do not count the uplift as a deposit; the golden (centre
/// crop at 1024 px = S) with its hillshade. `TERRANE_BLESS=1` rewrites the fixture and golden.
#[test]
fn uplift_fixture_and_golden() {
    use terrane_testkit::golden::{Golden, bless_requested};
    use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};
    let path = hl4_fixture_path();
    let built = uplift_project();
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
    let get = |label: &str, port: &str| eval_on(&doc, label_id(&doc, label), port, r, res, None);
    let input = get("Plain", "height");
    let mask = get("Ridge", "mask");
    let plain = get("Hydraulic Erosion", "height");
    let with = get("With Uplift", "height");
    let deposit = get("With Uplift", "deposit");
    let flow = get("With Uplift", "flow");
    assert!(with.all_finite());
    let core: Vec<usize> = (0..mask.data().len())
        .filter(|i| mask.data()[*i] > 0.99)
        .collect();
    let far: Vec<usize> = (0..mask.data().len())
        .filter(|i| mask.data()[*i] < 1e-3)
        .collect();
    assert!(
        core.len() > 10_000 && far.len() > 10_000,
        "{} {}",
        core.len(),
        far.len()
    );
    let rise: Vec<f64> = core
        .iter()
        .map(|i| (with.data()[*i] - input.data()[*i]) as f64)
        .collect();
    let mean_rise = rise.iter().sum::<f64>() / rise.len() as f64;
    let (lo, hi) = rise
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    println!(
        "ridge core: {} px, rise mean {mean_rise:.0} m, from {lo:.0} to {hi:.0} m",
        core.len()
    );
    let total = FIXTURE_UPLIFT_RATE * FIXTURE_UPLIFT_YEARS;
    assert!(
        mean_rise > 0.3 * total && hi <= total + 50.0,
        "{mean_rise} {hi}"
    );
    // valleys: the rise spreads over hundreds of metres, not a raised block
    assert!(hi - lo > 0.3 * total, "{lo} {hi}");
    let mut far_change: Vec<f32> = far
        .iter()
        .map(|i| (with.data()[*i] - plain.data()[*i]).abs())
        .collect();
    far_change.sort_by(f32::total_cmp);
    let far_change = far_change[far_change.len() / 2];
    println!("away from the ridge: median change against the plain solve {far_change:.2} m");
    assert!(far_change < 5.0, "{far_change}");
    let core_mean =
        |f: &Field| core.iter().map(|i| f.data()[*i] as f64).sum::<f64>() / core.len() as f64;
    let (dep, streams) = (
        core_mean(&deposit),
        core.iter().filter(|i| flow.data()[**i] > 0.5).count(),
    );
    println!("ridge core: mean deposit mask {dep:.3}, {streams} stream px");
    assert!(dep < 0.2, "the uplift counts as a deposit: {dep}");
    assert!(streams > 50, "{streams}");
    let c = Region::on_grid(r.px, 384, 384, 256, 256);
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let crop = with.crop(&c).unwrap();
    golden
        .check_field("hydraulic_uplift/height", &crop, 2.0 / 65535.0)
        .unwrap_or_else(|e| panic!("{e}"));
    let hs = hillshade(&crop, ShadeOpts::default());
    let png = encode_png(crop.region.w, crop.region.h, 1, &hs).unwrap();
    golden
        .check_bytes("hydraulic_uplift/height.hillshade.png", &png)
        .unwrap_or_else(|e| panic!("{e}"));
}

/// Plan HL5: Single receiver set explicitly gives the bits of the default node.
#[test]
fn routing_single_gives_the_bits_of_the_default() {
    let (doc, _, id) = graph(
        "erosion.hydraulic_erosion",
        &[("sim_res", ParamValue::Int(256))],
    );
    let (single, _, sid) = graph(
        "erosion.hydraulic_erosion",
        &[
            ("sim_res", ParamValue::Int(256)),
            ("routing", ParamValue::Enum("single".into())),
        ],
    );
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 128, 128);
    for port in ["height", "flow", "flow_dir", "deposit"] {
        let a = eval_on(&doc, id, port, r, 1024, None);
        let b = eval_on(&single, sid, port, r, 1024, None);
        assert!(a.bits_eq(&b), "`{port}` changed with Single receiver");
    }
}

/// Plan HL5: with Random per iteration, 1 and 4 threads give the same bits, also 4x finer
/// than S (tile phase), and the result differs from Single receiver.
#[test]
fn routing_random_one_and_four_threads_give_the_same_bits() {
    let (doc, _, id) = graph(
        "erosion.hydraulic_erosion",
        &[
            ("sim_res", ParamValue::Int(256)),
            ("routing", ParamValue::Enum("random".into())),
        ],
    );
    let (plain, _, pid) = graph(
        "erosion.hydraulic_erosion",
        &[("sim_res", ParamValue::Int(256))],
    );
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 192, 192);
    for port in ["height", "flow"] {
        let a = eval_on(&doc, id, port, r, 1024, Some(1));
        let b = eval_on(&doc, id, port, r, 1024, Some(4));
        assert!(a.all_finite());
        assert!(
            a.bits_eq(&b),
            "random routing `{port}`: 1 and 4 threads differ"
        );
    }
    let a = eval_on(&doc, id, "height", r, 1024, None);
    let c = eval_on(&plain, pid, "height", r, 1024, None);
    assert!(!a.bits_eq(&c), "random routing changed nothing");
}

/// Plan HL5: tiled = whole (rule 3b, with 2 and 3a) with Random per iteration in set 0.
#[test]
fn routing_random_passes_rules_2_and_3_of_the_harness() {
    use terrane_testkit::conformance::{Checker, Rule};
    let rep = Checker::new(Arc::new(WithDefault(spec_with("routing", "random"))))
        .tier(terrane_testkit::cfg::Tier::from_env())
        .only(&[Rule::Determinism, Rule::TilesA, Rule::TilesB])
        .run();
    println!("{}", rep.summary());
    assert!(rep.is_ok(), "{}", rep.summary());
    assert!(rep.passed(Rule::TilesB), "{}", rep.summary());
}

fn hl5_fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m3/HL5.terrane")
}

/// The HL5 fixture: ridged mountains ("Mountains", as in the N11 checks) eroded at S = 1024
/// with 60 iterations at erosion 2 with Single receiver ("Hydraulic Erosion") and with Random
/// per iteration ("Random Receivers").
pub fn routing_project() -> Project {
    let mut p = Project::new("HL5 random receivers per iteration");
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
            ("amplitude", ParamValue::Float(2200.0)),
            ("base", ParamValue::Float(300.0)),
        ],
    );
    let solve = [
        ("sim_res", ParamValue::Int(1024)),
        ("iterations", ParamValue::Int(60)),
        ("erosion", ParamValue::Float(2.0)),
    ];
    let single = add(
        "erosion.hydraulic_erosion",
        "Hydraulic Erosion",
        [300.0, 0.0],
        &solve,
    );
    let mut set = solve.to_vec();
    set.push(("routing", ParamValue::Enum("random".into())));
    let random = add(
        "erosion.hydraulic_erosion",
        "Random Receivers",
        [300.0, 280.0],
        &set,
    );
    wire(g, mountains, "height", single, "height");
    wire(g, mountains, "height", random, "height");
    p
}

/// HL5 fixture: the file equals the built project and checks against the registry.
/// `TERRANE_BLESS=1` rewrites it.
#[test]
fn routing_fixture_matches_the_built_project() {
    use terrane_testkit::golden::bless_requested;
    let path = hl5_fixture_path();
    let built = routing_project();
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
    assert!(doc.graph.check(&registry()).is_empty());
}

// ---- HL23: droplets with discharge and momentum maps ----

/// The HL23 fixture: ridged mountains ("Mountains", as in the N11 checks) eroded at S = 256
/// with 40 iterations at erosion 2 and full droplets, with Independent droplets ("Hydraulic
/// Erosion") and with Discharge and momentum ("Rivers"). The droplet step runs in the tile
/// phase, so the nodes are looked at 4x finer than S.
pub fn rivers_project() -> Project {
    let mut p = Project::new("HL23 droplets with discharge and momentum maps");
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
            ("amplitude", ParamValue::Float(2200.0)),
            ("base", ParamValue::Float(300.0)),
        ],
    );
    let solve = [
        ("sim_res", ParamValue::Int(256)),
        ("iterations", ParamValue::Int(40)),
        ("erosion", ParamValue::Float(2.0)),
        ("droplets", ParamValue::Float(1.0)),
    ];
    let plain = add(
        "erosion.hydraulic_erosion",
        "Hydraulic Erosion",
        [300.0, 0.0],
        &solve,
    );
    let mut set = solve.to_vec();
    set.push(("droplet_flow", ParamValue::Enum("rivers".into())));
    let rivers = add("erosion.hydraulic_erosion", "Rivers", [300.0, 280.0], &set);
    wire(g, mountains, "height", plain, "height");
    wire(g, mountains, "height", rivers, "height");
    p
}

/// Plan HL23: Independent droplets set explicitly, with any river rounds, give the bits of the
/// default node (the old goldens pass unchanged).
#[test]
fn droplet_flow_independent_gives_the_bits_of_the_default() {
    let (doc, _, id) = graph(
        "erosion.hydraulic_erosion",
        &[("sim_res", ParamValue::Int(256))],
    );
    let (set, _, sid) = graph(
        "erosion.hydraulic_erosion",
        &[
            ("sim_res", ParamValue::Int(256)),
            ("droplet_flow", ParamValue::Enum("independent".into())),
            ("river_rounds", ParamValue::Int(2)),
        ],
    );
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    // 4x finer than S: the tile phase with its droplet step
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 128, 128);
    for port in ["height", "flow", "deposit"] {
        let a = eval_on(&doc, id, port, r, 1024, None);
        let b = eval_on(&set, sid, port, r, 1024, None);
        assert!(a.bits_eq(&b), "`{port}` changed with Independent");
    }
}

/// Plan HL23: the halo of the tile phase grows with the river rounds; the most rounds the
/// parameter allows keep it within the evaluator's halo bound, one more round would not.
/// Typed values above the cap are clamped, so `halo_m` never passes the bound.
#[test]
fn river_rounds_are_capped_by_the_halo_bound() {
    use terrane_core::node::Node;
    use terrane_pack_erosion::hydraulic::{
        DropletFlow, HALO_BOUND_PX, HydraulicErosion, MAX_RIVER_ROUNDS, Variant, halo_px,
        halo_px_with,
    };
    let rivers = |rounds| halo_px_with(Variant::Hydraulic, DropletFlow::Rivers { rounds });
    let halos: Vec<u32> = (1..=MAX_RIVER_ROUNDS + 1).map(rivers).collect();
    println!("halo per river rounds 1..: {halos:?} px (bound {HALO_BOUND_PX})");
    assert!(halos.windows(2).all(|w| w[1] > w[0]), "{halos:?}");
    assert!(rivers(MAX_RIVER_ROUNDS) <= HALO_BOUND_PX);
    assert!(rivers(MAX_RIVER_ROUNDS + 1) > HALO_BOUND_PX);
    assert!(halo_px(Variant::Hydraulic) < rivers(1));
    let spec = &terrane_pack_erosion::hydraulic::HYDRO_SPEC;
    let mut p = terrane_core::params::Params::defaults(spec.params);
    p.set("droplet_flow", ParamValue::Enum("rivers".into()));
    p.set("river_rounds", ParamValue::Int(99));
    let px = 10.0;
    let halo_m = HydraulicErosion.halo_m(&p, px, "height");
    assert_eq!(halo_m, rivers(MAX_RIVER_ROUNDS) as f64 * px);
}

/// Plan HL23: with Discharge and momentum, 1 and 4 threads give the same bits 4x finer than S
/// (tile phase), and the result differs from Independent.
#[test]
fn rivers_one_and_four_threads_give_the_same_bits() {
    let rivers = [
        ("sim_res", ParamValue::Int(256)),
        ("droplets", ParamValue::Float(1.0)),
        ("droplet_flow", ParamValue::Enum("rivers".into())),
    ];
    let (doc, _, id) = graph("erosion.hydraulic_erosion", &rivers);
    let (plain, _, pid) = graph("erosion.hydraulic_erosion", &rivers[..2]);
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 384, gy + 384, 192, 192);
    let a = eval_on(&doc, id, "height", r, 1024, Some(1));
    let b = eval_on(&doc, id, "height", r, 1024, Some(4));
    assert!(a.all_finite());
    assert!(a.bits_eq(&b), "rivers: 1 and 4 threads differ");
    let c = eval_on(&plain, pid, "height", r, 1024, None);
    assert!(!a.bits_eq(&c), "rivers changed nothing");
}

/// Hydraulic Erosion with Discharge and momentum and the most river rounds as defaults, for
/// the harness (set 0 is the default).
fn rivers_spec() -> &'static terrane_core::spec::NodeSpec {
    use terrane_core::params::ParamKind;
    let base = spec_with("droplet_flow", "rivers");
    let params: Vec<terrane_core::params::ParamSpec> = base
        .params
        .iter()
        .map(|p| {
            let mut p = *p;
            if p.id == "river_rounds"
                && let ParamKind::Int {
                    ref mut default, ..
                } = p.kind
            {
                *default = terrane_pack_erosion::hydraulic::MAX_RIVER_ROUNDS as i64;
            }
            p
        })
        .collect();
    let params: &'static [terrane_core::params::ParamSpec] = Box::leak(params.into_boxed_slice());
    Box::leak(Box::new(terrane_core::spec::NodeSpec { params, ..*base }))
}

/// Plan HL23: tiled = whole (rule 3b, with 2 and 3a) with Discharge and momentum at the most
/// river rounds in set 0, so the halo bound is tested at the cap.
#[test]
fn rivers_pass_rules_2_and_3_at_the_most_rounds() {
    use terrane_testkit::conformance::{Checker, Rule};
    let rep = Checker::new(Arc::new(WithDefault(rivers_spec())))
        .tier(terrane_testkit::cfg::Tier::from_env())
        .only(&[Rule::Determinism, Rule::TilesA, Rule::TilesB])
        .run();
    println!("{}", rep.summary());
    assert!(rep.is_ok(), "{}", rep.summary());
    assert!(rep.passed(Rule::TilesB), "{}", rep.summary());
}

fn hl23_fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m5/HL23.terrane")
}

/// The HL23 fixture's look region: 512 px at 1024 across the world (4x finer than S), and the
/// golden's centre crop of 256 px in it.
fn hl23_regions(doc: &Project) -> (Region, Region) {
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    let r = Region::on_grid(g.px, gx + 256, gy + 256, 512, 512);
    (r, Region::on_grid(g.px, gx + 384, gy + 384, 256, 256))
}

/// The HL23 fixture's two nodes and the same node without droplets, 4x finer than S, with the
/// flow mask and flow direction of the solve.
struct RiverLook {
    bare: Field,
    plain: Field,
    rivers: Field,
    flow: Field,
    flow_dir: Field,
}

fn river_look(doc: &Project, r: Region) -> RiverLook {
    let rivers_id = label_id(doc, "Rivers");
    let mut no_droplets = doc.clone();
    if let Some(n) = no_droplets.graph.nodes.get_mut(&rivers_id) {
        n.params.set("droplets", ParamValue::Float(0.0));
    }
    let get = |d: &Project, label: &str, port: &str| eval_hr9(d, label_id(d, label), port, r, None);
    RiverLook {
        bare: get(&no_droplets, "Rivers", "height"),
        plain: get(doc, "Hydraulic Erosion", "height"),
        rivers: get(doc, "Rivers", "height"),
        flow: get(doc, "Rivers", "flow"),
        flow_dir: get(doc, "Rivers", "flow_dir"),
    }
}

/// The nodes of [`rivers_project`] on lower mountains (700 m) in one long valley: its rivers run
/// to the edge of the world with few lakes on the way.
fn river_valley_project() -> Project {
    let mut p = rivers_project();
    let mountains = label_id(&p, "Mountains");
    let eroded = ["Hydraulic Erosion", "Rivers"].map(|l| label_id(&p, l));
    let g = &mut p.graph;
    if let Some(n) = g.nodes.get_mut(&mountains) {
        for (k, v) in [("amplitude", 700.0), ("period", 3500.0), ("warp", 400.0)] {
            n.params.set(k, ParamValue::Float(v));
        }
    }
    let mut n = NodeDoc::new("test.hr9_shape");
    n.params.set("shape", ParamValue::Enum("valley".into()));
    let valley = g.add_node(n);
    let mut n = NodeDoc::new("basic.field_math");
    n.params.set("operation", ParamValue::Enum("add".into()));
    let ground = g.add_node(n);
    wire(g, mountains, "height", ground, "a");
    wire(g, valley, "height", ground, "b");
    g.edges.retain(|e| !eroded.contains(&e.to.node));
    for id in eroded {
        wire(g, ground, "height", id, "height");
    }
    p
}

/// The river rule of plan HL23 in the first `bins` of [`WIDTH_BINS`]: the river beds (droplet
/// cut across the flow) widen downstream with Discharge and momentum, and they are wider and
/// cover more of the flow lines than the beds of Independent droplets.
fn check_river_beds(look: &RiverLook, bins: usize) {
    let rivers = river_widths(&look.bare, &look.rivers, &look.flow, &look.flow_dir);
    let plain = river_widths(&look.bare, &look.plain, &look.flow, &look.flow_dir);
    for (bin, (rw, pw)) in WIDTH_BINS.iter().zip(rivers.iter().zip(&plain)).take(bins) {
        println!(
            "flow {:.1}..{:.1}: bed width rivers {:.1} px ({} sections), independent {:.1} px ({})",
            bin.0, bin.1, rw.0, rw.1, pw.0, pw.1
        );
        assert!(rw.1 >= 20, "too few sections in {bin:?}: {}", rw.1);
        assert!(rw.0 > pw.0, "rivers not wider than independent in {bin:?}");
        // about twice as many or more; with empty river maps, fewer than half as many
        assert!(
            rw.1 > pw.1,
            "fewer sections than independent in {bin:?}: {} <= {}",
            rw.1,
            pw.1
        );
    }
    let widths: Vec<f64> = rivers.iter().take(bins).map(|w| w.0).collect();
    assert!(widths.windows(2).all(|w| w[1] >= w[0]), "{widths:?}");
    assert!(
        widths[widths.len() - 1] >= 1.2 * widths[0],
        "the beds do not widen downstream: {widths:?}"
    );
}

/// The river rule in every flow bin, on rivers that run down a valley. The HL23 fixture has
/// closed hollows on the way of its largest rivers. Up to version 2 of the node, 35 of its 39
/// sections with the most flow stood on walls of sediment in the lakes, up to 131 m high; now
/// that lakes fill evenly, the most flow there runs through lakes and over flat valley floors,
/// where droplets leave sediment and cut nothing.
#[test]
fn river_beds_widen_downstream_in_a_valley() {
    let doc = river_valley_project();
    let g = doc.world.grid_region(1024);
    let [gx, gy] = g.world_px();
    // the lower half of the valley, away from the edge of the world
    let r = Region::on_grid(g.px, gx + 256, gy + 64, 512, 512);
    let look = river_look(&doc, r);
    assert!(look.rivers.all_finite());
    check_river_beds(&look, WIDTH_BINS.len());
}

/// HL23 fixture and golden: the file equals the built project; the river rule in all flow bins
/// but the last, whose rivers run through lakes here (see
/// [`river_beds_widen_downstream_in_a_valley`] for all bins); the golden (centre crop, 4x finer
/// than S) with its hillshade. `TERRANE_BLESS=1` rewrites the fixture and the golden.
#[test]
fn rivers_fixture_and_golden() {
    use terrane_testkit::golden::{Golden, bless_requested};
    use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};
    let path = hl23_fixture_path();
    let built = rivers_project();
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
    assert!(doc.graph.check(&registry()).is_empty());
    let (r, centre) = hl23_regions(&doc);
    let look = river_look(&doc, r);
    assert!(look.rivers.all_finite());
    check_river_beds(&look, WIDTH_BINS.len() - 1);
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let crop = look.rivers.crop(&centre).unwrap();
    golden
        .check_field("hydraulic_rivers/height", &crop, 2.0 / 65535.0)
        .unwrap_or_else(|e| panic!("{e}"));
    let hs = hillshade(&crop, ShadeOpts::default());
    let png = encode_png(crop.region.w, crop.region.h, 1, &hs).unwrap();
    golden
        .check_bytes("hydraulic_rivers/height.hillshade.png", &png)
        .unwrap_or_else(|e| panic!("{e}"));
}

/// Writes the HL23 review images into the folder named by `HL23_IMAGES` (nothing without it):
/// hillshades of both nodes 4x finer than S, and their change against the node without
/// droplets (false colour, -10 m blue to +10 m).
#[test]
fn rivers_review_images() {
    use terrane_testkit::images::{ShadeOpts, write_false_color_png, write_hillshade_png};
    let Ok(dir) = std::env::var("HL23_IMAGES") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = rivers_project();
    let look = river_look(&doc, hl23_regions(&doc).0);
    for (name, f) in [("independent", &look.plain), ("rivers", &look.rivers)] {
        write_hillshade_png(
            &dir.join(format!("hl23-{name}.png")),
            f,
            ShadeOpts::default(),
        )
        .unwrap();
        let mut change = f.clone();
        for (d, b) in change.data_mut().iter_mut().zip(look.bare.data()) {
            *d -= *b;
        }
        let path = dir.join(format!("hl23-{name}-change.png"));
        write_false_color_png(&path, &change, None, Some((-10.0, 10.0))).unwrap();
    }
}

/// Flow mask bins (upstream to downstream) of the width measure.
const WIDTH_BINS: [(f32, f32); 4] = [(0.2, 0.4), (0.4, 0.6), (0.6, 0.8), (0.8, 1.01)];
/// Cut (m) below the surface without droplets that counts as river bed.
const BED_CUT_M: f32 = 0.25;
/// Farthest a cross-section reaches from the river line (pixels).
const SECTION_REACH_PX: i64 = 16;

/// Depth (m) of a hollow in the surface without droplets that counts as a lake.
const LAKE_M: f32 = 0.5;

/// Mean width (pixels) of the droplet cut across the rivers, per flow bin of [`WIDTH_BINS`]:
/// at every pixel in the bin that is not in a lake (deeper than [`LAKE_M`]) a cross-section
/// perpendicular to the flow direction counts the contiguous pixels around the line that `with`
/// lies at least [`BED_CUT_M`] below `bare` (the node without droplets). Returns
/// `(mean width, sections)` per bin.
fn river_widths(bare: &Field, with: &Field, flow: &Field, dir: &Field) -> Vec<(f64, usize)> {
    use terrane_core::ops::flow::priority_flood::{Grid, Outlets, fill};
    let (w, h) = (bare.region.w as i64, bare.region.h as i64);
    let cut = |x: i64, y: i64| -> bool {
        x >= 0 && y >= 0 && x < w && y < h && {
            let i = (y * w + x) as usize;
            bare.data()[i] - with.data()[i] >= BED_CUT_M
        }
    };
    let grid = Grid::new(bare.region.w, bare.region.h).unwrap();
    let filled = fill(bare.data(), grid, &Outlets::EDGES).unwrap();
    let mut sums = vec![(0.0f64, 0usize); WIDTH_BINS.len()];
    for y in SECTION_REACH_PX..h - SECTION_REACH_PX {
        for x in SECTION_REACH_PX..w - SECTION_REACH_PX {
            let i = (y * w + x) as usize;
            let Some(bin) = WIDTH_BINS
                .iter()
                .position(|(lo, hi)| (*lo..*hi).contains(&flow.data()[i]))
            else {
                continue;
            };
            let (dx, dy) = (dir.data()[2 * i], dir.data()[2 * i + 1]);
            let lake = filled[i] - bare.data()[i] > LAKE_M;
            if lake || dx * dx + dy * dy < 0.5 || !cut(x, y) {
                continue;
            }
            let (nx, ny) = (-dy, dx);
            let mut width = 1;
            for side in [1.0f32, -1.0] {
                for k in 1..=SECTION_REACH_PX {
                    let px = x + (side * nx * k as f32).round() as i64;
                    let py = y + (side * ny * k as f32).round() as i64;
                    if !cut(px, py) {
                        break;
                    }
                    width += 1;
                }
            }
            sums[bin].0 += width as f64;
            sums[bin].1 += 1;
        }
    }
    sums.into_iter()
        .map(|(s, n)| (if n > 0 { s / n as f64 } else { 0.0 }, n))
        .collect()
}

/// Rill Lines: by pixel, the depth follows the pixel size. In metres it changes much less, and on
/// pixels of 4 m both are the same bits. "By pixel" is the node of version 1.1.3.
#[test]
fn rill_depth_in_metres_depends_less_on_the_pixel_size() {
    let depth = |choice: Option<&str>, px: f64| {
        let set: Vec<_> = (choice.iter())
            .map(|c| ("depth", ParamValue::Enum((*c).into())))
            .collect();
        let (doc, src, id) = graph("erosion.rill_lines", &set);
        let n = (1024.0 / px) as u32;
        let at = (3072.0 / px) as i64;
        let r = Region::on_grid(px, at, at, n, n);
        let before = eval_on(&doc, src, "height", r, 1024, None);
        let after = eval_on(&doc, id, "height", r, 1024, None);
        let (cut, _) = sums(&before, &after);
        let mean = cut / f64::from(n * n);
        println!(
            "{choice:?} {px} m: mean {mean} m, {:?} {:?}",
            before.min_max(0),
            after.min_max(0)
        );
        (after, mean)
    };
    let ratio = |c: &str| depth(Some(c), 8.0).1 / depth(Some(c), 2.0).1;
    let (pixel, metres) = (ratio("pixel"), ratio("metres"));
    println!("mean depth at 8 m over 2 m pixels: by pixel {pixel:.2}, in metres {metres:.2}");
    assert!(pixel > 3.0, "{pixel}");
    assert!(metres > 0.8 && metres < 0.7 * pixel, "{metres}");
    assert!(depth(None, 8.0).0.bits_eq(&depth(Some("pixel"), 8.0).0));
    assert!(
        depth(Some("pixel"), 4.0)
            .0
            .bits_eq(&depth(Some("metres"), 4.0).0)
    );
    assert!(
        !depth(Some("pixel"), 8.0)
            .0
            .bits_eq(&depth(Some("metres"), 8.0).0)
    );
}
