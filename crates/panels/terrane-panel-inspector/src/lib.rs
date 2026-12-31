//! Panel `inspector`: inspector panel (plan 4 "Inspector tabs").
//!
//! Owner: A5 (the whole crate). egui only, no wgpu.
//!
//! - [`panel`]: [`InspectorPanel`] (the `Panel` in the inspector slot), the tab strip, and
//!   [`InspectorTabs`] through which the build package and the viewport fill the Build and View
//!   tabs.
//! - [`adjust_group`]: the collapsed "Adjust" group of the Node tab (HL18).
//! - [`node_tab`]: the Node tab (one node, several nodes of one type, nodes of several types).
//! - [`doc_props`]: document properties when nothing is selected.
//! - [`import_settings`]: "Import settings" and the "Refine" chips of an Import node (M4).
//! - [`color_names`]: the list "Colors", which names the colors of the node's picture.
//! - [`map_style_section`]: the "Map style" chips (Natural, Old map, Inverse grey) and "Export
//!   color image..." under Refine, on a colour Output and on the nodes of the applied style.
//! - [`generated_section`]: the empty state of an Import node without a file ("Choose file...",
//!   "Generate heightmap") and the "Generated heightmap" section of a generated chain (M4).
//! - [`param_ui`]: one row per parameter, a widget per `ParamKind`, Reset / Copy value /
//!   Paste value.
//! - [`model`]: what is shown, without egui (widget per kind, groups, visibility, resolution
//!   choices, multi-selection, "Paint...", banner, layer/table/knot mappings).
//! - [`convert`]: value conversions for the K2 editors, formats, the value clipboard.
//! - [`presets_menu`]: the Presets menu of the Node tab: apply, save, delete, show folder (HL2).
//! - [`sea_view`]: the terrain from the side with the sea level line, under the Sea level field.
//! - [`thumbs`]: output thumbnails.
//! - [`why_failed`]: the banner of a node with a problem and the section "Why it failed".
//! - [`input_histogram`]: the input histogram above the Low and High sliders of Remap, Clamp and
//!   Band Select, made off the UI thread from the preview (HL12).
//!
//! Scripts read `/panels/inspector/...`: `tab`, `mode` (`node`, `multi`, `document`), `node`,
//! `type`, `rows` (id, label, group, kind, widget, visible), `values` (param id to the value's
//! JSON), `mixed`, `resolution`, `sim`, `banner`, `fix`, `failure` (`open`,
//! `rows`: What, Where, When, Why, How to fix), `backend`, `backend_tooltip`,
//! `mask_inputs`, `adjust`, `actions`, `outputs`, `last_written`, `clipboard`, `gesture`,
//! `histogram` (`null`, or `bins`, `counts`, `values`, `min`, `max`, `res` and `busy`),
//! `presets` (`built_in`, `user`, `warnings`, `notice`, `sheet`, `folder`), and for an Import
//! node `import_settings` (`file`, `facts`, `pixel_m`, `world`, `low`, `high`, `follows`,
//! `eight_bit`, `highlight`) and `refine` (`kind`, `label`, `added`, `node` per chip);
//! `import_empty` (an Import node without a usable file) and, for a node of a generated chain,
//! `generated` (`kind`, `seed`, `nodes`) and `refine`; `map_style` (`applied`, `available`,
//! `chips` with `kind`, `label`, `applied`) where the Map style section shows. The document adds
//! `sea_view` (`terrain`, `percent`, `text`).

pub mod adjust_group;
pub mod color_names;
pub mod convert;
pub mod doc_props;
pub mod generated_section;
mod image_size_row;
pub mod import_settings;
pub mod input_histogram;
pub mod map_style_section;
pub mod model;
pub mod node_tab;
pub mod panel;
pub mod param_ui;
pub mod presets_menu;
pub mod sea_view;
pub mod thumbs;
pub mod why_failed;

pub use panel::{InspectorPanel, InspectorTabs, PANEL_ID, TabUi};
