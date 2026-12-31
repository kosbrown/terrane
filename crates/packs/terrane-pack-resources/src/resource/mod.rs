//! The seven resources, the total and the people of Resource Map.
//!
//! Settlements calls [`resources`] with the first settings when Resource Map is not connected.
//!
//! R is how far people walk (Reach), k = R / 2000 m. A circle is the mean over all ground and
//! water within a radius; it is what people can reach. All numbers are first values that can be
//! tuned (docs/dev/v127/P2.md).
//!
//! | Value | Rule |
//! |---|---|
//! | Water | the best of: a fresh lake or a stream for 200 people near, 0.7 x a well, 0.8 x a spring |
//! | Food | fields, wild food and fish within reach; 60 people for each km2 give 1 |
//! | Firewood and Coal | wood, dung and peat within reach (100 people for each km2 give 1), and 0.6 for coal near |
//! | Building Material | timber, stone and clay within half the reach; each one alone gives up to 0.75 |
//! | Land | flat, dry and safe ground within 250 m x k |
//! | Metals and Salt | how near copper, tin, iron and salt are |
//! | Total | the smallest of the first five x (1 + 0.2 metals + 0.2 ways) / 1.4 |
//! | People | people that food, wood and water within reach can keep |
//!
//! Salt from the sea comes from the salt map, but not near a salt place: the key
//! `user.deposit.salt` also holds the spots of the places, and [`Minerals::sea_salt`] does not.
//! So the result is the same with and without the wires.

pub mod grid;
pub mod places;
pub mod sources;

use crate::geology::{Minerals, OrePlace, ROCK_SOIL, ROCK_WELLS};
use crate::land::{Cancel, Land, down, drinking_people, reach_m, up};
use crate::names::class;
use crate::ways::{WayPlace, Ways};
use glam::DVec2;
use grid::{Nearest, Size, circle_mean, circle_sum};
use std::collections::BTreeMap;
use terrane_core::error::NodeError;
use terrane_core::ops::flow::priority_flood::Grid;
use terrane_core::ops::hash::hash;
use terrane_core::ops::{fmath, par};
use terrane_core::params::Params;

/// The settings of Resource Map. `Default` = the first values of the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResourceSettings {
    /// Values = At the place (off: Within reach).
    pub at_place: bool,
    /// m; 0 = from the size of the world.
    pub reach: f64,
    /// Percent.
    pub farm_slope: f64,
    /// Degrees.
    pub building_slope: f64,
    /// m.
    pub height_above_water: f64,
    /// For each km2.
    pub people_on_best_fields: f64,
}

impl Default for ResourceSettings {
    fn default() -> Self {
        Self {
            at_place: false,
            reach: 0.0,
            farm_slope: 25.0,
            building_slope: 15.0,
            height_above_water: 4.0,
            people_on_best_fields: 90.0,
        }
    }
}

impl ResourceSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            at_place: p.choice("values")? == "place",
            reach: p.float("reach")?,
            farm_slope: p.float("farm_slope")?,
            building_slope: p.float("building_slope")?,
            height_above_water: p.float("height_above_water")?,
            people_on_best_fields: p.float("people_on_best_fields")?,
        })
    }
}

/// Rock and ore for Resource Map, from the mask keys and a wire or from [`Minerals`]. The maps
/// are on S.
#[derive(Clone, Debug, Default)]
pub struct MineralView {
    /// How well the rock gives well water, 0 to 1.
    pub wells: Vec<f32>,
    /// Soil factor of the rock, 0 to 1.2.
    pub soil: Vec<f32>,
    pub clay: Vec<f32>,
    pub stone: Vec<f32>,
    pub peat: Vec<f32>,
    /// Salt from the sea on a dry coast (also from `user.deposit.salt`).
    pub salt: Vec<f32>,
    pub places: Vec<OrePlace>,
}

impl From<Minerals> for MineralView {
    fn from(m: Minerals) -> Self {
        let factor = |table: &[f32; 7]| {
            m.rock
                .iter()
                .map(|&r| table[usize::from(r.min(6))])
                .collect()
        };
        Self {
            wells: factor(&ROCK_WELLS),
            soil: factor(&ROCK_SOIL),
            clay: m.clay,
            stone: m.stone,
            peat: m.peat,
            salt: m.sea_salt,
            places: m.places,
        }
    }
}

/// The ways for Resource Map, from a wire, from the mask keys or from [`Ways`]. The maps are on S.
#[derive(Clone, Debug, Default)]
pub struct WayView {
    pub value: Vec<f32>,
    pub harbour: Vec<f32>,
    pub pass: Vec<f32>,
    pub boat: Vec<f32>,
    pub places: Vec<WayPlace>,
}

impl From<Ways> for WayView {
    fn from(w: Ways) -> Self {
        Self {
            value: w.value,
            harbour: w.harbour,
            pass: w.pass,
            boat: w.boat,
            places: w.places,
        }
    }
}

/// The resources of a world. The maps are on S and hold 0 to 1, if no unit is named. The values
/// for `user.land.*` have the units of `land::keys::LandCode`.
#[derive(Clone, Debug, Default)]
pub struct Resources {
    pub water: Vec<f32>,
    pub food: Vec<f32>,
    /// Firewood and Coal.
    pub firewood: Vec<f32>,
    /// Building Material.
    pub building: Vec<f32>,
    pub land_value: Vec<f32>,
    /// Metals and Salt.
    pub metals: Vec<f32>,
    pub ways: Vec<f32>,
    pub total: Vec<f32>,
    /// A number of people.
    pub people: Vec<f32>,
    pub fields: Vec<f32>,
    pub wild: Vec<f32>,
    /// People for each km2, 0 to 20.
    pub fish: Vec<f32>,
    pub wood: Vec<f32>,
    pub wood_reach: Vec<f32>,
    pub building_ground: Vec<f32>,
    /// A number of people.
    pub drink: Vec<f32>,
    pub peat: Vec<f32>,
    /// The wood need of one person, 0.5 to 2.5.
    pub cold: Vec<f32>,
    pub springs: Vec<DVec2>,
    /// The values of Values = At the place, only with that setting.
    pub place: Option<PlaceMaps>,
}

/// The maps that differ with Values = At the place: only the ground itself counts.
#[derive(Clone, Debug, Default)]
pub struct PlaceMaps {
    pub food: Vec<f32>,
    pub firewood: Vec<f32>,
    pub building: Vec<f32>,
    pub land_value: Vec<f32>,
    pub total: Vec<f32>,
}

/// Trees everywhere without the key `trees`.
pub const TREES: f32 = 0.6;
/// A stream for this many people makes the ground beside it a field, also in a desert.
const FIELD_STREAM_PEOPLE: f32 = 5000.0;
/// A spring flows for this many people or more.
const SPRING_PEOPLE: f64 = 40.0;
/// People who can drink from one km2 of a fresh lake, and from a very good well or spring.
const LAKE_PEOPLE_PER_KM2: f64 = 10_000.0;
const WELL_PEOPLE: f64 = 1000.0;
const SPRING_DRINKERS: f64 = 200.0;
/// People that the best wood of one km2 keeps warm at a need of 1 m3 in a year.
const WOOD_PEOPLE: f64 = 300.0;
/// Rocks with this value for wells or more are loose ground.
const LOOSE_WELLS: f32 = 0.95;
/// Salt from the sea counts from this value of the salt map.
const SEA_SALT_MIN: f32 = 0.2;
/// The level of the ground water is a mean over a circle of this radius (m).
const GROUND_WATER_M: f64 = 100.0;
/// Salt of the hash for equal springs.
const SPRING_SALT: u32 = 0x5350_4e47;

const CHUNK: usize = 4096;

/// One value for each cell, in parallel; 0 on water. `cancel` is asked before and after.
fn on_land(
    land: &Land,
    cancel: Cancel,
    f: impl Fn(usize) -> f64 + Sync,
) -> Result<Vec<f32>, NodeError> {
    cells(
        land.len(),
        cancel,
        |i| if land.land[i] { f(i) } else { 0.0 },
    )
}

fn cells(n: usize, cancel: Cancel, f: impl Fn(usize) -> f64 + Sync) -> Result<Vec<f32>, NodeError> {
    cancel()?;
    let parts = par::map_chunks(n, CHUNK, |r| r.map(|i| f(i) as f32).collect::<Vec<_>>());
    cancel()?;
    Ok(parts.into_iter().flatten().collect())
}

/// People who can drink from the stream of each cell; 0 where no stream is.
///
/// The streams of Water Bodies are wider than one cell or lie a little beside our own flow lines.
/// So a stream cell has the largest flow within 2 cells.
pub fn stream_people(land: &Land, cancel: Cancel) -> Result<Vec<f32>, NodeError> {
    let (w, h) = (land.region.w as usize, land.region.h as usize);
    let around = if land.given.water { 2 } else { 0 };
    on_land(land, cancel, |i| {
        if !land.stream[i] {
            return 0.0;
        }
        let (x, y) = (i % w, i / w);
        let mut flow = 0.0f32;
        for y in y.saturating_sub(around)..(y + around + 1).min(h) {
            for x in x.saturating_sub(around)..(x + around + 1).min(w) {
                if !land.sea[y * w + x] {
                    flow = flow.max(land.discharge[y * w + x]);
                }
            }
        }
        drinking_people(f64::from(flow))
    })
}

/// People who can drink from the fresh lake of each cell (the whole lake); 0 elsewhere.
fn lake_people(land: &Land, cancel: Cancel) -> Result<Vec<f32>, NodeError> {
    let grid = Grid::of(&land.region)?;
    let mut people = vec![0.0f32; land.len()];
    let fresh = |i: usize| land.lake[i] && !land.salt_lake[i];
    let mut lake: Vec<u32> = Vec::new();
    for start in 0..land.len() {
        if start.is_multiple_of(CHUNK) {
            cancel()?;
        }
        if !fresh(start) || people[start] != 0.0 {
            continue;
        }
        lake.clear();
        lake.push(start as u32);
        people[start] = 1.0;
        let mut next = 0;
        while next < lake.len() {
            if next.is_multiple_of(CHUNK) {
                cancel()?;
            }
            let c = lake[next];
            for j in (0..8).filter_map(|d| grid.neighbour(c, d)) {
                if fresh(j as usize) && people[j as usize] == 0.0 {
                    people[j as usize] = 1.0;
                    lake.push(j);
                }
            }
            next += 1;
        }
        let km2 = lake.len() as f64 * land.px * land.px * 1e-6;
        for &c in &lake {
            people[c as usize] = (km2 * LAKE_PEOPLE_PER_KM2).max(f64::MIN_POSITIVE) as f32;
        }
    }
    Ok(people)
}

/// `down(distance, a, b)` from the nearest place of `class`; 0 without one.
fn near_place(
    land: &Land,
    places: &[OrePlace],
    class: u16,
    (a, b): (f64, f64),
    cancel: Cancel,
) -> Result<Vec<f32>, NodeError> {
    let mut seed = vec![false; land.len()];
    let mut any = false;
    for i in places
        .iter()
        .filter(|p| p.class == class)
        .filter_map(|p| land.cell_of(p.pos))
    {
        seed[i] = true;
        any = true;
    }
    if !any {
        return Ok(vec![0.0; land.len()]);
    }
    let near = Nearest::new(|i| seed[i], size(land), land.px, cancel)?;
    on_land(land, cancel, |i| down(near.distance(i), a, b))
}

fn size(land: &Land) -> Size {
    Size {
        w: land.region.w as usize,
        h: land.region.h as usize,
    }
}

/// Springs come at the foot of steep ground. The world is cut into squares of 1500 m x k; the
/// best cell of each square is a spring when no better one is nearer than that. Near a river or a
/// lake (`river`, 0..1) a spring is of little use and counts less.
fn springs(land: &Land, river: &[f32], k: f64, cancel: Cancel) -> Result<Vec<usize>, NodeError> {
    let steep = on_land(land, cancel, |i| {
        f64::from(u8::from(land.slope_deg[i] > 10.0))
    })?;
    let share = circle_mean(&steep, size(land), 200.0 * k.max(0.3) / land.px, cancel)?;
    let side = 1500.0 * k;
    let [wx, wy] = land.region.world_px();
    let w = land.region.w as usize;
    // for each square: the score in 1/256, the hash of the cell, the cell
    let mut best: BTreeMap<(i64, i64), (u32, u32, usize)> = BTreeMap::new();
    for (i, share) in share.iter().enumerate() {
        if i.is_multiple_of(CHUNK) {
            cancel()?;
        }
        let area = f64::from(land.area_km2[i]);
        let ok = land.land[i]
            && !land.stream[i]
            && *share > 0.25
            && land.slope_deg[i] < 7.0
            && area > 0.05 * k * k
            && area < 2.0
            && drinking_people(f64::from(land.discharge[i])) > SPRING_PEOPLE;
        if !ok {
            continue;
        }
        let score = f64::from(*share) * (1.0 - 0.8 * f64::from(river[i]));
        if score <= 0.2 {
            continue;
        }
        let score = (score * 256.0).round() as u32;
        let (x, y) = (wx + (i % w) as i64, wy + (i / w) as i64);
        let me = (score, hash(0, SPRING_SALT, x, y, 0), i);
        let p = land.center(i) / side;
        let square = (p.x.floor() as i64, p.y.floor() as i64);
        let b = best.entry(square).or_insert(me);
        // of two equal ones the lower cell
        if (me.0, me.1) > (b.0, b.1) {
            *b = me;
        }
    }
    let mut out: Vec<usize> = best
        .iter()
        .filter(|((x, y), me)| {
            let here = land.center(me.2);
            !(-1..=1).any(|dy| {
                (-1..=1).any(|dx| {
                    best.get(&(x + dx, y + dy)).is_some_and(|o| {
                        (o.0, o.1, me.2) > (me.0, me.1, o.2)
                            && land.center(o.2).distance(here) < side
                    })
                })
            })
        })
        .map(|(_, me)| me.2)
        .collect();
    out.sort_unstable();
    Ok(out)
}

/// The water of a place, and what the other values need of it.
struct WaterMaps {
    value: Vec<f32>,
    /// People who can drink here.
    drink: Vec<f32>,
    /// The distance to a stream for more than 5,000 people (m).
    field_stream: Nearest,
    springs: Vec<usize>,
}

/// The height of the ground above the ground water (m).
///
/// The height above the first water downstream jumps where two valleys meet, but ground water
/// has no steps. So the level of the water is a mean over a small circle. Where the water leaves
/// the map before it meets a stream, the height above the map edge says nothing (0 at the edge
/// itself): there the ground is at least as high above water as the land around it.
fn above_ground_water(land: &Land, reach: f64, cancel: Cancel) -> Result<Vec<f32>, NodeError> {
    let circle = |v: &[f32], metres: f64| circle_mean(v, size(land), metres / land.px, cancel);
    let share = |sum: f32, of: f32| (of > 1e-4).then(|| f64::from(sum) / f64::from(of));
    let known = |i: usize| land.land[i] && land.reaches_water[i];
    let mut above = land.above_water.clone();
    if (0..land.len()).any(|i| land.land[i] && !known(i)) {
        let of = on_land(land, cancel, |i| f64::from(u8::from(known(i))))?;
        let sum = on_land(land, cancel, |i| f64::from(above[i]) * f64::from(of[i]))?;
        let total = |v: &[f32]| v.iter().map(|v| f64::from(*v)).sum::<f64>();
        let everywhere = total(&sum) / total(&of).max(1.0);
        let (near, near_of) = (circle(&sum, 0.5 * reach)?, circle(&of, 0.5 * reach)?);
        above = on_land(land, cancel, |i| {
            let own = f64::from(above[i]);
            if known(i) {
                own
            } else {
                own.max(share(near[i], near_of[i]).unwrap_or(everywhere))
            }
        })?;
    }
    let of = on_land(land, cancel, |_| 1.0)?;
    let level = on_land(land, cancel, |i| f64::from(land.h[i]) - f64::from(above[i]))?;
    let (level, of) = (
        circle(&level, GROUND_WATER_M)?,
        circle(&of, GROUND_WATER_M)?,
    );
    on_land(land, cancel, |i| {
        let level = share(level[i], of[i]).unwrap_or(0.0);
        (f64::from(land.h[i]) - level).max(0.0)
    })
}

fn water(
    land: &Land,
    m: &MineralView,
    above: &[f32],
    k: f64,
    cancel: Cancel,
) -> Result<WaterMaps, NodeError> {
    let stream = stream_people(land, cancel)?;
    let lakes = lake_people(land, cancel)?;
    let size = size(land);
    let near = |min: f32, lakes: Option<&[f32]>| {
        let seed = |i: usize| stream[i] > min || lakes.is_some_and(|l| l[i] > 0.0);
        Nearest::new(seed, size, land.px, cancel)
    };
    let source = near(crate::land::STREAM_PEOPLE as f32, Some(&lakes))?;
    // any stream at all: it wets the ground of a dry valley
    let any_stream = near(0.0, None)?;
    let field_stream = near(FIELD_STREAM_PEOPLE, None)?;
    let c = 1500.0 * k;
    let river = on_land(land, cancel, |i| down(source.distance(i), 0.15 * c, c))?;
    let springs = springs(land, &river, k, cancel)?;
    let mut is_spring = vec![false; land.len()];
    for &i in &springs {
        is_spring[i] = true;
    }
    let near_spring = Nearest::new(|i| is_spring[i], size, land.px, cancel)?;
    let well = on_land(land, cancel, |i| {
        let dry = f64::from(land.aridity[i]);
        let above = f64::from(above[i]);
        // the ground water lies deeper under dry land
        let deeper = 2.0 - up(dry, 0.3, 0.65) - 0.3 * up(dry, 0.65, 1.0);
        let depth = 1.0 + 0.4 * above * deeper;
        let mut v = down(depth, 5.0, 20.0) * f64::from(m.wells[i]);
        if dry < 0.2 {
            let people = any_stream.get(i).map_or(0.0, |(s, _)| f64::from(stream[s]));
            v *= up(people, 50.0, 500.0) * down(above, 3.0, 8.0);
        }
        v
    })?;
    let spring = on_land(land, cancel, |i| {
        down(near_spring.distance(i), 0.15 * c, 0.7 * c)
    })?;
    let value = on_land(land, cancel, |i| {
        let [r, w, s] = [river[i], well[i], spring[i]].map(f64::from);
        r.max(0.7 * w).max(0.8 * s)
    })?;
    let drink = on_land(land, cancel, |i| {
        let [r, w, s] = [river[i], well[i], spring[i]].map(f64::from);
        let from_river = source.get(i).map_or(0.0, |(c, _)| {
            // people take at most a fifth of a stream
            r * f64::from(lakes[c]).max(0.2 * f64::from(stream[c]))
        });
        from_river.max(WELL_PEOPLE * w).max(SPRING_DRINKERS * s)
    })?;
    Ok(WaterMaps {
        value,
        drink,
        field_stream,
        springs,
    })
}

/// Metals and Salt.
fn metals(
    land: &Land,
    m: &MineralView,
    peat_near: &[f32],
    r: f64,
    cancel: Cancel,
) -> Result<Vec<f32>, NodeError> {
    let band = (0.2 * r, 1.6 * r);
    let near = |c: u16| near_place(land, &m.places, c, band, cancel);
    let copper = near(class::COPPER)?;
    let tin = near(class::TIN)?;
    let iron = near(class::IRON)?;
    let salt = near(class::SALT)?;
    // the spots of the salt places are no sea salt
    let places: Vec<(DVec2, f64)> = m
        .places
        .iter()
        .filter(|p| p.class == class::SALT)
        .map(|p| {
            let spot = if p.large { 500.0 } else { 120.0 };
            (p.pos, 2.5 * f64::max(spot, 1.5 * land.px) + land.px)
        })
        .collect();
    let mut sea_salt: Vec<bool> = (0..land.len())
        .map(|i| land.land[i] && m.salt[i] >= SEA_SALT_MIN)
        .collect();
    let any = sea_salt.contains(&true);
    if any && !places.is_empty() {
        for (i, s) in sea_salt.iter_mut().enumerate().filter(|(_, s)| **s) {
            if i.is_multiple_of(CHUNK) {
                cancel()?;
            }
            let here = land.center(i);
            *s = !places.iter().any(|(p, r)| p.distance(here) < *r);
        }
    }
    let coast = if any {
        let near = Nearest::new(|i| sea_salt[i], size(land), land.px, cancel)?;
        on_land(land, cancel, |i| {
            near.get(i).map_or(0.0, |(s, d)| {
                f64::from(m.salt[s]).min(0.5) * down(d, band.0, band.1)
            })
        })?
    } else {
        Vec::new()
    };
    on_land(land, cancel, |i| {
        let bog = 0.4 * up(f64::from(peat_near[i]), 0.02, 0.12);
        let salt = f64::from(salt[i]).max(coast.get(i).map_or(0.0, |v| f64::from(*v)));
        let missing = [
            f64::from(copper[i]),
            f64::from(tin[i]),
            f64::from(iron[i]).max(bog),
            0.8 * salt,
        ]
        .iter()
        .fold(1.0, |p, v| p * (1.0 - 0.85 * v));
        1.0 - missing
    })
}

/// The ground that [`people_possible`] adds up, cell by cell.
struct PeopleGround<'a> {
    /// Food from fields, animals and plants (people for each km2).
    grown: &'a [f32],
    /// People for each km2 that the wood and the peat keep warm.
    burns: &'a [f32],
    /// How near coal is.
    coal: &'a [f32],
    /// 1 on land beside the sea.
    shore: &'a [f32],
    fresh_lake: &'a [f32],
}

/// How many people the land, the shore and the lakes within `r` metres can feed and keep warm.
///
/// The food of a place is a mean, so the edges of the map are mirrors there. A number of people is
/// a sum: only ground of the map counts, and no place has more than the whole map can feed.
fn people_possible(
    land: &Land,
    r: f64,
    g: &PeopleGround,
    cancel: Cancel,
) -> Result<Vec<f64>, NodeError> {
    let sum = |v: &[f32]| circle_sum(v, size(land), r / land.px, cancel);
    let cell_km2 = land.px * land.px * 1e-6;
    let ground = sum(&on_land(land, cancel, |_| 1.0)?)?;
    let grown = sum(g.grown)?;
    let burns = sum(g.burns)?;
    let shore = sum(g.shore)?;
    let lake = sum(g.fresh_lake)?;
    let one = |i: usize| {
        let ground = ground[i] * cell_km2;
        let shore_km = shore[i] * land.px * 1e-3;
        let fish = (10.0 * shore_km).min(20.0 * ground) + 6.0 * lake[i] * cell_km2;
        let food = grown[i] * cell_km2 + fish;
        let warm = burns[i] * cell_km2 + 200.0 * f64::from(g.coal[i]) * ground;
        food.min(warm)
    };
    let mut out = Vec::with_capacity(land.len());
    for i in 0..land.len() {
        if i % 4096 == 0 {
            cancel()?;
        }
        out.push(one(i));
    }
    Ok(out)
}

/// The resources of `land`.
pub fn resources(
    land: &Land,
    s: &ResourceSettings,
    m: &MineralView,
    ways: &WayView,
    cancel: Cancel,
) -> Result<Resources, NodeError> {
    let size = size(land);
    let px = land.px;
    let r = reach_m(s.reach, land.side, px);
    let k = r / 2000.0;
    let f64s = |v: &[f32], i: usize| f64::from(v[i]);
    let circle = |v: &[f32], metres: f64| circle_mean(v, size, metres / px, cancel);
    let deg = |i: usize| f64::from(land.slope_deg[i]);
    let temp = |i: usize| f64::from(land.temp[i]);
    let dry = |i: usize| f64::from(land.aridity[i]);
    let above_sea = |i: usize| f64::from(land.h[i]) - f64::from(land.world.sea_level);
    let trees = |i: usize| f64::from(land.trees.as_ref().map_or(TREES, |t| t[i]));

    let above = above_ground_water(land, r, cancel)?;
    let w = water(land, m, &above, k, cancel)?;

    // the ground itself
    let marsh = on_land(land, cancel, |i| {
        // height above water means nothing where no water is
        if land.area_km2[i] >= 5.0 || !land.reaches_water[i] {
            return 0.0;
        }
        down(deg(i), 0.5, 3.0) * down(f64s(&land.above_water, i), 1.0, 4.0) * up(dry(i), 0.8, 1.3)
    })?;
    let warm = |i: usize| up(temp(i), 2.0, 8.0) * (1.0 - 0.5 * up(temp(i), 28.0, 34.0));
    let q = k.max(0.3);
    let farm = s.farm_slope;
    let fields = on_land(land, cancel, |i| {
        let slope = 100.0 * fmath::tan64(deg(i).to_radians());
        let ground = match &land.soil {
            Some(v) => up(f64s(v, i), 0.15, 0.7),
            None => down(deg(i), 5.0, 30.0),
        };
        let mut soil = (ground * f64s(&m.soil, i)).min(1.0);
        if m.wells[i] >= LOOSE_WELLS {
            soil = soil.max(0.85);
        }
        let beside_stream = 0.9
            * down(w.field_stream.distance(i), 400.0 * q, 1000.0 * q)
            * down(f64s(&above, i), 6.0, 15.0);
        let rain = up(dry(i), 0.2, 0.65).max(beside_stream);
        down(slope, (0.2 * farm).min(5.0), farm)
            * soil
            * warm(i)
            * rain
            * (1.0 - 0.8 * f64s(&marsh, i))
            * up(above_sea(i), 1.5, 4.0)
    })?;
    let wild = on_land(land, cancel, |i| {
        down(deg(i), 20.0, 35.0) * up(dry(i), 0.1, 0.4) * warm(i)
    })?;

    // food, in people for each km2
    let columns = size.w;
    let shore_cells = on_land(land, cancel, |i| {
        let (x, y) = (i % columns, i / columns);
        let sea = (x > 0 && land.sea[i - 1])
            || (x + 1 < columns && land.sea[i + 1])
            || (y > 0 && land.sea[i - columns])
            || (y + 1 < size.h && land.sea[i + columns]);
        f64::from(u8::from(sea))
    })?;
    let shore = circle(&shore_cells, r)?;
    let lake_cells = cells(land.len(), cancel, |i| {
        f64::from(u8::from(land.lake[i] && !land.salt_lake[i]))
    })?;
    let fresh_lake = circle(&lake_cells, r)?;
    let fish = on_land(land, cancel, |i| {
        // a cell of shore has `px` metres of it in `px`^2
        let shore_km = f64s(&shore, i) * 1000.0 / px;
        (10.0 * shore_km).min(20.0) + 6.0 * f64s(&fresh_lake, i)
    })?;
    let grown = on_land(land, cancel, |i| {
        s.people_on_best_fields * f64s(&fields, i) + 10.0 * f64s(&wild, i)
    })?;
    let grown_near = circle(&grown, r)?;
    let food_of = |grown: &[f32], i: usize| f64s(grown, i) + f64s(&fish, i);

    // firewood, in people for each km2
    let need = |i: usize| (1.0 + 0.1 * (10.0 - temp(i))).clamp(0.5, 2.5);
    let wood = on_land(land, cancel, |i| {
        trees(i) * up(dry(i), 0.3, 0.8) * up(temp(i), 0.0, 8.0)
    })?;
    let burns = on_land(land, cancel, |i| {
        let forest = trees(i) * (1.0 - 0.8 * up(f64s(&fields, i), 0.3, 0.8)) * up(dry(i), 0.3, 0.8);
        let bushes = land.bushes.as_ref().map_or(0.0, |b| f64::from(b[i]));
        let wood = WOOD_PEOPLE * (forest + 0.06 * bushes) * up(temp(i), 0.0, 8.0) / need(i);
        10.0 * f64s(&wild, i) + wood + 150.0 * f64s(&m.peat, i)
    })?;
    let burns_near = circle(&burns, r)?;
    let coal = near_place(land, &m.places, class::COAL, (0.3 * r, 1.5 * r), cancel)?;
    let firewood =
        |burns: &[f32], i: usize| (f64s(burns, i) / 100.0 + 0.6 * f64s(&coal, i)).min(1.0);

    // building material
    let timber = on_land(land, cancel, |i| trees(i) * down(deg(i), 25.0, 40.0))?;
    let stone = on_land(land, cancel, |i| f64s(&m.stone, i))?;
    let clay = on_land(land, cancel, |i| f64s(&m.clay, i))?;
    let material = |t: &[f32], s: &[f32], c: &[f32], i: usize| {
        let enough = |v: &[f32]| up(f64s(v, i), 0.02, 0.30);
        1.0 - (1.0 - 0.75 * enough(t)) * (1.0 - 0.65 * enough(s)) * (1.0 - 0.65 * enough(c))
    };
    let (timber_near, stone_near, clay_near) = (
        circle(&timber, r / 2.0)?,
        circle(&stone, r / 2.0)?,
        circle(&clay, r / 2.0)?,
    );

    // ground for houses
    let steep = on_land(land, cancel, |i| f64::from(u8::from(deg(i) > 32.0)))?;
    let steep_near = circle(&steep, 250.0 * k.max(0.2))?;
    let flood_height = s.height_above_water * k.clamp(0.35, 1.0);
    let slope = s.building_slope;
    let ground = on_land(land, cancel, |i| {
        let flood = if land.reaches_water[i] && flood_height > 0.0 {
            up(f64s(&land.above_water, i), flood_height / 4.0, flood_height).max(0.15)
        } else {
            1.0
        };
        // stones fall where more than about 15 % of the ground near is very steep
        let danger = up(f64s(&steep_near, i), 0.10, 0.20);
        down(deg(i), slope / 3.0, slope)
            * flood
            * up(above_sea(i), 2.0, 5.0)
            * (1.0 - 0.8 * f64s(&marsh, i))
            * (1.0 - 0.8 * danger)
    })?;
    let ground_near = circle(&ground, 250.0 * k.max(0.3))?;
    let houses = |near: &[f32], i: usize| {
        (1.25 * f64s(near, i)).min(1.0) * (3.0 * f64s(&ground, i)).min(1.0)
    };

    let peat_near = circle(&m.peat, r)?;
    let metals = metals(land, m, &peat_near, r, cancel)?;
    let way = on_land(land, cancel, |i| f64s(&ways.value, i))?;
    let total = |[food, wood, building, houses]: [&[f32]; 4], i: usize| {
        let least = [&w.value, food, wood, building, houses]
            .iter()
            .fold(1.0f64, |m, v| m.min(f64s(v, i)));
        least * (1.0 + 0.2 * f64s(&metals, i) + 0.2 * f64s(&way, i)) / 1.4
    };

    let food = on_land(land, cancel, |i| (food_of(&grown_near, i) / 60.0).min(1.0))?;
    let fuel = on_land(land, cancel, |i| firewood(&burns_near, i))?;
    let building = on_land(land, cancel, |i| {
        material(&timber_near, &stone_near, &clay_near, i)
    })?;
    let land_value = on_land(land, cancel, |i| houses(&ground_near, i))?;
    let all = on_land(land, cancel, |i| {
        total([&food, &fuel, &building, &land_value], i)
    })?;
    let place = if s.at_place {
        let food = on_land(land, cancel, |i| (food_of(&grown, i) / 60.0).min(1.0))?;
        let firewood = on_land(land, cancel, |i| firewood(&burns, i))?;
        let building = on_land(land, cancel, |i| material(&timber, &stone, &clay, i))?;
        let land_value = on_land(land, cancel, |i| houses(&ground, i))?;
        let total = on_land(land, cancel, |i| {
            total([&food, &firewood, &building, &land_value], i)
        })?;
        Some(PlaceMaps {
            food,
            firewood,
            building,
            land_value,
            total,
        })
    } else {
        None
    };
    let people = people_possible(
        land,
        r,
        &PeopleGround {
            grown: &grown,
            burns: &burns,
            coal: &coal,
            shore: &shore_cells,
            fresh_lake: &lake_cells,
        },
        cancel,
    )?;
    let people = on_land(land, cancel, |i| match land_value[i] <= 0.2 {
        true => 0.0,
        false => people[i] * (2.0 * f64s(&w.value, i)).min(1.0),
    })?;
    Ok(Resources {
        water: w.value,
        food,
        firewood: fuel,
        building,
        land_value,
        metals,
        ways: way,
        total: all,
        people,
        wood_reach: on_land(land, cancel, |i| (f64s(&burns_near, i) / 100.0).min(1.0))?,
        building_ground: ground,
        drink: w.drink,
        peat: on_land(land, cancel, |i| f64s(&m.peat, i))?,
        cold: cells(land.len(), cancel, need)?,
        springs: w.springs.iter().map(|&i| land.center(i)).collect(),
        fields,
        wild,
        fish,
        wood,
        place,
    })
}
