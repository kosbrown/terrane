//! The watchdog of a GPU job (plan 2.10 "Fallback": no finished checkpoint for 10 s, 100 s on a
//! software adapter, fails the attempt with `GpuError::Timeout`).
//!
//! Owner: GP1b. The watchdog has no thread of its own. It holds the time of the last finished
//! checkpoint of the running job; the runtime checks it at every `GpuCtx` call and bounds every
//! wait of a checkpoint by the time that is left ([`Watchdog::wait_budget`]), so a strip that does
//! not finish ends in `Timeout` at the limit and a lane that stalls between checkpoints gets
//! `Timeout` at its next runtime call. It cannot stop code of a kernel that never calls the
//! runtime again (a hung `gx.cpu` closure); that is a known limit.
//!
//! The first dispatch of a newly built pipeline on a software adapter does not count (lavapipe
//! compiles the shader with LLVM on first use; E0a spike): the runtime calls
//! [`Watchdog::exempt_next`] and the wait of that strip is bounded by the device's own wait limit.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use terrane_core::gpu::types::{AdapterKind, GpuError};

/// Limit on a hardware adapter.
pub const LIMIT_HARDWARE: Duration = Duration::from_secs(10);
/// Limit on a software adapter (adapter type Cpu).
pub const LIMIT_SOFTWARE: Duration = Duration::from_secs(100);

/// The plan's limit for an adapter kind: 100 s for software adapters, 10 s for the others.
pub fn limit_for(kind: AdapterKind) -> Duration {
    match kind {
        AdapterKind::Software => LIMIT_SOFTWARE,
        _ => LIMIT_HARDWARE,
    }
}

#[derive(Debug)]
struct State {
    limit: Duration,
    /// Time of the last finished checkpoint (or of the job start); `None` while disarmed.
    last: Option<Instant>,
    exempt: bool,
    fired: bool,
    fires: u64,
    pets: u64,
}

/// The watchdog of one executor (one job at a time).
#[derive(Debug)]
pub struct Watchdog {
    s: Mutex<State>,
}

/// A job is watched; dropping it disarms the watchdog.
#[derive(Debug)]
#[must_use = "the watchdog is disarmed when this drops"]
pub struct Armed<'w>(&'w Watchdog);

impl Drop for Armed<'_> {
    fn drop(&mut self) {
        self.0.disarm();
    }
}

impl Watchdog {
    /// A disarmed watchdog with `limit` (at least 1 ms).
    pub fn new(limit: Duration) -> Self {
        Self {
            s: Mutex::new(State {
                limit: limit.max(Duration::from_millis(1)),
                last: None,
                exempt: false,
                fired: false,
                fires: 0,
                pets: 0,
            }),
        }
    }

    /// A watchdog with the plan's limit for `kind`.
    pub fn for_kind(kind: AdapterKind) -> Self {
        Self::new(limit_for(kind))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.s.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn limit(&self) -> Duration {
        self.lock().limit
    }

    /// Change the limit (settings, tests); at least 1 ms.
    pub fn set_limit(&self, limit: Duration) {
        self.lock().limit = limit.max(Duration::from_millis(1));
    }

    /// Start watching a job: the clock starts now and the fired state is cleared.
    pub fn arm(&self) {
        let mut s = self.lock();
        s.last = Some(Instant::now());
        s.exempt = false;
        s.fired = false;
    }

    /// [`Watchdog::arm`] until the returned guard drops, also when the job ends in a panic.
    pub fn arm_for_job(&self) -> Armed<'_> {
        self.arm();
        Armed(self)
    }

    /// Stop watching (the job ended).
    pub fn disarm(&self) {
        let mut s = self.lock();
        s.last = None;
        s.exempt = false;
    }

    pub fn is_armed(&self) -> bool {
        self.lock().last.is_some()
    }

    /// A checkpoint finished: restart the clock (unless the watchdog already fired for this
    /// job; a fired job stays fired).
    pub fn pet(&self) {
        let mut s = self.lock();
        if s.last.is_some() && !s.fired {
            s.last = Some(Instant::now());
            s.pets += 1;
        }
        s.exempt = false;
    }

    /// The next wait does not count (first dispatch of a new pipeline on a software adapter).
    pub fn exempt_next(&self) {
        self.lock().exempt = true;
    }

    /// Whether the next wait is exempt.
    pub fn is_exempt(&self) -> bool {
        self.lock().exempt
    }

    /// Time since the last finished checkpoint; `None` while disarmed.
    pub fn elapsed(&self) -> Option<Duration> {
        self.lock().last.map(|t| t.elapsed())
    }

    /// `Err(Timeout)` when the job has gone longer than the limit without a finished checkpoint
    /// (or already fired); `Ok` while disarmed or exempt.
    pub fn check(&self) -> Result<(), GpuError> {
        let mut s = self.lock();
        if s.fired {
            return Err(GpuError::Timeout);
        }
        match s.last {
            Some(t) if !s.exempt && t.elapsed() > s.limit => {
                s.fired = true;
                s.fires += 1;
                Err(GpuError::Timeout)
            }
            _ => Ok(()),
        }
    }

    /// How long the next wait may take: the time left until the limit, capped by `device_limit`
    /// (the device's own wait limit). While exempt or disarmed: `device_limit`. Never zero
    /// (1 ms at least, so a poll still happens).
    pub fn wait_budget(&self, device_limit: Duration) -> Duration {
        let s = self.lock();
        let left = match s.last {
            Some(t) if !s.exempt => s.limit.saturating_sub(t.elapsed()),
            _ => device_limit,
        };
        left.min(device_limit).max(Duration::from_millis(1))
    }

    /// Mark the running job as timed out (a wait that ended in `Timeout`).
    pub fn fire(&self) {
        let mut s = self.lock();
        if !s.fired {
            s.fired = true;
            s.fires += 1;
        }
    }

    /// Whether the watchdog fired for the current (or last) job.
    pub fn fired(&self) -> bool {
        self.lock().fired
    }

    /// Jobs that timed out since the executor was opened.
    pub fn fires(&self) -> u64 {
        self.lock().fires
    }

    /// Finished checkpoints seen.
    pub fn pets(&self) -> u64 {
        self.lock().pets
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn limits_by_kind() {
        assert_eq!(limit_for(AdapterKind::Software), Duration::from_secs(100));
        for k in [
            AdapterKind::Discrete,
            AdapterKind::Integrated,
            AdapterKind::Virtual,
            AdapterKind::Other,
        ] {
            assert_eq!(limit_for(k), Duration::from_secs(10));
        }
        assert_eq!(
            Watchdog::for_kind(AdapterKind::Software).limit(),
            LIMIT_SOFTWARE
        );
        let w = Watchdog::new(Duration::ZERO);
        assert_eq!(w.limit(), Duration::from_millis(1));
        w.set_limit(Duration::from_secs(3));
        assert_eq!(w.limit(), Duration::from_secs(3));
    }

    #[test]
    fn disarmed_never_fires() {
        let w = Watchdog::new(Duration::from_millis(1));
        std::thread::sleep(Duration::from_millis(5));
        assert!(!w.is_armed());
        assert_eq!(w.check(), Ok(()));
        assert_eq!(w.elapsed(), None);
        assert_eq!(
            w.wait_budget(Duration::from_secs(7)),
            Duration::from_secs(7)
        );
    }

    #[test]
    fn stall_past_the_limit_is_a_timeout_and_stays_fired() {
        let w = Watchdog::new(Duration::from_millis(30));
        w.arm();
        assert!(w.is_armed());
        assert_eq!(w.check(), Ok(()));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(w.check(), Err(GpuError::Timeout));
        assert!(w.fired());
        w.pet(); // a late checkpoint does not revive the job
        assert_eq!(w.check(), Err(GpuError::Timeout));
        assert_eq!(w.fires(), 1);
        w.disarm();
        w.arm(); // next job starts clean
        assert!(!w.fired());
        assert_eq!(w.check(), Ok(()));
        assert_eq!(w.fires(), 1);
    }

    #[test]
    fn pets_restart_the_clock() {
        let w = Watchdog::new(Duration::from_millis(60));
        w.arm();
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(25));
            assert_eq!(w.check(), Ok(()));
            w.pet();
        }
        assert_eq!(w.pets(), 4);
        assert!(w.elapsed().is_some_and(|e| e < Duration::from_millis(60)));
    }

    #[test]
    fn wait_budget_is_the_time_left() {
        let w = Watchdog::new(Duration::from_millis(200));
        w.arm();
        let b = w.wait_budget(Duration::from_secs(10));
        assert!(
            b <= Duration::from_millis(200) && b > Duration::from_millis(100),
            "{b:?}"
        );
        // capped by the device limit
        assert_eq!(
            w.wait_budget(Duration::from_millis(5)),
            Duration::from_millis(5)
        );
        std::thread::sleep(Duration::from_millis(210));
        assert_eq!(
            w.wait_budget(Duration::from_secs(1)),
            Duration::from_millis(1)
        );
    }

    #[test]
    fn exempt_wait_does_not_count() {
        let w = Watchdog::new(Duration::from_millis(10));
        w.arm();
        w.exempt_next();
        assert!(w.is_exempt());
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(w.check(), Ok(()));
        assert_eq!(
            w.wait_budget(Duration::from_secs(9)),
            Duration::from_secs(9)
        );
        w.pet();
        assert!(!w.is_exempt());
        assert_eq!(w.check(), Ok(()));
        w.fire();
        w.fire();
        assert_eq!(w.fires(), 1);
        assert_eq!(w.check(), Err(GpuError::Timeout));
    }
}
