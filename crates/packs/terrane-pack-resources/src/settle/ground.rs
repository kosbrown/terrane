//! What the simulation reads: the values of Resource Map, first as maps on S (from the mask keys
//! or from the pack itself), then averaged on the work grid.

use super::model::Ground;
use crate::geology::OrePlace;
use crate::land::keys::LandCode;
use crate::land::{Cancel, Land, WorkGrid, key_on};
use crate::names::{class, column, key};
use crate::resource::{Resources, WayView};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::maskset::MaskSet;
use terrane_core::ops::par;
use terrane_core::points::{NOT_KNOWN, PointSet};

/// A block is water or land when more than this share of it is.
const MOST: f32 = 0.5;
/// A block is on a boat river when one of its cells has this value or more.
const BOAT_MIN: f32 = 0.5;
/// Steps of the values that are compared: small differences of the input change nothing.
const STEPS: f64 = 256.0;

/// `v` rounded to 1/256.
pub fn rounded(v: f64) -> f64 {
    (v * STEPS).round() / STEPS
}

/// The mask set comes from Resource Map.
pub fn has_land_keys(masks: Option<&MaskSet>) -> bool {
    masks.is_some_and(|m| m.get(key::LAND_FIELDS).is_some())
}

/// The maps of `user.land.*` in the order of [`LandCode::ALL`].
fn coded(r: &mut Resources) -> [(LandCode, &mut Vec<f32>); 9] {
    [
        (LandCode::Fields, &mut r.fields),
        (LandCode::Wild, &mut r.wild),
        (LandCode::Fish, &mut r.fish),
        (LandCode::Wood, &mut r.wood),
        (LandCode::BuildingGround, &mut r.building_ground),
        (LandCode::WoodReach, &mut r.wood_reach),
        (LandCode::DrinkingPeople, &mut r.drink),
        (LandCode::Peat, &mut r.peat),
        (LandCode::Cold, &mut r.cold),
    ]
}

/// Sends the values that the pack calculated through the codes of the keys, so that they have the
/// same bits as values that come from Resource Map.
pub fn through_the_codes(r: &mut Resources) {
    for (code, map) in coded(r) {
        for v in map.iter_mut() {
            *v = code.decode(code.encode(*v));
        }
    }
}

/// The values of Resource Map from its mask set. A key that is not there is 0 everywhere; without
/// the cold a person needs 1 m3 of wood.
pub fn resources_from_keys(masks: &MaskSet, land: &Land) -> Resources {
    let map =
        |k: &str| key_on(Some(masks), k, land.region).unwrap_or_else(|| vec![0.0; land.len()]);
    let mut r = Resources {
        water: map(key::RESOURCE_WATER),
        food: map(key::RESOURCE_FOOD),
        firewood: map(key::RESOURCE_FIREWOOD_AND_COAL),
        building: map(key::RESOURCE_BUILDING_MATERIAL),
        land_value: map(key::RESOURCE_LAND),
        metals: map(key::RESOURCE_METALS_AND_SALT),
        ways: map(key::RESOURCE_NATURAL_WAYS),
        total: map(key::RESOURCE_TOTAL),
        ..Resources::default()
    };
    for (code, values) in coded(&mut r) {
        *values = match key_on(Some(masks), code.key(), land.region) {
            Some(v) => v.into_iter().map(|v| code.decode(v)).collect(),
            None if code == LandCode::Cold => vec![1.0; land.len()],
            None => vec![0.0; land.len()],
        };
    }
    r
}

/// Harbours, passes and boat rivers from the mask set of Resource Map.
pub fn ways_from_keys(masks: &MaskSet, land: &Land) -> WayView {
    let map =
        |k: &str| key_on(Some(masks), k, land.region).unwrap_or_else(|| vec![0.0; land.len()]);
    WayView {
        value: map(key::RESOURCE_NATURAL_WAYS),
        harbour: map(key::WAY_HARBOURS),
        pass: map(key::WAY_PASSES),
        boat: map(key::WAY_BOAT_RIVERS),
        places: Vec::new(),
    }
}

/// The ore places of the input Mineral Places; other points are left out.
pub fn ore_from_points(p: &PointSet) -> Vec<OrePlace> {
    let tonnes = p.extra.column(column::TONNES);
    (0..p.len())
        .filter(|&i| class::is_ore(p.class[i]))
        .map(|i| OrePlace {
            pos: DVec2::from(p.pos[i]),
            class: p.class[i],
            large: p.scale[i] > MOST,
            tonnes: f64::from(tonnes.map_or(NOT_KNOWN, |t| t[i])),
            appear: 0.0,
        })
        .collect()
}

/// The ground on the work grid. Every vector has one value for each block. The first group holds
/// means over the whole block (a value times the ground of the block is a sum); the second one
/// means over the land of the block, so that a shore is not worse than the land behind it.
pub struct WorkGround {
    pub grid: WorkGrid,
    /// Ground of one block.
    pub block_km2: f64,
    pub land_km2: f64,
    /// More than half of the block is land.
    pub land: Vec<bool>,
    /// More than half of the block is a lake or the sea.
    pub water: Vec<bool>,
    /// A part of the block is sea.
    pub sea: Vec<bool>,
    pub stream: Vec<bool>,
    pub boat: Vec<bool>,
    /// The most ground that drains to a stream in the block (km2); 0 without a stream.
    pub drains_km2: Vec<f32>,
    /// A harbour, a pass or a boat river, 0 to 1.
    pub gate: Vec<f32>,
    /// A stream or a fresh lake in the block.
    pub fresh: Vec<bool>,
    pub height: Vec<f32>,

    pub fields: Vec<f32>,
    pub wild: Vec<f32>,
    pub fish: Vec<f32>,
    pub wood: Vec<f32>,
    pub peat: Vec<f32>,
    pub building_ground: Vec<f32>,

    pub site_ground: Vec<f32>,
    pub cold: Vec<f32>,
    pub drink: Vec<f32>,
    pub water_value: Vec<f32>,
    pub food_value: Vec<f32>,
    pub firewood_value: Vec<f32>,
    pub wood_value: Vec<f32>,
    pub building_value: Vec<f32>,
    pub land_value: Vec<f32>,
    pub metals: Vec<f32>,
    pub ways: Vec<f32>,
    /// The input Area.
    pub area: Vec<f32>,

    /// Where a village stands in the block: on land beside the water.
    pub spot: Vec<DVec2>,
}

impl WorkGround {
    pub fn new(g: &Ground, cancel: Cancel) -> Result<Self, NodeError> {
        let (land, res) = (g.land, g.resources);
        let grid = WorkGrid::new(land.region);
        cancel()?;
        let land_share = grid.share(&land.land);
        let is_most = |share: Vec<f32>| share.into_iter().map(|s| s > MOST).collect::<Vec<_>>();
        let is_land = is_most(land_share.clone());
        let water: Vec<bool> = land
            .sea
            .iter()
            .zip(&land.lake)
            .map(|(a, b)| *a || *b)
            .collect();
        let any = |v: &[bool]| -> Vec<bool> { grid.share(v).iter().map(|s| *s > 0.0).collect() };
        let fresh: Vec<bool> = (0..land.len())
            .map(|i| land.stream[i] || (land.lake[i] && !land.salt_lake[i]))
            .collect();
        cancel()?;
        let drains: Vec<f32> = land
            .area_km2
            .iter()
            .zip(&land.stream)
            .map(|(km2, stream)| if *stream { *km2 } else { 0.0 })
            .collect();
        let w = g.ways;
        let gate: Vec<f32> = (0..land.len())
            .map(|i| w.harbour[i].max(w.pass[i]).max(w.boat[i]))
            .collect();
        cancel()?;
        let on_land = |v: &[f32]| -> Vec<f32> {
            let v: Vec<f32> = v
                .iter()
                .zip(&land.land)
                .map(|(v, l)| if *l { *v } else { 0.0 })
                .collect();
            let mut mean = grid.mean(&v);
            for (m, s) in mean.iter_mut().zip(&land_share) {
                *m = if *s > 0.0 { *m / s } else { 0.0 };
            }
            mean
        };
        let block_m = grid.region.px;
        let block_km2 = block_m * block_m * 1e-6;
        let blocks = is_land.iter().filter(|l| **l).count();
        let out = Self {
            block_km2,
            land_km2: blocks as f64 * block_km2,
            water: is_most(grid.share(&water)),
            sea: any(&land.sea),
            stream: any(&land.stream),
            boat: grid
                .max(&g.ways.boat)
                .iter()
                .map(|v| *v >= BOAT_MIN)
                .collect(),
            drains_km2: grid.max(&drains),
            gate: grid.max(&gate),
            fresh: any(&fresh),
            height: grid.mean(&land.h),
            fields: grid.mean(&res.fields),
            wild: grid.mean(&res.wild),
            fish: on_land(&res.fish),
            wood: grid.mean(&res.wood),
            peat: grid.mean(&res.peat),
            building_ground: grid.mean(&res.building_ground),
            site_ground: on_land(&res.building_ground),
            cold: on_land(&res.cold),
            drink: on_land(&res.drink),
            water_value: on_land(&res.water),
            food_value: on_land(&res.food),
            firewood_value: on_land(&res.firewood),
            wood_value: on_land(&res.wood_reach),
            building_value: on_land(&res.building),
            land_value: on_land(&res.land_value),
            metals: on_land(&res.metals),
            ways: on_land(&g.ways.value),
            area: match g.area {
                Some(a) => on_land(a),
                None => vec![1.0; grid.len()],
            },
            spot: spots(land, &res.building_ground, &grid),
            land: is_land,
            grid,
        };
        cancel()?;
        Ok(out)
    }

    /// The middle of a block (m).
    pub fn center(&self, block: usize) -> DVec2 {
        let w = self.grid.w as usize;
        let (x, y) = ((block % w) as i64, (block / w) as i64);
        self.grid.region.pixel_center(x, y)
    }

    pub fn len(&self) -> usize {
        self.land.len()
    }

    pub fn is_empty(&self) -> bool {
        self.land.is_empty()
    }

    /// The block that holds a position inside the world.
    pub fn block_at(&self, land: &Land, p: DVec2) -> Option<usize> {
        land.cell_of(p).map(|i| self.grid.block_of(i))
    }
}

/// In each block the land cell with the best building ground, the one nearest to the middle of
/// the block of equal ones. A cell with a stream only when there is no other land.
fn spots(land: &Land, building_ground: &[f32], grid: &WorkGrid) -> Vec<DVec2> {
    let fine = land.region;
    let k = grid.k as usize;
    let (fw, fh) = (fine.w as usize, fine.h as usize);
    par::map_chunks(grid.len(), 256, |blocks| {
        blocks
            .map(|b| {
                let (bx, by) = (b % grid.w as usize, b / grid.w as usize);
                let middle = grid.region.pixel_center(bx as i64, by as i64);
                let mut best = (f64::NEG_INFINITY, f64::INFINITY, middle);
                for y in by * k..((by + 1) * k).min(fh) {
                    for x in bx * k..((bx + 1) * k).min(fw) {
                        let i = y * fw + x;
                        if !land.land[i] {
                            continue;
                        }
                        let ground = rounded(f64::from(building_ground[i]));
                        let good = if land.stream[i] { ground - 2.0 } else { ground };
                        let p = land.center(i);
                        let far = (p - middle).length_squared();
                        if good > best.0 || (good == best.0 && far < best.1) {
                            best = (good, far, p);
                        }
                    }
                }
                best.2
            })
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect()
}
