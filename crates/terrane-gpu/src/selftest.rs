//! The GPU self-test (plan 2.10 "Self-test"). Owner: GP2.
//!
//! At the first start on an adapter and driver version (and after a driver change), every
//! attached kernel runs a probe of [`PROBE_SIDE`] x [`PROBE_SIDE`] px on the real device. The
//! result is compared with the CPU node on the same region and inputs, at the kernel's
//! tolerance ([`GpuOutput::tol`] in the output's scale). The results are stored per adapter,
//! driver and kernel version ([`crate::store`]); a kernel that failed is off on that adapter, with
//! a notice. Until a kernel has passed, its node runs on the CPU.
//!
//! The self-test runs in the background after start ([`spawn_background`]); results go to the
//! executor ([`SelfTestReport::apply`]) and the engine reads them when it freezes the next
//! backend snapshot, so they take effect at the next edit or build, never inside a ladder.
//!
//! Probe inputs are made here: every field input of the node gets a deterministic field over the
//! region its input plan asks for (heights over the world height range, other kinds in 0..1).
//! A node with a required non-field input, a GPU error that may be passing (out of memory, lost
//! device, timeout, cancel) or a CPU node error gives [`Outcome::NotTested`]: nothing is stored,
//! the node stays on the CPU and the probe runs again at the next start.

use crate::store::{AdapterKey, AdapterRecord, GpuStore, SelfTestRecord, StoreError};
use std::sync::Arc;
use std::thread::JoinHandle;
use terrane_core::ctx::MemBackend;
use terrane_core::data::Data;
use terrane_core::eval::backend::{AttemptOutcome, attempt, reserve_bytes};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    ComputePolicy, GpuError, GpuExecutor, GpuKernel, GpuKernelSpec, GpuSetup, SelfTest,
};
use terrane_core::node::{Node, plan_inputs};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::Locality;
use terrane_core::world::WorldInfo;

/// Side of the self-test probe in pixels (plan: 256-512).
pub const PROBE_SIDE: u32 = 256;
/// Pixel size of the probe in metres.
pub const PROBE_PX: f64 = 8.0;
/// World pixel of the probe's corner: an odd offset inside the default world.
pub const PROBE_ORIGIN: [i64; 2] = [301, 517];
/// Seed of the probe.
pub const PROBE_SEED: u64 = 0x5e1f_7e57_0000_0001;

/// The result of one kernel's self-test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    /// No probe could be made or the run was inconclusive: nothing stored, CPU until next time.
    NotTested,
}

impl Outcome {
    /// The state the executor reports for this outcome.
    pub fn state(self) -> SelfTest {
        match self {
            Outcome::Passed => SelfTest::Passed,
            Outcome::Failed => SelfTest::Failed,
            Outcome::NotTested => SelfTest::Pending,
        }
    }
}

/// One kernel's self-test, fresh or from the store.
#[derive(Clone, Debug, PartialEq)]
pub struct KernelResult {
    pub type_id: String,
    pub kernel_version: u32,
    /// The node's label (for notices).
    pub label: String,
    pub outcome: Outcome,
    /// The stored form (also filled for `NotTested`, with the reason in `detail`).
    pub record: SelfTestRecord,
    /// True if the probe ran now; false if the result came from the store.
    pub ran: bool,
}

impl KernelResult {
    /// The result of a probe of kernel `ks` (node labelled `label`) that ran now.
    pub fn ran_now(
        ks: &GpuKernelSpec,
        label: String,
        outcome: Outcome,
        record: SelfTestRecord,
    ) -> Self {
        Self::new(ks, label, outcome, record, true)
    }

    /// The result of kernel `ks` (node labelled `label`) read from the store.
    pub fn from_store(
        ks: &GpuKernelSpec,
        label: String,
        outcome: Outcome,
        record: SelfTestRecord,
    ) -> Self {
        Self::new(ks, label, outcome, record, false)
    }

    fn new(
        ks: &GpuKernelSpec,
        label: String,
        outcome: Outcome,
        record: SelfTestRecord,
        ran: bool,
    ) -> Self {
        KernelResult {
            type_id: ks.type_id.to_string(),
            kernel_version: ks.kernel_version,
            label,
            outcome,
            record,
            ran,
        }
    }
}

/// The self-test of every attached kernel on one adapter and driver.
#[derive(Clone, Debug, PartialEq)]
pub struct SelfTestReport {
    pub key: AdapterKey,
    pub results: Vec<KernelResult>,
    /// A problem with the store (unreadable file, failed save). The results still apply.
    pub store_error: Option<String>,
}

impl SelfTestReport {
    /// Number of probes that ran now.
    pub fn probes_run(&self) -> usize {
        self.results.iter().filter(|r| r.ran).count()
    }

    /// The result of a kernel.
    pub fn get(&self, type_id: &str) -> Option<&KernelResult> {
        self.results.iter().find(|r| r.type_id == type_id)
    }

    /// One notice per kernel that failed (fresh or stored), in short simple sentences.
    pub fn notices(&self) -> Vec<String> {
        self.results
            .iter()
            .filter(|r| r.outcome == Outcome::Failed)
            .map(|r| {
                format!(
                    "{} runs on the CPU on {}: it failed the GPU self-test ({}).",
                    r.label, self.key.adapter_name, r.record.detail
                )
            })
            .collect()
    }

    /// Give every result to the executor (`NotTested` is `Pending`). The engine sees them at the
    /// next backend snapshot (next edit or build).
    pub fn apply(&self, exec: &crate::executor::WgpuExecutor) {
        for r in &self.results {
            exec.set_selftest(&r.type_id, r.kernel_version, r.outcome.state());
        }
    }
}

/// A deterministic value in 0..1 for a world pixel and channel (splitmix64 finaliser).
fn probe_value(ix: i64, iy: i64, ch: u32, salt: u32) -> f32 {
    let mut z = (ix as u64)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add((iy as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f))
        .wrapping_add(u64::from(ch) << 32 | u64::from(salt))
        .wrapping_add(PROBE_SEED);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

/// A probe input field: a smooth ramp plus a deterministic texture, heights over the middle of
/// the world height range, other kinds in 0..1.
pub fn probe_field(kind: FieldKind, region: Region, world: &WorldInfo, salt: u32) -> Field {
    let ch = kind.channels();
    let [x0, y0] = region.world_px();
    let (lo, hi) = world.height_range;
    let span = hi - lo;
    let mut data = Vec::with_capacity(region.pixel_count() as usize * ch as usize);
    for y in 0..region.h {
        for x in 0..region.w {
            let (ix, iy) = (x0 + i64::from(x), y0 + i64::from(y));
            let ramp = (x as f32 + y as f32) / (region.w + region.h).max(1) as f32;
            for c in 0..u32::from(ch) {
                let v = 0.7 * ramp + 0.3 * probe_value(ix, iy, c, salt);
                data.push(match kind {
                    FieldKind::Height => lo + span * (0.25 + 0.5 * v),
                    _ => v,
                });
            }
        }
    }
    Field::from_vec(kind, region, ch, &data).unwrap_or_else(|_| Field::new(kind, region))
}

/// The probe region of a given side.
pub fn probe_region(side: u32) -> Region {
    Region::on_grid(PROBE_PX, PROBE_ORIGIN[0], PROBE_ORIGIN[1], side, side)
}

/// A backend for `node` on `region` with probe inputs and the wanted outputs, or the reason why
/// no probe can be made. Deterministic: two calls give the same inputs.
pub fn probe_backend(
    node: &dyn Node,
    region: Region,
    wanted: &[&str],
) -> Result<MemBackend, String> {
    let spec = node.spec();
    let world = WorldInfo::default();
    let mut b = MemBackend::new(spec, region)
        .with_world(world.clone())
        .with_seed(PROBE_SEED)
        .want(wanted);
    let params = terrane_core::params::Params::defaults(spec.params);
    let reqs = plan_inputs(node, &params, region, &world);
    for (n, i) in spec.inputs.iter().enumerate() {
        let Some(kind) = i.kind.field_kind() else {
            if i.required {
                return Err(format!("input `{}` is not a field", i.id));
            }
            continue;
        };
        let r = reqs
            .iter()
            .find(|q| q.input == i.id)
            .map(|q| q.region)
            .unwrap_or(region);
        let f = probe_field(kind, r, &world, n as u32 + 1);
        b = b.input(i.id, Data::Field(Arc::new(f.clone())));
        // a node that fetches reads from the same field
        b = b.fetch_source(i.id, f).declare(i.id, r);
    }
    if matches!(spec.locality, Locality::Global { .. }) {
        b = b.global(probe_prepare(node, region, &world)?);
    }
    Ok(b)
}

/// Two backends with the same probe inputs: one for the CPU node, one for the GPU kernel.
pub fn probe_backends(
    node: &dyn Node,
    region: Region,
    wanted: &[&str],
) -> Result<(MemBackend, MemBackend), String> {
    Ok((
        probe_backend(node, region, wanted)?,
        probe_backend(node, region, wanted)?,
    ))
}

/// Pixel size ratio of the `prepare` grid of a Global node's probe to the probe's own.
pub const PROBE_PREPARE_RATIO: i64 = 4;

/// The `prepare` state of a Global node for a probe on `region`: `prepare` runs on inputs over
/// a grid [`PROBE_PREPARE_RATIO`] times coarser that covers the region with a margin, so the
/// probe is a refine level above S, where a Global kernel does its work (GP4b; at S its tile
/// phase is a sum with no GPU work and the probe would test nothing).
fn probe_prepare(
    node: &dyn Node,
    region: Region,
    world: &WorldInfo,
) -> Result<terrane_core::node::GlobalState, String> {
    let spec = node.spec();
    let c = PROBE_PREPARE_RATIO;
    let margin = 8;
    let [x0, y0] = region.world_px();
    let (x1, y1) = (x0 + i64::from(region.w), y0 + i64::from(region.h));
    let (cx0, cy0) = (x0.div_euclid(c) - margin, y0.div_euclid(c) - margin);
    let (cx1, cy1) = (
        (x1 + c - 1).div_euclid(c) + margin,
        (y1 + c - 1).div_euclid(c) + margin,
    );
    let coarse = Region::on_grid(
        region.px * c as f64,
        cx0,
        cy0,
        u32::try_from(cx1 - cx0).map_err(|e| e.to_string())?,
        u32::try_from(cy1 - cy0).map_err(|e| e.to_string())?,
    );
    let mut p = MemBackend::new(spec, coarse)
        .with_world(world.clone())
        .with_seed(PROBE_SEED);
    for (n, i) in spec.inputs.iter().enumerate() {
        if let Some(kind) = i.kind.field_kind() {
            let f = probe_field(kind, coarse, world, n as u32 + 1);
            p = p.input(i.id, Data::Field(Arc::new(f)));
        }
    }
    p.run_prepare(node)
        .map_err(|e| format!("prepare failed on the probe: {e}"))
}

fn record(outcome: Outcome, probe_px: u32, detail: String) -> SelfTestRecord {
    SelfTestRecord {
        state: outcome.state(),
        max_abs: 0.0,
        rms: 0.0,
        outliers: 0,
        probe_px,
        detail,
    }
}

/// A strict setup for probes: no fallback, the error is the result.
fn probe_setup(exec: &Arc<dyn GpuExecutor>) -> GpuSetup {
    GpuSetup::new(
        exec.clone(),
        Arc::new(GpuRegistry::new()),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    )
    .with_strict(true)
}

/// Why a probe run of a kernel on the device gave no outputs.
#[derive(Clone, Debug, PartialEq)]
pub enum ProbeRunError {
    /// The device or the kernel reported a GPU error (cancel included).
    Gpu(GpuError),
    /// The kernel did not run (it declined the job); the text says why.
    NotRun(String),
}

/// Run `kernel` once on the device for `backend` (strict). `Ok` when it set its outputs.
pub fn run_gpu(
    exec: &Arc<dyn GpuExecutor>,
    kernel: &dyn GpuKernel,
    node: &dyn Node,
    backend: &mut MemBackend,
    wanted: usize,
) -> Result<(), ProbeRunError> {
    let setup = probe_setup(exec);
    let reserve = reserve_bytes(node.spec(), kernel.spec(), backend_region(backend), wanted);
    match attempt(&setup, kernel, node.spec(), backend, reserve) {
        AttemptOutcome::Done => Ok(()),
        AttemptOutcome::Strict(e) => Err(ProbeRunError::Gpu(e)),
        AttemptOutcome::Cancelled => Err(ProbeRunError::Gpu(GpuError::Cancelled)),
        AttemptOutcome::Failed(n) => Err(ProbeRunError::NotRun(n.text)),
    }
}

fn backend_region(b: &MemBackend) -> Region {
    use terrane_core::ctx::CtxBackend;
    b.region()
}

/// The kernel outputs the node has (the outputs the probe compares).
pub fn probe_outputs(node: &dyn Node, kernel: &dyn GpuKernel) -> Vec<&'static str> {
    kernel
        .spec()
        .outputs
        .iter()
        .filter(|o| node.spec().outputs.iter().any(|n| n.id == o.id))
        .map(|o| o.id)
        .collect()
}

/// Run one kernel's probe now and compare it with the CPU node.
pub fn probe(
    exec: &Arc<dyn GpuExecutor>,
    node: &dyn Node,
    kernel: &'static dyn GpuKernel,
    side: u32,
) -> KernelResult {
    let ks = kernel.spec();
    let result = |outcome: Outcome, rec: SelfTestRecord| {
        KernelResult::ran_now(ks, node.spec().label.to_string(), outcome, rec)
    };
    let not_tested =
        |why: String| result(Outcome::NotTested, record(Outcome::NotTested, side, why));
    let failed = |why: String| result(Outcome::Failed, record(Outcome::Failed, side, why));
    let wanted = match precheck(exec, node, kernel) {
        Ok(w) => w,
        Err(why) => return not_tested(why),
    };
    let (mut cpu, mut gpu) = match probe_backends(node, probe_region(side), &wanted) {
        Ok(b) => b,
        Err(e) => return not_tested(format!("no probe input: {e}")),
    };
    if let Err(e) = cpu.run(node) {
        return not_tested(format!("the CPU node failed on the probe: {e}"));
    }
    let losses = exec.status().device_losses;
    let ran = run_gpu(exec, kernel, node, &mut gpu, wanted.len());
    // Whatever a probe gave while the device was lost says nothing about the kernel.
    if exec.status().device_losses != losses {
        return not_tested("the graphics device was lost, tried again later".into());
    }
    match ran {
        Ok(()) => {}
        Err(ProbeRunError::Gpu(
            e @ (GpuError::Validation(_) | GpuError::NonFinite | GpuError::Unsupported),
        )) => {
            return failed(format!("GPU error: {e}"));
        }
        Err(ProbeRunError::Gpu(e)) => {
            return not_tested(format!("GPU error, tried again later: {e}"));
        }
        Err(ProbeRunError::NotRun(text)) => return not_tested(text),
    }
    let rec = compare_outputs(ks, &wanted, &cpu, &gpu, side);
    let outcome = match rec.state {
        SelfTest::Failed => Outcome::Failed,
        _ => Outcome::Passed,
    };
    result(outcome, rec)
}

/// The checks before a probe: the kernel belongs to this node and version, has outputs the node
/// has, and supports the default parameters. Returns the outputs to compare, or why the kernel
/// is not tested.
fn precheck(
    exec: &Arc<dyn GpuExecutor>,
    node: &dyn Node,
    kernel: &'static dyn GpuKernel,
) -> Result<Vec<&'static str>, String> {
    let ks = kernel.spec();
    if node.spec().type_id != ks.type_id {
        return Err(format!(
            "node {} is not {}",
            node.spec().type_id,
            ks.type_id
        ));
    }
    if node.spec().impl_version != ks.for_impl_version {
        return Err("the kernel is stale (other node version)".into());
    }
    let wanted = probe_outputs(node, kernel);
    if wanted.is_empty() {
        return Err("the kernel has no output of the node".into());
    }
    let params = terrane_core::params::Params::defaults(node.spec().params);
    let caps = exec.caps().clone();
    // a kernel that panics in `supports` counts as not supporting the parameters
    let supported = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        kernel.supports(
            &params,
            Default::default(),
            terrane_core::ctx::LevelInfo::FINAL,
            &caps,
        )
    }))
    .unwrap_or(false);
    if !supported {
        return Err("the kernel does not support the default parameters".into());
    }
    Ok(wanted)
}

/// Compares the `wanted` outputs of the CPU and the GPU run at the kernel's tolerances. The
/// record is `Passed` when all are within tolerance, else `Failed` with the problems in `detail`.
fn compare_outputs(
    ks: &GpuKernelSpec,
    wanted: &[&str],
    cpu: &MemBackend,
    gpu: &MemBackend,
    side: u32,
) -> SelfTestRecord {
    let world = WorldInfo::default();
    let span = world.height_range.1 - world.height_range.0;
    let mut rec = record(Outcome::Passed, side, "within tolerance".into());
    let mut problems = Vec::new();
    for o in ks.outputs.iter().filter(|o| wanted.contains(&o.id)) {
        // a mask set (Thermal Erosion's `masks`) is compared by the kernel's own tests (GP4b)
        if let (Some(Data::Masks(_)), Some(Data::Masks(_))) = (cpu.output(o.id), gpu.output(o.id)) {
            continue;
        }
        let (Some(Data::Field(c)), Some(Data::Field(g))) = (cpu.output(o.id), gpu.output(o.id))
        else {
            problems.push(format!("output `{}` missing", o.id));
            continue;
        };
        if c.region != g.region || c.channels != g.channels {
            problems.push(format!("output `{}` has another size", o.id));
            continue;
        }
        let scale = o.scale.value(span).max(f32::MIN_POSITIVE);
        let t = o.tol.compare(c.data(), g.data(), scale);
        rec.max_abs = rec.max_abs.max(t.max_abs / scale);
        rec.rms = rec.rms.max(t.rms / scale);
        rec.outliers += t.outliers;
        if !t.pass {
            problems.push(format!(
                "`{}` differs: max {:.2e}, rms {:.2e} of the scale, {} outliers",
                o.id,
                t.max_abs / scale,
                t.rms / scale,
                t.outliers
            ));
        }
    }
    if !problems.is_empty() {
        rec.state = SelfTest::Failed;
        rec.detail = problems.join("; ");
    }
    rec
}

/// The self-test of every attached kernel: stored results are reused, missing ones are probed
/// now and stored. With `store == None` nothing is read or written (every kernel is probed).
pub fn run(
    exec: &Arc<dyn GpuExecutor>,
    nodes: &Registry,
    kernels: &GpuRegistry,
    store: Option<&GpuStore>,
) -> SelfTestReport {
    let key = AdapterKey::of(exec.caps());
    let (mut rec, mut store_error) = match store {
        Some(s) => {
            let (r, e) = s.load_or_empty(&key);
            (r, e.map(|e| e.to_string()))
        }
        None => (AdapterRecord::new(key.clone()), None),
    };
    let mut results = Vec::new();
    let mut changed = false;
    for k in kernels.iter() {
        let ks = k.spec();
        let label = nodes
            .spec(ks.type_id)
            .map(|s| s.label.to_string())
            .unwrap_or_else(|| ks.type_id.to_string());
        if let Some(r) = rec.selftest(ks.type_id, ks.kernel_version) {
            let outcome = match r.state {
                SelfTest::Passed => Outcome::Passed,
                SelfTest::Failed => Outcome::Failed,
                SelfTest::Pending => Outcome::NotTested,
            };
            results.push(KernelResult::from_store(ks, label, outcome, r.clone()));
            continue;
        }
        let res = match nodes.get(ks.type_id) {
            Some(node) => probe(exec, node.as_ref(), k, PROBE_SIDE),
            None => KernelResult::ran_now(
                ks,
                label,
                Outcome::NotTested,
                record(Outcome::NotTested, PROBE_SIDE, "node not registered".into()),
            ),
        };
        if res.outcome != Outcome::NotTested {
            rec.set_selftest(ks.type_id, ks.kernel_version, res.record.clone());
            changed = true;
        }
        results.push(res);
    }
    if changed && let Some(s) = store {
        let saved = s.update(&key, |r| {
            for (k, v) in &rec.selftests {
                r.selftests.insert(k.clone(), v.clone());
            }
        });
        if let Err(e) = saved {
            store_error = Some(e.to_string());
        }
    }
    SelfTestReport {
        key,
        results,
        store_error,
    }
}

/// Give the stored results of this adapter and driver to the executor at start (no probe runs).
/// Kernels without a stored result stay `Pending` (CPU) until the background self-test.
pub fn load_stored(
    exec: &crate::executor::WgpuExecutor,
    kernels: &GpuRegistry,
    store: &GpuStore,
) -> Result<usize, StoreError> {
    let rec = store.load(&AdapterKey::of(exec.caps()))?;
    let mut n = 0;
    for k in kernels.iter() {
        let ks = k.spec();
        if let Some(r) = rec.selftest(ks.type_id, ks.kernel_version) {
            exec.set_selftest(ks.type_id, ks.kernel_version, r.state);
            n += 1;
        }
    }
    Ok(n)
}

/// Run [`run`] on a background thread (`terrane-gpu-selftest`) and apply the results to the
/// executor when done. The probes go through the executor's lane lock, one job at a time, like
/// any other GPU job. Join the handle for the report (notices for the user).
pub fn spawn_background(
    exec: Arc<crate::executor::WgpuExecutor>,
    nodes: Arc<Registry>,
    kernels: Arc<GpuRegistry>,
    store: Option<GpuStore>,
) -> std::io::Result<JoinHandle<SelfTestReport>> {
    std::thread::Builder::new()
        .name("terrane-gpu-selftest".into())
        .spawn(move || {
            let dynexec: Arc<dyn GpuExecutor> = exec.clone();
            let report = run(&dynexec, &nodes, &kernels, store.as_ref());
            report.apply(&exec);
            report
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_field_is_deterministic_and_in_range() {
        let w = WorldInfo::default();
        let r = probe_region(16);
        let a = probe_field(FieldKind::Height, r, &w, 1);
        let b = probe_field(FieldKind::Height, r, &w, 1);
        assert_eq!(a, b);
        let (lo, hi) = w.height_range;
        assert!(a.data().iter().all(|v| *v >= lo && *v <= hi));
        let c = probe_field(FieldKind::Height, r, &w, 2);
        assert_ne!(a, c);
        let m = probe_field(FieldKind::Mask, r, &w, 1);
        assert!(m.data().iter().all(|v| (0.0..=1.0).contains(v)));
        assert_eq!(m.data().len(), 256);
        assert_eq!(probe_value(3, 4, 0, 1), probe_value(3, 4, 0, 1));
        assert_ne!(probe_value(3, 4, 0, 1), probe_value(4, 3, 0, 1));
    }

    #[test]
    fn outcome_states_and_region() {
        assert_eq!(Outcome::Passed.state(), SelfTest::Passed);
        assert_eq!(Outcome::Failed.state(), SelfTest::Failed);
        assert_eq!(Outcome::NotTested.state(), SelfTest::Pending);
        let r = probe_region(PROBE_SIDE);
        assert_eq!((r.w, r.h), (256, 256));
        assert_eq!(r.world_px(), PROBE_ORIGIN);
        assert!((256..=512).contains(&PROBE_SIDE));
    }
}
