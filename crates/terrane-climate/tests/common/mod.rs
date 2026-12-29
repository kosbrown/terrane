//! Fixtures of the comparison with the JavaScript model (made by `compare/run-js.mjs` and
//! `compare/make-fixtures.py`).
#![allow(dead_code)] // each test file uses a part of the helpers

use std::path::PathBuf;

use serde_json::Value;
use terrane_climate::{Geometry, MountainAir, Settings, TempestariumGrid, Wind, World};

/// The comparison cases.
pub const CASES: [&str; 5] = [
    "default",
    "default-ocean",
    "island45",
    "high66",
    "tropic-south",
];

fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

/// The reference results of all cases.
pub fn reference() -> Value {
    let text =
        std::fs::read_to_string(data_dir().join("js-reference.json")).expect("reference json");
    serde_json::from_str(&text).expect("reference parses")
}

/// The world grid of a case.
pub fn grid(name: &str) -> TempestariumGrid {
    let bytes = std::fs::read(data_dir().join(format!("{name}.png"))).expect("grid png");
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("png header");
    let mut buf = vec![0; reader.output_buffer_size().expect("png size")];
    let info = reader.next_frame(&mut buf).expect("png frame");
    assert_eq!(info.color_type, png::ColorType::Rgb);
    let n = info.width as usize;
    let rgb = buf[..n * n * 3]
        .chunks(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    TempestariumGrid { n, rgb }
}

/// World, geometry and settings of a case, as the JavaScript model ran it.
pub fn case(name: &str) -> (World, Geometry, Settings) {
    let r = reference();
    let c = &r[name];
    let geo = &c["geo"];
    let world = World::from_grid(&grid(name), geo["peak"].as_f64().unwrap()).unwrap();
    let geometry = Geometry::new(
        200,
        geo["widthKm"].as_f64().unwrap(),
        geo["lat"].as_f64().unwrap(),
    )
    .unwrap();
    let settings = Settings {
        wind: Wind::Auto,
        prevailing_strength: 1.0,
        seed: c["seed"].as_u64().unwrap() as u32,
        // the rule of the JavaScript model
        mountain_air: MountainAir::AllLifted,
    };
    (world, geometry, settings)
}

/// A smaller test world: Blightmarch box-averaged to `n` cells.
pub fn blightmarch(n: usize) -> World {
    let (world, _, _) = case("default");
    if n == 200 {
        return world;
    }
    let src = 200;
    let pick = |x: usize, y: usize| (y * src / n) * src + x * src / n;
    let cells = n * n;
    let mut surface = Vec::with_capacity(cells);
    let (mut e, mut d, mut v) = (Vec::new(), Vec::new(), Vec::new());
    for y in 0..n {
        for x in 0..n {
            let i = pick(x, y);
            surface.push(world.surface[i]);
            e.push(world.elevation_m[i]);
            d.push(world.sea_depth[i]);
            v.push(world.vegetation[i]);
        }
    }
    World::from_parts(n, surface, e, d, v).unwrap()
}
