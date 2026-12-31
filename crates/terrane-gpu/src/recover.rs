//! Device loss: the lost callback, one re-creation, and the switch-off after the second loss
//! (plan 2.10 "Fallback", contract rule A4.3).
//!
//! Owner: GP1b. The runtime notices a loss through the device-lost callback that `GpuDevice`
//! installs (the wgpu callback records it in the device's `ErrorSlot`). At the end of the job that
//! saw it, or at the start of the next job when the loss happened in between, the executor calls
//! its [`Recovery`]: the first loss opens a new device on the same adapter (the job that saw the
//! loss still fails with `DeviceLost`, the next job runs on the new device); the second loss, or
//! a re-creation that fails, turns the executor off, and every later job ends at once with
//! `DeviceLost`. The engine's `GpuSession` counts the same losses and shows the banner
//! (`MAX_DEVICE_LOSSES = 2`). A callback set with `WgpuExecutor::set_lost_callback` hears every
//! loss ([`LostEvent`]). The dead device goes to the thread `gpu-drop` ([`drop_dead_device`]).

use crate::adapter::{self, AdapterChoice, AdapterEntry, AdapterSelector};
use crate::device::{GpuDevice, OpenError};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};
use terrane_core::eval::backend::MAX_DEVICE_LOSSES;

/// What the runtime does after a loss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Open a new device on the same adapter.
    Recreate,
    /// GPU compute off for the rest of the session.
    TurnOff,
}

/// The action after the `losses`-th loss of a session (1-based): re-create after the first,
/// turn off from the second on ([`MAX_DEVICE_LOSSES`]).
pub fn decide(losses: u32) -> Action {
    if losses < MAX_DEVICE_LOSSES {
        Action::Recreate
    } else {
        Action::TurnOff
    }
}

/// One device loss as the lost callback reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostEvent {
    /// The driver's message (reason and text of the wgpu callback).
    pub message: String,
    /// Losses of this executor so far, this one included.
    pub losses: u32,
    /// A new device was opened and the next job runs on it.
    pub recreated: bool,
    /// GPU compute is off now (second loss, or re-creation failed).
    pub off: bool,
    /// Why re-creation failed, if it did.
    pub reopen_error: Option<String>,
}

impl LostEvent {
    /// Text for the log or a banner.
    pub fn text(&self) -> String {
        if self.off {
            format!(
                "The GPU device was lost ({}); GPU compute is off for this session.",
                self.message
            )
        } else {
            format!(
                "The GPU device was lost ({}); a new device was created.",
                self.message
            )
        }
    }
}

/// The device-lost callback of an executor.
pub type LostCallback = Arc<dyn Fn(&LostEvent) + Send + Sync>;

/// Loss count and state of one executor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recovery {
    pub losses: u32,
    pub recreations: u32,
    pub off: bool,
}

impl Recovery {
    /// Count a loss and say what to do.
    pub fn on_loss(&mut self) -> Action {
        self.losses = self.losses.saturating_add(1);
        let a = if self.off {
            Action::TurnOff
        } else {
            decide(self.losses)
        };
        if a == Action::TurnOff {
            self.off = true;
        }
        a
    }

    /// The re-creation worked.
    pub fn recreated(&mut self) {
        self.recreations += 1;
    }

    /// The re-creation failed: off.
    pub fn failed(&mut self) {
        self.off = true;
    }
}

/// The choice that opens the same adapter again: by its index when the adapter at that index
/// still has the same name, vendor and device id, else by name. Software stays allowed when the
/// original choice allowed it (it was in use).
pub fn reopen_choice(
    original: &AdapterChoice,
    lost: &AdapterEntry,
    now: &[AdapterEntry],
) -> AdapterChoice {
    let same = now.iter().any(|e| {
        e.index == lost.index
            && e.name == lost.name
            && e.vendor == lost.vendor
            && e.device == lost.device
    });
    let selector = if same {
        AdapterSelector::Index(lost.index)
    } else {
        AdapterSelector::Name(lost.name.clone())
    };
    AdapterChoice {
        selector: Some(selector),
        allow_software: original.allow_software,
    }
}

/// Open a new device on the adapter of a lost one.
pub fn reopen(original: &AdapterChoice, lost: &AdapterEntry) -> Result<GpuDevice, OpenError> {
    let now = adapter::list_adapters();
    let choice = reopen_choice(original, lost, &now);
    catch_unwind(AssertUnwindSafe(|| GpuDevice::open(&choice)))
        .unwrap_or_else(|_| Err(OpenError::RequestDevice("panic while re-opening".into())))
}

/// Longest time the thread `gpu-drop` waits until nobody else holds the dead device.
const DROP_WAIT: Duration = Duration::from_secs(60);

/// Drop a dead device on a thread of its own, which nobody waits for: wgpu waits in the drop
/// for the queue without a limit, and it can panic there.
pub fn drop_dead_device(dead: Arc<GpuDevice>) {
    let kept = Arc::clone(&dead);
    let spawned = std::thread::Builder::new()
        .name("gpu-drop".into())
        .spawn(move || {
            let end = Instant::now() + DROP_WAIT;
            let mut dead = dead;
            // A status call can hold the device for a moment: the last holder must be this thread.
            while let Err(held) = Arc::try_unwrap(dead).map(drop_caught) {
                if Instant::now() >= end {
                    return;
                }
                dead = held;
                std::thread::sleep(Duration::from_millis(20));
            }
        });
    if spawned.is_err() {
        // No thread: leave the device to the end of the process, not to this lane.
        std::mem::forget(kept);
    }
}

fn drop_caught(dead: GpuDevice) {
    // The device is gone either way; the panic hook has logged a panic.
    let _ = catch_unwind(AssertUnwindSafe(|| drop(dead)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::gpu::types::AdapterKind;

    fn entry(index: usize, name: &str) -> AdapterEntry {
        AdapterEntry {
            index,
            name: name.into(),
            kind: AdapterKind::Discrete,
            vendor: 1,
            device: 2,
            driver: "d".into(),
            driver_info: "i".into(),
        }
    }

    #[test]
    fn first_loss_recreates_second_turns_off() {
        assert_eq!(decide(1), Action::Recreate);
        assert_eq!(decide(2), Action::TurnOff);
        assert_eq!(decide(9), Action::TurnOff);
        let mut r = Recovery::default();
        assert_eq!(r.on_loss(), Action::Recreate);
        r.recreated();
        assert!(!r.off);
        assert_eq!(r.on_loss(), Action::TurnOff);
        assert!(r.off);
        assert_eq!(r.on_loss(), Action::TurnOff);
        assert_eq!((r.losses, r.recreations), (3, 1));
        let mut f = Recovery::default();
        assert_eq!(f.on_loss(), Action::Recreate);
        f.failed();
        assert!(f.off);
        assert_eq!(f.on_loss(), Action::TurnOff);
    }

    #[test]
    fn reopen_choice_by_index_or_name() {
        let lost = entry(1, "Card B");
        let orig = AdapterChoice {
            selector: None,
            allow_software: true,
        };
        let same = [entry(0, "Card A"), entry(1, "Card B")];
        let c = reopen_choice(&orig, &lost, &same);
        assert_eq!(c.selector, Some(AdapterSelector::Index(1)));
        assert!(c.allow_software);
        let moved = [entry(0, "Card B"), entry(1, "Card A")];
        let c = reopen_choice(&AdapterChoice::default(), &lost, &moved);
        assert_eq!(c.selector, Some(AdapterSelector::Name("Card B".into())));
        assert!(!c.allow_software);
        assert_eq!(
            reopen_choice(&orig, &lost, &[]).selector,
            Some(AdapterSelector::Name("Card B".into()))
        );
    }

    #[test]
    fn event_text() {
        let mut e = LostEvent {
            message: "Destroyed: x".into(),
            losses: 1,
            recreated: true,
            off: false,
            reopen_error: None,
        };
        assert!(e.text().contains("new device"));
        e.off = true;
        assert!(e.text().contains("off for this session"));
    }
}
