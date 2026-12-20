//! Node pack `aeolian`: Wind Sand and Snow Cover (plan 3.13).
//!
//! Owner: N13 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Notes |
//! |---|---|---|---|
//! | `aeolian.wind_sand` | Wind Sand | Global {512, 1024, 2048} | slab model on a wind-aligned grid in `prepare` (exact sand volume); tile phase: B-spline upsample, 16 avalanche steps, ripples |
//! | `aeolian.snow_cover` | Snow Cover | Global {512, 1024, 8192} | deposit by altitude, slope and concavity; sliding at the slope limit; degree-day melt; volume-preserving softness |
//!
//! Kernels: [`slab`] (the slab model and its wind-aligned grid), [`relax`] (layered Jacobi
//! relaxation and softness on the world grid). Both `prepare` steps run on the CPU only.

pub mod common;
pub mod relax;
pub mod sand;
pub mod slab;
pub mod snow;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 2;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(sand::WindSand);
    r.add(snow::SnowCover);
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
    fn conformance_wind_sand() {
        conformance(Arc::new(crate::sand::WindSand));
    }

    #[test]
    fn conformance_snow_cover() {
        conformance(Arc::new(crate::snow::SnowCover));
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
            assert!(s.type_id.starts_with("aeolian."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{} `{}` has no help", s.type_id, p.id);
            }
        }
        let ids: Vec<&str> = r.iter().map(|n| n.spec().type_id).collect();
        assert!(ids.contains(&"aeolian.wind_sand") && ids.contains(&"aeolian.snow_cover"));
    }
}
