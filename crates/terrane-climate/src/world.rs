//! The world that the model runs on: land, lakes, sea, heights, sea depth and plants per cell.
//!
//! Tempestarium keeps a world as a 200 x 200 colour grid: R = height (grey 0.22 is the sea
//! level), G = class (255 land, 128 lake, 1-120 sea depth), B = plants. [`World::from_grid`]
//! reads that grid exactly like `initStatic`; [`grid_from_heights`] makes it from a height map
//! exactly like `makeWorld` (steps 2 to 4); [`World::from_parts`] takes the fields directly, at
//! full precision.

use crate::ClimateError;
use crate::constants::GRID_SEA_LEVEL;
use crate::util::js_round;
use terrane_core::ops::fmath;

/// What covers a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// Land.
    Land,
    /// A lake: water that is not joined to the sea.
    Lake,
    /// The sea.
    Sea,
}

/// Grid class value of land (`G = 255`).
const CLASS_LAND: u8 = 255;
/// Grid class value of a lake (`G = 128`).
const CLASS_LAKE: u8 = 128;
/// Largest grid class value of the sea; 1..=120 is the relative sea depth.
const CLASS_SEA_MAX: u8 = 120;
/// Smallest relative sea depth (`DEP`).
const MIN_SEA_DEPTH: f32 = 0.05;
/// A closed water body larger than this part of the map is sea, not a lake (`makeWorld`).
const LAKE_MAX_SHARE: f64 = 0.015;
/// Distance from the coast at which the shelf falls to deep ocean, m (`makeWorld`).
const SHELF_WIDTH_M: f64 = 170000.0;
/// Passes that carry the lake surface in from the shore (`makeWorld`).
const LAKE_LEVEL_PASSES: usize = 60;

/// A Tempestarium world grid: one RGB triple per cell, row 0 north.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TempestariumGrid {
    /// Cells along each side.
    pub n: usize,
    /// R = height, G = class, B = plants.
    pub rgb: Vec<[u8; 3]>,
}

/// The world of the model, `n` x `n` cells, row 0 north.
#[derive(Clone, Debug, PartialEq)]
pub struct World {
    /// Cells along each side.
    pub n: usize,
    /// What covers each cell.
    pub surface: Vec<Surface>,
    /// Height of the ground above the sea, m (0 on the sea).
    pub elevation_m: Vec<f32>,
    /// Relative sea depth, 0.05 (shallow) to 1 (deep ocean); 0 off the sea.
    pub sea_depth: Vec<f32>,
    /// Plant cover, 0-1.
    pub vegetation: Vec<f32>,
    /// Highest point, m (`PEAK`).
    pub peak_m: f64,
}

impl World {
    /// Reads a Tempestarium grid (`initStatic`); `peak_m` is the height of grey 1.
    pub fn from_grid(grid: &TempestariumGrid, peak_m: f64) -> Result<Self, ClimateError> {
        let cells = grid.n * grid.n;
        if grid.rgb.len() != cells {
            return Err(ClimateError::WorldSize {
                expected: cells,
                got: grid.rgb.len(),
            });
        }
        if !(peak_m.is_finite() && peak_m > 0.0) {
            return Err(ClimateError::Peak(peak_m));
        }
        let mut world = World::empty(grid.n, peak_m);
        for (i, &[r, g, b]) in grid.rgb.iter().enumerate() {
            let surface = match g {
                CLASS_LAND => Surface::Land,
                CLASS_LAKE => Surface::Lake,
                0..=CLASS_SEA_MAX => Surface::Sea,
                other => return Err(ClimateError::GridClass(other)),
            };
            world.surface[i] = surface;
            world.vegetation[i] = (f64::from(b) / 255.0) as f32;
            if surface == Surface::Sea {
                world.sea_depth[i] = (f64::from(g) / 120.0).max(f64::from(MIN_SEA_DEPTH)) as f32;
            } else {
                let h = f64::from(r) / 255.0;
                let above = ((h - GRID_SEA_LEVEL) / (1.0 - GRID_SEA_LEVEL)).max(0.0);
                world.elevation_m[i] = (above * peak_m) as f32;
            }
        }
        Ok(world)
    }

    /// A world from its fields, at full precision. Sea cells get height 0; `sea_depth` is
    /// clamped to 0.05-1 on the sea and set to 0 elsewhere; `vegetation` is clamped to 0-1.
    pub fn from_parts(
        n: usize,
        surface: Vec<Surface>,
        mut elevation_m: Vec<f32>,
        mut sea_depth: Vec<f32>,
        mut vegetation: Vec<f32>,
    ) -> Result<Self, ClimateError> {
        let cells = n * n;
        for len in [
            surface.len(),
            elevation_m.len(),
            sea_depth.len(),
            vegetation.len(),
        ] {
            if len != cells {
                return Err(ClimateError::WorldSize {
                    expected: cells,
                    got: len,
                });
            }
        }
        if elevation_m
            .iter()
            .chain(&sea_depth)
            .chain(&vegetation)
            .any(|v| !v.is_finite())
        {
            return Err(ClimateError::NotFinite);
        }
        let mut peak = 1.0f32;
        for i in 0..cells {
            vegetation[i] = vegetation[i].clamp(0.0, 1.0);
            if surface[i] == Surface::Sea {
                elevation_m[i] = 0.0;
                sea_depth[i] = sea_depth[i].clamp(MIN_SEA_DEPTH, 1.0);
            } else {
                elevation_m[i] = elevation_m[i].max(0.0);
                sea_depth[i] = 0.0;
                peak = peak.max(elevation_m[i]);
            }
        }
        Ok(World {
            n,
            surface,
            elevation_m,
            sea_depth,
            vegetation,
            peak_m: f64::from(peak),
        })
    }

    fn empty(n: usize, peak_m: f64) -> Self {
        let cells = n * n;
        World {
            n,
            surface: vec![Surface::Sea; cells],
            elevation_m: vec![0.0; cells],
            sea_depth: vec![0.0; cells],
            vegetation: vec![0.0; cells],
            peak_m,
        }
    }

    /// Cells of each surface: (land, lake, sea).
    pub fn counts(&self) -> (usize, usize, usize) {
        let count = |s: Surface| self.surface.iter().filter(|&&v| v == s).count();
        (
            count(Surface::Land),
            count(Surface::Lake),
            count(Surface::Sea),
        )
    }
}

/// Makes a Tempestarium grid from heights (`makeWorld`, steps 2 to 4): `heights` are `n` x `n`
/// values 0-1, `sea` is the sea level on the same scale, `cell_m` the cell size.
///
/// Water joined to the map edge, or larger than 1.5 % of the map, is sea; other water is a
/// lake. The sea gets a shelf that falls to deep ocean about 170 km out (darker = deeper). Land
/// heights run from the coast (0 m) to the highest point (grey 1).
pub fn grid_from_heights(
    heights: &[f32],
    n: usize,
    sea: f64,
    cell_m: f64,
) -> Result<TempestariumGrid, ClimateError> {
    let cells = n * n;
    if heights.len() != cells {
        return Err(ClimateError::WorldSize {
            expected: cells,
            got: heights.len(),
        });
    }
    if heights.iter().any(|v| !v.is_finite()) || !sea.is_finite() {
        return Err(ClimateError::NotFinite);
    }
    let wet: Vec<bool> = heights.iter().map(|&g| f64::from(g) <= sea).collect();
    let water = WaterBodies::find(&wet, n);
    let is_sea = |i: usize| wet[i] && water.is_sea(i, cells);
    let class = sea_classes(heights, n, sea, cell_m, &wet, &is_sea);
    let level = land_levels(heights, n, sea, &class);
    let rgb = (0..cells)
        .map(|i| {
            let e = f64::from(level[i].max(0.0));
            let c = class[i];
            let r = if c == CLASS_LAND || c == CLASS_LAKE {
                js_round(255.0 * (GRID_SEA_LEVEL + (1.0 - GRID_SEA_LEVEL) * e)) as u8
            } else {
                0
            };
            let b = if c == CLASS_LAND {
                let plants = (0.85 * fmath::powf64(1.0 - e, 1.6)).clamp(0.05, 0.85);
                js_round(255.0 * plants) as u8
            } else {
                0
            };
            [r, c, b]
        })
        .collect();
    Ok(TempestariumGrid { n, rgb })
}

/// The 4-connected water bodies of a map.
struct WaterBodies {
    id: Vec<i32>,
    size: Vec<usize>,
    touches_edge: Vec<bool>,
}

impl WaterBodies {
    fn find(wet: &[bool], n: usize) -> Self {
        let mut id = vec![-1i32; wet.len()];
        let (mut size, mut touches_edge) = (Vec::new(), Vec::new());
        for start in 0..wet.len() {
            if !wet[start] || id[start] >= 0 {
                continue;
            }
            let body = size.len() as i32;
            let (mut count, mut edge) = (0usize, false);
            let mut stack = vec![start];
            id[start] = body;
            while let Some(i) = stack.pop() {
                let (x, y) = (i % n, i / n);
                count += 1;
                edge |= x == 0 || y == 0 || x == n - 1 || y == n - 1;
                for j in neighbours4(i, n).into_iter().flatten() {
                    if wet[j] && id[j] < 0 {
                        id[j] = body;
                        stack.push(j);
                    }
                }
            }
            size.push(count);
            touches_edge.push(edge);
        }
        WaterBodies {
            id,
            size,
            touches_edge,
        }
    }

    fn is_sea(&self, i: usize, cells: usize) -> bool {
        let k = self.id[i] as usize;
        self.touches_edge[k] || self.size[k] as f64 > cells as f64 * LAKE_MAX_SHARE
    }
}

/// The 4 neighbours of cell `i` (west, east, north, south), `None` past the edge.
pub(crate) fn neighbours4(i: usize, n: usize) -> [Option<usize>; 4] {
    let (x, y) = (i % n, i / n);
    [
        (x > 0).then(|| i - 1),
        (x < n - 1).then(|| i + 1),
        (y > 0).then(|| i - n),
        (y < n - 1).then(|| i + n),
    ]
}

/// Grid class of each cell: land, lake, or the sea depth 1-120.
fn sea_classes(
    heights: &[f32],
    n: usize,
    sea: f64,
    cell_m: f64,
    wet: &[bool],
    is_sea: &dyn Fn(usize) -> bool,
) -> Vec<u8> {
    let cells = n * n;
    // Distance from the coast in cells (4-neighbour steps), stored as f32 like the source.
    let mut dist = vec![1e9f32; cells];
    let mut queue: Vec<usize> = (0..cells).filter(|&i| !is_sea(i)).collect();
    for &i in &queue {
        dist[i] = 0.0;
    }
    let mut head = 0;
    while head < queue.len() {
        let i = queue[head];
        head += 1;
        for j in neighbours4(i, n).into_iter().flatten() {
            if dist[j] > dist[i] + 1.0 {
                dist[j] = dist[i] + 1.0;
                queue.push(j);
            }
        }
    }
    if queue.is_empty() {
        dist.fill(40.0);
    }
    let (mut lo, mut hi) = (1.0f64, 0.0f64);
    for i in (0..cells).filter(|&i| wet[i]) {
        let v = sea - f64::from(heights[i]);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let range = hi - lo;
    (0..cells)
        .map(|i| {
            if !wet[i] {
                return CLASS_LAND;
            }
            if !is_sea(i) {
                return CLASS_LAKE;
            }
            let depth = if range > 0.03 {
                (sea - f64::from(heights[i]) - lo) / range
            } else {
                1.0
            };
            let ramp = (f64::from(dist[i]) * cell_m / SHELF_WIDTH_M).min(1.0);
            let class = js_round((0.06 + 0.94 * ramp * (0.35 + 0.65 * depth)) * 120.0);
            class.clamp(1.0, 120.0) as u8
        })
        .collect()
}

/// Relative land level 0-1 of land and lake cells (-1 on the sea); a lake surface lies at the
/// level of its lowest shore.
fn land_levels(heights: &[f32], n: usize, sea: f64, class: &[u8]) -> Vec<f32> {
    let land = |i: usize| class[i] == CLASS_LAND;
    let mut low = 1.0f64;
    let mut high = 0.0f64;
    for i in (0..class.len()).filter(|&i| land(i)) {
        low = low.min(f64::from(heights[i]));
        high = high.max(f64::from(heights[i]));
    }
    let low = sea.max(low - 0.004);
    let mut level: Vec<f32> = (0..class.len())
        .map(|i| {
            if land(i) {
                ((f64::from(heights[i]) - low) / (high - low).max(1e-6)).clamp(0.0, 1.0) as f32
            } else {
                -1.0
            }
        })
        .collect();
    for _ in 0..LAKE_LEVEL_PASSES {
        let mut changed = false;
        for i in 0..class.len() {
            if class[i] != CLASS_LAKE || level[i] >= 0.0 {
                continue;
            }
            let mut lowest = 2.0f32;
            for j in neighbours4(i, n).into_iter().flatten() {
                if level[j] >= 0.0 && level[j] < lowest {
                    lowest = level[j];
                }
            }
            if lowest < 2.0 {
                level[i] = lowest;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    level
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bowl(n: usize) -> Vec<f32> {
        // An island with a closed crater lake in its middle.
        (0..n * n)
            .map(|i| {
                let (x, y) = (
                    (i % n) as f32 / n as f32 - 0.5,
                    (i / n) as f32 / n as f32 - 0.5,
                );
                let r = (x * x + y * y).sqrt();
                if r < 0.05 {
                    0.2
                } else if r < 0.3 {
                    0.8 - r
                } else {
                    0.0
                }
            })
            .collect()
    }

    #[test]
    fn closed_water_is_a_lake_and_edge_water_is_sea() {
        let grid = grid_from_heights(&bowl(100), 100, 0.3, 5000.0).unwrap();
        let world = World::from_grid(&grid, 2000.0).unwrap();
        assert_eq!(world.surface[0], Surface::Sea);
        assert_eq!(world.surface[50 * 100 + 50], Surface::Lake);
        assert_eq!(world.surface[50 * 100 + 70], Surface::Land);
        let (land, lake, sea) = world.counts();
        assert!(land > 0 && lake > 0 && sea > land);
    }

    #[test]
    fn highest_land_is_the_peak_and_the_coast_is_low() {
        let grid = grid_from_heights(&bowl(100), 100, 0.3, 5000.0).unwrap();
        let world = World::from_grid(&grid, 2000.0).unwrap();
        let top = world.elevation_m.iter().cloned().fold(0.0f32, f32::max);
        assert_eq!(top, 2000.0);
        assert_eq!(world.elevation_m[0], 0.0);
    }

    #[test]
    fn unknown_grid_class_is_an_error() {
        let grid = TempestariumGrid {
            n: 1,
            rgb: vec![[0, 200, 0]],
        };
        assert!(matches!(
            World::from_grid(&grid, 1000.0),
            Err(ClimateError::GridClass(200))
        ));
    }

    #[test]
    fn parts_of_the_wrong_size_are_an_error() {
        let r = World::from_parts(
            2,
            vec![Surface::Land; 3],
            vec![0.0; 4],
            vec![0.0; 4],
            vec![0.0; 4],
        );
        assert!(matches!(
            r,
            Err(ClimateError::WorldSize {
                expected: 4,
                got: 3
            })
        ));
    }

    #[test]
    fn parts_set_the_peak_and_clean_the_sea() {
        let w = World::from_parts(1, vec![Surface::Sea], vec![50.0], vec![3.0], vec![2.0]).unwrap();
        assert_eq!(
            (w.elevation_m[0], w.sea_depth[0], w.vegetation[0]),
            (0.0, 1.0, 1.0)
        );
        assert_eq!(w.peak_m, 1.0);
    }
}
