//! terrane-gpu: the GPU compute runtime (plan 2.10). Depends on core and wgpu, no egui.
//!
//! - [`adapter`], [`caps`], [`heap`]: adapter list and choice, capability record, heap sizes.
//! - [`device`], [`error`], [`recover`], [`watchdog`]: the compute device, error mapping, device
//!   loss and the job watchdog.
//! - [`executor`], [`pool`], [`readback`]: the `GpuExecutor` on wgpu, its buffer pool and the
//!   readback.
//! - [`selftest`], [`calibrate`], [`store`]: the self-test, the cost calibration and their store.
//! - [`fault`]: fault injection for tests.

pub mod adapter;
pub mod calibrate;
pub mod caps;
pub mod device;
pub mod error;
pub mod executor;
pub mod fault;
pub mod heap;
pub mod pool;
pub mod readback;
pub mod recover;
pub mod selftest;
pub mod store;
pub mod watchdog;
