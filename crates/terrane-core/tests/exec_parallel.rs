//! E1d definition of done: the parallel plan executor against the sequential reference executor,
//! parallel branches, the memory gate, GPU faults with the MockExecutor (direct and tiled), backend
//! tags in the cache, one backend per node over a preview ladder, and the structure rule.
//!
//! Owner: E1d. Run: `cargo test -p terrane-core --test exec_parallel`.

#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::backend::{BackendTag, MockExecutor};
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::{Engine, StepKind};
use terrane_core::eval::exec::{ParallelExecutor, context_closure};
use terrane_core::eval::mask_blend::{MASK_PORT, STRENGTH_PARAM};
use terrane_core::eval::request::{CancelToken, EvalError, EvalOpts, NodeStatus};
use terrane_core::eval::sched::{JobCtx, JobGraph, JobSpec, Lane, NeverCancel};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    ComputePolicy, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuJob, GpuKernel, GpuKernelSpec,
    GpuOutput, GpuSetup, GpuStatus, GpuTol, SelfTest, TolScale,
};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{GlobalState, InputPlan, InputRequest, Node, SimState, halo_px};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

// ---------------------------------------------------------------------------------------------
// Stub nodes
// ---------------------------------------------------------------------------------------------

static P_V: &[ParamSpec] = &[
    ParamSpec::float("v", "Value", -1e6, 1e6, 0.0),
    ParamSpec::float("slope", "Slope", -1e3, 1e3, 0.25),
];
static CONST: NodeSpec = NodeSpec {
    params: P_V,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("x.konst", "Const", "x")
};
/// Pointwise source: v + slope * x + 0.5 * slope * y (world pixel indices).
struct Konst(Arc<AtomicUsize>);
impl Node for Konst {
    fn spec(&self) -> &'static NodeSpec {
        &CONST
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let v = ctx.p().float32("v")?;
        let s = ctx.p().float32("slope")?;
        let [ox, oy] = ctx.world_px();
        let f = Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
            v + s * (ox + x as i64) as f32 + 0.5 * s * (oy + y as i64) as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

static P_K: &[ParamSpec] = &[ParamSpec::float("k", "Add", -1e6, 1e6, 1.0)];
static ADD: NodeSpec = NodeSpec {
    params: P_K,
    inputs: &[InputSpec::new("a", "A", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    maskable: true,
    primary: Some(("a", "height")),
    ..NodeSpec::new("x.add", "Add", "x")
};
/// Pointwise: a * 1.0001 + k.
struct Add;
impl Node for Add {
    fn spec(&self) -> &'static NodeSpec {
        &ADD
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let k = ctx.p().float32("k")?;
        let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
        let mut o = a.crop(&ctx.region())?;
        for v in o.data_mut() {
            *v = *v * 1.0001 + k;
        }
        ctx.set("height", o);
        Ok(())
    }
}

static MIX: NodeSpec = NodeSpec {
    params: P_K,
    inputs: &[
        InputSpec::new("a", "A", PortKind::Height),
        InputSpec::new("b", "B", PortKind::Height),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("x.mix", "Mix", "x")
};
/// Pointwise: 0.75 a + 0.5 b + k.
struct Mix;
impl Node for Mix {
    fn spec(&self) -> &'static NodeSpec {
        &MIX
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let k = ctx.p().float32("k")?;
        let r = ctx.region();
        let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
        let b = ctx.field("b").ok_or(NodeError::MissingInput("b".into()))?;
        let a = a.crop(&r)?;
        let b = b.crop(&r)?;
        let mut o = ctx.alloc(FieldKind::Height);
        for ((o, a), b) in o.data_mut().iter_mut().zip(a.data()).zip(b.data()) {
            *o = 0.75 * a + 0.5 * b + k;
        }
        ctx.set("height", o);
        Ok(())
    }
}

static P_BLUR: &[ParamSpec] = &[
    ParamSpec::float("r", "Radius m", 0.0, 1e6, 2.0),
    ParamSpec::new(
        "align",
        "Align",
        ParamKind::Int {
            min: 1,
            max: 64,
            default: 8,
        },
    ),
];
static BLUR: NodeSpec = NodeSpec {
    params: P_BLUR,
    inputs: &[InputSpec::new("a", "A", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Halo,
    ..NodeSpec::new("x.blur", "Blur", "x")
};
/// Halo: box mean of radius ceil(r/px); needs an aligned input region.
struct Blur;
impl Node for Blur {
    fn spec(&self) -> &'static NodeSpec {
        &BLUR
    }
    fn halo_m(&self, p: &Params, _px: f64, _input: &str) -> f64 {
        p.float("r").unwrap_or(0.0)
    }
    fn align_px(&self, p: &Params) -> u32 {
        p.int("align").unwrap_or(1) as u32
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
        if !a.region.is_aligned(self.align_px(ctx.p())) {
            return Err(NodeError::Contract("input not aligned".into()));
        }
        let r = ctx.region();
        let rad = halo_px(ctx.p().float("r")?, r.px) as i64;
        let [ax, ay] = a
            .region
            .offset_of(&r)
            .ok_or(NodeError::Contract("no cover".into()))?;
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let mut s = 0.0f64;
            let mut n = 0.0f64;
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    s += a.get_clamped(ax as i64 + x as i64 + dx, ay as i64 + y as i64 + dy, 0)
                        as f64;
                    n += 1.0;
                }
            }
            (s / n) as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

static PULL: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("a", "A", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pull,
    ..NodeSpec::new("x.pull", "Pull", "x")
};
/// Pull: the output pixel reads the input 3 px to the east.
struct Pull;
impl Node for Pull {
    fn spec(&self) -> &'static NodeSpec {
        &PULL
    }
    fn input_regions(&self, _p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        let [x, y] = out.world_px();
        InputPlan::Explicit(vec![InputRequest {
            input: "a",
            region: Region::on_grid(out.px, x + 3, y, out.w, out.h),
            lod: 0,
        }])
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let [x, y] = r.world_px();
        let src = ctx.fetch("a", Region::on_grid(r.px, x + 3, y, r.w, r.h))?;
        let mut f = Field::new(FieldKind::Height, r);
        f.data_mut().copy_from_slice(src.data());
        ctx.set("height", f);
        Ok(())
    }
}

struct Mean(f64);
impl SimState for Mean {
    fn bytes(&self) -> u64 {
        8
    }
}
static P_SIM: &[ParamSpec] = &[ParamSpec::float("gain", "Gain", 0.0, 10.0, 1.0)];
static SIM: NodeSpec = NodeSpec {
    params: P_SIM,
    inputs: &[InputSpec::new("a", "A", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    context_inputs: &["a"],
    locality: Locality::Global {
        base_res: 64,
        default_res: 256,
        max_res: 8192,
    },
    reads_parent: true,
    ..NodeSpec::new("x.sim", "Sim", "x")
};
/// Global: prepare = mean of the input; tile phase = input + mean * gain (+ parent check).
struct Sim(Arc<AtomicUsize>);
impl Node for Sim {
    fn spec(&self) -> &'static NodeSpec {
        &SIM
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
        let m = a.data().iter().map(|v| *v as f64).sum::<f64>() / a.data().len() as f64;
        Ok(GlobalState::new(Mean(m)))
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let m = ctx
            .global::<Mean>()
            .ok_or(NodeError::Contract("no state".into()))?
            .0;
        if ctx.coarse("a").is_none() {
            return Err(NodeError::Contract("no coarse input".into()));
        }
        let detail = ctx.parent("height").map_or(0.0, |p| p.data()[0] * 1e-3);
        let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
        let mut o = a.crop(&ctx.region())?;
        let g = ctx.p().float("gain")?;
        for v in o.data_mut() {
            *v += (m * g) as f32 + detail;
        }
        ctx.set("height", o);
        Ok(())
    }
}

static FAIL: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("a", "A", PortKind::Height).optional()],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("x.fail", "Fail", "x")
};
struct Fail;
impl Node for Fail {
    fn spec(&self) -> &'static NodeSpec {
        &FAIL
    }
    fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
        Err(NodeError::Failed("broken on purpose".into()))
    }
}

static P_SLEEP: &[ParamSpec] = &[
    ParamSpec::float("v", "Value", -1e6, 1e6, 0.0),
    ParamSpec::new(
        "ms",
        "Milliseconds",
        ParamKind::Int {
            min: 0,
            max: 100_000,
            default: 100,
        },
    ),
];
static SLEEPY: NodeSpec = NodeSpec {
    params: P_SLEEP,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("x.sleepy", "Sleepy", "x")
};
/// A sequential source: sleeps `ms` (checking cancel every millisecond), then fills v.
struct Sleepy;
impl Node for Sleepy {
    fn spec(&self) -> &'static NodeSpec {
        &SLEEPY
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let ms = ctx.p().int("ms")?;
        for _ in 0..ms {
            ctx.cancelled()?;
            std::thread::sleep(Duration::from_millis(1));
        }
        let v = ctx.p().float32("v")?;
        ctx.set("height", Field::filled(FieldKind::Height, ctx.region(), v));
        Ok(())
    }
}

static HEAVY: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("a", "A", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 10.0,
        mem_layers: 4,
    },
    ..NodeSpec::new("x.heavy", "Heavy", "x")
};
/// Allocates 4 scratch layers and its output through the budget, works 20 ms, gives 2a + 1.
struct Heavy(Arc<AtomicU64>, Arc<AtomicU64>);
impl Node for Heavy {
    fn spec(&self) -> &'static NodeSpec {
        &HEAVY
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let now = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        self.1.fetch_max(now, Ordering::SeqCst);
        let r = ctx.region();
        let scratch: Vec<Field> = (0..4)
            .map(|_| ctx.try_alloc(FieldKind::Scalar))
            .collect::<Result<_, _>>()?;
        let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
        let a = a.crop(&r)?;
        let mut o = ctx.try_alloc(FieldKind::Height)?;
        for (o, a) in o.data_mut().iter_mut().zip(a.data()) {
            *o = 2.0 * a + 1.0 + scratch[0].data()[0];
        }
        std::thread::sleep(Duration::from_millis(20));
        self.0.fetch_sub(1, Ordering::SeqCst);
        ctx.set("height", o);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// GPU kernel and a failing executor
// ---------------------------------------------------------------------------------------------

static KOUT: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];
static KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: KOUT,
    min_px: 128,
    ..GpuKernelSpec::new("x.konst", 1, 1)
};
/// A "kernel" for Konst that writes v + 1000 everywhere (so tests see where a value came from).
/// It dispatches one program, so dispatch faults can be injected.
struct KonstKernel;
impl GpuKernel for KonstKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &KSPEC
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let v = ctx
            .p()
            .float32("v")
            .map_err(|e| GpuError::Validation(e.to_string()))?;
        let r = ctx.region();
        let p = gx.program("x.konst", &["// mock"], "main")?;
        let out = gx.alloc(r.w, r.h, 1)?;
        gx.dispatch_rows(
            p,
            &[terrane_core::gpu::types::GpuBind::read_write(out)],
            &[],
            [r.w, r.h],
        )?;
        ctx.set("height", Field::filled(FieldKind::Height, r, v + 1000.0));
        Ok(())
    }
}
static KERNEL: KonstKernel = KonstKernel;
const GPU_VALUE_OFFSET: f32 = 1000.0;

/// A mock executor that fails the n-th job (1-based) with `error`.
struct FailAt {
    inner: MockExecutor,
    at: u64,
    error: GpuError,
    runs: AtomicU64,
    threads: Mutex<BTreeSet<String>>,
}
impl FailAt {
    fn new(at: u64, error: GpuError) -> Self {
        Self {
            inner: MockExecutor::discrete(),
            at,
            error,
            runs: AtomicU64::new(0),
            threads: Mutex::new(BTreeSet::new()),
        }
    }
}
impl GpuExecutor for FailAt {
    fn caps(&self) -> &GpuCaps {
        self.inner.caps()
    }
    fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest {
        self.inner.selftest(type_id, kernel_version)
    }
    fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
        self.threads.lock().unwrap().insert(
            std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string(),
        );
        let n = self.runs.fetch_add(1, Ordering::SeqCst) + 1;
        if n == self.at {
            return Err(self.error.clone());
        }
        self.inner.run(reserve_bytes, job)
    }
    fn shrink(&self, bytes: u64) {
        self.inner.shrink(bytes)
    }
    fn status(&self) -> GpuStatus {
        self.inner.status()
    }
}

fn gpu_opts(exec: Arc<dyn GpuExecutor>, policy: ComputePolicy) -> EvalOpts {
    let mut kreg = GpuRegistry::with_specs([&CONST]);
    kreg.attach(&KERNEL);
    let setup =
        GpuSetup::new(exec, Arc::new(kreg), policy, Arc::new(StaticCost)).with_strict(false);
    EvalOpts {
        compute: Some(setup),
        ..EvalOpts::default()
    }
}

// ---------------------------------------------------------------------------------------------
// Rig and graphs
// ---------------------------------------------------------------------------------------------

struct Rig {
    exec: ParallelExecutor,
    konst: Arc<AtomicUsize>,
    prepares: Arc<AtomicUsize>,
    heavy_max: Arc<AtomicU64>,
}

fn rig(budget: u64) -> Rig {
    let konst = Arc::new(AtomicUsize::new(0));
    let prepares = Arc::new(AtomicUsize::new(0));
    let heavy_now = Arc::new(AtomicU64::new(0));
    let heavy_max = Arc::new(AtomicU64::new(0));
    let mut reg = Registry::new();
    reg.add(Konst(konst.clone()));
    reg.add(Add);
    reg.add(Mix);
    reg.add(Blur);
    reg.add(Pull);
    reg.add(Sim(prepares.clone()));
    reg.add(Fail);
    reg.add(Sleepy);
    reg.add(Heavy(heavy_now, heavy_max.clone()));
    assert!(reg.problems().is_empty(), "{:?}", reg.problems());
    let engine = Arc::new(Engine::new(Arc::new(reg), Budget::new(budget)));
    Rig {
        exec: ParallelExecutor::new(engine),
        konst,
        prepares,
        heavy_max,
    }
}

const GB: u64 = 1 << 30;

fn wire(g: &mut GraphDoc, a: NodeId, b: NodeId, bp: &str) {
    g.connect(Edge {
        from: PortRef::new(a, "height"),
        to: PortRef::new(b, bp),
        slot: 0,
    })
    .unwrap();
}

fn node(ty: &str, params: &[(&str, ParamValue)]) -> NodeDoc {
    let mut n = NodeDoc::new(ty);
    for (k, v) in params {
        n.params.set(*k, v.clone());
    }
    n
}

fn konst(g: &mut GraphDoc, v: f64) -> NodeId {
    g.add_node(node("x.konst", &[("v", ParamValue::Float(v))]))
}

fn add(g: &mut GraphDoc, from: NodeId, k: f64) -> NodeId {
    let a = g.add_node(node("x.add", &[("k", ParamValue::Float(k))]));
    wire(g, from, a, "a");
    a
}

fn mix(g: &mut GraphDoc, a: NodeId, b: NodeId, k: f64) -> NodeId {
    let m = g.add_node(node("x.mix", &[("k", ParamValue::Float(k))]));
    wire(g, a, m, "a");
    wire(g, b, m, "b");
    m
}

fn reg(px: f64, x: i64, y: i64, w: u32, h: u32) -> Region {
    Region::on_grid(px, x, y, w, h)
}

/// A stub graph: document, target, region and options.
struct Case {
    name: &'static str,
    g: GraphDoc,
    target: NodeId,
    region: Region,
    opts: EvalOpts,
}

fn cases() -> Vec<Case> {
    let base = EvalOpts::default();
    let mut v = Vec::new();
    // 1. A source.
    let mut g = GraphDoc::new();
    let t = konst(&mut g, 3.0);
    v.push(Case {
        name: "source",
        g,
        target: t,
        region: reg(2.0, -7, 3, 40, 24),
        opts: base.clone(),
    });
    // 2. Source -> add.
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 5.0);
    let t = add(&mut g, c, 1.5);
    v.push(Case {
        name: "chain2",
        g,
        target: t,
        region: reg(1.0, 0, 0, 33, 17),
        opts: base.clone(),
    });
    // 3. A fused Pointwise chain of five.
    let mut g = GraphDoc::new();
    let mut t = konst(&mut g, -2.0);
    for k in 0..5 {
        t = add(&mut g, t, k as f64 * 0.3);
    }
    v.push(Case {
        name: "fused chain",
        g,
        target: t,
        region: reg(4.0, 11, -5, 50, 31),
        opts: base.clone(),
    });
    // 4. Halo filter at an odd offset.
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 1.0);
    let b = g.add_node(node("x.blur", &[("r", ParamValue::Float(6.0))]));
    wire(&mut g, c, b, "a");
    v.push(Case {
        name: "halo",
        g,
        target: b,
        region: reg(2.0, 13, 7, 37, 29),
        opts: base.clone(),
    });
    // 5. A diamond.
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 2.0);
    let a1 = add(&mut g, c, 1.0);
    let b = g.add_node(node("x.blur", &[("r", ParamValue::Float(3.0))]));
    wire(&mut g, c, b, "a");
    let t = mix(&mut g, a1, b, 0.5);
    v.push(Case {
        name: "diamond",
        g,
        target: t,
        region: reg(1.0, 5, 5, 48, 48),
        opts: base.clone(),
    });
    // 6. Six branches in a mix tree.
    let mut g = GraphDoc::new();
    let leaves: Vec<NodeId> = (0..6)
        .map(|i| {
            let c = konst(&mut g, i as f64);
            let b = g.add_node(node("x.blur", &[("r", ParamValue::Float(2.0 + i as f64))]));
            wire(&mut g, c, b, "a");
            b
        })
        .collect();
    let m01 = mix(&mut g, leaves[0], leaves[1], 0.1);
    let m23 = mix(&mut g, leaves[2], leaves[3], 0.2);
    let m45 = mix(&mut g, leaves[4], leaves[5], 0.3);
    let m = mix(&mut g, m01, m23, 0.4);
    let t = mix(&mut g, m, m45, 0.5);
    v.push(Case {
        name: "wide",
        g,
        target: t,
        region: reg(1.0, -20, 9, 64, 40),
        opts: base.clone(),
    });
    // 7. Pull.
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 4.0);
    let p = g.add_node(node("x.pull", &[]));
    wire(&mut g, c, p, "a");
    v.push(Case {
        name: "pull",
        g,
        target: p,
        region: reg(1.0, 3, 1, 21, 19),
        opts: base.clone(),
    });
    // 8. Global with prepare, supersampled context and one refine level.
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 7.0);
    let s = g.add_node(node("x.sim", &[]));
    wire(&mut g, c, s, "a");
    let t = add(&mut g, s, 0.25);
    let o = EvalOpts {
        context_res: 256,
        preview_sim_res: None,
        ..EvalOpts::default()
    };
    let region = o.world.grid_region(1024);
    v.push(Case {
        name: "global",
        g,
        target: t,
        region: Region::on_grid(region.px, 100, 200, 96, 64),
        opts: o,
    });
    // 9. Mask blend.
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 5.0);
    let a = add(&mut g, c, 10.0);
    let m = g.add_node(node(
        "x.konst",
        &[
            ("v", ParamValue::Float(0.25)),
            ("slope", ParamValue::Float(0.01)),
        ],
    ));
    wire(&mut g, m, a, MASK_PORT);
    g.nodes
        .get_mut(&a)
        .unwrap()
        .params
        .set(STRENGTH_PARAM, ParamValue::Float(0.7));
    v.push(Case {
        name: "mask blend",
        g,
        target: a,
        region: reg(1.0, -4, 2, 30, 30),
        opts: base.clone(),
    });
    // 10. Per-node override (a world field resampled onto the request).
    let mut g = GraphDoc::new();
    let mut n = node("x.konst", &[("v", ParamValue::Float(3.0))]);
    n.override_res = Some(256);
    let c = g.add_node(n);
    let t = add(&mut g, c, 1.0);
    v.push(Case {
        name: "override",
        g,
        target: t,
        region: reg(16.0, 10, 20, 64, 48),
        opts: base.clone(),
    });
    // 11. A failing branch next to a good one.
    let mut g = GraphDoc::new();
    let f = g.add_node(node("x.fail", &[]));
    let good = konst(&mut g, 1.0);
    let b = g.add_node(node("x.blur", &[]));
    wire(&mut g, good, b, "a");
    let t = mix(&mut g, b, f, 0.0);
    v.push(Case {
        name: "error and blocked",
        g,
        target: t,
        region: reg(1.0, 0, 0, 16, 16),
        opts: base,
    });
    v
}

fn snap(g: &GraphDoc) -> GraphSnapshot {
    GraphSnapshot::new(g.clone(), 0)
}

fn field(d: &Data) -> Arc<Field> {
    d.as_field().cloned().unwrap()
}

fn same(a: &Result<Data, EvalError>, b: &Result<Data, EvalError>) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => field(a).bits_eq(&field(b)),
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// Definition of done
// ---------------------------------------------------------------------------------------------

#[test]
fn same_bits_as_the_reference_on_stub_graphs_at_1_2_4_7_threads() {
    for c in cases() {
        let target = PortRef::new(c.target, "height");
        let reference = rig(GB).exec.engine().evaluate_full(
            &snap(&c.g),
            &target,
            c.region,
            &c.opts,
            &CancelToken::new(),
        );
        for threads in [1, 2, 4, 7] {
            let o = EvalOpts {
                threads: Some(threads),
                ..c.opts.clone()
            };
            let r = rig(GB);
            let out = r
                .exec
                .evaluate(&snap(&c.g), &target, c.region, &o, &CancelToken::new());
            assert!(
                same(&out.result, &reference.result),
                "{} at {threads} threads: {:?} vs {:?}",
                c.name,
                out.result.as_ref().err(),
                reference.result.as_ref().err()
            );
            assert_eq!(
                out.report.status, reference.report.status,
                "{} at {threads} threads",
                c.name
            );
            assert_eq!(
                out.report.failures, reference.report.failures,
                "{}: failures",
                c.name
            );
            let failed = |s: &NodeStatus| matches!(s, NodeStatus::Error(_));
            assert_eq!(
                out.report.failures.len(),
                out.report.status.values().filter(|s| failed(s)).count(),
                "{}: one failure per failed node",
                c.name
            );
            assert_eq!(out.report.computed, reference.report.computed, "{}", c.name);
            assert_eq!(out.exec.threads, threads);
            assert!(!out.exec.sequential);
            assert!(out.exec.sched.max_running <= u64::from(threads));
            // A second request is all cache hits and gives the same bits.
            let again = r
                .exec
                .evaluate(&snap(&c.g), &target, c.region, &o, &CancelToken::new());
            assert!(
                same(&again.result, &reference.result),
                "{} (cached)",
                c.name
            );
            if again.result.is_ok() {
                assert_eq!(again.report.computed, 0, "{}", c.name);
                assert!(again.report.cache_hits >= 1, "{}", c.name);
            }
        }
    }
}

#[test]
fn two_independent_branches_run_at_the_same_time() {
    let mut g = GraphDoc::new();
    let a = g.add_node(node(
        "x.sleepy",
        &[("v", ParamValue::Float(1.0)), ("ms", ParamValue::Int(150))],
    ));
    let b = g.add_node(node(
        "x.sleepy",
        &[("v", ParamValue::Float(2.0)), ("ms", ParamValue::Int(150))],
    ));
    let t = mix(&mut g, a, b, 0.0);
    for threads in [2, 4] {
        let r = rig(GB);
        let o = EvalOpts {
            threads: Some(threads),
            ..EvalOpts::default()
        };
        let t0 = Instant::now();
        let out = r.exec.evaluate(
            &snap(&g),
            &PortRef::new(t, "height"),
            reg(1.0, 0, 0, 8, 8),
            &o,
            &CancelToken::new(),
        );
        let wall = t0.elapsed();
        let f = field(&out.result.unwrap());
        assert_eq!(f.data()[0], 0.75 + 1.0);
        let sa = out.exec.spans.iter().find(|s| s.node == a).unwrap();
        let sb = out.exec.spans.iter().find(|s| s.node == b).unwrap();
        assert!(sa.overlaps(sb), "{sa:?} {sb:?}");
        assert!(sa.thread.starts_with("terrane-eval") && sb.thread.starts_with("terrane-eval"));
        assert_ne!(sa.thread, sb.thread);
        assert!(wall < Duration::from_millis(290), "{wall:?}");
        assert_eq!(out.exec.sched.max_running, 2);
    }
    // At one thread they run one after the other.
    let r = rig(GB);
    let o = EvalOpts {
        threads: Some(1),
        ..EvalOpts::default()
    };
    let out = r.exec.evaluate(
        &snap(&g),
        &PortRef::new(t, "height"),
        reg(1.0, 0, 0, 8, 8),
        &o,
        &CancelToken::new(),
    );
    let sa = out.exec.spans.iter().find(|s| s.node == a).unwrap();
    let sb = out.exec.spans.iter().find(|s| s.node == b).unwrap();
    assert!(!sa.overlaps(sb));
}

#[test]
fn peak_memory_of_a_wide_graph_stays_under_the_test_budget() {
    // 16 branches: source -> heavy (4 scratch layers + output) -> a mix tree. 256 x 256 layers
    // are 256 KiB; a heavy job reserves 1.25 MiB. The budget of 4 MiB lets about two heavy jobs
    // run at once; without the gate four would start at 4 threads and fail with OutOfBudget.
    let mut g = GraphDoc::new();
    let mut level: Vec<NodeId> = (0..16)
        .map(|i| {
            let c = konst(&mut g, i as f64);
            let h = g.add_node(node("x.heavy", &[]));
            wire(&mut g, c, h, "a");
            h
        })
        .collect();
    while level.len() > 1 {
        level = level
            .chunks(2)
            .map(|p| mix(&mut g, p[0], p[1], 0.0))
            .collect();
    }
    let t = level[0];
    let region = reg(1.0, 0, 0, 256, 256);
    let limit = 4 << 20;
    let base = EvalOpts {
        fuse: false,
        ..EvalOpts::default()
    };
    let reference = rig(GB).exec.engine().evaluate_full(
        &snap(&g),
        &PortRef::new(t, "height"),
        region,
        &base,
        &CancelToken::new(),
    );
    let reference = field(&reference.result.unwrap());
    for threads in [1, 4, 7] {
        let r = rig(limit);
        let o = EvalOpts {
            threads: Some(threads),
            ..base.clone()
        };
        let out = r.exec.evaluate(
            &snap(&g),
            &PortRef::new(t, "height"),
            region,
            &o,
            &CancelToken::new(),
        );
        let f = field(
            out.result
                .as_ref()
                .map_err(|e| format!("{e:?} {:?} {:?}", out.report.status, out.exec.sched))
                .unwrap(),
        );
        assert!(f.bits_eq(&reference));
        let budget = r.exec.engine().budget();
        assert!(budget.peak() <= limit, "peak {} > {limit}", budget.peak());
        assert!(out.exec.peak_reserved <= limit);
        assert_eq!(out.exec.sched.forced_starts, 0);
        assert!(r.heavy_max.load(Ordering::SeqCst) <= 3);
        if threads > 1 {
            assert!(out.exec.sched.max_running >= 2, "{:?}", out.exec.sched);
        }
    }
}

#[test]
fn gpu_fault_at_any_point_of_a_direct_request_ends_in_the_cpu_result() {
    // Three GPU-planned sources (three lane jobs) feed a mix tree.
    let mut g = GraphDoc::new();
    let srcs: Vec<NodeId> = (1..=3).map(|i| konst(&mut g, i as f64)).collect();
    let adds: Vec<NodeId> = srcs.iter().map(|s| add(&mut g, *s, 0.5)).collect();
    let m = mix(&mut g, adds[0], adds[1], 0.0);
    let t = mix(&mut g, m, adds[2], 0.0);
    let target = PortRef::new(t, "height");
    let region = reg(1.0, 0, 0, 128, 128);
    let cpu = rig(GB).exec.engine().evaluate_full(
        &snap(&g),
        &target,
        region,
        &EvalOpts::default(),
        &CancelToken::new(),
    );
    let cpu = field(&cpu.result.unwrap());
    let errors = [
        GpuError::OutOfMemory,
        GpuError::DeviceLost,
        GpuError::Validation("bad".into()),
        GpuError::Timeout,
        GpuError::NonFinite,
    ];
    for at in 1..=3u64 {
        for e in &errors {
            let r = rig(GB);
            let exec = Arc::new(FailAt::new(at, e.clone()));
            let o = EvalOpts {
                threads: Some(4),
                ..gpu_opts(exec.clone(), ComputePolicy::GpuPreferred)
            };
            // The GPU keys this request would use before the fault.
            let before = r
                .exec
                .engine()
                .plan(&snap(&g), &target, region, &o)
                .unwrap();
            let gpu_keys: Vec<_> = before
                .steps
                .iter()
                .filter(|s| s.backend.is_gpu())
                .map(|s| s.key)
                .collect();
            assert_eq!(gpu_keys.len(), 3);
            let out = r
                .exec
                .evaluate(&snap(&g), &target, region, &o, &CancelToken::new());
            let f = field(out.result.as_ref().unwrap());
            assert!(f.bits_eq(&cpu), "fault at run {at} ({e:?})");
            assert_eq!(out.report.gpu_notices.len(), 1, "one notice");
            assert_eq!(out.report.replans, 1);
            assert_eq!(exec.runs.load(Ordering::SeqCst), at);
            assert_eq!(out.exec.gpu_jobs, at);
            // The kernels that ran before the fault stored GPU entries; they are gone.
            assert!(out.exec.discarded_gpu_entries >= (at - 1) as usize);
            for k in &gpu_keys {
                assert!(!r.exec.engine().cache().contains(k), "no GPU entry is kept");
            }
            // The final plan has one backend per node, and it is the CPU for the sources.
            for (n, tags) in &out.exec.backends {
                assert_eq!(tags.len(), 1, "node {n:?} mixes backends");
                assert!(tags.iter().all(|t| *t == BackendTag::Cpu));
            }
            // GPU jobs ran on the lane.
            assert!(
                exec.threads
                    .lock()
                    .unwrap()
                    .iter()
                    .all(|t| t == "terrane-gpu")
            );
        }
    }
    // A fault inside a dispatch (mid-kernel) behaves the same.
    let r = rig(GB);
    let mock = Arc::new(MockExecutor::discrete());
    mock.fail_next_dispatch(GpuError::DeviceLost);
    let o = gpu_opts(mock.clone(), ComputePolicy::GpuPreferred);
    let out = r
        .exec
        .evaluate(&snap(&g), &target, region, &o, &CancelToken::new());
    assert!(field(out.result.as_ref().unwrap()).bits_eq(&cpu));
    assert_eq!(out.report.gpu_notices.len(), 1);
    // Strict mode: the error is a failure instead.
    let r = rig(GB);
    let exec = Arc::new(FailAt::new(2, GpuError::OutOfMemory));
    let mut o = gpu_opts(exec, ComputePolicy::GpuPreferred);
    if let Some(s) = o.compute.as_mut() {
        s.strict = true;
    }
    let out = r
        .exec
        .evaluate(&snap(&g), &target, region, &o, &CancelToken::new());
    assert!(matches!(
        out.result,
        Err(EvalError::Gpu {
            error: GpuError::OutOfMemory,
            ..
        })
    ));
}

#[test]
fn gpu_fault_at_tile_5_of_16_ends_in_the_cpu_result() {
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 2.0);
    let t = add(&mut g, c, 1.0);
    let target = PortRef::new(t, "height");
    let tiles: Vec<Region> = (0..16)
        .map(|i| reg(1.0, (i % 4) * 128, (i / 4) * 128, 128, 128))
        .collect();
    let cpu_rig = rig(GB);
    let cpu: Vec<Arc<Field>> = tiles
        .iter()
        .map(|r| {
            field(
                &cpu_rig
                    .exec
                    .engine()
                    .evaluate_full(
                        &snap(&g),
                        &target,
                        *r,
                        &EvalOpts::default(),
                        &CancelToken::new(),
                    )
                    .result
                    .unwrap(),
            )
        })
        .collect();
    for threads in [1, 4] {
        let r = rig(GB);
        let exec = Arc::new(FailAt::new(5, GpuError::OutOfMemory));
        let o = EvalOpts {
            threads: Some(threads),
            ..gpu_opts(exec.clone(), ComputePolicy::GpuPreferred)
        };
        let gpu_keys: Vec<_> = tiles
            .iter()
            .flat_map(|reg| {
                r.exec
                    .engine()
                    .plan(&snap(&g), &target, *reg, &o)
                    .unwrap()
                    .steps
                    .into_iter()
                    .filter(|s| s.backend.is_gpu())
                    .map(|s| s.key)
            })
            .collect();
        assert_eq!(gpu_keys.len(), 16);
        let out = r
            .exec
            .evaluate_regions(&snap(&g), &target, &tiles, &o, &CancelToken::new());
        assert_eq!(out.results.len(), 16);
        for (i, (res, want)) in out.results.iter().zip(&cpu).enumerate() {
            assert!(field(res.as_ref().unwrap()).bits_eq(want), "tile {i}");
        }
        assert_eq!(out.report.gpu_notices.len(), 1);
        assert_eq!(out.report.replans, 1);
        assert_eq!(exec.runs.load(Ordering::SeqCst), 5);
        // Tiles 1-4 were made on the GPU and stored; they are not used and not kept.
        assert!(out.exec.discarded_gpu_entries >= 4);
        for k in &gpu_keys {
            assert!(!r.exec.engine().cache().contains(k));
        }
        for tags in out.exec.backends.values() {
            assert_eq!(tags.len(), 1);
            assert!(tags.contains(&BackendTag::Cpu));
        }
    }
}

#[test]
fn cpu_and_gpu_entries_of_one_node_are_separate_cache_entries() {
    let r = rig(GB);
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 4.0);
    let t = add(&mut g, c, 1.0);
    let target = PortRef::new(t, "height");
    let region = reg(1.0, 0, 0, 128, 128);
    let mock = Arc::new(MockExecutor::discrete());
    let go = gpu_opts(mock.clone(), ComputePolicy::GpuPreferred);
    // No fusion, so the CPU result of the source is a stored entry too.
    let co = EvalOpts {
        fuse: false,
        ..EvalOpts::default()
    };
    let gpu_plan = r
        .exec
        .engine()
        .plan(&snap(&g), &target, region, &go)
        .unwrap();
    let cpu_plan = r
        .exec
        .engine()
        .plan(&snap(&g), &target, region, &co)
        .unwrap();
    let gk = gpu_plan.steps_of(c).next().unwrap().1.key;
    let ck = cpu_plan.steps_of(c).next().unwrap().1.key;
    assert_ne!(gk, ck);
    let gout = r
        .exec
        .evaluate(&snap(&g), &target, region, &go, &CancelToken::new());
    let cout = r
        .exec
        .evaluate(&snap(&g), &target, region, &co, &CancelToken::new());
    assert_eq!(mock.runs(), 1);
    assert_eq!(r.konst.load(Ordering::SeqCst), 1);
    let cache = r.exec.engine().cache();
    let gv = cache.get(&gk).unwrap();
    let cv = cache.get(&ck).unwrap();
    let gf = field(gv.as_outputs().unwrap().get("height").unwrap());
    let cf = field(cv.as_outputs().unwrap().get("height").unwrap());
    // The GPU entry holds GPU-made data only, the CPU entry CPU-made data.
    assert!(gf.data().iter().all(|v| *v == 4.0 + GPU_VALUE_OFFSET));
    assert_eq!(cf.data()[1], 4.0 + 0.25);
    assert!(!field(gout.result.as_ref().unwrap()).bits_eq(&field(cout.result.as_ref().unwrap())));
    // The downstream keys differ too.
    assert_ne!(
        gpu_plan.steps[gpu_plan.target].key,
        cpu_plan.steps[cpu_plan.target].key
    );
}

#[test]
fn all_rungs_of_one_preview_ladder_use_one_backend_per_node() {
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 1.0);
    let t = add(&mut g, c, 1.0);
    let target = PortRef::new(t, "height");
    let base = EvalOpts::default();
    let rungs: Vec<Region> = [64u32, 128, 256]
        .iter()
        .map(|res| {
            let w = base.world.grid_region(*res);
            Region::on_grid(w.px, 0, 0, *res, *res)
        })
        .collect();
    // Auto with the static rule: min_px 128, so a single 64 px request alone would be CPU.
    let mock = Arc::new(MockExecutor::discrete());
    let o = EvalOpts {
        threads: Some(3),
        ..gpu_opts(mock.clone(), ComputePolicy::Auto)
    };
    let alone = rig(GB)
        .exec
        .evaluate(&snap(&g), &target, rungs[0], &o, &CancelToken::new());
    assert!(alone.exec.backends[&c].contains(&BackendTag::Cpu));
    let r = rig(GB);
    let outs = r
        .exec
        .evaluate_ladder(&snap(&g), &target, &rungs, &o, &CancelToken::new());
    assert_eq!(outs.len(), 3);
    let mut tags = BTreeSet::new();
    for out in &outs {
        assert!(out.result.is_ok());
        for (n, ts) in &out.exec.backends {
            assert_eq!(ts.len(), 1, "node {n:?}");
        }
        tags.extend(out.exec.backends[&c].iter().copied());
    }
    assert_eq!(tags.len(), 1, "one backend for the source over all rungs");
    assert!(tags.iter().all(|t| t.is_gpu()));
    assert_eq!(r.konst.load(Ordering::SeqCst), 0);
}

#[test]
fn prepare_and_its_inputs_are_never_sent_to_the_lane() {
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 3.0);
    let s = g.add_node(node("x.sim", &[]));
    wire(&mut g, c, s, "a");
    let target = PortRef::new(s, "height");
    let exec = Arc::new(FailAt::new(0, GpuError::OutOfMemory));
    let o = EvalOpts {
        threads: Some(4),
        context_res: 256,
        preview_sim_res: None,
        ..gpu_opts(exec.clone(), ComputePolicy::GpuPreferred)
    };
    let region = o.world.grid_region(1024);
    let region = Region::on_grid(region.px, 0, 0, 256, 256);
    let r = rig(GB);
    let plan = r
        .exec
        .engine()
        .plan(&snap(&g), &target, region, &o)
        .unwrap();
    let closure = context_closure(&plan);
    assert!(plan.steps.iter().any(|st| st.kind == StepKind::Prepare));
    assert!(closure.iter().all(|i| !plan.steps[*i].backend.is_gpu()));
    let out = r.exec.execute(&plan, &o, &CancelToken::new());
    out.result.as_ref().unwrap();
    assert_eq!(r.prepares.load(Ordering::SeqCst), 1);
    // The tile-phase input of the source ran on the lane; nothing of the context pass did.
    let lane_spans: Vec<_> = out
        .exec
        .spans
        .iter()
        .filter(|s| s.lane == Lane::Gpu)
        .collect();
    assert!(!lane_spans.is_empty(), "the test needs one GPU step");
    for sp in &out.exec.spans {
        if closure.contains(&sp.step) {
            assert_eq!(sp.lane, Lane::Pool, "{sp:?}");
            assert!(sp.thread.starts_with("terrane-eval"), "{sp:?}");
        }
        if sp.lane == Lane::Gpu {
            assert_eq!(sp.thread, "terrane-gpu");
            assert_eq!(sp.what, "eval");
        }
    }
    let gpu_runs = exec.runs.load(Ordering::SeqCst);
    assert_eq!(gpu_runs, lane_spans.len() as u64);
    // A plan that puts a context-pass step on the GPU is refused before anything runs.
    let mut bad = plan.clone();
    let i = *closure
        .iter()
        .find(|i| bad.steps[**i].kind == StepKind::Eval)
        .unwrap();
    bad.steps[i].backend = bad
        .steps
        .iter()
        .find(|s| s.backend.is_gpu())
        .unwrap()
        .backend
        .clone();
    let r2 = rig(GB);
    let out = r2.exec.execute(&bad, &o, &CancelToken::new());
    assert!(matches!(
        out.result,
        Err(EvalError::Node {
            error: NodeError::Contract(_),
            ..
        })
    ));
    assert_eq!(exec.runs.load(Ordering::SeqCst), gpu_runs);
    assert!(out.exec.spans.is_empty());
}

#[test]
fn cancel_stops_a_parallel_request_within_100_ms() {
    let mut g = GraphDoc::new();
    let a = g.add_node(node("x.sleepy", &[("ms", ParamValue::Int(20_000))]));
    let b = g.add_node(node("x.sleepy", &[("ms", ParamValue::Int(20_000))]));
    let t = mix(&mut g, a, b, 0.0);
    let r = rig(GB);
    let token = CancelToken::new();
    let t2 = token.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        t2.cancel();
        Instant::now()
    });
    let o = EvalOpts {
        threads: Some(4),
        ..EvalOpts::default()
    };
    let out = r.exec.evaluate(
        &snap(&g),
        &PortRef::new(t, "height"),
        reg(1.0, 0, 0, 8, 8),
        &o,
        &token,
    );
    let end = Instant::now();
    let cancelled_at = canceller.join().unwrap();
    assert!(matches!(out.result, Err(EvalError::Cancelled)));
    assert!(end.duration_since(cancelled_at) < Duration::from_millis(100));
    assert!(out.report.status.values().all(|s| !s.is_ok()));
}

#[test]
fn batches_share_steps_and_keep_every_target() {
    let r = rig(GB);
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 1.0);
    let t = add(&mut g, c, 2.0);
    let target = PortRef::new(t, "height");
    let region = reg(1.0, 0, 0, 32, 32);
    let o = EvalOpts {
        threads: Some(2),
        ..EvalOpts::default()
    };
    let out = r.exec.evaluate_regions(
        &snap(&g),
        &target,
        &[region, region, reg(1.0, 32, 0, 32, 32)],
        &o,
        &CancelToken::new(),
    );
    assert_eq!(out.results.len(), 3);
    let a = field(out.results[0].as_ref().unwrap());
    let b = field(out.results[1].as_ref().unwrap());
    assert!(a.bits_eq(&b));
    // Equal steps of the two equal regions ran once.
    assert_eq!(r.konst.load(Ordering::SeqCst), 2);
    // execute_batch with given plans gives the same results.
    let plans: Vec<_> = [region, reg(1.0, 32, 0, 32, 32)]
        .iter()
        .map(|reg| r.exec.engine().plan(&snap(&g), &target, *reg, &o).unwrap())
        .collect();
    let again = r.exec.execute_batch(&plans, &o, &CancelToken::new());
    assert!(field(again.results[0].as_ref().unwrap()).bits_eq(&a));
    assert!(
        field(again.results[1].as_ref().unwrap()).bits_eq(&field(out.results[2].as_ref().unwrap()))
    );
    assert_eq!(again.report.computed, 0);
}

#[test]
fn light_map_and_bake_jobs_run_on_the_same_pool() {
    let r = rig(GB);
    let mut jobs: JobGraph<String> = JobGraph::new();
    let a = jobs
        .add(JobSpec::new(|_| {
            Ok(std::thread::current().name().unwrap_or("").to_string())
        }))
        .unwrap();
    let b = jobs.add(JobSpec::new(|_| Ok("bake".to_string()))).unwrap();
    let c = jobs
        .add(
            JobSpec::new(|ctx: &JobCtx<String>| {
                Ok(format!(
                    "{}+{}",
                    ctx.inputs()[0].as_str(),
                    ctx.inputs()[1].as_str()
                ))
            })
            .deps([a, b]),
        )
        .unwrap();
    let rep = r
        .exec
        .run_jobs(Some(2), jobs, Arc::new(NeverCancel), false)
        .unwrap();
    let out = rep.outputs[c].as_ref().unwrap();
    assert!(out.starts_with("terrane-eval"), "{out}");
    assert!(out.ends_with("+bake"));
    // A GPU-lane job runs on the lane thread.
    let mut jobs: JobGraph<String> = JobGraph::new();
    let g = jobs
        .add(
            JobSpec::new(|_| Ok(std::thread::current().name().unwrap_or("").to_string()))
                .lane(Lane::Gpu),
        )
        .unwrap();
    let rep = r
        .exec
        .run_jobs(Some(2), jobs, Arc::new(NeverCancel), true)
        .unwrap();
    assert_eq!(
        rep.outputs[g].as_deref().map(String::as_str),
        Some("terrane-gpu")
    );
}

#[test]
fn a_request_from_a_pool_thread_runs_on_the_reference_executor() {
    let r = rig(GB);
    let mut g = GraphDoc::new();
    let c = konst(&mut g, 1.0);
    let t = add(&mut g, c, 2.0);
    let target = PortRef::new(t, "height");
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let out = pool.install(|| {
        r.exec.evaluate(
            &snap(&g),
            &target,
            reg(1.0, 0, 0, 16, 16),
            &EvalOpts::default(),
            &CancelToken::new(),
        )
    });
    assert!(out.exec.sequential);
    assert!(out.result.is_ok());
}
