//! ops::par and eval::threads: determinism across thread counts and the thread rules of plan 2.9
//! (MT1a definition of done).
//!
//! Tests that change process-wide state (global pool, priorities, environment) run in a child
//! process: the test re-runs this binary with `TERRANE_PAR_CHILD=<test name>` and checks its exit.
#![allow(clippy::disallowed_methods)] // rayon::current_num_threads is what these tests check
#![allow(clippy::unwrap_used)] // test helpers

use std::process::Command;

use terrane_core::eval::threads::{
    self, EvalPool, IoThreads, Role, ThreadPlan, ThreadRequest, ThreadRuntime, ThreadSetting,
};
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::hash::hash_unit;
use terrane_core::ops::par;
use terrane_core::region::Region;

const COUNTS: [u32; 4] = [1, 2, 4, 7];
const CHILD_ENV: &str = "TERRANE_PAR_CHILD";

fn pools() -> Vec<EvalPool> {
    COUNTS
        .iter()
        .map(|&n| EvalPool::new("terrane-det", n, 0).unwrap())
        .collect()
}

/// Values over many orders of magnitude, so a different summation order changes the bits.
fn value(ix: i64, iy: i64) -> f32 {
    let u = hash_unit(7, 1, ix, iy, 0);
    let e = (hash_unit(7, 2, ix, iy, 0) * 12.0) as i32 - 6;
    (u - 0.5) * 10f32.powi(e) // test-only maths; results are compared with themselves
}

fn same_for_all<T: PartialEq + std::fmt::Debug + Send>(f: impl Fn() -> T + Send + Sync) -> T {
    let ps = pools();
    let first = ps[0].install(&f);
    for p in &ps[1..] {
        assert_eq!(p.install(&f), first, "differs at {} threads", p.threads());
    }
    first
}

#[test]
fn map_reduce_same_bits_for_1_2_4_7_threads() {
    let (w, h) = (300u32, 517u32);
    let bits = same_for_all(|| {
        par::map_reduce(
            h,
            |rows| {
                let mut s = 0.0f32;
                for y in rows {
                    for x in 0..w {
                        s += value(x as i64, y as i64);
                    }
                }
                s
            },
            |a, b| a + b,
        )
        .to_bits()
    });
    // The sum is a real number, not a degenerate one.
    assert!(f32::from_bits(bits).is_finite() && bits != 0);
}

#[test]
fn map_chunks_same_bits_for_1_2_4_7_threads() {
    let n = 100_003usize;
    let sums = same_for_all(|| {
        par::map_chunks(n, 997, |r| {
            r.map(|i| value(i as i64, -(i as i64)) as f64)
                .sum::<f64>()
                .to_bits()
        })
    });
    assert_eq!(sums.len(), n.div_ceil(997));
}

#[test]
fn for_blocks_collect_same_bits_for_1_2_4_7_threads() {
    let r = Region::on_grid(2.0, -37, 91, 211, 150);
    let out = same_for_all(|| {
        let parts = par::for_blocks_collect(r, 64, |id, part| {
            let [x0, y0] = part.world_px();
            let mut rng = terrane_core::ops::hash::BlockRng::new(11, 3, id.bx, id.by);
            let mut s = 0.0f32;
            for y in 0..part.h as i64 {
                for x in 0..part.w as i64 {
                    s += value(x0 + x, y0 + y) * rng.next_unit();
                }
            }
            s
        });
        let total = parts.iter().fold(0.0f32, |a, b| a + b);
        (
            parts.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            total.to_bits(),
        )
    });
    assert_eq!(out.0.len(), par::blocks(r, 64).len());
}

#[test]
fn for_rows_mut_n_disjoint_bands_of_three_fields() {
    let reg = |w| Region::on_grid(1.0, 0, 0, w, 77);
    let ps = pools();
    let mut results = Vec::new();
    for p in &ps {
        let mut a = Field::new(FieldKind::Height, reg(40));
        let mut b = Field::with_channels(FieldKind::Height, reg(40), 2);
        let mut c = Field::new(FieldKind::Mask, reg(13));
        p.install(|| {
            // No unsafe code: each band gets its own mutable slices of all three fields.
            par::for_rows_mut_n(&mut [&mut a, &mut b, &mut c], |rows, s| {
                let [sa, sb, sc] = s else {
                    panic!("three slices")
                };
                for (k, v) in sa.iter_mut().enumerate() {
                    *v = rows.start as f32 + k as f32;
                }
                sb.fill(rows.end as f32);
                sc.fill(rows.len() as f32);
            });
        });
        for y in 0..77u32 {
            let band = y / par::BAND_ROWS;
            let r = par::band_rows(band, 77);
            assert_eq!(b.get(39, y, 1), Some(r.end as f32));
            assert_eq!(c.get(12, y, 0), Some(r.len() as f32));
            let k = (y - r.start) * 40 + 5;
            assert_eq!(a.get(5, y, 0), Some(r.start as f32 + k as f32));
        }
        results.push((a, b, c));
    }
    for r in &results[1..] {
        assert!(r.0.bits_eq(&results[0].0) && r.1.bits_eq(&results[0].1));
        assert!(r.2.bits_eq(&results[0].2));
    }
}

#[test]
fn sort_by_key_same_order_for_every_thread_count() {
    let v: Vec<(u16, u32)> = (0..200_000u32)
        .map(|i| ((hash_unit(5, 0, i as i64, 0, 0) * 50.0) as u16, i))
        .collect();
    let sorted = same_for_all(|| {
        let mut w = v.clone();
        par::sort_by_key(&mut w, |p| p.0);
        w
    });
    let mut want = v.clone();
    want.sort_by_key(|p| p.0);
    assert_eq!(sorted, want);
}

// ---- child-process tests ----

/// In the parent: re-runs this test in a child with `env`, asserts success, returns false.
/// In the child: returns true (the caller then runs the real body).
fn in_child(name: &str, env: &[(&str, &str)]) -> bool {
    if std::env::var(CHILD_ENV).as_deref() == Ok(name) {
        return true;
    }
    let exe = std::env::current_exe().expect("test binary path");
    let mut cmd = Command::new(exe);
    cmd.args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, name);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run child test");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "child {name} failed:\n{text}");
    assert!(
        text.contains("1 passed"),
        "child {name} ran no test:\n{text}"
    );
    false
}

#[test]
fn rayon_num_threads_is_ignored() {
    if !in_child(
        "rayon_num_threads_is_ignored",
        &[("RAYON_NUM_THREADS", "5")],
    ) {
        return;
    }
    assert_eq!(std::env::var("RAYON_NUM_THREADS").as_deref(), Ok("5"));
    let plan = ThreadPlan::resolve(
        &ThreadRequest {
            cli: Some(ThreadSetting::Count(2)),
            ..ThreadRequest::from_process(Role::Cli)
        },
        4,
    )
    .unwrap();
    assert_eq!(plan.threads, 2);
    let rt = ThreadRuntime::start(plan).unwrap();
    assert!(rt.global_pool_built());
    assert_eq!(rt.eval_pool().install(rayon::current_num_threads), 2);
    // Outside any pool: the global pool, built with one thread.
    assert_eq!(rayon::current_num_threads(), 1);
    // A default pool would read RAYON_NUM_THREADS; ours did not.
    assert_eq!(
        EvalPool::new("terrane-x", 3, 0)
            .unwrap()
            .install(rayon::current_num_threads),
        3
    );
}

#[test]
fn only_named_threads_exist() {
    if !in_child("only_named_threads_exist", &[]) {
        return;
    }
    // Before: the main thread and the test thread of the harness.
    let before = threads::process_thread_names();
    assert!(
        before.len() <= 2,
        "unexpected threads before start: {before:?}"
    );
    let plan = ThreadPlan::resolve(&ThreadRequest::new(Role::AppPreview), 4).unwrap();
    let rt = ThreadRuntime::start(plan).unwrap();
    // An export-like run: parallel work in the evaluation pool, then in the solo preview pool,
    // a stray ops::par call outside any pool (global pool), and file writes on the IO threads.
    let dir = tempfile::tempdir().unwrap();
    let sum = rt
        .eval_pool()
        .install(|| par::map_reduce(512, |r| r.len() as u64, |a, b| a + b));
    assert_eq!(sum, 512);
    rt.set_build_running(true);
    assert_eq!(rt.preview_pool().threads(), 1);
    rt.preview_pool().install(|| par::for_rows(100, |_| {}));
    rt.set_build_running(false);
    par::for_each_chunk(1000, 10, |_| {});
    let tickets: Vec<_> = (0..8)
        .map(|i| {
            let p = dir.path().join(format!("t{i}.bin"));
            rt.io().submit(move || std::fs::write(p, [i as u8; 4096]))
        })
        .collect();
    for t in tickets {
        t.wait().unwrap().unwrap();
    }
    // A new thread carries its creator's name until its own start code renames it, and a pool
    // returns before all its threads have started; so wait (up to 5 s) until every thread is
    // past that point. (Without the wait this test failed about 2 times in 100.)
    let new_threads = || {
        let mut after = threads::process_thread_names();
        for b in &before {
            if let Some(i) = after.iter().position(|a| a == b) {
                after.remove(i);
            }
        }
        after
    };
    let t0 = std::time::Instant::now();
    let mut after = new_threads();
    while after.iter().any(|n| !n.starts_with("terrane-"))
        && t0.elapsed() < std::time::Duration::from_secs(5)
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
        after = new_threads();
    }
    let unnamed: Vec<_> = after
        .iter()
        .filter(|n| !n.starts_with("terrane-"))
        .collect();
    assert!(
        unnamed.is_empty(),
        "threads without a terrane name: {unnamed:?} (before the start: {before:?})"
    );
    // 3 eval + 1 solo + 1 global + 2 IO.
    assert_eq!(after.len(), 7, "{after:?}");
    assert_eq!(
        after
            .iter()
            .filter(|n| n.starts_with("terrane-eval-"))
            .count(),
        3
    );
    assert_eq!(
        after
            .iter()
            .filter(|n| n.starts_with("terrane-io-"))
            .count(),
        2
    );
}

#[test]
fn low_priority_never_fails() {
    if !in_child("low_priority_never_fails", &[]) {
        return;
    }
    let plan = ThreadPlan::resolve(&ThreadRequest::new(Role::BuildChild), 4).unwrap();
    assert!(plan.low_priority);
    let rt = ThreadRuntime::start(plan).unwrap();
    let rep = rt.low_priority().expect("report");
    // Raising nice is always allowed; the idle IO class is accepted with or without BFQ (it only
    // has an effect with BFQ). Refusals would be warnings, never an error.
    assert!(rep.niced >= 1, "{rep:?}");
    eprintln!("low priority: {rep:?}");
    // A second call is harmless.
    let again = threads::enter_low_priority();
    assert!(again.niced >= 1);
    // The pools still work.
    assert_eq!(
        rt.eval_pool()
            .install(|| par::map_chunks(10, 3, |r| r.len())),
        vec![3, 3, 3, 1]
    );
    let io = IoThreads::start().unwrap();
    assert_eq!(io.submit(|| 1).wait(), Ok(1));
}
