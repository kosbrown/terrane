//! terrane-gpu-kernels: GPU kernels (WGSL) attached to nodes by `type_id` (plan 2.10).
//! Depends on core and light, never on wgpu. Module list by E0a.

pub mod bake;
pub mod blur;
pub mod erosion_tile;
pub mod horizon;
pub mod noise;
pub mod sand;
pub mod snow;
pub mod sun_shadow;
pub mod thermal;

/// Attaches every kernel of this crate. Stub: once GP0 has written `GpuRegistry`, the
/// signature becomes `attach(reg: &mut GpuRegistry)` (a one-line change by I0).
pub fn attach() {
    noise::attach();
    blur::attach();
    thermal::attach();
    horizon::attach();
    erosion_tile::attach();
    snow::attach();
    sand::attach();
    bake::attach();
    sun_shadow::attach();
}

#[cfg(test)]
mod tests {
    #[test]
    fn attach_runs() {
        super::attach();
    }
}
