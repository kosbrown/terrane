//! Node pack `rock`: rock nodes (plan 3.7).
//!
//! Owner: N07 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Inputs -> outputs |
//! |---|---|---|---|
//! | `rock.rock_masses` | Rock Masses | Pull | `height`, opt `mask` -> `height`, `rock` |
//! | `rock.gully_carve` | Gully Carve | Pull | `height`, opt `mask` -> `height`, `gullies` |
//! | `rock.branching_gullies` | Branching Gullies | Pull | `height`, opt `mask` -> `height`, `gullies` |
//!
//! Rock Masses adds volume by design. Gully Carve keeps the mean height with `ops::volume`
//! (its mask is applied before the high-pass, so it is not framework-maskable). The rock
//! presets ([`presets`]) are parameter sets for Rock Layers and Rock Joints of the surface
//! pack, addressed by type id.

pub mod branching_gullies;
pub mod common;
pub mod gully;
pub mod masses;
pub mod presets;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 3;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(masses::RockMasses);
    r.add(gully::GullyCarve);
    r.add(branching_gullies::BranchingGullies);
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
            assert!(s.type_id.starts_with("rock."), "{}", s.type_id);
            assert_eq!(s.category, "rock");
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            assert!(!s.maskable, "{}", s.type_id);
            assert_eq!(s.primary, Some(("height", "height")));
            assert!(s.inputs.iter().any(|i| i.id == "mask" && !i.required));
            for p in s.params {
                assert!(!p.help.is_empty(), "{}.{} has no help", s.type_id, p.id);
            }
            let _ = Params::defaults(s.params);
        }
        let gully = r.get("rock.gully_carve").map(|n| n.conformance().volume);
        assert_eq!(gully, Some(true));
        let masses = r.get("rock.rock_masses").map(|n| n.conformance().volume);
        assert_eq!(masses, Some(false));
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
            ("Rock Masses", "rock.rock_masses"),
            ("Gully Carve", "rock.gully_carve"),
            ("Branching Gullies", "rock.branching_gullies"),
        ] {
            assert!(got.contains(&want), "{want:?}");
        }
    }
}
