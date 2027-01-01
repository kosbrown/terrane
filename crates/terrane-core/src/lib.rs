//! terrane-core: the headless engine (plan 2.2-2.5, 2.9, 2.10). No wgpu, no egui.
//!
//! Module list by E0a (then I0). Owners fill module bodies and never edit this list;
//! ask for re-exports or new modules in `requests/<package>.toml`.

pub mod build;
pub mod ctx;
pub mod data;
pub mod error;
#[allow(clippy::disallowed_methods, clippy::disallowed_macros)]
// plan 2.9: eval/ may use rayon and threads directly
pub mod eval;
pub mod field;
pub mod gpu;
pub mod graph;
pub mod image_size;
pub mod io;
pub mod maskset;
pub mod node;
pub mod noise;
pub mod ops;
pub mod paint;
pub mod params;
pub mod paths;
// It starts an evaluator and measures it from outside: no thread of it calculates.
#[allow(clippy::disallowed_methods)]
pub mod perf_check;
pub mod points;
pub mod project;
pub mod region;
pub mod registry;
pub mod spec;
pub mod tile;
pub mod variation;
pub mod world;
