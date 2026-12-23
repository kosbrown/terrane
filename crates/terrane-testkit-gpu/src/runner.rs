//! Shared device, thread and environment set-up of GPU tests (plan 2.10 "Testing without a
//! GPU", plan 9).
//!
//! Owner: GP1c.
//!
//! - **One device per test process.** [`shared`] opens the executor once (software adapters
//!   allowed, so lavapipe works) with a 2-thread evaluation pool for `gx.cpu`; every GPU test of
//!   the process uses it. [`serial`] is a process-wide lock: GPU tests hold it, so they never
//!   overlap even when the harness was started without `--test-threads=1`.
//! - **Threads.** GPU tests run with `--test-threads=1`, `LP_NUM_THREADS=2` and a 2-thread pool
//!   ([`POOL_THREADS`], [`eval_threads`]). The process cannot set `LP_NUM_THREADS` for itself
//!   (lavapipe reads it when the driver loads, and changing the environment needs `unsafe`), so
//!   the test command sets it (`tools/agent-env.sh <ID> gpu` does) and [`env_problems`] reports
//!   what is missing.
//! - **No adapter is a failure.** [`device`] panics with a clear message when no Vulkan adapter is
//!   found, unless `TERRANE_GPU_TESTS=skip` ([`TESTS_ENV`]); then it returns `None` and the test
//!   returns early.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::FieldKind;
use terrane_core::gpu::types::{GpuBind, GpuCtx, GpuExecutor};
use terrane_core::gpu::wgsl::{HASH_SELFTEST_ENTRY, check_hash_selftest, hash_selftest_source};
use terrane_core::ops::hash::TEST_VECTORS;
use terrane_core::region::Region;
use terrane_gpu::adapter::AdapterChoice;
use terrane_gpu::executor::{ExecutorOptions, WgpuExecutor};

/// `TERRANE_GPU_TESTS=skip` lets GPU tests pass without a Vulkan adapter (they fail otherwise).
pub const TESTS_ENV: &str = "TERRANE_GPU_TESTS";
/// Threads of the evaluation pool of GPU tests (and of lavapipe, through `LP_NUM_THREADS`).
pub const POOL_THREADS: u32 = 2;
/// The value `LP_NUM_THREADS` must have.
pub const LP_THREADS: &str = "2";
/// GPU memory budget of the shared executor.
pub const BUDGET: u64 = 512 << 20;
/// The lavapipe ICD file on Debian and Ubuntu (set as `VK_ICD_FILENAMES` by agent-env).
pub const LAVAPIPE_ICD: &str = "/usr/share/vulkan/icd.d/lvp_icd.json";
/// The lavapipe ICD file on Fedora and Bazzite (x86_64). `tools/lavapipe-icd.sh` finds both names.
pub const LAVAPIPE_ICD_FEDORA: &str = "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json";

/// What to do when no Vulkan adapter is found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuTests {
    /// Fail (default).
    Run,
    /// Skip GPU tests (`TERRANE_GPU_TESTS=skip`).
    Skip,
}

impl GpuTests {
    /// `skip` (any case) is `Skip`; anything else, or unset, is `Run`.
    pub fn parse(v: Option<&str>) -> GpuTests {
        match v.map(|s| s.trim().to_ascii_lowercase()) {
            Some(s) if s == "skip" => GpuTests::Skip,
            _ => GpuTests::Run,
        }
    }

    pub fn from_env() -> GpuTests {
        Self::parse(std::env::var(TESTS_ENV).ok().as_deref())
    }
}

/// The evaluation thread count of GPU test requests (`EvalOpts.threads`).
pub fn eval_threads() -> Option<u32> {
    Some(POOL_THREADS)
}

static EXEC: LazyLock<Result<Arc<WgpuExecutor>, String>> = LazyLock::new(|| {
    let pool = EvalPool::new("terrane-eval", POOL_THREADS, 0)
        .map(Arc::new)
        .map_err(|e| format!("evaluation pool: {e}"))?;
    WgpuExecutor::new(ExecutorOptions {
        choice: AdapterChoice::default().software_allowed(),
        budget: Some(BUDGET),
        strip_rows: None,
        eval_pool: Some(pool),
    })
    .map(Arc::new)
    .ok_or_else(|| {
        "no Vulkan adapter found (software allowed). Run GPU tests through \
         `tools/agent-env.sh <ID> gpu -- ...`, which sets VK_ICD_FILENAMES to lavapipe, or set \
         TERRANE_GPU_TESTS=skip to skip them"
            .to_string()
    })
});

/// The one executor (one device) of this test process, or why there is none.
pub fn shared() -> Result<Arc<WgpuExecutor>, String> {
    EXEC.clone()
}

/// The shared executor. Without an adapter: `None` when `TERRANE_GPU_TESTS=skip` (the caller
/// returns and the test passes), otherwise a panic, so a missing adapter fails the test run.
pub fn device() -> Option<Arc<WgpuExecutor>> {
    device_with(GpuTests::from_env(), shared())
}

/// [`device`] with the mode and the lookup result given (testable without a device).
pub fn device_with(
    mode: GpuTests,
    found: Result<Arc<WgpuExecutor>, String>,
) -> Option<Arc<WgpuExecutor>> {
    match (found, mode) {
        (Ok(e), _) => Some(e),
        (Err(msg), GpuTests::Skip) => {
            eprintln!("GPU test skipped ({TESTS_ENV}=skip): {msg}");
            None
        }
        (Err(msg), GpuTests::Run) => panic!("GPU test failed: {msg}"),
    }
}

static SERIAL: Mutex<()> = Mutex::new(());

/// The process-wide GPU test lock. Hold it for the whole test.
pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

/// The serial lock and the shared device, in that order: the set-up of a GPU test. `None` when
/// the device is missing and GPU tests may be skipped (see [`device`]).
pub fn serial_device() -> Option<(MutexGuard<'static, ()>, Arc<WgpuExecutor>)> {
    let guard = serial();
    let device = device()?;
    Some((guard, device))
}

/// The cancel hook for the shared executor: stops the running job at its next strip
/// (`WgpuExecutor::cancel_current`), because `GpuExecutor::run` has no cancel flag yet (GP1a
/// contract change request 1).
pub fn cancel_hook(e: &Arc<WgpuExecutor>) -> Arc<dyn Fn() + Send + Sync> {
    let e = e.clone();
    Arc::new(move || e.cancel_current())
}

/// The value of `--test-threads` (`--test-threads=N` or `--test-threads N`) in an argument list.
pub fn test_threads_from_args<S: AsRef<str>>(args: &[S]) -> Option<usize> {
    let mut it = args.iter().map(|a| a.as_ref());
    while let Some(a) = it.next() {
        if let Some(v) = a.strip_prefix("--test-threads=") {
            return v.parse().ok();
        }
        if a == "--test-threads" {
            return it.next().and_then(|v| v.parse().ok());
        }
    }
    None
}

/// What is wrong with the environment of a GPU test run, given `LP_NUM_THREADS`,
/// `RUST_TEST_THREADS`, `VK_ICD_FILENAMES` and the process arguments. Empty when all is set.
pub fn env_problems_of<S: AsRef<str>>(
    lp_num_threads: Option<&str>,
    rust_test_threads: Option<&str>,
    vk_icd: Option<&str>,
    args: &[S],
) -> Vec<String> {
    let mut v = Vec::new();
    if lp_num_threads != Some(LP_THREADS) {
        v.push(format!(
            "LP_NUM_THREADS is {lp_num_threads:?}, GPU tests expect {LP_THREADS}"
        ));
    }
    let threads = test_threads_from_args(args).or_else(|| rust_test_threads?.parse().ok());
    if threads != Some(1) {
        v.push(format!(
            "test threads {threads:?}, GPU tests expect --test-threads=1 (they are serialised by \
             runner::serial anyway)"
        ));
    }
    if vk_icd.is_none_or(str::is_empty) {
        v.push(format!(
            "VK_ICD_FILENAMES is not set (lavapipe: {LAVAPIPE_ICD} on Debian, \
             {LAVAPIPE_ICD_FEDORA} on Fedora)"
        ));
    }
    v
}

/// [`env_problems_of`] for this process.
pub fn env_problems() -> Vec<String> {
    let args: Vec<String> = std::env::args().collect();
    env_problems_of(
        std::env::var("LP_NUM_THREADS").ok().as_deref(),
        std::env::var("RUST_TEST_THREADS").ok().as_deref(),
        std::env::var("VK_ICD_FILENAMES").ok().as_deref(),
        &args,
    )
}

/// Runs the shared WGSL hash self-test (`hash_selftest_source()`) on an executor's device and
/// checks it against `ops::hash::TEST_VECTORS`.
pub fn hash_selftest(e: &dyn GpuExecutor) -> Result<(), String> {
    let n = TEST_VECTORS.len() as u32;
    let mut out: Vec<u32> = Vec::new();
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        let b = gx.alloc(n, 1, 1)?;
        let p = gx.program(
            "testkit_gpu.hash_selftest",
            &[hash_selftest_source()],
            HASH_SELFTEST_ENTRY,
        )?;
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &[], [n, 1])?;
        let f = gx.readback(b, FieldKind::Scalar, Region::on_grid(1.0, 0, 0, n, 1))?;
        out = f.data().iter().map(|v| v.to_bits()).collect();
        Ok(())
    })
    .map_err(|e| format!("hash self-test job: {e}"))?;
    check_hash_selftest(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_mode() {
        assert_eq!(GpuTests::parse(None), GpuTests::Run);
        assert_eq!(GpuTests::parse(Some("skip")), GpuTests::Skip);
        assert_eq!(GpuTests::parse(Some(" SKIP ")), GpuTests::Skip);
        assert_eq!(GpuTests::parse(Some("run")), GpuTests::Run);
        assert_eq!(GpuTests::parse(Some("")), GpuTests::Run);
    }

    #[test]
    fn missing_device_skips_only_when_asked() {
        assert!(device_with(GpuTests::Skip, Err("none".into())).is_none());
        let r = std::panic::catch_unwind(|| device_with(GpuTests::Run, Err("none".into())));
        assert!(r.is_err(), "no adapter must fail the test");
    }

    #[test]
    fn test_threads_argument() {
        assert_eq!(
            test_threads_from_args(&["bin", "--test-threads=1"]),
            Some(1)
        );
        assert_eq!(
            test_threads_from_args(&["bin", "--test-threads", "3"]),
            Some(3)
        );
        assert_eq!(test_threads_from_args(&["bin", "--nocapture"]), None);
        assert_eq!(test_threads_from_args(&["bin", "--test-threads=x"]), None);
        let none: [&str; 0] = [];
        assert_eq!(test_threads_from_args(&none), None);
    }

    #[test]
    fn environment_problems() {
        let ok = env_problems_of(
            Some("2"),
            None,
            Some(LAVAPIPE_ICD),
            &["b", "--test-threads=1"],
        );
        assert!(ok.is_empty(), "{ok:?}");
        let ok = env_problems_of(Some("2"), Some("1"), Some(LAVAPIPE_ICD), &["b"]);
        assert!(ok.is_empty(), "{ok:?}");
        let bad = env_problems_of::<&str>(None, None, None, &[]);
        assert_eq!(bad.len(), 3, "{bad:?}");
        let bad = env_problems_of(Some("4"), Some("1"), Some(""), &["b"]);
        assert_eq!(bad.len(), 2, "{bad:?}");
    }

    #[test]
    fn serial_lock_is_reentrant_after_poison() {
        let r = std::thread::spawn(|| {
            let _g = serial();
            panic!("poison the lock");
        })
        .join();
        assert!(r.is_err());
        drop(serial());
    }

    #[test]
    fn constants() {
        assert_eq!(eval_threads(), Some(2));
        assert_eq!(LP_THREADS.parse::<u32>().ok(), Some(POOL_THREADS));
    }
}
