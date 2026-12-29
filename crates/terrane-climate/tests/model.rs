//! The climate kernel as a caller uses it: settings, errors, steps, a whole year, the same
//! bits for every thread count (plan 2.9, Rule 2) and for the same seed.
#![allow(clippy::unwrap_used)] // test code

mod common;

use terrane_climate::{
    ClimateError, Geometry, Model, Season, Settings, Surface, Wind, World, run_year,
};
use terrane_core::eval::threads::EvalPool;

/// A short run: the default world, box-sampled to 100 cells.
fn small_world() -> (World, Geometry) {
    (
        common::blightmarch(100),
        Geometry::new(100, 1560.0, 42.0).unwrap(),
    )
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

/// State of a model after `steps` steps from an equilibrated start.
fn run_steps(world: &World, geo: Geometry, settings: Settings, steps: u32) -> Vec<u32> {
    let mut model = Model::new(world, geo, settings).unwrap();
    model.equilibrate();
    for _ in 0..steps {
        model.step();
    }
    let mut out = bits(model.air_temperature_c());
    out.extend(bits(model.precipitation_mm_h()));
    out.extend(bits(model.cloud_cover()));
    out.extend(bits(model.pressure_hpa()));
    out
}

#[test]
fn settings_out_of_range_are_refused() {
    let low = Settings {
        prevailing_strength: 0.1,
        ..Settings::default()
    };
    assert_eq!(low.check(), Err(ClimateError::PrevailingStrength(0.1)));
    let nan = Settings {
        wind: Wind::From { degrees: f64::NAN },
        ..Settings::default()
    };
    assert!(matches!(nan.check(), Err(ClimateError::WindDirection(_))));
    assert_eq!(Settings::default().check(), Ok(()));
}

#[test]
fn world_of_the_wrong_size_is_refused() {
    let (world, _) = small_world();
    let geo = Geometry::new(200, 1560.0, 42.0).unwrap();
    let err = Model::new(&world, geo, Settings::default()).err().unwrap();
    assert_eq!(
        err,
        ClimateError::WorldSize {
            expected: 40_000,
            got: 10_000
        }
    );
}

#[test]
fn a_step_advances_the_clock_by_half_an_hour() {
    let (world, geo) = small_world();
    let mut model = Model::new(&world, geo, Settings::default()).unwrap();
    model.equilibrate();
    let hour = model.hour();
    model.step();
    assert_eq!(model.time_step(), 1);
    assert_eq!(model.geometry().n, 100);
    assert_eq!(model.hour(), hour + 0.5);
    assert!(model.air_temperature_c().iter().all(|t| t.is_finite()));
    assert_eq!(model.snow_mm().len(), 100 * 100);
    assert_eq!(model.wind_ms().0.len(), 100 * 100);
}

#[test]
fn seasons_are_local_south_of_the_equator() {
    let world = common::blightmarch(100);
    let north = Model::new(
        &world,
        Geometry::new(100, 1560.0, 42.0).unwrap(),
        Settings::default(),
    )
    .unwrap();
    let south = Model::new(
        &world,
        Geometry::new(100, 1560.0, -42.0).unwrap(),
        Settings::default(),
    )
    .unwrap();
    let january = 15.0;
    assert_eq!(north.season_of(january), 3);
    assert_eq!(south.season_of(january), 1);
}

#[test]
fn same_seed_gives_the_same_bits_and_another_seed_does_not() {
    let (world, geo) = small_world();
    let settings = Settings {
        seed: 7,
        ..Settings::default()
    };
    let a = run_steps(&world, geo, settings, 60);
    let b = run_steps(&world, geo, settings, 60);
    assert_eq!(a, b);
    let c = run_steps(
        &world,
        geo,
        Settings {
            seed: 8,
            ..settings
        },
        60,
    );
    assert_ne!(a, c);
}

#[test]
fn every_thread_count_gives_the_same_bits() {
    let (world, geo) = small_world();
    let settings = Settings {
        seed: 3,
        wind: Wind::From { degrees: 250.0 },
        ..Settings::default()
    };
    let results: Vec<Vec<u32>> = [1, 2, 4, 7]
        .iter()
        .map(|&threads| {
            let pool = EvalPool::new("climate-test", threads, 0).unwrap();
            pool.install(|| run_steps(&world, geo, settings, 120))
        })
        .collect();
    for (r, threads) in results.iter().zip([1, 2, 4, 7]).skip(1) {
        assert!(r == &results[0], "{threads} threads differ from 1 thread");
    }
}

#[test]
fn a_whole_year_has_the_same_bits_with_1_and_7_threads() {
    let (world, geo) = small_world();
    let settings = Settings {
        seed: 11,
        ..Settings::default()
    };
    let run = |threads| {
        let pool = EvalPool::new("climate-year", threads, 0).unwrap();
        pool.install(|| run_year(&world, geo, settings, &|| false).unwrap())
    };
    let one = run(1);
    let seven = run(7);
    assert!(one == seven, "a year with 7 threads differs from 1 thread");
    assert_eq!(one.seasons.len(), 4);
    let winter = &one.seasons[3];
    let summer = &one.seasons[1];
    assert!(summer.summary.land_temperature_c > winter.summary.land_temperature_c + 5.0);
    assert!(
        winter
            .fields
            .precipitation_mm
            .iter()
            .all(|p| p.is_finite() && *p >= 0.0)
    );
}

#[test]
fn a_cancelled_run_stops_with_an_error() {
    let (world, geo) = small_world();
    let calls = std::sync::atomic::AtomicU32::new(0);
    let cancel = || calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 10;
    let err = run_year(&world, geo, Settings::default(), &cancel)
        .err()
        .unwrap();
    assert_eq!(err, ClimateError::Cancelled);
}

#[test]
fn the_largest_grid_runs() {
    let world = common::blightmarch(400);
    let geo = Geometry::new(400, 1560.0, 42.0).unwrap();
    let state = run_steps(&world, geo, Settings::default(), 4);
    assert!(state.iter().all(|b| f32::from_bits(*b).is_finite()));
}

#[test]
fn seasons_come_in_model_order_with_english_names() {
    let names: Vec<&str> = Season::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(names, ["Spring", "Summer", "Autumn", "Winter"]);
}

/// Yearly precipitation, mm, on one round mountain in the sea: a map of 200 km at `lat`, the
/// mountain 120 km wide and `height_m` high.
fn mountain_year(height_m: f64, lat: f64) -> Vec<f64> {
    let n = 100;
    let (mut surface, mut elevation) = (Vec::new(), Vec::new());
    for i in 0..n * n {
        let x = ((i % n) as f64 + 0.5) / n as f64 - 0.5;
        let y = ((i / n) as f64 + 0.5) / n as f64 - 0.5;
        let t = (1.0 - (x * x + y * y).sqrt() / 0.3).max(0.0);
        surface.push(if t > 0.0 { Surface::Land } else { Surface::Sea });
        elevation.push((height_m * t * t * (3.0 - 2.0 * t)) as f32);
    }
    let per_cell = |land: f32, sea: f32| -> Vec<f32> {
        let of = |s: &Surface| if *s == Surface::Land { land } else { sea };
        surface.iter().map(of).collect()
    };
    let (depth, plants) = (per_cell(0.0, 0.5), per_cell(0.6, 0.0));
    let world = World::from_parts(n, surface, elevation, depth, plants).unwrap();
    let geo = Geometry::new(n, 200.0, lat).unwrap();
    let year = run_year(&world, geo, Settings::default(), &|| false).unwrap();
    (0..n * n)
        .map(|i| {
            let of = |s: &terrane_climate::SeasonMeans| f64::from(s.fields.precipitation_mm[i]);
            year.seasons.iter().map(of).sum()
        })
        .collect()
}

/// The wettest places of the Earth get about 11,000 to 12,000 mm in a year. Without the limit of
/// the climb, the mountain of 2,500 m got 18,400 mm here and the one of 5,000 m got 42,600 mm.
#[test]
fn high_mountains_get_a_believable_amount_of_rain() {
    let wettest = |height_m| mountain_year(height_m, 0.0).into_iter().fold(0.0, f64::max);
    let (low, middle, high) = (wettest(500.0), wettest(2500.0), wettest(5000.0));
    println!("wettest: {low:.0} mm at 500 m, {middle:.0} mm at 2500 m, {high:.0} mm at 5000 m");
    // a mountain still gets more rain than a hill
    assert!(middle > 1.5 * low, "{low} {middle}");
    assert!((3000.0..8000.0).contains(&middle), "{middle}");
    assert!(high < 8000.0, "{high}");
}
