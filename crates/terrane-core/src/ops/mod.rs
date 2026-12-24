//! Generic kernels shared by all packs. Module list by E0a.

pub mod blur;
pub mod curve;
pub mod distance;
pub mod flow;
pub mod fmath;
pub mod gradient;
pub mod hash;
pub mod laplace;
#[allow(clippy::disallowed_methods, clippy::disallowed_macros)]
// plan 2.9: the one place that calls rayon
pub mod par;
pub mod pyramid;
pub mod quilt;
pub mod raster;
pub mod resample;
pub mod scatter;
pub mod sdf;
pub mod smooth;
pub mod talus_fill;
pub mod volume;
