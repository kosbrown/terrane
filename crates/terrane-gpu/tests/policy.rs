//! GP2 definition of done: self-test, store, calibration and the measured cost model, on
//! lavapipe with the trial kernels. One process, one device. Run with `--test-threads=1`:
//!
//! `tools/agent-env.sh GP2 gpu -- cargo test -p terrane-gpu --test policy -- --test-threads=1 --nocapture`
//!
//! Nothing here is a speed measurement: lavapipe is a software adapter. Owner: GP2.

#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use terrane_core::ctx::{EvalCtx, LevelInfo, MemBackend, Quality};
use terrane_core::data::Data;
use terrane_core::eval::backend::{BackendSnapshot, CpuReason, JobSize, NodeQuery, run_node};
use terrane_core::eval::cost::MeasuredCost;
use terrane_core::eval::sched::CancelFlag;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::{CostModel, CostTable, KernelCost, StaticCost};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    AdapterKind, ComputePolicy, GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuJob,
    GpuKernel, GpuKernelSpec, GpuProg, GpuSetup, GpuStatus, SelfTest,
};
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_gpu::adapter::{AdapterChoice, AdapterSelector, NoAdapter, list_adapters, pick};
use terrane_gpu::calibrate::{self, CalibrateOptions};
use terrane_gpu::executor::{ExecutorOptions, WgpuExecutor};
use terrane_gpu::selftest::{self, Outcome};
use terrane_gpu::store::{AdapterKey, GpuStore};
use terrane_pack_trial::gpu::{NOISE_KERNEL, NOISE_KSPEC, attach_gpu};

/// The one executor (one device) of this test process. A software adapter is allowed, and it
/// is forced when one is visible: lavapipe also when a hardware adapter ranks first. Without a
/// software adapter (`VK_ICD_FILENAMES` set to a hardware driver) it is the best hardware one.
static EXEC: LazyLock<Option<Arc<WgpuExecutor>>> = LazyLock::new(|| {
    let pool = EvalPool::new("terrane-eval", 2, 0).ok().map(Arc::new);
    let choice = AdapterChoice::default().software_allowed();
    let choice = match list_adapters()
        .iter()
        .find(|a| a.kind == AdapterKind::Software)
    {
        Some(a) => choice.with_selector(AdapterSelector::Index(a.index)),
        None => choice,
    };
    WgpuExecutor::new(ExecutorOptions {
        choice,
        budget: Some(256 << 20),
        strip_rows: None,
        eval_pool: pool,
    })
    .map(Arc::new)
});
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

fn exec() -> Arc<WgpuExecutor> {
    EXEC.clone().expect(
        "no Vulkan adapter: run through tools/agent-env.sh GP2 gpu (sets VK_ICD_FILENAMES to lavapipe)",
    )
}

/// The executor on a software adapter (lavapipe), the precondition of the tests that check
/// software-only behaviour. [`EXEC`] uses lavapipe whenever it is visible. When it is not
/// (`VK_ICD_FILENAMES` set to a hardware driver), the test fails, as every GPU test of the
/// repository does, unless `TERRANE_GPU_TESTS=skip`: then `None` and the test is skipped with
/// a message.
fn software_exec(test: &str) -> Option<Arc<WgpuExecutor>> {
    let e = exec();
    if e.caps().is_software() {
        return Some(e);
    }
    let why = format!(
        "{test} needs a software adapter (lavapipe), but no software adapter is visible and \
         the executor runs on {} ({:?})",
        e.caps().adapter_name,
        e.caps().kind
    );
    let skip = std::env::var("TERRANE_GPU_TESTS").is_ok_and(|v| v.trim() == "skip");
    assert!(
        skip,
        "{why}; run it through tools/agent-env.sh <ID> gpu, or set TERRANE_GPU_TESTS=skip"
    );
    eprintln!("GPU test skipped (TERRANE_GPU_TESTS=skip): {why}");
    None
}

fn dyn_exec(e: &Arc<WgpuExecutor>) -> Arc<dyn GpuExecutor> {
    e.clone()
}

fn nodes() -> Registry {
    let mut r = Registry::new();
    terrane_pack_trial::register(&mut r);
    r
}

fn trial_kernels(nodes: &Registry) -> GpuRegistry {
    let mut k = GpuRegistry::for_nodes(nodes);
    attach_gpu(&mut k);
    assert_eq!(k.len(), 2, "{:?}", k.problems());
    k
}

// ---------------------------------------------------------------------------------------------
// An executor that reports other caps (another driver string, software not allowed)
// ---------------------------------------------------------------------------------------------

struct OtherCaps {
    inner: Arc<WgpuExecutor>,
    caps: GpuCaps,
}

impl GpuExecutor for OtherCaps {
    fn caps(&self) -> &GpuCaps {
        &self.caps
    }
    fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest {
        self.inner.selftest(type_id, kernel_version)
    }
    fn run(&self, reserve: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
        self.inner.run(reserve, job)
    }
    fn run_cancellable(
        &self,
        reserve: u64,
        cancel: &dyn CancelFlag,
        job: &mut GpuJob<'_>,
    ) -> Result<(), GpuError> {
        self.inner.run_cancellable(reserve, cancel, job)
    }
    fn shrink(&self, bytes: u64) {
        self.inner.shrink(bytes)
    }
    fn status(&self) -> GpuStatus {
        self.inner.status()
    }
}

// ---------------------------------------------------------------------------------------------
// The trial noise kernel with a planted wrong constant in its WGSL
// ---------------------------------------------------------------------------------------------

/// The WGSL line of `trial.noise` that scales the result; the planted bug scales by 1.01 more.
const SCALE_LINE: &str = "= v * u.scale;";
const WRONG_LINE: &str = "= v * u.scale * 1.01;";

/// A `GpuCtx` that swaps the scale line of every program it builds.
struct Planting<'a> {
    inner: &'a mut dyn GpuCtx,
    planted: u32,
}

impl GpuCtx for Planting<'_> {
    fn caps(&self) -> &GpuCaps {
        self.inner.caps()
    }
    fn upload(&mut self, f: &Field) -> Result<GpuBuf, GpuError> {
        self.inner.upload(f)
    }
    fn upload_raw(&mut self, words: &[u32]) -> Result<GpuBuf, GpuError> {
        self.inner.upload_raw(words)
    }
    fn alloc(&mut self, w: u32, h: u32, channels: u8) -> Result<GpuBuf, GpuError> {
        self.inner.alloc(w, h, channels)
    }
    fn program(
        &mut self,
        id: &'static str,
        wgsl: &[&'static str],
        entry: &'static str,
    ) -> Result<GpuProg, GpuError> {
        let mut pieces: Vec<&'static str> = Vec::with_capacity(wgsl.len());
        for p in wgsl {
            if p.contains(SCALE_LINE) {
                self.planted += 1;
                pieces.push(Box::leak(
                    p.replace(SCALE_LINE, WRONG_LINE).into_boxed_str(),
                ));
            } else {
                pieces.push(p);
            }
        }
        self.inner.program(id, &pieces, entry)
    }
    fn dispatch_rows(
        &mut self,
        p: GpuProg,
        binds: &[GpuBind],
        uniforms: &[u8],
        grid: [u32; 2],
    ) -> Result<(), GpuError> {
        self.inner.dispatch_rows(p, binds, uniforms, grid)
    }
    fn checkpoint(&mut self) -> Result<(), GpuError> {
        self.inner.checkpoint()
    }
    fn cpu(&mut self, f: &mut (dyn FnMut() + Send)) {
        self.inner.cpu(f)
    }
    fn readback(&mut self, b: GpuBuf, kind: FieldKind, core: Region) -> Result<Field, GpuError> {
        self.inner.readback(b, kind, core)
    }
}

/// Same node and version as `trial.noise`, kernel version 7 (so its self-test state is its own).
static WRONG_KSPEC: GpuKernelSpec = GpuKernelSpec {
    kernel_version: 7,
    ..NOISE_KSPEC
};

struct WrongNoise;

impl GpuKernel for WrongNoise {
    fn spec(&self) -> &'static GpuKernelSpec {
        &WRONG_KSPEC
    }
    fn supports(&self, p: &Params, q: Quality, l: LevelInfo, c: &GpuCaps) -> bool {
        NOISE_KERNEL.supports(p, q, l, c)
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let mut p = Planting {
            inner: gx,
            planted: 0,
        };
        NOISE_KERNEL.eval(ctx, &mut p)?;
        if p.planted == 0 {
            return Err(GpuError::Validation(
                "test: the scale line was not found".into(),
            ));
        }
        Ok(())
    }
}

static WRONG: WrongNoise = WrongNoise;

// ---------------------------------------------------------------------------------------------
// Self-test
// ---------------------------------------------------------------------------------------------

#[test]
fn trial_kernels_pass_the_selftest_and_the_result_is_stored() {
    let _g = serial();
    let e = exec();
    let nodes = nodes();
    let kernels = trial_kernels(&nodes);
    let dir = tempfile::tempdir().unwrap();
    let store = GpuStore::new(dir.path().join("terrane").join("gpu"));
    let rep = selftest::run(&dyn_exec(&e), &nodes, &kernels, Some(&store));
    for r in &rep.results {
        println!(
            "self-test {}@{}: {:?} (max {:.2e}, rms {:.2e} of the scale; {})",
            r.type_id, r.kernel_version, r.outcome, r.record.max_abs, r.record.rms, r.record.detail
        );
        assert_eq!(r.outcome, Outcome::Passed, "{r:?}");
        assert!(r.ran);
        assert_eq!(r.record.probe_px, selftest::PROBE_SIDE);
    }
    assert_eq!(rep.probes_run(), 2);
    assert!(rep.notices().is_empty());
    assert_eq!(rep.store_error, None);
    // stored under the adapter and driver key
    let key = AdapterKey::of(e.caps());
    assert!(store.path(&key).is_file());
    let rec = store.load(&key).unwrap();
    assert_eq!(rec.selftests.len(), 2);
    assert_eq!(
        rec.selftest("trial.noise", 1).map(|r| r.state),
        Some(SelfTest::Passed)
    );
    // the second start reuses the stored results: no probe runs
    let again = selftest::run(&dyn_exec(&e), &nodes, &kernels, Some(&store));
    assert_eq!(again.probes_run(), 0);
    assert!(again.results.iter().all(|r| r.outcome == Outcome::Passed));
    // applied to the executor, and loaded at start
    e.set_selftest("trial.blur", 1, SelfTest::Pending);
    assert_eq!(e.selftest("trial.blur", 1), SelfTest::Pending);
    assert_eq!(selftest::load_stored(&e, &kernels, &store).unwrap(), 2);
    assert_eq!(e.selftest("trial.blur", 1), SelfTest::Passed);
    e.set_selftest("trial.blur", 1, SelfTest::Pending);
    again.apply(&e);
    assert_eq!(e.selftest("trial.blur", 1), SelfTest::Passed);
}

#[test]
fn a_kernel_with_a_planted_wrong_constant_fails_and_is_not_chosen() {
    let _g = serial();
    let e = exec();
    let nodes = nodes();
    let mut kernels = GpuRegistry::for_nodes(&nodes);
    kernels.attach(&WRONG);
    assert_eq!(kernels.len(), 1, "{:?}", kernels.problems());
    let dir = tempfile::tempdir().unwrap();
    let store = GpuStore::new(dir.path());
    let rep = selftest::run(&dyn_exec(&e), &nodes, &kernels, Some(&store));
    let r = rep.get("trial.noise").unwrap();
    println!("planted constant: {:?}: {}", r.outcome, r.record.detail);
    assert_eq!(r.outcome, Outcome::Failed);
    assert_eq!(r.kernel_version, 7);
    assert!(r.record.max_abs > 1e-4, "{r:?}");
    assert!(
        r.record.detail.contains("`height` differs"),
        "{}",
        r.record.detail
    );
    let notices = rep.notices();
    assert_eq!(notices.len(), 1);
    println!("notice: {}", notices[0]);
    assert!(notices[0].contains("runs on the CPU"));
    // stored as failed: the next start does not run it again and keeps it off
    let key = AdapterKey::of(e.caps());
    assert_eq!(
        store
            .load(&key)
            .unwrap()
            .selftest("trial.noise", 7)
            .map(|r| r.state),
        Some(SelfTest::Failed)
    );
    assert_eq!(
        selftest::run(&dyn_exec(&e), &nodes, &kernels, Some(&store)).probes_run(),
        0
    );
    // not chosen: the plan says why, and the node runs on the CPU
    rep.apply(&e);
    assert_eq!(e.selftest("trial.noise", 7), SelfTest::Failed);
    let setup = GpuSetup::new(
        dyn_exec(&e),
        Arc::new(kernels),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    )
    .with_strict(true);
    let snap = BackendSnapshot::take(Some(&setup), JobSize::new(1024, 1024));
    let params = Params::defaults(terrane_pack_trial::noise::SPEC.params);
    let q = NodeQuery::eval(&terrane_pack_trial::noise::SPEC, &params, &["height"]);
    let d = snap.plan(&q);
    assert!(!d.is_gpu());
    assert_eq!(d.cpu_reason, Some(CpuReason::SelfTestFailed));
    let region = Region::on_grid(8.0, 3, 5, 64, 64);
    let mut b = MemBackend::new(&terrane_pack_trial::noise::SPEC, region).want(&["height"]);
    let rep = run_node(&snap, &q, &terrane_pack_trial::noise::TrialNoise, &mut b).unwrap();
    assert_eq!(rep.gpu_attempts, 0);
    assert!(matches!(b.output("height"), Some(Data::Field(_))));
    e.set_selftest("trial.noise", 7, SelfTest::Pending);
}

#[test]
fn a_changed_driver_string_runs_the_selftest_again() {
    let _g = serial();
    let e = exec();
    let nodes = nodes();
    let kernels = trial_kernels(&nodes);
    let dir = tempfile::tempdir().unwrap();
    let store = GpuStore::new(dir.path());
    let first = selftest::run(&dyn_exec(&e), &nodes, &kernels, Some(&store));
    assert_eq!(first.probes_run(), 2);
    assert_eq!(
        selftest::run(&dyn_exec(&e), &nodes, &kernels, Some(&store)).probes_run(),
        0
    );
    // the same device after a driver update
    let mut caps = e.caps().clone();
    caps.driver_info = format!("{} (updated)", caps.driver_info);
    let updated: Arc<dyn GpuExecutor> = Arc::new(OtherCaps {
        inner: e.clone(),
        caps: caps.clone(),
    });
    let rep = selftest::run(&updated, &nodes, &kernels, Some(&store));
    assert_eq!(rep.probes_run(), 2, "a new driver must be tested again");
    assert!(rep.results.iter().all(|r| r.outcome == Outcome::Passed));
    assert_ne!(rep.key, first.key);
    // both records exist, each under its own key
    assert_eq!(store.load(&first.key).unwrap().selftests.len(), 2);
    assert_eq!(store.load(&rep.key).unwrap().selftests.len(), 2);
    assert_ne!(store.path(&first.key), store.path(&rep.key));
    assert_eq!(
        selftest::run(&updated, &nodes, &kernels, Some(&store)).probes_run(),
        0
    );
}

#[test]
fn the_background_selftest_applies_its_results() {
    let _g = serial();
    let e = exec();
    let nodes = Arc::new(nodes());
    let kernels = Arc::new(trial_kernels(&nodes));
    let dir = tempfile::tempdir().unwrap();
    let store = GpuStore::new(dir.path());
    e.set_selftest("trial.noise", 1, SelfTest::Pending);
    e.set_selftest("trial.blur", 1, SelfTest::Pending);
    // before: the plan says the self-test has not run
    let setup = GpuSetup::new(
        dyn_exec(&e),
        kernels.clone(),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    );
    let params = Params::defaults(terrane_pack_trial::noise::SPEC.params);
    let q = NodeQuery::eval(&terrane_pack_trial::noise::SPEC, &params, &["height"]);
    let before = BackendSnapshot::take(Some(&setup), JobSize::new(1024, 1024));
    assert_eq!(before.plan(&q).cpu_reason, Some(CpuReason::SelfTestPending));
    let h = selftest::spawn_background(e.clone(), nodes, kernels, Some(store.clone())).unwrap();
    let rep = h.join().unwrap();
    assert_eq!(rep.probes_run(), 2);
    // the old snapshot is frozen; the next one (next edit or build) sees the result
    assert_eq!(before.plan(&q).cpu_reason, Some(CpuReason::SelfTestPending));
    let after = BackendSnapshot::take(Some(&setup), JobSize::new(1024, 1024));
    assert!(after.plan(&q).is_gpu());
    assert_eq!(e.selftest("trial.noise", 1), SelfTest::Passed);
}

// ---------------------------------------------------------------------------------------------
// Calibration
// ---------------------------------------------------------------------------------------------

#[test]
fn calibration_runs_on_lavapipe_round_trips_and_is_not_a_speed_measurement() {
    let _g = serial();
    let Some(e) =
        software_exec("calibration_runs_on_lavapipe_round_trips_and_is_not_a_speed_measurement")
    else {
        return;
    };
    let nodes = nodes();
    let kernels = trial_kernels(&nodes);
    let opts = CalibrateOptions {
        repeats: 1,
        ..CalibrateOptions::default()
    };
    let c = calibrate::calibrate(&dyn_exec(&e), &nodes, &kernels, &opts).unwrap();
    println!(
        "calibration on lavapipe (plumbing check, NOT a speed measurement):\n{}",
        c.summary()
    );
    assert!(c.software);
    assert!(!c.is_speed_measurement());
    assert!(
        c.summary()
            .starts_with("Software adapter: these numbers are not a speed measurement")
    );
    assert_eq!(c.strip_rows, 64, "software adapters keep the fixed 64 rows");
    assert_eq!(c.side, 1024);
    assert_eq!(c.kernels.len(), 2, "{:?}", c.notes);
    let t = &c.table;
    assert!(t.up_rate.is_finite() && t.up_rate > 0.0);
    assert!(t.down_rate.is_finite() && t.down_rate > 0.0);
    assert!(t.t_fixed_ns.is_finite() && t.t_fixed_ns > 0.0);
    for ks in [&NOISE_KSPEC, &terrane_pack_trial::gpu::BLUR_KSPEC] {
        let k = t.get(ks).unwrap();
        // never zero: a zero would make the GPU look infinitely fast
        assert!(k.gpu_ns_per_px.is_finite() && k.gpu_ns_per_px >= calibrate::MIN_GPU_NS_PER_PX);
        assert!(k.cpu_wall_ns_per_px.is_finite() && k.cpu_wall_ns_per_px > 0.0);
    }
    assert!(MeasuredCost::new(t.clone()).is_usable());
    assert!(c.is_usable());
    // stored with the self-test key; round trip
    let dir = tempfile::tempdir().unwrap();
    let store = GpuStore::new(dir.path());
    calibrate::store_calibration(&store, e.caps(), &c).unwrap();
    assert_eq!(
        calibrate::load_calibration(&store, e.caps()),
        Some(c.clone())
    );
    let text = std::fs::read_to_string(store.path(&AdapterKey::of(e.caps()))).unwrap();
    assert!(text.contains("\"software\": true"));
    // a strip height from a software calibration is never applied
    let rows = e.strip_rows();
    calibrate::apply_strip_rows(&e, &c);
    assert_eq!(e.strip_rows(), rows);
}

// ---------------------------------------------------------------------------------------------
// The measured cost model
// ---------------------------------------------------------------------------------------------

/// A made-up table of a mid-range discrete adapter: not a measurement.
fn synthetic_table() -> CostTable {
    let mut t = CostTable {
        up_rate: 5e9,
        down_rate: 5e9,
        t_fixed_ns: 1e6,
        ..CostTable::default()
    };
    t.set(
        &NOISE_KSPEC,
        KernelCost {
            gpu_ns_per_px: 0.05,
            cpu_wall_ns_per_px: 20.0,
        },
    );
    t
}

fn plan_noise(setup: &GpuSetup, side: u32) -> terrane_core::eval::backend::BackendDecision {
    let params = Params::defaults(terrane_pack_trial::noise::SPEC.params);
    let q = NodeQuery::eval(&terrane_pack_trial::noise::SPEC, &params, &["height"]);
    BackendSnapshot::take(Some(setup), JobSize::new(side, side)).plan(&q)
}

#[test]
fn measured_model_cpu_for_256_gpu_for_4096_for_every_thread_count() {
    use terrane_core::eval::backend::MockExecutor;
    let mock: Arc<dyn GpuExecutor> = Arc::new(MockExecutor::discrete());
    let mut kernels = GpuRegistry::with_specs([&terrane_pack_trial::noise::SPEC]);
    kernels.attach(&NOISE_KERNEL);
    let setup = GpuSetup::new(
        mock,
        Arc::new(kernels),
        ComputePolicy::Auto,
        Arc::new(MeasuredCost::new(synthetic_table())),
    );
    let mut answers = Vec::new();
    for threads in 1..=7u32 {
        let pool = EvalPool::new("terrane-eval", threads, 0).unwrap();
        let (small, large) = pool.install(|| (plan_noise(&setup, 256), plan_noise(&setup, 4096)));
        assert_eq!(small.cpu_reason, Some(CpuReason::Cost), "{threads} threads");
        assert!(large.is_gpu(), "{threads} threads: {large:?}");
        answers.push((small, large));
    }
    assert!(answers.windows(2).all(|w| w[0] == w[1]));
    // the static model would have picked the GPU for 256 px (trial min_px is 64)
    let stat = GpuSetup {
        cost: Arc::new(StaticCost),
        ..setup.clone()
    };
    assert!(plan_noise(&stat, 256).is_gpu());
    // the verdict text for the inspector
    let m = MeasuredCost::new(synthetic_table());
    let v = m.verdict(&NOISE_KSPEC, 256 * 256, 0, 256 * 256 * 4);
    assert!(v.to_string().starts_with("CPU: GPU about"), "{v}");
    assert!(!m.prefers_gpu(&NOISE_KSPEC, 256 * 256, 0, 256 * 256 * 4));
}

#[test]
fn auto_never_picks_a_software_adapter_unless_forced() {
    let _g = serial();
    // on this machine the only adapter is software: not picked without the switch
    let adapters = list_adapters();
    assert!(!adapters.is_empty());
    if adapters.iter().all(|a| a.kind == AdapterKind::Software) {
        assert_eq!(
            pick(&adapters, &AdapterChoice::default()),
            Err(NoAdapter::OnlySoftware)
        );
        assert!(
            WgpuExecutor::new(ExecutorOptions {
                choice: AdapterChoice::default(),
                ..ExecutorOptions::default()
            })
            .is_none()
        );
    }
    let Some(e) = software_exec("auto_never_picks_a_software_adapter_unless_forced") else {
        return;
    };
    assert!(e.caps().allow_software);
    e.set_selftest("trial.noise", 1, SelfTest::Passed);
    let mut kernels = GpuRegistry::with_specs([&terrane_pack_trial::noise::SPEC]);
    kernels.attach(&NOISE_KERNEL);
    let kernels = Arc::new(kernels);
    // a calibration that strongly favours the GPU, the self-test passed
    let cost: Arc<dyn CostModel> = Arc::new(MeasuredCost::new(synthetic_table()));
    let mut caps = e.caps().clone();
    caps.allow_software = false;
    let unforced: Arc<dyn GpuExecutor> = Arc::new(OtherCaps {
        inner: e.clone(),
        caps,
    });
    for policy in [ComputePolicy::Auto, ComputePolicy::GpuPreferred] {
        let s = GpuSetup::new(unforced.clone(), kernels.clone(), policy, cost.clone());
        let d = plan_noise(&s, 4096);
        assert_eq!(d.cpu_reason, Some(CpuReason::SoftwareAdapter), "{policy:?}");
    }
    // forced (--gpu-allow-software): Auto may use it
    let s = GpuSetup::new(dyn_exec(&e), kernels, ComputePolicy::Auto, cost);
    assert!(plan_noise(&s, 4096).is_gpu());
    assert_eq!(plan_noise(&s, 256).cpu_reason, Some(CpuReason::Cost));
}

#[test]
fn auto_after_benchmark_is_cpu_until_a_report_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    let store = GpuStore::new(dir.path());
    let caps = GpuCaps::portable("Test GPU", AdapterKind::Discrete);
    let key = AdapterKey::of(&caps);
    let rec = store.load(&key).unwrap();
    assert_eq!(
        ComputePolicy::after_benchmark(rec.has_bench_report()),
        ComputePolicy::CpuOnly
    );
    // a calibration alone is not a benchmark report
    let rec = store.update(&key, |r| r.bench_report = None).unwrap();
    assert!(!rec.has_bench_report());
    let rec = store
        .update(&key, |r| {
            r.bench_report = Some("terrane-gpu-report.json".into())
        })
        .unwrap();
    assert_eq!(
        ComputePolicy::after_benchmark(rec.has_bench_report()),
        ComputePolicy::Auto
    );
}

#[test]
fn install_gives_the_engine_the_stored_calibration() {
    let _g = serial();
    let e = exec();
    let noise = |cost: &Arc<dyn CostModel>, side: u64| {
        cost.prefers_gpu(&NOISE_KSPEC, side * side, 0, side * side * 4)
    };
    // no store: the static rule, no benchmark report
    let none = calibrate::install(&e, None);
    assert!(!none.is_measured() && none.calibration.is_none());
    assert!(none.note().contains("static"), "{}", none.note());
    assert!(!e.status().bench_report);
    // an empty store folder: the same
    let dir = tempfile::tempdir().unwrap();
    let store = GpuStore::new(dir.path());
    let empty = calibrate::install(&e, Some(&store));
    assert!(!empty.is_measured() && empty.store_error.is_none());
    // a stored calibration: the measured model (CPU at 256 px, GPU at 4096 px) reaches the engine
    let c = calibrate::Calibration {
        table: synthetic_table(),
        kernels: Vec::new(),
        strip_rows: 64,
        side: 1024,
        cpu_threads: 3,
        software: true,
        adapter_kind: e.caps().kind,
        notes: Vec::new(),
    };
    calibrate::store_calibration(&store, e.caps(), &c).unwrap();
    let inst = calibrate::install(&e, Some(&store));
    assert!(inst.is_measured(), "{inst:?}");
    assert_eq!(inst.calibration.as_ref(), Some(&c));
    assert!(inst.note().contains("measured"), "{}", inst.note());
    assert!(!noise(&inst.cost, 256), "measured: CPU at 256 px");
    assert!(noise(&inst.cost, 4096), "measured: GPU at 4096 px");
    assert!(noise(&none.cost, 256), "static: GPU at 256 px (min_px 64)");
    let setup = GpuSetup::new(
        dyn_exec(&e),
        Arc::new(trial_kernels(&nodes())),
        ComputePolicy::Auto,
        inst.cost.clone(),
    );
    assert!(
        !setup
            .cost
            .prefers_gpu(&NOISE_KSPEC, 256 * 256, 0, 256 * 256 * 4)
    );
    // a benchmark report is reported by the executor's status
    assert!(!inst.bench_report && !e.status().bench_report);
    store
        .update(&AdapterKey::of(e.caps()), |r| {
            r.bench_report = Some("terrane-gpu-report.json".into())
        })
        .unwrap();
    let inst = calibrate::install(&e, Some(&store));
    assert!(inst.bench_report && e.status().bench_report);
    // a benchmark of an older runtime: not used, and a note asks for a new one
    let path = store.path(&AdapterKey::of(e.caps()));
    let text = std::fs::read_to_string(&path).unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&text).unwrap();
    old.as_object_mut().unwrap().remove("bench_runtime");
    std::fs::write(&path, old.to_string()).unwrap();
    let inst = calibrate::install(&e, Some(&store));
    assert!(!inst.is_measured() && !inst.bench_report && inst.outdated_bench);
    assert!(inst.note().contains("benchmark again"), "{}", inst.note());
    let status = e.status();
    assert!(!status.bench_report && status.outdated_bench);
    // a bad file: reported, ignored, static rule
    std::fs::write(store.path(&AdapterKey::of(e.caps())), "{not json").unwrap();
    let bad = calibrate::install(&e, Some(&store));
    assert!(bad.store_error.is_some() && !bad.is_measured() && !bad.bench_report);
    assert!(!e.status().bench_report && !e.status().outdated_bench);
    assert!(noise(&bad.cost, 256));
}
