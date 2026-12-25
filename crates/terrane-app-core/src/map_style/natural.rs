//! The "Natural" map style (design part A). Lane NATURAL owns this file and replaces this first
//! recipe with the full chain (Relief Shade, Occlusion, grain) once its nodes land.
//!
//! This first recipe uses nodes that exist today: Palette Map in Natural mode colours the land
//! from height, slope and the water flow, and Water Tint colours the sea, the lakes and the
//! rivers by their depth.

use terrane_core::graph::NodeDoc;
use terrane_core::params::ParamValue;

use super::{StyleChain, StyleInputs};
use crate::import::palette_map_node;

/// Type id of the Water Tint node.
const WATER_TINT_TYPE: &str = "color.water_tint";

/// The Natural recipe.
pub fn natural(i: &StyleInputs) -> StyleChain {
    let mut c = StyleChain::new();
    let land = c.add(
        palette_map_node(),
        0,
        0,
        "Land colours from height, slope and water flow.",
    );
    c.wire_port(i.height.clone(), land, "value");
    c.wire_port(i.water.port("flow"), land, "flow");
    let mut tint = NodeDoc::new(WATER_TINT_TYPE);
    tint.params.set("sea", ParamValue::Enum("ocean".into()));
    let wet = c.add(
        tint,
        1,
        0,
        "The sea, lakes and rivers, darker where they are deep.",
    );
    c.wire(land, "color", wet, "color");
    c.wire_port(i.water.port("water_depth"), wet, "water_depth");
    c.wire_port(i.water.port("water_type"), wet, "water_type");
    c.set_out(wet, "color");
    c
}
