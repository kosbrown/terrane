//! Device-level fault injection for tests (plan 2.10 "Testing without a GPU").
//!
//! Owner: GP1b. A [`FaultInjector`] belongs to each `WgpuExecutor` (`WgpuExecutor::faults`). A
//! test arms a [`DeviceFault`]: at the `nth` occurrence of a [`FaultSite`] (counted from the
//! moment it was armed, across jobs) the runtime does the fault's [`FaultKind`] **on the device
//! path itself**, so the error goes through the same mapping as a real one:
//!
//! | Kind | What the runtime does | Error of the job |
//! |---|---|---|
//! | `OutOfMemory` | the device allocation reports out of memory (`times` attempts in a row) | `OutOfMemory` (after the pool emptied itself and retried once) |
//! | `Validation` | makes a real invalid wgpu call inside an error scope ([`provoke_validation`]) | `Validation` |
//! | `DeviceLost` | destroys the wgpu device ([`lose_device`]); the lost callback fires | `DeviceLost` (then the device is created again, or GPU compute turns off) |
//! | `Stall(d)` | the lane sleeps `d` before going on | `Timeout` from the watchdog when `d` is over its limit |
//! | `Unsupported` | the allocation is treated as over the buffer limit | `Unsupported` |
//! | `Cancel` | the executor's own cancel is raised | `Cancelled` |
//! | `Corrupt` | (readback only) NaN is written into the buffer before it is read | `NonFinite` from the attempt wrapper (rule A4.1) |
//! | `PanicInPoll` | from now on every wait for the device panics, as wgpu does after a real loss (`DeviceLost` above never takes that path) | `DeviceLost` (then as for `DeviceLost`) |
//!
//! Only out of memory is simulated at the call (lavapipe over-commits and never reports a clean
//! one); every other kind takes the real device path.

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use terrane_core::gpu::types::GpuError;

/// Where in the runtime a fault can be injected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FaultSite {
    /// Start of a job, on the lane, before the job's closure runs.
    JobStart,
    /// A device allocation of a storage buffer (pool misses only; a pool hit allocates nothing).
    Alloc,
    /// An `upload` or `upload_raw` call.
    Upload,
    /// The submit of one strip of `dispatch_rows`.
    Dispatch,
    /// A checkpoint (before its wait).
    Checkpoint,
    /// A `readback` call.
    Readback,
}

impl FaultSite {
    pub const ALL: [FaultSite; 6] = [
        FaultSite::JobStart,
        FaultSite::Alloc,
        FaultSite::Upload,
        FaultSite::Dispatch,
        FaultSite::Checkpoint,
        FaultSite::Readback,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FaultSite::JobStart => "job start",
            FaultSite::Alloc => "allocation",
            FaultSite::Upload => "upload",
            FaultSite::Dispatch => "dispatch",
            FaultSite::Checkpoint => "checkpoint",
            FaultSite::Readback => "readback",
        }
    }
}

/// What happens at the site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    OutOfMemory,
    Validation,
    DeviceLost,
    Stall(Duration),
    Unsupported,
    Cancel,
    Corrupt,
    PanicInPoll,
}

impl FaultKind {
    /// The error a job ends with when this fault fires (`Stall` assumes a stall over the
    /// watchdog limit; `Corrupt` is reported by the attempt wrapper, the executor itself returns
    /// the corrupted field).
    pub fn expected_error(self) -> GpuError {
        match self {
            FaultKind::OutOfMemory => GpuError::OutOfMemory,
            FaultKind::Validation => GpuError::Validation(String::new()),
            FaultKind::DeviceLost => GpuError::DeviceLost,
            FaultKind::Stall(_) => GpuError::Timeout,
            FaultKind::Unsupported => GpuError::Unsupported,
            FaultKind::Cancel => GpuError::Cancelled,
            FaultKind::Corrupt => GpuError::NonFinite,
            FaultKind::PanicInPoll => GpuError::DeviceLost,
        }
    }

    /// Whether `e` is the error of this kind (validation messages are not compared).
    pub fn matches(self, e: &GpuError) -> bool {
        std::mem::discriminant(&self.expected_error()) == std::mem::discriminant(e)
    }
}

/// One armed fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceFault {
    pub site: FaultSite,
    /// 1-based occurrence of the site at which the fault fires.
    pub nth: u32,
    pub kind: FaultKind,
    /// How many occurrences in a row fire (1 = once). `OutOfMemory` with 2 also defeats the
    /// pool's single retry.
    pub times: u32,
}

impl DeviceFault {
    /// Fire once at the `nth` occurrence of `site`.
    pub fn at(site: FaultSite, nth: u32, kind: FaultKind) -> Self {
        Self {
            site,
            nth: nth.max(1),
            kind,
            times: 1,
        }
    }

    /// Fire `times` occurrences in a row.
    pub fn times(self, times: u32) -> Self {
        Self {
            times: times.max(1),
            ..self
        }
    }
}

/// A fault that fired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fired {
    pub site: FaultSite,
    /// The occurrence of the site that fired.
    pub occurrence: u32,
    pub kind: FaultKind,
}

#[derive(Debug)]
struct Armed {
    fault: DeviceFault,
    seen: u32,
    left: u32,
}

#[derive(Debug, Default)]
struct State {
    armed: Vec<Armed>,
    fired: Vec<Fired>,
}

/// The armed faults of one executor.
#[derive(Debug, Default)]
pub struct FaultInjector {
    s: Mutex<State>,
}

impl FaultInjector {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.s.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Arm a fault; occurrences of its site are counted from now.
    pub fn inject(&self, f: DeviceFault) {
        self.lock().armed.push(Armed {
            fault: f,
            seen: 0,
            left: f.times.max(1),
        });
    }

    /// Disarm every fault and forget the fired list.
    pub fn clear(&self) {
        let mut s = self.lock();
        s.armed.clear();
        s.fired.clear();
    }

    /// Faults armed and not used up.
    pub fn pending(&self) -> usize {
        self.lock().armed.iter().filter(|a| a.left > 0).count()
    }

    /// Faults that fired, in order.
    pub fn fired(&self) -> Vec<Fired> {
        self.lock().fired.clone()
    }

    /// Count one occurrence of `site`; the kind of the first armed fault that fires now. The
    /// runtime calls this at every site (a cheap lock when nothing is armed).
    pub fn hit(&self, site: FaultSite) -> Option<FaultKind> {
        let mut s = self.lock();
        if s.armed.is_empty() {
            return None;
        }
        let mut out = None;
        for a in s.armed.iter_mut().filter(|a| a.fault.site == site) {
            a.seen += 1;
            if out.is_none() && a.left > 0 && a.seen >= a.fault.nth {
                a.left -= 1;
                out = Some((a.fault.kind, a.seen));
            }
        }
        s.armed.retain(|a| a.left > 0);
        let (kind, occurrence) = out?;
        s.fired.push(Fired {
            site,
            occurrence,
            kind,
        });
        Some(kind)
    }
}

/// Make a real invalid wgpu call (a buffer that is both `MAP_READ` and `STORAGE`) inside an
/// error scope: returns the device's validation error mapped by `error::from_wgpu`.
pub fn provoke_validation(device: &wgpu::Device) -> Result<(), GpuError> {
    crate::error::scoped(device, || {
        let _bad = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-injected-fault"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Ok(())
    })
}

/// Destroy the device: wgpu calls the device-lost callback and every later wait reports the loss.
pub fn lose_device(device: &wgpu::Device) {
    device.destroy();
}

/// `words` NaN values as bytes (the `Corrupt` fault).
pub fn nan_bytes(words: u64) -> Vec<u8> {
    let n = usize::try_from(words).unwrap_or(0);
    let v = vec![f32::NAN.to_bits(); n];
    bytemuck::cast_slice(&v).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fires_at_the_nth_occurrence_for_times() {
        let f = FaultInjector::new();
        assert_eq!(f.hit(FaultSite::Alloc), None);
        f.inject(DeviceFault::at(FaultSite::Alloc, 3, FaultKind::OutOfMemory).times(2));
        f.inject(DeviceFault::at(
            FaultSite::Dispatch,
            1,
            FaultKind::Validation,
        ));
        assert_eq!(f.pending(), 2);
        assert_eq!(f.hit(FaultSite::Alloc), None);
        assert_eq!(f.hit(FaultSite::Upload), None);
        assert_eq!(f.hit(FaultSite::Alloc), None);
        assert_eq!(f.hit(FaultSite::Alloc), Some(FaultKind::OutOfMemory));
        assert_eq!(f.hit(FaultSite::Alloc), Some(FaultKind::OutOfMemory));
        assert_eq!(f.hit(FaultSite::Alloc), None);
        assert_eq!(f.pending(), 1);
        assert_eq!(f.hit(FaultSite::Dispatch), Some(FaultKind::Validation));
        assert_eq!(f.pending(), 0);
        let fired = f.fired();
        assert_eq!(fired.len(), 3);
        assert_eq!(fired[0].occurrence, 3);
        assert_eq!(fired[1].occurrence, 4);
        assert_eq!(fired[2].site, FaultSite::Dispatch);
        f.clear();
        assert!(f.fired().is_empty());
    }

    #[test]
    fn two_faults_on_one_site_fire_in_order() {
        let f = FaultInjector::new();
        f.inject(DeviceFault::at(FaultSite::Checkpoint, 1, FaultKind::Cancel));
        f.inject(DeviceFault::at(
            FaultSite::Checkpoint,
            1,
            FaultKind::DeviceLost,
        ));
        assert_eq!(f.hit(FaultSite::Checkpoint), Some(FaultKind::Cancel));
        // the second one has seen the first occurrence too and fires at the next
        assert_eq!(f.hit(FaultSite::Checkpoint), Some(FaultKind::DeviceLost));
        assert_eq!(f.hit(FaultSite::Checkpoint), None);
        // nth 0 counts as 1, times 0 as 1
        let d = DeviceFault::at(FaultSite::Upload, 0, FaultKind::Corrupt).times(0);
        assert_eq!((d.nth, d.times), (1, 1));
    }

    #[test]
    fn expected_errors_cover_every_gpu_error() {
        let kinds = [
            FaultKind::OutOfMemory,
            FaultKind::Validation,
            FaultKind::DeviceLost,
            FaultKind::Stall(Duration::from_secs(1)),
            FaultKind::Unsupported,
            FaultKind::Cancel,
            FaultKind::Corrupt,
            FaultKind::PanicInPoll,
        ];
        for e in GpuError::all() {
            assert!(
                kinds.iter().any(|k| k.matches(&e)),
                "no injected fault gives {e:?}"
            );
        }
        assert!(FaultKind::Validation.matches(&GpuError::Validation("any text".into())));
        assert!(!FaultKind::Validation.matches(&GpuError::Timeout));
        assert!(FaultKind::PanicInPoll.matches(&GpuError::DeviceLost));
        for s in FaultSite::ALL {
            assert!(!s.label().is_empty());
        }
    }

    #[test]
    fn nan_bytes_are_nan_words() {
        let b = nan_bytes(3);
        assert_eq!(b.len(), 12);
        let w: Vec<f32> = bytemuck::pod_collect_to_vec(&b);
        assert!(w.iter().all(|x| x.is_nan()));
        assert!(nan_bytes(0).is_empty());
    }
}
