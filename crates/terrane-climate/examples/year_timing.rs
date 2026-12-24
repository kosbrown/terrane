//! Measures the time of one model year (1825 steps plus 48 steps of spin-up) on a test world.
//!
//! Usage: `cargo run -p terrane-climate --example year_timing -- <grid 100-400> <threads>`.
//! The world is the Tempestarium default (Blightmarch, 1560 km at 42N), sampled to the grid.

use std::time::Instant;

use terrane_climate::{Geometry, Settings, Surface, TempestariumGrid, World, run_year};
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
    let pool = EvalPool::new("climate-timing", threads, 0)?;
    let start = Instant::now();
    let climate = pool.install(|| run_year(&world, geo, Settings::default(), &|| false))?;
    let seconds = start.elapsed().as_secs_f64();
    println!("grid {n}, {threads} threads: one year in {seconds:.1} s");
    for s in &climate.seasons {
        let a = &s.summary;
        println!(
            "  {:6} land {:6.2} degC, precipitation {:6.1} mm, snow cover {:5.1} %",
            s.season.name(),
            a.land_temperature_c,
            a.precipitation_mm,
            a.snow_cover_pct
        );
    }
    Ok(())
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
