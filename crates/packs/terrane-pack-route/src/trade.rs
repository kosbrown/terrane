//! Trade routes of Road Network: links between places that trade, lakes and rivers, and how much
//! traffic each piece of road has (docs/dev/v127/P4.md, part 2). Without the inputs Trade Links
//! and Lakes and Rivers and without the point column `people` nothing here changes the roads.
//!
//! - **Links.** Each curve of Trade Links joins the towns nearest to its two ends. Links by boat
//!   get no road. The links go in groups of 50 years, the oldest first; the most important first
//!   in a group.
//! - **Water.** The search grid gets the share of water of each cell. More than half is a lake or
//!   the sea. Less is a river when the water is 2 m wide or more: a new road pays for the bridge,
//!   and a road that is there has its bridge.
//! - **Traffic.** A link adds `size a x size b / length of its way` to each step of the way, also
//!   where it reuses a road. At the end the largest towns trade with each other over all roads, so
//!   that long main roads appear. The traffic sets the width of a road.
//! - **Main routes.** At first only the roads between the most important places are there
//!   (`network::main_routes`); the setting Small tracks shows all.

use crate::network::{MIN_TOWN_SIZE, Town, order_links};
use glam::DVec2;
use std::collections::BTreeMap;
use terrane_core::paths::{Knot, PathSet};

/// Name of the point column with the people of a place (`names::column` of the resources pack).
pub const PEOPLE_COLUMN: &str = "people";
/// Point classes from here on are places of the resources pack: ore, harbours, settlements.
const FIRST_PLACE_CLASS: u16 = 101;
/// Hamlet, village, town and city.
const SETTLEMENT_CLASSES: std::ops::RangeInclusive<u16> = 301..=304;
/// Nobody lives here now.
const RUIN_CLASS: u16 = 305;

/// Links of this many years are one group.
const YEARS_IN_GROUP: f64 = 50.0;
/// Knot attributes of Trade Links and of the roads. `attrs[0]` stays 0: Route Grade reads it as
/// "no earthwork".
const BOAT_OR_TRAFFIC: usize = 1;
const FIRST_YEAR: usize = 2;

/// Water in a cell above this share is a lake or the sea.
const LAKE_SHARE: f64 = 0.5;
/// A river is this wide or more (m).
const RIVER_WIDTH_M: f64 = 2.0;
/// A bridge costs as much as this much level road (m).
pub const BRIDGE_M: f64 = 200.0;
/// A road in a river costs this many times its length more.
pub const RIVER_BED_WEIGHT: f64 = 2.0;

/// A new road this many times longer than the straight way is a track with many bends. It is
/// built last, and not at all when the roads give a way round up to so many times its length.
pub const LONG_TRACK: f64 = 3.0;
pub const ROUND_A_TRACK: f64 = 2.0;

/// The largest towns also trade with each other over all roads: one town of so many, and at most
/// so many towns.
const LARGE_ONE_OF: usize = 10;
const MOST_LARGE: usize = 100;

/// Roads with less than this part of the most traffic are tracks, or no main roads.
const TRACK_BELOW: f64 = 0.05;
const ROAD_BELOW: f64 = 0.3;
/// The busiest main routes have this part of the most traffic or more.
const BUSIEST_FROM: f64 = 0.5;
/// Width of a track, a road and a main road (m).
const WIDTHS_M: [f32; 3] = [2.0, 4.0, 6.0];

/// What a point of the input Towns is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointKind {
    Town,
    /// Gets no road, and no notice: the places of Settlements always hold the ruins.
    Ruin,
    /// Ore, a spring, a harbour, a pass: gets no road.
    Other,
}

/// The kind of a point by its class.
pub fn point_kind(class: u16) -> PointKind {
    match class {
        c if c < FIRST_PLACE_CLASS || SETTLEMENT_CLASSES.contains(&c) => PointKind::Town,
        RUIN_CLASS => PointKind::Ruin,
        _ => PointKind::Other,
    }
}

/// A link between two towns (indices, `a < b`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    /// The first year of trade.
    pub year: f32,
}

/// The links by land of the input Trade Links. An end belongs to the nearest town within `reach`
/// m; a link with a free end is left out. Of two links between the same towns the older counts.
pub fn trade_links(lines: &PathSet, towns: &[Town], reach: f64) -> Vec<Link> {
    links_of(lines, towns, reach, false)
}

/// The links by boat, as [`trade_links`].
pub fn boat_links(lines: &PathSet, towns: &[Town], reach: f64) -> Vec<Link> {
    links_of(lines, towns, reach, true)
}

fn links_of(lines: &PathSet, towns: &[Town], reach: f64, boat: bool) -> Vec<Link> {
    let town_at = |p: DVec2| {
        towns
            .iter()
            .enumerate()
            .map(|(i, t)| (t.pos.distance(p), i))
            .filter(|(d, _)| *d <= reach)
            .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))
            .map(|(_, i)| i)
    };
    let mut first_year: BTreeMap<(usize, usize), f32> = BTreeMap::new();
    for line in &lines.paths {
        let (Some(start), Some(end)) = (line.knots.first(), line.knots.last()) else {
            continue;
        };
        if (start.attrs[BOAT_OR_TRAFFIC] >= 0.5) != boat {
            continue;
        }
        let (Some(a), Some(b)) = (town_at(start.pos), town_at(end.pos)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let year = Some(start.attrs[FIRST_YEAR]).filter(|y| y.is_finite());
        let year = year.unwrap_or(0.0);
        first_year
            .entry((a.min(b), a.max(b)))
            .and_modify(|y| *y = y.min(year))
            .or_insert(year);
    }
    first_year
        .into_iter()
        .map(|((a, b), year)| Link { a, b, year })
        .collect()
}

/// The oldest group of links first; in a group as [`order_links`].
pub fn by_age(towns: &[Town], links: &[Link]) -> Vec<Link> {
    let mut groups: BTreeMap<i64, BTreeMap<(usize, usize), f32>> = BTreeMap::new();
    for l in links {
        let group = (f64::from(l.year) / YEARS_IN_GROUP).floor() as i64;
        groups.entry(group).or_default().insert((l.a, l.b), l.year);
    }
    let mut out = Vec::with_capacity(links.len());
    for years in groups.values() {
        let pairs: Vec<(usize, usize)> = years.keys().copied().collect();
        out.extend(order_links(towns, &pairs).into_iter().map(|(a, b)| Link {
            a,
            b,
            year: years[&(a, b)],
        }));
    }
    out
}

/// The water of a cell of the search grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Water {
    #[default]
    Dry,
    River,
    /// Or the sea.
    Lake,
}

impl Water {
    /// From the share of water `w` in a cell of `px` m.
    pub fn of_share(w: f32, px: f64) -> Self {
        let w = f64::from(w);
        if w > LAKE_SHARE {
            Self::Lake
        } else if w * px >= RIVER_WIDTH_M {
            Self::River
        } else {
            Self::Dry
        }
    }
}

/// The traffic of a link: a way of `length` m between two towns.
pub fn amount(a: &Town, b: &Town, length: f64) -> f64 {
    a.size.max(MIN_TOWN_SIZE) * b.size.max(MIN_TOWN_SIZE) / length
}

/// The largest towns, the largest first; of equal towns the first one.
pub fn largest_towns(towns: &[Town]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..towns.len()).collect();
    order.sort_by(|&a, &b| towns[b].size.total_cmp(&towns[a].size).then(a.cmp(&b)));
    order.truncate((towns.len() / LARGE_ONE_OF).min(MOST_LARGE));
    order
}

/// Traffic and first year of each road step (two cells, the lower one first).
#[derive(Clone, Debug, Default)]
pub struct Traffic {
    steps: BTreeMap<(usize, usize), (f64, f32)>,
    /// All roads are main routes: no road is a track.
    main_only: bool,
}

impl Traffic {
    pub fn without_tracks() -> Self {
        Self {
            main_only: true,
            ..Self::default()
        }
    }

    fn step(&self, a: usize, b: usize) -> Option<&(f64, f32)> {
        self.steps.get(&(a.min(b), a.max(b)))
    }

    /// The most traffic of a step at each cell.
    pub fn most_at_cells(&self) -> BTreeMap<usize, f64> {
        let mut out = BTreeMap::new();
        for (&(a, b), &(amount, _)) in &self.steps {
            for c in [a, b] {
                let most: &mut f64 = out.entry(c).or_default();
                *most = most.max(amount);
            }
        }
        out
    }

    /// The first year in which all steps of a way are there.
    pub fn year_of(&self, cells: &[usize]) -> f32 {
        let years = cells.windows(2).filter_map(|s| self.step(s[0], s[1]));
        let last = years.map(|s| s.1).filter(|y| y.is_finite());
        last.reduce(f32::max).unwrap_or(0.0)
    }

    /// Adds the traffic of a link along the cells of its way. Trade without a year of its own
    /// leaves the year of the road.
    pub fn add(&mut self, cells: &[usize], amount: f64, year: Option<f32>) {
        let year = year.unwrap_or(f32::INFINITY);
        for s in cells.windows(2) {
            let step = self
                .steps
                .entry((s[0].min(s[1]), s[0].max(s[1])))
                .or_insert((0.0, year));
            step.0 += amount;
            step.1 = step.1.min(year);
        }
    }

    fn most(&self) -> f64 {
        self.steps.values().fold(0.0, |m, s| m.max(s.0))
    }

    /// Writes width, traffic and first year into each road; `cells` has the cells of each one.
    pub fn mark<'a>(&self, roads: impl Iterator<Item = (&'a mut Vec<Knot>, &'a [usize])>) {
        let most = self.most();
        for (knots, cells) in roads {
            let (mut traffic, mut year) = (0.0f64, f32::INFINITY);
            for s in cells.windows(2) {
                if let Some(step) = self.step(s[0], s[1]) {
                    (traffic, year) = (traffic.max(step.0), year.min(step.1));
                }
            }
            let share = if most > 0.0 { traffic / most } else { 0.0 };
            for k in knots {
                k.width = width_of(share, self.main_only);
                k.attrs[BOAT_OR_TRAFFIC] = share as f32;
                k.attrs[FIRST_YEAR] = if year.is_finite() { year } else { 0.0 };
            }
        }
    }
}

/// The width of a road with this part of the most traffic (m).
fn width_of(share: f64, main_only: bool) -> f32 {
    match share {
        s if s < TRACK_BELOW && !main_only => WIDTHS_M[0],
        s if s < ROAD_BELOW || (main_only && s < BUSIEST_FROM) => WIDTHS_M[1],
        _ => WIDTHS_M[2],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::paths::PathCurve;

    fn towns() -> Vec<Town> {
        [0.0, 1000.0, 2000.0]
            .map(|x| Town {
                pos: DVec2::new(x, 0.0),
                size: 100.0,
            })
            .to_vec()
    }

    fn line(a: f64, b: f64, boat: f32, year: f32) -> PathCurve {
        let knot = |x| Knot {
            attrs: [0.0, boat, year, 0.0],
            ..Knot::at(DVec2::new(x, 0.0))
        };
        PathCurve {
            knots: vec![knot(a), knot(b)],
            ..PathCurve::default()
        }
    }

    #[test]
    fn a_link_joins_the_towns_at_its_ends() {
        let lines = PathSet {
            paths: vec![
                line(1000.0, 3.0, 0.0, 200.0),
                line(0.0, 1000.0, 0.0, 120.0),
                line(0.0, 2000.0, 1.0, 10.0),
                line(1000.0, 1500.0, 0.0, 10.0),
                line(2.0, 1.0, 0.0, 10.0),
            ],
        };
        let links = trade_links(&lines, &towns(), 50.0);
        assert_eq!(
            links,
            [Link {
                a: 0,
                b: 1,
                year: 120.0
            }]
        );
    }

    #[test]
    fn older_groups_come_first_and_then_the_important_link() {
        let mut t = towns();
        t[2].size = 1000.0;
        let link = |a, b, year| Link { a, b, year };
        let (x, y, z) = (link(0, 1, 60.0), link(1, 2, 90.0), link(0, 2, 49.0));
        assert_eq!(by_age(&t, &[x, y, z]), [z, y, x]);
    }

    #[test]
    fn classes_of_points() {
        use PointKind::{Other, Ruin, Town};
        let kinds = [0, 100, 101, 203, 301, 304, 305, 311].map(point_kind);
        assert_eq!(kinds, [Town, Town, Other, Other, Town, Town, Ruin, Other]);
    }

    #[test]
    fn a_river_is_two_metres_wide_or_more() {
        assert_eq!(Water::of_share(0.03, 64.0), Water::Dry);
        assert_eq!(Water::of_share(0.03, 100.0), Water::River);
        assert_eq!(Water::of_share(0.5, 64.0), Water::River);
        assert_eq!(Water::of_share(0.51, 64.0), Water::Lake);
    }

    #[test]
    fn traffic_adds_up_and_the_first_year_stays() {
        let mut t = Traffic::default();
        t.add(&[1, 2, 3], 10.0, Some(100.0));
        t.add(&[3, 2], 90.0, Some(150.0));
        let mut roads = [vec![Knot::at(DVec2::ZERO)], vec![Knot::at(DVec2::ZERO)]];
        let cells: [&[usize]; 2] = [&[1, 2], &[2, 3]];
        t.mark(roads.iter_mut().zip(cells));
        let got = roads.map(|r| (r[0].width, r[0].attrs));
        assert_eq!(got[0], (4.0, [0.0, 0.1, 100.0, 0.0]));
        assert_eq!(got[1], (6.0, [0.0, 1.0, 100.0, 0.0]));
    }
}
