//! Forced failures on a real Vulkan device (lavapipe here), checked through the engine's
//! reference flow `run_node`: a bad shader, a buffer over the limits, a non-finite output and a
//! simulated device loss. Non-strict: the attempt is discarded, one notice, the kernel is off
//! for the session, the node is computed on the CPU (same bits as the CPU node). Strict: the
//! GPU error is the result. Run with `--test-threads=1` (one GPU test at a time):
//!
//! `tools/agent-env.sh VGPU gpu -- cargo test -p terrane-gpu --test faults -- --test-threads=1`
//!
//! Written by the M0 GPU verifier.

#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use terrane_core::ctx::{EvalCtx, MemBackend};
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::backend::{BackendSnapshot, JobSize, NodeQuery, RunError, run_node};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    ComputePolicy, GpuBind, GpuCtx, GpuError, GpuExecutor, GpuKernel, GpuKernelSpec, GpuOutput,
    GpuSetup, GpuTol, MIN_PX_SOURCE, SelfTest, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::node::Node;
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{NodeSpec, OutputSpec};
use terrane_gpu::adapter::AdapterChoice;
use terrane_gpu::executor::{ExecutorOptions, WgpuExecutor};
use terrane_gpu::fault::{DeviceFault, FaultKind, FaultSite};
use terrane_gpu::selftest::{self, Outcome};
use terrane_gpu::store::{AdapterKey, GpuStore};

/// What the test kernel does on the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Writes 0.25 everywhere: the CPU node's value.
    Good,
    /// Its WGSL does not compile.
    BadShader,
    /// Allocates one buffer over the binding and buffer limits.
    Oversize,
    /// Writes a NaN into one pixel.
    NaN,
}

const OUT: &[OutputSpec] = &[OutputSpec::new("height", "Height", PortKind::Height)];
static SPEC_GOOD: NodeSpec = NodeSpec {
    impl_version: 1,
    outputs: OUT,
    ..NodeSpec::new("vgpu.good", "Good", "test")
};
static SPEC_BAD: NodeSpec = NodeSpec {
    impl_version: 1,
    outputs: OUT,
    ..NodeSpec::new("vgpu.badshader", "Bad Shader", "test")
};
static SPEC_BIG: NodeSpec = NodeSpec {
    impl_version: 1,
    outputs: OUT,
    ..NodeSpec::new("vgpu.oversize", "Oversize", "test")
};
static SPEC_NAN: NodeSpec = NodeSpec {
    impl_version: 1,
    outputs: OUT,
    ..NodeSpec::new("vgpu.nan", "NaN", "test")
};

static OUTS: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];
static K_GOOD: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTS,
    min_px: MIN_PX_SOURCE,
    ..GpuKernelSpec::new("vgpu.good", 1, 1)
};
static K_BAD: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTS,
    min_px: MIN_PX_SOURCE,
    ..GpuKernelSpec::new("vgpu.badshader", 1, 1)
};
static K_BIG: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTS,
    min_px: MIN_PX_SOURCE,
    ..GpuKernelSpec::new("vgpu.oversize", 1, 1)
};
static K_NAN: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTS,
    min_px: MIN_PX_SOURCE,
    ..GpuKernelSpec::new("vgpu.nan", 1, 1)
};

/// The CPU reference: 0.25 everywhere.
struct CpuNode(&'static NodeSpec);
impl Node for CpuNode {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        ctx.set(
            "height",
            Field::from_fn(FieldKind::Height, r, |_, _, _| 0.25),
        );
        Ok(())
    }
}

const FILL_WGSL: &str = r#"
@group(0) @binding(2) var<storage, read_write> out_height: array<f32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    out_height[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = 0.25;
}
"#;

const NAN_WGSL: &str = r#"
@group(0) @binding(2) var<storage, read_write> out_height: array<f32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    var v = 0.25;
    if (p.x == 3u && p.y == 5u) { v = bitcast<f32>(0x7fc00000u); }
    out_height[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = v;
}
"#;

const BAD_WGSL: &str = r#"
@group(0) @binding(2) var<storage, read_write> out_height: array<f32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    out_height[gid.x] = this_is_not_defined(gid);
}
"#;

struct TestKernel(&'static GpuKernelSpec, Mode);
impl GpuKernel for TestKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        self.0
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let b = if self.1 == Mode::Oversize {
            let c = gx.caps();
            let words = c.max_storage_buffer_binding_size.max(c.max_buffer_size) / 4 + 1024;
            let w = 16384u32;
            let h = u32::try_from(words.div_ceil(u64::from(w))).unwrap_or(u32::MAX);
            gx.alloc(w, h, 1)?
        } else {
            gx.alloc(r.w, r.h, 1)?
        };
        let src = match self.1 {
            Mode::BadShader => BAD_WGSL,
            Mode::NaN => NAN_WGSL,
            _ => FILL_WGSL,
        };
        let p = gx.program(self.0.type_id, &[wgsl::COMMON, src], "main")?;
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &[], [r.w, r.h])?;
        let f = gx.readback(b, FieldKind::Height, r)?;
        ctx.set("height", f);
        Ok(())
    }
}

static KERNEL_GOOD: TestKernel = TestKernel(&K_GOOD, Mode::Good);
static KERNEL_BAD: TestKernel = TestKernel(&K_BAD, Mode::BadShader);
static KERNEL_BIG: TestKernel = TestKernel(&K_BIG, Mode::Oversize);
static KERNEL_NAN: TestKernel = TestKernel(&K_NAN, Mode::NaN);
static PARAMS: LazyLock<Params> = LazyLock::new(Params::default);

fn open() -> Arc<WgpuExecutor> {
    let e = WgpuExecutor::new(ExecutorOptions {
        choice: AdapterChoice::default().software_allowed(),
        budget: Some(256 << 20),
        ..ExecutorOptions::default()
    })
    .expect("no Vulkan adapter: run through tools/agent-env.sh <id> gpu (lavapipe)");
    for k in [&K_GOOD, &K_BAD, &K_BIG, &K_NAN] {
        e.set_selftest(k.type_id, k.kernel_version, SelfTest::Passed);
    }
    Arc::new(e)
}

/// The executor shared by the tests that do not destroy their device.
static EXEC: LazyLock<Arc<WgpuExecutor>> = LazyLock::new(open);

fn setup(exec: Arc<WgpuExecutor>, strict: bool) -> GpuSetup {
    let mut reg = GpuRegistry::with_specs([&SPEC_GOOD, &SPEC_BAD, &SPEC_BIG, &SPEC_NAN]);
    for k in [&KERNEL_GOOD, &KERNEL_BAD, &KERNEL_BIG, &KERNEL_NAN] {
        reg.attach(k);
    }
    GpuSetup::new(
        exec,
        Arc::new(reg),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    )
    .with_strict(strict)
}

fn region() -> Region {
    Region::on_grid(1.0, 11, -7, 70, 45)
}

fn bits(b: &MemBackend) -> Option<Vec<u32>> {
    match b.output("height") {
        Some(Data::Field(f)) => Some(f.data().iter().map(|v| v.to_bits()).collect()),
        _ => None,
    }
}

fn cpu_bits(spec: &'static NodeSpec) -> Vec<u32> {
    let mut b = MemBackend::new(spec, region()).want(&["height"]);
    b.run(&CpuNode(spec)).unwrap();
    bits(&b).unwrap()
}

/// Run one node through `run_node` with the given setup.
fn run(s: &GpuSetup, spec: &'static NodeSpec) -> (Result<(), RunError>, MemBackend) {
    let snap = BackendSnapshot::take(Some(s), JobSize::new(2048, 2048));
    let q = NodeQuery::eval(spec, &PARAMS, &["height"]);
    assert!(
        snap.plan(&q).is_gpu(),
        "{spec:?} must be planned on the GPU"
    );
    let mut b = MemBackend::new(spec, region()).want(&["height"]);
    let r = run_node(&snap, &q, &CpuNode(spec), &mut b).map(|rep| {
        assert_eq!(rep.gpu_attempts, 1);
    });
    (r, b)
}

/// Non-strict: the failure falls back to the CPU with one notice and the kernel off; the
/// next plan of the same node in the session is CPU. Strict: the error is returned.
fn check_fallback(spec: &'static NodeSpec, want: GpuError) {
    let s = setup(EXEC.clone(), false);
    let (r, b) = run(&s, spec);
    r.unwrap();
    assert_eq!(
        bits(&b),
        Some(cpu_bits(spec)),
        "{}: CPU bits after the fallback",
        spec.type_id
    );
    let notices = s.session.notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].error.short(), want.short(), "{notices:?}");
    assert!(s.session.is_kernel_off(spec.type_id));
    let q = NodeQuery::eval(spec, &PARAMS, &["height"]);
    let snap = BackendSnapshot::take(Some(&s), JobSize::new(2048, 2048));
    assert!(!snap.plan(&q).is_gpu(), "kernel off for the session");

    let strict = setup(EXEC.clone(), true);
    let (r, b) = run(&strict, spec);
    match r {
        Err(RunError::Gpu(e)) => assert_eq!(e.short(), want.short(), "{e:?}"),
        other => panic!("strict mode must fail with {want:?}, got {other:?}"),
    }
    assert!(bits(&b).is_none(), "strict: no output is kept");
    assert!(strict.session.notices().is_empty());

    // The device is still usable after the failure.
    let ok = setup(EXEC.clone(), true);
    let (r, b) = run(&ok, &SPEC_GOOD);
    r.unwrap();
    assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)));
}

#[test]
fn a_good_kernel_runs_on_the_gpu_in_strict_mode() {
    let s = setup(EXEC.clone(), true);
    let before = EXEC.stats();
    let (r, b) = run(&s, &SPEC_GOOD);
    r.unwrap();
    assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)));
    let after = EXEC.stats();
    assert!(
        after.dispatches > before.dispatches,
        "the kernel really dispatched"
    );
    assert!(after.bytes_read_back > before.bytes_read_back);
}

#[test]
fn a_bad_shader_falls_back_to_the_cpu() {
    check_fallback(&SPEC_BAD, GpuError::Validation(String::new()));
}

#[test]
fn a_buffer_over_the_limits_falls_back_to_the_cpu() {
    check_fallback(&SPEC_BIG, GpuError::Unsupported);
}

#[test]
fn a_non_finite_output_falls_back_to_the_cpu() {
    check_fallback(&SPEC_NAN, GpuError::NonFinite);
}

#[test]
fn an_empty_readback_is_an_error_or_empty_never_a_panic() {
    let s = setup(EXEC.clone(), true);
    let r = s.executor.run(0, &mut |gx: &mut dyn GpuCtx| {
        let b = gx.alloc(0, 0, 1)?;
        let f = gx.readback(b, FieldKind::Height, Region::on_grid(1.0, 0, 0, 0, 0))?;
        assert!(f.data().is_empty());
        Ok(())
    });
    assert!(
        matches!(
            r,
            Ok(()) | Err(GpuError::Validation(_) | GpuError::Unsupported)
        ),
        "{r:?}"
    );
    // the device is still usable
    let (r, _) = run(&s, &SPEC_GOOD);
    r.unwrap();
}

#[test]
fn a_lost_device_falls_back_and_never_hangs() {
    // Its own executor (own device): this test destroys it.
    let exec = open();
    let s = setup(exec.clone(), false);
    let (r, b) = run(&s, &SPEC_GOOD);
    r.unwrap();
    assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)));
    assert!(s.session.notices().is_empty());

    // Simulated device loss.
    exec.device().device().destroy();
    let t0 = Instant::now();
    while !exec.device().is_lost() && t0.elapsed() < Duration::from_secs(5) {
        let _ = exec.device().device().poll(wgpu::PollType::Poll);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(exec.device().is_lost(), "the device-lost callback ran");
    assert_eq!(exec.status().device_losses, 1);

    // A job on the lost device fails at once with DeviceLost.
    let t0 = Instant::now();
    let r = exec.run(0, &mut |_gx: &mut dyn GpuCtx| Ok(()));
    assert_eq!(r, Err(GpuError::DeviceLost));
    assert!(t0.elapsed() < Duration::from_secs(5));
    // GP1b (M1): that job made the runtime create the device again once; lose the new one too,
    // so the engine below sees a loss during its attempt (the runtime turns off after it).
    assert_eq!(exec.recovery().recreations, 1);
    exec.device().device().destroy();

    // Through the engine: CPU bits, one notice, kernel off.
    let s = setup(exec.clone(), false);
    let t0 = Instant::now();
    let (r, b) = run(&s, &SPEC_GOOD);
    r.unwrap();
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "no hang on a lost device"
    );
    assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)));
    let n = s.session.notices();
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].error, GpuError::DeviceLost);
    assert_eq!(s.session.device_losses(), 1);
    assert!(
        !s.session.is_session_off(),
        "the first loss does not turn the session off"
    );

    // A second loss in the session turns GPU compute off for the session.
    let (r, _) = run(&s, &SPEC_NAN);
    r.unwrap();
    assert_eq!(s.session.device_losses(), 2);
    assert!(s.session.is_session_off());
    let q = NodeQuery::eval(&SPEC_BAD, &PARAMS, &["height"]);
    let snap = BackendSnapshot::take(Some(&s), JobSize::new(2048, 2048));
    assert!(!snap.plan(&q).is_gpu());

    // Strict: DeviceLost is the error.
    let strict = setup(exec, true);
    let (r, _) = run(&strict, &SPEC_GOOD);
    assert_eq!(r, Err(RunError::Gpu(GpuError::DeviceLost)));
}

/// A real reset: wgpu panics in `Device::poll` in place of an error. The job that sees it counts
/// the loss, the node gets the CPU bits, and the next job runs on a new device.
#[test]
fn a_panic_in_the_wait_is_a_lost_device() {
    for site in [
        FaultSite::JobStart,
        FaultSite::Dispatch,
        FaultSite::Checkpoint,
        FaultSite::Readback,
    ] {
        let exec = open();
        exec.faults()
            .inject(DeviceFault::at(site, 1, FaultKind::PanicInPoll));
        let s = setup(exec.clone(), false);
        let (r, b) = run(&s, &SPEC_GOOD);
        r.unwrap();
        let notices = s.session.notices();
        println!(
            "{site:?}: losses {}, notices {:?}, watchdog armed {}",
            exec.recovery().losses,
            notices.iter().map(|n| &n.error).collect::<Vec<_>>(),
            exec.watchdog().is_armed()
        );
        assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)), "{site:?}: CPU bits");
        assert_eq!(exec.recovery().losses, 1, "{site:?}: seen by this job");
        assert_eq!(notices.len(), 1, "{site:?}: {notices:?}");
        assert_eq!(notices[0].error, GpuError::DeviceLost, "{site:?}");
        assert!(!exec.watchdog().is_armed(), "{site:?}: watchdog off");
        assert_eq!(exec.pool().stats().in_use_bytes, 0, "{site:?}");

        let (r, b) = run(&setup(exec.clone(), true), &SPEC_GOOD);
        r.unwrap();
        assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)), "{site:?}: new device");
        assert_eq!(exec.recovery().recreations, 1, "{site:?}");
    }
}

/// A reset during the self-test says nothing about the kernel: it is tested again later, and no
/// failure is stored for this adapter.
#[test]
fn a_loss_during_the_selftest_stores_no_failure() {
    for kind in [FaultKind::PanicInPoll, FaultKind::DeviceLost] {
        let exec = open();
        let dir = tempfile::tempdir().unwrap();
        let store = GpuStore::new(dir.path());
        let mut nodes = Registry::new();
        nodes.add(CpuNode(&SPEC_GOOD));
        let mut kernels = GpuRegistry::for_nodes(&nodes);
        kernels.attach(&KERNEL_GOOD);
        exec.faults()
            .inject(DeviceFault::at(FaultSite::Checkpoint, 1, kind));
        let dynexec: Arc<dyn GpuExecutor> = exec.clone();

        let report = selftest::run(&dynexec, &nodes, &kernels, Some(&store));
        let (stored, _) = store.load_or_empty(&AdapterKey::of(exec.caps()));
        println!(
            "{kind:?}: outcome {:?}, stored {}",
            report.results[0].outcome,
            stored.selftests.len()
        );
        assert_eq!(report.results[0].outcome, Outcome::NotTested, "{kind:?}");
        assert!(stored.selftests.is_empty(), "{kind:?}: {stored:?}");

        let again = selftest::run(&dynexec, &nodes, &kernels, Some(&store));
        assert_eq!(again.results[0].outcome, Outcome::Passed, "{kind:?}");
    }
}

/// A dead card can hold the drop of its device for a long time, and wgpu can panic in it. The job
/// that saw the loss and the end of the runtime do not wait for it and do not see the panic.
#[test]
fn the_drop_of_a_dead_device_stops_no_job() {
    const HELD: Duration = Duration::from_secs(3);
    let exec = open();
    exec.device().panic_in_drop(HELD);
    exec.faults().inject(DeviceFault::at(
        FaultSite::Checkpoint,
        1,
        FaultKind::DeviceLost,
    ));
    let s = setup(exec.clone(), false);
    let t0 = Instant::now();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&s, &SPEC_GOOD)));
    let took = t0.elapsed();
    println!("first loss: panics {}, {took:?}", u32::from(r.is_err()));
    let (r, b) = r.expect("no panic on the GPU lane");
    r.unwrap();
    assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)));
    assert!(took < HELD, "the job waited for the drop: {took:?}");

    let (r, b) = run(&setup(exec.clone(), true), &SPEC_GOOD);
    r.unwrap();
    assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)), "new device");

    // The second loss turns the runtime off; the end of the program does not wait either.
    exec.device().panic_in_drop(HELD);
    exec.faults().inject(DeviceFault::at(
        FaultSite::Checkpoint,
        1,
        FaultKind::DeviceLost,
    ));
    assert_eq!(
        exec.run(0, &mut |gx: &mut dyn GpuCtx| gx.checkpoint()),
        Err(GpuError::DeviceLost)
    );
    assert!(exec.is_off());
    drop(s);
    let t0 = Instant::now();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(exec)));
    println!("exit: panics {}, {:?}", u32::from(r.is_err()), t0.elapsed());
    assert!(r.is_ok() && t0.elapsed() < HELD);
}

/// The device goes away with work in its queue: no panic, and the next job runs on a new device.
#[test]
fn a_loss_with_queued_work_gives_a_new_device() {
    let exec = open();
    let r = exec.run(0, &mut |gx: &mut dyn GpuCtx| {
        let b = gx.alloc(1024, 1024, 1)?;
        let dev = exec.device();
        let mut enc = dev.device().create_command_encoder(&Default::default());
        let raw = dev.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64 << 20,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        for _ in 0..20 {
            enc.clear_buffer(&raw, 0, None);
        }
        dev.queue().submit([enc.finish()]);
        dev.device().destroy();
        gx.checkpoint()?;
        gx.readback(b, FieldKind::Height, Region::on_grid(1.0, 0, 0, 1024, 1024))
            .map(|_| ())
    });
    assert_eq!(r, Err(GpuError::DeviceLost));
    assert_eq!(exec.recovery().losses, 1);
    let (r, b) = run(&setup(exec.clone(), true), &SPEC_GOOD);
    r.unwrap();
    assert_eq!(bits(&b), Some(cpu_bits(&SPEC_GOOD)));
}
