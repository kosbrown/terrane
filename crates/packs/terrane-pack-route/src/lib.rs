//! Node pack `route`: roads along curves (plan 3.4).
//!
//! Owner: N04 (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Node | Locality |
//! |---|---|---|
//! | `route.route_grade` | Route Grade: road profile, cut and fill, masks; action Assist route | Pointwise (context input `height`) |
//!
//! Modules: [`geom`] (route centre lines, stations, segment grid), [`profile`] (Whittaker
//! smoother and grade limiter), [`grade`] (the node), [`assist`] (the least-cost path action).

pub mod assist;
pub mod geom;
pub mod grade;
pub mod profile;

use terrane_core::registry::Registry;

/// Number of nodes in this pack.
pub const NODE_COUNT: usize = 1;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(grade::RouteGrade);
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
        assert_eq!(ids, vec!["route.route_grade"]);
        assert_eq!(ids.len(), NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert_eq!(s.category, "route");
            assert_eq!(s.label, "Route Grade");
            assert!(!s.help.is_empty());
            for p in s.params {
                assert!(!p.help.is_empty(), "{} {} has no help", s.type_id, p.id);
            }
            assert_eq!(s.actions.len(), 1);
            assert_eq!(s.actions[0].label, "Assist route");
        }
    }

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }
}
