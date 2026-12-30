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
//! The shade follows the slope in metres per metre, so a wide world with low mountains would
//! stay flat. [`exaggeration`] measures the slopes of the land on a small picture and gives
//! each world the same strength of shade. The lengths are shares of the world width.

use std::collections::BTreeSet;

use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::world::WorldInfo;

use super::natural::OCCLUSION_TYPE;
use super::old_map::RELIEF_SHADE_TYPE;
use super::{NO_HEIGHT_OUTPUT, height_end, upstream};
use crate::import::PALETTE_MAP_TYPE;

/// Why the switch is off for a colour that has light in it, or that a map style made.
pub const FINISHED_LOOK: &str = "These colors already have a finished look.";
/// Type id of the Light Bake node.
const LIGHT_BAKE_TYPE: &str = "render.light_bake";
/// Type id of the Blur node.
const BLUR_TYPE: &str = "basic.blur";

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
/// are the nodes of the applied map style.
pub fn height_for(
    g: &GraphDoc,
    source: &PortRef,
    styled: &[NodeId],
) -> Result<PortRef, &'static str> {
    let lit = |n: &NodeId| {
        styled.contains(n)
            || g.nodes
                .get(n)
                .is_some_and(|d| [RELIEF_SHADE_TYPE, LIGHT_BAKE_TYPE].contains(&d.type_id.as_str()))
    };
    if upstream(g, source.node).iter().any(lit) {
        return Err(FINISHED_LOOK);
    }
    height_end(g).ok_or(NO_HEIGHT_OUTPUT)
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
    source: &PortRef,
    height: &PortRef,
    world: &WorldInfo,
    exaggeration: f64,
) -> Result<PortRef, String> {
    let above = upstream(g, source.node);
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
    let out = PortRef::new(detail, "color");
    for (from, to, input) in [
        (height.clone(), blur, "height"),
        (height.clone(), occlusion, "height"),
        (PortRef::new(blur, "height"), large, "height"),
        (source.clone(), large, "color"),
        (height.clone(), detail, "height"),
        (PortRef::new(large, "color"), detail, "color"),
        (PortRef::new(occlusion, "mask"), detail, "occlusion"),
    ] {
        g.connect(Edge {
            from,
            to: PortRef::new(to, input),
            slot: 0,
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn add(g: &mut GraphDoc, type_id: &str, params: &[(&str, ParamValue)]) -> NodeId {
    let mut n = NodeDoc::new(type_id);
    for (id, value) in params {
        n.params.set(*id, value.clone());
    }
    g.add_node(n)
}

/// The Natural Palette Maps of `nodes` that read a height use the land heights. A range that
/// the user set by hand (Manual) stays.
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
