//! The GPU hook types (plan 2.10): policy, tolerances, kernel spec, the kernel, context and
//! executor traits, capabilities, handles, errors and the setup that `EvalOpts` carries.
//!
//! Owner: GP0. No wgpu here: the runtime (`terrane-gpu`, GP1a) implements [`GpuCtx`] and
//! [`GpuExecutor`]; kernels (`terrane-gpu-kernels`) implement [`GpuKernel`]. The engine side
//! (`ComputePolicy`, [`GpuSetup`], the backend choice in `eval::backend`) freezes with the node
//! contract in E1b; the kernel side (`GpuKernel`, `GpuCtx`, `GpuKernelSpec`) stays a draft owned by
//! GP0 until GP4b and GP5 have merged (`docs/gpu-contract.md`).

use crate::ctx::{EvalCtx, LevelInfo, Quality};
use crate::eval::backend::GpuSession;
use crate::field::{Field, FieldKind};
use crate::gpu::cost::CostModel;
use crate::gpu::registry::GpuRegistry;
use crate::params::Params;
use crate::region::Region;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;
use thiserror::Error;

/// The compute setting (Settings > Performance > Compute, `--compute auto|cpu|gpu`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ComputePolicy {
    /// GPU when a kernel passes every check and the cost model prefers it.
    #[default]
    Auto,
    /// Never the GPU. Gives the bit-exact CPU result.
    CpuOnly,
    /// GPU whenever a kernel passes every check; the cost test is skipped.
    GpuPreferred,
}

impl ComputePolicy {
    /// The build profile value "Auto after benchmark" (decision 13): Auto when a
    /// `terrane gpu bench` report is stored for this adapter and driver, else CPU only.
    pub const fn after_benchmark(has_bench_report: bool) -> ComputePolicy {
        if has_bench_report {
            ComputePolicy::Auto
        } else {
            ComputePolicy::CpuOnly
        }
    }

    /// Parse the command-line form `auto`, `cpu` or `gpu`.
    pub fn parse(s: &str) -> Option<ComputePolicy> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(ComputePolicy::Auto),
            "cpu" | "cpu-only" | "cpu_only" => Some(ComputePolicy::CpuOnly),
            "gpu" | "gpu-preferred" | "gpu_preferred" => Some(ComputePolicy::GpuPreferred),
            _ => None,
        }
    }
}

/// What a tolerance is measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TolScale {
    /// The world height range (4096 m by default): heights.
    HeightRange,
    /// 1.0: masks, AO and other 0..1 maps.
    One,
}

impl TolScale {
    /// The scale in output units, given the world height span in metres.
    pub fn value(self, height_span: f32) -> f32 {
        match self {
            TolScale::HeightRange => height_span,
            TolScale::One => 1.0,
        }
    }
}

/// Tolerance of a GPU output against the CPU reference, in units of the output's scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuTol {
    /// Largest allowed absolute difference (values above it are outliers).
    pub max_abs: f32,
    /// Largest allowed root mean square difference.
    pub rms: f32,
    /// Largest allowed fraction of outliers (0 for smooth outputs; above 0 for outputs with
    /// jumps where one flipped bit can move a whole value).
    pub outlier_fraction: f32,
}

/// The result of [`GpuTol::compare`]; differences in output units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TolReport {
    pub max_abs: f32,
    pub rms: f32,
    pub outliers: u64,
    pub values: u64,
    pub non_finite: u64,
    pub pass: bool,
}

impl GpuTol {
    /// The default for noise, sources and filters: 2e-5 of the scale, no outliers.
    pub const SMOOTH: GpuTol = GpuTol {
        max_abs: 2e-5,
        rms: 2e-5,
        outlier_fraction: 0.0,
    };

    /// True if every value is finite and within `0..` (`outlier_fraction` at most 1).
    pub fn is_valid(&self) -> bool {
        self.max_abs.is_finite()
            && self.rms.is_finite()
            && self.outlier_fraction.is_finite()
            && self.max_abs >= 0.0
            && self.rms >= 0.0
            && (0.0..=1.0).contains(&self.outlier_fraction)
    }

    /// Compare a GPU result with the CPU reference. `scale` is [`TolScale::value`]. A value is an
    /// outlier when its difference is above `max_abs * scale`. Passes when the lengths agree,
    /// every value is finite, the outlier fraction is at most `outlier_fraction` and the RMS is
    /// at most `rms * scale`. Sums run in f64 in index order (deterministic).
    pub fn compare(&self, reference: &[f32], got: &[f32], scale: f32) -> TolReport {
        let n = reference.len().min(got.len());
        let lim = f64::from(self.max_abs) * f64::from(scale);
        let mut max_abs = 0.0f64;
        let mut sum_sq = 0.0f64;
        let mut outliers = 0u64;
        let mut non_finite = 0u64;
        for (r, g) in reference.iter().zip(got) {
            if !g.is_finite() || !r.is_finite() {
                non_finite += 1;
                outliers += 1;
                continue;
            }
            let d = (f64::from(*g) - f64::from(*r)).abs();
            max_abs = max_abs.max(d);
            sum_sq += d * d;
            if d > lim {
                outliers += 1;
            }
        }
        let rms = if n == 0 {
            0.0
        } else {
            (sum_sq / n as f64).sqrt()
        };
        let frac = if n == 0 {
            0.0
        } else {
            outliers as f64 / n as f64
        };
        let pass = reference.len() == got.len()
            && non_finite == 0
            && frac <= f64::from(self.outlier_fraction)
            && rms <= f64::from(self.rms) * f64::from(scale);
        TolReport {
            max_abs: max_abs as f32,
            rms: rms as f32,
            outliers,
            values: n as u64,
            non_finite,
            pass,
        }
    }
}

/// One output a kernel can produce.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuOutput {
    /// The node's output id.
    pub id: &'static str,
    pub scale: TolScale,
    pub tol: GpuTol,
}

/// What part of a node a kernel covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuCovers {
    /// `eval` only (v1).
    #[default]
    Eval,
    /// Reserved: `prepare` too. The v1 planner never uses a kernel for `prepare`.
    PrepareAndEval,
}

/// Sizes below which a kernel is not worth it, as a side length (a job of `w x h` qualifies when
/// `w * h >= min_px^2`). Defaults of plan 2.10.
pub const MIN_PX_SOURCE: u32 = 512;
/// Filters and iterations.
pub const MIN_PX_FILTER: u32 = 1024;

/// The static description of a kernel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuKernelSpec {
    /// The `type_id` of the node this kernel computes.
    pub type_id: &'static str,
    /// The node's `impl_version` this kernel matches; a mismatch is a stale kernel.
    pub for_impl_version: u32,
    /// Raised on any change of the kernel's result; part of the backend tag.
    pub kernel_version: u32,
    /// The outputs this kernel can produce. A request that wants another output runs on the CPU.
    pub outputs: &'static [GpuOutput],
    /// Side length threshold of the static cost model ([`MIN_PX_SOURCE`], [`MIN_PX_FILTER`]).
    pub min_px: u32,
    /// Scratch buffers of the field's size the kernel allocates (for the memory reservation).
    pub scratch_layers: u8,
    pub covers: GpuCovers,
}

impl GpuKernelSpec {
    /// A spec with no outputs, `min_px` [`MIN_PX_FILTER`], no scratch, `covers` Eval.
    pub const fn new(type_id: &'static str, for_impl_version: u32, kernel_version: u32) -> Self {
        Self {
            type_id,
            for_impl_version,
            kernel_version,
            outputs: &[],
            min_px: MIN_PX_FILTER,
            scratch_layers: 0,
            covers: GpuCovers::Eval,
        }
    }

    /// The entry of an output, if the kernel lists it.
    pub fn output(&self, id: &str) -> Option<&GpuOutput> {
        self.outputs.iter().find(|o| o.id == id)
    }

    /// True if the kernel lists the output.
    pub fn produces(&self, id: &str) -> bool {
        self.output(id).is_some()
    }

    /// Problems of the spec itself (empty when valid): an empty type id, no outputs, duplicate
    /// or empty output ids, invalid tolerances, `min_px` 0.
    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        if self.type_id.is_empty() {
            p.push("kernel has an empty type_id".to_string());
        }
        if self.outputs.is_empty() {
            p.push(format!("kernel `{}` lists no outputs", self.type_id));
        }
        for (i, o) in self.outputs.iter().enumerate() {
            if o.id.is_empty() {
                p.push(format!(
                    "kernel `{}` has an output with no id",
                    self.type_id
                ));
            }
            if self.outputs[..i].iter().any(|q| q.id == o.id) {
                p.push(format!(
                    "kernel `{}` lists output `{}` twice",
                    self.type_id, o.id
                ));
            }
            if !o.tol.is_valid() {
                p.push(format!(
                    "kernel `{}` output `{}` has an invalid tolerance",
                    self.type_id, o.id
                ));
            }
        }
        if self.min_px == 0 {
            p.push(format!("kernel `{}` has min_px 0", self.type_id));
        }
        p
    }
}

/// Kind of a GPU adapter, in the order Auto prefers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AdapterKind {
    Discrete,
    Integrated,
    Virtual,
    /// A CPU implementation such as lavapipe. Never used by Auto unless software is allowed.
    Software,
    Other,
}

/// What the runtime found on the adapter (plan 2.10 "Device selection and capability checks").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuCaps {
    pub adapter_name: String,
    pub vendor: u32,
    pub device: u32,
    pub kind: AdapterKind,
    /// Driver name and version info as the adapter reports them.
    pub driver: String,
    pub driver_info: String,
    pub max_storage_buffer_binding_size: u64,
    pub max_buffer_size: u64,
    pub max_storage_buffers_per_shader_stage: u32,
    pub max_compute_workgroup_size: [u32; 3],
    pub max_compute_invocations_per_workgroup: u32,
    pub max_compute_workgroups_per_dimension: u32,
    /// Recorded only.
    pub max_texture_dimension_2d: u32,
    /// Recorded only.
    pub r32float_storage: bool,
    pub timestamp_query: bool,
    /// Size of the largest device-local heap, when it could be read.
    pub device_local_heap_bytes: Option<u64>,
    /// `TERRANE_GPU_ALLOW_SOFTWARE=1` or `--gpu-allow-software`: a software adapter may be used.
    pub allow_software: bool,
}

impl GpuCaps {
    /// Portable minimum binding size (128 MiB).
    pub const MIN_BINDING: u64 = 128 << 20;
    /// Portable minimum buffer size (256 MiB).
    pub const MIN_BUFFER: u64 = 256 << 20;
    /// Storage buffers a kernel may bind at most.
    pub const MAX_KERNEL_BUFFERS: u32 = 8;

    /// Caps with the portable minimum limits, for tests and mocks.
    pub fn portable(adapter_name: &str, kind: AdapterKind) -> Self {
        Self {
            adapter_name: adapter_name.to_string(),
            vendor: 0,
            device: 0,
            kind,
            driver: String::new(),
            driver_info: String::new(),
            max_storage_buffer_binding_size: Self::MIN_BINDING,
            max_buffer_size: Self::MIN_BUFFER,
            max_storage_buffers_per_shader_stage: 8,
            max_compute_workgroup_size: [256, 256, 64],
            max_compute_invocations_per_workgroup: 256,
            max_compute_workgroups_per_dimension: 65_535,
            max_texture_dimension_2d: 8192,
            r32float_storage: false,
            timestamp_query: false,
            device_local_heap_bytes: None,
            allow_software: false,
        }
    }

    /// True for a software adapter.
    pub fn is_software(&self) -> bool {
        self.kind == AdapterKind::Software
    }

    /// True if the adapter may run kernels: hardware, or software when allowed.
    pub fn usable(&self) -> bool {
        !self.is_software() || self.allow_software
    }

    /// True if one buffer of `bytes` can be created and bound.
    pub fn fits_buffer(&self, bytes: u64) -> bool {
        bytes <= self.max_storage_buffer_binding_size && bytes <= self.max_buffer_size
    }

    /// A hash of adapter and driver (name, vendor, device, kind, driver, driver info), part of the
    /// GPU backend tag. Limits are not part of it.
    pub fn device_hash(&self) -> u64 {
        let mut h = blake3::Hasher::new();
        for s in [&self.adapter_name, &self.driver, &self.driver_info] {
            h.update(&(s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        }
        h.update(&self.vendor.to_le_bytes());
        h.update(&self.device.to_le_bytes());
        h.update(&[self.kind as u8]);
        let b = h.finalize();
        let mut w = [0u8; 8];
        w.copy_from_slice(&b.as_bytes()[..8]);
        u64::from_le_bytes(w)
    }
}

/// A GPU buffer handle, issued by the runtime. Valid for one job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GpuBuf(u32);

impl GpuBuf {
    pub const fn from_raw(id: u32) -> Self {
        GpuBuf(id)
    }
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// A compiled program handle, issued by the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GpuProg(u32);

impl GpuProg {
    pub const fn from_raw(id: u32) -> Self {
        GpuProg(id)
    }
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// A buffer bound to a dispatch. `binds[i]` is `@group(0) @binding(2 + i)` (see `gpu::wgsl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GpuBind {
    pub buf: GpuBuf,
    pub writable: bool,
}

impl GpuBind {
    /// `var<storage, read>`.
    pub const fn read(buf: GpuBuf) -> Self {
        Self {
            buf,
            writable: false,
        }
    }
    /// `var<storage, read_write>`.
    pub const fn read_write(buf: GpuBuf) -> Self {
        Self {
            buf,
            writable: true,
        }
    }
}

/// Errors of the GPU path. Any of them ends the attempt; the engine falls back to the CPU
/// (or, in strict mode, fails).
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum GpuError {
    /// The adapter or the runtime cannot run this kernel or job.
    #[error("unsupported")]
    Unsupported,
    #[error("out of memory")]
    OutOfMemory,
    #[error("device lost")]
    DeviceLost,
    /// A wgpu validation error, a missing output or a panic in the kernel.
    #[error("validation error: {0}")]
    Validation(String),
    /// The watchdog saw no finished checkpoint in time.
    #[error("timeout")]
    Timeout,
    #[error("cancelled")]
    Cancelled,
    /// An output held NaN or infinity.
    #[error("non-finite output")]
    NonFinite,
}

impl GpuError {
    /// One example of every variant (tests, fault injection).
    pub fn all() -> [GpuError; 7] {
        [
            GpuError::Unsupported,
            GpuError::OutOfMemory,
            GpuError::DeviceLost,
            GpuError::Validation("injected".to_string()),
            GpuError::Timeout,
            GpuError::Cancelled,
            GpuError::NonFinite,
        ]
    }

    /// Short text for the user notice ("out of memory").
    pub fn short(&self) -> &'static str {
        match self {
            GpuError::Unsupported => "unsupported",
            GpuError::OutOfMemory => "out of memory",
            GpuError::DeviceLost => "device lost",
            GpuError::Validation(_) => "validation error",
            GpuError::Timeout => "timeout",
            GpuError::Cancelled => "cancelled",
            GpuError::NonFinite => "non-finite output",
        }
    }
}

/// A GPU kernel of one node. Kernels live in `terrane-gpu-kernels` and are attached by `type_id`
/// in a [`GpuRegistry`]; no pack depends on this trait.
pub trait GpuKernel: Send + Sync + 'static {
    fn spec(&self) -> &'static GpuKernelSpec;
    /// False if the kernel cannot handle these parameters (checked in the planning step).
    fn supports(&self, _p: &Params, _q: Quality, _l: LevelInfo, _caps: &GpuCaps) -> bool {
        true
    }
    /// Compute the node's outputs for `ctx.region()` through `gx`. Runs on the GPU lane thread;
    /// `ctx.fetch/coarse/parent` are called on this thread. Sets outputs with `ctx.set` like a
    /// CPU node (core region only, wanted outputs only).
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError>;
}

/// The GPU side of one job, implemented by the runtime (`terrane-gpu`) and by
/// `eval::backend::MockExecutor`.
pub trait GpuCtx {
    fn caps(&self) -> &GpuCaps;
    /// Upload a field (channels interleaved, `array<f32>`).
    fn upload(&mut self, f: &Field) -> Result<GpuBuf, GpuError>;
    /// Upload raw words: tables, pyramids, integer data, state from `prepare`.
    fn upload_raw(&mut self, words: &[u32]) -> Result<GpuBuf, GpuError>;
    /// A zeroed buffer of `w * h * channels` f32.
    fn alloc(&mut self, w: u32, h: u32, channels: u8) -> Result<GpuBuf, GpuError>;
    /// Compile (or fetch from the cache) a program from WGSL pieces joined in order.
    fn program(
        &mut self,
        id: &'static str,
        wgsl: &[&'static str],
        entry: &'static str,
    ) -> Result<GpuProg, GpuError>;
    /// Dispatch over a `grid` of pixels; the runtime cuts it into row strips (8 x 8 workgroups,
    /// strip uniform at binding 0, `uniforms` at binding 1, `binds` from binding 2) and calls
    /// `checkpoint` between strips.
    fn dispatch_rows(
        &mut self,
        p: GpuProg,
        binds: &[GpuBind],
        uniforms: &[u8],
        grid: [u32; 2],
    ) -> Result<(), GpuError>;
    /// Flush, poll, cancel check, watchdog.
    fn checkpoint(&mut self) -> Result<(), GpuError>;
    /// Run a CPU part of the kernel in the evaluation pool while the lane waits.
    fn cpu(&mut self, f: &mut (dyn FnMut() + Send));
    /// Read back a buffer as a field of `kind` on the `core` region (core region only). The
    /// buffer must hold exactly `core.w * core.h * kind.channels()` values: the kernel crops
    /// its padded result first; otherwise the runtime returns [`GpuError::Validation`].
    fn readback(&mut self, b: GpuBuf, kind: FieldKind, core: Region) -> Result<Field, GpuError>;
}

/// The job an executor runs: a closure over the job's [`GpuCtx`].
pub type GpuJob<'a> = dyn FnMut(&mut dyn GpuCtx) -> Result<(), GpuError> + Send + 'a;

/// Self-test state of a kernel on the current adapter and driver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SelfTest {
    /// Not run yet: the node runs on the CPU until it has.
    #[default]
    Pending,
    Passed,
    Failed,
}

/// Runtime state for the status bar and `terrane gpu info`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuStatus {
    pub adapter: String,
    pub jobs_run: u64,
    pub device_losses: u32,
    pub pool_bytes: u64,
    pub budget_bytes: u64,
    /// A `terrane gpu bench` report is stored for this adapter and driver.
    pub bench_report: bool,
    /// A benchmark is stored, but an older GPU runtime measured it: it is not used and a new one
    /// is needed.
    pub outdated_bench: bool,
}

/// The GPU runtime as the engine sees it. One lane, one job in flight.
pub trait GpuExecutor: Send + Sync {
    fn caps(&self) -> &GpuCaps;
    /// The stored self-test result of a kernel version on this adapter and driver.
    fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest;
    /// Run a job on the calling thread, which must be the GPU lane. Reserves `reserve_bytes`
    /// of the GPU budget first (waits while it does not fit; waiting never changes the backend).
    fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError>;
    /// [`GpuExecutor::run`] with the request's cancel flag, checked while waiting for the
    /// budget and between strips. The engine calls this one (`eval::backend::attempt`). The
    /// default ignores the flag; a runtime overrides it. Added at the freeze (E1b, request of
    /// GP1a and GP1c).
    fn run_cancellable(
        &self,
        reserve_bytes: u64,
        _cancel: &dyn crate::eval::sched::CancelFlag,
        job: &mut GpuJob<'_>,
    ) -> Result<(), GpuError> {
        self.run(reserve_bytes, job)
    }
    /// Shrink the buffer pool to at most `bytes` (the app does this while a build child runs).
    fn shrink(&self, bytes: u64);
    fn status(&self) -> GpuStatus;
}

/// What `EvalOpts.compute` holds. `None` there means CPU.
#[derive(Clone)]
pub struct GpuSetup {
    pub executor: Arc<dyn GpuExecutor>,
    pub kernels: Arc<GpuRegistry>,
    pub policy: ComputePolicy,
    pub cost: Arc<dyn CostModel>,
    /// `TERRANE_GPU_STRICT=1`: a GPU error is a failure, never a fallback.
    pub strict: bool,
    /// Switch-off state and notices of the session (or build).
    pub session: Arc<GpuSession>,
}

impl GpuSetup {
    /// A setup with a fresh session; `strict` from `TERRANE_GPU_STRICT`.
    pub fn new(
        executor: Arc<dyn GpuExecutor>,
        kernels: Arc<GpuRegistry>,
        policy: ComputePolicy,
        cost: Arc<dyn CostModel>,
    ) -> Self {
        Self {
            executor,
            kernels,
            policy,
            cost,
            strict: strict_from_env(),
            session: Arc::new(GpuSession::default()),
        }
    }

    /// The same setup with `strict` set.
    pub fn with_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }
}

impl fmt::Debug for GpuSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuSetup")
            .field("adapter", &self.executor.caps().adapter_name)
            .field("kernels", &self.kernels.len())
            .field("policy", &self.policy)
            .field("strict", &self.strict)
            .finish()
    }
}

/// Name of the strict-mode variable.
pub const STRICT_ENV: &str = "TERRANE_GPU_STRICT";

/// Strict mode from a variable value: `1`, `true` or `yes` (any case).
pub fn parse_strict(v: Option<&str>) -> bool {
    matches!(
        v.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes")
    )
}

/// Strict mode from `TERRANE_GPU_STRICT`.
pub fn strict_from_env() -> bool {
    parse_strict(std::env::var(STRICT_ENV).ok().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_parse_and_after_benchmark() {
        assert_eq!(ComputePolicy::parse("auto"), Some(ComputePolicy::Auto));
        assert_eq!(ComputePolicy::parse(" CPU "), Some(ComputePolicy::CpuOnly));
        assert_eq!(
            ComputePolicy::parse("gpu"),
            Some(ComputePolicy::GpuPreferred)
        );
        assert_eq!(ComputePolicy::parse("fast"), None);
        assert_eq!(ComputePolicy::after_benchmark(true), ComputePolicy::Auto);
        assert_eq!(
            ComputePolicy::after_benchmark(false),
            ComputePolicy::CpuOnly
        );
        assert_eq!(ComputePolicy::default(), ComputePolicy::Auto);
    }

    #[test]
    fn tol_scale_values() {
        assert_eq!(TolScale::HeightRange.value(4096.0), 4096.0);
        assert_eq!(TolScale::One.value(4096.0), 1.0);
    }

    #[test]
    fn tol_compare_analytic() {
        let t = GpuTol {
            max_abs: 0.1,
            rms: 0.05,
            outlier_fraction: 0.0,
        };
        let r = [0.0f32; 4];
        let rep = t.compare(&r, &[0.0, 0.0, 0.0, 0.08], 1.0);
        assert!(rep.pass);
        assert_eq!(rep.outliers, 0);
        assert!((rep.rms - 0.04).abs() < 1e-6);
        assert!((rep.max_abs - 0.08).abs() < 1e-6);
        // one outlier, not allowed
        let rep = t.compare(&r, &[0.0, 0.0, 0.0, 0.2], 1.0);
        assert!(!rep.pass);
        assert_eq!(rep.outliers, 1);
        // allowed by fraction but rms too high
        let t2 = GpuTol {
            outlier_fraction: 0.25,
            ..t
        };
        let rep = t2.compare(&r, &[0.0, 0.0, 0.0, 0.2], 1.0);
        assert!(!rep.pass); // rms = 0.1 > 0.05
        let rep = t2.compare(&r, &[0.0, 0.0, 0.0, 0.2], 4.0);
        assert!(rep.pass); // scale 4: lim 0.4, rms limit 0.2
        // non-finite and length mismatch fail
        assert!(!t.compare(&r, &[0.0, f32::NAN, 0.0, 0.0], 1.0).pass);
        assert!(!t.compare(&r, &[0.0, 0.0, 0.0], 1.0).pass);
        assert!(t.compare(&[], &[], 1.0).pass);
    }

    #[test]
    fn tol_validity() {
        assert!(GpuTol::SMOOTH.is_valid());
        assert!(
            !GpuTol {
                max_abs: -1.0,
                ..GpuTol::SMOOTH
            }
            .is_valid()
        );
        assert!(
            !GpuTol {
                outlier_fraction: 1.5,
                ..GpuTol::SMOOTH
            }
            .is_valid()
        );
        assert!(
            !GpuTol {
                rms: f32::NAN,
                ..GpuTol::SMOOTH
            }
            .is_valid()
        );
    }

    static OUTS: &[GpuOutput] = &[
        GpuOutput {
            id: "height",
            scale: TolScale::HeightRange,
            tol: GpuTol::SMOOTH,
        },
        GpuOutput {
            id: "mask",
            scale: TolScale::One,
            tol: GpuTol::SMOOTH,
        },
    ];

    #[test]
    fn kernel_spec_lookup_and_problems() {
        let s = GpuKernelSpec {
            outputs: OUTS,
            ..GpuKernelSpec::new("basic.noise", 1, 1)
        };
        assert!(s.produces("height") && s.produces("mask") && !s.produces("id"));
        assert_eq!(s.output("mask").map(|o| o.scale), Some(TolScale::One));
        assert!(s.problems().is_empty());
        let empty = GpuKernelSpec::new("", 1, 1);
        assert_eq!(empty.problems().len(), 2);
        static DUP: &[GpuOutput] = &[
            GpuOutput {
                id: "h",
                scale: TolScale::One,
                tol: GpuTol::SMOOTH,
            },
            GpuOutput {
                id: "h",
                scale: TolScale::One,
                tol: GpuTol {
                    max_abs: -1.0,
                    rms: 0.0,
                    outlier_fraction: 0.0,
                },
            },
        ];
        let d = GpuKernelSpec {
            outputs: DUP,
            min_px: 0,
            ..GpuKernelSpec::new("x.y", 1, 1)
        };
        assert_eq!(d.problems().len(), 3);
        assert_eq!(GpuKernelSpec::new("a.b", 2, 3).covers, GpuCovers::Eval);
    }

    #[test]
    fn caps_checks_and_hash() {
        let mut c = GpuCaps::portable("lavapipe", AdapterKind::Software);
        assert!(c.is_software() && !c.usable());
        c.allow_software = true;
        assert!(c.usable());
        assert!(c.fits_buffer(GpuCaps::MIN_BINDING));
        assert!(!c.fits_buffer(GpuCaps::MIN_BINDING + 1));
        // a padded 2720 tile fits, a 4096 colour field does not (plan 2.10)
        assert!(c.fits_buffer(2720 * 2720 * 4));
        assert!(!c.fits_buffer(4096 * 4096 * 16));
        let h = c.device_hash();
        let mut c2 = c.clone();
        c2.max_buffer_size *= 2;
        assert_eq!(c2.device_hash(), h, "limits are not part of the hash");
        c2.driver_info = "25.2.9".into();
        assert_ne!(c2.device_hash(), h);
        let hw = GpuCaps::portable("card", AdapterKind::Discrete);
        assert!(hw.usable() && !hw.is_software());
    }

    #[test]
    fn handles_and_binds() {
        let b = GpuBuf::from_raw(7);
        assert_eq!(b.raw(), 7);
        assert_eq!(GpuProg::from_raw(3).raw(), 3);
        assert!(GpuBind::read_write(b).writable);
        assert!(!GpuBind::read(b).writable);
    }

    #[test]
    fn errors_short_and_display() {
        let all = GpuError::all();
        assert_eq!(all.len(), 7);
        for e in &all {
            assert!(!e.short().is_empty());
            assert!(e.to_string().starts_with(e.short()));
        }
        assert_eq!(GpuError::OutOfMemory.to_string(), "out of memory");
    }

    #[test]
    fn strict_parsing() {
        assert!(parse_strict(Some("1")));
        assert!(parse_strict(Some("TRUE")));
        assert!(parse_strict(Some(" yes ")));
        assert!(!parse_strict(Some("0")));
        assert!(!parse_strict(Some("")));
        assert!(!parse_strict(None));
    }
}
