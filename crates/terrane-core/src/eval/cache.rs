//! The result cache: blake3 keys, LRU by bytes, pins (plan 2.4).
//!
//! Owner: E1.
//!
//! Every stored entry is charged to the shared [`Budget`]. Entries in use by a running request
//! are pinned and never evicted; the executor unpins an entry when its last consumer has run
//! (consumer reference count). [`Cache::make_room`] evicts the least recently used unpinned
//! entries until a charge fits; [`Cache::shrink_to`] is the "shrink call" the app makes before it
//! starts a build child.
//!
//! Low free memory (the cap of the budget) empties the cache, it does not refuse a value that a
//! running step must have: [`Cache::charge_needed`] and [`Cache::insert`] evict every unpinned
//! entry first and then go above the cap, up to the set limit.

use crate::data::Data;
use crate::eval::budget::Budget;
use crate::field::Field;
use crate::node::GlobalState;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// A blake3 cache key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CacheKey(pub [u8; 32]);

impl CacheKey {
    /// Hex text of the first 8 bytes (logs, tests).
    pub fn short(&self) -> String {
        self.0[..8].iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl fmt::Debug for CacheKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CacheKey({})", self.short())
    }
}

/// Builds a [`CacheKey`]. Every part is written with a tag and a length, so different
/// sequences of parts never give the same bytes.
pub struct KeyHasher {
    h: blake3::Hasher,
}

impl KeyHasher {
    /// A hasher for keys of one domain (`"step"`, `"prepare"` ...).
    pub fn new(domain: &str) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"terrane-key-v1\0");
        let mut k = Self { h };
        k.str("domain", domain);
        k
    }

    fn tag(&mut self, tag: &str, len: usize) {
        self.h.update(&(tag.len() as u64).to_le_bytes());
        self.h.update(tag.as_bytes());
        self.h.update(&(len as u64).to_le_bytes());
    }

    /// Raw bytes.
    pub fn bytes(&mut self, tag: &str, b: &[u8]) -> &mut Self {
        self.tag(tag, b.len());
        self.h.update(b);
        self
    }

    pub fn str(&mut self, tag: &str, s: &str) -> &mut Self {
        self.bytes(tag, s.as_bytes())
    }

    pub fn u64(&mut self, tag: &str, v: u64) -> &mut Self {
        self.bytes(tag, &v.to_le_bytes())
    }

    /// An f64 by its bits (so -0.0 and 0.0 differ, as the results may).
    pub fn f64(&mut self, tag: &str, v: f64) -> &mut Self {
        self.bytes(tag, &v.to_bits().to_le_bytes())
    }

    pub fn key(&mut self, tag: &str, k: &CacheKey) -> &mut Self {
        self.bytes(tag, &k.0)
    }

    pub fn finish(&self) -> CacheKey {
        CacheKey(*self.h.finalize().as_bytes())
    }
}

/// The outputs of one evaluated step, by output id.
pub type Outputs = BTreeMap<String, Data>;

/// A cached value: the outputs of a step or the state of a `prepare`.
#[derive(Clone, Debug)]
pub enum CacheValue {
    Outputs(Arc<Outputs>),
    State(GlobalState, Arc<Messages>),
}

/// What a `prepare` told the user. A request that takes the state from the cache tells it again,
/// because it is still true.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Messages {
    pub warnings: Vec<String>,
    /// (largest pixels without the warning, text): see `EvalCtx::warn_unless_finer`.
    pub coarse_warnings: Vec<(f64, String)>,
    pub stats: Vec<(&'static str, f64)>,
}

impl CacheValue {
    /// Bytes charged for the value. A field that several outputs or masks of the node share is
    /// one allocation, so it counts once.
    pub fn bytes(&self) -> u64 {
        match self {
            CacheValue::Outputs(o) => {
                let mut seen: Vec<*const Field> = Vec::new();
                let mut field = |f: &Arc<Field>| {
                    let new = !seen.contains(&Arc::as_ptr(f));
                    if new {
                        seen.push(Arc::as_ptr(f));
                        f.bytes()
                    } else {
                        0
                    }
                };
                o.values()
                    .map(|d| match d {
                        Data::Field(f) => field(f),
                        Data::Masks(m) => m.maps.values().map(&mut field).sum(),
                        other => other.bytes(),
                    })
                    .sum()
            }
            CacheValue::State(s, _) => s.bytes(),
        }
    }

    pub fn as_outputs(&self) -> Option<&Arc<Outputs>> {
        match self {
            CacheValue::Outputs(o) => Some(o),
            CacheValue::State(..) => None,
        }
    }

    pub fn as_state(&self) -> Option<&GlobalState> {
        match self {
            CacheValue::State(s, _) => Some(s),
            CacheValue::Outputs(_) => None,
        }
    }
}

/// Counters of a cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub entries: usize,
    pub bytes: u64,
    pub hits: u64,
    pub misses: u64,
    pub inserts: u64,
    pub evictions: u64,
    pub pinned: usize,
    /// Charges that went above the cap, because a running step needed them.
    pub over_cap: u64,
}

struct Entry {
    value: CacheValue,
    bytes: u64,
    tick: u64,
    pins: u32,
    /// The time that it took to make the value.
    cost: Duration,
}

impl Entry {
    /// Nanoseconds to make one KiB of the value again.
    fn worth(&self) -> u128 {
        self.cost.as_nanos() * 1024 / u128::from(self.bytes.max(1))
    }
}

#[derive(Default)]
struct Inner {
    map: HashMap<CacheKey, Entry>,
    /// LRU order: tick of last use -> key.
    order: BTreeMap<u64, CacheKey>,
    /// See [`Cache::pin_when_stored`].
    awaited: HashSet<CacheKey>,
    tick: u64,
    bytes: u64,
    hits: u64,
    misses: u64,
    inserts: u64,
    evictions: u64,
    over_cap: u64,
}

impl Inner {
    fn touch(&mut self, key: &CacheKey) {
        self.tick += 1;
        let t = self.tick;
        if let Some(e) = self.map.get_mut(key) {
            self.order.remove(&e.tick);
            e.tick = t;
            self.order.insert(t, *key);
        }
    }

    fn remove(&mut self, key: &CacheKey, budget: &Budget) -> Option<CacheValue> {
        let e = self.map.remove(key)?;
        self.order.remove(&e.tick);
        self.bytes -= e.bytes;
        budget.release(e.bytes);
        Some(e.value)
    }

    /// Evict the least recently used unpinned entry; its bytes, or `None`.
    fn evict_one(&mut self, budget: &Budget) -> Option<u64> {
        let (_, key) = self.oldest_unpinned()?;
        self.evict(&key, budget)
    }

    /// The least recently used unpinned entry and the time of its last use.
    fn oldest_unpinned(&self) -> Option<(u64, CacheKey)> {
        let unpinned = |k: &CacheKey| self.map.get(k).is_some_and(|e| e.pins == 0);
        let mut oldest = self.order.iter().filter(|(_, k)| unpinned(k));
        oldest.next().map(|(t, k)| (*t, *k))
    }

    fn evict(&mut self, key: &CacheKey, budget: &Budget) -> Option<u64> {
        let e = self.remove(key, budget)?;
        self.evictions += 1;
        Some(e.bytes())
    }

    /// Charge `bytes`: under the present limit if evictions make room, else above the cap. False
    /// (nothing charged) if they do not fit the set limit with every unpinned entry and all spare
    /// memory gone.
    fn charge_needed(&mut self, budget: &Budget, bytes: u64) -> bool {
        loop {
            if budget.try_charge(bytes) {
                return true;
            }
            if self.evict_one(budget).is_none() {
                break;
            }
        }
        budget.give_back_spare();
        if budget.try_charge(bytes) {
            return true;
        }
        let charged = budget.try_charge_needed(bytes);
        self.over_cap += u64::from(charged);
        charged
    }
}

/// The result cache. Thread-safe; one lock, never held across node code.
pub struct Cache {
    inner: Mutex<Inner>,
    /// The [`Working`] guards that live.
    working: AtomicUsize,
    budget: Budget,
}

/// A calculation that runs ([`Cache::work`]).
pub struct Working<'a>(&'a Cache);

impl Drop for Working<'_> {
    fn drop(&mut self) {
        self.0.working.fetch_sub(1, Ordering::AcqRel);
    }
}

impl fmt::Debug for Cache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cache({:?})", self.stats())
    }
}

impl Cache {
    /// An empty cache that charges `budget`.
    pub fn new(budget: Budget) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            working: AtomicUsize::new(0),
            budget,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    /// The value of `key`, marking it used. Counts a hit or a miss.
    pub fn get(&self, key: &CacheKey) -> Option<CacheValue> {
        let mut g = self.lock();
        match g.map.get(key).map(|e| e.value.clone()) {
            Some(v) => {
                g.hits += 1;
                g.touch(key);
                Some(v)
            }
            None => {
                g.misses += 1;
                None
            }
        }
    }

    /// True if `key` is stored (no use mark, no counters).
    pub fn contains(&self, key: &CacheKey) -> bool {
        self.lock().map.contains_key(key)
    }

    /// Store a value. Evicts unpinned entries until its bytes fit the budget; returns false
    /// (nothing stored) if they do not fit the set limit. Above the cap the value is stored all
    /// the same: its step holds it anyway, and the memory watch drops it when it is not pinned.
    /// Replacing a key keeps its pins.
    pub fn insert(&self, key: CacheKey, value: CacheValue) -> bool {
        self.store(key, value, 0)
    }

    /// [`Cache::insert`] and [`Cache::pin`] in one step: no eviction can come between them.
    pub fn insert_pinned(&self, key: CacheKey, value: CacheValue) -> bool {
        self.store(key, value, 1)
    }

    /// [`Cache::insert_pinned`] for a value that a build must have: it is stored also when the
    /// budget has no room for it.
    pub(crate) fn insert_held(&self, key: CacheKey, value: CacheValue) {
        self.pin_when_stored(key);
        self.store(key, value, 0);
    }

    fn store(&self, key: CacheKey, value: CacheValue, new_pins: u32) -> bool {
        let bytes = value.bytes();
        let mut g = self.lock();
        let awaited = g.awaited.remove(&key);
        let new_pins = new_pins + u32::from(awaited);
        let pins = g.map.get(&key).map_or(0, |e| e.pins);
        if pins > 0 {
            // Keep the pinned entry alive while it is replaced.
            if let Some(e) = g.map.get_mut(&key) {
                e.pins = 0;
            }
        }
        g.remove(&key, &self.budget);
        if !g.charge_needed(&self.budget, bytes) {
            if !awaited {
                return false;
            }
            self.budget.force_charge(bytes);
        }
        g.tick += 1;
        let tick = g.tick;
        g.map.insert(
            key,
            Entry {
                value,
                bytes,
                tick,
                pins: pins + new_pins,
                cost: Duration::ZERO,
            },
        );
        g.order.insert(tick, key);
        g.bytes += bytes;
        g.inserts += 1;
        true
    }

    /// Bytes of the entries that nobody uses now.
    pub fn unpinned_bytes(&self) -> u64 {
        let g = self.lock();
        let unpinned = g.map.values().filter(|e| e.pins == 0);
        unpinned.map(|e| e.bytes).sum()
    }

    /// Evict unpinned entries (least recently used first) until `bytes` can be charged to the
    /// budget. Returns true if they fit now. Charges nothing.
    pub fn make_room(&self, bytes: u64) -> bool {
        let mut g = self.lock();
        while self.budget.available() < bytes {
            if g.evict_one(&self.budget).is_none() {
                return false;
            }
        }
        true
    }

    /// Evict unpinned entries until the budget is not over its limit (the limit became lower).
    /// Spare memory goes first: it costs less to make again. Returns the bytes of the entries.
    pub fn evict_to_limit(&self) -> u64 {
        if self.budget.used() > self.budget.limit() {
            self.budget.give_back_spare();
        }
        let mut g = self.lock();
        let mut freed = 0;
        while self.budget.used() > self.budget.limit() {
            match g.evict_one(&self.budget) {
                Some(b) => freed += b,
                None => break,
            }
        }
        freed
    }

    /// Charge `bytes` to the budget, evicting least recently used unpinned entries first.
    /// False if they do not fit with every unpinned entry gone.
    pub fn charge_evicting(&self, bytes: u64) -> bool {
        let mut g = self.lock();
        loop {
            if self.budget.try_charge(bytes) {
                return true;
            }
            if g.evict_one(&self.budget).is_none() {
                return false;
            }
        }
    }

    /// Charge `bytes` that a running step must have. As [`Cache::charge_evicting`], but low free
    /// memory alone does not refuse them: when every unpinned entry is gone and only the cap is
    /// in the way, the charge goes above the cap. False if they do not fit the set limit.
    pub fn charge_needed(&self, bytes: u64) -> bool {
        self.lock().charge_needed(&self.budget, bytes)
    }

    /// Evict unpinned entries until the cache holds at most `bytes`. Returns the bytes freed.
    pub fn shrink_to(&self, bytes: u64) -> u64 {
        let mut g = self.lock();
        let mut freed = 0;
        while g.bytes > bytes {
            match g.evict_one(&self.budget) {
                Some(b) => freed += b,
                None => break,
            }
        }
        freed
    }

    /// Mark entries used, without a hit or a miss.
    pub fn touch_all(&self, keys: impl Iterator<Item = CacheKey>) {
        let mut g = self.lock();
        for k in keys {
            g.touch(&k);
        }
    }

    /// The time of the last use of any entry, for [`Cache::shrink_old`].
    pub fn now(&self) -> u64 {
        self.lock().tick
    }

    /// Tells that a calculation with this cache runs, until the guard drops. A step can take
    /// minutes without one look at the cache.
    pub fn work(&self) -> Working<'_> {
        self.working.fetch_add(1, Ordering::AcqRel);
        Working(self)
    }

    /// Whether a calculation runs ([`Cache::work`]).
    pub fn works(&self) -> bool {
        self.working.load(Ordering::Acquire) > 0
    }

    /// Evict unpinned entries that were last used at `since` or before, oldest first, until the
    /// cache holds at most `bytes`. Newer entries stay, also above `bytes`. Returns the bytes freed.
    pub fn shrink_old(&self, bytes: u64, since: u64) -> u64 {
        let mut g = self.lock();
        let mut freed = 0;
        while g.bytes > bytes {
            let oldest = g.oldest_unpinned().filter(|(tick, _)| *tick <= since);
            let Some((_, key)) = oldest else { break };
            freed += g.evict(&key, &self.budget).unwrap_or(0);
        }
        freed
    }

    /// The time that the value of `key` took, for [`Cache::shrink_cheap`].
    pub fn set_cost(&self, key: &CacheKey, cost: Duration) {
        if let Some(e) = self.lock().map.get_mut(key) {
            e.cost = cost;
        }
    }

    /// Evict unpinned entries until the cache holds at most `bytes`: first those that are made
    /// again in the shortest time for their size, and of equal ones the oldest. Returns the bytes
    /// freed.
    pub fn shrink_cheap(&self, bytes: u64) -> u64 {
        let mut g = self.lock();
        if g.bytes <= bytes {
            return 0;
        }
        let unpinned = g.map.iter().filter(|(_, e)| e.pins == 0);
        let mut order: Vec<_> = unpinned.map(|(k, e)| (e.worth(), e.tick, *k)).collect();
        order.sort_unstable();
        let mut freed = 0;
        for (_, _, key) in order {
            if g.bytes <= bytes {
                break;
            }
            freed += g.evict(&key, &self.budget).unwrap_or(0);
        }
        freed
    }

    /// Pin an entry (not evictable until unpinned as often). False if absent.
    pub fn pin(&self, key: &CacheKey) -> bool {
        let mut g = self.lock();
        match g.map.get_mut(key) {
            Some(e) => {
                e.pins += 1;
                true
            }
            None => false,
        }
    }

    /// Pin the entry of `key` now, or in the moment in which it is stored. It is then stored also
    /// when the budget has no room for it. So nothing can remove a result between the step that
    /// makes it and the one that holds it.
    pub(crate) fn pin_when_stored(&self, key: CacheKey) {
        let mut g = self.lock();
        match g.map.get_mut(&key) {
            Some(e) => e.pins += 1,
            None => {
                g.awaited.insert(key);
            }
        }
    }

    /// Wait no longer for the entry of `key`. True when it came and is pinned.
    pub(crate) fn has_come(&self, key: &CacheKey) -> bool {
        !self.lock().awaited.remove(key)
    }

    /// Undo one [`Cache::pin`].
    pub fn unpin(&self, key: &CacheKey) {
        if let Some(e) = self.lock().map.get_mut(key) {
            e.pins = e.pins.saturating_sub(1);
        }
    }

    /// Remove an entry (pinned or not).
    pub fn remove(&self, key: &CacheKey) -> Option<CacheValue> {
        self.lock().remove(key, &self.budget)
    }

    /// Remove an entry that nothing uses now.
    pub(crate) fn remove_unpinned(&self, key: &CacheKey) {
        let mut g = self.lock();
        if g.map.get(key).is_some_and(|e| e.pins == 0) {
            g.remove(key, &self.budget);
        }
    }

    /// Remove every unpinned entry.
    pub fn clear(&self) {
        self.shrink_to(0);
    }

    pub fn len(&self) -> usize {
        self.lock().map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes held.
    pub fn bytes(&self) -> u64 {
        self.lock().bytes
    }

    pub fn stats(&self) -> CacheStats {
        let g = self.lock();
        CacheStats {
            entries: g.map.len(),
            bytes: g.bytes,
            hits: g.hits,
            misses: g.misses,
            inserts: g.inserts,
            evictions: g.evictions,
            pinned: g.map.values().filter(|e| e.pins > 0).count(),
            over_cap: g.over_cap,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::{Field, FieldKind};
    use crate::region::Region;

    fn outputs(n: u32) -> CacheValue {
        // n x n mask: 4 n^2 bytes
        let f = Field::new(FieldKind::Mask, Region::on_grid(1.0, 0, 0, n, n));
        let mut o = Outputs::new();
        o.insert("out".into(), Data::from(f));
        CacheValue::Outputs(Arc::new(o))
    }

    fn key(i: u64) -> CacheKey {
        KeyHasher::new("t").u64("i", i).finish()
    }

    #[test]
    fn keys_are_distinct_and_stable() {
        let a = KeyHasher::new("d").str("a", "bc").finish();
        let b = KeyHasher::new("d").str("ab", "c").finish();
        assert_ne!(a, b);
        assert_eq!(a, KeyHasher::new("d").str("a", "bc").finish());
        assert_ne!(
            KeyHasher::new("d").f64("x", 0.0).finish(),
            KeyHasher::new("d").f64("x", -0.0).finish()
        );
        assert_ne!(
            KeyHasher::new("d").key("k", &a).finish(),
            KeyHasher::new("e").key("k", &a).finish()
        );
        assert_eq!(a.short().len(), 16);
        assert!(format!("{a:?}").starts_with("CacheKey("));
    }

    #[test]
    fn spare_memory_goes_before_a_step_is_refused() {
        let b = Budget::new(100);
        let c = Cache::new(b.clone());
        // 60 bytes that nobody uses, as the idle buffers of a pool
        let spare = Arc::new(Mutex::new(Some(b.force_guard(60))));
        let idle = spare.clone();
        b.set_give_back(Some(Arc::new(move || drop(idle.lock().unwrap().take()))));
        assert!(c.charge_needed(40));
        assert!(spare.lock().unwrap().is_some(), "there is room");
        assert!(c.charge_needed(50), "the spare memory went");
        assert_eq!((b.used(), c.stats().over_cap), (90, 0));
        assert!(!c.charge_needed(11), "the set limit still holds");
        // the free memory of the computer falls: the spare memory goes before a result
        b.release(90);
        assert!(c.insert(key(1), outputs(2)));
        *spare.lock().unwrap() = Some(b.force_guard(60));
        b.set_cap(20);
        assert_eq!(c.evict_to_limit(), 0);
        assert_eq!((b.used(), c.contains(&key(1))), (16, true));
        // without a pool nothing changes
        b.set_give_back(None);
        assert!(!c.charge_needed(200));
    }

    #[test]
    fn hit_miss_and_lru_eviction() {
        let b = Budget::new(3 * 64);
        let c = Cache::new(b.clone());
        assert!(c.insert(key(1), outputs(4)));
        assert!(c.insert(key(2), outputs(4)));
        assert!(c.insert(key(3), outputs(4)));
        assert_eq!(b.used(), 192);
        assert!(c.get(&key(1)).is_some()); // 1 is now the most recent
        assert!(c.get(&key(9)).is_none());
        assert!(c.insert(key(4), outputs(4))); // evicts 2
        assert!(!c.contains(&key(2)));
        assert!(c.contains(&key(1)) && c.contains(&key(3)) && c.contains(&key(4)));
        let s = c.stats();
        assert_eq!((s.hits, s.misses, s.evictions, s.entries), (1, 1, 1, 3));
        assert_eq!(s.bytes, 192);
        assert!(!c.is_empty());
        assert!(format!("{c:?}").contains("entries"));
    }

    #[test]
    fn pins_block_eviction() {
        let b = Budget::new(128);
        let c = Cache::new(b.clone());
        c.insert(key(1), outputs(4));
        c.insert(key(2), outputs(4));
        assert!(c.pin(&key(1)));
        assert!(c.pin(&key(2)));
        assert!(!c.pin(&key(7)));
        assert!(!c.insert(key(3), outputs(4)));
        assert_eq!(c.stats().pinned, 2);
        c.unpin(&key(1));
        assert!(c.insert(key(3), outputs(4)));
        assert!(!c.contains(&key(1)));
        assert!(c.contains(&key(2)));
        c.unpin(&key(2));
        c.unpin(&key(2)); // saturates
        assert_eq!(c.stats().pinned, 0);
    }

    #[test]
    fn an_awaited_entry_is_pinned_when_it_comes() {
        let size = outputs(8).bytes();
        let c = Cache::new(Budget::new(size));
        c.pin_when_stored(key(1));
        assert!(c.insert(key(1), outputs(8)));
        assert!(c.has_come(&key(1)));
        assert!(!c.insert(key(2), outputs(8)), "the first one cannot go");
        // also when the budget has no room
        c.pin_when_stored(key(2));
        assert!(c.insert(key(2), outputs(8)));
        assert_eq!(c.budget().used(), 2 * size);
        // one that is there already, and one that never comes
        c.pin_when_stored(key(2));
        c.pin_when_stored(key(3));
        assert!(c.has_come(&key(2)) && !c.has_come(&key(3)));
        assert!(!c.insert(key(3), outputs(8)));
        c.unpin(&key(1));
        c.unpin(&key(2));
        assert_eq!(c.shrink_to(0), size);
        c.unpin(&key(2));
        assert_eq!(c.shrink_to(0), size);
    }

    #[test]
    fn make_room_charge_and_shrink() {
        let b = Budget::new(128);
        let c = Cache::new(b.clone());
        c.insert(key(1), outputs(4));
        c.insert(key(2), outputs(4));
        assert!(c.make_room(64));
        assert_eq!(c.len(), 1);
        assert!(!c.make_room(1000));
        assert!(c.is_empty());
        assert!(c.charge_evicting(100));
        assert_eq!(b.used(), 100);
        assert!(!c.charge_evicting(100));
        b.release(100);
        c.insert(key(1), outputs(4));
        c.insert(key(2), outputs(2));
        assert_eq!(c.bytes(), 80);
        assert_eq!(c.shrink_to(20), 64);
        assert_eq!(c.bytes(), 16);
        c.clear();
        assert!(c.is_empty());
        assert_eq!(b.used(), 0);
    }

    #[test]
    fn cheap_results_go_first_and_the_results_in_use_stay() {
        let c = Cache::new(Budget::new(1000));
        for i in 1..=4 {
            c.insert(key(i), outputs(4)); // 64 bytes each
        }
        c.insert(key(5), outputs(2));
        let ms = Duration::from_millis;
        c.set_cost(&key(1), ms(9));
        c.set_cost(&key(2), ms(1));
        c.set_cost(&key(3), ms(5));
        c.set_cost(&key(5), ms(4)); // for its size more than 3
        c.pin(&key(4)); // no cost
        assert_eq!(c.shrink_cheap(300), 0);
        assert_eq!(c.shrink_cheap(208), 64);
        assert!(!c.contains(&key(2)));
        assert_eq!(c.shrink_cheap(144), 64);
        assert!(!c.contains(&key(3)));
        assert_eq!(c.shrink_cheap(0), 80);
        assert!(c.contains(&key(4)));
        assert_eq!(c.bytes(), 64);
    }

    #[test]
    fn old_results_go_first_and_the_results_in_use_stay() {
        let c = Cache::new(Budget::new(1000));
        for i in 1..=4 {
            c.insert(key(i), outputs(4)); // 64 bytes each
        }
        let since = c.now();
        c.touch_all([key(1), key(9)].into_iter()); // 9 is not stored
        c.insert(key(5), outputs(4));
        // one of 2, 3, 4 may stay
        assert_eq!(c.shrink_old(192, since), 128);
        assert!(c.contains(&key(1)) && c.contains(&key(4)) && c.contains(&key(5)));
        // what is in use stays, also above the limit
        assert_eq!(c.shrink_old(0, since), 64);
        assert_eq!(c.bytes(), 128);
        assert_eq!(c.stats().hits + c.stats().misses, 0);
    }

    #[test]
    fn replace_and_remove_release_bytes() {
        let b = Budget::new(1000);
        let c = Cache::new(b.clone());
        c.insert(key(1), outputs(4));
        c.pin(&key(1));
        c.insert(key(1), outputs(2));
        assert_eq!(b.used(), 16);
        assert_eq!(c.stats().pinned, 1);
        assert!(c.remove(&key(1)).is_some());
        assert!(c.remove(&key(1)).is_none());
        assert_eq!(b.used(), 0);
        assert!(c.budget().same(&b));
    }

    #[test]
    fn values_and_states() {
        struct S;
        impl crate::node::SimState for S {
            fn bytes(&self) -> u64 {
                10
            }
        }
        let v = CacheValue::State(GlobalState::new(S), Arc::default());
        assert_eq!(v.bytes(), 10);
        assert!(v.as_state().is_some() && v.as_outputs().is_none());
        let o = outputs(2);
        assert_eq!(o.bytes(), 16);
        assert!(o.as_outputs().is_some() && o.as_state().is_none());
        // one field as an output and twice in a mask set is one allocation
        let r = crate::region::Region::on_grid(1.0, 0, 0, 4, 4);
        let f = Arc::new(Field::new(crate::field::FieldKind::Mask, r));
        let mut m = crate::maskset::MaskSet::default();
        m.insert("user.a", f.clone()).unwrap();
        m.insert("user.b", f.clone()).unwrap();
        m.insert("user.c", Arc::new(Field::clone(&f))).unwrap();
        let o = Outputs::from([("a".into(), Data::from(f.clone())), ("m".into(), m.into())]);
        assert_eq!(CacheValue::Outputs(Arc::new(o)).bytes(), 2 * f.bytes());
    }
}
