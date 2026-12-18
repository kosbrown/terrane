//! GP0 definition of done with the MockExecutor: backend choice from static inputs, the attempt
//! wrapper with CPU fallback and notices, strict mode, stale kernels and backend tags.
//!
//! Owner: GP0. Run: `cargo test -p terrane-core --test backend_mock`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use terrane_core::ctx::{EvalCtx, MemBackend};
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::backend::{
    BackendSnapshot, BackendTag, CpuReason, JobSize, MockDispatch, MockExecutor, NodeQuery,
    Purpose, RunError, run_node,
};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    ComputePolicy, GpuBind, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuSetup,
    GpuTol, MIN_PX_SOURCE, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::node::Node;
use terrane_core::ops::hash::{cell_words, hash, to_unit, u64_words};
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_core::spec::{NodeSpec, OutputSpec};

// ---------------------------------------------------------------------------------------------
// A Pointwise hash-noise node with a GPU kernel
// ---------------------------------------------------------------------------------------------

static SPEC: NodeSpec = NodeSpec {
    impl_version: 2,
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("id", "Cell id", PortKind::Scalar),
    ],
    ..NodeSpec::new("gp0test.noise", "Test Noise", "test")
};

fn value(seed: u64, ix: i64, iy: i64) -> f32 {
    to_unit(hash(seed, 0, ix, iy, 0)) * 100.0
}

struct NoiseNode {
    calls: AtomicUsize,
}

impl Node for NoiseNode {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let r = ctx.region();
        let [ox, oy] = ctx.world_px();
        let seed = ctx.seed();
        if ctx.wants("height") {
            let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
                value(seed, ox + i64::from(x), oy + i64::from(y))
            });
            ctx.set("height", f);
        }
        if ctx.wants("id") {
            ctx.set("id", Field::filled(FieldKind::Scalar, r, 1.0));
        }
        Ok(())
    }
}

/// The WGSL the kernel would run; joined after the shared pieces. Checked with naga below.
const NOISE_WGSL: &str = r#"
struct NoiseUniforms {
    origin_x: vec2<u32>,
    origin_y: vec2<u32>,
    seed: vec2<u32>,
    pad: vec2<u32>,
};
@group(0) @binding(1) var<uniform> u: NoiseUniforms;
@group(0) @binding(2) var<storage, read_write> out_height: array<f32>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let ix = cell_add(u.origin_x, cell_from_u32(p.x));
    let iy = cell_add(u.origin_y, cell_from_u32(p.y));
    let h = terrane_hash(u.seed, 0u, ix, iy, 0u);
    out_height[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = terrane_to_unit(h) * 100.0;
}
"#;

#[derive(Clone, Debug)]
enum Mode {
    Ok,
    Fail(GpuError),
    Nan,
    Panic,
    Skip,
}

struct NoiseKernel {
    spec: &'static GpuKernelSpec,
    mode: Mode,
    calls: AtomicUsize,
}

static OUTS: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];
static KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTS,
    min_px: MIN_PX_SOURCE,
    ..GpuKernelSpec::new("gp0test.noise", 2, 1)
};
static KSPEC_V2: GpuKernelSpec = GpuKernelSpec {
    kernel_version: 2,
    ..KSPEC
};
static KSPEC_STALE: GpuKernelSpec = GpuKernelSpec {
    for_impl_version: 1,
    ..KSPEC
};

impl GpuKernel for NoiseKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        self.spec
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let r = ctx.region();
        let [ox, oy] = ctx.world_px();
        let mut uni = Vec::new();
        for w in [
            cell_words(ox),
            cell_words(oy),
            u64_words(ctx.seed()),
            [0, 0],
        ] {
            uni.extend_from_slice(&w[0].to_le_bytes());
            uni.extend_from_slice(&w[1].to_le_bytes());
        }
        let b = gx.alloc(r.w, r.h, 1)?;
        let p = gx.program(
            "gp0test.noise",
            &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, NOISE_WGSL],
            "main",
        )?;
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &uni, [r.w, r.h])?;
        let mut f = gx.readback(b, FieldKind::Height, r)?;
        match &self.mode {
            Mode::Ok => {}
            Mode::Fail(e) => return Err(e.clone()),
            Mode::Nan => f.data_mut()[0] = f32::NAN,
            Mode::Panic => panic!("kernel bug"),
            Mode::Skip => return Ok(()),
        }
        ctx.set("height", f);
        Ok(())
    }
}

/// The Rust stand-in of `NOISE_WGSL` for the mock executor.
fn mock_noise(d: &mut MockDispatch) {
    let w: Vec<u32> = d
        .uniforms
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let ox = (u64::from(w[1]) << 32 | u64::from(w[0])) as i64;
    let oy = (u64::from(w[3]) << 32 | u64::from(w[2])) as i64;
    let seed = u64::from(w[5]) << 32 | u64::from(w[4]);
    let gw = d.strip.grid[0];
    for y in d.strip.row0..d.strip.row0 + d.strip.rows {
        for x in 0..gw {
            let v = value(seed, ox + i64::from(x), oy + i64::from(y));
            d.buffers[0][(y * gw + x) as usize] = v.to_bits();
        }
    }
}

fn leak_kernel(spec: &'static GpuKernelSpec, mode: Mode) -> &'static NoiseKernel {
    Box::leak(Box::new(NoiseKernel {
        spec,
        mode,
        calls: AtomicUsize::new(0),
    }))
}

struct Rig {
    exec: Arc<MockExecutor>,
    setup: GpuSetup,
    kernel: &'static NoiseKernel,
}

fn rig(policy: ComputePolicy, spec: &'static GpuKernelSpec, mode: Mode, strict: bool) -> Rig {
    let exec = Arc::new(MockExecutor::discrete());
    exec.register_program("gp0test.noise", Arc::new(mock_noise));
    let kernel = leak_kernel(spec, mode);
    let mut reg = GpuRegistry::with_specs([&SPEC]);
    reg.attach(kernel);
    let setup = GpuSetup::new(exec.clone(), Arc::new(reg), policy, Arc::new(StaticCost))
        .with_strict(strict);
    Rig {
        exec,
        setup,
        kernel,
    }
}

fn node() -> NoiseNode {
    NoiseNode {
        calls: AtomicUsize::new(0),
    }
}

fn backend(w: u32, wanted: &[&str]) -> MemBackend {
    MemBackend::new(&SPEC, Region::on_grid(2.0, -37, 1 << 33, w, w))
        .with_seed(0x5eed_0001)
        .want(wanted)
}

fn height_bits(b: &MemBackend) -> Vec<u32> {
    match b.output("height") {
        Some(Data::Field(f)) => f.data().iter().map(|v| v.to_bits()).collect(),
        _ => Vec::new(),
    }
}

fn cpu_reference(w: u32) -> Vec<u32> {
    let mut b = backend(w, &["height"]);
    b.run(&node()).unwrap();
    height_bits(&b)
}

const SESSION: JobSize = JobSize::new(2048, 2048);
static PARAMS: std::sync::LazyLock<Params> = std::sync::LazyLock::new(Params::default);

fn query(wanted: &'static [&'static str]) -> NodeQuery<'static> {
    NodeQuery::eval(&SPEC, &PARAMS, wanted)
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[test]
fn gpu_path_runs_the_kernel_and_matches_the_cpu_bits() {
    let r = rig(ComputePolicy::Auto, &KSPEC, Mode::Ok, false);
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    let n = node();
    let mut b = backend(64, &["height"]);
    let rep = run_node(&snap, &query(&["height"]), &n, &mut b).unwrap();
    assert!(rep.decision.is_gpu());
    assert_eq!(rep.gpu_attempts, 1);
    assert!(rep.notice.is_none());
    assert_eq!(r.kernel.calls.load(Ordering::Relaxed), 1);
    assert_eq!(n.calls.load(Ordering::Relaxed), 0);
    assert_eq!(r.exec.runs(), 1);
    b.validate_outputs().unwrap();
    assert_eq!(height_bits(&b), cpu_reference(64));
    assert!(r.setup.session.notices().is_empty());
}

#[test]
fn cpu_only_never_calls_a_kernel() {
    let r = rig(ComputePolicy::CpuOnly, &KSPEC, Mode::Ok, false);
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    let n = node();
    for w in [16, 256] {
        let mut b = backend(w, &["height"]);
        let rep = run_node(&snap, &query(&["height"]), &n, &mut b).unwrap();
        assert_eq!(rep.decision.tag, BackendTag::Cpu);
        assert_eq!(rep.decision.cpu_reason, Some(CpuReason::Policy));
        assert_eq!(height_bits(&b), cpu_reference(w));
    }
    assert_eq!(r.kernel.calls.load(Ordering::Relaxed), 0);
    assert_eq!(r.exec.runs(), 0);
    // no setup at all is CPU too
    let mut b = backend(16, &["height"]);
    let rep = run_node(&BackendSnapshot::cpu(), &query(&["height"]), &n, &mut b).unwrap();
    assert_eq!(rep.decision.cpu_reason, Some(CpuReason::NoCompute));
}

#[test]
fn context_pass_and_prepare_never_call_a_kernel() {
    let r = rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Ok, false);
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    let n = node();
    for (p, why) in [
        (Purpose::ContextPass, CpuReason::ContextPass),
        (Purpose::Prepare, CpuReason::Prepare),
    ] {
        let q = query(&["height"]).with_purpose(p);
        let mut b = backend(32, &["height"]);
        let rep = run_node(&snap, &q, &n, &mut b).unwrap();
        assert_eq!(rep.decision.tag, BackendTag::Cpu);
        assert_eq!(rep.decision.cpu_reason, Some(why));
    }
    assert_eq!(r.kernel.calls.load(Ordering::Relaxed), 0);
    assert_eq!(r.exec.runs(), 0);
}

#[test]
#[allow(clippy::disallowed_methods)] // the test itself builds pools of 1 and 4 threads
fn plan_is_equal_for_thread_counts_and_request_sizes() {
    let r = rig(ComputePolicy::Auto, &KSPEC, Mode::Ok, false);
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    let q = query(&["height"]);
    let mut plans = Vec::new();
    for threads in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        plans.push(pool.install(|| snap.plan(&q)));
    }
    assert_eq!(plans[0], plans[1]);
    assert!(plans[0].is_gpu());
    // a 256 and a 2048 request of one session: same backend and tag, both run on the GPU
    let n = node();
    let mut tags = Vec::new();
    for w in [256, 2048] {
        let mut b = backend(w, &["height"]);
        let rep = run_node(&snap, &q, &n, &mut b).unwrap();
        tags.push(rep.decision.tag);
    }
    assert_eq!(tags[0], tags[1]);
    assert_eq!(tags[0], plans[0].tag);
    assert_eq!(r.kernel.calls.load(Ordering::Relaxed), 2);
    // a small session (largest job below min_px) is CPU for every request size
    let small = BackendSnapshot::take(Some(&r.setup), JobSize::new(256, 256));
    assert_eq!(small.plan(&q).cpu_reason, Some(CpuReason::Cost));
}

#[test]
fn stale_kernel_is_not_attached_and_runs_on_the_cpu() {
    let r = rig(ComputePolicy::GpuPreferred, &KSPEC_STALE, Mode::Ok, false);
    assert!(r.setup.kernels.lookup("gp0test.noise").is_none());
    assert_eq!(r.setup.kernels.stale().len(), 1);
    assert_eq!(r.setup.kernels.stale()[0].for_impl_version, 1);
    assert_eq!(r.setup.kernels.stale()[0].node_impl_version, 2);
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    assert_eq!(
        snap.plan(&query(&["height"])).cpu_reason,
        Some(CpuReason::StaleKernel)
    );
    // without node information at attach time, check_nodes reports it
    let mut reg = GpuRegistry::new();
    reg.attach(leak_kernel(&KSPEC_STALE, Mode::Ok));
    let mut nodes = terrane_core::registry::Registry::new();
    nodes.add(node());
    let stale = reg.check_nodes(&nodes);
    assert_eq!(stale.len(), 1);
    assert!(reg.lookup("gp0test.noise").is_none());
}

#[test]
fn an_output_the_kernel_does_not_list_is_planned_on_the_cpu() {
    let r = rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Ok, false);
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    let n = node();
    let mut b = backend(32, &["height", "id"]);
    let rep = run_node(&snap, &query(&["height", "id"]), &n, &mut b).unwrap();
    assert_eq!(
        rep.decision.cpu_reason,
        Some(CpuReason::OutputNotCovered("id".into()))
    );
    assert_eq!(r.kernel.calls.load(Ordering::Relaxed), 0);
    b.validate_outputs().unwrap();
}

/// How each failure is injected.
fn failure_rigs() -> Vec<(String, Rig)> {
    let mut v = Vec::new();
    for e in GpuError::all() {
        v.push((
            format!("kernel returns {e:?}"),
            rig(
                ComputePolicy::GpuPreferred,
                &KSPEC,
                Mode::Fail(e.clone()),
                false,
            ),
        ));
        let r = rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Ok, false);
        r.exec.fail_next_run(e.clone());
        v.push((format!("executor run fails with {e:?}"), r));
        let r = rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Ok, false);
        r.exec.fail_next_dispatch(e.clone());
        v.push((format!("dispatch fails with {e:?}"), r));
    }
    v.push((
        "non-finite output".into(),
        rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Nan, false),
    ));
    v.push((
        "kernel panics".into(),
        rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Panic, false),
    ));
    v.push((
        "kernel skips a wanted output".into(),
        rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Skip, false),
    ));
    v
}

#[test]
fn every_gpu_error_falls_back_to_the_cpu_with_exactly_one_notice() {
    let reference = cpu_reference(48);
    for (what, r) in failure_rigs() {
        let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
        assert!(snap.plan(&query(&["height"])).is_gpu(), "{what}");
        let n = node();
        let mut b = backend(48, &["height"]);
        let rep = run_node(&snap, &query(&["height"]), &n, &mut b).unwrap();
        assert_eq!(rep.gpu_attempts, 1, "{what}");
        assert_eq!(
            rep.decision.tag,
            BackendTag::Cpu,
            "{what}: re-planned on the cpu"
        );
        assert_eq!(
            rep.decision.cpu_reason,
            Some(CpuReason::KernelOff),
            "{what}"
        );
        let notices = r.setup.session.notices();
        assert_eq!(notices.len(), 1, "{what}: exactly one notice");
        assert_eq!(rep.notice.as_ref(), Some(&notices[0]), "{what}");
        assert!(
            notices[0].text.starts_with("Test Noise ran on the CPU"),
            "{what}"
        );
        assert_eq!(
            n.calls.load(Ordering::Relaxed),
            1,
            "{what}: CPU node ran once"
        );
        b.validate_outputs().unwrap();
        assert_eq!(
            height_bits(&b),
            reference,
            "{what}: CPU bits, no GPU leftovers"
        );
        // the kernel stays off for the session: the next request is CPU without an attempt
        let calls = r.kernel.calls.load(Ordering::Relaxed);
        let mut b2 = backend(48, &["height"]);
        let rep2 = run_node(&snap, &query(&["height"]), &n, &mut b2).unwrap();
        assert_eq!(rep2.gpu_attempts, 0, "{what}");
        assert_eq!(r.kernel.calls.load(Ordering::Relaxed), calls, "{what}");
        assert_eq!(r.setup.session.notices().len(), 1, "{what}");
    }
}

#[test]
fn strict_mode_returns_the_errors_as_failures() {
    for e in GpuError::all() {
        let r = rig(
            ComputePolicy::GpuPreferred,
            &KSPEC,
            Mode::Fail(e.clone()),
            true,
        );
        let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
        assert!(snap.strict());
        let n = node();
        let mut b = backend(16, &["height"]);
        let got = run_node(&snap, &query(&["height"]), &n, &mut b);
        assert_eq!(got, Err(RunError::Gpu(e.clone())));
        assert!(b.outputs().is_empty(), "{e:?}: outputs discarded");
        assert_eq!(
            n.calls.load(Ordering::Relaxed),
            0,
            "{e:?}: no silent CPU run"
        );
        assert!(r.setup.session.notices().is_empty());
        assert!(!r.setup.session.is_kernel_off("gp0test.noise"));
    }
    let r = rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Nan, true);
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    let mut b = backend(16, &["height"]);
    assert_eq!(
        run_node(&snap, &query(&["height"]), &node(), &mut b),
        Err(RunError::Gpu(GpuError::NonFinite))
    );
}

#[test]
fn a_cancelled_request_is_cancelled_not_a_fallback() {
    let r = rig(
        ComputePolicy::GpuPreferred,
        &KSPEC,
        Mode::Fail(GpuError::Cancelled),
        false,
    );
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    let mut b = backend(16, &["height"]);
    b.cancel_flag().store(true, Ordering::Relaxed);
    assert_eq!(
        run_node(&snap, &query(&["height"]), &node(), &mut b),
        Err(RunError::Node(NodeError::Cancelled))
    );
    assert!(r.setup.session.notices().is_empty());
    assert!(!r.setup.session.is_kernel_off("gp0test.noise"));
}

#[test]
fn second_device_loss_turns_the_session_off() {
    let r = rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Ok, false);
    let snap = BackendSnapshot::take(Some(&r.setup), SESSION);
    r.exec.fail_next_run(GpuError::DeviceLost);
    let mut b = backend(16, &["height"]);
    run_node(&snap, &query(&["height"]), &node(), &mut b).unwrap();
    assert!(!r.setup.session.is_session_off());
    r.setup
        .session
        .record_failure("other", "Other", &GpuError::DeviceLost);
    assert!(r.setup.session.is_session_off());
    assert_eq!(
        snap.plan(&query(&["height"])).cpu_reason,
        Some(CpuReason::SessionOff)
    );
    assert!(r.setup.session.notices()[1].session_off);
}

#[test]
fn backend_tag_differs_for_cpu_and_gpu_and_changes_with_kernel_version() {
    let r1 = rig(ComputePolicy::GpuPreferred, &KSPEC, Mode::Ok, false);
    let r2 = rig(ComputePolicy::GpuPreferred, &KSPEC_V2, Mode::Ok, false);
    let rc = rig(ComputePolicy::CpuOnly, &KSPEC, Mode::Ok, false);
    let q = query(&["height"]);
    let t1 = BackendSnapshot::take(Some(&r1.setup), SESSION).plan(&q).tag;
    let t2 = BackendSnapshot::take(Some(&r2.setup), SESSION).plan(&q).tag;
    let tc = BackendSnapshot::take(Some(&rc.setup), SESSION).plan(&q).tag;
    assert_eq!(tc, BackendTag::Cpu);
    assert!(t1.is_gpu() && t2.is_gpu());
    assert_ne!(t1, tc);
    assert_ne!(t1, t2);
    assert_ne!(t1.key_bytes(), tc.key_bytes());
    assert_ne!(t1.key_bytes(), t2.key_bytes());
    assert!(t1.to_string().starts_with("gpu/1/"));
    assert!(t2.to_string().starts_with("gpu/2/"));
}

#[test]
fn the_test_kernel_wgsl_compiles_with_the_shared_pieces() {
    let src = [wgsl::COMMON, wgsl::CELL, wgsl::HASH, NOISE_WGSL].join("\n");
    let module = naga::front::wgsl::parse_str(&src)
        .map_err(|e| e.emit_to_string(&src))
        .unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .unwrap();
    assert!(module.entry_points.iter().any(|e| e.name == "main"));
}
