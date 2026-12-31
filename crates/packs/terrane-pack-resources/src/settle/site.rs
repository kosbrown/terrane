//! How good each block is for a new place: the five needs, and the pull of rivers, their mouths,
//! bays, harbours, crossings and passes.

use super::ground::{WorkGround, rounded};
use super::numbers as n;
use crate::land::{down, up};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;

/// Salt of the random numbers.
const SALT_SITE: u32 = 0x5e77_1e01;

/// The values of all blocks.
pub struct Sites {
    /// The value below Iron, and at Iron; 0 = no place here.
    pub value: [Vec<f64>; 2],
    /// The value for a camp of gatherers; empty when the history has none.
    pub camps: Vec<f64>,
    /// The scarcest need of a camp in each block; empty like `camps`.
    pub camp_needs: Vec<u8>,
    /// 0 to 1.
    pub pull: Vec<f64>,
    /// The distance to other places here, as a share of the usual one.
    pub spacing: Vec<f64>,
}

impl Sites {
    pub fn new(g: &WorkGround, reach: f64, seed: u64, with_camps: bool) -> Self {
        let pull = pull(g, reach);
        let least = [&g.wood_value, &g.firewood_value].map(|wood| {
            let needs = [&g.water_value, &g.food_value, wood, &g.building_value];
            smallest(g, &[&needs[..], &[&g.land_value]].concat())
        });
        let spacing = spacing(&least[0], &pull);
        // coal helps only people at Iron
        let value = least.map(|v| values(g, &v, &pull, reach, seed));
        // a camp needs no fields and no stone; `Sim` counts its food
        let camps = match with_camps {
            true => values(
                g,
                &smallest(g, &[&g.water_value, &g.wood_value]),
                &pull,
                reach,
                seed,
            ),
            false => Vec::new(),
        };
        Self {
            value,
            camps,
            camp_needs: Vec::new(),
            pull,
            spacing,
        }
    }
}

/// Lets a value go down to 0 within `far` metres around each block, within 8 %: two passes with
/// the steps 1 and `sqrt(2)`.
pub fn fade(g: &WorkGround, v: &mut [f64], far: f64) {
    let (w, h) = (g.grid.w as usize, g.grid.h as usize);
    let step = g.grid.region.px / far;
    let side = step * std::f64::consts::SQRT_2;
    let mut pass = |order: &mut dyn Iterator<Item = usize>, back: isize| {
        for i in order {
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            for (dx, dy, less) in [(1, 0, step), (1, 1, side), (0, 1, step), (-1, 1, side)] {
                let (x, y) = (x - dx * back, y - dy * back);
                if (0..w as isize).contains(&x) && (0..h as isize).contains(&y) {
                    v[i] = v[i].max(v[y as usize * w + x as usize] - less);
                }
            }
        }
    };
    pass(&mut (0..w * h), 1);
    pass(&mut (0..w * h).rev(), -1);
}

/// The blocks beside `b`.
fn beside(g: &WorkGround, b: usize) -> impl Iterator<Item = usize> {
    let (w, h) = (g.grid.w as isize, g.grid.h as isize);
    let (x, y) = (b as isize % w, b as isize / w);
    (-1..=1)
        .flat_map(move |dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
        .filter(move |&(u, v)| (u, v) != (x, y) && (0..w).contains(&u) && (0..h).contains(&v))
        .map(move |(u, v)| (v * w + u) as usize)
}

/// The share of land in the circle of `radius` metres around `b`.
fn land_around(g: &WorkGround, sums: &[u32], b: usize, radius: f64) -> f64 {
    let (w, h) = (i64::from(g.grid.w), i64::from(g.grid.h));
    let (x, y) = (b as i64 % w, b as i64 / w);
    let r = radius / g.grid.region.px;
    let rows = r.floor() as i64;
    let (mut land, mut all) = (0i64, 0i64);
    for row in (y - rows).max(0)..=(y + rows).min(h - 1) {
        let dy = (row - y) as f64;
        let half = (r * r - dy * dy).max(0.0).sqrt().floor() as i64;
        let (first, last) = ((x - half).max(0), (x + half + 1).min(w));
        let at = |x: i64| i64::from(sums[(row * (w + 1) + x) as usize]);
        land += at(last) - at(first);
        all += last - first;
    }
    land as f64 / all as f64
}

/// How strongly the place itself pulls people, 0 to 1.
fn pull(g: &WorkGround, reach: f64) -> Vec<f64> {
    let w = g.grid.w as usize;
    let mut sums = Vec::with_capacity((w + 1) * g.grid.h as usize);
    for row in g.land.chunks(w) {
        let mut sum = 0;
        sums.push(sum);
        for land in row {
            sum += u32::from(*land);
            sums.push(sum);
        }
    }
    let circle_km2 = std::f64::consts::PI * reach * reach * 1e-6;
    let (small, large) = n::RIVER_CIRCLES;
    let ln = |v: f64| fmath::ln64(v.max(1e-12));
    let river: Vec<f64> = (0..g.len())
        .map(|b| match g.stream[b] {
            true => up(
                ln(f64::from(g.drains_km2[b]) / circle_km2),
                ln(small),
                ln(large),
            ),
            false => 0.0,
        })
        .collect();
    let mut pull: Vec<f64> = (0..g.len())
        .map(|b| {
            let gate = f64::from(g.gate[b]);
            let across = n::PULL_CROSSING * f64::from(g.ways[b]);
            let mut most = gate.max(river[b] * (n::PULL_RIVER + across));
            let meets_sea = beside(g, b).any(|o| g.water[o]);
            if g.land[b] && meets_sea {
                let around = land_around(g, &sums, b, n::BAY_REACHES * reach);
                let bay = up(around, n::BAY_LAND.0, n::BAY_LAND.1);
                let shore = n::PULL_SHORE + (1.0 - n::PULL_SHORE) * bay;
                // the mouth of a river: the river and the shore together
                let mouth = river[b] * (n::PULL_RIVER + n::PULL_SHORE);
                most = most.max(shore).max(mouth);
            }
            most
        })
        .collect();
    fade(g, &mut pull, n::PULL_REACHES * reach);
    pull.into_iter().map(|v| rounded(v.min(1.0))).collect()
}

/// The smallest of some needs in each block.
fn smallest(g: &WorkGround, needs: &[&Vec<f32>]) -> Vec<f64> {
    let least = |b: usize| needs.iter().map(|v| v[b]).fold(f32::INFINITY, f32::min);
    (0..g.len()).map(|b| least(b).into()).collect()
}

fn spacing(least: &[f64], pull: &[f64]) -> Vec<f64> {
    (least.iter().zip(pull))
        .map(|(least, pull)| {
            let good = n::DISTANCE_VALUE * least + n::DISTANCE_PULL * pull;
            let poor = down(rounded(good), 0.0, 1.0);
            n::DISTANCE_BEST + (n::DISTANCE_POOR - n::DISTANCE_BEST) * poor
        })
        .collect()
}

pub fn can_build(g: &WorkGround, b: usize) -> bool {
    [g.site_ground[b], g.area[b]]
        .iter()
        .all(|v| rounded(f64::from(*v)) >= n::SITE_MIN)
}

/// The value of each block for a new place, from its smallest need.
fn values(g: &WorkGround, least: &[f64], pull: &[f64], reach: f64, seed: u64) -> Vec<f64> {
    let mut water: Vec<f64> = g.fresh.iter().map(|f| f64::from(u8::from(*f))).collect();
    let (near, far) = n::SITE_WATER_REACHES;
    fade(g, &mut water, far * reach);
    let (w, h) = (g.grid.w as usize, g.grid.h as usize);
    (0..g.len())
        .map(|b| {
            let (x, y) = (b % w, b / w);
            let at_edge = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            if at_edge || !can_build(g, b) || !g.land[b] {
                return 0.0;
            }
            let value = least[b]
                * (1.0 + n::SITE_METALS * f64::from(g.metals[b]))
                * (1.0 + n::SITE_WATER * up(water[b], 0.0, 1.0 - near / far))
                * (1.0 + n::SITE_WAYS * f64::from(g.ways[b]))
                * (1.0 + n::SITE_PULL * pull[b]);
            let chance = f64::from(hash_unit(seed, SALT_SITE, x as i64, y as i64, 0));
            rounded(value) * (1.0 - n::SITE_CHANCE + 2.0 * n::SITE_CHANCE * chance)
        })
        .collect()
}
