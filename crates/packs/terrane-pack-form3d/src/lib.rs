//! Node pack `form3d`: 3D-style forms on height fields (plan 3.10).
//!
//! Owner: N10 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Inputs -> outputs |
//! |---|---|---|---|
//! | `form3d.volume_displace` | Volume Displace | Halo | `height` -> `height`, `overhang` |
//! | `form3d.pattern` | Pattern | Pointwise | - -> `height`, `pattern`, `joints` |
//! | `form3d.sphere_noise` | Sphere Noise | Pointwise | - -> `height`, `mask` |
//! | `form3d.variant` | Variant | Pull | `height` -> `height` |
//! | `form3d.terrain_resynthesis` | Terrain Resynthesis | Global | `height` -> `height` |
//!
//! `core::variation::propose` (the "new variations" action of plan 3.10) lives in terrane-core
//! (E0b); the params of these nodes declare `mutation` so it can jitter them.

pub mod common;
pub mod displace;
pub mod noise3;
pub mod pattern;
pub mod resynthesis;
pub mod sphere;
pub mod variant;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 5;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(displace::VolumeDisplace);
    r.add(pattern::PatternNode);
    r.add(sphere::SphereNoise);
    r.add(variant::Variant);
    r.add(resynthesis::TerrainResynthesis);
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
            assert!(s.type_id.starts_with("form3d."), "{}", s.type_id);
            assert_eq!(s.category, "form3d");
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
        let got: Vec<(&str, &str)> = r
            .iter()
            .map(|n| (n.spec().label, n.spec().type_id))
            .collect();
        for want in [
            ("Volume Displace", "form3d.volume_displace"),
            ("Pattern", "form3d.pattern"),
            ("Sphere Noise", "form3d.sphere_noise"),
            ("Variant", "form3d.variant"),
            ("Terrain Resynthesis", "form3d.terrain_resynthesis"),
        ] {
            assert!(got.contains(&want), "{want:?}");
        }
    }
}
