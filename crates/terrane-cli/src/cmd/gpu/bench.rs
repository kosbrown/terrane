//! `terrane gpu bench`: the user's GPU benchmark (plan 2.10 "Self-test", "Backend choice",
//! "Sliced dispatch"; plan 5 "CLI").
//!
//! Steps, each on the adapter the choice picks:
//! 1. Self-test of every kernel, fresh ([`super::open::fresh_selftest`]); only kernels that
//!    pass are timed.
//! 2. Kernel table: GP2's `calibrate` of every passed kernel alone at each size (1K, 2K, 4K;
//!    `--quick` 1K), median of the timed runs after a warm-up. Timing kernels one by one tells
//!    which kernel made the longest single dispatch (the executor keeps a running maximum).
//! 3. Transfers: GP2's upload, readback and fixed-cost probes (a calibration with no kernel).
//!    With the 1K kernel timings they make the calibration that is stored.
//! 4. A small tiled build of the bench project (`tools/gpu-bench/bench.terrane`: Noise, Thermal
//!    Erosion, Blur, Occlusion, two RAW f32 outputs) with "GPU preferred" and on the CPU, with
//!    the cache bypassed; the files are compared value by value.
//! 5. Thread scaling of three CPU kernels (Noise, Blur, Thermal Erosion) at 1, 2, 4 and all
//!    threads on GP2's probe inputs.
//!
//! A step that fails becomes a note in the report; only "no usable GPU" and an unwritable
//! output folder fail the command (exit 1). On a hardware adapter the calibration and the
//! benchmark mark (the report's path) are stored for the adapter and driver; on a software
//! adapter neither is, and the report says so in its first line.

use super::BenchArgs;
use super::open::{OpenedGpu, fresh_selftest, open_gpu};
use super::report::{
    AdapterSummary, DISPATCH_LIMIT_MS, KernelRow, LongestDispatch, Machine, OutputDiff,
    REPORT_FORMAT, REPORT_JSON, REPORT_MD, REPORT_VERSION, Report, Scaling, ScalingRun,
    SelftestRow, SizeTiming, Stored, TiledBuild, Transfers, notice,
};
use crate::{CliError, Setup, registry};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use terrane_core::build::driver::{BuildOptions, BuildReport, run_build};
use terrane_core::build::plan::{BuildInput, BuildPlan};
use terrane_core::build::profile::BuildProfile;
use terrane_core::eval::budget::default_limit;
use terrane_core::eval::request::CancelToken;
use terrane_core::eval::threads::{EvalPool, available_cores};
use terrane_core::gpu::cost::{CostTable, StaticCost};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{ComputePolicy, GpuExecutor, GpuKernel, GpuSetup};
use terrane_core::graph::GraphSnapshot;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_gpu::calibrate::{
    CalibrateOptions, Calibration, STRIP_REF_WIDTH, TARGET_STRIP_MS, calibrate, strip_rows_for,
};
use terrane_gpu::selftest::{Outcome, probe_backend, probe_outputs, probe_region};
use terrane_gpu::store::{AdapterKey, GpuStore};

/// The bench project of step 4 (kept next to the smoke-test script).
const BENCH_PROJECT: &str = include_str!("../../../../../tools/gpu-bench/bench.terrane");
/// Kernel sizes of a full run (plan: "at 1K, 2K and 4K").
const FULL_SIDES: [u32; 3] = [1024, 2048, 4096];
/// Timed runs per measurement of a full run (the median counts; GP2's default).
const FULL_REPEATS: u32 = 3;
/// `--quick`: the stored calibration size only, one timed run.
const QUICK_SIDES: [u32; 1] = [terrane_gpu::calibrate::CALIB_SIDE];
const QUICK_REPEATS: u32 = 1;
/// Tiled build of a full run: 1024 px in 16 tiles of 256 px.
const FULL_BUILD: BuildSize = BuildSize {
    res: 1024,
    tile: 256,
};
/// Tiled build of a quick run: 256 px in 4 tiles of 128 px.
const QUICK_BUILD: BuildSize = BuildSize {
    res: 256,
    tile: 128,
};
/// Side of the thread-scaling jobs (full and quick) in pixels.
const FULL_SCALING_SIDE: u32 = 1024;
const QUICK_SCALING_SIDE: u32 = 512;
/// The CPU kernels of the thread-scaling step (plan: "three CPU kernels"): a source, a filter
/// and a simulation.
const SCALING_KERNELS: [&str; 3] = ["basic.noise", "basic.blur", "erosion.thermal_erosion"];
/// Thread counts of the scaling step below "all threads" (plan: 1, 2, 4 and all).
const SCALING_THREADS: [u32; 3] = [1, 2, 4];
/// Thread-name prefix of the scaling pools (plan 2.9: named threads only).
const SCALING_POOL_PREFIX: &str = "terrane-bench";
/// Name of the build folder inside `--out`; removed after the comparison.
const BUILD_DIR: &str = "terrane-gpu-bench-build";
/// Microseconds per millisecond, bytes per megabyte, nanoseconds per millisecond.
const US_PER_MS: f64 = 1e3;
const BYTES_PER_MB: f64 = 1e6;
const NS_PER_MS: f64 = 1e6;
/// Step name of the longest dispatch when the self-test made it.
const SELFTEST_STEP: &str = "self-test";

/// Pixels across the world and tile edge of the tiled build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BuildSize {
    res: u32,
    tile: u32,
}

/// What a run measures: full or `--quick`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchPlan {
    pub sides: Vec<u32>,
    pub repeats: u32,
    build: BuildSize,
    pub scaling_side: u32,
}

impl BenchPlan {
    /// The plan of a full run or of `--quick`.
    pub fn new(quick: bool) -> Self {
        if quick {
            Self {
                sides: QUICK_SIDES.to_vec(),
                repeats: QUICK_REPEATS,
                build: QUICK_BUILD,
                scaling_side: QUICK_SCALING_SIDE,
            }
        } else {
            Self {
                sides: FULL_SIDES.to_vec(),
                repeats: FULL_REPEATS,
                build: FULL_BUILD,
                scaling_side: FULL_SCALING_SIDE,
            }
        }
    }
}

/// Threads of the bench's evaluation pool: the thread count of GP2's CPU timing
/// ([`CalibrateOptions::cpu_threads`], the Auto count of the app and of builds). The kernels run
/// their CPU parts in this pool (`GpuCtx::cpu`). With more threads here than in the CPU timing,
/// a kernel with much host work (the droplets of Hydraulic Erosion, the coarse sweep of Light
/// Bake) looks faster than it is in the app, and "Auto after benchmark" can choose a kernel
/// that is not fast enough.
fn bench_threads() -> u32 {
    CalibrateOptions::default().cpu_threads
}

/// Runs `terrane gpu bench`; returns the summary for the terminal.
pub fn run(a: &BenchArgs) -> Result<String, CliError> {
    let started = SystemTime::now();
    let plan = BenchPlan::new(a.quick);
    let nodes = registry();
    let setup = Setup::cpu(&nodes, bench_threads())?;
    let gpu = open_gpu(&a.flags, &nodes, Some(setup.pool.clone()))?;
    std::fs::create_dir_all(&a.out).map_err(|e| {
        CliError::Failed(format!(
            "cannot create the report folder {}: {e}",
            a.out.display()
        ))
    })?;
    let out = std::fs::canonicalize(&a.out).unwrap_or_else(|_| a.out.clone());
    eprintln!(
        "terrane: gpu bench on {}",
        terrane_gpu::caps::summary_line(gpu.exec.caps())
    );
    let mut m = Measurements::default();
    measure(&gpu, &nodes, &setup, &plan, &out, &mut m);
    let calibration = m.calibration.clone();
    let mut report = assemble(&gpu, a.quick, started, m);
    let (json_path, md_path) = (out.join(REPORT_JSON), out.join(REPORT_MD));
    report.stored = planned_storage(&gpu, &report);
    write_report(&report, &json_path, &md_path)?;
    if report.stored.calibration
        && let Err(why) = store_results(&gpu, &report, calibration, &json_path)
    {
        report.stored = Stored {
            calibration: false,
            benchmark_mark: false,
            store_file: report.stored.store_file.clone(),
            reason: format!("Not stored: {why}."),
        };
        write_report(&report, &json_path, &md_path)?;
    }
    Ok(report.summary(&json_path, &md_path))
}

/// Everything the steps measured, before it becomes a [`Report`].
#[derive(Default)]
struct Measurements {
    selftest: Vec<SelftestRow>,
    kernels: Vec<KernelRow>,
    /// The calibration of the 1K timings with the transfer probe (what is stored).
    calibration: Option<Calibration>,
    longest: Option<LongestDispatch>,
    tiled_build: Option<TiledBuild>,
    scaling: Vec<Scaling>,
    notes: Vec<String>,
}

/// Steps 1 to 5 (see the module documentation).
fn measure(
    gpu: &OpenedGpu,
    nodes: &Arc<Registry>,
    setup: &Setup,
    plan: &BenchPlan,
    out: &Path,
    m: &mut Measurements,
) {
    eprintln!("terrane: gpu bench: self-test");
    let mut tracker = DispatchTracker::default();
    let st = fresh_selftest(gpu, nodes);
    tracker.update(gpu, SELFTEST_STEP, terrane_gpu::selftest::PROBE_SIDE);
    m.selftest = st.results.iter().map(SelftestRow::of).collect();
    let passed: Vec<&'static dyn GpuKernel> = gpu
        .kernels
        .iter()
        .filter(|k| {
            st.get(k.spec().type_id)
                .is_some_and(|r| r.outcome == Outcome::Passed)
        })
        .collect();
    time_kernels(gpu, nodes, plan, &passed, &mut tracker, m);
    eprintln!("terrane: gpu bench: tiled build on both backends");
    match tiled_build(gpu, setup, plan.build, &out.join(BUILD_DIR)) {
        Ok(b) => m.tiled_build = Some(b),
        Err(why) => m.notes.push(format!("tiled build not run: {why}")),
    }
    eprintln!("terrane: gpu bench: thread scaling");
    for type_id in SCALING_KERNELS {
        match thread_scaling(nodes, &gpu.kernels, type_id, plan) {
            Ok(s) => m.scaling.push(s),
            Err(why) => m
                .notes
                .push(format!("thread scaling of {type_id} not run: {why}")),
        }
    }
}

/// Steps 2 and 3: the kernel table, the longest dispatch and the calibration to store.
fn time_kernels(
    gpu: &OpenedGpu,
    nodes: &Registry,
    plan: &BenchPlan,
    passed: &[&'static dyn GpuKernel],
    tracker: &mut DispatchTracker,
    m: &mut Measurements,
) {
    let base = calibrate_one(
        gpu,
        nodes,
        None,
        terrane_gpu::calibrate::CALIB_SIDE,
        plan.repeats,
    );
    tracker.update(gpu, "transfer probe", terrane_gpu::calibrate::CALIB_SIDE);
    let mut at_calib_side = Vec::new();
    for &k in passed {
        let key = CostTable::key(k.spec().type_id, k.spec().kernel_version);
        let mut row = KernelRow {
            label: label_of(nodes, k.spec().type_id),
            key: key.clone(),
            sizes: Vec::new(),
        };
        for &side in &plan.sides {
            eprintln!("terrane: gpu bench: {key} at {side} px");
            match calibrate_one(gpu, nodes, Some(k), side, plan.repeats) {
                Ok(c) => {
                    tracker.update(gpu, &key, side);
                    row.sizes
                        .extend(c.kernels.iter().map(|t| size_timing(side, t)));
                    m.notes
                        .extend(c.notes.iter().map(|n| format!("{n} at {side} px")));
                    if side == terrane_gpu::calibrate::CALIB_SIDE {
                        at_calib_side.push(c);
                    }
                }
                Err(why) => m.notes.push(format!("{key} at {side} px not timed: {why}")),
            }
        }
        m.kernels.push(row);
    }
    match base {
        Ok(base) => m.calibration = Some(merge_calibrations(base, &at_calib_side)),
        Err(why) => m.notes.push(format!("transfer rates not measured: {why}")),
    }
    m.longest = tracker.longest.take();
}

/// GP2's calibration of one kernel (or of none: transfers only) at `side` px.
fn calibrate_one(
    gpu: &OpenedGpu,
    nodes: &Registry,
    kernel: Option<&'static dyn GpuKernel>,
    side: u32,
    repeats: u32,
) -> Result<Calibration, String> {
    let mut one = GpuRegistry::new();
    if let Some(k) = kernel {
        one.attach(k);
    }
    let opts = CalibrateOptions {
        side,
        repeats,
        ..CalibrateOptions::default()
    };
    calibrate(&gpu.dyn_exec(), nodes, &one, &opts).map_err(|e| e.to_string())
}

/// One size of a kernel row from GP2's timing.
fn size_timing(side: u32, t: &terrane_gpu::calibrate::KernelTiming) -> SizeTiming {
    SizeTiming {
        side,
        gpu_ns_per_px: t.gpu_ns_per_px,
        timer: t.timer,
        cpu_ns_per_px: t.cpu_wall_ns_per_px,
        gpu_job_ms: t.gpu_job_ms,
        cpu_ms: t.cpu_ms,
        gpu_speedup: t.cpu_ms / t.gpu_job_ms,
    }
}

/// The calibration to store: the transfer probe of `base` with every kernel timed alone at the
/// calibration size, and the strip height of the slowest kernel (GP2's rule).
pub fn merge_calibrations(mut base: Calibration, kernels: &[Calibration]) -> Calibration {
    for c in kernels {
        base.table
            .kernels
            .extend(c.table.kernels.iter().map(|(k, v)| (k.clone(), *v)));
        base.kernels.extend(c.kernels.iter().cloned());
        base.notes.extend(c.notes.iter().cloned());
    }
    let slowest = base
        .kernels
        .iter()
        .map(|t| t.gpu_ns_per_px)
        .fold(0.0f64, f64::max);
    base.strip_rows = strip_rows_for(base.adapter_kind, slowest, STRIP_REF_WIDTH, TARGET_STRIP_MS);
    base
}

/// Follows the executor's running maximum of single dispatch times and names the step that
/// raised it. It starts from zero, before the self-test, so the first step with any dispatch
/// always sets [`Self::longest`]; dispatches made while the GPU was opened count towards the
/// self-test step.
#[derive(Default)]
struct DispatchTracker {
    max_us: u64,
    longest: Option<LongestDispatch>,
}

impl DispatchTracker {
    /// After a step on `side` px of `kernel`: reads the executor's maximum.
    fn update(&mut self, gpu: &OpenedGpu, kernel: &str, side: u32) {
        self.observe(gpu.exec.stats().max_strip_us, kernel, side);
    }

    /// Records `now` (the running maximum in microseconds) if the step raised it.
    fn observe(&mut self, now: u64, kernel: &str, side: u32) {
        if now <= self.max_us {
            return;
        }
        self.max_us = now;
        let ms = now as f64 / US_PER_MS;
        self.longest = Some(LongestDispatch {
            ms,
            kernel: kernel.into(),
            side,
            over_limit: ms > DISPATCH_LIMIT_MS,
            limit_ms: DISPATCH_LIMIT_MS,
        });
    }
}

/// Step 4: the bench project built with "GPU preferred" and on the CPU into `dir`, compared.
fn tiled_build(
    gpu: &OpenedGpu,
    setup: &Setup,
    size: BuildSize,
    dir: &Path,
) -> Result<TiledBuild, String> {
    let project = Project::from_json_str(BENCH_PROJECT)
        .map_err(|e| format!("the bench project does not load: {e}"))?
        .project;
    let graph = GraphSnapshot::new(project.graph.clone(), 0);
    let profile = BuildProfile {
        tile: size.tile,
        bypass_cache: true,
        ..BuildProfile::new("GPU benchmark", size.res, size.res)
    };
    let preferred = GpuSetup::new(
        gpu.dyn_exec(),
        gpu.kernels.clone(),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    );
    let on_gpu = build_once(
        gpu,
        setup,
        &project,
        &graph,
        &profile,
        Some(preferred),
        &dir.join("gpu"),
    );
    let on_cpu = build_once(
        gpu,
        setup,
        &project,
        &graph,
        &profile,
        None,
        &dir.join("cpu"),
    );
    let result = match (on_gpu, on_cpu) {
        (Ok(g), Ok(c)) => compare_builds(&g, &c, &dir.join("gpu"), &dir.join("cpu"), size),
        (Err(e), _) | (_, Err(e)) => Err(e),
    };
    // the build files are only for the comparison
    let _ = std::fs::remove_dir_all(dir);
    result
}

/// One finished build: its report, its store tiles, the nodes its plan put on the GPU and the
/// GPU jobs it ran.
struct BuiltOnce {
    report: BuildReport,
    tiles: usize,
    gpu_nodes: Vec<String>,
    gpu_jobs: u64,
}

fn build_once(
    gpu: &OpenedGpu,
    setup: &Setup,
    project: &Project,
    graph: &GraphSnapshot,
    profile: &BuildProfile,
    compute: Option<GpuSetup>,
    out_dir: &Path,
) -> Result<BuiltOnce, String> {
    let plan = BuildPlan::new(&BuildInput {
        engine: setup.exec.engine(),
        graph,
        world: project.world.clone(),
        resources: project.resource_table(),
        profile,
        threads: setup.threads,
        compute,
        budget: default_limit(),
        variant: 0,
    })
    .map_err(|e| format!("the bench project cannot be planned: {e}"))?;
    let gpu_nodes = plan
        .backends()
        .into_iter()
        .filter(|(_, b)| b.starts_with("gpu"))
        .map(|(id, b)| {
            let label = project.graph.nodes.get(&id).and_then(|n| n.label.clone());
            format!("{}: {b}", label.unwrap_or_else(|| id.0.to_string()))
        })
        .collect();
    let opts = BuildOptions {
        out_dir: out_dir.to_path_buf(),
        ..BuildOptions::default()
    };
    let jobs_before = gpu.exec.stats().jobs_run;
    let report = run_build(&setup.exec, graph, &plan, &opts, &CancelToken::new())
        .map_err(|e| format!("the build failed: {e}"))?;
    Ok(BuiltOnce {
        report,
        tiles: plan.tiles.len(),
        gpu_nodes,
        gpu_jobs: gpu.exec.stats().jobs_run - jobs_before,
    })
}

/// Compares every file of the GPU build with the same file of the CPU build.
fn compare_builds(
    gpu: &BuiltOnce,
    cpu: &BuiltOnce,
    gpu_dir: &Path,
    cpu_dir: &Path,
    size: BuildSize,
) -> Result<TiledBuild, String> {
    let mut outputs = Vec::new();
    for f in &gpu.report.files {
        outputs.push(compare_raw(
            &gpu_dir.join(&f.rel),
            &cpu_dir.join(&f.rel),
            &f.rel,
        )?);
    }
    let largest_difference = outputs.iter().map(|o| o.max_rel).fold(0.0, f64::max);
    Ok(TiledBuild {
        res: size.res,
        tile: size.tile,
        tiles: gpu.tiles,
        cpu_s: cpu.report.elapsed.as_secs_f64(),
        gpu_s: gpu.report.elapsed.as_secs_f64(),
        gpu_nodes: gpu.gpu_nodes.clone(),
        gpu_jobs: gpu.gpu_jobs,
        fallbacks: gpu.report.fallbacks.len(),
        outputs,
        largest_difference,
    })
}

/// The difference of two RAW f32 files of the same output.
fn compare_raw(gpu: &Path, cpu: &Path, name: &str) -> Result<OutputDiff, String> {
    let read =
        |p: &Path| terrane_core::io::raw::read_raw(p).map_err(|e| format!("{}: {e}", p.display()));
    let (g, c) = (read(gpu)?, read(cpu)?);
    let (gv, cv) = (g.values(), c.values());
    if gv.len() != cv.len() {
        return Err(format!("{name}: the CPU and GPU files differ in size"));
    }
    let range = f64::from(c.sidecar.max - c.sidecar.min).abs();
    Ok(field_difference(name, &gv, &cv, range))
}

/// Largest and RMS difference of two equally long value lists; `max_rel` divides by `range`
/// (an empty or zero range leaves the absolute difference).
pub fn field_difference(name: &str, a: &[f32], b: &[f32], range: f64) -> OutputDiff {
    let (mut max_abs, mut sum_sq) = (0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        let d = (f64::from(*x) - f64::from(*y)).abs();
        max_abs = max_abs.max(d);
        sum_sq += d * d;
    }
    let rms = (sum_sq / a.len().max(1) as f64).sqrt();
    let scale = if range > 0.0 { range } else { 1.0 };
    OutputDiff {
        file: name.into(),
        max_abs,
        rms,
        range,
        max_rel: max_abs / scale,
    }
}

/// Step 5: one CPU kernel on GP2's probe inputs at 1, 2, 4 and all threads.
fn thread_scaling(
    nodes: &Registry,
    kernels: &GpuRegistry,
    type_id: &str,
    plan: &BenchPlan,
) -> Result<Scaling, String> {
    let node = nodes.get(type_id).ok_or("node not registered")?;
    let kernel = kernels.lookup(type_id).ok_or("no GPU kernel attached")?;
    let wanted = probe_outputs(node.as_ref(), kernel);
    let region = probe_region(plan.scaling_side);
    let mut runs = Vec::new();
    for threads in thread_counts(available_cores()) {
        let pool = EvalPool::new(SCALING_POOL_PREFIX, threads, 0).map_err(|e| e.to_string())?;
        let mut times = Vec::new();
        // run 0 warms caches and the pool up
        for run in 0..=plan.repeats {
            let mut backend = probe_backend(node.as_ref(), region, &wanted)?;
            let t0 = Instant::now();
            pool.install(|| backend.run(node.as_ref()))
                .map_err(|e| format!("the node failed: {e}"))?;
            if run > 0 {
                times.push(t0.elapsed().as_secs_f64() * 1e3);
            }
        }
        runs.push((threads, median(times)));
    }
    Ok(Scaling {
        key: CostTable::key(type_id, kernel.spec().kernel_version),
        label: label_of(nodes, type_id),
        side: plan.scaling_side,
        runs: scaling_runs(&runs),
    })
}

/// 1, 2, 4 (those below the core count) and all cores.
pub fn thread_counts(cores: u32) -> Vec<u32> {
    let mut v: Vec<u32> = SCALING_THREADS.into_iter().filter(|&t| t < cores).collect();
    v.push(cores.max(1));
    v
}

/// The runs with their speed-up over the first (1 thread).
fn scaling_runs(times: &[(u32, f64)]) -> Vec<ScalingRun> {
    let one = times.first().map_or(f64::NAN, |&(_, ms)| ms);
    times
        .iter()
        .map(|&(threads, ms)| ScalingRun {
            threads,
            ms,
            speedup: one / ms,
        })
        .collect()
}

/// The median of `v` (NaN when empty).
pub fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn label_of(nodes: &Registry, type_id: &str) -> String {
    nodes
        .spec(type_id)
        .map_or_else(|| type_id.to_string(), |s| s.label.to_string())
}

/// The report of the measurements (storage still to be decided).
fn assemble(gpu: &OpenedGpu, quick: bool, started: SystemTime, m: Measurements) -> Report {
    let caps = gpu.exec.caps().clone();
    let software = caps.is_software();
    let transfers = m.calibration.as_ref().map(|c| Transfers {
        upload_mb_s: c.table.up_rate / BYTES_PER_MB,
        readback_mb_s: c.table.down_rate / BYTES_PER_MB,
        fixed_job_ms: c.table.t_fixed_ns / NS_PER_MS,
    });
    let mut notes = m.notes;
    if m.kernels.is_empty() {
        notes.push("no kernel passed its self-test; nothing was timed".into());
    }
    Report {
        notice: notice(&caps.adapter_name, caps.kind, &caps.driver),
        format: REPORT_FORMAT.into(),
        version: REPORT_VERSION,
        speed_measurement: !software,
        terrane_version: env!("CARGO_PKG_VERSION").into(),
        created_unix_s: started
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        quick,
        machine: Machine {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            cores: available_cores(),
            cpu_threads: m
                .calibration
                .as_ref()
                .map_or(CalibrateOptions::default().cpu_threads, |c| c.cpu_threads),
        },
        adapter: AdapterSummary {
            name: caps.adapter_name.clone(),
            kind: caps.kind,
            software,
            vendor: caps.vendor,
            device: caps.device,
            driver: caps.driver.clone(),
            driver_info: caps.driver_info.clone(),
            store_id: AdapterKey::of(&caps).id(),
        },
        heaps: super::open::heaps_text(&gpu.exec.device().heap().describe()),
        budget_bytes: gpu.exec.budget().limit(),
        selftest: m.selftest,
        transfers,
        kernels: m.kernels,
        longest_dispatch: m.longest,
        tiled_build: m.tiled_build,
        thread_scaling: m.scaling,
        stored: Stored {
            calibration: false,
            benchmark_mark: false,
            store_file: None,
            reason: String::new(),
        },
        notes,
        caps,
    }
}

/// A path for the report. People send the report to others, so the home folder, which has the
/// name of the user, is `~`.
fn without_home(path: &Path, home: Option<PathBuf>) -> String {
    let short = home
        .filter(|h| h.components().count() > 1)
        .and_then(|h| path.strip_prefix(h).ok());
    short.map_or_else(
        || path.display().to_string(),
        |rest| Path::new("~").join(rest).display().to_string(),
    )
}

/// What will be stored: nothing on a software adapter, without a store folder, or without a
/// calibration; else the calibration and the benchmark mark.
fn planned_storage(gpu: &OpenedGpu, r: &Report) -> Stored {
    let file = gpu
        .store
        .as_ref()
        .map(|s| without_home(&s.path(&AdapterKey::of(&r.caps)), std::env::home_dir()));
    let (store, reason) = match (&gpu.store, r.adapter.software, r.transfers.is_some()) {
        (_, true, _) => (
            false,
            "Not stored: a software adapter is not a speed measurement, so \
            \"Auto after benchmark\" stays on the CPU."
                .to_string(),
        ),
        (None, _, _) => (
            false,
            "Not stored: no GPU cache folder (set HOME or TERRANE_GPU_STORE).".to_string(),
        ),
        (_, _, false) => (
            false,
            "Not stored: the calibration could not be measured.".to_string(),
        ),
        (Some(_), false, true) => (
            true,
            format!(
                "The calibration and the benchmark mark are stored in {}; \"Auto after \
                 benchmark\" may now use this GPU.",
                file.as_deref().unwrap_or_default()
            ),
        ),
    };
    Stored {
        calibration: store,
        benchmark_mark: store,
        store_file: file,
        reason,
    }
}

fn write_report(r: &Report, json_path: &Path, md_path: &Path) -> Result<(), CliError> {
    r.write(json_path, md_path).map_err(|e| {
        CliError::Failed(format!(
            "cannot write the report {}: {e}",
            json_path.display()
        ))
    })
}

/// Stores the calibration and the benchmark mark (the report's path) for the adapter and driver.
fn store_results(
    gpu: &OpenedGpu,
    r: &Report,
    calibration: Option<Calibration>,
    json_path: &Path,
) -> Result<(), String> {
    let store: &GpuStore = gpu.store.as_ref().ok_or("no GPU cache folder")?;
    let calibration = calibration.ok_or("no calibration was measured")?;
    let mark = json_path.display().to_string();
    store
        .update(&AdapterKey::of(&r.caps), |rec| {
            rec.calibration = Some(calibration);
            rec.bench_report = Some(mark);
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::gpu::cost::KernelCost;
    use terrane_core::gpu::types::{AdapterKind, GpuKernelSpec};
    use terrane_gpu::calibrate::{GpuTimer, KernelTiming};

    #[test]
    fn the_report_does_not_show_the_home_folder() {
        let at = |p: &str, home: &str| without_home(Path::new(p), Some(PathBuf::from(home)));
        assert_eq!(at("/home/x/.cache/a.json", "/home/x"), "~/.cache/a.json");
        assert_eq!(at("/data/a.json", "/home/x"), "/data/a.json");
        assert_eq!(at("/data/a.json", "/"), "/data/a.json");
        assert_eq!(without_home(Path::new("/a"), None), "/a");
    }

    #[test]
    fn host_work_and_cpu_timing_use_the_same_thread_count() {
        let setup = Setup::cpu(&registry(), bench_threads()).unwrap();
        assert_eq!(setup.threads, CalibrateOptions::default().cpu_threads);
        assert_eq!(
            setup.pool.threads(),
            CalibrateOptions::default().cpu_threads
        );
        assert!(bench_threads() >= 1);
    }

    #[test]
    fn the_first_step_with_a_dispatch_sets_the_longest() {
        let mut t = DispatchTracker::default();
        t.observe(0, SELFTEST_STEP, 256);
        assert!(t.longest.is_none());
        t.observe(40_000, SELFTEST_STEP, 256);
        let d = t.longest.clone().unwrap();
        assert_eq!(
            (d.kernel.as_str(), d.side, d.ms),
            (SELFTEST_STEP, 256, 40.0)
        );
        assert!(!d.over_limit);
    }

    #[test]
    fn a_step_that_does_not_raise_the_maximum_keeps_the_earlier_step() {
        let mut t = DispatchTracker::default();
        t.observe(90_000, SELFTEST_STEP, 256);
        t.observe(90_000, "basic.noise@1", 1024);
        assert_eq!(t.longest.as_ref().unwrap().kernel, SELFTEST_STEP);
        t.observe(120_000, "basic.blur@1", 1024);
        let d = t.longest.unwrap();
        assert_eq!(
            (d.kernel.as_str(), d.side, d.ms),
            ("basic.blur@1", 1024, 120.0)
        );
    }

    #[test]
    fn thread_counts_are_1_2_4_and_all_cores() {
        assert_eq!(thread_counts(4), [1, 2, 4]);
        assert_eq!(thread_counts(16), [1, 2, 4, 16]);
        assert_eq!(thread_counts(3), [1, 2, 3]);
        assert_eq!(thread_counts(1), [1]);
        assert_eq!(thread_counts(0), [1]);
    }

    #[test]
    fn median_of_odd_even_and_empty_lists() {
        assert_eq!(median(vec![3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(vec![4.0, 1.0, 2.0, 3.0]), 2.5);
        assert!(median(Vec::new()).is_nan());
    }

    #[test]
    fn scaling_speedup_is_relative_to_one_thread() {
        let runs = scaling_runs(&[(1, 100.0), (2, 50.0), (4, 40.0)]);
        let speedups: Vec<f64> = runs.iter().map(|r| r.speedup).collect();
        assert_eq!(speedups, [1.0, 2.0, 2.5]);
    }

    #[test]
    fn field_difference_is_relative_to_the_range() {
        let d = field_difference("h.r32", &[0.0, 1.0, 2.0], &[0.0, 1.5, 2.0], 100.0);
        assert_eq!(d.max_abs, 0.5);
        assert_eq!(d.max_rel, 0.005);
        assert!((d.rms - (0.25f64 / 3.0).sqrt()).abs() < 1e-12);
        // no range: the absolute difference
        assert_eq!(field_difference("m", &[1.0], &[0.0], 0.0).max_rel, 1.0);
        assert_eq!(field_difference("e", &[], &[], 1.0).rms, 0.0);
    }

    fn calibration(kernel: Option<(&'static str, f64)>) -> Calibration {
        let mut c = Calibration {
            table: CostTable {
                up_rate: 1e9,
                down_rate: 5e8,
                t_fixed_ns: 1e5,
                ..CostTable::default()
            },
            kernels: Vec::new(),
            strip_rows: 64,
            side: 1024,
            cpu_threads: 3,
            software: false,
            adapter_kind: AdapterKind::Discrete,
            notes: Vec::new(),
        };
        if let Some((type_id, gpu_ns)) = kernel {
            let spec = GpuKernelSpec::new(type_id, 1, 1);
            let cost = KernelCost {
                gpu_ns_per_px: gpu_ns,
                cpu_wall_ns_per_px: 10.0,
            };
            c.table.set(&spec, cost);
            c.kernels.push(KernelTiming {
                key: CostTable::key(type_id, 1),
                gpu_job_ms: 1.0,
                cpu_ms: 10.0,
                gpu_ns_per_px: gpu_ns,
                cpu_wall_ns_per_px: 10.0,
                up_bytes: 0,
                down_bytes: 0,
                timer: GpuTimer::Work,
            });
        }
        c
    }

    #[test]
    fn merged_calibration_keeps_the_transfers_and_every_kernel() {
        let merged = merge_calibrations(
            calibration(None),
            &[
                calibration(Some(("a.b", 100.0))),
                calibration(Some(("c.d", 1.0))),
            ],
        );
        assert_eq!(merged.table.up_rate, 1e9);
        assert_eq!(merged.table.kernels.len(), 2);
        assert_eq!(merged.kernels.len(), 2);
        // the slowest kernel (100 ns/px) sets the strip height, GP2's rule
        assert_eq!(
            merged.strip_rows,
            strip_rows_for(
                AdapterKind::Discrete,
                100.0,
                STRIP_REF_WIDTH,
                TARGET_STRIP_MS
            )
        );
        assert!(merged.cost_model().is_usable());
    }

    #[test]
    fn plans_of_full_and_quick_runs() {
        let full = BenchPlan::new(false);
        assert_eq!(full.sides, [1024, 2048, 4096]);
        assert_eq!(full.repeats, 3);
        let quick = BenchPlan::new(true);
        assert_eq!(quick.sides, [1024]);
        assert!(
            quick.build.res < full.build.res && quick.build.res.is_multiple_of(quick.build.tile)
        );
    }

    #[test]
    fn bench_project_loads_with_kernel_nodes_and_two_raw_outputs() {
        let reg = registry();
        let p = Project::from_json_str(BENCH_PROJECT).unwrap().project;
        let types: Vec<&str> = p.graph.nodes.values().map(|n| n.type_id.as_str()).collect();
        for t in [
            "basic.noise",
            "erosion.thermal_erosion",
            "basic.blur",
            "datamaps.occlusion",
        ] {
            assert!(types.contains(&t), "missing {t}");
            assert!(reg.get(t).is_some(), "{t} not registered");
        }
        assert_eq!(types.iter().filter(|t| **t == "basic.output").count(), 2);
        for t in SCALING_KERNELS {
            assert!(reg.get(t).is_some(), "{t} not registered");
        }
    }
}
