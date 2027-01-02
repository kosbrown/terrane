//! One place: its paths and its true outline. Its picture is in [`super::place`].
//!
//! The outline is not a circle: the ground is taken by rising walking cost from the middle until
//! the hectares are full. So a place follows its street, the bank of a river and level ground.

use super::super::model::{History, LEVEL_FIRST_FARMERS, Place};
use super::paint::pixels_in;
use super::place::{Look, Seed};
use crate::geology::rocks::wpos;
use crate::land::{Land, reach_m};
use crate::look::LandWater;
use glam::DVec2;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use terrane_core::noise::simplex::simplex2_h;
use terrane_core::noise::value::{Freq, KeyHash, NoiseKey, lattice2};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::{hash, hash_unit};
use terrane_core::region::Region;

const SALT_TOWN: u32 = 0x544F_0001;
const SALT_GROUND: u32 = 0x544F_0003;
const SALT_LOOK: u32 = 0x544F_0004;

/// A town has a square and a wall from this many people on.
const TOWN_PEOPLE: f64 = 1000.0;
/// A place is drawn with its real outline, at least with this radius in pixels.
const VILLAGE_PX: f64 = 0.8;
const TOWN_PX: f64 = 1.5;
/// Bridges are drawn up to this pixel size (m).
pub const BRIDGE_PX: f64 = 12.0;
/// Built hectares = this times people^(2/3).
const HECTARES: f64 = 0.134;
/// A ruin of this age (years) has only its outline.
const OLD_RUIN: f32 = 100.0;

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
    /// Has a wall and a square.
    town: bool,
    /// The true built ground, for Buildings and Fields.
    outline: Outline,
    /// The picture on the map, larger than the true place.
    pub look: Look,
}

/// The places that each place trades with on land, the strongest trade first.
pub fn partners(h: &History) -> Vec<Vec<DVec2>> {
    let mut all: Vec<Vec<(f32, u32, DVec2)>> = vec![Vec::new(); h.places.len()];
    for l in h.links.iter().filter(|l| !l.by_boat) {
        let (a, b) = (l.a as usize, l.b as usize);
        let (Some(pa), Some(pb)) = (h.places.get(a), h.places.get(b)) else {
            continue;
        };
        if pa.pos != pb.pos {
            all[a].push((l.trade, l.b, pb.pos));
            all[b].push((l.trade, l.a, pa.pos));
        }
    }
    all.into_iter()
        .map(|mut v| {
            v.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            v.into_iter().map(|(_, _, p)| p).collect()
        })
        .collect()
}

/// Built ground (m2) and people; for a ruin the people that its built ground had.
fn area_and_people(p: &Place) -> (f64, f64) {
    let area = (p.built_ha * 1e4).max(400.0);
    let people = if p.ended.is_some() {
        fmath::powf64(area / 1e4 / HECTARES, 1.5)
    } else {
        p.people
    };
    (area, people)
}

/// The size of each picture against its rule: 1, or less where two places are near each other. No
/// picture is smaller than the true place.
pub fn sizes(h: &History) -> Vec<f64> {
    /// Part of the way between two places that their pictures can fill.
    const FULL: f64 = 0.92;
    let all: Vec<(DVec2, f64, f64)> = (h.places.iter())
        .map(|p| {
            let (area, people) = area_and_people(p);
            let real = (area / std::f64::consts::PI).sqrt();
            (p.pos, Seed::radius(people, real), real)
        })
        .collect();
    let widest = all.iter().map(|a| a.1).fold(0.0, f64::max);
    // a ruin lies below the living places and takes no room from them
    let mut order: Vec<usize> = (0..all.len())
        .filter(|i| h.places[*i].ended.is_none())
        .collect();
    order.sort_by(|a, b| all[*a].0.x.total_cmp(&all[*b].0.x).then(a.cmp(b)));
    let mut out = vec![1.0f64; all.len()];
    for (k, i) in order.iter().enumerate() {
        let (p, r, _) = all[*i];
        for j in &order[k + 1..] {
            let (q, s, _) = all[*j];
            if q.x - p.x > (r + widest) / FULL {
                break;
            }
            let fit = FULL * p.distance(q) / (r + s);
            if fit < 1.0 {
                out[*i] = out[*i].min(fit);
                out[*j] = out[*j].min(fit);
            }
        }
    }
    for (size, (_, r, real)) in out.iter_mut().zip(&all) {
        *size = size.max(real / r).max(0.25);
    }
    out
}

pub(super) fn turned(d: DVec2, angle: f64) -> DVec2 {
    let (s, c) = fmath::sin_cos64(angle);
    DVec2::new(c * d.x - s * d.y, s * d.x + c * d.y)
}

/// The seed of a place with this look. Look 0 has the seed of the node.
fn seed_of(seed: u64, look: u32) -> u64 {
    if look == 0 {
        return seed;
    }
    let part = |k: u32| u64::from(hash(seed, SALT_LOOK, look.into(), 0, k));
    (part(0) << 32) | part(1)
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

    /// The first corner of the world and its sides.
    pub(super) fn world(&self) -> (DVec2, DVec2) {
        let r = &self.land.region;
        let side = DVec2::new(f64::from(r.w), f64::from(r.h)) * r.px;
        (r.origin, side)
    }

    /// The size of a cell of the grid (m).
    pub(super) fn cell(&self) -> f64 {
        self.land.px
    }

    pub(super) fn height(&self, p: DVec2) -> f64 {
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

    /// Sea or lake, without the shore.
    pub(super) fn deep(&self, p: DVec2) -> bool {
        self.land.cell_of(p).is_none_or(|i| !self.land.land[i])
    }

    /// Sea, lake or a narrow shore, or outside the world.
    pub(super) fn water(&self, p: DVec2) -> bool {
        self.land.cell_of(p).is_none() || self.water.open(p).0 > 0.4
    }

    /// A stream or its bank of `bank` m. A water wire has its own shape, finer than the grid, so
    /// then the full cell counts.
    pub(super) fn stream(&self, p: DVec2, bank: f64) -> bool {
        let wire = self.land.given.water;
        (wire && self.land.cell_of(p).is_some_and(|i| self.land.stream[i]))
            || self.water.stream_within(p, bank)
    }
}

/// A walk of `length` m from `from` in the direction `to`: around water and steep ground.
pub(super) fn path(
    g: &Ground,
    from: DVec2,
    to: DVec2,
    length: f64,
    step: f64,
    bend: f64,
) -> Vec<DVec2> {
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

impl Town {
    /// `size` is the size of the picture against its rule, see [`sizes`].
    pub fn new(h: &History, i: usize, links: &[DVec2], size: f64, g: Ground, seed: u64) -> Self {
        let p = &h.places[i];
        let seed = seed_of(seed, p.look);
        let turn = p.turn_deg.to_radians();
        // the founding order names a place: it stays the same in later years
        let u = |k: u32| f64::from(hash_unit(seed, SALT_TOWN, i as i64, 0, k));
        let ruin = p.ended.is_some();
        let (area, people) = area_and_people(p);
        let radius = (area / std::f64::consts::PI).sqrt();
        let town = p.level > LEVEL_FIRST_FARMERS && people >= TOWN_PEOPLE;
        let ground = KeyHash::new(NoiseKey::new(seed, SALT_GROUND));

        // main street, ways to other places, ways to the fields
        let (sin, cos) = fmath::sin_cos64(f64::from(p.yaw_deg).to_radians());
        let level = DVec2::new(cos, sin);
        let along = if turn == 0.0 {
            level
        } else {
            turned(level, turn)
        };
        let mut to = vec![along, -along];
        let free = |to: &[DVec2], d: DVec2| to.iter().all(|t| t.dot(d) < 0.78);
        for q in links {
            let d = (*q - p.pos).normalize_or(along);
            if to.len() < 6 && free(&to, d) {
                to.push(d);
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
        let look = Look::new(
            Seed {
                pos: p.pos,
                people,
                level: p.level,
                ruin,
                old: p.ended.is_some_and(|e| h.year - e > OLD_RUIN),
                walled: town,
                along: level,
                turn,
                true_radius: radius,
                size,
                field_reach: length,
                index: i,
                seed,
            },
            links,
            &g,
        );
        Self {
            pos: p.pos,
            ruin,
            town,
            outline,
            look,
        }
    }

    pub fn bytes(&self) -> u64 {
        (size_of::<Self>() + self.outline.v.len() * 4) as u64 + self.look.bytes()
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
}
