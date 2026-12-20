//! Node pack `path`: curves and the fields made from them (plan 3.3).
//!
//! Owner: N03 (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only. The distance kernel is
//! `terrane_core::ops::sdf` (segments in a uniform grid, 3 x 3 cell test).
//!
//! | type_id | Node | Locality |
//! |---|---|---|
//! | `path.path` | Path: curves drawn in the viewport | Vector |
//! | `path.path_resample` | Path Resample: even knot spacing | Vector |
//! | `path.path_offset` | Path Offset: parallel curves | Vector |
//! | `path.path_roughen` | Path Roughen: fractal detail or meander bends (HR11) | Vector |
//! | `path.region_mask` | Region Mask: closed curves to a mask | Pointwise |
//! | `path.distance_field` | Distance Field: metres to the nearest curve | Pointwise |
//! | `path.profile_sweep` | Profile Sweep: a cross-section swept along curves | Pointwise |
//! | `path.contour_surface` | Contour Surface: Laplace surface through contours (multigrid) | Global |
//! | `path.flatten_area` | Flatten Area: closed curves to a level with a bank | Pointwise |
//!
//! Knot values: `width` scales the sweep width and the offset (a factor, default 1),
//! `strength` scales the sweep height (a factor, default 1), `elevation` (metres, optional) sets
//! the sweep centre line, the contour elevations and the per-knot flatten level.

pub mod common;
pub mod contour;
pub mod distance_field;
pub mod flatten;
pub mod offset;
pub mod path;
pub mod region_mask;
pub mod resample;
pub mod roughen;
pub mod sweep;

use terrane_core::registry::Registry;

/// Number of nodes in this pack.
pub const NODE_COUNT: usize = 9;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(path::PathNode);
    r.add(resample::PathResample);
    r.add(offset::PathOffset);
    r.add(region_mask::RegionMask);
    r.add(distance_field::DistanceField);
    r.add(sweep::ProfileSweep);
    r.add(contour::ContourSurface);
    r.add(flatten::FlattenArea);
    r.add(roughen::PathRoughen);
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
        assert_eq!(ids.len(), NODE_COUNT);
        for id in [
            "path.path",
            "path.path_resample",
            "path.path_offset",
            "path.region_mask",
            "path.distance_field",
            "path.profile_sweep",
            "path.contour_surface",
            "path.flatten_area",
            "path.path_roughen",
        ] {
            assert!(ids.contains(&id), "{id}");
        }
        for n in r.iter() {
            let s = n.spec();
            assert_eq!(s.category, "path");
            assert!(!s.help.is_empty(), "{}", s.type_id);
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
