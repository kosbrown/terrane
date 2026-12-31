//! GP1b on a real Vulkan device (lavapipe here): injected device faults and their errors, device
//! loss with one re-creation and the switch-off, the watchdog, the buffer pool inside the budget,
//! RAM charging and the heap query. Every test holds [`serial`], so the file runs one GPU test at
//! a time under the default parallel `cargo test` too (the tests share [`EXEC`], its faults,
//! watchdog limit and pool cap, and time stalls against the watchdog):
//!
//! `tools/agent-env.sh GP1b gpu -- cargo test -p terrane-gpu --test robust -- --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use terrane_core::ctx::{EvalCtx, MemBackend};
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::backend::{BackendSnapshot, JobSize, NodeQuery, RunError, run_node};
use terrane_core::eval::budget::Budget;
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
use terrane_core::spec::{NodeSpec, OutputSpec};
use terrane_gpu::adapter::AdapterChoice;
use terrane_gpu::executor::{ExecutorOptions, WgpuExecutor, auto_budget};
use terrane_gpu::fault::{DeviceFault, FaultKind, FaultSite};
use terrane_gpu::heap::HeapQuery;
use terrane_gpu::pool::size_class;
use terrane_gpu::recover::LostEvent;

const MIB: u64 = 1 << 20;

// ---------------------------------------------------------------------------------------------
// a node and its kernel: 0.25 everywhere (plus an uploaded parameter block, so every fault site
// is on its path)
// ---------------------------------------------------------------------------------------------

const OUT: &[OutputSpec] = &[OutputSpec::new("height", "Height", PortKind::Height)];
static SPEC: NodeSpec = NodeSpec {
    impl_version: 1,
    outputs: OUT,
    ..NodeSpec::new("gp1b.fill", "Fill", "test")
};
static OUTS: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];
static KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTS,
    min_px: MIN_PX_SOURCE,
    ..GpuKernelSpec::new("gp1b.fill", 1, 1)
};

struct CpuFill;
impl Node for CpuFill {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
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
@group(0) @binding(2) var<storage, read> param: array<f32>;
@group(0) @binding(3) var<storage, read_write> out_height: array<f32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    out_height[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = param[0];
}
"#;

struct GpuFill;
impl GpuKernel for GpuFill {
    fn spec(&self) -> &'static GpuKernelSpec {
        &KSPEC
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let param = gx.upload_raw(&[0.25f32.to_bits(), 0, 0, 0])?;
        let out = gx.alloc(r.w, r.h, 1)?;
        let p = gx.program("gp1b.fill", &[wgsl::COMMON, FILL_WGSL], "main")?;
        gx.dispatch_rows(
            p,
            &[GpuBind::read(param), GpuBind::read_write(out)],
            &[],
            [r.w, r.h],
        )?;
        gx.checkpoint()?;
        let f = gx.readback(out, FieldKind::Height, r)?;
        ctx.set("height", f);
        Ok(())
    }
}
static KERNEL: GpuFill = GpuFill;
static PARAMS: LazyLock<Params> = LazyLock::new(Params::default);

fn open_with(budget: u64) -> Arc<WgpuExecutor> {
    let e = WgpuExecutor::new(ExecutorOptions {
        choice: AdapterChoice::default().software_allowed(),
        budget: Some(budget),
        strip_rows: Some(16),
        eval_pool: None,
    })
    .expect("no Vulkan adapter: run through tools/agent-env.sh GP1b gpu (lavapipe)");
    e.set_selftest(KSPEC.type_id, KSPEC.kernel_version, SelfTest::Passed);
    Arc::new(e)
}

fn open() -> Arc<WgpuExecutor> {
    open_with(256 * MIB)
}

fn setup(exec: Arc<WgpuExecutor>) -> GpuSetup {
    let mut reg = GpuRegistry::with_specs([&SPEC]);
    reg.attach(&KERNEL);
    // strict: the GPU error is the result (rule A4.5), after the attempt's own checks
    GpuSetup::new(
        exec,
        Arc::new(reg),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    )
    .with_strict(true)
}

fn region() -> Region {
    Region::on_grid(1.0, 5, -3, 70, 45)
}

/// One strict run of the fill node: `Ok(bits)` or the GPU error.
fn run(exec: &Arc<WgpuExecutor>) -> Result<Vec<u32>, GpuError> {
    let s = setup(exec.clone());
    let snap = BackendSnapshot::take(Some(&s), JobSize::new(2048, 2048));
    let q = NodeQuery::eval(&SPEC, &PARAMS, &["height"]);
    assert!(
        snap.plan(&q).is_gpu(),
        "the fill node must be planned on the GPU"
    );
    let mut b = MemBackend::new(&SPEC, region()).want(&["height"]);
    match run_node(&snap, &q, &CpuFill, &mut b) {
        Ok(rep) => {
            assert_eq!(rep.gpu_attempts, 1);
            match b.output("height") {
                Some(Data::Field(f)) => Ok(f.data().iter().map(|v| v.to_bits()).collect()),
                other => panic!("no height output: {other:?}"),
            }
        }
        Err(RunError::Gpu(e)) => Err(e),
        Err(other) => panic!("node error: {other:?}"),
    }
}

fn expected_bits() -> Vec<u32> {
    vec![0.25f32.to_bits(); (region().w * region().h) as usize]
}

/// The executor shared by tests that keep their device (use it through [`shared`]).
static EXEC: LazyLock<Arc<WgpuExecutor>> = LazyLock::new(open);

/// Held by every test of this file for its whole run.
static SERIAL: Mutex<()> = Mutex::new(());

/// One test at a time: the lock of [`SERIAL`] (a test that failed while holding it does not stop
/// the others).
fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`EXEC`] in its starting state (no faults, a long watchdog limit, no pool cap), whatever an
/// earlier test (perhaps a failed one) left behind. Call it while holding [`serial`].
fn shared() -> Arc<WgpuExecutor> {
    let e = EXEC.clone();
    e.faults().clear();
    e.watchdog().set_limit(Duration::from_secs(100));
    e.shrink(u64::MAX);
    e
}

// ---------------------------------------------------------------------------------------------
// fault injection
// ---------------------------------------------------------------------------------------------

#[test]
fn each_injected_fault_maps_to_its_gpu_error() {
    let _serial = serial();
    let e = shared();
    assert_eq!(run(&e), Ok(expected_bits()), "warm-up (pipeline compiled)");
    let limit = Duration::from_millis(250);
    let stall = FaultKind::Stall(Duration::from_millis(600));
    let kinds = [
        FaultKind::OutOfMemory,
        FaultKind::Validation,
        FaultKind::Unsupported,
        FaultKind::Cancel,
        stall,
    ];
    let sites = [
        FaultSite::JobStart,
        FaultSite::Alloc,
        FaultSite::Upload,
        FaultSite::Dispatch,
        FaultSite::Checkpoint,
        FaultSite::Readback,
    ];
    let mut table = Vec::new();
    for site in sites {
        for kind in kinds {
            // a pool hit allocates nothing: empty the pool so the allocation site is reached
            e.pool().empty_idle();
            e.faults().clear();
            e.watchdog().set_limit(if kind == stall {
                limit
            } else {
                Duration::from_secs(100)
            });
            // out of memory at an allocation twice in a row, so the pool's one retry fails too
            let times = if kind == FaultKind::OutOfMemory && site == FaultSite::Alloc {
                2
            } else {
                1
            };
            e.faults()
                .inject(DeviceFault::at(site, 1, kind).times(times));
            let t0 = Instant::now();
            let r = run(&e);
            let fired = e.faults().fired();
            assert_eq!(
                fired.len() as u32,
                times,
                "{site:?} {kind:?}: fired {fired:?}"
            );
            let err = r.expect_err("an injected fault must fail the job");
            assert!(kind.matches(&err), "{site:?} {kind:?} gave {err:?}");
            table.push(format!(
                "{:>10} {:<22} -> {:<28} {:>5} ms",
                site.label(),
                format!("{kind:?}"),
                format!("{err:?}").chars().take(28).collect::<String>(),
                t0.elapsed().as_millis()
            ));
            // the device is fine afterwards
            e.faults().clear();
            e.watchdog().set_limit(Duration::from_secs(100));
            assert_eq!(
                run(&e),
                Ok(expected_bits()),
                "{site:?} {kind:?}: usable after"
            );
        }
    }
    // corrupt data on the device before the readback: the attempt finds a non-finite value
    e.faults()
        .inject(DeviceFault::at(FaultSite::Readback, 1, FaultKind::Corrupt));
    let err = run(&e).expect_err("NaN must fail the attempt");
    assert!(FaultKind::Corrupt.matches(&err), "{err:?}");
    assert_eq!(err, GpuError::NonFinite);
    table.push(format!("  readback Corrupt -> {err:?}"));
    assert_eq!(run(&e), Ok(expected_bits()));
    println!("{}", table.join("\n"));
    assert!(
        e.watchdog().fires() >= 6,
        "the stalls were caught by the watchdog"
    );
}

#[test]
fn a_simulated_device_loss_recreates_once_and_the_second_turns_off() {
    let _serial = serial();
    let e = open();
    let events: Arc<Mutex<Vec<LostEvent>>> = Arc::default();
    let sink = events.clone();
    e.set_lost_callback(Arc::new(move |ev: &LostEvent| {
        sink.lock().unwrap().push(ev.clone());
    }));
    assert_eq!(run(&e), Ok(expected_bits()));
    let first = e.device();

    // loss in the middle of a job (the wgpu device is destroyed at the first dispatch)
    e.faults().inject(DeviceFault::at(
        FaultSite::Dispatch,
        1,
        FaultKind::DeviceLost,
    ));
    assert_eq!(run(&e), Err(GpuError::DeviceLost));
    assert!(
        first.is_lost(),
        "the device-lost callback ran on the old device"
    );
    let rec = e.recovery();
    assert_eq!((rec.losses, rec.recreations, rec.off), (1, 1, false));
    assert_eq!(e.status().device_losses, 1);
    {
        let ev = events.lock().unwrap();
        assert_eq!(ev.len(), 1);
        assert!(ev[0].recreated && !ev[0].off, "{:?}", ev[0]);
        println!("first loss: {}", ev[0].text());
    }

    // the next job runs on a new device and gives the right bits
    let second = e.device();
    assert!(!Arc::ptr_eq(&first, &second), "a new device");
    assert!(!second.is_lost());
    let jobs = e.status().jobs_run;
    assert_eq!(run(&e), Ok(expected_bits()));
    assert_eq!(e.status().jobs_run, jobs + 1);
    assert_eq!(e.pool().stats().in_use_bytes, 0);

    // a loss between two jobs (here: of the new device) is the second loss: off
    second.device().destroy();
    let t0 = Instant::now();
    while !second.is_lost() && t0.elapsed() < Duration::from_secs(5) {
        // wgpu runs the lost callback inside a poll
        let _ = second.device().poll(wgpu::PollType::Poll);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(second.is_lost());
    assert_eq!(
        e.status().device_losses,
        2,
        "seen by the callback, not yet acted on"
    );
    assert_eq!(run(&e), Err(GpuError::DeviceLost));
    let rec = e.recovery();
    assert_eq!((rec.losses, rec.recreations, rec.off), (2, 1, true));
    assert!(e.is_off());
    {
        let ev = events.lock().unwrap();
        assert_eq!(ev.len(), 2);
        assert!(ev[1].off && !ev[1].recreated, "{:?}", ev[1]);
        println!("second loss: {}", ev[1].text());
    }
    // off: every later job ends at once, nothing is re-created again
    let t0 = Instant::now();
    assert_eq!(
        e.run(0, &mut |_gx: &mut dyn GpuCtx| Ok(())),
        Err(GpuError::DeviceLost)
    );
    assert_eq!(run(&e), Err(GpuError::DeviceLost));
    assert!(t0.elapsed() < Duration::from_secs(2));
    assert_eq!(e.recovery().recreations, 1);
    assert_eq!(e.status().device_losses, 2);
    assert_eq!(events.lock().unwrap().len(), 2);
}

// ---------------------------------------------------------------------------------------------
// watchdog
// ---------------------------------------------------------------------------------------------

const SLOW_WGSL: &str = r#"
struct Slow { iterations: u32, pad0: u32, pad1: u32, pad2: u32 };
@group(0) @binding(1) var<uniform> slow: Slow;
@group(0) @binding(2) var<storage, read_write> out_v: array<u32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    var h = p.x * 747796405u + p.y;
    for (var i = 0u; i < slow.iterations; i = i + 1u) {
        h = terrane_fmix(h ^ i);
    }
    out_v[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = h;
}
"#;

fn slow_job(
    iterations: u32,
    grid: [u32; 2],
) -> impl FnMut(&mut dyn GpuCtx) -> Result<(), GpuError> + Send {
    move |gx: &mut dyn GpuCtx| {
        let b = gx.alloc(grid[0], grid[1], 1)?;
        let p = gx.program("gp1b.slow", &[wgsl::COMMON, wgsl::HASH, SLOW_WGSL], "main")?;
        let u = [iterations, 0, 0, 0];
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], bytemuck::cast_slice(&u), grid)
    }
}

#[test]
fn a_stalled_checkpoint_ends_in_timeout() {
    let _serial = serial();
    let e = open();
    // the plan's limit for this adapter: 100 s on lavapipe (software)
    assert_eq!(
        e.watchdog().limit(),
        terrane_gpu::watchdog::limit_for(e.caps().kind)
    );
    // compile the slow pipeline first (its first dispatch on a software adapter is exempt)
    e.run(0, &mut slow_job(1, [8, 8])).unwrap();

    // 1. the lane stalls in a checkpoint (injected): Timeout at the limit
    e.watchdog().set_limit(Duration::from_millis(200));
    e.faults().inject(DeviceFault::at(
        FaultSite::Checkpoint,
        2,
        FaultKind::Stall(Duration::from_millis(500)),
    ));
    let t0 = Instant::now();
    assert_eq!(e.run(0, &mut slow_job(1, [64, 64])), Err(GpuError::Timeout));
    println!(
        "injected stall: Timeout after {} ms",
        t0.elapsed().as_millis()
    );
    assert_eq!(e.watchdog().fires(), 1);

    // 2. a strip that really runs longer than the limit on the device: the bounded wait ends
    // in Timeout (the job then waits for the queue to drain before it returns)
    e.watchdog().set_limit(Duration::from_millis(50));
    let t0 = Instant::now();
    let r = e.run(0, &mut slow_job(40_000, [256, 16]));
    let took = t0.elapsed();
    println!("slow strip: {r:?} after {} ms", took.as_millis());
    assert_eq!(r, Err(GpuError::Timeout));
    assert_eq!(e.watchdog().fires(), 2);

    // 3. the same work with the plan's limit finishes
    e.watchdog().set_limit(Duration::from_secs(100));
    e.run(0, &mut slow_job(40_000, [256, 16])).unwrap();
    assert_eq!(e.watchdog().fires(), 2);
    assert!(!e.watchdog().is_armed());
}

// ---------------------------------------------------------------------------------------------
// pool
// ---------------------------------------------------------------------------------------------

/// splitmix64
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

#[test]
fn the_pool_never_exceeds_the_budget_in_a_random_allocation_test() {
    let _serial = serial();
    let budget = 24 * MIB;
    let e = open_with(budget);
    let mut rng = Rng(0x6b1b);
    let mut max_seen = 0u64;
    let mut checked_zero = 0u32;
    for job in 0..60 {
        let n = 1 + rng.below(6) as usize;
        let sizes: Vec<u32> = (0..n)
            .map(|_| {
                // mostly small fields, sometimes one over the whole budget
                match rng.below(10) {
                    0 => 7 * MIB as u32,
                    1..=3 => 1 + rng.below(4096) as u32,
                    _ => 1 + rng.below(MIB) as u32,
                }
            })
            .collect();
        let upload_some = rng.below(2) == 0;
        let pool_ok = Arc::new(Mutex::new(Vec::<(u64, u64)>::new()));
        let seen = pool_ok.clone();
        let ex = e.clone();
        let mut zeros = 0u32;
        e.run(0, &mut |gx: &mut dyn GpuCtx| {
            for (i, &w) in sizes.iter().enumerate() {
                let b = if upload_some && i % 2 == 0 {
                    let data: Vec<u32> = (0..w).map(|k| k ^ 0x5a5a_5a5a).collect();
                    let b = gx.upload_raw(&data)?;
                    if w <= 4096 {
                        let back =
                            gx.readback(b, FieldKind::Scalar, Region::on_grid(1.0, 0, 0, w, 1))?;
                        let got: Vec<u32> = back.data().iter().map(|v| v.to_bits()).collect();
                        assert_eq!(got, data, "upload into a pooled buffer");
                    }
                    b
                } else {
                    let b = gx.alloc(w, 1, 1)?;
                    if w <= 4096 {
                        // a reused allocation is cleared: no data passes between jobs
                        let back =
                            gx.readback(b, FieldKind::Scalar, Region::on_grid(1.0, 0, 0, w, 1))?;
                        assert!(
                            back.data().iter().all(|v| v.to_bits() == 0),
                            "alloc is zero"
                        );
                        zeros += 1;
                    }
                    b
                };
                let _ = b;
                seen.lock()
                    .unwrap()
                    .push((ex.pool().bytes(), ex.pool().limit()));
            }
            Ok(())
        })
        .unwrap();
        checked_zero += zeros;
        for (bytes, limit) in pool_ok.lock().unwrap().iter() {
            assert!(bytes <= limit, "job {job}: pool {bytes} > limit {limit}");
            max_seen = max_seen.max(*bytes);
        }
        assert!(
            e.pool().bytes() <= e.pool().limit(),
            "job {job} after release"
        );
        assert_eq!(e.pool().stats().in_use_bytes, 0, "every lease came back");
        if rng.below(8) == 0 {
            e.shrink(rng.below(16) * MIB);
            assert!(e.pool().bytes() <= e.pool().cap());
            e.shrink(u64::MAX);
        }
    }
    let s = e.pool().stats();
    println!(
        "pool: limit {} MiB, max {:.1} MiB, {s:?}, zero checks {checked_zero}",
        budget >> 20,
        max_seen as f64 / MIB as f64
    );
    assert!(max_seen <= budget);
    assert!(s.hits > 0, "buffers were reused");
    assert!(s.evictions > 0, "LRU eviction happened");
    assert!(
        s.transient > 0,
        "allocations over the budget stayed outside the pool"
    );
    assert!(checked_zero > 0);
    assert_eq!(e.status().pool_bytes, e.pool().bytes());
}

#[test]
fn out_of_memory_empties_the_pool_and_retries_once() {
    let _serial = serial();
    let e = open();
    let grow = |e: &Arc<WgpuExecutor>| {
        e.run(0, &mut |gx: &mut dyn GpuCtx| {
            for w in [100_000u32, 200_000, 300_000] {
                gx.alloc(w, 1, 1)?;
            }
            Ok(())
        })
        .unwrap();
    };
    grow(&e);
    assert_eq!(e.pool().stats().idle_buffers, 3);
    // one out-of-memory answer: the pool empties itself and the retry works
    e.faults()
        .inject(DeviceFault::at(FaultSite::Alloc, 1, FaultKind::OutOfMemory));
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        gx.alloc(1_000_000, 1, 1).map(|_| ())
    })
    .unwrap();
    let s = e.pool().stats();
    assert_eq!(s.oom_retries, 1);
    assert_eq!(s.idle_buffers, 1, "only the new buffer is left");
    // two in a row: out of memory, and the pool is empty afterwards
    grow(&e);
    e.faults()
        .inject(DeviceFault::at(FaultSite::Alloc, 1, FaultKind::OutOfMemory).times(2));
    assert_eq!(
        e.run(0, &mut |gx: &mut dyn GpuCtx| gx
            .alloc(2_000_000, 1, 1)
            .map(|_| ())),
        Err(GpuError::OutOfMemory)
    );
    assert_eq!(e.pool().stats().oom_retries, 2);
    assert_eq!(e.pool().bytes(), 0);
    assert_eq!(run(&e), Ok(expected_bits()));
}

#[test]
fn shrink_limits_the_pool() {
    let _serial = serial();
    let e = shared();
    e.shrink(u64::MAX);
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        for _ in 0..4 {
            gx.alloc(1 << 20, 1, 1)?; // 4 MiB each
        }
        Ok(())
    })
    .unwrap();
    assert!(e.pool().bytes() >= 16 * MIB);
    e.shrink(5 * MIB);
    assert_eq!(e.pool().cap(), 5 * MIB);
    assert!(e.pool().bytes() <= 5 * MIB);
    assert_eq!(e.status().pool_bytes, e.pool().bytes());
    e.shrink(u64::MAX);
}

#[test]
fn the_limit_during_a_build_is_reported_and_holds_for_jobs() {
    let _serial = serial();
    let e = open();
    let before = 1024 * MIB;
    e.budget().set_limit(before);
    assert_eq!(e.status().budget_bytes, before);
    e.shrink(256 * MIB);
    assert_eq!(e.status().budget_bytes, 256 * MIB);
    // two jobs that fit the old limit do not fit the new one together
    let first = e.budget().try_reserve(200 * MIB).expect("the first job");
    assert!(e.budget().try_reserve(200 * MIB).is_none());
    e.shrink(u64::MAX);
    assert_eq!(e.status().budget_bytes, before);
    assert!(e.budget().try_reserve(200 * MIB).is_some());
    drop(first);
    // a job above the limit still runs, alone
    e.shrink(256 * MIB);
    e.run(1 << 30, &mut |_| Ok(())).expect("a large job");
    e.shrink(u64::MAX);
}

// ---------------------------------------------------------------------------------------------
// RAM budget
// ---------------------------------------------------------------------------------------------

#[test]
fn ram_charging_is_visible_in_the_budget() {
    let _serial = serial();
    let e = open();
    assert!(e.pool().host_memory(), "lavapipe: the pool is host memory");
    let ram = Budget::new(64 << 30);
    e.set_ram_budget(ram.clone());
    assert!(e.ram_budget().unwrap().same(&ram));
    let words = 1u32 << 20; // 4 MiB
    let class = size_class(u64::from(words) * 4, e.caps().max_buffer_size);
    let mut inside = 0u64;
    let r2 = ram.clone();
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        let b = gx.alloc(words, 1, 1)?;
        inside = r2.used();
        let data = vec![7u32; 1 << 18]; // 1 MiB upload: staging
        let u = gx.upload_raw(&data)?;
        let _ = gx.readback(u, FieldKind::Scalar, Region::on_grid(1.0, 0, 0, 1 << 18, 1))?;
        let _ = b;
        Ok(())
    })
    .unwrap();
    println!(
        "RAM: {} bytes during the job after the alloc, peak {}, now {}",
        inside,
        ram.peak(),
        ram.used()
    );
    assert!(inside >= class, "the pooled buffer is charged while in use");
    // pool buffers stay charged while idle; staging is gone
    assert_eq!(ram.used(), e.pool().stats().idle_bytes);
    // the peak saw the pool buffers plus upload and readback staging
    // (4 MiB alloc + 1 MiB upload buffer, 1 MiB upload staging, 1 MiB readback staging)
    assert!(ram.peak() >= class + size_class(1 << 20, u64::MAX) + (2 << 20));
    e.shrink(0);
    assert_eq!(ram.used(), 0, "evicted buffers give their RAM back");
}

#[test]
fn a_job_over_the_ram_limit_keeps_no_idle_buffers() {
    let _serial = serial();
    let e = open();
    let ram = Budget::new(1 << 30);
    e.set_ram_budget(ram.clone());
    let job = || {
        e.run(0, &mut |gx: &mut dyn GpuCtx| {
            gx.alloc(4 << 20, 1, 1).map(|_| ()) // 16 MiB
        })
        .unwrap();
        (e.pool().stats().idle_bytes, ram.used())
    };
    assert_eq!(
        job(),
        (16 * MIB, 16 * MIB),
        "enough memory: the buffer stays"
    );
    ram.set_cap(8 * MIB); // the computer has little free memory
    assert_eq!(job(), (0, 0), "too little memory: it goes back");
    ram.set_cap(u64::MAX);
    assert_eq!(job(), (16 * MIB, 16 * MIB));
}

// ---------------------------------------------------------------------------------------------
// heap query
// ---------------------------------------------------------------------------------------------

#[test]
fn the_heap_query_is_in_the_capability_record() {
    let _serial = serial();
    let e = shared();
    let dev = e.device();
    let q = dev.heap().clone();
    println!("{}", q.describe());
    match &q {
        HeapQuery::Known(i) => {
            assert!(!i.heaps.is_empty());
            assert!(e.caps().device_local_heap_bytes.is_some());
        }
        HeapQuery::Unknown(why) => {
            assert!(!why.is_empty());
            assert_eq!(e.caps().device_local_heap_bytes, None);
        }
    }
    assert_eq!(e.caps().device_local_heap_bytes, q.largest_device_local());
    let json = terrane_gpu::caps::to_json(e.caps());
    assert!(json.contains("device_local_heap_bytes"), "{json}");
    // the query itself never panics and gives the same answer twice
    let again = terrane_gpu::heap::query(dev.wgpu_adapter());
    assert_eq!(again.largest_device_local(), q.largest_device_local());
    // Auto budget from it
    let auto = WgpuExecutor::new(ExecutorOptions {
        choice: AdapterChoice::default().software_allowed(),
        ..ExecutorOptions::default()
    })
    .unwrap();
    assert_eq!(
        auto.budget().limit(),
        auto_budget(auto.caps().device_local_heap_bytes)
    );
    println!(
        "Auto budget on this adapter: {} MiB (heap {:?})",
        auto.budget().limit() >> 20,
        auto.caps().device_local_heap_bytes.map(|b| b >> 20)
    );
}
