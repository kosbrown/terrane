//! The shared terrain reader. Each of the four nodes calls [`read`] in `prepare`, so all of them
//! agree about slope, sea, lakes, streams, flow and climate.
//!
//! All grids are on S, cut to the world, row 0 in the south. The numbers are first values that
//! can be tuned, if no source is named.
//!
//! | Value | Rule |
//! |---|---|
//! | Sea | key `sea` above 0.5; without the key, ground below the sea level that is joined to the map edge |
//! | Lake | with water keys: salt water above 0.5, and fresh water above 0.5 that [`water::lakes`] takes as a lake and not as a river, no sea; without them a hollow deeper than 1 m |
//! | Salt lake | a lake with `salt_water` above 0.5; without the key none |
//! | Stream | with water keys: fresh water above 0.02 and no lake; without them enough flow for 200 people from 0.25 km2 and 100 cells of ground or more (the flow alone makes a stream of nearly every cell of a plain) |
//! | Rain | Rainfall and Snowfall, 0 to 4000 mm. A small world has one climate: the distance to the mean of the land shrinks with the shorter side (200 km: full, 60 km and less: 30 %) |
//! | Aridity | rain / max(PET, 60), PET = 58.93 T with T from 0 to 30. Below about 0.5 the land is dry |
//! | Runoff | the formula of Turc, as in the water pack (`salt.rs`), T from 0 to 40 |
//! | Flow | priority flood with the map edge, the sea and the salt lakes as outlets, D8, then sums down the stream |
//! | Above water | height above the first water downstream (the surface of a fresh lake, the shore of a salt lake) |
//! | Slope | central differences after a blur of 0.6 pixels; cells above 60 m look too flat, so their tangent grows by `min(3, (px / 60)^0.3)` |
//!
//! Nothing flows out of a salt lake, as in Water Bodies. So the ground of its bowl drains into the
//! lake and not over the rim, and the lake needs a second flood of the hollows.

pub mod keys;
pub mod water;

pub use keys::places_from_keys;

use crate::names::key;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::maskset::MaskSet;
use terrane_core::ops::flow::priority_flood::{Grid, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{Router, route};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::ops::{fmath, par};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;

pub use terrane_core::ops::flow::priority_flood::NONE;

/// Returns an error when the user cancelled. Call it at least every 4,096 cells of a slow loop.
pub type Cancel<'a> = &'a dyn Fn() -> Result<(), NodeError>;

/// Most rain in a year (mm).
const RAIN_MAX_MM: f32 = 4000.0;
/// A world of this shorter side (m) has the full range of its climate.
const FULL_CLIMATE_SIDE_M: f64 = 200_000.0;
const SMALL_CLIMATE_RANGE: f64 = 0.3;
/// A hollow counts from this depth (m): where the masks say water, and without them.
const LAKE_DEPTH_WITH_WATER_M: f32 = 0.5;
const LAKE_DEPTH_M: f32 = 1.0;
/// Without water keys a stream carries drinking water for this many people.
pub const STREAM_PEOPLE: f64 = 200.0;
/// and this much ground drains to it: km2, and cells.
const STREAM_AREA_KM2: f64 = 0.25;
const STREAM_AREA_CELLS: f64 = 100.0;
/// Litres of water for one person and day.
pub const LITRES_A_DAY: f64 = 50.0;
/// Cells above this size (m) look too flat.
const FLAT_CELL_M: f64 = 60.0;
/// Weights of the blur of 0.6 pixels before the slope: the middle and the two sides.
const BLUR: [f64; 2] = [0.667_2, 0.166_4];
/// Cells per chunk of the parallel loops.
const CHUNK: usize = 4096;

/// The wires of a node.
#[derive(Clone, Copy)]
pub struct LandInput<'a> {
    pub height: &'a Field,
    pub masks: Option<&'a MaskSet>,
    pub soil: Option<&'a Field>,
    /// mm in a year.
    pub rainfall: Option<&'a Field>,
    /// mm of water in a year; only used together with `rainfall`.
    pub snowfall: Option<&'a Field>,
    /// Degrees C.
    pub temperature: Option<&'a Field>,
    pub exposure: Option<&'a Field>,
    pub volcanic: Option<&'a Field>,
    /// Rain everywhere without the wire (mm).
    pub rain_mm: f64,
    /// Temperature everywhere without the wire (degrees C).
    pub temp_c: f64,
}

/// Which values came from a wire (or a mask key).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub water: bool,
    pub trees: bool,
    pub rain: bool,
    pub temperature: bool,
    pub soil: bool,
}

/// The ground on the grid S. Every vector has one value for each cell of `region`.
#[derive(Clone, Debug)]
pub struct Land {
    pub world: WorldInfo,
    /// The grid S without the margin of `prepare`.
    pub region: Region,
    pub px: f64,
    /// The shorter side of the world (m).
    pub side: f64,
    pub h: Vec<f32>,
    /// No sea, no lake and inside the world. A stream cell is land.
    pub land: Vec<bool>,
    pub sea: Vec<bool>,
    /// Fresh and salt lakes.
    pub lake: Vec<bool>,
    pub salt_lake: Vec<bool>,
    pub stream: Vec<bool>,
    pub slope_deg: Vec<f32>,
    /// Degrees C.
    pub temp: Vec<f32>,
    /// mm in a year, snow included.
    pub rain: Vec<f32>,
    pub aridity: Vec<f32>,
    /// mm in a year.
    pub runoff: Vec<f32>,
    /// Input Soil, 0 to 1.
    pub soil: Option<Vec<f32>>,
    /// Key `trees`, 0 to 1.
    pub trees: Option<Vec<f32>>,
    /// Key `vegetation` less the trees, 0 to 1.
    pub bushes: Option<Vec<f32>>,
    /// Input Exposure, 0 to 1.
    pub exposure: Option<Vec<f32>>,
    /// Input Volcanic Rock, 0 to 1.
    pub volcanic: Option<Vec<f32>>,
    /// The cell that gets the water of each cell; [`NONE`] at the map edge, in the sea and in a
    /// salt lake.
    pub recv: Vec<u32>,
    /// Every cell after its receiver. Walk it backwards to add up what flows down.
    pub stack: Vec<u32>,
    /// The ground that drains through each cell, the cell included.
    pub area_km2: Vec<f32>,
    /// m3 per second.
    pub discharge: Vec<f32>,
    pub above_water: Vec<f32>,
    /// The water of the cell meets a stream, a lake or the sea before it leaves the map.
    pub reaches_water: Vec<bool>,
    pub given: Given,
}

impl Land {
    /// Number of cells.
    pub fn len(&self) -> usize {
        self.h.len()
    }

    pub fn is_empty(&self) -> bool {
        self.h.is_empty()
    }

    /// Position of the middle of cell `i`.
    pub fn center(&self, i: usize) -> glam::DVec2 {
        let w = self.region.w as usize;
        self.region.pixel_center((i % w) as i64, (i / w) as i64)
    }

    /// The cell that holds `p`; `None` outside the world.
    pub fn cell_of(&self, p: glam::DVec2) -> Option<usize> {
        if !self.world.rect.contains(p) {
            return None;
        }
        let q = ((p - self.region.origin) / self.px).floor();
        let x = (q.x as i64).clamp(0, i64::from(self.region.w) - 1);
        let y = (q.y as i64).clamp(0, i64::from(self.region.h) - 1);
        Some((y * i64::from(self.region.w) + x) as usize)
    }

    /// Any land at all.
    pub fn has_land(&self) -> bool {
        self.land.contains(&true)
    }
}

/// People who can drink from a flow of `discharge` m3 per second.
pub fn drinking_people(discharge: f64) -> f64 {
    discharge * 86_400.0 * 1000.0 / LITRES_A_DAY
}

/// 0 at `a`, 1 at `b` and above, linear between.
#[inline]
pub fn up(x: f64, a: f64, b: f64) -> f64 {
    ((x - a) / (b - a)).clamp(0.0, 1.0)
}

/// 1 at `a` and below, 0 at `b`, linear between.
#[inline]
pub fn down(x: f64, a: f64, b: f64) -> f64 {
    1.0 - up(x, a, b)
}

/// How far people walk for food and wood (m). `setting` 0: a quarter of the shorter side of the
/// world, 100 m to 2 km. Never under 3 cells of `px` metres.
pub fn reach_m(setting: f64, side: f64, px: f64) -> f64 {
    let reach = if setting > 0.0 {
        setting
    } else {
        (side / 4.0).clamp(100.0, 2000.0)
    };
    reach.max(3.0 * px)
}

/// The most evaporation at mean temperature `t` with enough warmth (mm in a year): PET.
pub fn potential_evaporation(t: f64) -> f64 {
    58.93 * t.clamp(0.0, 30.0)
}

/// The part of the rain `p` (mm) that runs off at mean temperature `t`. The formula is the one of
/// `terrane-pack-water/src/salt.rs`; a pack may not depend on another pack, so it is a copy.
fn runoff_mm(p: f64, t: f64) -> f64 {
    let t = t.clamp(0.0, 40.0);
    let l = 300.0 + 25.0 * t + 0.05 * t * t * t;
    let r = p / l;
    (p - p / (0.9 + r * r).sqrt()).max(0.0)
}

/// Channel 0 of `f` on `r`; a value that is not finite becomes `other`.
fn on_grid(f: &Field, r: Region, other: f32) -> Vec<f32> {
    let cut;
    let g = if f.region == r {
        f
    } else {
        cut = f.crop(&r).unwrap_or_else(|_| {
            let filter = if r.px > f.region.px * 1.000_001 {
                Filter::Area
            } else {
                Filter::Bilinear
            };
            resample(f, r, filter)
        });
        &cut
    };
    g.data()
        .iter()
        .step_by(g.channels as usize)
        .map(|v| if v.is_finite() { *v } else { other })
        .collect()
}

/// A mask on `r`, 0 to 1.
pub fn mask_on(f: &Field, r: Region) -> Vec<f32> {
    let mut v = on_grid(f, r, 0.0);
    for x in &mut v {
        *x = x.clamp(0.0, 1.0);
    }
    v
}

/// The map `k` of a mask set on `r`, 0 to 1; `None` without it.
pub fn key_on(masks: Option<&MaskSet>, k: &str, r: Region) -> Option<Vec<f32>> {
    masks?.get(k).map(|f| mask_on(f, r))
}

/// One value for each cell, in parallel; `cancel` is asked before and after.
fn map_cells<T: Send>(
    n: usize,
    cancel: Cancel,
    f: impl Fn(usize) -> T + Sync,
) -> Result<Vec<T>, NodeError> {
    cancel()?;
    let parts = par::map_chunks(n, CHUNK, |r| r.map(&f).collect::<Vec<T>>());
    cancel()?;
    Ok(parts.into_iter().flatten().collect())
}

/// Ground below `level` that is joined to the edge of the grid.
fn sea_from_height(h: &[f32], grid: Grid, level: f32) -> Vec<bool> {
    let mut sea = vec![false; h.len()];
    let mut open: Vec<u32> = (0..grid.len() as u32)
        .filter(|&i| grid.is_edge(i) && h[i as usize] < level)
        .collect();
    for &i in &open {
        sea[i as usize] = true;
    }
    while let Some(i) = open.pop() {
        for j in (0..8).filter_map(|k| grid.neighbour(i, k)) {
            if !sea[j as usize] && h[j as usize] < level {
                sea[j as usize] = true;
                open.push(j);
            }
        }
    }
    sea
}

/// The slope in degrees; `height` may have a margin around `r`.
fn slopes(height: &Field, r: Region, cancel: Cancel) -> Result<Vec<f32>, NodeError> {
    let steeper = if r.px > FLAT_CELL_M {
        fmath::powf64(r.px / FLAT_CELL_M, 0.3).min(3.0)
    } else {
        1.0
    };
    let k = steeper / (2.0 * r.px);
    let [hx, hy] = height.region.world_px();
    let [rx, ry] = r.world_px();
    let (ox, oy) = (rx - hx, ry - hy);
    let w = r.w as usize;
    map_cells(r.pixel_count() as usize, cancel, |i| {
        let (x, y) = ((i % w) as i64 + ox, (i / w) as i64 + oy);
        let raw = |dx: i64, dy: i64| {
            let v = height.get_clamped(x + dx, y + dy, 0);
            if v.is_finite() { f64::from(v) } else { 0.0 }
        };
        let z = |dx: i64, dy: i64| {
            let row =
                |dy: i64| BLUR[0] * raw(dx, dy) + BLUR[1] * (raw(dx - 1, dy) + raw(dx + 1, dy));
            BLUR[0] * row(dy) + BLUR[1] * (row(dy - 1) + row(dy + 1))
        };
        let gx = (z(1, 0) - z(-1, 0)) * k;
        let gy = (z(0, 1) - z(0, -1)) * k;
        fmath::atan64((gx * gx + gy * gy).sqrt()).to_degrees() as f32
    })
}

/// The climate of each cell: rain (mm) and temperature (degrees C).
fn climate(
    i: &LandInput,
    r: Region,
    side: f64,
    land: &[bool],
    cancel: Cancel,
) -> Result<(Vec<f32>, Vec<f32>), NodeError> {
    let temp = match i.temperature {
        Some(f) => on_grid(f, r, i.temp_c as f32),
        None => vec![i.temp_c as f32; land.len()],
    };
    let Some(rainfall) = i.rainfall else {
        let rain = (i.rain_mm as f32).clamp(0.0, RAIN_MAX_MM);
        return Ok((vec![rain; land.len()], temp));
    };
    let mut rain = on_grid(rainfall, r, i.rain_mm as f32);
    if let Some(snow) = i.snowfall {
        for (a, b) in rain.iter_mut().zip(on_grid(snow, r, 0.0)) {
            *a += b;
        }
    }
    for v in &mut rain {
        *v = v.clamp(0.0, RAIN_MAX_MM);
    }
    let (mut sum, mut n) = (0.0f64, 0u64);
    for (v, _) in rain.iter().zip(land).filter(|(_, l)| **l) {
        sum += f64::from(*v);
        n += 1;
    }
    let range = (side / FULL_CLIMATE_SIDE_M).clamp(SMALL_CLIMATE_RANGE, 1.0);
    if n > 0 && range < 1.0 {
        let mean = sum / n as f64;
        rain = map_cells(rain.len(), cancel, |c| {
            (mean + (f64::from(rain[c]) - mean) * range) as f32
        })?;
    }
    Ok((rain, temp))
}

/// Adds the value of each cell to all cells downstream.
fn down_the_stream(
    stack: &[u32],
    recv: &[u32],
    v: &mut [f64],
    cancel: Cancel,
) -> Result<(), NodeError> {
    for (step, &c) in stack.iter().enumerate().rev() {
        if step.is_multiple_of(CHUNK) {
            cancel()?;
        }
        let (c, to) = (c as usize, recv[c as usize]);
        if to != NONE {
            v[to as usize] += v[c];
        }
    }
    Ok(())
}

/// Reads the ground. `cancel` is asked between all steps and in the long loops.
pub fn read(i: &LandInput, w: &WorldInfo, cancel: Cancel) -> Result<Land, NodeError> {
    let size = w.rect.size();
    let side = size.min_element();
    let res = (size.x / i.height.region.px).round().max(1.0) as u32;
    let r = w.grid_region(res);
    let grid = Grid::of(&r)?;
    let n = grid.len();
    cancel()?;

    let h = on_grid(i.height, r, w.sea_level);
    let key = |k: &str| key_on(i.masks, k, r);
    let sea = match key(key::SEA) {
        Some(v) => v.iter().map(|v| *v > 0.5).collect(),
        None => sea_from_height(&h, grid, w.sea_level),
    };
    cancel()?;
    let outlets = Outlets::edges_and_mask(&sea);
    let filled = priority_flood(&h, grid, &outlets)?.filled;
    cancel()?;

    let salt = key(key::SALT_WATER);
    // a set without the kinds of water still says where water is
    let fresh = key(key::FRESH_WATER).or_else(|| key(key::WATER));
    let is_salt = |c: usize| salt.as_ref().is_some_and(|s| s[c] > 0.5);
    let hollow = map_cells(n, cancel, |c| {
        let depth = filled[c] - h[c];
        !sea[c]
            && match &fresh {
                Some(f) => f[c] > 0.5 && !is_salt(c) && depth > LAKE_DEPTH_WITH_WATER_M,
                None => depth > LAKE_DEPTH_M,
            }
    })?;
    // no river is salt, so salt water needs no hollow
    let salt_lake: Vec<bool> = (0..n)
        .map(|c| !sea[c] && is_salt(c) && (fresh.is_some() || hollow[c]))
        .collect();
    let (receivers, _) = if salt_lake.contains(&true) {
        let sinks: Vec<bool> = sea.iter().zip(&salt_lake).map(|(a, b)| *a || *b).collect();
        let outlets = Outlets::edges_and_mask(&sinks);
        let filled = priority_flood(&h, grid, &outlets)?.filled;
        cancel()?;
        route(&filled, grid, &outlets, &Router::D8)?
    } else {
        route(&filled, grid, &outlets, &Router::D8)?
    };
    cancel()?;
    let stack = receivers.stack()?;
    let recv = receivers.recv;
    cancel()?;

    let cell_km2 = r.px * r.px * 1e-6;
    let mut area = vec![cell_km2; n];
    down_the_stream(&stack, &recv, &mut area, cancel)?;
    let lake = match &fresh {
        Some(f) => {
            let other: Vec<bool> = sea.iter().zip(&salt_lake).map(|(a, b)| *a || *b).collect();
            let wet = map_cells(n, cancel, |c| !other[c] && f[c] > crate::look::STREAM_MIN)?;
            let lakes = water::lakes(&water::Waters {
                w: r.w as usize,
                h: r.h as usize,
                wet: &wet,
                hollow: &hollow,
                other: &other,
                recv: &recv,
                area: &area,
            });
            // a cell that is mostly dry is the shore
            map_cells(n, cancel, |c| salt_lake[c] || (lakes[c] && f[c] > 0.5))?
        }
        None => hollow,
    };
    let inside = |c: usize| {
        let (x, y) = grid.xy(c as u32);
        w.rect.contains(r.pixel_center(i64::from(x), i64::from(y)))
    };
    let land = map_cells(n, cancel, |c| !sea[c] && !lake[c] && inside(c))?;

    let (rain, temp) = climate(i, r, side, &land, cancel)?;
    let aridity = map_cells(n, cancel, |c| {
        let pet = potential_evaporation(f64::from(temp[c]));
        (f64::from(rain[c]) / pet.max(60.0)) as f32
    })?;
    let runoff = map_cells(n, cancel, |c| {
        runoff_mm(f64::from(rain[c]), f64::from(temp[c])) as f32
    })?;

    let mm_km2_to_m3s = 1000.0 / 86_400.0 / 365.0;
    let mut flow = map_cells(n, cancel, |c| {
        if sea[c] {
            0.0
        } else {
            f64::from(runoff[c]) * cell_km2 * mm_km2_to_m3s
        }
    })?;
    down_the_stream(&stack, &recv, &mut flow, cancel)?;
    let stream_area = STREAM_AREA_KM2.max(STREAM_AREA_CELLS * cell_km2);
    let stream = map_cells(n, cancel, |c| {
        land[c]
            && match &fresh {
                Some(f) => f[c] > crate::look::STREAM_MIN,
                None => area[c] >= stream_area && drinking_people(flow[c]) >= STREAM_PEOPLE,
            }
    })?;

    // height above the first water downstream: every cell comes after its receiver
    let mut base = vec![0.0f32; n];
    let mut reaches_water = vec![false; n];
    for (step, &c) in stack.iter().enumerate() {
        if step.is_multiple_of(CHUNK) {
            cancel()?;
        }
        let (c, to) = (c as usize, recv[c as usize]);
        (base[c], reaches_water[c]) = if sea[c] {
            (h[c].max(w.sea_level), true)
        } else if lake[c] && !salt_lake[c] {
            (filled[c], true)
        } else if stream[c] || salt_lake[c] {
            (h[c], true)
        } else if to == NONE {
            (h[c], false)
        } else {
            (base[to as usize], reaches_water[to as usize])
        };
    }
    let above_water = map_cells(n, cancel, |c| {
        if sea[c] || lake[c] {
            0.0
        } else {
            (h[c] - base[c]).max(0.0)
        }
    })?;

    let trees = key(key::TREES);
    let bushes = key(key::VEGETATION).map(|v| match &trees {
        Some(t) => v.iter().zip(t).map(|(v, t)| (v - t).max(0.0)).collect(),
        None => v,
    });
    let given = Given {
        water: fresh.is_some(),
        trees: trees.is_some(),
        rain: i.rainfall.is_some(),
        temperature: i.temperature.is_some(),
        soil: i.soil.is_some(),
    };
    let mask = |f: Option<&Field>| f.map(|f| mask_on(f, r));
    Ok(Land {
        world: w.clone(),
        region: r,
        px: r.px,
        side,
        slope_deg: slopes(i.height, r, cancel)?,
        h,
        land,
        sea,
        lake,
        salt_lake,
        stream,
        temp,
        rain,
        aridity,
        runoff,
        soil: mask(i.soil),
        trees,
        bushes,
        exposure: mask(i.exposure),
        volcanic: mask(i.volcanic),
        recv,
        stack,
        area_km2: area.into_iter().map(|v| v as f32).collect(),
        discharge: flow.into_iter().map(|v| v as f32).collect(),
        above_water,
        reaches_water,
        given,
    })
}

/// Cells across the work grid.
const WORK_CELLS: u32 = 256;

/// A coarser grid for walks and the simulation: blocks of `k` x `k` cells of S. The last block of
/// a row or column may be a part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkGrid {
    /// Starts at the same corner as S. It need not lie on the grid of the world, so use only
    /// `pixel_center` and `px` of it.
    pub region: Region,
    /// Cells of S on one side of a block.
    pub k: u32,
    pub w: u32,
    pub h: u32,
    /// Size of S.
    fine: (u32, u32),
}

impl WorkGrid {
    /// The work grid of the grid `s` (`Land::region`).
    pub fn new(s: Region) -> Self {
        let k = s.w.div_ceil(WORK_CELLS).max(1);
        let (w, h) = (s.w.div_ceil(k), s.h.div_ceil(k));
        Self {
            region: Region {
                origin: s.origin,
                px: s.px * f64::from(k),
                w,
                h,
            },
            k,
            w,
            h,
            fine: (s.w, s.h),
        }
    }

    /// Number of blocks.
    pub fn len(&self) -> usize {
        self.w as usize * self.h as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The block that holds cell `i` of S.
    pub fn block_of(&self, i: usize) -> usize {
        let w = self.fine.0 as usize;
        let k = self.k as usize;
        (i / w / k) * self.w as usize + (i % w) / k
    }

    /// The cell of S in block `b` that is nearest to the middle of the block, of those that
    /// `counts` takes. Of equal ones the lowest cell.
    pub fn middle_cell(&self, b: usize, counts: impl Fn(usize) -> bool) -> Option<usize> {
        let k = self.k as usize;
        let (w, h) = (self.fine.0 as usize, self.fine.1 as usize);
        let (bx, by) = (b % self.w as usize * k, b / self.w as usize * k);
        let off = |v: usize, first: usize| (2 * (v - first) + 1).abs_diff(k).pow(2);
        (by..(by + k).min(h))
            .flat_map(|y| (bx..(bx + k).min(w)).map(move |x| (x, y)))
            .filter(|(x, y)| counts(y * w + x))
            .min_by_key(|(x, y)| (off(*x, bx) + off(*y, by), y * w + x))
            .map(|(x, y)| y * w + x)
    }

    /// `f(sum so far, cell)` over the cells of each block, row by row.
    fn fold<T: Copy + Send + Sync>(
        &self,
        start: T,
        f: impl Fn(T, usize) -> T + Sync,
    ) -> Vec<(T, u32)> {
        let (fw, fh) = (self.fine.0 as usize, self.fine.1 as usize);
        let k = self.k as usize;
        par::map_chunks(self.len(), 256, |r| {
            r.map(|b| {
                let (bx, by) = (b % self.w as usize * k, b / self.w as usize * k);
                let mut v = start;
                let mut n = 0;
                for y in by..(by + k).min(fh) {
                    for x in bx..(bx + k).min(fw) {
                        v = f(v, y * fw + x);
                        n += 1;
                    }
                }
                (v, n)
            })
            .collect::<Vec<_>>()
        })
        .into_iter()
        .flatten()
        .collect()
    }

    /// The mean of each block.
    pub fn mean(&self, v: &[f32]) -> Vec<f32> {
        self.fold(0.0f64, |s, i| s + f64::from(v[i]))
            .into_iter()
            .map(|(s, n)| (s / f64::from(n)) as f32)
            .collect()
    }

    /// The largest value of each block.
    pub fn max(&self, v: &[f32]) -> Vec<f32> {
        self.fold(f32::NEG_INFINITY, |m, i| m.max(v[i]))
            .into_iter()
            .map(|(m, _)| m)
            .collect()
    }

    /// The share of cells of each block that are set, 0 to 1.
    pub fn share(&self, v: &[bool]) -> Vec<f32> {
        self.fold(0u32, |s, i| s + u32::from(v[i]))
            .into_iter()
            .map(|(s, n)| s as f32 / n as f32)
            .collect()
    }

    /// Values of the blocks on the cells of S, smooth between the middles of the blocks.
    pub fn to_fine(&self, v: &[f32]) -> Vec<f32> {
        let (fw, fh) = (self.fine.0 as usize, self.fine.1 as usize);
        let k = f64::from(self.k);
        // the block before the cell, the block after it, and the share of the second one
        let between = |x: usize, blocks: u32| {
            let p = ((x as f64 + 0.5) / k - 0.5).clamp(0.0, f64::from(blocks - 1));
            let a = p.floor();
            let b = (a as usize + 1).min(blocks as usize - 1);
            (a as usize, b, p - a)
        };
        let at = |x: usize, y: usize| f64::from(v[y * self.w as usize + x]);
        par::map_chunks(fh, 16, |ys| {
            let mut out = Vec::with_capacity(ys.len() * fw);
            for y in ys {
                let (y0, y1, ty) = between(y, self.h);
                for x in 0..fw {
                    let (x0, x1, tx) = between(x, self.w);
                    let row = |y| at(x0, y) + (at(x1, y) - at(x0, y)) * tx;
                    let (a, b) = (row(y0), row(y1));
                    out.push((a + (b - a) * ty) as f32);
                }
            }
            out
        })
        .into_iter()
        .flatten()
        .collect()
    }
}

/// Values of S as a field (for `resample` in the tile phase).
pub fn field(kind: FieldKind, region: Region, v: &[f32]) -> Result<Field, NodeError> {
    Field::from_vec(kind, region, 1, v)
}
