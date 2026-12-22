//! Node pack `erosion`: Hydraulic Erosion, Thermal Erosion, Talus Apron, Debris Settle, Cut
//! Deepen, Rill Lines, and their simulation kernels.
//!
//! Owner: N11 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Notes |
//! |---|---|---|---|
//! | `erosion.hydraulic_erosion` | Hydraulic Erosion | Global {512, 1024, 8192} | stream power with deposition, hierarchical routing; tile phase: damped detail, guided incision, droplets, relaxation |
//! | `erosion.thermal_erosion` | Thermal Erosion | Global {512, 1024, 8192} | two layers, exact mass on the CPU; tile phase pyramid 1/4, 1/2, 1 (GP4b kernel) |
//! | `erosion.talus_apron` | Talus Apron | Global {512, 1024, 8192} | debris from cliffs above the cliff angle |
//! | `erosion.debris_settle` | Debris Settle | Halo, detail | droplets that move only the loose layer |
//! | `erosion.cut_deepen` | Cut Deepen | Global {512, 1024, 8192} | incision without deposition, alternated with collapse |
//! | `erosion.rill_lines` | Rill Lines | Halo, detail | droplets with deposition off |
//!
//! Kernels: [`talus`] (two-layer integer thermal kernel, one-layer relaxation), [`stream`]
//! (stream power with deposition on hierarchical routing), [`creep`] (nonlinear hillslope
//! creep between the channels, HR4), [`incise`] (guided incision),
//! [`droplets`] (batched droplets). `prepare` of the Global nodes and the droplets run on the
//! CPU only. Thermal Erosion keeps its parameter ids stable and raises `impl_version` on any
//! change of its result (GP4b attaches a GPU kernel to its tile phase).

pub mod common;
pub mod creep;
pub mod droplet_nodes;
pub mod droplets;
pub mod hydraulic;
pub mod incise;
pub mod stream;
pub mod talus;
pub mod thermal;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 6;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(hydraulic::HydraulicErosion);
    r.add(thermal::ThermalErosion);
    r.add(thermal::TalusApron);
    r.add(droplet_nodes::DebrisSettle);
    r.add(hydraulic::CutDeepen);
    r.add(droplet_nodes::RillLines);
}

#[cfg(test)]
mod tests {
    use super::register;
    use std::sync::Arc;
    use terrane_core::node::Node;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_node;

    /// Plan 2.3: every node of this pack through the conformance harness, one test per node
    /// (they run side by side; the summary with the time is printed with `--nocapture`).
    fn conformance(node: Arc<dyn Node>) {
        let t = std::time::Instant::now();
        let r = check_node(node, Tier::from_env());
        println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
        assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
    }

    #[test]
    fn conformance_hydraulic_erosion() {
        conformance(Arc::new(crate::hydraulic::HydraulicErosion));
    }

    #[test]
    fn conformance_thermal_erosion() {
        conformance(Arc::new(crate::thermal::ThermalErosion));
    }

    #[test]
    fn conformance_talus_apron() {
        conformance(Arc::new(crate::thermal::TalusApron));
    }

    #[test]
    fn conformance_debris_settle() {
        conformance(Arc::new(crate::droplet_nodes::DebrisSettle));
    }

    #[test]
    fn conformance_cut_deepen() {
        conformance(Arc::new(crate::hydraulic::CutDeepen));
    }

    #[test]
    fn conformance_rill_lines() {
        conformance(Arc::new(crate::droplet_nodes::RillLines));
    }

    #[test]
    fn register_adds_every_node_with_docs() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert!(s.type_id.starts_with("erosion."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{} `{}` has no help", s.type_id, p.id);
            }
        }
    }
}
