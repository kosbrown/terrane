//! Node pack `basic`: Noise, Constant, Field Math, Mask Blend, Remap, Clamp, Invert, Band Select, Convert, Blur, Output.
//!
//! Owner: N01 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.

use terrane_core::registry::Registry;

/// Registers the nodes of this pack. Stub: no nodes yet (the pack owner adds them).
pub fn register(_r: &mut Registry) {}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }
}
