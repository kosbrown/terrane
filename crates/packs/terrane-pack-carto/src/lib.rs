//! Node pack `carto` (N19, plan 3.19): cartography.
//!
//! | Type id | Label | Locality | Ports (in -> out) |
//! |---|---|---|---|
//! | `carto.map_sheet` | Map Sheet | Halo (1 px) + context `height` | `height`, `tint` (opt), `water` (opt) -> `color` |
//! | `carto.value_lines` | Value Lines | Halo (1 px on `value`; the reach of the lines on `mask`) | `value` (opt), `mask` (variadic) -> `lines` |
//!
//! Map Sheet has five styles (Topographic, Hypsometric, Ink, Nautical, Blueprint), a
//! multi-direction hillshade, tile-safe raster contours, height labels on index contours,
//! water and sea, grid, scale bar and north arrow, and the action "Export SVG" (marching
//! squares, stitched, simplified; [`contour`], [`svg`]). User docs: `docs/nodes/carto.md`.
//!
//! Owner: N19 (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only.

pub mod contour;
pub mod glyphs;
pub mod map_sheet;
pub mod render;
pub mod sheet;
pub mod style;
pub mod svg;
pub mod value_lines;

use terrane_core::registry::Registry;

/// Number of nodes in this pack.
pub const NODE_COUNT: usize = 2;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(map_sheet::MapSheet);
    r.add(value_lines::ValueLines);
}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        let report = check_pack(register, Tier::from_env());
        for n in &report.nodes {
            for r in &n.results {
                println!(
                    "{} rule {}: {:?} {:?}",
                    n.type_id,
                    r.rule.number(),
                    r.outcome,
                    r.notes
                );
            }
            for a in &n.accuracy {
                println!(
                    "{} accuracy (3b): port {} context {} rel rms {:.5} rel max {:.5}",
                    n.type_id, a.port, a.context_res, a.rel_rms, a.rel_max
                );
            }
        }
        report.assert_ok();
    }

    #[test]
    fn registers_with_help_and_the_approved_names() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        let s = r
            .spec("carto.map_sheet")
            .map(|s| (s.label, s.help, s.params, s.actions));
        let Some((label, help, params, actions)) = s else {
            panic!("carto.map_sheet is not registered");
        };
        assert_eq!(label, "Map Sheet");
        assert!(!help.is_empty());
        for p in params {
            assert!(!p.help.is_empty(), "{}", p.id);
        }
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].label, "Export SVG");
        let styles: Vec<&str> = crate::style::STYLE_OPTIONS.iter().map(|o| o.1).collect();
        assert_eq!(
            styles,
            ["Topographic", "Hypsometric", "Ink", "Nautical", "Blueprint"]
        );
        let vl = r.spec("carto.value_lines");
        let Some(vl) = vl else {
            panic!("carto.value_lines is not registered");
        };
        assert_eq!(vl.label, "Value Lines");
        assert!(!vl.help.is_empty());
        for p in vl.params {
            assert!(!p.help.is_empty(), "{}", p.id);
        }
    }
}
