//! Mapping of wgpu errors to [`GpuError`] and error scopes around device work (plan 2.10).
//!
//! Owner: GP1a. Every device operation of the runtime runs inside a [`Scope`] (out-of-memory,
//! validation and internal filters); the first captured error becomes a `GpuError`. Errors that
//! escape every scope go to the device's uncaptured-error handler, which records them in an
//! [`ErrorSlot`] (wgpu's default handler would panic).

use std::sync::{Arc, Mutex};
use terrane_core::gpu::types::GpuError;

/// Map one wgpu error. Out of memory stays out of memory; validation and internal errors become
/// [`GpuError::Validation`] with wgpu's description.
pub fn from_wgpu(e: &wgpu::Error) -> GpuError {
    match e {
        wgpu::Error::OutOfMemory { .. } => GpuError::OutOfMemory,
        wgpu::Error::Validation { description, .. } => GpuError::Validation(description.clone()),
        wgpu::Error::Internal { description, .. } => {
            GpuError::Validation(format!("internal: {description}"))
        }
    }
}

/// Map a failed `device.poll`: a wait that timed out is [`GpuError::Timeout`].
pub fn from_poll(e: &wgpu::PollError) -> GpuError {
    match e {
        wgpu::PollError::Timeout => GpuError::Timeout,
        other => GpuError::Validation(format!("poll: {other}")),
    }
}

/// Map a failed `map_async`.
pub fn from_map(e: &wgpu::BufferAsyncError) -> GpuError {
    GpuError::Validation(format!("buffer map: {e}"))
}

/// The more serious of two errors (device lost > out of memory > timeout > the rest; on a tie
/// the first). Used to merge errors of one step.
pub fn worse(a: GpuError, b: GpuError) -> GpuError {
    fn rank(e: &GpuError) -> u8 {
        match e {
            GpuError::DeviceLost => 5,
            GpuError::OutOfMemory => 4,
            GpuError::Timeout => 3,
            GpuError::Cancelled => 2,
            GpuError::Validation(_) | GpuError::NonFinite | GpuError::Unsupported => 1,
        }
    }
    if rank(&b) > rank(&a) { b } else { a }
}

/// Errors of one step: `Ok` when none, else the worst of them.
pub fn first_error(errors: impl IntoIterator<Item = Option<GpuError>>) -> Result<(), GpuError> {
    let mut out: Option<GpuError> = None;
    for e in errors.into_iter().flatten() {
        out = Some(match out {
            None => e,
            Some(a) => worse(a, e),
        });
    }
    match out {
        None => Ok(()),
        Some(e) => Err(e),
    }
}

/// Error scopes (out of memory, validation, internal) on the calling thread. wgpu's scopes are
/// thread-local, so a scope is pushed and popped on the lane thread inside one call.
pub struct Scope {
    oom: wgpu::ErrorScopeGuard,
    validation: wgpu::ErrorScopeGuard,
    internal: wgpu::ErrorScopeGuard,
}

impl Scope {
    /// Push the three scopes on `device`.
    pub fn push(device: &wgpu::Device) -> Self {
        let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        Self {
            oom,
            validation,
            internal,
        }
    }

    /// Pop the scopes (in reverse order) and return the worst captured error.
    pub fn pop(self) -> Result<(), GpuError> {
        let Scope {
            oom,
            validation,
            internal,
        } = self;
        let i = pollster::block_on(internal.pop());
        let v = pollster::block_on(validation.pop());
        let o = pollster::block_on(oom.pop());
        first_error([o, v, i].into_iter().map(|e| e.as_ref().map(from_wgpu)))
    }
}

/// Run `f` inside a [`Scope`]; an error of `f` itself wins over a captured one only when it is
/// worse (see [`worse`]).
pub fn scoped<T>(
    device: &wgpu::Device,
    f: impl FnOnce() -> Result<T, GpuError>,
) -> Result<T, GpuError> {
    let scope = Scope::push(device);
    let r = f();
    let captured = scope.pop();
    match (r, captured) {
        (Ok(v), Ok(())) => Ok(v),
        (Err(a), Ok(())) => Err(a),
        (Ok(_), Err(b)) => Err(b),
        (Err(a), Err(b)) => Err(worse(a, b)),
    }
}

/// Errors that escaped every scope (wgpu's uncaptured-error handler), and the device-lost
/// message. Shared by the device callbacks and the lane.
#[derive(Clone, Debug, Default)]
pub struct ErrorSlot {
    inner: Arc<Mutex<SlotState>>,
}

#[derive(Debug, Default)]
struct SlotState {
    uncaptured: Option<GpuError>,
    lost: Option<String>,
    uncaptured_total: u64,
}

impl ErrorSlot {
    fn lock(&self) -> std::sync::MutexGuard<'_, SlotState> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Record an uncaptured error (the worst one is kept until taken).
    pub fn record(&self, e: GpuError) {
        let mut s = self.lock();
        s.uncaptured_total += 1;
        s.uncaptured = Some(match s.uncaptured.take() {
            None => e,
            Some(a) => worse(a, e),
        });
    }

    /// Take the recorded uncaptured error, if any.
    pub fn take(&self) -> Option<GpuError> {
        self.lock().uncaptured.take()
    }

    /// Uncaptured errors recorded since the device was opened.
    pub fn uncaptured_total(&self) -> u64 {
        self.lock().uncaptured_total
    }

    /// Mark the device lost.
    pub fn set_lost(&self, message: String) {
        self.lock().lost = Some(message);
    }

    /// The device-lost message, if the device was lost.
    pub fn lost(&self) -> Option<String> {
        self.lock().lost.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(s: &str) -> wgpu::Error {
        wgpu::Error::Validation {
            source: Box::new(std::io::Error::other(s.to_string())),
            description: s.to_string(),
        }
    }

    #[test]
    fn wgpu_errors_map_to_gpu_errors() {
        assert_eq!(from_wgpu(&val("bad")), GpuError::Validation("bad".into()));
        let oom = wgpu::Error::OutOfMemory {
            source: Box::new(std::io::Error::other("oom")),
        };
        assert_eq!(from_wgpu(&oom), GpuError::OutOfMemory);
        let int = wgpu::Error::Internal {
            source: Box::new(std::io::Error::other("x")),
            description: "x".into(),
        };
        assert_eq!(from_wgpu(&int), GpuError::Validation("internal: x".into()));
        assert_eq!(from_poll(&wgpu::PollError::Timeout), GpuError::Timeout);
        assert!(matches!(
            from_poll(&wgpu::PollError::WrongSubmissionIndex(1, 2)),
            GpuError::Validation(_)
        ));
        assert!(matches!(
            from_map(&wgpu::BufferAsyncError),
            GpuError::Validation(_)
        ));
    }

    #[test]
    fn worse_and_first_error_order() {
        let v = GpuError::Validation("a".into());
        assert_eq!(worse(v.clone(), GpuError::DeviceLost), GpuError::DeviceLost);
        assert_eq!(
            worse(GpuError::OutOfMemory, v.clone()),
            GpuError::OutOfMemory
        );
        assert_eq!(worse(v.clone(), GpuError::Unsupported), v);
        assert_eq!(first_error([None, None]), Ok(()));
        assert_eq!(
            first_error([Some(v.clone()), None, Some(GpuError::OutOfMemory)]),
            Err(GpuError::OutOfMemory)
        );
        assert_eq!(first_error([Some(v.clone())]), Err(v));
    }

    #[test]
    fn error_slot_keeps_the_worst_and_the_lost_message() {
        let s = ErrorSlot::default();
        assert_eq!(s.take(), None);
        s.record(GpuError::Validation("a".into()));
        s.record(GpuError::OutOfMemory);
        s.record(GpuError::Validation("b".into()));
        assert_eq!(s.uncaptured_total(), 3);
        assert_eq!(s.take(), Some(GpuError::OutOfMemory));
        assert_eq!(s.take(), None);
        assert_eq!(s.lost(), None);
        s.clone().set_lost("gone".into());
        assert_eq!(s.lost().as_deref(), Some("gone"));
    }
}
