//! The port against the JavaScript model: seasonal means of the comparison cases agree within
//! the stated tolerance (plan 5.1, N21a). The reference values come from Tempestarium run
//! headless in Chromium with the same world, geometry and seed (`compare/run-js.mjs`).
#![allow(clippy::unwrap_used)] // test code

mod common;

use serde_json::Value;
use terrane_climate::{SeasonSummary, SeasonalClimate, run_year};

/// One compared quantity: the key of the reference and the value of the port.
struct Quantity {
    key: &'static str,
    label: &'static str,
    value: fn(&SeasonSummary) -> f64,
}

/// The compared quantities.
const QUANTITIES: [Quantity; 12] = [
    Quantity {
        key: "tL",
        label: "air over land, degC",
        value: |s| s.land_temperature_c,
    },
    Quantity {
        key: "tS",
        label: "air over sea, degC",
        value: |s| s.sea_air_temperature_c,
    },
    Quantity {
        key: "sst",
        label: "sea surface, degC",
        value: |s| s.sea_surface_c,
    },
    Quantity {
        key: "frost",
        label: "land below 0 degC, %",
        value: |s| s.frost_pct,
    },
    Quantity {
        key: "wind",
        label: "mean wind, m/s",
        value: |s| s.wind_ms,
    },
    Quantity {
        key: "pmean",
        label: "mean pressure, hPa",
        value: |s| s.pressure_hpa,
    },
    Quantity {
        key: "cloud",
        label: "cloud cover, %",
        value: |s| s.cloud_pct,
    },
    Quantity {
        key: "rh",
        label: "humidity, %",
        value: |s| s.humidity_pct,
    },
    Quantity {
        key: "wetL",
        label: "land wet at a time, %",
        value: |s| s.wet_land_pct,
    },
    Quantity {
        key: "snowL",
        label: "land under snow, %",
        value: |s| s.snow_cover_pct,
    },
    Quantity {
        key: "snowFrac",
        label: "falls as snow, %",
        value: |s| s.snow_share_pct,
    },
    Quantity {
        key: "rain",
        label: "land precipitation, mm",
        value: |s| s.precipitation_mm,
    },
];

/// Largest allowed difference of each quantity, in its own unit (degC, %, m/s, hPa, mm).
/// The measured largest difference over all cases and seasons is 2.8e-4 (island45, autumn,
/// land wet at a time, %: one cell in one sample); the port keeps the order of the arithmetic
/// of the source, and the rest comes from the last bit of `exp`, `pow` and `atan2` (Rust libm
/// against V8). The tolerance is about 35 times the measured difference.
const TOLERANCE: f64 = 0.01;

fn run_case(name: &str) -> SeasonalClimate {
    let (world, geo, settings) = common::case(name);
    run_year(&world, geo, settings, &|| false).unwrap()
}

/// Rows of (season and quantity, reference, port).
fn compare(name: &str, port: &SeasonalClimate) -> Vec<(String, f64, f64)> {
    let reference = common::reference();
    let seasons = reference[name]["seasons"].as_array().unwrap();
    let mut rows = Vec::new();
    for js in seasons {
        let s = js["s"].as_u64().unwrap() as usize;
        let summary = &port.seasons[s].summary;
        for q in &QUANTITIES {
            let want = js[q.key].as_f64().unwrap();
            let got = (q.value)(summary);
            let season = port.seasons[s].season.name();
            rows.push((format!("{season:6} {:26}", q.label), want, got));
        }
    }
    rows
}

/// Correlation of the land precipitation maps (20 x 20 block means) of port and reference.
fn rain_map_correlation(name: &str, port: &SeasonalClimate, season: usize) -> f64 {
    let reference = common::reference();
    let js = reference[name]["seasons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["s"].as_u64() == Some(season as u64))
        .unwrap();
    let blocks: &Vec<Value> = js["rain_blocks"].as_array().unwrap();
    let (world, _, _) = common::case(name);
    let precip = &port.seasons[season].fields.precipitation_mm;
    let mut pairs = Vec::new();
    for (b, v) in blocks.iter().enumerate() {
        let Some(want) = v.as_f64() else { continue };
        let (bx, by) = (b % 20, b / 20);
        let (mut sum, mut count) = (0.0, 0.0);
        for y in by * 10..by * 10 + 10 {
            for x in bx * 10..bx * 10 + 10 {
                let i = y * 200 + x;
                if world.surface[i] == terrane_climate::Surface::Land {
                    sum += f64::from(precip[i]);
                    count += 1.0;
                }
            }
        }
        pairs.push((want, sum / count));
    }
    correlation(&pairs)
}

fn correlation(pairs: &[(f64, f64)]) -> f64 {
    let n = pairs.len() as f64;
    let (ma, mb) = (
        pairs.iter().map(|p| p.0).sum::<f64>() / n,
        pairs.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for &(a, b) in pairs {
        ab += (a - ma) * (b - mb);
        aa += (a - ma) * (a - ma);
        bb += (b - mb) * (b - mb);
    }
    ab / (aa * bb).sqrt()
}

/// Smallest allowed correlation of the land precipitation maps (measured: 1.000000 in all
/// cases and seasons).
const MIN_RAIN_CORRELATION: f64 = 0.9999;

fn check(name: &str) {
    let port = run_case(name);
    let mut failed = Vec::new();
    println!("case {name}: quantity, reference (JS), port (Rust), difference");
    for (label, want, got) in compare(name, &port) {
        let diff = got - want;
        let ok = diff.abs() <= TOLERANCE;
        println!(
            "  {label} {want:9.3} {got:9.3} {diff:+10.2e} {}",
            if ok { "" } else { "FAIL" }
        );
        if !ok {
            failed.push(label);
        }
    }
    for s in 0..4 {
        let r = rain_map_correlation(name, &port, s);
        println!("  precipitation map correlation, season {s}: {r:.6}");
        if r < MIN_RAIN_CORRELATION {
            failed.push(format!("rain map season {s}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{name}: outside the tolerance: {failed:?}"
    );
}

#[test]
fn default_world_agrees_with_the_javascript_model() {
    check("default");
}

#[test]
fn island_at_45_north_agrees_with_the_javascript_model() {
    check("island45");
}

#[test]
fn high_latitude_world_agrees_with_the_javascript_model() {
    check("high66");
}

#[test]
fn southern_tropics_agree_with_the_javascript_model() {
    check("tropic-south");
}
