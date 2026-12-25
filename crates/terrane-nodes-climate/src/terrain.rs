//! The terrain of a Terrane graph as a world of the climate model.
//!
//! The steps follow the "Your own world" reading of Tempestarium (`makeWorld`, plan 5.1), but
//! from heights in metres in place of an 8-bit image:
//!
//! 1. Each cell of the climate grid takes the mean height of 4 x 4 bilinear samples of the
//!    height input. Cells outside the world (a world that is not square) are open sea, as the
//!    space outside the image is in Tempestarium.
//! 2. A cell is wet when its height is at or below the world's sea level, or when the optional
//!    water mask is above one half there.
//! 3. The kernel's `grid_from_heights` sorts the wet cells into sea (joined to the map edge, or
//!    large) and lakes, gives the sea its depth classes and the land its plant cover.
//! 4. The land and lake cells then get their real height above the sea, at full precision (the
//!    8-bit levels of the grid are not used).

use crate::place::{Placement, bilinear};
use glam::DVec2;
use terrane_climate::{ClimateError, Surface, World, grid_from_heights};
use terrane_core::field::Field;
use terrane_core::world::WorldInfo;

/// Samples per cell along each axis for the cell mean.
const SUB: usize = 4;
/// Water mask value above which a cell is wet.
const WET_MASK: f32 = 0.5;
/// Smallest height range of the grid, metres (a flat world still gets a valid scale).
const MIN_RANGE_M: f64 = 1.0;

/// The climate world and what the node reports about it.
pub struct TerrainWorld {
    pub world: World,
    /// Share of the grid that is land or lake, 0-1.
    pub land_share: f64,
}

/// The mean height of cell (`col`, `row`) from `height`, or `None` outside the world.
fn cell_height(
    height: &Field,
    pl: &Placement,
    rect: &WorldInfo,
    col: usize,
    row: usize,
) -> Option<f64> {
    let c = pl.cell_centre(col, row);
    if !rect.rect.contains(c) {
        return None;
    }
    let step = pl.cell_m() / SUB as f64;
    let first = -pl.cell_m() / 2.0 + step / 2.0;
    let mut sum = 0.0f64;
    for sy in 0..SUB {
        for sx in 0..SUB {
            let p = c + DVec2::new(first + sx as f64 * step, first + sy as f64 * step);
            sum += f64::from(bilinear(height, p));
        }
    }
    Some(sum / (SUB * SUB) as f64)
}

/// The world of the climate model for `height` (and the optional `water` mask) on the grid
/// `pl`, with the sea at `world.sea_level`.
pub fn terrain_world(
    height: &Field,
    water: Option<&Field>,
    world: &WorldInfo,
    pl: &Placement,
) -> Result<TerrainWorld, ClimateError> {
    let n = pl.n;
    let cells = n * n;
    let sea = f64::from(world.sea_level);
    let mut metres: Vec<Option<f64>> = Vec::with_capacity(cells);
    let mut marked = vec![false; cells];
    for row in 0..n {
        for col in 0..n {
            let h = cell_height(height, pl, world, col, row);
            if let Some(v) = h
                && !v.is_finite()
            {
                return Err(ClimateError::NotFinite);
            }
            if let (Some(w), Some(_)) = (water, h) {
                marked[row * n + col] = bilinear(w, pl.cell_centre(col, row)) > WET_MASK;
            }
            metres.push(h);
        }
    }
    let inside = metres.iter().flatten();
    let lo = inside.clone().fold(sea, |a, &b| a.min(b));
    let hi = inside.fold(sea, |a, &b| a.max(b));
    let range = (hi - lo).max(MIN_RANGE_M);
    let sea01 = (sea - lo) / range;
    // Heights 0-1 as the kernel reads them; outside the world and marked water are wet.
    let heights: Vec<f32> = metres
        .iter()
        .zip(&marked)
        .map(|(h, &wet)| match h {
            None => 0.0,
            Some(v) => {
                let v01 = (v - lo) / range;
                (if wet { v01.min(sea01) } else { v01 }) as f32
            }
        })
        .collect();
    let grid = grid_from_heights(&heights, n, sea01, pl.cell_m())?;
    let peak = (hi - sea).max(MIN_RANGE_M);
    let mut out = World::from_grid(&grid, peak)?;
    let mut top = 1.0f32;
    for (i, h) in metres.iter().enumerate() {
        if out.surface[i] != Surface::Sea {
            let above = h.map_or(0.0, |v| (v - sea).max(0.0)) as f32;
            out.elevation_m[i] = above;
            top = top.max(above);
        }
    }
    out.peak_m = f64::from(top);
    let (land, lake, _) = out.counts();
    Ok(TerrainWorld {
        land_share: (land + lake) as f64 / cells as f64,
        world: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::{DRect, Region};

    fn world_m(side: f64) -> WorldInfo {
        WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::splat(side)),
            sea_level: 0.0,
            ..WorldInfo::default()
        }
    }

    /// A round island of `peak` m in the middle of a sea 500 m deep.
    fn island(side: f64, res: u32, peak: f32) -> Field {
        let r = Region::on_grid(side / res as f64, 0, 0, res, res);
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (dx, dy) = (x as f32 - res as f32 / 2.0, y as f32 - res as f32 / 2.0);
            let d = (dx * dx + dy * dy).sqrt() / (res as f32 / 2.0);
            if d < 0.5 {
                peak * (1.0 - 2.0 * d)
            } else {
                -500.0
            }
        })
    }

    #[test]
    fn an_island_becomes_land_in_the_sea() {
        let w = world_m(200_000.0);
        let pl = Placement::new(&w, 100);
        let t = terrain_world(&island(200_000.0, 256, 2000.0), None, &w, &pl).unwrap();
        let (land, lake, sea) = t.world.counts();
        assert!(land > 500 && sea > 5000, "{land} {lake} {sea}");
        assert!((t.land_share - (land + lake) as f64 / 1e4).abs() < 1e-12);
        let centre = 50 * 100 + 50;
        assert_eq!(t.world.surface[centre], Surface::Land);
        assert!(t.world.elevation_m[centre] > 1500.0);
        assert!(t.world.peak_m >= f64::from(t.world.elevation_m[centre]));
        assert_eq!(t.world.surface[0], Surface::Sea);
        assert!(t.world.sea_depth[0] > 0.0);
    }

    #[test]
    fn a_water_mask_makes_a_lake_on_land() {
        let w = world_m(100_000.0);
        let pl = Placement::new(&w, 100);
        let r = Region::on_grid(500.0, 0, 0, 200, 200);
        let land = Field::filled(FieldKind::Height, r, 300.0);
        let water = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            if (90..110).contains(&x) && (90..110).contains(&y) {
                1.0
            } else {
                0.0
            }
        });
        let t = terrain_world(&land, Some(&water), &w, &pl).unwrap();
        let (_, lake, sea) = t.world.counts();
        assert!(lake > 50, "{lake}");
        assert_eq!(sea, 0);
        let centre = 50 * 100 + 50;
        assert_eq!(t.world.surface[centre], Surface::Lake);
        // the lake keeps its real height
        assert!((t.world.elevation_m[centre] - 300.0).abs() < 1e-3);
    }

    #[test]
    fn outside_a_long_world_is_open_sea_and_bad_heights_are_refused() {
        let w = WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::new(200_000.0, 50_000.0)),
            ..WorldInfo::default()
        };
        let pl = Placement::new(&w, 100);
        let r = Region::on_grid(1000.0, 0, 0, 200, 50);
        let t = terrain_world(&Field::filled(FieldKind::Height, r, 100.0), None, &w, &pl).unwrap();
        assert_eq!(t.world.surface[0], Surface::Sea);
        assert_eq!(t.world.surface[50 * 100 + 50], Surface::Land);
        assert!((t.land_share - 0.25).abs() < 0.02, "{}", t.land_share);
        let mut bad = Field::filled(FieldKind::Height, r, 100.0);
        bad.data_mut().fill(f32::NAN);
        assert!(matches!(
            terrain_world(&bad, None, &w, &pl),
            Err(ClimateError::NotFinite)
        ));
    }
}
