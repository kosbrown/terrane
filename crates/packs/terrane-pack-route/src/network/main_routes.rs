//! Main routes: the trade routes of a map like those of the Middle Ages, a few long roads between
//! the places that matter most. Small tracks off, the first value.
//!
//! 1. The full net with all links is built first; it says how much trade each place has.
//! 2. **Hubs** are the places with the most people and trade ([`hubs`]). Their number depends on
//!    the size of the world, and no two of them are side by side.
//! 3. The links between hubs are the shortest tree over the full net, and a few more where the way
//!    round is too long.
//! 4. Each link gets a road from the search of `network`. The roads of the full net make it
//!    cheaper, and ground near a main route makes it dearer, so roads near each other join. A main
//!    route crosses a wide river ([`SearchGrid::with_ferries`]).
//! 5. The hubs trade with each other for all people around them. That is the traffic.

use super::{
    Limits, MoveCosts, Network, NetworkSettings, RoadGraph, Search, SearchGrid, Town, boats,
};
use crate::assist::AssistSettings;
use crate::trade::{self, Link, Traffic, Water};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::distance::edt_banded;
use terrane_core::ops::fmath;

/// Hubs on a world with sides of 16 km, and how their number grows with the side: 22 on 200 km.
const HUBS_16_KM: f64 = 8.0;
const HUBS_GROW: f64 = 0.4;
const FEWEST_HUBS: f64 = 3.0;
const MOST_HUBS: f64 = 30.0;
/// Two hubs are at least this part of the side of the land of one hub apart.
const APART: f64 = 0.6;
/// A hub counts in full from so many times that distance.
const FREE: f64 = 3.0;
/// Fewer hubs than one of so many that the map can have are too few.
const FEW: usize = 2;
/// At most one link more than the tree for so many hubs.
const HUBS_PER_EXTRA_LINK: usize = 3;
/// A new road nearer than this part of the width of the map to a main route costs so many times
/// more: it joins that route.
const NEAR_SHARE: f64 = 0.05;
const NEAR_COST: f32 = 2.5;
/// Pack animals go up steeper ground than carts: so many times Max grade. With Max grade alone a
/// main route over a pass had more bends than a map can show.
const STEEPER: f64 = 2.0;
/// A main route along a road of the full net costs this part.
const OVER_A_TRACK: f32 = 0.8;

/// The main routes between the hubs of the finished net `full`, the hubs, and the grid with the
/// ferries. `boats` are the
/// links by boat: they make a place important, and have no road.
pub(super) fn main_routes(
    full: &Network,
    towns: &[Town],
    boats: &[Link],
    grid: &SearchGrid,
    s: &NetworkSettings,
    sea_level: f64,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<(Network, Vec<Town>, SearchGrid), NodeError> {
    let grid = &grid.with_ferries();
    let trade = trade_of(full, towns, boats);
    let list = hubs(full, towns, &trade, grid, sea_level);
    let hubs = with_people_around(towns, &list);
    let max_grade = STEEPER * s.max_grade;
    let mut net = Network {
        town_cells: list.iter().map(|&t| full.town_cells[t]).collect(),
        roads: RoadGraph::new(grid.len()),
        traffic: Some(Traffic::without_tracks()),
        round: Some(max_grade),
        ..Network::default()
    };
    // the ways between the hubs over the full net
    let mut ways = Vec::new();
    for a in 0..hubs.len() {
        cancel()?;
        let to = &net.town_cells[a + 1..];
        for (k, way) in full
            .roads
            .ways(grid, net.town_cells[a], to)
            .into_iter()
            .enumerate()
        {
            if let Some((length, cells)) = way.filter(|w| w.0 > 0.0) {
                let year = full.traffic.as_ref().map_or(0.0, |t| t.year_of(&cells));
                ways.push(Way {
                    a,
                    b: a + 1 + k,
                    length,
                    year,
                });
            }
        }
    }
    ways.sort_by(|x, y| {
        x.length
            .total_cmp(&y.length)
            .then((x.a, x.b).cmp(&(y.a, y.b)))
    });
    let mut tree = shortest_tree(hubs.len(), &ways);
    let amount = |w: &Way| trade::amount(&hubs[w.a], &hubs[w.b], w.length);
    tree.sort_by(|x, y| {
        amount(y)
            .total_cmp(&amount(x))
            .then((x.a, x.b).cmp(&(y.a, y.b)))
    });

    let assist = AssistSettings {
        max_grade,
        sea_level,
    };
    let mut costs = MoveCosts::new(assist, s.reuse, grid.region.px, true);
    let mut search = Search::new(grid.len());
    let mut build = |net: &mut Network, way: &Way| -> Result<(), NodeError> {
        cancel()?;
        costs.ground = Some(ground(&full.roads, &net.roads, grid, s.reuse)?);
        let (a, b) = (net.town_cells[way.a], net.town_cells[way.b]);
        let cells = search.run(grid, &net.roads, a, b, &costs, cancel)?;
        net.roads.add_path(&cells);
        net.links_built += 1;
        net.direct_length += grid.distance(a, b);
        if let Some(t) = &mut net.traffic {
            t.add(&cells, 0.0, Some(way.year));
        }
        Ok(())
    };
    for way in &tree {
        build(&mut net, way)?;
    }
    // the way round may be twice as much longer as for a small road
    let limit = Limits::way_round(s);
    let mut extra = hubs.len() / HUBS_PER_EXTRA_LINK;
    for way in &ways {
        if extra == 0 {
            break;
        }
        let (a, b) = (net.town_cells[way.a], net.town_cells[way.b]);
        if net.roads.way(grid, a, b, limit * way.length).is_none() {
            build(&mut net, way)?;
            extra -= 1;
        }
    }
    net.trade_between(&hubs, &(0..hubs.len()).collect::<Vec<_>>(), grid, cancel)?;
    Ok((net, hubs, grid.clone()))
}

/// The way between two hubs over the full net.
#[derive(Clone, Copy)]
struct Way {
    a: usize,
    b: usize,
    length: f64,
    /// The first year in which the whole way is there.
    year: f32,
}

/// The trade of each town: the most traffic of a road at it, and its trade by boat.
fn trade_of(full: &Network, towns: &[Town], boats: &[Link]) -> Vec<f64> {
    let at_cell = full.traffic.as_ref().map(Traffic::most_at_cells);
    let on_roads = |cell: &usize| at_cell.as_ref().and_then(|t| t.get(cell)).copied();
    let mut trade: Vec<f64> = full
        .town_cells
        .iter()
        .map(|c| on_roads(c).unwrap_or(0.0))
        .collect();
    for l in boats {
        let far = towns[l.a].pos.distance(towns[l.b].pos).max(1.0);
        let amount = trade::amount(&towns[l.a], &towns[l.b], far);
        trade[l.a] += amount;
        trade[l.b] += amount;
    }
    trade
}

/// How many hubs a world has.
fn hub_count(grid: &SearchGrid) -> usize {
    let side = grid.region.px * (grid.len() as f64).sqrt();
    let n = HUBS_16_KM * fmath::powf64(side / 16_384.0, HUBS_GROW);
    n.clamp(FEWEST_HUBS, MOST_HUBS).round() as usize
}

/// The towns that are hubs, the most important first. People and trade count the same. Each hub
/// has a way to another one: a place alone on an island is none. When there are only a few places
/// with a road, all of them are hubs. With many separate nets the best nets get two hubs each.
fn hubs(
    full: &Network,
    towns: &[Town],
    trade: &[f64],
    grid: &SearchGrid,
    sea_level: f64,
) -> Vec<usize> {
    let count = hub_count(grid);
    let is_land = |c: &usize| grid.water(*c) != Water::Lake && grid.heights[*c] >= sea_level;
    let land = (0..grid.len()).filter(is_land).count().max(1) as f64;
    let apart = APART * grid.region.px * (land / count as f64).sqrt();
    let part = |v: f64, most: f64| if most > 0.0 { v / most } else { 0.0 };
    let largest = towns.iter().fold(0.0, |m, t| t.size.max(m));
    let most = trade.iter().fold(0.0, |m, t| t.max(m));
    let score = |t: usize| part(towns[t].size, largest) + part(trade[t], most);
    let group = full.roads.groups();
    let group_of = |t: usize| {
        full.roads
            .node(full.town_cells[t])
            .map(|n| group[n as usize])
    };
    let mut order: Vec<usize> = (0..towns.len())
        .filter(|&t| group_of(t).is_some())
        .collect();
    order.sort_by(|&a, &b| score(b).total_cmp(&score(a)).then(a.cmp(&b)));
    // few places, for example set by hand: each one counts, also side by side
    if order.len() <= count {
        return order;
    }
    let distance = |a: usize, b: usize| towns[a].pos.distance(towns[b].pos);
    let first = spread(&order, count, apart, &score, &distance);
    let mut picked = first.clone();
    while !picked.is_empty() {
        let alone = |t: &usize| {
            let others = picked.iter().filter(|p| group_of(**p) == group_of(*t));
            others.count() < 2
        };
        let left_out: Vec<_> = picked
            .iter()
            .filter(|t| alone(t))
            .map(|&t| group_of(t))
            .collect();
        if left_out.is_empty() {
            break;
        }
        order.retain(|&t| !left_out.contains(&group_of(t)));
        picked = spread(&order, count, apart, &score, &distance);
    }
    if FEW * picked.len() < count {
        // many separate nets, for example lakes: each one gets the way between its two best
        // places, until there are enough hubs
        for t in first {
            if picked.len() >= count {
                break;
            }
            if picked.iter().any(|p| group_of(*p) == group_of(t)) {
                continue;
            }
            let value = |b: usize| score(b) * (distance(t, b) / (FREE * apart)).min(1.0);
            let others = (0..towns.len()).filter(|&b| {
                group_of(b) == group_of(t) && full.town_cells[b] != full.town_cells[t]
            });
            let second = others.max_by(|&a, &b| value(a).total_cmp(&value(b)).then(b.cmp(&a)));
            picked.extend(second.into_iter().flat_map(|b| [t, b]));
        }
    }
    picked
}

/// Takes up to `count` towns of `order`, the best ones first. A town counts less near the towns
/// that are taken already, so that each part of the land gets one.
fn spread(
    order: &[usize],
    count: usize,
    apart: f64,
    score: &dyn Fn(usize) -> f64,
    distance: &dyn Fn(usize, usize) -> f64,
) -> Vec<usize> {
    let mut left: Vec<(usize, f64)> = order.iter().map(|&t| (t, f64::INFINITY)).collect();
    let mut picked: Vec<usize> = Vec::new();
    while picked.len() < count {
        let value = |&(t, far): &(usize, f64)| score(t) * (far / (FREE * apart)).min(1.0);
        // of equal ones the first
        let best = left.iter().fold(None, |best: Option<(f64, usize)>, l| {
            let v = value(l);
            if best.is_some_and(|b| b.0 >= v) {
                best
            } else {
                Some((v, l.0))
            }
        });
        let Some((_, t)) = best else { break };
        picked.push(t);
        for l in &mut left {
            l.1 = l.1.min(distance(l.0, t));
        }
        left.retain(|l| l.1 >= apart);
    }
    picked
}

/// The hubs with the people of all towns that have this hub as their nearest one.
fn with_people_around(towns: &[Town], hubs: &[usize]) -> Vec<Town> {
    let mut out: Vec<Town> = hubs.iter().map(|&t| towns[t]).collect();
    for (i, t) in towns.iter().enumerate() {
        if hubs.contains(&i) {
            continue;
        }
        let far = |k: &usize| towns[hubs[*k]].pos.distance(t.pos);
        let nearest = (0..hubs.len()).min_by(|a, b| far(a).total_cmp(&far(b)));
        if let Some(k) = nearest {
            out[k].size += t.size;
        }
    }
    out
}

/// The links of the shortest tree; `ways` has the shortest first.
fn shortest_tree(hubs: usize, ways: &[Way]) -> Vec<Way> {
    let mut group: Vec<usize> = (0..hubs).collect();
    let mut tree = Vec::new();
    for w in ways {
        let (a, b) = (group[w.a], group[w.b]);
        if a != b {
            tree.push(*w);
            group.iter_mut().filter(|g| **g == b).for_each(|g| *g = a);
        }
    }
    tree
}

/// The cost of a new road in each cell: 1 is open ground.
fn ground(
    full: &RoadGraph,
    main: &RoadGraph,
    grid: &SearchGrid,
    reuse: f64,
) -> Result<Vec<f32>, NodeError> {
    let r = grid.region;
    let band = (NEAR_SHARE * boats::side(grid)).max(r.px);
    let mut roads = Field::new(FieldKind::Mask, r);
    for &c in &main.cells {
        roads.data_mut()[c] = 1.0;
    }
    let far = edt_banded(&roads, r, 0.5, band)?;
    Ok(far
        .data()
        .iter()
        .enumerate()
        .map(|(c, &d)| {
            let near = if f64::from(d) < band { NEAR_COST } else { 1.0 };
            let track = if full.node(c).is_some() {
                OVER_A_TRACK
            } else {
                1.0
            };
            // not less than a road that is there: the search needs that
            let ground = grid.boats.as_ref().map_or(1.0, |b| b.cost[c]);
            (near * track * ground).max(reuse as f32)
        })
        .collect())
}
