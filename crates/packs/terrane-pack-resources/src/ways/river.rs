//! Boat rivers: streams with enough flow for a boat, and landings along them.

use super::pick::{Candidate, spaced};
use super::{MOST_PLACES, WayPlace, near_edge};
use crate::land::{Cancel, Land, WorkGrid, down};
use crate::names::class;
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::ops::flow::priority_flood::NONE;
use terrane_core::ops::{fmath, par};

/// A drawn river and the lowest line of the ground can be this many cells apart.
const DRAWN_CELLS: i64 = 2;
/// Metres and cells of river between two landings.
const LANDING_EVERY_M: f64 = 5000.0;
const LANDING_EVERY_CELLS: f64 = 12.0;
/// A landing looks this far for level ground: m and cells.
const BANK_SEARCH_M: f64 = 400.0;
const BANK_SEARCH_CELLS: f64 = 3.0;
/// Slopes count in steps of this many degrees.
const SLOPE_STEP_DEG: f32 = 0.25;
/// A river with this many times the flow of a small boat river has the best landings.
const BEST_FLOW: f64 = 30.0;

/// The ground and the flow behind each stream cell of S; 0 where no stream is.
pub struct StreamFlow {
    pub area_km2: Vec<f32>,
    pub discharge: Vec<f32>,
}

impl StreamFlow {
    /// With water keys a stream is where Water Bodies drew it, and the flow is in the lowest
    /// cells. So a stream cell takes the largest values of the land close to it.
    pub fn of(land: &Land, cancel: Cancel) -> Result<Self, NodeError> {
        let around = if land.given.water { DRAWN_CELLS } else { 0 };
        let values = |v: &[f32]| -> Result<Vec<f32>, NodeError> {
            cancel()?;
            let parts = par::map_chunks(land.len(), 4096, |r| {
                r.map(|i| match land.stream[i] {
                    true => cells_around(land, i, around)
                        .filter(|&j| land.land[j])
                        .fold(0.0f32, |m, j| m.max(v[j])),
                    false => 0.0,
                })
                .collect::<Vec<_>>()
            });
            Ok(parts.into_iter().flatten().collect())
        };
        Ok(Self {
            area_km2: values(&land.area_km2)?,
            discharge: values(&land.discharge)?,
        })
    }

    pub fn largest(&self) -> f64 {
        f64::from(self.discharge.iter().fold(0.0f32, |m, v| m.max(*v)))
    }
}

/// The cells in the square of `r` cells around cell `i`, row by row.
pub fn cells_around(land: &Land, i: usize, r: i64) -> impl Iterator<Item = usize> + use<> {
    let (w, h) = (i64::from(land.region.w), i64::from(land.region.h));
    let (x, y) = (i as i64 % w, i as i64 / w);
    ((y - r).max(0)..=(y + r).min(h - 1))
        .flat_map(move |y| ((x - r).max(0)..=(x + r).min(w - 1)).map(move |x| (y * w + x) as usize))
}

/// The stream cells that carry boats, and the landings.
pub fn boats(
    land: &Land,
    g: &WorkGrid,
    flow: &StreamFlow,
    boat_river: f64,
    harbours: &[WayPlace],
    cancel: Cancel,
) -> Result<(Vec<bool>, Vec<WayPlace>), NodeError> {
    let carries = |v: f32| f64::from(v) > boat_river;
    let boats: Vec<bool> = flow.discharge.iter().map(|v| carries(*v)).collect();
    cancel()?;
    if !boats.contains(&true) {
        return Ok((boats, Vec::new()));
    }

    // follow the lowest line up from each mouth and mark every few kilometres
    let step_m = LANDING_EVERY_M.max(LANDING_EVERY_CELLS * land.px);
    let w = land.region.w as usize;
    let on_line = |i: usize| {
        land.land[i]
            && carries(land.discharge[i])
            && cells_around(land, i, DRAWN_CELLS).any(|j| boats[j])
    };
    let mut from_mouth = vec![f64::NAN; land.len()];
    let mut candidates = Vec::new();
    for (k, &c) in land.stack.iter().enumerate() {
        if k.is_multiple_of(4096) {
            cancel()?;
        }
        let i = c as usize;
        if !on_line(i) {
            continue;
        }
        let to = land.recv[i];
        let below = match to {
            NONE => f64::NAN,
            to => from_mouth[to as usize],
        };
        let mark = if below.is_nan() {
            from_mouth[i] = 0.0;
            // a river that leaves the map has no mouth here
            to != NONE && !land.land[to as usize]
        } else {
            let straight = (to as usize).abs_diff(i) == 1 || (to as usize).abs_diff(i) == w;
            let length = if straight {
                1.0
            } else {
                std::f64::consts::SQRT_2
            };
            from_mouth[i] = below + length * land.px;
            (from_mouth[i] / step_m).floor() > (below / step_m).floor()
        };
        if mark && let Some(bank) = bank(land, i) {
            let wealth = fmath::ln64(f64::from(land.discharge[i]) / boat_river);
            candidates.push(Candidate {
                cell: bank as u32,
                rank: (wealth.max(0.0) * 256.0) as u32,
                tie: c,
            });
        }
    }
    candidates.retain(|c| {
        let b = g.block_of(c.cell as usize) as u32;
        !near_edge(g, b % g.w, b / g.w)
    });
    let taken: Vec<DVec2> = harbours.iter().map(|p| p.pos).collect();
    let room = MOST_PLACES.saturating_sub(taken.len());
    let landings = spaced(land, candidates, &taken, 0.5 * step_m, room)
        .into_iter()
        .map(|c| {
            let i = c.cell as usize;
            let wealth = f64::from(c.rank) / 256.0 / fmath::ln64(BEST_FLOW);
            let level = down(f64::from(land.slope_deg[i]), 4.0, 12.0);
            WayPlace {
                pos: land.center(i),
                class: class::LANDING,
                score: ((0.5 + 0.5 * wealth.min(1.0)) * (0.4 + 0.6 * level)) as f32,
            }
        })
        .collect();
    Ok((boats, landings))
}

/// The most level dry cell beside the river near cell `i`; of equal ones the nearest.
fn bank(land: &Land, i: usize) -> Option<usize> {
    let r = (BANK_SEARCH_M / land.px).max(BANK_SEARCH_CELLS).round() as i64;
    let at = land.center(i);
    cells_around(land, i, r)
        .filter(|&j| {
            land.land[j]
                && !land.stream[j]
                && cells_around(land, j, DRAWN_CELLS).any(|k| land.stream[k])
        })
        .min_by_key(|&j| {
            let slope = (land.slope_deg[j] / SLOPE_STEP_DEG) as u32;
            let far = (land.center(j).distance(at) / land.px).round() as u32;
            (slope, far, j)
        })
}
