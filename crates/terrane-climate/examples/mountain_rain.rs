//! Measures the yearly precipitation on test mountains.
//!
//! Usage: `cargo run -p terrane-climate --example mountain_rain -- <shape> <width km> <latitude>
//! <height m> <grid> [options]`. Shapes: `island` (one mountain in the sea), `plain` (one
//! mountain on a wide plain at 200 m), `ridge` (a long range beside the sea), `plateau` (a wide
//! high plain beside the sea), or a Tempestarium world picture (`tests/data/*.png`, grid 200).
//! Options: `lifted` (the rule of Tempestarium for the air over mountains), `wind=<0.3-1.8>`,
//! `seed=<n>`, `picture=<file.pgm>`.

use terrane_climate::{
    Geometry, MountainAir, Settings, Surface, TempestariumGrid, World, run_year,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().collect();
    let shape = a.get(1).ok_or("shape")?.as_str();
    let width: f64 = a.get(2).ok_or("width")?.parse()?;
    let lat: f64 = a.get(3).ok_or("latitude")?.parse()?;
    let height: f64 = a.get(4).ok_or("height")?.parse()?;
    let n: usize = a.get(5).map_or(Ok(100), |v| v.parse())?;
    let world = world(shape, n, height)?;
    let geo = Geometry::new(n, width, lat)?;
    let mut settings = Settings::default();
    let mut picture_path = None;
    for option in a.iter().skip(6) {
        match option.split_once('=') {
            None if option == "lifted" => settings.mountain_air = MountainAir::AllLifted,
            Some(("wind", v)) => settings.prevailing_strength = v.parse()?,
            Some(("seed", v)) => settings.seed = v.parse()?,
            Some(("picture", v)) => picture_path = Some(v),
            _ => return Err(format!("unknown option {option}").into()),
        }
    }
    let year = run_year(&world, geo, settings, &|| false)?;
    let total: Vec<f64> = (0..n * n)
        .map(|i| {
            year.seasons
                .iter()
                .map(|s| f64::from(s.fields.precipitation_mm[i]))
                .sum()
        })
        .collect();
    let mean_of = |keep: &dyn Fn(usize) -> bool| {
        let v: Vec<f64> = (0..n * n).filter(|&i| keep(i)).map(|i| total[i]).collect();
        v.iter().sum::<f64>() / v.len().max(1) as f64
    };
    let max = total.iter().copied().fold(0.0, f64::max);
    let mut land: Vec<f64> = (0..n * n)
        .filter(|&i| world.surface[i] == Surface::Land)
        .map(|i| total[i])
        .collect();
    land.sort_by(f64::total_cmp);
    let p99 = land[(land.len() - 1) * 99 / 100];
    println!(
        "{:14} {width:5.0} km lat {lat:3.0} {height:5.0} m grid {n:3}: max {max:6.0} p99 {p99:6.0} \
         land {:5.0} high ground {:6.0} low ground {:5.0} sea {:5.0} {}",
        shape.rsplit('/').next().unwrap_or(shape),
        mean_of(&|i| world.surface[i] == Surface::Land),
        mean_of(&|i| f64::from(world.elevation_m[i]) > 0.5 * height),
        mean_of(&|i| world.surface[i] == Surface::Land
            && f64::from(world.elevation_m[i]) < 0.1 * height + 200.0),
        mean_of(&|i| world.surface[i] == Surface::Sea),
        a.get(6..).unwrap_or_default().join(" "),
    );
    if let Some(path) = picture_path {
        picture(path, n, &total)?;
    }
    Ok(())
}

/// The test worlds.
fn world(shape: &str, n: usize, height: f64) -> Result<World, Box<dyn std::error::Error>> {
    if shape.ends_with(".png") {
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(shape)?));
        let mut reader = decoder.read_info()?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or("png size")?];
        reader.next_frame(&mut buf)?;
        let rgb = buf[..n * n * 3]
            .chunks(3)
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        return Ok(World::from_grid(&TempestariumGrid { n, rgb }, height)?);
    }
    let mut surface = Vec::new();
    let mut elevation = Vec::new();
    for i in 0..n * n {
        let x = ((i % n) as f64 + 0.5) / n as f64 - 0.5;
        let y = ((i / n) as f64 + 0.5) / n as f64 - 0.5;
        let bump = |d: f64| {
            let t = (1.0 - d / 0.3).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let r = (x * x + y * y).sqrt();
        let e = match shape {
            "island" => {
                if r < 0.3 {
                    (height * bump(r)).max(1.0)
                } else {
                    0.0
                }
            }
            "plain" => 200.0 + (height - 200.0) * bump(r),
            // A range from north to south; the sea is in the west.
            "ridge" => {
                if x < -0.3 {
                    0.0
                } else {
                    (height * bump(x.abs() * 1.5)).max(50.0)
                }
            }
            // Sea in the west; the ground rises over 15 % of the map to a wide high plain.
            "plateau" => {
                if x < -0.3 {
                    0.0
                } else {
                    (height * ((x + 0.3) / 0.15).clamp(0.0, 1.0)).max(5.0)
                }
            }
            _ => return Err("unknown shape".into()),
        };
        surface.push(if e > 0.0 { Surface::Land } else { Surface::Sea });
        elevation.push(e as f32);
    }
    let depth = surface
        .iter()
        .map(|s| if *s == Surface::Sea { 0.5 } else { 0.0 })
        .collect();
    let plants = surface
        .iter()
        .map(|s| if *s == Surface::Land { 0.6 } else { 0.0 })
        .collect();
    Ok(World::from_parts(n, surface, elevation, depth, plants)?)
}

/// Writes the yearly totals as a grey picture: white is 6000 mm or more.
fn picture(path: &str, n: usize, total: &[f64]) -> std::io::Result<()> {
    let mut out = format!("P5 {n} {n} 255\n").into_bytes();
    out.extend(total.iter().map(|v| (v / 6000.0 * 255.0).min(255.0) as u8));
    std::fs::write(path, out)
}
