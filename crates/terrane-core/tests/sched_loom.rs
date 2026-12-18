//! `loom` models of the scheduler primitives (plan 2.9 tests; MT1b definition of done): the ready
//! counter, the reservation, the run tokens, the cancel flag and the tile window.
//!
//! The primitives in `eval::sched` are generic over `Atomic64` / `AtomicFlag`; here they run on
//! newtypes over loom's atomics, so loom explores every interleaving (and the weak memory
//! orders) without a `cfg(loom)` build of the whole crate.
#![allow(clippy::unwrap_used)] // test code

use std::sync::Arc as StdArc;
use std::sync::atomic::Ordering;

use loom::cell::UnsafeCell;
use loom::sync::Arc;
use loom::sync::atomic::{AtomicBool as LBool, AtomicU64 as LU64};
use loom::thread;

use terrane_core::eval::sched::{
    Atomic64, AtomicCancel, AtomicFlag, ByteBudget, CancelFlag, ReadyCounter, Reserve, RunTokens,
    TileWindow,
};

/// loom's `AtomicU64` behind the scheduler's atomic trait.
struct L64(LU64);

impl Atomic64 for L64 {
    fn new(v: u64) -> Self {
        L64(LU64::new(v))
    }
    fn load(&self, order: Ordering) -> u64 {
        self.0.load(order)
    }
    fn fetch_add(&self, v: u64, order: Ordering) -> u64 {
        self.0.fetch_add(v, order)
    }
    fn fetch_sub(&self, v: u64, order: Ordering) -> u64 {
        self.0.fetch_sub(v, order)
    }
    fn compare_exchange_weak(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64> {
        self.0.compare_exchange_weak(current, new, success, failure)
    }
}

/// loom's `AtomicBool` behind the scheduler's flag trait.
struct LFlag(LBool);

impl AtomicFlag for LFlag {
    fn new(v: bool) -> Self {
        LFlag(LBool::new(v))
    }
    fn load(&self, order: Ordering) -> bool {
        self.0.load(order)
    }
    fn store(&self, v: bool, order: Ordering) {
        self.0.store(v, order)
    }
}

/// Two producers write their outputs (plain memory) and complete; exactly one completion reports
/// "ready", and that thread sees both outputs without a data race.
#[test]
fn ready_counter_fires_once_and_publishes_outputs() {
    loom::model(|| {
        let counter = Arc::new(ReadyCounter::<L64>::new(2));
        let outs = Arc::new([UnsafeCell::new(0u32), UnsafeCell::new(0u32)]);
        let fired = Arc::new(LU64::new(0));
        let handles: Vec<_> = (0..2usize)
            .map(|i| {
                let (counter, outs, fired) = (counter.clone(), outs.clone(), fired.clone());
                thread::spawn(move || {
                    outs[i].with_mut(|p| write_raw(p, 10 + i as u32));
                    if counter.complete_one() {
                        fired.fetch_add(1, Ordering::Relaxed);
                        let a = outs[0].with(read_raw);
                        let b = outs[1].with(read_raw);
                        assert_eq!((a, b), (10, 11));
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(fired.load(Ordering::Relaxed), 1);
        assert!(counter.is_ready());
        assert!(!counter.complete_one());
    });
}

/// Three threads compete for two run tokens: never more than two hold one, and all are back at
/// the end.
///
/// Three threads make the full state space too large; like most loom suites this model bounds
/// the preemptions per execution (2), which still covers every two-thread race on the counter.
#[test]
fn run_tokens_never_exceed_capacity() {
    bounded(2, || {
        let tokens = Arc::new(RunTokens::<L64>::new(2));
        let running = Arc::new(LU64::new(0));
        let handles: Vec<_> = (0..3)
            .map(|_| {
                let (tokens, running) = (tokens.clone(), running.clone());
                thread::spawn(move || {
                    if tokens.try_acquire() {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        assert!(now <= 2, "{now} jobs hold a token");
                        running.fetch_sub(1, Ordering::SeqCst);
                        assert!(tokens.release());
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(tokens.in_use(), 0);
        assert!(tokens.high_water() <= 2);
        assert!(!tokens.release());
    });
}

/// Reservations never exceed the limit unless forced, and every guard gives its bytes back.
#[test]
fn reservation_respects_the_limit() {
    loom::model(|| {
        let budget = ByteBudget::<L64>::new(100);
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let b = budget.clone();
                thread::spawn(move || {
                    if let Some(g) = b.try_reserve(60) {
                        assert!(b.used() <= 100, "used {}", b.used());
                        drop(g);
                    }
                })
            })
            .collect();
        // The coordinator forces a reservation (nothing else runs in its view).
        let forced = budget.force_reserve(30);
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(budget.used(), 30);
        drop(forced);
        assert_eq!(budget.used(), 0);
        assert!(budget.peak() <= 130);
        assert_eq!(budget.forced(), 1);
    });
}

/// Two reservations that each fit alone but not together: at most one holds its bytes at a time.
#[test]
fn reservation_is_exclusive_when_full() {
    loom::model(|| {
        let budget = ByteBudget::<L64>::new(100);
        let holders = Arc::new(LU64::new(0));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let (b, holders) = (budget.clone(), holders.clone());
                thread::spawn(move || {
                    if let Some(g) = b.try_reserve(70) {
                        assert_eq!(holders.fetch_add(1, Ordering::SeqCst), 0);
                        holders.fetch_sub(1, Ordering::SeqCst);
                        drop(g);
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(budget.used(), 0);
        assert!(budget.peak() <= 100);
    });
}

/// What a thread wrote before `cancel()` is visible to a thread that sees the flag set.
#[test]
fn cancel_flag_publishes() {
    loom::model(|| {
        let flag = Arc::new(AtomicCancel::<LFlag>::new());
        let data = Arc::new(UnsafeCell::new(0u32));
        let (f2, d2) = (flag.clone(), data.clone());
        let setter = thread::spawn(move || {
            d2.with_mut(|p| write_raw(p, 7));
            f2.cancel();
        });
        if flag.is_cancelled() {
            assert_eq!(data.with(read_raw), 7);
        }
        setter.join().unwrap();
        assert!(flag.is_cancelled());
    });
}

/// A tile enters the window on a pool thread and leaves it from an IO thread (its pending write);
/// another tile can only enter when there is room, and the window never holds more than its size.
#[test]
fn tile_window_with_pending_write() {
    loom::model(|| {
        let window = Arc::new(TileWindow::<L64>::new(1));
        assert!(window.try_enter()); // tile 0 is computed
        let w_io = window.clone();
        let io = thread::spawn(move || {
            // tile 0's write finishes
            assert!(w_io.leave());
        });
        let w_tile = window.clone();
        let tile1 = thread::spawn(move || {
            let entered = w_tile.try_enter();
            if entered {
                assert!(w_tile.in_flight() <= 1);
                assert!(w_tile.leave());
            }
            entered
        });
        io.join().unwrap();
        let _ = tile1.join().unwrap();
        assert_eq!(window.in_flight(), 0);
        assert!(window.high_water() <= 1);
        assert!(window.try_enter());
    });
}

/// `loom::model` with a preemption bound.
fn bounded(preemptions: usize, f: impl Fn() + Sync + Send + 'static) {
    let mut b = loom::model::Builder::new();
    b.preemption_bound = Some(preemptions);
    b.check(f);
}

/// Two threads and one token: the complete model (no preemption bound).
#[test]
fn run_tokens_single_token_exclusive() {
    loom::model(|| {
        let tokens = Arc::new(RunTokens::<L64>::new(1));
        let holders = Arc::new(LU64::new(0));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let (tokens, holders) = (tokens.clone(), holders.clone());
                thread::spawn(move || {
                    if tokens.try_acquire() {
                        assert_eq!(holders.fetch_add(1, Ordering::SeqCst), 0);
                        holders.fetch_sub(1, Ordering::SeqCst);
                        assert!(tokens.release());
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(tokens.in_use(), 0);
        assert_eq!(tokens.high_water(), 1);
    });
}

// UnsafeCell access helpers: loom's `with`/`with_mut` hand out raw pointers; loom fails the
// model if two threads touch a cell without a happens-before edge.
#[allow(unsafe_code)]
fn write_raw(p: *mut u32, v: u32) {
    // SAFETY: loom's UnsafeCell::with_mut gives a valid, aligned pointer, and loom fails the
    // model if another thread accesses the cell concurrently.
    unsafe { p.write(v) }
}

#[allow(unsafe_code)]
fn read_raw(p: *const u32) -> u32 {
    // SAFETY: as in write_raw, for UnsafeCell::with.
    unsafe { p.read() }
}

/// The std types still satisfy the same traits (the models above use the generic code paths).
#[test]
fn std_arc_budget_smoke() {
    let b = StdArc::new(ByteBudget::<std::sync::atomic::AtomicU64>::new(10));
    assert!(b.try_reserve(10).is_some());
}
