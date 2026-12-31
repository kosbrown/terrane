//! One place: its paths, its outline, its streets and its houses.
//!
//! The outline is not a circle: the ground is taken by rising walking cost from the middle until
//! the hectares are full. So a place follows its street, the bank of a river and level ground.

use super::super::model::{History, LEVEL_FIRST_FARMERS, LEVEL_IRON};
use super::paint::{Canvas, pixels_in};
use super::{BRIDGE, FAR_PLACE, PATH};
use crate::geology::rocks::wpos;
use crate::land::{Land, reach_m, up};
use crate::look::{LandWater, Rgb, Water, WaterView, mix, rgb};
use crate::names::class;
use glam::DVec2;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use terrane_core::noise::simplex::simplex2_h;
use terrane_core::noise::value::{Freq, KeyHash, NoiseKey, lattice2};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;
use terrane_core::region::Region;

const SALT_TOWN: u32 = 0x544F_0001;
const SALT_HOUSE: u32 = 0x544F_0002;
const SALT_GROUND: u32 = 0x544F_0003;

const EARTH: [u8; 3] = [158, 140, 116];
/// The roofs of a place on pixels that are too large for houses, and a light rim around them, so
/// that a person finds the place between brown fields.
pub const ROOFS: [u8; 3] = [146, 72, 50];
const RIM: [u8; 3] = [226, 214, 188];
const SQUARE: [u8; 3] = [184, 168, 142];
const WALL: [u8; 3] = [128, 122, 114];
/// The ground of a place where nobody lives now.
pub const RUIN: [u8; 3] = [150, 154, 108];
const STRAW: [u8; 3] = [142, 124, 92];
const WOOD: [u8; 3] = [112, 98, 80];
const TILE: [u8; 3] = [150, 92, 70];

/// People in one house.
const PEOPLE_PER_HOUSE: f64 = 5.0;
const MOST_HOUSES: usize = 6000;
/// A town has a square and a wall from this many people on.
const TOWN_PEOPLE: f64 = 1000.0;
/// A place is drawn with its real outline, at least with this radius in pixels.
const VILLAGE_PX: f64 = 0.8;
const TOWN_PX: f64 = 1.5;
/// Houses are drawn up to this pixel size (m), paths up to the second one.
const HOUSE_PX: f64 = 4.0;
const PATH_PX: f64 = 14.0;
/// Free ground (m) between a stream and a house or a lane.
const BANK_M: f64 = 3.0;
/// Built hectares = this times people^(2/3).
const HECTARES: f64 = 0.134;
/// A ruin of this age (years) has only its outline.
const OLD_RUIN: f32 = 100.0;

/// A rectangle with a roof.
#[derive(Clone, Copy, Debug)]
pub struct House {
    pub at: DVec2,
    /// Half the length and half the width (m).
    half: [f32; 2],
    /// Direction of the long side.
    along: [f32; 2],
    color: Rgb,
    kind: Kind,
    /// The size as a share of the size of its kind.
    pub scale: f32,
}

/// The shapes of the houses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    Small,
    #[default]
    Normal,
    /// A long house of the first farmers.
    Large,
}

impl Kind {
    /// Length and width (m).
    const fn size(self) -> [f64; 2] {
        match self {
            Kind::Small => [8.0, 5.0],
            Kind::Normal => [10.0, 6.0],
            Kind::Large => [20.0, 6.0],
        }
    }
}

impl House {
    /// Ground with this shape: a street or a square.
    fn ground(at: DVec2, half: [f32; 2], along: DVec2) -> Self {
        Self {
            at,
            half,
            along: [along.x as f32, along.y as f32],
            color: [0.0; 3],
            kind: Kind::default(),
            scale: 1.0,
        }
    }

    /// The class of its point.
    pub fn class(&self) -> u16 {
        match self.kind {
            Kind::Small => class::SMALL_HOUSE,
            Kind::Normal => class::HOUSE,
            Kind::Large => class::LARGE_HOUSE,
        }
    }

    /// Length and width (m).
    pub fn size(&self) -> [f32; 2] {
        self.half.map(|v| 2.0 * v)
    }

    /// The direction of the long side, in degrees from east to north, from 0 to under 360.
    pub fn yaw_deg(&self) -> f32 {
        let [x, y] = self.along.map(f64::from);
        let deg = fmath::atan2_64(y, x).to_degrees() as f32;
        if deg < 0.0 {
            (deg + 360.0) % 360.0
        } else {
            deg
        }
    }
}

/// The walking cost less the cost at the outline, on a small grid around the place.
#[derive(Clone, Debug, Default)]
struct Outline {
    corner: DVec2,
    cell: f64,
    n: usize,
    /// Below 0 inside.
    v: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct Town {
    pos: DVec2,
    pub ruin: bool,
    old: bool,
    /// Has a wall and a square.
    town: bool,
    outline: Outline,
    /// Lines from the middle to the outside, with the width (m).
    paths: Vec<(Vec<DVec2>, f32)>,
    lanes: Vec<Vec<DVec2>>,
    pub houses: Vec<House>,
    /// Half the side of the square (m); 0 = none.
    square: f64,
    /// Direction of the main street.
    along: DVec2,
    ground: KeyHash,
}

/// The directions of the trade links of each place, the strongest first.
pub fn directions(h: &History) -> Vec<Vec<DVec2>> {
    let mut all: Vec<Vec<(f32, u32, DVec2)>> = vec![Vec::new(); h.places.len()];
    for l in h.links.iter().filter(|l| !l.by_boat) {
        let (a, b) = (l.a as usize, l.b as usize);
        let (Some(pa), Some(pb)) = (h.places.get(a), h.places.get(b)) else {
            continue;
        };
        let d = (pb.pos - pa.pos).normalize_or_zero();
        if d != DVec2::ZERO {
            all[a].push((l.trade, l.b, d));
            all[b].push((l.trade, l.a, -d));
        }
    }
    all.into_iter()
        .map(|mut v| {
            v.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            v.into_iter().map(|(_, _, d)| d).collect()
        })
        .collect()
}

fn turned(d: DVec2, angle: f64) -> DVec2 {
    let (s, c) = fmath::sin_cos64(angle);
    DVec2::new(c * d.x - s * d.y, s * d.x + c * d.y)
}

/// The ground of S between the middles of its cells.
pub struct Ground<'a> {
    land: &'a Land,
    water: &'a LandWater,
}

impl<'a> Ground<'a> {
    pub fn new(land: &'a Land, water: &'a LandWater) -> Self {
        Self { land, water }
    }

    pub fn height(&self, p: DVec2) -> f64 {
        let r = &self.land.region;
        let q = (p - r.origin) / r.px - 0.5;
        let q = q.clamp(
            DVec2::ZERO,
            DVec2::new(f64::from(r.w - 1), f64::from(r.h - 1)),
        );
        let w = r.w as usize;
        let (x0, y0) = (q.x as usize, q.y as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(r.h as usize - 1));
        let (tx, ty) = (q.x - x0 as f64, q.y - y0 as f64);
        let z = |x: usize, y: usize| f64::from(self.land.h[y * w + x]);
        let row = |y: usize| z(x0, y) + (z(x1, y) - z(x0, y)) * tx;
        row(y0) + (row(y1) - row(y0)) * ty
    }

    /// Sea, lake or a narrow shore, or outside the world.
    fn water(&self, p: DVec2) -> bool {
        self.land.cell_of(p).is_none() || self.water.open(p).0 > 0.4
    }

    /// A stream or its bank of `bank` m. A water wire has its own shape, finer than the grid, so
    /// then the full cell counts.
    fn stream(&self, p: DVec2, bank: f64) -> bool {
        let wire = self.land.given.water;
        (wire && self.land.cell_of(p).is_some_and(|i| self.land.stream[i]))
            || self.water.stream_within(p, bank)
    }
}

/// A walk of `length` m from `from` in the direction `to`: around water and steep ground.
fn path(g: &Ground, from: DVec2, to: DVec2, length: f64, step: f64, bend: f64) -> Vec<DVec2> {
    const TURNS: [f64; 7] = [0.0, 0.25, -0.25, 0.5, -0.5, 0.85, -0.85];
    let mut line = vec![from];
    let (mut p, mut last) = (from, to);
    let mut z = g.height(p);
    let n = (length / step).ceil().max(1.0) as usize;
    for k in 0..n {
        // a slow bend, so that no path is a ruler line
        let aim = turned(to, 0.3 * fmath::sin64(bend + 0.5 * k as f64));
        let mut best: Option<(f64, DVec2, f64)> = None;
        for a in TURNS {
            let d = turned(aim, a);
            let q = p + d * step;
            if g.water(q) {
                continue;
            }
            let zq = g.height(q);
            let slope = (zq - z).abs() / step;
            let cost = 5.0 * slope
                + 0.35 * a * a
                + 0.4 * (1.0 - d.dot(last))
                + if g.stream(q, 1.0) { 1.2 } else { 0.0 };
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, d, zq));
            }
        }
        let Some((_, d, zq)) = best else { break };
        p += d * step;
        (last, z) = (d, zq);
        line.push(p);
    }
    line
}

impl Outline {
    /// The outline of `area` m2 around `pos`. The ground at `streets` is preferred.
    fn new(
        g: &Ground,
        pos: DVec2,
        area: f64,
        streets: &[(Vec<DVec2>, f32)],
        noise: &KeyHash,
    ) -> Self {
        let radius = (area / std::f64::consts::PI).sqrt();
        let n = if radius > 250.0 { 65 } else { 45 };
        let half = 2.6 * radius;
        let cell = 2.0 * half / (n - 1) as f64;
        let corner = pos - half;
        let at = |i: usize| corner + DVec2::new((i % n) as f64, (i / n) as f64) * cell;
        let wave = Freq::from_period_m((1.1 * radius).max(1.0) as f32).unwrap_or(Freq(1));
        let height: Vec<f64> = (0..n * n).map(|i| g.height(at(i))).collect();
        // cost of one metre; `None` in water
        let mut cost: Vec<Option<f64>> = (0..n * n)
            .map(|i| {
                let p = at(i);
                if g.water(p) {
                    return None;
                }
                let rough = f64::from(simplex2_h(noise, &lattice2(wpos(p), wave)).v);
                let bank = if g.stream(p, 0.3 * cell) { 2.5 } else { 1.0 };
                Some((1.0 + 0.4 * rough) * bank)
            })
            .collect();
        for (line, _) in streets {
            for p in line {
                let q = ((*p - corner) / cell).round();
                if q.x >= 0.0 && q.y >= 0.0 && q.x < n as f64 && q.y < n as f64 {
                    let i = q.y as usize * n + q.x as usize;
                    cost[i] = cost[i].map(|c| 0.65 * c);
                }
            }
        }

        // 16 directions, so that level ground gives nearly a circle
        const MOVES: [(i64, i64); 16] = [
            (1, 0),
            (0, 1),
            (-1, 0),
            (0, -1),
            (1, 1),
            (-1, 1),
            (-1, -1),
            (1, -1),
            (2, 1),
            (1, 2),
            (-1, 2),
            (-2, 1),
            (-2, -1),
            (-1, -2),
            (1, -2),
            (2, -1),
        ];
        let middle = (n / 2) * n + n / 2;
        let mut walk = vec![u64::MAX; n * n];
        walk[middle] = 0;
        let mut open = BinaryHeap::from([Reverse((0u64, middle))]);
        while let Some(Reverse((c, i))) = open.pop() {
            if c > walk[i] {
                continue;
            }
            let (x, y) = ((i % n) as i64, (i / n) as i64);
            for (dx, dy) in MOVES {
                let (qx, qy) = (x + dx, y + dy);
                if qx < 0 || qy < 0 || qx >= n as i64 || qy >= n as i64 {
                    continue;
                }
                let j = qy as usize * n + qx as usize;
                let Some(there) = cost[j] else { continue };
                let here = cost[i].unwrap_or(there);
                let run = ((dx * dx + dy * dy) as f64).sqrt() * cell;
                let slope = (height[j] - height[i]).abs() / run;
                let metres = run * (0.5 * (here + there) + 9.0 * slope);
                // whole millimetres: the order of the heap is exact
                let next = c + (metres * 1000.0).min(1e12) as u64;
                if next < walk[j] {
                    walk[j] = next;
                    open.push(Reverse((next, j)));
                }
            }
        }
        let largest = walk.iter().filter(|c| **c < u64::MAX).max();
        let shut = largest.map_or(1.0, |c| *c as f64 / 1000.0) + 2.0 * radius;
        let mut out = Self {
            corner,
            cell,
            n,
            v: walk
                .iter()
                .map(|c| {
                    if *c == u64::MAX {
                        shut as f32
                    } else {
                        (*c as f64 / 1000.0) as f32
                    }
                })
                .collect(),
        };
        // the outline goes on into the water, which hides it; else it would run around each pond
        for _ in 0..2 {
            let before = out.v.clone();
            for i in (0..n * n).filter(|i| before[*i] >= shut as f32) {
                let (x, y) = (i % n, i / n);
                let xs = x.saturating_sub(1)..=(x + 1).min(n - 1);
                for y in y.saturating_sub(1)..=(y + 1).min(n - 1) {
                    for x in xs.clone() {
                        out.v[i] = out.v[i].min(before[y * n + x]);
                    }
                }
            }
        }
        let wet = cost.iter().any(Option::is_none);
        // the cost at which the hectares are full, on 4 x 4 points for each cell
        let fine = 4 * (n - 1);
        let step = cell / 4.0;
        let mut all: Vec<f32> = (0..fine * fine)
            .map(|k| {
                let q = DVec2::new((k % fine) as f64 + 0.5, (k / fine) as f64 + 0.5);
                let p = corner + q * step;
                if wet && g.water(p) {
                    f32::MAX
                } else {
                    out.at(p).0
                }
            })
            .collect();
        let want = ((area / (step * step)) as usize).min(all.len() - 1);
        let (_, edge, _) = all.select_nth_unstable_by(want, f32::total_cmp);
        let edge = edge.min(shut as f32);
        for v in &mut out.v {
            *v -= edge;
        }
        out
    }

    /// Value and steepness at `p`: about minus the distance (m) to the outline when it is
    /// divided by the steepness. Outside the small grid: far away.
    fn at(&self, p: DVec2) -> (f32, f32) {
        let q = (p - self.corner) / self.cell;
        let most = (self.n - 1) as f64;
        if self.n == 0 || q.x < 0.0 || q.y < 0.0 || q.x > most || q.y > most {
            return (f32::MAX, 1.0);
        }
        let x = (q.x as usize).min(self.n - 2);
        let y = (q.y as usize).min(self.n - 2);
        let (tx, ty) = ((q.x - x as f64) as f32, (q.y - y as f64) as f32);
        let i = y * self.n + x;
        let (a, b, c, d) = (
            self.v[i],
            self.v[i + 1],
            self.v[i + self.n],
            self.v[i + self.n + 1],
        );
        let low = a + (b - a) * tx;
        let high = c + (d - c) * tx;
        let gx = (b - a) + ((d - c) - (b - a)) * ty;
        let gy = high - low;
        let steep = (gx * gx + gy * gy).sqrt() / self.cell as f32;
        (low + (high - low) * ty, steep.max(0.3))
    }

    /// Distance to the outline (m), below 0 inside.
    fn distance(&self, p: DVec2) -> f64 {
        let (v, steep) = self.at(p);
        f64::from(v / steep)
    }

    fn reach(&self) -> (DVec2, DVec2) {
        let side = self.cell * self.n.saturating_sub(1) as f64;
        (self.corner, self.corner + side)
    }
}

/// Free ground of a place, in cells of 2 m.
struct Free {
    corner: DVec2,
    n: usize,
    used: Vec<bool>,
}

impl Free {
    const CELL: f64 = 2.0;

    fn new(o: &Outline) -> Self {
        let (min, max) = o.reach();
        let n = ((max.x - min.x) / Self::CELL).ceil().max(1.0) as usize;
        Self {
            corner: min,
            n,
            used: vec![false; n * n],
        }
    }

    fn cell(&self, p: DVec2) -> Option<usize> {
        let q = ((p - self.corner) / Self::CELL).floor();
        let n = self.n as f64;
        (q.x >= 0.0 && q.y >= 0.0 && q.x < n && q.y < n)
            .then(|| q.y as usize * self.n + q.x as usize)
    }

    /// The cells below a rectangle that is `more` m larger on each side.
    fn cells(&self, h: &House, more: f64) -> impl Iterator<Item = Option<usize>> {
        let along = DVec2::new(h.along[0].into(), h.along[1].into());
        let across = DVec2::new(-along.y, along.x);
        let (a, b) = (f64::from(h.half[0]) + more, f64::from(h.half[1]) + more);
        let (na, nb) = ((2.0 * a / 1.5).ceil() as i32, (2.0 * b / 1.5).ceil() as i32);
        let at = h.at;
        (0..=na).flat_map(move |i| {
            (0..=nb).map(move |j| {
                let u = 2.0 * a * (f64::from(i) / f64::from(na)) - a;
                let v = 2.0 * b * (f64::from(j) / f64::from(nb)) - b;
                self.cell(at + along * u + across * v)
            })
        })
    }

    fn take(&mut self, h: &House, more: f64) {
        let cells: Vec<usize> = self.cells(h, more).flatten().collect();
        for c in cells {
            self.used[c] = true;
        }
    }

    fn is_free(&self, h: &House, more: f64) -> bool {
        self.cells(h, more)
            .all(|c| c.is_some_and(|c| !self.used[c]))
    }

    fn take_line(&mut self, line: &[DVec2], half: f64) {
        for ab in line.windows(2) {
            let d = ab[1] - ab[0];
            let along = d.normalize_or(DVec2::X);
            let size = [(0.5 * d.length() + 1.0) as f32, half as f32];
            let piece = House::ground(ab[0] + d * 0.5, size, along);
            self.take(&piece, 0.0);
        }
    }
}

impl Town {
    pub fn new(h: &History, i: usize, links: &[DVec2], g: Ground, seed: u64) -> Self {
        let p = &h.places[i];
        // the founding order names a place: it stays the same in later years
        let u = |k: u32| f64::from(hash_unit(seed, SALT_TOWN, i as i64, 0, k));
        let ruin = p.ended.is_some();
        let area = (p.built_ha * 1e4).max(400.0);
        let radius = (area / std::f64::consts::PI).sqrt();
        let people = if ruin {
            fmath::powf64(area / 1e4 / HECTARES, 1.5)
        } else {
            p.people
        };
        let town = p.level > LEVEL_FIRST_FARMERS && people >= TOWN_PEOPLE;
        let ground = KeyHash::new(NoiseKey::new(seed, SALT_GROUND));

        // main street, ways to other places, ways to the fields
        let (sin, cos) = fmath::sin_cos64(f64::from(p.yaw_deg).to_radians());
        let along = DVec2::new(cos, sin);
        let mut to = vec![along, -along];
        let free = |to: &[DVec2], d: DVec2| to.iter().all(|t| t.dot(d) < 0.78);
        for d in links {
            if to.len() < 6 && free(&to, *d) {
                to.push(*d);
            }
        }
        let want = 3 + (u(0) * 3.0) as usize;
        for k in 0..12 {
            if to.len() >= want {
                break;
            }
            let d = turned(along, std::f64::consts::TAU * u(1 + k));
            if free(&to, d) {
                to.push(d);
            }
        }
        let reach = reach_m(0.0, g.land.side, h.grid.region.px);
        let length = (0.6 * reach).max(1.3 * radius).min(3000.0);
        let step = (radius / 6.0).clamp(8.0, 40.0);
        let paths: Vec<(Vec<DVec2>, f32)> = to
            .iter()
            .enumerate()
            .map(|(k, d)| {
                let width = if k < 2 {
                    3.0
                } else {
                    2.0 + 0.8 * u(20 + k as u32)
                };
                let line = path(&g, p.pos, *d, length, step, 6.0 * u(30 + k as u32));
                (line, width as f32)
            })
            .collect();

        let outline = Outline::new(&g, p.pos, area, &paths, &ground);
        let square = if town {
            0.5 * (10.0 * people).min(0.03 * area).sqrt()
        } else {
            0.0
        };
        let mut t = Self {
            pos: p.pos,
            ruin,
            old: p.ended.is_some_and(|e| h.year - e > OLD_RUIN),
            town,
            outline,
            paths,
            lanes: Vec::new(),
            houses: Vec::new(),
            square,
            along,
            ground,
        };
        t.build(&g, people, p.level, i, seed);
        t
    }

    /// Lanes between the streets, and the houses along both.
    fn build(&mut self, g: &Ground, people: f64, level: u8, i: usize, seed: u64) {
        let want = ((people / PEOPLE_PER_HOUSE).round().max(1.0) as usize).min(MOST_HOUSES);
        let u = |a: usize, k: u32| f64::from(hash_unit(seed, SALT_HOUSE, i as i64, a as i64, k));
        let mut free = Free::new(&self.outline);
        for (line, width) in &self.paths {
            free.take_line(line, f64::from(*width) * 0.5 + 1.0);
        }
        let mut streets: Vec<Vec<DVec2>> = self.paths.iter().map(|p| p.0.clone()).collect();

        // a village has a few lanes, a town many
        let every = if self.town { 34.0 } else { 55.0 };
        let mut n = 0;
        for (line, _) in &self.paths {
            let mut walked = 0.5 * every;
            for ab in line.windows(2) {
                if self.outline.distance(ab[0]) > -12.0 {
                    break;
                }
                walked += ab[0].distance(ab[1]);
                if walked < every || want < 25 {
                    continue;
                }
                walked = 0.0;
                n += 1;
                let side = if n % 2 == 0 { 1.0 } else { -1.0 };
                let d = (ab[1] - ab[0]).normalize_or(self.along);
                let mut d = turned(d, side * (1.57 + 0.3 * (u(n, 90) - 0.5)));
                let mut lane = vec![ab[1]];
                let mut q = ab[1];
                for k in 0..60 {
                    d = turned(d, 0.16 * (u(n, 100 + k) - 0.5));
                    q += d * 9.0;
                    let ahead = q + d * 9.0;
                    let taken = k > 0 && free.cell(ahead).is_none_or(|c| free.used[c]);
                    if self.outline.distance(q) > -5.0 || g.water(q) || g.stream(q, BANK_M) || taken
                    {
                        break;
                    }
                    lane.push(q);
                }
                if lane.len() > 2 {
                    free.take_line(&lane, 2.0);
                    streets.push(lane.clone());
                    self.lanes.push(lane);
                }
            }
        }
        if self.square > 0.0 {
            let place = House::ground(self.pos, [self.square as f32; 2], self.along);
            free.take(&place, 1.0);
        }

        // places for a house along both sides of each street, the nearest to the middle first
        let mut sites: Vec<(f32, usize, DVec2, DVec2)> = Vec::new();
        for line in &streets {
            let mut walked = 0.0;
            for ab in line.windows(2) {
                let l = ab[0].distance(ab[1]);
                let d = (ab[1] - ab[0]) / l.max(1e-6);
                while walked < l {
                    let q = ab[0] + d * walked;
                    let (cost, _) = self.outline.at(q);
                    if cost > 0.0 {
                        break;
                    }
                    let k = sites.len();
                    for side in [1.0, -1.0] {
                        let across = DVec2::new(-d.y, d.x) * side;
                        // villages have wide gaps
                        let set_back = if self.town { 1.5 } else { 7.0 };
                        let away = 7.0 + set_back * u(k, 200 + (side > 0.0) as u32);
                        sites.push((cost, sites.len(), q + across * away, d));
                    }
                    walked += if self.town { 4.0 } else { 6.0 };
                }
                walked -= l;
            }
        }
        sites.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        // then any free ground: the yards behind
        let (min, max) = self.outline.reach();
        let mut behind: Vec<(f32, usize, DVec2, DVec2)> = (0..24 * want)
            .filter_map(|k| {
                let q = min + (max - min) * DVec2::new(u(k, 300), u(k, 301));
                let (cost, _) = self.outline.at(q);
                let d = turned(self.along, if u(k, 302) < 0.5 { 0.0 } else { 1.57 });
                (cost < 0.0).then_some((cost, usize::MAX / 2 + k, q, d))
            })
            .collect();
        // the middle is full, the edge has gardens
        behind.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, k, at, d) in sites.into_iter().chain(behind) {
            if self.houses.len() >= want {
                break;
            }
            if self.outline.distance(at) > -4.0 {
                continue;
            }
            let kind = u(k, 210);
            let kind = if level <= LEVEL_FIRST_FARMERS && kind < 0.15 {
                Kind::Large
            } else if level <= LEVEL_FIRST_FARMERS {
                Kind::Small
            } else {
                Kind::Normal
            };
            let [mut long, mut wide] = kind.size();
            let size = 0.85 + 0.35 * u(k, 211);
            (long, wide) = (long * size, wide * size);
            // one in three stands with the gable to the street
            let gable = long < 15.0 && u(k, 212) < 0.33;
            let turn = 0.28 * (u(k, 213) - 0.5) + if gable { 1.571 } else { 0.0 };
            let along = turned(d, turn);
            let roof = u(k, 214);
            let color = if level >= LEVEL_IRON && self.town && roof < 0.55 {
                TILE
            } else if roof < 0.75 {
                STRAW
            } else {
                WOOD
            };
            let light = 0.94 + 0.12 * u(k, 215) as f32;
            let house = House {
                at,
                half: [0.5 * long as f32, 0.5 * wide as f32],
                along: [along.x as f32, along.y as f32],
                color: rgb(color).map(|v| v * light),
                kind,
                scale: size as f32,
            };
            let gap = if self.town {
                0.8
            } else {
                1.5 + 4.0 * u(k, 216)
            };
            let dry = [
                (1.0, 1.0),
                (1.0, -1.0),
                (-1.0, 1.0),
                (-1.0, -1.0),
                (0.5, 0.0),
                (-0.5, 0.0),
                (0.0, 0.0),
            ]
            .iter()
            .all(|(a, b)| {
                let across = DVec2::new(-along.y, along.x);
                let q = at + along * (0.5 * long * a) + across * (0.5 * wide * b);
                !g.water(q) && !g.stream(q, BANK_M)
            });
            if dry && free.is_free(&house, gap) {
                free.take(&house, gap);
                self.houses.push(house);
            }
        }
    }

    pub fn bytes(&self) -> u64 {
        let points: usize = self.paths.iter().map(|p| p.0.len()).sum::<usize>()
            + self.lanes.iter().map(Vec::len).sum::<usize>();
        let all = size_of::<Self>()
            + self.outline.v.len() * 4
            + points * size_of::<DVec2>()
            + self.houses.len() * size_of::<House>();
        all as u64
    }

    /// The share of built ground at `p` on pixels of `px` m.
    fn share(&self, p: DVec2, px: f64) -> f32 {
        let soft = px.max(4.0);
        let real = (0.5 - self.outline.distance(p) / soft).clamp(0.0, 1.0);
        let least = px * if self.town { TOWN_PX } else { VILLAGE_PX };
        // the spot counts only where the real outline is smaller than it
        let spot = if self.outline.cell * 4.0 < px {
            ((least - p.distance(self.pos)) / px + 0.5).clamp(0.0, 1.0)
        } else {
            0.0
        };
        real.max(spot) as f32
    }

    fn reach(&self, px: f64) -> (DVec2, DVec2) {
        let (min, max) = self.outline.reach();
        let spot = 2.5 * px;
        (min.min(self.pos - spot), max.max(self.pos + spot))
    }

    /// Adds the built ground to a mask on `r`; the largest value wins.
    pub fn cover(&self, r: Region, out: &mut [f32]) {
        let (min, max) = self.reach(r.px);
        let (xs, ys) = pixels_in(r, min, max);
        for y in ys {
            for x in xs.clone() {
                let p = r.pixel_center(i64::from(x), i64::from(y));
                let o = &mut out[y as usize * r.w as usize + x as usize];
                *o = o.max(self.share(p, r.px));
            }
        }
    }

    pub fn paint_paths(&self, c: &mut Canvas) {
        if c.region.px > PATH_PX {
            return;
        }
        for (line, width) in &self.paths {
            let n = line.len() as f32;
            c.line(line, f64::from(*width), rgb(PATH), |k| {
                (1.8 * (1.0 - k as f32 / n)).min(0.85)
            });
        }
    }

    /// Where a path meets a stream it lies on top of the water.
    pub fn paint_bridges(&self, c: &mut Canvas, water: &WaterView) {
        if c.region.px > HOUSE_PX {
            return;
        }
        for (line, width) in &self.paths {
            let n = line.len() as f32;
            c.line_where(
                line,
                f64::from(*width) + 1.0,
                rgb(BRIDGE),
                |k| (1.8 * (1.0 - k as f32 / n)).min(1.0),
                |x, y| match water.at(x, y) {
                    Water::Stream(v) => v,
                    _ => 0.0,
                },
            );
        }
    }

    pub fn paint(&self, c: &mut Canvas) {
        let px = c.region.px;
        let (min, max) = self.reach(px);
        if self.ruin {
            self.paint_ruin(c);
            return;
        }
        let far = up(px, 25.0, 120.0) as f32;
        // from 4 m pixels up a place is one spot
        let spot = (up(px, 2.5, 4.0) * (1.0 - up(px, 40.0, 120.0))) as f32;
        let earth = mix(rgb(EARTH), rgb(ROOFS), 0.8 * spot);
        let earth = mix(earth, rgb(FAR_PLACE), far);
        let grain = Freq::from_period_m(23.0).unwrap_or(Freq(1));
        // on pixels that are too large for houses, roofs and yards are a texture
        let texture = (up(px, 0.8 * HOUSE_PX, HOUSE_PX) * (1.0 - up(px, 14.0, 30.0))) as f32;
        c.each(min, max, |p, o| {
            let t = self.share(p, px);
            if spot > 0.0 && t < 1.0 {
                let d = self.outline.distance(p) / px;
                let rim = (1.6 - (d - 0.6).abs()).clamp(0.0, 1.0) as f32;
                *o = mix(*o, rgb(RIM), 0.6 * spot * rim);
            }
            if t <= 0.0 {
                return;
            }
            let mut color = earth;
            if px < 30.0 {
                let v = simplex2_h(&self.ground, &lattice2(wpos(p), grain)).v;
                color = color.map(|e| e * (1.0 + 0.05 * v * (1.0 - far)));
                color = mix(color, rgb(WOOD), texture * (0.35 + 0.5 * v).clamp(0.0, 0.8));
            }
            // the ground of a village is part grass, the middle of a town is bare
            let full = if self.town || px > 30.0 { 0.95 } else { 0.8 };
            *o = mix(*o, color, t * full);
        });
        if self.square > 0.0 && px < 0.5 * self.square {
            let (a, s) = (self.along, self.square);
            c.fill(self.pos, 1.5 * s, rgb(SQUARE), |p| {
                let d = p - self.pos;
                let edge = d.dot(a).abs().max(d.dot(DVec2::new(-a.y, a.x)).abs());
                ((s - edge) / px.max(1.0) + 0.5) as f32
            });
        }
        if px <= PATH_PX {
            for lane in &self.lanes {
                c.line(lane, 2.2, rgb(PATH), |_| 0.7);
            }
            for (line, width) in &self.paths {
                let inside = line
                    .iter()
                    .take_while(|p| self.outline.distance(**p) < 0.0)
                    .count();
                let line = &line[..(inside + 1).min(line.len())];
                c.line(line, f64::from(*width) + 0.6, rgb(PATH), |_| 0.8);
            }
        }
        if self.town && px <= 20.0 {
            let wall = rgb(WALL);
            c.each(min, max, |p, o| {
                let d = self.outline.distance(p).abs();
                let t = super::paint::line_share(d, 3.0, px);
                if t > 0.0 {
                    *o = mix(*o, wall, t);
                }
            });
        }
        if px <= HOUSE_PX {
            for h in &self.houses {
                h.paint_shadow(c);
            }
            for h in &self.houses {
                h.paint(c);
            }
        }
    }

    /// Low outlines under the grass.
    fn paint_ruin(&self, c: &mut Canvas) {
        let px = c.region.px;
        if px > PATH_PX {
            return;
        }
        let (min, max) = self.reach(px);
        c.each(min, max, |p, o| {
            // richer grass than around, so that a person finds the place on bright ground
            let d = self.outline.distance(p);
            let grass = (0.5 - d / px.max(12.0)).clamp(0.0, 1.0) as f32;
            *o = mix(*o, rgb(RUIN), grass * if self.old { 0.3 } else { 0.42 });
            let t = super::paint::line_share(d.abs(), 5.0, px);
            *o = o.map(|v| (v * (1.0 + 0.06 * t)).min(1.0));
        });
        if self.old || px > HOUSE_PX {
            return;
        }
        for h in &self.houses {
            let reach = DVec2::splat(f64::from(h.half[0]) + 3.0 + px);
            c.each(h.at - reach, h.at + reach, |p, o| {
                let [u, v] = h.inside(p);
                let edge = u.min(v).abs();
                let on = u > -1.5 && v > -1.5;
                if on {
                    let t = super::paint::line_share(edge, 1.6, px);
                    *o = o.map(|v| (v * (1.0 + 0.06 * t)).min(1.0));
                }
            });
        }
    }
}

impl House {
    /// How far inside the two pairs of walls `p` is (m), below 0 outside.
    fn inside(&self, p: DVec2) -> [f64; 2] {
        let d = p - self.at;
        let a = DVec2::new(self.along[0].into(), self.along[1].into());
        [
            f64::from(self.half[0]) - d.dot(a).abs(),
            f64::from(self.half[1]) - d.dot(DVec2::new(-a.y, a.x)).abs(),
        ]
    }

    fn share(&self, p: DVec2, px: f64) -> f32 {
        let [u, v] = self.inside(p);
        let part = |d: f64| (d / px + 0.5).clamp(0.0, 1.0);
        (part(u) * part(v)) as f32
    }

    fn paint_shadow(&self, c: &mut Canvas) {
        let px = c.region.px;
        if px > 2.5 {
            return;
        }
        // the light comes from the north-west
        let away = DVec2::new(1.4, -1.4);
        let reach = DVec2::splat(f64::from(self.half[0] + self.half[1]) + px);
        let at = self.at + away;
        c.each(at - reach, at + reach, |p, o| {
            let t = self.share(p - away, px);
            *o = o.map(|v| v * (1.0 - 0.35 * t));
        });
    }

    fn paint(&self, c: &mut Canvas) {
        let px = c.region.px;
        let a = DVec2::new(self.along[0].into(), self.along[1].into());
        let across = DVec2::new(-a.y, a.x);
        // the roof side to the light is lighter
        let sun = across.dot(DVec2::new(-0.707, 0.707));
        let reach = f64::from(self.half[0] + self.half[1]);
        let at = self.at;
        let reach = DVec2::splat(reach + px);
        c.each(at - reach, at + reach, |p, o| {
            let t = self.share(p, px);
            if t > 0.0 {
                let side = ((p - at).dot(across) / px.max(0.6)).clamp(-1.0, 1.0);
                let light = 1.0 + 0.14 * (side * sun) as f32;
                *o = mix(*o, self.color.map(|v| v * light), t);
            }
        });
    }
}
