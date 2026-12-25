//! The climate nodes through the evaluation engine, on a 400 km island:
//! - a tiled build (tiles of 256 px at an odd world offset) gives the same bits as the direct
//!   result, for every output: no seams;
//! - 1, 2, 4 and 7 threads give the same bits (plan 2.3 rule 2, 2.9);
//! - the climate makes sense: a west wind rains on the west side of the island and leaves a
//!   drier east side; the mountain tops are colder than the coast; the weather of one moment
//!   has a pressure near 1013 hPa.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::DVec2;
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::region::{DRect, Region};
use terrane_core::registry::Registry;

/// World side, metres.
const SIDE_M: f64 = 409_600.0;
/// Simulation (context) resolution of the tests.
const CTX: u32 = 256;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_landform::register(&mut r);
    terrane_nodes_climate::register(&mut r);
    Arc::new(r)
}

/// A 260 km island with a 2600 m spine in a 400 km world, and the node `type_id` on it.
fn graph(type_id: &str, set: &[(&str, ParamValue)]) -> (Project, NodeId) {
    let mut p = Project::new("N21b node checks");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(SIDE_M));
    p.world.height_range = (-2000.0, 3000.0);
    let mut isle = NodeDoc::new("landform.landform");
    for (k, v) in [
        ("kind", ParamValue::Enum("isle".into())),
        ("size", ParamValue::Float(260_000.0)),
        ("height", ParamValue::Float(2600.0)),
        ("base_level", ParamValue::Float(-1500.0)),
        ("seed", ParamValue::Seed(6)),
    ] {
        isle.params.set(k, v);
    }
    let src = p.graph.add_node(isle);
    let mut n = NodeDoc::new(type_id);
    for (k, v) in set {
        n.params.set(*k, v.clone());
    }
    let node = p.graph.add_node(n);
    p.graph
        .connect(Edge {
            from: PortRef::new(src, "height"),
            to: PortRef::new(node, "height"),
            slot: 0,
        })
        .unwrap();
    (p, node)
}

fn opts(doc: &Project, threads: Option<u32>) -> EvalOpts {
    EvalOpts {
        world: doc.world.clone(),
        threads,
        ..EvalOpts::build(CTX)
    }
}

fn field(d: Data) -> Field {
    match d {
        Data::Field(f) => (*f).clone(),
        other => panic!("not a field: {other:?}"),
    }
}

fn direct(
    engine: &Engine,
    doc: &Project,
    id: NodeId,
    port: &str,
    r: Region,
    threads: Option<u32>,
) -> Field {
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let o = opts(doc, threads);
    field(
        engine
            .evaluate(&snap, &PortRef::new(id, port), r, &o, &CancelToken::new())
            .unwrap_or_else(|e| panic!("{port}: {e:?}")),
    )
}

fn tiled_of(exec: &ParallelExecutor, doc: &Project, id: NodeId, port: &str, r: Region) -> Field {
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let topts = TiledOpts {
        tile_px: 256,
        force: true,
        ..TiledOpts::default()
    };
    let out = tiled::evaluate(
        exec,
        &snap,
        &PortRef::new(id, port),
        r,
        &opts(doc, None),
        &topts,
        &CancelToken::new(),
    );
    assert!(out.report.warnings.is_empty(), "{:?}", out.report.warnings);
    field(out.result.unwrap())
}

const CLIMATE_OUTPUTS: [&str; 10] = [
    "rainfall",
    "snowfall",
    "temperature",
    "wind_speed",
    "wind_direction",
    "humidity",
    "cloud_cover",
    "rain_mask",
    "snowfall_mask",
    "map",
];

/// Mean of `f` over the pixels where `keep(x, y)`.
fn mean_where(f: &Field, keep: impl Fn(u32, u32) -> bool) -> f64 {
    let (mut s, mut n) = (0.0, 0u32);
    for y in 0..f.h() {
        for x in 0..f.w() {
            if keep(x, y) {
                s += f64::from(f.get(x, y, 0).unwrap());
                n += 1;
            }
        }
    }
    s / f64::from(n.max(1))
}

#[test]
fn climate_tiles_have_no_seams_and_the_climate_makes_sense() {
    let set = [
        ("wind", ParamValue::Enum("set".into())),
        ("wind_from", ParamValue::Angle(270.0)),
        ("latitude", ParamValue::Float(45.0)),
    ];
    let (doc, id) = graph("climate.climate", &set);
    let engine = Arc::new(Engine::new(registry(), Budget::new(2 << 30)));
    let exec = ParallelExecutor::new(engine.clone());
    // 1000 px with an odd world offset, so tiles of 256 px cut it at odd places
    let r = Region::on_grid(SIDE_M / 1024.0, 7, 9, 1000, 1000);
    for port in CLIMATE_OUTPUTS {
        let whole = direct(&engine, &doc, id, port, r, None);
        assert!(whole.all_finite(), "{port}");
        let tiles = tiled_of(&exec, &doc, id, port, r);
        assert!(whole.bits_eq(&tiles), "{port}: the tiled result differs");
    }
    // A west wind: the west half of the island is wetter than the east half. The effect is
    // small on a round island at grid 100 (measured: about 10 %), so the test asks for 5 %.
    let height = direct(&engine, &doc, NodeId(0), "height", r, None);
    let rain = direct(&engine, &doc, id, "rain_mask", r, None);
    let land = |x: u32, y: u32| height.get(x, y, 0).unwrap() > 50.0;
    let west = mean_where(&rain, |x, y| land(x, y) && x < 500);
    let east = mean_where(&rain, |x, y| land(x, y) && x >= 500);
    assert!(west > 1.05 * east, "west {west} east {east}");
    // Mountains are colder than the coast.
    let t = direct(&engine, &doc, id, "temperature", r, None);
    let high = mean_where(&t, |x, y| height.get(x, y, 0).unwrap() > 1800.0);
    let coast = mean_where(&t, |x, y| {
        (5.0..300.0).contains(&height.get(x, y, 0).unwrap())
    });
    assert!(high + 4.0 < coast, "high {high} coast {coast}");
}

#[test]
fn climate_has_the_same_bits_at_1_2_4_and_7_threads() {
    let (doc, id) = graph(
        "climate.climate",
        &[("season", ParamValue::Enum("winter".into()))],
    );
    let r = Region::on_grid(SIDE_M / 256.0, 0, 0, 256, 256);
    let run = |threads: u32| {
        // a new engine each time, so the year runs again on that many threads
        let engine = Engine::new(registry(), Budget::new(2 << 30));
        ["rainfall", "temperature", "wind_direction", "map"]
            .map(|p| direct(&engine, &doc, id, p, r, Some(threads)))
    };
    let one = run(1);
    for threads in [2, 4, 7] {
        let other = run(threads);
        for (a, b) in one.iter().zip(&other) {
            assert!(a.bits_eq(b), "{threads} threads");
        }
    }
}

#[test]
fn weather_state_is_seam_free_thread_free_and_plausible() {
    let (doc, id) = graph("climate.weather_state", &[("seed", ParamValue::Seed(3))]);
    let engine = Arc::new(Engine::new(registry(), Budget::new(2 << 30)));
    let exec = ParallelExecutor::new(engine.clone());
    let r = Region::on_grid(SIDE_M / 512.0, 3, 5, 500, 500);
    for port in [
        "temperature",
        "precipitation",
        "wind_speed",
        "wind_direction",
        "humidity",
        "cloud_cover",
        "pressure",
        "snow_water",
        "map",
    ] {
        let whole = direct(&engine, &doc, id, port, r, None);
        assert!(whole.all_finite(), "{port}");
        assert!(whole.bits_eq(&tiled_of(&exec, &doc, id, port, r)), "{port}");
    }
    let p = direct(&engine, &doc, id, "pressure", r, None);
    let (lo, hi) = p.min_max(0).unwrap();
    assert!(lo > 950.0 && hi < 1060.0, "pressure {lo}..{hi}");
    let small = Region::on_grid(SIDE_M / 128.0, 0, 0, 128, 128);
    let at = |threads| {
        let e = Engine::new(registry(), Budget::new(1 << 30));
        direct(&e, &doc, id, "temperature", small, Some(threads))
    };
    let one = at(1);
    for threads in [2, 4, 7] {
        assert!(one.bits_eq(&at(threads)), "{threads} threads");
    }
}

#[test]
fn a_small_world_gives_the_200_km_notice() {
    let (mut doc, id) = graph("climate.weather_state", &[]);
    doc.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(16_384.0));
    let engine = Engine::new(registry(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let r = Region::on_grid(16_384.0 / 64.0, 0, 0, 64, 64);
    let out = engine.evaluate_full(
        &snap,
        &PortRef::new(id, "temperature"),
        r,
        &opts(&doc, None),
        &CancelToken::new(),
    );
    let warnings = format!("{:?}", out.report.warnings);
    assert!(warnings.contains("200 km"), "{warnings}");
}

/// A small world with rough, steep terrain is read as a 200 km map (verify of M5): the model
/// is made for maps of 200 to 5000 km, and on cells of 20 m the slope terms ran away (a yearly
/// mean of 33.6 degC at 45N on this 2 km world, 23.6 degC on the default 16.4 km world).
#[test]
fn a_small_rough_world_keeps_a_plausible_climate() {
    let side = 2_000.0;
    let (mut doc, id) = graph(
        "climate.climate",
        &[("season", ParamValue::Enum("year".into()))],
    );
    doc.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(side));
    for (k, v) in [
        ("kind", ParamValue::Enum("plate_field".into())),
        ("roughness", ParamValue::Float(1.0)),
        ("size", ParamValue::Float(side * 0.4)),
        ("base_level", ParamValue::Float(-300.0)),
    ] {
        doc.graph.set_param(NodeId(0), k, Some(v)).unwrap();
    }
    let engine = Engine::new(registry(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let r = Region::on_grid(side / 128.0, 0, 0, 128, 128);
    let out = engine.evaluate_full(
        &snap,
        &PortRef::new(id, "temperature"),
        r,
        &opts(&doc, None),
        &CancelToken::new(),
    );
    let warnings = format!("{:?}", out.report.warnings);
    assert!(warnings.contains("200 km wide"), "{warnings}");
    let t = field(out.result.unwrap());
    let (lo, hi) = t.min_max(0).unwrap();
    // 45N, sea level: about 10 degC in the yearly mean; the mountains are colder
    assert!(
        lo > -15.0 && hi < 16.0,
        "yearly mean temperature {lo}..{hi} degC"
    );
}
