//! Comparison of the ocean port (package N21c) with the JavaScript model.
//!
//! The reference (`tests/data/js-ocean-reference.json`) comes from `compare/ocean-js.mjs` and
//! `compare/ocean-compare.py`: the four-season table with the ocean on, and 20 x 20 block means
//! of the tidal range, tidal mixing, fastest tidal current, deep current speed, and of the
//! seasonal sea surface temperature and wind drift. The cell-by-cell comparison of the full
//! fields is in the handoff note `docs/dev/handoff/N21c.md`.

#![allow(clippy::unwrap_used)] // test code

mod common;

use serde_json::Value;
use terrane_climate::{
    Geometry, MountainAir, OceanClimate, Settings, Surface, Wind, World, ocean::depth_m,
    run_year_with_ocean,
};

/// Largest allowed difference of the table rows, in their own unit (degC, %, mm, m/s, hPa, m).
/// Measured: at most 3e-7 (default-ocean, precipitation); see the handoff note.
const TABLE_TOLERANCE: f64 = 0.01;
/// Largest allowed difference of a block mean, in the unit of the field. Measured: at most
/// 1e-6 (sea surface temperature, the f32 rounding of the seasonal mean).
const BLOCK_TOLERANCE: f64 = 1e-4;

const BLOCK: usize = 10;
const N: usize = 200;

fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/js-ocean-reference.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("ocean reference")).expect("json")
}

fn case(name: &str) -> (World, Geometry, Settings, Value) {
    let r = reference();
    let c = r[name].clone();
    let grid_name = c["grid"]
        .as_str()
        .unwrap()
        .trim_end_matches(".png")
        .to_string();
    let geo = &c["geo"];
    let world = World::from_grid(&common::grid(&grid_name), geo["peak"].as_f64().unwrap()).unwrap();
    let geometry = Geometry::new(
        N,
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
    (world, geometry, settings, c)
}

/// Block means of `field` over the cells where `keep` is true (as `ocean-compare.py`).
fn blocks(field: &[f32], keep: &dyn Fn(usize) -> bool) -> Vec<Option<f64>> {
    let mut out = Vec::new();
    for by in (0..N).step_by(BLOCK) {
        for bx in (0..N).step_by(BLOCK) {
            let (mut sum, mut count) = (0.0, 0.0);
            for y in by..by + BLOCK {
                for x in bx..bx + BLOCK {
                    let i = y * N + x;
                    if keep(i) {
                        sum += f64::from(field[i]);
                        count += 1.0;
                    }
                }
            }
            out.push((count > 0.0).then(|| sum / count));
        }
    }
    out
}

/// The table rows: (label, reference, port).
fn table(port: &OceanClimate, reference: &Value) -> Vec<(String, f64, f64)> {
    let mut rows = Vec::new();
    for (label, want) in reference["table"].as_object().unwrap() {
        let mut parts = label.split(' ');
        let (_, s, key) = (parts.next(), parts.next().unwrap(), parts.next().unwrap());
        let s: usize = s.parse().unwrap();
        let (a, o) = (&port.climate.seasons[s].summary, &port.seasons[s]);
        let got = match key {
            "tL" => a.land_temperature_c,
            "tS" => a.sea_air_temperature_c,
            "sst" => a.sea_surface_c,
            "cloud" => a.cloud_pct,
            "rain" => a.precipitation_mm,
            "wind" => a.wind_ms,
            "pmean" => a.pressure_hpa,
            "surge" => o.highest_coast_level_m.unwrap_or(-1e9),
            "deep" => o.deep_speed_max_ms,
            other => panic!("unknown table row {other}"),
        };
        rows.push((label.clone(), want.as_f64().unwrap(), got));
    }
    rows
}

fn check(name: &str) {
    let (world, geo, settings, reference) = case(name);
    let port = run_year_with_ocean(&world, geo, settings, &|| false).unwrap();
    assert_eq!(
        port.lakes.len() as u64,
        reference["lakes"].as_u64().unwrap()
    );
    assert_eq!(
        port.tides.run.steps as u64,
        reference["tide_steps"].as_u64().unwrap()
    );
    let mut worst = 0.0f64;
    for (label, want, got) in table(&port, &reference) {
        let d = (got - want).abs();
        worst = worst.max(d);
        assert!(d <= TABLE_TOLERANCE, "{name} {label}: JS {want} Rust {got}");
    }
    let sea = |i: usize| world.surface[i] == Surface::Sea;
    let wet = |i: usize| world.surface[i] != Surface::Land;
    let deep_speed: Vec<f32> = port
        .deep_east_ms
        .iter()
        .zip(&port.deep_north_ms)
        .map(|(&u, &v)| terrane_core::ops::fmath::hypot(u, v))
        .collect();
    let south = |v: &[f32]| v.iter().map(|&x| -x).collect::<Vec<f32>>();
    let mut fields: Vec<(String, Vec<Option<f64>>)> = vec![
        ("range".into(), blocks(&port.tides.range_m, &sea)),
        ("mixing".into(), blocks(&port.tides.mixing, &sea)),
        (
            "max_current".into(),
            blocks(&port.tides.max_current_ms, &sea),
        ),
        ("deep_speed".into(), blocks(&deep_speed, &sea)),
    ];
    for (s, o) in port.seasons.iter().enumerate() {
        fields.push((format!("sst_{s}"), blocks(&o.sea_surface_c, &wet)));
        fields.push((format!("drift_u_{s}"), blocks(&o.drift_east_ms, &sea)));
        fields.push((
            format!("drift_v_{s}"),
            blocks(&south(&o.drift_north_ms), &sea),
        ));
    }
    for (key, got) in fields {
        let want = reference["blocks"][&key].as_array().unwrap();
        for (b, (w, g)) in want.iter().zip(&got).enumerate() {
            match (w.as_f64(), g) {
                (Some(w), Some(g)) => {
                    // the reference keeps 6 decimals
                    let d = (g - w).abs();
                    worst = worst.max(d);
                    assert!(
                        d <= BLOCK_TOLERANCE + 5e-7,
                        "{name} {key} block {b}: JS {w} Rust {g}"
                    );
                }
                (None, None) => {}
                _ => panic!("{name} {key} block {b}: sea cells differ"),
            }
        }
    }
    eprintln!("{name}: largest difference {worst:.2e}");
}

#[test]
fn default_world_with_the_ocean_agrees_with_javascript() {
    check("default-ocean");
}

#[test]
fn small_island_with_the_ocean_agrees_with_javascript() {
    check("island45-ocean");
}

#[test]
fn high_latitude_with_the_ocean_agrees_with_javascript() {
    check("high66-ocean");
}

#[test]
fn southern_tropics_with_the_ocean_agree_with_javascript() {
    check("tropic-south-ocean");
}

#[test]
fn depth_index_follows_the_source() {
    assert_eq!(depth_m(0.5), 15.0 + 2985.0 * 0.25);
}
