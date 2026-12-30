//! Low free memory (the cap of the memory watch) slows work down; it does not fail it, and it
//! never changes a bit of a result.
//!
//! Run: `cargo test -p terrane-core --test low_memory`. The large node needs 2 GiB of free memory:
//! `-- --ignored --nocapture`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::{ExecOutcome, ParallelExecutor};
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::Node;
use terrane_core::params::{ParamSpec, ParamValue};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

const MIB: u64 = 1 << 20;
const OUT: &[OutputSpec] = &[OutputSpec::new("height", "Height", PortKind::Height)];

static SOURCE_PARAMS: &[ParamSpec] = &[ParamSpec::float("v", "Value", -1e6, 1e6, 0.0)];
static SOURCE: NodeSpec = NodeSpec {
    params: SOURCE_PARAMS,
    outputs: OUT,
    ..NodeSpec::new("x.source", "Source", "x")
};
struct Source;
impl Node for Source {
    fn spec(&self) -> &'static NodeSpec {
        &SOURCE
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let v = ctx.p().float32("v")?;
        let f = Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
            v + 0.25 * x as f32 + 0.1 * y as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

/// What the heavy jobs saw, and what they do to the budget.
#[derive(Default)]
struct Watch {
    now: AtomicU64,
    most: AtomicU64,
    started: AtomicU64,
    /// Job number (from 1) at which the computer has memory again; 0: never.
    free_at: AtomicU64,
    /// The most jobs at a time after that.
    most_after: AtomicU64,
}

static HEAVY: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("a", "A", PortKind::Height)],
    outputs: OUT,
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 10.0,
        mem_layers: 4,
    },
    ..NodeSpec::new("x.heavy", "Heavy", "x")
};
/// Four scratch layers and the output from the budget, 10 ms of work.
struct Heavy {
    watch: Arc<Watch>,
    budget: Budget,
}
impl Node for Heavy {
    fn spec(&self) -> &'static NodeSpec {
        &HEAVY
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let w = &self.watch;
        let now = w.now.fetch_add(1, Ordering::SeqCst) + 1;
        w.most.fetch_max(now, Ordering::SeqCst);
        let number = w.started.fetch_add(1, Ordering::SeqCst) + 1;
        let free_at = w.free_at.load(Ordering::SeqCst);
        if free_at > 0 && number >= free_at {
            self.budget.set_cap(u64::MAX);
            w.most_after.fetch_max(now, Ordering::SeqCst);
        }
        let done = (|| {
            let r = ctx.region();
            let scratch = (0..4)
                .map(|_| ctx.try_alloc(FieldKind::Scalar))
                .collect::<Result<Vec<_>, _>>()?;
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let a = a.crop(&r)?;
            let mut o = ctx.try_alloc(FieldKind::Height)?;
            for (o, a) in o.data_mut().iter_mut().zip(a.data()) {
                *o = 2.0 * a + 1.0 + scratch[0].data()[0];
            }
            std::thread::sleep(Duration::from_millis(10));
            ctx.set("height", o);
            Ok(())
        })();
        w.now.fetch_sub(1, Ordering::SeqCst);
        done
    }
}

static MIX: NodeSpec = NodeSpec {
    inputs: &[
        InputSpec::new("a", "A", PortKind::Height),
        InputSpec::new("b", "B", PortKind::Height),
    ],
    outputs: OUT,
    ..NodeSpec::new("x.mix", "Mix", "x")
};
struct Mix;
impl Node for Mix {
    fn spec(&self) -> &'static NodeSpec {
        &MIX
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
        let b = ctx.field("b").ok_or(NodeError::MissingInput("b".into()))?;
        let (a, b) = (a.crop(&r)?, b.crop(&r)?);
        let mut o = ctx.try_alloc(FieldKind::Height)?;
        for ((o, a), b) in o.data_mut().iter_mut().zip(a.data()).zip(b.data()) {
            *o = 0.75 * a + 0.5 * b;
        }
        ctx.set("height", o);
        Ok(())
    }
}

struct Rig {
    exec: ParallelExecutor,
    watch: Arc<Watch>,
}

impl Rig {
    fn new(limit: u64, cap: u64) -> Self {
        let budget = Budget::new(limit);
        budget.set_cap(cap);
        let watch = Arc::new(Watch::default());
        let mut reg = Registry::new();
        reg.add(Source);
        reg.add(Mix);
        reg.add(Heavy {
            watch: watch.clone(),
            budget: budget.clone(),
        });
        assert!(reg.problems().is_empty(), "{:?}", reg.problems());
        Self {
            exec: ParallelExecutor::new(Arc::new(Engine::new(Arc::new(reg), budget))),
            watch,
        }
    }

    fn run(&self, g: &(GraphSnapshot, NodeId), side: u32, threads: u32) -> ExecOutcome {
        let o = EvalOpts {
            fuse: false,
            threads: Some(threads),
            ..EvalOpts::default()
        };
        self.exec.evaluate(
            &g.0,
            &PortRef::new(g.1, "height"),
            Region::on_grid(1.0, 0, 0, side, side),
            &o,
            &CancelToken::new(),
        )
    }

    fn budget(&self) -> &Budget {
        self.exec.engine().budget()
    }
}

/// `count` branches source -> heavy, joined by a tree of mixes.
fn wide(count: usize) -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let wire = |g: &mut GraphDoc, a: NodeId, b: NodeId, port: &str| {
        g.connect(Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, port),
            slot: 0,
        })
        .unwrap();
    };
    let mut level: Vec<NodeId> = (0..count)
        .map(|i| {
            let mut n = NodeDoc::new("x.source");
            n.params.set("v", ParamValue::Float(i as f64));
            let s = g.add_node(n);
            let h = g.add_node(NodeDoc::new("x.heavy"));
            wire(&mut g, s, h, "a");
            h
        })
        .collect();
    while level.len() > 1 {
        level = level
            .chunks(2)
            .map(|p| {
                let m = g.add_node(NodeDoc::new("x.mix"));
                wire(&mut g, p[0], m, "a");
                wire(&mut g, p[1], m, "b");
                m
            })
            .collect();
    }
    let t = level[0];
    (GraphSnapshot::new(g, 0), t)
}

fn field(d: &Data) -> Arc<Field> {
    d.as_field().cloned().unwrap()
}

/// A step got no memory (the request itself can say that its target waits for that node).
fn out_of_budget(o: &ExecOutcome) -> bool {
    let no_memory = |e: &NodeError| matches!(e, NodeError::OutOfBudget { .. });
    o.report.failures.values().any(|f| no_memory(&f.error))
}

#[test]
fn a_cap_below_one_output_gives_the_same_bits_with_one_heavy_job_at_a_time() {
    // One layer is 256 KiB, one heavy job 1.25 MiB.
    let g = wide(8);
    let free = Rig::new(1 << 30, u64::MAX).run(&g, 256, 4);
    let free = field(free.result.as_ref().unwrap());
    for cap in [100 << 10, MIB, 2 * MIB] {
        for threads in [1, 4] {
            let r = Rig::new(1 << 30, cap);
            let o = r.run(&g, 256, threads);
            let peak = r.budget().peak();
            println!(
                "cap {} KiB, {threads} threads: ok {}, out of budget {}, forced starts {}, \
                 charges above the cap {}, most heavy jobs {}, peak {} KiB",
                cap >> 10,
                o.result.is_ok(),
                out_of_budget(&o),
                o.exec.sched.forced_starts,
                r.exec.engine().cache().stats().over_cap,
                r.watch.most.load(Ordering::SeqCst),
                peak >> 10
            );
            assert!(field(o.result.as_ref().unwrap()).bits_eq(&free));
            assert_eq!(r.budget().set_limit_value(), 1 << 30);
            if cap <= MIB {
                assert_eq!(r.watch.most.load(Ordering::SeqCst), 1);
            }
        }
    }
}

#[test]
fn the_set_limit_still_refuses_a_step_that_does_not_fit_it() {
    let g = wide(1);
    for cap in [u64::MAX, 50 << 10] {
        for threads in [1, 4] {
            let r = Rig::new(200 << 10, cap);
            let o = r.run(&g, 256, threads);
            assert!(out_of_budget(&o), "{:?}", o.result);
        }
    }
}

#[test]
fn more_jobs_start_when_memory_is_free_again() {
    let g = wide(16);
    let r = Rig::new(1 << 30, MIB);
    r.watch.free_at.store(5, Ordering::SeqCst);
    let o = r.run(&g, 256, 4);
    assert!(o.result.is_ok(), "{:?}", o.result);
    let after = r.watch.most_after.load(Ordering::SeqCst);
    println!("most heavy jobs after the cap is gone: {after}");
    assert!(after >= 2, "the low cap does not hold for the whole run");
}

#[test]
fn a_value_above_the_cap_leaves_the_cache_first() {
    let g = wide(4);
    let r = Rig::new(1 << 30, MIB);
    assert!(r.run(&g, 256, 4).result.is_ok());
    // nothing runs now: what stays in the budget is only the cache, and the watch can empty it
    let cache = r.exec.engine().cache();
    assert_eq!(cache.bytes(), r.budget().used());
    assert_eq!(cache.stats().pinned, 0);
    cache.shrink_to(0);
    assert_eq!(r.budget().used(), 0);
}

#[test]
#[ignore = "needs 2 GiB of free memory"]
fn a_preview_of_a_large_node_works_with_the_lowest_cap() {
    // One layer of 8192 x 8192 is 256 MiB, so one heavy job is 1.25 GiB. The lowest cap of the
    // memory watch is 1 GiB.
    let g = wide(2);
    let r = Rig::new(8 << 30, 1 << 30);
    let o = r.run(&g, 8192, 4);
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    println!(
        "ok {}, out of budget {}, most heavy jobs {}, peak budget {} MiB, {}",
        o.result.is_ok(),
        out_of_budget(&o),
        r.watch.most.load(Ordering::SeqCst),
        r.budget().peak() >> 20,
        status
            .lines()
            .find(|l| l.starts_with("VmHWM"))
            .unwrap_or("")
    );
    assert!(o.result.is_ok(), "{:?}", o.result);
    assert_eq!(r.watch.most.load(Ordering::SeqCst), 1);
}
