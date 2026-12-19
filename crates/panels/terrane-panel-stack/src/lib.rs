//! Panel `stack`: stack panel.
//!
//! Owner: A4 (the whole crate). egui only, no wgpu.
//!
//! - [`StackPanel`] (in [`panel`]): the stack view of plan 4, registered in the editor slot as
//!   `stack` (title "Stack", shortcut Ctrl 2).
//! - [`chain`]: stack detection from primary ports (maximal chains with single consumers).
//! - [`ops`]: add, reorder, delete and bypass as the graph's own edits (one undo step each); a
//!   reorder that breaks kinds or closes a loop is refused.

pub mod chain;
pub mod ops;
pub mod panel;
#[cfg(test)]
mod test_nodes;

pub use panel::{PANEL_ID, StackPanel};
