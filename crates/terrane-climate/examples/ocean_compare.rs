//! Runs the comparison cases of the ocean port (package N21c) on the worlds that the JavaScript
//! model ran on, and writes the Rust results as JSON for `compare/ocean-compare.py`.
//!
//! Usage: `cargo run -p terrane-climate --example ocean_compare -- <js.json> <out.json> [case ...]`
//! `<js.json>` is the output of `compare/ocean-js.mjs` (it holds the world grid, the geometry
//! and the seed of each case).

use serde_json::{Map, Value, json};
use terrane_climate::constants::STEPS_PER_YEAR;
use terrane_climate::{
    Geometry, Model, Settings, TempestariumGrid, Wind, World, run_year_with_ocean,
};

/// Steps of spin-up before the year and the first day of the year (as `run_year`).
const SPIN_UP_STEPS: u32 = 48;
const YEAR_START_DAY: f64 = 334.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let (src, out) = (
        args.get(1).ok_or("js json")?,
        args.get(2).ok_or("out json")?,
    );
    let js: Value = serde_json::from_str(&std::fs::read_to_string(src)?)?;
    let cases: Vec<String> = if args.len() > 3 {
        args[3..].to_vec()
    } else {
        js.as_object().ok_or("cases")?.keys().cloned().collect()
    };
    let mut results = Map::new();
    for name in cases {
        let c = &js[&name];
        let (world, geo, settings) = setup(c)?;
        let start = std::time::Instant::now();
        let year = run_year_with_ocean(&world, geo, settings, &|| false)?;
        let seconds = start.elapsed().as_secs_f64();
        eprintln!("{name}: one year with the ocean in {seconds:.1} s");
        let end = end_state(&world, geo, settings)?;
        let t = &year.tides;
        let lakes: Vec<Value> = year
            .lakes
            .iter()
            .map(|k| {
                json!({"n": k.cells.len(), "cx": k.centre.0, "cy": k.centre.1, "L": k.length_m,
                       "h": k.depth_m, "T": k.period_s, "tide": k.tide_range_m})
            })
            .collect();
        let seasons: Vec<Value> = year
            .climate
            .seasons
            .iter()
            .zip(&year.seasons)
            .map(|(s, o)| {
                let a = &s.summary;
                json!({"tL": a.land_temperature_c, "tS": a.sea_air_temperature_c,
                       "sst": a.sea_surface_c, "cloud": a.cloud_pct, "rain": a.precipitation_mm,
                       "wind": a.wind_ms, "pmean": a.pressure_hpa,
                       "surge": o.highest_coast_level_m, "deep": o.deep_speed_max_ms,
                       "sst_map": o.sea_surface_c, "drift_u": o.drift_east_ms,
                       "drift_v": o.drift_north_ms.iter().map(|v| -v).collect::<Vec<f32>>()})
            })
            .collect();
        results.insert(
            name,
            json!({
                "seconds": seconds,
                "statics": {"TRNG": t.range_m, "TFORM": t.form_factor, "TUMX": t.max_current_ms,
                            "MIXF": t.mixing, "DU": year.deep_east_ms,
                            "DV": year.deep_north_ms.iter().map(|v| -v).collect::<Vec<f32>>(),
                            "A": t.harmonics, "lakes": lakes,
                            "info": {"dt": t.run.dt_s, "steps": t.run.steps, "dx": t.run.cell_m}},
                "state": end,
                "seasons": seasons,
            }),
        );
    }
    std::fs::write(out, serde_json::to_string(&Value::Object(results))?)?;
    Ok(())
}

/// World, geometry and settings of a case of the JavaScript output.
fn setup(c: &Value) -> Result<(World, Geometry, Settings), Box<dyn std::error::Error>> {
    let rgba: Vec<u8> = c["grid"]
        .as_array()
        .ok_or("grid")?
        .iter()
        .map(|v| v.as_u64().unwrap_or(0) as u8)
        .collect();
    let n = 200;
    let rgb = rgba.chunks(4).map(|p| [p[0], p[1], p[2]]).collect();
    let geo = &c["geo"];
    let num = |v: &Value| v.as_f64().ok_or("number");
    let world = World::from_grid(&TempestariumGrid { n, rgb }, num(&geo["peak"])?)?;
    let geometry = Geometry::new(n, num(&geo["widthKm"])?, num(&geo["lat"])?)?;
    let settings = Settings {
        wind: Wind::Auto,
        prevailing_strength: 1.0,
        seed: c["seed"].as_u64().ok_or("seed")? as u32,
        // the rule of the JavaScript model
        mountain_air: terrane_climate::MountainAir::AllLifted,
    };
    Ok((world, geometry, settings))
}

/// The ocean fields at the end of the model year.
fn end_state(
    world: &World,
    geo: Geometry,
    settings: Settings,
) -> Result<Value, Box<dyn std::error::Error>> {
    let mut model = Model::new_with_ocean(world, geo, settings, &|| false)?;
    let start = (YEAR_START_DAY / 365.0 * f64::from(STEPS_PER_YEAR)).round() as u32 - SPIN_UP_STEPS;
    model.set_clock(start, 0.0);
    model.equilibrate();
    for _ in 0..SPIN_UP_STEPS + STEPS_PER_YEAR {
        model.step();
    }
    let o = model.ocean().ok_or("ocean")?;
    let (uo, vo) = o.surface_current_ms();
    let (uos, vos) = o.drift_current_ms();
    let (lsu, lsv) = o.longshore_current_ms();
    let (ut, vt) = o.tidal_current_ms();
    Ok(
        json!({"t": model.time_step(), "SST": model.sea_surface_c(), "UO": uo, "VO": vo,
              "UOS": uos, "VOS": vos, "LSU": lsu, "LSV": lsv, "UT": ut, "VT": vt,
              "ETA": o.tide_level_m(), "SG": o.wind_set_up_m(), "surge": model.surge_m(),
              "DK": o.deep_factor()}),
    )
}
