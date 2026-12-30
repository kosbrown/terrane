//! Node pack `landform`: landform sources (plan 3.2).
//!
//! Owner: N02 (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Node |
//! |---|---|
//! | `landform.landform` | Landform: the parametric base shape with 13 kinds (Pull; pointwise reads unless `conform > 0`) |
//! | `landform.lava_flow` | Lava Flow: lava runs down from the vents, cools and stops (Global) |
//! | `landform.plane` | Plane: level and tilt (Pointwise) |
//! | `landform.volcano` | Volcano: steep cone, shield, cinder cone or caldera with a crater (Pointwise) |

pub mod common;
pub mod landform;
pub mod lava_flow;
pub mod plane;
pub mod shape;
pub mod volcano;

use terrane_core::registry::Registry;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(landform::Landform);
    r.add(lava_flow::LavaFlow);
    r.add(plane::Plane);
    r.add(volcano::Volcano);
}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    #[test]
    fn register_adds_both_nodes_without_problems() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        let ids: Vec<&str> = r.iter().map(|n| n.spec().type_id).collect();
        assert_eq!(
            ids,
            vec![
                "landform.landform",
                "landform.lava_flow",
                "landform.plane",
                "landform.volcano"
            ]
        );
        assert!(r.iter().all(|n| n.spec().category == "landform"));
        assert!(r.iter().all(|n| !n.spec().help.is_empty()));
        for n in r.iter() {
            for p in n.spec().params {
                assert!(
                    !p.help.is_empty(),
                    "{} {} has no help",
                    n.spec().type_id,
                    p.id
                );
            }
        }
    }

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }
}
