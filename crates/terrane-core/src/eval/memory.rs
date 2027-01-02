//! The memory watch: the process leaves room for the other programs of the computer.
//!
//! The limit of a [`Budget`] comes from the size of the RAM. It does not know what the other
//! programs use. On a computer with 31 GiB the results of old previews filled 15.6 GiB while the
//! desktop used the rest: the system had no free memory, stood still, and stopped the app.
//!
//! [`MemoryWatch`] reads the free memory some times each second and sets the cap of the budget
//! ([`Budget::set_cap`]). When the free memory falls below a reserve, the cap falls below the
//! used bytes: the allocator gives its free blocks back to the system, and the cache drops its
//! least recently used results. When the memory is free again, the cap rises to the limit.
//!
//! The watch changes only what the cache keeps, never a result.
//!
//! When that is not enough, a [`MemoryGuard`] stops the work: below [`Memory::critical`] the
//! system soon swaps or stops programs, and then the computer does not answer. The decision is a
//! function of numbers only ([`Memory::pressure`]).

use crate::eval::budget::Budget;
use crate::eval::cache::Cache;
use crate::eval::request::CancelToken;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

const GIB: u64 = 1 << 30;
/// Time between two looks at the free memory.
const PERIOD: Duration = Duration::from_millis(250);
/// The smallest time between two calls that empty the free lists of the allocator.
const TRIM_PERIOD: Duration = Duration::from_secs(5);
/// The cap is never below this, so a preview still runs on a full computer.
const MIN_CAP: u64 = GIB;
/// Time between two looks of a [`MemoryGuard`]. A few threads can fill about 2 GiB in a second.
const GUARD_PERIOD: Duration = Duration::from_millis(50);
/// So long the free memory can be below [`Memory::critical`] before the work stops: the cache
/// gives its results back in this time.
const PATIENCE: Duration = Duration::from_secs(1);

/// The memory of the computer, or of the group of processes that this process is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What programs can take before the system swaps or stops them.
    pub available: u64,
}

impl Memory {
    /// `/proc/meminfo`, and the limits of the control groups of this process (a container, or
    /// a start with `systemd-run -p MemoryMax=`). `None` when it cannot be read.
    pub fn read() -> Option<Self> {
        let system = Self::parse(&std::fs::read_to_string("/proc/meminfo").ok()?)?;
        let groups = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
        Some(system.with_groups_of(Path::new("/sys/fs/cgroup"), &groups))
    }

    /// `MemTotal` and `MemAvailable` of a `/proc/meminfo` text.
    pub fn parse(meminfo: &str) -> Option<Self> {
        Some(Self {
            total: crate::eval::budget::parse_mem_total(meminfo)?,
            available: crate::eval::budget::parse_mem_line(meminfo, "MemAvailable:")?,
        })
    }

    /// The smallest of this memory and of the limits of the groups in a `/proc/self/cgroup`
    /// text. A computer can have both versions of the groups; then one of them limits the memory.
    fn with_groups_of(mut self, root: &Path, cgroup: &str) -> Self {
        if let Some(g) = group_path(cgroup) {
            self = self.with_groups(root, &g, &VERSION_2);
        }
        if let Some(g) = group_path_v1(cgroup) {
            self = self.with_groups(&root.join("memory"), &g, &VERSION_1);
        }
        self
    }

    /// The smallest of this memory and of the limits of `group` and the groups above it.
    fn with_groups(mut self, root: &Path, group: &Path, names: &GroupFiles) -> Self {
        for g in group.ancestors() {
            let dir = root.join(g);
            let number = |file: &str| -> Option<u64> {
                std::fs::read_to_string(dir.join(file))
                    .ok()?
                    .trim()
                    .parse()
                    .ok()
            };
            // No limit is the text "max" in version 2, and a number above all memory in version 1.
            let limit = names.limits.iter().filter_map(|f| number(f)).min();
            let (Some(limit), Some(used)) = (limit, number(names.used)) else {
                continue;
            };
            // The system takes the cached files of a group back when the group needs memory, also
            // those that were read often.
            let stat = std::fs::read_to_string(dir.join("memory.stat")).unwrap_or_default();
            let files: u64 = (stat.lines())
                .filter_map(|l| names.files.iter().find_map(|f| l.strip_prefix(f)))
                .filter_map(|n| n.trim().parse::<u64>().ok())
                .sum();
            self.total = self.total.min(limit);
            self.available = self
                .available
                .min(limit.saturating_sub(used.saturating_sub(files)));
        }
        self
    }

    /// The bytes that stay free for the other programs: a fifth of the memory, 1 to 8 GiB,
    /// and at most a quarter on a small computer.
    pub fn reserve(&self) -> u64 {
        (self.total / 5).clamp(GIB, 8 * GIB).min(self.total / 4)
    }

    /// The cap of a budget that has `used` bytes now: it may take the available memory down to
    /// the reserve.
    pub fn cap(&self, used: u64) -> u64 {
        used.saturating_add(self.available)
            .saturating_sub(self.reserve())
            .max(MIN_CAP.min(self.total / 4))
    }

    /// Below this the system soon swaps or stops programs: a sixteenth of the memory, 512 MiB to
    /// 2 GiB, and at most an eighth on a small computer.
    pub fn critical(&self) -> u64 {
        (self.total / 16)
            .clamp(GIB / 2, 2 * GIB)
            .min(self.total / 8)
    }

    /// The bytes that work which starts now can take.
    pub fn room(&self) -> u64 {
        self.available.saturating_sub(self.critical())
    }

    /// What a program must do that holds `own` bytes, when the free memory has been below
    /// [`Memory::critical`] for `low_for` and now falls by `fall` bytes in a second.
    pub fn pressure(&self, own: u64, low_for: Duration, fall: u64) -> Pressure {
        let critical = self.critical();
        if self.available >= self.reserve() {
            Pressure::Free
        } else if self.available >= critical || own < critical {
            // A small program that stops does not help: the others use the memory.
            Pressure::BackOff
        } else if self.available < (critical / 2).max(fall / 2) || low_for >= PATIENCE {
            // Nodes need some time to see the stop: half a second at the present speed.
            Pressure::Stop
        } else {
            Pressure::BackOff
        }
    }
}

/// "12.3 GiB".
pub fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
}

/// What the free memory of the computer permits ([`Memory::pressure`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    /// Work on.
    Free,
    /// Give the cache back and run fewer jobs at the same time ([`MemoryWatch`] does both).
    BackOff,
    /// Stop the work.
    Stop,
}

/// The memory of the computer, and the bytes that this process holds.
pub type MemoryReader = Arc<dyn Fn() -> Option<(Memory, u64)> + Send + Sync>;

/// The [`MemoryReader`] of this computer.
pub fn system_memory() -> MemoryReader {
    Arc::new(|| Some((Memory::read()?, own_bytes())))
}

/// The resident memory of this process. All of the memory when it cannot be read.
fn own_bytes() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    crate::eval::budget::parse_mem_line(&status, "VmRSS:").unwrap_or(u64::MAX)
}

/// Cancels work when the free memory of the computer gets too low, until it drops.
#[derive(Debug)]
pub struct MemoryGuard {
    /// The thread ends when this side is gone.
    _stop: Sender<()>,
    hit: Arc<OnceLock<Memory>>,
}

impl MemoryGuard {
    /// Cancel `work` when `read` says [`Pressure::Stop`]. `None` when the memory of this system
    /// cannot be read.
    pub fn start(work: &CancelToken, read: MemoryReader) -> Option<Self> {
        read()?;
        let (stop, gone) = channel();
        let hit = Arc::new(OnceLock::new());
        let (work, seen) = (work.clone(), hit.clone());
        std::thread::Builder::new()
            .name("terrane-guard".into())
            .spawn(move || guard(&work, &gone, &read, &seen))
            .ok()?;
        Some(Self { _stop: stop, hit })
    }

    /// The memory at the moment when the guard stopped the work.
    pub fn stopped(&self) -> Option<Memory> {
        self.hit.get().copied()
    }
}

fn guard(work: &CancelToken, gone: &Receiver<()>, read: &MemoryReader, hit: &OnceLock<Memory>) {
    let mut low_since: Option<Instant> = None;
    let mut last: Option<(Instant, u64)> = None;
    while let Err(RecvTimeoutError::Timeout) = gone.recv_timeout(GUARD_PERIOD) {
        let Some((mut m, mut own)) = read() else {
            continue;
        };
        if m.available < m.critical() && low_since.is_none() {
            // Freed blocks that the allocator keeps count as used memory.
            crate::eval::heap::give_back_free_blocks();
            (m, own) = read().unwrap_or((m, own));
        }
        let now = Instant::now();
        let before = last.replace((now, m.available));
        if m.available >= m.critical() {
            low_since = None;
            continue;
        }
        let fall = before.map_or(0, |(at, free)| {
            let time = (now - at).max(GUARD_PERIOD / 2).as_secs_f64();
            (free.saturating_sub(m.available) as f64 / time) as u64
        });
        let low_for = low_since.get_or_insert_with(Instant::now).elapsed();
        if m.pressure(own, low_for, fall) == Pressure::Stop && !work.is_cancelled() {
            let _ = hit.set(m);
            work.cancel();
            return;
        }
    }
}

/// The names of the files of a control group, and of the cached files in its `memory.stat`.
struct GroupFiles {
    limits: &'static [&'static str],
    used: &'static str,
    files: &'static [&'static str],
}

const VERSION_2: GroupFiles = GroupFiles {
    limits: &["memory.max", "memory.high"],
    used: "memory.current",
    files: &["active_file ", "inactive_file "],
};

const VERSION_1: GroupFiles = GroupFiles {
    limits: &["memory.limit_in_bytes"],
    used: "memory.usage_in_bytes",
    files: &["total_active_file ", "total_inactive_file "],
};

/// The group of a `/proc/self/cgroup` text (version 2), relative to the root.
fn group_path(cgroup: &str) -> Option<PathBuf> {
    let p = cgroup.lines().find_map(|l| l.strip_prefix("0::/"))?;
    Some(PathBuf::from(p))
}

/// The memory group of a `/proc/self/cgroup` text (version 1, lines `4:memory:/path`), relative
/// to the folder of the memory groups.
fn group_path_v1(cgroup: &str) -> Option<PathBuf> {
    cgroup.lines().find_map(|l| {
        let mut parts = l.splitn(3, ':').skip(1);
        let (kinds, path) = (parts.next()?, parts.next()?);
        let memory = kinds.split(',').any(|k| k == "memory");
        memory.then(|| PathBuf::from(path.trim_start_matches('/')))
    })
}

/// Watches the memory for one cache until it drops.
#[derive(Debug)]
pub struct MemoryWatch {
    /// The thread ends when this side is gone.
    _stop: Sender<()>,
    /// The cap is never above this ([`MemoryWatch::set_most`]).
    most: Arc<AtomicU64>,
    /// What a cache without work keeps ([`MemoryWatch::set_idle`]).
    idle: Arc<AtomicU64>,
}

impl MemoryWatch {
    /// Start the watch of `cache` and its budget. `None` when the memory of this system cannot
    /// be read, or no thread starts: the limit of the budget then stays the only rule.
    pub fn start(cache: &Arc<Cache>) -> Option<Self> {
        Memory::read()?;
        Self::with_source(cache, PERIOD, Memory::read)
    }

    fn with_source(
        cache: &Arc<Cache>,
        period: Duration,
        read: impl Fn() -> Option<Memory> + Send + 'static,
    ) -> Option<Self> {
        let (stop, gone) = channel();
        let most = Arc::new(AtomicU64::new(u64::MAX));
        // The first look is now: a request can start before the thread does.
        if let Some(m) = read() {
            apply(cache, &m, &most);
        }
        let idle = Arc::new(AtomicU64::new(u64::MAX));
        let (weak, top, rest) = (Arc::downgrade(cache), most.clone(), idle.clone());
        std::thread::Builder::new()
            .name("terrane-memory".into())
            .spawn(move || run(&weak, &gone, period, read, &top, &rest))
            .ok()?;
        Some(Self {
            _stop: stop,
            most,
            idle,
        })
    }

    /// A cache that had no use for [`TRIM_PERIOD`] goes down to `keep` bytes from now on
    /// (`u64::MAX`, the start value: it keeps all). For the window, which waits for its user most
    /// of the time. The results that a running request needs are in use and stay.
    pub fn set_idle(&self, keep: u64) {
        self.idle.store(keep, Ordering::Release);
    }

    /// From now on the cap is at most `most` (`u64::MAX`: only the free memory counts). The next
    /// look sets it.
    pub fn set_most(&self, most: u64) {
        self.most.store(most, Ordering::Release);
    }
}

/// Set the cap for the memory `m` and evict what is above it. The bytes evicted.
fn apply(cache: &Cache, m: &Memory, most: &AtomicU64) -> u64 {
    let budget: &Budget = cache.budget();
    budget.set_cap(m.cap(budget.used()).min(most.load(Ordering::Acquire)));
    cache.evict_to_limit()
}

/// Tells when the cache had no use for [`TRIM_PERIOD`]: one time after each use. Not the end of a
/// preview, because the pictures on the cards come after it and need its results.
#[derive(Default)]
struct Quiet {
    /// `None` before the first look, which counts as a use.
    tick: Option<u64>,
    /// The first look at `tick`; `None` when it was told.
    since: Option<Instant>,
}

impl Quiet {
    /// `busy`: a calculation runs now.
    fn begins(&mut self, tick: u64, busy: bool, now: Instant) -> bool {
        if busy || Some(tick) != self.tick {
            (self.tick, self.since) = (Some(tick), Some(now));
        }
        let begins = self.since.is_some_and(|t| now - t >= TRIM_PERIOD);
        if begins {
            self.since = None;
        }
        begins
    }
}

fn run(
    cache: &Weak<Cache>,
    gone: &Receiver<()>,
    period: Duration,
    read: impl Fn() -> Option<Memory>,
    most: &AtomicU64,
    idle: &AtomicU64,
) {
    let mut trimmed: Option<Instant> = None;
    let mut quiet = Quiet::default();
    while let Err(RecvTimeoutError::Timeout) = gone.recv_timeout(period) {
        let Some(cache) = cache.upgrade() else { return };
        let Some(mut m) = read() else { continue };
        // Blocks that finished steps freed count as used memory. Near the reserve they go first,
        // and results only after them.
        let short = m.available < m.reserve() + m.reserve() / 2;
        if short && trimmed.is_none_or(|t| t.elapsed() >= TRIM_PERIOD) {
            crate::eval::heap::give_back_free_blocks();
            trimmed = Some(Instant::now());
            m = read().unwrap_or(m);
        }
        if quiet.begins(cache.now(), cache.works(), Instant::now()) {
            // Cheap results first: one preview of a large graph makes much more than a small
            // change needs again.
            cache.shrink_cheap(idle.load(Ordering::Acquire));
            crate::eval::heap::give_back_free_blocks();
        }
        apply(&cache, &m, most);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Data;
    use crate::eval::cache::{CacheValue, KeyHasher, Outputs};
    use crate::field::{Field, FieldKind};
    use crate::region::Region;

    const MIB: u64 = 1 << 20;

    #[test]
    fn a_quiet_cache_is_told_one_time_after_each_use() {
        let t = Instant::now();
        let s = Duration::from_secs;
        let mut q = Quiet::default();
        assert!(!q.begins(3, false, t + s(50)));
        assert!(
            q.begins(3, false, t + s(55)),
            "the cache had results at the start"
        );
        assert!(!q.begins(3, false, t + s(60)));
        assert!(!q.begins(4, false, t + s(61)));
        assert!(!q.begins(9, false, t + s(65)));
        assert!(!q.begins(9, false, t + s(69)));
        assert!(q.begins(9, false, t + s(70)));
        assert!(!q.begins(9, false, t + s(99)));
        // a step of a minute
        assert!(!q.begins(12, true, t + s(100)));
        assert!(!q.begins(12, true, t + s(160)));
        assert!(!q.begins(12, false, t + s(164)));
        assert!(q.begins(12, false, t + s(165)));
    }

    #[test]
    fn an_idle_cache_goes_down_to_what_it_keeps() {
        let cache = cache_with(10, 64 * MIB);
        let read = || Some(mem(1000 * MIB, 900 * MIB));
        let watch = MemoryWatch::with_source(&cache, Duration::from_millis(5), read).unwrap();
        watch.set_idle(3 * MIB);
        assert_eq!(cache.len(), 10);
        let f = Field::new(FieldKind::Mask, Region::on_grid(1.0, 0, 0, 512, 512));
        let mut o = Outputs::new();
        o.insert("out".into(), Data::from(f));
        let key = KeyHasher::new("used").finish();
        cache.insert(key, CacheValue::Outputs(Arc::new(o)));
        let work = cache.work();
        std::thread::sleep(TRIM_PERIOD + Duration::from_millis(500));
        assert_eq!(cache.len(), 11, "a long step runs");
        drop(work);
        let end = Instant::now() + TRIM_PERIOD * 4;
        while cache.bytes() > 3 * MIB && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(cache.bytes(), 3 * MIB);
    }

    fn mem(total: u64, available: u64) -> Memory {
        Memory { total, available }
    }

    /// `n` results of 1 MiB each, as the previews of a session leave them.
    fn cache_with(n: u64, limit: u64) -> Arc<Cache> {
        let cache = Arc::new(Cache::new(Budget::new(limit)));
        for i in 0..n {
            let f = Field::new(FieldKind::Mask, Region::on_grid(1.0, 0, 0, 512, 512));
            let mut o = Outputs::new();
            o.insert("out".into(), Data::from(f));
            let key = KeyHasher::new("t").u64("i", i).finish();
            assert!(cache.insert(key, CacheValue::Outputs(Arc::new(o))));
        }
        cache
    }

    #[test]
    fn the_free_memory_is_read_from_the_system_text() {
        let m = Memory::parse("MemTotal: 32000000 kB\nMemFree: 5 kB\nMemAvailable: 9000 kB\n");
        assert_eq!(m, Some(mem(32_000_000 << 10, 9000 << 10)));
        assert_eq!(Memory::parse("MemTotal: 32000000 kB\n"), None);
        #[cfg(target_os = "linux")]
        assert!(Memory::read().is_some_and(|m| m.total > 0));
    }

    /// The case of the report: 31 GiB, the desktop and other programs use 15 GiB.
    #[test]
    fn a_full_computer_lowers_the_cap_and_a_free_one_does_not() {
        let total = 31 * GIB;
        let reserve = mem(total, 0).reserve();
        assert_eq!(reserve, total / 5);
        // the app holds 15 GiB, 1 GiB is left: it must give back what the reserve misses
        assert_eq!(mem(total, GIB).cap(15 * GIB), 16 * GIB - reserve);
        // nothing else runs: the cap is above half of the memory, the limit stays the rule
        assert!(mem(total, 29 * GIB).cap(0) > total / 2);
        // no memory at all: a preview can still run
        assert_eq!(mem(total, 0).cap(0), GIB);
        // a small computer keeps a smaller reserve
        assert_eq!(mem(2 * GIB, 0).reserve(), GIB / 2);
    }

    /// A build that is as large as its budget (half of the memory) goes on while the desktop has
    /// its usual share; only the last sixteenth of the memory stops it.
    #[test]
    fn work_stops_only_when_the_computer_is_in_danger() {
        let no_time = Duration::ZERO;
        for (total, desktop) in [(8, 2), (16, 4), (32, 6)] {
            let (total, build) = (total * GIB, total * GIB / 2);
            let m = mem(total, total - build - desktop * GIB);
            assert_eq!(m.pressure(build, PATIENCE, 0), Pressure::Free, "{m:?}");
        }
        let m = |available| mem(16 * GIB, available);
        assert_eq!(m(0).critical(), GIB);
        assert_eq!(mem(8 * GIB, 0).critical(), GIB / 2);
        assert_eq!(mem(64 * GIB, 0).critical(), 2 * GIB);
        assert_eq!(mem(2 * GIB, 0).critical(), GIB / 4);
        assert_eq!(m(2 * GIB).pressure(9 * GIB, PATIENCE, 0), Pressure::BackOff);
        // the cache gets a second to give its results back
        let low = m(GIB - 1);
        assert_eq!(low.pressure(9 * GIB, no_time, 0), Pressure::BackOff);
        assert_eq!(low.pressure(9 * GIB, PATIENCE, 0), Pressure::Stop);
        // no time for that
        assert_eq!(m(GIB / 4).pressure(9 * GIB, no_time, 0), Pressure::Stop);
        // it falls so fast that there is no time either
        assert_eq!(low.pressure(9 * GIB, no_time, 3 * GIB), Pressure::Stop);
        assert_eq!(low.pressure(9 * GIB, no_time, GIB), Pressure::BackOff);
        // the other programs use the memory
        assert_eq!(m(0).pressure(GIB / 2, PATIENCE, 0), Pressure::BackOff);
        assert_eq!(m(5 * GIB).room(), 4 * GIB);
        assert_eq!(m(GIB / 2).room(), 0);
    }

    #[test]
    fn the_guard_cancels_the_work_and_tells_why() {
        let free = Arc::new(AtomicU64::new(8 * GIB));
        let f = free.clone();
        let read: MemoryReader =
            Arc::new(move || Some((mem(16 * GIB, f.load(Ordering::SeqCst)), 9 * GIB)));
        let work = CancelToken::new();
        let guard = MemoryGuard::start(&work, read).unwrap();
        std::thread::sleep(3 * GUARD_PERIOD);
        assert!(!work.is_cancelled() && guard.stopped().is_none());
        free.store(MIB, Ordering::SeqCst);
        let end = Instant::now() + Duration::from_secs(20);
        while !work.is_cancelled() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(guard.stopped().map(|m| m.available), Some(MIB));
        #[cfg(target_os = "linux")]
        assert!(system_memory()().is_some_and(|(m, own)| own > 0 && own < m.total));
        assert!(MemoryGuard::start(&work, Arc::new(|| None)).is_none());
    }

    #[test]
    fn the_limit_of_a_process_group_counts() {
        let root = std::env::temp_dir().join(format!("terrane-groups-{}", std::process::id()));
        let leaf = root.join("user.slice/app.scope");
        std::fs::create_dir_all(&leaf).unwrap();
        for (dir, max, current) in [
            (root.join("user.slice"), "max", "9000"),
            (leaf.clone(), "5000", "4500"),
        ] {
            std::fs::write(dir.join("memory.max"), max).unwrap();
            std::fs::write(dir.join("memory.high"), "max\n").unwrap();
            std::fs::write(dir.join("memory.current"), current).unwrap();
        }
        std::fs::write(
            leaf.join("memory.stat"),
            "anon 4400\nactive_file 60\ninactive_file 40\n",
        )
        .unwrap();
        let m = mem(100_000, 50_000).with_groups_of(&root, "0::/user.slice/app.scope\n");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(m, mem(5000, 600));
    }

    #[test]
    fn the_limit_of_a_version_1_group_counts() {
        const NONE: &str = "9223372036854771712\n";
        let root = std::env::temp_dir().join(format!("terrane-groups1-{}", std::process::id()));
        let outer = root.join("memory/box");
        let inner = outer.join("shell");
        std::fs::create_dir_all(&inner).unwrap();
        let set = |dir: &Path, limit: &str, used: &str, stat: &str| {
            std::fs::write(dir.join("memory.limit_in_bytes"), limit).unwrap();
            std::fs::write(dir.join("memory.usage_in_bytes"), used).unwrap();
            std::fs::write(dir.join("memory.stat"), stat).unwrap();
        };
        let all = mem(100_000, 50_000);
        let text = "9:name=systemd:/\n5:cpu,cpuacct:/a\n4:memory:/box/shell\n0::/\n";
        let read = || all.with_groups_of(&root, text);

        // no limit in any group
        set(&root.join("memory"), NONE, "70000", "");
        set(&outer, NONE, "9000", "");
        set(&inner, NONE, "4500", "");
        assert_eq!(read(), all);
        // a limit of the group itself; its cached files are free memory
        let stat = "inactive_file 1\ntotal_active_file 60\ntotal_inactive_file 40\n";
        set(&inner, "5000\n", "4500", stat);
        assert_eq!(read(), mem(5000, 600));
        // a smaller limit of the group around it
        set(&outer, "4800", "4700", stat);
        assert_eq!(read(), mem(4800, 200));
        // the kinds can share one line, and a container can show its own group as the root
        let shared = "3:hugetlb,memory:/not/visible\n";
        assert_eq!(all.with_groups_of(&root, shared), all);
        set(&root.join("memory"), "3000", "1000", "");
        assert_eq!(all.with_groups_of(&root, shared), mem(3000, 2000));
        // both versions: the smallest limit and the smallest rest count (500 of version 2, 200 of
        // the group around it)
        std::fs::write(root.join("memory.max"), "2000").unwrap();
        std::fs::write(root.join("memory.current"), "1500").unwrap();
        assert_eq!(read(), mem(2000, 200));
        assert_eq!(all.with_groups_of(&root, ""), all);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Other programs take the memory while old results fill the cache: the cache gives it
    /// back without a request, and may grow again later.
    #[test]
    fn the_watch_empties_the_cache_when_the_memory_runs_out() {
        let total = 40 * MIB;
        let cache = cache_with(20, 20 * MIB);
        // "other" is what the other programs use; the rest is free
        let other = Arc::new(AtomicU64::new(0));
        let (o, weak) = (other.clone(), Arc::downgrade(&cache));
        let watch = MemoryWatch::with_source(&cache, Duration::from_millis(2), move || {
            let used = weak.upgrade()?.bytes() + o.load(Ordering::SeqCst);
            Some(mem(total, total.saturating_sub(used)))
        })
        .unwrap();
        assert_eq!(cache.len(), 20, "enough is free: every result stays");
        other.store(16 * MIB, Ordering::SeqCst);
        let end = Instant::now() + Duration::from_secs(20);
        while cache.bytes() > 14 * MIB && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        // 40 - 16 - the reserve of 10
        assert_eq!(cache.bytes(), 14 * MIB);
        assert!(cache.budget().limit() <= 14 * MIB);
        other.store(0, Ordering::SeqCst);
        while cache.budget().limit() < 20 * MIB && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(cache.budget().limit(), 20 * MIB, "the limit is back");
        // a build runs: the cache stays small, also when the memory is free
        let wait_for = |limit: u64| {
            while cache.budget().limit() != limit && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(cache.budget().limit(), limit);
        };
        watch.set_most(5 * MIB);
        wait_for(5 * MIB);
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(cache.bytes(), 5 * MIB);
        assert_eq!(cache.budget().limit(), 5 * MIB);
        watch.set_most(u64::MAX);
        wait_for(20 * MIB);
        drop(watch);
    }
}
