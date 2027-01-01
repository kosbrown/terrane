//! A Global node without `NodeSpec::reads_parent` runs only the level of the request. These
//! tests compare the bits with the same node with the flag, which gets every level.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::{Engine, StepKind};
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{GlobalState, Node, SimState};
use terrane_core::params::{ParamSpec, ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec, Upsample};

const HEIGHT: OutputSpec = OutputSpec::new("height", "Height", PortKind::Height);
const IN: &[InputSpec] = &[InputSpec::new("a", "A", PortKind::Height)];
const GLOBAL: Locality = Locality::Global {
    base_res: 16,
    default_res: 64,
    max_res: 8192,
};

static NOISE: NodeSpec = NodeSpec {
    outputs: &[HEIGHT],
    locality: Locality::Halo,
    ..NodeSpec::new("t.noise", "Noise", "t")
};
/// A value for each world point; not the same on two grids.
struct Noise(Arc<AtomicUsize>);
impl Node for Noise {
    fn spec(&self) -> &'static NodeSpec {
        &NOISE
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        self.0.fetch_add(1, SeqCst);
        let r = ctx.region();
        let [ox, oy] = ctx.world_px();
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (x, y) = (ox + i64::from(x), oy + i64::from(y));
            let n = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663)).rem_euclid(10_007);
            (n as f64 * 0.01 + x as f64 * r.px * 0.05) as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

static BLUR: NodeSpec = NodeSpec {
    params: &[ParamSpec::float("r", "Radius", 0.0, 1e5, 300.0)],
    inputs: IN,
    outputs: &[HEIGHT],
    locality: Locality::Halo,
    ..NodeSpec::new("t.mean", "Mean", "t")
};
/// The mean of four points at the distance `r`.
struct Blur;
impl Node for Blur {
    fn spec(&self) -> &'static NodeSpec {
        &BLUR
    }
    fn halo_m(&self, p: &Params, _px: f64, _input: &str) -> f64 {
        p.float("r").unwrap_or(0.0)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let a = ctx.field("a").unwrap().clone();
        let d = terrane_core::node::halo_px(ctx.p().float("r")?, r.px) as i64;
        let [ox, oy] = a.region.offset_of(&r).unwrap();
        let at = |x: i64, y: i64| a.get(x as u32, y as u32, 0).unwrap();
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (x, y) = (i64::from(x) + i64::from(ox), i64::from(y) + i64::from(oy));
            (at(x - d, y) + at(x + d, y) + at(x, y - d) + at(x, y + d)) * 0.25
        });
        ctx.set("height", f);
        Ok(())
    }
}

struct Mean(f32);
impl SimState for Mean {
    fn bytes(&self) -> u64 {
        4
    }
}
/// A simulation: `height = input + mean of the prepared input`, and its margin in the input.
struct Sim(&'static NodeSpec);
impl Node for Sim {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn halo_m(&self, _p: &Params, px: f64, _input: &str) -> f64 {
        3.0 * px
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let a = ctx.field("a").unwrap().data();
        let sum: f64 = a.iter().map(|v| f64::from(*v)).sum();
        Ok(GlobalState::new(Mean((sum / a.len() as f64) as f32)))
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let m = ctx.global::<Mean>().unwrap().0;
        let a = ctx.field("a").unwrap();
        // the size and the edge of the input are in the result, so another input region shows
        let edge = a.w() as f32 * 1e-3 + a.data()[0] * 1e-4;
        let mut f = a.crop(&ctx.region())?;
        let level = ctx.level().ratio_to_parent as f32;
        f.data_mut().iter_mut().for_each(|v| *v += m + edge + level);
        ctx.set("height", f);
        Ok(())
    }
}

static READS: NodeSpec = NodeSpec {
    inputs: IN,
    outputs: &[HEIGHT],
    locality: GLOBAL,
    ..NodeSpec::new("t.reads", "Reads", "t")
};
/// Reads its parent, but the spec does not say so.
struct Reads;
impl Node for Reads {
    fn spec(&self) -> &'static NodeSpec {
        &READS
    }
    fn prepare(&self, _ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        Ok(GlobalState::new(Mean(0.0)))
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let _ = ctx.parent("height");
        let f = ctx.field("a").unwrap().crop(&ctx.region())?;
        ctx.set("height", f);
        Ok(())
    }
}

const fn sim(id: &'static str, upsample: Upsample, plain: bool, reads_parent: bool) -> NodeSpec {
    const SMOOTH: &[OutputSpec] = &[HEIGHT];
    const DELTA: &[OutputSpec] = &[HEIGHT.upsample(Upsample::DeltaOf("a"))];
    NodeSpec {
        inputs: IN,
        outputs: match upsample {
            Upsample::DeltaOf(_) => DELTA,
            _ => SMOOTH,
        },
        locality: GLOBAL,
        plain_prepare: plain,
        reads_parent,
        ..NodeSpec::new(id, "Sim", "t")
    }
}

/// `smooth`, `delta` and `plain` simulations; `all`: with the flag.
fn engine(all: bool) -> (Engine, Arc<AtomicUsize>) {
    let noise = Arc::new(AtomicUsize::new(0));
    let mut r = Registry::new();
    r.add(Noise(noise.clone()));
    r.add(Blur);
    r.add(Reads);
    for spec in [
        sim("t.smooth", Upsample::Smooth, false, all),
        sim("t.delta", Upsample::DeltaOf("a"), false, all),
        sim("t.plain", Upsample::Smooth, true, all),
    ] {
        r.add(Sim(Box::leak(Box::new(spec))));
    }
    assert!(r.problems().is_empty(), "{:?}", r.problems());
    (Engine::new(Arc::new(r), Budget::new(1 << 30)), noise)
}

fn add(g: &mut GraphDoc, ty: &str, from: Option<NodeId>) -> NodeId {
    let id = g.add_node(NodeDoc::new(ty));
    if let Some(f) = from {
        g.edges.push(Edge {
            from: PortRef::new(f, "height"),
            to: PortRef::new(id, "a"),
            slot: 0,
        });
    }
    id
}

fn bits(d: &Data) -> (Region, Vec<u32>) {
    let f = d.as_field().unwrap();
    (f.region, f.data().iter().map(|v| v.to_bits()).collect())
}

/// A small generator of test numbers.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005) ^ (self.0 >> 29) ^ 0x9e37;
        (self.0 >> 20) % n
    }
}

/// Random chains and regions: every result of the plan without the levels, with and without
/// companions, has the bits of the plan with all levels.
#[test]
fn the_bits_are_those_of_the_plan_with_all_levels() {
    let kinds = ["t.smooth", "t.delta", "t.plain", "t.mean"];
    let mut rng = Rng(7);
    let mut mirrored = 0;
    for case in 0..160 {
        let mut g = GraphDoc::new();
        let mut ids = vec![add(&mut g, "t.noise", None)];
        for _ in 0..3 + rng.below(4) {
            let from = ids[rng.below(ids.len() as u64) as usize];
            let id = add(&mut g, kinds[rng.below(4) as usize], Some(from));
            let doc = g.nodes.get_mut(&id).unwrap();
            if doc.type_id == "t.mean" {
                let r = 100.0 + rng.below(900) as f64;
                doc.params.set("r", ParamValue::Float(r));
            } else if rng.below(5) == 0 {
                doc.override_res = Some(64 << rng.below(3));
            }
            ids.push(id);
        }
        let port = |id: NodeId| PortRef::new(id, "height");
        let target = port(ids[ids.len() - 1]);
        let companions: Vec<PortRef> = (0..rng.below(3))
            .map(|_| port(ids[rng.below(ids.len() as u64) as usize]))
            .collect();
        let g = GraphSnapshot::new(g, 0);
        let o = EvalOpts {
            threads: Some([1, 2, 4, 7][case % 4]),
            ..EvalOpts::build(16 << rng.below(3))
        };
        let whole = o.world.grid_region(128 << rng.below(2));
        let r = match rng.below(3) {
            0 => whole,
            _ => Region::on_grid(
                whole.px,
                rng.below(64) as i64,
                rng.below(64) as i64,
                1 + rng.below(63) as u32,
                1 + rng.below(63) as u32,
            ),
        };
        let run = |all: bool| {
            let (e, _) = engine(all);
            let (out, _, comps) = e.evaluate_with_companions(
                &g,
                &target,
                &[],
                &companions,
                r,
                &o,
                &CancelToken::new(),
            );
            let mut v = vec![bits(&out.result.unwrap())];
            v.extend(comps.into_iter().map(|(_, d)| bits(&d.unwrap())));
            let snap = Engine::snapshot(&o, r);
            let plan = e.plan_with_companions(&g, &target, &companions, r, &o, &snap);
            (v, plan.unwrap().0)
        };
        let ((new, plan), (old, _)) = (run(false), run(true));
        assert!(
            new == old,
            "case {case}: {:?} {companions:?} {r:?}",
            g.doc()
        );
        let mirror = |k: &StepKind| format!("{k:?}").contains("MirrorExtend");
        mirrored += usize::from(plan.steps.iter().any(|s| mirror(&s.kind)));
        // companions do not change the key of the target
        let alone = engine(false).0.plan(&g, &target, r, &o).unwrap();
        assert_eq!(alone.steps[alone.target].key, plan.steps[plan.target].key);
    }
    assert!(mirrored > 10, "only {mirrored} cases take a mirrored step");
}

#[test]
fn a_chain_of_simulations_runs_each_one_once() {
    let mut g = GraphDoc::new();
    let noise = add(&mut g, "t.noise", None);
    let first = add(&mut g, "t.smooth", Some(noise));
    let second = add(&mut g, "t.smooth", Some(first));
    let g = GraphSnapshot::new(g, 0);
    let o = EvalOpts::build(64);
    let r = o.world.grid_region(256);
    let steps = |all: bool, kind: StepKind| {
        let plan = engine(all)
            .0
            .plan(&g, &PortRef::new(second, "height"), r, &o)
            .unwrap();
        [first, second].map(|n| plan.steps_of(n).filter(|(_, s)| s.kind == kind).count())
    };
    assert_eq!(steps(false, StepKind::Prepare), [1, 1]);
    assert_eq!(steps(true, StepKind::Prepare), [2, 1]);
    // the second needs the first on its own pixels and, for its simulation, on half of S
    assert_eq!(steps(false, StepKind::Eval), [2, 1]);
    let (e, count) = engine(false);
    e.evaluate(
        &g,
        &PortRef::new(second, "height"),
        r,
        &o,
        &CancelToken::new(),
    )
    .unwrap();
    let new = count.load(SeqCst);
    let (e, count) = engine(true);
    e.evaluate(
        &g,
        &PortRef::new(second, "height"),
        r,
        &o,
        &CancelToken::new(),
    )
    .unwrap();
    assert!(new < count.load(SeqCst));
}

#[test]
fn reading_the_parent_without_the_flag_is_an_error() {
    let (e, _) = engine(false);
    let mut g = GraphDoc::new();
    let noise = add(&mut g, "t.noise", None);
    let reads = add(&mut g, "t.reads", Some(noise));
    let g = GraphSnapshot::new(g, 0);
    let o = EvalOpts::build(64);
    for res in [32, 64, 256] {
        let r = o.world.grid_region(res);
        let d = e.evaluate(
            &g,
            &PortRef::new(reads, "height"),
            r,
            &o,
            &CancelToken::new(),
        );
        let text = d.unwrap_err().to_string();
        assert!(text.contains("reads_parent"), "{res}: {text}");
    }
}
