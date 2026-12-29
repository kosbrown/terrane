//! UI time of the canvas per frame (plan 4: 300 nodes under 3 ms in a release build; in debug
//! builds the number is reported, not gated).

pub use terrane_ui_kit::perf::{FrameTimer, WINDOW, percentile};

/// The release-build budget for a 300-node graph, milliseconds.
pub const BUDGET_MS: f64 = 3.0;

/// True in a release build (the budget is gated only there).
pub const fn gated() -> bool {
    !cfg!(debug_assertions)
}
