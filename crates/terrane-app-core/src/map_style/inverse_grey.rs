//! The "Inverse grey" style (design part C). Lane STYLES owns this file and replaces this first
//! recipe with the full chain (stone mottle, water clouds, coast stroke) once Value Lines
//! lands.
//!
//! This first recipe uses nodes that exist today: Palette Map turns the height into grey, light
//! below the sea level and dark above it (the medians of the reference, sRGB 210 and 49). It
//! reads the height, so the viewport drapes it on the terrain.

use terrane_core::graph::NodeDoc;
use terrane_core::params::{GradientStop, GradientValue, ParamValue};

use super::{StyleChain, StyleInputs, srgb};
use crate::import::PALETTE_MAP_TYPE;

/// Grey of the land, sRGB (median of the reference's land).
pub const LAND_GREY: u8 = 49;
/// Grey of the water, sRGB (median of the reference's water).
pub const WATER_GREY: u8 = 210;

/// Half the height step from water grey to land grey at the sea level, metres.
const SHORE_M: f64 = 0.5;

/// The Inverse grey recipe.
pub fn inverse_grey(i: &StyleInputs) -> StyleChain {
    let mut c = StyleChain::new();
    let stop = |pos: f32, grey: u8| GradientStop {
        pos,
        color: srgb(grey, grey, grey),
    };
    let mut greys = NodeDoc::new(PALETTE_MAP_TYPE);
    greys
        .params
        .set("mode", ParamValue::Enum("gradient".into()));
    greys.params.set(
        "colors",
        ParamValue::Gradient(GradientValue {
            stops: vec![stop(0.0, WATER_GREY), stop(1.0, LAND_GREY)],
        }),
    );
    greys.params.set("range", ParamValue::Enum("manual".into()));
    let sea = f64::from(i.world.sea_level);
    greys.params.set("low", ParamValue::Float(sea - SHORE_M));
    greys.params.set("high", ParamValue::Float(sea + SHORE_M));
    let grey = c.add(greys, 0, 0, "Dark grey land and light grey water.");
    c.wire_port(i.height.clone(), grey, "value");
    c.set_out(grey, "color");
    c
}
