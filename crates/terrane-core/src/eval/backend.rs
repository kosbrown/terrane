//! Backend choice in the planning step, the backend tag, the attempt wrapper with CPU fallback,
//! switch-off state, strict mode and a mock executor (plan 2.10).
//!
//! Owner: GP0. The engine (E1, E1d) uses it like this:
//!
//! 1. Once per graph edit (preview session) or per build: [`BackendSnapshot::take`] with the
//!    `GpuSetup` of `EvalOpts.compute` and the largest job of the session's top rung or of the
//!    build. The snapshot freezes the adapter, the self-test results and the cost model.
//! 2. For every node: [`BackendSnapshot::plan`] gives a [`BackendDecision`]. Its inputs are
//!    static: policy, adapter and limits, kernel, `supports`, wanted outputs, self-test state,
//!    calibration and the largest job. Never the thread count, never the size of the single
//!    request, never the free memory. `prepare` and context-pass requests are always CPU.
//! 3. The [`BackendTag`] of the decision goes into the cache key (downstream keys include it).
//! 4. A GPU decision runs through [`attempt`] (or [`run_node`], which also does the CPU path
//!    and the re-plan). Any `GpuError` or non-finite output discards the attempt's outputs,
//!    switches the kernel off for the session, records exactly one notice, and the request is
//!    planned again (now CPU-tagged). In strict mode (`TERRANE_GPU_STRICT=1`) the error is
//!    returned as a failure instead.

use crate::ctx::{CoarseOutputs, CtxBackend, EvalCtx, LevelInfo, Quality};
use crate::data::{Data, PortKind, Resource, ResourceId};
use crate::error::{NodeError, guarded_result, panic_message};
use crate::field::{Field, FieldKind};
use crate::gpu::types::{
    ComputePolicy, GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuJob, GpuKernel,
    GpuKernelSpec, GpuProg, GpuSetup, GpuStatus, SelfTest,
};
use crate::gpu::wgsl::{DEFAULT_STRIP_ROWS, StripUniform, strips};
use crate::maskset::MaskSet;
use crate::node::{GlobalState, Node};
use crate::params::Params;
use crate::paths::PathSet;
use crate::points::PointSet;
use crate::region::Region;
use crate::spec::NodeSpec;
use crate::world::WorldInfo;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::ThreadId;
use thiserror::Error;

// ---------------------------------------------------------------------------------------------
// Session state: switch-off and notices
// ---------------------------------------------------------------------------------------------

/// A message for the user about a GPU fallback ("Blur ran on the CPU: GPU out of memory").
#[derive(Clone, Debug, PartialEq)]
pub struct GpuNotice {
    pub type_id: String,
    pub label: String,
    pub error: GpuError,
    pub text: String,
    /// True when this failure turned GPU compute off for the whole session (banner).
    pub session_off: bool,
}

#[derive(Debug, Default)]
struct SessionState {
    off_kernels: BTreeSet<String>,
    session_off: bool,
    device_losses: u32,
    notices: Vec<GpuNotice>,
}

/// Switch-off state and notices of one preview session or one build. Shared by every request
/// of the session through `GpuSetup.session`.
#[derive(Debug, Default)]
pub struct GpuSession {
    state: Mutex<SessionState>,
}

/// Device losses after which GPU compute is off for the session (a lost device is created
/// again once).
pub const MAX_DEVICE_LOSSES: u32 = 2;

impl GpuSession {
    fn lock(&self) -> MutexGuard<'_, SessionState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Switch one kernel off for the rest of the session.
    pub fn switch_off_kernel(&self, type_id: &str) {
        self.lock().off_kernels.insert(type_id.to_string());
    }

    pub fn is_kernel_off(&self, type_id: &str) -> bool {
        self.lock().off_kernels.contains(type_id)
    }

    /// Switch GPU compute off for the rest of the session.
    pub fn switch_off_session(&self) {
        self.lock().session_off = true;
    }

    pub fn is_session_off(&self) -> bool {
        self.lock().session_off
    }

    pub fn device_losses(&self) -> u32 {
        self.lock().device_losses
    }

    /// The notices so far (not removed).
    pub fn notices(&self) -> Vec<GpuNotice> {
        self.lock().notices.clone()
    }

    /// Remove and return the notices so far (the UI shows them once).
    pub fn take_notices(&self) -> Vec<GpuNotice> {
        std::mem::take(&mut self.lock().notices)
    }

    /// Record a failed attempt: switch the kernel off, count device losses, and add exactly one
    /// notice. Returns that notice.
    pub fn record_failure(&self, type_id: &str, label: &str, error: &GpuError) -> GpuNotice {
        let mut s = self.lock();
        s.off_kernels.insert(type_id.to_string());
        let mut session_off = false;
        if *error == GpuError::DeviceLost {
            s.device_losses += 1;
            if s.device_losses >= MAX_DEVICE_LOSSES {
                s.session_off = true;
                session_off = true;
            }
        }
        let text = if session_off {
            format!(
                "{label} ran on the CPU: the graphics device was lost again; GPU compute is off \
                 for this session"
            )
        } else {
            format!("{label} ran on the CPU: GPU {}", error.short())
        };
        let n = GpuNotice {
            type_id: type_id.to_string(),
            label: label.to_string(),
            error: error.clone(),
            text,
            session_off,
        };
        s.notices.push(n.clone());
        n
    }
}

// ---------------------------------------------------------------------------------------------
// Planning
// ---------------------------------------------------------------------------------------------

/// Why an evaluation is requested.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// A tile-phase or direct evaluation that feeds no context pass.
    #[default]
    Eval,
    /// An evaluation made for a context pass (the inputs of a `prepare`): always CPU.
    ContextPass,
    /// `prepare` of a Global node: always CPU.
    Prepare,
}

/// The largest job of the session's top rung or of the build (padded tile size).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct JobSize {
    pub w: u32,
    pub h: u32,
}

impl JobSize {
    pub const fn new(w: u32, h: u32) -> Self {
        Self { w, h }
    }
    pub const fn px(&self) -> u64 {
        self.w as u64 * self.h as u64
    }
    /// Bytes of one buffer of this job with `channels` f32 channels.
    pub const fn buffer_bytes(&self, channels: u8) -> u64 {
        self.px() * channels as u64 * 4
    }
}

/// What the planner knows about one node of a request.
#[derive(Clone, Copy, Debug)]
pub struct NodeQuery<'a> {
    pub spec: &'static NodeSpec,
    pub params: &'a Params,
    pub quality: Quality,
    pub level: LevelInfo,
    /// The outputs the request wants (at least one).
    pub wanted: &'a [&'a str],
    pub purpose: Purpose,
}

impl<'a> NodeQuery<'a> {
    /// A tile-phase query at `Quality::Preview`, `LevelInfo::FINAL`.
    pub fn eval(spec: &'static NodeSpec, params: &'a Params, wanted: &'a [&'a str]) -> Self {
        Self {
            spec,
            params,
            quality: Quality::Preview,
            level: LevelInfo::FINAL,
            wanted,
            purpose: Purpose::Eval,
        }
    }

    /// The same query with another purpose.
    pub fn with_purpose(mut self, p: Purpose) -> Self {
        self.purpose = p;
        self
    }
}

/// Why a node runs on the CPU (shown in the node inspector).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CpuReason {
    /// `EvalOpts.compute` is `None`.
    NoCompute,
    /// The policy is CPU only.
    Policy,
    /// `prepare` always runs on the CPU (structure rule).
    Prepare,
    /// Evaluations for a context pass always run on the CPU (structure rule).
    ContextPass,
    /// GPU compute was switched off for this session.
    SessionOff,
    /// A software adapter and software is not allowed.
    SoftwareAdapter,
    /// No kernel is attached for this node.
    NoKernel,
    /// The kernel was written for another `impl_version` of the node.
    StaleKernel,
    /// The kernel was switched off for this session after a failure.
    KernelOff,
    /// The request wants an output the kernel does not list.
    OutputNotCovered(String),
    /// `supports()` refused the parameters.
    Unsupported,
    /// The kernel has not passed its self-test on this adapter and driver yet.
    SelfTestPending,
    /// The kernel failed its self-test on this adapter and driver.
    SelfTestFailed,
    /// The largest job's buffer exceeds the adapter's binding or buffer limit.
    TooLarge { bytes: u64 },
    /// Auto: the cost model prefers the CPU for the largest job.
    Cost,
}

impl fmt::Display for CpuReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CpuReason::NoCompute => write!(f, "GPU compute is not set up"),
            CpuReason::Policy => write!(f, "compute is set to CPU only"),
            CpuReason::Prepare => write!(f, "simulation solves always run on the CPU"),
            CpuReason::ContextPass => write!(f, "inputs of a simulation always run on the CPU"),
            CpuReason::SessionOff => write!(f, "GPU compute is off for this session"),
            CpuReason::SoftwareAdapter => write!(f, "only a software adapter is present"),
            CpuReason::NoKernel => write!(f, "this node has no GPU kernel"),
            CpuReason::StaleKernel => write!(f, "the GPU kernel is out of date"),
            CpuReason::KernelOff => write!(f, "the GPU kernel failed earlier in this session"),
            CpuReason::OutputNotCovered(o) => write!(f, "output `{o}` has no GPU kernel"),
            CpuReason::Unsupported => write!(f, "the GPU kernel does not support these settings"),
            CpuReason::SelfTestPending => write!(f, "the GPU self-test has not run yet"),
            CpuReason::SelfTestFailed => write!(f, "the GPU kernel failed its self-test"),
            CpuReason::TooLarge { bytes } => {
                write!(f, "a {bytes}-byte buffer exceeds the adapter's limit")
            }
            CpuReason::Cost => write!(f, "the CPU is expected to be faster"),
        }
    }
}

/// The backend tag in the cache key: `cpu`, or `gpu/<kernel_version>/<adapter and driver hash>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BackendTag {
    #[default]
    Cpu,
    Gpu {
        kernel_version: u32,
        device: u64,
    },
}

impl BackendTag {
    pub fn is_gpu(&self) -> bool {
        matches!(self, BackendTag::Gpu { .. })
    }

    /// Bytes for the cache key (the text form, so it is stable and readable).
    pub fn key_bytes(&self) -> Vec<u8> {
        self.to_string().into_bytes()
    }
}

impl fmt::Display for BackendTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BackendTag::Cpu => write!(f, "cpu"),
            BackendTag::Gpu {
                kernel_version,
                device,
            } => write!(f, "gpu/{kernel_version}/{device:016x}"),
        }
    }
}

/// The backend of one node in a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendDecision {
    pub tag: BackendTag,
    /// Why the CPU, for a CPU tag.
    pub cpu_reason: Option<CpuReason>,
}

impl BackendDecision {
    fn cpu(r: CpuReason) -> Self {
        Self {
            tag: BackendTag::Cpu,
            cpu_reason: Some(r),
        }
    }
    pub fn is_gpu(&self) -> bool {
        self.tag.is_gpu()
    }
}

/// The static inputs of the backend choice, frozen once per graph edit or build.
#[derive(Clone, Debug, Default)]
pub struct BackendSnapshot {
    setup: Option<GpuSetup>,
    caps: Option<GpuCaps>,
    selftest: BTreeMap<String, SelfTest>,
    largest: JobSize,
}

impl BackendSnapshot {
    /// A snapshot with no GPU (`EvalOpts.compute == None`): every node is CPU.
    pub fn cpu() -> Self {
        Self::default()
    }

    /// Freeze the adapter, the self-test results of every attached kernel and the largest job.
    pub fn take(setup: Option<&GpuSetup>, largest: JobSize) -> Self {
        let Some(s) = setup else {
            return Self {
                largest,
                ..Self::default()
            };
        };
        let caps = s.executor.caps().clone();
        let selftest = s
            .kernels
            .iter()
            .map(|k| {
                let ks = k.spec();
                (
                    ks.type_id.to_string(),
                    s.executor.selftest(ks.type_id, ks.kernel_version),
                )
            })
            .collect();
        Self {
            setup: Some(s.clone()),
            caps: Some(caps),
            selftest,
            largest,
        }
    }

    pub fn setup(&self) -> Option<&GpuSetup> {
        self.setup.as_ref()
    }

    pub fn largest(&self) -> JobSize {
        self.largest
    }

    /// True in strict mode.
    pub fn strict(&self) -> bool {
        self.setup.as_ref().is_some_and(|s| s.strict)
    }

    /// The attached kernel of a node.
    pub fn kernel(&self, type_id: &str) -> Option<&'static dyn GpuKernel> {
        self.setup.as_ref()?.kernels.lookup(type_id)
    }

    /// The backend of a node. Static inputs only (see the module documentation).
    pub fn plan(&self, q: &NodeQuery) -> BackendDecision {
        match q.purpose {
            Purpose::Prepare => return BackendDecision::cpu(CpuReason::Prepare),
            Purpose::ContextPass => return BackendDecision::cpu(CpuReason::ContextPass),
            Purpose::Eval => {}
        }
        let (Some(setup), Some(caps)) = (&self.setup, &self.caps) else {
            return BackendDecision::cpu(CpuReason::NoCompute);
        };
        if setup.policy == ComputePolicy::CpuOnly {
            return BackendDecision::cpu(CpuReason::Policy);
        }
        if setup.session.is_session_off() {
            return BackendDecision::cpu(CpuReason::SessionOff);
        }
        if !caps.usable() {
            return BackendDecision::cpu(CpuReason::SoftwareAdapter);
        }
        let type_id = q.spec.type_id;
        let Some(kernel) = setup.kernels.lookup(type_id) else {
            return BackendDecision::cpu(if setup.kernels.is_stale(type_id) {
                CpuReason::StaleKernel
            } else {
                CpuReason::NoKernel
            });
        };
        let ks = kernel.spec();
        if ks.for_impl_version != q.spec.impl_version {
            return BackendDecision::cpu(CpuReason::StaleKernel);
        }
        if setup.session.is_kernel_off(type_id) {
            return BackendDecision::cpu(CpuReason::KernelOff);
        }
        if let Some(o) = q.wanted.iter().find(|o| !ks.produces(o)) {
            return BackendDecision::cpu(CpuReason::OutputNotCovered((*o).to_string()));
        }
        let supported = catch_unwind(AssertUnwindSafe(|| {
            kernel.supports(q.params, q.quality, q.level, caps)
        }))
        .unwrap_or(false);
        if !supported {
            return BackendDecision::cpu(CpuReason::Unsupported);
        }
        match self
            .selftest
            .get(type_id)
            .copied()
            .unwrap_or(SelfTest::Pending)
        {
            SelfTest::Passed => {}
            SelfTest::Pending => return BackendDecision::cpu(CpuReason::SelfTestPending),
            SelfTest::Failed => return BackendDecision::cpu(CpuReason::SelfTestFailed),
        }
        let channels = max_channels(q.spec);
        let bytes = self.largest.buffer_bytes(channels);
        if !caps.fits_buffer(bytes) {
            return BackendDecision::cpu(CpuReason::TooLarge { bytes });
        }
        if setup.policy == ComputePolicy::Auto {
            let px = self.largest.px();
            let (up, down) = transfer_bytes(q.spec, self.largest, q.wanted);
            if !setup.cost.prefers_gpu(ks, px, up, down) {
                return BackendDecision::cpu(CpuReason::Cost);
            }
        }
        BackendDecision {
            tag: BackendTag::Gpu {
                kernel_version: ks.kernel_version,
                device: caps.device_hash(),
            },
            cpu_reason: None,
        }
    }
}

/// The widest field port of a node (channels), at least 1.
fn max_channels(spec: &NodeSpec) -> u8 {
    spec.inputs
        .iter()
        .map(|i| i.kind)
        .chain(spec.outputs.iter().map(|o| o.kind))
        .filter_map(|k| k.field_kind())
        .map(FieldKind::channels)
        .max()
        .unwrap_or(1)
}

/// Bytes that a job of `size` uploads and reads back: each field input and each output in
/// `wanted` with its own channels. The benchmark takes the time of these bytes out of a measured
/// job and the planner adds it again, so both must count here.
pub fn transfer_bytes(spec: &NodeSpec, size: JobSize, wanted: &[&str]) -> (u64, u64) {
    let bytes = |kind: PortKind| {
        kind.field_kind()
            .map_or(0, |k| size.buffer_bytes(k.channels()))
    };
    let up = spec.inputs.iter().map(|i| bytes(i.kind)).sum();
    let outputs = wanted.iter().filter_map(|o| spec.output(o));
    (up, outputs.map(|o| bytes(o.kind)).sum())
}

/// GPU memory a job reserves: `(field inputs + wanted outputs + scratch_layers) x` the bytes of
/// one buffer of the region with the node's widest channel count.
pub fn reserve_bytes(spec: &NodeSpec, k: &GpuKernelSpec, region: Region, wanted: usize) -> u64 {
    let field_inputs = spec
        .inputs
        .iter()
        .filter(|i| i.kind.field_kind().is_some())
        .count() as u64;
    let layers = field_inputs + wanted as u64 + u64::from(k.scratch_layers);
    layers * JobSize::new(region.w, region.h).buffer_bytes(max_channels(spec))
}

// ---------------------------------------------------------------------------------------------
// The attempt wrapper
// ---------------------------------------------------------------------------------------------

/// The result of one GPU attempt.
#[derive(Clone, Debug, PartialEq)]
pub enum AttemptOutcome {
    /// The kernel ran; its outputs were handed to the backend.
    Done,
    /// The attempt failed: outputs discarded, kernel switched off, one notice recorded. Plan
    /// the request again (it is CPU-tagged now).
    Failed(GpuNotice),
    /// Strict mode: the error is a failure; outputs discarded, nothing switched off.
    Strict(GpuError),
    /// The request itself was cancelled.
    Cancelled,
}

/// The request's cancel flag as an executor sees it (never set when the backend has none).
struct HandleCancel(Option<Arc<AtomicBool>>);

impl crate::eval::sched::CancelFlag for HandleCancel {
    fn is_cancelled(&self) -> bool {
        self.0.as_ref().is_some_and(|f| f.load(Ordering::Acquire))
    }
}

/// A backend that holds the outputs of an attempt back until it has succeeded.
struct Holding<'a> {
    inner: &'a mut dyn CtxBackend,
    outputs: Vec<(String, Data)>,
}

impl CtxBackend for Holding<'_> {
    fn region(&self) -> Region {
        self.inner.region()
    }
    fn world(&self) -> &WorldInfo {
        self.inner.world()
    }
    fn params(&self) -> &Params {
        self.inner.params()
    }
    fn seed(&self) -> u64 {
        self.inner.seed()
    }
    fn quality(&self) -> Quality {
        self.inner.quality()
    }
    fn level(&self) -> LevelInfo {
        self.inner.level()
    }
    fn fields(&self, id: &str) -> &[Arc<Field>] {
        self.inner.fields(id)
    }
    fn slots(&self, id: &str) -> &[u32] {
        self.inner.slots(id)
    }
    fn paths(&self, id: &str) -> Option<&PathSet> {
        self.inner.paths(id)
    }
    fn points(&self, id: &str) -> Option<&PointSet> {
        self.inner.points(id)
    }
    fn masks(&self, id: &str) -> Option<&MaskSet> {
        self.inner.masks(id)
    }
    fn coarse(&self, id: &str) -> Option<&Field> {
        self.inner.coarse(id)
    }
    fn global_state(&self) -> Option<&GlobalState> {
        self.inner.global_state()
    }
    fn parent(&self, output: &str) -> Option<&Field> {
        self.inner.parent(output)
    }
    fn fetch(&self, id: &str, r: Region) -> Result<Arc<Field>, NodeError> {
        self.inner.fetch(id, r)
    }
    fn resource(&self, id: ResourceId) -> Option<Arc<Resource>> {
        self.inner.resource(id)
    }
    fn wants(&self, output: &str) -> bool {
        self.inner.wants(output)
    }
    fn apply_coarse(&mut self, c: &CoarseOutputs) -> Result<(), NodeError> {
        self.inner.apply_coarse(c)
    }
    fn set_output(&mut self, id: &str, d: Data) {
        self.outputs.retain(|(k, _)| k != id);
        self.outputs.push((id.to_string(), d));
    }
    fn stat(&mut self, key: &'static str, v: f64) {
        self.inner.stat(key, v)
    }
    fn warn(&mut self, msg: String) {
        self.inner.warn(msg)
    }
    fn warn_unless_finer(&mut self, limit_px: f64, msg: String) {
        self.inner.warn_unless_finer(limit_px, msg)
    }
    fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }
    fn cancel_handle(&self) -> Option<Arc<AtomicBool>> {
        self.inner.cancel_handle()
    }
    fn progress(&self, f: f32) {
        self.inner.progress(f)
    }
    fn discard_outputs(&mut self) {
        self.outputs.clear();
    }
    fn eval_thread(&self) -> Option<ThreadId> {
        self.inner.eval_thread()
    }
    fn try_alloc(&self, kind: FieldKind, region: Region, channels: u8) -> Result<Field, NodeError> {
        self.inner.try_alloc(kind, region, channels)
    }
}

/// Run `kernel` for the request in `backend` on the GPU lane (the calling thread).
///
/// The kernel's outputs are held back; they reach `backend` only when the job succeeded, every
/// wanted output the kernel lists was set and every field output is finite. On any `GpuError`
/// (a panic in the kernel counts as `Validation`), a missing output or a non-finite value,
/// `backend.discard_outputs()` is called and the attempt fails: in strict mode with
/// [`AttemptOutcome::Strict`], otherwise the kernel is switched off for the session, exactly
/// one notice is recorded and [`AttemptOutcome::Failed`] tells the caller to plan again.
pub fn attempt(
    setup: &GpuSetup,
    kernel: &dyn GpuKernel,
    spec: &NodeSpec,
    backend: &mut dyn CtxBackend,
    reserve: u64,
) -> AttemptOutcome {
    let ks = kernel.spec();
    // The request's cancel flag, shared with the executor while the context is lent to the job.
    let cancel = HandleCancel(backend.cancel_handle());
    let mut hold = Holding {
        inner: &mut *backend,
        outputs: Vec::new(),
    };
    let result = {
        let hold_ref = &mut hold;
        let mut job = |gx: &mut dyn GpuCtx| -> Result<(), GpuError> {
            catch_unwind(AssertUnwindSafe(|| {
                let mut ctx = EvalCtx::new(&mut *hold_ref);
                kernel.eval(&mut ctx, gx)
            }))
            .unwrap_or_else(|p| {
                Err(GpuError::Validation(format!(
                    "kernel panicked: {}",
                    panic_message(p.as_ref())
                )))
            })
        };
        let job: &mut GpuJob<'_> = &mut job;
        catch_unwind(AssertUnwindSafe(|| {
            setup.executor.run_cancellable(reserve, &cancel, job)
        }))
        .unwrap_or_else(|p| {
            Err(GpuError::Validation(format!(
                "executor panicked: {}",
                panic_message(p.as_ref())
            )))
        })
    };
    let result = result.and_then(|()| {
        for o in ks.outputs {
            if hold.inner.wants(o.id) && !hold.outputs.iter().any(|(k, _)| k == o.id) {
                return Err(GpuError::Validation(format!(
                    "kernel did not set wanted output `{}`",
                    o.id
                )));
            }
        }
        let finite = hold.outputs.iter().all(|(_, d)| match d {
            Data::Field(f) => f.all_finite(),
            _ => true,
        });
        if finite {
            Ok(())
        } else {
            Err(GpuError::NonFinite)
        }
    });
    match result {
        Ok(()) => {
            let Holding { inner, outputs } = hold;
            for (id, d) in outputs {
                inner.set_output(&id, d);
            }
            AttemptOutcome::Done
        }
        Err(e) => {
            let cancelled = hold.inner.is_cancelled();
            hold.outputs.clear();
            backend.discard_outputs();
            if e == GpuError::Cancelled && cancelled {
                AttemptOutcome::Cancelled
            } else if setup.strict {
                AttemptOutcome::Strict(e)
            } else {
                AttemptOutcome::Failed(setup.session.record_failure(ks.type_id, spec.label, &e))
            }
        }
    }
}

/// Errors of [`run_node`].
#[derive(Clone, Debug, PartialEq, Error)]
pub enum RunError {
    #[error(transparent)]
    Node(#[from] NodeError),
    /// Strict mode: a GPU error is a failure.
    #[error("GPU (strict mode): {0}")]
    Gpu(GpuError),
}

/// What [`run_node`] did.
#[derive(Clone, Debug, PartialEq)]
pub struct RunReport {
    /// The decision the result was computed with (its tag goes into the cache key).
    pub decision: BackendDecision,
    /// GPU attempts made (0 or 1).
    pub gpu_attempts: u32,
    /// The notice of a failed attempt that was re-planned to the CPU.
    pub notice: Option<GpuNotice>,
}

/// Plan, attempt and fall back for one node of a request: the reference flow for E1/E1d and the
/// tests. Runs on the calling thread, which must be the GPU lane when the plan is GPU.
pub fn run_node(
    snap: &BackendSnapshot,
    q: &NodeQuery,
    node: &dyn Node,
    backend: &mut dyn CtxBackend,
) -> Result<RunReport, RunError> {
    let mut decision = snap.plan(q);
    let mut gpu_attempts = 0;
    let mut notice = None;
    if decision.is_gpu()
        && let (Some(setup), Some(kernel)) = (snap.setup(), snap.kernel(q.spec.type_id))
    {
        gpu_attempts = 1;
        let reserve = reserve_bytes(q.spec, kernel.spec(), backend.region(), q.wanted.len());
        match attempt(setup, kernel, q.spec, backend, reserve) {
            AttemptOutcome::Done => {
                return Ok(RunReport {
                    decision,
                    gpu_attempts,
                    notice,
                });
            }
            AttemptOutcome::Strict(e) => return Err(RunError::Gpu(e)),
            AttemptOutcome::Cancelled => return Err(RunError::Node(NodeError::Cancelled)),
            AttemptOutcome::Failed(n) => {
                notice = Some(n);
                decision = snap.plan(q);
            }
        }
    }
    if decision.is_gpu() {
        // Cannot happen after a failure (the kernel is off); refuse rather than loop.
        return Err(RunError::Node(NodeError::Failed(
            "GPU re-plan did not reach the CPU".into(),
        )));
    }
    let r = guarded_result(|| {
        let mut ctx = EvalCtx::new(&mut *backend);
        node.eval(&mut ctx)
    });
    if let Err(e) = r {
        backend.discard_outputs();
        return Err(RunError::Node(e));
    }
    Ok(RunReport {
        decision,
        gpu_attempts,
        notice,
    })
}

// ---------------------------------------------------------------------------------------------
// MockExecutor
// ---------------------------------------------------------------------------------------------

/// One dispatched strip as a mock program sees it: copies of the bound buffers (written back
/// after the call for writable binds), the kernel uniforms and the strip.
pub struct MockDispatch<'a> {
    pub buffers: Vec<Vec<u32>>,
    pub uniforms: &'a [u8],
    pub strip: StripUniform,
}

/// A mock program: the Rust stand-in for a WGSL entry point, called once per strip.
pub type MockProgram = Arc<dyn Fn(&mut MockDispatch) + Send + Sync>;

#[derive(Default)]
struct MockState {
    selftest: BTreeMap<String, SelfTest>,
    fail_run: Option<GpuError>,
    fail_dispatch: Option<GpuError>,
    programs: BTreeMap<String, MockProgram>,
}

/// An executor without a device for tests: buffers are host vectors, programs are Rust closures
/// registered by id, failures can be injected.
pub struct MockExecutor {
    caps: GpuCaps,
    default_selftest: SelfTest,
    state: Mutex<MockState>,
    runs: AtomicU64,
    dispatches: AtomicU64,
    last_reserve: AtomicU64,
    shrunk_to: AtomicU64,
}

impl MockExecutor {
    /// A mock with these caps; every kernel's self-test counts as passed.
    pub fn new(caps: GpuCaps) -> Self {
        Self {
            caps,
            default_selftest: SelfTest::Passed,
            state: Mutex::new(MockState::default()),
            runs: AtomicU64::new(0),
            dispatches: AtomicU64::new(0),
            last_reserve: AtomicU64::new(0),
            shrunk_to: AtomicU64::new(u64::MAX),
        }
    }

    /// A mock of a discrete adapter with the portable limits.
    pub fn discrete() -> Self {
        Self::new(GpuCaps::portable(
            "mock discrete",
            crate::gpu::types::AdapterKind::Discrete,
        ))
    }

    fn lock(&self) -> MutexGuard<'_, MockState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Set the self-test state of one kernel.
    pub fn set_selftest(&self, type_id: &str, s: SelfTest) {
        self.lock().selftest.insert(type_id.to_string(), s);
    }

    /// The next `run` fails with `e` before the job starts.
    pub fn fail_next_run(&self, e: GpuError) {
        self.lock().fail_run = Some(e);
    }

    /// The next `dispatch_rows` fails with `e`.
    pub fn fail_next_dispatch(&self, e: GpuError) {
        self.lock().fail_dispatch = Some(e);
    }

    /// Register the Rust stand-in of a program id.
    pub fn register_program(&self, id: &str, p: MockProgram) {
        self.lock().programs.insert(id.to_string(), p);
    }

    /// Jobs run so far (including failed ones).
    pub fn runs(&self) -> u64 {
        self.runs.load(Ordering::Relaxed)
    }

    /// Strips dispatched so far.
    pub fn dispatches(&self) -> u64 {
        self.dispatches.load(Ordering::Relaxed)
    }

    /// The reservation of the last job.
    pub fn last_reserve(&self) -> u64 {
        self.last_reserve.load(Ordering::Relaxed)
    }
}

impl GpuExecutor for MockExecutor {
    fn caps(&self) -> &GpuCaps {
        &self.caps
    }

    fn selftest(&self, type_id: &str, _kernel_version: u32) -> SelfTest {
        self.lock()
            .selftest
            .get(type_id)
            .copied()
            .unwrap_or(self.default_selftest)
    }

    fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        self.last_reserve.store(reserve_bytes, Ordering::Relaxed);
        if let Some(e) = self.lock().fail_run.take() {
            return Err(e);
        }
        let mut gx = MockGpuCtx {
            exec: self,
            bufs: Vec::new(),
            progs: Vec::new(),
        };
        job(&mut gx)
    }

    fn shrink(&self, bytes: u64) {
        self.shrunk_to.store(bytes, Ordering::Relaxed);
    }

    fn status(&self) -> GpuStatus {
        GpuStatus {
            adapter: self.caps.adapter_name.clone(),
            jobs_run: self.runs(),
            budget_bytes: self.shrunk_to.load(Ordering::Relaxed),
            ..GpuStatus::default()
        }
    }
}

/// The [`GpuCtx`] of a [`MockExecutor`] job.
struct MockGpuCtx<'e> {
    exec: &'e MockExecutor,
    bufs: Vec<Vec<u32>>,
    progs: Vec<String>,
}

impl MockGpuCtx<'_> {
    fn new_buf(&mut self, words: Vec<u32>) -> Result<GpuBuf, GpuError> {
        if !self.exec.caps.fits_buffer(words.len() as u64 * 4) {
            return Err(GpuError::OutOfMemory);
        }
        let id = u32::try_from(self.bufs.len()).map_err(|_| GpuError::OutOfMemory)?;
        self.bufs.push(words);
        Ok(GpuBuf::from_raw(id))
    }
}

impl GpuCtx for MockGpuCtx<'_> {
    fn caps(&self) -> &GpuCaps {
        &self.exec.caps
    }

    fn upload(&mut self, f: &Field) -> Result<GpuBuf, GpuError> {
        self.new_buf(f.data().iter().map(|v| v.to_bits()).collect())
    }

    fn upload_raw(&mut self, words: &[u32]) -> Result<GpuBuf, GpuError> {
        self.new_buf(words.to_vec())
    }

    fn alloc(&mut self, w: u32, h: u32, channels: u8) -> Result<GpuBuf, GpuError> {
        let n = u64::from(w) * u64::from(h) * u64::from(channels);
        let n = usize::try_from(n).map_err(|_| GpuError::OutOfMemory)?;
        if !self.exec.caps.fits_buffer(n as u64 * 4) {
            return Err(GpuError::OutOfMemory);
        }
        self.new_buf(vec![0; n])
    }

    fn program(
        &mut self,
        id: &'static str,
        wgsl: &[&'static str],
        entry: &'static str,
    ) -> Result<GpuProg, GpuError> {
        if wgsl.is_empty() || entry.is_empty() {
            return Err(GpuError::Validation(format!(
                "program `{id}` has no source"
            )));
        }
        let n = u32::try_from(self.progs.len()).map_err(|_| GpuError::OutOfMemory)?;
        self.progs.push(id.to_string());
        Ok(GpuProg::from_raw(n))
    }

    fn dispatch_rows(
        &mut self,
        p: GpuProg,
        binds: &[GpuBind],
        uniforms: &[u8],
        grid: [u32; 2],
    ) -> Result<(), GpuError> {
        if let Some(e) = self.exec.lock().fail_dispatch.take() {
            return Err(e);
        }
        let id = self
            .progs
            .get(p.raw() as usize)
            .cloned()
            .ok_or_else(|| GpuError::Validation("unknown program".into()))?;
        if binds.len() as u32 > GpuCaps::MAX_KERNEL_BUFFERS {
            return Err(GpuError::Validation("more than 8 buffers bound".into()));
        }
        for b in binds {
            if b.buf.raw() as usize >= self.bufs.len() {
                return Err(GpuError::Validation("unknown buffer".into()));
            }
        }
        let prog = self.exec.lock().programs.get(&id).cloned();
        for strip in strips(grid, DEFAULT_STRIP_ROWS) {
            self.exec.dispatches.fetch_add(1, Ordering::Relaxed);
            if let Some(prog) = &prog {
                let mut d = MockDispatch {
                    buffers: binds
                        .iter()
                        .map(|b| self.bufs[b.buf.raw() as usize].clone())
                        .collect(),
                    uniforms,
                    strip,
                };
                prog(&mut d);
                for (b, data) in binds.iter().zip(d.buffers) {
                    if b.writable {
                        self.bufs[b.buf.raw() as usize] = data;
                    }
                }
            }
            self.checkpoint()?;
        }
        Ok(())
    }

    fn checkpoint(&mut self) -> Result<(), GpuError> {
        Ok(())
    }

    fn cpu(&mut self, f: &mut (dyn FnMut() + Send)) {
        f()
    }

    fn readback(&mut self, b: GpuBuf, kind: FieldKind, core: Region) -> Result<Field, GpuError> {
        let words = self
            .bufs
            .get(b.raw() as usize)
            .ok_or_else(|| GpuError::Validation("unknown buffer".into()))?;
        let data: Vec<f32> = words.iter().map(|w| f32::from_bits(*w)).collect();
        Field::from_vec(kind, core, kind.channels(), &data)
            .map_err(|e| GpuError::Validation(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::cost::StaticCost;
    use crate::gpu::registry::GpuRegistry;
    use crate::gpu::types::{AdapterKind, GpuOutput, GpuTol, TolScale};
    use crate::spec::{InputSpec, OutputSpec};

    static SPEC: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("in", "In", PortKind::Color)],
        outputs: &[
            OutputSpec::new("height", "Height", PortKind::Height),
            OutputSpec::new("id", "Id", PortKind::Scalar),
        ],
        ..NodeSpec::new("t.k", "K", "test")
    };
    static OUTS: &[GpuOutput] = &[GpuOutput {
        id: "height",
        scale: TolScale::HeightRange,
        tol: GpuTol::SMOOTH,
    }];
    static KSPEC: GpuKernelSpec = GpuKernelSpec {
        outputs: OUTS,
        min_px: 512,
        scratch_layers: 2,
        ..GpuKernelSpec::new("t.k", 1, 5)
    };
    struct K;
    impl GpuKernel for K {
        fn spec(&self) -> &'static GpuKernelSpec {
            &KSPEC
        }
        fn eval(&self, _c: &mut EvalCtx, _g: &mut dyn GpuCtx) -> Result<(), GpuError> {
            Ok(())
        }
    }
    static KERNEL: K = K;

    fn setup(policy: ComputePolicy, caps: GpuCaps) -> GpuSetup {
        let mut reg = GpuRegistry::with_specs([&SPEC]);
        reg.attach(&KERNEL);
        GpuSetup::new(
            Arc::new(MockExecutor::new(caps)),
            Arc::new(reg),
            policy,
            Arc::new(StaticCost),
        )
        .with_strict(false)
    }

    #[test]
    fn job_size_and_channels() {
        let j = JobSize::new(4, 3);
        assert_eq!(j.px(), 12);
        assert_eq!(j.buffer_bytes(4), 192);
        assert_eq!(max_channels(&SPEC), 4);
        let r = Region::on_grid(1.0, 0, 0, 10, 10);
        // (1 field input + 1 wanted + 2 scratch) x 100 px x 4 ch x 4 bytes
        assert_eq!(reserve_bytes(&SPEC, &KSPEC, r, 1), 4 * 1600);
        // a colour goes up, and each output comes back with its own channel
        let size = JobSize::new(10, 10);
        assert_eq!(transfer_bytes(&SPEC, size, &["height"]), (1600, 400));
        assert_eq!(transfer_bytes(&SPEC, size, &["height", "id"]), (1600, 800));
        assert_eq!(transfer_bytes(&SPEC, size, &["nothing"]), (1600, 0));
    }

    #[test]
    fn plan_reasons_in_order() {
        let p = Params::default();
        let q = NodeQuery::eval(&SPEC, &p, &["height"]);
        let big = JobSize::new(1024, 1024);
        assert_eq!(
            BackendSnapshot::cpu().plan(&q).cpu_reason,
            Some(CpuReason::NoCompute)
        );
        let hw = GpuCaps::portable("hw", AdapterKind::Discrete);
        let s = setup(ComputePolicy::Auto, hw.clone());
        let snap = BackendSnapshot::take(Some(&s), big);
        assert!(snap.plan(&q).is_gpu());
        assert_eq!(
            snap.plan(&q.with_purpose(Purpose::Prepare)).cpu_reason,
            Some(CpuReason::Prepare)
        );
        assert_eq!(
            snap.plan(&q.with_purpose(Purpose::ContextPass)).cpu_reason,
            Some(CpuReason::ContextPass)
        );
        let q_id = NodeQuery::eval(&SPEC, &p, &["height", "id"]);
        assert_eq!(
            snap.plan(&q_id).cpu_reason,
            Some(CpuReason::OutputNotCovered("id".into()))
        );
        // below min_px under Auto, fine under GpuPreferred
        let small = BackendSnapshot::take(Some(&s), JobSize::new(256, 256));
        assert_eq!(small.plan(&q).cpu_reason, Some(CpuReason::Cost));
        let pref = setup(ComputePolicy::GpuPreferred, hw.clone());
        assert!(
            BackendSnapshot::take(Some(&pref), JobSize::new(256, 256))
                .plan(&q)
                .is_gpu()
        );
        // too large: 4096 x 4096 x 4 channels x 4 bytes = 256 MiB > 128 MiB binding
        let huge = BackendSnapshot::take(Some(&pref), JobSize::new(4096, 4096));
        assert!(matches!(
            huge.plan(&q).cpu_reason,
            Some(CpuReason::TooLarge { .. })
        ));
        // software adapter
        let sw = setup(
            ComputePolicy::GpuPreferred,
            GpuCaps::portable("lavapipe", AdapterKind::Software),
        );
        assert_eq!(
            BackendSnapshot::take(Some(&sw), big).plan(&q).cpu_reason,
            Some(CpuReason::SoftwareAdapter)
        );
        let cpu = setup(ComputePolicy::CpuOnly, hw);
        assert_eq!(
            BackendSnapshot::take(Some(&cpu), big).plan(&q).cpu_reason,
            Some(CpuReason::Policy)
        );
        // session and kernel switch-off
        s.session.switch_off_kernel("t.k");
        assert_eq!(snap.plan(&q).cpu_reason, Some(CpuReason::KernelOff));
        s.session.switch_off_session();
        assert_eq!(snap.plan(&q).cpu_reason, Some(CpuReason::SessionOff));
        for r in [
            CpuReason::NoCompute,
            CpuReason::TooLarge { bytes: 3 },
            CpuReason::OutputNotCovered("x".into()),
        ] {
            assert!(!r.to_string().is_empty());
        }
    }

    #[test]
    fn selftest_state_is_frozen_in_the_snapshot() {
        let p = Params::default();
        let q = NodeQuery::eval(&SPEC, &p, &["height"]);
        let exec = Arc::new(MockExecutor::discrete());
        exec.set_selftest("t.k", SelfTest::Pending);
        let mut reg = GpuRegistry::new();
        reg.attach(&KERNEL);
        let s = GpuSetup::new(
            exec.clone(),
            Arc::new(reg),
            ComputePolicy::GpuPreferred,
            Arc::new(StaticCost),
        );
        let snap = BackendSnapshot::take(Some(&s), JobSize::new(512, 512));
        assert_eq!(snap.plan(&q).cpu_reason, Some(CpuReason::SelfTestPending));
        exec.set_selftest("t.k", SelfTest::Passed);
        assert_eq!(
            snap.plan(&q).cpu_reason,
            Some(CpuReason::SelfTestPending),
            "a new self-test result takes effect at the next snapshot"
        );
        let snap2 = BackendSnapshot::take(Some(&s), JobSize::new(512, 512));
        assert!(snap2.plan(&q).is_gpu());
        exec.set_selftest("t.k", SelfTest::Failed);
        assert_eq!(
            BackendSnapshot::take(Some(&s), JobSize::new(512, 512))
                .plan(&q)
                .cpu_reason,
            Some(CpuReason::SelfTestFailed)
        );
    }

    #[test]
    fn tags() {
        assert_eq!(BackendTag::Cpu.to_string(), "cpu");
        let g = BackendTag::Gpu {
            kernel_version: 5,
            device: 0xab,
        };
        assert_eq!(g.to_string(), "gpu/5/00000000000000ab");
        assert_eq!(g.key_bytes(), b"gpu/5/00000000000000ab".to_vec());
        assert!(g.is_gpu() && !BackendTag::Cpu.is_gpu());
    }

    #[test]
    fn session_records_one_notice_per_failure_and_device_losses() {
        let s = GpuSession::default();
        let n = s.record_failure("t.k", "Blur", &GpuError::OutOfMemory);
        assert_eq!(n.text, "Blur ran on the CPU: GPU out of memory");
        assert!(s.is_kernel_off("t.k") && !s.is_session_off());
        s.record_failure("t.a", "A", &GpuError::DeviceLost);
        assert_eq!(s.device_losses(), 1);
        assert!(!s.is_session_off());
        let n = s.record_failure("t.b", "B", &GpuError::DeviceLost);
        assert!(n.session_off && s.is_session_off());
        assert_eq!(s.notices().len(), 3);
        assert_eq!(s.take_notices().len(), 3);
        assert!(s.notices().is_empty());
    }

    #[test]
    fn mock_ctx_buffers_programs_and_readback() {
        let exec = MockExecutor::discrete();
        exec.register_program(
            "fill",
            Arc::new(|d: &mut MockDispatch| {
                let w = d.strip.grid[0];
                for y in d.strip.row0..d.strip.row0 + d.strip.rows {
                    for x in 0..w {
                        d.buffers[0][(y * w + x) as usize] = ((y * w + x) as f32).to_bits();
                    }
                }
            }),
        );
        let core = Region::on_grid(1.0, 0, 0, 3, 70);
        let mut job = |gx: &mut dyn GpuCtx| -> Result<(), GpuError> {
            let b = gx.alloc(3, 70, 1)?;
            let p = gx.program("fill", &["// wgsl"], "main")?;
            gx.dispatch_rows(p, &[GpuBind::read_write(b)], &[], [3, 70])?;
            let mut ran = false;
            gx.cpu(&mut || ran = true);
            assert!(ran);
            let f = gx.readback(b, FieldKind::Height, core)?;
            assert_eq!(f.get(2, 69, 0), Some(209.0));
            assert!(gx.readback(b, FieldKind::Color, core).is_err());
            assert!(gx.program("x", &[], "main").is_err());
            let raw = gx.upload_raw(&[1, 2, 3])?;
            assert_eq!(raw.raw(), 1);
            assert!(
                gx.alloc(1 << 20, 1 << 10, 1).is_err(),
                "over the binding limit"
            );
            Ok(())
        };
        assert_eq!(exec.run(77, &mut job), Ok(()));
        assert_eq!(exec.dispatches(), 2, "70 rows in 64-row strips");
        assert_eq!(exec.last_reserve(), 77);
        exec.fail_next_run(GpuError::Timeout);
        assert_eq!(exec.run(0, &mut |_| Ok(())), Err(GpuError::Timeout));
        exec.fail_next_dispatch(GpuError::DeviceLost);
        let r = exec.run(0, &mut |gx| {
            let p = gx.program("none", &["x"], "main")?;
            gx.dispatch_rows(p, &[], &[], [1, 1])
        });
        assert_eq!(r, Err(GpuError::DeviceLost));
        assert_eq!(exec.status().jobs_run, 3);
        exec.shrink(256);
        assert_eq!(exec.status().budget_bytes, 256);
    }

    /// Reports the cancel flag `run_cancellable` receives (contract freeze, E1b).
    struct CancelSpy {
        inner: MockExecutor,
        seen: Mutex<Vec<bool>>,
    }
    impl GpuExecutor for CancelSpy {
        fn caps(&self) -> &GpuCaps {
            self.inner.caps()
        }
        fn selftest(&self, t: &str, v: u32) -> SelfTest {
            self.inner.selftest(t, v)
        }
        fn run(&self, r: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
            self.inner.run(r, job)
        }
        fn run_cancellable(
            &self,
            r: u64,
            cancel: &dyn crate::eval::sched::CancelFlag,
            job: &mut GpuJob<'_>,
        ) -> Result<(), GpuError> {
            let c = cancel.is_cancelled();
            self.seen.lock().unwrap().push(c);
            if c {
                return Err(GpuError::Cancelled);
            }
            self.inner.run(r, job)
        }
        fn shrink(&self, b: u64) {
            self.inner.shrink(b)
        }
        fn status(&self) -> GpuStatus {
            self.inner.status()
        }
    }

    #[test]
    fn attempt_passes_the_request_cancel_flag_to_the_executor() {
        let spy = Arc::new(CancelSpy {
            inner: MockExecutor::discrete(),
            seen: Mutex::new(Vec::new()),
        });
        let mut reg = GpuRegistry::with_specs([&SPEC]);
        reg.attach(&KERNEL);
        let setup = GpuSetup::new(
            spy.clone(),
            Arc::new(reg),
            ComputePolicy::GpuPreferred,
            Arc::new(StaticCost),
        )
        .with_strict(false);
        let region = Region::on_grid(1.0, 0, 0, 8, 8);
        // not cancelled: the job runs (and fails, K sets no output); the flag was clear
        let mut b = crate::ctx::MemBackend::new(&SPEC, region);
        let out = attempt(&setup, &KERNEL, &SPEC, &mut b, 0);
        assert!(matches!(out, AttemptOutcome::Failed(_)), "{out:?}");
        // cancelled request: the executor sees the flag and the attempt is a cancel
        let mut b = crate::ctx::MemBackend::new(&SPEC, region);
        b.cancel_flag().store(true, Ordering::Release);
        let out = attempt(&setup, &KERNEL, &SPEC, &mut b, 0);
        assert!(matches!(out, AttemptOutcome::Cancelled), "{out:?}");
        assert_eq!(*spy.seen.lock().unwrap(), vec![false, true]);
        // the default method ignores the flag and runs the job
        let m = MockExecutor::discrete();
        let flag = HandleCancel(Some(Arc::new(AtomicBool::new(true))));
        assert_eq!(m.run_cancellable(0, &flag, &mut |_| Ok(())), Ok(()));
        assert_eq!(m.runs(), 1);
    }
}
