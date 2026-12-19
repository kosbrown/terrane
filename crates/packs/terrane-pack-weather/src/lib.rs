//! Node pack `weather`: Pigment Transport and Mineral Staining (plan 3.18).
//!
//! Owner: N18 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Notes |
//! |---|---|---|---|
//! | `weather.pigment_transport` | Pigment Transport | Global {512, 1024, 8192} | mass-weighted colour routing with MFD weights at S; joint bilateral upsampling guided by height |
//! | `weather.mineral_staining` | Mineral Staining | Global {512, 1024, 8192} | stains down the steepest descent with decay at S; salt rings and crust in closed basins at full resolution |
//!
//! Shared kernel: [`jbu`] (joint bilateral upsampling, Kopf et al. 2007). Both `prepare` steps
//! run on the CPU only.

pub mod common;
pub mod jbu;
pub mod pigment;
pub mod staining;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 2;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(pigment::PigmentTransport);
    r.add(staining::MineralStaining);
}

#[cfg(test)]
mod tests {
    use super::register;
    use std::sync::Arc;
    use terrane_core::node::Node;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::{check_node, check_pack};

    /// Plan 2.3: every node of this pack through the conformance harness, one test per node so
    /// they run side by side.
    fn conformance(node: Arc<dyn Node>) {
        let t = std::time::Instant::now();
        let r = check_node(node, Tier::from_env());
        println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
        assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
    }

    #[test]
    fn conformance_pigment_transport() {
        conformance(Arc::new(crate::pigment::PigmentTransport));
    }

    #[test]
    fn conformance_mineral_staining() {
        conformance(Arc::new(crate::staining::MineralStaining));
    }

    /// The pack-level entry point (the same checks; kept for the registry-wide CI run).
    #[test]
    #[ignore = "the per-node tests above run the same checks"]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }

    /// Every node is registered once, with help texts for the node and every parameter.
    #[test]
    fn register_adds_every_node_with_docs() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert!(s.type_id.starts_with("weather."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{} `{}` has no help", s.type_id, p.id);
            }
        }
        let ids: Vec<&str> = r.iter().map(|n| n.spec().type_id).collect();
        assert!(ids.contains(&"weather.pigment_transport"));
        assert!(ids.contains(&"weather.mineral_staining"));
    }
}
