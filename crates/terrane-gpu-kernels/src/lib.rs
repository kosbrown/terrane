//! terrane-gpu-kernels: GPU kernels (WGSL) attached to nodes by `type_id` (plan 2.10).
//! Depends on core and light, never on wgpu.
//!
//! - [`noise`], [`blur`], [`thermal`]: kernels with their WGSL and host code.
//! - [`bake`], [`erosion_tile`], [`horizon`], [`sand`], [`snow`], [`sun_shadow`]: stubs, owned by
//!   GP5, GP7 and GP8.

pub mod bake;
pub mod blur;
pub mod erosion_tile;
pub mod horizon;
pub mod noise;
pub mod sand;
pub mod snow;
pub mod sun_shadow;
pub mod thermal;

use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::GpuError;

/// Attaches every kernel of this crate to `reg` (plan 2.10). Build `reg` with
/// [`GpuRegistry::for_nodes`] so stale kernels and kernels of missing nodes are refused and
/// listed in [`GpuRegistry::problems`]. noise, blur and thermal attach kernels; bake,
/// erosion_tile, horizon, sand, snow and sun_shadow are stubs owned by GP5, GP7 and GP8.
pub fn attach(reg: &mut GpuRegistry) {
    noise::attach(reg);
    blur::attach(reg);
    thermal::attach(reg);
    horizon::attach(reg);
    erosion_tile::attach(reg);
    snow::attach(reg);
    sand::attach(reg);
    bake::attach(reg);
    sun_shadow::attach(reg);
}

/// A validation error from any displayable error of the host side of a kernel.
pub(crate) fn invalid(e: impl std::fmt::Display) -> GpuError {
    GpuError::Validation(e.to_string())
}

#[cfg(test)]
mod tests {
    use terrane_core::gpu::registry::GpuRegistry;
    use terrane_core::registry::Registry;

    #[test]
    fn attach_runs() {
        // without node information every kernel is attached and nothing is refused
        let mut reg = GpuRegistry::new();
        super::attach(&mut reg);
        let n = reg.len();
        assert!(reg.problems().is_empty());
        // against a registry without the nodes every kernel is refused, with a reason
        let mut reg = GpuRegistry::for_nodes(&Registry::new());
        super::attach(&mut reg);
        assert!(reg.is_empty());
        assert_eq!(reg.problems().len(), n);
    }
}
