//! The "Old map" style (design part B). Lane STYLES owns this file and replaces this first
//! recipe with the full chain (paper, sepia land, ink coast and ripple lines) once Value Lines
//! lands.
//!
//! This first recipe uses nodes that exist today: Palette Map with the Sepia survey palette
//! colours the terrain by height in brown and paper tones.

use terrane_core::graph::NodeDoc;
use terrane_core::params::ParamValue;

use super::{StyleChain, StyleInputs};
use crate::import::PALETTE_MAP_TYPE;

/// The library palette of the first recipe.
const SEPIA_PALETTE: &str = "cur.sepia-survey";

/// The Old map recipe.
pub fn old_map(i: &StyleInputs) -> StyleChain {
    let mut c = StyleChain::new();
    let mut sepia = NodeDoc::new(PALETTE_MAP_TYPE);
    sepia
        .params
        .set("mode", ParamValue::Enum("gradient".into()));
    sepia.params.set(
        "palette",
        ParamValue::PaletteRef(Some(SEPIA_PALETTE.into())),
    );
    sepia.params.set("range", ParamValue::Enum("world".into()));
    let land = c.add(sepia, 0, 0, "Paper and sepia tones by height.");
    c.wire_port(i.height.clone(), land, "value");
    c.set_out(land, "color");
    c
}
