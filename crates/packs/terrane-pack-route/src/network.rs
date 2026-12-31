//! `route.road_network`: a road network that links towns (plan 3.4, package HL29). Vector node
//! with the whole-world height as a context input; output Paths for Route Grade.
//!
//! **Method.** Roads grow link by link, the most important link first, after Molinero and
//! Hernando 2020 ("A model for the generation of road networks", arXiv:2001.08180): a link
//! between towns `a` and `b` has the importance `size_a size_b / d^2` (a gravity model), and a
//! link is not built when the roads already built give a way from `a` to `b` that is at most
//! `Detour` longer than the straight line. The cost terms of the search for a new road are those
//! of Galin et al. 2010 ("Procedural generation of roads", CGF 29(2)), shared with Assist route
//! (grade, steepness above Max grade, water, turns), and, after Galin et al. 2011 ("Authoring
//! hierarchical road networks", CGF 30(7)), a move along an existing road costs only `Road
//! reuse` times as much: new roads join the old ones and follow them, so the network is shorter
//! than the sum of its links.
//!
//! **Steps** (own design where the papers leave a choice):
//! 1. Towns are the points of the Towns input (size = point scale) and the knots of the drawn
//!    towns (size = knot width); towns outside the world are skipped, at most [`MAX_TOWNS`] (the
//!    largest) are kept.
//! 2. Candidate links: each town to its `Neighbours` nearest towns, plus the links of the
//!    Euclidean minimum spanning tree, so every town is connected in the end.
//! 3. The links are sorted by importance; equal importance breaks on a hash of the two town
//!    indices (fixed salt), then on the indices.
//! 4. For each link: the network distance between the two town cells along built roads
//!    (Dijkstra on the road graph, cut off at the detour limit). If it is within the limit, the
//!    link reuses the roads. Otherwise A* on the search grid (8 neighbours, heuristic
//!    `Road reuse` times the straight distance, which never overestimates; in the window of
//!    Assist route: the box of the two towns grown by half their distance, at least 32 cells)
//!    finds the new road, and its cell steps are added to the road graph. A diagonal step that would cross a
//!    diagonal road step without a shared cell is not allowed, so crossing roads always meet in
//!    a junction.
//! 5. The road graph is traced into curves from junction to junction (a junction is a town cell
//!    or a cell with other than two road neighbours), simplified within 0.75 cells and given
//!    smooth Bezier handles. Town cells take the exact town position.
//!
//! With Trade Links, Lakes and Rivers or points with `people` the network has the trade routes of
//! [`crate::trade`]. Without them the roads are the same, bit for bit, as in 1.1.7.
//!
//! Everything runs on one thread in a fixed order, so the result is the same for every thread
//! count and every request region (rule 10).

mod boats;
mod fine_water;
mod main_routes;

use crate::assist::{self, AssistSettings, MOVES, SIMPLIFY_CELLS};
use crate::grade::num;
use crate::trade::{self, BRIDGE_M, Link, PointKind, RIVER_BED_WEIGHT, Traffic, Water};
use glam::DVec2;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::node::Node;
use terrane_core::ops::hash::hash;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::points::PointSet;
use terrane_core::region::{DRect, Region};
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Most towns the node links; the largest are kept (the search runs once per built link).
pub const MAX_TOWNS: usize = 1000;
/// The same with Trade Links: the list of links is given, so there are fewer searches.
pub const MAX_TOWNS_WITH_LINKS: usize = 2000;
/// Smallest town size in the importance, so that towns of size 0 still order by distance.
pub const MIN_TOWN_SIZE: f64 = 1e-6;
/// Salt of the hash that breaks ties between links of equal importance.
const TIE_SALT: u32 = 0x4829;
/// The search checks for cancel every this many expanded cells.
const CANCEL_EVERY_STEPS: u64 = 4096;
/// Trade routes: how often a line is made rounder, how far a point can go from its cell, and the
/// tolerance of the curves, in cells.
const ROUND_PASSES: usize = 24;
const ROUND_CELLS: f64 = 1.5;
const ROUND_TOLERANCE: f64 = 0.2;
/// Main routes cross water that is at most so many cells wide.
const FERRY_CELLS: i64 = 3;
/// The shore is dearer for boats up to at least so many cells.
const MIN_CELLS_TO_SHORE: f64 = 3.0;
/// Marks a grid cell without a road node.
const NO_NODE: u32 = u32::MAX;
/// The eight moves to the next cells: the even entries of [`MOVES`] (so the turn cost of
/// Assist route applies unchanged).
const NEIGHBOUR_MOVES: [usize; 8] = [0, 2, 4, 6, 8, 10, 12, 14];
/// Number of steps: the eight moves, and with Trade Links the eight long moves of [`MOVES`], each
/// over one of its two middle cells. A road over a middle cell stays a chain of next cells, so
/// roads still meet in shared cells.
const STEPS: usize = 24;

/// Step `k`: its index in [`MOVES`], and the middle cell of a long one.
fn step(k: usize) -> (usize, Option<(i64, i64)>) {
    if k < NEIGHBOUR_MOVES.len() {
        return (NEIGHBOUR_MOVES[k], None);
    }
    let long = k - NEIGHBOUR_MOVES.len();
    let index = long / 2 * 2 + 1;
    let (dx, dy) = MOVES[index];
    let straight = long.is_multiple_of(2);
    let middle = match dx.abs() {
        2 => (dx / 2, if straight { 0 } else { dy }),
        _ => (if straight { 0 } else { dx }, dy / 2),
    };
    (index, Some(middle))
}

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "drawn_towns",
        "Drawn towns",
        // the town size is the knot's own Width column: no extra per-knot attribute
        ParamKind::Paths {
            closed: None,
            per_knot: &[],
        },
    )
    .group("Towns")
    .help(
        "Towns drawn in the viewport: every knot is a town, and its width is the size of the \
         town. They are used together with the points of the Towns input.",
    ),
    ParamSpec::new(
        "neighbours",
        "Neighbours",
        ParamKind::Int {
            min: 1,
            max: 8,
            default: 3,
        },
    )
    .group("Network")
    .help(
        // Words: docs/dev/v127/approve.md (the last sentence)
        "Each town tries to link to this many nearest towns. Links that keep all towns \
         connected are always tried. It has no effect when Trade Links has a wire.",
    )
    .mutation(0.0),
    num(
        "detour",
        "Detour",
        (0.0, 500.0),
        (0.0, 100.0),
        30.0,
        Unit::Percent,
    )
    .group("Network")
    .help(
        "A link is not built when the roads already give a way that is at most this much \
         longer than the straight line, in percent. Larger values give fewer roads.",
    )
    .mutation(0.3),
    num(
        "reuse",
        "Road reuse",
        (0.05, 1.0),
        (0.1, 1.0),
        0.5,
        Unit::Ratio,
    )
    .group("Network")
    .help(
        "Cost of travel on an existing road, compared with building a new one. Smaller values \
         make new roads join and follow the old ones.",
    )
    .mutation(0.2),
    num(
        "max_grade",
        "Max grade",
        (0.1, 100.0),
        (2.0, 20.0),
        8.0,
        Unit::Percent,
    )
    .group("Network")
    .help("Roads avoid ground steeper than this along their length, in percent.")
    .mutation(0.2),
    ParamSpec::new(
        "grid_res",
        "Search grid",
        ParamKind::Int {
            min: 64,
            max: 1024,
            default: 256,
        },
    )
    .group("Network")
    .help(
        "The roads are found on a grid of this many cells across the world. Larger values \
         follow the terrain more closely and are slower.",
    )
    .mutation(0.0),
    // Words: docs/dev/v127/approve.md (label and help)
    ParamSpec::new(
        "small_tracks",
        "Small tracks",
        ParamKind::Bool { default: false },
    )
    .group("Network")
    .help(
        "Also shows the roads to all villages. Off: only the main routes between important \
         places. It works when Trade Links has a wire.",
    )
    .mutation(0.0),
];

/// Road Network.
// Words: docs/dev/v127/approve.md (the last sentence of the help, and the tags)
pub static SPEC: NodeSpec = NodeSpec {
    help: "Grows a road network that links towns. Big towns are linked first; a new road is not \
           built when the roads already give a short enough way, and new roads join and follow \
           old ones. The roads avoid steep ground and water. Connect the Roads to Route Grade. \
           More towns can give shorter roads, because other links are then built first. With \
           Settlements it makes trade routes.",
    tags: &["trade", "trade route"],
    params: PARAMS,
    inputs: &[
        InputSpec::new("towns", "Towns", PortKind::Points).optional(),
        InputSpec::new("height", "Height", PortKind::Height)
            .optional()
            .combine(Combine::Ground),
        // Words: docs/dev/v127/approve.md (both labels)
        InputSpec::new("trade_links", "Trade Links", PortKind::Path).optional(),
        InputSpec::new("lakes_and_rivers", "Lakes and Rivers", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("roads", "Roads", PortKind::Path),
        // PROPOSED word: docs/dev/v127/words.md
        OutputSpec::new("boat_routes", "Boat Routes", PortKind::Path),
    ],
    locality: Locality::Vector,
    context_inputs: &["height", "lakes_and_rivers"],
    cost: NodeCost {
        ns_per_px: 1.0, // the work grows with the towns and the search grid, not the pixels
        mem_layers: 1,
    },
    ..NodeSpec::new("route.road_network", "Road Network", "route")
};

/// Road Network settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetworkSettings {
    /// Nearest towns each town tries to link to.
    pub neighbours: usize,
    /// Allowed detour as a ratio (0.3 = 30 % longer than the straight line).
    pub detour: f64,
    /// Cost factor of a move along an existing road.
    pub reuse: f64,
    /// Grade limit as a ratio.
    pub max_grade: f64,
    /// Cells of the search grid across the world.
    pub grid_res: u32,
    /// Trade routes: all roads, not only the main routes.
    pub small_tracks: bool,
}

impl NetworkSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            neighbours: p.int("neighbours")?.clamp(1, 8) as usize,
            detour: p.float("detour")?.max(0.0) / 100.0,
            reuse: p.float("reuse")?.clamp(0.05, 1.0),
            max_grade: p.float("max_grade")?.max(0.001) / 100.0,
            grid_res: p.int("grid_res")?.clamp(64, 1024) as u32,
            small_tracks: p.bool("small_tracks")?,
        })
    }
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            neighbours: 3,
            detour: 0.3,
            reuse: 0.5,
            max_grade: 0.08,
            grid_res: 256,
            small_tracks: false,
        }
    }
}

/// One town: a position in world metres and a size (any unit; only ratios matter).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Town {
    pub pos: DVec2,
    pub size: f64,
}

/// The towns of the node and the number of towns that were skipped (outside the world, or
/// beyond the most towns).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TownList {
    pub towns: Vec<Town>,
    pub skipped: usize,
    /// Points of a class that is no town, for example ore (without the ruins).
    pub not_towns: usize,
}

/// Towns from the points (size = the column `people`, or the scale without it) and the knots of
/// the drawn curves (size = width); the `most` largest.
pub fn collect_towns(
    points: Option<&PointSet>,
    drawn: &PathSet,
    world: &WorldInfo,
    most: usize,
) -> TownList {
    let mut list = TownList::default();
    let kinds = points.into_iter().flat_map(|ps| &ps.class);
    list.not_towns = kinds
        .filter(|c| trade::point_kind(**c) == PointKind::Other)
        .count();
    let from_points = points.into_iter().flat_map(|ps| {
        let size = ps.extra.column(trade::PEOPLE_COLUMN).unwrap_or(&ps.scale);
        ps.pos
            .iter()
            .zip(size)
            .zip(&ps.class)
            .filter(|(_, class)| trade::point_kind(**class) == PointKind::Town)
            .map(|((p, s), _)| (DVec2::new(p[0], p[1]), *s as f64))
    });
    let from_knots = drawn
        .paths
        .iter()
        .flat_map(|c| c.knots.iter().map(|k| (k.pos, k.width as f64)));
    for (pos, size) in from_points.chain(from_knots) {
        if pos.is_finite() && world.rect.contains(pos) {
            let size = if size.is_finite() { size.max(0.0) } else { 0.0 };
            list.towns.push(Town { pos, size });
        } else {
            list.skipped += 1;
        }
    }
    if list.towns.len() > most {
        let mut order: Vec<usize> = (0..list.towns.len()).collect();
        order.sort_by(|&a, &b| {
            list.towns[b]
                .size
                .total_cmp(&list.towns[a].size)
                .then(a.cmp(&b))
        });
        order.truncate(most);
        order.sort_unstable();
        list.skipped += list.towns.len() - most;
        list.towns = order.iter().map(|&i| list.towns[i]).collect();
    }
    list
}

/// Candidate links `(a, b)` with `a < b`: each town to its `neighbours` nearest towns, plus the
/// Euclidean minimum spanning tree. Sorted by `(a, b)`.
pub fn candidate_links(pos: &[DVec2], neighbours: usize) -> Vec<(usize, usize)> {
    let mut links = BTreeSet::new();
    let pair = |a: usize, b: usize| (a.min(b), a.max(b));
    for (i, p) in pos.iter().enumerate() {
        let mut others: Vec<(f64, usize)> = pos
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i)
            .map(|(j, q)| (p.distance_squared(*q), j))
            .collect();
        others.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        for &(_, j) in others.iter().take(neighbours) {
            links.insert(pair(i, j));
        }
    }
    for (a, b) in spanning_tree(pos) {
        links.insert(pair(a, b));
    }
    links.into_iter().collect()
}

/// The links of the Euclidean minimum spanning tree (Prim, O(n^2); ties break on the index).
pub fn spanning_tree(pos: &[DVec2]) -> Vec<(usize, usize)> {
    let n = pos.len();
    let mut tree = Vec::with_capacity(n.saturating_sub(1));
    if n < 2 {
        return tree;
    }
    let mut in_tree = vec![false; n];
    let mut best = vec![(f64::INFINITY, 0usize); n];
    let mut current = 0;
    in_tree[0] = true;
    for _ in 1..n {
        let mut next: Option<usize> = None;
        for j in 0..n {
            if in_tree[j] {
                continue;
            }
            let d = pos[current].distance_squared(pos[j]);
            if d < best[j].0 {
                best[j] = (d, current);
            }
            if next.is_none_or(|k| best[j].0 < best[k].0) {
                next = Some(j);
            }
        }
        let Some(j) = next else { break };
        in_tree[j] = true;
        tree.push((best[j].1, j));
        current = j;
    }
    tree
}

/// The links sorted by importance `size_a size_b / d^2` (largest first); ties break on a hash
/// of the pair, then on the pair.
pub fn order_links(towns: &[Town], links: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let importance = |&(a, b): &(usize, usize)| {
        let d2 = towns[a]
            .pos
            .distance_squared(towns[b].pos)
            .max(f64::MIN_POSITIVE);
        towns[a].size.max(MIN_TOWN_SIZE) * towns[b].size.max(MIN_TOWN_SIZE) / d2
    };
    let tie = |&(a, b): &(usize, usize)| hash(0, TIE_SALT, a as i64, b as i64, 0);
    let mut keyed: Vec<(f64, u32, (usize, usize))> =
        links.iter().map(|l| (importance(l), tie(l), *l)).collect();
    keyed.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    keyed.into_iter().map(|(_, _, l)| l).collect()
}

/// The search grid: terrain heights on `grid_res` cells across the world.
#[derive(Clone)]
pub struct SearchGrid {
    pub region: Region,
    heights: Vec<f64>,
    /// Input Lakes and Rivers.
    water: Option<Vec<Water>>,
    /// Only on the grid of the boats.
    boats: Option<Arc<boats::BoatWater>>,
    sea: f64,
    /// A cell of the grid can be higher than the world, so its middle can lie outside.
    world: DRect,
    w: i64,
    h: i64,
}

impl SearchGrid {
    /// The grid for `world` with heights from `coarse` (bilinear; flat at sea level without it
    /// and where a height is not finite).
    pub fn new(world: &WorldInfo, coarse: Option<&Field>, grid_res: u32) -> Self {
        let region = world.grid_region(grid_res.max(1));
        let sea = world.sea_level as f64;
        let heights = match coarse {
            Some(c) => resample(c, region, Filter::Bilinear)
                .data()
                .iter()
                .map(|&v| if v.is_finite() { v as f64 } else { sea })
                .collect(),
            None => vec![sea; region.pixel_count() as usize],
        };
        Self {
            region,
            heights,
            water: None,
            boats: None,
            sea,
            world: world.rect,
            w: region.w as i64,
            h: region.h as i64,
        }
    }

    /// Adds lakes and rivers from a water mask. The mean over the cell also finds a river that is
    /// thinner than the distance of two cells.
    pub fn with_water(mut self, mask: &Field) -> Self {
        let px = self.region.px;
        let share = resample(mask, self.region, Filter::Area);
        let water = share.data().iter().map(|w| Water::of_share(*w, px));
        self.water = Some(water.collect());
        self
    }

    /// The grid of the main routes: water at most [`FERRY_CELLS`] cells wide is a river, also
    /// where it fills its cells, so a road can cross it.
    fn with_ferries(&self) -> Self {
        let mut out = self.clone();
        let Some(water) = &mut out.water else {
            return out;
        };
        for (cell, kind) in water.iter_mut().enumerate() {
            let (x, y) = self.xy(cell);
            let wet = |k: i64, (dx, dy): (i64, i64)| {
                self.cell_at(x + k * dx, y + k * dy)
                    .is_none_or(|c| self.water(c) == Water::Lake)
            };
            let narrow = |d| {
                let side = |s: i64| (1..=FERRY_CELLS).take_while(|k| wet(s * k, d)).count() as i64;
                side(1) + side(-1) < FERRY_CELLS
            };
            if *kind == Water::Lake && [(1, 0), (0, 1), (1, 1), (1, -1)].into_iter().any(narrow) {
                *kind = Water::River;
            }
        }
        out
    }

    /// The largest grade from a cell to the four beside it.
    fn steepness(&self, cell: usize) -> f64 {
        let (x, y) = self.xy(cell);
        [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .filter_map(|(dx, dy)| self.cell_at(x + dx, y + dy))
            .map(|c| (self.heights[c] - self.heights[cell]).abs() / self.region.px)
            .fold(0.0, f64::max)
    }

    fn water(&self, cell: usize) -> Water {
        self.water.as_ref().map_or(Water::Dry, |w| w[cell])
    }

    /// The cost of water in the move of length `l` from cell `(cx, cy)` to `ni`. `road`: a road is
    /// there, so its bridge is too.
    fn water_cost(&self, (cx, cy): (i64, i64), ni: usize, l: f64, road: bool) -> f64 {
        if self.water.is_none() {
            return 0.0;
        }
        let from = self.water((cy * self.w + cx) as usize);
        match (from, self.water(ni)) {
            (_, Water::Lake) => assist::WATER_WEIGHT * l,
            _ if road => 0.0,
            (Water::River, Water::River) => RIVER_BED_WEIGHT * l,
            (_, Water::River) => BRIDGE_M,
            (Water::Dry, Water::Dry) => {
                // a river that passes between the two corners of a diagonal move
                let (nx, ny) = self.xy(ni);
                let beside = [self.cell_at(nx, cy), self.cell_at(cx, ny)];
                let between = beside.map(|c| c.is_some_and(|c| self.water(c) == Water::River));
                if nx != cx && ny != cy && between == [true; 2] {
                    BRIDGE_M
                } else {
                    0.0
                }
            }
            _ => 0.0,
        }
    }

    /// Land is in the way of a boat from the cell `(x, y)` to the next one in the direction `d`.
    fn is_shut(&self, x: i64, y: i64, d: (i64, i64)) -> bool {
        self.boats.as_ref().is_some_and(|b| {
            let cell = self.cell_at(x, y);
            cell.is_none_or(|c| !b.fine.is_joined(self, c, d))
        })
    }

    /// Where a road or a route passes in a cell.
    fn spot(&self, cell: usize) -> DVec2 {
        match &self.boats {
            Some(b) => b.fine.spot(cell),
            None => self.center(cell),
        }
    }

    /// Number of cells.
    pub fn len(&self) -> usize {
        self.heights.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// The cell that holds world point `p` (clamped onto the grid).
    pub fn cell_of(&self, p: DVec2) -> usize {
        let [ix, iy] = self.region.world_px();
        let c = (p / self.region.px).floor();
        let x = (c.x as i64 - ix).clamp(0, self.w - 1);
        let y = (c.y as i64 - iy).clamp(0, self.h - 1);
        (y * self.w + x) as usize
    }

    /// World position of the centre of `cell`.
    pub fn center(&self, cell: usize) -> DVec2 {
        let (x, y) = self.xy(cell);
        self.region.pixel_center(x, y)
    }

    /// Distance between the centres of two cells, in metres.
    pub fn distance(&self, a: usize, b: usize) -> f64 {
        self.center(a).distance(self.center(b))
    }

    fn xy(&self, cell: usize) -> (i64, i64) {
        (cell as i64 % self.w, cell as i64 / self.w)
    }

    fn cell_at(&self, x: i64, y: i64) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then(|| (y * self.w + x) as usize)
    }
}

/// The roads built so far: a graph whose nodes are grid cells and whose edges are steps
/// between next cells. Nodes and edges keep the order in which they were added.
#[derive(Clone, Debug, Default)]
pub struct RoadGraph {
    /// The node of each grid cell, [`NO_NODE`] where no road passes.
    node_of_cell: Vec<u32>,
    cells: Vec<usize>,
    edges: Vec<Vec<u32>>,
}

impl RoadGraph {
    /// An empty road graph for a grid of `cells` cells.
    pub fn new(cells: usize) -> Self {
        Self {
            node_of_cell: vec![NO_NODE; cells],
            ..Self::default()
        }
    }

    /// The road node of `cell`, if a road passes there.
    pub fn node(&self, cell: usize) -> Option<u32> {
        self.node_of_cell
            .get(cell)
            .copied()
            .filter(|&n| n != NO_NODE)
    }

    /// True if a road steps directly from cell `a` to cell `b`.
    pub fn has_edge(&self, a: usize, b: usize) -> bool {
        match (self.node(a), self.node(b)) {
            (Some(na), Some(nb)) => self.edges[na as usize].contains(&nb),
            _ => false,
        }
    }

    /// Number of road cells.
    pub fn node_count(&self) -> usize {
        self.cells.len()
    }

    /// Adds the steps of a path of cells; returns the number of new steps.
    pub fn add_path(&mut self, cells: &[usize]) -> usize {
        let mut added = 0;
        for step in cells.windows(2) {
            if step[0] != step[1] && !self.has_edge(step[0], step[1]) {
                let a = self.ensure_node(step[0]);
                let b = self.ensure_node(step[1]);
                self.edges[a as usize].push(b);
                self.edges[b as usize].push(a);
                added += 1;
            }
        }
        added
    }

    /// Total length of the roads in metres.
    pub fn length(&self, grid: &SearchGrid) -> f64 {
        let mut total = 0.0;
        for (a, next) in self.edges.iter().enumerate() {
            for &b in next.iter().filter(|&&b| b as usize > a) {
                total += grid.distance(self.cells[a], self.cells[b as usize]);
            }
        }
        total
    }

    /// The shortest way along the roads from cell `a` to cell `b` in metres, `None` if there is
    /// none within `limit` metres.
    pub fn distance(&self, grid: &SearchGrid, a: usize, b: usize, limit: f64) -> Option<f64> {
        self.way(grid, a, b, limit).map(|(length, _)| length)
    }

    /// [`Self::distance`] with the cells of the way, from `b` to `a`.
    pub fn way(
        &self,
        grid: &SearchGrid,
        a: usize,
        b: usize,
        limit: f64,
    ) -> Option<(f64, Vec<usize>)> {
        let (start, goal) = (self.node(a)?, self.node(b)?);
        let (cost, from) = self.shortest(grid, start, Some(goal), limit);
        let c = cost[goal as usize];
        c.is_finite().then(|| (c, self.trace(&from, goal)))
    }

    /// Dijkstra from node `start`, up to `goal` and within `limit` metres: the cost of each node
    /// and the node before it.
    fn shortest(
        &self,
        grid: &SearchGrid,
        start: u32,
        goal: Option<u32>,
        limit: f64,
    ) -> (Vec<f64>, Vec<u32>) {
        let mut cost = vec![f64::INFINITY; self.cells.len()];
        let mut from = vec![NO_NODE; self.cells.len()];
        let mut heap = BinaryHeap::new();
        cost[start as usize] = 0.0;
        heap.push(Reverse((0.0f64.to_bits(), start)));
        while let Some(Reverse((bits, n))) = heap.pop() {
            let c = f64::from_bits(bits);
            if c > cost[n as usize] {
                continue;
            }
            if Some(n) == goal {
                break;
            }
            for &m in &self.edges[n as usize] {
                let nc = c + grid.distance(self.cells[n as usize], self.cells[m as usize]);
                if nc <= limit && nc < cost[m as usize] {
                    cost[m as usize] = nc;
                    from[m as usize] = n;
                    heap.push(Reverse((nc.to_bits(), m)));
                }
            }
        }
        (cost, from)
    }

    /// The cells from node `goal` back to the start.
    fn trace(&self, from: &[u32], goal: u32) -> Vec<usize> {
        std::iter::successors(Some(goal), |n| {
            Some(from[*n as usize]).filter(|n| *n != NO_NODE)
        })
        .map(|n| self.cells[n as usize])
        .collect()
    }

    /// The positions of the road cells as round lines: each point goes to the middle of its
    /// neighbours, but not far from its cell, and never into water or onto steeper ground.
    /// `fixed` has the cells that keep their place.
    fn rounded(
        &self,
        grid: &SearchGrid,
        max_grade: f64,
        fixed: &HashMap<usize, DVec2>,
    ) -> HashMap<usize, DVec2> {
        let steep: Vec<f64> = self.cells.iter().map(|&c| grid.steepness(c)).collect();
        let mut pos: Vec<DVec2> = self.cells.iter().map(|&c| grid.spot(c)).collect();
        for (p, c) in pos.iter_mut().zip(&self.cells) {
            *p = fixed.get(c).copied().unwrap_or(*p);
        }
        for _ in 0..ROUND_PASSES {
            let before = pos.clone();
            for (n, &cell) in self.cells.iter().enumerate() {
                let next = &self.edges[n];
                if fixed.contains_key(&cell) || next.len() < 2 {
                    continue;
                }
                let sum: DVec2 = next.iter().map(|&m| before[m as usize]).sum();
                let to = 0.5 * (before[n] + sum / next.len() as f64);
                let there = grid.cell_of(to);
                let wetter = grid.water(there) > grid.water(cell)
                    || (grid.heights[there] < grid.sea && grid.heights[cell] >= grid.sea);
                let steeper = there != cell && grid.steepness(there) > steep[n].max(max_grade);
                let far = to.distance(grid.center(cell)) > ROUND_CELLS * grid.region.px;
                // the line to each neighbour stays on the water
                let over_land = grid.boats.as_ref().is_some_and(|b| {
                    let clear = |p, m: &u32| b.fine.is_clear(grid, p, pos[*m as usize]);
                    next.iter().any(|m| !clear(to, m) && clear(pos[n], m))
                });
                if !(wetter || steeper || far || over_land) {
                    pos[n] = to;
                }
            }
        }
        let inside = |p: DVec2| p.clamp(grid.world.min, grid.world.max);
        let pos = pos.into_iter().map(inside);
        self.cells.iter().copied().zip(pos).collect()
    }

    /// The shortest ways from cell `a` to each of `to`: length and cells.
    pub fn ways(
        &self,
        grid: &SearchGrid,
        a: usize,
        to: &[usize],
    ) -> Vec<Option<(f64, Vec<usize>)>> {
        let Some(start) = self.node(a) else {
            return vec![None; to.len()];
        };
        let (cost, from) = self.shortest(grid, start, None, f64::INFINITY);
        to.iter()
            .map(|&b| {
                let goal = self.node(b)?;
                let c = cost[goal as usize];
                c.is_finite().then(|| (c, self.trace(&from, goal)))
            })
            .collect()
    }

    /// The number of the connected part of each node.
    fn groups(&self) -> Vec<u32> {
        let mut group = vec![NO_NODE; self.cells.len()];
        for start in 0..self.cells.len() {
            if group[start] != NO_NODE {
                continue;
            }
            group[start] = start as u32;
            let mut open = vec![start];
            while let Some(n) = open.pop() {
                for &m in &self.edges[n] {
                    if group[m as usize] == NO_NODE {
                        group[m as usize] = start as u32;
                        open.push(m as usize);
                    }
                }
            }
        }
        group
    }

    /// The road graph as chains of cells from junction to junction (`is_junction` marks the
    /// extra junction cells, such as towns); closed loops without a junction come last.
    pub fn chains(&self, is_junction: &dyn Fn(usize) -> bool) -> Vec<Chain> {
        let junction =
            |n: u32| self.edges[n as usize].len() != 2 || is_junction(self.cells[n as usize]);
        let mut walked: HashSet<(u32, u32)> = HashSet::new();
        let mut chains = Vec::new();
        let starts = (0..self.cells.len() as u32).filter(|&n| junction(n));
        let loops = 0..self.cells.len() as u32;
        for (n, closed) in starts.map(|n| (n, false)).chain(loops.map(|n| (n, true))) {
            for &m in &self.edges[n as usize] {
                if walked.contains(&edge_key(n, m)) {
                    continue;
                }
                let mut nodes = self.walk(n, m, &junction, &mut walked);
                if closed {
                    // a loop ends where it started; a closed curve lists that cell once
                    nodes.pop();
                }
                let cells = nodes.iter().map(|&k| self.cells[k as usize]).collect();
                chains.push(Chain { cells, closed });
            }
        }
        chains
    }

    /// Walks from `from` over `to` until a junction or back at `from` (both ends included),
    /// marking the edges.
    fn walk(
        &self,
        from: u32,
        to: u32,
        junction: &dyn Fn(u32) -> bool,
        walked: &mut HashSet<(u32, u32)>,
    ) -> Vec<u32> {
        let mut nodes = vec![from, to];
        walked.insert(edge_key(from, to));
        let (mut prev, mut cur) = (from, to);
        while cur != from && !junction(cur) {
            let Some(&next) = self.edges[cur as usize]
                .iter()
                .find(|&&k| k != prev && !walked.contains(&edge_key(cur, k)))
            else {
                break;
            };
            walked.insert(edge_key(cur, next));
            nodes.push(next);
            (prev, cur) = (cur, next);
        }
        nodes
    }

    fn ensure_node(&mut self, cell: usize) -> u32 {
        if let Some(n) = self.node(cell) {
            return n;
        }
        let n = self.cells.len() as u32;
        if cell >= self.node_of_cell.len() {
            self.node_of_cell.resize(cell + 1, NO_NODE);
        }
        self.node_of_cell[cell] = n;
        self.cells.push(cell);
        self.edges.push(Vec::new());
        n
    }
}

/// A chain of road cells between two junctions, or a closed loop.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub cells: Vec<usize>,
    pub closed: bool,
}

fn edge_key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// What the network build did.
#[derive(Clone, Debug, Default)]
pub struct Network {
    pub roads: RoadGraph,
    /// The cell of each town.
    pub town_cells: Vec<usize>,
    pub links_built: usize,
    pub links_reused: usize,
    /// Sum of the straight lengths of the candidate links, in metres.
    pub direct_length: f64,
    /// Only with Trade Links or `people`.
    pub traffic: Option<Traffic>,
    /// The lines are round (Trade Links); the largest grade of a road.
    pub round: Option<f64>,
}

/// Grows the network for `towns` on `grid` (module docs, steps 2 to 4). `cancel` is checked
/// before each link and during each search; `progress` gets the share of links done.
pub fn build_network(
    towns: &[Town],
    grid: &SearchGrid,
    s: &NetworkSettings,
    sea_level: f64,
    cancel: &dyn Fn() -> Result<(), NodeError>,
    progress: &dyn Fn(f32),
) -> Result<Network, NodeError> {
    let links = near_links(towns, s);
    build_links(
        towns, &links, None, false, grid, s, sea_level, cancel, progress,
    )
}

/// The links of steps 2 and 3 of the module docs.
fn near_links(towns: &[Town], s: &NetworkSettings) -> Vec<Link> {
    let pos: Vec<DVec2> = towns.iter().map(|t| t.pos).collect();
    order_links(towns, &candidate_links(&pos, s.neighbours))
        .into_iter()
        .map(|(a, b)| Link { a, b, year: 0.0 })
        .collect()
}

/// Builds `links` in their order. With `traffic` it also counts the traffic of each step. `trade`:
/// the links are those of Trade Links, so the roads have 16 directions, and a long track waits
/// until all other roads are there: a way round can then be better.
#[allow(clippy::too_many_arguments)] // the six of `build_network`, and three of the links
fn build_links(
    towns: &[Town],
    links: &[Link],
    traffic: Option<Traffic>,
    trade: bool,
    grid: &SearchGrid,
    s: &NetworkSettings,
    sea_level: f64,
    cancel: &dyn Fn() -> Result<(), NodeError>,
    progress: &dyn Fn(f32),
) -> Result<Network, NodeError> {
    let direct = |l: &Link| towns[l.a].pos.distance(towns[l.b].pos);
    let mut net = Network {
        town_cells: towns.iter().map(|t| grid.cell_of(t.pos)).collect(),
        direct_length: links.iter().map(direct).sum(),
        roads: RoadGraph::new(grid.len()),
        traffic,
        round: trade.then_some(s.max_grade),
        ..Network::default()
    };
    let assist_settings = AssistSettings {
        max_grade: s.max_grade,
        sea_level,
    };
    let mut costs = MoveCosts::new(assist_settings, s.reuse, grid.region.px, trade);
    costs.ground = grid.boats.as_ref().map(|b| b.cost.clone());
    let mut search = Search::new(grid.len());
    let limits = Limits {
        detour: 1.0 + s.detour,
        track: if trade {
            trade::LONG_TRACK
        } else {
            f64::INFINITY
        },
    };
    let mut waiting = Vec::new();
    for (done, link) in links.iter().enumerate() {
        progress(done as f32 / links.len() as f32);
        if !build_link(
            &mut net,
            &mut search,
            towns,
            grid,
            link,
            limits,
            &costs,
            cancel,
        )? {
            waiting.push(*link);
        }
    }
    let last = Limits {
        track: f64::INFINITY,
        ..limits
    };
    for link in &waiting {
        build_link(
            &mut net,
            &mut search,
            towns,
            grid,
            link,
            last,
            &costs,
            cancel,
        )?;
    }
    if trade {
        net.trade_between(towns, &trade::largest_towns(towns), grid, cancel)?;
    }
    Ok(net)
}

impl Network {
    /// Adds the trade between each two of the towns `large` along the finished roads.
    fn trade_between(
        &mut self,
        towns: &[Town],
        large: &[usize],
        grid: &SearchGrid,
        cancel: &dyn Fn() -> Result<(), NodeError>,
    ) -> Result<(), NodeError> {
        let Some(traffic) = &mut self.traffic else {
            return Ok(());
        };
        for (k, &a) in large.iter().enumerate() {
            cancel()?;
            let to: Vec<usize> = large[k + 1..].iter().map(|&b| self.town_cells[b]).collect();
            let ways = self.roads.ways(grid, self.town_cells[a], &to);
            for (&b, way) in large[k + 1..].iter().zip(ways) {
                if let Some((length, cells)) = way.filter(|(length, _)| *length > 0.0) {
                    traffic.add(&cells, trade::amount(&towns[a], &towns[b], length), None);
                }
            }
        }
        Ok(())
    }
}

/// Lengths of a way, as parts of the straight way.
#[derive(Clone, Copy)]
struct Limits {
    /// No new road when the roads give a way up to this.
    detour: f64,
    /// A new road that is longer waits.
    track: f64,
}

impl Limits {
    /// Main routes: the longest way round, 1.6 with the first value of Detour.
    fn way_round(s: &NetworkSettings) -> f64 {
        1.0 + 2.0 * s.detour
    }
}

/// Builds the road of one link, or finds that the roads are good enough. False when the link
/// must wait.
#[allow(clippy::too_many_arguments)] // one step of the loop in `build_links`
fn build_link(
    net: &mut Network,
    search: &mut Search,
    towns: &[Town],
    grid: &SearchGrid,
    &Link { a, b, year }: &Link,
    limits: Limits,
    costs: &MoveCosts,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<bool, NodeError> {
    cancel()?;
    let (ca, cb) = (net.town_cells[a], net.town_cells[b]);
    let straight = grid.distance(ca, cb);
    if ca == cb {
        net.links_reused += 1;
        return Ok(true);
    }
    let length =
        |path: &[usize]| -> f64 { path.windows(2).map(|s| grid.distance(s[0], s[1])).sum() };
    let path = if let Some((_, way)) = net.roads.way(grid, ca, cb, limits.detour * straight) {
        net.links_reused += 1;
        way
    } else {
        let path = search.run(grid, &net.roads, ca, cb, costs, cancel)?;
        let track = length(&path);
        if track > limits.track * straight {
            return Ok(false);
        }
        let round = match costs.steps == STEPS && track > trade::LONG_TRACK * straight {
            true => net.roads.way(grid, ca, cb, trade::ROUND_A_TRACK * track),
            false => None,
        };
        if let Some((_, way)) = round {
            net.links_reused += 1;
            way
        } else {
            net.roads.add_path(&path);
            net.links_built += 1;
            path
        }
    };
    if let Some(traffic) = &mut net.traffic {
        let amount = trade::amount(&towns[a], &towns[b], length(&path));
        traffic.add(&path, amount, Some(year));
    }
    Ok(true)
}

/// Cost settings of the search.
struct MoveCosts {
    /// 8 or [`STEPS`].
    steps: usize,
    assist: AssistSettings,
    reuse: f64,
    /// Turn cost in metres from [`step`] `i` to step `j`.
    turn_m: [[f64; STEPS]; STEPS],
    /// Main routes and boats: the cost of a new road in each cell is this many times as high.
    ground: Option<Vec<f32>>,
}

impl MoveCosts {
    fn new(assist: AssistSettings, reuse: f64, px: f64, trade: bool) -> Self {
        let mut turn_m = [[0.0; STEPS]; STEPS];
        for (i, row) in turn_m.iter_mut().enumerate() {
            for (j, t) in row.iter_mut().enumerate() {
                *t = assist::turn_cost(step(i).0, step(j).0) * px;
            }
        }
        Self {
            steps: if trade { STEPS } else { NEIGHBOUR_MOVES.len() },
            assist,
            reuse,
            turn_m,
            ground: None,
        }
    }

    /// The cost of a step of `length` m between two cells side by side. `turn`: the cost of the
    /// turn before it. `road`: a road or a boat route is there.
    fn step(
        &self,
        grid: &SearchGrid,
        (from, to): (usize, usize),
        length: f64,
        turn: f64,
        road: bool,
    ) -> f64 {
        let cost = if grid.boats.is_some() {
            boats::step_cost(grid, from, to, length, turn)
        } else {
            self.road_step(grid, from, to, length, turn, road)
        };
        cost * self.factor(to, road)
    }

    /// The cost of a step of a road on open ground.
    fn road_step(
        &self,
        grid: &SearchGrid,
        from: usize,
        to: usize,
        length: f64,
        turn: f64,
        road: bool,
    ) -> f64 {
        let (hf, ht) = (grid.heights[from], grid.heights[to]);
        let mut cost = assist::step_cost(hf, ht, length, &self.assist) + turn;
        // below the sea level the step already has the cost of water
        if ht >= self.assist.sea_level {
            cost += grid.water_cost(grid.xy(from), to, length, road);
        }
        cost
    }

    /// The factor of a step to `cell`.
    fn factor(&self, cell: usize, road: bool) -> f64 {
        match &self.ground {
            _ if road => self.reuse,
            Some(g) => f64::from(g[cell]),
            None => 1.0,
        }
    }
}

/// The cells a search may visit: the box around the two towns grown by a margin (as Assist
/// route: half their distance, at least [`assist::MIN_MARGIN_CELLS`]), inside the grid.
#[derive(Clone, Copy, Debug)]
struct Window {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl Window {
    fn around(grid: &SearchGrid, a: usize, b: usize) -> Self {
        if grid.water.is_some() {
            // the way round a lake can be long
            return Self {
                x0: 0,
                y0: 0,
                x1: grid.w - 1,
                y1: grid.h - 1,
            };
        }
        let ((ax, ay), (bx, by)) = (grid.xy(a), grid.xy(b));
        let cells = (((bx - ax).pow(2) + (by - ay).pow(2)) as f64).sqrt();
        let margin =
            ((cells * assist::SEARCH_MARGIN_SHARE).ceil() as i64).max(assist::MIN_MARGIN_CELLS);
        Self {
            x0: (ax.min(bx) - margin).max(0),
            y0: (ay.min(by) - margin).max(0),
            x1: (ax.max(bx) + margin).min(grid.w - 1),
            y1: (ay.max(by) + margin).min(grid.h - 1),
        }
    }

    fn contains(&self, x: i64, y: i64) -> bool {
        x >= self.x0 && y >= self.y0 && x <= self.x1 && y <= self.y1
    }
}

/// A* buffers over the whole grid, kept between the searches of one build; only the cells a
/// search touched are reset.
struct Search {
    cost: Vec<f64>,
    from: Vec<u32>,
    /// The [`step`] that reached the cell.
    dir: Vec<u8>,
    done: Vec<bool>,
    touched: Vec<usize>,
}

impl Search {
    fn new(cells: usize) -> Self {
        Self {
            cost: vec![f64::INFINITY; cells],
            from: vec![u32::MAX; cells],
            dir: vec![u8::MAX; cells],
            done: vec![false; cells],
            touched: Vec::new(),
        }
    }

    fn reset(&mut self) {
        for &c in &self.touched {
            self.cost[c] = f64::INFINITY;
            self.from[c] = u32::MAX;
            self.dir[c] = u8::MAX;
            self.done[c] = false;
        }
        self.touched.clear();
    }

    /// The least-cost path of cells from `a` to `b` (both included).
    fn run(
        &mut self,
        grid: &SearchGrid,
        roads: &RoadGraph,
        a: usize,
        b: usize,
        costs: &MoveCosts,
        cancel: &dyn Fn() -> Result<(), NodeError>,
    ) -> Result<Vec<usize>, NodeError> {
        self.reset();
        let window = Window::around(grid, a, b);
        let goal = grid.center(b);
        let heuristic = |cell: usize| costs.reuse * grid.center(cell).distance(goal);
        let mut heap = BinaryHeap::new();
        self.cost[a] = 0.0;
        self.touched.push(a);
        heap.push(Reverse((heuristic(a).to_bits(), a as u32)));
        let mut steps = 0u64;
        while let Some(Reverse((_, ci))) = heap.pop() {
            let ci = ci as usize;
            if self.done[ci] {
                continue;
            }
            self.done[ci] = true;
            if ci == b {
                return self.trace_back(grid, a, b);
            }
            steps += 1;
            if steps.is_multiple_of(CANCEL_EVERY_STEPS) {
                cancel()?;
            }
            let mut moves = [(0, 0.0, 0); STEPS];
            let count = self.moves_from(grid, roads, ci, costs, &window, &mut moves);
            for &(ni, nc, k) in &moves[..count] {
                if nc < self.cost[ni] {
                    if self.cost[ni].is_infinite() {
                        self.touched.push(ni);
                    }
                    self.cost[ni] = nc;
                    self.from[ni] = ci as u32;
                    self.dir[ni] = k as u8;
                    heap.push(Reverse(((nc + heuristic(ni)).to_bits(), ni as u32)));
                }
            }
        }
        Err(NodeError::Failed(
            "Road Network: no way found between two towns".into(),
        ))
    }

    /// Writes the allowed moves from `ci` inside `window` into `out` (next cell, its cost,
    /// index of the [`step`]) and returns their number.
    fn moves_from(
        &self,
        grid: &SearchGrid,
        roads: &RoadGraph,
        ci: usize,
        costs: &MoveCosts,
        window: &Window,
        out: &mut [(usize, f64, usize); STEPS],
    ) -> usize {
        let (cx, cy) = grid.xy(ci);
        let mut count = 0;
        for k in 0..costs.steps {
            let (index, middle) = step(k);
            let (dx, dy) = MOVES[index];
            if !window.contains(cx + dx, cy + dy) {
                continue;
            }
            let Some(ni) = grid.cell_at(cx + dx, cy + dy) else {
                continue;
            };
            if self.done[ni] || (middle.is_none() && crosses_road(grid, roads, cx, cy, dx, dy)) {
                continue;
            }
            if let Some(middle) = middle {
                if let Some(c) = long_step(grid, roads, (cx, cy), (dx, dy), middle, costs) {
                    let turn = match self.dir[ci] {
                        u8::MAX => 0.0,
                        from => costs.turn_m[from as usize][k],
                    };
                    out[count] = (ni, self.cost[ci] + c + turn, k);
                    count += 1;
                }
                continue;
            }
            let length = (((dx * dx + dy * dy) as f64).sqrt()) * grid.region.px;
            let turn = match self.dir[ci] {
                u8::MAX => 0.0,
                from => costs.turn_m[from as usize][k],
            };
            let road = roads.has_edge(ci, ni);
            let c = costs.step(grid, (ci, ni), length, turn, road);
            out[count] = (ni, self.cost[ci] + c, k);
            count += 1;
        }
        count
    }

    fn trace_back(&self, grid: &SearchGrid, a: usize, b: usize) -> Result<Vec<usize>, NodeError> {
        let mut path = vec![b];
        let mut c = b;
        while c != a {
            let p = self.from[c];
            if p == u32::MAX {
                return Err(NodeError::Failed(
                    "Road Network: the found road is broken".into(),
                ));
            }
            if let Some((dx, dy)) = step(self.dir[c] as usize).1 {
                let (x, y) = grid.xy(p as usize);
                path.extend(grid.cell_at(x + dx, y + dy));
            }
            c = p as usize;
            path.push(c);
        }
        path.reverse();
        Ok(path)
    }
}

/// The cost of a long step over its middle cell without the turn; `None` where it would cross a
/// road.
fn long_step(
    grid: &SearchGrid,
    roads: &RoadGraph,
    (cx, cy): (i64, i64),
    (dx, dy): (i64, i64),
    (mx, my): (i64, i64),
    costs: &MoveCosts,
) -> Option<f64> {
    let half = 0.5 * (((dx * dx + dy * dy) as f64).sqrt()) * grid.region.px;
    let mut cost = 0.0;
    for ((x, y), (dx, dy)) in [
        ((cx, cy), (mx, my)),
        ((cx + mx, cy + my), (dx - mx, dy - my)),
    ] {
        if crosses_road(grid, roads, x, y, dx, dy) {
            return None;
        }
        let (from, to) = (grid.cell_at(x, y)?, grid.cell_at(x + dx, y + dy)?);
        cost += costs.step(grid, (from, to), half, 0.0, roads.has_edge(from, to));
    }
    Some(cost)
}

/// True if the diagonal move `(dx, dy)` from cell `(cx, cy)` crosses a diagonal road step
/// between its two side cells (the roads would cross without a shared cell), or if a boat would
/// cross land, also on a straight move.
fn crosses_road(grid: &SearchGrid, roads: &RoadGraph, cx: i64, cy: i64, dx: i64, dy: i64) -> bool {
    if grid.is_shut(cx, cy, (dx, dy)) {
        return true;
    }
    if dx == 0 || dy == 0 {
        return false;
    }
    match (grid.cell_at(cx + dx, cy), grid.cell_at(cx, cy + dy)) {
        (Some(s1), Some(s2)) => roads.has_edge(s1, s2),
        _ => false,
    }
}

/// The network as curves (module docs, step 5): one Bezier curve per chain, town cells at the
/// exact town position.
pub fn network_paths(net: &Network, towns: &[Town], grid: &SearchGrid) -> PathSet {
    let mut town_at: HashMap<usize, DVec2> = HashMap::new();
    for (t, &cell) in towns.iter().zip(&net.town_cells) {
        town_at.entry(cell).or_insert(t.pos);
    }
    let round = net
        .round
        .map(|max_grade| net.roads.rounded(grid, max_grade, &town_at));
    let at = round.as_ref().unwrap_or(&town_at);
    let position = |cell: usize| at.get(&cell).copied().unwrap_or(grid.center(cell));
    let tolerance = grid.region.px
        * match net.round {
            Some(_) => ROUND_TOLERANCE,
            None => SIMPLIFY_CELLS,
        };
    let chains = net.roads.chains(&|cell| town_at.contains_key(&cell));
    let mut paths: Vec<PathCurve> = chains
        .iter()
        .map(|chain| {
            let points: Vec<DVec2> = chain.cells.iter().map(|&c| position(c)).collect();
            let curve = chain_curve(&points, chain.closed, tolerance);
            match &grid.boats {
                Some(b) => b.fine.off_land(grid, curve, &points),
                None => curve,
            }
        })
        .collect();
    if let Some(traffic) = &net.traffic {
        let knots = paths.iter_mut().map(|p| &mut p.knots);
        traffic.mark(knots.zip(chains.iter().map(|c| c.cells.as_slice())));
    }
    PathSet { paths }
}

/// A Bezier curve through `points` simplified within `tolerance` metres, with smooth handles.
fn chain_curve(points: &[DVec2], closed: bool, tolerance: f64) -> PathCurve {
    let keep = assist::simplify2(points, tolerance);
    let mut knots: Vec<Knot> = keep.iter().map(|&i| Knot::at(points[i])).collect();
    assist::smooth_handles(&mut knots);
    assist::straight_end_handles(&mut knots);
    PathCurve {
        knots,
        closed,
        kind: CurveKind::Bezier,
    }
}

/// The output Roads, and what the statistics say.
struct Roads {
    paths: PathSet,
    links_built: usize,
    links_reused: usize,
    length_m: f64,
}

/// Builds the roads between `towns`. `people`: the towns have a number of people.
fn roads(
    ctx: &EvalCtx,
    towns: &[Town],
    people: bool,
    grid: &SearchGrid,
    s: &NetworkSettings,
    sea: f64,
) -> Result<Roads, NodeError> {
    let lines = ctx.paths("trade_links");
    let links = match lines {
        Some(lines) => trade::by_age(towns, &trade::trade_links(lines, towns, grid.region.px)),
        None => near_links(towns, s),
    };
    let traffic = (people || lines.is_some()).then(Traffic::default);
    let trade = lines.is_some();
    let cancel = || ctx.cancelled();
    let progress = |f| ctx.progress(f);
    let full = build_links(
        towns, &links, traffic, trade, grid, s, sea, &cancel, &progress,
    )?;
    let made = |net: &Network, towns: &[Town], grid: &SearchGrid| Roads {
        paths: network_paths(net, towns, grid),
        links_built: net.links_built,
        links_reused: net.links_reused,
        length_m: net.roads.length(grid),
    };
    match lines {
        Some(lines) if !s.small_tracks => {
            let boats = trade::boat_links(lines, towns, grid.region.px);
            let (net, hubs, grid) =
                main_routes::main_routes(&full, towns, &boats, grid, s, sea, &cancel)?;
            Ok(made(&net, &hubs, &grid))
        }
        _ => Ok(made(&full, towns, grid)),
    }
}

/// The Road Network node.
pub struct RoadNetwork;

impl Node for RoadNetwork {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let p = ctx.p().clone();
        let settings = NetworkSettings::from_params(&p)?;
        let world = ctx.world().clone();
        let trade_links = ctx.paths("trade_links");
        let most = match trade_links {
            Some(_) => MAX_TOWNS_WITH_LINKS,
            None => MAX_TOWNS,
        };
        let points = ctx.points("towns");
        let list = collect_towns(points, p.paths("drawn_towns")?, &world, most);
        let people = points.is_some_and(|p| p.extra.column(trade::PEOPLE_COLUMN).is_some());
        let mut grid = SearchGrid::new(&world, ctx.coarse("height"), settings.grid_res);
        if let Some(water) = ctx.coarse("lakes_and_rivers") {
            grid = grid.with_water(water);
        }
        if list.skipped > 0 {
            ctx.warn(format!(
                "Road Network: {} towns are outside the world or beyond the {most} largest \
                 and are not linked.",
                list.skipped
            ));
        }
        if list.not_towns > 0 {
            // Words: docs/dev/v127/approve.md (N18)
            ctx.warn(format!(
                "{} points are not towns, so they get no road.",
                list.not_towns
            ));
        }
        ctx.stat("towns", list.towns.len() as f64);
        let sea = world.sea_level as f64;
        if ctx.wants("roads") {
            let made = roads(ctx, &list.towns, people, &grid, &settings, sea)?;
            ctx.stat("links_built", made.links_built as f64);
            ctx.stat("links_reused", made.links_reused as f64);
            ctx.stat("length_m", made.length_m);
            ctx.set("roads", made.paths);
        }
        if ctx.wants("boat_routes")
            && let Some(lines) = ctx.paths("trade_links")
        {
            let links = trade::boat_links(lines, &list.towns, grid.region.px);
            let water = (ctx.coarse("lakes_and_rivers"), ctx.coarse("height"));
            let cancel = || ctx.cancelled();
            let made = boats::boat_routes(&list.towns, &links, &grid, water, &settings, &cancel)?;
            ctx.stat("boat_links", made.links as f64);
            ctx.stat("boat_links_without_water", made.left_out as f64);
            ctx.set("boat_routes", made.paths);
        } else if ctx.wants("boat_routes") {
            ctx.set("boat_routes", PathSet::default());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;
    use terrane_core::points::Point;

    #[test]
    fn drawn_towns_show_no_second_width_column() {
        // the inspector adds a column for every per-knot attribute; the size is `Knot::width`
        let drawn = SPEC.params.iter().find(|p| p.id == "drawn_towns");
        assert!(matches!(
            drawn.map(|p| &p.kind),
            Some(ParamKind::Paths { per_knot: [], .. })
        ));
    }

    fn never() -> Result<(), NodeError> {
        Ok(())
    }

    fn world(size: f64) -> WorldInfo {
        WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::splat(size)),
            ..WorldInfo::default()
        }
    }

    fn town(x: f64, y: f64, size: f64) -> Town {
        Town {
            pos: DVec2::new(x, y),
            size,
        }
    }

    /// Two big towns at the ends of a line and small towns beside it: the test layout.
    fn layout() -> Vec<Town> {
        vec![
            town(1000.0, 4000.0, 10.0),
            town(7000.0, 4000.0, 10.0),
            town(2500.0, 4600.0, 1.0),
            town(4000.0, 3300.0, 1.0),
            town(5500.0, 4700.0, 1.0),
            town(4000.0, 6500.0, 2.0),
            town(3000.0, 1500.0, 2.0),
        ]
    }

    fn build(towns: &[Town], w: &WorldInfo, s: &NetworkSettings) -> (Network, SearchGrid) {
        let grid = SearchGrid::new(w, None, s.grid_res);
        let net = build_network(towns, &grid, s, -1.0, &never, &|_| {}).unwrap();
        (net, grid)
    }

    /// Groups of curves that share a knot position; true if every town position lies in one.
    fn all_towns_connected(set: &PathSet, towns: &[Town]) -> bool {
        let mut parent: Vec<usize> = (0..set.paths.len()).collect();
        fn root(p: &mut [usize], i: usize) -> usize {
            let mut r = i;
            while p[r] != r {
                r = p[r];
            }
            p[i] = r;
            r
        }
        let mut owner: HashMap<[u64; 2], usize> = HashMap::new();
        for (ci, c) in set.paths.iter().enumerate() {
            for k in &c.knots {
                let key = [k.pos.x.to_bits(), k.pos.y.to_bits()];
                if let Some(&o) = owner.get(&key) {
                    let (ra, rb) = (root(&mut parent, o), root(&mut parent, ci));
                    parent[ra] = rb;
                } else {
                    owner.insert(key, ci);
                }
            }
        }
        let groups: BTreeSet<usize> = towns
            .iter()
            .map(|t| {
                owner
                    .get(&[t.pos.x.to_bits(), t.pos.y.to_bits()])
                    .map_or(usize::MAX, |&c| root(&mut parent, c))
            })
            .collect();
        groups.len() == 1 && !groups.contains(&usize::MAX)
    }

    #[test]
    fn every_town_is_connected_and_the_network_is_shorter_than_the_direct_links() {
        let w = world(8000.0);
        let towns = layout();
        let (net, grid) = build(&towns, &w, &NetworkSettings::default());
        let set = network_paths(&net, &towns, &grid);
        assert!(all_towns_connected(&set, &towns));
        let length = net.roads.length(&grid);
        assert!(
            length < 0.8 * net.direct_length,
            "network {length:.0} m, direct links {:.0} m",
            net.direct_length
        );
        assert!(net.links_reused > 0, "no link reused a road");
    }

    #[test]
    fn a_line_of_towns_reuses_the_road_through_the_middle_town() {
        let w = world(4000.0);
        let towns = vec![
            town(500.0, 2000.0, 1.0),
            town(2000.0, 2000.0, 1.0),
            town(3500.0, 2000.0, 1.0),
        ];
        let (net, grid) = build(&towns, &w, &NetworkSettings::default());
        assert_eq!(net.links_built, 2);
        assert_eq!(net.links_reused, 1);
        let length = net.roads.length(&grid);
        assert!((length - 3000.0).abs() < 2.0 * grid.region.px, "{length}");
    }

    #[test]
    fn the_same_towns_give_the_same_roads_twice_and_at_any_thread_count() {
        let w = world(8000.0);
        let towns = layout();
        let s = NetworkSettings::default();
        let run = || {
            let (net, grid) = build(&towns, &w, &s);
            network_paths(&net, &towns, &grid)
        };
        let first = run();
        assert_eq!(first, run());
        for threads in [1, 2, 4, 7] {
            let pool = terrane_core::eval::threads::EvalPool::new("t", threads, 0).unwrap();
            let again = pool.install(run);
            assert_eq!(first, again, "{threads} threads");
        }
    }

    #[test]
    fn a_hill_between_two_towns_is_avoided() {
        let w = world(4000.0);
        let region = w.grid_region(128);
        let hill = Field::from_fn(FieldKind::Height, region, |x, y, _| {
            let p = region.pixel_center(x as i64, y as i64);
            let d = p.distance(DVec2::new(2000.0, 2000.0));
            if d < 600.0 { 400.0 } else { 0.0 }
        });
        let s = NetworkSettings {
            grid_res: 128,
            ..NetworkSettings::default()
        };
        let grid = SearchGrid::new(&w, Some(&hill), s.grid_res);
        let towns = vec![town(500.0, 2000.0, 1.0), town(3500.0, 2000.0, 1.0)];
        let net = build_network(&towns, &grid, &s, -1.0, &never, &|_| {}).unwrap();
        for n in 0..net.roads.node_count() {
            let c = grid.center(net.roads.cells[n]);
            assert!(
                c.distance(DVec2::new(2000.0, 2000.0)) > 550.0,
                "road on the hill at {c}"
            );
        }
    }

    #[test]
    fn crossing_roads_meet_in_a_shared_cell() {
        let w = world(4000.0);
        let towns = vec![
            town(500.0, 500.0, 5.0),
            town(3500.0, 3500.0, 5.0),
            town(500.0, 3500.0, 1.0),
            town(3500.0, 500.0, 1.0),
        ];
        let s = NetworkSettings {
            neighbours: 1,
            detour: 0.0,
            reuse: 1.0,
            ..NetworkSettings::default()
        };
        let (net, grid) = build(&towns, &w, &s);
        let set = network_paths(&net, &towns, &grid);
        assert!(all_towns_connected(&set, &towns));
    }

    #[test]
    fn spanning_tree_links_every_point_once() {
        let pos: Vec<DVec2> = layout().iter().map(|t| t.pos).collect();
        let tree = spanning_tree(&pos);
        assert_eq!(tree.len(), pos.len() - 1);
        let reached: BTreeSet<usize> = tree.iter().flat_map(|&(a, b)| [a, b]).collect();
        assert_eq!(reached.len(), pos.len());
        assert!(spanning_tree(&pos[..1]).is_empty());
    }

    #[test]
    fn candidate_links_hold_the_nearest_towns_and_the_tree() {
        let pos = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(10.0, 0.0),
        ];
        assert_eq!(candidate_links(&pos, 1), vec![(0, 1), (1, 2)]);
        assert_eq!(candidate_links(&pos, 2), vec![(0, 1), (0, 2), (1, 2)]);
    }

    #[test]
    fn big_near_towns_are_linked_first() {
        let towns = vec![
            town(0.0, 0.0, 1.0),
            town(100.0, 0.0, 1.0),
            town(0.0, 100.0, 50.0),
            town(100.0, 100.0, 50.0),
        ];
        let order = order_links(&towns, &[(0, 1), (0, 2), (2, 3)]);
        assert_eq!(order[0], (2, 3));
        assert_eq!(order[2], (0, 1));
    }

    #[test]
    fn towns_outside_the_world_are_skipped_and_sizes_are_never_negative() {
        let w = world(1000.0);
        let mut pts = PointSet::default();
        let mut inside = Point::at([100.0, 100.0]);
        inside.scale = -3.0;
        pts.push(inside);
        pts.push(Point::at([5000.0, 100.0]));
        pts.push(Point::at([f64::NAN, 1.0]));
        let mut drawn = PathSet::default();
        let mut k = Knot::at(DVec2::new(500.0, 500.0));
        k.width = 7.0;
        drawn.paths.push(PathCurve {
            knots: vec![k],
            ..PathCurve::default()
        });
        let list = collect_towns(Some(&pts), &drawn, &w, MAX_TOWNS);
        assert_eq!(list.skipped, 2);
        assert_eq!(
            list.towns,
            vec![town(100.0, 100.0, 0.0), town(500.0, 500.0, 7.0)]
        );
    }

    #[test]
    fn more_than_max_towns_keeps_the_largest() {
        let w = world(100_000.0);
        let pts: PointSet = (0..MAX_TOWNS + 5)
            .map(|i| {
                let mut p = Point::at([10.0 + i as f64 * 50.0, 10.0]);
                p.scale = i as f32;
                p
            })
            .collect();
        let list = collect_towns(Some(&pts), &PathSet::default(), &w, MAX_TOWNS);
        assert_eq!(list.towns.len(), MAX_TOWNS);
        assert_eq!(list.skipped, 5);
        assert_eq!(list.towns[0].size, 5.0);
    }

    #[test]
    fn road_graph_distance_follows_the_roads_and_respects_the_limit() {
        let w = world(1000.0);
        let grid = SearchGrid::new(&w, None, 100);
        let mut roads = RoadGraph::new(grid.len());
        let path: Vec<usize> = (0..10).map(|x| grid.cell_at(x, 5).unwrap()).collect();
        assert_eq!(roads.add_path(&path), 9);
        assert_eq!(roads.add_path(&path), 0);
        let (a, b) = (path[0], path[9]);
        assert!((roads.distance(&grid, a, b, 1e9).unwrap() - 90.0).abs() < 1e-9);
        assert_eq!(roads.distance(&grid, a, b, 50.0), None);
        assert!((roads.length(&grid) - 90.0).abs() < 1e-9);
        let chains = roads.chains(&|_| false);
        assert_eq!(chains.len(), 1);
        assert_eq!(chains[0].cells.len(), 10);
    }

    #[test]
    fn a_ring_without_junctions_is_one_closed_chain() {
        let w = world(1000.0);
        let grid = SearchGrid::new(&w, None, 100);
        let mut roads = RoadGraph::new(grid.len());
        let ring = [(1, 1), (2, 1), (2, 2), (1, 2), (1, 1)];
        let cells: Vec<usize> = ring
            .iter()
            .map(|&(x, y)| grid.cell_at(x, y).unwrap())
            .collect();
        roads.add_path(&cells);
        let chains = roads.chains(&|_| false);
        assert_eq!(chains.len(), 1);
        assert!(chains[0].closed);
        assert_eq!(chains[0].cells.len(), 4);
    }

    #[test]
    fn a_loop_back_to_its_junction_keeps_both_ends() {
        let w = world(1000.0);
        let grid = SearchGrid::new(&w, None, 100);
        let mut roads = RoadGraph::new(grid.len());
        let cell = |x, y| grid.cell_at(x, y).unwrap();
        roads.add_path(&[cell(0, 1), cell(1, 1)]);
        roads.add_path(&[cell(1, 1), cell(2, 1), cell(2, 2), cell(1, 2), cell(1, 1)]);
        let chains = roads.chains(&|_| false);
        assert_eq!(chains.len(), 2);
        let ring = chains.iter().find(|c| c.cells.len() == 5).unwrap();
        assert!(!ring.closed);
        assert_eq!(ring.cells.first(), ring.cells.last());
    }

    #[test]
    fn settings_read_percent_and_clamp() {
        let p = Params::new()
            .with("neighbours", ParamValue::Int(20))
            .with("detour", ParamValue::Float(50.0))
            .with("reuse", ParamValue::Float(0.0))
            .with("max_grade", ParamValue::Float(10.0))
            .with("grid_res", ParamValue::Int(9000))
            .with("small_tracks", ParamValue::Bool(true));
        let s = NetworkSettings::from_params(&p).unwrap();
        assert_eq!(s.neighbours, 8);
        assert!((s.detour - 0.5).abs() < 1e-12);
        assert_eq!(s.reuse, 0.05);
        assert!((s.max_grade - 0.1).abs() < 1e-12);
        assert_eq!(s.grid_res, 1024);
        assert!(s.small_tracks && !NetworkSettings::default().small_tracks);
    }

    #[test]
    fn node_links_drawn_towns_and_reports_stats() {
        let w = world(4000.0);
        let mut drawn = PathSet::default();
        drawn.paths.push(PathCurve {
            knots: vec![
                Knot::at(DVec2::new(500.0, 500.0)),
                Knot::at(DVec2::new(3500.0, 800.0)),
                Knot::at(DVec2::new(2000.0, 3500.0)),
            ],
            ..PathCurve::default()
        });
        let region = w.grid_region(64);
        let mut out = MemBackend::new(&SPEC, region)
            .with_world(w)
            .with_params(&Params::new().with("drawn_towns", ParamValue::Paths(drawn)))
            .unwrap();
        out.run(&RoadNetwork).unwrap();
        let roads = out.output("roads").and_then(|d| d.as_paths()).unwrap();
        assert!(!roads.paths.is_empty());
        assert!(
            out.stats()
                .iter()
                .any(|(k, v)| *k == "links_built" && *v >= 2.0)
        );
    }

    #[test]
    fn no_towns_give_no_roads() {
        let w = world(1000.0);
        let mut out = MemBackend::new(&SPEC, w.grid_region(32)).with_world(w);
        out.run(&RoadNetwork).unwrap();
        let roads = out.output("roads").and_then(|d| d.as_paths()).unwrap();
        assert!(roads.paths.is_empty());
    }
}
