//! Node pack `paint`: masks and heights painted in the viewport (plan 3.5).
//!
//! Owner: N05 (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only. Both nodes read their
//! strokes from a paint resource (`ParamKind::Paint`): the core stroke model
//! `terrane_core::paint` (analytic strokes over an optional sparse bake, decision 11).
//!
//! | type_id | Node | Locality |
//! |---|---|---|
//! | `paint.paint_mask` | Paint Mask: a painted mask (tag `paint-mask`, action "Flatten strokes") | Pointwise |
//! | `paint.sketch_height` | Sketch Height: Raise, Ridge, Carve and Flatten strokes on a height | Pointwise |
//!
//! The engine puts the revision of every paint resource a node names into its cache key
//! (`eval::engine`), so a changed stroke list re-evaluates the node.

pub mod common;
pub mod paint_mask;
pub mod sketch_height;

use terrane_core::registry::Registry;

/// Number of nodes in this pack.
pub const NODE_COUNT: usize = 2;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(paint_mask::PaintMask);
    r.add(sketch_height::SketchHeight);
}

#[cfg(test)]
pub(crate) mod testutil;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{NODE_COUNT, register};
    use crate::testutil::{FixedMask, FixedSketch};
    use std::sync::Arc;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::{Checker, check_pack};

    #[test]
    fn register_adds_every_node_with_help() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        let ids: Vec<&str> = r.iter().map(|n| n.spec().type_id).collect();
        assert_eq!(ids, ["paint.paint_mask", "paint.sketch_height"]);
        assert_eq!(ids.len(), NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert_eq!(s.category, "paint");
            assert!(!s.help.is_empty(), "{}", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{} {} has no help", s.type_id, p.id);
            }
            for a in s.actions {
                assert!(!a.help.is_empty(), "{} {}", s.type_id, a.id);
            }
        }
        assert_eq!(
            r.by_tag("paint-mask")
                .map(|n| n.spec().type_id)
                .collect::<Vec<_>>(),
            ["paint.paint_mask"]
        );
        let labels: Vec<&str> = r.iter().map(|n| n.spec().label).collect();
        assert_eq!(labels, ["Paint Mask", "Sketch Height"]);
    }

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    /// The harness never fills paint parameters, so this run sees empty layers; the runs below
    /// repeat it with a fixed stroke layer.
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }

    /// The conformance rules on the same code with a layer of every stroke op, a bake and
    /// random settings (feather, invert / profile, naturalize, detail size, seed).
    #[test]
    fn conformance_with_strokes_paint_mask() {
        let r = Checker::new(Arc::new(FixedMask::new()))
            .tier(Tier::from_env())
            .run();
        println!("{}", r.summary());
        assert!(r.is_ok(), "{}", r.summary());
    }

    #[test]
    fn conformance_with_strokes_sketch_height() {
        let r = Checker::new(Arc::new(FixedSketch::new()))
            .tier(Tier::from_env())
            .run();
        println!("{}", r.summary());
        assert!(r.is_ok(), "{}", r.summary());
    }
}
