//! terrane-light: the CPU lighting reference (plan 2.6). No wgpu.
//!
//! - [`horizon`]: horizon scan (sky visibility, bent normal, horizon angles).
//! - [`sun_sweep`]: soft sun shadows from a running maximum along the sun azimuth.
//! - [`sun_pos`]: sun direction from latitude, day and solar time.
//! - [`sky`]: sky table and closed-form aerial perspective.
//! - [`pyramid`]: max pyramid on the world pixel lattice (used by the scan and the picker).
//! - [`pick`]: CPU picking of a ray against the height field.
//! - [`bake`], [`camera_render`], [`fog`], [`passes`], [`tonemap`]: stubs owned by L2.

pub mod bake;
pub mod camera_render;
pub mod fog;
pub mod horizon;
pub mod passes;
pub mod pick;
pub mod pyramid;
pub mod sky;
pub mod sun_pos;
pub mod sun_sweep;
pub mod tonemap;

use std::sync::atomic::{AtomicBool, Ordering};

/// True once the optional cancel flag of a long pass is set.
pub(crate) fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}
