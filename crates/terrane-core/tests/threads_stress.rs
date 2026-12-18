//! Stress tests of the job scheduler (plan 2.9 tests; MT1b definition of done).
//!
//! - 200 random job graphs with random cancel points at 1 to 8 threads, under a 60 s watchdog:
//!   no deadlock, never more than T running pool jobs, every job stopped within 100 ms of the
//!   cancel (and the run returns within 100 ms), nesting depth of stolen jobs at most 4, correct
//!   outputs when not cancelled.
//! - A reservation larger than the free budget waits, and one job always runs.
//! - A wide graph (16 branches of 4096 x 4096 fields) stays under a 2 GB budget (mock `Reserve`).
#![allow(clippy::unwrap_used)] // test code
#![allow(clippy::disallowed_methods)] // the coordinator and watchdog are plain threads here

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use terrane_core::eval::sched::{
    AtomicCancel, ByteBudget, CancelFlag, GpuLane, JobBytes, JobError, JobGraph, JobId, JobSpec,
    Lane, MAX_NESTING, NeverCancel, SchedConfig, SchedError, Scheduler,
};
use terrane_core::eval::threads::{EvalPool, IoThreads};
use terrane_core::ops::par;

const WATCHDOG: Duration = Duration::from_secs(60);
const CANCEL_LATENCY: Duration = Duration::from_millis(100);

/// Runs `f` on its own thread and fails the test if it does not end within the watchdog time.
fn with_watchdog<T: Send + 'static>(name: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name(format!("terrane-coord-{name}"))
        .spawn(move || {
            let _ = tx.send(f());
        })
        .unwrap();
    match rx.recv_timeout(WATCHDOG) {
        Ok(v) => v,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("{name}: watchdog: no end after 60 s (deadlock?)")
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("{name}: the test thread panicked"),
    }
}

/// SplitMix64: a small deterministic generator for the random graphs.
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
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

fn mix(a: u64, b: u64) -> u64 {
    let mut r = Rng(a ^ b.rotate_left(17));
    r.next()
}

/// One random job of a stress graph.
#[derive(Clone)]
struct JobPlan {
    deps: Vec<JobId>,
    iters: u32,
    bytes: JobBytes,
    lane: Lane,
    tile: bool,
    hand_ticket_to_io: bool,
    fails: bool,
}

fn random_graph(rng: &mut Rng) -> Vec<JobPlan> {
    let n = 3 + rng.below(40) as usize;
    let mut v = Vec::with_capacity(n);
    for id in 0..n {
        let mut deps = Vec::new();
        if id > 0 {
            for _ in 0..rng.below(4) {
                deps.push(rng.below(id as u64) as usize);
            }
        }
        v.push(JobPlan {
            deps,
            iters: rng.below(8) as u32,
            bytes: JobBytes::new(rng.below(300), rng.below(400)),
            lane: if rng.chance(8) { Lane::Gpu } else { Lane::Pool },
            tile: rng.chance(20),
            hand_ticket_to_io: rng.chance(50),
            fails: rng.chance(1),
        });
    }
    v
}

/// The expected output of every job (sequential reference).
fn reference(plan: &[JobPlan], seed: u64) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::with_capacity(plan.len());
    for (id, j) in plan.iter().enumerate() {
        let mut acc = mix(seed, id as u64);
        for &d in &j.deps {
            acc = mix(acc, out[d]);
        }
        out.push(acc ^ chunk_sum(j.iters));
    }
    out
}

/// Work with an inner parallel loop (so pool threads wait inside `ops::par` and may steal jobs).
fn chunk_sum(iters: u32) -> u64 {
    par::map_chunks(4096, 256, |r| {
        r.map(|i| (i as u64).wrapping_mul(2654435761)).sum::<u64>()
    })
    .into_iter()
    .fold(u64::from(iters), u64::wrapping_add)
}

struct Probe {
    running: AtomicUsize,
    max_running: AtomicUsize,
    stop_times: Mutex<Vec<Instant>>,
}

#[test]
fn random_graphs_with_cancels() {
    with_watchdog("stress", || {
        let pools: Vec<EvalPool> = (1..=8)
            .map(|t| EvalPool::new("terrane-eval", t, 0).unwrap())
            .collect();
        let gpu = GpuLane::start().unwrap();
        let io = Arc::new(IoThreads::start().unwrap());
        let mut rng = Rng(0x7E77_A4E0);
        let mut cancels = 0;
        let mut completed = 0;
        let mut worst_latency = Duration::ZERO;
        let mut worst_return = Duration::ZERO;
        let mut worst_nesting = 0;
        for g in 0..200u64 {
            let t = 1 + (g % 8) as u32;
            let pool = &pools[(t - 1) as usize];
            let plan = random_graph(&mut rng);
            let seed = rng.next();
            let budget = Arc::new(ByteBudget::<AtomicU64>::new(1000));
            let config = SchedConfig {
                run_tokens: t,
                tile_window: 1 + rng.below(4) as u32,
            };
            let sched = Scheduler::new(pool, Arc::clone(&budget), config).with_gpu_lane(&gpu);
            let probe = Arc::new(Probe {
                running: AtomicUsize::new(0),
                max_running: AtomicUsize::new(0),
                stop_times: Mutex::new(Vec::new()),
            });
            let mut graph: JobGraph<u64> = JobGraph::new();
            for (id, j) in plan.iter().enumerate() {
                let (probe, io, j2) = (Arc::clone(&probe), Arc::clone(&io), j.clone());
                let work = move |ctx: &terrane_core::eval::sched::JobCtx<u64>| {
                    let pool_job = j2.lane == Lane::Pool;
                    if pool_job {
                        let now = probe.running.fetch_add(1, Ordering::SeqCst) + 1;
                        probe.max_running.fetch_max(now, Ordering::SeqCst);
                    }
                    let finish = |r| {
                        if pool_job {
                            probe.running.fetch_sub(1, Ordering::SeqCst);
                        }
                        probe.stop_times.lock().unwrap().push(Instant::now());
                        r
                    };
                    let mut acc = mix(seed, id as u64);
                    for x in ctx.inputs() {
                        acc = mix(acc, **x);
                    }
                    for _ in 0..j2.iters {
                        if ctx.cancelled() {
                            return finish(Err(JobError::Cancelled));
                        }
                        // About 0.5 ms of work per iteration in an inner parallel loop: the
                        // thread waits inside `ops::par` and may steal (nest) another job.
                        par::for_each_chunk(8, 1, |_| {
                            std::thread::sleep(Duration::from_micros(120));
                        });
                        let _ = chunk_sum(j2.iters);
                    }
                    if j2.fails {
                        return finish(Err(JobError::Failed(format!("job {id} fails"))));
                    }
                    if j2.hand_ticket_to_io
                        && let Some(ticket) = ctx.take_window_ticket()
                    {
                        let _ = io.submit(move || {
                            std::thread::sleep(Duration::from_micros(300));
                            drop(ticket);
                        });
                    }
                    finish(Ok(acc ^ chunk_sum(j2.iters)))
                };
                graph
                    .add(
                        JobSpec::new(work)
                            .deps(j.deps.clone())
                            .bytes(j.bytes)
                            .lane(j.lane)
                            .tile(j.tile),
                    )
                    .unwrap();
            }

            // Random cancel point (half of the graphs).
            let cancel = Arc::new(AtomicCancel::<AtomicBool>::new());
            let cancel_at: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
            let canceller = if rng.chance(50) {
                let delay = Duration::from_micros(rng.below(15_000));
                let (c, at) = (Arc::clone(&cancel), Arc::clone(&cancel_at));
                Some(std::thread::spawn(move || {
                    std::thread::sleep(delay);
                    *at.lock().unwrap() = Some(Instant::now());
                    c.cancel();
                }))
            } else {
                None
            };
            let flag: Arc<dyn CancelFlag> = cancel.clone();
            let result = sched.run(graph, flag);
            let returned = Instant::now();
            if let Some(h) = canceller {
                h.join().unwrap();
            }
            let stats = match &result {
                Ok(r) => r.stats,
                Err(f) => f.stats,
            };
            assert!(
                stats.max_running <= u64::from(t),
                "graph {g}: {} tokens taken, T = {t}",
                stats.max_running
            );
            assert!(
                probe.max_running.load(Ordering::SeqCst) <= t as usize,
                "graph {g}: {} pool jobs ran at once, T = {t}",
                probe.max_running.load(Ordering::SeqCst)
            );
            assert!(
                stats.max_nesting <= MAX_NESTING,
                "graph {g}: nesting depth {}",
                stats.max_nesting
            );
            worst_nesting = worst_nesting.max(stats.max_nesting);
            let cancelled_at = *cancel_at.lock().unwrap();
            match result {
                Ok(report) => {
                    completed += 1;
                    let want = reference(&plan, seed);
                    for (id, out) in report.outputs.iter().enumerate() {
                        if let Some(o) = out {
                            assert_eq!(**o, want[id], "graph {g} job {id}");
                        }
                    }
                    assert!(plan.iter().all(|j| !j.fails));
                }
                Err(f) => match f.error {
                    SchedError::Cancelled => {
                        cancels += 1;
                        let at = cancelled_at.expect("cancelled without a cancel");
                        // The run itself returns within the cancel latency, too.
                        let late = returned.saturating_duration_since(at);
                        worst_return = worst_return.max(late);
                        assert!(
                            late <= CANCEL_LATENCY,
                            "graph {g}: the run returned {late:?} after the cancel"
                        );
                        let times = probe.stop_times.lock().unwrap();
                        for &s in times.iter().filter(|&&s| s > at) {
                            let late = s - at;
                            worst_latency = worst_latency.max(late);
                            assert!(
                                late <= CANCEL_LATENCY,
                                "graph {g}: a job stopped {late:?} after the cancel"
                            );
                        }
                    }
                    SchedError::Job { .. } => assert!(plan.iter().any(|j| j.fails)),
                    other => panic!("graph {g}: unexpected error {other}"),
                },
            }
            // Every reservation is back once the pending writes are done.
            io.wait_idle();
            assert_eq!(budget.used(), 0, "graph {g}: bytes left reserved");
        }
        eprintln!(
            "stress: 200 graphs, {completed} complete, {cancels} cancelled, worst cancel latency {worst_latency:?}, worst return after a cancel {worst_return:?}, max nesting {worst_nesting}"
        );
        assert!(cancels > 20 && completed > 20);
    });
}

#[test]
fn oversized_reservation_waits_and_one_job_always_runs() {
    with_watchdog("oversized", || {
        let pool = EvalPool::new("terrane-eval", 4, 0).unwrap();
        let budget = Arc::new(ByteBudget::<AtomicU64>::new(1 << 30));
        let sched = Scheduler::new(&pool, Arc::clone(&budget), SchedConfig::for_threads(4));
        let running = Arc::new(AtomicUsize::new(0));
        let big_overlapped = Arc::new(AtomicBool::new(false));
        let mut graph: JobGraph<()> = JobGraph::new();
        for i in 0..12 {
            let big = i == 5;
            let (running, overlapped) = (Arc::clone(&running), Arc::clone(&big_overlapped));
            graph
                .add(
                    JobSpec::new(move |ctx| {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        std::thread::sleep(Duration::from_millis(5));
                        if big && (now != 1 || running.load(Ordering::SeqCst) != 1 || !ctx.forced())
                        {
                            overlapped.store(true, Ordering::SeqCst);
                        }
                        running.fetch_sub(1, Ordering::SeqCst);
                        Ok(())
                    })
                    // The big job needs 3 GiB of a 1 GiB budget; the others 400 MiB each.
                    .bytes(JobBytes::new(0, if big { 3 << 30 } else { 400 << 20 })),
                )
                .unwrap();
        }
        let report = sched.run(graph, Arc::new(NeverCancel)).unwrap();
        assert_eq!(report.stats.jobs_done, 12);
        assert_eq!(report.stats.forced_starts, 1);
        assert!(
            !big_overlapped.load(Ordering::SeqCst),
            "the forced job did not run alone"
        );
        assert!(
            report.stats.max_running <= 2,
            "400 MiB jobs: two fit in 1 GiB"
        );
        assert_eq!(budget.used(), 0);
    });
}

#[test]
fn wide_graph_stays_under_2_gb() {
    with_watchdog("wide", || {
        const FIELD: u64 = 4096 * 4096 * 4; // one f32 field of 4096 x 4096: 64 MiB
        const BUDGET: u64 = 2_000_000_000; // 2 GB
        let pool = EvalPool::new("terrane-eval", 4, 0).unwrap();
        let budget = Arc::new(ByteBudget::<AtomicU64>::new(BUDGET));
        let sched = Scheduler::new(&pool, Arc::clone(&budget), SchedConfig::for_threads(4));
        let unpinned = Arc::new(AtomicUsize::new(0));
        let mut graph: JobGraph<u64> = JobGraph::new();
        let u2 = Arc::clone(&unpinned);
        graph.on_unpin(Arc::new(move |_, _| {
            u2.fetch_add(1, Ordering::SeqCst);
        }));
        let mut tips = Vec::new();
        for b in 0..16u64 {
            // A branch: a source and three filters, each with 64 MiB out and 3 layers of scratch.
            let mut prev: Option<JobId> = None;
            for step in 0..4u64 {
                let job = JobSpec::new(move |ctx: &terrane_core::eval::sched::JobCtx<u64>| {
                    std::thread::sleep(Duration::from_millis(1));
                    Ok(ctx.inputs().iter().map(|x| **x).sum::<u64>() + b * 10 + step)
                })
                .bytes(JobBytes::new(FIELD, 3 * FIELD));
                let job = match prev {
                    Some(p) => job.deps([p]),
                    None => job,
                };
                prev = Some(graph.add(job).unwrap());
            }
            tips.extend(prev);
        }
        // The merge pins all 16 branch outputs (1 GiB) plus its own output and scratch.
        let merge = graph
            .add(
                JobSpec::new(|ctx| Ok(ctx.inputs().iter().map(|x| **x).sum::<u64>()))
                    .deps(tips)
                    .bytes(JobBytes::new(FIELD, FIELD)),
            )
            .unwrap();
        let report = sched.run(graph, Arc::new(NeverCancel)).unwrap();
        let want: u64 = (0..16u64).map(|b| 4 * b * 10 + 6).sum();
        assert_eq!(report.outputs[merge].as_deref(), Some(&want));
        assert_eq!(report.stats.forced_starts, 0);
        assert!(budget.peak() <= BUDGET, "peak {} bytes", budget.peak());
        assert_eq!(unpinned.load(Ordering::SeqCst), 64);
        assert_eq!(budget.used(), 0);
        eprintln!(
            "wide graph: peak {:.2} GB of a 2 GB budget, max running {}",
            budget.peak() as f64 / 1e9,
            report.stats.max_running
        );
    });
}
