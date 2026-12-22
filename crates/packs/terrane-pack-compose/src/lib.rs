//! Node pack `compose`: nodes that put terrains together (plan 3.8).
//!
//! Owner: N08 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Outputs |
//! |---|---|---|---|
//! | `compose.layer_stack` | Layer Stack | Pull | `height`, `coverage_0..7` |
//! | `compose.placement` | Placement | Pull | `height`, `mask`, `scalar`, `color` |
//! | `compose.detail_transfer` | Detail Transfer | Halo, volume | `height` |
//! | `compose.point_stamp` | Point Stamp | Pull | `height` |
//! | `compose.seamless_tile` | Seamless Tile | Global | `height`, `mask`, `scalar`, `color` |
//! | `compose.gradient_blend` | Gradient Blend | Global | `height` |
//! | `compose.cliff_boost` | Cliff Boost | Global | `height` |
//!
//! [`xform`] holds the shared placement maths: the inverse transform, edge modes, filters, the
//! declared source region and the sampler.

pub mod cliff_boost;
pub mod common;
pub mod detail_transfer;
pub mod gradient_blend;
pub mod layer_stack;
pub mod placement;
pub mod point_stamp;
pub mod seamless_tile;
pub mod xform;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 7;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(layer_stack::LayerStack);
    r.add(placement::Placement);
    r.add(detail_transfer::DetailTransfer);
    r.add(point_stamp::PointStamp);
    r.add(seamless_tile::SeamlessTile);
    r.add(gradient_blend::GradientBlend);
    r.add(cliff_boost::CliffBoost);
}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_core::params::{ParamKind, Params};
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
            assert!(s.type_id.starts_with("compose."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            assert!(s.primary.is_some(), "{}", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{}.{} has no help", s.type_id, p.id);
                if let ParamKind::LayerList { item, .. } = p.kind {
                    for i in item {
                        assert!(
                            !i.help.is_empty(),
                            "{}.{}.{} has no help",
                            s.type_id,
                            p.id,
                            i.id
                        );
                    }
                }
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
            ("Layer Stack", "compose.layer_stack"),
            ("Placement", "compose.placement"),
            ("Detail Transfer", "compose.detail_transfer"),
            ("Point Stamp", "compose.point_stamp"),
            ("Seamless Tile", "compose.seamless_tile"),
            ("Gradient Blend", "compose.gradient_blend"),
            ("Cliff Boost", "compose.cliff_boost"),
        ] {
            assert!(got.contains(&want), "{want:?}");
        }
    }
}
