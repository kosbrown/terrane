//! Clay, stone, peat and the salt of the sea: values of the ground on the grid S. All are
//! estimates. Ore amount does not change them.

use super::numbers::STONE_OF_ROCK;
use super::rocks::wpos;
use super::{MineralSettings, Minerals};
use crate::land::{Cancel, Land, down, reach_m, up};
use crate::names::rock;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::noise::simplex::simplex2_h;
use terrane_core::noise::value::{Freq, KeyHash, NoiseKey, lattice2};
use terrane_core::ops::{distance, par};

const SALT_CLAY: u32 = 0x524F_0020;
/// Wave length of the clay patches (m).
const CLAY_WAVE_M: f32 = 1000.0;
/// A stream with more ground than this behind it (km2) leaves clay, and no peat.
const STREAM_KM2: f32 = 5.0;
/// "Near water" for clay (m) in a world of 8 km and more.
const CLAY_NEAR_M: f64 = 500.0;
/// The salt of the sea: height above the sea (m), slope (degrees), distance in cells and m.
const SEA_SALT_BELOW_M: f32 = 6.0;
const SEA_SALT_SLOPE_DEG: f32 = 2.5;
const SEA_SALT_CELLS: f64 = 3.0;
const SEA_SALT_NEAR_M: f64 = 100.0;

/// The most evaporation in a year (mm) at a mean temperature: PET of [`crate::land`].
fn pet(t: f32) -> f64 {
    58.93 * f64::from(t).clamp(0.0, 30.0)
}

/// Distance (m) to the nearest cell of `on`, at most `band`.
fn distance_to(land: &Land, on: impl Fn(usize) -> bool, band: f64) -> Result<Field, NodeError> {
    let seeds: Vec<f32> = (0..land.len()).map(|i| f32::from(on(i))).collect();
    let mask = Field::from_vec(FieldKind::Mask, land.region, 1, &seeds)?;
    distance::edt_banded(&mask, land.region, 0.5, band)
}

/// Fills `clay`, `stone`, `peat` and `sea_salt` of `m` from `m.rock`.
pub(super) fn fill(
    m: &mut Minerals,
    land: &Land,
    s: &MineralSettings,
    seed: u64,
    cancel: Cancel,
) -> Result<(), NodeError> {
    let k = (reach_m(0.0, land.side, land.px) / 2000.0).clamp(0.3, 1.0);
    let near = CLAY_NEAR_M * k;
    let coast = (SEA_SALT_CELLS * land.px).max(SEA_SALT_NEAR_M);
    let wet = |i: usize| land.lake[i] || (land.stream[i] && land.area_km2[i] > STREAM_KM2);
    cancel()?;
    let to_water = distance_to(land, wet, 1.5 * near)?;
    cancel()?;
    let to_sea = distance_to(land, |i| land.sea[i], 1.5 * coast)?;
    cancel()?;
    let (to_water, to_sea) = (to_water.data(), to_sea.data());
    let noise = KeyHash::new(NoiseKey::new(seed, SALT_CLAY));
    let freq = Freq::from_period_m(CLAY_WAVE_M)?;
    let sea_level = land.world.sea_level;

    let parts = par::map_chunks(land.len(), 4096, |r| {
        r.map(|i| {
            if !land.land[i] {
                return [0.0f32; 4];
            }
            let kind = m.rock[i];
            let deg = f64::from(land.slope_deg[i]);
            let above = f64::from(land.above_water[i]);
            let rain = f64::from(land.rain[i]);
            let pet = pet(land.temp[i]);

            let at_water = 0.5 + 0.5 * down(f64::from(to_water[i]), 0.75 * near, 1.25 * near);
            let flat = down(deg, 1.0, 4.0) * down(above, 3.0, 10.0) * at_water;
            let layer = if kind == rock::LAYERED {
                let v = simplex2_h(&noise, &lattice2(wpos(land.center(i)), freq)).v;
                0.6 * up(0.5 + 0.5 * f64::from(v), 0.55, 0.7) * down(deg, 10.0, 15.0)
            } else {
                0.0
            };
            let clay = flat.max(layer) * (0.3 + 0.7 * up(rain, 80.0, 300.0)) * s.clay;

            let open = up(deg, 5.0, 30.0); // 1 less the soil
            let stone = (open * up(deg, 4.0, 12.0) + if deg > 18.0 { 0.5 } else { 0.0 })
                * STONE_OF_ROCK[usize::from(kind)]
                * s.stone;

            let peat = if land.area_km2[i] < STREAM_KM2 {
                down(deg, 0.5, 3.0)
                    * down(above, 1.0, 4.0)
                    * up(f64::from(land.aridity[i]), 0.8, 1.3)
                    * up(rain - 0.7 * pet, 0.0, 300.0)
                    * s.peat
            } else {
                0.0
            };

            let shore = f64::from(to_sea[i]) <= coast
                && land.slope_deg[i] < SEA_SALT_SLOPE_DEG
                && land.h[i] - sea_level < SEA_SALT_BELOW_M;
            let salt = if shore {
                0.5 * up(pet - rain, 300.0, 700.0)
            } else {
                0.0
            };
            [clay, stone, peat, salt].map(|v| v.clamp(0.0, 1.0) as f32)
        })
        .collect::<Vec<_>>()
    });
    cancel()?;
    let n = land.len();
    for v in [&mut m.clay, &mut m.stone, &mut m.peat, &mut m.sea_salt] {
        v.clear();
        v.reserve_exact(n);
    }
    for [clay, stone, peat, salt] in parts.into_iter().flatten() {
        m.clay.push(clay);
        m.stone.push(stone);
        m.peat.push(peat);
        m.sea_salt.push(salt);
    }
    Ok(())
}
