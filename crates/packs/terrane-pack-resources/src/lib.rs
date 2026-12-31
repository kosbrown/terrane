//! Node pack `resources`: what people need, and where they live (docs/dev/v127/PLAN.md).
//!
//! | type_id | Node | Locality |
//! |---|---|---|
//! | `resources.mineral_deposits` | Mineral Deposits: rock kinds and ore places | Global |
//! | `resources.natural_ways` | Natural Ways: easy ground, passes, harbours, boat rivers | Global |
//! | `resources.resource_map` | Resource Map: seven resources, total, people | Global |
//! | `resources.settlements` | Settlements: villages and towns over the years | Global |
//!
//! All four read the ground with one reader ([`land`]) and draw on one relief ([`look`]), so they
//! agree about water, slope and climate. None has a primary pair: the first output is a picture
//! or a new map. `NodeSpec::plain_prepare` keeps places at the same position in a preview and in
//! a build.
//!
//! Modules: [`names`] (ids, mask keys, class numbers, colors, notices), [`common`] (settings and
//! outputs of the four nodes), [`land`], [`look`], [`geology`], [`ways`], [`resource`],
//! [`settle`], and one module for each node.

pub mod common;
pub mod geology;
pub mod land;
pub mod look;
pub mod minerals;
pub mod names;
pub mod natural_ways;
pub mod resource;
pub mod resource_map;
pub mod settle;
pub mod settlements;
pub mod ways;

use terrane_core::registry::Registry;

/// Number of nodes in this pack.
pub const NODE_COUNT: usize = 4;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(minerals::MineralDeposits);
    r.add(natural_ways::NaturalWays);
    r.add(resource_map::ResourceMap);
    r.add(settlements::Settlements);
}

#[cfg(test)]
mod tests {
    use super::{NODE_COUNT, register};
    use terrane_core::registry::Registry;
    use terrane_core::spec::Locality;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    #[test]
    fn register_adds_every_node_with_help() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        let nodes: Vec<(&str, &str)> = r
            .iter()
            .map(|n| (n.spec().type_id, n.spec().label))
            .collect();
        assert_eq!(
            nodes,
            [
                ("resources.mineral_deposits", "Mineral Deposits"),
                ("resources.natural_ways", "Natural Ways"),
                ("resources.resource_map", "Resource Map"),
                ("resources.settlements", "Settlements"),
            ]
        );
        assert_eq!(nodes.len(), NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert_eq!(s.category, "resources");
            assert!(!s.help.is_empty());
            assert!(s.plain_prepare && !s.maskable && s.primary.is_none());
            assert!(n.conformance().no_primary);
            assert_eq!(
                s.locality,
                Locality::Global {
                    base_res: 1024,
                    default_res: 1024,
                    max_res: 1024
                }
            );
            for p in s.params {
                assert!(!p.help.is_empty(), "{} {} has no help", s.type_id, p.id);
            }
        }
    }

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }
}
