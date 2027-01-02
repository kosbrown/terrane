//! Evaluator (plan 2.4, 2.9). Module list by E0a.

pub mod adjust;
pub mod backend;
pub(crate) mod bank;
pub mod budget;
pub mod cache;
pub mod context;
pub mod cost;
pub mod engine;
pub mod exec;
pub mod fuse;
pub mod global;
pub mod heap;
pub mod levels;
pub mod mask_blend;
pub mod memory;
pub mod preview;
pub mod progress;
pub mod request;
pub mod resample_adapter;
pub mod sched;
pub mod spill;
pub mod threads;
pub mod tiled;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Lock `m`, also after another thread panicked while it held the lock. A node panic is turned
/// into an error, so the shared state of the evaluator must stay usable after one.
pub(crate) fn lock_unpoisoned<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
