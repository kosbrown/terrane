//! Node pack `route`: roads along curves (plan 3.4).
//!
//! Owner: N04 (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Node | Locality |
//! |---|---|---|
//! | `route.route_grade` | Route Grade: road profile, cut and fill, masks; action Assist route | Pointwise (context input `height`) |
//! | `route.road_network` | Road Network: roads that link towns (HL29) | Vector (context inputs `height`, `lakes_and_rivers`) |
//!
//! Modules: [`geom`] (route centre lines, stations, segment grid), [`profile`] (Whittaker
//! smoother and grade limiter), [`grade`] (the node), [`assist`] (the least-cost path action),
//! [`network`] (Road Network), [`trade`] (its trade links, water and traffic).

pub mod assist;
pub mod geom;
pub mod grade;
pub mod network;
pub mod profile;
pub mod trade;

use terrane_core::registry::Registry;

/// Number of nodes in this pack.
pub const NODE_COUNT: usize = 2;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(grade::RouteGrade);
    r.add(network::RoadNetwork);
}

#[cfg(test)]
mod tests {
    use super::{NODE_COUNT, register};
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    #[test]
    fn register_adds_every_node_with_help() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        let ids: Vec<&str> = r.iter().map(|n| n.spec().type_id).collect();
        assert_eq!(ids, vec!["route.road_network", "route.route_grade"]);
        assert_eq!(ids.len(), NODE_COUNT);
        let labels: Vec<&str> = r.iter().map(|n| n.spec().label).collect();
        assert_eq!(labels, vec!["Road Network", "Route Grade"]);
        for n in r.iter() {
            let s = n.spec();
            assert_eq!(s.category, "route");
            assert!(!s.help.is_empty());
            for p in s.params {
                assert!(!p.help.is_empty(), "{} {} has no help", s.type_id, p.id);
            }
        }
        let grade = r.get("route.route_grade").map(|n| n.spec().actions);
        assert_eq!(grade.map(|a| a[0].label), Some("Assist route"));
    }

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }
}
