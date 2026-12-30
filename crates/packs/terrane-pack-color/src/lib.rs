//! Node pack `color`: Palette Map, Lookup Map, Color Layers, Photo Gradient, Water Tint,
//! Lava Tint (plan 3.17).
//!
//! Owner: N17 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Notes |
//! |---|---|---|---|
//! | `color.palette_map` | Palette Map | Halo (1 px in Natural mode) | value to colour through a 1024-entry table; Natural mode; action Make palette |
//! | `color.lookup_map` | Lookup Map | Pointwise | two maps pick from a 256 x 256 table (two gradients or an image) |
//! | `color.color_layers` | Color Layers | Pointwise, maskable | up to 16 colour layers with masks, opacity, blend modes, visible, solo |
//! | `color.photo_gradient` | Photo Gradient | Pointwise | photo or bitmap to gradient (k-means++ or lightness steps); actions Make palette, Make lookup |
//! | `color.water_tint` | Water Tint | Pointwise, maskable | Beer-Lambert water colour by depth, presets per water type, turbidity, shore band |
//! | `color.lava_tint` | Lava Tint | Pointwise, maskable | lava color by heat, dark crust with glowing cracks locked to the world |
//!
//! Colours are linear Rec.709 RGBA with straight alpha (plan 2.2). Auto value ranges read the
//! whole-world input through `ctx.coarse`, so every tile of a request uses the same range.

pub mod color_layers;
pub mod common;
pub mod image;
pub mod lava_tint;
pub mod lookup_map;
pub mod lut;
pub mod natural;
pub mod palette_map;
pub mod photo_gradient;
pub mod water_tint;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 6;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(palette_map::PaletteMap);
    r.add(lookup_map::LookupMap);
    r.add(color_layers::ColorLayers);
    r.add(photo_gradient::PhotoGradient);
    r.add(water_tint::WaterTint);
    r.add(lava_tint::LavaTint);
}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_core::params::{ParamKind, Params};
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }

    #[test]
    fn register_adds_every_node_with_docs() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert!(s.type_id.starts_with("color."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{}.{} has no help", s.type_id, p.id);
                if let ParamKind::LayerList { item, .. } = p.kind {
                    for i in item {
                        assert!(
                            !i.help.is_empty(),
                            "{}.{}.{} has no help",
                            s.type_id,
                            p.id,
                            i.id
                        );
                    }
                }
            }
            for a in s.actions {
                assert!(!a.help.is_empty(), "{}:{} has no help", s.type_id, a.id);
            }
            let _ = Params::defaults(s.params);
        }
    }

    /// The labels and type ids approved in docs/names.md.
    #[test]
    fn names_match_the_approved_list() {
        let mut r = Registry::new();
        register(&mut r);
        let got: Vec<(&str, &str)> = r
            .iter()
            .map(|n| (n.spec().label, n.spec().type_id))
            .collect();
        for want in [
            ("Palette Map", "color.palette_map"),
            ("Lookup Map", "color.lookup_map"),
            ("Color Layers", "color.color_layers"),
            ("Photo Gradient", "color.photo_gradient"),
            ("Water Tint", "color.water_tint"),
            ("Lava Tint", "color.lava_tint"),
        ] {
            assert!(got.contains(&want), "{want:?}");
        }
    }
}
