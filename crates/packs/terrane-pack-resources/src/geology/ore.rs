//! The draw of the ore places (docs/dev/v127/P1.md, section 5).
//!
//! The world is cut into cells of 16 km that start at (0, 0). In each cell and for each channel,
//! candidates come one after the other; the "appear value" of a candidate is the Ore amount from
//! which it exists. So a higher Ore amount only adds places, and a larger map keeps the old ones.
//! There is no fixed number, no smallest distance and no best spot.

use super::numbers::*;
use super::rocks::Rocks;
use super::{Missing, OrePlace};
use crate::land::{Cancel, Land};
use crate::names::class;
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;
use terrane_core::ops::par;

/// The hash of the amount of metal is the one of the place with this added to the salt.
const SALT_TONNES: u32 = 0x100;
/// Cells of the draw between two questions if the run is cancelled.
const STEP: usize = 32;

/// A candidate: position, appear value and a number 0 to 1 that decides if it becomes a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub pos: DVec2,
    pub appear: f64,
    pub chance: f64,
    n: u32,
}

/// The candidates of one cell of one channel, in the order of their appear value. The list has
/// no end.
pub fn candidates(seed: u64, c: &Channel, cx: i64, cy: i64) -> impl Iterator<Item = Candidate> {
    let expected = c.dmax() * (DRAW_CELL_M * DRAW_CELL_M * 1e-6) / PER_KM2;
    let salt = c.salt;
    let mut appear = 0.0;
    (0u32..).map(move |n| {
        let u = |k: u32| {
            let round = n.wrapping_mul(4).wrapping_add(k);
            f64::from(hash_unit(seed, salt, cx, cy, round))
        };
        appear -= fmath::ln64(1.0 - u(0)) / expected;
        Candidate {
            pos: DVec2::new(cx as f64 + u(1), cy as f64 + u(2)) * DRAW_CELL_M,
            appear,
            chance: u(3),
            n,
        }
    })
}

/// Metal in the ground of candidate `n`.
fn tonnes(seed: u64, c: &Channel, cx: i64, cy: i64, n: u32) -> f64 {
    match c.tonnes {
        Tonnes::Fixed(t) => t,
        Tonnes::Small(times) => {
            let u = hash_unit(seed, c.salt + SALT_TONNES, cx, cy, n);
            let step = ((u * 16.0) as usize).min(15);
            let z = if step < 8 {
                -NORMAL_STEPS[7 - step]
            } else {
                NORMAL_STEPS[step - 8]
            };
            let copper = SMALL_COPPER_T * fmath::exp64(SMALL_COPPER_SPREAD * z);
            times * copper.clamp(SMALL_COPPER_LIMITS.0, SMALL_COPPER_LIMITS.1)
        }
    }
}

/// Index of a class in [`Missing::next`]: coal, copper, tin, iron, salt.
fn kind(class: u16) -> usize {
    usize::from(class - class::COAL)
}

/// The places of a world at `ore_amount`: the drawn ones and the salt lakes. Order: class, then
/// cell, then channel, then candidate; salt lakes come last.
pub fn draw(
    rocks: &Rocks,
    land: &Land,
    area: Option<&[f32]>,
    ore_amount: f64,
    seed: u64,
    cancel: Cancel,
) -> Result<(Vec<OrePlace>, Missing), NodeError> {
    let mut missing = Missing::default();
    if !land.has_land() && !land.salt_lake.contains(&true) {
        return Ok((Vec::new(), missing));
    }
    let wanted = ore_amount.clamp(0.0, MAX_ORE_AMOUNT);
    let limit = MAX_PLACES / rocks.expected(cancel)?.max(1e-9);
    let amount = wanted.min(limit);
    if amount < wanted {
        missing.limited_to = Some(amount);
    }

    let rect = &land.world.rect;
    let cell = |v: f64| (v / DRAW_CELL_M).floor() as i64;
    let (x0, y0) = (cell(rect.min.x), cell(rect.min.y));
    let (x1, y1) = (cell(rect.max.x), cell(rect.max.y));
    let cells: Vec<(i64, i64)> = (y0..=y1)
        .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
        .collect();
    // is the candidate a place?
    let holds = |c: &Channel, dmax: f64, k: &Candidate| {
        let Some(i) = land.cell_of(k.pos).filter(|i| land.land[*i]) else {
            return false;
        };
        let least = k.chance * dmax;
        least < rocks.density(c, &rocks.site(k.pos, i))
    };

    let mut places = Vec::new();
    for from in (0..cells.len()).step_by(STEP) {
        cancel()?;
        let part = &cells[from..(from + STEP).min(cells.len())];
        let found = par::map_chunks(part.len(), 1, |r| {
            let mut out = Vec::new();
            for (cx, cy) in &part[r] {
                for c in &CHANNELS {
                    let dmax = c.dmax();
                    for k in candidates(seed, c, *cx, *cy).take_while(|k| k.appear <= amount) {
                        if holds(c, dmax, &k) {
                            out.push(OrePlace {
                                pos: k.pos,
                                class: c.class,
                                large: c.large,
                                tonnes: tonnes(seed, c, *cx, *cy, k.n),
                                appear: k.appear,
                            });
                        }
                    }
                }
            }
            out
        });
        places.extend(found.into_iter().flatten());
    }
    places.extend(salt_lakes(land, area));
    places.sort_by_key(|p| p.class); // stable

    let mut have = [false; 5];
    for p in &places {
        have[kind(p.class)] = true;
    }
    // go on for the kinds that the map has not; with the limit no higher amount can be used
    if missing.limited_to.is_none() {
        for c in CHANNELS.iter().filter(|c| !have[kind(c.class)]) {
            let dmax = c.dmax();
            let best = &mut missing.next[kind(c.class)];
            for from in (0..cells.len()).step_by(STEP) {
                cancel()?;
                let part = &cells[from..(from + STEP).min(cells.len())];
                let end = best.unwrap_or(MAX_ORE_AMOUNT);
                let found = par::map_chunks(part.len(), 1, |r| {
                    let (cx, cy) = part[r.start];
                    candidates(seed, c, cx, cy)
                        .skip_while(|k| k.appear <= amount)
                        .take_while(|k| k.appear <= end)
                        .find(|k| holds(c, dmax, k))
                        .map(|k| k.appear)
                });
                for a in found.into_iter().flatten() {
                    *best = Some(best.map_or(a, |b| b.min(a)));
                }
            }
        }
    }
    Ok((places, missing))
}

/// Each salt lake is one place: at the cell of the lake that is nearest to its middle.
fn salt_lakes(land: &Land, area: Option<&[f32]>) -> Vec<OrePlace> {
    let (w, h) = (land.region.w as usize, land.region.h as usize);
    let mut seen = vec![false; land.len()];
    let mut out = Vec::new();
    for start in 0..land.len() {
        if seen[start] || !land.salt_lake[start] {
            continue;
        }
        seen[start] = true;
        let mut lake = vec![start];
        let mut next = 0;
        while let Some(&c) = lake.get(next) {
            next += 1;
            let (x, y) = (c % w, c / w);
            for y in y.saturating_sub(1)..(y + 2).min(h) {
                for x in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = y * w + x;
                    if !seen[j] && land.salt_lake[j] {
                        seen[j] = true;
                        lake.push(j);
                    }
                }
            }
        }
        let sum: DVec2 = lake.iter().map(|c| land.center(*c)).sum();
        let middle = sum / lake.len() as f64;
        lake.sort_unstable();
        let mut best = (f64::INFINITY, None);
        for c in lake {
            let p = land.center(c);
            let d = p.distance_squared(middle);
            if d < best.0 && land.world.rect.contains(p) {
                best = (d, Some((c, p)));
            }
        }
        let Some((c, pos)) = best.1 else { continue };
        if area.is_none_or(|a| a[c] >= 0.5) {
            out.push(OrePlace {
                pos,
                class: class::SALT,
                large: true,
                tonnes: NO_END,
                appear: 0.0,
            });
        }
    }
    out
}
