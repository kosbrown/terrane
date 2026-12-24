//! The Tempestarium layout of the Output node (plan 5.1, package X1) through the build driver:
//! the build writes the three files, its warnings become Build notices, the image does not
//! depend on the build resolution or thread count and equals the export of the CPU-evaluated
//! height (the path of `terrane export tempestarium`), the sea level and latitude come from the
//! graph, and the plan refuses a second Tempestarium output and a non-height port.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::DVec2;
use std::path::Path;
use std::sync::Arc;
use terrane_core::build::driver::{BuildOptions, BuildOutcome, BuildReport, run_build};
use terrane_core::build::export_tempestarium::{
    InputSources, WATER_BODIES_TYPE, cpu_only, eval_region, export_inputs,
};
use terrane_core::build::plan::{BuildInput, BuildPlan, PlanError};
use terrane_core::build::profile::BuildProfile;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts, ResourceTable};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::io::manifest::ExportManifest;
use terrane_core::io::tempestarium::{
    HEIGHT_FILE_NAME, SETTINGS_JSON_FILE_NAME, SETTINGS_TEXT_FILE_NAME, export,
    read_as_tempestarium,
};
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue};
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

const GB: u64 = 1 << 30;
/// Side of the test world in metres: 400 km, inside Tempestarium's 200-5000 km.
const WORLD_M: f64 = 400_000.0;
/// Lowest and highest height of the stand-in island in metres.
const SEA_FLOOR_M: f64 = -1200.0;
const SUMMIT_M: f64 = 2400.0;

// ---- stand-in nodes ----

static ISLAND: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.island", "Island", "t")
};
/// A cone from the sea floor at the world corners to the summit in the middle.
struct Island;
impl Node for Island {
    fn spec(&self) -> &'static NodeSpec {
        &ISLAND
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let world = ctx.world().rect;
        let (centre, half) = (world.center(), world.size().x / 2.0);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            let d = (p - centre).length() / (half * std::f64::consts::SQRT_2);
            (SEA_FLOOR_M + (SUMMIT_M - SEA_FLOOR_M) * (1.0 - d)) as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

static WATER_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "sea",
        "Sea",
        ParamKind::Enum {
            options: &[("none", "None"), ("world", "World"), ("custom", "Custom")],
            default: "world",
        },
    ),
    ParamSpec::float("sea_level", "Sea Level", -10_000.0, 10_000.0, 0.0),
];
static WATER: NodeSpec = NodeSpec {
    params: WATER_PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new(WATER_BODIES_TYPE, "Water Bodies", "t")
};
/// A stand-in of Water Bodies: its parameters only (passes the height through).
struct Water;
impl Node for Water {
    fn spec(&self) -> &'static NodeSpec {
        &WATER
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let f = match ctx.field("height") {
            Some(f) => f.crop(&r)?,
            None => Field::new(FieldKind::Height, r),
        };
        ctx.set("height", f);
        Ok(())
    }
}

static SUN_PARAMS: &[ParamSpec] = &[ParamSpec::float("latitude", "Latitude", -90.0, 90.0, 45.0)];
static SUN: NodeSpec = NodeSpec {
    params: SUN_PARAMS,
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    ..NodeSpec::new("t.sun", "Sun", "t")
};
/// A stand-in of a sun node: a Latitude parameter and an empty mask.
struct Sun;
impl Node for Sun {
    fn spec(&self) -> &'static NodeSpec {
        &SUN
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let f = Field::new(FieldKind::Mask, ctx.region());
        ctx.set("mask", f);
        Ok(())
    }
}

const fn choice(
    id: &'static str,
    opts: &'static [(&'static str, &'static str)],
    d: &'static str,
) -> ParamSpec {
    ParamSpec::new(
        id,
        id,
        ParamKind::Enum {
            options: opts,
            default: d,
        },
    )
}
static OUT_PARAMS: &[ParamSpec] = &[
    choice("port", &[("height", "H"), ("mask", "M")], "height"),
    ParamSpec::new("name", "Name", ParamKind::Text),
    choice("format", &[("png", "P")], "png"),
    choice("depth", &[("u8", "8"), ("u16", "16")], "u16"),
    choice(
        "layout",
        &[("tempestarium", "T"), ("single", "S")],
        "tempestarium",
    ),
    ParamSpec::new(
        "tile_size",
        "Tile",
        ParamKind::Int {
            min: 16,
            max: 16384,
            default: 1024,
        },
    ),
    ParamSpec::new("shared_edge", "Shared", ParamKind::Bool { default: false }),
    ParamSpec::new("y_up", "Up", ParamKind::Bool { default: false }),
    ParamSpec::new("naming", "Naming", ParamKind::Text),
    choice("normalization", &[("world", "W")], "world"),
    ParamSpec::new("skirt", "Skirt", ParamKind::Bool { default: false }),
];
static OUT: NodeSpec = NodeSpec {
    tags: &["output"],
    params: OUT_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
    ],
    ..NodeSpec::new("t.output", "Output", "t")
};
/// A stand-in of `basic.output`: passes Height and Mask through.
struct Out;
impl Node for Out {
    fn spec(&self) -> &'static NodeSpec {
        &OUT
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        for (id, kind) in [("height", FieldKind::Height), ("mask", FieldKind::Mask)] {
            if ctx.wants(id) {
                let f = match ctx.field(id) {
                    Some(f) => f.crop(&r)?,
                    None => Field::new(kind, r),
                };
                ctx.set(id, f);
            }
        }
        Ok(())
    }
}

// ---- rig ----

fn registry() -> Arc<Registry> {
    let mut reg = Registry::new();
    reg.add(Island);
    reg.add(Water);
    reg.add(Sun);
    reg.add(Out);
    assert!(reg.problems().is_empty(), "{:?}", reg.problems());
    Arc::new(reg)
}

fn executor() -> ParallelExecutor {
    ParallelExecutor::new(Arc::new(Engine::new(registry(), Budget::new(GB))))
}

fn world(side_m: f64) -> WorldInfo {
    let mut w = WorldInfo {
        sea_level: 0.0,
        height_range: (SEA_FLOOR_M as f32, SUMMIT_M as f32),
        ..WorldInfo::default()
    };
    w.rect.max = DVec2::splat(side_m);
    w
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str)) {
    g.connect(Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot: 0,
    })
    .unwrap();
}

/// Island into an Output with the Tempestarium layout; returns the graph and the Output.
fn island_graph() -> (GraphDoc, NodeId) {
    let mut g = GraphDoc::new();
    let island = g.add_node(NodeDoc::new("t.island"));
    let out = g.add_node(NodeDoc::new("t.output"));
    wire(&mut g, (island, "height"), (out, "height"));
    (g, out)
}

fn plan(
    ex: &ParallelExecutor,
    snap: &GraphSnapshot,
    world: WorldInfo,
    res: u32,
    threads: u32,
) -> Result<BuildPlan, PlanError> {
    let profile = BuildProfile {
        tile: 32,
        ..BuildProfile::new("test", res, res)
    };
    BuildPlan::new(&BuildInput {
        engine: ex.engine(),
        graph: snap,
        world,
        resources: Arc::new(ResourceTable::new()),
        profile: &profile,
        threads,
        compute: None,
        budget: 4 * GB,
        variant: 0,
    })
}

/// Builds `g` on `world` at `res` with `threads` threads into `dir`.
fn build(g: &GraphDoc, world: WorldInfo, res: u32, threads: u32, dir: &Path) -> BuildReport {
    let ex = executor();
    let snap = GraphSnapshot::new(g.clone(), 1);
    let plan = plan(&ex, &snap, world, res, threads).unwrap();
    let opts = BuildOptions {
        out_dir: dir.to_path_buf(),
        ..BuildOptions::default()
    };
    let rep = run_build(&ex, &snap, &plan, &opts, &CancelToken::new()).unwrap();
    assert_eq!(rep.outcome, BuildOutcome::Complete);
    rep
}

fn read(dir: &Path, file: &str) -> Vec<u8> {
    std::fs::read(dir.join(file)).unwrap()
}

// ---- tests ----

#[test]
fn build_writes_the_three_files_listed_in_the_manifest() {
    let (g, _) = island_graph();
    let dir = tempfile::tempdir().unwrap();
    let rep = build(&g, world(WORLD_M), 64, 2, dir.path());
    let m = ExportManifest::read(dir.path()).unwrap();
    assert!(m.verify(dir.path()).is_empty());
    for f in [
        HEIGHT_FILE_NAME,
        SETTINGS_TEXT_FILE_NAME,
        SETTINGS_JSON_FILE_NAME,
    ] {
        assert!(
            m.files.iter().any(|w| w.path == f),
            "{f} not in the manifest"
        );
    }
    assert!(
        rep.notices.iter().all(|n| !n.contains("Tempestarium")),
        "{:?}",
        rep.notices
    );
    // the image reads back as Tempestarium would read it
    let json: serde_json::Value =
        serde_json::from_slice(&read(dir.path(), SETTINGS_JSON_FILE_NAME)).unwrap();
    let typed = |k: &str| json[k]["typed"].as_f64().unwrap();
    let reading = read_as_tempestarium(
        &read(dir.path(), HEIGHT_FILE_NAME),
        typed("sea_level_pct"),
        typed("highest_peak_m"),
    )
    .unwrap();
    assert!(!reading.refused);
    assert!(
        (reading.peak_m - SUMMIT_M).abs() < 20.0,
        "{}",
        reading.peak_m
    );
    assert_eq!(typed("world_width_km"), 400.0);
}

#[test]
fn warnings_become_build_notices() {
    let (g, _) = island_graph();
    let dir = tempfile::tempdir().unwrap();
    // the default world is 16.4 km wide: under Tempestarium's 200 km
    let rep = build(&g, world(16_384.0), 64, 2, dir.path());
    let width: Vec<_> = rep
        .notices
        .iter()
        .filter(|n| n.contains("Tempestarium") && n.contains("16.4 km wide"))
        .collect();
    assert_eq!(width.len(), 1, "{:?}", rep.notices);
    let text = String::from_utf8(read(dir.path(), SETTINGS_TEXT_FILE_NAME)).unwrap();
    assert!(text.contains("16.4 km wide"), "{text}");
}

#[test]
fn the_image_is_the_cpu_export_whatever_the_build_size_or_threads() {
    let (g, out) = island_graph();
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    build(&g, world(WORLD_M), 64, 1, a.path());
    build(&g, world(WORLD_M), 160, 3, b.path());
    for f in [HEIGHT_FILE_NAME, SETTINGS_JSON_FILE_NAME] {
        assert_eq!(read(a.path(), f), read(b.path(), f), "{f}");
    }
    // the path of `terrane export tempestarium`: the same evaluation and export by hand
    let ex = executor();
    let snap = GraphSnapshot::new(g.clone(), 1);
    let opts = cpu_only(&EvalOpts {
        world: world(WORLD_M),
        ..EvalOpts::default()
    });
    let r = tiled::evaluate(
        &ex,
        &snap,
        &PortRef::new(out, "height"),
        eval_region(&opts.world),
        &opts,
        &TiledOpts::default(),
        &CancelToken::new(),
    );
    let Data::Field(height) = r.result.unwrap() else {
        panic!("not a field");
    };
    let reg = registry();
    let sources = InputSources {
        graph: snap.doc(),
        registry: &reg,
        world: &opts.world,
        target: out,
    };
    let by_hand = export(&height, &export_inputs(&sources, None, None, String::new())).unwrap();
    assert_eq!(
        by_hand.encode_png().unwrap(),
        read(a.path(), HEIGHT_FILE_NAME)
    );
}

#[test]
fn sea_level_and_latitude_come_from_the_graph() {
    let mut g = GraphDoc::new();
    let island = g.add_node(NodeDoc::new("t.island"));
    let mut water = NodeDoc::new(WATER_BODIES_TYPE);
    water.params.set("sea", ParamValue::Enum("custom".into()));
    water.params.set("sea_level", ParamValue::Float(300.0));
    let water = g.add_node(water);
    let mut sun = NodeDoc::new("t.sun");
    sun.params.set("latitude", ParamValue::Float(-23.5));
    g.add_node(sun);
    let out = g.add_node(NodeDoc::new("t.output"));
    wire(&mut g, (island, "height"), (water, "height"));
    wire(&mut g, (water, "height"), (out, "height"));
    let dir = tempfile::tempdir().unwrap();
    build(&g, world(WORLD_M), 64, 2, dir.path());
    let json: serde_json::Value =
        serde_json::from_slice(&read(dir.path(), SETTINGS_JSON_FILE_NAME)).unwrap();
    assert_eq!(json["latitude_deg"]["typed"], -23.5);
    let text = String::from_utf8(read(dir.path(), SETTINGS_TEXT_FILE_NAME)).unwrap();
    assert!(
        text.contains("sea level 300 m: Water Bodies node"),
        "{text}"
    );
    assert!(text.contains("latitude -23.5: node"), "{text}");
}

#[test]
fn the_plan_refuses_two_tempestarium_outputs_and_other_ports() {
    let (mut g, out) = island_graph();
    let second = g.add_node(NodeDoc::new("t.output"));
    let island = g.upstream(out).into_iter().next().unwrap();
    wire(&mut g, (island, "height"), (second, "height"));
    let ex = executor();
    let snap = GraphSnapshot::new(g, 1);
    let err = plan(&ex, &snap, world(WORLD_M), 64, 1).unwrap_err();
    assert!(err.to_string().contains("one Tempestarium output"), "{err}");

    let (mut g, out) = island_graph();
    g.nodes
        .get_mut(&out)
        .unwrap()
        .params
        .set("port", ParamValue::Enum("mask".into()));
    let snap = GraphSnapshot::new(g, 1);
    let err = plan(&ex, &snap, world(WORLD_M), 64, 1).unwrap_err();
    assert!(
        err.to_string().contains("Tempestarium writes Height"),
        "{err}"
    );
}
