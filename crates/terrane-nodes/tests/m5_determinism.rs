//! M5 verification (lens "determinism"): the new and changed nodes of M5, through the engine,
//! with their new options on.
//!
//! - the same bits at 1, 2, 4 and 7 threads (plan 2.3 rule 2, 2.9);
//! - a tiled build (3 x 3 tiles at odd cuts, `terrane_testkit::cfg::tile_layout`) has the bits
//!   of the whole build (rule 3a), also for a region that is not aligned to the world origin;
//! - Hydraulic Erosion with Discharge and momentum at the most river rounds (the halo cap).
//!
//! The conformance harness checks rule 2 at 1 and 4 threads for every parameter set and adds
//! 2, 3 and 7 threads for set 0 only in the full tier. The new options are not in set 0 of
//! every node, so this file runs them at every thread count of the plan.
//!
//! `M5_SEAM_IMAGES=<dir>` also writes each node's whole and tiled result as a 16-bit PNG and
//! the difference, to look at the tile borders.
//!
//! The ignored test `tiled_builds_at_2048` (run with `--ignored`) makes a 2048 px build of each
//! node in the tiled mode of the engine (tiles of 256 px, as a build), checks it against the
//! direct build and writes a hillshade of the tiled build with the tile borders marked in the
//! margin (`M5_SEAM_IMAGES`).

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::sync::Arc;
use terrane_core::data::PortKind;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::threads::EvalPool;
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::region::{DRect, Region};
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_testkit::fixtures::{self, Terrain, source_type};

/// The thread counts of plan 2.9.
const THREADS: [u32; 4] = [1, 2, 4, 7];

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    fixtures::register(&mut r);
    terrane_nodes::register_all(&mut r);
    Arc::new(r)
}

fn world(side_m: f64) -> WorldInfo {
    WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::new(side_m, side_m)),
        ..WorldInfo::default()
    }
}

/// A fixture height source and the node with `set`, its `height` input wired.
fn rig(type_id: &str, terrain: Terrain, set: &[(&str, ParamValue)]) -> (GraphDoc, NodeId) {
    let mut g = GraphDoc::new();
    let mut h = NodeDoc::new(source_type(PortKind::Height));
    h.params.set("variant", ParamValue::Int(terrain.variant()));
    h.params.set("salt", ParamValue::Int(1));
    let src = g.add_node(h);
    let mut n = NodeDoc::new(type_id);
    for (k, v) in set {
        n.params.set(*k, v.clone());
    }
    let node = g.add_node(n);
    g.connect(Edge {
        from: PortRef::new(src, "out"),
        to: PortRef::new(node, "height"),
        slot: 0,
    })
    .unwrap();
    (g, node)
}

/// The field on `port` of `node` for `r`, without the cache, on the calling thread's pool.
fn eval(e: &Engine, doc: &GraphDoc, node: NodeId, port: &str, r: Region, w: &WorldInfo) -> Field {
    let opts = EvalOpts {
        world: w.clone(),
        bypass_cache: true,
        ..EvalOpts::build(1024)
    };
    let snap = GraphSnapshot::new(doc.clone(), 0);
    let d = e
        .evaluate(
            &snap,
            &PortRef::new(node, port),
            r,
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|err| panic!("`{port}`: {err:?}"));
    d.as_field().unwrap().as_ref().clone()
}

fn at_threads(threads: u32, f: impl FnOnce() -> Field + Send) -> Field {
    let pool = EvalPool::new("m5-verify", threads, 0).unwrap();
    pool.install(f)
}

/// The tiles of `tile_layout(whole)`, each evaluated alone and pasted together.
fn tiled(
    e: &Engine,
    doc: &GraphDoc,
    node: NodeId,
    port: &str,
    whole: Region,
    w: &WorldInfo,
) -> Field {
    let kind = eval(e, doc, node, port, whole, w).kind;
    let mut out = Field::new(kind, whole);
    for t in terrane_testkit::cfg::tile_layout(&whole) {
        out.paste(&eval(e, doc, node, port, t, w)).unwrap();
    }
    out
}

/// The largest difference and the count of differing pixels.
fn diff(a: &Field, b: &Field) -> (f32, usize) {
    a.data()
        .iter()
        .zip(b.data())
        .filter(|(x, y)| x.to_bits() != y.to_bits())
        .fold((0.0f32, 0usize), |(m, n), (x, y)| {
            ((x - y).abs().max(m), n + 1)
        })
}

fn write_images(name: &str, whole: &Field, parts: &Field) {
    let Some(dir) = std::env::var_os("M5_SEAM_IMAGES") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (lo, hi) = whole
        .data()
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    let span = (hi - lo).max(1e-6);
    let save = |f: &Field, file: &str, map: &dyn Fn(f32, f32) -> f32| {
        let (w, h) = (f.region.w, f.region.h);
        let mut img = image::ImageBuffer::<image::Luma<u16>, Vec<u16>>::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = map(f.get(x, y, 0).unwrap(), whole.get(x, y, 0).unwrap());
                img.put_pixel(
                    x,
                    h - 1 - y,
                    image::Luma([(v.clamp(0.0, 1.0) * 65535.0) as u16]),
                );
            }
        }
        img.save(dir.join(file)).unwrap();
    };
    save(whole, &format!("{name}-whole.png"), &|v, _| (v - lo) / span);
    save(parts, &format!("{name}-tiled.png"), &|v, _| (v - lo) / span);
    save(parts, &format!("{name}-diff.png"), &|v, w| {
        ((v - w).abs() * 1e3).min(1.0)
    });
}

/// Rules 2 and 3a for one node and output: the same bits at every thread count, and the tiles
/// of an aligned and of an offset region give the bits of the whole.
fn check(name: &str, doc: &GraphDoc, node: NodeId, port: &str, r: Region, w: &WorldInfo) {
    let e = Engine::new(registry(), Budget::new(4 << 30));
    let one = at_threads(1, || eval(&e, doc, node, port, r, w));
    assert_eq!(one.kind, FieldKind::Height, "{name}: not a height");
    for &t in &THREADS[1..] {
        let other = at_threads(t, || eval(&e, doc, node, port, r, w));
        let (m, n) = diff(&one, &other);
        assert!(
            n == 0,
            "{name}: 1 and {t} threads differ at {n} pixels (max {m:e})"
        );
    }
    let parts = at_threads(4, || tiled(&e, doc, node, port, r, w));
    write_images(name, &one, &parts);
    let (m, n) = diff(&one, &parts);
    assert!(
        n == 0,
        "{name}: tiles differ from the whole at {n} pixels (max {m:e})"
    );
    // a region away from the world origin (odd offset): the tiles are cut at other places
    let [x0, y0] = r.world_px();
    let off = Region::on_grid(r.px, x0 + 37, y0 + 21, r.w - 64, r.h - 48);
    let whole = at_threads(7, || eval(&e, doc, node, port, off, w));
    let parts = at_threads(2, || tiled(&e, doc, node, port, off, w));
    let (m, n) = diff(&whole, &parts);
    assert!(
        n == 0,
        "{name}: offset tiles differ from the whole at {n} pixels (max {m:e})"
    );
}

/// HL23: Discharge and momentum at the most river rounds (the largest halo), droplets at full
/// amount, on a final level finer than S (the tile phase with the droplets runs).
#[test]
fn hydraulic_erosion_rivers_at_the_most_rounds() {
    let w = world(4096.0);
    let max = terrane_pack_erosion::hydraulic::MAX_RIVER_ROUNDS as i64;
    let (doc, node) = rig(
        "erosion.hydraulic_erosion",
        Terrain::Rolling,
        &[
            ("droplet_flow", ParamValue::Enum("rivers".into())),
            ("river_rounds", ParamValue::Int(max)),
            ("droplets", ParamValue::Float(1.0)),
            ("iterations", ParamValue::Int(8)),
            ("sim_res", ParamValue::Int(128)),
        ],
    );
    check(
        "hydraulic-rivers",
        &doc,
        node,
        "height",
        w.grid_region(512),
        &w,
    );
}

/// HL27: Rock Layers with Per block on (strong offset and tilt, small blocks).
#[test]
fn rock_layers_per_block() {
    let w = world(4096.0);
    let (doc, node) = rig(
        "surface.rock_layers",
        Terrain::Rolling,
        &[
            ("per_block", ParamValue::Bool(true)),
            ("block_size", ParamValue::Float(300.0)),
            ("block_offset", ParamValue::Float(150.0)),
            ("block_tilt", ParamValue::Float(30.0)),
        ],
    );
    let r = w.grid_region(512);
    check("rock-layers-per-block", &doc, node, "height", r, &w);
    let e = Engine::new(registry(), Budget::new(4 << 30));
    for port in ["hardness", "riser", "layer_id"] {
        let one = at_threads(1, || eval(&e, &doc, node, port, r, &w));
        let seven = at_threads(7, || eval(&e, &doc, node, port, r, &w));
        assert!(one.bits_eq(&seven), "{port}: 1 and 7 threads differ");
        let parts = at_threads(2, || tiled(&e, &doc, node, port, r, &w));
        assert!(one.bits_eq(&parts), "{port}: tiles differ from the whole");
    }
}

/// HL26: Terrain Resynthesis with and without Smooth Joins.
#[test]
fn terrain_resynthesis_both_join_modes() {
    let w = world(4096.0);
    for smooth in [true, false] {
        let (doc, node) = rig(
            "form3d.terrain_resynthesis",
            Terrain::Ridges,
            &[
                ("smooth_joins", ParamValue::Bool(smooth)),
                ("seed", ParamValue::Seed(5)),
                ("sim_res", ParamValue::Int(256)),
            ],
        );
        let name = format!("resynthesis-smooth-{smooth}");
        check(&name, &doc, node, "height", w.grid_region(512), &w);
    }
}

/// HL30: Water Flow (rain on hills) on the water depth and the surface.
#[test]
fn water_flow_depth_and_surface() {
    let w = world(4096.0);
    let (doc, node) = rig(
        "water.water_flow",
        Terrain::Rolling,
        &[
            ("duration", ParamValue::Float(600.0)),
            ("initial_depth", ParamValue::Float(0.5)),
            ("sim_res", ParamValue::Int(128)),
        ],
    );
    check(
        "water-flow-surface",
        &doc,
        node,
        "water_surface",
        w.grid_region(256),
        &w,
    );
    let e = Engine::new(registry(), Budget::new(4 << 30));
    let r = w.grid_region(256);
    let one = at_threads(1, || eval(&e, &doc, node, "water_depth", r, &w));
    for t in [2, 7] {
        let other = at_threads(t, || eval(&e, &doc, node, "water_depth", r, &w));
        assert!(one.bits_eq(&other), "water_depth: 1 and {t} threads differ");
    }
}

/// A hillshade (light from the north-west, 45 degrees up) of `f` as an 8-bit PNG, with a
/// mark every `tile` pixels in a 4 px margin at the top and the left.
fn write_hillshade(f: &Field, tile: u32, file: &str) {
    let Some(dir) = std::env::var_os("M5_SEAM_IMAGES") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (w, h) = (f.region.w, f.region.h);
    let px = f.region.px as f32;
    let m = 4;
    let mut img = image::GrayImage::from_pixel(w + m, h + m, image::Luma([255]));
    let at = |x: u32, y: u32| f.get(x.min(w - 1), y.min(h - 1), 0).unwrap();
    for y in 0..h {
        for x in 0..w {
            let dx = (at(x + 1, y) - at(x.saturating_sub(1), y)) / (2.0 * px);
            let dy = (at(x, y + 1) - at(x, y.saturating_sub(1))) / (2.0 * px);
            let n = (dx * dx + dy * dy + 1.0).sqrt();
            // light from the north-west: (-1, 1, 1.41) normalised
            let shade = ((dx - dy) * 0.5 + std::f32::consts::FRAC_1_SQRT_2) / n;
            let v = (shade.clamp(0.0, 1.0) * 255.0) as u8;
            img.put_pixel(x + m, h - 1 - y + m, image::Luma([v]));
        }
    }
    for k in (0..w.max(h)).step_by(tile as usize) {
        for d in 0..m {
            if k < w {
                img.put_pixel(k + m, d, image::Luma([0]));
            }
            if k < h {
                img.put_pixel(d, h - 1 - k + m, image::Luma([0]));
            }
        }
    }
    img.save(dir.join(file)).unwrap();
}

/// A 2048 px build of `port` in the engine's tiled mode (256 px tiles) against the direct
/// build: the same bits. Writes the hillshade of the tiled build.
fn tiled_build(name: &str, doc: &GraphDoc, node: NodeId, port: &str, w: &WorldInfo) {
    let engine = Arc::new(Engine::new(registry(), Budget::new(6 << 30)));
    let exec = ParallelExecutor::new(engine.clone());
    let size: u32 = std::env::var("M5_SIZE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2048);
    let r = w.grid_region(size);
    let opts = EvalOpts {
        world: w.clone(),
        ..EvalOpts::build(size)
    };
    let snap = GraphSnapshot::new(doc.clone(), 0);
    let topts = TiledOpts {
        tile_px: 256,
        force: true,
        ..TiledOpts::default()
    };
    let out = tiled::evaluate(
        &exec,
        &snap,
        &PortRef::new(node, port),
        r,
        &opts,
        &topts,
        &CancelToken::new(),
    );
    println!(
        "{name}: tiled notices {:?} {:?}",
        out.report.notices, out.report.warnings
    );
    let parts = out.result.unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let parts = parts.as_field().unwrap().as_ref().clone();
    write_hillshade(&parts, 256, &format!("{name}-2048-tiled-hillshade.png"));
    let direct = Engine::new(registry(), Budget::new(6 << 30));
    let whole = direct
        .evaluate(
            &snap,
            &PortRef::new(node, port),
            r,
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let whole = whole.as_field().unwrap().as_ref().clone();
    write_images(&format!("{name}-2048"), &whole, &parts);
    let (m, n) = diff(&whole, &parts);
    assert!(
        n == 0,
        "{name}: the tiled build differs at {n} pixels (max {m:e})"
    );
}

/// A case of [`tiled_builds_at_2048`]: name, node type, terrain, parameters and output.
type Case = (
    &'static str,
    &'static str,
    Terrain,
    Vec<(&'static str, ParamValue)>,
    &'static str,
);

#[test]
#[ignore = "2048 px builds of every node: about an hour on 4 cores"]
fn tiled_builds_at_2048() {
    let w = world(8192.0);
    let max = terrane_pack_erosion::hydraulic::MAX_RIVER_ROUNDS as i64;
    let cases: [Case; 6] = [
        (
            "rock-layers-default",
            "surface.rock_layers",
            Terrain::Rolling,
            vec![],
            "height",
        ),
        (
            "rock-layers-per-block",
            "surface.rock_layers",
            Terrain::Rolling,
            vec![
                ("per_block", ParamValue::Bool(true)),
                ("block_size", ParamValue::Float(600.0)),
                ("block_offset", ParamValue::Float(120.0)),
                ("block_tilt", ParamValue::Float(20.0)),
            ],
            "height",
        ),
        (
            "resynthesis",
            "form3d.terrain_resynthesis",
            Terrain::Ridges,
            vec![("sim_res", ParamValue::Int(512))],
            "height",
        ),
        (
            "water-flow",
            "water.water_flow",
            Terrain::Rolling,
            vec![
                ("duration", ParamValue::Float(600.0)),
                ("initial_depth", ParamValue::Float(0.5)),
                ("sim_res", ParamValue::Int(128)),
            ],
            "water_depth",
        ),
        (
            "hydraulic-rivers",
            "erosion.hydraulic_erosion",
            Terrain::Rolling,
            vec![
                ("droplet_flow", ParamValue::Enum("rivers".into())),
                ("river_rounds", ParamValue::Int(max)),
                ("droplets", ParamValue::Float(1.0)),
                ("iterations", ParamValue::Int(8)),
                ("sim_res", ParamValue::Int(256)),
            ],
            "height",
        ),
        (
            "hydraulic-independent",
            "erosion.hydraulic_erosion",
            Terrain::Rolling,
            vec![
                ("droplets", ParamValue::Float(1.0)),
                ("iterations", ParamValue::Int(8)),
                ("sim_res", ParamValue::Int(256)),
            ],
            "height",
        ),
    ];
    let only = std::env::var("M5_ONLY").ok();
    for (name, type_id, terrain, set, port) in cases {
        if only.as_deref().is_some_and(|o| !name.starts_with(o)) {
            continue;
        }
        let (doc, node) = rig(type_id, terrain, &set);
        let t = std::time::Instant::now();
        tiled_build(name, &doc, node, port, &w);
        println!("{name}: {:.1} s", t.elapsed().as_secs_f64());
    }
}
