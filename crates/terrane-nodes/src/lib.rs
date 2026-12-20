//! terrane-nodes: calls the `register` function of every pack. Owner: I0 (registration list).

use terrane_core::registry::Registry;

/// Default display of data maps (plan 3.16, datamaps pack): the gradient or hue the viewport
/// shows a standard output with (`sediment`, `soil_flow`, `wear`, `snow_depth`, `flow_dir`, ...).
pub use terrane_pack_datamaps::display as data_display;

/// Registers every pack into `r`, and the trial and fixture nodes (E1b) with the feature
/// `trial-nodes`.
pub fn register_all(r: &mut Registry) {
    terrane_pack_basic::register(r);
    terrane_pack_landform::register(r);
    terrane_pack_path::register(r);
    terrane_pack_route::register(r);
    terrane_pack_paint::register(r);
    terrane_pack_surface::register(r);
    terrane_pack_rock::register(r);
    terrane_pack_compose::register(r);
    terrane_pack_import::register(r);
    terrane_pack_form3d::register(r);
    terrane_pack_erosion::register(r);
    terrane_pack_water::register(r);
    terrane_pack_aeolian::register(r);
    terrane_pack_ice::register(r);
    terrane_pack_life::register(r);
    terrane_pack_datamaps::register(r);
    terrane_pack_color::register(r);
    terrane_pack_weather::register(r);
    terrane_pack_carto::register(r);
    terrane_pack_render::register(r);
    #[cfg(feature = "trial-nodes")]
    terrane_pack_trial::register(r);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_all_fills_the_registry_without_problems() {
        let mut r = Registry::new();
        register_all(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        // The packs are stubs (no nodes) until their N packages land; with `trial-nodes` the
        // registry holds exactly the trial pack.
        #[cfg_attr(not(feature = "trial-nodes"), allow(unused_mut))]
        let mut trial_only = Registry::new();
        #[cfg(feature = "trial-nodes")]
        terrane_pack_trial::register(&mut trial_only);
        assert!(r.len() >= trial_only.len());
        for n in trial_only.iter() {
            let id = n.spec().type_id;
            assert!(r.get(id).is_some(), "missing {id}");
        }
    }

    #[test]
    fn register_all_is_deterministic() {
        let ids = || {
            let mut r = Registry::new();
            register_all(&mut r);
            r.iter()
                .map(|n| n.spec().type_id.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(), ids());
    }
}
