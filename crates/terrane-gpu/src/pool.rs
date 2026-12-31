//! The buffer pool of the runtime (plan 2.10 "GPU memory budget", "Transfer and readback").
//!
//! Owner: GP1b. Storage buffers are kept by size class and reused **as allocations only**: a
//! buffer handed out again is cleared (`alloc`) or overwritten (`upload`) first, and only the
//! requested bytes are bound, so no data is ever passed between jobs or nodes (rule B2.2). Idle
//! buffers are evicted least recently used first so that the pool (idle + in use) stays inside
//! the GPU memory budget, or inside the smaller size given to [`GpuPool::shrink`] (the app shrinks
//! the pool to 256 MiB while a build child runs). An allocation that cannot fit even after every
//! idle buffer was evicted is made outside the pool (counted as `transient`, freed at the end of
//! the job), so the pool itself never exceeds the budget.
//!
//! Out of memory from the device empties the pool (every idle buffer) and retries the allocation
//! once (best effort: a clean out-of-memory error is not reliable on real drivers).
//!
//! RAM: on integrated and software adapters the whole pool is host memory and every pooled or
//! transient buffer is charged to the RAM [`Budget`] while it exists; on every adapter the
//! staging memory of uploads and readbacks is charged ([`GpuPool::staging`]).
//!
//! [`PoolCore`] is the bookkeeping, generic over the buffer type so it is tested without a device;
//! [`GpuPool`] is the wgpu pool of one executor.

use crate::error::scoped;
use crate::executor::GpuBudget;
use std::sync::{Arc, Mutex, MutexGuard};
use terrane_core::eval::budget::{Budget, BudgetGuard as RamGuard};
use terrane_core::gpu::types::{AdapterKind, GpuError};

/// Smallest size class (64 KiB).
pub const MIN_CLASS: u64 = 64 * 1024;

/// The size class of a request of `bytes`: [`MIN_CLASS`] for small requests, else the smallest of
/// `2^k`, `1.25 * 2^k`, `1.5 * 2^k`, `1.75 * 2^k` that holds `bytes` (at most 25 % waste), never
/// above `max_buffer` (but never below `bytes`), always a multiple of 4.
pub fn size_class(bytes: u64, max_buffer: u64) -> u64 {
    let b = bytes.max(4).next_multiple_of(4);
    let class = if b <= MIN_CLASS {
        MIN_CLASS
    } else {
        match b.checked_next_power_of_two() {
            None => b,
            Some(p) => {
                let q = p / 8; // quarter steps above p/2
                [p / 2 + q, p / 2 + 2 * q, p / 2 + 3 * q, p]
                    .into_iter()
                    .find(|&c| c >= b)
                    .unwrap_or(p)
            }
        }
    };
    class.min(max_buffer.max(b)).max(b)
}

/// Whether the pool of an adapter kind is host memory (charged to the RAM budget).
pub fn pool_is_host_memory(kind: AdapterKind) -> bool {
    matches!(kind, AdapterKind::Integrated | AdapterKind::Software)
}

/// Counters and sizes of a pool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolStats {
    /// Requests served by an idle buffer.
    pub hits: u64,
    /// Requests that needed a new device allocation.
    pub misses: u64,
    /// Idle buffers evicted (LRU, shrink or out of memory).
    pub evictions: u64,
    /// Allocations made outside the pool because they did not fit the budget.
    pub transient: u64,
    /// Device out-of-memory errors answered by emptying the pool and retrying once.
    pub oom_retries: u64,
    /// Pooled bytes now (idle + in use).
    pub bytes: u64,
    pub idle_bytes: u64,
    pub in_use_bytes: u64,
    pub idle_buffers: u64,
    /// Highest pooled bytes seen.
    pub peak_bytes: u64,
}

struct Idle<B> {
    buf: B,
    class: u64,
    stamp: u64,
    _ram: Option<RamGuard>,
}

/// A buffer handed out by the pool; give it back with `release`.
pub struct Lease<B> {
    buf: B,
    class: u64,
    pooled: bool,
    reused: bool,
    generation: u64,
    ram: Option<RamGuard>,
}

impl<B> Lease<B> {
    pub fn buffer(&self) -> &B {
        &self.buf
    }
    /// Allocated size (the size class).
    pub fn class(&self) -> u64 {
        self.class
    }
    /// Counted in the pool (false: a transient allocation over the budget).
    pub fn pooled(&self) -> bool {
        self.pooled
    }
    /// Came from the idle list (the caller must clear or overwrite it).
    pub fn reused(&self) -> bool {
        self.reused
    }
    /// RAM bytes charged for this buffer (0 on dedicated GPU memory).
    pub fn ram_bytes(&self) -> u64 {
        self.ram.as_ref().map_or(0, RamGuard::bytes)
    }
}

/// Pool bookkeeping, generic over the buffer type.
pub struct PoolCore<B> {
    idle: Vec<Idle<B>>,
    in_use: u64,
    idle_bytes: u64,
    tick: u64,
    cap: u64,
    generation: u64,
    host_memory: bool,
    ram: Option<Budget>,
    stats: PoolStats,
}

impl<B> PoolCore<B> {
    /// An empty pool; `host_memory` charges every buffer to the RAM budget once one is set.
    pub fn new(host_memory: bool) -> Self {
        Self {
            idle: Vec::new(),
            in_use: 0,
            idle_bytes: 0,
            tick: 0,
            cap: u64::MAX,
            generation: 0,
            host_memory,
            ram: None,
            stats: PoolStats::default(),
        }
    }

    /// The RAM budget pool buffers (host-memory adapters) are charged to. Buffers that exist
    /// already keep their charge state.
    pub fn set_ram_budget(&mut self, ram: Option<Budget>) {
        self.ram = ram;
    }

    pub fn ram_budget(&self) -> Option<&Budget> {
        self.ram.as_ref()
    }

    pub fn host_memory(&self) -> bool {
        self.host_memory
    }

    /// The limit in force: the smaller of the budget limit and the shrink size.
    pub fn effective_limit(&self, budget_limit: u64) -> u64 {
        budget_limit.min(self.cap)
    }

    /// Pooled bytes (idle + in use).
    pub fn bytes(&self) -> u64 {
        self.in_use + self.idle_bytes
    }

    pub fn stats(&self) -> PoolStats {
        PoolStats {
            bytes: self.bytes(),
            idle_bytes: self.idle_bytes,
            in_use_bytes: self.in_use,
            idle_buffers: self.idle.len() as u64,
            ..self.stats
        }
    }

    fn evict_lru(&mut self) -> bool {
        let Some(i) = self
            .idle
            .iter()
            .enumerate()
            .min_by_key(|(_, e)| e.stamp)
            .map(|(i, _)| i)
        else {
            return false;
        };
        let e = self.idle.swap_remove(i);
        self.idle_bytes -= e.class;
        self.stats.evictions += 1;
        true
    }

    /// Evict idle buffers (LRU first) until the pool fits `limit`.
    pub fn trim(&mut self, limit: u64) {
        while self.bytes() > limit && self.evict_lru() {}
    }

    /// Evict every idle buffer.
    pub fn empty_idle(&mut self) {
        while self.evict_lru() {}
    }

    /// Hand out a buffer of at least `bytes`: an idle one of the same class, or a new one from
    /// `alloc(class)` after evicting idle buffers until it fits `min(budget_limit, shrink)`.
    /// When it cannot fit, the new buffer is transient. Out of memory from `alloc` empties the
    /// pool and retries once.
    pub fn acquire(
        &mut self,
        bytes: u64,
        budget_limit: u64,
        max_buffer: u64,
        alloc: &mut dyn FnMut(u64) -> Result<B, GpuError>,
    ) -> Result<Lease<B>, GpuError> {
        let class = size_class(bytes, max_buffer);
        if let Some(i) = self
            .idle
            .iter()
            .enumerate()
            .filter(|(_, e)| e.class == class)
            .max_by_key(|(_, e)| e.stamp)
            .map(|(i, _)| i)
        {
            let e = self.idle.swap_remove(i);
            self.idle_bytes -= class;
            self.in_use += class;
            self.stats.hits += 1;
            return Ok(Lease {
                buf: e.buf,
                class,
                pooled: true,
                reused: true,
                generation: self.generation,
                ram: e._ram,
            });
        }
        self.stats.misses += 1;
        let limit = self.effective_limit(budget_limit);
        while self.bytes().saturating_add(class) > limit && self.evict_lru() {}
        let buf = match alloc(class) {
            Ok(b) => b,
            Err(GpuError::OutOfMemory) => {
                self.stats.oom_retries += 1;
                self.empty_idle();
                alloc(class)?
            }
            Err(e) => return Err(e),
        };
        let pooled = self.bytes().saturating_add(class) <= limit;
        if pooled {
            self.in_use += class;
            self.stats.peak_bytes = self.stats.peak_bytes.max(self.bytes());
        } else {
            self.stats.transient += 1;
        }
        let ram = match (&self.ram, self.host_memory) {
            (Some(r), true) => Some(r.force_guard(class)),
            _ => None,
        };
        Ok(Lease {
            buf,
            class,
            pooled,
            reused: false,
            generation: self.generation,
            ram,
        })
    }

    /// Give a buffer back. Pooled buffers become idle (most recently used) and the pool is
    /// trimmed to the limit; transient buffers and buffers of an earlier device are dropped.
    pub fn release(&mut self, lease: Lease<B>, budget_limit: u64) {
        if lease.generation != self.generation || !lease.pooled {
            return;
        }
        self.in_use = self.in_use.saturating_sub(lease.class);
        self.tick += 1;
        self.idle_bytes += lease.class;
        self.idle.push(Idle {
            buf: lease.buf,
            class: lease.class,
            stamp: self.tick,
            _ram: lease.ram,
        });
        let limit = self.effective_limit(budget_limit);
        self.trim(limit);
    }

    /// Limit the pool to `bytes` (and evict idle buffers down to it). `u64::MAX` lifts it.
    pub fn shrink(&mut self, bytes: u64, budget_limit: u64) {
        self.cap = bytes;
        let limit = self.effective_limit(budget_limit);
        self.trim(limit);
    }

    /// The shrink size in force (`u64::MAX` = none).
    pub fn cap(&self) -> u64 {
        self.cap
    }

    /// Forget every buffer (the device was created again): idle buffers are dropped and leases
    /// still out are dropped when they come back.
    pub fn reset(&mut self) {
        self.empty_idle();
        self.in_use = 0;
        self.generation += 1;
    }
}

/// The wgpu buffer pool of one executor.
pub struct GpuPool {
    core: Arc<Mutex<PoolCore<wgpu::Buffer>>>,
    budget: GpuBudget,
    max_buffer: u64,
}

impl std::fmt::Debug for GpuPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuPool")
            .field("stats", &self.stats())
            .finish()
    }
}

/// Usage of every pooled storage buffer.
pub const STORAGE_USAGE: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE
    .union(wgpu::BufferUsages::COPY_SRC)
    .union(wgpu::BufferUsages::COPY_DST);

/// Create one storage buffer of `size` bytes inside an error scope (out of memory stays out of
/// memory).
pub fn create_storage(device: &wgpu::Device, size: u64) -> Result<wgpu::Buffer, GpuError> {
    scoped(device, || {
        Ok(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-pool"),
            size,
            usage: STORAGE_USAGE,
            mapped_at_creation: false,
        }))
    })
}

impl GpuPool {
    /// A pool inside `budget` for an adapter of `kind` whose largest buffer is `max_buffer`.
    pub fn new(budget: GpuBudget, kind: AdapterKind, max_buffer: u64) -> Self {
        Self {
            core: Arc::new(Mutex::new(PoolCore::new(pool_is_host_memory(kind)))),
            budget,
            max_buffer,
        }
    }

    fn lock(&self) -> MutexGuard<'_, PoolCore<wgpu::Buffer>> {
        self.core.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// See [`PoolCore::acquire`]; `alloc` creates a buffer of the given size (normally
    /// [`create_storage`]).
    pub fn acquire(
        &self,
        bytes: u64,
        alloc: &mut dyn FnMut(u64) -> Result<wgpu::Buffer, GpuError>,
    ) -> Result<Lease<wgpu::Buffer>, GpuError> {
        let limit = self.budget.limit();
        self.lock().acquire(bytes, limit, self.max_buffer, alloc)
    }

    pub fn release(&self, lease: Lease<wgpu::Buffer>) {
        let limit = self.budget.limit();
        self.lock().release(lease, limit);
    }

    /// Limit the pool and the jobs that run at the same time to `bytes` (`GpuExecutor::shrink`).
    pub fn shrink(&self, bytes: u64) {
        self.budget.set_cap(bytes);
        let limit = self.budget.limit();
        self.lock().shrink(bytes, limit);
    }

    /// The shrink size in force (`u64::MAX` = none).
    pub fn cap(&self) -> u64 {
        self.lock().cap()
    }

    /// Evict every idle buffer (after out of memory).
    pub fn empty_idle(&self) {
        self.lock().empty_idle();
    }

    /// Forget every buffer (device created again).
    pub fn reset(&self) {
        self.lock().reset();
    }

    /// Pooled bytes (idle + in use).
    pub fn bytes(&self) -> u64 {
        self.lock().bytes()
    }

    /// The pool limit in force: min(GPU budget, shrink size).
    pub fn limit(&self) -> u64 {
        let l = self.budget.limit();
        self.lock().effective_limit(l)
    }

    pub fn stats(&self) -> PoolStats {
        self.lock().stats()
    }

    /// Whether the pool is host memory (integrated and software adapters).
    pub fn host_memory(&self) -> bool {
        self.lock().host_memory()
    }

    /// Set the RAM budget for pool buffers (host-memory adapters) and staging memory. A pool that
    /// is RAM gives its idle buffers back when that budget is full.
    pub fn set_ram_budget(&self, ram: Option<Budget>) {
        let mut g = self.lock();
        if g.host_memory() {
            if let Some(old) = g.ram_budget() {
                old.set_give_back(None);
            }
            if let Some(new) = &ram {
                let core = Arc::downgrade(&self.core);
                new.set_give_back(Some(Arc::new(move || {
                    if let Some(core) = core.upgrade() {
                        core.lock().unwrap_or_else(|p| p.into_inner()).empty_idle();
                    }
                })));
            }
        }
        g.set_ram_budget(ram);
    }

    pub fn ram_budget(&self) -> Option<Budget> {
        self.lock().ram_budget().cloned()
    }

    /// The pool is RAM, and the RAM budget is over its limit (or over what the free memory of the
    /// computer permits).
    pub fn over_ram_budget(&self) -> bool {
        let g = self.lock();
        g.host_memory() && g.ram_budget().is_some_and(|b| b.used() > b.limit())
    }

    /// Charge `bytes` of staging memory (host memory on every adapter) to the RAM budget until
    /// the guard drops; `None` when no RAM budget is set. Charged even over the limit: the
    /// transfer is already part of a running job.
    pub fn staging(&self, bytes: u64) -> Option<RamGuard> {
        let ram = self.lock().ram_budget().cloned()?;
        Some(ram.force_guard(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    /// splitmix64, for repeatable random tests without a dependency.
    pub(crate) struct Rng(u64);
    impl Rng {
        pub(crate) fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        pub(crate) fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
    }

    fn ok_alloc(sizes: &mut Vec<u64>) -> impl FnMut(u64) -> Result<u64, GpuError> + '_ {
        move |s| {
            sizes.push(s);
            Ok(s)
        }
    }

    #[test]
    fn size_classes() {
        let max = 2048 * MIB;
        assert_eq!(size_class(0, max), MIN_CLASS);
        assert_eq!(size_class(1, max), MIN_CLASS);
        assert_eq!(size_class(MIN_CLASS, max), MIN_CLASS);
        assert_eq!(size_class(MIN_CLASS + 1, max), MIN_CLASS + MIN_CLASS / 4);
        assert_eq!(size_class(MIB, max), MIB);
        assert_eq!(size_class(MIB + 1, max), MIB + MIB / 4);
        assert_eq!(size_class(3 * MIB, max), 3 * MIB);
        assert_eq!(size_class(3 * MIB + 4, max), 3 * MIB + MIB / 2);
        assert_eq!(size_class(7 * MIB + 4, max), 8 * MIB);
        // capped by the buffer limit, never below the request
        assert_eq!(size_class(1000 * MIB + 4, 1000 * MIB + 8), 1000 * MIB + 8);
        assert_eq!(size_class(100, 8), 100);
        assert_eq!(size_class(u64::MAX - 3, u64::MAX), u64::MAX - 3);
        let mut r = Rng(7);
        for _ in 0..10_000 {
            let b = r.below(4 << 30);
            let c = size_class(b, u64::MAX);
            assert!(c >= b && c.is_multiple_of(4), "{b} -> {c}");
            assert!(
                c <= MIN_CLASS || c as f64 <= b as f64 * 1.25 + 4.0,
                "{b} -> {c}"
            );
        }
        assert!(pool_is_host_memory(AdapterKind::Software));
        assert!(pool_is_host_memory(AdapterKind::Integrated));
        assert!(!pool_is_host_memory(AdapterKind::Discrete));
        assert!(!pool_is_host_memory(AdapterKind::Virtual));
    }

    #[test]
    fn reuse_by_class_and_lru_eviction() {
        let mut p: PoolCore<u64> = PoolCore::new(false);
        let mut made = Vec::new();
        let limit = 4 * MIB;
        let a = p
            .acquire(MIB, limit, u64::MAX, &mut ok_alloc(&mut made))
            .unwrap();
        let b = p
            .acquire(2 * MIB, limit, u64::MAX, &mut ok_alloc(&mut made))
            .unwrap();
        assert!(a.pooled() && !a.reused() && a.class() == MIB);
        assert_eq!(p.bytes(), 3 * MIB);
        p.release(a, limit);
        p.release(b, limit);
        assert_eq!(p.stats().idle_buffers, 2);
        // same class again: reused, no allocation
        let c = p
            .acquire(MIB - 100, limit, u64::MAX, &mut ok_alloc(&mut made))
            .unwrap();
        assert!(c.reused());
        assert_eq!(made.len(), 2);
        assert_eq!(p.stats().hits, 1);
        p.release(c, limit);
        // a 3 MiB request evicts the LRU idle buffer (the 2 MiB one, released before the 1 MiB)
        let d = p
            .acquire(3 * MIB, limit, u64::MAX, &mut ok_alloc(&mut made))
            .unwrap();
        assert!(d.pooled());
        let s = p.stats();
        assert_eq!(s.evictions, 1);
        assert_eq!(s.idle_bytes, MIB);
        assert_eq!(s.bytes, 4 * MIB);
        assert!(s.peak_bytes <= limit);
        // too big for the budget even when empty: transient, not counted
        let e = p
            .acquire(8 * MIB, limit, u64::MAX, &mut ok_alloc(&mut made))
            .unwrap();
        assert!(!e.pooled());
        assert_eq!(p.stats().transient, 1);
        assert!(p.bytes() <= limit);
        p.release(e, limit);
        p.release(d, limit);
        assert!(p.bytes() <= limit);
    }

    #[test]
    fn shrink_reset_and_generations() {
        let mut p: PoolCore<u64> = PoolCore::new(false);
        let mut made = Vec::new();
        let l = 64 * MIB;
        let ls: Vec<_> = (0..4)
            .map(|_| {
                p.acquire(4 * MIB, l, u64::MAX, &mut ok_alloc(&mut made))
                    .unwrap()
            })
            .collect();
        for x in ls {
            p.release(x, l);
        }
        assert_eq!(p.bytes(), 16 * MIB);
        p.shrink(9 * MIB, l);
        assert_eq!(p.cap(), 9 * MIB);
        assert_eq!(p.effective_limit(l), 9 * MIB);
        assert_eq!(p.bytes(), 8 * MIB);
        p.shrink(u64::MAX, l);
        assert_eq!(p.effective_limit(l), l);
        let held = p
            .acquire(4 * MIB, l, u64::MAX, &mut ok_alloc(&mut made))
            .unwrap();
        assert!(held.reused());
        p.reset();
        assert_eq!(p.bytes(), 0);
        p.release(held, l); // from the old device: dropped
        assert_eq!(p.bytes(), 0);
        assert_eq!(p.stats().idle_buffers, 0);
        p.empty_idle();
    }

    #[test]
    fn out_of_memory_empties_the_pool_and_retries_once() {
        let mut p: PoolCore<u64> = PoolCore::new(false);
        let l = 64 * MIB;
        let mut ok = |s| Ok(s);
        for _ in 0..3 {
            let x = p.acquire(MIB, l, u64::MAX, &mut ok).unwrap();
            let y = p.acquire(MIB, l, u64::MAX, &mut ok).unwrap();
            p.release(x, l);
            p.release(y, l);
        }
        assert_eq!(p.stats().idle_buffers, 2);
        // first try fails, retry works: the pool was emptied
        let mut n = 0;
        let mut once = |s| {
            n += 1;
            if n == 1 {
                Err(GpuError::OutOfMemory)
            } else {
                Ok(s)
            }
        };
        let x = p.acquire(2 * MIB, l, u64::MAX, &mut once).unwrap();
        assert_eq!(p.stats().oom_retries, 1);
        assert_eq!(p.stats().idle_buffers, 0);
        p.release(x, l);
        // fails twice: out of memory
        let mut never = |_| Err::<u64, _>(GpuError::OutOfMemory);
        assert_eq!(
            p.acquire(16 * MIB, l, u64::MAX, &mut never).err(),
            Some(GpuError::OutOfMemory)
        );
        assert_eq!(p.stats().oom_retries, 2);
        // other errors are not retried
        let mut calls = 0;
        let mut bad = |_| {
            calls += 1;
            Err::<u64, _>(GpuError::Validation("x".into()))
        };
        assert!(matches!(
            p.acquire(32 * MIB, l, u64::MAX, &mut bad),
            Err(GpuError::Validation(_))
        ));
        assert_eq!(calls, 1);
    }

    #[test]
    fn ram_charging_for_host_memory_pools() {
        let ram = Budget::new(1 << 40);
        let mut p: PoolCore<u64> = PoolCore::new(true);
        assert!(p.host_memory());
        let mut ok = |s| Ok(s);
        let l = 64 * MIB;
        // no RAM budget yet: nothing charged
        let a = p.acquire(MIB, l, u64::MAX, &mut ok).unwrap();
        assert_eq!(a.ram_bytes(), 0);
        p.set_ram_budget(Some(ram.clone()));
        assert!(p.ram_budget().is_some());
        let b = p.acquire(2 * MIB, l, u64::MAX, &mut ok).unwrap();
        assert_eq!(b.ram_bytes(), 2 * MIB);
        assert_eq!(ram.used(), 2 * MIB);
        p.release(b, l); // idle buffers stay charged
        assert_eq!(ram.used(), 2 * MIB);
        p.empty_idle(); // evicted: released
        assert_eq!(ram.used(), 0);
        p.release(a, l);
        // dedicated memory: never charged
        let mut d: PoolCore<u64> = PoolCore::new(false);
        d.set_ram_budget(Some(ram.clone()));
        let c = d.acquire(MIB, l, u64::MAX, &mut ok).unwrap();
        assert_eq!(c.ram_bytes(), 0);
        assert_eq!(ram.used(), 0);
        assert_eq!(*c.buffer(), MIB);
    }

    #[test]
    fn random_allocations_never_exceed_the_budget() {
        for seed in 0..20u64 {
            let mut r = Rng(seed);
            let mut p: PoolCore<u64> = PoolCore::new(true);
            let ram = Budget::new(u64::MAX);
            p.set_ram_budget(Some(ram.clone()));
            let mut limit = (1 + r.below(64)) * MIB;
            let mut held: Vec<Lease<u64>> = Vec::new();
            let mut ok = |s| Ok(s);
            for step in 0..2000 {
                match r.below(10) {
                    0..=4 => {
                        let big = r.below(8) == 0;
                        let bytes = r.below(if big { 96 * MIB } else { 8 * MIB });
                        held.push(p.acquire(bytes, limit, 2048 * MIB, &mut ok).unwrap());
                    }
                    5..=8 => {
                        if !held.is_empty() {
                            let i = r.below(held.len() as u64) as usize;
                            p.release(held.swap_remove(i), limit);
                        }
                    }
                    _ => {
                        if r.below(4) == 0 {
                            for x in held.drain(..) {
                                p.release(x, limit);
                            }
                            // a new budget only while nothing is in use (the executor changes
                            // the limit between jobs)
                            limit = (1 + r.below(64)) * MIB;
                            p.trim(limit);
                        } else {
                            p.shrink(r.below(80) * MIB, limit);
                            p.shrink(u64::MAX, limit);
                        }
                    }
                }
                assert!(
                    p.bytes() <= limit,
                    "seed {seed} step {step}: {} > {limit}",
                    p.bytes()
                );
                let live: u64 = held.iter().map(Lease::ram_bytes).sum();
                assert_eq!(
                    ram.used(),
                    live + p.stats().idle_bytes,
                    "seed {seed} step {step}"
                );
            }
            for x in held.drain(..) {
                p.release(x, limit);
            }
            assert!(p.stats().peak_bytes <= 64 * MIB);
        }
    }
}
