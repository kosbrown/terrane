//! Node pack `datamaps` (N16, plan 3.16): data maps measured from a height field.
//!
//! | Type id | Label | Locality | Outputs |
//! |---|---|---|---|
//! | `datamaps.slope` | Slope | Halo (blur + 1 px) | `mask`, `slope` (degrees) |
//! | `datamaps.curvature` | Curvature | Halo (blur of the largest scale + 1 px) | `mask`, `curvature` (1/m) |
//! | `datamaps.occlusion` | Occlusion | Halo (<= 256 px) + context field (far field) | `mask` |
//! | `datamaps.sun_shadow` | Sun Shadow | Halo (<= 256 px) + context field (far field) | `mask` (lit), `light` |
//! | `datamaps.sun_exposure` | Sun Exposure | Halo (<= 256 px) + context field (far field) | `mask`, `hours` |
//! | `datamaps.soil_cover` | Soil Cover | Halo (blur + 1 px) | `mask` |
//! | `datamaps.direction_hue` | Direction Hue | Halo (1 px for a height) | `color` |
//! | `datamaps.coastal_fetch` | Coastal Fetch | Halo (<= 256 px) + context field (far field) | `fetch` (metres), `exposure` |
//! | `datamaps.landform_classes` | Landform Classes | Halo (search radius) | `class` (1..10), `masks` |
//! | `datamaps.terrain_metrics` | Terrain Metrics | Halo (radius) | `metric` |
//! | `datamaps.drainage_metrics` | Drainage Metrics | Global (+ 1 px halo) | `wetness`, `valley_width` (metres) |
//! | `datamaps.map_clusters` | Map Clusters | Global | `class` (1..k), `masks` |
//! | `datamaps.feature_select` | Feature Select | Halo (3 x the largest scale + 1 px) | `mask` |
//!
//! [`display`] holds the default display gradients of the standard outputs. User docs:
//! `docs/nodes/datamaps.md`.
//!
//! Owner: N16 (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only.

pub mod coastal_fetch;
pub mod common;
pub mod curvature;
pub mod direction_hue;
pub mod display;
pub mod drainage_metrics;
pub mod feature_select;
pub mod landform_classes;
pub mod map_clusters;
pub mod occlusion;
pub mod slope;
pub mod soil_cover;
pub mod sun_exposure;
pub mod sun_shadow;
pub mod terrain_metrics;

use terrane_core::registry::Registry;

/// Number of nodes in this pack.
pub const NODE_COUNT: usize = 13;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(slope::Slope);
    r.add(curvature::Curvature);
    r.add(occlusion::Occlusion);
    r.add(sun_shadow::SunShadow);
    r.add(sun_exposure::SunExposure);
    r.add(soil_cover::SoilCover);
    r.add(direction_hue::DirectionHue);
    r.add(coastal_fetch::CoastalFetch);
    r.add(landform_classes::LandformClasses);
    r.add(terrain_metrics::TerrainMetrics);
    r.add(drainage_metrics::DrainageMetrics);
    r.add(map_clusters::MapClusters);
    r.add(feature_select::FeatureSelect);
}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_core::params::ParamKind;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        let report = check_pack(register, Tier::from_env());
        for n in &report.nodes {
            for a in &n.accuracy {
                println!(
                    "{} accuracy (3b vs full resolution): port {} context {} rel rms {:.5} rel max {:.5}",
                    n.type_id, a.port, a.context_res, a.rel_rms, a.rel_max
                );
            }
        }
        report.assert_ok();
    }

    #[test]
    fn registers_every_node_with_help() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        let specs: Vec<_> = r.iter().collect();
        assert_eq!(specs.len(), super::NODE_COUNT);
        for s in specs {
            let s = s.spec();
            assert!(s.type_id.starts_with("datamaps."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{}", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{}.{}", s.type_id, p.id);
                if let ParamKind::Float { min, max, .. } = p.kind {
                    assert!(min < max);
                }
            }
            for a in s.actions {
                assert!(!a.help.is_empty());
            }
        }
    }

    #[test]
    fn labels_match_the_approved_names() {
        let mut r = Registry::new();
        register(&mut r);
        let want = [
            ("datamaps.slope", "Slope"),
            ("datamaps.curvature", "Curvature"),
            ("datamaps.occlusion", "Occlusion"),
            ("datamaps.sun_shadow", "Sun Shadow"),
            ("datamaps.sun_exposure", "Sun Exposure"),
            ("datamaps.soil_cover", "Soil Cover"),
            ("datamaps.direction_hue", "Direction Hue"),
            ("datamaps.coastal_fetch", "Coastal Fetch"),
            ("datamaps.landform_classes", "Landform Classes"),
            ("datamaps.terrain_metrics", "Terrain Metrics"),
            ("datamaps.drainage_metrics", "Drainage Metrics"),
            ("datamaps.map_clusters", "Map Clusters"),
            ("datamaps.feature_select", "Feature Select"),
        ];
        for (id, label) in want {
            assert_eq!(r.spec(id).map(|s| s.label), Some(label), "{id}");
        }
        let sun = r.spec("datamaps.sun_shadow").map(|s| s.actions[0].label);
        assert_eq!(sun, Some("Use viewport sun"));
    }
}
