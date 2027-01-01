//! A build finer than its simulation runs only the level of the request, unless the node has
//! `NodeSpec::reads_parent`. These tests compare the bits with the older plan, which also made
//! each level below. A wrapper with the flag gives that plan.
//!
//! All templates and example files, with several sizes and numbers of threads:
//!
//! ```sh
//! cargo test -p terrane-nodes --test skipped_levels -- --ignored --nocapture
//! ```
//!
//! `LEVELS_ONLY=canyon,thermal_erosion` picks files by their stem.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::Data;
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::{Engine, StepKind};
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{GlobalState, InputPlan, Node};
use terrane_core::params::Params;
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{Locality, NodeSpec};
use terrane_core::world::WorldInfo;

/// A Global node with `reads_parent`, so the planner makes all levels.
struct AllLevels(Arc<dyn Node>, &'static NodeSpec);

impl Node for AllLevels {
    fn spec(&self) -> &'static NodeSpec {
        self.1
    }
    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        self.0.halo_m(p, px, input)
    }
    fn align_px(&self, p: &Params) -> u32 {
        self.0.align_px(p)
    }
    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        self.0.input_regions(p, out, w)
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        self.0.prepare(ctx)
    }
    fn eval_only_params(&self) -> &'static [&'static str] {
        self.0.eval_only_params()
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        self.0.eval(ctx)
    }
}

/// The registries of the new and of the older plan.
fn registries() -> [Arc<Registry>; 2] {
    let mut new = Registry::new();
    terrane_nodes::register_all(&mut new);
    let mut old = Registry::new();
    for node in new.iter() {
        let spec = node.spec();
        let node: Arc<dyn Node> = match spec.locality {
            Locality::Global { .. } => {
                assert!(!spec.reads_parent, "{}", spec.type_id);
                let all: &'static NodeSpec = Box::leak(Box::new(NodeSpec {
                    reads_parent: true,
                    ..*spec
                }));
                Arc::new(AllLevels(node.clone(), all))
            }
            _ => node.clone(),
        };
        old.try_add(node).unwrap();
    }
    [Arc::new(new), Arc::new(old)]
}

fn assert_same(what: &str, new: &Data, old: &Data) {
    match (new, old) {
        (Data::Field(a), Data::Field(b)) => {
            assert!(a.region == b.region && a.channels == b.channels, "{what}");
            let differ = a.data().iter().zip(b.data());
            let differ = differ.filter(|(a, b)| a.to_bits() != b.to_bits()).count();
            assert_eq!(differ, 0, "{what}: values that differ");
        }
        _ => assert_eq!(format!("{new:?}"), format!("{old:?}"), "{what}"),
    }
}

/// How often each node simulates, and the eval steps, for `target`.
fn work(
    engine: &Engine,
    g: &GraphSnapshot,
    target: &PortRef,
    r: Region,
    o: &EvalOpts,
) -> (BTreeMap<NodeId, usize>, usize) {
    let plan = engine.plan(g, target, r, o).unwrap();
    let mut simulations = BTreeMap::new();
    for s in plan.steps.iter().filter(|s| s.kind == StepKind::Prepare) {
        *simulations.entry(s.node).or_default() += 1;
    }
    let evals = plan.steps.iter().filter(|s| s.kind == StepKind::Eval);
    (simulations, evals.count())
}

fn chain() -> (GraphDoc, [NodeId; 3]) {
    let mut g = GraphDoc::new();
    let ids = [
        "landform.landform",
        "erosion.hydraulic_erosion",
        "erosion.thermal_erosion",
    ]
    .map(|t| g.add_node(NodeDoc::new(t)));
    for w in ids.windows(2) {
        g.edges.push(Edge {
            from: PortRef::new(w[0], "height"),
            to: PortRef::new(w[1], "height"),
            slot: 0,
        });
    }
    (g, ids)
}

#[test]
fn each_earlier_simulation_runs_once() {
    let [new, old] = registries().map(|r| Engine::new(r, Budget::new(1 << 30)));
    let (g, [_, hydraulic, thermal]) = chain();
    let g = GraphSnapshot::new(g, 0);
    let o = EvalOpts::build(64);
    let target = PortRef::new(thermal, "height");
    let tile = Region::on_grid(o.world.px_for_res(256), 64, 128, 64, 64);
    let (n, _) = work(&new, &g, &target, tile, &o);
    assert_eq!((n[&hydraulic], n[&thermal]), (1, 1));
    let (n, _) = work(&old, &g, &target, tile, &o);
    assert_eq!((n[&hydraulic], n[&thermal]), (2, 1), "the older plan");
    for r in [tile, o.world.grid_region(256)] {
        let [a, b] = [&new, &old].map(|e| {
            let d = e.evaluate(&g, &target, r, &o, &CancelToken::new());
            d.unwrap()
        });
        assert_same(&format!("{r:?}"), &a, &b);
    }
}

/// All project files below `dir`.
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|e| e == "terrane") {
            out.push(p);
        }
    }
    out.sort();
}

#[test]
#[ignore = "minutes: every template and example, old plan against new plan"]
fn every_file_has_the_same_bits() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let assets = assets.canonicalize().unwrap();
    let mut all = Vec::new();
    files(&assets.join("templates"), &mut all);
    files(&assets.join("examples"), &mut all);
    let only = std::env::var("LEVELS_ONLY").unwrap_or_default();
    let regs = registries();
    let (mut compared, mut fewer, mut with_companion) = (0, 0, 0);
    for path in all {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        if !only.is_empty() && !only.split(',').any(|o| o == stem) {
            continue;
        }
        std::env::set_current_dir(path.parent().unwrap()).unwrap();
        let doc = Project::load(&path).unwrap().project;
        let g = GraphSnapshot::new(doc.graph.clone(), 0);
        // (S, size, threads)
        for (k, (sim, res, threads)) in [(128, 256, 4), (64, 384, 1), (64, 256, 7), (128, 384, 2)]
            .into_iter()
            .enumerate()
        {
            let engines = regs
                .each_ref()
                .map(|r| Engine::new(r.clone(), Budget::new(1 << 30)));
            let o = EvalOpts {
                world: doc.world.clone(),
                threads: Some(threads),
                resources: doc.resource_table(),
                ..EvalOpts::build(sim)
            };
            let whole = o.world.grid_region(res);
            let r = match k {
                0 => whole,
                _ => Region::on_grid(whole.px, 31 * k as i64, 17, 97, 64),
            };
            let mut with_others = false;
            for (id, n) in &doc.graph.nodes {
                if !doc.graph.outgoing(*id).is_empty() {
                    continue;
                }
                let spec = regs[0].spec(&n.type_id).unwrap();
                for port in spec.outputs {
                    let t = PortRef::new(*id, port.id);
                    let what = format!("{stem} {} {} S {sim} of {res}", n.type_id, port.id);
                    let [a, b] = engines
                        .each_ref()
                        .map(|e| e.evaluate(&g, &t, r, &o, &CancelToken::new()));
                    match (a, b) {
                        (Ok(a), Ok(b)) => assert_same(&what, &a, &b),
                        (a, b) => assert_eq!(a.err(), b.err(), "{what}"),
                    }
                    let [(_, a), (_, b)] = engines.each_ref().map(|e| work(e, &g, &t, r, &o));
                    assert!(a <= b, "{what}");
                    fewer += usize::from(a < b);
                    compared += 1;
                }
                // a preview asks for other nodes in the same run: they can read the inputs of the
                // levels that the target does not run
                // (a large part of the time, so once for each file and setting)
                if std::mem::replace(&mut with_others, true) {
                    continue;
                }
                let others: Vec<PortRef> = doc
                    .graph
                    .nodes
                    .iter()
                    .filter(|(other, _)| *other != id)
                    .filter_map(|(other, n)| {
                        let first = regs[0].spec(&n.type_id)?.outputs.first()?;
                        Some(PortRef::new(*other, first.id))
                    })
                    .collect();
                let Some(first) = spec.outputs.first() else {
                    continue;
                };
                let t = PortRef::new(*id, first.id);
                let [(a, _, more_a), (b, _, more_b)] = regs.each_ref().map(|reg| {
                    let e = Engine::new(reg.clone(), Budget::new(1 << 30));
                    let stop = CancelToken::new();
                    e.evaluate_with_companions(&g, &t, &[], &others, r, &o, &stop)
                });
                let what = format!("{stem} {} with companions, S {sim} of {res}", n.type_id);
                match (a.result, b.result) {
                    (Ok(a), Ok(b)) => assert_same(&what, &a, &b),
                    (a, b) => assert_eq!(a.err(), b.err(), "{what}"),
                }
                assert_eq!(more_a.len(), more_b.len(), "{what}");
                for ((port, a), (_, b)) in more_a.iter().zip(&more_b) {
                    match (a, b) {
                        (Ok(a), Ok(b)) => assert_same(&format!("{what}: {port:?}"), a, b),
                        (a, b) => assert_eq!(a.as_ref().err(), b.as_ref().err(), "{what}"),
                    }
                    with_companion += 1;
                }
            }
        }
        println!(
            "{stem}: {compared} results compared, {fewer} with a smaller plan, \
             {with_companion} of companions"
        );
    }
    assert!(compared > 0);
}

/// Processor seconds of this process: its user and system time, in ticks of 1/100 s (Linux).
fn cpu_seconds() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let after_name = stat.rsplit(')').next().unwrap();
    let ticks = after_name.split_whitespace().skip(11).take(2);
    ticks.map(|t| t.parse::<f64>().unwrap()).sum::<f64>() / 100.0
}

/// Landform, Hydraulic Erosion and Thermal Erosion at 1024 px with S = 512.
#[test]
#[ignore = "a measurement"]
fn time_of_the_old_and_the_new_plan() {
    let (g, [.., thermal]) = chain();
    let g = GraphSnapshot::new(g, 0);
    let o = EvalOpts::build(512);
    let r = o.world.grid_region(1024);
    for _ in 0..2 {
        let [new, old] = registries().map(|reg| {
            let e = Engine::new(reg, Budget::new(2 << 30));
            let start = cpu_seconds();
            let d = e.evaluate(
                &g,
                &PortRef::new(thermal, "height"),
                r,
                &o,
                &CancelToken::new(),
            );
            (d.unwrap(), cpu_seconds() - start)
        });
        assert_same("height", &new.0, &old.0);
        println!("old plan {:.1} CPU s, new plan {:.1} CPU s", old.1, new.1);
    }
}
