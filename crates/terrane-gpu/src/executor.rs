//! The real [`GpuExecutor`] and [`GpuCtx`] on wgpu (plan 2.10).
//!
//! Owner: GP1a. One device, one lane: [`WgpuExecutor::run`] runs a job on the calling thread
//! (the engine's GPU lane) and holds the lane lock, so one job is in flight. Before the job it
//! reserves bytes of the GPU memory budget ([`GpuBudget`]) and waits while they do not fit.
//! `dispatch_rows` cuts every grid into row strips (64 rows until a calibration sets a strip
//! height) and runs a checkpoint (submit, wait, error check, cancel check) after every strip.
//! Buffers live for one job (no pool; GP1b adds the LRU pool and the watchdog).

use crate::adapter::AdapterChoice;
use crate::device::{GpuDevice, LayoutKey, OpenError};
use crate::error::{scoped, worse};
use crate::readback::{read_words, words_to_field};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use terrane_core::eval::sched::CancelFlag;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::types::{
    GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuJob, GpuProg, GpuStatus, SelfTest,
};
use terrane_core::gpu::wgsl::{DEFAULT_STRIP_ROWS, StripUniform, strips};
use terrane_core::region::Region;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
/// Smallest GPU memory budget (setting range and Auto).
pub const BUDGET_MIN: u64 = 256 * MIB;
/// Largest GPU memory budget the user can set.
pub const BUDGET_MAX: u64 = 16 * GIB;
/// Auto budget when the heap size is unknown.
pub const BUDGET_UNKNOWN_HEAP: u64 = 512 * MIB;

/// Auto budget: min(2 GiB, 40 % of the largest device-local heap), at least 256 MiB; 512 MiB
/// when the heap is unknown. (The app subtracts its viewport estimate before passing a value.)
pub fn auto_budget(largest_heap: Option<u64>) -> u64 {
    match largest_heap {
        None => BUDGET_UNKNOWN_HEAP,
        Some(h) => (h / 5 * 2).clamp(BUDGET_MIN, 2 * GIB),
    }
}

/// A user budget (Settings, `--gpu-mem`) clamped to 256 MiB .. 16 GiB.
pub fn clamp_budget(bytes: u64) -> u64 {
    bytes.clamp(BUDGET_MIN, BUDGET_MAX)
}

#[derive(Debug)]
struct BudgetState {
    limit: u64,
    used: u64,
    waits: u64,
}

#[derive(Debug)]
struct BudgetInner {
    state: Mutex<BudgetState>,
    cv: Condvar,
}

/// The GPU memory budget (`gpu_mem_budget`). A cheap clone handle; reservations are released
/// when their guard drops. A reservation larger than the whole limit waits until nothing else
/// is reserved and then runs alone, so it can never wait forever.
#[derive(Clone, Debug)]
pub struct GpuBudget {
    inner: Arc<BudgetInner>,
}

/// A reservation of the budget; dropping it gives the bytes back.
#[derive(Debug)]
pub struct BudgetGuard {
    inner: Arc<BudgetInner>,
    bytes: u64,
}

impl BudgetGuard {
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl Drop for BudgetGuard {
    fn drop(&mut self) {
        let mut s = self.inner.state.lock().unwrap_or_else(|p| p.into_inner());
        s.used = s.used.saturating_sub(self.bytes);
        drop(s);
        self.inner.cv.notify_all();
    }
}

impl GpuBudget {
    pub fn new(limit: u64) -> Self {
        Self {
            inner: Arc::new(BudgetInner {
                state: Mutex::new(BudgetState {
                    limit,
                    used: 0,
                    waits: 0,
                }),
                cv: Condvar::new(),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, BudgetState> {
        self.inner.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn limit(&self) -> u64 {
        self.lock().limit
    }

    /// Change the limit (waiting reservations are re-checked).
    pub fn set_limit(&self, limit: u64) {
        self.lock().limit = limit;
        self.inner.cv.notify_all();
    }

    pub fn used(&self) -> u64 {
        self.lock().used
    }

    /// Reservations that had to wait at least once.
    pub fn waits(&self) -> u64 {
        self.lock().waits
    }

    fn fits(s: &BudgetState, bytes: u64) -> bool {
        s.used.saturating_add(bytes) <= s.limit || s.used == 0
    }

    fn take(&self, mut s: MutexGuard<'_, BudgetState>, bytes: u64) -> BudgetGuard {
        s.used = s.used.saturating_add(bytes);
        BudgetGuard {
            inner: self.inner.clone(),
            bytes,
        }
    }

    /// Reserve without waiting.
    pub fn try_reserve(&self, bytes: u64) -> Option<BudgetGuard> {
        let s = self.lock();
        if Self::fits(&s, bytes) {
            Some(self.take(s, bytes))
        } else {
            None
        }
    }

    /// Reserve, waiting while it does not fit; checks `cancel` every 5 ms.
    pub fn reserve(&self, bytes: u64, cancel: &dyn CancelFlag) -> Result<BudgetGuard, GpuError> {
        let mut s = self.lock();
        let mut counted = false;
        while !Self::fits(&s, bytes) {
            if cancel.is_cancelled() {
                return Err(GpuError::Cancelled);
            }
            if !counted {
                s.waits += 1;
                counted = true;
            }
            s = self
                .inner
                .cv
                .wait_timeout(s, Duration::from_millis(5))
                .map(|(g, _)| g)
                .unwrap_or_else(|p| p.into_inner().0);
        }
        Ok(self.take(s, bytes))
    }
}

/// Options of [`WgpuExecutor::open`].
#[derive(Clone, Debug, Default)]
pub struct ExecutorOptions {
    pub choice: AdapterChoice,
    /// `gpu_mem_budget` in bytes; `None` = Auto ([`auto_budget`]).
    pub budget: Option<u64>,
    /// Strip height from a calibration; `None` = 64 rows.
    pub strip_rows: Option<u32>,
    /// The evaluation pool `GpuCtx::cpu` runs closures in; `None` = the calling thread.
    pub eval_pool: Option<Arc<EvalPool>>,
}

impl ExecutorOptions {
    /// Options from the environment (`TERRANE_GPU_ADAPTER`, `TERRANE_GPU_ALLOW_SOFTWARE`).
    pub fn from_env() -> Self {
        Self {
            choice: AdapterChoice::from_env(),
            ..Self::default()
        }
    }
}

/// Counters of the runtime (tests, `terrane gpu bench`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExecStats {
    pub jobs_run: u64,
    pub jobs_failed: u64,
    /// `dispatch_workgroups` calls; each covers exactly one strip.
    pub dispatches: u64,
    /// Most rows covered by one dispatch.
    pub max_rows_per_dispatch: u32,
    /// Longest single strip (submit to finished), in microseconds.
    pub max_strip_us: u64,
    pub checkpoints: u64,
    pub cancels: u64,
    pub cpu_calls: u64,
    pub bytes_uploaded: u64,
    pub bytes_read_back: u64,
}

#[derive(Default)]
struct Counters {
    jobs_run: AtomicU64,
    jobs_failed: AtomicU64,
    dispatches: AtomicU64,
    max_rows: AtomicU64,
    max_strip_us: AtomicU64,
    checkpoints: AtomicU64,
    cancels: AtomicU64,
    cpu_calls: AtomicU64,
    up: AtomicU64,
    down: AtomicU64,
}

/// The GPU runtime on one wgpu device (Vulkan).
pub struct WgpuExecutor {
    dev: GpuDevice,
    budget: GpuBudget,
    strip_rows: AtomicU64,
    eval_pool: Option<Arc<EvalPool>>,
    lane: Mutex<()>,
    cancel_requested: AtomicBool,
    selftests: Mutex<BTreeMap<(String, u32), SelfTest>>,
    shrunk_to: AtomicU64,
    c: Counters,
}

impl std::fmt::Debug for WgpuExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WgpuExecutor")
            .field("adapter", &self.dev.caps().adapter_name)
            .field("budget", &self.budget.limit())
            .finish()
    }
}

struct NeverCancelled;
impl CancelFlag for NeverCancelled {
    fn is_cancelled(&self) -> bool {
        false
    }
}

/// The request's flag or the executor's own `cancel_current`.
struct EitherCancel<'a> {
    ext: &'a dyn CancelFlag,
    own: &'a AtomicBool,
}
impl CancelFlag for EitherCancel<'_> {
    fn is_cancelled(&self) -> bool {
        self.own.load(Ordering::Relaxed) || self.ext.is_cancelled()
    }
}

impl WgpuExecutor {
    /// Open the runtime; `None` when there is no usable Vulkan adapter or the device cannot be
    /// created. Never panics.
    pub fn new(opts: ExecutorOptions) -> Option<Self> {
        Self::open(opts).ok()
    }

    /// Open the runtime, with the reason when it cannot.
    pub fn open(opts: ExecutorOptions) -> Result<Self, OpenError> {
        let dev = catch_unwind(AssertUnwindSafe(|| GpuDevice::open(&opts.choice)))
            .unwrap_or_else(|_| Err(OpenError::RequestDevice("panic while opening".into())))?;
        let limit = opts
            .budget
            .unwrap_or_else(|| auto_budget(dev.caps().device_local_heap_bytes));
        Ok(Self {
            dev,
            budget: GpuBudget::new(limit),
            strip_rows: AtomicU64::new(u64::from(
                opts.strip_rows.unwrap_or(DEFAULT_STRIP_ROWS).max(1),
            )),
            eval_pool: opts.eval_pool,
            lane: Mutex::new(()),
            cancel_requested: AtomicBool::new(false),
            selftests: Mutex::new(BTreeMap::new()),
            shrunk_to: AtomicU64::new(u64::MAX),
            c: Counters::default(),
        })
    }

    /// The device (caps, caches, adapter list).
    pub fn device(&self) -> &GpuDevice {
        &self.dev
    }

    /// The GPU memory budget.
    pub fn budget(&self) -> &GpuBudget {
        &self.budget
    }

    /// Rows per strip.
    pub fn strip_rows(&self) -> u32 {
        u32::try_from(self.strip_rows.load(Ordering::Relaxed)).unwrap_or(DEFAULT_STRIP_ROWS)
    }

    /// Set the strip height (from a calibration); 0 counts as 1.
    pub fn set_strip_rows(&self, rows: u32) {
        self.strip_rows
            .store(u64::from(rows.max(1)), Ordering::Relaxed);
    }

    /// Store a self-test result (GP2 replaces this with its store).
    pub fn set_selftest(&self, type_id: &str, kernel_version: u32, s: SelfTest) {
        self.selftests
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert((type_id.to_string(), kernel_version), s);
    }

    /// Cancel the job in flight at its next checkpoint (cleared when the next job starts).
    pub fn cancel_current(&self) {
        self.cancel_requested.store(true, Ordering::Relaxed);
    }

    /// The counters.
    pub fn stats(&self) -> ExecStats {
        let l = |a: &AtomicU64| a.load(Ordering::Relaxed);
        ExecStats {
            jobs_run: l(&self.c.jobs_run),
            jobs_failed: l(&self.c.jobs_failed),
            dispatches: l(&self.c.dispatches),
            max_rows_per_dispatch: u32::try_from(l(&self.c.max_rows)).unwrap_or(u32::MAX),
            max_strip_us: l(&self.c.max_strip_us),
            checkpoints: l(&self.c.checkpoints),
            cancels: l(&self.c.cancels),
            cpu_calls: l(&self.c.cpu_calls),
            bytes_uploaded: l(&self.c.up),
            bytes_read_back: l(&self.c.down),
        }
    }

    /// Run a job on the calling thread with a cancel flag (the request's), checked while waiting
    /// for the budget and at every checkpoint.
    pub fn run_with_cancel(
        &self,
        reserve_bytes: u64,
        cancel: &dyn CancelFlag,
        job: &mut GpuJob<'_>,
    ) -> Result<(), GpuError> {
        if self.dev.is_lost() {
            return Err(GpuError::DeviceLost);
        }
        let _reservation = self.budget.reserve(reserve_bytes, cancel)?;
        let _lane = self.lane.lock().unwrap_or_else(|p| p.into_inner());
        self.cancel_requested.store(false, Ordering::Relaxed);
        self.c.jobs_run.fetch_add(1, Ordering::Relaxed);
        let flag = EitherCancel {
            ext: cancel,
            own: &self.cancel_requested,
        };
        let r = self.run_locked(&flag, job);
        if r.is_err() {
            self.c.jobs_failed.fetch_add(1, Ordering::Relaxed);
        }
        if r == Err(GpuError::Cancelled) {
            self.c.cancels.fetch_add(1, Ordering::Relaxed);
        }
        r
    }

    fn run_locked(&self, cancel: &dyn CancelFlag, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
        let device = self.dev.device();
        let strip_buf = scoped(device, || {
            Ok(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("terrane-strip"),
                size: std::mem::size_of::<StripUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }))
        })?;
        let mut gx = LaneCtx {
            exec: self,
            cancel,
            bufs: Vec::new(),
            progs: Vec::new(),
            strip_buf,
            last: None,
        };
        let r = catch_unwind(AssertUnwindSafe(|| job(&mut gx))).unwrap_or_else(|p| {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".into());
            Err(GpuError::Validation(format!(
                "panic on the GPU lane: {msg}"
            )))
        });
        // Finish the queue so no work of this job outlives it.
        let fin = self.dev.wait(None);
        drop(gx);
        match (r, fin) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(a), Ok(())) => Err(a),
            (Ok(()), Err(b)) => Err(b),
            (Err(a), Err(b)) => Err(worse(a, b)),
        }
    }
}

impl GpuExecutor for WgpuExecutor {
    fn caps(&self) -> &GpuCaps {
        self.dev.caps()
    }

    fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest {
        self.selftests
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&(type_id.to_string(), kernel_version))
            .copied()
            .unwrap_or_default()
    }

    fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
        self.run_with_cancel(reserve_bytes, &NeverCancelled, job)
    }

    fn run_cancellable(
        &self,
        reserve_bytes: u64,
        cancel: &dyn CancelFlag,
        job: &mut GpuJob<'_>,
    ) -> Result<(), GpuError> {
        self.run_with_cancel(reserve_bytes, cancel, job)
    }

    fn shrink(&self, bytes: u64) {
        // No pool in GP1a (buffers live for one job); GP1b shrinks its pool here.
        self.shrunk_to.store(bytes, Ordering::Relaxed);
    }

    fn status(&self) -> GpuStatus {
        GpuStatus {
            adapter: self.dev.caps().adapter_name.clone(),
            jobs_run: self.c.jobs_run.load(Ordering::Relaxed),
            device_losses: u32::from(self.dev.is_lost()),
            pool_bytes: 0,
            budget_bytes: self.budget.limit(),
            bench_report: false,
        }
    }
}

struct LaneBuf {
    buf: wgpu::Buffer,
    words: u64,
}

struct LaneProg {
    id: &'static str,
    hash: [u8; 32],
    module: wgpu::ShaderModule,
    entry: &'static str,
}

/// The [`GpuCtx`] of one job of a [`WgpuExecutor`].
struct LaneCtx<'e> {
    exec: &'e WgpuExecutor,
    cancel: &'e dyn CancelFlag,
    bufs: Vec<LaneBuf>,
    progs: Vec<LaneProg>,
    strip_buf: wgpu::Buffer,
    last: Option<wgpu::SubmissionIndex>,
}

impl LaneCtx<'_> {
    fn dev(&self) -> &GpuDevice {
        &self.exec.dev
    }

    /// A storage buffer of `words` values; refused when over the binding or buffer limit.
    fn new_buf(&mut self, words: u64, init: Option<&[u8]>) -> Result<GpuBuf, GpuError> {
        let bytes = words.checked_mul(4).ok_or(GpuError::Unsupported)?;
        if !self.dev().caps().fits_buffer(bytes) {
            return Err(GpuError::Unsupported);
        }
        let id = u32::try_from(self.bufs.len()).map_err(|_| GpuError::OutOfMemory)?;
        let device = self.exec.dev.device();
        let queue = self.exec.dev.queue();
        let buf = scoped(device, || {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: bytes.max(4),
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if let Some(data) = init
                && !data.is_empty()
            {
                queue.write_buffer(&b, 0, data);
            }
            Ok(b)
        })?;
        if let Some(d) = init {
            self.exec.c.up.fetch_add(d.len() as u64, Ordering::Relaxed);
        }
        self.bufs.push(LaneBuf { buf, words });
        Ok(GpuBuf::from_raw(id))
    }

    fn buf(&self, b: GpuBuf) -> Result<&LaneBuf, GpuError> {
        self.bufs
            .get(b.raw() as usize)
            .ok_or_else(|| GpuError::Validation(format!("unknown buffer {}", b.raw())))
    }

    fn check_cancel(&self) -> Result<(), GpuError> {
        if self.cancel.is_cancelled() {
            Err(GpuError::Cancelled)
        } else {
            Ok(())
        }
    }
}

impl GpuCtx for LaneCtx<'_> {
    fn caps(&self) -> &GpuCaps {
        self.exec.dev.caps()
    }

    fn upload(&mut self, f: &Field) -> Result<GpuBuf, GpuError> {
        let data: &[u8] = bytemuck::cast_slice(f.data());
        self.new_buf(f.data().len() as u64, Some(data))
    }

    fn upload_raw(&mut self, words: &[u32]) -> Result<GpuBuf, GpuError> {
        self.new_buf(words.len() as u64, Some(bytemuck::cast_slice(words)))
    }

    fn alloc(&mut self, w: u32, h: u32, channels: u8) -> Result<GpuBuf, GpuError> {
        let n = u64::from(w) * u64::from(h) * u64::from(channels);
        // wgpu zero-initialises new buffers
        self.new_buf(n, None)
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
        let (hash, module) = self.exec.dev.module(wgsl).map_err(|e| match e {
            GpuError::Validation(m) => GpuError::Validation(format!("program `{id}`: {m}")),
            other => other,
        })?;
        if let Some(i) = self
            .progs
            .iter()
            .position(|p| p.hash == hash && p.entry == entry)
        {
            return Ok(GpuProg::from_raw(i as u32));
        }
        let n = u32::try_from(self.progs.len()).map_err(|_| GpuError::OutOfMemory)?;
        self.progs.push(LaneProg {
            id,
            hash,
            module,
            entry,
        });
        Ok(GpuProg::from_raw(n))
    }

    fn dispatch_rows(
        &mut self,
        p: GpuProg,
        binds: &[GpuBind],
        uniforms: &[u8],
        grid: [u32; 2],
    ) -> Result<(), GpuError> {
        self.check_cancel()?;
        let caps = self.exec.dev.caps();
        let max_bufs = GpuCaps::MAX_KERNEL_BUFFERS.min(caps.max_storage_buffers_per_shader_stage);
        if binds.len() as u64 > u64::from(max_bufs) {
            return Err(GpuError::Validation(format!(
                "{} buffers bound, at most {max_bufs}",
                binds.len()
            )));
        }
        let prog = self
            .progs
            .get(p.raw() as usize)
            .ok_or_else(|| GpuError::Validation(format!("unknown program {}", p.raw())))?;
        let (id, hash, module, entry) = (prog.id, prog.hash, prog.module.clone(), prog.entry);
        let mut buffers = Vec::with_capacity(binds.len());
        for b in binds {
            buffers.push(self.buf(b.buf)?.buf.clone());
        }
        if grid[0] == 0 || grid[1] == 0 {
            return Ok(());
        }
        let wg_x = grid[0].div_ceil(terrane_core::gpu::wgsl::WORKGROUP);
        if wg_x > caps.max_compute_workgroups_per_dimension {
            return Err(GpuError::Unsupported);
        }
        let ubytes = (uniforms.len().max(16)).next_multiple_of(16) as u64;
        if ubytes
            > self
                .exec
                .dev
                .device()
                .limits()
                .max_uniform_buffer_binding_size
        {
            return Err(GpuError::Unsupported);
        }
        let writable: Vec<bool> = binds.iter().map(|b| b.writable).collect();
        let layout = LayoutKey::of(&writable)
            .ok_or_else(|| GpuError::Validation("more than 8 buffers bound".into()))?;
        let dev = &self.exec.dev;
        let (pipeline, bgl) = dev
            .pipeline(hash, &module, entry, layout)
            .map_err(|e| match e {
                GpuError::Validation(m) => {
                    GpuError::Validation(format!("program `{id}` entry `{entry}`: {m}"))
                }
                other => other,
            })?;
        let device = dev.device();
        let queue = dev.queue();
        let bind_group = scoped(device, || {
            let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("terrane-uniforms"),
                size: ubytes,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if !uniforms.is_empty() {
                let mut padded = uniforms.to_vec();
                padded.resize(ubytes as usize, 0);
                queue.write_buffer(&ubuf, 0, &padded);
            }
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: terrane_core::gpu::wgsl::BIND_STRIP,
                    resource: self.strip_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: terrane_core::gpu::wgsl::BIND_UNIFORMS,
                    resource: ubuf.as_entire_binding(),
                },
            ];
            for (i, b) in buffers.iter().enumerate() {
                entries.push(wgpu::BindGroupEntry {
                    binding: terrane_core::gpu::wgsl::BIND_FIRST_BUFFER + i as u32,
                    resource: b.as_entire_binding(),
                });
            }
            Ok(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bgl,
                entries: &entries,
            }))
        })?;
        let rows = self.exec.strip_rows();
        for s in strips(grid, rows) {
            self.check_cancel()?;
            let t = Instant::now();
            let index = scoped(device, || {
                queue.write_buffer(&self.strip_buf, 0, bytemuck::bytes_of(&s));
                let mut enc =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                {
                    let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                    pass.set_pipeline(&pipeline);
                    pass.set_bind_group(0, &bind_group, &[]);
                    let [x, y, z] = s.workgroups();
                    pass.dispatch_workgroups(x, y, z);
                }
                Ok(queue.submit([enc.finish()]))
            })?;
            self.exec.c.dispatches.fetch_add(1, Ordering::Relaxed);
            self.exec
                .c
                .max_rows
                .fetch_max(u64::from(s.rows), Ordering::Relaxed);
            self.last = Some(index);
            self.checkpoint()?;
            self.exec
                .c
                .max_strip_us
                .fetch_max(t.elapsed().as_micros() as u64, Ordering::Relaxed);
        }
        Ok(())
    }

    fn checkpoint(&mut self) -> Result<(), GpuError> {
        self.exec.c.checkpoints.fetch_add(1, Ordering::Relaxed);
        self.exec.dev.wait(self.last.take())?;
        self.check_cancel()
    }

    fn cpu(&mut self, f: &mut (dyn FnMut() + Send)) {
        self.exec.c.cpu_calls.fetch_add(1, Ordering::Relaxed);
        match &self.exec.eval_pool {
            Some(pool) => pool.install(&mut *f),
            None => f(),
        }
    }

    fn readback(&mut self, b: GpuBuf, kind: FieldKind, core: Region) -> Result<Field, GpuError> {
        self.check_cancel()?;
        let lb = self.buf(b)?;
        let want = crate::readback::expected_words(kind, &core);
        if lb.words != want {
            return Err(GpuError::Validation(format!(
                "readback: buffer holds {} values, the core region {}x{} of {kind:?} needs {want} (crop first)",
                lb.words, core.w, core.h
            )));
        }
        let words = read_words(&self.exec.dev, &lb.buf, lb.words)?;
        self.exec.c.down.fetch_add(lb.words * 4, Ordering::Relaxed);
        words_to_field(&words, kind, core)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::eval::sched::AtomicCancel;

    #[test]
    fn auto_and_clamped_budgets() {
        assert_eq!(auto_budget(None), 512 * MIB);
        assert_eq!(auto_budget(Some(8 * GIB)), 2 * GIB);
        assert_eq!(auto_budget(Some(4 * GIB)), 4 * GIB / 5 * 2);
        assert_eq!(auto_budget(Some(100 * MIB)), BUDGET_MIN);
        assert_eq!(clamp_budget(0), BUDGET_MIN);
        assert_eq!(clamp_budget(GIB), GIB);
        assert_eq!(clamp_budget(u64::MAX), BUDGET_MAX);
    }

    #[test]
    fn budget_reserve_release_and_try() {
        let b = GpuBudget::new(100);
        let g = b.try_reserve(60).unwrap();
        assert_eq!(g.bytes(), 60);
        assert_eq!(b.used(), 60);
        assert!(b.try_reserve(50).is_none());
        let g2 = b.try_reserve(40).unwrap();
        assert_eq!(b.used(), 100);
        drop(g);
        assert_eq!(b.used(), 40);
        drop(g2);
        assert_eq!(b.used(), 0);
        // larger than the whole limit: only when nothing else is reserved
        let big = b.try_reserve(500).unwrap();
        assert!(b.try_reserve(1).is_none());
        drop(big);
        b.set_limit(10);
        assert_eq!(b.limit(), 10);
        assert_eq!(b.waits(), 0);
    }

    #[test]
    #[allow(clippy::disallowed_methods)]
    fn budget_waits_until_it_fits_and_honours_cancel() {
        let b = GpuBudget::new(100);
        let held = b.try_reserve(80).unwrap();
        let b2 = b.clone();
        let t = std::thread::spawn(move || {
            let t0 = Instant::now();
            let g = b2.reserve(50, &NeverCancelled).unwrap();
            (t0.elapsed(), g.bytes())
        });
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(b.used(), 80, "the second reservation must wait");
        drop(held);
        let (waited, bytes) = t.join().unwrap();
        assert!(waited >= Duration::from_millis(90));
        assert_eq!(bytes, 50);
        assert_eq!(b.waits(), 1);
        // cancelled while waiting
        let _h = b.try_reserve(100).unwrap();
        let c: AtomicCancel = AtomicCancel::new();
        c.cancel();
        assert_eq!(b.reserve(10, &c).unwrap_err(), GpuError::Cancelled);
        // fits at once: no wait counted
        let b3 = GpuBudget::new(10);
        assert!(b3.reserve(10, &NeverCancelled).is_ok());
        assert_eq!(b3.waits(), 0);
    }

    #[test]
    fn either_cancel() {
        let own = AtomicBool::new(false);
        let ext: AtomicCancel = AtomicCancel::new();
        let e = EitherCancel {
            ext: &ext,
            own: &own,
        };
        assert!(!e.is_cancelled());
        own.store(true, Ordering::Relaxed);
        assert!(e.is_cancelled());
        own.store(false, Ordering::Relaxed);
        ext.cancel();
        assert!(e.is_cancelled());
        assert!(!NeverCancelled.is_cancelled());
    }

    #[test]
    fn options_default() {
        let o = ExecutorOptions::default();
        assert!(o.budget.is_none() && o.strip_rows.is_none() && o.eval_pool.is_none());
        assert!(!o.choice.allow_software);
    }
}
