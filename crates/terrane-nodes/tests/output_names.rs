//! Two Outputs with the same file name wrote over each other: one file was lost without a
//! message (up to version 1.1.2). The plan now refuses them. It must know every file of every
//! layout for that, so the names are compared with the files of real builds.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use terrane_core::build::driver::{BuildOptions, BuildOutcome, run_build};
use terrane_core::build::file_names::file_names;
use terrane_core::build::plan::{BuildInput, BuildPlan, PlanError};
use terrane_core::build::profile::BuildProfile;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts, ResourceTable};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;

type Settings<'a> = &'a [(&'a str, &'a str)];

fn executor() -> ParallelExecutor {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    ParallelExecutor::new(Arc::new(Engine::new(Arc::new(r), Budget::new(1 << 30))))
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str), slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot,
    })
    .unwrap();
}

/// A graph with one Output for each entry, all with wires to Height, Mask, Color and Layers.
fn graph(outputs: &[Settings]) -> GraphDoc {
    let mut g = GraphDoc::new();
    let ground = g.add_node(NodeDoc::new("basic.noise"));
    let mask = g.add_node(NodeDoc::new("basic.constant"));
    let color = g.add_node(NodeDoc::new("color.palette_map"));
    wire(&mut g, (ground, "height"), (color, "value"), 0);
    for settings in outputs {
        let mut n = NodeDoc::new("basic.output");
        n.params.set("tile_size", ParamValue::Int(32));
        for (k, v) in *settings {
            let value = match *k {
                "name" | "naming" => ParamValue::Text((*v).into()),
                _ => ParamValue::Enum((*v).into()),
            };
            n.params.set(*k, value);
        }
        let out = g.add_node(n);
        wire(&mut g, (ground, "height"), (out, "height"), 0);
        wire(&mut g, (color, "color"), (out, "color"), 0);
        for slot in [0, 5] {
            wire(&mut g, (mask, "mask"), (out, "layers"), slot);
        }
    }
    g
}

fn plan(e: &Engine, g: &GraphSnapshot) -> Result<BuildPlan, PlanError> {
    BuildPlan::new(&BuildInput {
        engine: e,
        graph: g,
        world: EvalOpts::default().world,
        resources: Arc::new(ResourceTable::new()),
        profile: &BuildProfile {
            tile: 32,
            ..BuildProfile::new("test", 64, 64)
        },
        threads: 2,
        compute: None,
        budget: 1 << 30,
        variant: 0,
    })
}

#[test]
fn the_plan_knows_every_file_of_every_layout() {
    let exec = executor();
    let cases: &[Settings] = &[
        &[],
        &[("name", "Hill"), ("naming", "{name}_{channel}_{x}")],
        &[("format", "raw"), ("name", "r")],
        &[("format", "obj")],
        &[("layout", "tiles")],
        &[("layout", "tiles"), ("format", "raw"), ("depth", "f32")],
        &[("layout", "tiles"), ("naming", "{name}-{row}-{col}")],
        &[("layout", "splat")],
        &[("layout", "splat"), ("splat_preset", "unreal")],
        &[
            ("layout", "splat"),
            ("splat_preset", "godot"),
            ("format", "exr"),
            ("depth", "f32"),
        ],
        &[("layout", "normal_map")],
        &[("layout", "adaptive_mesh"), ("format", "obj")],
        &[("layout", "adaptive_mesh"), ("format", "glb")],
        &[("layout", "usd_scene"), ("name", "a@b")],
        &[("layout", "tempestarium")],
    ];
    for settings in cases {
        let g = GraphSnapshot::new(graph(&[settings]), 0);
        let plan = plan(exec.engine(), &g).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let opts = BuildOptions {
            out_dir: tmp.path().to_path_buf(),
            ..BuildOptions::default()
        };
        let rep = run_build(&exec, &g, &plan, &opts, &CancelToken::new()).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete, "{settings:?}");
        let mut written: Vec<String> = std::fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n != "manifest.json")
            .collect();
        written.sort();
        let mut names = file_names(&plan.outputs[0], &plan.region);
        names.sort();
        assert_eq!(names, written, "{settings:?}");
    }
}

#[test]
fn two_outputs_with_one_file_are_refused() {
    let exec = executor();
    let refused = |a: Settings, b: Settings| -> Option<String> {
        let g = GraphSnapshot::new(graph(&[a, b]), 0);
        match plan(exec.engine(), &g) {
            Err(PlanError::Output { msg, .. }) => Some(msg),
            Err(e) => panic!("{e}"),
            Ok(_) => None,
        }
    };
    let text = |f: &str| {
        Some(format!(
            "Two Outputs write the file {f}. Give each Output its own Name."
        ))
    };
    let tiles = ("layout", "tiles");
    let raw = ("format", "raw");
    // two empty names, and an empty name against the default name
    assert_eq!(refused(&[], &[]), text("terrain.png"));
    assert_eq!(refused(&[], &[("name", "terrain")]), text("terrain.png"));
    assert_eq!(
        refused(&[("name", "hill")], &[("name", "Hill")]),
        text("Hill.png")
    );
    assert_eq!(refused(&[tiles], &[tiles]), text("terrain_0_0.png"));
    assert_eq!(
        refused(&[tiles], &[("name", "terrain_1_1")]),
        text("terrain_1_1.png")
    );
    assert_eq!(
        refused(&[("layout", "splat")], &[("name", "terrain_alphamap1")]),
        text("terrain_alphamap1.png")
    );
    let mesh = [("layout", "adaptive_mesh"), ("format", "obj")];
    assert_eq!(
        refused(&mesh, &[("name", "terrain_color")]),
        text("terrain_color.png")
    );
    // different files with one name
    assert_eq!(refused(&[], &[raw]), None);
    assert_eq!(refused(&[raw], &[raw, ("depth", "f32")]), None);
    assert_eq!(refused(&[tiles], &[]), None);
    assert_eq!(refused(&[("name", "a")], &[("name", "b")]), None);
}

/// A bypassed Output, or one that the build does not write, is not in the way.
#[test]
fn only_the_outputs_of_the_build_count() {
    let exec = executor();
    let mut g = graph(&[&[], &[]]);
    let last = *g.nodes.keys().last().unwrap();
    g.nodes.get_mut(&last).unwrap().bypass = true;
    assert!(plan(exec.engine(), &GraphSnapshot::new(g, 0)).is_ok());
}

/// In the preview, a Key that is only half typed gives a notice and an empty mask. The files of a
/// build would be wrong, so it does not start, whatever output of the node it uses.
#[test]
fn a_mask_split_with_a_wrong_key_is_refused_before_the_build() {
    let exec = executor();
    let refused = |key: &str, port: &str, used: bool, bypass: bool| -> Option<String> {
        let mut g = GraphDoc::new();
        let ground = g.add_node(NodeDoc::new("landform.landform"));
        let snow = g.add_node(NodeDoc::new("aeolian.snow_cover"));
        let mut split = NodeDoc::new("life.mask_split");
        split.bypass = bypass;
        split.params.set("key", ParamValue::Text(key.into()));
        let split = g.add_node(split);
        let out = g.add_node(NodeDoc::new("basic.output"));
        g.nodes
            .get_mut(&out)
            .unwrap()
            .params
            .set("port", ParamValue::Enum("mask".into()));
        wire(&mut g, (ground, "height"), (snow, "height"), 0);
        wire(&mut g, (snow, "masks"), (split, "masks"), 0);
        if used {
            wire(&mut g, (split, port), (out, "mask"), 0);
        } else {
            wire(&mut g, (snow, "snow"), (out, "mask"), 0);
        }
        match plan(exec.engine(), &GraphSnapshot::new(g, 0)) {
            Err(e @ PlanError::Node { .. }) => Some(e.to_string()),
            Err(e) => panic!("{e}"),
            Ok(_) => None,
        }
    };
    for key in ["user", "user.", "user.species.", "Bad"] {
        let text =
            format!("Mask Set Split: `{key}` is not a mask key (a fixed key or user.<name>)");
        for port in ["selected", "snow"] {
            assert_eq!(refused(key, port, true, false), Some(text.clone()));
        }
        assert_eq!(refused(key, "selected", false, false), None, "not used");
    }
    for key in ["", "  ", "snow", " snow ", "user.species.pine"] {
        assert_eq!(refused(key, "selected", true, false), None, "`{key}`");
    }
}
