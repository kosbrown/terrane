//! Node pack `water`: River Channel, Water Bodies, Coastline Shaper (HL3) and Water Flow (HL30).
//!
//! Owner: N12 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.

pub mod bodies;
pub mod coastline;
pub mod common;
pub mod flood;
pub mod lava;
pub mod meander;
pub mod pipes;
pub mod river;
pub mod salt;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 4;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(river::RiverChannel);
    r.add(bodies::WaterBodies);
    r.add(coastline::CoastlineShaper);
    r.add(pipes::WaterFlow);
}

#[cfg(test)]
mod tests {
    use super::register;
    use std::sync::Arc;
    use terrane_core::node::Node;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_node;

    /// Plan 2.3: every node of this pack through the conformance harness, one test per node.
    fn conformance(node: Arc<dyn Node>) {
        let t = std::time::Instant::now();
        let r = check_node(node, Tier::from_env());
        println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
        assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
    }

    #[test]
    fn conformance_river_channel() {
        conformance(Arc::new(crate::river::RiverChannel));
    }

    #[test]
    fn conformance_water_bodies() {
        conformance(Arc::new(crate::bodies::WaterBodies));
    }

    #[test]
    fn conformance_coastline_shaper() {
        conformance(Arc::new(crate::coastline::CoastlineShaper));
    }

    #[test]
    fn conformance_water_flow() {
        conformance(Arc::new(crate::pipes::WaterFlow));
    }

    #[test]
    fn register_adds_every_node_with_docs() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert!(s.type_id.starts_with("water."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{} `{}` has no help", s.type_id, p.id);
            }
        }
    }
}
