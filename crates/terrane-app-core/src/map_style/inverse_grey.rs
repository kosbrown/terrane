//! The "Inverse grey" style (design part C): grey only. Dark land with a stone-like mottle at
//! several scales, light water with soft clouds, a mid-grey coastline with a soft lighter edge
//! on the land side, light river lines, and lakes as light water with the same coastline. No
//! relief shade.
//!
//! The greys and sizes come from the analysis of the owner's second reference picture
//! (`docs/dev/map-styles/reference-analysis.md`, section 2): land median sRGB 49, water median
//! 210, coastline about 130 and 5 px wide at 2,000 px, rivers 130 - 155. Noise periods are
//! shares of the world width and line widths are pixels of a 1,024 px map, so every export size
//! gives the same look. Every grey is a gradient stop the user can change (for example dark
//! blue land on light paper).

use super::old_map::{
    STANDING_WATER_LEVEL, color_layers, edge_lines, flat, flow_rivers, layer, noise, ramp,
};
use super::{StyleChain, StyleInputs};

/// Grey of the land, sRGB (median of the reference's land).
pub const LAND_GREY: u8 = 49;
/// Grey of the water, sRGB (median of the reference's water).
pub const WATER_GREY: u8 = 210;
/// Grey of the coastline, sRGB.
pub const COAST_GREY: u8 = 130;
/// Grey of the soft edge inside the coastline, sRGB.
pub const GLOW_GREY: u8 = 96;
/// Width and softness of the soft edge, px of a 1,024 px map (the reference land is back to
/// its own grey 5 to 6 px inside the coastline at 2,000 px).
pub const GLOW_WIDTH_PX: f64 = 0.4;
/// Softness of the soft edge, px of a 1,024 px map.
pub const GLOW_SOFTNESS_PX: f64 = 0.6;
/// Grey of the rivers, sRGB.
pub const RIVER_GREY: u8 = 142;

/// Stops of the land mottle (position, sRGB grey).
pub const LAND_STOPS: [(f32, u8); 5] = [(0.0, 16), (0.3, 33), (0.5, 49), (0.7, 66), (1.0, 100)];
/// Stops of the water clouds (position, sRGB grey).
pub const WATER_STOPS: [(f32, u8); 5] =
    [(0.0, 150), (0.3, 192), (0.5, 210), (0.7, 221), (1.0, 236)];

/// Period of the land mottle, as a share of the world width. With [`LAND_OCTAVES`] octaves of
/// roughness [`LAND_ROUGHNESS`] the mottle has blotches at every size down to a pixel or two of
/// a 2,000 px map (reference autocorrelation 0.66 at 2 px, 0.37 at 8 px, 0.17 at 32 px).
pub const LAND_PERIOD: f64 = 0.1;
/// Octaves of the land mottle.
pub const LAND_OCTAVES: i64 = 8;
/// Roughness of the land mottle.
pub const LAND_ROUGHNESS: f64 = 0.85;
/// Period of the water clouds, as a share of the world width.
pub const WATER_PERIOD: f64 = 0.07;
/// Octaves of the water clouds: the soft clouds with a fine grain of paper in them, as in
/// the reference (with 4 octaves the water was smooth at the scale of a few pixels).
pub const WATER_OCTAVES: i64 = 7;
/// Roughness of the water clouds.
pub const WATER_ROUGHNESS: f64 = 0.75;

fn grey_ramp(stops: &[(f32, u8)]) -> terrane_core::graph::NodeDoc {
    let s: Vec<(f32, [u8; 3])> = stops.iter().map(|&(p, g)| (p, [g, g, g])).collect();
    ramp(&s, "auto")
}

/// The Inverse grey recipe.
pub fn inverse_grey(i: &StyleInputs) -> StyleChain {
    let world_w = i.world.rect.size().x.max(i.world.rect.size().y);
    let mut c = StyleChain::new();

    let stone_noise = c.add(
        noise(LAND_PERIOD * world_w, LAND_OCTAVES, LAND_ROUGHNESS, 21),
        0,
        0,
        "Noise at many sizes for the stone mottle of the land.",
    );
    let stone = c.add(grey_ramp(&LAND_STOPS), 1, 0, "Dark greys of the land.");
    c.wire(stone_noise, "height", stone, "value");
    let cloud_noise = c.add(
        noise(WATER_PERIOD * world_w, WATER_OCTAVES, WATER_ROUGHNESS, 22),
        0,
        1,
        "Soft noise for the clouds of the water.",
    );
    let cloud = c.add(grey_ramp(&WATER_STOPS), 1, 1, "Light greys of the water.");
    c.wire(cloud_noise, "height", cloud, "value");

    let coast = c.add(
        edge_lines("both", 0.0, 1.0, 1, 2.6, 0.0, 0.0, STANDING_WATER_LEVEL),
        0,
        2,
        "The coastline of the sea and the lakes.",
    );
    c.wire_port(i.water.port("water_type"), coast, "value");
    let glow = c.add(
        edge_lines(
            "outside",
            2.2,
            1.0,
            1,
            GLOW_WIDTH_PX,
            GLOW_SOFTNESS_PX,
            0.0,
            STANDING_WATER_LEVEL,
        ),
        1,
        2,
        "A soft lighter edge on the land side of the coastline.",
    );
    c.wire_port(i.water.port("water_type"), glow, "value");

    let glow_grey = c.add(flat([GLOW_GREY; 3]), 0, 3, "The grey of the soft edge.");
    c.wire_port(i.height.clone(), glow_grey, "value");
    let river_grey = c.add(flat([RIVER_GREY; 3]), 1, 3, "The grey of the rivers.");
    c.wire_port(i.height.clone(), river_grey, "value");
    let coast_grey = c.add(flat([COAST_GREY; 3]), 0, 4, "The grey of the coastline.");
    c.wire_port(i.height.clone(), coast_grey, "value");
    let rivers = flow_rivers(&mut c, i, 1, 4);

    // The base is the flat coast grey, made from the height, so that the viewport finds the
    // height this map belongs to (it follows the base); the land mottle covers it at once.
    // Rivers lie under the water layer, so the water hides them in the lakes.
    let fin = c.add(
        color_layers(vec![
            layer("normal", 1.0, true), // 0 land mottle (no mask: covers the base)
            layer("normal", 0.9, true), // 1 streams
            layer("normal", 0.9, true), // 2 rivers from the flow
            layer("normal", 1.0, true), // 3 water clouds on the sea
            layer("normal", 1.0, true), // 4 water clouds on the lakes
            layer("normal", 0.6, true), // 5 soft edge
            layer("normal", 1.0, true), // 6 coastline
        ]),
        2,
        0,
        "Puts the land, the water and the lines together.",
    );
    c.wire(coast_grey, "color", fin, "base");
    c.wire_slot(stone, "color", fin, "layers", 0);
    c.wire_slot(river_grey, "color", fin, "layers", 1);
    c.wire_port_slot(i.water.port("streams"), fin, "layer_masks", 1);
    c.wire_slot(river_grey, "color", fin, "layers", 2);
    c.wire_slot(rivers, "mask", fin, "layer_masks", 2);
    // The sea and the lakes, not the `water` mask: that has the streams too, and a wide
    // stream would become a light channel with no coastline (the rivers are lines).
    c.wire_slot(cloud, "color", fin, "layers", 3);
    c.wire_port_slot(i.water.port("sea"), fin, "layer_masks", 3);
    c.wire_slot(cloud, "color", fin, "layers", 4);
    c.wire_port_slot(i.water.port("lakes"), fin, "layer_masks", 4);
    c.wire_slot(glow_grey, "color", fin, "layers", 5);
    c.wire_slot(glow, "lines", fin, "layer_masks", 5);
    c.wire_slot(coast_grey, "color", fin, "layers", 6);
    c.wire_slot(coast, "lines", fin, "layer_masks", 6);
    c.set_out(fin, "color");
    c
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use terrane_core::eval::budget::Budget;
    use terrane_core::eval::engine::Engine;
    use terrane_core::eval::request::EvalOpts;
    use terrane_core::graph::GraphSnapshot;
    use terrane_core::project::format::Project;
    use terrane_core::registry::Registry;

    use terrane_core::graph::{NodeId, PortRef};
    use terrane_core::params::ParamValue;
    use terrane_core::world::WorldInfo;

    use super::super::export::{ExportSettings, ImageFormat, colour_source, export_color_image};
    use super::super::old_map::{RELIEF_SHADE_TYPE, VALUE_LINES_TYPE};
    use super::super::{MapStyleKind, StyleFrom, StyleInputs, WaterPorts, plan};
    use super::*;
    use crate::generate::NOISE_TYPE;
    use crate::state::AppState;
    use crate::state::document::Document;

    fn inputs(width: f64) -> StyleInputs {
        let world = WorldInfo {
            rect: terrane_core::region::DRect::new(
                glam::DVec2::new(0.0, 0.0),
                glam::DVec2::new(width, width),
            ),
            ..WorldInfo::default()
        };
        StyleInputs {
            height: PortRef::new(NodeId(1), "height"),
            water: WaterPorts { node: NodeId(2) },
            world,
        }
    }

    /// The land is darker than the coastline, the coastline darker than the rivers, the rivers
    /// darker than the water: the order of the reference.
    #[test]
    fn the_greys_keep_the_order_of_the_reference() {
        let land_max = LAND_STOPS.iter().map(|s| s.1).max().unwrap();
        let water_min = WATER_STOPS.iter().map(|s| s.1).min().unwrap();
        assert!(land_max < GLOW_GREY.max(COAST_GREY));
        const { assert!(LAND_GREY < GLOW_GREY && GLOW_GREY < COAST_GREY) };
        assert!(COAST_GREY < RIVER_GREY && RIVER_GREY < water_min);
        assert!(water_min < WATER_GREY);
        assert!(
            LAND_STOPS
                .windows(2)
                .all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1)
        );
        assert!(
            WATER_STOPS
                .windows(2)
                .all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1)
        );
    }

    /// No relief shade; the coastline is the top layer and follows the lakes and the sea (the
    /// water type at 1.5), the soft edge lies on the land side.
    #[test]
    fn the_chain_has_a_coastline_on_top_and_no_shade() {
        let c = inverse_grey(&inputs(8192.0));
        assert!(c.nodes.iter().all(|n| n.type_id != RELIEF_SHADE_TYPE));
        let fin = c.out.0;
        let top = c
            .wires
            .iter()
            .filter(|w| w.to == fin && w.input == "layer_masks")
            .max_by_key(|w| w.slot)
            .unwrap();
        let StyleFrom::Node(coast, "lines") = top.from else {
            panic!("the top mask is not a line mask: {top:?}");
        };
        let coast = &c.nodes[coast];
        assert_eq!(coast.type_id, VALUE_LINES_TYPE);
        assert_eq!(
            coast.params.get("side"),
            Some(&ParamValue::Enum("both".into()))
        );
        assert_eq!(
            coast.params.get("edge_level"),
            Some(&ParamValue::Float(STANDING_WATER_LEVEL))
        );
        let glow = c
            .nodes
            .iter()
            .filter(|n| n.type_id == VALUE_LINES_TYPE)
            .find(|n| n.params.get("side") == Some(&ParamValue::Enum("outside".into())))
            .unwrap();
        assert!(matches!(glow.params.get("softness"), Some(ParamValue::Float(s)) if *s > 0.0));
    }

    /// Noise periods are shares of the world width, so a world twice as wide has blotches twice
    /// as large in metres (the same on the picture).
    #[test]
    fn noise_periods_follow_the_world_width() {
        let periods = |w: f64| -> Vec<f64> {
            inverse_grey(&inputs(w))
                .nodes
                .iter()
                .filter(|n| n.type_id == NOISE_TYPE)
                .map(|n| match n.params.get("period") {
                    Some(ParamValue::Float(p)) => *p,
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        let (a, b) = (periods(8192.0), periods(16384.0));
        assert_eq!(a.len(), 2);
        assert_eq!(a[0], LAND_PERIOD * 8192.0);
        assert_eq!(a[1], WATER_PERIOD * 8192.0);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(2.0 * x, *y);
        }
    }

    /// Renders the Old map and Inverse grey styles of a document for a look review (not run
    /// by default): `TERRANE_STYLE_DEMO` is the document, `TERRANE_STYLE_OUT` the folder,
    /// `TERRANE_STYLE_SIZE` the size in pixels (default 2000), `TERRANE_STYLE_BUDGET_MB` the
    /// cache budget (default the engine's). Writes `<style>.terrane` and `<style>.png`.
    #[test]
    #[ignore = "look review render; needs TERRANE_STYLE_DEMO"]
    fn render_styles_for_review() {
        let Ok(demo) = std::env::var("TERRANE_STYLE_DEMO") else {
            return;
        };
        let out = PathBuf::from(std::env::var("TERRANE_STYLE_OUT").expect("TERRANE_STYLE_OUT"));
        let size: u32 = std::env::var("TERRANE_STYLE_SIZE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(2000);
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let reg = Arc::new(reg);
        let budget = std::env::var("TERRANE_STYLE_BUDGET_MB")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .map_or_else(Budget::default, |mb| Budget::new(mb << 20));
        let engine = Arc::new(Engine::new(reg.clone(), budget));
        let project = Project::load(std::path::Path::new(&demo))
            .expect("load")
            .project;
        let kinds = match std::env::var("TERRANE_STYLE_KINDS") {
            Ok(k) => k.split(',').filter_map(MapStyleKind::parse).collect(),
            Err(_) => vec![MapStyleKind::OldMap, MapStyleKind::InverseGrey],
        };
        for kind in kinds {
            let p = plan(&project, &reg, kind).expect("plan");
            let mut state = AppState::new(reg.clone());
            state.replace_document(Document::from_project(project.clone(), None));
            state.commit(p.tx.clone()).expect("commit");
            let after = state.doc.project.clone();
            after
                .save(&out.join(format!("{}.terrane", kind.id())))
                .expect("save");
            let source = colour_source(&after.graph, None).expect("colour source");
            let opts = EvalOpts {
                world: after.world.clone(),
                ..EvalOpts::default()
            };
            let settings = ExportSettings {
                size_px: size,
                format: ImageFormat::Png,
                relief: false,
            };
            let snap = GraphSnapshot::new(after.graph.clone(), 1);
            let t = std::time::Instant::now();
            let job = export_color_image(
                &engine,
                snap,
                source,
                None,
                opts,
                settings,
                &out.join(kind.id()),
            )
            .expect("job");
            let done = job
                .wait(Duration::from_secs(3600))
                .expect("in time")
                .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            println!("{kind:?}: {} in {:?}", done.path.display(), t.elapsed());
        }
    }
}
