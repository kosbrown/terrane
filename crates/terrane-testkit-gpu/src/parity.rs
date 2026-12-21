//! Conformance rule 12, GPU parity (plan 2.3 rule 12, 2.10 "Testing without a GPU").
//!
//! Owner: GP1c.
//!
//! [`GpuChecker`] runs one node with its GPU kernel through the real engine (E1d's
//! `ParallelExecutor`, E1c's tiled mode) on an executor wrapped in a
//! [`FaultyExecutor`](crate::faulty::FaultyExecutor), with the policy "GPU preferred" and, except
//! where fallback itself is tested, **strict mode**, so a GPU error is a failure and never a
//! silent CPU result. The node's inputs are the testkit fixture sources (CPU nodes).
//!
//! | Check | What it runs | Pass when |
//! |---|---|---|
//! | `Stale` | attaches the kernel to the node registry | the kernel names the node's `impl_version` (quick tier: a stale kernel is a warning, full tier: a failure) |
//! | `RanOnGpu` | the parity run of parameter set 0 | the node's steps carry a GPU backend tag, no GPU notice, and every GPU job made at least one dispatch and one readback (a kernel that computes on the CPU inside its GPU job fails here) |
//! | `CpuParity` | CPU and GPU on the test region (odd world offset), parameter sets 0.. | every kernel output within its `GpuTol` at its `TolScale` |
//! | `TiledWhole` | GPU whole against GPU on the 3 x 3 tile layout (odd cuts) | bit-equal for Pointwise nodes, else within the node's rule-3 bound `tile_tol` |
//! | `SecondRun` | two GPU runs on fresh engines | the same bits |
//! | `FarCorner` | 64 px at the far corner of a 256K grid | finite, and within tolerance of the CPU |
//! | `Cancel` | a larger GPU request cancelled after 30 ms | returns within the software gate (1 s), no notice, kernel not switched off, device usable afterwards |
//! | `MaskChain` | node (painted disc mask on `fx.mask` or its `mask` input) followed by the GPU chain node `out = in * 0.5` | both on the GPU, chain output within the node's tolerance of the CPU chain |
//! | `Faults` | every `GpuError` at every `FaultPoint` of the first job, without strict mode; and one fault in strict mode | CPU bits, exactly one notice, no GPU-tagged cache entry of the node, the node CPU-tagged; strict: `EvalError::Gpu` |
//! | `TiledFault` | a 16-tile request (forced tiled mode) with a fault at GPU job 5 | CPU bits of the same tiled request, one notice, no GPU-tagged entry of the node, no node with two backends |
//!
//! Sizes: the quick tier runs at 256 px ([`QUICK_SIZE`]) and only for the kernels named in
//! `TERRANE_GPU_KERNELS` (comma-separated type ids; unset = all), which CI sets to the changed
//! kernels; the full tier runs at the node's `ConformanceCfg::size`. Speed is not tested.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use terrane_core::data::{Data, PortKind};
use terrane_core::eval::backend::BackendTag;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::cache::CacheKey;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::{ExecOutcome, ParallelExecutor};
use terrane_core::eval::mask_blend::MASK_PORT;
use terrane_core::eval::request::{
    CancelToken, DEFAULT_CONTEXT_RES, DIRECT_MAX_PX, EvalError, EvalOpts,
};
use terrane_core::eval::sched::GPU_LANE_NAME;
use terrane_core::eval::tiled::{self, TiledOpts, tile_grid};
use terrane_core::field::Field;
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::{AttachError, GpuRegistry};
use terrane_core::gpu::types::{
    ComputePolicy, GpuError, GpuExecutor, GpuKernel, GpuKernelSpec, GpuSetup, SelfTest,
};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{Locality, NodeSpec};
use terrane_core::world::WorldInfo;
use terrane_testkit::cfg::{PARAM_SEED, TestSetup, Tier, random_params};
use terrane_testkit::conformance::HARNESS_BUDGET;
use terrane_testkit::fixtures::{self, MaskShape, Terrain, source_type};
use terrane_testkit::metrics::field_diff;

use crate::chain;
use crate::faulty::{Fault, FaultPoint, FaultyExecutor};
use crate::runner;

/// Edge length of the test request in the quick tier.
pub const QUICK_SIZE: u32 = 256;
/// Edge length of the cancel request: quick tier, full tier. A request that finishes before the
/// cancel is grown (x2, x4, at most the direct-mode limit of 4096).
pub const CANCEL_SIZE: (u32, u32) = (1024, 2048);
/// When the cancel check cancels its request.
pub const CANCEL_AFTER: Duration = Duration::from_millis(30);
/// Cancel gate for software adapters (plan 2.3 rule 12: target 1 s).
pub const SOFTWARE_CANCEL_GATE: Duration = Duration::from_secs(1);
/// Parameter sets of the parity check: quick tier, full tier (set 0 = defaults).
pub const PARAM_SETS: (u32, u32) = (2, 4);
/// The job of a 16-tile request at which `TiledFault` injects its fault.
pub const TILED_FAULT_JOB: u64 = 5;
/// Tiles of the `TiledFault` request.
pub const TILED_FAULT_TILES: usize = 16;
/// Quick tier: the kernels to check (comma-separated type ids); unset = all.
pub const KERNELS_ENV: &str = "TERRANE_GPU_KERNELS";
/// Salt step between the inputs of a node in a check graph: input `k`, slot `s` gets the fixture
/// salt `k * SALT_PER_INPUT + s + 1`, so the slots of one input get distinct salts.
const SALT_PER_INPUT: i64 = 16;
/// Fixture salt of the painted disc mask on `fx.mask` (apart from every input's salts).
const MASK_SOURCE_SALT: i64 = 999;

/// The checks of rule 12.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    Stale,
    RanOnGpu,
    CpuParity,
    TiledWhole,
    SecondRun,
    FarCorner,
    Cancel,
    MaskChain,
    Faults,
    TiledFault,
}

impl Check {
    pub const ALL: [Check; 10] = [
        Check::Stale,
        Check::RanOnGpu,
        Check::CpuParity,
        Check::TiledWhole,
        Check::SecondRun,
        Check::FarCorner,
        Check::Cancel,
        Check::MaskChain,
        Check::Faults,
        Check::TiledFault,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Check::Stale => "kernel matches the node's impl_version",
            Check::RanOnGpu => "the kernel ran on the GPU",
            Check::CpuParity => "GPU against the CPU reference",
            Check::TiledWhole => "GPU tiled against GPU whole",
            Check::SecondRun => "same bits on a second run",
            Check::FarCorner => "far corner of a 256K grid",
            Check::Cancel => "cancel within the software gate",
            Check::MaskChain => "painted mask, then a second GPU node",
            Check::Faults => "injected GPU errors end in the CPU result",
            Check::TiledFault => "fault at tile 5 of 16",
        }
    }
}

/// The outcome of one check.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Pass,
    Fail(String),
    Skip(String),
    /// Reported, does not fail the run (a stale kernel in the quick tier).
    Warn(String),
}

impl Outcome {
    pub fn is_fail(&self) -> bool {
        matches!(self, Outcome::Fail(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckResult {
    pub check: Check,
    pub outcome: Outcome,
    pub notes: Vec<String>,
}

/// Rule 12 for one kernel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KernelReport {
    pub type_id: String,
    pub kernel_version: u32,
    pub results: Vec<CheckResult>,
}

impl KernelReport {
    pub fn outcome(&self, c: Check) -> Option<&Outcome> {
        self.results
            .iter()
            .find(|r| r.check == c)
            .map(|r| &r.outcome)
    }
    pub fn failed(&self, c: Check) -> bool {
        self.outcome(c).is_some_and(Outcome::is_fail)
    }
    pub fn passed(&self, c: Check) -> bool {
        self.outcome(c) == Some(&Outcome::Pass)
    }
    pub fn failures(&self) -> Vec<Check> {
        self.results
            .iter()
            .filter(|r| r.outcome.is_fail())
            .map(|r| r.check)
            .collect()
    }
    pub fn is_ok(&self) -> bool {
        self.failures().is_empty()
    }
    pub fn summary(&self) -> String {
        let mut s = format!(
            "GPU kernel {} v{}: {}\n",
            self.type_id,
            self.kernel_version,
            if self.is_ok() { "ok" } else { "FAILED" }
        );
        for r in &self.results {
            let (tag, msg) = match &r.outcome {
                Outcome::Pass => ("pass", String::new()),
                Outcome::Fail(m) => ("FAIL", format!(": {m}")),
                Outcome::Skip(m) => ("skip", format!(": {m}")),
                Outcome::Warn(m) => ("WARN", format!(": {m}")),
            };
            s.push_str(&format!("  [{tag}] {}{msg}\n", r.check.title()));
            for n in &r.notes {
                s.push_str(&format!("         note: {n}\n"));
            }
        }
        s
    }
}

/// Rule 12 for every kernel of a kernel set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuPackReport {
    pub kernels: Vec<KernelReport>,
    /// Problems of the kernel set itself (attach errors other than stale, a failed hash
    /// self-test). Each fails the run.
    pub problems: Vec<String>,
    /// Environment notes (`runner::env_problems`) and the kernels left out in the quick tier.
    pub notes: Vec<String>,
    /// Set when the whole run was skipped (`TERRANE_GPU_TESTS=skip` without an adapter).
    pub skipped: Option<String>,
}

impl GpuPackReport {
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty() && self.kernels.iter().all(KernelReport::is_ok)
    }
    pub fn summary(&self) -> String {
        let mut s = String::new();
        if let Some(why) = &self.skipped {
            s.push_str(&format!("rule 12 skipped: {why}\n"));
        }
        for p in &self.problems {
            s.push_str(&format!("problem: {p}\n"));
        }
        for n in &self.notes {
            s.push_str(&format!("note: {n}\n"));
        }
        for k in &self.kernels {
            s.push_str(&k.summary());
        }
        s
    }
    /// Panics with the summary when a check failed.
    pub fn assert_ok(&self) {
        assert!(self.is_ok(), "{}", self.summary());
    }
}

/// Type ids selected by a `TERRANE_GPU_KERNELS` value; `None` = all.
pub fn selected_kernels(v: Option<&str>) -> Option<BTreeSet<String>> {
    let v = v?.trim();
    if v.is_empty() {
        return None;
    }
    Some(
        v.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
    )
}

/// Rule 12 for every kernel `attach` puts on the nodes `register` adds (the kernel crate's test
/// calls this with its pack's `register` and its own `attach`). Uses the shared device of the
/// process ([`runner::device`]): without an adapter this panics, unless `TERRANE_GPU_TESTS=skip`.
pub fn check_gpu_kernels(
    register: impl FnOnce(&mut Registry),
    attach: impl FnOnce(&mut GpuRegistry),
    tier: Tier,
) -> GpuPackReport {
    let _guard = runner::serial();
    let mut report = GpuPackReport::default();
    let Some(exec) = runner::device() else {
        report.skipped = Some(format!("no Vulkan adapter and {}=skip", runner::TESTS_ENV));
        return report;
    };
    report.notes.extend(runner::env_problems());
    if let Err(e) = runner::hash_selftest(exec.as_ref()) {
        report
            .problems
            .push(format!("shared WGSL hash self-test: {e}"));
    }
    let hook = runner::cancel_hook(&exec);
    let exec: Arc<dyn GpuExecutor> = exec;
    let mut reg = Registry::new();
    register(&mut reg);
    report
        .problems
        .extend(reg.problems().iter().map(|p| format!("node registry: {p}")));
    let mut kreg = GpuRegistry::for_nodes(&reg);
    attach(&mut kreg);
    let selected = match tier {
        Tier::Quick => selected_kernels(std::env::var(KERNELS_ENV).ok().as_deref()),
        Tier::Full => None,
    };
    let wanted = |t: &str| selected.as_ref().is_none_or(|s| s.contains(t));
    // Stale kernels are not attached; report them (quick: warning, full: failure).
    for st in kreg.stale() {
        if !wanted(st.type_id) {
            continue;
        }
        report.kernels.push(KernelReport {
            type_id: st.type_id.to_string(),
            kernel_version: st.kernel_version,
            results: vec![CheckResult {
                check: Check::Stale,
                outcome: stale_outcome(
                    tier,
                    format!(
                        "kernel v{} is for impl_version {}, the node is at {}",
                        st.kernel_version, st.for_impl_version, st.node_impl_version
                    ),
                ),
                notes: vec!["the kernel is not attached; the other checks did not run".into()],
            }],
        });
    }
    for p in kreg.problems() {
        if !kreg.stale().iter().any(|s| p.contains(s.type_id)) {
            report.problems.push(format!("kernel registry: {p}"));
        }
    }
    let kernels: Vec<&'static dyn GpuKernel> = kreg.iter().collect();
    for k in kernels {
        let t = k.spec().type_id;
        if !wanted(t) {
            report.notes.push(format!(
                "{t}: not in {KERNELS_ENV}, not checked (quick tier)"
            ));
            continue;
        }
        let Some(node) = reg.get(t).cloned() else {
            report.problems.push(format!("{t}: no node for the kernel"));
            continue;
        };
        let r = GpuChecker::new(node, k)
            .tier(tier)
            .executor(exec.clone(), Some(hook.clone()))
            .run_unlocked();
        report.kernels.push(r);
    }
    report
}

fn stale_outcome(tier: Tier, msg: String) -> Outcome {
    match tier {
        Tier::Quick => Outcome::Warn(format!("stale kernel: {msg}")),
        Tier::Full => Outcome::Fail(format!("stale kernel: {msg}")),
    }
}

/// Rule 12 for one node and its kernel.
pub struct GpuChecker {
    node: Arc<dyn Node>,
    kernel: &'static dyn GpuKernel,
    tier: Tier,
    checks: Vec<Check>,
    exec: Option<Arc<dyn GpuExecutor>>,
    cancel_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    size: Option<u32>,
    world: WorldInfo,
}

impl GpuChecker {
    /// All checks, quick tier, the shared device.
    pub fn new(node: Arc<dyn Node>, kernel: &'static dyn GpuKernel) -> Self {
        Self {
            node,
            kernel,
            tier: Tier::Quick,
            checks: Check::ALL.to_vec(),
            exec: None,
            cancel_hook: None,
            size: None,
            world: WorldInfo::default(),
        }
    }
    pub fn tier(mut self, t: Tier) -> Self {
        self.tier = t;
        self
    }
    /// Run only these checks (`Stale` always runs: nothing else can run on a stale kernel).
    pub fn only(mut self, checks: &[Check]) -> Self {
        self.checks = checks.to_vec();
        self
    }
    /// The executor to wrap (default: [`runner::device`]) and the hook that stops its running
    /// job when a request is cancelled (default for the shared device: `cancel_current`).
    pub fn executor(
        mut self,
        e: Arc<dyn GpuExecutor>,
        cancel_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        self.exec = Some(e);
        self.cancel_hook = cancel_hook;
        self
    }
    /// Edge length of the test request (default: 256 quick, `ConformanceCfg::size` full).
    pub fn size(mut self, px: u32) -> Self {
        self.size = Some(px);
        self
    }
    pub fn world(mut self, w: WorldInfo) -> Self {
        self.world = w;
        self
    }

    /// Runs the checks, holding [`runner::serial`].
    pub fn run(self) -> KernelReport {
        let _guard = runner::serial();
        self.run_unlocked()
    }

    fn run_unlocked(mut self) -> KernelReport {
        let kspec = self.kernel.spec();
        let mut report = KernelReport {
            type_id: kspec.type_id.to_string(),
            kernel_version: kspec.kernel_version,
            results: Vec::new(),
        };
        let exec = match self.exec.take() {
            Some(e) => e,
            None => match runner::device() {
                Some(e) => {
                    if self.cancel_hook.is_none() {
                        self.cancel_hook = Some(runner::cancel_hook(&e));
                    }
                    e
                }
                None => {
                    for c in &self.checks {
                        report.results.push(CheckResult {
                            check: *c,
                            outcome: Outcome::Skip(format!(
                                "no Vulkan adapter and {}=skip",
                                runner::TESTS_ENV
                            )),
                            notes: Vec::new(),
                        });
                    }
                    return report;
                }
            },
        };
        let spec = self.node.spec();
        let cfg = self.node.conformance();
        let size = self.size.unwrap_or(match self.tier {
            Tier::Quick => QUICK_SIZE,
            Tier::Full => cfg.size,
        });
        let rig = Rig {
            node: self.node.clone(),
            kernel: self.kernel,
            spec,
            kspec,
            tier: self.tier,
            cfg,
            s: TestSetup::new(
                ConformanceCfg { size, ..cfg },
                self.tier,
                self.world.clone(),
            ),
            exec,
            hook: self.cancel_hook.clone(),
            global: matches!(spec.locality, Locality::Global { .. }),
        };
        // Stale first: nothing else can run on a kernel that is not attached.
        let stale = rig.stale();
        let attached = matches!(stale, Outcome::Pass);
        report.results.push(CheckResult {
            check: Check::Stale,
            outcome: stale,
            notes: Vec::new(),
        });
        for c in Check::ALL {
            if c == Check::Stale || !self.checks.contains(&c) {
                continue;
            }
            let mut notes = Vec::new();
            let outcome = if !attached {
                Outcome::Skip("the kernel is not attached".into())
            } else {
                rig.check(c, &mut notes).unwrap_or_else(Outcome::Fail)
            };
            report.results.push(CheckResult {
                check: c,
                outcome,
                notes,
            });
        }
        report
    }
}

// ---- internals ------------------------------------------------------------------------------

type Fields = BTreeMap<String, Arc<Field>>;

struct Rig {
    node: Arc<dyn Node>,
    kernel: &'static dyn GpuKernel,
    spec: &'static NodeSpec,
    kspec: &'static GpuKernelSpec,
    tier: Tier,
    cfg: ConformanceCfg,
    s: TestSetup,
    exec: Arc<dyn GpuExecutor>,
    hook: Option<Arc<dyn Fn() + Send + Sync>>,
    global: bool,
}

/// The test graph.
struct Built {
    graph: GraphSnapshot,
    target: NodeId,
    chain: Option<NodeId>,
    notes: Vec<String>,
}

/// How the test graph is wired.
#[derive(Clone, Copy, Default)]
struct Wiring {
    painted_mask: bool,
    chain: bool,
}

/// One evaluated request (one or more ports of one node).
struct Run {
    out: Fields,
    backends: BTreeMap<NodeId, BTreeSet<BackendTag>>,
    notices: Vec<String>,
}

/// A GPU-side run with what it needs for the checks.
struct GpuSide {
    fx: Arc<FaultyExecutor>,
    setup: GpuSetup,
    px: ParallelExecutor,
}

impl Rig {
    fn registry(&self) -> Result<Arc<Registry>, String> {
        let mut reg = Registry::new();
        fixtures::register(&mut reg);
        chain::register(&mut reg);
        reg.try_add(self.node.clone())
            .map_err(|e| format!("the node does not register: {e:?}"))?;
        Ok(Arc::new(reg))
    }

    fn kernels(&self, reg: &Registry) -> Result<GpuRegistry, AttachError> {
        let mut k = GpuRegistry::for_nodes(reg);
        k.try_attach(self.kernel)?;
        chain::attach(&mut k);
        Ok(k)
    }

    fn stale(&self) -> Outcome {
        let reg = match self.registry() {
            Ok(r) => r,
            Err(e) => return Outcome::Fail(e),
        };
        match self.kernels(&reg) {
            Ok(_) => Outcome::Pass,
            Err(AttachError::Stale(st)) => stale_outcome(
                self.tier,
                format!(
                    "kernel v{} is for impl_version {}, the node is at {}",
                    st.kernel_version, st.for_impl_version, st.node_impl_version
                ),
            ),
            Err(e) => Outcome::Fail(format!("the kernel does not attach: {e:?}")),
        }
    }

    fn engine(&self) -> Result<ParallelExecutor, String> {
        Ok(ParallelExecutor::new(Arc::new(Engine::new(
            self.registry()?,
            Budget::new(HARNESS_BUDGET),
        ))))
    }

    fn base_opts(&self) -> EvalOpts {
        let context = if self.global {
            self.s.sim_res
        } else {
            DEFAULT_CONTEXT_RES
        };
        EvalOpts {
            world: self.s.world.clone(),
            threads: runner::eval_threads(),
            ..EvalOpts::build(context)
        }
    }

    /// A fresh engine and a GPU setup on a fresh wrapper of the executor.
    fn gpu(&self, strict: bool) -> Result<GpuSide, String> {
        let reg = self.registry()?;
        let kernels = self
            .kernels(&reg)
            .map_err(|e| format!("the kernel does not attach: {e:?}"))?;
        let fx = Arc::new(FaultyExecutor::new(self.exec.clone()).with_selftest(SelfTest::Passed));
        let setup = GpuSetup::new(
            fx.clone(),
            Arc::new(kernels),
            ComputePolicy::GpuPreferred,
            Arc::new(StaticCost),
        )
        .with_strict(strict);
        Ok(GpuSide {
            fx,
            setup,
            px: self.engine()?,
        })
    }

    fn gpu_opts(&self, side: &GpuSide) -> EvalOpts {
        EvalOpts {
            compute: Some(side.setup.clone()),
            ..self.base_opts()
        }
    }

    fn params(&self, set: u32) -> Params {
        random_params(self.spec.params, set, PARAM_SEED)
    }

    /// The first of [`Self::ports`]: the output the single-output checks compare.
    fn first_port(&self) -> Result<&'static str, String> {
        self.ports()
            .first()
            .copied()
            .ok_or_else(|| "the kernel lists no output".to_string())
    }

    /// The kernel's field outputs (ports of the node under test that rule 12 compares). A
    /// `Masks` output a kernel lists (GP4b: the engine wants every output of a node, so a
    /// kernel must list it to run at all) is checked by the kernel's own tests.
    fn ports(&self) -> Vec<&'static str> {
        self.kspec
            .outputs
            .iter()
            .map(|o| o.id)
            .filter(|id| {
                self.spec
                    .outputs
                    .iter()
                    .any(|s| s.id == *id && s.kind.field_kind().is_some())
            })
            .collect()
    }

    fn build(&self, params: &Params, w: Wiring) -> Result<Built, String> {
        let mut g = GraphDoc::new();
        let mut doc = NodeDoc::new(self.spec.type_id);
        doc.params = params.clone();
        let target = g.add_node(doc);
        let mut notes = Vec::new();
        let mask_input = self
            .spec
            .inputs
            .iter()
            .find(|i| i.id == "mask" && i.kind == PortKind::Mask)
            .map(|i| i.id);
        let source = |g: &mut GraphDoc,
                      kind: PortKind,
                      variant: i64,
                      salt: i64,
                      to: &str,
                      slot: u32|
         -> Result<(), String> {
            let mut s = NodeDoc::new(source_type(kind));
            s.params.set("variant", ParamValue::Int(variant));
            s.params.set("salt", ParamValue::Int(salt));
            let id = g.add_node(s);
            g.connect(Edge {
                from: PortRef::new(id, "out"),
                to: PortRef::new(target, to),
                slot,
            })
            .map_err(|e| format!("wiring `{to}`: {e:?}"))
        };
        for (k, inp) in self.spec.inputs.iter().enumerate() {
            let variant = match inp.kind {
                PortKind::Height => Terrain::Rolling.variant(),
                PortKind::Mask if w.painted_mask && Some(inp.id) == mask_input => {
                    MaskShape::Disc.variant()
                }
                _ => 0,
            };
            let slots = if inp.variadic { 2 } else { 1 };
            for slot in 0..slots {
                source(
                    &mut g,
                    inp.kind,
                    variant,
                    (k as i64) * SALT_PER_INPUT + i64::from(slot) + 1,
                    inp.id,
                    slot,
                )?;
            }
        }
        if w.painted_mask && mask_input.is_none() {
            if self.spec.maskable {
                source(
                    &mut g,
                    PortKind::Mask,
                    MaskShape::Disc.variant(),
                    MASK_SOURCE_SALT,
                    MASK_PORT,
                    0,
                )?;
                notes.push("painted disc mask on fx.mask".into());
            } else {
                notes.push("the node has no `mask` input and is not maskable: no mask".into());
            }
        } else if w.painted_mask {
            notes.push("painted disc mask on the `mask` input".into());
        }
        let mut chain_id = None;
        if w.chain {
            let (port, kind) = self
                .kspec
                .outputs
                .iter()
                .find_map(|o| {
                    let spec = self.spec.outputs.iter().find(|s| s.id == o.id)?;
                    chain::type_for(spec.kind).map(|_| (o.id, spec.kind))
                })
                .ok_or("no kernel output is a field the chain node takes")?;
            let ty = chain::type_for(kind).ok_or("no chain node for the output kind")?;
            let c = g.add_node(NodeDoc::new(ty));
            g.connect(Edge {
                from: PortRef::new(target, port),
                to: PortRef::new(c, chain::IN),
                slot: 0,
            })
            .map_err(|e| format!("wiring the chain node: {e:?}"))?;
            notes.push(format!("output `{port}` feeds {ty}"));
            chain_id = Some(c);
        }
        Ok(Built {
            graph: GraphSnapshot::new(g, 0),
            target,
            chain: chain_id,
            notes,
        })
    }

    /// Evaluates `ports` of `node` on `r`.
    fn eval(
        &self,
        px: &ParallelExecutor,
        b: &Built,
        node: NodeId,
        ports: &[&str],
        r: Region,
        o: &EvalOpts,
    ) -> Result<Run, String> {
        let mut run = Run {
            out: Fields::new(),
            backends: BTreeMap::new(),
            notices: Vec::new(),
        };
        for p in ports {
            let out = px.evaluate(&b.graph, &PortRef::new(node, p), r, o, &CancelToken::new());
            run.notices
                .extend(out.report.gpu_notices.iter().map(|n| n.text.clone()));
            for (n, t) in out.exec.backends {
                run.backends.entry(n).or_default().extend(t);
            }
            let d = out.result.map_err(|e| format!("output `{p}`: {e}"))?;
            let f = d
                .as_field()
                .cloned()
                .ok_or_else(|| format!("output `{p}` is not a field"))?;
            run.out.insert((*p).to_string(), f);
        }
        Ok(run)
    }

    fn cpu(&self, b: &Built, node: NodeId, ports: &[&str], r: Region) -> Result<Fields, String> {
        let px = self.engine()?;
        Ok(self.eval(&px, b, node, ports, r, &self.base_opts())?.out)
    }

    /// Why `node` was planned on the CPU (for messages).
    fn cpu_reason(&self, side: &GpuSide, b: &Built, node: NodeId, port: &str, r: Region) -> String {
        match side
            .px
            .engine()
            .plan(&b.graph, &PortRef::new(node, port), r, &self.gpu_opts(side))
        {
            Ok(plan) => plan
                .steps_of(node)
                .find_map(|(_, s)| s.backend.cpu_reason.as_ref().map(|c| c.to_string()))
                .unwrap_or_else(|| "no CPU reason in the plan".into()),
            Err(e) => format!("planning failed: {e}"),
        }
    }

    /// The assertion that `nodes` ran on the GPU in `run`.
    fn verify_gpu(
        &self,
        side: &GpuSide,
        b: &Built,
        run: &Run,
        nodes: &[NodeId],
        r: Region,
    ) -> Result<(), String> {
        for n in nodes {
            let tags = run.backends.get(n).cloned().unwrap_or_default();
            let on_gpu = if self.global && *n == b.target {
                // a Global node: `prepare` (and context passes) always run on the CPU (rule
                // A2.2); the tile phase must have run on the GPU (GP4b)
                tags.iter().any(BackendTag::is_gpu)
            } else {
                !tags.is_empty() && tags.iter().all(BackendTag::is_gpu)
            };
            if !on_gpu {
                let port = self.ports().first().copied().unwrap_or("out");
                let port = if Some(*n) == b.chain {
                    chain::OUT
                } else {
                    port
                };
                return Err(format!(
                    "node {n:?} did not run on the GPU (backends {:?}; plan says: {})",
                    tags.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
                    self.cpu_reason(side, b, *n, port, r)
                ));
            }
        }
        if !run.notices.is_empty() {
            return Err(format!("GPU notices: {:?}", run.notices));
        }
        let recs = side.fx.records();
        if recs.is_empty() {
            return Err("no GPU job ran".into());
        }
        for j in &recs {
            if let Err(e) = &j.result {
                return Err(format!("GPU job {} failed: {e}", j.job));
            }
            if !j.did_gpu_work() {
                return Err(format!(
                    "GPU job {} made {} dispatches and {} readbacks: the kernel did not compute \
                     its result on the GPU",
                    j.job, j.dispatches, j.readbacks
                ));
            }
            // Plan 2.10: `GpuKernel::eval` runs on the GPU lane thread; pool threads never
            // block on the device.
            if j.thread != GPU_LANE_NAME {
                return Err(format!(
                    "GPU job {} ran on thread `{}`, not on the GPU lane `{GPU_LANE_NAME}`",
                    j.job, j.thread
                ));
            }
        }
        Ok(())
    }

    /// GPU run of the node under test (strict), with the ran-on-GPU assertion.
    fn gpu_run(&self, b: &Built, r: Region) -> Result<Fields, String> {
        let side = self.gpu(true)?;
        let run = self.eval(
            &side.px,
            b,
            b.target,
            &self.ports(),
            r,
            &self.gpu_opts(&side),
        )?;
        self.verify_gpu(&side, b, &run, &[b.target], r)?;
        Ok(run.out)
    }

    /// Compares every kernel output at the kernel's tolerance; `Err` lists the failures.
    fn compare_tol(&self, cpu: &Fields, gpu: &Fields, factor: f32) -> Result<Vec<String>, String> {
        let span = self.s.world.height_span();
        let mut notes = Vec::new();
        for o in self.kspec.outputs {
            let (Some(c), Some(g)) = (cpu.get(o.id), gpu.get(o.id)) else {
                continue;
            };
            compare_field(c, g, o.tol, o.scale.value(span) * factor)
                .map(|n| notes.push(format!("`{}`: {n}", o.id)))
                .map_err(|e| format!("output `{}`: {e}", o.id))?;
        }
        Ok(notes)
    }

    fn check(&self, c: Check, notes: &mut Vec<String>) -> Result<Outcome, String> {
        match c {
            Check::Stale => Ok(self.stale()),
            Check::RanOnGpu => self.ran_on_gpu(),
            Check::CpuParity => self.cpu_parity(notes),
            Check::TiledWhole => self.tiled_whole(notes),
            Check::SecondRun => self.second_run(),
            Check::FarCorner => self.far_corner(notes),
            Check::Cancel => self.cancel(notes),
            Check::MaskChain => self.mask_chain(notes),
            Check::Faults => self.faults(notes),
            Check::TiledFault => self.tiled_fault(notes),
        }
    }

    fn ran_on_gpu(&self) -> Result<Outcome, String> {
        let b = self.build(&self.params(0), Wiring::default())?;
        Ok(match self.gpu_run(&b, self.s.region) {
            Ok(_) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        })
    }

    fn cpu_parity(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let sets = match self.tier {
            Tier::Quick => PARAM_SETS.0,
            Tier::Full => PARAM_SETS.1,
        };
        let r = self.s.region;
        for set in 0..sets {
            let b = self.build(&self.params(set), Wiring::default())?;
            let side = self.gpu(true)?;
            let o = self.gpu_opts(&side);
            let run = self.eval(&side.px, &b, b.target, &self.ports(), r, &o)?;
            if let Err(e) = self.verify_gpu(&side, &b, &run, &[b.target], r) {
                if set == 0 {
                    return Ok(Outcome::Fail(format!("parameter set 0: {e}")));
                }
                notes.push(format!("parameter set {set} left out: {e}"));
                continue;
            }
            let cpu = self.cpu(&b, b.target, &self.ports(), r)?;
            match self.compare_tol(&cpu, &run.out, 1.0) {
                Ok(n) => notes.extend(n.into_iter().map(|n| format!("set {set}: {n}"))),
                Err(e) => return Ok(Outcome::Fail(format!("parameter set {set}: {e}"))),
            }
        }
        Ok(Outcome::Pass)
    }

    fn tiled_whole(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let b = self.build(&self.params(0), Wiring::default())?;
        let whole = self.gpu_run(&b, self.s.region)?;
        let mut parts: BTreeMap<String, Field> = BTreeMap::new();
        for t in &self.s.tiles {
            let tile = self.gpu_run(&b, *t)?;
            for (k, f) in tile {
                let w = whole
                    .get(&k)
                    .ok_or_else(|| format!("no whole result for `{k}`"))?;
                let acc = parts.entry(k).or_insert_with(|| {
                    Field::with_channels(w.kind, self.s.region, w.channels).with_unit(w.unit)
                });
                acc.paste(&f).map_err(|e| e.to_string())?;
            }
        }
        let pointwise = self.spec.locality == Locality::Pointwise;
        for (k, w) in &whole {
            let t = parts
                .get(k)
                .ok_or_else(|| format!("no tiled result for `{k}`"))?;
            if pointwise {
                if !w.bits_eq(t) {
                    let d = field_diff(w, t)?;
                    return Ok(Outcome::Fail(format!(
                        "output `{k}`: tiled differs from whole (Pointwise kernels must be \
                         bit-equal): max difference {:.3e}",
                        d.max_abs
                    )));
                }
            } else {
                let d = field_diff(w, t)?;
                if !d.within(self.cfg.tile_tol) {
                    return Ok(Outcome::Fail(format!(
                        "output `{k}`: tiled differs from whole by {:.3e} of the range, bound {:e}",
                        d.rel_max(),
                        self.cfg.tile_tol
                    )));
                }
                notes.push(format!("`{k}`: {:.3e} of the range", d.rel_max()));
            }
        }
        notes.push(format!("{} tiles", self.s.tiles.len()));
        Ok(Outcome::Pass)
    }

    fn second_run(&self) -> Result<Outcome, String> {
        let b = self.build(&self.params(0), Wiring::default())?;
        let a = self.gpu_run(&b, self.s.region)?;
        let c = self.gpu_run(&b, self.s.region)?;
        for (k, f) in &a {
            let g = c
                .get(k)
                .ok_or_else(|| format!("no second result for `{k}`"))?;
            if !f.bits_eq(g) {
                return Ok(Outcome::Fail(format!(
                    "output `{k}`: the second run gave other bits"
                )));
            }
        }
        Ok(Outcome::Pass)
    }

    fn far_corner(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let b = self.build(&self.params(0), Wiring::default())?;
        let r = self.s.far_corner;
        let gpu = self.gpu_run(&b, r)?;
        if let Some((k, _)) = gpu.iter().find(|(_, f)| !f.all_finite()) {
            return Ok(Outcome::Fail(format!(
                "output `{k}` is not finite at the far corner"
            )));
        }
        let cpu = self.cpu(&b, b.target, &self.ports(), r)?;
        match self.compare_tol(&cpu, &gpu, 1.0) {
            Ok(n) => {
                notes.extend(n);
                notes.push(format!("region at world pixel {:?}", r.world_px()));
                Ok(Outcome::Pass)
            }
            Err(e) => Ok(Outcome::Fail(format!("far corner: {e}"))),
        }
    }

    /// One cancel trial on an `n` px request: the outcome, the latency (`None` when the request
    /// finished before the cancel) and the GPU side it ran on.
    fn cancel_trial(
        &self,
        b: &Built,
        n: u32,
    ) -> Result<(ExecOutcome, Option<Duration>, GpuSide), String> {
        let r = TestSetup::new(
            ConformanceCfg {
                size: n,
                ..self.cfg
            },
            self.tier,
            self.s.world.clone(),
        )
        .region;
        let side = self.gpu(false)?;
        let o = self.gpu_opts(&side);
        let token = CancelToken::new();
        let port = self.first_port()?;
        let (res, done_at, cancel_at) = std::thread::scope(|sc| {
            let h = sc.spawn(|| {
                let out = side
                    .px
                    .evaluate(&b.graph, &PortRef::new(b.target, port), r, &o, &token);
                (out, Instant::now())
            });
            std::thread::sleep(CANCEL_AFTER);
            let cancel_at = Instant::now();
            token.cancel();
            if let Some(hook) = &self.hook {
                hook();
            }
            match h.join() {
                Ok((out, done)) => (Ok(out), done, cancel_at),
                Err(_) => (
                    Err("the request panicked".to_string()),
                    Instant::now(),
                    cancel_at,
                ),
            }
        });
        let out = res?;
        let lat = (done_at > cancel_at).then(|| done_at - cancel_at);
        Ok((out, lat, side))
    }

    fn cancel(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let n0 = match self.tier {
            Tier::Quick => CANCEL_SIZE.0,
            Tier::Full => CANCEL_SIZE.1,
        };
        let b = self.build(&self.params(0), Wiring::default())?;
        // Grow the request until it is still running when the cancel comes (direct mode only).
        let sizes: Vec<u32> = [n0, n0 * 2, n0 * 4]
            .into_iter()
            .filter(|n| *n <= DIRECT_MAX_PX)
            .collect();
        let mut last = None;
        for (i, n) in sizes.iter().enumerate() {
            let (out, lat, side) = self.cancel_trial(&b, *n)?;
            let more = i + 1 < sizes.len();
            if lat.is_none() && more {
                notes.push(format!("the {n} px request finished before the cancel"));
                continue;
            }
            last = Some((out, lat, side, *n));
            break;
        }
        let (out, lat, side, n) = last.ok_or("no cancel trial ran")?;
        match lat {
            None => notes.push(format!(
                "the {n} px request finished before the cancel ({} ms after start); latency not measured",
                CANCEL_AFTER.as_millis()
            )),
            Some(lat) => {
                notes.push(format!(
                    "returned {:.1} ms after the cancel ({n} px, gate {} ms)",
                    lat.as_secs_f64() * 1e3,
                    SOFTWARE_CANCEL_GATE.as_millis()
                ));
                if lat > SOFTWARE_CANCEL_GATE {
                    return Ok(Outcome::Fail(format!(
                        "returned {} ms after the cancel, gate {} ms",
                        lat.as_millis(),
                        SOFTWARE_CANCEL_GATE.as_millis()
                    )));
                }
                match &out.result {
                    Err(EvalError::Cancelled) | Ok(_) => {}
                    Err(e) => {
                        return Ok(Outcome::Fail(format!("cancelled request ended with {e}")));
                    }
                }
            }
        }
        if !out.report.gpu_notices.is_empty() {
            return Ok(Outcome::Fail(format!(
                "a cancel is not a GPU failure, but notices were recorded: {:?}",
                out.report.gpu_notices
            )));
        }
        if side.setup.session.is_kernel_off(self.kspec.type_id) {
            return Ok(Outcome::Fail("the cancel switched the kernel off".into()));
        }
        // The device must still work after the cancel.
        self.gpu_run(&b, self.s.region)
            .map_err(|e| format!("after the cancel: {e}"))?;
        Ok(Outcome::Pass)
    }

    fn mask_chain(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let b = self.build(
            &self.params(0),
            Wiring {
                painted_mask: true,
                chain: true,
            },
        )?;
        notes.extend(b.notes.iter().cloned());
        let Some(c) = b.chain else {
            return Ok(Outcome::Skip("no chain node".into()));
        };
        let r = self.s.region;
        let side = self.gpu(true)?;
        let o = self.gpu_opts(&side);
        let run = self.eval(&side.px, &b, c, &[chain::OUT], r, &o)?;
        if let Err(e) = self.verify_gpu(&side, &b, &run, &[b.target, c], r) {
            return Ok(Outcome::Fail(e));
        }
        let cpu = self.cpu(&b, c, &[chain::OUT], r)?;
        // The chain output is half the masked output of the node under test.
        let o0 = self
            .kspec
            .outputs
            .iter()
            .find(|o| {
                self.spec
                    .outputs
                    .iter()
                    .any(|s| s.id == o.id && chain::type_for(s.kind).is_some())
            })
            .ok_or("no chained output")?;
        let span = self.s.world.height_span();
        let (Some(cf), Some(gf)) = (cpu.get(chain::OUT), run.out.get(chain::OUT)) else {
            return Err("no chain output".into());
        };
        match compare_field(cf, gf, o0.tol, o0.scale.value(span) * 0.5) {
            Ok(n) => notes.push(format!("chain output: {n}")),
            Err(e) => return Ok(Outcome::Fail(format!("chain output: {e}"))),
        }
        Ok(Outcome::Pass)
    }

    /// The GPU-tagged cache keys of the node under test in the plans of `regions`.
    fn gpu_keys(
        &self,
        side: &GpuSide,
        b: &Built,
        port: &str,
        regions: &[Region],
    ) -> Result<Vec<CacheKey>, String> {
        let o = self.gpu_opts(side);
        let mut keys = Vec::new();
        for r in regions {
            let plan = side
                .px
                .engine()
                .plan(&b.graph, &PortRef::new(b.target, port), *r, &o)
                .map_err(|e| format!("planning: {e}"))?;
            keys.extend(
                plan.steps
                    .iter()
                    .filter(|s| s.node == b.target && s.backend.is_gpu())
                    .map(|s| s.key),
            );
        }
        Ok(keys)
    }

    /// The fallback assertions shared by `Faults` and `TiledFault`.
    #[allow(clippy::too_many_arguments)]
    fn fallback_ok(
        &self,
        what: &str,
        side: &GpuSide,
        b: &Built,
        keys: &[CacheKey],
        result: &Result<Data, EvalError>,
        cpu: &Field,
        notices: usize,
        backends: &BTreeMap<NodeId, BTreeSet<BackendTag>>,
    ) -> Result<(), String> {
        let d = result.as_ref().map_err(|e| format!("{what}: {e}"))?;
        let f = d.as_field().ok_or_else(|| format!("{what}: not a field"))?;
        if !f.bits_eq(cpu) {
            return Err(format!("{what}: the result is not the CPU result"));
        }
        if notices != 1 {
            return Err(format!("{what}: {notices} GPU notices, exactly 1 expected"));
        }
        if let Some(k) = keys.iter().find(|k| side.px.engine().cache().contains(k)) {
            return Err(format!(
                "{what}: a GPU-tagged cache entry of the node is kept ({k:?})"
            ));
        }
        for (n, tags) in backends {
            if tags.len() != 1 {
                return Err(format!("{what}: node {n:?} has two backends {tags:?}"));
            }
        }
        if backends
            .get(&b.target)
            .is_none_or(|t| !t.contains(&BackendTag::Cpu))
        {
            return Err(format!(
                "{what}: the node is not CPU-tagged after the fallback"
            ));
        }
        Ok(())
    }

    fn faults(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let b = self.build(&self.params(0), Wiring::default())?;
        let r = self.s.region;
        let port = self.first_port()?;
        let cpu = self.cpu(&b, b.target, &[port], r)?;
        let cpu = cpu.get(port).ok_or("no CPU result")?.clone();
        let mut fired = 0;
        for e in GpuError::all() {
            for p in FaultPoint::ALL {
                let what = format!("{} at {}", e.short(), p.label());
                let side = self.gpu(false)?;
                let keys = self.gpu_keys(&side, &b, port, &[r])?;
                if keys.is_empty() {
                    return Ok(Outcome::Fail(format!(
                        "the node is not planned on the GPU: {}",
                        self.cpu_reason(&side, &b, b.target, port, r)
                    )));
                }
                side.fx.inject(Fault::new(1, p, e.clone()));
                let out = side.px.evaluate(
                    &b.graph,
                    &PortRef::new(b.target, port),
                    r,
                    &self.gpu_opts(&side),
                    &CancelToken::new(),
                );
                let did_fire = side.fx.records().first().is_some_and(|j| j.fired);
                if !did_fire {
                    match p {
                        FaultPoint::Upload(_) => {
                            // A source kernel uploads nothing.
                            continue;
                        }
                        _ => {
                            return Ok(Outcome::Fail(format!(
                                "{what}: the fault never fired (the kernel made no {})",
                                p.label()
                            )));
                        }
                    }
                }
                fired += 1;
                if let Err(m) = self.fallback_ok(
                    &what,
                    &side,
                    &b,
                    &keys,
                    &out.result,
                    &cpu,
                    out.report.gpu_notices.len(),
                    &out.exec.backends,
                ) {
                    return Ok(Outcome::Fail(m));
                }
            }
        }
        notes.push(format!("{fired} faults injected"));
        self.strict_fault_fails(&b, port)
    }

    /// Strict mode: a fault is a failure of the request, never a fallback.
    fn strict_fault_fails(&self, b: &Built, port: &'static str) -> Result<Outcome, String> {
        let r = self.s.region;
        let side = self.gpu(true)?;
        side.fx.inject(Fault::new(
            1,
            FaultPoint::Dispatch(1),
            GpuError::OutOfMemory,
        ));
        let out = side.px.evaluate(
            &b.graph,
            &PortRef::new(b.target, port),
            r,
            &self.gpu_opts(&side),
            &CancelToken::new(),
        );
        if !matches!(
            out.result,
            Err(EvalError::Gpu {
                error: GpuError::OutOfMemory,
                ..
            })
        ) {
            return Ok(Outcome::Fail(format!(
                "strict mode: a fault must fail the request, got {:?}",
                out.result.as_ref().map(|_| "a result")
            )));
        }
        Ok(Outcome::Pass)
    }

    fn tiled_fault(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let t = (self.s.size / 4).max(8);
        let world = &self.s.world;
        let g = world.grid_region(t * 8);
        let [gx, gy] = g.world_px();
        let align = |v: i64| v.div_euclid(i64::from(t)) * i64::from(t) + i64::from(t);
        let region = Region::on_grid(g.px, align(gx), align(gy), 4 * t, 4 * t);
        let tiles = tile_grid(&region, t);
        if tiles.len() != TILED_FAULT_TILES {
            return Err(format!(
                "the test request has {} tiles, not 16",
                tiles.len()
            ));
        }
        let b = self.build(&self.params(0), Wiring::default())?;
        let port = self.first_port()?;
        let target = PortRef::new(b.target, port);
        let topts = TiledOpts {
            tile_px: t,
            force: true,
            ..TiledOpts::default()
        };
        let cpu_px = self.engine()?;
        let cpu = tiled::evaluate(
            &cpu_px,
            &b.graph,
            &target,
            region,
            &self.base_opts(),
            &topts,
            &CancelToken::new(),
        )
        .result
        .map_err(|e| format!("CPU tiled request: {e}"))?;
        let cpu = cpu.as_field().ok_or("CPU result is not a field")?.clone();
        for (e, p) in [
            (GpuError::OutOfMemory, FaultPoint::Dispatch(1)),
            (GpuError::DeviceLost, FaultPoint::AfterJob),
        ] {
            let what = format!("{} at {} of job {TILED_FAULT_JOB}", e.short(), p.label());
            let side = self.gpu(false)?;
            let regions: Vec<Region> = tiles.iter().map(|t| t.region).collect();
            let keys = self.gpu_keys(&side, &b, port, &regions)?;
            if keys.len() < TILED_FAULT_TILES {
                return Ok(Outcome::Fail(format!(
                    "only {} of 16 tiles are planned on the GPU: {}",
                    keys.len(),
                    self.cpu_reason(&side, &b, b.target, port, region)
                )));
            }
            side.fx.inject(Fault::new(TILED_FAULT_JOB, p, e.clone()));
            let out = tiled::evaluate(
                &side.px,
                &b.graph,
                &target,
                region,
                &self.gpu_opts(&side),
                &topts,
                &CancelToken::new(),
            );
            if out.stats.direct {
                return Err("the request ran in direct mode".into());
            }
            let recs = side.fx.records();
            let fired = recs
                .iter()
                .find(|j| j.job == TILED_FAULT_JOB)
                .is_some_and(|j| j.fired);
            if !fired {
                return Ok(Outcome::Fail(format!(
                    "{what}: the fault never fired ({} GPU jobs ran)",
                    recs.len()
                )));
            }
            let gpu_before = recs
                .iter()
                .filter(|j| j.job < TILED_FAULT_JOB && j.result.is_ok())
                .count();
            if let Err(m) = self.fallback_ok(
                &what,
                &side,
                &b,
                &keys,
                &out.result,
                &cpu,
                out.report.gpu_notices.len(),
                &out.stats.backends,
            ) {
                return Ok(Outcome::Fail(m));
            }
            notes.push(format!(
                "{what}: {gpu_before} GPU tiles made before the fault were dropped, {} restart(s)",
                out.stats.restarts
            ));
        }
        Ok(Outcome::Pass)
    }
}

/// Compares `got` with the reference at `tol` (scale `scale`). `Ok` gives a short note with the
/// measured numbers.
pub fn compare_field(
    reference: &Field,
    got: &Field,
    tol: terrane_core::gpu::types::GpuTol,
    scale: f32,
) -> Result<String, String> {
    if reference.region != got.region {
        return Err(format!(
            "regions differ: {:?} and {:?}",
            reference.region, got.region
        ));
    }
    if reference.channels != got.channels {
        return Err(format!(
            "channels differ: {} and {}",
            reference.channels, got.channels
        ));
    }
    let rep = tol.compare(reference.data(), got.data(), scale);
    let msg = format!(
        "max {:.3e}, rms {:.3e}, {} outliers of {} values, {} non-finite (tolerance max {:e} rms {:e} outliers {:e}, scale {scale})",
        rep.max_abs,
        rep.rms,
        rep.outliers,
        rep.values,
        rep.non_finite,
        tol.max_abs,
        tol.rms,
        tol.outlier_fraction
    );
    if rep.pass { Ok(msg) } else { Err(msg) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::gpu::types::GpuTol;

    #[test]
    fn kernel_selection_from_env_value() {
        assert_eq!(selected_kernels(None), None);
        assert_eq!(selected_kernels(Some("  ")), None);
        let s = selected_kernels(Some("a.b, c.d,,")).unwrap_or_default();
        assert_eq!(s.len(), 2);
        assert!(s.contains("a.b") && s.contains("c.d"));
    }

    #[test]
    fn stale_is_a_warning_in_quick_and_a_failure_in_full() {
        assert!(matches!(
            stale_outcome(Tier::Quick, "x".into()),
            Outcome::Warn(_)
        ));
        assert!(stale_outcome(Tier::Full, "x".into()).is_fail());
    }

    #[test]
    fn check_titles_are_distinct() {
        let t: BTreeSet<_> = Check::ALL.iter().map(|c| c.title()).collect();
        assert_eq!(t.len(), Check::ALL.len());
    }

    fn report(outcomes: &[(Check, Outcome)]) -> KernelReport {
        KernelReport {
            type_id: "a.b".into(),
            kernel_version: 3,
            results: outcomes
                .iter()
                .map(|(c, o)| CheckResult {
                    check: *c,
                    outcome: o.clone(),
                    notes: vec!["n".into()],
                })
                .collect(),
        }
    }

    #[test]
    fn report_queries_and_summary() {
        let r = report(&[
            (Check::Stale, Outcome::Warn("w".into())),
            (Check::CpuParity, Outcome::Pass),
            (Check::Cancel, Outcome::Skip("s".into())),
        ]);
        assert!(r.is_ok());
        assert!(r.passed(Check::CpuParity));
        assert!(!r.failed(Check::Stale));
        assert_eq!(r.outcome(Check::Faults), None);
        let s = r.summary();
        assert!(s.contains("a.b v3: ok") && s.contains("[WARN]") && s.contains("[skip]"));
        let bad = report(&[(Check::Faults, Outcome::Fail("f".into()))]);
        assert_eq!(bad.failures(), vec![Check::Faults]);
        assert!(!bad.is_ok());
        let pack = GpuPackReport {
            kernels: vec![r.clone(), bad],
            ..GpuPackReport::default()
        };
        assert!(!pack.is_ok());
        assert!(pack.summary().contains("FAILED"));
        let pack = GpuPackReport {
            kernels: vec![r],
            problems: vec!["p".into()],
            ..GpuPackReport::default()
        };
        assert!(!pack.is_ok());
        assert!(std::panic::catch_unwind(|| pack.assert_ok()).is_err());
        GpuPackReport::default().assert_ok();
    }

    #[test]
    fn compare_field_uses_tolerance_and_scale() {
        let r = Region::on_grid(1.0, 0, 0, 4, 1);
        let a = Field::from_fn(terrane_core::field::FieldKind::Height, r, |x, _, _| {
            x as f32
        });
        let mut b = a.clone();
        b.data_mut()[2] += 0.05;
        // 2e-5 of 4096 m = 0.08 m: within.
        assert!(compare_field(&a, &b, GpuTol::SMOOTH, 4096.0).is_ok());
        // scale 1: 0.05 is an outlier.
        assert!(compare_field(&a, &b, GpuTol::SMOOTH, 1.0).is_err());
        let other = Field::filled(
            terrane_core::field::FieldKind::Height,
            Region::on_grid(1.0, 1, 0, 4, 1),
            0.0,
        );
        assert!(compare_field(&a, &other, GpuTol::SMOOTH, 1.0).is_err());
        b.data_mut()[0] = f32::NAN;
        assert!(compare_field(&a, &b, GpuTol::SMOOTH, 4096.0).is_err());
    }
}
