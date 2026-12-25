//! Measures the ocean of package N21c: the time of the tide solver (once per world) and of one
//! model year with the ocean, and the peak memory, on the default world sampled to a grid.
//!
//! Usage: `cargo run -p terrane-climate --example ocean_timing -- <grid 100-400> <threads>`.

use std::time::Instant;

use terrane_climate::{
    Geometry, Model, Settings, Surface, TempestariumGrid, World, run_year_with_ocean,
};
use terrane_core::eval::threads::EvalPool;

const WIDTH_KM: f64 = 1560.0;
const CENTRE_LAT: f64 = 42.0;
const PEAK_M: f64 = 2800.0;
const SOURCE_GRID: usize = 200;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).map_or(Ok(200), |a| a.parse())?;
    let threads: u32 = args.get(2).map_or(Ok(4), |a| a.parse())?;
    let world = sampled_world(n)?;
    let geo = Geometry::new(n, WIDTH_KM, CENTRE_LAT)?;
    let pool = EvalPool::new("ocean-timing", threads, 0)?;
    let start = Instant::now();
    let model =
        pool.install(|| Model::new_with_ocean(&world, geo, Settings::default(), &|| false))?;
    let tide_s = start.elapsed().as_secs_f64();
    let run = model.ocean().ok_or("ocean")?.tides().run;
    drop(model);
    let start = Instant::now();
    let year = pool.install(|| run_year_with_ocean(&world, geo, Settings::default(), &|| false))?;
    let year_s = start.elapsed().as_secs_f64();
    println!(
        "grid {n}, {threads} threads: tide solver {tide_s:.1} s ({} steps of {:.1} s on {:.0} m cells), \
         year with the ocean {year_s:.1} s, peak memory {}",
        run.steps,
        run.dt_s,
        run.cell_m,
        peak_memory()
    );
    for s in &year.seasons {
        println!(
            "  {:6} drift {:.3} m/s, tidal current {:.3} m/s, highest coast level {:.2} m",
            s.season.name(),
            s.drift_speed_ms,
            s.tidal_speed_ms,
            s.highest_coast_level_m.unwrap_or(0.0)
        );
    }
    Ok(())
}

/// Peak resident memory of this process (`VmHWM`), as Linux reports it.
fn peak_memory() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM"))
                .map(|l| l.trim_start_matches("VmHWM:").trim().to_string())
        })
        .unwrap_or_else(|| "unknown".into())
}

/// The default world, nearest-sampled from its 200-cell grid to `n` cells.
fn sampled_world(n: usize) -> Result<World, Box<dyn std::error::Error>> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/default.png");
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?));
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("png size")?];
    reader.next_frame(&mut buf)?;
    let rgb = buf
        .chunks(3)
        .take(SOURCE_GRID * SOURCE_GRID)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    let world = World::from_grid(
        &TempestariumGrid {
            n: SOURCE_GRID,
            rgb,
        },
        PEAK_M,
    )?;
    let pick = |x: usize, y: usize| (y * SOURCE_GRID / n) * SOURCE_GRID + x * SOURCE_GRID / n;
    let cells: Vec<usize> = (0..n * n).map(|i| pick(i % n, i / n)).collect();
    let surface: Vec<Surface> = cells.iter().map(|&i| world.surface[i]).collect();
    let elevation = cells.iter().map(|&i| world.elevation_m[i]).collect();
    let depth = cells.iter().map(|&i| world.sea_depth[i]).collect();
    let vegetation = cells.iter().map(|&i| world.vegetation[i]).collect();
    Ok(World::from_parts(n, surface, elevation, depth, vegetation)?)
}
