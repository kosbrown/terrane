//! terrane-color: Oklab/Oklch/sRGB maths, Gradient, Palette, Library, generator, k-means.
//! Leaf crate (no Terrane dependency). Module list by E0a; owner E8 (adds `error`, `contact`
//! and the private `rng`).
//!
//! Colours are linear Rec.709 RGBA ([`Rgba`]); gradients interpolate in Oklab; sRGB encoding
//! happens only at export and in the viewport (plan 2.2). Everything here is deterministic.

pub mod contact;
pub mod error;
pub mod generator;
pub mod gradient;
pub mod kmeans;
pub mod library;
pub mod oklab;
pub mod palette;
mod rng;
pub mod topographic;

pub use error::{ColorError, Result};
pub use gradient::{DEFAULT_LUT_SIZE, Gradient, GradientLut, GradientStop};
pub use library::Library;
pub use oklab::{Oklab, Oklch, Rgba};
pub use palette::{Palette, PaletteSource, Swatch, SwatchRole};
