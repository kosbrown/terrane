//! Settlements on the main world of the trial (docs/dev/v127/trial), with the whole chain before
//! it: pictures for a person.
//!
//! `TRIAL_OUT=/some/folder cargo test --release -p terrane-nodes --test settlements_trial --
//! --ignored --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{GraphDoc, GraphSnapshot, PortRef};
use terrane_core::ops::fmath;
use terrane_core::params::ParamValue;
use terrane_core::project::spec::GraphSpec;
use terrane_core::region::Region;
use terrane_core::registry::Registry;

const WIRES: &str = "
minerals: resources.mineral_deposits
resources: resources.resource_map
settlements: resources.settlements

water.height -> minerals.height
plants.masks -> minerals.masks
water.height -> resources.height
minerals.masks -> resources.masks
minerals.places -> resources.mineral_places
soil.mask -> resources.soil
climate.rainfall -> resources.rainfall
climate.temperature -> resources.temperature
water.height -> settlements.height
resources.masks -> settlements.masks
minerals.places -> settlements.mineral_places
";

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
        let v = |c| {
            f.get(x, h - 1 - y, if f.channels == 1 { 0 } else { c })
                .unwrap()
        };
        image::Rgb([0, 1, 2].map(|c| (srgb(v(c)) * 255.0).round() as u8))
    });
    img.save(path).unwrap();
}

#[test]
#[ignore = "writes pictures for a person"]
fn settlements_on_the_main_world() {
    let Some(out) = std::env::var_os("TRIAL_OUT").map(PathBuf::from) else {
        return;
    };
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/dev/v127/trial");
    let mut registry = Registry::new();
    terrane_nodes::register_all(&mut registry);
    let registry = Arc::new(registry);
    let text = std::fs::read_to_string(root.join("main.tspec")).unwrap();
    let spec = GraphSpec::parse(&(text + WIRES)).unwrap();
    let project = spec.to_project(&registry).unwrap();
    let mut graph = project.graph;
    let mut nodes = graph.nodes.iter();
    let node = *nodes
        .find(|(_, n)| n.type_id == "resources.settlements")
        .unwrap()
        .0;
    let engine = Engine::new(registry, Budget::new(8 << 30));
    let opts = EvalOpts {
        world: project.world.clone(),
        ..EvalOpts::build(1024)
    };
    let get = |g: &GraphDoc, port: &str, region: Region| {
        let r = engine.evaluate_full(
            &GraphSnapshot::new(g.clone(), 0),
            &PortRef::new(node, port),
            region,
            &opts,
            &CancelToken::new(),
        );
        r.result.unwrap()
    };
    let whole = project.world.grid_region(1024);
    for years in [200.0, 400.0, 600.0, 800.0] {
        let params = &mut graph.nodes.get_mut(&node).unwrap().params;
        params.set("years", ParamValue::Float(years));
        for port in ["map", "fields", "forest_left"] {
            let Data::Field(f) = get(&graph, port, whole) else {
                panic!("{port} is no field")
            };
            let mean = f.data().iter().map(|v| f64::from(*v)).sum::<f64>();
            println!("{years} {port} mean {:.3}", mean / f.data().len() as f64);
            save(&f, out.join(format!("main-{years}-{port}.png")));
        }
        let Data::Points(places) = get(&graph, "places", whole) else {
            panic!("no places")
        };
        println!("{years}: {} places", places.len());
        // the place nearest to the middle, from near: 4 m and 8 m pixels
        let far = |p: &&[f64; 2]| (p[0] - 8192.0).hypot(p[1] - 8192.0);
        let middle = (places.pos.iter())
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .unwrap();
        for px in [4.0, 8.0] {
            let q = middle.map(|v| (v / px).floor() as i64 - 400);
            let r = Region::on_grid(px, q[0], q[1], 800, 800);
            if let Data::Field(f) = get(&graph, "map", r) {
                save(&f, out.join(format!("main-{years}-near-{px}m.png")));
            }
        }
    }
}
