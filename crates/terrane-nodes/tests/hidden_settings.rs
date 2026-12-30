//! A setting that has no effect because of another setting is not shown (version 1.1.3).
//!
//! Each case changes one setting of a real node. While the setting is hidden, no output of the
//! node may change. While it is shown, an output must change, so that no useful setting hides.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};
use terrane_core::registry::Registry;

type Settings = Vec<(&'static str, ParamValue)>;

struct Case {
    type_id: &'static str,
    /// The input that gets a wire from a Noise node.
    ground: Option<&'static str>,
    /// Settings of the whole case.
    base: Settings,
    setting: &'static str,
    /// Two values of the setting.
    values: [ParamValue; 2],
    hidden: Vec<Settings>,
    shown: Vec<Settings>,
}

fn choice(v: &str) -> ParamValue {
    ParamValue::Enum(v.into())
}

fn number(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

fn angle(v: f64) -> ParamValue {
    ParamValue::Angle(v)
}

fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    for setting in ["groove", "bevel"] {
        v.push(Case {
            type_id: "form3d.pattern",
            ground: None,
            // cells of 2 km, so the pixels of 128 m show the joints and the edges
            base: vec![("tile_size", number(8192.0)), ("count", ParamValue::Int(4))],
            setting,
            values: [number(0.1), number(0.4)],
            hidden: vec![vec![("pattern", choice("studs"))]],
            shown: vec![vec![], vec![("pattern", choice("hex"))]],
        });
    }
    v.push(Case {
        type_id: "landform.landform",
        ground: Some("base"),
        base: vec![],
        setting: "conform",
        values: [number(0.0), number(1.0)],
        hidden: vec![vec![("mode", choice("add"))]],
        shown: ["max", "smooth_max", "replace"]
            .map(|m| vec![("mode", choice(m))])
            .to_vec(),
    });
    v.push(Case {
        type_id: "landform.volcano",
        ground: Some("base"),
        base: vec![],
        setting: "height",
        values: [number(600.0), number(2000.0)],
        hidden: vec![vec![]],
        shown: vec![vec![("natural_height", ParamValue::Bool(false))]],
    });
    v.push(Case {
        type_id: "landform.volcano",
        ground: Some("base"),
        base: vec![],
        setting: "breach_direction",
        values: [angle(0.0), angle(180.0)],
        hidden: vec![vec![]],
        shown: vec![vec![("breach", number(0.8))]],
    });
    v.push(Case {
        type_id: "color.lava_tint",
        ground: None,
        // plates of 1 and 4 km on pixels of 128 m
        base: vec![],
        setting: "crust_scale",
        values: [number(1000.0), number(4000.0)],
        hidden: vec![vec![("cracks", number(0.0))]],
        shown: vec![vec![], vec![("cracks", number(0.3))]],
    });
    v.push(Case {
        type_id: "water.water_bodies",
        ground: Some("height"),
        base: vec![],
        setting: "sea_level",
        values: [number(0.0), number(1800.0)],
        hidden: vec![vec![], vec![("sea", choice("none"))]],
        shown: vec![vec![("sea", choice("custom"))]],
    });
    let small = || vec![("sim_res", ParamValue::Int(64))];
    v.push(Case {
        type_id: "erosion.thermal_erosion",
        ground: Some("height"),
        base: small(),
        setting: "direction",
        values: [angle(0.0), angle(180.0)],
        hidden: vec![vec![]],
        shown: vec![vec![("anisotropy", number(0.8))]],
    });
    v.push(Case {
        type_id: "erosion.thermal_erosion",
        ground: Some("height"),
        base: small(),
        setting: "weathering",
        values: [number(0.05), number(1.0)],
        hidden: vec![
            vec![("mode", choice("collapse"))],
            vec![("erode_bedrock", ParamValue::Bool(false))],
        ],
        shown: vec![vec![]],
    });
    let rivers = || ("droplet_flow", choice("rivers"));
    v.push(Case {
        type_id: "erosion.hydraulic_erosion",
        ground: Some("height"),
        base: small(),
        setting: "river_rounds",
        values: [ParamValue::Int(1), ParamValue::Int(3)],
        hidden: vec![vec![], vec![rivers(), ("droplets", number(0.0))]],
        shown: vec![vec![rivers()]],
    });
    v.push(Case {
        type_id: "erosion.hydraulic_erosion",
        ground: Some("height"),
        base: small(),
        setting: "critical_slope",
        values: [angle(15.0), angle(50.0)],
        hidden: vec![vec![]],
        shown: vec![vec![("creep", number(0.01))]],
    });
    for (setting, values) in [
        ("soil_depth", [number(1.0), number(40.0)]),
        ("soil_rise", [number(0.0), number(50.0)]),
        ("cliff_angle", [angle(12.0), angle(60.0)]),
    ] {
        v.push(Case {
            type_id: "erosion.hydraulic_erosion",
            ground: Some("height"),
            base: small(),
            setting,
            values,
            hidden: vec![vec![], vec![("bedrock_mode", choice("input"))]],
            shown: vec![vec![("bedrock_mode", choice("auto"))]],
        });
    }
    v
}

/// The bits of every raster output of the node with these settings.
fn outputs(e: &Engine, c: &Case, settings: &Settings, value: &ParamValue) -> Vec<Vec<u32>> {
    let mut g = GraphDoc::new();
    let mut n = NodeDoc::new(c.type_id);
    for (k, v) in c.base.iter().chain(settings) {
        n.params.set(*k, v.clone());
    }
    n.params.set(c.setting, value.clone());
    let node = g.add_node(n);
    let wire = |g: &mut GraphDoc, from: NodeId, input: &str| {
        g.connect(Edge {
            from: PortRef::new(from, "height"),
            to: PortRef::new(node, input),
            slot: 0,
        })
        .unwrap();
    };
    if c.type_id == "color.lava_tint" {
        // lava everywhere on an even color
        let even = g.add_node(NodeDoc::new("basic.constant"));
        let color = g.add_node(NodeDoc::new("color.palette_map"));
        for (from, port, to, input) in [
            (even, "height", color, "value"),
            (color, "color", node, "color"),
            (even, "mask", node, "lava"),
        ] {
            g.connect(Edge {
                from: PortRef::new(from, port),
                to: PortRef::new(to, input),
                slot: 0,
            })
            .unwrap();
        }
    }
    if let Some(input) = c.ground {
        let mut noise = NodeDoc::new("basic.noise");
        // steep ground: rock breaks, and the soil gets thin
        noise.params.set("amplitude", number(4000.0));
        noise.params.set("period", number(4000.0));
        let noise = g.add_node(noise);
        wire(&mut g, noise, input);
        if settings.contains(&("bedrock_mode", choice("input"))) {
            wire(&mut g, noise, "bedrock");
        }
    }
    let g = GraphSnapshot::new(g, 0);
    let opts = EvalOpts::default();
    let region = opts.world.grid_region(128);
    let spec = e.registry().spec(c.type_id).unwrap();
    spec.outputs
        .iter()
        .filter(|o| o.kind.field_kind().is_some())
        .map(|o| {
            let target = PortRef::new(node, o.id);
            let d = e
                .evaluate(&g, &target, region, &opts, &CancelToken::new())
                .unwrap();
            let f = d.as_field().unwrap();
            f.data().iter().map(|v| v.to_bits()).collect()
        })
        .collect()
}

fn visible(e: &Engine, c: &Case, settings: &Settings) -> bool {
    let spec = e.registry().spec(c.type_id).unwrap();
    let mut p = Params::defaults(spec.params);
    for (k, v) in c.base.iter().chain(settings) {
        assert!(spec.params.iter().any(|s| s.id == *k), "{} {k}", c.type_id);
        p.set(*k, v.clone());
    }
    let s = spec.params.iter().find(|s| s.id == c.setting).unwrap();
    s.visible_when.is_none_or(|w| w.eval(&p))
}

#[test]
fn a_setting_shows_only_when_it_has_an_effect() {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let e = Engine::new(Arc::new(r), Budget::new(1 << 30));
    let mut wrong = Vec::new();
    for c in cases() {
        let sets = c.hidden.iter().map(|s| (s, false));
        for (settings, want) in sets.chain(c.shown.iter().map(|s| (s, true))) {
            let effect =
                outputs(&e, &c, settings, &c.values[0]) != outputs(&e, &c, settings, &c.values[1]);
            let shows = visible(&e, &c, settings);
            if effect != want || shows != want {
                wrong.push(format!(
                    "{} {} with {settings:?}: effect {effect}, shown {shows}, expected {want}",
                    c.type_id, c.setting
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// Weathering of Talus Apron has no such condition: it always works.
#[test]
fn weathering_of_talus_apron_always_shows() {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let spec = r.spec("erosion.talus_apron").unwrap();
    let s = spec.params.iter().find(|s| s.id == "weathering").unwrap();
    assert_eq!(s.visible_when, None);
}
