//! A build whose simulations run before its tiles (`terrane_core::build::driver`): what a
//! simulation reads is made one time for all blocks, the build stays in its memory, and a stopped
//! build goes on to the same files. Layers of one node share its tiles, and the points of an export
//! are the same with and without the pass.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use terrane_core::build::driver::{
    BuildEvent, BuildOptions, BuildOutcome, BuildReport, TileState, run_build, scratch_dir,
};
use terrane_core::build::plan::{BuildInput, BuildPlan};
use terrane_core::build::profile::BuildProfile;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, ResourceTable};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::io::manifest::ExportManifest;
use terrane_core::node::Node;
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

static HILLS: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("test.hills", "Hills", "test")
};

/// Hills that count the pixels they make, by the pixel size (its bits).
#[derive(Clone, Default)]
struct Hills(Arc<Mutex<BTreeMap<u64, u64>>>);

impl Node for Hills {
    fn spec(&self) -> &'static NodeSpec {
        &HILLS
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        *self.0.lock().unwrap().entry(r.px.to_bits()).or_default() += r.pixel_count();
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let c = r.pixel_center(i64::from(x), i64::from(y));
            ((c.x * 0.004).sin() * 300.0 + (c.y * 0.007).cos() * 200.0 + c.x * 0.05) as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

static SOILS: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("sand", "Sand", PortKind::Mask),
        OutputSpec::new("clay", "Clay", PortKind::Mask),
    ],
    locality: Locality::Halo,
    ..NodeSpec::new("test.soils", "Soils", "test")
};

/// Two masks from a height. It counts the pixels it makes.
#[derive(Clone, Default)]
struct Soils(Arc<AtomicU64>);

impl Node for Soils {
    fn spec(&self) -> &'static NodeSpec {
        &SOILS
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        self.0.fetch_add(r.pixel_count(), Ordering::SeqCst);
        let h = ctx.field("height").unwrap().crop(&r)?;
        let map = |kind, f: fn(f32) -> f32| {
            Field::from_fn(kind, r, |x, y, _| f(h.get(x, y, 0).unwrap_or(0.0)))
        };
        ctx.set("height", map(FieldKind::Height, |h| h));
        ctx.set("sand", map(FieldKind::Mask, |h| (h * 0.01).sin().abs()));
        ctx.set("clay", map(FieldKind::Mask, |h| (h * 0.02).cos().abs()));
        Ok(())
    }
}

struct Rig {
    hills: Hills,
    soils: Soils,
    exec: ParallelExecutor,
    graph: GraphSnapshot,
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str), slot: u32) {
    let edge = Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot,
    };
    g.connect(edge).unwrap();
}

fn output(g: &mut GraphDoc, name: &str, params: &[(&str, &str)]) -> NodeId {
    let mut n = NodeDoc::new("basic.output");
    n.params.set("name", ParamValue::Text(name.into()));
    for (k, v) in params {
        n.params.set(*k, ParamValue::Enum((*v).into()));
    }
    g.add_node(n)
}

/// Hills, two erosions and an Output.
fn rig() -> Rig {
    let mut g = GraphDoc::new();
    let chain = [
        "test.hills",
        "erosion.hydraulic_erosion",
        "erosion.thermal_erosion",
        "basic.output",
    ];
    let ids: Vec<NodeId> = chain.map(|t| g.add_node(NodeDoc::new(t))).into();
    for w in ids.windows(2) {
        wire(&mut g, (w[0], "height"), (w[1], "height"), 0);
    }
    rig_of(g)
}

fn rig_of(g: GraphDoc) -> Rig {
    let (hills, soils) = (Hills::default(), Soils::default());
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    reg.add(hills.clone());
    reg.add(soils.clone());
    let engine = Engine::new(Arc::new(reg), Budget::new(8 << 30));
    Rig {
        hills,
        soils,
        exec: ParallelExecutor::new(Arc::new(engine)),
        graph: GraphSnapshot::new(g, 1),
    }
}

impl Rig {
    fn plan(&self, [res, context, tile]: [u32; 3], budget: u64) -> BuildPlan {
        let profile = BuildProfile {
            tile,
            ..BuildProfile::new("test", res, context)
        };
        let input = BuildInput {
            engine: self.exec.engine(),
            graph: &self.graph,
            world: WorldInfo::default(),
            resources: Arc::new(ResourceTable::new()),
            profile: &profile,
            threads: 2,
            compute: None,
            budget,
            variant: 0,
        };
        BuildPlan::new(&input).unwrap()
    }

    fn build(&self, plan: &BuildPlan, opts: &BuildOptions, cancel: &CancelToken) -> BuildReport {
        run_build(&self.exec, &self.graph, plan, opts, cancel).unwrap()
    }
}

fn to(dir: &Path) -> BuildOptions {
    BuildOptions {
        out_dir: dir.into(),
        force: true,
        ..BuildOptions::default()
    }
}

fn hashes(dir: &Path) -> Vec<(String, String)> {
    let files = ExportManifest::read(dir).unwrap().files;
    files.into_iter().map(|f| (f.path, f.blake3)).collect()
}

/// The simulations read their inputs at 512 pixels here, and the image has 1024.
const SIZE: [u32; 3] = [1024, 256, 256];

#[test]
fn the_blocks_of_a_build_share_what_the_simulations_read() {
    let mut files = Vec::new();
    for block in [4096, 512, 256] {
        let r = rig();
        let plan = r.plan(SIZE, 1 << 30).with_block_px(block);
        assert_eq!(plan.blocks.len() as u32, (1024 / block.min(1024)).pow(2));
        let dir = tempfile::tempdir().unwrap();
        let report = r.build(&plan, &to(dir.path()), &CancelToken::new());
        assert_eq!(report.outcome, BuildOutcome::Complete);
        assert_eq!(report.prepares, 2, "blocks of {block}");
        let made = r.hills.0.lock().unwrap();
        let input_px = WorldInfo::default().grid_region(512).px;
        let share = made[&input_px.to_bits()] as f64 / (512.0 * 512.0);
        // for the simulation and for the tiles of its node, each with margins that are wide here
        assert!((1.0..5.0).contains(&share), "{share} times the world");
        files.push((share.to_bits(), hashes(dir.path())));
    }
    assert!(files.windows(2).all(|w| w[0] == w[1]), "{files:?}");
}

/// The layers of a splat map are outputs of one node. One request makes them all; another Output
/// that reads the node finds its tiles.
#[test]
fn layers_of_one_node_do_not_make_it_again() {
    let mut g = GraphDoc::new();
    let hills = g.add_node(NodeDoc::new("test.hills"));
    let sim = g.add_node(NodeDoc::new("erosion.hydraulic_erosion"));
    let soils = g.add_node(NodeDoc::new("test.soils"));
    wire(&mut g, (hills, "height"), (sim, "height"), 0);
    wire(&mut g, (sim, "height"), (soils, "height"), 0);
    let splat = [("layout", "splat"), ("port", "mask"), ("depth", "u8")];
    let maps = output(&mut g, "soils", &splat);
    for (slot, port) in [(0, "sand"), (1, "clay"), (2, "sand")] {
        wire(&mut g, (soils, port), (maps, "layers"), slot);
    }
    let land = output(&mut g, "land", &[]);
    wire(&mut g, (soils, "height"), (land, "height"), 0);

    let mut files = Vec::new();
    for with_pass in [true, false] {
        let r = rig_of(g.clone());
        let mut plan = r.plan(SIZE, 1 << 30).with_block_px(512);
        assert!(plan.context.is_some());
        if !with_pass {
            plan.context = None;
        }
        let dir = tempfile::tempdir().unwrap();
        let report = r.build(&plan, &to(dir.path()), &CancelToken::new());
        assert_eq!(report.tiles_written, 4 * 16);
        // one for the splat map and one for the other Output, in each of the 4 blocks
        assert_eq!(report.requests, 2 * 4);
        let world = 1024 * 1024;
        assert_eq!(r.soils.0.load(Ordering::SeqCst), world, "one time each");
        files.push(hashes(dir.path()));
    }
    assert_eq!(files[0], files[1]);
}

/// The raster reads only the height of the erosion for the whole world. The points also read its
/// flow there, after the last tile.
#[test]
fn points_read_what_the_tiles_do_not_read() {
    let mut g = GraphDoc::new();
    let mut land = NodeDoc::new("landform.landform");
    land.params.set("kind", ParamValue::Enum("peak".into()));
    land.params.set("height", ParamValue::Float(2600.0));
    let land = g.add_node(land);
    let sim = g.add_node(NodeDoc::new("erosion.hydraulic_erosion"));
    wire(&mut g, (land, "height"), (sim, "height"), 0);
    let shadow = g.add_node(NodeDoc::new("datamaps.sun_shadow"));
    wire(&mut g, (sim, "height"), (shadow, "height"), 0);
    let image = output(&mut g, "shadow", &[("port", "mask")]);
    wire(&mut g, (shadow, "mask"), (image, "mask"), 0);
    let mut plants = NodeDoc::new("life.plant_cover");
    plants.params.set("spacing", ParamValue::Float(60.0));
    let plants = g.add_node(plants);
    wire(&mut g, (sim, "height"), (plants, "height"), 0);
    wire(&mut g, (sim, "flow"), (plants, "wetness"), 0);
    let scene = output(&mut g, "scene", &[("port", "points"), ("format", "csv")]);
    wire(&mut g, (plants, "points"), (scene, "points"), 0);

    let mut files = Vec::new();
    for with_pass in [true, false] {
        let r = rig_of(g.clone());
        let mut plan = r.plan(SIZE, 1 << 30);
        assert!(plan.context.is_some());
        if !with_pass {
            plan.context = None;
        }
        let dir = tempfile::tempdir().unwrap();
        r.build(&plan, &to(dir.path()), &CancelToken::new());
        let csv = std::fs::read_to_string(dir.path().join("scene.csv")).unwrap();
        let points = csv.lines().count();
        assert!(points > 100, "{points}");
        files.push(hashes(dir.path()));
    }
    assert_eq!(files[0], files[1]);
}

#[test]
fn a_build_stays_in_the_memory_of_its_plan() {
    let r = rig();
    // less than it must have, so the plan alone decides
    let plan = r.plan([2048, 512, 512], 64 << 20);
    let e = &plan.estimate;
    assert_eq!(e.workers, 1);
    let dir = tempfile::tempdir().unwrap();
    let report = r.build(&plan, &to(dir.path()), &CancelToken::new());
    assert_eq!(report.outcome, BuildOutcome::Complete);
    assert!(report.peak_reserved <= e.engine_bytes, "{report:?}");
    let used = r.exec.engine().budget().peak();
    assert!(used <= e.engine_bytes + e.engine_bytes / 10, "{used} {e:?}");
    // the plan does not ask for much more than that
    assert!(e.engine_bytes < 2 * used, "{used} {e:?}");
}

#[test]
fn a_stopped_build_goes_on_to_the_same_files() {
    let whole = tempfile::tempdir().unwrap();
    let r = rig();
    let plan = r.plan(SIZE, 1 << 30);
    r.build(&plan, &to(whole.path()), &CancelToken::new());

    let stopped = tempfile::tempdir().unwrap();
    let cancel = CancelToken::new();
    let (stop, seen) = (cancel.clone(), AtomicU64::new(0));
    let first = BuildOptions {
        on_event: Some(Arc::new(move |e: &BuildEvent| {
            let done = matches!(e, BuildEvent::Tile { state, .. } if *state == TileState::Done);
            if done && seen.fetch_add(1, Ordering::SeqCst) == 4 {
                stop.cancel();
            }
        })),
        ..to(stopped.path())
    };
    let r = rig();
    let report = r.build(&plan, &first, &cancel);
    assert_eq!(report.outcome, BuildOutcome::Cancelled);
    // a tile of a block that is not finished counts too
    let written = report.tiles_written;
    assert!((5..16).contains(&written), "{written}");

    let rest = BuildOptions {
        resume: true,
        keep_scratch: true,
        ..to(stopped.path())
    };
    let report = rig().build(&plan, &rest, &CancelToken::new());
    assert_eq!(report.outcome, BuildOutcome::Complete);
    assert_eq!(
        (report.tiles_skipped, report.tiles_written),
        (written, 16 - written)
    );
    assert_eq!(hashes(stopped.path()), hashes(whole.path()));
    let kept = scratch_dir(stopped.path()).join("kept");
    let left = std::fs::read_dir(kept).map_or(0, |d| d.count());
    assert_eq!(left, 0, "waiting tiles are still on the disk");
}
