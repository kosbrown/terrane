//! The progress of a request (`EvalOpts::progress`): which nodes run, which are finished. The
//! nodes of these tests wait at a gate, so each state is seen without a race.

#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::preview::{PreviewConfig, PreviewEvent, PreviewRequest, PreviewSession};
use terrane_core::eval::progress::{NodeProgress, NodeRun, ProgressHook};
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{self, TileReady, TiledOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Each test has gates of its own; gate 0 is never used (it means "no gate").
static OPEN: [AtomicBool; 16] = [const { AtomicBool::new(false) }; 16];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::float("v", "Value", -1e6, 1e6, 0.0),
    ParamSpec::new(
        "gate",
        "Gate",
        ParamKind::Int {
            min: 0,
            max: 15,
            default: 0,
        },
    ),
    ParamSpec::new("fail", "Fail", ParamKind::Bool { default: false }),
];
static SPEC: NodeSpec = NodeSpec {
    params: PARAMS,
    inputs: &[InputSpec::new("a", "A", PortKind::Height).optional()],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("np.step", "Step", "t")
};

/// The rows that [`Reach`] reads below its own.
const DOWN: u32 = 200;
static REACH: NodeSpec = NodeSpec {
    params: PARAMS,
    inputs: &[InputSpec::new("a", "A", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pull,
    ..NodeSpec::new("np.reach", "Reach", "t")
};

/// Reads so far that a tiled request makes a world field of its input.
struct Reach;
impl Node for Reach {
    fn spec(&self) -> &'static NodeSpec {
        &REACH
    }
    fn input_regions(&self, _: &Params, out: Region, _: &WorldInfo) -> InputPlan {
        InputPlan::Explicit(vec![InputRequest {
            input: "a",
            region: down(out),
            lod: 0,
        }])
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let v = ctx.p().float32("v")?;
        let a = ctx.fetch("a", down(ctx.region()))?;
        let f = Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
            v + a.get(x, y, 0).unwrap_or(0.0)
        });
        ctx.set("height", f);
        Ok(())
    }
}

fn down(r: Region) -> Region {
    let [x, y] = r.world_px();
    Region::on_grid(r.px, x, y, r.w, r.h + DOWN)
}

/// `v` more than the input, after the gate is open.
struct Step;
impl Node for Step {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let gate = ctx.p().int("gate")? as usize;
        while gate > 0 && !OPEN[gate].load(Ordering::SeqCst) {
            ctx.cancelled()?;
            std::thread::sleep(Duration::from_millis(1));
        }
        if ctx.p().bool("fail")? {
            return Err(NodeError::Failed("on purpose".into()));
        }
        let mut f = match ctx.field("a") {
            Some(a) => a.crop(&ctx.region())?,
            None => Field::filled(FieldKind::Height, ctx.region(), 0.0),
        };
        let v = ctx.p().float32("v")?;
        f.data_mut().iter_mut().for_each(|x| *x += v);
        ctx.set("height", f);
        Ok(())
    }
}

fn engine() -> Arc<Engine> {
    let mut reg = Registry::new();
    reg.add(Step);
    reg.add(Reach);
    Arc::new(Engine::new(Arc::new(reg), Budget::new(1 << 30)))
}

/// A chain of nodes; each item is (value, gate, fail).
fn chain(items: &[(f64, i64, bool)]) -> (GraphDoc, Vec<NodeId>) {
    let mut g = GraphDoc::new();
    let mut ids: Vec<NodeId> = Vec::new();
    for (v, gate, fail) in items {
        let mut n = NodeDoc::new("np.step");
        n.params.set("v", ParamValue::Float(*v));
        n.params.set("gate", ParamValue::Int(*gate));
        n.params.set("fail", ParamValue::Bool(*fail));
        let id = g.add_node(n);
        if let Some(last) = ids.last() {
            g.connect(Edge {
                from: PortRef::new(*last, "height"),
                to: PortRef::new(id, "a"),
                slot: 0,
            })
            .unwrap();
        }
        ids.push(id);
    }
    (g, ids)
}

type Plans = Arc<Mutex<Vec<Arc<NodeProgress>>>>;

fn listen() -> (Plans, EvalOpts) {
    let plans = Plans::default();
    let p = plans.clone();
    let opts = EvalOpts {
        threads: Some(2),
        progress: Some(ProgressHook::new(move |x| p.lock().unwrap().push(x))),
        ..EvalOpts::default()
    };
    (plans, opts)
}

fn region() -> Region {
    Region::on_grid(16.0, 0, 0, 64, 64)
}

fn wait<T>(what: &str, mut get: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(x) = get() {
            return x;
        }
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn runs(p: &NodeProgress) -> Vec<NodeRun> {
    p.states().map(|(_, r)| r).collect()
}

use NodeRun::{Done, Failed, Running, Waiting};

#[test]
fn a_chain_reports_each_node_when_it_starts_and_when_it_ends() {
    for (gate, parallel) in [(1, false), (2, true)] {
        let engine = engine();
        let (mut g, ids) = chain(&[(1.0, 0, false), (2.0, gate, false), (3.0, 0, false)]);
        // the plan does not need this node
        g.add_node(NodeDoc::new("np.step"));
        let target = PortRef::new(ids[2], "height");
        let (plans, opts) = listen();
        let eval = |g: &GraphDoc, opts: &EvalOpts| {
            let snap = GraphSnapshot::new(g.clone(), 0);
            let c = CancelToken::new();
            if parallel {
                ParallelExecutor::new(engine.clone())
                    .evaluate(&snap, &target, region(), opts, &c)
                    .result
            } else {
                engine.evaluate(&snap, &target, region(), opts, &c)
            }
        };
        let data = std::thread::scope(|s| {
            let job = s.spawn(|| eval(&g, &opts));
            let p = wait("a plan", || plans.lock().unwrap().first().cloned());
            wait("the second node runs", || {
                (runs(&p) == [Done, Running, Waiting]).then_some(())
            });
            assert_eq!(p.states().map(|(n, _)| n).collect::<Vec<_>>(), ids);
            OPEN[gate as usize].store(true, Ordering::SeqCst);
            job.join().unwrap().unwrap()
        });
        assert_eq!(data.as_field().unwrap().get(0, 0, 0), Some(6.0));
        assert_eq!(plans.lock().unwrap().len(), 1, "one event for one plan");
        assert_eq!(runs(&plans.lock().unwrap()[0]), [Done; 3]);
        assert_eq!(plans.lock().unwrap()[0].done(), 3);
        // everything is in the cache: nothing runs, nobody is told
        let (plans, opts) = listen();
        eval(&g, &opts).unwrap();
        assert!(plans.lock().unwrap().is_empty());
        // a changed last node: the stored nodes before it are not in the list. (Without a
        // listener the cache keys are the same.)
        let last = g.nodes.get_mut(&ids[2]).unwrap();
        last.params.set("v", ParamValue::Float(4.0));
        let (plans, opts) = listen();
        eval(&g, &opts).unwrap();
        let p = plans.lock().unwrap()[0].clone();
        assert!(p.states().any(|(n, _)| n == ids[2]));
        assert_eq!(p.done(), p.len());
        let quiet = EvalOpts {
            progress: None,
            ..opts
        };
        let report = engine
            .evaluate_full(
                &GraphSnapshot::new(g.clone(), 0),
                &target,
                region(),
                &quiet,
                &CancelToken::new(),
            )
            .report;
        assert_eq!(report.computed, 0, "the listener changes no key");
    }
}

#[test]
fn a_failed_node_and_the_nodes_after_it_are_failed() {
    for parallel in [false, true] {
        let engine = engine();
        let (g, ids) = chain(&[(1.0, 0, false), (2.0, 0, true), (3.0, 0, false)]);
        let snap = GraphSnapshot::new(g, 0);
        let target = PortRef::new(ids[2], "height");
        let (plans, opts) = listen();
        let c = CancelToken::new();
        let failed = if parallel {
            ParallelExecutor::new(engine)
                .evaluate(&snap, &target, region(), &opts, &c)
                .result
                .is_err()
        } else {
            engine
                .evaluate(&snap, &target, region(), &opts, &c)
                .is_err()
        };
        assert!(failed);
        assert_eq!(runs(&plans.lock().unwrap()[0]), [Done, Failed, Failed]);
    }
}

#[test]
fn a_session_sends_one_progress_for_each_rung_and_none_after_a_cancel() {
    let s = PreviewSession::start(
        engine(),
        PreviewConfig {
            cap: 512,
            debounce: Duration::from_millis(1),
            keep: None,
        },
    )
    .unwrap();
    let request = |gate: i64, v: f64| {
        let (g, ids) = chain(&[(v, 0, false), (v, gate, false)]);
        PreviewRequest {
            graph: GraphSnapshot::new(g, 0),
            target: PortRef::new(ids[1], "height"),
            opts: EvalOpts::default(),
            dragging: false,
            also: Vec::new(),
            companions: Vec::new(),
        }
    };
    let next = |generation: u64| {
        wait("a progress", || {
            match s.recv_timeout(Duration::from_millis(5)) {
                Some(PreviewEvent::Progress {
                    generation: g,
                    res,
                    progress,
                }) if g == generation => Some((res, progress)),
                _ => None,
            }
        })
    };
    let first = s.request(request(3, 1.0));
    let (res, p) = next(first);
    assert_eq!((res, p.len()), (256, 2));
    wait("the gate", || (runs(&p) == [Done, Running]).then_some(()));
    // a new request: the old one never finishes, the new one has a progress of its own
    let second = s.request(request(4, 2.0));
    let (_, q) = next(second);
    wait("the gate", || (runs(&q) == [Done, Running]).then_some(()));
    assert_eq!(
        runs(&p),
        [Done, Waiting],
        "a cancelled node does not run and is not finished"
    );
    OPEN[4].store(true, Ordering::SeqCst);
    let (res, r) = next(second);
    assert_eq!((res, r.len()), (512, 2));
    assert_eq!(runs(&q), [Done; 2]);
    wait("the end", || {
        match s.recv_timeout(Duration::from_millis(5)) {
            Some(PreviewEvent::Finished { generation }) if generation == second => Some(()),
            Some(PreviewEvent::Progress { .. }) => panic!("more than one progress for a rung"),
            _ => None,
        }
    });
    assert_eq!(runs(&r), [Done; 2]);
}

#[test]
fn a_tiled_request_finishes_a_node_with_its_last_tile() {
    let ex = ParallelExecutor::new(engine());
    let (g, ids) = chain(&[(1.0, 0, false), (2.0, 0, false)]);
    let (plans, opts) = listen();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (s, p) = (seen.clone(), plans.clone());
    let topts = TiledOpts {
        tile_px: 32,
        window: Some(1),
        force: true,
        on_tile: Some(Arc::new(move |t: &TileReady| {
            let now = runs(&p.lock().unwrap()[0]);
            s.lock().unwrap().push((t.done, now));
        })),
        ..TiledOpts::default()
    };
    tiled::evaluate(
        &ex,
        &GraphSnapshot::new(g, 0),
        &PortRef::new(ids[1], "height"),
        region(),
        &opts,
        &topts,
        &CancelToken::new(),
    )
    .result
    .unwrap();
    assert_eq!(plans.lock().unwrap().len(), 1, "no event for each tile");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    for (done, states) in seen.iter() {
        let want = if *done == 4 { Done } else { Running };
        assert_eq!(states[..], [want; 2], "tile {done}");
    }
}

#[test]
fn a_tiled_node_is_finished_before_its_window_ends() {
    const GATE: i64 = 5;
    let ex = ParallelExecutor::new(engine());
    let (g, ids) = chain(&[(1.0, 0, false), (2.0, 0, false), (3.0, GATE, false)]);
    let (plans, opts) = listen();
    let opts = EvalOpts {
        threads: Some(4),
        ..opts
    };
    // one window for all four tiles
    let topts = TiledOpts {
        tile_px: 32,
        window: None,
        force: true,
        on_tile: None,
        ..TiledOpts::default()
    };
    let (snap, target) = (GraphSnapshot::new(g, 0), PortRef::new(ids[2], "height"));
    std::thread::scope(|s| {
        let c = CancelToken::new();
        let job =
            s.spawn(move || tiled::evaluate(&ex, &snap, &target, region(), &opts, &topts, &c));
        let p = wait("a plan", || plans.lock().unwrap().first().cloned());
        wait("the quick nodes are finished", || {
            (runs(&p) == [Done, Done, Running]).then_some(())
        });
        OPEN[GATE as usize].store(true, Ordering::SeqCst);
        job.join().unwrap().result.unwrap();
        assert_eq!(runs(&p), [Done; 3]);
    });
}

/// A long, low world, so a tiled world field needs few pixels.
fn strip() -> WorldInfo {
    let mut w = WorldInfo::default();
    w.rect.max.y = w.rect.max.x / 64.0;
    w
}

#[test]
fn a_tiled_request_counts_only_what_a_world_field_does_not_have_in_the_cache() {
    // the world field is a direct request, and a tiled request of its own
    for (world, res, tile_px) in [(WorldInfo::default(), 256, 32), (strip(), 4160, 32)] {
        let ex = ParallelExecutor::new(engine());
        let (mut g, ids) = chain(&[(1.0, 0, false), (2.0, 0, false), (3.0, 0, false)]);
        let mut add = |from: NodeId| {
            let id = g.add_node(NodeDoc::new("np.reach"));
            g.connect(Edge {
                from: PortRef::new(from, "height"),
                to: PortRef::new(id, "a"),
                slot: 0,
            })
            .unwrap();
            id
        };
        // a world field that needs another one
        let first = add(ids[2]);
        let last = add(first);
        for (round, changed) in [(0, None), (1, Some(last)), (2, Some(first))] {
            if let Some(n) = changed {
                let n = g.nodes.get_mut(&n).unwrap();
                n.params.set("v", ParamValue::Float(f64::from(round)));
            }
            let (plans, opts) = listen();
            let opts = EvalOpts {
                world: world.clone(),
                ..opts
            };
            let topts = TiledOpts {
                tile_px,
                window: Some(4),
                force: true,
                on_tile: None,
                ..TiledOpts::default()
            };
            let out = tiled::evaluate(
                &ex,
                &GraphSnapshot::new(g.clone(), 0),
                &PortRef::new(last, "height"),
                world.preview_region(res),
                &opts,
                &topts,
                &CancelToken::new(),
            );
            out.result.unwrap();
            assert!(!out.stats.world_fields.is_empty());
            let timings = out.report.timings.iter();
            let mut ran: Vec<NodeId> = timings
                .filter(|t| !t.cached && t.what == "eval")
                .map(|t| t.node)
                .collect();
            let plans = plans.lock().unwrap();
            assert_eq!(plans.len(), 1);
            let mut listed: Vec<NodeId> = plans[0].states().map(|(n, _)| n).collect();
            ran.sort();
            ran.dedup();
            listed.sort();
            assert_eq!(listed, ran, "round {round} at {res} px");
            assert_eq!(plans[0].done(), listed.len());
            let want = [5, 1, 2][round as usize];
            assert_eq!(listed.len(), want, "round {round} at {res} px");
        }
    }
}
