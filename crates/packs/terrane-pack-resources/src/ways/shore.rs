//! Harbours: calm shore with level and low ground, better at the mouth of a river. Lakes with
//! room for boats get landings by the same rule.

use super::pick::{Candidate, spaced};
use super::river::{StreamFlow, cells_around};
use super::{FULL_SIZE_SIDE_M, MOST_PLACES, WayPlace, near_edge, size_factor};
use crate::land::{Cancel, Land, WorkGrid, down, field, up};
use crate::names::class;
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::distance::edt_banded;
use terrane_core::ops::hash::hash;
use terrane_core::ops::{fmath, par};

/// Shore: land this close to the water (cells).
const SHORE_CELLS: f64 = 2.5;
/// A harbour at Harbours 1 has a higher score than this.
const LEAST_SCORE: f64 = 0.25;
/// The best score of the rule: a calm level place at a large river mouth.
const BEST_SCORE: f64 = 1.2;
/// Least distance between two harbours: m on a world of 16 km and more, and cells.
const SPACING_M: f64 = 3500.0;
const SPACING_CELLS: f64 = 12.0;
/// The ground of a harbour is lower than this above the water (m).
const LOW_GROUND_M: f32 = 15.0;
/// The mouth of a river counts from this far (cells).
const MOUTH_CELLS: i64 = 4;
/// The ground behind a river that makes a harbour a little better, and much better (km2, on a
/// world of 16 km). On a wider world only larger rivers count, else each stream has a harbour.
const MOUTH_KM2: (f64, f64) = (5.0, 60.0);
/// Open water farther away than this makes no higher waves (m).
const FETCH_MAX_M: f64 = 20_000.0;
const DIRECTIONS: usize = 16;
/// Input Exposure is a mean over all directions, so an open straight coast has 0.5. This is
/// calm, and this is open.
const EXPOSURE_RANGE: (f64, f64) = (0.1, 0.5);
/// The way to the next land is known up to this distance (cells).
const TRACE_BAND_CELLS: f64 = 32.0;
/// A lake is large enough for harbours from this size (km2).
const LAKE_KM2: f64 = 25.0;
/// Scores are rounded to whole parts of this.
const SCORE_STEPS: f64 = 256.0;

/// The harbours (201) and the landings at large lakes (202).
pub fn harbours(
    land: &Land,
    g: &WorkGrid,
    flow: &StreamFlow,
    amount: f64,
    cancel: Cancel,
) -> Result<Vec<WayPlace>, NodeError> {
    if amount <= 0.0 {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let lakes = large_lakes(land, cancel)?;
    for (water, class, exposure) in [
        (&land.sea, class::HARBOUR, land.exposure.as_deref()),
        (&lakes, class::LANDING, None),
    ] {
        if !water.contains(&true) {
            continue;
        }
        let shore = Shore::new(land, water, exposure)?;
        let candidates = shore.candidates(g, flow, LEAST_SCORE / amount, cancel)?;
        let taken: Vec<DVec2> = out.iter().map(|p: &WayPlace| p.pos).collect();
        let spacing = (SPACING_M * size_factor(land)).max(SPACING_CELLS * land.px);
        let best = spaced(land, candidates, &taken, spacing, MOST_PLACES);
        out.extend(best.into_iter().map(|c| WayPlace {
            pos: land.center(c.cell as usize),
            class,
            score: (f64::from(c.rank) / SCORE_STEPS / BEST_SCORE).min(1.0) as f32,
        }));
    }
    Ok(out)
}

/// The cells of the lakes of [`LAKE_KM2`] and more.
fn large_lakes(land: &Land, cancel: Cancel) -> Result<Vec<bool>, NodeError> {
    let least = (LAKE_KM2 / (land.px * land.px * 1e-6)).max(1.0) as usize;
    let mut seen = vec![false; land.len()];
    let mut large = vec![false; land.len()];
    let mut lake: Vec<usize> = Vec::new();
    for start in 0..land.len() {
        if start.is_multiple_of(4096) {
            cancel()?;
        }
        if !land.lake[start] || seen[start] {
            continue;
        }
        lake.clear();
        lake.push(start);
        seen[start] = true;
        let mut next = 0;
        while next < lake.len() {
            if next % 4096 == 4095 {
                cancel()?;
            }
            for j in cells_around(land, lake[next], 1) {
                if land.lake[j] && !seen[j] {
                    seen[j] = true;
                    lake.push(j);
                }
            }
            next += 1;
        }
        if lake.len() >= least {
            for &i in &lake {
                large[i] = true;
            }
        }
    }
    Ok(large)
}

/// The shore of one kind of water.
struct Shore<'a> {
    land: &'a Land,
    water: &'a [bool],
    /// Input Exposure.
    exposure: Option<&'a [f32]>,
    /// Metres to the water.
    to_water: Field,
    /// Metres to the next cell without this water.
    to_land: Field,
    /// How many times larger a large river is than on a world of 16 km.
    large_river: f64,
}

impl<'a> Shore<'a> {
    fn new(
        land: &'a Land,
        water: &'a [bool],
        exposure: Option<&'a [f32]>,
    ) -> Result<Self, NodeError> {
        let distance = |of: bool, cells: f64| {
            let seeds: Vec<f32> = water.iter().map(|w| f32::from(*w == of)).collect();
            let seeds = field(FieldKind::Mask, land.region, &seeds)?;
            edt_banded(&seeds, land.region, 0.5, cells * land.px)
        };
        Ok(Self {
            land,
            water,
            exposure,
            to_water: distance(true, SHORE_CELLS + 1.0)?,
            to_land: distance(false, TRACE_BAND_CELLS)?,
            large_river: (land.side / FULL_SIZE_SIDE_M).max(1.0).sqrt(),
        })
    }

    fn candidates(
        &self,
        g: &WorkGrid,
        flow: &StreamFlow,
        least: f64,
        cancel: Cancel,
    ) -> Result<Vec<Candidate>, NodeError> {
        let (land, r) = (self.land, self.land.region);
        let [wx, wy] = r.world_px();
        let limit = SHORE_CELLS * land.px;
        let shore: Vec<usize> = (0..land.len())
            .filter(|&i| {
                let b = g.block_of(i) as u32;
                land.land[i]
                    && f64::from(self.to_water.data()[i]) <= limit
                    && !near_edge(g, b % g.w, b / g.w)
            })
            .collect();
        let mut out = Vec::new();
        for some in shore.chunks(8192) {
            cancel()?;
            let parts = par::map_chunks(some.len(), 256, |part| {
                part.filter_map(|k| {
                    let i = some[k];
                    let score = (self.score(i, flow) * SCORE_STEPS).round();
                    let (x, y) = (i as u32 % r.w, i as u32 / r.w);
                    (score > least * SCORE_STEPS).then(|| Candidate {
                        cell: i as u32,
                        rank: score as u32,
                        tie: hash(0, 0, wx + i64::from(x), wy + i64::from(y), 0),
                    })
                })
                .collect::<Vec<_>>()
            });
            out.extend(parts.into_iter().flatten());
        }
        Ok(out)
    }

    fn score(&self, i: usize, flow: &StreamFlow) -> f64 {
        let land = self.land;
        let level = down(f64::from(land.slope_deg[i]), 4.0, 12.0);
        let above = match land.sea[self.nearest_water(i)] {
            true => land.h[i] - land.world.sea_level,
            false => land.above_water[i],
        };
        if level <= 0.0 || above >= LOW_GROUND_M {
            return 0.0;
        }
        let river = cells_around(land, i, MOUTH_CELLS).fold(0.0f32, |m, j| m.max(flow.area_km2[j]));
        let mouth = up(
            f64::from(river) / self.large_river,
            MOUTH_KM2.0,
            MOUTH_KM2.1,
        );
        (1.0 - 0.7 * up(self.exposure(i), 0.15, 0.7)) * level * (0.7 + 0.5 * mouth)
    }

    fn nearest_water(&self, i: usize) -> usize {
        let at = self.land.center(i);
        cells_around(self.land, i, SHORE_CELLS.ceil() as i64)
            .filter(|&j| self.water[j])
            .min_by_key(|&j| {
                (
                    (self.land.center(j).distance(at) / self.land.px * 16.0) as u32,
                    j,
                )
            })
            .unwrap_or(i)
    }

    /// 0 = calm, 1 = open to the waves.
    fn exposure(&self, i: usize) -> f64 {
        if let Some(e) = self.exposure {
            // on the land the input can be 0 because it is no shore there
            let (mut sum, mut n) = (0.0, 0u32);
            for j in cells_around(self.land, i, SHORE_CELLS.ceil() as i64) {
                if self.water[j] {
                    sum += f64::from(e[j]);
                    n += 1;
                }
            }
            return up(
                sum / f64::from(n.max(1)),
                EXPOSURE_RANGE.0,
                EXPOSURE_RANGE.1,
            );
        }
        let start = self.land.center(self.nearest_water(i));
        let open: f64 = (0..DIRECTIONS)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / DIRECTIONS as f64;
                let (sin, cos) = fmath::sin_cos64(a);
                self.open_way(start, DVec2::new(cos, sin))
            })
            .sum();
        up(open / DIRECTIONS as f64, 1000.0, 10_000.0)
    }

    /// Metres of water from `start` in the direction `d`. Behind the map edge the water is open.
    fn open_way(&self, start: DVec2, d: DVec2) -> f64 {
        let px = self.land.px;
        let mut way = 0.0;
        while way < FETCH_MAX_M {
            let Some(i) = self.land.cell_of(start + d * way) else {
                return FETCH_MAX_M;
            };
            if !self.water[i] {
                return way;
            }
            // no land is nearer than this, whatever the direction
            way += (f64::from(self.to_land.data()[i]) - 1.5 * px).max(0.5 * px);
        }
        FETCH_MAX_M
    }
}
