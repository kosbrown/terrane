//! The memory budget (plan 2.4 "Threads and memory", 2.9 "Memory with parallel jobs").
//!
//! Owner: E1.
//!
//! [`Budget`] counts bytes against a limit. It is a cheap handle: clones share one count. The
//! cache charges its entries to it, the evaluator charges allocations of running nodes, and the
//! scheduler of E1d reserves the bytes of a job through the [`Reserve`] trait of `sched.rs`.
//! A [`BudgetGuard`] gives its bytes back when it drops.

use crate::eval::sched::Reserve;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Fallback limit when the RAM size cannot be read (4 GiB).
pub const FALLBACK_LIMIT: u64 = 4 << 30;

/// Gives memory back that is charged but that nobody uses now.
pub type GiveBack = Arc<dyn Fn() + Send + Sync>;

struct Inner {
    limit: AtomicU64,
    /// The memory watch's cap (`u64::MAX`: none).
    cap: AtomicU64,
    /// What running steps can have when that is more than the limit (0: no more).
    step_limit: AtomicU64,
    used: AtomicU64,
    peak: AtomicU64,
    give_back: Mutex<Option<GiveBack>>,
}

/// A byte budget shared by the cache, the evaluator and the scheduler.
#[derive(Clone)]
pub struct Budget {
    inner: Arc<Inner>,
}

impl fmt::Debug for Budget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Budget")
            .field("limit", &self.limit())
            .field("used", &self.used())
            .finish()
    }
}

impl Default for Budget {
    /// [`Budget::new`] with [`default_limit`].
    fn default() -> Self {
        Self::new(default_limit())
    }
}

impl Budget {
    /// A budget of `limit` bytes with nothing used.
    pub fn new(limit: u64) -> Self {
        Self {
            inner: Arc::new(Inner {
                limit: AtomicU64::new(limit),
                cap: AtomicU64::new(u64::MAX),
                step_limit: AtomicU64::new(0),
                used: AtomicU64::new(0),
                peak: AtomicU64::new(0),
                give_back: Mutex::new(None),
            }),
        }
    }

    /// The limit in bytes: the set limit, or the cap while it is lower.
    pub fn limit(&self) -> u64 {
        self.inner.limit.load(Ordering::Acquire).min(self.cap())
    }

    /// The set limit in bytes, without the cap: what the user allows, also while the free memory
    /// of the computer permits less.
    pub fn set_limit_value(&self) -> u64 {
        self.inner.limit.load(Ordering::Acquire)
    }

    /// What the free memory of the computer permits now (`u64::MAX`: no memory watch).
    pub fn cap(&self) -> u64 {
        self.inner.cap.load(Ordering::Acquire)
    }

    /// Set the cap ([`crate::eval::memory`]). As with the limit, used bytes are not touched.
    pub fn set_cap(&self, cap: u64) {
        self.inner.cap.store(cap, Ordering::Release);
    }

    /// Change the limit (the app gives the build child its share). Used bytes are not touched;
    /// the budget can be over its new limit until charges are released.
    pub fn set_limit(&self, limit: u64) {
        self.inner.limit.store(limit, Ordering::Release);
    }

    /// Running steps can go above the limit, up to `bytes` (0: not above it). The limit still
    /// rules what the cache keeps and how many steps run. A build sets this to the free memory of
    /// the computer: with less, a node would fail in the middle of the build.
    pub fn set_step_limit(&self, bytes: u64) {
        self.inner.step_limit.store(bytes, Ordering::Release);
    }

    /// Who gives spare memory back when the budget is full: a pool of GPU buffers in RAM. The
    /// function is called with the lock of the cache held, so it must not use the cache.
    pub fn set_give_back(&self, f: Option<GiveBack>) {
        *self.give_back_slot() = f;
    }

    /// Ask for the spare memory ([`Budget::set_give_back`]).
    pub fn give_back_spare(&self) {
        let f = self.give_back_slot().clone();
        if let Some(f) = f {
            f();
        }
    }

    fn give_back_slot(&self) -> std::sync::MutexGuard<'_, Option<GiveBack>> {
        let slot = self.inner.give_back.lock();
        slot.unwrap_or_else(PoisonError::into_inner)
    }

    /// Bytes charged now.
    pub fn used(&self) -> u64 {
        self.inner.used.load(Ordering::Acquire)
    }

    /// The highest `used` value seen.
    pub fn peak(&self) -> u64 {
        self.inner.peak.load(Ordering::Acquire)
    }

    /// `limit - used`, 0 when over the limit.
    pub fn available(&self) -> u64 {
        self.limit().saturating_sub(self.used())
    }

    /// True if two handles share one count.
    pub fn same(&self, o: &Budget) -> bool {
        Arc::ptr_eq(&self.inner, &o.inner)
    }

    /// Charge `bytes` if they fit under the limit; false (and nothing charged) otherwise.
    pub fn try_charge(&self, bytes: u64) -> bool {
        self.charge_under(self.limit(), bytes)
    }

    /// Charge `bytes` that a running step must have: only the set limit (or a higher
    /// [`Budget::set_step_limit`]) can refuse them, not the cap. Evict first ([`crate::eval::cache::Cache::charge_needed`]).
    pub fn try_charge_needed(&self, bytes: u64) -> bool {
        let step_limit = self.inner.step_limit.load(Ordering::Acquire);
        self.charge_under(self.set_limit_value().max(step_limit), bytes)
    }

    fn charge_under(&self, limit: u64, bytes: u64) -> bool {
        let r = self
            .inner
            .used
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |u| {
                u.checked_add(bytes).filter(|n| *n <= limit)
            });
        match r {
            Ok(prev) => {
                self.inner.peak.fetch_max(prev + bytes, Ordering::AcqRel);
                true
            }
            Err(_) => false,
        }
    }

    /// Charge `bytes` even if the limit is exceeded.
    pub fn force_charge(&self, bytes: u64) {
        let prev = self.inner.used.fetch_add(bytes, Ordering::AcqRel);
        self.inner
            .peak
            .fetch_max(prev.saturating_add(bytes), Ordering::AcqRel);
    }

    /// Give `bytes` back (saturates at 0).
    pub fn release(&self, bytes: u64) {
        let _ = self
            .inner
            .used
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |u| {
                Some(u.saturating_sub(bytes))
            });
    }

    /// A guard for `bytes` if they fit.
    pub fn try_guard(&self, bytes: u64) -> Option<BudgetGuard> {
        self.try_charge(bytes).then(|| BudgetGuard {
            budget: self.clone(),
            bytes,
        })
    }

    /// A guard for `bytes`, over the limit if need be.
    pub fn force_guard(&self, bytes: u64) -> BudgetGuard {
        self.force_charge(bytes);
        BudgetGuard {
            budget: self.clone(),
            bytes,
        }
    }
}

/// Bytes charged to a [`Budget`] until the guard drops.
pub struct BudgetGuard {
    budget: Budget,
    bytes: u64,
}

impl BudgetGuard {
    /// The bytes this guard holds.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl fmt::Debug for BudgetGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BudgetGuard({} bytes)", self.bytes)
    }
}

impl Drop for BudgetGuard {
    fn drop(&mut self) {
        self.budget.release(self.bytes);
    }
}

impl Reserve for Budget {
    type Guard = BudgetGuard;
    fn try_reserve(&self, bytes: u64) -> Option<BudgetGuard> {
        self.try_guard(bytes)
    }
    fn force_reserve(&self, bytes: u64) -> BudgetGuard {
        self.force_guard(bytes)
    }
}

/// Half of the machine's RAM (plan 2.4: default 50 %), or of the memory that the control group of
/// this process may use ([`crate::eval::memory`]); [`FALLBACK_LIMIT`] when it cannot be read.
pub fn default_limit() -> u64 {
    let total = || parse_mem_total(&std::fs::read_to_string("/proc/meminfo").ok()?);
    crate::eval::memory::Memory::read()
        .map(|m| m.total)
        .or_else(total)
        .map_or(FALLBACK_LIMIT, |total| total / 2)
}

/// `MemTotal` of a `/proc/meminfo` text in bytes.
pub fn parse_mem_total(meminfo: &str) -> Option<u64> {
    parse_mem_line(meminfo, "MemTotal:")
}

/// The line `name` (with its colon) of a `/proc/meminfo` text in bytes.
pub(crate) fn parse_mem_line(meminfo: &str, name: &str) -> Option<u64> {
    let line = meminfo.lines().find_map(|l| l.strip_prefix(name))?;
    let mut it = line.split_whitespace();
    let n: u64 = it.next()?.parse().ok()?;
    let unit = it.next().unwrap_or("kB");
    let mul = match unit {
        "kB" | "KB" | "kb" => 1024,
        "B" => 1,
        "MB" | "mB" => 1 << 20,
        _ => return None,
    };
    n.checked_mul(mul)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_steps_can_go_above_the_limit_up_to_their_own() {
        let b = Budget::new(100);
        b.set_step_limit(150);
        assert!(!b.try_charge(120), "results stay under the limit");
        assert!(b.try_charge_needed(120));
        assert!(!b.try_charge_needed(31));
        b.set_step_limit(0);
        b.release(120);
        assert!(!b.try_charge_needed(120));
    }

    #[test]
    fn charge_release_and_limit() {
        let b = Budget::new(100);
        assert!(b.try_charge(60));
        assert!(!b.try_charge(41));
        assert_eq!(b.used(), 60);
        assert_eq!(b.available(), 40);
        assert!(b.try_charge(40));
        assert_eq!(b.available(), 0);
        b.release(70);
        assert_eq!(b.used(), 30);
        b.release(1000);
        assert_eq!(b.used(), 0);
        assert_eq!(b.peak(), 100);
        b.force_charge(150);
        assert_eq!(b.used(), 150);
        assert_eq!(b.available(), 0);
        b.set_limit(200);
        assert_eq!(b.limit(), 200);
        assert_eq!(b.available(), 50);
        // the cap lowers the limit, not the set limit
        b.set_cap(120);
        assert_eq!((b.limit(), b.set_limit_value()), (120, 200));
        b.set_cap(u64::MAX);
        assert_eq!((b.limit(), b.set_limit_value()), (200, 200));
    }

    #[test]
    fn guards_release_on_drop_and_clones_share() {
        let b = Budget::new(10);
        let c = b.clone();
        assert!(b.same(&c));
        assert!(!b.same(&Budget::new(10)));
        let g = c.try_guard(8).unwrap();
        assert_eq!(g.bytes(), 8);
        assert_eq!(b.used(), 8);
        assert!(b.try_guard(3).is_none());
        let f = b.force_guard(5);
        assert_eq!(b.used(), 13);
        drop(g);
        drop(f);
        assert_eq!(b.used(), 0);
        assert!(format!("{b:?}").contains("limit"));
    }

    #[test]
    fn implements_reserve() {
        fn take<R: Reserve>(r: &R) -> (Option<R::Guard>, R::Guard) {
            (r.try_reserve(7), r.force_reserve(7))
        }
        let b = Budget::new(10);
        let (a, f) = take(&b);
        assert!(a.is_some());
        assert_eq!(b.used(), 14);
        drop((a, f));
        assert_eq!(b.used(), 0);
    }

    #[test]
    fn meminfo_parsing() {
        let s = "MemTotal:       16000000 kB\nMemFree: 1 kB\n";
        assert_eq!(parse_mem_total(s), Some(16_000_000 * 1024));
        assert_eq!(parse_mem_total("nothing"), None);
        assert_eq!(parse_mem_total("MemTotal: x kB"), None);
        assert_eq!(parse_mem_total("MemTotal: 5 GB"), None);
        let d = default_limit();
        assert!(d > 0);
        assert_eq!(Budget::default().limit(), d);
    }
}
