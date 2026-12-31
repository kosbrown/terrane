//! "Show relief" of Export color image: the look that makes the mountains stand out in a flat
//! picture (owner's choice of 2026-12-30, look F of six).
//!
//! The export adds nodes to a copy of the graph ([`add_relief`]); the document does not change:
//!
//! 1. the Natural Palette Maps that read a height spread their colours over the land heights;
//! 2. a Relief Shade of the blurred height shades the large mountain forms;
//! 3. a second one, with three lights and the Occlusion of the height, shades the details and
//!    darkens the valleys.
//!
//! The sea and the lakes that the colour shows get no shade: the shape of their floor is under
//! the water.
//!
//! The shade follows the slope in metres per metre, so a wide world with low mountains would
//! stay flat. [`exaggeration`] measures the slopes of the land on a small picture and gives
//! each world the same strength of shade. The lengths are shares of the world width.

use std::collections::BTreeSet;

use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_core::spec::framework::FX_MASK;
use terrane_core::world::WorldInfo;

use super::natural::OCCLUSION_TYPE;
use super::old_map::RELIEF_SHADE_TYPE;
use super::water_look::{height_of, nearest_first};
use super::{CONSTANT_TYPE, FINISHED_LOOK, MAP_SHEET_TYPE, NO_HEIGHT_OUTPUT, WATER_BODIES_TYPE};
use crate::import::PALETTE_MAP_TYPE;

/// Type id of the Light Bake node.
const LIGHT_BAKE_TYPE: &str = "render.light_bake";
/// Type id of the Blur node.
const BLUR_TYPE: &str = "basic.blur";
/// Type id of the Combine Masks node.
const COMBINE_MASKS_TYPE: &str = "basic.combine_masks";
/// The outputs of Water Bodies that a colour shows the water with.
const WATER_PORTS: [&str; 7] = [
    "water_depth",
    "water_type",
    "water",
    "sea",
    "lakes",
    "fresh_water",
    "salt_water",
];

/// Width in pixels of the picture that the slopes are measured on.
pub const MEASURE_PX: u32 = 512;
/// Root mean square of the slope of the land after the exaggeration.
const SHADE_SLOPE: f64 = 0.75;
/// Limits of the exaggeration: a plain keeps its calm look.
const EXAGGERATION: (f64, f64) = (0.5, 50.0);
/// The large forms are shaded this much stronger than the details (the blur flattens them).
const LARGE_FORMS: f64 = 5.0 / 3.0;
/// Radius of the blur that leaves only the large forms, share of the world width.
const BLUR_SHARE: f64 = 0.0214;
/// Radius of the occlusion, share of the world width.
const OCCLUSION_SHARE: f64 = 0.0916;

/// The height to shade the colour `source` with, or why the relief is not available. `styled`
/// are the nodes of the applied map style. A muted node does not count: it adds no light.
pub fn height_for(
    g: &GraphDoc,
    reg: &Registry,
    source: &PortRef,
    styled: &[NodeId],
) -> Result<PortRef, &'static str> {
    let lit = |n: &NodeId| {
        let types = [RELIEF_SHADE_TYPE, LIGHT_BAKE_TYPE, MAP_SHEET_TYPE];
        let of_type = |d: &NodeDoc| types.contains(&d.type_id.as_str());
        styled.contains(n) || g.nodes.get(n).is_some_and(of_type)
    };
    let above = nearest_first(g, reg, &g.edges_with_links(), source);
    if above.iter().any(lit) {
        return Err(FINISHED_LOOK);
    }
    height_of(g, reg, source).ok_or(NO_HEIGHT_OUTPUT)
}

/// How much the shade exaggerates the slopes of `height`: the slopes of the land (all ground
/// when there is no land) get the root mean square [`SHADE_SLOPE`].
pub fn exaggeration(height: &Field, sea_level: f32) -> f64 {
    let (w, h) = (height.w() as usize, height.h() as usize);
    let ch = height.channels as usize;
    let px = height.region.px;
    let at = |x: usize, y: usize| height.data()[(y * w + x) * ch];
    let rms = |land_only: bool| {
        let (mut sum, mut n) = (0.0_f64, 0_u64);
        for y in 0..h.saturating_sub(1) {
            for x in 0..w.saturating_sub(1) {
                let (a, b, c) = (at(x, y), at(x + 1, y), at(x, y + 1));
                let used = !land_only || a > sea_level;
                if used && a.is_finite() && b.is_finite() && c.is_finite() {
                    let (dx, dy) = (f64::from(b - a) / px, f64::from(c - a) / px);
                    sum += dx * dx + dy * dy;
                    n += 1;
                }
            }
        }
        (n > 0).then(|| (sum / n as f64).sqrt())
    };
    let slope = rms(true).or_else(|| rms(false)).unwrap_or(0.0);
    if slope > 0.0 {
        (SHADE_SLOPE / slope).clamp(EXAGGERATION.0, EXAGGERATION.1)
    } else {
        1.0
    }
}

/// Add the look to `g`: the colour `source`, shaded with `height`. Returns the shaded colour.
pub fn add_relief(
    g: &mut GraphDoc,
    reg: &Registry,
    source: &PortRef,
    height: &PortRef,
    world: &WorldInfo,
    exaggeration: f64,
) -> Result<PortRef, String> {
    let edges = g.edges_with_links();
    let above: BTreeSet<NodeId> = nearest_first(g, reg, &edges, source).into_iter().collect();
    let water = drawn_water(g, &edges, &above);
    spread_height_colours(g, &above);
    let width = world.rect.size().x;
    let metres = |share: f64| ParamValue::Float((share * width).clamp(10.0, 50_000.0));
    let float = ParamValue::Float;

    let blur = add(g, BLUR_TYPE, &[("radius", metres(BLUR_SHARE))]);
    let occlusion = add(
        g,
        OCCLUSION_TYPE,
        &[
            ("radius", metres(OCCLUSION_SHARE)),
            ("contrast", float(2.0)),
        ],
    );
    let large = add(
        g,
        RELIEF_SHADE_TYPE,
        &[
            ("exaggeration", float(exaggeration * LARGE_FORMS)),
            ("strength", float(0.8)),
            ("ambient", float(0.25)),
            ("highlight", float(0.6)),
        ],
    );
    let detail = add(
        g,
        RELIEF_SHADE_TYPE,
        &[
            ("lights", ParamValue::Enum("three".into())),
            ("exaggeration", float(exaggeration)),
            ("strength", float(1.0)),
            ("ambient", float(0.15)),
            ("highlight", float(0.5)),
            ("occlusion_strength", float(0.9)),
        ],
    );
    let water = water.map(|bodies| {
        let all = add(g, CONSTANT_TYPE, &[("mask", float(1.0))]);
        let subtract = ParamValue::Enum("subtract".into());
        let land = add(g, COMBINE_MASKS_TYPE, &[("operation", subtract)]);
        (bodies, all, land)
    });
    let mut wires = vec![
        (height.clone(), blur, "height"),
        (height.clone(), occlusion, "height"),
        (PortRef::new(blur, "height"), large, "height"),
        (source.clone(), large, "color"),
        (height.clone(), detail, "height"),
        (PortRef::new(large, "color"), detail, "color"),
        (PortRef::new(occlusion, "mask"), detail, "occlusion"),
    ];
    let mut wire = |from: PortRef, to: NodeId, input: &str, slot: u32| {
        let to = PortRef::new(to, input);
        g.connect(Edge { from, to, slot })
            .map_err(|e| e.to_string())
    };
    if let Some((bodies, all, land)) = water {
        // the land: everything without the sea and the lakes
        let of = |port: &str| PortRef::new(bodies, port);
        let masks = [PortRef::new(all, "mask"), of("sea"), of("lakes")];
        for (slot, from) in (0..).zip(masks) {
            wire(from, land, "masks", slot)?;
        }
        wires.extend([large, detail].map(|n| (PortRef::new(land, "mask"), n, FX_MASK)));
    }
    for (from, to, input) in wires {
        wire(from, to, input, 0)?;
    }
    Ok(PortRef::new(detail, "color"))
}

/// The Water Bodies node whose water the colour of the nodes `above` shows. A colour that reads
/// only its height, or a node on another branch, shows the dry ground.
fn drawn_water(g: &GraphDoc, edges: &[Edge], above: &BTreeSet<NodeId>) -> Option<NodeId> {
    let is_water = |n: &NodeId| {
        g.nodes
            .get(n)
            .is_some_and(|d| d.type_id == WATER_BODIES_TYPE)
    };
    edges
        .iter()
        .filter(|e| above.contains(&e.from.node) && above.contains(&e.to.node))
        .find(|e| WATER_PORTS.contains(&e.from.port.as_str()) && is_water(&e.from.node))
        .map(|e| e.from.node)
}

fn add(g: &mut GraphDoc, type_id: &str, params: &[(&str, ParamValue)]) -> NodeId {
    let mut n = NodeDoc::new(type_id);
    for (id, value) in params {
        n.params.set(*id, value.clone());
    }
    g.add_node(n)
}

/// The Natural Palette Maps of `nodes` that read a height use the land heights. A range that
/// the user set by hand (Manual) stays. World heights does not stay: the program itself wrote it
/// into each new terrain up to 1.1.5, so it does not show a choice of the user.
fn spread_height_colours(g: &mut GraphDoc, nodes: &BTreeSet<NodeId>) {
    let reads_height: BTreeSet<NodeId> = g
        .edges
        .iter()
        .filter(|e| e.to.port == "value" && e.from.port == "height")
        .map(|e| e.to.node)
        .collect();
    let is = |n: &NodeDoc, id: &str, value: &str| matches!(n.params.get(id), Some(ParamValue::Enum(v)) if v.as_str() == value);
    for id in nodes.intersection(&reads_height) {
        let Some(n) = g.nodes.get_mut(id) else {
            continue;
        };
        if n.type_id == PALETTE_MAP_TYPE && is(n, "mode", "natural") && !is(n, "range", "manual") {
            n.params.set("range", ParamValue::Enum("land".into()));
        }
    }
}
