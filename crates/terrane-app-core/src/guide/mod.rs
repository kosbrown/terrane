//! Guide 2 (design `docs/dev/guide2/design.md`): data that helps a user build a terrain from
//! scratch.
//!
//! - [`chains`]: the common chains of nodes (`assets/guide/chains.json`), read by the graph
//!   hints and the node guide.
//! - [`pages`]: the node guide pages (Help > Node guide), made from the node definitions, the
//!   common chains and the tips in `docs/nodes/*.md`.
//! - [`page_text`]: the long texts of a page (the `guide-page` block in `docs/nodes/*.md`).
//! - [`tour`]: the tour of all nodes (`assets/tour/`): its chapters and the place of the user.

pub mod chains;
pub mod page_text;
pub mod pages;
pub mod tour;
