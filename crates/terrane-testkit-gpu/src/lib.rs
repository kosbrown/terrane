//! terrane-testkit-gpu: rule 12 (GPU parity) in strict mode and FaultyExecutor.
//! Dev-dependency only; builds only in target-gpu. Module list by E0a; owner GP1c (who added
//! `chain`, the second GPU node of the chain check).
//!
//! - [`runner`]: the shared device of a test process, the GPU test lock, thread and environment
//!   checks, the hash self-test.
//! - [`faulty`]: [`faulty::FaultyExecutor`], which wraps any `GpuExecutor`, injects each
//!   `GpuError` at a chosen job and point, and records what every job did.
//! - [`parity`]: the checks of rule 12 ([`parity::GpuChecker`], [`parity::check_gpu_kernels`]).
//! - [`chain`]: the `out = in * 0.5` node and kernel used after the node under test.

pub mod chain;
pub mod faulty;
pub mod parity;
pub mod runner;
