//! Calibration of the measured cost model (plan 2.10 "Backend choice", "Sliced dispatch").
//! Owner: GP2.
//!
//! Measures on the executor's device: the upload and readback rates, the fixed cost of one job,
//! the GPU time per pixel of every attached kernel at [`CALIB_SIDE`] px (transfers and the fixed
//! cost taken out) and the CPU wall time per pixel of its node at the same size, with the Auto
//! thread count (the Threads setting is never read). From the slowest kernel it picks the strip
//! height of `dispatch_rows` that makes one strip of a 2048 px wide grid take about
//! [`TARGET_STRIP_MS`] (20-50 ms); software adapters keep the fixed 64 rows.
//!
//! The result is a [`Calibration`] with a [`CostTable`], stored with the self-test under the
//! same adapter and driver key ([`crate::store`]). On a software adapter (lavapipe) it is
//! **not a speed measurement**: [`Calibration::is_speed_measurement`] is false and every text
//! says so. The numbers only prove the plumbing.

use crate::selftest::{ProbeRunError, probe_backends, probe_outputs, probe_region, run_gpu};
use crate::store::{AdapterKey, GpuStore, StoreError};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;
use terrane_core::eval::cost::MeasuredCost;
use terrane_core::eval::threads::{EvalPool, Role, auto_threads, available_cores};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::{CostModel, CostTable, KernelCost, StaticCost};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    AdapterKind, GpuBind, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuKernel,
};
use terrane_core::gpu::wgsl::{self, DEFAULT_STRIP_ROWS, WORKGROUP};
use terrane_core::node::Node;
use terrane_core::region::Region;
use terrane_core::registry::Registry;

/// Side of the kernel timing jobs in pixels (plan: "at 1024").
pub const CALIB_SIDE: u32 = 1024;
/// Target time of one strip in milliseconds (plan: about 20-50 ms).
pub const TARGET_STRIP_MS: f64 = 35.0;
/// Width of the reference grid for the strip height (a 2048 tile).
pub const STRIP_REF_WIDTH: u32 = 2048;
/// Strip height limits.
pub const MIN_STRIP_ROWS: u32 = 8;
pub const MAX_STRIP_ROWS: u32 = 1024;
/// Bytes of the transfer probes (16 MiB: one 2048 x 2048 f32 layer).
pub const TRANSFER_BYTES: u64 = 16 << 20;

/// Nanoseconds per second.
const NS_PER_S: f64 = 1e9;
/// Nanoseconds per millisecond.
const NS_PER_MS: f64 = 1e6;
/// Bytes per megabyte (rates in MB/s).
const BYTES_PER_MB: f64 = 1e6;
/// Floor of a measured transfer time in ns (1 us), so a rate is always finite and positive.
const MIN_TRANSFER_NS: f64 = 1e3;

/// Options of a calibration run.
#[derive(Clone, Debug, PartialEq)]
pub struct CalibrateOptions {
    /// Side of the kernel jobs.
    pub side: u32,
    /// Bytes of the transfer jobs.
    pub transfer_bytes: u64,
    /// Timed runs per measurement (the median is used), after one warm-up run.
    pub repeats: u32,
    /// Threads of the CPU timing: the Auto thread count of the app and of builds.
    pub cpu_threads: u32,
}

impl Default for CalibrateOptions {
    fn default() -> Self {
        Self {
            side: CALIB_SIDE,
            transfer_bytes: TRANSFER_BYTES,
            repeats: 3,
            cpu_threads: auto_threads(Role::AppPreview, available_cores()),
        }
    }
}

/// The times of one kernel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KernelTiming {
    /// `"<type_id>@<kernel_version>"`.
    pub key: String,
    /// Wall time of the GPU job (median), transfers included, in ms.
    pub gpu_job_ms: f64,
    /// Wall time of the CPU node (median) in ms.
    pub cpu_ms: f64,
    pub gpu_ns_per_px: f64,
    pub cpu_wall_ns_per_px: f64,
    /// Bytes uploaded and read back by the job (model inputs).
    pub up_bytes: u64,
    pub down_bytes: u64,
}

/// A stored calibration of one adapter and driver.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    /// The values the cost model reads.
    pub table: CostTable,
    pub kernels: Vec<KernelTiming>,
    /// Strip height for `dispatch_rows` on this adapter.
    pub strip_rows: u32,
    /// Side of the kernel jobs.
    pub side: u32,
    /// Threads of the CPU timing.
    pub cpu_threads: u32,
    /// Measured on a software adapter: not a speed measurement.
    pub software: bool,
    pub adapter_kind: AdapterKind,
    /// Kernels that could not be timed, and why.
    pub notes: Vec<String>,
}

impl Calibration {
    /// False on a software adapter: then the numbers prove the plumbing only.
    pub fn is_speed_measurement(&self) -> bool {
        !self.software
    }

    /// The measured cost model of this calibration.
    pub fn cost_model(&self) -> MeasuredCost {
        MeasuredCost::new(self.table.clone())
    }

    /// Short text for logs and `terrane gpu bench`.
    pub fn summary(&self) -> String {
        let mut s = String::new();
        if self.software {
            s.push_str(
                "Software adapter: these numbers are not a speed measurement (plumbing check only).\n",
            );
        }
        s.push_str(&format!(
            "upload {:.0} MB/s, readback {:.0} MB/s, fixed cost {:.2} ms per job, strip {} rows\n",
            self.table.up_rate / BYTES_PER_MB,
            self.table.down_rate / BYTES_PER_MB,
            self.table.t_fixed_ns / NS_PER_MS,
            self.strip_rows
        ));
        for k in &self.kernels {
            s.push_str(&format!(
                "{}: GPU {:.3} ns/px, CPU {:.3} ns/px ({} threads) at {} px\n",
                k.key, k.gpu_ns_per_px, k.cpu_wall_ns_per_px, self.cpu_threads, self.side
            ));
        }
        for n in &self.notes {
            s.push_str(n);
            s.push('\n');
        }
        s
    }
}

/// The strip height that makes one strip of a `width` px grid take about `target_ms`, from the
/// slowest kernel's GPU time per pixel. Software adapters and unusable numbers: 64 rows.
pub fn strip_rows_for(
    kind: AdapterKind,
    max_gpu_ns_per_px: f64,
    width: u32,
    target_ms: f64,
) -> u32 {
    if kind == AdapterKind::Software
        || !(max_gpu_ns_per_px.is_finite() && max_gpu_ns_per_px > 0.0)
        || width == 0
    {
        return DEFAULT_STRIP_ROWS;
    }
    let rows = target_ms * NS_PER_MS / (max_gpu_ns_per_px * f64::from(width));
    let rows = rows.clamp(f64::from(MIN_STRIP_ROWS), f64::from(MAX_STRIP_ROWS)) as u32;
    (rows / WORKGROUP * WORKGROUP).max(MIN_STRIP_ROWS)
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Writes 1.0 to every pixel: the dispatch of the fixed-cost and readback jobs.
const FILL_WGSL: &str = r#"
@group(0) @binding(2) var<storage, read_write> out_layer: array<f32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    out_layer[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = 1.0;
}
"#;

/// What a transfer job moves.
#[derive(Clone, Copy)]
enum TransferJob {
    /// Small alloc, one fill dispatch, small readback.
    Fixed,
    /// Upload `side^2` f32, then as `Fixed`.
    Upload(u32),
    /// Alloc and fill `side^2` f32, read all of it back.
    Readback(u32),
}

fn run_transfer(exec: &Arc<dyn GpuExecutor>, job: TransferJob) -> Result<f64, GpuError> {
    const SMALL: u32 = 8;
    let reserve = match job {
        TransferJob::Fixed => 4096,
        TransferJob::Upload(s) | TransferJob::Readback(s) => u64::from(s) * u64::from(s) * 8,
    };
    let upload = match job {
        TransferJob::Upload(s) => Some(Field::filled(
            FieldKind::Height,
            Region::on_grid(1.0, 0, 0, s, s),
            0.5,
        )),
        _ => None,
    };
    let mut f = |gx: &mut dyn GpuCtx| -> Result<(), GpuError> {
        if let Some(u) = &upload {
            let _ = gx.upload(u)?;
        }
        let side = match job {
            TransferJob::Readback(s) => s,
            _ => SMALL,
        };
        let b = gx.alloc(side, side, 1)?;
        let p = gx.program("gp2.fill", &[wgsl::COMMON, FILL_WGSL], "main")?;
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &[], [side, side])?;
        let r = gx.readback(b, FieldKind::Height, Region::on_grid(1.0, 0, 0, side, side))?;
        if r.data().first().copied() != Some(1.0) {
            return Err(GpuError::Validation("calibration fill did not run".into()));
        }
        Ok(())
    };
    let t = Instant::now();
    exec.run(reserve, &mut f)?;
    Ok(t.elapsed().as_secs_f64() * NS_PER_S)
}

fn timed(exec: &Arc<dyn GpuExecutor>, job: TransferJob, repeats: u32) -> Result<f64, GpuError> {
    run_transfer(exec, job)?; // warm-up: pipeline build
    let mut v = Vec::new();
    for _ in 0..repeats.max(1) {
        v.push(run_transfer(exec, job)?);
    }
    Ok(median(v))
}

/// Measure rates, fixed cost and every attached kernel. Kernels whose node is missing or whose
/// job fails are left out with a note (the cost model then uses the static rule for them).
pub fn calibrate(
    exec: &Arc<dyn GpuExecutor>,
    nodes: &Registry,
    kernels: &GpuRegistry,
    opts: &CalibrateOptions,
) -> Result<Calibration, GpuError> {
    let caps: GpuCaps = exec.caps().clone();
    let mut table = measure_transfers(exec, opts)?;
    let pool = EvalPool::new("terrane-calib", opts.cpu_threads.max(1), 0)
        .map_err(|e| GpuError::Validation(format!("calibration: no CPU pool: {e}")))?;
    let mut timings = Vec::new();
    let mut notes = Vec::new();
    let region = probe_region(opts.side);
    for k in kernels.iter() {
        let ks = k.spec();
        let key = CostTable::key(ks.type_id, ks.kernel_version);
        let Some(node) = nodes.get(ks.type_id) else {
            notes.push(format!("{key}: node not registered, not timed"));
            continue;
        };
        let node = node.as_ref();
        let wanted = probe_outputs(node, k);
        let (gpu_ns, cpu_ns) =
            match time_kernel(exec, &pool, node, k, region, &wanted, opts.repeats) {
                Ok(t) => t,
                Err(f) => {
                    notes.push(format!("{key}: not timed ({f})"));
                    continue;
                }
            };
        let field_inputs = node
            .spec()
            .inputs
            .iter()
            .filter(|i| i.kind.field_kind().is_some())
            .count() as u64;
        let layer = region.pixel_count() * 4;
        let (up, down) = (layer * field_inputs, layer * wanted.len() as u64);
        let tg = median(gpu_ns);
        let tc = median(cpu_ns);
        let kc = kernel_cost(tg, tc, up, down, &table, region.pixel_count() as f64);
        table.set(ks, kc);
        timings.push(KernelTiming {
            key,
            gpu_job_ms: tg / NS_PER_MS,
            cpu_ms: tc / NS_PER_MS,
            gpu_ns_per_px: kc.gpu_ns_per_px,
            cpu_wall_ns_per_px: kc.cpu_wall_ns_per_px,
            up_bytes: up,
            down_bytes: down,
        });
    }
    let slowest = timings
        .iter()
        .map(|t| t.gpu_ns_per_px)
        .fold(0.0f64, f64::max);
    Ok(Calibration {
        table,
        kernels: timings,
        strip_rows: strip_rows_for(caps.kind, slowest, STRIP_REF_WIDTH, TARGET_STRIP_MS),
        side: opts.side,
        cpu_threads: opts.cpu_threads.max(1),
        software: caps.is_software(),
        adapter_kind: caps.kind,
        notes,
    })
}

/// The cost table with the measured upload and readback rates and the fixed cost of one job
/// (no kernel entries yet).
fn measure_transfers(
    exec: &Arc<dyn GpuExecutor>,
    opts: &CalibrateOptions,
) -> Result<CostTable, GpuError> {
    let transfer_side = ((opts.transfer_bytes / 4) as f64).sqrt().max(64.0) as u32;
    let bytes = u64::from(transfer_side) * u64::from(transfer_side) * 4;
    let t_fixed = timed(exec, TransferJob::Fixed, opts.repeats)?;
    let t_up = timed(exec, TransferJob::Upload(transfer_side), opts.repeats)?;
    let t_down = timed(exec, TransferJob::Readback(transfer_side), opts.repeats)?;
    let up_rate = bytes as f64 / ((t_up - t_fixed).max(MIN_TRANSFER_NS) / NS_PER_S);
    let down_rate = bytes as f64 / ((t_down - t_fixed).max(MIN_TRANSFER_NS) / NS_PER_S);
    Ok(CostTable {
        up_rate,
        down_rate,
        t_fixed_ns: t_fixed,
        ..CostTable::default()
    })
}

/// The GPU job and CPU node wall times (ns) of `repeats` timed runs of one kernel on `region`,
/// after one warm-up run (pipeline build, caches). Errors: why the kernel could not be timed.
fn time_kernel(
    exec: &Arc<dyn GpuExecutor>,
    pool: &EvalPool,
    node: &dyn Node,
    kernel: &'static dyn GpuKernel,
    region: Region,
    wanted: &[&str],
    repeats: u32,
) -> Result<(Vec<f64>, Vec<f64>), String> {
    let mut gpu_ns = Vec::new();
    let mut cpu_ns = Vec::new();
    for i in 0..=repeats.max(1) {
        let (mut c, mut g) = probe_backends(node, region, wanted)?;
        let t = Instant::now();
        if let Err(e) = run_gpu(exec, kernel, node, &mut g, wanted.len()) {
            return Err(match e {
                ProbeRunError::Gpu(e) => format!("GPU error: {e}"),
                ProbeRunError::NotRun(s) => s,
            });
        }
        let tg = t.elapsed().as_secs_f64() * NS_PER_S;
        let t = Instant::now();
        if let Err(e) = pool.install(|| c.run(node)) {
            return Err(format!("CPU node failed: {e}"));
        }
        let tc = t.elapsed().as_secs_f64() * NS_PER_S;
        if i > 0 {
            // run 0 is the warm-up
            gpu_ns.push(tg);
            cpu_ns.push(tc);
        }
    }
    Ok((gpu_ns, cpu_ns))
}

/// The per-pixel costs of a kernel from its median GPU job time `tg` and CPU time `tc` (ns):
/// the fixed cost and the transfers of `up` and `down` bytes at the table's rates are taken out
/// of the GPU time.
fn kernel_cost(tg: f64, tc: f64, up: u64, down: u64, table: &CostTable, px: f64) -> KernelCost {
    let work = (tg
        - table.t_fixed_ns
        - up as f64 / table.up_rate * NS_PER_S
        - down as f64 / table.down_rate * NS_PER_S)
        .max(0.0);
    KernelCost {
        gpu_ns_per_px: work / px,
        cpu_wall_ns_per_px: tc / px,
    }
}

/// Store a calibration with the self-test of the same adapter and driver.
pub fn store_calibration(
    store: &GpuStore,
    caps: &GpuCaps,
    c: &Calibration,
) -> Result<(), StoreError> {
    store
        .update(&AdapterKey::of(caps), |r| r.calibration = Some(c.clone()))
        .map(|_| ())
}

/// The stored calibration of this adapter and driver, if any (a bad file counts as none).
pub fn load_calibration(store: &GpuStore, caps: &GpuCaps) -> Option<Calibration> {
    store.load(&AdapterKey::of(caps)).ok()?.calibration
}

/// The cost model for this adapter and driver: the measured model when a usable calibration is
/// stored, else the static `min_px` rule.
pub fn cost_model(store: Option<&GpuStore>, caps: &GpuCaps) -> Arc<dyn CostModel> {
    match store.and_then(|s| load_calibration(s, caps)) {
        Some(c) if c.cost_model().is_usable() => Arc::new(c.cost_model()),
        _ => Arc::new(StaticCost),
    }
}

/// What [`install`] put in place for an adapter and driver.
#[derive(Clone)]
pub struct Installed {
    /// The cost model the engine gets (`GpuSetup::new(.., cost)`): measured when a usable
    /// calibration is stored, else the static `min_px` rule.
    pub cost: Arc<dyn CostModel>,
    /// The stored calibration, if any (usable or not).
    pub calibration: Option<Calibration>,
    /// A benchmark report is stored ("Auto after benchmark" may use the GPU).
    pub bench_report: bool,
    /// The store could not be read (the static rule is used).
    pub store_error: Option<StoreError>,
}

impl Installed {
    /// True when the measured model is in use.
    pub fn is_measured(&self) -> bool {
        self.calibration
            .as_ref()
            .is_some_and(|c| c.cost_model().is_usable())
    }

    /// One log line: which cost model is in use and why.
    pub fn note(&self) -> String {
        match (&self.calibration, self.is_measured()) {
            (Some(c), true) if c.software => {
                "compute: cost model measured (software adapter: not a speed measurement)".into()
            }
            (Some(_), true) => "compute: cost model measured (stored calibration)".into(),
            (Some(_), false) => {
                "compute: cost model static (the stored calibration is not usable)".into()
            }
            (None, _) => "compute: cost model static (no calibration stored)".into(),
        }
    }
}

impl std::fmt::Debug for Installed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Installed")
            .field("measured", &self.is_measured())
            .field("bench_report", &self.bench_report)
            .field("store_error", &self.store_error)
            .finish()
    }
}

/// Install the stored calibration of the executor's adapter and driver, once at start (the app
/// and the CLI call it after opening the executor): returns the cost model for the engine, uses
/// the calibration's strip height (hardware only, [`apply_strip_rows`]) and records on the
/// executor whether a benchmark report is stored. Without a store, or with a bad file, the
/// static rule stays and nothing is changed.
pub fn install(exec: &crate::executor::WgpuExecutor, store: Option<&GpuStore>) -> Installed {
    let (rec, store_error) = match store {
        Some(s) => {
            let (r, e) = s.load_or_empty(&AdapterKey::of(exec.caps()));
            (Some(r), e)
        }
        None => (None, None),
    };
    let calibration = rec.as_ref().and_then(|r| r.calibration.clone());
    let bench_report = rec.as_ref().is_some_and(|r| r.has_bench_report());
    let cost: Arc<dyn CostModel> = match &calibration {
        Some(c) if c.cost_model().is_usable() => {
            apply_strip_rows(exec, c);
            Arc::new(c.cost_model())
        }
        _ => Arc::new(StaticCost),
    };
    exec.set_bench_report(bench_report);
    Installed {
        cost,
        calibration,
        bench_report,
        store_error,
    }
}

/// Use a calibration's strip height on the executor (hardware adapters only; software keeps 64).
pub fn apply_strip_rows(exec: &crate::executor::WgpuExecutor, c: &Calibration) {
    if !c.software && exec.caps().kind != AdapterKind::Software {
        exec.set_strip_rows(c.strip_rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_rows_analytic() {
        // 35 ms over 2048 px at 1 ns/px: 17,089 rows, clamped to 1024
        assert_eq!(strip_rows_for(AdapterKind::Discrete, 1.0, 2048, 35.0), 1024);
        // 100 ns/px: 170.9 -> 168 (multiple of 8)
        assert_eq!(
            strip_rows_for(AdapterKind::Discrete, 100.0, 2048, 35.0),
            168
        );
        // very slow: at least 8
        assert_eq!(strip_rows_for(AdapterKind::Integrated, 1e6, 2048, 35.0), 8);
        // software, zero, NaN: the fixed 64
        assert_eq!(strip_rows_for(AdapterKind::Software, 100.0, 2048, 35.0), 64);
        assert_eq!(strip_rows_for(AdapterKind::Discrete, 0.0, 2048, 35.0), 64);
        assert_eq!(
            strip_rows_for(AdapterKind::Discrete, f64::NAN, 2048, 35.0),
            64
        );
        // one strip of the chosen height takes 20-50 ms
        for ns in [20.0, 50.0, 100.0, 300.0, 1000.0] {
            let r = strip_rows_for(AdapterKind::Discrete, ns, 2048, TARGET_STRIP_MS);
            let ms = f64::from(r) * 2048.0 * ns / 1e6;
            assert!((20.0..=50.0).contains(&ms), "{ns} ns/px: {r} rows, {ms} ms");
        }
    }

    #[test]
    fn median_and_options() {
        assert_eq!(median(vec![3.0, 1.0, 2.0]), 2.0);
        assert!(median(Vec::new()).is_nan());
        let o = CalibrateOptions::default();
        assert_eq!(o.side, 1024);
        assert!(o.cpu_threads >= 1);
    }

    fn sample(software: bool) -> Calibration {
        let mut table = CostTable {
            up_rate: 3e9,
            down_rate: 2e9,
            t_fixed_ns: 2e5,
            ..CostTable::default()
        };
        let k = terrane_core::gpu::types::GpuKernelSpec::new("a.b", 1, 2);
        table.set(
            &k,
            KernelCost {
                gpu_ns_per_px: 0.123_456_789,
                cpu_wall_ns_per_px: 9.87,
            },
        );
        Calibration {
            table,
            kernels: vec![KernelTiming {
                key: "a.b@2".into(),
                gpu_job_ms: 1.5,
                cpu_ms: 10.25,
                gpu_ns_per_px: 0.123_456_789,
                cpu_wall_ns_per_px: 9.87,
                up_bytes: 0,
                down_bytes: 4 << 20,
            }],
            strip_rows: 64,
            side: 1024,
            cpu_threads: 3,
            software,
            adapter_kind: if software {
                AdapterKind::Software
            } else {
                AdapterKind::Discrete
            },
            notes: vec!["x.y@1: node not registered, not timed".into()],
        }
    }

    #[test]
    fn calibration_round_trips_through_the_store() {
        let d = tempfile::tempdir().expect("tmp");
        let s = GpuStore::new(d.path());
        let mut caps = GpuCaps::portable("Test GPU", AdapterKind::Discrete);
        caps.driver = "drv 1".into();
        assert_eq!(load_calibration(&s, &caps), None);
        let c = sample(false);
        store_calibration(&s, &caps, &c).expect("store");
        assert_eq!(load_calibration(&s, &caps), Some(c.clone()));
        // another driver has none
        caps.driver = "drv 2".into();
        assert_eq!(load_calibration(&s, &caps), None);
        assert!(c.is_speed_measurement());
        assert!(!c.summary().contains("not a speed measurement"));
        let sw = sample(true);
        assert!(!sw.is_speed_measurement());
        assert!(
            sw.summary()
                .starts_with("Software adapter: these numbers are not a speed")
        );
    }

    #[test]
    fn cost_model_is_static_without_a_calibration() {
        let d = tempfile::tempdir().expect("tmp");
        let s = GpuStore::new(d.path());
        let caps = GpuCaps::portable("Test GPU", AdapterKind::Discrete);
        let k = terrane_core::gpu::types::GpuKernelSpec::new("a.b", 1, 2);
        // static: min_px 1024 by default (filters)
        let m = cost_model(Some(&s), &caps);
        assert!(!m.prefers_gpu(&k, 512 * 512, 0, 1 << 20));
        assert!(m.prefers_gpu(&k, 1024 * 1024, 0, 0));
        let m = cost_model(None, &caps);
        assert!(m.prefers_gpu(&k, 1024 * 1024, 0, 0));
        store_calibration(&s, &caps, &sample(false)).expect("store");
        let m = cost_model(Some(&s), &caps);
        // 100 x 100: t_gpu = 0.2 ms + 1.2 us, t_cpu = 98.7 us -> CPU
        assert!(!m.prefers_gpu(&k, 100 * 100, 0, 0));
        // 512 x 512 with 1 MiB readback: t_gpu = 0.2 + 0.032 + 0.52 ms, t_cpu = 2.59 ms -> GPU
        assert!(m.prefers_gpu(&k, 512 * 512, 0, 1 << 20));
    }
}
