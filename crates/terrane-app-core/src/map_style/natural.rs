//! The "Natural" map style (design part A): green and olive land with a strong relief shade
//! from the north-east, small clumps of trees, patches of dry ground, pink-brown rock on steep
//! high ground, a very dark blue sea that is lighter over the shelf, bright lakes and quiet
//! blue-green rivers.
//!
//! Chain (each step reads the one before):
//!
//! 1. Palette Map, Natural mode, palette Natural map land: land colours from height, slope and
//!    the water flow.
//! 2. Color Layers over the land colours: patches of dry ground (fBm through Band Select),
//!    tree clumps (cellular dots, more where a large fBm is high, none on steep slopes) and a
//!    fine grey fBm in Soft Light for the grain.
//! 3. Relief Shade with the Occlusion of the height: the strong relief shade, valleys darker.
//! 4. Color Layers: one dark blue under the sea (Water Bodies `sea`), so the sea floor is
//!    not shaded and has no land colour. The blue is darker in a band along the coast (Value
//!    Lines, Mask edge on the sea side), so the shelf further out is the lightest sea.
//! 5. Water Tint, presets Night Sea, Bright Lake and Clear: the depth-graded sea, the lakes
//!    and the rivers in one pass.
//! 6. Color Layers: large soft dark patches on the open sea only (a large noise times a Band
//!    Select on the water depth), as in the far sea of the reference.
//! 7. Color Layers: the rivers (Water Bodies `streams`) as blue-green lines, and the lakes in
//!    one blue with a thin bright edge along the shore (Value Lines, Mask edge inside).
//!
//! The larger rivers from the water flow (Convert and Band Select, as in Old map) go on in
//! step 4, before the sea, so the sea hides their ends.
//!
//! The numbers come from the analysis of the owner's first reference picture
//! (`docs/dev/map-styles/reference-analysis.md`, section 1) and were tuned on the demo
//! project `assets/examples/map-styles/archipelago.terrane` with
//! `tools/map-styles/map_stats.py`. Sizes are shares of the world width, so every world and
//! every export size gives the same look.

use terrane_core::graph::NodeDoc;
use terrane_core::params::{ParamValue, Params};
use terrane_core::world::WorldInfo;

use super::old_map::{
    BAND_SELECT_TYPE, RELIEF_SHADE_TYPE, color_layers, edge_lines, flat, flow_rivers_from, layer,
    noise, ramp,
};
use super::{StyleChain, StyleInputs};
use crate::import::palette_map_node;

/// Type id of the Water Tint node.
pub const WATER_TINT_TYPE: &str = "color.water_tint";
/// Type id of the Occlusion node.
pub const OCCLUSION_TYPE: &str = "datamaps.occlusion";
/// Type id of the Field Math node.
pub const FIELD_MATH_TYPE: &str = "basic.field_math";
/// The curated palette of the land colours.
pub const LAND_PALETTE: &str = "cur.natural-map-land";

/// Compass direction of the light, degrees (reference: lit faces north-east, best 50).
pub const LIGHT_FROM_DEG: f64 = 50.0;
/// Height of the light above the horizon, degrees.
pub const LIGHT_ELEVATION_DEG: f64 = 42.0;
/// Slope exaggeration of the shade only.
pub const SHADE_EXAGGERATION: f64 = 0.85;
/// Strength of the relief shade (reference: shadow faces reach L* 7 to 13).
pub const SHADE_STRENGTH: f64 = 0.97;
/// Light of the faces turned away from the light: near black, as in the reference.
pub const SHADE_AMBIENT: f64 = 0.035;
/// How much lit faces get lighter (the bright yellow-green faces of the reference).
pub const SHADE_HIGHLIGHT: f64 = 1.0;
/// How much the occlusion darkens the valley floors.
pub const OCCLUSION_STRENGTH: f64 = 0.1;
/// Occlusion radius as a share of the world width.
pub const OCCLUSION_RADIUS_SHARE: f64 = 0.0244;

/// Rock on slopes above this angle, degrees (the scree and the dark woods follow it, 14 and
/// 10 degrees lower: at 52 the gullies of eroded hills became rock with dark outlines).
pub const ROCK_SLOPE_DEG: f64 = 53.0;
/// Softness of the land classes: soft steps from grass to woods, scree and rock.
pub const LAND_SOFTNESS: f64 = 0.55;
/// Plants up to this share of the height range.
pub const TREE_LINE: f64 = 0.85;
/// The sand ends this share of the height range below the sea level.
pub const BEACH_BELOW_SEA: f64 = 0.01;

/// Period of the dry ground patches, share of the world width.
pub const DRY_PERIOD_SHARE: f64 = 0.0305;
/// Dry ground where the patch noise (0 ... 1) is above this value.
pub const DRY_THRESHOLD: f64 = 0.6;
/// Dry ground colour, sRGB, and its opacity.
pub const DRY_COLOR: [u8; 3] = [190, 174, 122];
/// Opacity of the dry ground.
pub const DRY_OPACITY: f64 = 0.45;

/// Size of one tree cell, share of the world width (about 4 px at 2,000 px: the reference
/// has a fine texture of small tree bumps, not dots that one can count).
pub const TREE_CELL_SHARE: f64 = 0.0022;
/// Period of the woods (where the tree clumps are dense), share of the world width.
pub const WOOD_PERIOD_SHARE: f64 = 0.015;
/// Weight of the woods noise against the cell distance.
pub const WOOD_WEIGHT: f64 = 2.4;
/// A tree where `cell distance - weight * woods` is below this value.
pub const TREE_THRESHOLD: f64 = -0.9;
/// No trees on slopes steeper than this, degrees.
pub const TREE_MAX_SLOPE_DEG: f64 = 30.0;
/// Tree colour, sRGB, and its opacity.
pub const TREE_COLOR: [u8; 3] = [41, 56, 18];
/// Opacity of the trees.
pub const TREE_OPACITY: f64 = 0.8;
/// Largest tree, as a cell distance (the cells are about 1 across): trees in dense woods are
/// separate bumps with dark gaps between them, as in the reference.
pub const TREE_MAX_SIZE: f64 = 0.45;
/// The crown of a tree is lighter than its dark edge: the part of the tree dot this much
/// further inside (in the cell distance), so each tree reads as a small lit bump as in the
/// reference, not as a dark speck.
pub const CROWN_INSET: f64 = 0.15;
/// Crown colour, sRGB.
pub const CROWN_COLOR: [u8; 3] = [125, 140, 50];
/// Opacity of the crowns.
pub const CROWN_OPACITY: f64 = 0.85;

/// Period of the fine grain, share of the world width (about 3 px at 2,000 px).
pub const GRAIN_PERIOD_SHARE: f64 = 0.00146;
/// Opacity of the grain (Soft Light).
pub const GRAIN_OPACITY: f64 = 0.6;
/// Greys of the grain ramp, sRGB, around the neutral grey of Soft Light.
pub const GRAIN_GREYS: [u8; 2] = [137, 225];

/// Colour of the sea floor, sRGB: the water makes it darker where it is deep.
pub const SEA_FLOOR: [u8; 3] = [1, 40, 76];
/// Water Tint clarity (1 / 1.4: the sea reaches its deep colour a little sooner than the
/// preset alone).
pub const SEA_CLARITY: f64 = 0.714;
/// River colour, sRGB (reference rivers), and its opacity.
pub const RIVER_COLOR: [u8; 3] = [82, 119, 120];
/// Opacity of the rivers.
pub const RIVER_OPACITY: f64 = 0.8;
/// Water flow (0 .. 1) of the larger rivers drawn from the flow at full strength: higher than
/// in Old map, as the reference shows only a few long rivers.
pub const RIVER_FLOW_FULL: f64 = 0.2;
/// Colour of the open water of the lakes, sRGB (reference lakes: about (18, 98, 150) away
/// from the shore, with a thin bright edge).
pub const LAKE_COLOR: [u8; 3] = [18, 98, 150];
/// Colour of the bright edge of the lakes, sRGB (the deep colour of Bright Lake).
pub const LAKE_EDGE: [u8; 3] = [42, 146, 232];
/// Width of the bright edge of the lakes, px of a 1,024 px map (about 3 px at 2,000 px).
pub const LAKE_EDGE_PX: f64 = 1.5;
/// Width of the dark edge of the sea along the coast, px of a 1,024 px map (about 24 px at
/// 2,000 px). The reference sea is darker in the first 16 px off the coast than over the
/// shelf further out (L* 9.3 against 11.4).
pub const COAST_DARK_PX: f64 = 12.0;
/// Opacity of the dark edge of the sea at the coast (it fades to 0 at [`COAST_DARK_PX`]).
pub const COAST_DARK_OPACITY: f64 = 0.6;
/// Colour of the dark edge of the sea: the deep colour of Water Tint's Night Sea, sRGB.
pub const COAST_DARK: [u8; 3] = [0, 14, 42];
/// Period of the dark patches of the open sea, share of the world width (the reference sea
/// has patches some hundreds of px wide at 2,000 px: autocorrelation 0.42 at 256 px, and its
/// open sea is darker than the sea floor alone gives on a shallow world).
pub const SEA_PATCH_PERIOD_SHARE: f64 = 0.25;
/// Dark patches where their noise (0 ... 1) is above this value.
pub const SEA_PATCH_THRESHOLD: f64 = 0.4;
/// Opacity of the dark patches of the sea (in the colour of [`COAST_DARK`]).
pub const SEA_PATCH_OPACITY: f64 = 0.6;
/// The patches start at this water depth, as a share of the depth from the sea level to the
/// bottom of the height range, and are at full strength [`SEA_PATCH_FALLOFF`] deeper: so the
/// shelf keeps its light blue and only the open sea gets dark patches.
pub const SEA_PATCH_DEPTH: f64 = 0.3;
/// Depth over which the patches fade in, the same share.
pub const SEA_PATCH_FALLOFF: f64 = 0.06;

/// Seeds of the noises.
const DRY_SEED: u64 = 7;
const TREE_SEED: u64 = 13;
const WOOD_SEED: u64 = 17;
const GRAIN_SEED: u64 = 3;
const SEA_PATCH_SEED: u64 = 29;

/// The Natural recipe.
pub fn natural(i: &StyleInputs) -> StyleChain {
    let width = i.world.rect.size().x;
    let mut c = StyleChain::new();
    let land = c.add(
        land_colours(beach_share(&i.world)),
        0,
        0,
        "Land colours from height, slope and water flow: olive lowland, green valleys, rock on steep high ground.",
    );
    c.wire_port(i.height.clone(), land, "value");
    c.wire_port(i.water.port("flow"), land, "flow");

    // Dry ground patches.
    let dry_noise = c.add(
        unit_noise(noise(DRY_PERIOD_SHARE * width, 5, 0.5, DRY_SEED)),
        0,
        1,
        "Noise for the patches of dry ground.",
    );
    let dry_area = c.add(
        band(DRY_THRESHOLD, 50.0, 0.12),
        1,
        1,
        "Patches of dry ground.",
    );
    c.wire(dry_noise, "height", dry_area, "height");
    let dry = c.add(flat(DRY_COLOR), 1, 2, "The colour of dry ground.");
    c.wire_port(i.height.clone(), dry, "value");

    // Tree clumps: dots of a cellular noise, larger and denser where the woods noise is high.
    let cells = c.add(
        tree_cells(TREE_CELL_SHARE * width),
        0,
        3,
        "Cells, one tree in each.",
    );
    let mut wood_noise = unit_noise(noise(WOOD_PERIOD_SHARE * width, 4, 0.5, WOOD_SEED));
    wood_noise
        .params
        .set("amplitude", ParamValue::Float(WOOD_WEIGHT));
    let woods = c.add(wood_noise, 0, 4, "Where the woods are dense.");
    let clumps = c.add(
        field_math("subtract"),
        1,
        3,
        "Trees grow larger and closer in the woods.",
    );
    c.wire(cells, "height", clumps, "a");
    c.wire(woods, "height", clumps, "b");
    // The same cells lowered so that they reach the tree threshold at the largest tree size:
    // the max of the two keeps each tree a separate dot, also in dense woods.
    let mut capped_cells = tree_cells(TREE_CELL_SHARE * width);
    capped_cells
        .params
        .set("base", ParamValue::Float(TREE_THRESHOLD - TREE_MAX_SIZE));
    let cap_cells = c.add(capped_cells, 0, 6, "The cells, for the largest tree size.");
    let capped = c.add(
        field_math("max"),
        1,
        6,
        "Even in dense woods each tree stays a separate dot.",
    );
    c.wire(clumps, "height", capped, "a");
    c.wire(cap_cells, "height", capped, "b");
    let steep = c.add(steep_slopes(), 1, 4, "Steep slopes, where no trees grow.");
    c.wire_port(i.height.clone(), steep, "height");
    let no_steep = c.add(field_math("add"), 2, 3, "No trees on steep slopes.");
    c.wire(capped, "height", no_steep, "a");
    c.wire(steep, "mask", no_steep, "b");
    let trees = c.add(
        band(-10.0, TREE_THRESHOLD, 0.04),
        3,
        3,
        "Small clumps of trees.",
    );
    c.wire(no_steep, "height", trees, "height");
    let tree_colour = c.add(flat(TREE_COLOR), 3, 4, "The colour of the trees.");
    c.wire_port(i.height.clone(), tree_colour, "value");
    let crowns = c.add(
        band(-10.0, TREE_THRESHOLD - CROWN_INSET, 0.04),
        2,
        4,
        "The lit crowns of the trees, inside their dark edges.",
    );
    c.wire(no_steep, "height", crowns, "height");
    let crown_colour = c.add(flat(CROWN_COLOR), 2, 5, "The colour of the tree crowns.");
    c.wire_port(i.height.clone(), crown_colour, "value");

    // Fine grain.
    let grain_noise = c.add(
        unit_noise(noise(GRAIN_PERIOD_SHARE * width, 3, 0.5, GRAIN_SEED)),
        0,
        5,
        "Fine noise for the grain of bushes and grass.",
    );
    let grain = c.add(
        unit_range(ramp(
            &[(0.0, grey(GRAIN_GREYS[0])), (1.0, grey(GRAIN_GREYS[1]))],
            "manual",
        )),
        1,
        5,
        "The noise as a grey near the middle, so it only adds grain.",
    );
    c.wire(grain_noise, "height", grain, "value");

    let speckled = c.add(
        color_layers(vec![
            layer("normal", DRY_OPACITY, true),
            layer("normal", TREE_OPACITY, true),
            layer("normal", CROWN_OPACITY, true),
            layer("soft_light", GRAIN_OPACITY, true),
        ]),
        4,
        0,
        "Lays dry ground, trees with lit crowns and grain over the land colours.",
    );
    c.wire(land, "color", speckled, "base");
    c.wire_slot(dry, "color", speckled, "layers", 0);
    c.wire_slot(dry_area, "mask", speckled, "layer_masks", 0);
    c.wire_slot(tree_colour, "color", speckled, "layers", 1);
    c.wire_slot(trees, "mask", speckled, "layer_masks", 1);
    c.wire_slot(crown_colour, "color", speckled, "layers", 2);
    c.wire_slot(crowns, "mask", speckled, "layer_masks", 2);
    c.wire_slot(grain, "color", speckled, "layers", 3);

    let occlusion = c.add(
        occlusion_node(OCCLUSION_RADIUS_SHARE * width),
        4,
        1,
        "Valley floors and hollows see less of the sky.",
    );
    c.wire_port(i.height.clone(), occlusion, "height");
    let shade = c.add(
        relief_shade(),
        5,
        0,
        "Strong relief shade with the light from the north-east.",
    );
    c.wire_port(i.height.clone(), shade, "height");
    c.wire(speckled, "color", shade, "color");
    c.wire(occlusion, "mask", shade, "occlusion");

    let floor = c.add(flat(SEA_FLOOR), 5, 1, "One dark blue for the sea floor.");
    c.wire_port(i.height.clone(), floor, "value");
    // The sea is darker along the coast than over the shelf. The dark edge goes on the floor
    // colour before the Sea floor layer, so it stays off the land; the Water Tint mixes to
    // the same colour, so darker floor here gives the same result as a darker sea after it.
    let coast_edge = c.add(
        edge_lines(
            "inside",
            0.0,
            1.0,
            1,
            COAST_DARK_PX,
            COAST_DARK_PX,
            0.0,
            0.5,
        ),
        5,
        2,
        "A band along the coast on the sea side, dark at the coast and fading out.",
    );
    c.wire_port(i.water.port("sea"), coast_edge, "mask");
    let coast_dark = c.add(
        flat(COAST_DARK),
        5,
        3,
        "The dark blue of the sea at the coast.",
    );
    c.wire_port(i.height.clone(), coast_dark, "value");
    let dark_floor = c.add(
        color_layers(vec![layer("normal", COAST_DARK_OPACITY, true)]),
        6,
        1,
        "Makes the sea floor darker near the coast.",
    );
    c.wire(floor, "color", dark_floor, "base");
    c.wire_slot(coast_dark, "color", dark_floor, "layers", 0);
    c.wire_slot(coast_edge, "lines", dark_floor, "layer_masks", 0);
    // The larger rivers from the water flow go on before the sea, so the sea covers their
    // ends; the lakes cover them later.
    let river = c.add(flat(RIVER_COLOR), 5, 4, "The colour of the rivers.");
    c.wire_port(i.height.clone(), river, "value");
    let flow_lines = flow_rivers_from(&mut c, i, RIVER_FLOW_FULL, 4, 2);
    let sea_floor = c.add(
        color_layers(vec![
            layer("normal", RIVER_OPACITY, true),
            layer("normal", 1.0, true),
        ]),
        6,
        0,
        "Draws the larger rivers and puts the dark blue under the sea.",
    );
    c.wire(shade, "color", sea_floor, "base");
    c.wire_slot(river, "color", sea_floor, "layers", 0);
    c.wire_slot(flow_lines, "mask", sea_floor, "layer_masks", 0);
    c.wire_slot(dark_floor, "color", sea_floor, "layers", 1);
    c.wire_port_slot(i.water.port("sea"), sea_floor, "layer_masks", 1);

    let wet = c.add(
        water_tint(),
        7,
        0,
        "A very dark blue sea, lighter where it is shallow; bright lakes.",
    );
    c.wire(sea_floor, "color", wet, "color");
    c.wire_port(i.water.port("water_depth"), wet, "water_depth");
    c.wire_port(i.water.port("water_type"), wet, "water_type");

    // Large soft patches of darker water in the open sea (not on the shelf).
    let sea_depth = sea_depth_m(&i.world);
    let patch_noise = c.add(
        unit_noise(noise(
            SEA_PATCH_PERIOD_SHARE * width,
            4,
            0.5,
            SEA_PATCH_SEED,
        )),
        6,
        3,
        "Large noise for the dark patches of the open sea.",
    );
    let open_sea = c.add(
        band(
            SEA_PATCH_DEPTH * sea_depth,
            1.0e9,
            SEA_PATCH_FALLOFF * sea_depth,
        ),
        7,
        4,
        "The open sea: deep water only.",
    );
    c.wire_port(i.water.port("water_depth"), open_sea, "height");
    let open_noise = c.add(
        field_math("multiply"),
        7,
        3,
        "The noise in the open sea only.",
    );
    c.wire(patch_noise, "height", open_noise, "a");
    c.wire(open_sea, "mask", open_noise, "b");
    let patches = c.add(
        band(SEA_PATCH_THRESHOLD, 50.0, 0.3),
        8,
        3,
        "Dark patches in the open sea.",
    );
    c.wire(open_noise, "height", patches, "height");
    let patch_colour = c.add(flat(COAST_DARK), 8, 4, "The dark blue of the patches.");
    c.wire_port(i.height.clone(), patch_colour, "value");
    let patched = c.add(
        color_layers(vec![layer("normal", SEA_PATCH_OPACITY, true)]),
        8,
        1,
        "Lays the dark patches on the open sea.",
    );
    c.wire(wet, "color", patched, "base");
    c.wire_slot(patch_colour, "color", patched, "layers", 0);
    c.wire_slot(patches, "mask", patched, "layer_masks", 0);

    // The lakes: open water in one blue with a thin bright edge along the shore.
    let lake = c.add(
        flat(LAKE_COLOR),
        7,
        1,
        "The blue of the open water of the lakes.",
    );
    c.wire_port(i.height.clone(), lake, "value");
    let lake_edge = c.add(flat(LAKE_EDGE), 7, 2, "The bright blue of the lake shores.");
    c.wire_port(i.height.clone(), lake_edge, "value");
    let lake_band = c.add(
        edge_lines("inside", 0.0, 1.0, 1, LAKE_EDGE_PX, 0.5, 0.0, 0.5),
        6,
        2,
        "A thin band inside the lakes along the shore.",
    );
    c.wire_port(i.water.port("lakes"), lake_band, "mask");
    let rivers = c.add(
        color_layers(vec![
            layer("normal", RIVER_OPACITY, true),
            layer("normal", 1.0, true),
            layer("normal", 1.0, true),
        ]),
        8,
        0,
        "Draws the rivers as quiet blue-green lines and the lakes with a bright shore.",
    );
    c.wire(patched, "color", rivers, "base");
    c.wire_slot(river, "color", rivers, "layers", 0);
    c.wire_port_slot(i.water.port("streams"), rivers, "layer_masks", 0);
    c.wire_slot(lake, "color", rivers, "layers", 1);
    c.wire_port_slot(i.water.port("lakes"), rivers, "layer_masks", 1);
    c.wire_slot(lake_edge, "color", rivers, "layers", 2);
    c.wire_slot(lake_band, "lines", rivers, "layer_masks", 2);
    c.set_out(rivers, "color");
    c
}

/// An sRGB grey.
fn grey(v: u8) -> [u8; 3] {
    [v, v, v]
}

/// A noise with values from 0 to 1 (amplitude 1, base 0).
fn unit_noise(mut n: NodeDoc) -> NodeDoc {
    n.params.set("amplitude", ParamValue::Float(1.0));
    n.params.set("base", ParamValue::Float(0.0));
    n
}

/// A Palette Map whose manual range is 0 to 1, for a value from [`unit_noise`] (the default
/// manual range of Palette Map is 0 to 4,096 m).
fn unit_range(mut n: NodeDoc) -> NodeDoc {
    n.params.set("low", ParamValue::Float(0.0));
    n.params.set("high", ParamValue::Float(1.0));
    n
}

/// A cellular noise (distance to the nearest cell point) with cells of `size_m` metres.
fn tree_cells(size_m: f64) -> NodeDoc {
    let mut n = unit_noise(noise(size_m, 1, 0.5, TREE_SEED));
    n.params.set("kind", ParamValue::Enum("cellular".into()));
    n.params
        .set("cell_value", ParamValue::Enum("nearest".into()));
    n
}

/// Band Select by value from `low` to `high` with `falloff`.
fn band(low: f64, high: f64, falloff: f64) -> NodeDoc {
    let mut n = NodeDoc::new(BAND_SELECT_TYPE);
    n.params.set("low", ParamValue::Float(low));
    n.params.set("high", ParamValue::Float(high));
    n.params.set("falloff", ParamValue::Float(falloff));
    n
}

/// Band Select by slope: 1 on slopes steeper than [`TREE_MAX_SLOPE_DEG`].
fn steep_slopes() -> NodeDoc {
    let mut n = NodeDoc::new(BAND_SELECT_TYPE);
    let p: &mut Params = &mut n.params;
    p.set("by", ParamValue::Enum("slope".into()));
    p.set("low_slope", ParamValue::Float(0.0));
    p.set("high_slope", ParamValue::Float(TREE_MAX_SLOPE_DEG));
    p.set("slope_falloff", ParamValue::Float(6.0));
    p.set("invert", ParamValue::Bool(true));
    n
}

fn field_math(operation: &str) -> NodeDoc {
    let mut n = NodeDoc::new(FIELD_MATH_TYPE);
    n.params
        .set("operation", ParamValue::Enum(operation.into()));
    n
}

/// The part of the world's height range that the sand of the palette covers: up to just
/// under the sea level, so the coast has no sand ring (the reference has none) and the sea
/// floor near the coast is sand.
pub fn beach_share(world: &WorldInfo) -> f64 {
    let (lo, hi) = (world.height_range.0 as f64, world.height_range.1 as f64);
    if hi <= lo {
        return 0.0;
    }
    ((world.sea_level as f64 - lo) / (hi - lo) - BEACH_BELOW_SEA).clamp(0.0, 1.0)
}

/// Depth from the sea level to the bottom of the world's height range, metres (at least 1).
pub fn sea_depth_m(world: &WorldInfo) -> f64 {
    (world.sea_level as f64 - world.height_range.0 as f64).max(1.0)
}

/// Palette Map in Natural mode with the land palette over the world's height range.
fn land_colours(beach: f64) -> NodeDoc {
    let mut n = palette_map_node();
    let p: &mut Params = &mut n.params;
    // `beach` and the lines are shares of this range
    p.set("range", ParamValue::Enum("world".into()));
    p.set(
        "palette",
        ParamValue::PaletteRef(Some(LAND_PALETTE.to_string())),
    );
    p.set("rock_slope", ParamValue::Float(ROCK_SLOPE_DEG));
    p.set("tree_line", ParamValue::Float(TREE_LINE));
    p.set("snow_line", ParamValue::Float(0.99));
    p.set("beach", ParamValue::Float(beach));
    p.set("softness", ParamValue::Float(LAND_SOFTNESS));
    n
}

fn occlusion_node(radius_m: f64) -> NodeDoc {
    let mut n = NodeDoc::new(OCCLUSION_TYPE);
    n.params
        .set("radius", ParamValue::Float(radius_m.max(10.0)));
    n
}

fn relief_shade() -> NodeDoc {
    let mut n = NodeDoc::new(RELIEF_SHADE_TYPE);
    let p: &mut Params = &mut n.params;
    p.set("light_azimuth", ParamValue::Angle(LIGHT_FROM_DEG));
    p.set("light_elevation", ParamValue::Float(LIGHT_ELEVATION_DEG));
    p.set("exaggeration", ParamValue::Float(SHADE_EXAGGERATION));
    p.set("strength", ParamValue::Float(SHADE_STRENGTH));
    p.set("ambient", ParamValue::Float(SHADE_AMBIENT));
    p.set("highlight", ParamValue::Float(SHADE_HIGHLIGHT));
    p.set("occlusion_strength", ParamValue::Float(OCCLUSION_STRENGTH));
    n
}

fn water_tint() -> NodeDoc {
    let mut n = NodeDoc::new(WATER_TINT_TYPE);
    let p: &mut Params = &mut n.params;
    p.set("river", ParamValue::Enum("clear".into()));
    p.set("lake", ParamValue::Enum("bright_lake".into()));
    p.set("sea", ParamValue::Enum("night_sea".into()));
    // the style draws all lakes in one blue, and its own numbers give the depth of the sea
    p.set("salt_lake", ParamValue::Enum("bright_lake".into()));
    p.set("depth_shading", ParamValue::Float(0.0));
    p.set("clarity", ParamValue::Float(SEA_CLARITY));
    p.set("turbidity", ParamValue::Float(0.0));
    p.set("shore", ParamValue::Float(0.0));
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_style::{StyleFrom, StyleWire, WaterPorts};
    use glam::DVec2;
    use terrane_core::graph::{NodeId, PortRef};
    use terrane_core::region::DRect;
    use terrane_core::registry::Registry;

    fn inputs(width_m: f64) -> StyleInputs {
        let world = WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::splat(width_m)),
            ..WorldInfo::default()
        };
        StyleInputs {
            height: PortRef::new(NodeId(1), "height"),
            water: WaterPorts { node: NodeId(2) },
            world,
        }
    }

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    fn float(n: &NodeDoc, id: &str) -> f64 {
        match n.params.get(id) {
            Some(ParamValue::Float(v)) => *v,
            other => panic!("{}: {id} is {other:?}", n.type_id),
        }
    }

    #[test]
    fn the_recipe_is_valid_and_ends_in_the_river_layer() {
        let c = natural(&inputs(8192.0));
        c.check(&registry()).expect("valid recipe");
        let (out, port) = c.out;
        assert_eq!(
            c.nodes[out].type_id,
            super::super::old_map::COLOR_LAYERS_TYPE
        );
        assert_eq!(port, "color");
        // The rivers read the streams of Water Bodies; the sea floor reads the sea.
        let reads = |p: &str| {
            c.wires.iter().any(
                |w| matches!(&w.from, StyleFrom::Port(r) if r.node == NodeId(2) && r.port == p),
            )
        };
        for p in ["flow", "sea", "streams", "water_depth", "water_type"] {
            assert!(reads(p), "the recipe reads Water Bodies `{p}`");
        }
        // Every Palette Map has a value to colour (a flat colour too: it needs an input).
        for (k, n) in c.nodes.iter().enumerate() {
            if n.type_id == crate::import::PALETTE_MAP_TYPE {
                assert!(
                    c.wires.iter().any(|w| w.to == k && w.input == "value"),
                    "Palette Map {k} has no value input"
                );
            }
        }
    }

    #[test]
    fn sizes_follow_the_world_width() {
        let small = natural(&inputs(8192.0));
        let large = natural(&inputs(32768.0));
        let mut sized = 0;
        for (a, b) in small.nodes.iter().zip(&large.nodes) {
            for id in ["period", "radius"] {
                if a.params.get(id).is_some() {
                    let (x, y) = (float(a, id), float(b, id));
                    assert!((y / x - 4.0).abs() < 1e-9, "{} {id}: {x} -> {y}", a.type_id);
                    sized += 1;
                }
            }
        }
        // Dry patches, tree cells, woods, grain, occlusion and the patches of the sea.
        assert_eq!(sized, 7);
    }

    #[test]
    fn the_sand_ends_just_under_the_sea_level() {
        let mut w = WorldInfo {
            height_range: (-800.0, 1600.0),
            sea_level: 0.0,
            ..WorldInfo::default()
        };
        assert!((beach_share(&w) - (800.0 / 2400.0 - BEACH_BELOW_SEA)).abs() < 1e-9);
        w.sea_level = -900.0;
        assert_eq!(beach_share(&w), 0.0);
        w.height_range = (5.0, 5.0);
        assert_eq!(beach_share(&w), 0.0);
    }

    /// The sand is a share of the range of the palette: with another range it covers land.
    #[test]
    fn the_sand_and_its_range_belong_together() {
        let mut i = inputs(16384.0);
        i.world.height_range = (-1000.0, 2000.0);
        i.world.sea_level = 0.0;
        let chain = natural(&i);
        let n = (chain.nodes.iter())
            .find(|n| n.params.get("beach").is_some())
            .expect("the land colours");
        assert_eq!(
            n.params.get("range"),
            Some(&ParamValue::Enum("world".into()))
        );
        let sand_ends = -1000.0 + 3000.0 * float(n, "beach");
        assert!((-100.0..0.0).contains(&sand_ends), "{sand_ends} m");
    }

    #[test]
    fn the_shade_and_water_use_the_tuned_values() {
        let c = natural(&inputs(8192.0));
        let shade = c
            .nodes
            .iter()
            .find(|n| n.type_id == RELIEF_SHADE_TYPE)
            .expect("relief shade");
        assert_eq!(
            shade.params.get("light_azimuth"),
            Some(&ParamValue::Angle(LIGHT_FROM_DEG))
        );
        assert_eq!(float(shade, "ambient"), SHADE_AMBIENT);
        let tint = c
            .nodes
            .iter()
            .find(|n| n.type_id == WATER_TINT_TYPE)
            .expect("water tint");
        assert_eq!(
            tint.params.get("sea"),
            Some(&ParamValue::Enum("night_sea".into()))
        );
        assert_eq!(
            tint.params.get("lake"),
            Some(&ParamValue::Enum("bright_lake".into()))
        );
        assert_eq!(
            tint.params.get("salt_lake"),
            Some(&ParamValue::Enum("bright_lake".into()))
        );
        assert_eq!(float(tint, "depth_shading"), 0.0);
    }

    /// The lakes: the last Color Layers lays one blue on the `lakes` mask and then a thin
    /// bright band (Value Lines inside the `lakes` mask) along their shores.
    #[test]
    fn the_lakes_get_one_blue_and_a_bright_shore() {
        let c = natural(&inputs(8192.0));
        let out = c.out.0;
        let into_out = |slot: u32| {
            c.wires
                .iter()
                .find(|w| w.to == out && w.input == "layer_masks" && w.slot == slot)
                .expect("mask wire")
        };
        assert!(matches!(&into_out(1).from, StyleFrom::Port(r) if r.port == "lakes"));
        let &StyleFrom::Node(band, _) = &into_out(2).from else {
            panic!("the shore band is a node")
        };
        let n = &c.nodes[band];
        assert_eq!(n.type_id, super::super::old_map::VALUE_LINES_TYPE);
        assert_eq!(float(n, "width"), LAKE_EDGE_PX);
        assert!(c.wires.iter().any(|w| w.to == band
            && matches!(&w.from, StyleFrom::Port(r) if r.port == "lakes")));
    }

    /// The larger rivers from the flow go on before the sea floor (slot 0 of that layer
    /// stack), so the sea hides their ends, and they start at [`RIVER_FLOW_FULL`].
    #[test]
    fn the_flow_rivers_lie_under_the_sea() {
        let c = natural(&inputs(8192.0));
        let sea_mask = c
            .wires
            .iter()
            .find(|w| {
                w.input == "layer_masks" && matches!(&w.from, StyleFrom::Port(r) if r.port == "sea")
            })
            .expect("sea floor layer");
        assert_eq!(sea_mask.slot, 1);
        let rivers = c
            .wires
            .iter()
            .find(|w| w.to == sea_mask.to && w.input == "layer_masks" && w.slot == 0)
            .expect("river layer");
        let &StyleFrom::Node(band, _) = &rivers.from else {
            panic!("the rivers are a node")
        };
        assert_eq!(c.nodes[band].type_id, BAND_SELECT_TYPE);
        assert!((float(&c.nodes[band], "low") - RIVER_FLOW_FULL * 1000.0).abs() < 1e-9);
    }

    /// Trees: a Max of the clump value and the cells lowered by the largest tree size, so a
    /// tree is never wider than [`TREE_MAX_SIZE`] of a cell.
    #[test]
    fn trees_stay_separate_dots() {
        let c = natural(&inputs(8192.0));
        let max = c
            .nodes
            .iter()
            .position(|n| {
                n.type_id == FIELD_MATH_TYPE
                    && n.params.get("operation") == Some(&ParamValue::Enum("max".into()))
            })
            .expect("max");
        let lowered = c
            .wires
            .iter()
            .filter(|w| w.to == max)
            .filter_map(|w| match w.from {
                StyleFrom::Node(f, _) => Some(&c.nodes[f]),
                _ => None,
            })
            .find(|n| n.params.get("kind") == Some(&ParamValue::Enum("cellular".into())))
            .expect("lowered cells");
        assert!((float(lowered, "base") - (TREE_THRESHOLD - TREE_MAX_SIZE)).abs() < 1e-12);
        const { assert!(CROWN_INSET > 0.0 && CROWN_INSET < TREE_MAX_SIZE) };
    }

    /// The dark patches of the open sea: a Band Select on the water depth that starts at
    /// [`SEA_PATCH_DEPTH`] of the sea depth of the world (the shelf keeps its light blue),
    /// times a large noise, laid after the Water Tint and before the rivers.
    #[test]
    fn the_sea_patches_are_only_in_deep_water() {
        let mut i = inputs(8192.0);
        i.world.height_range = (-800.0, 1600.0);
        i.world.sea_level = 0.0;
        let c = natural(&i);
        let (deep, n) = c
            .nodes
            .iter()
            .enumerate()
            .find(|(k, _)| {
                c.wires.iter().any(|w| {
                    w.to == *k
                        && matches!(&w.from, StyleFrom::Port(r) if r.port == "water_depth")
                        && c.nodes[*k].type_id == BAND_SELECT_TYPE
                })
            })
            .expect("band on the water depth");
        assert!((float(n, "low") - SEA_PATCH_DEPTH * 800.0).abs() < 1e-9);
        assert!((float(n, "falloff") - SEA_PATCH_FALLOFF * 800.0).abs() < 1e-9);
        assert_eq!(sea_depth_m(&i.world), 800.0);
        // deep -> multiply -> band -> mask of a layer on the tinted colour.
        let next = |from: usize| -> Vec<&StyleWire> {
            c.wires
                .iter()
                .filter(|w| matches!(w.from, StyleFrom::Node(f, _) if f == from))
                .collect()
        };
        let mul = next(deep)[0].to;
        assert_eq!(c.nodes[mul].type_id, FIELD_MATH_TYPE);
        let area = next(mul)[0].to;
        let layer_wire = next(area)[0];
        assert_eq!(layer_wire.input, "layer_masks");
        let patched = layer_wire.to;
        let tint = c
            .nodes
            .iter()
            .position(|n| n.type_id == WATER_TINT_TYPE)
            .expect("water tint");
        assert!(c.wires.iter().any(|w| w.to == patched
            && w.input == "base"
            && matches!(w.from, StyleFrom::Node(f, _) if f == tint)));
        assert!(
            next(patched)
                .iter()
                .any(|w| w.to == c.out.0 && w.input == "base")
        );
    }

    /// The dark band of the sea along the coast: Value Lines on the sea side of the `sea`
    /// mask, fading out at [`COAST_DARK_PX`], laid on the floor colour only (not on the
    /// shaded land), which then goes under the sea.
    #[test]
    fn the_coast_band_darkens_only_the_sea_floor() {
        let c = natural(&inputs(8192.0));
        let (k, edge) = c
            .nodes
            .iter()
            .enumerate()
            .find(|(_, n)| n.type_id == super::super::old_map::VALUE_LINES_TYPE)
            .expect("value lines");
        assert_eq!(
            edge.params.get("side"),
            Some(&ParamValue::Enum("inside".into()))
        );
        assert_eq!(float(edge, "first"), 0.0);
        // Width = softness: the band fades in a straight line from the coast to its end.
        assert_eq!(float(edge, "width"), COAST_DARK_PX);
        assert_eq!(float(edge, "softness"), COAST_DARK_PX);
        assert!(c.wires.iter().any(|w| w.to == k
            && w.input == "mask"
            && matches!(&w.from, StyleFrom::Port(r) if r.port == "sea")));
        let into = |from: usize| -> Vec<&StyleWire> {
            c.wires
                .iter()
                .filter(|w| matches!(w.from, StyleFrom::Node(f, _) if f == from))
                .collect()
        };
        let users = into(k);
        assert_eq!(users.len(), 1);
        let dark_floor = users[0].to;
        assert_eq!(users[0].input, "layer_masks");
        // Its base is the flat floor colour, and its result is a layer under the sea mask.
        let base = c
            .wires
            .iter()
            .find(|w| w.to == dark_floor && w.input == "base")
            .expect("base");
        let StyleFrom::Node(floor, _) = base.from else {
            panic!("the base is a node of the recipe")
        };
        assert_ne!(c.nodes[floor].type_id, RELIEF_SHADE_TYPE);
        let next = into(dark_floor);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].input, "layers");
        assert!(c.wires.iter().any(|w| w.to == next[0].to
            && w.input == "layer_masks"
            && matches!(&w.from, StyleFrom::Port(r) if r.port == "sea")));
        // A part of the floor colour stays: the band darkens, it does not paint.
        const { assert!(COAST_DARK_OPACITY > 0.0 && COAST_DARK_OPACITY < 1.0) };
    }

    /// Writes the Natural style applied to a generated Island document (the one-click
    /// result) to `$TERRANE_NATURAL_OUT/natural-island.terrane`, for a look review with
    /// `terrane eval --node <colour Output> --port color`.
    #[test]
    #[ignore = "look review; needs TERRANE_NATURAL_OUT"]
    fn write_the_one_click_result_for_review() {
        use crate::generate::{GenKind, GenSettings, starter};
        use crate::map_style::{MapStyleKind, plan};
        use crate::state::AppState;
        use crate::state::document::Document;
        use std::sync::Arc;
        let Ok(out) = std::env::var("TERRANE_NATURAL_OUT") else {
            return;
        };
        let reg = Arc::new(registry());
        let s = GenSettings {
            kind: GenKind::Island,
            ..GenSettings::default()
        };
        let project = starter(&s, &reg).expect("starter").0;
        let p = plan(&project, &reg, MapStyleKind::Natural).expect("plan");
        let mut state = AppState::new(reg.clone());
        state.replace_document(Document::from_project(project, None));
        state.commit(p.tx.clone()).expect("commit");
        state
            .doc
            .project
            .save(&std::path::Path::new(&out).join("natural-island.terrane"))
            .expect("save");
    }
}
