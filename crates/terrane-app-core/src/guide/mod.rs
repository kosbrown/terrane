//! Guide 2 (design `docs/dev/guide2/design.md`): data that helps a user build a terrain from
//! scratch.
//!
//! - [`catalog`]: what each node type is for (`assets/guide/catalog.json`): its function, its graph
//!   types and its uses.
//! - [`chains`]: the common chains of nodes (`assets/guide/chains.json`), read by the graph
//!   hints and the node guide.
//! - [`find`]: the filters and the search of the node list, quick-add and the node guide.
//! - [`pages`]: the node guide pages (Help > Node guide), made from the node definitions, the
//!   common chains and the tips in `docs/nodes/*.md`.

pub mod catalog;
pub mod chains;
pub mod find;
pub mod maps;
pub mod pages;
