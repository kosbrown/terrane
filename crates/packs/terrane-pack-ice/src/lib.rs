//! Node pack `ice`: Ice Flow, Ice Carve and Pack Ice (plan 3.14, v1-reduced).
//!
//! Owner: N14 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Notes |
//! |---|---|---|---|
//! | `ice.ice_flow` | Ice Flow | Global {256, 256, 512} | shallow ice solve (n = 3, sliding) at S; tile phase: B-spline ice surface on the fine bed, crevasses from the strain rate |
//! | `ice.ice_carve` | Ice Carve | Global {256, 256, 512} | epochs of ice flow and erosion `K |u_sliding| / hardness`, widening, moraines; tile phase: B-spline change and polish |
//! | `ice.pack_ice` | Pack Ice | Pointwise | hashed Voronoi plates on water, smaller near the shore |
//!
//! Kernel: [`sia`] (Mahaffy's explicit scheme with a positivity limiter; Halfar test).
//! `prepare` runs on the CPU only.

pub mod carve;
pub mod common;
pub mod floes;
pub mod flow;
pub mod sia;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 3;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(flow::IceFlow);
    r.add(carve::IceCarve);
    r.add(floes::PackIce);
}

#[cfg(test)]
mod tests {
    use super::register;
    use std::sync::Arc;
    use terrane_core::node::Node;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_node;

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes),
    /// one test per node so they run side by side.
    fn conformance(node: Arc<dyn Node>) {
        let t = std::time::Instant::now();
        let r = check_node(node, Tier::from_env());
        println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
        assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
    }

    #[test]
    fn conformance_ice_flow() {
        conformance(Arc::new(crate::flow::IceFlow));
    }

    #[test]
    fn conformance_ice_carve() {
        conformance(Arc::new(crate::carve::IceCarve));
    }

    #[test]
    fn conformance_pack_ice() {
        conformance(Arc::new(crate::floes::PackIce));
    }

    /// Every node is registered once with the approved names, with help texts for the node
    /// and every parameter.
    #[test]
    fn register_adds_every_node_with_docs() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        let mut names = Vec::new();
        for n in r.iter() {
            let s = n.spec();
            assert!(s.type_id.starts_with("ice."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{} `{}` has no help", s.type_id, p.id);
            }
            names.push((s.type_id, s.label));
        }
        names.sort();
        assert_eq!(
            names,
            vec![
                ("ice.ice_carve", "Ice Carve"),
                ("ice.ice_flow", "Ice Flow"),
                ("ice.pack_ice", "Pack Ice"),
            ]
        );
    }
}
