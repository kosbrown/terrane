//! Easy ground, harbours, passes and boat rivers of Natural Ways (package P4,
//! docs/dev/v127/P4.md). No roads and no use by people: only what the land gives.
//!
//! | Value | Rule | File |
//! |---|---|---|
//! | Easy walking | many easy walks between start points in blocks of the world | [`walk`] |
//! | Pass | the highest saddle of a walk | [`walk`] |
//! | Harbour | calm shore with level and low ground | [`shore`] |
//! | Boat river | streams with enough flow, and landings along them | [`river`] |
//!
//! Resource Map and Settlements call [`ways`] with the first settings when Natural Ways is not
//! connected. It has no seed. All numbers are first values that can be tuned.

pub mod lines;
pub mod pick;
pub mod river;
pub mod shore;
pub mod walk;

use self::lines::WayLine;
use crate::land::{Cancel, Land, WorkGrid, down, field, reach_m};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::field::FieldKind;
use terrane_core::ops::distance::edt_banded;
use terrane_core::ops::par;
use terrane_core::params::Params;

/// Most places of one kind.
pub const MOST_PLACES: usize = 2000;
/// Sizes in metres shrink on worlds with a shorter side than this.
const FULL_SIZE_SIDE_M: f64 = 16_000.0;
/// This many cells of the work grid along the map edge have no place and no start point.
pub const EDGE_CELLS: u32 = 3;

/// Where a map falls from 1 to 0, as a part of the reach.
const HARBOUR_FADE: (f64, f64) = (0.15, 0.9);
const PASS_FADE: (f64, f64) = (0.1, 0.5);
const BOAT_FADE: (f64, f64) = (0.1, 0.6);
/// Weights in the best of the four.
const HARBOUR_WEIGHT: f32 = 0.95;
const PASS_WEIGHT: f32 = 0.7;
const BOAT_WEIGHT: f32 = 0.8;

/// A harbour, a river landing or a pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WayPlace {
    pub pos: DVec2,
    /// 201 to 203 (`names::class`).
    pub class: u16,
    /// How good it is, 0 to 1.
    pub score: f32,
}

/// The settings of Natural Ways. `Default` = the first values of the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaySettings {
    pub harbours: f64,
    pub passes: f64,
    /// m3 per second.
    pub boat_river: f64,
}

impl Default for WaySettings {
    fn default() -> Self {
        Self {
            harbours: 1.0,
            passes: 1.0,
            boat_river: 3.0,
        }
    }
}

impl WaySettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            harbours: p.float("harbours_amount")?,
            passes: p.float("passes_amount")?,
            boat_river: p.float("boat_river")?,
        })
    }
}

/// The natural ways of a world. The maps are on the grid S, 0 to 1, and 0 on the sea and lakes.
#[derive(Clone, Debug, Default)]
pub struct Ways {
    /// The best of the next four.
    pub value: Vec<f32>,
    pub easy: Vec<f32>,
    pub harbour: Vec<f32>,
    pub pass: Vec<f32>,
    pub boat: Vec<f32>,
    /// Harbours, then landings, then passes.
    pub places: Vec<WayPlace>,
    /// The largest flow of a stream (m3 per second).
    pub largest_river: f64,
    /// The lines of the picture.
    pub lines: Vec<WayLine>,
}

/// How much sizes in metres shrink on a small world, up to 1.
pub fn size_factor(land: &Land) -> f64 {
    (land.side / FULL_SIZE_SIDE_M).min(1.0)
}

/// The parts of `ways` that need the position of a cell in the work grid.
pub fn near_edge(g: &WorkGrid, x: u32, y: u32) -> bool {
    x < EDGE_CELLS || y < EDGE_CELLS || x + EDGE_CELLS >= g.w || y + EDGE_CELLS >= g.h
}

pub fn ways(land: &Land, s: &WaySettings, cancel: Cancel) -> Result<Ways, NodeError> {
    cancel()?;
    let n = land.len();
    if !land.has_land() {
        let zero = vec![0.0; n];
        return Ok(Ways {
            value: zero.clone(),
            easy: zero.clone(),
            harbour: zero.clone(),
            pass: zero.clone(),
            boat: zero,
            ..Ways::default()
        });
    }
    let g = WorkGrid::new(land.region);
    let reach = reach_m(0.0, land.side, land.px);
    let flow = river::StreamFlow::of(land, cancel)?;
    let harbours = shore::harbours(land, &g, &flow, s.harbours, cancel)?;
    let (boats, landings) = river::boats(land, &g, &flow, s.boat_river, &harbours, cancel)?;
    let walks = walk::walks(land, &g, &flow, s.passes, reach, cancel)?;

    let fade = |cells: Vec<usize>, part| fade(land, &cells, reach, part, cancel);
    let harbour = fade(cells_of(land, &harbours), HARBOUR_FADE)?;
    let pass = fade(cells_of(land, &walks.passes), PASS_FADE)?;
    let boat = fade((0..n).filter(|&i| boats[i]).collect(), BOAT_FADE)?;
    let mut easy = g.to_fine(&walks.easy);
    for (v, land) in easy.iter_mut().zip(&land.land) {
        *v = if *land { v.clamp(0.0, 1.0) } else { 0.0 };
    }
    cancel()?;
    let value = (0..n)
        .map(|i| {
            easy[i]
                .max(HARBOUR_WEIGHT * harbour[i])
                .max(PASS_WEIGHT * pass[i])
                .max(BOAT_WEIGHT * boat[i])
        })
        .collect();
    Ok(Ways {
        value,
        easy,
        harbour,
        pass,
        boat,
        places: [harbours, landings, walks.passes].concat(),
        largest_river: flow.largest(),
        lines: lines::lines(&g, &walks.half_uses),
    })
}

fn cells_of(land: &Land, places: &[WayPlace]) -> Vec<usize> {
    places.iter().filter_map(|p| land.cell_of(p.pos)).collect()
}

/// 1 near `cells` and 0 far from them; the distances are parts of the reach. 0 on water.
fn fade(
    land: &Land,
    cells: &[usize],
    reach: f64,
    (full, end): (f64, f64),
    cancel: Cancel,
) -> Result<Vec<f32>, NodeError> {
    cancel()?;
    let mut seeds = vec![0.0; land.len()];
    if cells.is_empty() {
        return Ok(seeds);
    }
    for &i in cells {
        seeds[i] = 1.0;
    }
    let (full, end) = (full * reach, end * reach);
    let seeds = field(FieldKind::Mask, land.region, &seeds)?;
    let distance = edt_banded(&seeds, land.region, 0.5, end)?;
    cancel()?;
    let parts = par::map_chunks(land.len(), 4096, |r| {
        r.map(|i| match land.land[i] {
            true => down(f64::from(distance.data()[i]), full, end) as f32,
            false => 0.0,
        })
        .collect::<Vec<_>>()
    });
    Ok(parts.into_iter().flatten().collect())
}
