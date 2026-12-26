//! The ocean option of the climate kernel (package N21c) as a caller uses it: the same bits for
//! every thread count (plan 2.9, Rule 2), the effect on the sea surface, the outputs, other grid
//! sizes and cancelling.
#![allow(clippy::unwrap_used)] // test code

mod common;

use terrane_climate::{
    ClimateError, Geometry, Model, Settings, Surface, Wind, World, run_year_with_ocean,
};
use terrane_core::eval::threads::EvalPool;

fn small_world() -> (World, Geometry) {
    (
        common::blightmarch(100),
        Geometry::new(100, 1560.0, 42.0).unwrap(),
    )
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

/// Ocean state and sea surface after `steps` steps from an equilibrated start.
fn run_steps(world: &World, geo: Geometry, settings: Settings, steps: u32) -> Vec<u32> {
    let mut model = Model::new_with_ocean(world, geo, settings, &|| false).unwrap();
    model.equilibrate();
    for _ in 0..steps {
        model.step();
    }
    let o = model.ocean().unwrap();
    let mut out = bits(model.sea_surface_c());
    for (u, v) in [
        o.drift_current_ms(),
        o.tidal_current_ms(),
        o.surface_current_ms(),
    ] {
        out.extend(bits(u));
        out.extend(bits(v));
    }
    out.extend(bits(o.tide_level_m()));
    out.extend(bits(&model.surge_m().unwrap()));
    out.extend(bits(&o.tides().range_m));
    out.extend(bits(model.air_temperature_c()));
    out
}

#[test]
fn every_thread_count_gives_the_same_bits_with_the_ocean() {
    let (world, geo) = small_world();
    let settings = Settings {
        seed: 5,
        wind: Wind::From { degrees: 230.0 },
        ..Settings::default()
    };
    let results: Vec<Vec<u32>> = [1, 2, 4, 7]
        .iter()
        .map(|&threads| {
            let pool = EvalPool::new("ocean-test", threads, 0).unwrap();
            pool.install(|| run_steps(&world, geo, settings, 60))
        })
        .collect();
    for (r, threads) in results.iter().zip([1, 2, 4, 7]).skip(1) {
        assert!(r == &results[0], "{threads} threads differ from 1 thread");
    }
}

#[test]
fn the_ocean_moves_the_sea_surface_and_a_model_without_it_has_no_ocean() {
    let (world, geo) = small_world();
    let settings = Settings::default();
    let mut plain = Model::new(&world, geo, settings).unwrap();
    let mut ocean = Model::new_with_ocean(&world, geo, settings, &|| false).unwrap();
    assert!(plain.ocean().is_none());
    assert!(plain.surge_m().is_none());
    plain.equilibrate();
    ocean.equilibrate();
    for _ in 0..30 {
        plain.step();
        ocean.step();
    }
    let sea: Vec<usize> = (0..world.surface.len())
        .filter(|&i| world.surface[i] == Surface::Sea)
        .collect();
    let moved = sea
        .iter()
        .filter(|&&i| plain.sea_surface_c()[i] != ocean.sea_surface_c()[i])
        .count();
    // early in a run the sea surface is nearly the same along a row, so the current changes it
    // only where it brings water from another row or where the tide mixes the shelf sea
    assert!(moved > 0, "no sea cell of {} changed", sea.len());
}

#[test]
fn ocean_outputs_are_finite_and_in_range() {
    let (world, geo) = small_world();
    let mut model = Model::new_with_ocean(&world, geo, Settings::default(), &|| false).unwrap();
    model.equilibrate();
    for _ in 0..12 {
        model.step();
    }
    let o = model.ocean().unwrap();
    let t = o.tides();
    let land = |i: usize| world.surface[i] == Surface::Land;
    for i in 0..world.surface.len() {
        assert!(t.range_m[i].is_finite() && t.range_m[i] >= 0.0);
        assert!((0.0..=1.0).contains(&t.mixing[i]));
        if land(i) {
            assert_eq!(t.range_m[i], 0.0);
            assert_eq!(o.drift_current_ms().0[i], 0.0);
        }
    }
    let surge = model.surge_m().unwrap();
    assert!(surge.iter().all(|s| s.is_finite() && s.abs() < 5.0));
    let (du, dv) = o.deep_current_ms();
    assert!(
        du.iter()
            .zip(dv)
            .all(|(&u, &v)| terrane_core::ops::fmath::hypot(u, v) <= 0.12 + 1e-6)
    );
    assert!(t.range_m.iter().any(|&r| r > 0.1), "the sea has a tide");
    assert!(!o.coast_cells().is_empty());
    for lake in o.lakes() {
        assert!(lake.period_s > 0.0 && lake.depth_m >= 1.5);
    }
}

#[test]
fn a_whole_year_with_the_ocean_gives_seasonal_sea_fields() {
    let (world, geo) = small_world();
    let year = run_year_with_ocean(&world, geo, Settings::default(), &|| false).unwrap();
    assert_eq!(year.seasons.len(), 4);
    let sea: Vec<usize> = (0..world.surface.len())
        .filter(|&i| world.surface[i] == Surface::Sea)
        .collect();
    let summer = &year.seasons[1];
    let winter = &year.seasons[3];
    let mean = |v: &[f32]| sea.iter().map(|&i| f64::from(v[i])).sum::<f64>() / sea.len() as f64;
    assert!(mean(&summer.sea_surface_c) > mean(&winter.sea_surface_c) + 2.0);
    assert!(summer.drift_speed_ms > 0.0 && summer.tidal_speed_ms > 0.0);
    assert!(
        year.seasons
            .iter()
            .all(|s| s.highest_coast_level_m.is_some())
    );
}

#[test]
fn other_grid_sizes_run() {
    let world = common::blightmarch(160);
    let geo = Geometry::new(160, 1560.0, 42.0).unwrap();
    let mut model = Model::new_with_ocean(&world, geo, Settings::default(), &|| false).unwrap();
    model.equilibrate();
    for _ in 0..6 {
        model.step();
    }
    let o = model.ocean().unwrap();
    assert!(o.tides().range_m.iter().any(|&r| r > 0.1));
    assert!(model.sea_surface_c().iter().all(|t| t.is_finite()));
}

#[test]
fn the_tide_solver_can_be_cancelled() {
    let (world, geo) = small_world();
    let err = Model::new_with_ocean(&world, geo, Settings::default(), &|| true)
        .err()
        .unwrap();
    assert_eq!(err, ClimateError::Cancelled);
}
