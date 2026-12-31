//! GP1a definition of done on a real Vulkan device (lavapipe on the development machine):
//! one process, one device. Run with `--test-threads=1`:
//!
//! `tools/agent-env.sh GP1a gpu -- cargo test -p terrane-gpu --test runtime -- --test-threads=1 --nocapture`
//!
//! Owner: GP1a.

#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use terrane_core::ctx::{EvalCtx, MemBackend};
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::backend::{BackendSnapshot, CpuReason, JobSize, NodeQuery, run_node};
use terrane_core::eval::sched::{AtomicCancel, CancelFlag};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    AdapterKind, ComputePolicy, GpuBind, GpuCtx, GpuError, GpuExecutor, GpuKernel, GpuKernelSpec,
    GpuOutput, GpuSetup, GpuTol, MIN_PX_SOURCE, SelfTest, TolScale,
};
use terrane_core::gpu::wgsl::{
    self, HASH_SELFTEST_ENTRY, check_hash_selftest, hash_selftest_source,
};
use terrane_core::node::Node;
use terrane_core::ops::hash::{TEST_VECTORS, cell_words, hash, to_unit, u64_words};
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_core::spec::{NodeSpec, OutputSpec};
use terrane_gpu::adapter::AdapterChoice;
use terrane_gpu::caps;
use terrane_gpu::executor::{ExecutorOptions, WgpuExecutor};
use terrane_gpu::readback;

const BUDGET: u64 = 256 << 20;

/// The one executor (one device) of this test process.
static EXEC: LazyLock<Option<Arc<WgpuExecutor>>> = LazyLock::new(open);

fn open() -> Option<Arc<WgpuExecutor>> {
    let pool = EvalPool::new("terrane-eval", 2, 0).ok().map(Arc::new);
    WgpuExecutor::new(ExecutorOptions {
        choice: AdapterChoice::default().software_allowed(),
        budget: Some(BUDGET),
        strip_rows: None,
        eval_pool: pool,
    })
    .map(Arc::new)
}

fn exec() -> Arc<WgpuExecutor> {
    EXEC.clone().expect(
        "no Vulkan adapter: run through tools/agent-env.sh GP1a gpu (sets VK_ICD_FILENAMES to lavapipe)",
    )
}

fn row(w: u32) -> Region {
    Region::on_grid(1.0, 0, 0, w, 1)
}

fn bits(f: &Field) -> Vec<u32> {
    f.data().iter().map(|v| v.to_bits()).collect()
}

// ---------------------------------------------------------------------------------------------
// capability record
// ---------------------------------------------------------------------------------------------

#[test]
fn capability_record_prints_as_json() {
    let e = exec();
    let c = e.caps();
    let j = caps::to_json(c);
    println!("{j}");
    println!("{}", caps::summary_line(c));
    assert_eq!(caps::from_json(&j).unwrap(), *c);
    assert_eq!(
        c.kind,
        AdapterKind::Software,
        "lavapipe is a software adapter"
    );
    assert!(c.allow_software && c.usable());
    assert!(caps::problems(c).is_empty(), "{:?}", caps::problems(c));
    // the device got the adapter's own limits, not the defaults
    let dl = e.device().device().limits();
    assert_eq!(
        dl.max_storage_buffer_binding_size,
        c.max_storage_buffer_binding_size
    );
    assert_eq!(dl.max_buffer_size, c.max_buffer_size);
    assert!(!e.device().adapters().is_empty());
    let st = e.status();
    assert_eq!(st.adapter, c.adapter_name);
    assert_eq!(st.budget_bytes, BUDGET);
    assert_eq!(st.device_losses, 0);
}

#[test]
fn software_is_not_chosen_unless_allowed() {
    // Only lavapipe/llvmpipe are installed: without the switch nothing is chosen. No device is
    // opened by this check.
    let r = terrane_gpu::device::GpuDevice::open(&AdapterChoice::default());
    assert!(r.is_err());
    assert!(WgpuExecutor::new(ExecutorOptions::default()).is_none());
}

// ---------------------------------------------------------------------------------------------
// round trip
// ---------------------------------------------------------------------------------------------

const COPY_WGSL: &str = r#"
@group(0) @binding(2) var<storage, read> src: array<u32>;
@group(0) @binding(3) var<storage, read_write> dst: array<u32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = terrane_index(p, terrane_strip.grid.x, 1u, 0u);
    dst[i] = src[i];
}
"#;

#[test]
fn buffer_round_trip_returns_the_same_bits() {
    let e = exec();
    // every class of f32: zeros, subnormals, NaN payloads, infinities, plus a ramp of words
    let mut words: Vec<u32> = vec![
        0,
        0x8000_0000,
        1,
        0x807f_ffff,
        0x7f80_0000,
        0xff80_0000,
        0x7fc0_0000,
        0x7f80_0001,
        0xffff_ffff,
        0x7fbf_ffff,
        0x3f80_0000,
        0x4049_0fdb,
    ];
    words.extend((0..10_000u32).map(|i| i.wrapping_mul(0x9e37_79b9)));
    let n = words.len() as u32;
    let field = Field::from_fn(
        FieldKind::Color,
        Region::on_grid(0.5, -9, 3, 33, 17),
        |x, y, c| (x as f32 - 3.25) * 1e-3 + y as f32 * 7.5 + f32::from(c) * 1e30,
    );
    let mut direct = Vec::new();
    let mut through_shader = Vec::new();
    let mut field_back = None;
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        let b = gx.upload_raw(&words)?;
        direct = bits(&gx.readback(b, FieldKind::Scalar, row(n))?);
        let dst = gx.alloc(n, 1, 1)?;
        let p = gx.program("gp1a.copy", &[wgsl::COMMON, COPY_WGSL], "main")?;
        gx.dispatch_rows(
            p,
            &[GpuBind::read(b), GpuBind::read_write(dst)],
            &[],
            [n, 1],
        )?;
        through_shader = bits(&gx.readback(dst, FieldKind::Scalar, row(n))?);
        let fb = gx.upload(&field)?;
        field_back = Some(gx.readback(fb, FieldKind::Color, field.region)?);
        // an empty upload is fine and reads back empty
        let empty = gx.upload_raw(&[])?;
        assert!(
            gx.readback(empty, FieldKind::Scalar, row(0))?
                .data()
                .is_empty()
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(direct, words);
    assert_eq!(through_shader, words);
    assert!(field_back.unwrap().bits_eq(&field));
}

#[test]
fn crop_pass_reads_back_only_the_core() {
    let e = exec();
    let (w, h) = (45u32, 70u32); // two strips, odd sizes
    let padded = Field::from_fn(
        FieldKind::Vector2,
        Region::on_grid(1.0, -4, -4, w, h),
        |x, y, c| (y * 1000 + x) as f32 + f32::from(c) * 0.5,
    );
    let core = Region::on_grid(1.0, 0, 0, 37, 62);
    let got = {
        let mut out = None;
        e.run(0, &mut |gx: &mut dyn GpuCtx| {
            let b = gx.upload(&padded)?;
            // the padded buffer itself is refused by readback
            assert!(matches!(
                gx.readback(b, FieldKind::Vector2, core),
                Err(GpuError::Validation(_))
            ));
            out = Some(readback::readback_core(
                gx,
                b,
                [w, h],
                FieldKind::Vector2,
                [4, 4],
                core,
            )?);
            Ok(())
        })
        .unwrap();
        out.unwrap()
    };
    let want = padded.crop(&core).unwrap();
    assert!(got.bits_eq(&want) || bits(&got) == bits(&want));
}

/// A read larger than one staging buffer, two times (the buffers are used again), and with
/// strips that follow the measured time: every bit arrives.
#[test]
fn a_large_read_comes_back_in_parts() {
    let e = open().unwrap(); // its own: other tests count strips of a fixed height
    e.set_pacing(true);
    let r = Region::on_grid(1.0, 0, 0, 1500, 2100); // 12 MiB
    assert!(r.pixel_count() * 4 > readback::STAGING_BYTES);
    let f = Field::from_fn(FieldKind::Height, r, |x, y, _| (y * 1500 + x) as f32);
    for _ in 0..2 {
        let mut out = None;
        e.run(0, &mut |gx: &mut dyn GpuCtx| {
            let b = gx.upload(&f)?;
            let size = [r.w, r.h];
            let kind = FieldKind::Height;
            out = Some(readback::readback_core(gx, b, size, kind, [0, 0], r)?);
            Ok(())
        })
        .unwrap();
        assert_eq!(bits(&out.unwrap()), bits(&f));
    }
}

// ---------------------------------------------------------------------------------------------
// WGSL hash of core::gpu on the device
// ---------------------------------------------------------------------------------------------

#[test]
fn wgsl_hash_matches_the_shared_test_vectors_on_the_device() {
    // the table covers cells beyond 2^32 and negative cells
    assert!(
        TEST_VECTORS
            .iter()
            .any(|v| v.ix.unsigned_abs() > 1 << 32 || v.iy.unsigned_abs() > 1 << 32)
    );
    assert!(TEST_VECTORS.iter().any(|v| v.ix < 0 || v.iy < 0));
    let e = exec();
    let n = TEST_VECTORS.len() as u32;
    let mut out = Vec::new();
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        let b = gx.alloc(n, 1, 1)?;
        let p = gx.program(
            "gp1a.hash_selftest",
            &[hash_selftest_source()],
            HASH_SELFTEST_ENTRY,
        )?;
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &[], [n, 1])?;
        out = bits(&gx.readback(b, FieldKind::Scalar, row(n))?);
        Ok(())
    })
    .unwrap();
    check_hash_selftest(&out).unwrap();
    for (v, got) in TEST_VECTORS.iter().zip(&out) {
        assert_eq!(hash(v.seed, v.salt, v.ix, v.iy, v.round), *got);
    }
}

// ---------------------------------------------------------------------------------------------
// strips
// ---------------------------------------------------------------------------------------------

const MARK_WGSL: &str = r#"
@group(0) @binding(2) var<storage, read_write> hits: array<u32>;
@group(0) @binding(3) var<storage, read_write> strip_of: array<u32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = terrane_index(p, terrane_strip.grid.x, 1u, 0u);
    hits[i] = hits[i] + 1u;
    strip_of[i] = terrane_strip.row0;
}
"#;

#[test]
fn no_dispatch_covers_more_than_one_strip() {
    let e = exec();
    assert_eq!(e.strip_rows(), 64);
    let (w, h) = (37u32, 300u32);
    let before = e.stats();
    let (mut hits, mut strip_of) = (Vec::new(), Vec::new());
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        let a = gx.alloc(w, h, 1)?;
        let b = gx.alloc(w, h, 1)?;
        let p = gx.program("gp1a.mark", &[wgsl::COMMON, MARK_WGSL], "main")?;
        gx.dispatch_rows(
            p,
            &[GpuBind::read_write(a), GpuBind::read_write(b)],
            &[],
            [w, h],
        )?;
        let r = Region::on_grid(1.0, 0, 0, w, h);
        hits = bits(&gx.readback(a, FieldKind::Scalar, r)?);
        strip_of = bits(&gx.readback(b, FieldKind::Scalar, r)?);
        Ok(())
    })
    .unwrap();
    let after = e.stats();
    // The executor is shared by the tests of this file, which run in parallel under a plain
    // `cargo test`: other tests' dispatches may land between the two snapshots, so the count is
    // a lower bound here; the strip ids below show the exact split (300 rows = 4 x 64 + 44).
    assert!(
        after.dispatches - before.dispatches >= 5,
        "300 rows = 4 x 64 + 44"
    );
    assert!(after.max_rows_per_dispatch <= 64);
    assert!(
        hits.iter().all(|&v| v == 1),
        "every pixel written exactly once"
    );
    for y in 0..h {
        assert_eq!(strip_of[(y * w) as usize], y / 64 * 64);
    }
    let strips: std::collections::BTreeSet<u32> = strip_of.iter().copied().collect();
    assert_eq!(
        strips.into_iter().collect::<Vec<_>>(),
        vec![0, 64, 128, 192, 256]
    );
    println!("longest strip so far: {} us", after.max_strip_us);
}

// ---------------------------------------------------------------------------------------------
// budget
// ---------------------------------------------------------------------------------------------

#[test]
fn a_job_over_the_budget_waits() {
    let e = exec();
    let held = e.budget().try_reserve(200 << 20).unwrap();
    let started = Arc::new(AtomicBool::new(false));
    let (e2, s2) = (e.clone(), started.clone());
    let t = std::thread::spawn(move || {
        let t0 = Instant::now();
        let r = e2.run(100 << 20, &mut |gx: &mut dyn GpuCtx| {
            s2.store(true, Ordering::SeqCst);
            let b = gx.upload_raw(&[1, 2, 3])?;
            assert_eq!(
                bits(&gx.readback(b, FieldKind::Scalar, row(3))?),
                vec![1, 2, 3]
            );
            Ok(())
        });
        (r, t0.elapsed())
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !started.load(Ordering::SeqCst),
        "the job must wait for the budget"
    );
    drop(held);
    let (r, waited) = t.join().unwrap();
    r.unwrap();
    assert!(started.load(Ordering::SeqCst));
    assert!(waited >= Duration::from_millis(250));
    assert_eq!(e.budget().used(), 0);
    // a job that fits runs at once
    let t0 = Instant::now();
    e.run(10 << 20, &mut |_gx: &mut dyn GpuCtx| Ok(())).unwrap();
    assert!(t0.elapsed() < Duration::from_secs(5));
}

// ---------------------------------------------------------------------------------------------
// validation errors
// ---------------------------------------------------------------------------------------------

const WRITES_BINDING_2: &str = r#"
@group(0) @binding(2) var<storage, read_write> out_v: array<f32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    out_v[terrane_pixel(gid).x] = 1.0;
}
"#;

const NEEDS_BIG_UNIFORM: &str = r#"
struct U { a: vec4<u32>, b: vec4<u32> };
@group(0) @binding(1) var<uniform> u: U;
@group(0) @binding(2) var<storage, read_write> out_v: array<u32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    out_v[terrane_pixel(gid).x] = u.b.w;
}
"#;

fn run_err(
    e: &WgpuExecutor,
    f: &mut (dyn FnMut(&mut dyn GpuCtx) -> Result<(), GpuError> + Send),
) -> GpuError {
    let mut job = |gx: &mut dyn GpuCtx| f(gx);
    e.run(0, &mut job).unwrap_err()
}

#[test]
fn validation_errors_map_to_gpu_error_validation() {
    let e = exec();
    // WGSL that does not compile
    let err = run_err(&e, &mut |gx| {
        gx.program("gp1a.broken", &["fn main( {"], "main")?;
        Ok(())
    });
    println!("broken WGSL: {err}");
    assert!(matches!(err, GpuError::Validation(_)));
    // an entry point that does not exist
    let err = run_err(&e, &mut |gx| {
        let b = gx.alloc(8, 1, 1)?;
        let p = gx.program("gp1a.w2", &[wgsl::COMMON, WRITES_BINDING_2], "nope")?;
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &[], [8, 1])
    });
    assert!(matches!(err, GpuError::Validation(_)), "{err:?}");
    // the shader writes a buffer bound read-only
    let err = run_err(&e, &mut |gx| {
        let b = gx.alloc(8, 1, 1)?;
        let p = gx.program("gp1a.w2", &[wgsl::COMMON, WRITES_BINDING_2], "main")?;
        gx.dispatch_rows(p, &[GpuBind::read(b)], &[], [8, 1])
    });
    println!("read-only binding written: {err}");
    assert!(matches!(err, GpuError::Validation(_)), "{err:?}");
    // a buffer missing from the binds
    let err = run_err(&e, &mut |gx| {
        let p = gx.program("gp1a.w2", &[wgsl::COMMON, WRITES_BINDING_2], "main")?;
        gx.dispatch_rows(p, &[], &[], [8, 1])
    });
    assert!(matches!(err, GpuError::Validation(_)), "{err:?}");
    // uniforms shorter than the shader's block
    let err = run_err(&e, &mut |gx| {
        let b = gx.alloc(8, 1, 1)?;
        let p = gx.program("gp1a.big_u", &[wgsl::COMMON, NEEDS_BIG_UNIFORM], "main")?;
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &[0u8; 16], [8, 1])
    });
    assert!(matches!(err, GpuError::Validation(_)), "{err:?}");
    // unknown handles, too many buffers, a short readback
    let err = run_err(&e, &mut |gx| {
        gx.readback(
            terrane_core::gpu::types::GpuBuf::from_raw(99),
            FieldKind::Height,
            row(1),
        )?;
        Ok(())
    });
    assert!(matches!(err, GpuError::Validation(_)));
    let err = run_err(&e, &mut |gx| {
        let b = gx.alloc(1, 1, 1)?;
        let p = gx.program("gp1a.w2", &[wgsl::COMMON, WRITES_BINDING_2], "main")?;
        gx.dispatch_rows(p, &[GpuBind::read(b); 9], &[], [8, 1])
    });
    assert!(matches!(err, GpuError::Validation(_)));
    let err = run_err(&e, &mut |gx| {
        gx.dispatch_rows(
            terrane_core::gpu::types::GpuProg::from_raw(7),
            &[],
            &[],
            [1, 1],
        )
    });
    assert!(matches!(err, GpuError::Validation(_)));
    // a panic on the lane is a validation error, not a crash
    let err = run_err(&e, &mut |_gx| panic!("kernel bug"));
    assert!(matches!(err, GpuError::Validation(ref m) if m.contains("kernel bug")));
    // with the right uniforms the same program runs, and the device is still fine
    let mut words = Vec::new();
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        let b = gx.alloc(8, 1, 1)?;
        let p = gx.program("gp1a.big_u", &[wgsl::COMMON, NEEDS_BIG_UNIFORM], "main")?;
        let mut u = [0u8; 32];
        u[28..32].copy_from_slice(&77u32.to_le_bytes());
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &u, [8, 1])?;
        words = bits(&gx.readback(b, FieldKind::Scalar, row(8))?);
        Ok(())
    })
    .unwrap();
    assert_eq!(words, vec![77; 8]);
    assert_eq!(e.device().errors().take(), None);
}

#[test]
fn buffers_over_the_binding_limit_are_refused() {
    let e = exec();
    let c = e.caps().clone();
    let too_big = c.max_storage_buffer_binding_size.min(c.max_buffer_size) / 4 + 1;
    let w = u32::try_from(too_big.div_ceil(4)).unwrap_or(u32::MAX);
    let err = run_err(&e, &mut |gx| {
        gx.alloc(w, 4, 1)?;
        Ok(())
    });
    assert_eq!(err, GpuError::Unsupported);
}

// ---------------------------------------------------------------------------------------------
// program cache
// ---------------------------------------------------------------------------------------------

#[test]
fn programs_are_cached_by_the_hash_of_their_wgsl() {
    let e = exec();
    let job = |gx: &mut dyn GpuCtx| -> Result<(), GpuError> {
        let a = gx.program("gp1a.copy", &[wgsl::COMMON, COPY_WGSL], "main")?;
        let b = gx.program("gp1a.copy.again", &[wgsl::COMMON, COPY_WGSL], "main")?;
        assert_eq!(a, b, "same WGSL and entry: same program");
        let s = gx.alloc(4, 1, 1)?;
        let d = gx.alloc(4, 1, 1)?;
        gx.dispatch_rows(a, &[GpuBind::read(s), GpuBind::read_write(d)], &[], [4, 1])
    };
    e.run(0, &mut { job }).unwrap();
    let (m, p) = (e.device().cached_programs(), e.device().cached_pipelines());
    e.run(0, &mut { job }).unwrap();
    assert_eq!(e.device().cached_programs(), m);
    assert_eq!(e.device().cached_pipelines(), p);
}

// ---------------------------------------------------------------------------------------------
// cancel between strips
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
        let p = gx.program("gp1a.slow", &[wgsl::COMMON, wgsl::HASH, SLOW_WGSL], "main")?;
        let u = [iterations, 0, 0, 0];
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], bytemuck::cast_slice(&u), grid)
    }
}

#[test]
fn cancel_between_strips_works_and_its_latency_is_measured() {
    let e = exec();
    let iterations = 400;
    let w = 256;
    // warm up: compile the program and time one strip
    let mut warm = slow_job(iterations, [w, 64]);
    e.run(0, &mut warm).unwrap();
    let t0 = Instant::now();
    e.run(0, &mut warm).unwrap();
    let strip = t0.elapsed();
    let strips = 32u32;
    let grid = [w, 64 * strips];
    let wait = (strip * 3).max(Duration::from_millis(20));
    let mut latencies = Vec::new();
    for trial in 0..5u32 {
        let before = e.stats();
        let cancel = Arc::new(AtomicCancel::<AtomicBool>::new());
        let (e2, c2) = (e.clone(), cancel.clone());
        let t = std::thread::spawn(move || {
            let mut job = slow_job(iterations, grid);
            let r = e2.run_with_cancel(0, c2.as_ref(), &mut job);
            (r, Instant::now())
        });
        // vary the moment inside a strip
        std::thread::sleep(wait + strip * trial / 5);
        let at = Instant::now();
        cancel.cancel();
        let (r, done) = t.join().unwrap();
        let latency = done.saturating_duration_since(at);
        let ran = e.stats().dispatches - before.dispatches;
        assert_eq!(r, Err(GpuError::Cancelled));
        assert!(
            ran < u64::from(strips),
            "cancel must stop before the last strip"
        );
        assert!(latency < strip * 2 + Duration::from_millis(100));
        assert!(latency < Duration::from_secs(1), "the 1 s cancel gate");
        latencies.push(latency);
    }
    latencies.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!(
        "cancel latency on {} (LP_NUM_THREADS={:?}): min {:.2} ms, median {:.2} ms, max {:.2} ms over 5 trials; one {w}x64 strip of {iterations} iterations: {:.1} ms",
        e.caps().adapter_name,
        std::env::var("LP_NUM_THREADS").ok(),
        ms(latencies[0]),
        ms(latencies[2]),
        ms(latencies[4]),
        ms(strip)
    );
    // cancel_current() on the executor does the same; the next job is not affected
    let (e3, done3) = (e.clone(), Arc::new(AtomicUsize::new(0)));
    let d3 = done3.clone();
    let t = std::thread::spawn(move || {
        let mut job = slow_job(iterations, grid);
        let r = e3.run(0, &mut job);
        d3.store(1, Ordering::SeqCst);
        r
    });
    std::thread::sleep(wait);
    e.cancel_current();
    assert_eq!(t.join().unwrap(), Err(GpuError::Cancelled));
    assert_eq!(done3.load(Ordering::SeqCst), 1);
    e.run(0, &mut |_gx: &mut dyn GpuCtx| Ok(())).unwrap();
    // a request that is already cancelled never starts
    let c: AtomicCancel = AtomicCancel::new();
    c.cancel();
    assert!(c.is_cancelled());
    let mut job = slow_job(iterations, [8, 8]);
    assert_eq!(e.run_with_cancel(0, &c, &mut job), Err(GpuError::Cancelled));
}

// ---------------------------------------------------------------------------------------------
// gx.cpu runs in the evaluation pool
// ---------------------------------------------------------------------------------------------

#[test]
fn cpu_parts_run_in_the_evaluation_pool() {
    let e = exec();
    let mut name = String::new();
    let mut sum = 0u64;
    e.run(0, &mut |gx: &mut dyn GpuCtx| {
        gx.cpu(&mut || {
            name = std::thread::current().name().unwrap_or("").to_string();
            sum = (1..=100u64).sum();
        });
        Ok(())
    })
    .unwrap();
    assert!(name.starts_with("terrane-eval"), "ran on `{name}`");
    assert_eq!(sum, 5050);
    assert!(e.stats().cpu_calls >= 1);
}

// ---------------------------------------------------------------------------------------------
// the engine side with the real executor: plan refusal and a kernel run through run_node
// ---------------------------------------------------------------------------------------------

static SPEC: NodeSpec = NodeSpec {
    impl_version: 1,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("gp1atest.noise", "Test Noise", "test")
};

fn value(seed: u64, ix: i64, iy: i64) -> f32 {
    to_unit(hash(seed, 0, ix, iy, 0)) * 100.0
}

struct NoiseNode;
impl Node for NoiseNode {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let [ox, oy] = ctx.world_px();
        let seed = ctx.seed();
        ctx.set(
            "height",
            Field::from_fn(FieldKind::Height, r, |x, y, _| {
                value(seed, ox + i64::from(x), oy + i64::from(y))
            }),
        );
        Ok(())
    }
}

const NOISE_WGSL: &str = r#"
struct NoiseUniforms { origin_x: vec2<u32>, origin_y: vec2<u32>, seed: vec2<u32>, pad: vec2<u32> };
@group(0) @binding(1) var<uniform> u: NoiseUniforms;
@group(0) @binding(2) var<storage, read_write> out_height: array<f32>;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let ix = cell_add(u.origin_x, cell_from_u32(p.x));
    let iy = cell_add(u.origin_y, cell_from_u32(p.y));
    out_height[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] =
        terrane_to_unit(terrane_hash(u.seed, 0u, ix, iy, 0u)) * 100.0;
}
"#;

static OUTS: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];
static KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTS,
    min_px: MIN_PX_SOURCE,
    ..GpuKernelSpec::new("gp1atest.noise", 1, 1)
};

struct NoiseKernel;
impl GpuKernel for NoiseKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &KSPEC
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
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
            "gp1atest.noise",
            &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, NOISE_WGSL],
            "main",
        )?;
        gx.dispatch_rows(p, &[GpuBind::read_write(b)], &uni, [r.w, r.h])?;
        let f = gx.readback(b, FieldKind::Height, r)?;
        ctx.set("height", f);
        Ok(())
    }
}

static KERNEL: NoiseKernel = NoiseKernel;
static PARAMS: LazyLock<Params> = LazyLock::new(Params::default);

fn setup() -> GpuSetup {
    let e = exec();
    e.set_selftest(KSPEC.type_id, KSPEC.kernel_version, SelfTest::Passed);
    let mut reg = GpuRegistry::with_specs([&SPEC]);
    reg.attach(&KERNEL);
    GpuSetup::new(
        e,
        Arc::new(reg),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    )
    .with_strict(true)
}

#[test]
fn a_job_over_the_binding_limit_is_refused_in_the_plan() {
    let s = setup();
    let q = NodeQuery::eval(&SPEC, &PARAMS, &["height"]);
    let ok = BackendSnapshot::take(Some(&s), JobSize::new(2048, 2048)).plan(&q);
    assert!(ok.is_gpu(), "{ok:?}");
    let c = s.executor.caps();
    // the smallest square whose one f32 buffer is above the binding or buffer limit
    let limit = c.max_storage_buffer_binding_size.min(c.max_buffer_size);
    let side = (((limit / 4) as f64).sqrt() as u32).saturating_add(2);
    let big = BackendSnapshot::take(Some(&s), JobSize::new(side, side)).plan(&q);
    assert!(!big.is_gpu());
    assert!(
        matches!(big.cpu_reason, Some(CpuReason::TooLarge { .. })),
        "{:?}",
        big.cpu_reason
    );
    // a kernel whose self-test is not passed on this adapter stays on the CPU
    let e = exec();
    e.set_selftest(KSPEC.type_id, KSPEC.kernel_version, SelfTest::Failed);
    let off = BackendSnapshot::take(Some(&s), JobSize::new(2048, 2048)).plan(&q);
    assert_eq!(off.cpu_reason, Some(CpuReason::SelfTestFailed));
    e.set_selftest(KSPEC.type_id, KSPEC.kernel_version, SelfTest::Passed);
}

#[test]
fn a_kernel_runs_through_run_node_and_matches_the_cpu_bits() {
    let s = setup();
    let snap = BackendSnapshot::take(Some(&s), JobSize::new(2048, 2048));
    let q = NodeQuery::eval(&SPEC, &PARAMS, &["height"]);
    let region = Region::on_grid(2.0, -37, 1 << 33, 200, 150);
    let mut gpu = MemBackend::new(&SPEC, region)
        .with_seed(0x5eed_0001)
        .want(&["height"]);
    let rep = run_node(&snap, &q, &NoiseNode, &mut gpu).unwrap();
    assert!(rep.decision.is_gpu());
    assert_eq!(rep.gpu_attempts, 1);
    let mut cpu = MemBackend::new(&SPEC, region)
        .with_seed(0x5eed_0001)
        .want(&["height"]);
    cpu.run(&NoiseNode).unwrap();
    let get = |b: &MemBackend| match b.output("height") {
        Some(Data::Field(f)) => bits(f),
        _ => Vec::new(),
    };
    assert_eq!(get(&gpu).len(), 200 * 150);
    assert_eq!(get(&gpu), get(&cpu), "integer hash: bit-equal on lavapipe");
}

// ---------------------------------------------------------------------------------------------
// no Vulkan adapter: the constructor returns None (child process with no Vulkan driver)
// ---------------------------------------------------------------------------------------------

const CHILD_ENV: &str = "TERRANE_GP1A_CHILD";

#[test]
fn child_no_vulkan() {
    if std::env::var(CHILD_ENV).as_deref() != Ok("no-vulkan") {
        return;
    }
    let opts = ExecutorOptions {
        choice: AdapterChoice::default().software_allowed(),
        ..ExecutorOptions::default()
    };
    assert!(terrane_gpu::adapter::list_adapters().is_empty());
    assert!(WgpuExecutor::new(opts.clone()).is_none());
    let err = WgpuExecutor::open(opts).unwrap_err();
    println!("no-vulkan child: {err}");
    assert!(err.to_string().contains("no Vulkan adapter"));
}

#[test]
fn without_a_vulkan_adapter_the_constructor_returns_none() {
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new(exe)
        .args([
            "child_no_vulkan",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, "no-vulkan")
        .env("VK_ICD_FILENAMES", "/nonexistent/terrane-no-icd.json")
        .env("VK_DRIVER_FILES", "/nonexistent/terrane-no-icd.json")
        .env_remove("VK_ADD_DRIVER_FILES")
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "child failed:\n{text}");
    assert!(
        text.contains("no-vulkan child: no Vulkan adapter"),
        "{text}"
    );
    assert!(!text.contains("panicked"), "{text}");
}
