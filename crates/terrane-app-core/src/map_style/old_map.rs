//! The "Old map" style (design part B): an original old-map look. Parchment with soft blotches,
//! sepia land by height with a soft three-light relief shade, light water on the same paper,
//! ink coastline and ripple lines along the coast, ink rivers, faint paper fibre. Faint ink
//! contours are in the chain but hidden (turn on their layer in Color Layers).
//!
//! Sizes scale with the world: the noise periods are shares of the world width, the line
//! widths are pixels of a 1,024 px map (Value Lines), so every export size gives the same look.
//!
//! The helpers of this file ([`flat`], [`ramp`], [`noise`], [`layer`], [`edge_lines`]) are
//! also used by the Inverse grey recipe.

use terrane_core::graph::NodeDoc;
use terrane_core::params::{GradientStop, GradientValue, ParamValue, Params};

use super::{StyleChain, StyleInputs, srgb, srgb_value};
use terrane_core::ops::fmath;

use crate::generate::NOISE_TYPE;
use crate::import::PALETTE_MAP_TYPE;

/// Type id of Value Lines.
pub const VALUE_LINES_TYPE: &str = "carto.value_lines";
/// Type id of Color Layers.
pub const COLOR_LAYERS_TYPE: &str = "color.color_layers";
/// Type id of Relief Shade.
pub const RELIEF_SHADE_TYPE: &str = "render.relief_shade";
/// Type id of Band Select.
pub const BAND_SELECT_TYPE: &str = "basic.band_select";
/// Type id of Convert.
pub const CONVERT_TYPE: &str = "basic.convert";

/// Water Bodies' `flow` (0 .. 1) from which a river line is drawn at full strength; it fades in
/// from half of it. The `streams` of Water Bodies are drawn too, but they can be empty on a
/// small simulation, and the flow always shows the main valleys.
pub const RIVER_FLOW: f64 = 0.06;
/// The flow as a height in metres for Band Select: flow 1 is this many metres.
const FLOW_SPAN_M: f64 = 1000.0;

/// Parchment, light and dark (sRGB).
pub const PAPER: [[u8; 3]; 3] = [[244, 236, 214], [235, 223, 194], [221, 204, 168]];
/// Sepia land by height, from the coast to the top (sRGB). The land layer multiplies the
/// paper, so the low land stays close to the paper.
pub const SEPIA: [[u8; 3]; 4] = [
    [252, 240, 214],
    [232, 205, 160],
    [196, 160, 112],
    [150, 112, 74],
];
/// Ink (sRGB).
pub const INK: [u8; 3] = [64, 44, 28];
/// Warm brown of the relief shadows (sRGB).
pub const SHADOW: [u8; 3] = [96, 66, 40];
/// Tint multiplied into the paper over water (sRGB): a little cooler and lighter than land.
pub const WATER_TINT: [u8; 3] = [206, 216, 220];

/// Period of the paper blotches, as a share of the world width.
pub const PAPER_PERIOD: f64 = 0.12;
/// Period of the paper fibre, as a share of the world width.
pub const FIBRE_PERIOD: f64 = 0.002;

/// A Palette Map that gives one flat colour (a Gradient with two equal stops, Manual range).
pub fn flat(c: [u8; 3]) -> NodeDoc {
    ramp(&[(0.0, c), (1.0, c)], "manual")
}

/// A Palette Map in Gradient mode with `stops` (position, sRGB) and the range `range`
/// (`auto`, `world` or `manual`).
pub fn ramp(stops: &[(f32, [u8; 3])], range: &str) -> NodeDoc {
    let mut n = NodeDoc::new(PALETTE_MAP_TYPE);
    n.params.set("mode", ParamValue::Enum("gradient".into()));
    n.params.set(
        "colors",
        ParamValue::Gradient(GradientValue {
            stops: stops
                .iter()
                .map(|&(pos, c)| GradientStop {
                    pos,
                    color: srgb(c[0], c[1], c[2]),
                })
                .collect(),
        }),
    );
    n.params.set("range", ParamValue::Enum(range.into()));
    n
}

/// A Noise node (fBm) of period `period_m` metres with `octaves` and `roughness`.
pub fn noise(period_m: f64, octaves: i64, roughness: f64, seed: u64) -> NodeDoc {
    let mut n = NodeDoc::new(NOISE_TYPE);
    n.params.set("kind", ParamValue::Enum("fbm".into()));
    n.params
        .set("period", ParamValue::Float(period_m.max(10.0)));
    n.params.set("octaves", ParamValue::Int(octaves));
    n.params.set("roughness", ParamValue::Float(roughness));
    n.params.set("seed", ParamValue::Seed(seed));
    n
}

/// One Color Layers item: blend mode, opacity and visibility.
pub fn layer(blend: &str, opacity: f64, visible: bool) -> Params {
    let mut p = Params::new();
    p.set("blend", ParamValue::Enum(blend.into()));
    p.set("opacity", ParamValue::Float(opacity));
    p.set("visible", ParamValue::Bool(visible));
    p
}

/// A Color Layers node with the items `items` (bottom first).
pub fn color_layers(items: Vec<Params>) -> NodeDoc {
    let mut n = NodeDoc::new(COLOR_LAYERS_TYPE);
    n.params.set("layers", ParamValue::List(items));
    n
}

/// Value Lines, Source Mask edge: `side`, the first line at `first`, `count` lines `interval`
/// apart, `width` and `softness` (pixels of a 1,024 px map), `fade`. Without a Mask input the
/// shape is where Value is at or above `level`.
#[allow(clippy::too_many_arguments)]
pub fn edge_lines(
    side: &str,
    first: f64,
    interval: f64,
    count: i64,
    width: f64,
    softness: f64,
    fade: f64,
    level: f64,
) -> NodeDoc {
    let mut n = NodeDoc::new(VALUE_LINES_TYPE);
    n.params.set("source", ParamValue::Enum("mask_edge".into()));
    n.params.set("side", ParamValue::Enum(side.into()));
    n.params.set("first", ParamValue::Float(first));
    n.params.set("interval", ParamValue::Float(interval));
    n.params.set("count", ParamValue::Int(count));
    n.params.set("width", ParamValue::Float(width));
    n.params.set("softness", ParamValue::Float(softness));
    n.params.set("fade", ParamValue::Float(fade));
    n.params.set("edge_level", ParamValue::Float(level));
    n
}

/// Water type of Water Bodies between a stream (1) and a lake (2): at or above it is a lake
/// or the sea, so the coast lines follow the lakes and the sea but not the streams.
pub const STANDING_WATER_LEVEL: f64 = 1.5;

/// River lines from the flow of Water Bodies: Convert (the flow as a height, 1 is
/// 1,000 m) then Band Select from [`RIVER_FLOW`] up. Adds the two nodes at `column`, rows `row`
/// and `row + 1`; returns the index of the Band Select (output `mask`).
pub fn flow_rivers(c: &mut StyleChain, i: &StyleInputs, column: u32, row: u32) -> usize {
    flow_rivers_from(c, i, RIVER_FLOW, column, row)
}

/// [`flow_rivers`] with full strength from the flow `full` (0 .. 1) on: a larger value draws
/// only the larger rivers.
pub fn flow_rivers_from(
    c: &mut StyleChain,
    i: &StyleInputs,
    full: f64,
    column: u32,
    row: u32,
) -> usize {
    let conv = {
        let mut n = NodeDoc::new(CONVERT_TYPE);
        n.params.set("range", ParamValue::Enum("custom".into()));
        n.params.set("low", ParamValue::Float(0.0));
        n.params.set("high", ParamValue::Float(FLOW_SPAN_M));
        c.add(
            n,
            column,
            row,
            "The water flow as a height, to select the rivers.",
        )
    };
    c.wire_port(i.water.port("flow"), conv, "mask");
    let band = {
        let mut n = NodeDoc::new(BAND_SELECT_TYPE);
        n.params.set("by", ParamValue::Enum("height".into()));
        n.params.set("low", ParamValue::Float(full * FLOW_SPAN_M));
        n.params.set("high", ParamValue::Float(2.0 * FLOW_SPAN_M));
        n.params
            .set("falloff", ParamValue::Float(0.6 * full * FLOW_SPAN_M));
        c.add(n, column, row + 1, "The rivers: where much water flows.")
    };
    c.wire(conv, "height", band, "height");
    band
}

/// The Old map recipe.
pub fn old_map(i: &StyleInputs) -> StyleChain {
    let world_w = i.world.rect.size().x.max(i.world.rect.size().y);
    let (lo, hi) = i.world.height_range;
    let sea = i.world.sea_level as f64;
    let mut c = StyleChain::new();

    // Column 0: the paper.
    let paper_noise = c.add(
        noise(PAPER_PERIOD * world_w, 4, 0.5, 11),
        0,
        0,
        "Large soft blotches for the paper.",
    );
    let paper = c.add(
        ramp(
            &[(0.0, PAPER[2]), (0.45, PAPER[1]), (1.0, PAPER[0])],
            "auto",
        ),
        1,
        0,
        "Parchment colours from the blotches.",
    );
    c.wire(paper_noise, "height", paper, "value");
    let fibre_noise = c.add(
        noise(FIBRE_PERIOD * world_w, 3, 0.6, 12),
        0,
        1,
        "Fine grain for the paper fibre.",
    );
    let fibre = c.add(
        ramp(&[(0.0, [110, 110, 110]), (1.0, [150, 150, 150])], "auto"),
        1,
        1,
        "Grey fibre grain, multiplied into the map at the end.",
    );
    c.wire(fibre_noise, "height", fibre, "value");

    // Column 0..2, rows 2..3: the land.
    let sepia = {
        let mut n = ramp(
            &[
                (0.0, SEPIA[0]),
                (0.3, SEPIA[1]),
                (0.65, SEPIA[2]),
                (1.0, SEPIA[3]),
            ],
            "manual",
        );
        n.params.set("low", ParamValue::Float(sea));
        n.params
            .set("high", ParamValue::Float((hi as f64).max(sea + 1.0)));
        c.add(n, 0, 2, "Sepia tones by height, from the coast to the top.")
    };
    c.wire_port(i.height.clone(), sepia, "value");
    let shade = {
        let mut n = NodeDoc::new(RELIEF_SHADE_TYPE);
        n.params.set("light_azimuth", ParamValue::Angle(315.0));
        n.params.set("light_elevation", ParamValue::Float(45.0));
        n.params.set("lights", ParamValue::Enum("three".into()));
        n.params.set("exaggeration", ParamValue::Float(2.0));
        n.params.set("strength", ParamValue::Float(0.6));
        n.params.set("ambient", ParamValue::Float(0.35));
        n.params.set("highlight", ParamValue::Float(0.15));
        n.params
            .set("shadow_color", srgb_value(SHADOW[0], SHADOW[1], SHADOW[2]));
        c.add(n, 1, 2, "A soft relief shade with warm brown shadows.")
    };
    c.wire_port(i.height.clone(), shade, "height");
    c.wire(sepia, "color", shade, "color");
    let land = {
        let mut n = NodeDoc::new(BAND_SELECT_TYPE);
        n.params.set("by", ParamValue::Enum("height".into()));
        n.params.set("low", ParamValue::Float(sea));
        n.params.set(
            "high",
            ParamValue::Float((hi as f64).max(sea) + (hi - lo) as f64),
        );
        n.params.set("falloff", ParamValue::Float(0.0));
        c.add(n, 0, 3, "The land: the ground above sea level.")
    };
    c.wire_port(i.height.clone(), land, "height");

    // Column 0..1, rows 4..6: the lines.
    let coast = c.add(
        edge_lines("both", 0.0, 1.0, 1, 1.4, 0.0, 0.0, STANDING_WATER_LEVEL),
        0,
        4,
        "The ink coastline of the sea and the lakes.",
    );
    c.wire_port(i.water.port("water_type"), coast, "value");
    let ripples = c.add(
        edge_lines("inside", 2.4, 2.2, 4, 0.7, 0.0, 0.7, STANDING_WATER_LEVEL),
        1,
        4,
        "Ripple lines in the water along the coast, fainter further out.",
    );
    c.wire_port(i.water.port("water_type"), ripples, "value");
    let contours = {
        let mut n = NodeDoc::new(VALUE_LINES_TYPE);
        n.params.set("source", ParamValue::Enum("value".into()));
        n.params.set(
            "interval",
            ParamValue::Float(contour_interval(hi as f64 - sea)),
        );
        n.params.set("first", ParamValue::Float(sea));
        n.params.set("width", ParamValue::Float(0.5));
        c.add(
            n,
            0,
            5,
            "Contour lines on the land (hidden; show them in the layers).",
        )
    };
    c.wire_port(i.height.clone(), contours, "value");
    c.wire(land, "mask", contours, "mask");
    let ink = c.add(flat(INK), 1, 5, "The ink colour of the lines.");
    c.wire_port(i.height.clone(), ink, "value");
    let water_tint = c.add(flat(WATER_TINT), 1, 6, "The tint of the paper over water.");
    c.wire_port(i.height.clone(), water_tint, "value");
    let rivers = flow_rivers(&mut c, i, 0, 6);

    // Column 2: the layers, bottom first.
    // The base is the flat ink colour, made from the height, so that the viewport finds the
    // height this map belongs to (it follows the base); the paper covers it at once. Rivers lie
    // under the water layers, so the water hides them in the lakes and the sea.
    let items = vec![
        layer("normal", 1.0, true),    // 0 the paper (no mask: covers the base)
        layer("multiply", 1.0, true),  // 1 land on the paper
        layer("normal", 0.85, true),   // 2 streams
        layer("normal", 0.75, true),   // 3 rivers from the flow
        layer("normal", 1.0, true),    // 4 clean paper over the water
        layer("multiply", 0.5, true),  // 5 water tint
        layer("normal", 0.45, true),   // 6 ripples
        layer("normal", 0.22, false),  // 7 contours (hidden)
        layer("normal", 1.0, true),    // 8 coastline
        layer("multiply", 0.12, true), // 9 fibre (no mask)
    ];
    let fin = c.add(
        color_layers(items),
        2,
        0,
        "Puts the paper, the land, the water and the ink lines together.",
    );
    c.wire(ink, "color", fin, "base");
    c.wire_slot(paper, "color", fin, "layers", 0);
    c.wire_slot(shade, "color", fin, "layers", 1);
    c.wire_slot(land, "mask", fin, "layer_masks", 1);
    c.wire_slot(ink, "color", fin, "layers", 2);
    c.wire_port_slot(i.water.port("streams"), fin, "layer_masks", 2);
    c.wire_slot(ink, "color", fin, "layers", 3);
    c.wire_slot(rivers, "mask", fin, "layer_masks", 3);
    c.wire_slot(paper, "color", fin, "layers", 4);
    c.wire_port_slot(i.water.port("water"), fin, "layer_masks", 4);
    c.wire_slot(water_tint, "color", fin, "layers", 5);
    c.wire_port_slot(i.water.port("water"), fin, "layer_masks", 5);
    c.wire_slot(ink, "color", fin, "layers", 6);
    c.wire_slot(ripples, "lines", fin, "layer_masks", 6);
    c.wire_slot(ink, "color", fin, "layers", 7);
    c.wire_slot(contours, "lines", fin, "layer_masks", 7);
    c.wire_slot(ink, "color", fin, "layers", 8);
    c.wire_slot(coast, "lines", fin, "layer_masks", 8);
    c.wire_slot(fibre, "color", fin, "layers", 9);
    c.set_out(fin, "color");
    c
}

/// A round contour interval for a land of `span` metres: about 12 lines.
pub fn contour_interval(span: f64) -> f64 {
    let raw = (span / 12.0).max(1.0);
    let mag = fmath::powi64(10.0, fmath::log10_64(raw).floor() as i32);
    let n = raw / mag;
    let step = if n < 1.5 {
        1.0
    } else if n < 3.5 {
        2.0
    } else if n < 7.5 {
        5.0
    } else {
        10.0
    };
    step * mag
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::map_style::{StyleFrom, WaterPorts};
    use terrane_core::graph::{NodeId, PortRef};
    use terrane_core::world::WorldInfo;

    fn inputs() -> StyleInputs {
        StyleInputs {
            height: PortRef::new(NodeId(1), "height"),
            water: WaterPorts { node: NodeId(2) },
            world: WorldInfo::default(),
        }
    }

    fn visible(p: &Params) -> bool {
        p.get("visible") == Some(&ParamValue::Bool(true))
    }

    /// Ten layers: the paper first and the fibre last, both without a mask; only the contours
    /// are hidden; the rivers are under the water layers, the coastline over the ripples.
    #[test]
    fn layers_are_in_order_and_only_the_contours_are_hidden() {
        let c = old_map(&inputs());
        let fin = &c.nodes[c.out.0];
        assert_eq!(fin.type_id, COLOR_LAYERS_TYPE);
        let Some(ParamValue::List(items)) = fin.params.get("layers") else {
            panic!("no layers");
        };
        assert_eq!(items.len(), 10);
        let hidden: Vec<usize> = (0..10).filter(|&k| !visible(&items[k])).collect();
        assert_eq!(hidden, [7]);
        let mask_of = |slot: u32| {
            c.wires
                .iter()
                .find(|w| w.to == c.out.0 && w.input == "layer_masks" && w.slot == slot)
                .map(|w| w.from.clone())
        };
        assert_eq!(mask_of(0), None, "the paper has no mask");
        assert_eq!(mask_of(9), None, "the fibre has no mask");
        let Some(StyleFrom::Node(rivers, "mask")) = mask_of(3) else {
            panic!("layer 3 is not the rivers");
        };
        assert_eq!(c.nodes[rivers].type_id, BAND_SELECT_TYPE);
        let Some(StyleFrom::Node(coast, "lines")) = mask_of(8) else {
            panic!("layer 8 is not the coastline");
        };
        assert_eq!(
            c.nodes[coast].params.get("side"),
            Some(&ParamValue::Enum("both".into()))
        );
        let Some(StyleFrom::Node(rip, "lines")) = mask_of(6) else {
            panic!("layer 6 is not the ripples");
        };
        let rip = &c.nodes[rip].params;
        assert_eq!(rip.get("side"), Some(&ParamValue::Enum("inside".into())));
        assert_eq!(rip.get("count"), Some(&ParamValue::Int(4)));
        assert!(matches!(rip.get("fade"), Some(ParamValue::Float(f)) if *f > 0.0));
    }

    /// The sepia ramp runs from the sea level to the top of the world and gets darker upwards.
    #[test]
    fn sepia_runs_from_the_coast_to_the_top() {
        let i = inputs();
        let c = old_map(&i);
        let sepia = c
            .nodes
            .iter()
            .find(|n| n.params.get("low") == Some(&ParamValue::Float(i.world.sea_level as f64)))
            .unwrap();
        assert_eq!(
            sepia.params.get("high"),
            Some(&ParamValue::Float(i.world.height_range.1 as f64))
        );
        let lum = |c: [u8; 3]| c.iter().map(|&v| v as u32).sum::<u32>();
        assert!(SEPIA.windows(2).all(|w| lum(w[0]) > lum(w[1])));
        assert!(PAPER.windows(2).all(|w| lum(w[0]) > lum(w[1])));
        assert!(lum(INK) < lum(SHADOW));
    }

    #[test]
    fn contour_interval_is_round() {
        assert_eq!(contour_interval(1200.0), 100.0);
        assert_eq!(contour_interval(600.0), 50.0);
        assert_eq!(contour_interval(250.0), 20.0);
        assert_eq!(contour_interval(5.0), 1.0);
    }
}
