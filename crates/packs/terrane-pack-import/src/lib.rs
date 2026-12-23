//! Node pack `import`: import nodes (images, meshes) (plan 3.9).
//!
//! Owner: N09 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Outputs |
//! |---|---|---|---|
//! | `import.import` | Import | Pointwise (no inputs) | `height`, `mask`, `color` |
//!
//! Modules: [`import`] (the node, its parameters and the action "Make paths from SVG"),
//! [`place`] (fit and 2D transform), [`raster`] (image planes, deband, reading levels,
//! sampler), [`mesh`] (orientation and top-down rasterisation) and [`probe`] (the file facts the
//! app's Import heightmap command reads before it imports).

pub mod import;
pub mod mesh;
pub mod place;
pub mod probe;
pub mod raster;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 1;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(import::Import);
}

#[cfg(test)]
mod tests;
