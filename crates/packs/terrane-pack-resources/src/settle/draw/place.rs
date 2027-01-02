//! The look of one place on the map: a sign that a person can read, larger than the true place.
//!
//! | Place | Picture |
//! |---|---|
//! | camp | tents around a fire |
//! | hamlet | some houses along a path |
//! | village | rows of houses along the streets, gardens, a church |
//! | town | blocks with narrow streets, a square, a church on green ground, a wall with gates |
//! | city | as a town, and a keep with its own wall |
//!
//! **Size.** The radius on the map is about [`RADIUS_M`] times people^[`GROWTH`], so a large place
//! is less enlarged than a small one. Houses and blocks have one size on the map for all places.
//! Growth adds houses and blocks at the outside, so a place keeps its shape from year to year.
//! Where neighbours are too near, both get smaller.
//!
//! The outputs Buildings and Fields use the true outline ([`super::town`]) and not this picture.

use super::super::model::LEVEL_GATHERERS;
use super::paint::{Canvas, Paint, lay};
use super::route;
use super::shape::{self, Poly, left};
use super::town::{BRIDGE_PX, Ground, path, turned};
use super::{BRIDGE, CUT_FOREST, FAR_PLACE, PATH};
use crate::land::up;
use crate::look::{Rgb, Water, WaterView, mix, rgb};
use glam::DVec2;
use std::f64::consts::{PI, TAU};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;
use terrane_core::region::Region;

const SALT: u32 = 0x504C_0001;

pub const RADIUS_M: f64 = 75.0;
pub const GROWTH: f64 = 0.22;
/// Mean distance between the middles of two blocks (m on the map).
const BLOCK_M: f64 = 165.0;
/// Most blocks and most houses of the picture of one place.
const MOST_BLOCKS: usize = 110;
const MOST_ROWS: usize = 260;
const PEOPLE_PER_HOUSE: f64 = 5.0;
/// From this many people on a village has a church, a city a keep.
const CHURCH_PEOPLE: f64 = 150.0;
const CITY_PEOPLE: f64 = 5000.0;
/// No bridge over a river that is wider (m).
const WIDE_RIVER_M: f64 = 130.0;
/// Free ground between a house and a stream (m).
const BANK_M: f64 = 6.0;

const EARTH: [u8; 3] = [214, 200, 166];
const ROAD: [u8; 3] = [236, 226, 198];
const SQUARE: [u8; 3] = [238, 229, 204];
const GREEN: [u8; 3] = [150, 158, 104];
const GARDEN: [u8; 3] = [186, 184, 132];
const TREE: [u8; 3] = [98, 116, 70];
const ROOF: [[u8; 3]; 3] = [[150, 98, 72], [166, 112, 82], [134, 88, 68]];
const STRAW: [u8; 3] = [176, 146, 98];
const CHURCH: [u8; 3] = [92, 84, 92];
const WALL: [u8; 3] = [66, 58, 54];
const TENT: [u8; 3] = [188, 158, 116];
const FIRE: [u8; 3] = [96, 78, 66];
const RIM: [u8; 3] = [240, 232, 208];
/// The sign of a place on large pixels.
pub const ROOFS: [u8; 3] = [146, 72, 50];
/// The roofs of a village on pixels of 6 m and more.
const DARK_ROOFS: [u8; 3] = [128, 54, 36];
/// The thin line around a village.
const EDGE: [u8; 3] = [104, 82, 58];
pub const RUIN: [u8; 3] = [150, 154, 108];
const STONE: [u8; 3] = [206, 200, 184];

/// Houses are seen up to about this pixel size (m); then the place is one sign.
const DETAIL_PX: f64 = 40.0;
/// Partners of a place that can have a street.
const MOST_LINKS: usize = 10;
/// Points of a street are so far apart.
const STREET_STEP_M: f64 = 26.0;
/// The direction of a street is measured here.
const OUT_M: f64 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    House,
    Church,
    Tree,
    Tent,
    Tower,
    Gate,
}

/// A convex shape; its corners are `corners[from..from + n]`.
#[derive(Clone, Copy, Debug)]
struct Shape {
    from: u32,
    n: u8,
    kind: Kind,
    /// Direction of the roof line.
    along: [f32; 2],
    color: Rgb,
}

/// What a place is made from.
#[derive(Clone, Copy, Debug)]
pub struct Seed {
    pub pos: DVec2,
    pub people: f64,
    pub level: u8,
    pub ruin: bool,
    pub old: bool,
    pub walled: bool,
    /// Direction of the main street before the turn.
    pub along: DVec2,
    /// How far the user turned the place (radians).
    pub turn: f64,
    /// Radius of the true outline (m).
    pub true_radius: f64,
    /// The size against the rule, below 1 where neighbours are near.
    pub size: f64,
    /// How far the paths to the fields go (m).
    pub field_reach: f64,
    pub index: usize,
    pub seed: u64,
}

impl Seed {
    /// The radius on the map without a look at the neighbours.
    pub fn radius(people: f64, true_radius: f64) -> f64 {
        (RADIUS_M * fmath::powf64(people.max(1.0), GROWTH)).max(true_radius)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Look {
    pos: DVec2,
    radius: f64,
    /// No part of the picture is farther from the middle (m), without the edge of the sign.
    far: f64,
    ruin: bool,
    old: bool,
    /// The size of the drawing: 1 = as the rule.
    size: f64,
    /// Lines from the middle to the outside and the width (m); the first `n` points are inside.
    streets: Vec<(Vec<DVec2>, f32, u32)>,
    /// Parts of streets over a river that the plan knows, and the width (m). A build can have
    /// a lake that the ground of the plan does not have; no bridge goes over it.
    bridges: Vec<(Vec<DVec2>, f32)>,
    /// Middle, half sides and direction of the ground of a house; true = with a garden.
    yards: Vec<(DVec2, [f32; 2], [f32; 2], bool)>,
    greens: Vec<Poly>,
    square: Poly,
    /// Closed lines, empty = none.
    wall: Vec<DVec2>,
    keep: Vec<DVec2>,
    corners: Vec<[f32; 2]>,
    shapes: Vec<Shape>,
    /// Number of shapes that are houses or tents.
    pub houses: usize,
}

/// Random numbers for one part of a place, in a fixed order.
struct Dice {
    seed: u64,
    place: i64,
    part: i64,
    n: u32,
}

impl Dice {
    fn next(&mut self) -> f64 {
        self.n += 1;
        f64::from(hash_unit(self.seed, SALT, self.place, self.part, self.n))
    }

    fn range(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.next()
    }

    fn turn(&mut self) -> DVec2 {
        turned(DVec2::X, TAU * self.next())
    }
}

/// The plan while it grows.
struct Builder<'a> {
    s: Seed,
    g: &'a Ground<'a>,
    look: Look,
    /// Metres on the map for one metre of the plan.
    unit: f64,
}

impl Look {
    pub fn new(s: Seed, links: &[DVec2], g: &Ground) -> Self {
        let radius = Seed::radius(s.people, s.true_radius) * s.size;
        let mut b = Builder {
            s,
            g,
            look: Look {
                pos: s.pos,
                radius,
                ruin: s.ruin,
                old: s.old,
                size: s.size,
                ..Look::default()
            },
            unit: s.size,
        };
        if s.level <= LEVEL_GATHERERS {
            b.camp();
        } else {
            b.streets(links);
            if !(s.walled && b.town()) {
                b.village();
            }
        }
        b.bridges();
        let mut look = b.look;
        let (min, max) = look.reach();
        let ways = look.streets.iter().flat_map(|s| s.0.iter());
        look.far = ways
            .map(|p| p.length())
            .fold(min.distance(s.pos).max(max.distance(s.pos)), f64::max)
            .max(radius)
            + 60.0;
        look
    }

    pub fn bytes(&self) -> u64 {
        let points = self.streets.iter().map(|s| s.0.len()).sum::<usize>()
            + self.bridges.iter().map(|s| s.0.len()).sum::<usize>()
            + self.greens.iter().map(Vec::len).sum::<usize>()
            + self.square.len()
            + self.wall.len()
            + self.keep.len();
        let all = points * size_of::<DVec2>()
            + self.yards.len() * size_of::<(DVec2, [f32; 2], [f32; 2], bool)>()
            + self.corners.len() * 8
            + self.shapes.len() * size_of::<Shape>();
        all as u64
    }

    /// The middles of the houses, for the tests.
    pub fn house_middles(&self) -> impl Iterator<Item = DVec2> {
        (self.shapes.iter())
            .filter(|s| matches!(s.kind, Kind::House | Kind::Tent))
            .map(|s| self.pos + shape::middle(&self.poly(s)))
    }

    /// The streets on the map, for the tests.
    pub fn street_lines(&self) -> Vec<Vec<DVec2>> {
        self.streets.iter().map(|s| self.at_world(&s.0)).collect()
    }

    fn poly(&self, s: &Shape) -> Poly {
        let from = s.from as usize;
        self.corners[from..from + usize::from(s.n)]
            .iter()
            .map(|c| DVec2::new(c[0].into(), c[1].into()))
            .collect()
    }

    fn add(&mut self, p: &[DVec2], kind: Kind, along: DVec2, color: Rgb) {
        if p.len() < 3 {
            return;
        }
        let n = p.len().min(16);
        let from = self.corners.len() as u32;
        self.corners
            .extend(p[..n].iter().map(|q| [q.x as f32, q.y as f32]));
        self.shapes.push(Shape {
            from,
            n: n as u8,
            kind,
            along: [along.x as f32, along.y as f32],
            color,
        });
    }

    fn add_round(&mut self, at: DVec2, radius: f64, kind: Kind, color: Rgb) {
        let ring: Poly = (0..8)
            .map(|k| at + turned(DVec2::X, TAU * f64::from(k) / 8.0) * radius)
            .collect();
        self.add(&ring, kind, DVec2::X, color);
    }
}

impl Builder<'_> {
    /// `v` of the place as it is without a turn, after the turn.
    fn spin(&self, v: DVec2) -> DVec2 {
        if self.s.turn == 0.0 {
            v
        } else {
            turned(v, self.s.turn)
        }
    }

    fn dice(&self, part: i64) -> Dice {
        Dice {
            seed: self.s.seed,
            place: self.s.index as i64,
            part,
            n: 0,
        }
    }

    fn wet(&self, q: DVec2, bank: f64) -> bool {
        let p = self.s.pos + q;
        self.g.water(p) || self.g.stream(p, bank)
    }

    /// Corners, middles of the sides and the middle are on dry ground.
    fn dry(&self, p: &[DVec2]) -> bool {
        !self.wet(shape::middle(p), BANK_M)
            && p.iter().enumerate().all(|(k, a)| {
                let half = (*a + p[(k + 1) % p.len()]) * 0.5;
                !self.wet(*a, BANK_M) && !self.wet(half, BANK_M)
            })
    }

    /// Height above the middle of the place (m).
    fn above(&self, q: DVec2) -> f64 {
        self.g.height(self.s.pos + q) - self.g.height(self.s.pos)
    }

    /// Streets to the links first, then to the largest gaps between them.
    fn streets(&mut self, links: &[DVec2]) {
        let s = self.s;
        let mut dice = self.dice(-1);
        let extra = dice.next();
        let want = if s.walled {
            if s.people >= CITY_PEOPLE { 5 } else { 4 }
        } else if s.people < CHURCH_PEOPLE {
            1 + usize::from(extra > 0.35) + usize::from(extra > 0.85)
        } else {
            2 + (2.6 * extra) as usize + usize::from(s.people > 500.0)
        };
        let most = if s.walled { 7 } else { 5 };
        let radius = self.look.radius;
        // the roads to the partners; one that begins as another one is the same street
        let ways = route::ways(self.g, s.pos, &links[..links.len().min(MOST_LINKS)], radius);
        let mut to: Vec<DVec2> = Vec::new();
        let mut roads: Vec<Vec<DVec2>> = Vec::new();
        for (k, q) in links.iter().take(MOST_LINKS).enumerate() {
            let way = ways.as_ref().map_or(&[][..], |w| &w[k]);
            let way = route::stepped(way, STREET_STEP_M, f64::MAX);
            // where the road leaves a place of the usual size; not the size of this place, so that
            // a place that grows keeps its streets
            let out = way.iter().find(|p| p.distance(s.pos) > OUT_M * s.size);
            let aim = out.unwrap_or(q);
            let d = (*aim - s.pos).normalize_or(s.along);
            if to.len() < most && to.iter().all(|t| t.dot(d) < 0.82) {
                to.push(d);
                // a road can cross narrow water, but a street ends at the shore; if that is near,
                // a street around the water in this direction is better
                let dry = self.dry_points(&way);
                let long = dry as f64 * STREET_STEP_M > OUT_M * s.size;
                roads.push(if long {
                    way[..dry].to_vec()
                } else {
                    Vec::new()
                });
            }
        }
        if to.is_empty() {
            to.push(s.along);
        }
        while to.len() < want {
            // the direction that is farthest from all streets
            let (mut best, mut far) = (s.along, f64::MAX);
            for k in 0..32 {
                let d = turned(s.along, TAU * f64::from(k) / 32.0);
                let near = to.iter().map(|t| t.dot(d)).fold(-1.0, f64::max) + 0.12 * dice.next();
                if near < far {
                    (best, far) = (d, near);
                }
            }
            to.push(turned(best, dice.range(-0.25, 0.25)));
        }
        let length = (1.7 * radius).max(s.field_reach);
        let width = if s.walled { 10.5 } else { 11.0 } * self.unit;
        let lines: Vec<Vec<DVec2>> = (to.iter().enumerate())
            .map(|(k, d)| {
                let bend = 6.0 * dice.next();
                match roads.get(k).filter(|r| !r.is_empty()) {
                    Some(road) => route::stepped(road, STREET_STEP_M, length),
                    // one step for all sizes, for the same reason
                    None => path(self.g, s.pos, self.spin(*d), length, STREET_STEP_M, bend),
                }
            })
            .collect();
        let lines = if s.turn == 0.0 {
            lines
        } else {
            roads.resize(to.len(), Vec::new());
            let is_road: Vec<bool> = roads.iter().map(|r| !r.is_empty()).collect();
            self.turned_streets(&to, lines, &is_road, length)
        };
        for line in lines {
            let dry = self.dry_points(&line).max(1);
            let line: Vec<DVec2> = line[..dry].iter().map(|p| *p - s.pos).collect();
            let n = line.iter().take_while(|p| p.length() < radius).count();
            self.look
                .streets
                .push((line, width as f32, n.max(1) as u32));
        }
    }

    /// The streets of a place that the user turned. Inside the place they have the plan `lines` of
    /// the directions `to`, turned. Outside, the roads stay where they are, and each one bends to
    /// the nearest street. A road that cannot bend (too far, or over water) goes to the middle.
    fn turned_streets(
        &self,
        to: &[DVec2],
        lines: Vec<Vec<DVec2>>,
        is_road: &[bool],
        length: f64,
    ) -> Vec<Vec<DVec2>> {
        /// A road that would bend more than this (radians) goes to the middle.
        const MOST_BEND: f64 = 1.3;
        let pos = self.s.pos;
        let radius = self.look.radius;
        let angle = |d: DVec2| fmath::atan2_64(d.y, d.x);
        let bend_of = |street: usize, road: usize| {
            let a = angle(self.spin(to[street])) - angle(to[road]);
            a - TAU * (a / TAU).round()
        };
        let joined = route::joined(to, is_road, bend_of);
        let mut out = Vec::with_capacity(lines.len());
        let mut straight: Vec<usize> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            // the same street as before the turn, if it stays dry
            let inside = |l: &[DVec2]| {
                let n = l.iter().take_while(|p| p.distance(pos) < radius).count();
                l[..n.max(1)].to_vec()
            };
            let own = if is_road[k] {
                let spun: Vec<DVec2> = (line.iter()).map(|p| pos + self.spin(*p - pos)).collect();
                let spun = inside(&spun);
                if self.dry_points(&spun) == spun.len() {
                    spun
                } else {
                    let d = self.spin(to[k]);
                    inside(&path(self.g, pos, d, radius, STREET_STEP_M, 0.0))
                }
            } else {
                inside(line)
            };
            let road = joined.iter().find(|j| j.0 == k).map(|j| j.1);
            let bent = road
                .filter(|r| bend_of(k, *r).abs() < MOST_BEND)
                .and_then(|r| self.bent(&own, &lines[r], bend_of(k, r), length));
            match (bent, road) {
                (Some(l), _) => out.push(l),
                (None, Some(r)) => {
                    straight.push(r);
                    // two streets side by side are one
                    if bend_of(k, r).abs() > 0.6 {
                        out.push(self.out_of(&own, self.spin(to[k]), length));
                    }
                }
                (None, None) if is_road[k] => {
                    out.push(self.out_of(&own, self.spin(to[k]), length));
                }
                (None, None) => out.push(line.clone()),
            }
        }
        out.extend(straight.into_iter().map(|r| lines[r].clone()));
        out
    }

    /// The street `own` and a path between the fields after it.
    fn out_of(&self, own: &[DVec2], to: DVec2, length: f64) -> Vec<DVec2> {
        let Some(last) = own.last() else {
            return Vec::new();
        };
        let mut line = own.to_vec();
        let more = (length - last.distance(self.s.pos)).max(STREET_STEP_M);
        line.extend(
            path(self.g, *last, to, more, STREET_STEP_M, 0.0)
                .into_iter()
                .skip(1),
        );
        line
    }

    /// The street `own` of the place, a soft bend, and the rest of `road`. `None` when the bend is
    /// not dry, or the road ends before it.
    fn bent(&self, own: &[DVec2], road: &[DVec2], bend: f64, length: f64) -> Option<Vec<DVec2>> {
        let pos = self.s.pos;
        let radius = self.look.radius;
        let from = *own.last()?;
        let far = radius * (1.15 + 0.6 * bend.abs()) + STREET_STEP_M;
        let k = road.iter().position(|p| p.distance(pos) > far)?;
        let to = road[k];
        let after = road.get(k + 1).copied().unwrap_or(to + (to - road[k - 1]));
        let l = from.distance(to);
        let out = (from - pos).normalize_or((to - pos).normalize_or(DVec2::X)) * l;
        let on = (after - to).normalize_or(DVec2::X) * l;
        let n = (1.2 * l / STREET_STEP_M).ceil().max(2.0) as usize;
        let curve = (1..n).map(|i| {
            let t = i as f64 / n as f64;
            let (a, b) = (t * t * (3.0 - 2.0 * t), t * (1.0 - t));
            from + (to - from) * a + (out * (1.0 - t) - on * t) * b
        });
        let line: Vec<DVec2> = (own.iter().copied().chain(curve))
            .chain(road[k..].iter().copied())
            .collect();
        let line = route::stepped(&line, STREET_STEP_M, length + 0.5 * bend.abs() * far);
        (self.dry_points(&line) >= line.len().min(own.len() + n)).then_some(line)
    }

    fn bridges(&mut self) {
        let mut out = Vec::new();
        for (line, width, inside) in &self.look.streets {
            let last = *inside as usize + (0.4 * line.len() as f64) as usize;
            let over = |k: usize| self.g.stream(self.s.pos + line[k], 12.0);
            let mut part: Vec<DVec2> = Vec::new();
            for k in 1..line.len().min(last) {
                if over(k - 1) || over(k) {
                    if part.is_empty() {
                        part.push(line[k - 1]);
                    }
                    part.push(line[k]);
                } else if !part.is_empty() {
                    out.push((std::mem::take(&mut part), *width));
                }
            }
            if !part.is_empty() {
                out.push((part, *width));
            }
        }
        // a longer part is a street along a river
        let most = (WIDE_RIVER_M / STREET_STEP_M) as usize + 2;
        out.retain(|b: &(Vec<DVec2>, f32)| b.0.len() <= most);
        self.look.bridges = out;
    }

    /// Points of a way before open water, also before a river that is too wide for a bridge.
    fn dry_points(&self, way: &[DVec2]) -> usize {
        // on a coarse grid each river looks wide
        let coarse = self.g.cell() > 0.5 * WIDE_RIVER_M;
        let mut shore = 0;
        for (k, p) in way.iter().enumerate() {
            if self.g.water(*p) {
                return shore;
            }
            if coarse || !self.g.stream(*p, 0.0) {
                shore = k + 1;
            } else if (k + 1 - shore) as f64 * STREET_STEP_M > WIDE_RIVER_M {
                return shore;
            }
        }
        way.len()
    }

    /// The nearest piece of a street: distance, a point of it, its direction, half its width.
    fn street_at(&self, q: DVec2) -> (f64, DVec2, DVec2, f64) {
        let mut best = (f64::MAX, DVec2::ZERO, DVec2::X, 0.0);
        for (line, width, _) in &self.look.streets {
            for ab in line.windows(2) {
                let d = super::paint::distance(q, ab[0], ab[1]);
                if d < best.0 {
                    let along = (ab[1] - ab[0]).normalize_or(DVec2::X);
                    best = (d, ab[0], along, 0.5 * f64::from(*width));
                }
            }
        }
        best
    }

    fn roof(&self, dice: &mut Dice) -> Rgb {
        let straw = if self.s.walled { 0.0 } else { 0.22 };
        let kind = dice.next();
        let base = if kind < straw {
            STRAW
        } else {
            ROOF[(dice.next() * 3.0) as usize % 3]
        };
        let light = dice.range(0.94, 1.06) as f32;
        rgb(base).map(|v| (v * light).min(1.0))
    }

    /// A church: a long house with a cross house near its east end.
    fn church(&mut self, at: DVec2, size: f64, along: DVec2) {
        let color = rgb(CHURCH);
        let long = shape::rect(at, DVec2::new(size, 0.36 * size), along);
        let cross = shape::rect(
            at + along * 0.28 * size,
            DVec2::new(0.8 * size, 0.33 * size),
            left(along),
        );
        self.look.add(&long, Kind::Church, along, color);
        self.look.add(&cross, Kind::Church, left(along), color);
    }

    fn trees(&mut self, ground: &[DVec2], n: usize, dice: &mut Dice) {
        let mut set: Vec<DVec2> = Vec::new();
        let (low, high) = ground
            .iter()
            .fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        for _ in 0..8 * n {
            if set.len() >= n {
                break;
            }
            let q = low + (high - low) * DVec2::new(dice.next(), dice.next());
            let r = dice.range(5.0, 8.5) * self.unit;
            let free = |s: &Shape| {
                let p = self.look.poly(s);
                shape::middle(&p).distance(q) > 2.0 * r + 12.0 * self.unit
            };
            if shape::inside(&shape::inset(ground, r), q)
                && !self.wet(q, BANK_M)
                && self.street_at(q).0 > r + 7.0 * self.unit
                && set.iter().all(|s| s.distance(q) > 2.2 * r)
                && self.look.shapes.iter().all(free)
            {
                set.push(q);
                let light = dice.range(0.9, 1.1) as f32;
                let color = rgb(TREE).map(|v| v * light);
                self.look.add_round(q, r, Kind::Tree, color);
            }
        }
    }

    /// Tents around a fire.
    fn camp(&mut self) {
        let mut dice = self.dice(-2);
        let want = ((self.s.people / 6.0).round() as usize).clamp(3, 14);
        let u = self.unit;
        let turn = dice.next();
        let mut set: Vec<DVec2> = Vec::new();
        for k in 0..60 {
            if self.look.houses >= want {
                break;
            }
            // about six tents in the first ring
            let ring = 1.0 + (f64::from(k) / 6.5).floor();
            let angle = TAU * (f64::from(k) / 6.5 + turn) + dice.range(-0.3, 0.3);
            let q = self.spin(turned(DVec2::X, angle))
                * (30.0 + 27.0 * ring + dice.range(-7.0, 7.0))
                * u;
            let r = dice.range(9.5, 13.0) * u;
            let near = set.iter().any(|s| s.distance(q) < 27.0 * u);
            if near || dice.next() < 0.1 || self.wet(q, 1.4 * r) || self.above(q).abs() > 25.0 {
                continue;
            }
            set.push(q);
            let along = q.normalize_or(DVec2::X);
            self.look
                .yards
                .push((q, [r as f32; 2], [along.x as f32, along.y as f32], false));
            let light = dice.range(0.92, 1.08) as f32;
            self.look
                .add_round(q, r, Kind::Tent, rgb(TENT).map(|v| v * light));
            self.look.houses += 1;
        }
        self.look
            .add_round(DVec2::ZERO, 5.5 * u, Kind::Church, rgb(FIRE));
        self.look.yards.push((
            DVec2::ZERO,
            [24.0 * u as f32, 24.0 * u as f32],
            [1.0, 0.0],
            false,
        ));
    }

    /// Houses in rows along the streets, those near the middle first.
    fn village(&mut self) {
        let s = self.s;
        let u = self.unit;
        let want = ((s.people / PEOPLE_PER_HOUSE).round() as usize).clamp(2, MOST_ROWS);
        let mut dice = self.dice(-3);
        let church = s.people >= CHURCH_PEOPLE;
        let open = if church { 34.0 } else { 22.0 } * u;
        let start = dice.next();
        self.look.square = (0..9)
            .map(|k| {
                let r = open * dice.range(0.9, 1.08);
                self.spin(turned(DVec2::X, TAU * (f64::from(k) + start) / 9.0)) * r
            })
            .collect();
        let round = (open * 0.75) as f32;
        self.look
            .yards
            .push((DVec2::ZERO, [round; 2], [1.0, 0.0], false));
        let mut used: Vec<(DVec2, f64, Poly)> = Vec::new();
        if church {
            let size = 23.0 * u;
            for _ in 0..40 {
                let at = self.spin(dice.turn()) * dice.range(58.0, 78.0) * u;
                let east = self.spin(turned(DVec2::X, dice.range(-0.35, 0.35)));
                let p = shape::rect(at, DVec2::new(size, 0.8 * size), east);
                if self.street_at(at).0 > size + 9.0 * u && self.dry(&p) {
                    self.church(at, size, east);
                    let yard = shape::rect(at, DVec2::new(1.75 * size, 1.45 * size), east);
                    self.look.greens.push(yard.clone());
                    used.push((at, 2.3 * size, yard.clone()));
                    self.trees(&yard, 4, &mut dice);
                    break;
                }
            }
        }
        // sites along both sides of each street, up to four rows deep
        let mut sites: Vec<(f64, usize, DVec2, DVec2)> = Vec::new();
        for (k, (line, width, _)) in self.look.streets.iter().enumerate() {
            let mut dice = self.dice(100 + k as i64);
            let mut walked = 0.0;
            let mut next = open + 14.0 * u;
            let mut number = 100_000 * k;
            for ab in line.windows(2) {
                let l = ab[0].distance(ab[1]);
                let d = (ab[1] - ab[0]) / l.max(1e-6);
                while next < walked + l && next < 1500.0 {
                    let q = ab[0] + d * (next - walked);
                    for row in 0..4 {
                        for side in [1.0, -1.0] {
                            let away = 0.5 * f64::from(*width)
                                + (17.0 + 38.0 * f64::from(row) + dice.range(-1.5, 5.0)) * u;
                            let at = q + left(d) * side * away;
                            let cost = next
                                + 62.0 * f64::from(row) * u
                                + 4.0 * self.above(at).abs()
                                + dice.range(0.0, 45.0) * u;
                            let gap = dice.next() < 0.1;
                            number += 1;
                            if !gap {
                                sites.push((cost, number, at, d));
                            }
                        }
                    }
                    next += dice.range(12.0, 20.0) * u;
                }
                walked += l;
            }
        }
        sites.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, k, at, d) in sites {
            if self.look.houses >= want {
                break;
            }
            let mut dice = self.dice(10_000 + k as i64);
            let half = DVec2::new(dice.range(12.0, 18.0), dice.range(7.5, 10.0)) * u;
            // one in three stands with the gable to the street
            let gable = if dice.next() < 0.33 { 0.25 * TAU } else { 0.0 };
            let along = turned(d, gable + dice.range(-0.12, 0.12));
            let p = shape::rect(at, half, along);
            let (away, _, _, road) = self.street_at(at);
            let reach = half.length();
            let on_road = away < reach + road && {
                let near = p.iter().map(|c| self.street_at(*c).0).fold(away, f64::min);
                near < road + 2.5 * u
            };
            let full = on_road
                || at.length() < open + reach
                || used.iter().any(|(m, r, q)| {
                    m.distance(at) < r + reach + 5.0 * u && shape::touch(&p, q, 5.0 * u)
                });
            if full || !self.dry(&p) || self.steep(at) {
                continue;
            }
            let garden = dice.next() < 0.5;
            self.look.yards.push((
                at,
                [half.x as f32, half.y as f32],
                [along.x as f32, along.y as f32],
                garden,
            ));
            let color = self.roof(&mut dice);
            self.look.add(&p, Kind::House, along, color);
            self.look.houses += 1;
            used.push((at, reach, p));
            if garden && dice.next() < 0.4 {
                let side = left(along) * if dice.next() < 0.5 { 1.0 } else { -1.0 };
                let q = at + side * (half.y + 11.0 * u) + along * dice.range(-9.0, 9.0) * u;
                let r = dice.range(4.5, 7.0) * u;
                let free = self.street_at(q).0 > road + r
                    && used.iter().all(|(m, l, _)| m.distance(q) > l + r)
                    && !self.wet(q, BANK_M);
                if free {
                    self.look.add_round(q, r, Kind::Tree, rgb(TREE));
                    used.push((q, r, shape::rect(q, DVec2::splat(r), DVec2::X)));
                }
            }
        }
    }

    fn steep(&self, q: DVec2) -> bool {
        const E: f64 = 20.0;
        let d = |v: DVec2| (self.above(q + v) - self.above(q - v)) / (2.0 * E);
        DVec2::new(d(DVec2::X * E), d(DVec2::Y * E)).length() > 0.45
    }

    /// Blocks, square, church, wall and keep. False when there is no room for a town.
    fn town(&mut self) -> bool {
        let s = self.s;
        let radius = self.look.radius;
        let full = PI * radius * radius;
        let mut spacing = BLOCK_M * self.unit;
        let most = MOST_BLOCKS as f64 * spacing * spacing;
        if full > most {
            spacing *= (full / most).sqrt();
        }
        let block_area = spacing * spacing;
        let want = (full / block_area).ceil().max(5.0) as usize;

        // points on a spiral: a larger town has the same points and more at the outside
        let pool = 2 * want + 8;
        let more = fmath::powf64((pool as f64).sqrt() + 2.6, 2.0) as usize;
        let mut dice = self.dice(-4);
        let start = TAU * dice.next();
        let points: Vec<DVec2> = (0..more)
            .map(|i| {
                let mut dice = self.dice(1000 + i as i64);
                let away = spacing * (i as f64 / PI).sqrt();
                let turn = PI * (3.0 - 5.0f64.sqrt()) * i as f64 + start;
                let near = if i == 0 { 0.0 } else { 0.2 * spacing };
                let at = turned(DVec2::X, turn) * away
                    + DVec2::new(dice.range(-1.0, 1.0), dice.range(-1.0, 1.0)) * near;
                self.spin(at)
            })
            .collect();
        let seen = |q: DVec2| {
            let l = q.length();
            !self.g.water(s.pos + q) && self.coast(q / l.max(1e-6), l).is_none()
        };
        let mut order: Vec<(f64, usize)> = (0..pool)
            .filter(|i| seen(points[*i]) && !self.steep(points[*i]))
            .map(|i| {
                let cost = points[i].length() + 4.0 * self.above(points[i]).abs();
                (if i == 0 { 0.0 } else { cost }, i)
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        order.truncate(want);
        if order.len() < 5 {
            return false;
        }
        let cells: Vec<(usize, Poly)> = order
            .iter()
            .map(|(_, i)| (*i, shape::cell(&points, *i, spacing)))
            .collect();
        self.wall(&cells);
        if self.look.wall.len() < 5 {
            self.look.wall.clear();
            return false;
        }
        self.gates();

        let u = self.unit;
        let square = shape::inset(&cells[0].1, 9.0 * u);
        self.look.square = if shape::area(&square) > 0.5 * block_area {
            shape::inset(&square, 0.12 * spacing)
        } else {
            square
        };
        // the keep stands on the highest of some outer blocks of the young city
        let keep = (s.people >= CITY_PEOPLE)
            .then(|| {
                (cells.iter().enumerate().skip(8).take(24))
                    .filter(|(_, (i, cell))| {
                        self.street_at(points[*i]).0 > 0.3 * spacing
                            && self.keep_ground(cell).is_some()
                    })
                    .max_by(|a, b| {
                        let z = |c: &(usize, Poly)| self.above(points[c.0]);
                        z(a.1).total_cmp(&z(b.1)).then(b.0.cmp(&a.0))
                    })
                    .map(|(k, _)| k)
            })
            .flatten();
        let church = (1..cells.len().min(7))
            .filter(|k| self.dry(&shape::inset(&cells[*k].1, 0.25 * spacing)))
            .max_by(|a, b| {
                let far = |k: usize| {
                    self.street_at(shape::middle(&cells[k].1))
                        .0
                        .min(0.3 * spacing)
                };
                far(*a).total_cmp(&far(*b)).then(b.cmp(a))
            });
        for (k, (i, cell)) in cells.iter().enumerate().skip(1) {
            let mut dice = self.dice(20_000 + *i as i64);
            let ground = shape::inset(cell, 5.5 * u);
            if ground.is_empty() {
                continue;
            }
            for part in self.beside_streets(ground) {
                if Some(k) == keep && self.keep_ground(&part).is_some() {
                    self.keep_on(&part, &mut dice);
                } else if Some(k) == church {
                    let at = shape::middle(&part);
                    let size = 0.27 * shape::area(&part).sqrt();
                    self.look.greens.push(part.clone());
                    if shape::area(&part) > 0.3 * block_area {
                        let east = self.spin(turned(DVec2::X, dice.range(-0.35, 0.35)));
                        self.church(at, size, east);
                        self.trees(&part, 7, &mut dice);
                    }
                } else {
                    let mut out = Vec::new();
                    let edge = (shape::middle(&part).length() / (520.0 * u)).min(1.2);
                    self.split(part, (300.0 + 330.0 * edge) * u * u, &mut dice, 0, &mut out);
                    for p in out {
                        self.town_house(p, edge, &mut dice);
                    }
                }
            }
        }
        self.outside_gates();
        true
    }

    /// The block without the streets that run through it: the parts beside them.
    fn beside_streets(&self, block: Poly) -> Vec<Poly> {
        let mut parts = vec![block];
        for (line, width, _) in &self.look.streets {
            let half = 0.5 * f64::from(*width) + 2.0 * self.unit;
            let mut out = Vec::new();
            for p in parts {
                // the piece of the street in this part, as one straight line
                let mut ends: Option<(DVec2, DVec2)> = None;
                for ab in line.windows(2) {
                    for k in 0..4 {
                        let q = ab[0].lerp(ab[1], f64::from(k) / 4.0);
                        if shape::inside(&p, q) {
                            ends = Some((ends.map_or(q, |e| e.0), q));
                        }
                    }
                }
                match ends.map(|(a, b)| (a, b - a)) {
                    Some((a, d)) if d.length() > 12.0 => {
                        let d = d.normalize();
                        out.push(shape::cut(&p, a + left(d) * half, d));
                        out.push(shape::cut(&p, a - left(d) * half, -d));
                    }
                    _ => out.push(p),
                }
            }
            parts = out;
        }
        parts.retain(|p| p.len() > 2 && shape::area(p) > 120.0 * self.unit * self.unit);
        parts
    }

    /// Cuts a block into the ground of its houses.
    fn split(&self, p: Poly, house: f64, dice: &mut Dice, deep: u32, out: &mut Vec<Poly>) {
        let area = shape::area(&p);
        let (d, long, wide) = shape::long_side(&p);
        if deep > 9 || (area < house * dice.range(0.75, 1.5) && long < 2.6 * wide) {
            out.push(p);
            return;
        }
        // a narrow lane between groups of houses, nearly nothing between two houses
        let gap = if area > 6.0 * house { 6.5 } else { 0.9 } * self.unit;
        let (low, high) = p.iter().fold((f64::MAX, f64::MIN), |(l, h), q| {
            (l.min(q.dot(d)), h.max(q.dot(d)))
        });
        let at = low + (high - low) * dice.range(0.38, 0.62);
        let across = turned(left(d), dice.range(-0.08, 0.08));
        let m = shape::middle(&p);
        let on = m + d * (at - m.dot(d));
        for side in [1.0, -1.0] {
            let a = across * side;
            let part = shape::cut(&p, on + left(a) * 0.5 * gap, a);
            if part.len() > 2 {
                self.split(part, house, dice, deep + 1, out);
            }
        }
    }

    fn town_house(&mut self, p: Poly, edge: f64, dice: &mut Dice) {
        let u = self.unit;
        let garden = dice.next() < 0.03 + 0.14 * (edge - 0.45).max(0.0);
        let color = self.roof(dice);
        let m = shape::middle(&p);
        // a bent street takes a bit of the house
        let (away, a, d, half) = self.street_at(m);
        let mut p = p;
        if away < 45.0 * u {
            let side = if d.perp_dot(m - a) >= 0.0 { 1.0 } else { -1.0 };
            p = shape::cut(&p, a + left(d) * side * (half + 1.5 * u), d * side);
        }
        let (along, _, wide) = shape::long_side(&p);
        let far = 13.0 * u;
        let in_wall = p
            .iter()
            .all(|c| shape::inside(&self.look.wall, *c) && self.to_wall(*c) > far);
        if p.len() < 3 || shape::area(&p) < 75.0 * u * u || wide < 5.5 * u || !in_wall {
            return;
        }
        if garden {
            if self.dry(&p) && dice.next() < 0.6 {
                self.look
                    .add_round(m, (0.35 * wide).min(8.0 * u), Kind::Tree, rgb(TREE));
            }
            return;
        }
        if self.dry(&p) {
            self.look.add(&p, Kind::House, along, color);
            self.look.houses += 1;
        }
    }

    fn to_wall(&self, q: DVec2) -> f64 {
        let w = &self.look.wall;
        (0..w.len())
            .map(|k| super::paint::distance(q, w[k], w[(k + 1) % w.len()]))
            .fold(f64::MAX, f64::min)
    }

    /// The way in the direction `d` to open water that is nearer than `length` (m). A river is no
    /// open water: a town stands on both its banks.
    fn coast(&self, d: DVec2, length: f64) -> Option<f64> {
        const STEP: f64 = 10.0;
        let mut from: Option<f64> = None;
        for k in 1..=((length + WIDE_RIVER_M) / STEP) as usize {
            let at = STEP * k as f64;
            if self.g.water(self.s.pos + d * at) {
                let start = *from.get_or_insert(at);
                if start > length {
                    return None;
                }
                if at - start >= WIDE_RIVER_M {
                    return Some(start);
                }
            } else {
                from = None;
            }
        }
        from.filter(|f| *f <= length)
    }

    /// A line around the blocks that stops before open water.
    fn wall(&mut self, cells: &[(usize, Poly)]) {
        const N: usize = 72;
        let u = self.unit;
        let ray = |k: usize| turned(DVec2::X, TAU * k as f64 / N as f64);
        let mut out = [0.0f64; N];
        for (k, far) in out.iter_mut().enumerate() {
            let d = ray(k);
            for (_, p) in cells {
                for (i, a) in p.iter().enumerate() {
                    let e = p[(i + 1) % p.len()] - *a;
                    let den = d.perp_dot(e);
                    if den.abs() < 1e-9 {
                        continue;
                    }
                    let t = a.perp_dot(e) / den;
                    let v = a.perp_dot(d) / den;
                    if t > 0.0 && (0.0..=1.0).contains(&v) {
                        *far = far.max(t);
                    }
                }
            }
        }
        // no spikes: a mean over the neighbours
        for _ in 0..4 {
            let b = out;
            for k in 0..N {
                out[k] = 0.25 * b[(k + N - 1) % N] + 0.5 * b[k] + 0.25 * b[(k + 1) % N];
            }
        }
        let mut coast = [f64::MAX; N];
        for (k, far) in coast.iter_mut().enumerate() {
            let d = ray(k);
            if let Some(at) = self.coast(d, out[k] + 60.0) {
                *far = at - 26.0 * u;
            }
        }
        let near: Vec<f64> = (0..N)
            .map(|k| {
                let near = coast[k].min(coast[(k + N - 1) % N]).min(coast[(k + 1) % N]);
                near.max(20.0 * u)
            })
            .collect();
        for k in 0..N {
            out[k] = (out[k] + 6.0 * u).min(near[k]);
        }
        // the wall turns softly to the coast and never goes nearer to it
        for _ in 0..5 {
            let b = out;
            for k in 0..N {
                let mean = 0.25 * b[(k + N - 1) % N] + 0.5 * b[k] + 0.25 * b[(k + 1) % N];
                out[k] = mean.min(near[k]);
            }
        }
        let line: Vec<DVec2> = (0..N).map(|k| ray(k) * out[k]).collect();
        self.look.wall = shape::simpler(&line, 11.0 * u);
    }

    /// A gate where a street meets the wall, a tower at each corner and on long pieces.
    fn gates(&mut self) {
        let u = self.unit;
        let wall = self.look.wall.clone();
        let mut gates: Vec<(DVec2, DVec2)> = Vec::new();
        for (line, _, inside) in &mut self.look.streets {
            let mut hit = None;
            'line: for (k, ab) in line.windows(2).enumerate() {
                for (i, a) in wall.iter().enumerate() {
                    let e = wall[(i + 1) % wall.len()] - *a;
                    let d = ab[1] - ab[0];
                    let den = d.perp_dot(e);
                    if den.abs() < 1e-9 {
                        continue;
                    }
                    let t = (*a - ab[0]).perp_dot(e) / den;
                    let v = (*a - ab[0]).perp_dot(d) / den;
                    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&v) {
                        hit = Some((k, ab[0] + d * t, e.normalize_or(DVec2::X)));
                        break 'line;
                    }
                }
            }
            match hit {
                Some((k, at, along)) => {
                    *inside = k as u32 + 2;
                    // the street has a point exactly in the gate
                    line.insert(k + 1, at);
                    if gates.iter().all(|g| g.0.distance(at) > 45.0 * u) {
                        gates.push((at, along));
                    }
                }
                None => *inside = line.len() as u32,
            }
        }
        let mut towers: Vec<DVec2> = Vec::new();
        for (k, a) in wall.iter().enumerate() {
            let b = wall[(k + 1) % wall.len()];
            let n = (a.distance(b) / (150.0 * u)).round().max(1.0) as usize;
            towers.extend((0..n).map(|i| a.lerp(b, i as f64 / n as f64)));
        }
        for q in towers {
            if gates.iter().all(|g| g.0.distance(q) > 28.0 * u) {
                self.look.add_round(q, 10.5 * u, Kind::Tower, rgb(WALL));
            }
        }
        for (at, along) in gates {
            let p = shape::rect(at, DVec2::splat(14.0 * u), along);
            self.look.add(&p, Kind::Gate, along, rgb(WALL));
            let p = shape::rect(at, DVec2::splat(6.5 * u), along);
            self.look.add(&p, Kind::Gate, along, rgb(ROAD));
        }
    }

    /// The line of the wall of a keep on this block, if there is room.
    fn keep_ground(&self, block: &[DVec2]) -> Option<Poly> {
        let inner = shape::inset(block, 14.0 * self.unit);
        let side = BLOCK_M * self.unit;
        let least = 0.25 * side * side;
        let fits = inner.len() > 2
            && shape::area(&inner) > least
            && inner.iter().all(|c| shape::inside(&self.look.wall, *c))
            && self.dry(&inner);
        fits.then_some(inner)
    }

    /// A keep with its own wall on `ground`.
    fn keep_on(&mut self, ground: &[DVec2], dice: &mut Dice) {
        let u = self.unit;
        let Some(inner) = self.keep_ground(ground) else {
            return;
        };
        self.look.greens.push(ground.to_vec());
        let size = shape::area(&inner).sqrt();
        let (m, along) = (shape::middle(&inner), shape::long_side(&inner).0);
        let along = turned(along, dice.range(-0.1, 0.1));
        let tower = shape::rect(m - along * 0.12 * size, DVec2::splat(0.16 * size), along);
        self.look.add(&tower, Kind::Church, along, rgb(CHURCH));
        let hall = shape::rect(
            m + along * 0.2 * size,
            DVec2::new(0.17 * size, 0.09 * size),
            left(along),
        );
        self.look.add(&hall, Kind::Church, left(along), rgb(CHURCH));
        for c in &inner {
            self.look.add_round(*c, 8.5 * u, Kind::Tower, rgb(WALL));
        }
        self.look.keep = inner;
    }

    /// Some houses along the roads before the gates.
    fn outside_gates(&mut self) {
        let u = self.unit;
        let streets = self.look.streets.clone();
        let mut used: Vec<(DVec2, f64, Poly)> = Vec::new();
        for (n, (line, width, inside)) in streets.iter().enumerate() {
            let mut dice = self.dice(300 + n as i64);
            let from = (*inside as usize).saturating_sub(1).min(line.len() - 1);
            let long = dice.range(90.0, 260.0) * u;
            let mut walked = 0.0;
            let mut next = 34.0 * u;
            for ab in line[from..].windows(2) {
                let l = ab[0].distance(ab[1]);
                let d = (ab[1] - ab[0]) / l.max(1e-6);
                while next < walked + l && next < long {
                    let q = ab[0] + d * (next - walked);
                    for side in [1.0, -1.0] {
                        let half = DVec2::new(dice.range(9.5, 14.0), dice.range(6.0, 8.0)) * u;
                        let away = 0.5 * f64::from(*width) + half.y + dice.range(3.0, 7.0) * u;
                        let at = q + left(d) * side * away;
                        let along = turned(d, dice.range(-0.1, 0.1));
                        let p = shape::rect(at, half, along);
                        let color = self.roof(&mut dice);
                        let free = !shape::inside(&self.look.wall, at)
                            && self.to_wall(at) > 26.0 * u
                            && self.street_at(at).0 > 0.5 * f64::from(*width) + half.y
                            && used.iter().all(|(m, r, q)| {
                                m.distance(at) > r + half.length() || !shape::touch(&p, q, 3.0 * u)
                            });
                        if dice.next() < 0.75 && free && self.dry(&p) && !self.steep(at) {
                            self.look.yards.push((
                                at,
                                [half.x as f32, half.y as f32],
                                [along.x as f32, along.y as f32],
                                dice.next() < 0.4,
                            ));
                            self.look.add(&p, Kind::House, along, color);
                            self.look.houses += 1;
                            used.push((at, half.length(), p));
                        }
                    }
                    next += dice.range(24.0, 38.0) * u;
                }
                walked += l;
            }
        }
    }
}

/// `v` for each pixel around a convex polygon: how much of the pixel it covers.
fn each_in(c: &mut Canvas, pos: DVec2, p: &[[f32; 2]], mut f: impl FnMut(DVec2, f32, &mut Paint)) {
    let px = c.region.px;
    let mut sides = [(DVec2::ZERO, 0.0f64); 16];
    let n = p.len().min(16);
    let at = |k: usize| DVec2::new(p[k % n][0].into(), p[k % n][1].into());
    let (mut low, mut high) = (DVec2::MAX, DVec2::MIN);
    for (k, side) in sides[..n].iter_mut().enumerate() {
        let a = at(k);
        let d = left((at(k + 1) - a).normalize_or_zero());
        *side = (d, d.dot(a));
        (low, high) = (low.min(a), high.max(a));
    }
    // a shape that is smaller than a pixel covers only a part of it
    let small = ((high - low) / px).min(DVec2::ONE);
    let most = (small.x * small.y) as f32;
    let reach = DVec2::splat(0.5 * px);
    c.each(pos + low - reach, pos + high + reach, |w, o| {
        let q = w - pos;
        let mut d = f64::MAX;
        for (v, e) in &sides[..n] {
            d = d.min(v.dot(q) - e);
        }
        let t = (d / px + 0.5).clamp(0.0, 1.0) as f32 * most;
        if t > 0.0 {
            f(q, t, o);
        }
    });
}

impl Look {
    /// True when no part of the picture is on this tile.
    pub fn is_away(&self, r: Region) -> bool {
        let reach = self.far;
        // the sign of a small place has a size in pixels
        let reach = reach + 4.0 * r.px;
        let side = DVec2::new(f64::from(r.w), f64::from(r.h)) * r.px;
        let m = r.origin + side * 0.5 - self.pos;
        m.x.abs() > 0.5 * side.x + reach || m.y.abs() > 0.5 * side.y + reach
    }

    /// The box around the yards, the greens and the wall.
    fn reach(&self) -> (DVec2, DVec2) {
        let yards = self.yards.iter().flat_map(|(at, half, ..)| {
            let r = DVec2::splat(DVec2::new(half[0].into(), half[1].into()).length());
            [*at - r, *at + r]
        });
        let lines = self.greens.iter().flatten().chain(&self.wall).copied();
        yards.chain(lines).fold((self.pos, self.pos), |(a, b), p| {
            (a.min(self.pos + p), b.max(self.pos + p))
        })
    }

    fn at_world(&self, line: &[DVec2]) -> Vec<DVec2> {
        line.iter().map(|p| self.pos + *p).collect()
    }

    /// The paths to the fields and the roads before the gates, below all places.
    pub fn paint_paths(&self, c: &mut Canvas) {
        let px = c.region.px;
        if self.ruin || px > DETAIL_PX || self.is_away(c.region) {
            return;
        }
        let near = 1.0 - up(px, 0.6 * DETAIL_PX, DETAIL_PX) as f32;
        for (line, width, inside) in &self.streets {
            let line = self.at_world(line);
            let n = line.len() as f32;
            let inside = *inside as f32;
            let fade = |k: usize| {
                let out = (k as f32 - inside).max(0.0) / (n - inside).max(1.0);
                near * (1.0 - 1.15 * out).max(0.0)
            };
            // near the place it is a road, then a path between fields
            let road = 0.3 * n;
            let wide = f64::from(*width);
            c.line(&line, 0.55 * wide, rgb(PATH), |k| 0.8 * fade(k));
            let last = ((inside + road) as usize).min(line.len());
            c.line(&line[..last], wide, rgb(ROAD), |k| {
                near * (1.0 - (k as f32 - inside).max(0.0) / road.max(1.0)).clamp(0.0, 1.0)
            });
        }
    }

    /// Where a street meets a stream it lies on top of the water.
    pub fn paint_bridges(&self, c: &mut Canvas, water: &WaterView) {
        if self.ruin || c.region.px > BRIDGE_PX || self.is_away(c.region) {
            return;
        }
        for (line, width) in &self.bridges {
            c.line_where(
                &self.at_world(line),
                f64::from(*width) + 2.0,
                rgb(BRIDGE),
                |_| 1.0,
                |x, y| match water.at(x, y) {
                    Water::Stream(v) => v,
                    _ => 0.0,
                },
            );
        }
    }

    pub fn paint(&self, c: &mut Canvas) {
        if self.is_away(c.region) {
            return;
        }
        let px = c.region.px;
        if self.ruin {
            self.paint_ruin(c);
            return;
        }
        let sign = up(px, 0.5 * DETAIL_PX, DETAIL_PX) as f32;
        if sign < 1.0 {
            self.paint_ground(c, 1.0 - 0.8 * sign);
            self.paint_shapes(c, 1.0 - 0.8 * sign);
        }
        if sign > 0.0 {
            self.paint_sign(c, sign);
        }
    }

    /// One clear mark with a light rim, for large pixels.
    fn paint_sign(&self, c: &mut Canvas, sign: f32) {
        let px = c.region.px;
        let far = up(px, 25.0, 120.0) as f32;
        let color = mix(mix(rgb(EARTH), rgb(ROOFS), 0.8), rgb(FAR_PLACE), 0.7 * far);
        let walled = !self.wall.is_empty();
        let part = if walled { 0.8 } else { 0.42 };
        let least = px * if walled { 1.6 } else { 0.9 };
        let r = (part * self.radius).max(least);
        let away = |p: DVec2| (r - p.distance(self.pos)) / px + 0.5;
        c.fill(self.pos, r + 2.0 * px, rgb(RIM), |p| {
            0.6 * sign * (away(p) + 1.0).clamp(0.0, 1.0) as f32
        });
        c.fill(self.pos, r, color, |p| 0.95 * sign * away(p) as f32);
    }

    fn yard(
        &self,
        c: &mut Canvas,
        yard: &(DVec2, [f32; 2], [f32; 2], bool),
        more: f64,
        round: f64,
        color: Rgb,
        full: f32,
    ) {
        let (at, half, along, _) = yard;
        let px = c.region.px;
        let half = DVec2::new(half[0].into(), half[1].into()) + more - round;
        let along = DVec2::new(along[0].into(), along[1].into());
        let at = self.pos + *at;
        c.fill(at, half.length() + round, color, |p| {
            let d = p - at;
            let q = DVec2::new(d.dot(along).abs(), d.dot(left(along)).abs()) - half;
            let d = q.max(DVec2::ZERO).length() + q.max_element().min(0.0) - round;
            full * (0.5 - d / px) as f32
        });
    }

    fn paint_ground(&self, c: &mut Canvas, full: f32) {
        let px = c.region.px;
        let s = self.size;
        let wall = self.at_world(&self.wall);
        // on pixels of about 4 to 25 m a place needs more contrast: a quiet ring of grass on the
        // fields, a thin dark line around it, and lighter ground
        let bold = up(px, 3.0, 7.0) as f32;
        let more = 24.0 * s + 0.35 * px * f64::from(bold);
        if bold > 0.0 {
            for (wide, share) in [(34.0, 0.35), (22.0, 0.5)] {
                let wide = more + wide * s + 0.6 * px;
                let (min, max) = self.reach();
                let out = DVec2::splat(wide + 2.0 * px);
                let mut on = Canvas::blank(c.region, min - out, max + out);
                for y in &self.yards {
                    self.yard(&mut on, y, wide, wide, [1.0; 3], 1.0);
                }
                c.over(&on, rgb(CUT_FOREST), share * bold * full);
            }
            for y in &self.yards {
                let line = more + (0.55 * px).clamp(3.0, 9.0);
                self.yard(c, y, line, 0.9 * line, rgb(EDGE), 0.9 * bold * full);
            }
        }
        // near: a light rim, so that a person finds the place between dark fields
        for y in &self.yards {
            self.yard(
                c,
                y,
                29.0 * s,
                26.0 * s,
                rgb(RIM),
                0.45 * full * (1.0 - bold),
            );
        }
        let earth = mix(rgb(EARTH), rgb(RIM), 0.6 * bold);
        for y in &self.yards {
            self.yard(c, y, more, 0.92 * more, earth, full);
        }
        c.area(&wall, rgb(EARTH), full);
        // on large pixels light ground and dark roofs are easier to read than gardens
        let plain = 1.0 - 0.8 * up(px, 6.0, 14.0) as f32;
        for y in self.yards.iter().filter(|y| y.3) {
            self.yard(c, y, 16.0 * s, 2.0 * s, rgb(GARDEN), 0.9 * full * plain);
        }
        for g in &self.greens {
            c.area(&self.at_world(g), rgb(GREEN), full);
        }
        c.area(&self.at_world(&self.square), rgb(SQUARE), full);
        for (line, width, inside) in &self.streets {
            let last = (*inside as usize).min(line.len());
            let line = self.at_world(&line[..last]);
            c.line(&line, f64::from(*width).max(0.8 * px), rgb(ROAD), |_| full);
        }
    }

    fn paint_shapes(&self, c: &mut Canvas, full: f32) {
        let px = c.region.px;
        let s = self.size;
        let corners = |x: &Shape| {
            let from = x.from as usize;
            &self.corners[from..from + usize::from(x.n)]
        };
        let on = |k: &[Kind]| {
            let k = k.to_vec();
            self.shapes.iter().filter(move |x| k.contains(&x.kind))
        };
        // the light comes from the north-west
        if px < 8.0 {
            let soft = 1.0 - up(px, 4.0, 8.0) as f32;
            for x in &self.shapes {
                let long = match x.kind {
                    Kind::Church => 6.0,
                    Kind::Tower | Kind::Gate => 5.0,
                    Kind::Tree => 3.0,
                    _ => 3.6,
                } * s;
                // two steps make a soft edge
                for (away, dark) in [(long, 0.14), (0.55 * long, 0.2)] {
                    let at = self.pos + DVec2::new(away, -away);
                    each_in(c, at, corners(x), |_, t, o| {
                        lay(o, [0.0; 3], dark * t * soft * full);
                    });
                }
            }
        }
        for x in on(&[Kind::House, Kind::Tent, Kind::Church, Kind::Tree]) {
            let p = corners(x);
            let along = DVec2::new(x.along[0].into(), x.along[1].into());
            let across = left(along);
            let sun = across.dot(DVec2::new(-0.707, 0.707));
            let m = (p.iter())
                .map(|c| DVec2::new(c[0].into(), c[1].into()))
                .sum::<DVec2>()
                / p.len() as f64;
            let round = matches!(x.kind, Kind::Tent | Kind::Tree);
            let deep = if x.kind == Kind::House { 0.13 } else { 0.18 };
            let near = 1.0 - up(px, 5.0, 12.0);
            // a house of a village stays a dark point on large pixels
            let dark = if self.wall.is_empty() && x.kind == Kind::House {
                up(px, 6.0, 14.0) as f32
            } else {
                0.0
            };
            let color = mix(x.color, rgb(DARK_ROOFS), 0.75 * dark);
            each_in(c, self.pos, p, |q, t, o| {
                let d = q - m;
                // the side of the roof to the light is lighter
                let light = if round {
                    d.normalize_or_zero().dot(DVec2::new(-0.707, 0.707))
                } else {
                    (d.dot(across) / px.max(0.8)).clamp(-1.0, 1.0) * sun
                };
                let light = 1.0 + (deep * light * near) as f32;
                let t = (t * (1.0 + 0.4 * dark)).min(1.0);
                lay(o, color.map(|v| (v * light).min(1.0)), t * full);
            });
        }
        for (line, wide) in [(&self.wall, 9.0), (&self.keep, 6.5)] {
            if let Some(first) = line.first() {
                let mut line = self.at_world(line);
                line.push(self.pos + *first);
                let wide = (wide * s).max(1.1 * px);
                c.line(&line, wide, rgb(WALL), |_| full);
            }
        }
        for x in on(&[Kind::Tower, Kind::Gate]) {
            each_in(c, self.pos, corners(x), |_, t, o| {
                lay(o, x.color, t * full);
            });
        }
    }

    /// Low lines of old walls under the grass.
    fn paint_ruin(&self, c: &mut Canvas) {
        let px = c.region.px;
        if px > DETAIL_PX {
            return;
        }
        let s = self.size;
        let full =
            (1.0 - up(px, 0.5 * DETAIL_PX, DETAIL_PX)) as f32 * if self.old { 0.8 } else { 1.0 };
        // one grass for the whole place, so that two yards are not darker than one
        let (min, max) = self.reach();
        let more = DVec2::splat(24.0 * s + px);
        let mut on = Canvas::blank(c.region, min - more, max + more);
        for y in &self.yards {
            self.yard(&mut on, y, 20.0 * s, 18.0 * s, [1.0; 3], 1.0);
        }
        for line in self.greens.iter().chain([&self.wall]) {
            on.area(&self.at_world(line), [1.0; 3], 1.0);
        }
        c.over(&on, rgb(RUIN), 0.6 * full);
        for (line, width, inside) in &self.streets {
            let last = (*inside as usize).min(line.len());
            let line = self.at_world(&line[..last]);
            c.line(&line, 0.6 * f64::from(*width), rgb(GARDEN), |_| 0.5 * full);
        }
        let left_over = |k: usize, share: f32| {
            hash_unit(0, SALT, self.pos.x as i64, self.pos.y as i64, k as u32) < share
        };
        // some stones of the wall still stand
        let n = self.wall.len();
        for k in 0..n {
            let (a, b) = (self.pos + self.wall[k], self.pos + self.wall[(k + 1) % n]);
            for i in 0..4 {
                if left_over(4 * k + i, if self.old { 0.35 } else { 0.65 }) {
                    let t = |i: usize| a.lerp(b, i as f64 / 4.0);
                    let low = DVec2::new(3.0, -3.0) * s;
                    c.line(&[t(i) + low, t(i + 1) + low], 7.0 * s, rgb(FIRE), |_| {
                        0.35 * full
                    });
                    c.line(&[t(i), t(i + 1)], 7.0 * s, rgb(STONE), |_| full);
                }
            }
        }
        for (k, x) in self.shapes.iter().enumerate() {
            let share = match (x.kind, self.old) {
                (Kind::House, false) => 0.6,
                (Kind::House, true) => 0.22,
                (Kind::Church, _) => 1.0,
                _ => 0.0,
            };
            if !left_over(1000 + k, share) {
                continue;
            }
            let from = x.from as usize;
            let p = &self.corners[from..from + usize::from(x.n)];
            let mut line: Vec<DVec2> = p
                .iter()
                .map(|c| self.pos + DVec2::new(c[0].into(), c[1].into()))
                .collect();
            line.push(line[0]);
            each_in(c, self.pos, p, |_, t, o| {
                lay(o, rgb(EARTH), 0.4 * t * full);
            });
            let low: Vec<DVec2> = line
                .iter()
                .map(|q| *q + DVec2::new(1.6, -1.6) * s)
                .collect();
            c.line(&low, 3.0 * s, rgb(FIRE), |_| 0.35 * full);
            c.line(&line, 3.2 * s, rgb(STONE), |_| full);
        }
    }
}
