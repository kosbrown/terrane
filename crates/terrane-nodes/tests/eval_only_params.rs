//! `Node::eval_only_params`: a change of such a parameter keeps the state of `prepare`, and the
//! result is the one of the same node without the list and with an empty cache. The test covers
//! every parameter that a node lists, so a wrong entry cannot give a stale result.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::Data;
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts, EvalReport};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{GlobalState, InputPlan, Node};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::region::{DRect, Region};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;

/// A node without its list: `prepare` gets the real values of all parameters.
struct Plain(Arc<dyn Node>);

impl Node for Plain {
    fn spec(&self) -> &'static NodeSpec {
        self.0.spec()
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
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        self.0.eval(ctx)
    }
}

fn registry(plain: bool) -> Arc<Registry> {
    let mut all = Registry::new();
    terrane_nodes::register_all(&mut all);
    if !plain {
        return Arc::new(all);
    }
    let mut r = Registry::new();
    for n in all.iter() {
        r.try_add(Arc::new(Plain(n.clone()))).unwrap();
    }
    Arc::new(r)
}

fn executor(plain: bool) -> ParallelExecutor {
    let engine = Engine::new(registry(plain), Budget::new(2 << 30));
    ParallelExecutor::new(Arc::new(engine))
}

/// Ridged mountains of 1500 m (hills of 300 m for Settlements) in a world 240 km or 16 km wide,
/// and the node on them.
fn world_of(type_id: &str) -> WorldInfo {
    let side = if type_id.starts_with("climate.") {
        245_760.0
    } else {
        16_384.0
    };
    WorldInfo {
        rect: DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(side)),
        ..WorldInfo::default()
    }
}

fn graph(type_id: &str, set: &[(&str, ParamValue)]) -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut noise = NodeDoc::new("basic.noise");
    let period = world_of(type_id).rect.size().x / 3.0;
    // people need land that is not too steep
    let (amplitude, base) = if type_id == "resources.settlements" {
        (300.0, 20.0)
    } else {
        (1500.0, 200.0)
    };
    for (k, v) in [
        ("kind", ParamValue::Enum("ridged".into())),
        ("period", ParamValue::Float(period)),
        ("amplitude", ParamValue::Float(amplitude)),
        ("base", ParamValue::Float(base)),
    ] {
        noise.params.set(k, v);
    }
    let source = g.add_node(noise);
    let mut n = NodeDoc::new(type_id);
    for (k, v) in set {
        n.params.set(*k, v.clone());
    }
    let node = g.add_node(n);
    g.connect(Edge {
        from: PortRef::new(source, "height"),
        to: PortRef::new(node, "height"),
        slot: 0,
    })
    .unwrap();
    (GraphSnapshot::new(g, 0), node)
}

/// Every output of the node, finer than the simulation, and the reports.
fn outputs(
    exec: &ParallelExecutor,
    spec: &NodeSpec,
    set: &[(&str, ParamValue)],
) -> (BTreeMap<&'static str, Data>, Vec<EvalReport>) {
    let (g, node) = graph(spec.type_id, set);
    let world = world_of(spec.type_id);
    let r = if spec.type_id == "landform.lava_flow" {
        // the lava is only on a part of the ground, and its blocks need small pixels
        world.grid_region(1024)
    } else if spec.type_id == "resources.settlements" {
        // the villages are only on a part of the ground
        world.grid_region(512)
    } else {
        Region::on_grid(world.grid_region(1024).px, 330, 410, 160, 160)
    };
    let opts = EvalOpts {
        world,
        threads: Some(4),
        ..EvalOpts::build(128)
    };
    let mut reports = Vec::new();
    let made = spec
        .outputs
        .iter()
        .map(|o| {
            let port = PortRef::new(node, o.id);
            let out = exec.evaluate(&g, &port, r, &opts, &CancelToken::new());
            reports.push(out.report);
            let d = out.result;
            (o.id, d.unwrap_or_else(|e| panic!("{} {e:?}", o.id)))
        })
        .collect();
    (made, reports)
}

/// `prepare` steps that ran, and that came from the cache.
fn prepares(reports: &[EvalReport]) -> (usize, usize) {
    let all = || reports.iter().flat_map(|r| &r.timings);
    let of = |cached: bool| {
        all()
            .filter(|t| t.what == "prepare" && t.cached == cached)
            .count()
    };
    (of(false), of(true))
}

fn same(a: &Data, b: &Data) -> bool {
    match (a, b) {
        (Data::Field(a), Data::Field(b)) => a.bits_eq(b),
        _ => format!("{a:?}") == format!("{b:?}"),
    }
}

/// One or two values that are not the default.
fn values(s: &ParamSpec) -> Vec<ParamValue> {
    match &s.kind {
        ParamKind::Float {
            soft_min, soft_max, ..
        } => {
            let at = |t: f64| ParamValue::Float(soft_min + t * (soft_max - soft_min));
            vec![at(0.1), at(0.9)]
        }
        ParamKind::Enum { options, default } => {
            let other = options.iter().filter(|(id, _)| id != default);
            (other.take(2).map(|o| ParamValue::Enum(o.0.into()))).collect()
        }
        ParamKind::Bool { default } => vec![ParamValue::Bool(!default)],
        other => panic!("{}: no values for {other:?}", s.id),
    }
}

fn check(type_id: &str) {
    let exec = executor(false);
    let node = exec.engine().registry().get(type_id).unwrap().clone();
    let spec = node.spec();
    let (first, reports) = outputs(&exec, spec, &[]);
    assert_eq!(prepares(&reports).0, 1, "{type_id}: one prepare at first");
    for id in node.eval_only_params() {
        let param = spec.params.iter().find(|p| p.id == *id);
        let param = param.unwrap_or_else(|| panic!("{type_id} has no parameter {id}"));
        for v in values(param) {
            let name = format!("{type_id} {id} {v:?}");
            let set = [(*id, v)];
            let (kept, reports) = outputs(&exec, spec, &set);
            let (ran, hits) = prepares(&reports);
            println!("{name}: prepare ran {ran}, from the cache {hits}");
            assert_eq!(ran, 0, "{name}: prepare ran again");
            assert!(hits > 0, "{name}");
            let (fresh, reports) = outputs(&executor(true), spec, &set);
            assert_eq!(prepares(&reports).0, 1, "{name}");
            for (port, d) in &kept {
                assert!(same(d, &fresh[port]), "{name}: {port} is stale");
            }
            let changed = kept.iter().any(|(port, d)| !same(d, &first[port]));
            assert!(changed, "{name}: no output changed");
        }
    }
    // back to the first values: no value of another choice is left
    let (again, reports) = outputs(&exec, spec, &[]);
    assert_eq!(prepares(&reports).0, 0);
    assert!(again.iter().all(|(port, d)| same(d, &first[port])));
}

#[test]
fn the_nodes_with_a_list() {
    let reg = registry(false);
    let with: Vec<&str> = reg
        .iter()
        .filter(|n| !n.eval_only_params().is_empty())
        .map(|n| n.spec().type_id)
        .collect();
    // each has a test below
    let mut tested = [EROSION, OTHERS].concat();
    tested.sort_unstable();
    let mut with = with;
    with.sort_unstable();
    assert_eq!(with, tested);
}

const EROSION: &[&str] = &[
    "erosion.cut_deepen",
    "erosion.hydraulic_erosion",
    "erosion.talus_apron",
    "erosion.thermal_erosion",
];
const OTHERS: &[&str] = &[
    "climate.climate",
    "climate.weather_state",
    "landform.lava_flow",
    "resources.settlements",
];

#[test]
fn erosion_nodes_keep_their_state() {
    EROSION.iter().for_each(|n| check(n));
}

#[test]
fn climate_keeps_its_year() {
    check("climate.climate");
}

#[test]
fn weather_state_and_lava_flow_keep_their_state() {
    check("climate.weather_state");
    check("landform.lava_flow");
}

/// `prepare` says that the world is small. It is still true when only the map changes.
#[test]
fn the_warnings_of_prepare_come_again_with_its_state() {
    let exec = executor(false);
    let run = |map: &str, parallel: bool| {
        let set = [("map", ParamValue::Enum(map.into()))];
        let (g, node) = graph("climate.weather_state", &set);
        // the world of this graph is 245 km wide, so take a small one
        let world = WorldInfo::default();
        let opts = EvalOpts {
            world: world.clone(),
            threads: Some(4),
            ..EvalOpts::build(128)
        };
        let (port, r) = (PortRef::new(node, "map"), world.grid_region(256));
        let cancel = CancelToken::new();
        let report = if parallel {
            exec.evaluate(&g, &port, r, &opts, &cancel).report
        } else {
            exec.engine()
                .evaluate_full(&g, &port, r, &opts, &cancel)
                .report
        };
        (prepares(std::slice::from_ref(&report)), report.warnings)
    };
    let ((ran, _), first) = run("cloud_cover", true);
    assert_eq!(ran, 1);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(first[0].1.contains("200 km"), "{first:?}");
    assert_eq!(run("temperature", true), ((0, 1), first.clone()));
    assert_eq!(run("pressure", false), ((0, 1), first));
}

#[test]
fn settlements_keep_their_history() {
    check("resources.settlements");
}
