//! The real [`GpuExecutor`] and [`GpuCtx`] on wgpu (plan 2.10).
//!
//! Owner: GP1a. One device, one lane: [`WgpuExecutor::run`] runs a job on the calling thread
//! (the engine's GPU lane) and holds the lane lock, so one job is in flight. Before the job it
//! reserves bytes of the GPU memory budget ([`GpuBudget`]) and waits while they do not fit.
//! `dispatch_rows` cuts every grid into row strips (64 rows until a calibration sets a strip
//! height) and runs a checkpoint (submit, wait, error check, cancel check) after every strip.
//! GP1b added (hooks marked "GP1b"): storage buffers come from the size-class pool
//! (`pool.rs`, allocations only, bound with their exact size), staging memory and host-memory
//! pools are charged to the RAM `Budget`, every wait is bounded by the watchdog (`watchdog.rs`),
//! a lost device is created again once and the second loss turns the executor off
//! (`recover.rs`), and device-level faults can be injected (`fault.rs`).

use crate::adapter::AdapterChoice;
use crate::device::{GpuDevice, LayoutKey, OpenError, panic_text};
use crate::error::{scoped, worse};
use crate::fault::{FaultInjector, FaultKind, FaultSite};
use crate::pool::{GpuPool, Lease};
use crate::readback::{STAGING_BUFFERS, STAGING_BYTES, read_into};
use crate::recover::{Action, LostCallback, LostEvent, Recovery};
use crate::watchdog::Watchdog;
use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};
use terrane_core::eval::budget::{Budget, BudgetGuard as RamGuard};
use terrane_core::eval::sched::CancelFlag;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::types::{
    GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuJob, GpuProg, GpuStatus, SelfTest,
};
use terrane_core::gpu::wgsl::{DEFAULT_STRIP_ROWS, StripUniform, WORKGROUP};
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
    /// The shrink size of the pool (`u64::MAX`: none).
    cap: u64,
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
                    cap: u64::MAX,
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

    /// Keep reservations inside `cap` too, without a change of the limit; `u64::MAX` lifts it
    /// ([`GpuPool::shrink`]).
    pub fn set_cap(&self, cap: u64) {
        self.lock().cap = cap;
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
        s.used.saturating_add(bytes) <= s.limit.min(s.cap) || s.used == 0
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
    // GP1b: the device is replaced once after a loss; the caps of the first open are kept.
    dev: RwLock<Arc<GpuDevice>>,
    caps: GpuCaps,
    choice: AdapterChoice,
    budget: GpuBudget,
    pool: GpuPool,
    watchdog: Watchdog,
    faults: FaultInjector,
    recovery: Mutex<Recovery>,
    lost_callback: Mutex<Option<LostCallback>>,
    strip_rows: AtomicU64,
    /// The strip height that each program reached ([`WgpuExecutor::set_pacing`]).
    paced: Mutex<HashMap<PaceKey, u32>>,
    pacing: AtomicBool,
    eval_pool: Option<Arc<EvalPool>>,
    lane: Mutex<()>,
    cancel_requested: AtomicBool,
    selftests: Mutex<BTreeMap<(String, u32), SelfTest>>,
    /// A benchmark report is stored for this adapter and driver (GP2 `calibrate::install`).
    bench_report: AtomicBool,
    c: Counters,
}

impl std::fmt::Debug for WgpuExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WgpuExecutor")
            .field("adapter", &self.caps.adapter_name)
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
        let caps = dev.caps().clone();
        let budget = GpuBudget::new(limit);
        let pacing = !caps.is_software();
        Ok(Self {
            pool: GpuPool::new(budget.clone(), caps.kind, caps.max_buffer_size),
            watchdog: Watchdog::new(dev.wait_limit()),
            faults: FaultInjector::new(),
            recovery: Mutex::new(Recovery::default()),
            lost_callback: Mutex::new(None),
            dev: RwLock::new(Arc::new(dev)),
            caps,
            choice: opts.choice,
            budget,
            strip_rows: AtomicU64::new(u64::from(
                opts.strip_rows.unwrap_or(DEFAULT_STRIP_ROWS).max(1),
            )),
            paced: Mutex::new(HashMap::new()),
            pacing: AtomicBool::new(pacing),
            eval_pool: opts.eval_pool,
            lane: Mutex::new(()),
            cancel_requested: AtomicBool::new(false),
            selftests: Mutex::new(BTreeMap::new()),
            bench_report: AtomicBool::new(false),
            c: Counters::default(),
        })
    }

    /// The device in use (caps, caches, adapter list). GP1b: a handle, because the device is
    /// replaced once after a loss.
    pub fn device(&self) -> Arc<GpuDevice> {
        self.dev.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// The buffer pool (GP1b).
    pub fn pool(&self) -> &GpuPool {
        &self.pool
    }

    /// The watchdog (GP1b); its limit is the device's wait limit (10 s, 100 s on software)
    /// until changed with `set_limit`.
    pub fn watchdog(&self) -> &Watchdog {
        &self.watchdog
    }

    /// Device-level fault injection for tests (GP1b).
    pub fn faults(&self) -> &FaultInjector {
        &self.faults
    }

    /// The RAM budget that staging memory (every adapter) and the pool (integrated and software
    /// adapters) are charged to (GP1b). Without one nothing is charged. A job that ends while
    /// this budget is over its limit leaves no idle buffers in a pool that is RAM.
    pub fn set_ram_budget(&self, ram: Budget) {
        self.pool.set_ram_budget(Some(ram));
    }

    /// The RAM budget set with [`WgpuExecutor::set_ram_budget`].
    pub fn ram_budget(&self) -> Option<Budget> {
        self.pool.ram_budget()
    }

    /// Called on every device loss, after the runtime acted on it (GP1b).
    pub fn set_lost_callback(&self, f: LostCallback) {
        *self.lost_callback.lock().unwrap_or_else(|p| p.into_inner()) = Some(f);
    }

    /// Losses, re-creations and the off state (GP1b).
    pub fn recovery(&self) -> Recovery {
        self.lock_recovery().clone()
    }

    fn lock_recovery(&self) -> MutexGuard<'_, Recovery> {
        self.recovery.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// GPU compute is off after the second device loss: every job ends with `DeviceLost`.
    pub fn is_off(&self) -> bool {
        self.recovery().off
    }

    /// Act on a lost device (GP1b): count it, open a new device once, else turn off; then tell
    /// the lost callback. Called on the lane with the lane lock held.
    fn handle_loss(&self) {
        let old = self.device();
        let message = old.errors().lost().unwrap_or_else(|| "device lost".into());
        self.pool.reset();
        // The lock is not held while the new device opens: `status` reads it on the UI thread.
        let action = self.lock_recovery().on_loss();
        let mut ev = LostEvent {
            message,
            losses: 0,
            recreated: false,
            off: false,
            reopen_error: None,
        };
        if action == Action::Recreate {
            match crate::recover::reopen(&self.choice, old.adapter_entry()) {
                Ok(new) => {
                    *self.dev.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(new);
                    self.lock_recovery().recreated();
                    ev.recreated = true;
                    crate::recover::drop_dead_device(old);
                }
                Err(e) => {
                    self.lock_recovery().failed();
                    ev.reopen_error = Some(e.to_string());
                }
            }
        }
        let rec = self.recovery();
        ev.losses = rec.losses;
        ev.off = rec.off;
        let cb = self
            .lost_callback
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(cb) = cb {
            cb(&ev);
        }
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

    /// Fit the strip height of each program to its measured time (on for hardware). The strips
    /// change only how long the card works without a pause, never a result.
    pub fn set_pacing(&self, on: bool) {
        self.pacing.store(on, Ordering::Relaxed);
    }

    /// The strip height for the next dispatch of a program.
    fn paced_rows(&self, key: &PaceKey) -> u32 {
        let paced = self.paced.lock().unwrap_or_else(|p| p.into_inner());
        let known = paced.get(key).copied();
        known.unwrap_or_else(|| self.strip_rows())
    }

    /// Record whether a benchmark report is stored for this adapter and driver (reported by
    /// `status().bench_report`; set by GP2's `calibrate::install`).
    pub fn set_bench_report(&self, stored: bool) {
        self.bench_report.store(stored, Ordering::Relaxed);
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
        if self.is_off() {
            return Err(GpuError::DeviceLost);
        }
        let _reservation = self.budget.reserve(reserve_bytes, cancel)?;
        let _lane = self.lane.lock().unwrap_or_else(|p| p.into_inner());
        // GP1b: a loss between jobs is handled here: the device is created again (or the
        // executor turns off) and this job reports the loss, so the engine counts every loss
        // exactly once; the next job runs on the new device.
        if self.device().is_lost() {
            self.handle_loss();
            self.c.jobs_failed.fetch_add(1, Ordering::Relaxed);
            return Err(GpuError::DeviceLost);
        }
        if self.is_off() {
            self.c.jobs_failed.fetch_add(1, Ordering::Relaxed);
            return Err(GpuError::DeviceLost);
        }
        self.cancel_requested.store(false, Ordering::Relaxed);
        self.c.jobs_run.fetch_add(1, Ordering::Relaxed);
        let flag = EitherCancel {
            ext: cancel,
            own: &self.cancel_requested,
        };
        let mut r = self.run_locked(&flag, job);
        // GP1b: a loss during the job fails it; the next job gets the new device.
        if self.device().is_lost() {
            self.handle_loss();
            r = Err(GpuError::DeviceLost);
        }
        // GP1b: out of memory empties the pool (best effort; allocations already retried once).
        if r == Err(GpuError::OutOfMemory) || self.pool.over_ram_budget() {
            self.pool.empty_idle();
        }
        if r.is_err() {
            self.c.jobs_failed.fetch_add(1, Ordering::Relaxed);
        }
        if r == Err(GpuError::Cancelled) {
            self.c.cancels.fetch_add(1, Ordering::Relaxed);
        }
        r
    }

    fn run_locked(&self, cancel: &dyn CancelFlag, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
        let dev = self.device();
        let device = dev.device();
        let strip_buf = scoped(device, || {
            Ok(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("terrane-strip"),
                size: std::mem::size_of::<StripUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }))
        })?;
        let armed = self.watchdog.arm_for_job();
        let mut gx = LaneCtx {
            exec: self,
            dev: dev.clone(),
            cancel,
            bufs: Vec::new(),
            progs: Vec::new(),
            strip_buf,
            last: None,
            staging: Vec::new(),
            uploads: false,
        };
        let r = catch_unwind(AssertUnwindSafe(|| {
            gx.fault(FaultSite::JobStart)?;
            job(&mut gx)?;
            // GP1b: a job that went past the watchdog limit since its last checkpoint fails.
            gx.exec.watchdog.check()
        }))
        .unwrap_or_else(|p| {
            Err(GpuError::Validation(format!(
                "panic on the GPU lane: {}",
                panic_text(p.as_ref())
            )))
        });
        // Finish the queue so no work of this job outlives it.
        let fin = dev.wait(None);
        drop(armed);
        drop(gx);
        match (r, fin) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(a), Ok(())) => Err(a),
            (Ok(()), Err(b)) => Err(b),
            (Err(a), Err(b)) => Err(worse(a, b)),
        }
    }
}

impl Drop for WgpuExecutor {
    fn drop(&mut self) {
        let dev = self.device();
        if dev.is_lost() {
            crate::recover::drop_dead_device(dev);
        }
    }
}

impl GpuExecutor for WgpuExecutor {
    fn caps(&self) -> &GpuCaps {
        &self.caps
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
        self.pool.shrink(bytes);
    }

    fn status(&self) -> GpuStatus {
        GpuStatus {
            adapter: self.caps.adapter_name.clone(),
            jobs_run: self.c.jobs_run.load(Ordering::Relaxed),
            // losses acted on, plus a loss seen by the callback and not yet acted on (while a
            // new device opens, the lost one is still here but counted: losses > recreations)
            device_losses: {
                let r = self.recovery();
                let acted_on = r.off || r.losses > r.recreations;
                r.losses + u32::from(!acted_on && self.device().is_lost())
            },
            pool_bytes: self.pool.bytes(),
            budget_bytes: self.pool.limit(),
            bench_report: self.bench_report.load(Ordering::Relaxed),
        }
    }
}

struct LaneBuf {
    buf: wgpu::Buffer,
    words: u64,
    /// GP1b: the pool lease, given back when the job ends.
    lease: Option<Lease<wgpu::Buffer>>,
}

impl LaneBuf {
    /// Bytes bound and read (the pooled buffer can be larger).
    fn bytes(&self) -> u64 {
        (self.words * 4).max(4)
    }
}

/// Do an injected fault on the device path (GP1b; see `fault.rs`). `Corrupt` is handled at
/// the readback site only.
fn apply_fault(exec: &WgpuExecutor, dev: &GpuDevice, kind: FaultKind) -> Result<(), GpuError> {
    match kind {
        FaultKind::OutOfMemory => Err(GpuError::OutOfMemory),
        FaultKind::Unsupported => Err(GpuError::Unsupported),
        FaultKind::Validation => crate::fault::provoke_validation(dev.device()),
        FaultKind::DeviceLost => {
            crate::fault::lose_device(dev.device());
            Ok(())
        }
        FaultKind::Stall(d) => {
            std::thread::sleep(d);
            Ok(())
        }
        FaultKind::Cancel => {
            exec.cancel_current();
            Ok(())
        }
        FaultKind::PanicInPoll => {
            dev.panic_in_poll();
            Ok(())
        }
        FaultKind::Corrupt => Ok(()),
    }
}

/// A program on a grid width: its strips of the same height take about the same time.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PaceKey {
    hash: [u8; 32],
    entry: &'static str,
    width: u32,
}

/// The time that a strip should take. Each strip ends with a wait of the processor, so many
/// short strips waste time; a long one lets the desktop stutter.
const PACE_US: u64 = 20_000;

/// The strip height after a strip of `ran` rows took `us`. It grows at most to the double, so
/// one wrong time cannot make a very long strip. A shorter last strip can only lower it.
fn next_rows(rows: u32, ran: u32, us: u64) -> u32 {
    let ideal = u64::from(ran) * PACE_US / us.max(1);
    let most = u64::from(if ran < rows {
        rows
    } else {
        rows.saturating_mul(2)
    });
    let next = ideal.min(most).clamp(u64::from(WORKGROUP), 1 << 16) as u32;
    if ran < rows && us <= PACE_US {
        return rows;
    }
    next / WORKGROUP * WORKGROUP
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
    dev: Arc<GpuDevice>,
    cancel: &'e dyn CancelFlag,
    bufs: Vec<LaneBuf>,
    progs: Vec<LaneProg>,
    strip_buf: wgpu::Buffer,
    last: Option<wgpu::SubmissionIndex>,
    /// GP1b: RAM charges of upload staging, released when the next wait finished.
    staging: Vec<RamGuard>,
    /// Uploads or clears wait in the queue since the last strip.
    uploads: bool,
}

impl Drop for LaneCtx<'_> {
    fn drop(&mut self) {
        for b in self.bufs.drain(..) {
            if let Some(l) = b.lease {
                self.exec.pool.release(l);
            }
        }
    }
}

impl LaneCtx<'_> {
    fn dev(&self) -> &GpuDevice {
        &self.dev
    }

    /// Count a fault site and do the fault that fires there, if any (GP1b).
    fn fault(&mut self, site: FaultSite) -> Result<(), GpuError> {
        match self.exec.faults.hit(site) {
            None => Ok(()),
            Some(k) => apply_fault(self.exec, &self.dev, k),
        }
    }

    /// A storage buffer of `words` values from the pool; refused when over the binding or
    /// buffer limit. A reused buffer is cleared (no `init`) or overwritten (`init`).
    fn new_buf(&mut self, words: u64, init: Option<&[u8]>) -> Result<GpuBuf, GpuError> {
        self.exec.watchdog.check()?;
        let bytes = words.checked_mul(4).ok_or(GpuError::Unsupported)?;
        if !self.dev().caps().fits_buffer(bytes) {
            return Err(GpuError::Unsupported);
        }
        let size = bytes.max(4);
        let id = u32::try_from(self.bufs.len()).map_err(|_| GpuError::OutOfMemory)?;
        let exec = self.exec;
        let dev = self.dev.clone();
        let mut alloc = |class: u64| -> Result<wgpu::Buffer, GpuError> {
            if let Some(k) = exec.faults.hit(FaultSite::Alloc) {
                apply_fault(exec, &dev, k)?;
            }
            crate::pool::create_storage(dev.device(), class)
        };
        let lease = exec.pool.acquire(size, &mut alloc)?;
        let buf = lease.buffer().clone();
        let lease_reused = lease.reused();
        let device = self.dev.device();
        let queue = self.dev.queue();
        let data = init.filter(|d| !d.is_empty());
        let staged = data.and_then(|d| exec.pool.staging(d.len() as u64));
        let written = scoped(device, || {
            match data {
                Some(d) => queue.write_buffer(&buf, 0, d),
                None if lease.reused() => {
                    let mut enc =
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                    enc.clear_buffer(&buf, 0, Some(size));
                    queue.submit([enc.finish()]);
                }
                None => {} // wgpu zero-initialises new buffers
            }
            Ok(())
        });
        if let Err(e) = written {
            exec.pool.release(lease);
            return Err(e);
        }
        self.staging.extend(staged);
        self.uploads |= data.is_some() || lease_reused;
        if let Some(d) = init {
            self.exec.c.up.fetch_add(d.len() as u64, Ordering::Relaxed);
        }
        self.bufs.push(LaneBuf {
            buf,
            words,
            lease: Some(lease),
        });
        Ok(GpuBuf::from_raw(id))
    }

    fn buf(&self, b: GpuBuf) -> Result<&LaneBuf, GpuError> {
        self.bufs
            .get(b.raw() as usize)
            .ok_or_else(|| GpuError::Validation(format!("unknown buffer {}", b.raw())))
    }

    fn check_cancel(&self) -> Result<(), GpuError> {
        // GP1b: the watchdog first (a stalled job is a timeout, not a cancel).
        self.exec.watchdog.check()?;
        if self.cancel.is_cancelled() {
            Err(GpuError::Cancelled)
        } else {
            Ok(())
        }
    }
}

impl GpuCtx for LaneCtx<'_> {
    fn caps(&self) -> &GpuCaps {
        &self.exec.caps
    }

    fn upload(&mut self, f: &Field) -> Result<GpuBuf, GpuError> {
        self.fault(FaultSite::Upload)?;
        let data: &[u8] = bytemuck::cast_slice(f.data());
        self.new_buf(f.data().len() as u64, Some(data))
    }

    fn upload_raw(&mut self, words: &[u32]) -> Result<GpuBuf, GpuError> {
        self.fault(FaultSite::Upload)?;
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
        let (hash, module) = self.dev.module(wgsl).map_err(|e| match e {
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
        let caps = self.dev.caps();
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
            let lb = self.buf(b.buf)?;
            buffers.push((lb.buf.clone(), lb.bytes()));
        }
        if grid[0] == 0 || grid[1] == 0 {
            return Ok(());
        }
        let wg_x = grid[0].div_ceil(terrane_core::gpu::wgsl::WORKGROUP);
        if wg_x > caps.max_compute_workgroups_per_dimension {
            return Err(GpuError::Unsupported);
        }
        let ubytes = (uniforms.len().max(16)).next_multiple_of(16) as u64;
        if ubytes > self.dev.device().limits().max_uniform_buffer_binding_size {
            return Err(GpuError::Unsupported);
        }
        let writable: Vec<bool> = binds.iter().map(|b| b.writable).collect();
        let layout = LayoutKey::of(&writable)
            .ok_or_else(|| GpuError::Validation("more than 8 buffers bound".into()))?;
        let dev = self.dev.clone();
        let pipelines_before = dev.cached_pipelines();
        let (pipeline, bgl) = dev
            .pipeline(hash, &module, entry, layout)
            .map_err(|e| match e {
                GpuError::Validation(m) => {
                    GpuError::Validation(format!("program `{id}` entry `{entry}`: {m}"))
                }
                other => other,
            })?;
        // GP1b: the first dispatch of a new pipeline on a software adapter (LLVM compile) does
        // not count for the watchdog.
        if dev.caps().is_software() && dev.cached_pipelines() > pipelines_before {
            self.exec.watchdog.exempt_next();
        }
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
            for (i, (b, bytes)) in buffers.iter().enumerate() {
                // GP1b: bind only the requested bytes of a pooled buffer
                entries.push(wgpu::BindGroupEntry {
                    binding: terrane_core::gpu::wgsl::BIND_FIRST_BUFFER + i as u32,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: b,
                        offset: 0,
                        size: NonZeroU64::new(*bytes),
                    }),
                });
            }
            Ok(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bgl,
                entries: &entries,
            }))
        })?;
        let key = PaceKey {
            hash,
            entry,
            width: grid[0],
        };
        let pacing = self.exec.pacing.load(Ordering::Relaxed);
        let mut rows = if pacing {
            self.exec.paced_rows(&key)
        } else {
            self.exec.strip_rows()
        };
        let mut row0 = 0;
        while row0 < grid[1] {
            let s = StripUniform {
                grid,
                row0,
                rows: rows.min(grid[1] - row0),
            };
            row0 += s.rows;
            // the wait for the first strip is also the wait for the uploads before it
            let uploads = std::mem::take(&mut self.uploads);
            self.check_cancel()?;
            self.fault(FaultSite::Dispatch)?;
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
            if uploads {
                continue;
            }
            let us = t.elapsed().as_micros() as u64;
            self.exec.c.max_strip_us.fetch_max(us, Ordering::Relaxed);
            if pacing {
                rows = next_rows(rows, s.rows, us);
            }
        }
        if pacing {
            let mut paced = self.exec.paced.lock().unwrap_or_else(|p| p.into_inner());
            paced.insert(key, rows);
        }
        Ok(())
    }

    fn checkpoint(&mut self) -> Result<(), GpuError> {
        self.exec.c.checkpoints.fetch_add(1, Ordering::Relaxed);
        // GP1b: the wait is bounded by the watchdog's time left; a finished wait pets it.
        self.fault(FaultSite::Checkpoint)?;
        let wd = &self.exec.watchdog;
        wd.check()?;
        let budget = wd.wait_budget(self.dev.wait_limit());
        match self.dev.wait_at_most(self.last.take(), budget) {
            Ok(()) => {}
            Err(GpuError::Timeout) => {
                wd.fire();
                return Err(GpuError::Timeout);
            }
            Err(e) => return Err(e),
        }
        self.staging.clear();
        wd.pet();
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
        let corrupt = match self.exec.faults.hit(FaultSite::Readback) {
            Some(FaultKind::Corrupt) => true,
            Some(k) => {
                apply_fault(self.exec, &self.dev, k)?;
                self.check_cancel()?;
                false
            }
            None => false,
        };
        let lb = self.buf(b)?;
        let want = crate::readback::expected_words(kind, &core);
        if lb.words != want {
            return Err(GpuError::Validation(format!(
                "readback: buffer holds {} values, the core region {}x{} of {kind:?} needs {want} (crop first)",
                lb.words, core.w, core.h
            )));
        }
        if corrupt {
            let nan = crate::fault::nan_bytes(lb.words);
            if !nan.is_empty() {
                self.dev.queue().write_buffer(&lb.buf, 0, &nan);
            }
        }
        // GP1b: the MAP_READ staging buffer is host memory, charged while it exists.
        let staging = (lb.words * 4).min(STAGING_BYTES * STAGING_BUFFERS as u64);
        let _staging = self.exec.pool.staging(staging);
        let mut out = Field::new(kind, core);
        read_into(&self.dev, &lb.buf, out.data_mut())?;
        self.exec.c.down.fetch_add(lb.words * 4, Ordering::Relaxed);
        self.exec.watchdog.pet();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::eval::sched::AtomicCancel;

    #[test]
    fn the_strips_follow_the_measured_time() {
        // fast: at most the double; slow: at once down to the time
        assert_eq!(next_rows(64, 64, 1_000), 128);
        assert_eq!(next_rows(64, 64, 16_000), 80);
        assert_eq!(next_rows(1024, 1024, 160_000), 128);
        // whole workgroups, at least one of them, and no division by zero
        assert_eq!(next_rows(64, 64, 9_000_000), WORKGROUP);
        assert_eq!(next_rows(64, 64, 0), 128);
        assert_eq!(next_rows(100, 100, 20_000), 96);
        assert_eq!(next_rows(1 << 16, 1 << 16, 1), 1 << 16);
        // the last strip of a picture is short: it can lower the height, not raise it
        assert_eq!(next_rows(512, 8, 100), 512);
        assert_eq!(next_rows(512, 256, 40_000), 128);
    }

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
