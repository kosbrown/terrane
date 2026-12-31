//! Boat routes: the output Boat Routes of Road Network, the ways of boats between places that
//! trade. The code of the roads builds them on a grid where the water is open and the land is
//! shut, so boats share their ways, and at first only the main routes are there.
//!
//! 1. **Water for boats** ([`water_for_boats`]) is the sea, a lake, or a river that is wide
//!    enough. Without Lakes and Rivers it is the ground below the sea level.
//!    A boat does not cross a strip of land that is thinner than a cell ([`FineWater`]).
//! 2. Near the shore a way costs more, so a route keeps away from it.
//! 3. Each link by boat gets a **landing** at both ends: the nearest cell of the same water. A
//!    link without such a water has no route.
//! 4. [`build_links`] makes the net of all links, [`main_routes`] the main routes.

use super::fine_water::FineWater;
use super::{MIN_CELLS_TO_SHORE, Network, NetworkSettings, SearchGrid, Town, build_links};
use super::{main_routes, network_paths};
use crate::trade::{self, Link, Traffic, Water};
use std::collections::BTreeMap;
use std::sync::Arc;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::distance::edt_banded;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::paths::PathSet;

/// A river carries boats from this width on: a part of the side of the map, because maps show
/// the rivers of a large land wider than they are, and never less than some metres.
const RIVER_SHARE: f64 = 0.002;
const RIVER_LEAST_M: f64 = 10.0;
/// Water at most so many cells wide is a river: its cells must touch each other.
const NARROW_CELLS: f64 = 3.0;
/// More water than this in a cell is open.
const OPEN_SHARE: f32 = 0.5;
/// Nearer to the shore than this part of the side, a way costs up to so many times as much.
const SHORE_BAND: f64 = 0.02;
const SHORE_COST: f64 = 3.0;
/// A landing is not farther from its place than this part of the side.
const LANDING_REACH: f64 = 0.05;
/// The four directions across a river.
const ACROSS: [(i64, i64); 4] = [(1, 0), (0, 1), (1, 1), (1, -1)];
const NO_WATER: u32 = u32::MAX;

/// What the grid of the boats has more than the grid of the roads.
#[derive(Debug)]
pub(super) struct BoatWater {
    /// The cost of each cell: 1 on open water, more near the shore, without end on land.
    pub cost: Vec<f32>,
    pub fine: FineWater,
}

/// The routes, and what the statistics say.
pub(super) struct BoatRoutes {
    pub paths: PathSet,
    /// Links by boat with a route.
    pub links: usize,
    /// Links by boat without a way on water.
    pub left_out: usize,
}

/// The routes of the links by boat `links` between `towns`. `water`: the input Lakes and Rivers;
/// without it the ground of `height` below the sea level is water.
pub(super) fn boat_routes(
    towns: &[Town],
    links: &[Link],
    land: &SearchGrid,
    (water, height): (Option<&Field>, Option<&Field>),
    s: &NetworkSettings,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<BoatRoutes, NodeError> {
    let mut out = BoatRoutes {
        paths: PathSet::default(),
        links: 0,
        left_out: links.len(),
    };
    if links.is_empty() {
        return Ok(out);
    }
    let below_sea = |h: &Field| {
        let sea = land.sea;
        Field::from_fn(FieldKind::Mask, h.region, |x, y, _| {
            f32::from(f64::from(h.data()[(y * h.region.w + x) as usize]) < sea)
        })
    };
    let from_height = match water {
        Some(_) => None,
        None => height.map(below_sea),
    };
    let Some(mask) = water.or(from_height.as_ref()) else {
        return Ok(out);
    };
    let (open, narrow) = water_for_boats(land, mask);
    cancel()?;
    let fine = FineWater::new(land, mask, &open, narrow);
    cancel()?;
    let grid = boat_grid(land, &open, fine)?;
    let (landings, links) = landings(towns, links, &grid, &waters(&grid, &open));
    out.left_out -= links.len();
    out.links = links.len();
    if links.is_empty() {
        return Ok(out);
    }
    let links = trade::by_age(&landings, &links);
    let traffic = Some(Traffic::default());
    let full = build_links(
        &landings,
        &links,
        traffic,
        true,
        &grid,
        s,
        grid.sea,
        cancel,
        &|_| (),
    )?;
    out.paths = if s.small_tracks {
        network_paths(&full, &landings, &grid)
    } else {
        let (net, hubs, grid): (Network, _, _) =
            main_routes::main_routes(&full, &landings, &[], &grid, s, grid.sea, cancel)?;
        network_paths(&net, &hubs, &grid)
    };
    Ok(out)
}

/// The longer side of the map in m: the same when the map is turned.
pub(super) fn side(grid: &SearchGrid) -> f64 {
    grid.region.px * grid.w.max(grid.h) as f64
}

/// The cells that a boat can be on, and those of them that are a river.
fn water_for_boats(grid: &SearchGrid, mask: &Field) -> (Vec<bool>, Vec<bool>) {
    let share = resample(mask, grid.region, Filter::Area);
    let share = share.data();
    let px = grid.region.px;
    let least = (RIVER_SHARE * side(grid)).max(RIVER_LEAST_M);
    let most = least.max(NARROW_CELLS * px);
    // the water goes on outside the map
    let at = |x: i64, y: i64| {
        let cell = grid.cell_at(x.clamp(0, grid.w - 1), y.clamp(0, grid.h - 1));
        cell.map_or(0.0, |c| share[c])
    };
    // the width of the water at a cell, and the direction in which it has this width
    let width = |cell: usize| {
        let (x, y) = grid.xy(cell);
        let mut best = (most, (0, 0));
        for (dx, dy) in ACROSS {
            let step = px * ((dx * dx + dy * dy) as f64).sqrt();
            let mut sum = f64::from(share[cell]) * step;
            for side in [1, -1] {
                let mut k = side;
                while sum < best.0 {
                    let v = at(x + k * dx, y + k * dy);
                    if v <= 0.0 {
                        break;
                    }
                    sum += f64::from(v) * step;
                    k += side;
                }
            }
            if sum < best.0 {
                best = (sum, (dx, dy));
            }
        }
        best
    };
    let mut open = vec![false; grid.len()];
    let mut narrow = vec![false; grid.len()];
    for cell in 0..grid.len() {
        let v = share[cell];
        if v <= 0.0 {
            continue;
        }
        let (wide, (dx, dy)) = width(cell);
        let (x, y) = grid.xy(cell);
        // the middle of a river that does not fill its cells; at a coast one side has more water
        let middle = wide < most && v >= at(x + dx, y + dy) && v >= at(x - dx, y - dy);
        open[cell] = wide >= least && (v > OPEN_SHARE || middle);
        narrow[cell] = open[cell] && wide < most;
    }
    // a river that goes on over the corner of two cells gets the wetter cell beside it
    for cell in 0..grid.len() {
        let (x, y) = grid.xy(cell);
        for dx in [-1, 1] {
            let Some(next) = grid.cell_at(x + dx, y + 1) else {
                continue;
            };
            let (Some(a), Some(b)) = (grid.cell_at(x + dx, y), grid.cell_at(x, y + 1)) else {
                continue;
            };
            let river = open[cell] && open[next] && (narrow[cell] || narrow[next]);
            if river && !open[a] && !open[b] {
                let wetter = if share[b] > share[a] { b } else { a };
                (open[wetter], narrow[wetter]) = (true, true);
            }
        }
    }
    (open, narrow)
}

/// The grid of the boats: flat, the land is shut, and the shore costs more.
fn boat_grid(land: &SearchGrid, open: &[bool], fine: FineWater) -> Result<SearchGrid, NodeError> {
    let r = land.region;
    let band = (SHORE_BAND * side(land)).max(MIN_CELLS_TO_SHORE * r.px);
    let mut shut = Field::new(FieldKind::Mask, r);
    let strip = |cell: usize| {
        let (x, y) = land.xy(cell);
        [(1, 0), (0, 1)].iter().any(|&(dx, dy)| {
            let next = land.cell_at(x + dx, y + dy);
            next.is_some_and(|n| open[n]) && !fine.is_joined(land, cell, (dx, dy))
        })
    };
    // a thin strip of land is a shore too
    for (cell, v) in shut.data_mut().iter_mut().enumerate() {
        *v = f32::from(!open[cell] || strip(cell));
    }
    let far = edt_banded(&shut, r, 0.5, band)?;
    let cost = |(open, far): (&bool, &f32)| {
        let near = 1.0 - (f64::from(*far) / band).min(1.0);
        if *open {
            (1.0 + (SHORE_COST - 1.0) * near) as f32
        } else {
            f32::INFINITY
        }
    };
    // for the round lines the land is what a lake is for a road
    let ground = |open: &bool| if *open { Water::Dry } else { Water::Lake };
    Ok(SearchGrid {
        heights: vec![land.sea; land.len()],
        water: Some(open.iter().map(ground).collect()),
        boats: Some(Arc::new(BoatWater {
            cost: open.iter().zip(far.data()).map(cost).collect(),
            fine,
        })),
        ..land.clone()
    })
}

/// The cost of a step of a boat on open water, `turn` for its turn: calm water, so only the
/// length counts. The cells give the direction. Wind and currents would come in here. The shore is
/// in [`BoatWater::cost`].
pub(super) fn step_cost(
    _grid: &SearchGrid,
    _from: usize,
    _to: usize,
    length: f64,
    turn: f64,
) -> f64 {
    length + turn
}

/// The number of the water of each cell; two joined cells have the same water.
fn waters(grid: &SearchGrid, open: &[bool]) -> Vec<u32> {
    let mut water = vec![NO_WATER; open.len()];
    let mut stack = Vec::new();
    for start in 0..open.len() {
        if !open[start] || water[start] != NO_WATER {
            continue;
        }
        water[start] = start as u32;
        stack.push(start);
        while let Some(cell) = stack.pop() {
            let (x, y) = grid.xy(cell);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if let Some(next) = grid.cell_at(x + dx, y + dy)
                    && open[next]
                    && water[next] == NO_WATER
                    && !grid.is_shut(x, y, (dx, dy))
                {
                    water[next] = start as u32;
                    stack.push(next);
                }
            }
        }
    }
    water
}

/// The landings as towns, and the links between them. Of all waters that both places of a link
/// can reach, the one with the shortest walks counts. The walks are shorter than the straight
/// way, or a boat has no use.
fn landings(
    towns: &[Town],
    links: &[Link],
    grid: &SearchGrid,
    water: &[u32],
) -> (Vec<Town>, Vec<Link>) {
    let near: BTreeMap<usize, _> = links
        .iter()
        .flat_map(|l| [l.a, l.b])
        .map(|t| (t, near_waters(&towns[t], grid, water)))
        .collect();
    let mut list: Vec<Town> = Vec::new();
    let mut at: BTreeMap<(usize, u32), usize> = BTreeMap::new();
    let mut out = Vec::new();
    for l in links {
        let straight = towns[l.a].pos.distance(towns[l.b].pos);
        let (from, to) = (&near[&l.a], &near[&l.b]);
        let both = from.iter().filter_map(|(w, a)| {
            let b = to.get(w)?;
            Some((a.0 + b.0, *w, a.1, b.1)).filter(|x| x.0 < straight && x.2 != x.3)
        });
        let Some((_, w, a, b)) = both.min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1))) else {
            continue;
        };
        let mut landing = |town: usize, cell: usize| {
            *at.entry((town, w)).or_insert_with(|| {
                list.push(Town {
                    pos: grid.spot(cell),
                    size: towns[town].size,
                });
                list.len() - 1
            })
        };
        let (a, b) = (landing(l.a, a), landing(l.b, b));
        out.push(Link {
            a: a.min(b),
            b: a.max(b),
            year: l.year,
        });
    }
    (list, out)
}

/// The waters near a town: how far each one is, and its nearest cell.
fn near_waters(town: &Town, grid: &SearchGrid, water: &[u32]) -> BTreeMap<u32, (f64, usize)> {
    let px = grid.region.px;
    let reach = (LANDING_REACH * side(grid)).max(2.0 * px);
    let r = (reach / px).ceil() as i64;
    let (x, y) = grid.xy(grid.cell_of(town.pos));
    let mut near: BTreeMap<u32, (f64, usize)> = BTreeMap::new();
    for cell in (-r..=r).flat_map(|dy| (-r..=r).filter_map(move |dx| grid.cell_at(x + dx, y + dy)))
    {
        let far = grid.spot(cell).distance(town.pos);
        if water[cell] == NO_WATER || far > reach {
            continue;
        }
        let best = near.entry(water[cell]).or_insert((far, cell));
        if far < best.0 {
            *best = (far, cell);
        }
    }
    near
}
