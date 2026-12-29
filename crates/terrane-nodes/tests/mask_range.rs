//! A mask stays between 0 and 1 when a node has a resolution of its own (version 1.1.3).
//! Before, the enlargement to the resolution of the view went to about -0.1 and 1.1 at each
//! hard edge.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use terrane_core::build::driver::{BuildOptions, BuildOutcome, run_build};
use terrane_core::build::plan::{BuildInput, BuildPlan};
use terrane_core::build::profile::BuildProfile;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts, ResourceTable};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::io::raw::read_raw;
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;

fn engine() -> Engine {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Engine::new(Arc::new(r), Budget::new(1 << 30))
}

/// A Landform and an Output that writes its Mask as 32-bit float RAW.
fn graph(resolution: Option<u32>) -> (GraphDoc, NodeId) {
    let mut g = GraphDoc::new();
    let mut land = NodeDoc::new("landform.landform");
    land.override_res = resolution;
    let land = g.add_node(land);
    let mut out = NodeDoc::new("basic.output");
    for (k, v) in [("port", "mask"), ("format", "raw"), ("depth", "f32")] {
        out.params.set(k, ParamValue::Enum(v.into()));
    }
    let out = g.add_node(out);
    g.connect(Edge {
        from: PortRef::new(land, "mask"),
        to: PortRef::new(out, "mask"),
        slot: 0,
    })
    .unwrap();
    (g, land)
}

fn range(values: &[f32]) -> (f32, f32) {
    values
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)))
}

fn plan(e: &Engine, g: &GraphDoc) -> BuildPlan {
    let profile = BuildProfile {
        tile: 128,
        ..BuildProfile::new("test", 512, 256)
    };
    BuildPlan::new(&BuildInput {
        engine: e,
        graph: &GraphSnapshot::new(g.clone(), 0),
        world: EvalOpts::default().world,
        resources: Arc::new(ResourceTable::new()),
        profile: &profile,
        threads: 2,
        compute: None,
        budget: 1 << 30,
        variant: 0,
    })
    .unwrap()
}

#[test]
fn a_view_of_a_coarser_mask_stays_in_range() {
    let (g, land) = graph(Some(128));
    let opts = EvalOpts::default();
    let d = engine()
        .evaluate(
            &GraphSnapshot::new(g, 0),
            &PortRef::new(land, "mask"),
            opts.world.grid_region(512),
            &opts,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(range(d.as_field().unwrap().data()), (0.0, 1.0));
}

#[test]
fn a_build_in_tiles_of_a_coarser_mask_stays_in_range() {
    let (g, _) = graph(Some(128));
    let exec = ParallelExecutor::new(Arc::new(engine()));
    let plan = plan(exec.engine(), &g);
    assert_eq!(plan.tiles.len(), 16);
    let tmp = tempfile::tempdir().unwrap();
    let opts = BuildOptions {
        out_dir: tmp.path().to_path_buf(),
        ..BuildOptions::default()
    };
    let g = GraphSnapshot::new(g, 0);
    let rep = run_build(&exec, &g, &plan, &opts, &CancelToken::new()).unwrap();
    assert_eq!(rep.outcome, BuildOutcome::Complete);
    let raw = read_raw(&tmp.path().join("terrain.r32")).unwrap();
    assert_eq!(range(&raw.values()), (0.0, 1.0));
}
