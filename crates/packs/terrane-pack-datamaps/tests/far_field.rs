//! N16 definition of done: Occlusion and Sun Shadow (and Sun Exposure) pass rule 3b within 4/255
//! in the set-up the app really uses, and report the full-resolution accuracy.
//!
//! The conformance harness (`check_pack`) runs rule 3b with the halo cap lowered to 32 px, so the
//! scans also go through the evaluator's halo fallback. This test adds the set-up of a real build:
//! the default halo cap (512 px, so the full 256 px halo is used), a mountain terrain from the
//! fixture project, 1024 x 1024 pixels of 16 m (the 16 km world; the 256 px halo is 4 km), an
//! occlusion radius of 6 km and a sun at 8 degrees (shadows up to about 18 km long), and the
//! context field at 1024 / 4 = 256 and 1024 / 16 = 64. For each context resolution it evaluates the whole request
//! and the 3 x 3 tile layout at odd offsets (testkit `tile_layout`) through the engine, checks
//! tiles against whole within 4/255, and prints the difference of the whole result to the
//! full-resolution result (context = request resolution).
//!
//! ```sh
//! cargo test -p terrane-pack-datamaps --test far_field -- --nocapture
//! ```

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::FAR_FIELD_TILE_TOL;
use terrane_core::params::ParamValue;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_testkit::cfg::tile_layout;
use terrane_testkit::metrics::field_diff;

const RES: u32 = 1024;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_datamaps::register(&mut r);
    Arc::new(r)
}

fn add(g: &mut GraphDoc, type_id: &str, set: &[(&str, ParamValue)]) -> NodeId {
    let mut n = NodeDoc::new(type_id);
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

/// Mountains + hills (as in the fixture) and the three far-field nodes.
fn graph() -> (GraphDoc, Vec<(&'static str, NodeId, &'static str)>) {
    let mut g = GraphDoc::new();
    let m = add(
        &mut g,
        "basic.noise",
        &[
            ("kind", ParamValue::Enum("ridged".into())),
            ("seed", ParamValue::Seed(23)),
            ("period", ParamValue::Float(7000.0)),
            ("warp", ParamValue::Float(800.0)),
            ("amplitude", ParamValue::Float(2200.0)),
            ("base", ParamValue::Float(300.0)),
        ],
    );
    let h = add(
        &mut g,
        "basic.noise",
        &[
            ("seed", ParamValue::Seed(5)),
            ("period", ParamValue::Float(2500.0)),
            ("amplitude", ParamValue::Float(260.0)),
        ],
    );
    let t = add(
        &mut g,
        "basic.field_math",
        &[("operation", ParamValue::Enum("add".into()))],
    );
    wire(&mut g, m, "height", t, "a");
    wire(&mut g, h, "height", t, "b");
    let occ = add(
        &mut g,
        "datamaps.occlusion",
        &[("radius", ParamValue::Float(6000.0))],
    );
    let sh = add(
        &mut g,
        "datamaps.sun_shadow",
        &[
            ("azimuth", ParamValue::Angle(285.0)),
            ("elevation", ParamValue::Float(8.0)),
        ],
    );
    let ex = add(
        &mut g,
        "datamaps.sun_exposure",
        &[("samples", ParamValue::Int(8))],
    );
    for n in [occ, sh, ex] {
        wire(&mut g, t, "height", n, "height");
    }
    (
        g,
        vec![
            ("Occlusion", occ, "mask"),
            ("Sun Shadow", sh, "mask"),
            ("Sun Exposure", ex, "mask"),
        ],
    )
}

fn eval(e: &Engine, s: &GraphSnapshot, id: NodeId, port: &str, r: Region, ctx: u32) -> Field {
    let opts = EvalOpts {
        world: WorldInfo::default(),
        ..EvalOpts::build(ctx)
    };
    let d = e
        .evaluate(s, &PortRef::new(id, port), r, &opts, &CancelToken::new())
        .unwrap();
    d.as_field().unwrap().as_ref().clone()
}

#[test]
fn far_field_tiles_within_bound_and_accuracy_reported() {
    let (g, nodes) = graph();
    let engine = Engine::new(registry(), Budget::new(3 << 30));
    let snap = GraphSnapshot::new(g, 0);
    let world = WorldInfo::default();
    let region = world.grid_region(RES);
    let tiles = tile_layout(&region);
    assert_eq!(tiles.len(), 9);
    for (name, id, port) in nodes {
        let full = eval(&engine, &snap, id, port, region, RES);
        for ctx in [RES / 4, RES / 16] {
            let whole = eval(&engine, &snap, id, port, region, ctx);
            let mut tiled = Field::new(whole.kind, region);
            for t in &tiles {
                tiled
                    .paste(&eval(&engine, &snap, id, port, *t, ctx))
                    .unwrap();
            }
            let d = field_diff(&whole, &tiled).unwrap();
            let a = field_diff(&full, &whole).unwrap();
            println!(
                "{name} context {ctx}: tiles vs whole max {:.2e}; whole vs full resolution rms {:.4} max {:.4}",
                d.max_abs, a.rms, a.max_abs
            );
            assert!(
                d.max_abs <= FAR_FIELD_TILE_TOL as f64,
                "{name} context {ctx}: tiles differ by {}",
                d.max_abs
            );
            assert_eq!(d.nonfinite_mismatch, 0);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// HR5: Coastal Fetch
// ---------------------------------------------------------------------------------------------

/// An archipelago: rolling noise around a base below sea level (0 m), so islands, bays and
/// straits share the map, and Coastal Fetch on it (no wind and a west wind). Also the terrain
/// of the CLI fixture `tests/fixtures/m25/HR5.terrane`.
fn coast_graph() -> (GraphDoc, NodeId, Vec<(&'static str, NodeId)>) {
    let mut g = GraphDoc::new();
    let coast = add(
        &mut g,
        "basic.noise",
        &[
            ("seed", ParamValue::Seed(11)),
            ("period", ParamValue::Float(5000.0)),
            ("warp", ParamValue::Float(900.0)),
            ("amplitude", ParamValue::Float(600.0)),
            ("base", ParamValue::Float(-340.0)),
        ],
    );
    let all = add(
        &mut g,
        "datamaps.coastal_fetch",
        &[("max_fetch", ParamValue::Float(12_000.0))],
    );
    let west = add(
        &mut g,
        "datamaps.coastal_fetch",
        &[
            ("max_fetch", ParamValue::Float(12_000.0)),
            ("use_wind", ParamValue::Bool(true)),
            ("wind_from", ParamValue::Angle(270.0)),
        ],
    );
    for n in [all, west] {
        wire(&mut g, coast, "height", n, "height");
    }
    (
        g,
        coast,
        vec![("Coastal Fetch", all), ("Coastal Fetch west wind", west)],
    )
}

/// HR5 definition of done: tiles equal the whole request within the far-field bound (both
/// outputs; the fetch measured against the maximum fetch), at two context resolutions, on a
/// 16 km archipelago of 1024 px (16 m pixels; the 12 km maximum fetch is far beyond the 256 px
/// halo, so the coarse field carries the long rays). Prints the difference to the
/// full-resolution result.
#[test]
fn coastal_fetch_tiles_within_bound_and_accuracy_reported() {
    let (g, _, nodes) = coast_graph();
    let engine = Engine::new(registry(), Budget::new(3 << 30));
    let snap = GraphSnapshot::new(g, 0);
    let region = WorldInfo::default().grid_region(RES);
    let tiles = tile_layout(&region);
    for (name, id) in nodes {
        for (port, scale) in [("exposure", 1.0), ("fetch", 12_000.0)] {
            let full = eval(&engine, &snap, id, port, region, RES);
            for ctx in [RES / 4, RES / 16] {
                let whole = eval(&engine, &snap, id, port, region, ctx);
                let mut tiled = Field::new(whole.kind, region);
                for t in &tiles {
                    tiled
                        .paste(&eval(&engine, &snap, id, port, *t, ctx))
                        .unwrap();
                }
                let d = field_diff(&whole, &tiled).unwrap();
                let a = field_diff(&full, &whole).unwrap();
                println!(
                    "{name} {port} context {ctx}: tiles vs whole max {:.2e}; whole vs full resolution rms {:.4} max {:.4} (of {scale})",
                    d.max_abs, a.rms, a.max_abs
                );
                assert!(
                    d.max_abs / scale <= FAR_FIELD_TILE_TOL as f64,
                    "{name} {port} context {ctx}: tiles differ by {}",
                    d.max_abs
                );
                assert_eq!(d.nonfinite_mismatch, 0);
            }
        }
    }
}

/// The conformance harness on Coastal Fetch alone (the pack test `check_pack_conformance` runs
/// it with every node): `cargo test -p terrane-pack-datamaps --test far_field -- --ignored
/// coastal_fetch_conformance --nocapture`.
#[test]
#[ignore = "part of check_pack_conformance; run alone when working on Coastal Fetch"]
fn coastal_fetch_conformance() {
    let report = terrane_testkit::conformance::check_node(
        Arc::new(terrane_pack_datamaps::coastal_fetch::CoastalFetch),
        terrane_testkit::cfg::Tier::from_env(),
    );
    for a in &report.accuracy {
        println!(
            "accuracy (3b vs full resolution): port {} context {} rel rms {:.5} rel max {:.5}",
            a.port, a.context_res, a.rel_rms, a.rel_max
        );
    }
    println!("{}", report.summary());
    assert!(report.is_ok());
}

/// Speed of Coastal Fetch (HR5), for the docs page: 1024 x 1024 pixels of 16 m through
/// `MemBackend`, the whole-world context field at 1024, best of 3, at 1 and 4 threads, on a
/// coast with about half water. Timings, not checks:
/// `cargo test -p terrane-pack-datamaps --test far_field -- --ignored coastal_fetch_speed --nocapture`.
#[test]
#[ignore = "timings, not checks"]
fn coastal_fetch_speed() {
    use std::time::Instant;
    use terrane_core::ctx::MemBackend;
    use terrane_core::eval::threads::EvalPool;
    use terrane_core::field::FieldKind;
    use terrane_core::node::Node;
    use terrane_core::ops::fmath;
    use terrane_core::params::Params;
    use terrane_pack_datamaps::coastal_fetch::CoastalFetch;
    const PX: f64 = 16.0;
    const N: u32 = 1024;
    let coast = |x: f64, y: f64| -> f32 {
        let mut h = -60.0;
        for (k, (l, a)) in [(6000.0, 600.0), (2900.0, 300.0), (1300.0, 140.0)]
            .iter()
            .enumerate()
        {
            let t = std::f64::consts::TAU / l;
            let c = k as f64 * 0.7;
            h += a * fmath::sin64(x * t + c) * fmath::cos64(y * t * 0.9 - c);
        }
        h as f32
    };
    let field = |r: Region| {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            coast(p.x, p.y)
        })
    };
    let node = CoastalFetch;
    let r = Region::on_grid(PX, 0, 0, N, N);
    let ctx = field(Region::on_grid(PX, -51, -51, N + 102, N + 102));
    let water = ctx.data().iter().filter(|v| **v < 0.0).count() as f64 / ctx.data().len() as f64;
    println!("water fraction {water:.2}");
    let defaults = Params::defaults(node.spec().params);
    let cases = [
        ("default (16 directions, 10 km)", defaults.clone()),
        (
            "8 directions",
            defaults.clone().with("directions", ParamValue::Int(8)),
        ),
        (
            "32 directions",
            defaults.clone().with("directions", ParamValue::Int(32)),
        ),
        (
            "wind (16 directions)",
            defaults.clone().with("use_wind", ParamValue::Bool(true)),
        ),
        (
            "max fetch 2 km",
            defaults
                .clone()
                .with("max_fetch", ParamValue::Float(2000.0)),
        ),
    ];
    for (name, p) in cases {
        let halo = (node.halo_m(&p, PX, "height") / PX).ceil() as u32;
        let h = field(r.expand_px(halo));
        for threads in [1, 4] {
            let pool = EvalPool::new("speed", threads, 0).unwrap();
            let mut best = f64::MAX;
            for _ in 0..3 {
                let mut b = MemBackend::new(node.spec(), r)
                    .with_params(&p)
                    .unwrap()
                    .input("height", h.clone())
                    .coarse_input("height", ctx.clone());
                let t = Instant::now();
                pool.install(|| b.run(&node).unwrap());
                best = best.min(t.elapsed().as_secs_f64());
            }
            println!(
                "Coastal Fetch {name}, {threads} thread(s): {:.0} ns/px",
                best * 1e9 / (N as f64 * N as f64)
            );
        }
    }
}

/// The CLI fixture `tests/fixtures/m25/HR5.terrane` (the archipelago of [`coast_graph`] as
/// "Coast", "Coastal Fetch" and "West Wind Fetch") loads, passes `GraphDoc::check`, and both
/// outputs of both fetch nodes evaluate at 128 px: finite, exposure in 0..1, not constant.
#[test]
fn hr5_fixture_project_evaluates() {
    use terrane_core::field::FieldKind;
    use terrane_core::project::format::Project;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/m25/HR5.terrane");
    let doc = Project::load(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .project;
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg, Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let region = doc.world.grid_region(128);
    let mut checked = 0;
    for (id, n) in &doc.graph.nodes {
        if n.type_id != "datamaps.coastal_fetch" {
            continue;
        }
        for port in ["fetch", "exposure"] {
            let f = eval(&engine, &snap, *id, port, region, 128);
            assert!(f.all_finite(), "{:?} {port}", n.label);
            let (lo, hi) = f.min_max(0).unwrap();
            assert!(hi > lo, "{:?} {port} is constant", n.label);
            if f.kind == FieldKind::Mask {
                assert!(lo >= 0.0 && hi <= 1.0, "{:?} {port}: {lo}..{hi}", n.label);
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 4);
}

/// Height the fetch range is shown at in the golden hillshades: the field is scaled to 0..1 of
/// its range, then raised to this many metres (as the goldens of `tests/metrics.rs`).
const SHADE_HEIGHT_M: f64 = 600.0;

/// Checks `f` against `golden/<dir>/<name>.tgf`, its hillshade (the field scaled to 0..1 and
/// raised to [`SHADE_HEIGHT_M`]) and its false colour image (`TERRANE_BLESS=1` rewrites them).
fn check_golden(dir: &str, name: &str, f: &Field) {
    use terrane_core::field::FieldKind;
    use terrane_testkit::golden::Golden;
    use terrane_testkit::images::{
        ShadeOpts, default_gradient, encode_png, false_color, hillshade,
    };
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let (lo, hi) = f.min_max(0).unwrap();
    // fetch is in metres (up to 12 km): the same relative tolerance as a 0..1 field
    let tol = 2.0 / 65535.0 * (hi.abs().max(lo.abs()).max(1.0));
    golden
        .check_field(&format!("{dir}/{name}"), f, tol)
        .unwrap_or_else(|err| panic!("{err}"));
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

/// HR5 goldens at 256 px on the default 16 km world (62.5 m pixels, context at the request
/// resolution): the archipelago itself (`coastal_fetch_coast/height`, so the fetch can be read
/// against the coastline), and `fetch` and `exposure` of Coastal Fetch without wind
/// (`coastal_fetch_all`) and with a west wind (`coastal_fetch_west_wind`).
/// `TERRANE_BLESS=1 cargo test -p terrane-pack-datamaps --test far_field coastal_fetch_goldens`
/// rewrites them.
#[test]
fn coastal_fetch_goldens() {
    let (g, coast, nodes) = coast_graph();
    let engine = Engine::new(registry(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(g, 0);
    let region = WorldInfo::default().grid_region(256);
    let height = eval(&engine, &snap, coast, "height", region, 256);
    let (lo, hi) = height.min_max(0).unwrap();
    assert!(
        lo < 0.0 && hi > 0.0,
        "the coast crosses sea level: {lo}..{hi}"
    );
    check_golden("coastal_fetch_coast", "height", &height);
    for ((_, id), dir) in nodes
        .into_iter()
        .zip(["coastal_fetch_all", "coastal_fetch_west_wind"])
    {
        for port in ["fetch", "exposure"] {
            let f = eval(&engine, &snap, id, port, region, 256);
            assert!(f.all_finite(), "{dir} {port}");
            let (lo, hi) = f.min_max(0).unwrap();
            assert!(hi > lo, "{dir} {port} is constant");
            check_golden(dir, port, &f);
        }
    }
}
