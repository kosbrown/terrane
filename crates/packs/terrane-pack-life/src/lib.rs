//! Node pack `life`: debris, vegetation and mask sets (plan 3.15).
//!
//! Owner: N15 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Inputs -> outputs |
//! |---|---|---|---|
//! | `life.fragment_scatter` | Fragment Scatter | Halo | `height`, opt `density`, `masks` -> `height`, `debris`, `debris_depth`, `color`, `points`, `masks` |
//! | `life.rock_scatter` | Rock Scatter | Halo | as Fragment Scatter (talus or channel preset) |
//! | `life.plant_cover` | Plant Cover | Halo | `height`, opt `wetness`, `water`, `snow`, `sand`, `dead_zone`, `masks` -> `density`, `biome`, `canopy_height`, `color`, `points`, `masks`, `species_0..7` |
//! | `life.habitat_layers` | Habitat Layers | Halo | as Plant Cover -> `layer_0..3`, `points`, `density`, `masks` |
//! | `life.mask_collector` | Mask Set Merge | Pointwise | opt `masks`, `masks_2..6` -> `masks` |
//! | `life.mask_split` | Mask Set Split | Pointwise | `masks` -> one field per fixed key, `depth`, `selected` |
//!
//! Points are not region-bound (contract rule 10): they are scattered on the whole world from
//! the coarse context inputs, so every request and tile gives the same set.

pub mod common;
pub mod cover;
pub mod fragment;
pub mod masks;
pub mod plants;
pub mod scatter;
pub mod stamp;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 6;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(fragment::FragmentScatter);
    r.add(fragment::RockScatter);
    r.add(cover::PlantCover);
    r.add(cover::HabitatLayers);
    r.add(masks::MaskCollector);
    r.add(masks::MaskSplit);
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
            assert!(s.type_id.starts_with("life."), "{}", s.type_id);
            assert_eq!(s.category, "life");
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{}.{} has no help", s.type_id, p.id);
            }
            let _ = Params::defaults(s.params);
        }
    }

    /// The labels and type ids approved in docs/names.md.
    #[test]
    fn names_match_the_approved_list() {
        let mut r = Registry::new();
        register(&mut r);
        let mut got: Vec<(&str, &str)> = r
            .iter()
            .map(|n| (n.spec().label, n.spec().type_id))
            .collect();
        got.sort();
        let mut want = vec![
            ("Fragment Scatter", "life.fragment_scatter"),
            ("Rock Scatter", "life.rock_scatter"),
            ("Plant Cover", "life.plant_cover"),
            ("Habitat Layers", "life.habitat_layers"),
            ("Mask Set Merge", "life.mask_collector"),
            ("Mask Set Split", "life.mask_split"),
        ];
        want.sort();
        assert_eq!(got, want);
    }
}
