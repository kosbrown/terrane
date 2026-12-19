//! Node pack `surface`: volume-preserving surface nodes (plan 3.6).
//!
//! Owner: N06 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Outputs |
//! |---|---|---|---|
//! | `surface.rock_layers` | Rock Layers | Pull | `height`, `layer_id`, `riser`, `hardness` |
//! | `surface.rock_joints` | Rock Joints | Pull | `height`, `cracks`, `block_id` |
//! | `surface.fine_detail` | Fine Detail | Pull, detail | `height` |
//! | `surface.deposit_smooth` | Deposit Smooth | Pull | `height` |
//! | `surface.step_terraces` | Step Terraces | Pull | `height` |
//! | `surface.surface_style` | Surface Style | Pull, action Expand | `height` |
//!
//! Every node has the inputs `height` and `mask` (optional) and the parameters `strength`,
//! `keep_scale`, `slope_range`, `slope_feather`, `altitude_range`, `altitude_feather`. They are
//! not framework-maskable: the mask is applied before the high-pass of the volume rule
//! ([`rule`]), so the mean height is kept with a painted mask too. The nodes are Pull nodes
//! because the volume rule reads a coarse level when the keep scale is above 48 pixels.

pub mod common;
pub mod deposit_smooth;
pub mod fine_detail;
pub mod rock_joints;
pub mod rock_layers;
pub mod rule;
pub mod step_terraces;
pub mod surface_style;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 6;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(rock_layers::RockLayers);
    r.add(rock_joints::RockJoints);
    r.add(fine_detail::FineDetail);
    r.add(deposit_smooth::DepositSmooth);
    r.add(step_terraces::StepTerraces);
    r.add(surface_style::SurfaceStyle);
}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_core::params::Params;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }

    #[test]
    fn register_adds_every_node_with_docs() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert!(s.type_id.starts_with("surface."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            assert!(!s.maskable, "{} must not be framework-maskable", s.type_id);
            assert_eq!(s.primary, Some(("height", "height")));
            assert!(s.inputs.iter().any(|i| i.id == "mask" && !i.required));
            for p in s.params {
                assert!(!p.help.is_empty(), "{}.{} has no help", s.type_id, p.id);
            }
            let _ = Params::defaults(s.params);
            assert!(n.conformance().volume, "{}", s.type_id);
        }
    }

    /// The labels and type ids approved in docs/names.md.
    #[test]
    fn names_match_the_approved_list() {
        let mut r = Registry::new();
        register(&mut r);
        let got: Vec<(&str, &str)> = r
            .iter()
            .map(|n| (n.spec().label, n.spec().type_id))
            .collect();
        for want in [
            ("Rock Layers", "surface.rock_layers"),
            ("Rock Joints", "surface.rock_joints"),
            ("Fine Detail", "surface.fine_detail"),
            ("Deposit Smooth", "surface.deposit_smooth"),
            ("Step Terraces", "surface.step_terraces"),
            ("Surface Style", "surface.surface_style"),
        ] {
            assert!(got.contains(&want), "{want:?}");
        }
        let labels: Vec<&str> = crate::surface_style::STYLES.iter().map(|s| s.1).collect();
        assert_eq!(
            labels,
            [
                "Layered rock",
                "Jointed rock",
                "Weathered",
                "Sediment-soft",
                "Alpine",
                "Desert rock"
            ]
        );
    }
}
