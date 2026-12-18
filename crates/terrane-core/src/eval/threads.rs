//! Evaluation pool, IO threads and thread counts (plan 2.9).
//!
//! Owner: MT1a. This file and `ops/par.rs` are the only places that create threads or read the
//! number of cores. The rules are in `docs/dev/threads.md`.
//!
//! - [`ThreadPlan`] turns the Threads setting, the `--threads` flag, `TERRANE_THREADS` and the
//!   number of cores C into the thread count T of this process.
//! - [`EvalPool`]: one named rayon pool (`terrane-eval-N`, 8 MB stacks). It is never the rayon
//!   global pool; [`init_global_pool`] builds the global pool with one thread.
//! - [`ThreadRuntime`]: everything a process starts at once: global pool, evaluation pool, the
//!   1-thread preview pool of the app (used while a build child runs), the IO threads and, when
//!   asked, low-priority mode.
//! - [`IoThreads`]: two named IO threads; writes are queued and counted, a caller never blocks on
//!   a full queue.
//! - [`enter_low_priority`]: nice +10 and the idle IO class (best effort; never fails).

use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};

/// Environment variable with the thread count (`auto` or a number).
pub const ENV_THREADS: &str = "TERRANE_THREADS";
/// Stack size of an evaluation thread.
pub const EVAL_STACK_BYTES: usize = 8 << 20;
/// Number of IO threads per process.
pub const IO_THREADS: usize = 2;
/// Nice added to every evaluation thread in the app, so the UI thread wins a contested core.
pub const APP_EVAL_NICE: i32 = 5;
/// Nice of a process in low-priority mode.
pub const LOW_PRIORITY_NICE: i32 = 10;
/// Name prefix of the evaluation threads (`terrane-eval-0`, ...).
pub const EVAL_PREFIX: &str = "terrane-eval";
/// Name prefix of the 1-thread preview pool used while a build child runs.
pub const SOLO_PREFIX: &str = "terrane-solo";
/// Name prefix of the IO threads.
pub const IO_PREFIX: &str = "terrane-io";
/// Name of the single thread of the rayon global pool.
pub const GLOBAL_NAME: &str = "terrane-global";

/// Errors of this module.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThreadsError {
    /// A thread setting that is not `auto`, `inherit` or a whole number.
    #[error("bad thread setting {value:?} from {source_name}: use auto or a whole number")]
    BadSetting { source_name: String, value: String },
    /// The operating system refused to start a thread.
    #[error("could not start threads: {0}")]
    Spawn(String),
    /// An IO job panicked, so its result is lost.
    #[error("IO job panicked")]
    JobPanicked,
}

/// What kind of process asks for threads (plan 2.9, table "Thread counts").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    /// The app: preview evaluation. Auto = C - 1; threads run at nice +5.
    AppPreview,
    /// `terrane-cli` started by hand. Auto = C.
    Cli,
    /// A `terrane-cli build` started by the app. Auto and Inherit = C - 1; low priority by default.
    BuildChild,
}

/// The Threads setting: `Auto`, `Inherit` (build profiles) or a number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThreadSetting {
    #[default]
    Auto,
    Inherit,
    Count(u32),
}

impl FromStr for ThreadSetting {
    type Err = ThreadsError;

    /// Parses `auto`, `inherit` (any case, surrounding spaces ignored) or a whole number.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("auto") {
            Ok(Self::Auto)
        } else if t.eq_ignore_ascii_case("inherit") {
            Ok(Self::Inherit)
        } else {
            t.parse::<u32>()
                .map(Self::Count)
                .map_err(|_| ThreadsError::BadSetting {
                    source_name: "setting".into(),
                    value: s.into(),
                })
        }
    }
}

impl fmt::Display for ThreadSetting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("auto"),
            Self::Inherit => f.write_str("inherit"),
            Self::Count(n) => write!(f, "{n}"),
        }
    }
}

/// Where the thread count of a plan came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThreadSource {
    /// `--threads`.
    Cli,
    /// `TERRANE_THREADS`.
    Env,
    /// The Settings value or the build profile field.
    Setting,
}

/// Inputs of a thread plan. Precedence: `--threads`, then `TERRANE_THREADS`, then the setting.
/// `RAYON_NUM_THREADS` is never read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRequest {
    pub role: Role,
    /// Settings > Performance > Threads, or the build profile field `threads`.
    pub setting: ThreadSetting,
    /// `--threads`, if given.
    pub cli: Option<ThreadSetting>,
    /// The raw value of `TERRANE_THREADS`, if set.
    pub env: Option<String>,
    /// Low-priority mode; `None` takes the role's default (on for a build child, else off).
    pub low_priority: Option<bool>,
}

impl ThreadRequest {
    /// A request with the setting Auto and no flag, environment or priority choice.
    pub fn new(role: Role) -> Self {
        Self {
            role,
            setting: ThreadSetting::Auto,
            cli: None,
            env: None,
            low_priority: None,
        }
    }

    /// [`ThreadRequest::new`] with `env` read from `TERRANE_THREADS`.
    pub fn from_process(role: Role) -> Self {
        Self {
            env: std::env::var(ENV_THREADS).ok(),
            ..Self::new(role)
        }
    }
}

/// The thread count and priorities of this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadPlan {
    pub role: Role,
    /// C: usable cores (respects cgroup limits and CPU affinity).
    pub cores: u32,
    /// T: threads of the evaluation pool, in 1 ..= C.
    pub threads: u32,
    pub source: ThreadSource,
    /// Nice added to each evaluation thread (5 in the app, else 0).
    pub eval_nice: i32,
    /// Low-priority mode for the whole process (nice +10, idle IO class).
    pub low_priority: bool,
}

impl ThreadPlan {
    /// Resolves a request for a machine with `cores` cores (0 counts as 1). An empty
    /// `TERRANE_THREADS` is ignored; a value that does not parse is an error.
    pub fn resolve(req: &ThreadRequest, cores: u32) -> Result<Self, ThreadsError> {
        let c = cores.max(1);
        let env = match req.env.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(v) => Some(
                v.parse::<ThreadSetting>()
                    .map_err(|_| ThreadsError::BadSetting {
                        source_name: ENV_THREADS.into(),
                        value: v.into(),
                    })?,
            ),
        };
        let (setting, source) = match (req.cli, env) {
            (Some(s), _) => (s, ThreadSource::Cli),
            (None, Some(s)) => (s, ThreadSource::Env),
            (None, None) => (req.setting, ThreadSource::Setting),
        };
        let threads = match setting {
            ThreadSetting::Auto | ThreadSetting::Inherit => auto_threads(req.role, c),
            ThreadSetting::Count(n) => n.clamp(1, c),
        };
        Ok(Self {
            role: req.role,
            cores: c,
            threads,
            source,
            eval_nice: if req.role == Role::AppPreview {
                APP_EVAL_NICE
            } else {
                0
            },
            low_priority: req.low_priority.unwrap_or(req.role == Role::BuildChild),
        })
    }

    /// Resolves a request on this machine ([`available_cores`]).
    pub fn for_this_machine(req: &ThreadRequest) -> Result<Self, ThreadsError> {
        Self::resolve(req, available_cores())
    }
}

/// Auto thread count of a role on `cores` cores: app and build child C - 1 (at least 1), CLI C.
pub fn auto_threads(role: Role, cores: u32) -> u32 {
    let c = cores.max(1);
    match role {
        Role::Cli => c,
        Role::AppPreview | Role::BuildChild => (c - 1).max(1),
    }
}

/// C: `std::thread::available_parallelism()` (cgroup limits and affinity), 1 if unknown.
pub fn available_cores() -> u32 {
    std::thread::available_parallelism()
        .map(|n| u32::try_from(n.get()).unwrap_or(u32::MAX))
        .unwrap_or(1)
}

/// Builds the rayon global pool with one thread named [`GLOBAL_NAME`], so a library that uses
/// the global pool by mistake cannot start a second set of threads. Call it at process start,
/// before anything touches rayon. Returns `false` if the global pool already existed (then its
/// size is whatever it was built with).
pub fn init_global_pool() -> bool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .thread_name(|_| GLOBAL_NAME.to_string())
        .build_global()
        .is_ok()
}

/// A named rayon pool. It is never the global pool, and its size never comes from
/// `RAYON_NUM_THREADS`.
pub struct EvalPool {
    pool: rayon::ThreadPool,
    threads: u32,
    prefix: &'static str,
}

impl fmt::Debug for EvalPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EvalPool")
            .field("prefix", &self.prefix)
            .field("threads", &self.threads)
            .finish()
    }
}

impl EvalPool {
    /// The evaluation pool of a plan: T threads named `terrane-eval-N`, nice raised by
    /// `plan.eval_nice`.
    pub fn for_plan(plan: &ThreadPlan) -> Result<Self, ThreadsError> {
        Self::new(EVAL_PREFIX, plan.threads, plan.eval_nice)
    }

    /// A pool of `threads` threads (0 counts as 1) named `<prefix>-N` with 8 MB stacks; each
    /// thread raises its own nice by `nice_delta` (capped at 19; 0 leaves it).
    pub fn new(prefix: &'static str, threads: u32, nice_delta: i32) -> Result<Self, ThreadsError> {
        let n = threads.max(1);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(n as usize)
            .stack_size(EVAL_STACK_BYTES)
            .thread_name(move |i| format!("{prefix}-{i}"))
            .start_handler(move |_| {
                if nice_delta > 0 {
                    // Best effort: raising nice is always allowed; a failure changes no result.
                    let _ = sys::raise_nice_current(nice_delta, None);
                }
            })
            .build()
            .map_err(|e| ThreadsError::Spawn(e.to_string()))?;
        Ok(Self {
            pool,
            threads: n,
            prefix,
        })
    }

    /// Number of threads.
    pub fn threads(&self) -> u32 {
        self.threads
    }

    /// Name prefix of the threads.
    pub fn prefix(&self) -> &'static str {
        self.prefix
    }

    /// Runs `f` in this pool; `ops::par` calls inside `f` use this pool.
    pub fn install<R: Send>(&self, f: impl FnOnce() -> R + Send) -> R {
        self.pool.install(f)
    }

    /// Queues `f` on this pool and returns at once (the job scheduler starts its jobs with it,
    /// so the coordinator never waits for a free pool thread).
    pub fn spawn(&self, f: impl FnOnce() + Send + 'static) {
        self.pool.spawn(f)
    }
}

/// Result of [`enter_low_priority`]. Nothing in it is an error for the caller: low priority is a
/// courtesy to the user, not needed for correct results.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LowPriorityReport {
    /// Threads whose nice is now at least [`LOW_PRIORITY_NICE`].
    pub niced: usize,
    /// Threads whose idle IO class was accepted by the kernel (it has an effect only with the BFQ
    /// disk scheduler; the kernel accepts it with any scheduler).
    pub io_idle: usize,
    /// Messages of calls the kernel refused.
    pub warnings: Vec<String>,
}

/// Low-priority mode for the whole process: nice at least +10 and the idle IO class on every
/// existing thread; threads started later inherit both. Call it early (before the pools start).
/// Never fails; refusals are listed in the report.
pub fn enter_low_priority() -> LowPriorityReport {
    let mut rep = LowPriorityReport::default();
    let tids = sys::thread_ids();
    let tids: Vec<Option<i32>> = if tids.is_empty() {
        vec![None]
    } else {
        tids.into_iter().map(Some).collect()
    };
    for tid in tids {
        match sys::raise_nice_to(LOW_PRIORITY_NICE, tid) {
            Ok(()) => rep.niced += 1,
            Err(e) => rep.warnings.push(format!("nice of thread {tid:?}: {e}")),
        }
        match sys::set_io_idle(tid) {
            Ok(()) => rep.io_idle += 1,
            Err(e) => rep
                .warnings
                .push(format!("IO class of thread {tid:?}: {e}")),
        }
    }
    rep
}

/// Names of all threads of this process (from `/proc/self/task/*/comm`; the kernel keeps at most
/// 15 bytes of a name). Empty if `/proc` cannot be read.
pub fn process_thread_names() -> Vec<String> {
    sys::thread_ids()
        .into_iter()
        .filter_map(|tid| std::fs::read_to_string(format!("/proc/self/task/{tid}/comm")).ok())
        .map(|s| s.trim_end().to_string())
        .collect()
}

type IoJob = Box<dyn FnOnce() + Send + 'static>;

struct Pending {
    count: Mutex<usize>,
    idle: Condvar,
}

impl Pending {
    /// Runs `publish` (which must not block) and counts one job as done, under the lock.
    fn finish(&self, publish: impl FnOnce()) {
        let mut c = self.count.lock().unwrap_or_else(|e| e.into_inner());
        publish();
        *c = c.saturating_sub(1);
        if *c == 0 {
            self.idle.notify_all();
        }
    }

    fn add(&self, d: isize) {
        let mut c = self.count.lock().unwrap_or_else(|e| e.into_inner());
        *c = c.saturating_add_signed(d);
        if *c == 0 {
            self.idle.notify_all();
        }
    }
}

/// Two named IO threads (`terrane-io-0`, `terrane-io-1`) for file reads and writes. A job is
/// queued at once ([`IoThreads::submit`] never blocks) and counted until it has finished; the
/// tile window reads [`IoThreads::pending`] to slow the start of new tiles on a slow disk.
pub struct IoThreads {
    tx: Option<Sender<IoJob>>,
    handles: Vec<JoinHandle<()>>,
    pending: Arc<Pending>,
}

impl fmt::Debug for IoThreads {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IoThreads")
            .field("threads", &self.handles.len())
            .field("pending", &self.pending())
            .finish()
    }
}

/// The result of one IO job, available when the job has finished.
#[derive(Debug)]
pub struct IoTicket<R> {
    rx: Receiver<R>,
}

impl<R> IoTicket<R> {
    /// The result if the job has finished, without waiting. `Some(Err)` if the job panicked.
    pub fn try_take(&self) -> Option<Result<R, ThreadsError>> {
        match self.rx.try_recv() {
            Ok(r) => Some(Ok(r)),
            Err(crossbeam_channel::TryRecvError::Empty) => None,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                Some(Err(ThreadsError::JobPanicked))
            }
        }
    }

    /// Waits for the result. Only for code that is not a pool job (pool jobs never block on IO).
    pub fn wait(self) -> Result<R, ThreadsError> {
        self.rx.recv().map_err(|_| ThreadsError::JobPanicked)
    }
}

impl IoThreads {
    /// Starts [`IO_THREADS`] threads.
    pub fn start() -> Result<Self, ThreadsError> {
        let (tx, rx) = crossbeam_channel::unbounded::<IoJob>();
        let pending = Arc::new(Pending {
            count: Mutex::new(0),
            idle: Condvar::new(),
        });
        let mut handles = Vec::with_capacity(IO_THREADS);
        for i in 0..IO_THREADS {
            let rx = rx.clone();
            let h = std::thread::Builder::new()
                .name(format!("{IO_PREFIX}-{i}"))
                .spawn(move || {
                    for job in rx.iter() {
                        // The job lowers the pending count itself (see `submit`); this only
                        // keeps the thread alive should a job unwind anyway.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    }
                })
                .map_err(|e| ThreadsError::Spawn(e.to_string()))?;
            handles.push(h);
        }
        Ok(Self {
            tx: Some(tx),
            handles,
            pending,
        })
    }

    /// Queues `job` on an IO thread and returns at once.
    pub fn submit<R: Send + 'static>(
        &self,
        job: impl FnOnce() -> R + Send + 'static,
    ) -> IoTicket<R> {
        let (rtx, rrx) = crossbeam_channel::bounded(1);
        self.pending.add(1);
        let pending = Arc::clone(&self.pending);
        let boxed: IoJob = Box::new(move || {
            // A panicking job loses its result (its ticket then reports `JobPanicked`).
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            // Publish the result and lower the count under the count's lock, so both orders
            // hold: after `wait_idle` every result is in its ticket, and a caller that has its
            // result (or the panic report) sees the job as no longer pending.
            pending.finish(move || {
                if let Ok(v) = r {
                    // The ticket may have been dropped: nobody wants the result then.
                    let _ = rtx.send(v);
                }
                drop(rtx);
            });
        });
        let sent = self.tx.as_ref().map(|tx| tx.send(boxed).is_ok());
        if sent != Some(true) {
            // Cannot happen while `self` lives (the receivers live in the threads); keep the
            // count right anyway. The ticket then reports the job as lost.
            self.pending.add(-1);
        }
        IoTicket { rx: rrx }
    }

    /// Jobs queued or running.
    pub fn pending(&self) -> usize {
        *self.pending.count.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until no job is pending (shutdown, flush before exit, tests). Never call it from a
    /// pool job.
    pub fn wait_idle(&self) {
        let mut c = self.pending.count.lock().unwrap_or_else(|e| e.into_inner());
        while *c > 0 {
            c = self.pending.idle.wait(c).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Drop for IoThreads {
    /// Finishes the queued jobs, then joins the threads.
    fn drop(&mut self) {
        self.tx = None;
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

/// The threads of one process: the global pool (1 thread), the evaluation pool, in the app the
/// 1-thread preview pool used while a build child runs, and the IO threads.
#[derive(Debug)]
pub struct ThreadRuntime {
    plan: ThreadPlan,
    eval: EvalPool,
    solo: Option<EvalPool>,
    io: IoThreads,
    build_running: AtomicBool,
    global_pool_built: bool,
    low_priority: Option<LowPriorityReport>,
}

impl ThreadRuntime {
    /// Starts everything for `plan`: low-priority mode first (so every thread inherits it), then
    /// the global pool, the evaluation pool (and the solo preview pool for the app) and the IO
    /// threads.
    pub fn start(plan: ThreadPlan) -> Result<Self, ThreadsError> {
        let low_priority = plan.low_priority.then(enter_low_priority);
        let global_pool_built = init_global_pool();
        let eval = EvalPool::for_plan(&plan)?;
        let solo = if plan.role == Role::AppPreview {
            Some(EvalPool::new(SOLO_PREFIX, 1, plan.eval_nice)?)
        } else {
            None
        };
        let io = IoThreads::start()?;
        Ok(Self {
            plan,
            eval,
            solo,
            io,
            build_running: AtomicBool::new(false),
            global_pool_built,
            low_priority,
        })
    }

    pub fn plan(&self) -> &ThreadPlan {
        &self.plan
    }

    /// The full evaluation pool (T threads).
    pub fn eval_pool(&self) -> &EvalPool {
        &self.eval
    }

    /// The pool preview work uses now: the 1-thread solo pool while a build child runs (app
    /// only), else the evaluation pool.
    pub fn preview_pool(&self) -> &EvalPool {
        match &self.solo {
            Some(s) if self.build_running.load(Ordering::Acquire) => s,
            _ => &self.eval,
        }
    }

    /// The app calls this when its build child starts (`true`) and ends (`false`). New preview
    /// work then goes to the matching pool; running jobs finish where they are.
    pub fn set_build_running(&self, running: bool) {
        self.build_running.store(running, Ordering::Release);
    }

    pub fn build_running(&self) -> bool {
        self.build_running.load(Ordering::Acquire)
    }

    pub fn io(&self) -> &IoThreads {
        &self.io
    }

    /// False if the rayon global pool existed before [`ThreadRuntime::start`].
    pub fn global_pool_built(&self) -> bool {
        self.global_pool_built
    }

    /// The report of low-priority mode, if the plan asked for it.
    pub fn low_priority(&self) -> Option<&LowPriorityReport> {
        self.low_priority.as_ref()
    }
}

/// System calls for priorities. The only unsafe code of this file.
#[allow(unsafe_code)]
mod sys {
    use std::io;

    /// Thread ids of this process from `/proc/self/task` (empty if it cannot be read).
    pub fn thread_ids() -> Vec<i32> {
        let Ok(rd) = std::fs::read_dir("/proc/self/task") else {
            return Vec::new();
        };
        let mut v: Vec<i32> = rd
            .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
            .collect();
        v.sort_unstable();
        v
    }

    fn tid_or_self(tid: Option<i32>) -> libc::id_t {
        // SAFETY: gettid has no preconditions and cannot fail.
        let t = tid.unwrap_or_else(|| unsafe { libc::gettid() });
        t as libc::id_t
    }

    /// Nice of a thread (Linux keeps nice per thread; PRIO_PROCESS with a thread id).
    pub fn nice_of(tid: Option<i32>) -> io::Result<i32> {
        let who = tid_or_self(tid);
        // SAFETY: __errno_location returns this thread's errno slot; getpriority only reads
        // kernel state. errno is cleared first because -1 is also a valid nice value.
        unsafe {
            *libc::__errno_location() = 0;
            let p = libc::getpriority(libc::PRIO_PROCESS, who);
            if p == -1 && *libc::__errno_location() != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(p)
        }
    }

    fn set_nice(tid: Option<i32>, nice: i32) -> io::Result<()> {
        let who = tid_or_self(tid);
        // SAFETY: setpriority takes plain integers and changes only scheduler state.
        let r = unsafe { libc::setpriority(libc::PRIO_PROCESS, who, nice) };
        if r == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Raises a thread's nice to at least `target` (never lowers it).
    pub fn raise_nice_to(target: i32, tid: Option<i32>) -> io::Result<()> {
        let cur = nice_of(tid)?;
        if cur >= target {
            return Ok(());
        }
        set_nice(tid, target.min(19))
    }

    /// Raises a thread's nice by `delta` (capped at 19).
    pub fn raise_nice_current(delta: i32, tid: Option<i32>) -> io::Result<()> {
        let cur = nice_of(tid)?;
        set_nice(tid, cur.saturating_add(delta).min(19))
    }

    const IOPRIO_WHO_PROCESS: libc::c_long = 1;
    const IOPRIO_CLASS_IDLE: libc::c_long = 3;
    const IOPRIO_CLASS_SHIFT: u32 = 13;

    /// Puts a thread into the idle IO class.
    pub fn set_io_idle(tid: Option<i32>) -> io::Result<()> {
        let who = tid_or_self(tid) as libc::c_long;
        let prio = IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT;
        // SAFETY: ioprio_set takes three integers and changes only IO scheduler state.
        let r = unsafe { libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, who, prio) };
        if r == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// IO priority class of a thread (0 none, 1 real time, 2 best effort, 3 idle).
    #[cfg(test)]
    pub fn io_class_of(tid: Option<i32>) -> io::Result<i32> {
        let who = tid_or_self(tid) as libc::c_long;
        // SAFETY: ioprio_get takes two integers and only reads kernel state.
        let r = unsafe { libc::syscall(libc::SYS_ioprio_get, IOPRIO_WHO_PROCESS, who) };
        if r < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok((r >> IOPRIO_CLASS_SHIFT) as i32)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn req(role: Role) -> ThreadRequest {
        ThreadRequest::new(role)
    }

    #[test]
    fn auto_counts_per_role() {
        assert_eq!(auto_threads(Role::AppPreview, 4), 3);
        assert_eq!(auto_threads(Role::Cli, 4), 4);
        assert_eq!(auto_threads(Role::BuildChild, 4), 3);
        assert_eq!(auto_threads(Role::AppPreview, 1), 1);
        assert_eq!(auto_threads(Role::BuildChild, 0), 1);
        assert_eq!(auto_threads(Role::Cli, 0), 1);
    }

    #[test]
    fn setting_parses_and_prints() {
        for (s, v) in [
            ("auto", ThreadSetting::Auto),
            (" AUTO ", ThreadSetting::Auto),
            ("Inherit", ThreadSetting::Inherit),
            ("6", ThreadSetting::Count(6)),
        ] {
            assert_eq!(s.parse::<ThreadSetting>(), Ok(v));
            assert_eq!(v.to_string().parse::<ThreadSetting>(), Ok(v));
        }
        assert!("-1".parse::<ThreadSetting>().is_err());
        assert!("lots".parse::<ThreadSetting>().is_err());
        assert!("".parse::<ThreadSetting>().is_err());
    }

    #[test]
    fn plan_precedence_and_clamp() {
        let mut r = req(Role::Cli);
        r.setting = ThreadSetting::Count(2);
        let p = ThreadPlan::resolve(&r, 4).unwrap();
        assert_eq!((p.threads, p.source), (2, ThreadSource::Setting));
        r.env = Some("3".into());
        let p = ThreadPlan::resolve(&r, 4).unwrap();
        assert_eq!((p.threads, p.source), (3, ThreadSource::Env));
        r.cli = Some(ThreadSetting::Count(99));
        let p = ThreadPlan::resolve(&r, 4).unwrap();
        assert_eq!((p.threads, p.source), (4, ThreadSource::Cli));
        r.cli = Some(ThreadSetting::Count(0));
        assert_eq!(ThreadPlan::resolve(&r, 4).unwrap().threads, 1);
        r.cli = Some(ThreadSetting::Auto);
        assert_eq!(ThreadPlan::resolve(&r, 4).unwrap().threads, 4);
    }

    #[test]
    fn plan_env_empty_ignored_bad_rejected() {
        let mut r = req(Role::AppPreview);
        r.env = Some("  ".into());
        let p = ThreadPlan::resolve(&r, 4).unwrap();
        assert_eq!((p.threads, p.source), (3, ThreadSource::Setting));
        r.env = Some("many".into());
        let e = ThreadPlan::resolve(&r, 4).unwrap_err();
        assert!(
            matches!(e, ThreadsError::BadSetting { ref source_name, .. } if source_name == ENV_THREADS)
        );
        assert!(e.to_string().contains("many"));
    }

    #[test]
    fn plan_roles_priority_and_inherit() {
        let app = ThreadPlan::resolve(&req(Role::AppPreview), 4).unwrap();
        assert_eq!(
            (app.threads, app.eval_nice, app.low_priority),
            (3, APP_EVAL_NICE, false)
        );
        let mut b = req(Role::BuildChild);
        b.setting = ThreadSetting::Inherit;
        let child = ThreadPlan::resolve(&b, 4).unwrap();
        assert_eq!(
            (child.threads, child.eval_nice, child.low_priority),
            (3, 0, true)
        );
        b.low_priority = Some(false);
        assert!(!ThreadPlan::resolve(&b, 4).unwrap().low_priority);
        let cli = ThreadPlan::resolve(&req(Role::Cli), 4).unwrap();
        assert_eq!((cli.threads, cli.low_priority), (4, false));
        assert_eq!(ThreadPlan::resolve(&req(Role::Cli), 0).unwrap().cores, 1);
    }

    #[test]
    fn this_machine_has_cores() {
        let c = available_cores();
        assert!(c >= 1);
        let p = ThreadPlan::for_this_machine(&req(Role::Cli)).unwrap();
        assert_eq!(p.cores, c);
        assert!(ThreadRequest::from_process(Role::Cli).role == Role::Cli);
    }

    #[test]
    fn pool_has_named_threads_and_size() {
        let pool = EvalPool::new("terrane-ut", 3, 0).unwrap();
        assert_eq!(pool.threads(), 3);
        assert_eq!(pool.prefix(), "terrane-ut");
        let (n, name) = pool.install(|| {
            (
                rayon::current_num_threads(),
                std::thread::current().name().map(str::to_string),
            )
        });
        assert_eq!(n, 3);
        assert!(name.unwrap().starts_with("terrane-ut-"));
        assert_eq!(EvalPool::new("terrane-ut0", 0, 0).unwrap().threads(), 1);
        let plan = ThreadPlan::resolve(&req(Role::Cli), 2).unwrap();
        assert_eq!(EvalPool::for_plan(&plan).unwrap().threads(), 2);
    }

    #[test]
    fn pool_threads_raise_nice() {
        let pool = EvalPool::new("terrane-nice", 1, APP_EVAL_NICE).unwrap();
        let base = sys::nice_of(None).unwrap();
        let inside = pool.install(|| sys::nice_of(None).unwrap());
        assert_eq!(inside, (base + APP_EVAL_NICE).min(19));
    }

    #[test]
    fn io_threads_count_pending_and_return_results() {
        let io = IoThreads::start().unwrap();
        let (gate_tx, gate_rx) = crossbeam_channel::bounded::<()>(0);
        let gate_rx2 = gate_rx.clone();
        let a = io.submit(move || gate_rx.recv().map(|_| 1).unwrap_or(0));
        let b = io.submit(move || gate_rx2.recv().map(|_| 2).unwrap_or(0));
        // Both threads are blocked; more jobs queue without blocking the caller.
        let c = io.submit(|| 3);
        assert_eq!(io.pending(), 3);
        assert!(c.try_take().is_none());
        gate_tx.send(()).unwrap();
        gate_tx.send(()).unwrap();
        io.wait_idle();
        assert_eq!(io.pending(), 0);
        let mut ab = [a.wait().unwrap(), b.wait().unwrap()];
        ab.sort();
        assert_eq!(ab, [1, 2]);
        assert_eq!(c.try_take(), Some(Ok(3)));
    }

    #[test]
    fn eval_pool_spawn_runs_on_a_pool_thread_without_waiting() {
        let pool = EvalPool::new("terrane-spawn", 2, 0).unwrap();
        let (gate_tx, gate_rx) = crossbeam_channel::bounded::<()>(0);
        let (tx, rx) = crossbeam_channel::bounded::<String>(1);
        // Returns at once although the job waits for the gate.
        pool.spawn(move || {
            let _ = gate_rx.recv();
            let name = std::thread::current().name().unwrap_or("").to_string();
            let _ = tx.send(name);
        });
        gate_tx.send(()).unwrap();
        let name = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(name.starts_with("terrane-spawn-"), "{name}");
    }

    #[test]
    fn io_job_panic_is_reported_not_fatal() {
        let io = IoThreads::start().unwrap();
        let t = io.submit(|| -> u32 { panic!("disk on fire") });
        assert_eq!(t.wait(), Err(ThreadsError::JobPanicked));
        io.wait_idle();
        assert_eq!(io.submit(|| 7).wait(), Ok(7));
        assert_eq!(io.pending(), 0);
        drop(io);
    }

    #[test]
    fn io_drop_finishes_queued_jobs() {
        let io = IoThreads::start().unwrap();
        let done = Arc::new(Mutex::new(0));
        for _ in 0..20 {
            let d = Arc::clone(&done);
            io.submit(move || {
                std::thread::sleep(Duration::from_millis(1));
                *d.lock().unwrap() += 1;
            });
        }
        drop(io);
        assert_eq!(*done.lock().unwrap(), 20);
    }

    #[test]
    fn thread_names_are_readable() {
        let names = process_thread_names();
        assert!(!names.is_empty());
        assert!(names.iter().all(|n| n.len() <= 15));
    }

    #[test]
    fn sys_io_class_round_trip() {
        // On a helper thread so the test thread keeps its IO class.
        let pool = EvalPool::new("terrane-ioc", 1, 0).unwrap();
        let class = pool.install(|| {
            sys::set_io_idle(None).ok()?;
            sys::io_class_of(None).ok()
        });
        if let Some(c) = class {
            assert_eq!(c, 3);
        }
    }
}
