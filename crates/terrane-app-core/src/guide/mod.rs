//! Guide 2 (design `docs/dev/guide2/design.md`): data that helps a user build a terrain from
//! scratch.
//!
//! - [`catalog`]: what each node type is for (`assets/guide/catalog.json`): its function, its graph
//!   types and its uses.
//! - [`chains`]: the common chains of nodes (`assets/guide/chains.json`), read by the graph
//!   hints and the node guide.
//! - [`colors`]: what the colors in the pictures of nodes mean (`assets/guide/color_names.json`).
//! - [`find`]: the filters and the search of the node list, quick-add and the node guide.
//! - [`pages`]: the node guide pages (Help > Node guide), made from the node definitions, the
//!   common chains and the tips in `docs/nodes/*.md`.
//! - [`page_text`]: the long texts of a page (the `guide-page` block in `docs/nodes/*.md`).
//! - [`tour`]: the tour of all nodes (`assets/tour/`): its chapters and the place of the user.

pub mod catalog;
pub mod chains;
pub mod colors;
pub mod find;
pub mod maps;
pub mod page_text;
pub mod pages;
pub mod tour;
