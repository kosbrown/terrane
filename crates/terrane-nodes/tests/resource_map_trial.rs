//! Resource Map on the three worlds of the trial (docs/dev/v127/trial): the share of the land
//! where each value is above 0.5, beside the numbers of the trial.
//!
//! By hand, about a minute with a release build:
//! `TRIAL_OUT=/some/folder cargo test --release -p terrane-nodes --test resource_map_trial --
//! --ignored --nocapture`. With `TRIAL_OUT` it also writes the pictures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{GraphSnapshot, PortRef};
use terrane_core::ops::fmath;
use terrane_core::params::ParamValue;
use terrane_core::project::spec::GraphSpec;
use terrane_core::registry::Registry;

/// The wires that the trial read from files.
const WIRES: &str = "
resources: resources.resource_map

water.height -> resources.height
plants.masks -> resources.masks
soil.mask -> resources.soil
climate.rainfall -> resources.rainfall
climate.temperature -> resources.temperature
";

const VALUES: [&str; 5] = [
    "water",
    "food",
    "firewood_and_coal",
    "building_material",
    "land",
];

/// Percent of the land in the trial, in the order of [`VALUES`].
const WORLDS: [(&str, [f64; 5]); 3] = [
    ("main", [69.0, 74.0, 98.0, 97.0, 63.0]),
    ("dry", [33.0, 0.0, 10.0, 46.0, 72.0]),
    ("small", [73.0, 78.0, 100.0, 100.0, 59.0]),
];

const SHOW: [&str; 8] = [
    "total", "water", "food", "firewood", "building", "land", "metals", "ways",
];

/// Linear light as sRGB.
fn srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v < 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * fmath::powf(v, 1.0 / 2.4) - 0.055
    }
}

fn save(f: &Field, path: PathBuf) {
    let (w, h) = (f.w(), f.h());
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        // row 0 of a field is in the south
        let v = |c| f.get(x, h - 1 - y, c).unwrap();
        image::Rgb([0, 1, 2].map(|c| (srgb(v(c)) * 255.0).round() as u8))
    });
    img.save(path).unwrap();
}

#[test]
#[ignore = "builds three worlds; prints numbers for the report"]
fn resource_map_is_near_the_trial() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/dev/v127/trial");
    let out = std::env::var_os("TRIAL_OUT").map(PathBuf::from);
    let registry = {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        Arc::new(r)
    };
    let mut far = Vec::new();
    for (name, want) in WORLDS {
        let text = std::fs::read_to_string(root.join(format!("{name}.tspec"))).unwrap();
        let spec = GraphSpec::parse(&(text + WIRES)).unwrap();
        let project = spec.to_project(&registry).unwrap();
        let mut graph = project.graph;
        let node = *graph
            .nodes
            .iter()
            .find(|(_, n)| n.type_id == "resources.resource_map")
            .unwrap()
            .0;
        let engine = Engine::new(registry.clone(), Budget::new(8 << 30));
        let region = project.world.grid_region(1024);
        let opts = EvalOpts {
            world: project.world.clone(),
            ..EvalOpts::build(1024)
        };
        let get = |g: &terrane_core::graph::GraphDoc, port: &str| {
            let r = engine.evaluate_full(
                &GraphSnapshot::new(g.clone(), 0),
                &PortRef::new(node, port),
                region,
                &opts,
                &CancelToken::new(),
            );
            r.result.unwrap()
        };
        let field = |port: &str| match get(&graph, port) {
            Data::Field(f) => f,
            _ => panic!("{port} is no field"),
        };
        let Data::Masks(masks) = get(&graph, "masks") else {
            panic!("no masks")
        };
        // land is where no sea and no lake is: Land and Total are 0 there
        let cold = masks.get("water").unwrap();
        let dry: Vec<bool> = cold.data().iter().map(|w| *w < 0.5).collect();
        let land = dry.iter().filter(|d| **d).count() as f64;
        let mut line = format!("{name:6}");
        for (port, want) in VALUES.iter().zip(want) {
            let f = field(port);
            let n = f
                .data()
                .iter()
                .zip(&dry)
                .filter(|(v, d)| **d && **v > 0.5)
                .count();
            let got = 100.0 * n as f64 / land;
            line += &format!("  {port} {got:.0} ({want:.0})");
            // the trial made each lake of dry land salt; here the masks say it, and they have none
            let fresh_lakes = (name, *port) == ("dry", "water");
            if (got - want).abs() > if fresh_lakes { 20.0 } else { 15.0 } {
                far.push(format!(
                    "{name} {port}: {got:.0} %, the trial has {want:.0} %"
                ));
            }
        }
        for port in ["metals_and_salt", "natural_ways", "total"] {
            let f = field(port);
            let sum: f64 = f.data().iter().map(|v| f64::from(*v)).sum();
            line += &format!("  {port} mean {:.2}", sum / land);
        }
        let Data::Points(places) = get(&graph, "places") else {
            panic!("no places")
        };
        let springs = places.class.iter().filter(|c| **c == 109).count();
        println!("{line}  springs {springs}  places {}", places.len());
        let Some(dir) = &out else { continue };
        for show in SHOW {
            let params = &mut graph.nodes.get_mut(&node).unwrap().params;
            params.set("show", ParamValue::Enum(show.into()));
            let Data::Field(f) = get(&graph, "map") else {
                panic!("no map")
            };
            save(&f, dir.join(format!("{name}-{show}.png")));
        }
        let params = &mut graph.nodes.get_mut(&node).unwrap().params;
        params.set("show", ParamValue::Enum("food".into()));
        params.set("values", ParamValue::Enum("place".into()));
        let Data::Field(f) = get(&graph, "map") else {
            panic!("no map")
        };
        save(&f, dir.join(format!("{name}-food-place.png")));
    }
    assert!(far.is_empty(), "{}", far.join("\n"));
}
