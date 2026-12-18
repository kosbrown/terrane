//! terrane-nodes: calls the `register` function of every pack. Owner: I0 (registration list).

/// Registers all packs. Stub until the node `Registry` exists (E0b).
pub fn register_all() {
    terrane_pack_basic::register();
    terrane_pack_landform::register();
    terrane_pack_path::register();
    terrane_pack_route::register();
    terrane_pack_paint::register();
    terrane_pack_surface::register();
    terrane_pack_rock::register();
    terrane_pack_compose::register();
    terrane_pack_import::register();
    terrane_pack_form3d::register();
    terrane_pack_erosion::register();
    terrane_pack_water::register();
    terrane_pack_aeolian::register();
    terrane_pack_ice::register();
    terrane_pack_life::register();
    terrane_pack_datamaps::register();
    terrane_pack_color::register();
    terrane_pack_weather::register();
    terrane_pack_carto::register();
    terrane_pack_render::register();
    // The trial pack already takes the E0b registry (E1b); the stub list keeps its shape.
    #[cfg(feature = "trial-nodes")]
    terrane_pack_trial::register(&mut terrane_core::registry::Registry::new());
}

#[cfg(test)]
mod tests {
    #[test]
    fn register_all_runs() {
        super::register_all();
    }
}
