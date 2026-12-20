//! HR6: Landform Classes, Terrain Metrics, Drainage Metrics and Map Clusters; HR13: Feature
//! Select and multi-scale Curvature.
//!
//! - analytic cases through `MemBackend` (geomorphons of cones, ridges, valleys, pits and
//!   planes; the position index of a plane; the ruggedness index and rugosity of a plane against
//!   their formulas; the wetness index along a synthetic valley);
//! - through the evaluator: Map Clusters for 1 and 4 threads and across tiles, the class
//!   agreement between 256 px and 512 px (rule 4 of the two class maps), goldens at 256 px with
//!   their hillshades, and the CLI fixture `tests/fixtures/m25/HR6.terrane`;
//! - an ignored speed test for the cost table of docs/nodes/datamaps.md.
//!
//! HR13 (Feature Select and Curvature's `scales`): Curvature with one scale against goldens
//! blessed before the change (bit-exact); Feature Select analytic cases (Blob finds the centres
//! of Gaussian bumps at the chosen scale, Valley marks the floor of a V valley, Soil and rock,
//! Facing slope on a cone, Seam of two planes); rule 4 of every mode; goldens of every mode;
//! the CLI fixture `tests/fixtures/m25/HR13.terrane`; an ignored conformance run of the two
//! nodes (any tier) and an ignored speed table.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-datamaps --test metrics` rewrites the goldens
//! and the fixture.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use terrane_core::ctx::MemBackend;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_pack_datamaps::drainage_metrics::{self, DrainageMetrics};
use terrane_pack_datamaps::landform_classes::{self, Landform, LandformClasses};
use terrane_pack_datamaps::map_clusters;
use terrane_pack_datamaps::terrain_metrics::{self, TerrainMetrics};
use terrane_testkit::golden::{Golden, bless_requested};
use terrane_testkit::images::{ShadeOpts, default_gradient, encode_png, false_color, hillshade};

// ---------------------------------------------------------------------------------------------
// Analytic cases
// ---------------------------------------------------------------------------------------------

/// A height field on `r` from a function of the world position of each pixel centre.
fn height_of(r: Region, z: impl Fn(f64, f64) -> f64) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        z(p.x, p.y) as f32
    })
}

/// The 10 m test grid: 121 x 121 pixels around the origin (pixel 60 is centred on 0).
fn test_region() -> Region {
    Region::on_grid(10.0, -60, -60, 121, 121)
}

/// The class map of Landform Classes with `radius_m` and `flatness_deg` on `r`.
fn classes(z: impl Fn(f64, f64) -> f64, r: Region, radius_m: f64, flatness_deg: f64) -> Field {
    let p = Params::new()
        .with("scale", ParamValue::Float(0.0))
        .with("radius", ParamValue::Float(radius_m))
        .with("flatness", ParamValue::Float(flatness_deg));
    let p = Params::normalize(landform_classes::SPEC.params, &p).unwrap();
    let halo = landform_classes::Settings::from_params(&p)
        .unwrap()
        .halo_px(r.px);
    let mut b = MemBackend::new(&landform_classes::SPEC, r)
        .with_params(&p)
        .unwrap()
        .input("height", height_of(r.expand_px(halo), z));
    b.run(&LandformClasses).unwrap();
    b.output_field("class").unwrap().as_ref().clone()
}

/// The class at the world point `(x, y)` (metres) of a 10 m class map of [`test_region`].
fn class_at(c: &Field, x: f64, y: f64) -> u8 {
    let r = c.region;
    let px = ((x - r.origin.x) / r.px).floor() as u32;
    let py = ((y - r.origin.y) / r.px).floor() as u32;
    c.get(px, py, 0).unwrap() as u8
}

const RADIUS_M: f64 = 100.0;

#[test]
fn geomorphons_of_a_cone_and_a_crater() {
    // Slope 0.3 around the origin; flatness 3 degrees hides the slight bend of the contours.
    let cone = |x: f64, y: f64| 1000.0 - 0.3 * (x * x + y * y).sqrt();
    let c = classes(cone, test_region(), RADIUS_M, 3.0);
    assert_eq!(class_at(&c, 0.0, 0.0), Landform::Peak as u8);
    assert_eq!(class_at(&c, 450.0, 0.0), Landform::Slope as u8);
    assert_eq!(class_at(&c, -300.0, -320.0), Landform::Slope as u8);
    let crater = |x: f64, y: f64| -cone(x, y);
    let c = classes(crater, test_region(), RADIUS_M, 3.0);
    assert_eq!(class_at(&c, 0.0, 0.0), Landform::Pit as u8);
    assert_eq!(class_at(&c, 0.0, -450.0), Landform::Slope as u8);
}

#[test]
fn geomorphons_of_a_ridge_and_a_valley() {
    // A ridge along y through x = 0 (the crest on a pixel centre), flanks of slope 0.2.
    let ridge = |x: f64, _y: f64| 500.0 - 0.2 * (x - 5.0).abs();
    let c = classes(ridge, test_region(), RADIUS_M, 1.0);
    for y in [-200.0, 0.0, 250.0] {
        assert_eq!(class_at(&c, 5.0, y), Landform::Ridge as u8, "y {y}");
        assert_eq!(class_at(&c, 305.0, y), Landform::Slope as u8, "y {y}");
    }
    let valley = |x: f64, y: f64| -ridge(x, y);
    let c = classes(valley, test_region(), RADIUS_M, 1.0);
    for y in [-200.0, 0.0, 250.0] {
        assert_eq!(class_at(&c, 5.0, y), Landform::Valley as u8, "y {y}");
        assert_eq!(class_at(&c, -295.0, y), Landform::Slope as u8, "y {y}");
    }
}

#[test]
fn geomorphons_of_planes_follow_the_flatness_angle() {
    // 1 degree plane: flat with a flatness of 2 degrees, a slope with 0.5 degrees.
    let g = terrane_core::ops::fmath::tan64(1.0f64.to_radians());
    let plane = move |x: f64, y: f64| 100.0 + g * (0.6 * x + 0.8 * y);
    let c = classes(plane, test_region(), RADIUS_M, 2.0);
    assert!(c.data().iter().all(|&v| v == Landform::Flat as u8 as f32));
    let c = classes(plane, test_region(), RADIUS_M, 0.5);
    assert!(c.data().iter().all(|&v| v == Landform::Slope as u8 as f32));
}

#[test]
fn geomorphon_masks_follow_the_class_map() {
    let r = test_region();
    let p = Params::normalize(landform_classes::SPEC.params, &Params::new()).unwrap();
    let halo = landform_classes::Settings::from_params(&p)
        .unwrap()
        .halo_px(r.px);
    let cone = |x: f64, y: f64| 1000.0 - 0.3 * (x * x + y * y).sqrt();
    let mut b = MemBackend::new(&landform_classes::SPEC, r)
        .with_params(&p)
        .unwrap()
        .input("height", height_of(r.expand_px(halo), cone));
    b.run(&LandformClasses).unwrap();
    let class = b.output_field("class").unwrap().clone();
    let Some(Data::Masks(masks)) = b.output("masks") else {
        panic!("no mask set")
    };
    assert_eq!(masks.len(), 10);
    let peak = masks.get("user.peak").unwrap();
    for (m, c) in peak.data().iter().zip(class.data()) {
        assert_eq!(*m == 1.0, *c == Landform::Peak as u8 as f32);
    }
}

/// Terrain Metrics in `mode` with `radius_m` on `r` from the height `z`.
fn metric(mode: &str, radius_m: f64, z: impl Fn(f64, f64) -> f64, r: Region) -> Field {
    let p = Params::new()
        .with("mode", ParamValue::Enum(mode.into()))
        .with("radius", ParamValue::Float(radius_m));
    let p = Params::normalize(terrain_metrics::SPEC.params, &p).unwrap();
    let halo = terrain_metrics::Settings::from_params(&p)
        .unwrap()
        .halo_px(r.px);
    let mut b = MemBackend::new(&terrain_metrics::SPEC, r)
        .with_params(&p)
        .unwrap()
        .input("height", height_of(r.expand_px(halo), z));
    b.run(&TerrainMetrics).unwrap();
    b.output_field("metric").unwrap().as_ref().clone()
}

/// A plane of gradient (0.3, -0.4) (|g| = 0.5) at 2000 m.
fn plane(x: f64, y: f64) -> f64 {
    2000.0 + 0.3 * x - 0.4 * y
}

#[test]
fn position_index_of_a_plane_is_zero() {
    let r = Region::on_grid(10.0, 5, -7, 40, 30);
    let tpi = metric("position_index", 150.0, plane, r);
    let worst = tpi.data().iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(worst < 1e-3, "worst {worst} m");
    // A dome stands above its surroundings, a bowl below.
    let dome = |x: f64, y: f64| 100.0 - 1e-3 * (x * x + y * y);
    let tpi = metric("position_index", 150.0, dome, test_region());
    assert!(tpi.get(60, 60, 0).unwrap() > 1.0);
}

#[test]
fn ruggedness_index_of_a_plane_matches_the_formula() {
    // sqrt(sum over the 8 neighbours of (g . d)^2) = sqrt 6 |g| d for neighbours d along the
    // axes and diagonals at the radius (3 pixels of 10 m here).
    let r = Region::on_grid(10.0, 0, 0, 30, 20);
    let tri = metric("ruggedness_index", 30.0, plane, r);
    let want = 6.0f64.sqrt() * 0.5 * 30.0;
    for v in tri.data() {
        assert!((*v as f64 - want).abs() < 1e-3, "{v} vs {want}");
    }
}

#[test]
fn rugosity_of_a_plane_is_one_over_the_cosine_of_the_slope() {
    let r = Region::on_grid(10.0, 0, 0, 30, 20);
    let rug = metric("rugosity", 20.0, plane, r);
    let want = (1.0f64 + 0.25).sqrt();
    for v in rug.data() {
        assert!((*v as f64 - want).abs() < 1e-5, "{v} vs {want}");
    }
    // Rougher ground has a higher ratio.
    let wavy = |x: f64, y: f64| 50.0 * terrane_core::ops::fmath::sin64(x / 40.0) + 0.0 * y;
    let rug = metric("rugosity", 20.0, wavy, r);
    assert!(rug.data().iter().all(|&v| v >= 1.0));
    assert!(rug.data().iter().any(|&v| v > 1.5));
}

/// Wetness index and valley width of Drainage Metrics on `r` (prepare and eval on the same
/// grid, which stands in for S).
fn drainage(z: impl Fn(f64, f64) -> f64 + Copy, r: Region) -> (Field, Field) {
    let p = Params::normalize(drainage_metrics::SPEC.params, &Params::new()).unwrap();
    let mut prep = MemBackend::new(&drainage_metrics::SPEC, r)
        .with_params(&p)
        .unwrap()
        .input("height", height_of(r, z));
    let state = prep.run_prepare(&DrainageMetrics).unwrap();
    let mut b = MemBackend::new(&drainage_metrics::SPEC, r)
        .with_params(&p)
        .unwrap()
        .global(state)
        .input("height", height_of(r.expand_px(1), z));
    b.run(&DrainageMetrics).unwrap();
    (
        b.output_field("wetness").unwrap().as_ref().clone(),
        b.output_field("valley_width").unwrap().as_ref().clone(),
    )
}

#[test]
fn wetness_index_rises_along_a_valley() {
    // A V valley along y (floor at x = 5 m) falling 1 m per 100 m to the south; flanks 0.15.
    let valley = |x: f64, y: f64| 300.0 + 0.01 * y + 0.15 * (x - 5.0).abs();
    let r = Region::on_grid(10.0, -40, -60, 81, 121);
    let (wet, width) = drainage(valley, r);
    let floor = |row: u32| wet.get(40, row, 0).unwrap();
    // Downstream (south, low rows) the floor collects more water at the same slope.
    assert!(
        floor(20) > floor(60) && floor(60) > floor(100),
        "{} {} {}",
        floor(20),
        floor(60),
        floor(100)
    );
    // The floor is wetter than the flank beside it.
    assert!(floor(60) > wet.get(60, 60, 0).unwrap() + 1.0);
    // The default depth of 30 m is reached 200 m to each side: a width near 400 m.
    let w = width.get(40, 60, 0).unwrap();
    assert!((390.0..=430.0).contains(&w), "{w}");
}

// ---------------------------------------------------------------------------------------------
// Through the evaluator
// ---------------------------------------------------------------------------------------------

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_datamaps::register(&mut r);
    Arc::new(r)
}

fn engine() -> Engine {
    Engine::new(registry(), Budget::new(1 << 30))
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

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m25/HR6.terrane")
}

/// The HR6 fixture: ridged mountains plus hills ("Terrain"), and the four nodes on it.
/// "Landforms" (Landform Classes), "Position Index", "Ruggedness Index" and "Rugosity"
/// (Terrain Metrics), "Drainage" (Drainage Metrics; ports `wetness` and `valley_width`),
/// "Slope" (Slope smoothed over 100 m, feeds the clusters) and "Height and Slope Classes" (Map Clusters of the
/// height and the slope, 5 classes). Labels are unique, so `terrane eval --node <label>` works.
pub fn project() -> Project {
    let mut p = Project::new("HR6 landform classes and terrain metrics");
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
    wire(g, mountains, "height", terrain, "a");
    wire(g, hills, "height", terrain, "b");
    let landforms = node(
        g,
        "datamaps.landform_classes",
        "Landforms",
        [480.0, 0.0],
        &[],
    );
    let tpi = node(
        g,
        "datamaps.terrain_metrics",
        "Position Index",
        [480.0, 120.0],
        &[("mode", e("position_index")), ("radius", f(500.0))],
    );
    let tri = node(
        g,
        "datamaps.terrain_metrics",
        "Ruggedness Index",
        [480.0, 240.0],
        &[("mode", e("ruggedness_index")), ("radius", f(100.0))],
    );
    let rug = node(
        g,
        "datamaps.terrain_metrics",
        "Rugosity",
        [480.0, 360.0],
        &[("mode", e("rugosity")), ("radius", f(100.0))],
    );
    let drain = node(
        g,
        "datamaps.drainage_metrics",
        "Drainage",
        [480.0, 480.0],
        &[],
    );
    let slope = node(
        g,
        "datamaps.slope",
        "Slope",
        [480.0, 600.0],
        &[("scale", f(100.0))],
    );
    let clusters = node(
        g,
        "datamaps.map_clusters",
        "Height and Slope Classes",
        [720.0, 600.0],
        &[
            ("clusters", ParamValue::Int(5)),
            ("seed", ParamValue::Seed(3)),
        ],
    );
    for n in [landforms, tpi, tri, rug, drain, slope] {
        wire(g, terrain, "height", n, "height");
    }
    wire(g, terrain, "height", clusters, "a");
    wire(g, slope, "slope", clusters, "b");
    p
}

/// The node of the fixture labelled `label`.
fn by_label(doc: &Project, label: &str) -> NodeId {
    *doc.graph
        .nodes
        .iter()
        .find(|(_, n)| n.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("no node {label}"))
        .0
}

/// Output `port` of `id` on `r` as a build request (context 1024) with `threads`.
fn evaluate(
    e: &Engine,
    doc: &Project,
    id: NodeId,
    port: &str,
    r: Region,
    threads: Option<u32>,
) -> Field {
    let opts = EvalOpts {
        world: doc.world.clone(),
        bypass_cache: true,
        threads,
        ..EvalOpts::build(1024)
    };
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let d = e
        .evaluate(
            &snap,
            &PortRef::new(id, port),
            r,
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|err| panic!("{id:?} `{port}`: {err:?}"));
    d.as_field().unwrap().as_ref().clone()
}

#[test]
fn map_clusters_are_the_same_for_1_and_4_threads_and_across_tiles() {
    let doc = project();
    let e = engine();
    let id = by_label(&doc, "Height and Slope Classes");
    let g = doc.world.grid_region(512);
    let [gx, gy] = g.world_px();
    let region = Region::on_grid(g.px, gx + 129, gy + 85, 256, 256);
    let one = evaluate(&e, &doc, id, "class", region, Some(1));
    let four = evaluate(&e, &doc, id, "class", region, Some(4));
    assert!(one.bits_eq(&four), "1 and 4 threads differ");
    let mut tiled = Field::new(one.kind, region);
    for t in terrane_testkit::cfg::tile_layout(&region) {
        tiled
            .paste(&evaluate(&e, &doc, id, "class", t, Some(4)))
            .unwrap();
    }
    assert!(one.bits_eq(&tiled), "tiles differ from the whole request");
    let (lo, hi) = one.min_max(0).unwrap();
    assert_eq!((lo, hi), (1.0, 5.0), "every class is used");
}

/// The share of 256 px pixels whose class differs from the 512 px class at their centre.
fn class_disagreement(e: &Engine, doc: &Project, id: NodeId) -> f64 {
    let lo = evaluate(e, doc, id, "class", doc.world.grid_region(256), None);
    let hi = evaluate(e, doc, id, "class", doc.world.grid_region(512), None);
    let mut differ = 0usize;
    for y in 0..256u32 {
        for x in 0..256u32 {
            // The 512 px pixel (2x + 1, 2y + 1) touches the 256 px pixel centre.
            if lo.get(x, y, 0) != hi.get(2 * x + 1, 2 * y + 1, 0) {
                differ += 1;
            }
        }
    }
    differ as f64 / (256.0 * 256.0)
}

/// Rule 4 of the two class maps (their RMS against a box filter means nothing for class ids):
/// the class at 256 px equals the class at 512 px for most pixels.
#[test]
fn class_maps_agree_across_resolutions() {
    let doc = project();
    let e = engine();
    for (label, bound) in [
        ("Landforms", landform_classes::CLASS_DISAGREEMENT_BOUND),
        (
            "Height and Slope Classes",
            map_clusters::CLASS_DISAGREEMENT_BOUND,
        ),
    ] {
        let d = class_disagreement(&e, &doc, by_label(&doc, label));
        println!(
            "{label}: {:.4} of the pixels change class from 256 to 512 px",
            d
        );
        assert!(d <= bound, "{label}: {d} > {bound}");
    }
}

/// Height a class step or metric range is shown at in the golden hillshades: the field is
/// scaled to 0..1 of its range, then raised to this many metres.
const SHADE_HEIGHT_M: f64 = 600.0;

/// Checks `f` against `golden/<dir>/<name>.tgf`, its hillshade (the field scaled to 0..1 and
/// raised to [`SHADE_HEIGHT_M`]) and its false colour image (`TERRANE_BLESS=1` rewrites them).
fn check_golden(dir: &str, name: &str, f: &Field) {
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    golden
        .check_field(&format!("{dir}/{name}"), f, 2.0 / 65535.0)
        .unwrap_or_else(|err| panic!("{err}"));
    let (lo, hi) = f.min_max(0).unwrap();
    let span = (hi - lo).max(f32::MIN_POSITIVE);
    let unit = Field::from_fn(FieldKind::Height, f.region, |x, y, _| {
        (f.get(x, y, 0).unwrap() - lo) / span
    });
    let r = f.region;
    let opts = ShadeOpts {
        z_scale: SHADE_HEIGHT_M,
        ..ShadeOpts::default()
    };
    let shade = encode_png(r.w, r.h, 1, &hillshade(&unit, opts)).unwrap();
    golden
        .check_bytes(&format!("{dir}/{name}.hillshade.png"), &shade)
        .unwrap_or_else(|err| panic!("{err}"));
    let colour = encode_png(r.w, r.h, 4, &false_color(f, &default_gradient(), None)).unwrap();
    golden
        .check_bytes(&format!("{dir}/{name}.color.png"), &colour)
        .unwrap_or_else(|err| panic!("{err}"));
}

/// Goldens at 256 px on the default world (64 m pixels) of every node of the fixture.
#[test]
fn goldens_of_the_four_nodes() {
    let doc = project();
    let e = engine();
    let r = doc.world.grid_region(256);
    for (label, port, dir) in [
        ("Landforms", "class", "landform_classes"),
        ("Position Index", "metric", "terrain_metrics_position"),
        ("Ruggedness Index", "metric", "terrain_metrics_ruggedness"),
        ("Rugosity", "metric", "terrain_metrics_rugosity"),
        ("Drainage", "wetness", "drainage_metrics"),
        ("Drainage", "valley_width", "drainage_metrics"),
        ("Height and Slope Classes", "class", "map_clusters"),
    ] {
        let field = evaluate(&e, &doc, by_label(&doc, label), port, r, None);
        assert!(field.all_finite(), "{label} `{port}`");
        let (lo, hi) = field.min_max(0).unwrap();
        assert!(hi > lo, "{label} `{port}` is constant");
        check_golden(dir, port, &field);
    }
}

/// The CLI fixture `tests/fixtures/m25/HR6.terrane` is the graph of [`project`]
/// (`TERRANE_BLESS=1` writes it), and it passes the graph check.
#[test]
fn fixture_project_is_the_code_graph() {
    let path = project_path();
    let built = project();
    if bless_requested() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(&path).unwrap();
    }
    let loaded = Project::load(&path)
        .unwrap_or_else(|err| panic!("{}: {err} (TERRANE_BLESS=1 writes it)", path.display()));
    assert_eq!(
        loaded.project.graph, built.graph,
        "the file differs from the built project"
    );
    let issues = loaded.project.graph.check(&registry());
    assert!(issues.is_empty(), "{issues:?}");
}

// ---------------------------------------------------------------------------------------------
// Speed (ignored; numbers for docs/nodes/datamaps.md)
// ---------------------------------------------------------------------------------------------

/// ns per pixel of `node` on 1024 x 1024 px of 16 m (best of 3, one thread of the caller's
/// pool), Halo nodes through MemBackend.
fn ns_per_px(
    node: &dyn Node,
    spec: &'static terrane_core::spec::NodeSpec,
    p: &Params,
    halo: u32,
) -> f64 {
    let r = Region::on_grid(16.0, 0, 0, 1024, 1024);
    let w = WorldInfo::default();
    let h = terrane_testkit::fixtures::terrain(
        terrane_testkit::fixtures::Terrain::Ridges,
        7,
        &w,
        r.expand_px(halo),
    );
    let mut best = f64::INFINITY;
    for _ in 0..3 {
        let mut b = MemBackend::new(spec, r)
            .with_params(p)
            .unwrap()
            .input("height", h.clone());
        let t = Instant::now();
        b.run(node).unwrap();
        best = best.min(t.elapsed().as_secs_f64());
    }
    best * 1e9 / (1024.0 * 1024.0)
}

#[test]
#[ignore = "speed table; run with --ignored --nocapture"]
fn speed_table() {
    let pool = terrane_core::eval::threads::EvalPool::new("speed", 1, 0).unwrap();
    pool.install(|| {
        for (radius, flat) in [(600.0, 1.0), (2048.0 * 16.0, 1.0)] {
            let p = Params::normalize(
                landform_classes::SPEC.params,
                &Params::new()
                    .with("radius", f(radius))
                    .with("flatness", f(flat)),
            )
            .unwrap();
            let halo = landform_classes::Settings::from_params(&p)
                .unwrap()
                .halo_px(16.0);
            let ns = ns_per_px(&LandformClasses, &landform_classes::SPEC, &p, halo);
            println!("Landform Classes radius {radius} m: {ns:.0} ns/px");
        }
        for (mode, radius) in [
            ("position_index", 300.0),
            ("position_index", 2000.0),
            ("ruggedness_index", 300.0),
            ("rugosity", 300.0),
        ] {
            let p = Params::normalize(
                terrain_metrics::SPEC.params,
                &Params::new()
                    .with("mode", e(mode))
                    .with("radius", f(radius)),
            )
            .unwrap();
            let halo = terrain_metrics::Settings::from_params(&p)
                .unwrap()
                .halo_px(16.0);
            let ns = ns_per_px(&TerrainMetrics, &terrain_metrics::SPEC, &p, halo);
            println!("Terrain Metrics {mode} radius {radius} m: {ns:.0} ns/px");
        }
    });
    let doc = project();
    let e = engine();
    for (label, port) in [
        ("Drainage", "wetness"),
        ("Height and Slope Classes", "class"),
    ] {
        for res in [512, 1024] {
            let id = by_label(&doc, label);
            let t = Instant::now();
            evaluate(&e, &doc, id, port, doc.world.grid_region(res), Some(4));
            println!(
                "{label} at {res} px (S = min(res, 1024), whole graph, 4 threads): {:.2} s",
                t.elapsed().as_secs_f64()
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Conformance of the four nodes alone (the pack test runs every node in the quick tier)
// ---------------------------------------------------------------------------------------------

/// Rules 1-11 for the HR6 nodes only, in the tier of `TERRANE_TIER` (ignored: the pack's
/// `check_pack_conformance` covers the quick tier; run it for the full tier):
/// `TERRANE_TIER=full cargo test -p terrane-pack-datamaps --test metrics -- --ignored conformance`.
#[test]
#[ignore = "full tier of the HR6 nodes; see the doc comment"]
fn conformance_of_the_hr6_nodes() {
    use terrane_pack_datamaps::map_clusters::MapClusters;
    let report = terrane_testkit::conformance::check_pack(
        |r| {
            r.add(LandformClasses);
            r.add(TerrainMetrics);
            r.add(DrainageMetrics);
            r.add(MapClusters);
        },
        terrane_testkit::cfg::Tier::from_env(),
    );
    for n in &report.nodes {
        for a in &n.accuracy {
            println!(
                "{} accuracy (3b vs full resolution): port {} context {} rel rms {:.5} rel max {:.5}",
                n.type_id, a.port, a.context_res, a.rel_rms, a.rel_max
            );
        }
    }
    report.assert_ok();
}

// ---------------------------------------------------------------------------------------------
// HR13: Curvature goldens (the one-scale results, blessed before the `scales` parameter)
// ---------------------------------------------------------------------------------------------

/// The 256 px grid of the default world (64 m pixels) and the fixture terrain of the HR13
/// goldens (`Ridges` of the testkit, independent of the noise pack) grown by `halo` pixels.
fn hr13_terrain(halo: u32) -> (Region, Field) {
    let w = WorldInfo::default();
    let r = Region::on_grid(64.0, 0, 0, 256, 256);
    let h = terrane_testkit::fixtures::terrain(
        terrane_testkit::fixtures::Terrain::Ridges,
        7,
        &w,
        r.expand_px(halo),
    );
    (r, h)
}

/// The Curvature settings of the goldens: (golden directory, params).
fn curvature_golden_cases() -> Vec<(&'static str, Params)> {
    vec![
        ("curvature_default", Params::new()),
        (
            "curvature_plan_convex",
            Params::new()
                .with("kind", e("plan"))
                .with("select", e("convex"))
                .with("scale", f(80.0))
                .with("radius", f(150.0)),
        ),
    ]
}

/// Curvature with one scale (the default) gives the bits it gave before HR13 added the
/// `scales` parameter: the goldens were blessed with the code of HR6.
#[test]
fn curvature_with_one_scale_equals_the_old_golden() {
    use terrane_pack_datamaps::curvature::{self, Curvature};
    for (dir, set) in curvature_golden_cases() {
        let p = Params::normalize(curvature::SPEC.params, &set).unwrap();
        let halo = (Curvature.halo_m(&p, 64.0, "height") / 64.0).ceil() as u32;
        let (r, h) = hr13_terrain(halo);
        let mut b = MemBackend::new(&curvature::SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", h);
        b.run(&Curvature).unwrap();
        for port in ["mask", "curvature"] {
            let field = b.output_field(port).unwrap().as_ref().clone();
            assert!(field.all_finite(), "{dir} `{port}`");
            let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
            golden
                .check_field(&format!("{dir}/{port}"), &field, 0.0)
                .unwrap_or_else(|err| panic!("{err}"));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// HR13: Feature Select, analytic cases
// ---------------------------------------------------------------------------------------------

/// The Feature Select mask of `set` on `r` from a height function (and `b` for Seam), the
/// input grown by the node's halo.
fn feature_mask(
    set: Params,
    r: Region,
    z: impl Fn(f64, f64) -> f64,
    b: Option<&dyn Fn(f64, f64) -> f64>,
) -> Field {
    use terrane_pack_datamaps::feature_select::{self, FeatureSelect};
    let p = Params::normalize(feature_select::SPEC.params, &set).unwrap();
    let halo = (FeatureSelect.halo_m(&p, r.px, "height") / r.px).ceil() as u32;
    let mut backend = MemBackend::new(&feature_select::SPEC, r)
        .with_params(&p)
        .unwrap()
        .input("height", height_of(r.expand_px(halo), z));
    if let Some(b) = b {
        backend = backend.input("b", height_of(r, b));
    }
    backend.run(&FeatureSelect).unwrap();
    let m = backend.output_field("mask").unwrap().as_ref().clone();
    assert!(m.data().iter().all(|v| (0.0..=1.0).contains(v)));
    m
}

/// The mask value at world position `(x, y)`.
fn mask_at(m: &Field, x: f64, y: f64) -> f32 {
    let r = m.region;
    let [ix, iy] = r.world_px();
    let px = (x / r.px).floor() as i64 - ix;
    let py = (y / r.px).floor() as i64 - iy;
    m.get(px as u32, py as u32, 0).unwrap()
}

/// The world position of the largest mask value.
fn argmax(m: &Field) -> (f64, f64) {
    let (mut best, mut at) = (f32::NEG_INFINITY, 0usize);
    for (i, &v) in m.data().iter().enumerate() {
        if v > best {
            best = v;
            at = i;
        }
    }
    let p = m.region.pixel_center(
        (at as u32 % m.region.w) as i64,
        (at as u32 / m.region.w) as i64,
    );
    (p.x, p.y)
}

/// A Gaussian bump of `height_m` and size (standard deviation) `size_m` at `c`.
fn bump(x: f64, y: f64, c: (f64, f64), size_m: f64, height_m: f64) -> f64 {
    let (dx, dy) = (x - c.0, y - c.1);
    height_m * terrane_core::ops::fmath::exp64(-(dx * dx + dy * dy) / (2.0 * size_m * size_m))
}

#[test]
fn blob_finds_the_centres_of_bumps_at_the_chosen_scale() {
    // Two bumps of the same height: one of 100 m at (-300, 0), one of 400 m at (500, 0).
    let small = (-300.0, 0.0);
    let large = (500.0, 0.0);
    let z = |x: f64, y: f64| bump(x, y, small, 100.0, 50.0) + bump(x, y, large, 400.0, 50.0);
    let r = Region::on_grid(10.0, -100, -100, 200, 200);
    let blob = |radius: f64, dark: bool| {
        let set = Params::new()
            .with("mode", e("blob"))
            .with("radius", f(radius))
            .with("threshold", f(1.0))
            .with("dark", ParamValue::Bool(dark));
        feature_mask(set, r, z, None)
    };
    // At 100 m the small bump answers most strongly, at its centre.
    let m = blob(100.0, false);
    let (x, y) = argmax(&m);
    assert!((x - small.0).abs() <= 10.0 && y.abs() <= 10.0, "{x} {y}");
    assert!(mask_at(&m, small.0, 0.0) > 2.0 * mask_at(&m, large.0, 0.0));
    // At 400 m the large one.
    let m = blob(400.0, false);
    let (x, y) = argmax(&m);
    assert!((x - large.0).abs() <= 10.0 && y.abs() <= 10.0, "{x} {y}");
    assert!(mask_at(&m, large.0, 0.0) > mask_at(&m, small.0, 0.0));
    // Dark blobs: a pit is found, a bump is not.
    let pit = |x: f64, y: f64| -bump(x, y, small, 100.0, 50.0);
    let set = Params::new()
        .with("mode", e("blob"))
        .with("radius", f(100.0))
        .with("dark", ParamValue::Bool(true));
    let m = feature_mask(set.clone(), r, pit, None);
    assert_eq!(mask_at(&m, small.0, 0.0), 1.0);
    let m = feature_mask(set, r, z, None);
    assert_eq!(mask_at(&m, small.0, 0.0), 0.0);
}

/// A V valley along y: floor at x = 0, walls rising 0.2 m per metre, the edge rounded so the
/// floor is a smooth trough.
fn v_valley(x: f64, _y: f64) -> f64 {
    0.2 * (x * x + 50.0 * 50.0).sqrt()
}

#[test]
fn valley_marks_the_floor_of_a_v_valley() {
    let r = Region::on_grid(10.0, -150, -10, 300, 20);
    let set = Params::new()
        .with("mode", e("valley"))
        .with("radius", f(100.0));
    let m = feature_mask(set, r, v_valley, None);
    // The floor is selected, the walls (11 degrees of straight slope, no bend) and the plain
    // far away are not.
    assert!(mask_at(&m, 0.0, 0.0) > 0.9, "{}", mask_at(&m, 0.0, 0.0));
    assert!(mask_at(&m, 1200.0, 0.0) < 0.05);
    assert!(mask_at(&m, -1200.0, 0.0) < 0.05);
    // A crest (the valley upside down) is no valley.
    let m = feature_mask(
        Params::new()
            .with("mode", e("valley"))
            .with("radius", f(100.0)),
        r,
        |x, y| -v_valley(x, y),
        None,
    );
    assert!(m.data().iter().all(|&v| v < 1e-3));
    // Steep walls: the same valley 5 times deeper is too steep for the default 25 degrees.
    let m = feature_mask(
        Params::new()
            .with("mode", e("valley"))
            .with("radius", f(100.0)),
        r,
        |x, y| 5.0 * v_valley(x, y),
        None,
    );
    assert!(mask_at(&m, 600.0, 0.0) < 1e-3);
    assert!(mask_at(&m, 0.0, 0.0) > 0.9);
}

#[test]
fn soil_on_the_floor_and_rock_on_the_crest_and_steep_walls() {
    let r = Region::on_grid(10.0, -150, -10, 300, 20);
    let soil = |z: &dyn Fn(f64, f64) -> f64| {
        let set = Params::new()
            .with("mode", e("soil_and_rock"))
            .with("radius", f(100.0))
            .with("scales", ParamValue::Int(2));
        feature_mask(set, r, z, None)
    };
    let m = soil(&v_valley);
    assert!(mask_at(&m, 0.0, 0.0) > 0.99, "floor");
    assert!(mask_at(&m, 900.0, 0.0) > 0.99, "gentle straight wall");
    let m = soil(&|x, y| -v_valley(x, y));
    assert!(mask_at(&m, 0.0, 0.0) < 0.01, "crest");
    let m = soil(&|x, y| 5.0 * v_valley(x, y));
    assert!(mask_at(&m, 900.0, 0.0) < 0.01, "steep wall");
}

#[test]
fn facing_slope_on_a_cone() {
    // A cone of 1000 m around the world centre: its flanks face away from the centre.
    let world = WorldInfo::default();
    let c = (world.rect.min + world.rect.max) * 0.5;
    let cone = |x: f64, y: f64| 1000.0 - 0.3 * (c - DVec2::new(x, y)).length();
    let r = Region::on_grid(
        20.0,
        (c.x / 20.0) as i64 - 100,
        (c.y / 20.0) as i64 - 100,
        200,
        200,
    );
    let facing = |away: bool, point: [f64; 2]| {
        let set = Params::new()
            .with("mode", e("facing_slope"))
            .with("radius", f(40.0))
            .with("away", ParamValue::Bool(away))
            .with("point", ParamValue::Vec2(point));
        feature_mask(set, r, cone, None)
    };
    let away = facing(true, [0.5, 0.5]);
    let toward = facing(false, [0.5, 0.5]);
    for (dx, dy) in [(1000.0, 0.0), (-700.0, 700.0), (0.0, -1500.0)] {
        assert!(mask_at(&away, c.x + dx, c.y + dy) > 0.99);
        assert!(mask_at(&toward, c.x + dx, c.y + dy) < 1e-3);
    }
    // A point far to the east: the eastern flank faces it, the western faces away.
    let east = facing(false, [1.0, 0.5]);
    assert!(mask_at(&east, c.x + 1000.0, c.y) > 0.99);
    assert!(mask_at(&east, c.x - 1000.0, c.y) < 1e-3);
    // The northern and southern flanks face across: about half.
    let side = mask_at(&east, c.x, c.y + 1000.0);
    assert!(side < 0.2, "{side}");
}

#[test]
fn seam_marks_where_two_heights_meet() {
    // Two planes crossing along x = 0: a rises 0.1 m per metre, b is flat at 0.
    let r = Region::on_grid(10.0, -50, -5, 100, 10);
    let set = Params::new()
        .with("mode", e("seam"))
        .with("tolerance", f(20.0));
    let m = feature_mask(set.clone(), r, |x, _| 0.1 * x, Some(&|_, _| 0.0));
    assert!(mask_at(&m, 5.0, 0.0) > 0.99);
    assert_eq!(mask_at(&m, 300.0, 0.0), 0.0);
    assert_eq!(mask_at(&m, -300.0, 0.0), 0.0);
    assert!((mask_at(&m, 105.0, 0.0) - 0.5).abs() < 0.05);
    // Without Height B nothing is selected.
    let m = feature_mask(set, r, |x, _| 0.1 * x, None);
    assert!(m.data().iter().all(|&v| v == 0.0));
}

/// Rules 1-11 for the nodes HR13 added or changed (Feature Select, Curvature), in the tier of
/// `TERRANE_TIER` (ignored: the pack's `check_pack_conformance` covers the quick tier):
/// `TERRANE_TIER=full cargo test -p terrane-pack-datamaps --test metrics -- --ignored hr13_conformance`.
#[test]
#[ignore = "conformance of the HR13 nodes; see the doc comment"]
fn hr13_conformance() {
    use terrane_pack_datamaps::curvature::Curvature;
    use terrane_pack_datamaps::feature_select::FeatureSelect;
    let report = terrane_testkit::conformance::check_pack(
        |r| {
            r.add(FeatureSelect);
            r.add(Curvature);
        },
        terrane_testkit::cfg::Tier::from_env(),
    );
    for n in &report.nodes {
        for a in &n.accuracy {
            println!(
                "{} accuracy (3b vs full resolution): port {} context {} rel rms {:.5} rel max {:.5}",
                n.type_id, a.port, a.context_res, a.rel_rms, a.rel_max
            );
        }
    }
    report.assert_ok();
}

// ---------------------------------------------------------------------------------------------
// HR13: Feature Select on the fixture terrain (coherence and goldens)
// ---------------------------------------------------------------------------------------------

/// One setting per mode, as shown in the goldens: (name, params).
fn feature_cases() -> Vec<(&'static str, Params)> {
    let mode = |m: &str| Params::new().with("mode", e(m));
    vec![
        ("valley", mode("valley")),
        (
            "blob",
            mode("blob")
                .with("radius", f(300.0))
                .with("threshold", f(0.3)),
        ),
        (
            "facing_slope",
            mode("facing_slope")
                .with("radius", f(100.0))
                .with("point", ParamValue::Vec2([0.3, 0.6])),
        ),
        ("seam", mode("seam").with("tolerance", f(200.0))),
        (
            "soil_and_rock",
            mode("soil_and_rock").with("radius", f(200.0)),
        ),
    ]
}

/// The Feature Select mask of `set` on the default world at `res` px: Height and Height B (for
/// Seam) are two testkit `Rolling` terrains (band-limited, so rule 4 is meaningful).
fn feature_on_world(set: &Params, res: u32) -> Field {
    use terrane_pack_datamaps::feature_select::{self, FeatureSelect};
    use terrane_testkit::fixtures::{Terrain, terrain};
    let world = WorldInfo::default();
    let r = world.grid_region(res);
    let p = Params::normalize(feature_select::SPEC.params, set).unwrap();
    let halo = (FeatureSelect.halo_m(&p, r.px, "height") / r.px).ceil() as u32;
    let mut b = MemBackend::new(&feature_select::SPEC, r)
        .with_params(&p)
        .unwrap()
        .input(
            "height",
            terrain(Terrain::Rolling, 7, &world, r.expand_px(halo)),
        )
        .input("b", terrain(Terrain::Rolling, 3, &world, r));
    b.run(&FeatureSelect).unwrap();
    b.output_field("mask").unwrap().as_ref().clone()
}

/// Rule 4 for every mode (the harness checks the default mode only): the 256 px mask against
/// the 512 px mask box-filtered to 256 px, RMS within 0.02 of the mask range.
#[test]
fn feature_masks_agree_across_resolutions() {
    use terrane_testkit::metrics::{box_down, field_diff};
    let mut worst = Vec::new();
    for (name, set) in feature_cases() {
        let lo = feature_on_world(&set, 256);
        let hi = box_down(&feature_on_world(&set, 512), 2).unwrap();
        let d = field_diff(&lo, &hi).unwrap();
        let rms = d.rms; // the mask range is 0..1
        println!("Feature Select {name}: rms 256 vs 512 px {rms:.4}");
        worst.push((name, rms));
    }
    for (name, rms) in worst {
        assert!(rms <= 0.02, "{name}: {rms}");
    }
}

/// Goldens at 256 px (64 m) of every mode, with hillshades and false colours.
#[test]
fn goldens_of_feature_select() {
    for (name, set) in feature_cases() {
        let mask = feature_on_world(&set, 256);
        assert!(mask.all_finite(), "{name}");
        let (lo, hi) = mask.min_max(0).unwrap();
        assert!(hi > lo, "{name} is constant");
        check_golden(&format!("feature_select_{name}"), "mask", &mask);
    }
}

// ---------------------------------------------------------------------------------------------
// HR13: the CLI fixture
// ---------------------------------------------------------------------------------------------

fn hr13_project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m25/HR13.terrane")
}

/// The HR13 fixture: the terrain of the HR6 fixture ("Terrain" = "Mountains" + "Hills") and
/// every Feature Select mode on it, plus Curvature with one and three scales. Labels:
/// "Valleys", "Hills Blobs" (Blob, 400 m), "Pits" (Blob, dark), "Island Flanks" (Facing
/// slope, away from the centre), "Seam" (where the Terrain meets "Plateau", a constant
/// 1500 m: the seam of a max blend of the two), "Soil and Rock", "Curvature" (one scale,
/// default) and "Curvature 3 Scales".
pub fn hr13_project() -> Project {
    let mut p = project();
    p.name = "HR13 feature select and multi-scale curvature".into();
    let terrain = by_label(&p, "Terrain");
    let g = &mut p.graph;
    let x = 960.0;
    let plateau = node(
        g,
        "basic.constant",
        "Plateau",
        [720.0, 720.0],
        &[("height", f(1500.0))],
    );
    let nodes = [
        (
            "Valleys",
            "datamaps.feature_select",
            vec![("mode", e("valley")), ("radius", f(150.0))],
        ),
        (
            "Hills Blobs",
            "datamaps.feature_select",
            vec![
                ("mode", e("blob")),
                ("radius", f(400.0)),
                ("threshold", f(0.2)),
            ],
        ),
        (
            "Pits",
            "datamaps.feature_select",
            vec![
                ("mode", e("blob")),
                ("radius", f(250.0)),
                ("threshold", f(0.2)),
                ("dark", ParamValue::Bool(true)),
            ],
        ),
        (
            "Island Flanks",
            "datamaps.feature_select",
            vec![
                ("mode", e("facing_slope")),
                ("radius", f(100.0)),
                ("away", ParamValue::Bool(true)),
            ],
        ),
        (
            "Seam",
            "datamaps.feature_select",
            vec![("mode", e("seam")), ("tolerance", f(60.0))],
        ),
        (
            "Soil and Rock",
            "datamaps.feature_select",
            vec![
                ("mode", e("soil_and_rock")),
                ("radius", f(100.0)),
                ("max_slope", f(35.0)),
            ],
        ),
        ("Curvature", "datamaps.curvature", vec![]),
        (
            "Curvature 3 Scales",
            "datamaps.curvature",
            vec![("scales", ParamValue::Int(3))],
        ),
    ];
    for (i, (label, type_id, set)) in nodes.into_iter().enumerate() {
        let id = node(g, type_id, label, [x, 120.0 * i as f32], &set);
        wire(g, terrain, "height", id, "height");
        if label == "Seam" {
            wire(g, plateau, "height", id, "b");
        }
    }
    p
}

/// The CLI fixture `tests/fixtures/m25/HR13.terrane` is the graph of [`hr13_project`]
/// (`TERRANE_BLESS=1` writes it), and it passes the graph check.
#[test]
fn hr13_fixture_project_is_the_code_graph() {
    let path = hr13_project_path();
    let built = hr13_project();
    if bless_requested() {
        built.save(&path).unwrap();
    }
    let loaded = Project::load(&path)
        .unwrap_or_else(|err| panic!("{}: {err} (TERRANE_BLESS=1 writes it)", path.display()));
    assert_eq!(
        loaded.project.graph, built.graph,
        "the file differs from the built project"
    );
    let issues = loaded.project.graph.check(&registry());
    assert!(issues.is_empty(), "{issues:?}");
}

/// Speed of Feature Select (every mode, defaults) and Curvature (1 and 3 scales) for the cost
/// table of docs/nodes/datamaps.md: 1024 px of 16 m, one thread.
#[test]
#[ignore = "speed table; run with --ignored --nocapture"]
fn hr13_speed_table() {
    use terrane_pack_datamaps::curvature::{self, Curvature};
    use terrane_pack_datamaps::feature_select::{self, FeatureSelect};
    let pool = terrane_core::eval::threads::EvalPool::new("speed", 1, 0).unwrap();
    pool.install(|| {
        for (mode, _) in feature_select::MODES {
            let p = Params::normalize(
                feature_select::SPEC.params,
                &Params::new().with("mode", e(mode)),
            )
            .unwrap();
            let halo = feature_select::Settings::from_params(&p)
                .unwrap()
                .halo_px(16.0);
            let ns = ns_per_px(&FeatureSelect, &feature_select::SPEC, &p, halo);
            println!("Feature Select {mode} (defaults): {ns:.0} ns/px");
        }
        for scales in [1, 3, 4] {
            let p = Params::normalize(
                curvature::SPEC.params,
                &Params::new().with("scales", ParamValue::Int(scales)),
            )
            .unwrap();
            let halo = (Curvature.halo_m(&p, 16.0, "height") / 16.0).ceil() as u32;
            let ns = ns_per_px(&Curvature, &curvature::SPEC, &p, halo);
            println!("Curvature scales {scales} (scale 50 m): {ns:.0} ns/px");
        }
    });
}
