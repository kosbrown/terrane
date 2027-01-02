//! Panel `graph`: graph canvas panel.
//!
//! Owner: A3 (the whole crate). egui only, no wgpu.
//!
//! - [`GraphPanel`] (in [`canvas`]): the canvas, registered in the editor slot as `graph`.
//! - [`model`]: ports, kinds, shapes and card geometry.
//! - [`ops`]: graph edits as pure functions (connect with Convert insertion and loop refusal,
//!   delete with auto-bridge, insert on a wire, quick-add).
//! - [`card_timing`]: the time badge of a card (HL11).
//! - [`card_preview`]: the picture of a node's output on its card and its background job (HL19).
//! - [`replace`]: Replace with..., Copy parameters and Paste parameters (HL13); [`note`]: the
//!   node note on the card and its editor (HL13).
//! - [`hints`]: the graph hints of Guide 2 (Start here card, port tooltips); [`suggest_area`]: the
//!   suggestions under the selected card and the ghost wires.
//! - [`header`]: the graph header (legend, count and zoom, Tidy layout, Frame All, Mini map,
//!   Maximize graph); [`minimap`]: the mini map of the canvas (workspace layout L6).
//! - [`route`]: the paths of the wires, around the cards they are not attached to.
//! - [`tint`]: the category color of a card; [`no_output`]: the mark of a node that no Output
//!   uses.
//! - [`tidy`], [`frames`], [`view`], [`quick_add`], [`perf`].

pub mod canvas;
pub mod card_preview;
pub mod card_timing;
pub mod frames;
pub mod header;
pub mod hints;
pub mod minimap;
pub mod model;
pub mod names;
pub mod no_output;
pub mod note;
pub mod ops;
pub mod perf;
pub mod quick_add;
pub mod replace;
pub mod route;
pub mod suggest_area;
#[cfg(test)]
mod test_nodes;
pub mod tidy;
pub mod tint;
pub mod view;

pub use canvas::{GraphPanel, PANEL_ID};
