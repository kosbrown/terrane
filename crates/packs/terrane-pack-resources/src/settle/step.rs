//! Ten years of the settlements, without trade: needs, people, wood, the end of weak places and
//! new places.
//!
//! In a step every place reads the state at the start of the step, so the order of the places
//! never changes a result. Sums run in the order of the blocks.

use super::ground::{WorkGround, rounded};
use super::model::{
    Ground, LEVEL_IRON, NEED_BUILDING, NEED_FOOD, NEED_LAND, NEED_WATER, NEED_WOOD, SettleSettings,
    YearView,
};
use super::numbers as n;
use super::walk::{Owners, Walks, cost_of, metres_of};
use crate::land::{Cancel, down, reach_m};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;

/// Salts of the random numbers.
const SALT_SITE: u32 = 0x5e77_1e01;
const SALT_HARVEST: u32 = 0x5e77_1e02;
/// km2 to hectares.
const HA: f64 = 100.0;
/// Rounds that share out the wood when some blocks have no more; what is left then is too small
/// to matter.
const WOOD_ROUNDS: usize = 12;

/// One place, also a ruin.
#[derive(Clone, Debug)]
pub struct Town {
    pub pos: DVec2,
    pub block: usize,
    pub founded: f64,
    pub ended: Option<f64>,
    pub mother: Option<u32>,
    pub drawn: bool,
    /// All people: in the place and in the country around it.
    pub people: f64,
    pub level: u8,
    /// The most people that can live here.
    pub limit: f64,
    pub scarce: u8,
    /// Villages that the place stands for.
    pub villages: f64,
    /// The blocks where a group from here can settle; filled at the first use.
    sites: Option<Vec<u32>>,
}

impl Town {
    pub fn lives(&self) -> bool {
        self.ended.is_none()
    }
}

/// A block of a place.
#[derive(Clone, Copy, Debug)]
struct Own {
    cost: u32,
    block: u32,
}

/// What the own ground of a place gives, in people.
#[derive(Clone, Copy, Debug)]
struct Needs {
    each: [f64; 5],
    villages: f64,
}

/// A place that the user drew, or that Keep places wrote.
struct Drawn {
    pos: DVec2,
    block: usize,
    people: f64,
    year: f64,
    /// Number of the knot that the first people come from.
    mother: Option<usize>,
    knot: usize,
}

/// The state of the simulation in one year.
pub struct Sim<'a> {
    pub ground: WorkGround,
    s: &'a SettleSettings,
    seed: u64,
    cancel: Cancel<'a>,
    walks: Walks,
    /// How far people walk for food (m).
    pub reach: f64,
    distance: f64,
    /// People who found a place.
    group: f64,
    pub year: f64,
    pub towns: Vec<Town>,
    owners: Owners,
    /// The blocks of each place up to the walk for wood, the nearest first.
    own: Vec<Vec<Own>>,
    own_is_old: bool,
    /// Wood in each block (m3 in each hectare).
    wood: Vec<f64>,
    /// Peat of each block in years of full use.
    peat_years: Vec<f64>,
    pub field_share: Vec<f32>,
    /// Value of each block as a site: at the levels below Iron, and at Iron.
    site: [Vec<f64>; 2],
    /// Blocks that are too near to a living place.
    too_near: Vec<bool>,
    drawn: Vec<Drawn>,
    /// The place of each knot.
    town_of_knot: Vec<Option<u32>>,
    /// Up to this year only drawn places begin.
    kept_until: f64,
    /// Drawn places that are not on land.
    pub drawn_in_water: usize,
    pub limit_reached: bool,
}

impl<'a> Sim<'a> {
    /// The state of year 0.
    pub fn new(
        g: &Ground,
        s: &'a SettleSettings,
        seed: u64,
        cancel: Cancel<'a>,
    ) -> Result<Self, NodeError> {
        let ground = WorkGround::new(g, cancel)?;
        let block_m = ground.grid.region.px;
        let auto = reach_m(0.0, g.land.side, g.land.px).max(n::REACH_MIN_CELLS * block_m);
        // on a large world the reach grows, so that all places fit under the limit
        let packed = (ground.land_km2 * 1e6 / (n::RANDOM_PACKING * s.max_places.max(1) as f64))
            .sqrt()
            / n::DISTANCE_REACHES;
        let reach = auto.max(packed);
        let village = fmath::powi64(reach / n::VILLAGE_REACH_M, 2);
        let distance = if s.distance > 0.0 {
            s.distance
        } else {
            n::DISTANCE_REACHES * reach
        };
        let walks = Walks::new(&ground);
        cancel()?;
        let wood = ground.wood.iter().map(|w| full_wood(*w, 0.0)).collect();
        let blocks = ground.len();
        let mut sim = Self {
            owners: walks.owners([], cancel)?,
            site: site_values(&ground, reach, seed),
            s,
            seed,
            cancel,
            walks,
            reach,
            distance,
            group: (n::GROUP * village).clamp(n::GROUP_MIN, n::GROUP),
            year: 0.0,
            towns: Vec::new(),
            own: Vec::new(),
            own_is_old: false,
            wood,
            peat_years: vec![n::PEAT_YEARS; blocks],
            field_share: vec![0.0; blocks],
            too_near: vec![false; blocks],
            drawn: Vec::new(),
            town_of_knot: Vec::new(),
            kept_until: 0.0,
            drawn_in_water: 0,
            limit_reached: false,
            ground,
        };
        sim.read_drawn(g);
        sim.first_places(village)?;
        sim.refresh()?;
        Ok(sim)
    }

    /// Lets ten years pass.
    pub fn step(&mut self) -> Result<(), NodeError> {
        (self.cancel)()?;
        self.renew_own()?;
        let harvest = self.harvest();
        for i in 0..self.towns.len() {
            if self.towns[i].lives() {
                let needs = self.needs(i, harvest);
                self.towns[i].take(&needs);
            }
        }
        let (rate, years) = (n::GROWTH * self.s.growth, n::STEP_YEARS);
        for t in self.towns.iter_mut().filter(|t| t.lives()) {
            t.people = people_after(t.people, t.limit, rate, years);
        }
        self.use_fields();
        self.use_wood();
        self.year += years;
        self.end_weak_places()?;
        self.new_places()?;
        (self.cancel)()
    }

    /// Brings all that a picture shows up to the present year; the history does not change.
    pub fn refresh(&mut self) -> Result<(), NodeError> {
        self.renew_own()?;
        for i in 0..self.towns.len() {
            if self.towns[i].lives() && self.towns[i].limit < 0.0 {
                let needs = self.needs(i, 1.0);
                let t = &mut self.towns[i];
                (t.scarce, t.villages) = (needs.scarcest().0, needs.villages);
            }
        }
        self.use_fields();
        Ok(())
    }

    // ---- Owners ------------------------------------------------------------------------------

    /// The blocks of each place, after a place began or ended.
    fn renew_own(&mut self) -> Result<(), NodeError> {
        if !self.own_is_old {
            return Ok(());
        }
        (self.cancel)()?;
        let limit = cost_of(n::WOOD_REACHES * self.reach);
        self.own = vec![Vec::new(); self.towns.len()];
        for block in 0..self.ground.len() {
            if let Some(o) = self.owners.on_foot(block).filter(|o| o.cost <= limit) {
                self.own[usize::from(o.place)].push(Own {
                    cost: o.cost,
                    block: block as u32,
                });
            }
        }
        for own in &mut self.own {
            own.sort_unstable_by_key(|o| (o.cost, o.block));
        }
        self.own_is_old = false;
        Ok(())
    }

    /// The blocks of place `i` up to `reaches` times the reach.
    fn own_within(&self, i: usize, reaches: f64) -> &[Own] {
        let limit = cost_of(reaches * self.reach);
        let own = &self.own[i];
        &own[..own.partition_point(|o| o.cost <= limit)]
    }

    /// The owner of each block and the walk to it (m).
    pub fn owned(&self) -> impl Iterator<Item = (usize, usize, f64)> {
        self.own.iter().enumerate().flat_map(|(place, own)| {
            own.iter()
                .map(move |o| (o.block as usize, place, metres_of(o.cost)))
        })
    }

    // ---- Needs -------------------------------------------------------------------------------

    /// The harvest of this decade: 1 = a normal one. The whole map has the same.
    fn harvest(&self) -> f64 {
        let decade = (self.year / n::STEP_YEARS).round() as i64;
        let h = f64::from(hash_unit(self.seed, SALT_HARVEST, decade, 0, 0));
        if h > n::HARVEST_VERY_BAD_ABOVE {
            1.0 - n::HARVEST_VERY_BAD_LOSS * self.s.bad_years
        } else {
            1.0 - self.s.bad_years * n::HARVEST_LOSS * h * h * h
        }
    }

    /// People that a block feeds.
    fn food(&self, block: usize, level: u8, harvest: f64) -> f64 {
        let g = &self.ground;
        let fields = f64::from(g.fields[block]);
        g.block_km2
            * (n::field_people_km2(level) * fields * harvest
                + n::WILD_PEOPLE_KM2 * f64::from(g.wild[block]) * (1.0 - fields)
                + f64::from(g.fish[block]))
    }

    /// Wood for one person in a year (m3).
    fn wood_need(&self, block: usize) -> f64 {
        n::WOOD_PERSON_M3 * f64::from(self.ground.cold[block]) * self.s.wood_use
    }

    /// The share of the wood that people cut at most in one step. Half of the growth of the step
    /// comes before the cut and half after it, so a forest rests at the same stock as with a cut
    /// in each year.
    fn most_cut() -> f64 {
        1.0 - fmath::exp64(-n::CUT_A_YEAR * n::STEP_YEARS)
    }

    /// Wood in a block (m3).
    fn wood_m3(&self, block: usize) -> f64 {
        self.wood[block] * self.ground.block_km2 * HA
    }

    /// People that the peat of a block keeps warm.
    fn peat_people(&self, block: usize) -> f64 {
        if self.peat_years[block] > 0.0 {
            n::PEAT_PEOPLE_KM2 * f64::from(self.ground.peat[block]) * self.ground.block_km2
        } else {
            0.0
        }
    }

    /// The most wood of place `i` in a year (m3), and the people that its peat keeps warm.
    fn fuel(&self, i: usize) -> (f64, f64) {
        let own = self.own_within(i, n::WOOD_REACHES);
        let stock: f64 = own.iter().map(|o| self.wood_m3(o.block as usize)).sum();
        let peat = own.iter().map(|o| self.peat_people(o.block as usize)).sum();
        (stock * Self::most_cut() / n::STEP_YEARS, peat)
    }

    fn needs(&self, i: usize, harvest: f64) -> Needs {
        let (g, t) = (&self.ground, &self.towns[i]);
        let near = self.own_within(i, 1.0);
        let villages = (near.len() as f64 * g.block_km2 / n::VILLAGE_KM2).max(1.0);
        let food = near
            .iter()
            .map(|o| self.food(o.block as usize, t.level, harvest))
            .sum();
        let (wood_m3, peat) = self.fuel(i);
        let need = self.wood_need(t.block);
        let wood = if need > 0.0 {
            wood_m3 / need + peat
        } else {
            f64::INFINITY
        };
        let room_ha: f64 = self
            .own_within(i, n::BUILT_REACHES)
            .iter()
            .map(|o| f64::from(g.building_ground[o.block as usize]) * g.block_km2 * HA)
            .sum();
        let material = f64::from(g.building_value[t.block]) / n::BUILDING_ENOUGH;
        let mut each = [0.0; 5];
        each[usize::from(NEED_WATER)] = f64::from(g.drink[t.block]) * villages;
        each[usize::from(NEED_FOOD)] = food;
        each[usize::from(NEED_WOOD)] = wood;
        each[usize::from(NEED_BUILDING)] = n::BUILDING_PEOPLE * material.min(1.0) * villages;
        each[usize::from(NEED_LAND)] =
            villages * fmath::powf64(room_ha / villages / n::BUILT_HA, n::BUILT_POWER.recip());
        Needs { each, villages }
    }

    // ---- Use of the ground -------------------------------------------------------------------

    /// Each place works the nearest fields until all its people have food.
    fn use_fields(&mut self) {
        let mut field_share = std::mem::take(&mut self.field_share);
        field_share.fill(0.0);
        for (i, t) in self.towns.iter().enumerate().filter(|(_, t)| t.lives()) {
            let mut hungry = t.people;
            for o in self.own_within(i, 1.0) {
                if hungry <= 0.0 {
                    break;
                }
                let b = o.block as usize;
                let food = self.food(b, t.level, 1.0);
                if food > 0.0 {
                    let share = (hungry / food).min(1.0);
                    field_share[b] = (f64::from(self.ground.fields[b]) * share) as f32;
                    hungry -= food;
                }
            }
        }
        self.field_share = field_share;
    }

    /// People cut wood and burn peat; the forest grows.
    fn use_wood(&mut self) {
        self.grow_wood(n::STEP_YEARS / 2.0);
        for i in 0..self.towns.len() {
            if self.towns[i].lives() {
                self.cut_wood(i);
            }
        }
        self.grow_wood(n::STEP_YEARS / 2.0);
    }

    fn cut_wood(&mut self, i: usize) {
        let t = &self.towns[i];
        let need = self.wood_need(t.block);
        if need <= 0.0 {
            return;
        }
        let (wood_m3, peat) = self.fuel(i);
        let most = wood_m3 + peat * need;
        if most <= 0.0 {
            return;
        }
        // wood and peat are used in the same proportion
        let used = (t.people * need / most).min(1.0);
        let own: Vec<Own> = self.own_within(i, n::WOOD_REACHES).to_vec();
        for o in &own {
            let left = &mut self.peat_years[o.block as usize];
            *left = (*left - used * n::STEP_YEARS).max(0.0);
        }
        self.take_wood(&own, used * wood_m3 * n::STEP_YEARS);
    }

    /// Takes `m3` from the blocks `own`: more from full and near ones, never more than
    /// [`Self::most_cut`] of a block.
    fn take_wood(&mut self, own: &[Own], m3: f64) {
        let most = Self::most_cut();
        let mut open: Vec<(usize, f64)> = own
            .iter()
            .map(|o| {
                let near = fmath::exp64(-metres_of(o.cost) / self.reach);
                (o.block as usize, near)
            })
            .collect();
        let mut left = m3;
        for _ in 0..WOOD_ROUNDS {
            let sum: f64 = open.iter().map(|(b, near)| self.wood_m3(*b) * near).sum();
            if sum <= 0.0 || left <= 0.0 {
                return;
            }
            let rate = left / sum;
            let full = |near: f64| rate * near >= most;
            if !open.iter().any(|(_, near)| full(*near)) {
                for (b, near) in open {
                    self.wood[b] *= 1.0 - rate * near;
                }
                return;
            }
            // these blocks give all they can; the others share the rest
            for (b, _) in open.iter().filter(|(_, near)| full(*near)) {
                left -= self.wood_m3(*b) * most;
                self.wood[*b] *= 1.0 - most;
            }
            open.retain(|(_, near)| !full(*near));
        }
    }

    /// The forest of all blocks grows for some years: the exact logistic curve.
    fn grow_wood(&mut self, years: f64) {
        let grow = fmath::exp64(n::REGROWTH * years);
        for (b, wood) in self.wood.iter_mut().enumerate() {
            let full = full_wood(self.ground.wood[b], self.field_share[b]);
            if full <= 0.0 {
                *wood = 0.0;
                continue;
            }
            let v = (*wood / full).clamp(n::REGROWTH_FROM, 1.0);
            *wood = full * v * grow / (1.0 + v * (grow - 1.0));
        }
    }

    /// The share of the forest that is still there, 0 where no forest can grow.
    pub fn forest_left(&self) -> Vec<f32> {
        self.wood
            .iter()
            .zip(&self.ground.wood)
            .zip(&self.field_share)
            .map(|((wood, can), fields)| {
                let full = full_wood(*can, 0.0);
                if full > 0.0 {
                    (wood.min(full_wood(*can, *fields)) / full) as f32
                } else {
                    0.0
                }
            })
            .collect()
    }

    /// People for each km2: the people of a place live where their food grows.
    pub fn density(&self) -> Vec<f32> {
        let mut density = vec![0.0f32; self.ground.len()];
        for (i, t) in self.towns.iter().enumerate().filter(|(_, t)| t.lives()) {
            let own = self.own_within(i, 1.0);
            let food = |o: &Own| self.food(o.block as usize, t.level, 1.0);
            let sum: f64 = own.iter().map(food).sum();
            if sum <= 0.0 {
                density[t.block] = (t.people / self.ground.block_km2) as f32;
                continue;
            }
            for o in own {
                let people = t.people * food(o) / sum;
                density[o.block as usize] = (people / self.ground.block_km2) as f32;
            }
        }
        density
    }

    // ---- The end of a place ------------------------------------------------------------------

    fn end_weak_places(&mut self) -> Result<(), NodeError> {
        let mut ended = false;
        for t in self.towns.iter_mut().filter(|t| t.lives()) {
            if t.people < n::END_GROUPS * self.group {
                t.people = 0.0;
                t.ended = Some(self.year);
                t.sites = None;
                ended = true;
            }
        }
        if ended {
            let living = self.living_blocks();
            self.owners = self.walks.owners(living, self.cancel)?;
            self.own_is_old = true;
            self.renew_too_near();
        }
        Ok(())
    }

    fn living_blocks(&self) -> Vec<(u16, usize)> {
        let all = self.towns.iter().enumerate();
        all.filter(|(_, t)| t.lives())
            .map(|(i, t)| (i as u16, t.block))
            .collect()
    }

    fn renew_too_near(&mut self) {
        self.too_near.fill(false);
        for i in 0..self.towns.len() {
            if self.towns[i].lives() {
                self.keep_away_from(self.towns[i].pos);
            }
        }
    }

    /// No new place nearer to `p` than the distance setting.
    fn keep_away_from(&mut self, p: DVec2) {
        let grid = &self.ground.grid;
        let (w, h) = (i64::from(grid.w), i64::from(grid.h));
        let r = grid.region;
        let first = ((p - self.distance - r.origin) / r.px).floor();
        let last = ((p + self.distance - r.origin) / r.px).ceil();
        for y in (first.y as i64).max(0)..=(last.y as i64).min(h - 1) {
            for x in (first.x as i64).max(0)..=(last.x as i64).min(w - 1) {
                let b = (y * w + x) as usize;
                self.too_near[b] |= self.ground.spot[b].distance(p) < self.distance;
            }
        }
    }

    // ---- New places --------------------------------------------------------------------------

    fn found(&mut self, t: Town) -> Result<(), NodeError> {
        self.walks.add(
            &mut self.owners,
            [(self.towns.len() as u16, t.block)],
            self.cancel,
        )?;
        self.keep_away_from(t.pos);
        self.towns.push(t);
        self.own_is_old = true;
        Ok(())
    }

    fn town(&self, pos: DVec2, block: usize, people: f64) -> Town {
        Town {
            pos,
            block,
            founded: self.year,
            ended: None,
            mother: None,
            drawn: false,
            people,
            level: self.s.start_level.min(self.s.highest_level),
            limit: -1.0,
            scarce: NEED_WATER,
            villages: 1.0,
            sites: None,
        }
    }

    /// Reads the knots of Drawn places: the width is the number of people (1 = a usual group),
    /// `attrs[1]` the founding year, `attrs[2]` the year of Keep places, `attrs[3]` the number of
    /// the mother + 1.
    fn read_drawn(&mut self, g: &Ground) {
        let knots = self.s.drawn_places.paths.iter().flat_map(|c| &c.knots);
        for (knot, k) in knots.enumerate() {
            self.town_of_knot.push(None);
            let on_land = g.land.cell_of(k.pos).filter(|&c| g.land.land[c]);
            let Some(cell) = on_land else {
                self.drawn_in_water += 1;
                continue;
            };
            self.kept_until = self.kept_until.max(f64::from(k.attrs[2]));
            self.drawn.push(Drawn {
                pos: k.pos,
                block: self.ground.grid.block_of(cell),
                people: if k.width > 1.0 {
                    f64::from(k.width)
                } else {
                    self.group
                },
                year: f64::from(k.attrs[1]).max(0.0),
                mother: (k.attrs[3] >= 1.0).then(|| k.attrs[3] as usize - 1),
                knot,
            });
        }
        // the first one stays the first one
        self.drawn
            .sort_by(|a, b| b.year.total_cmp(&a.year).then(b.knot.cmp(&a.knot)));
    }

    /// The drawn places whose year has come.
    fn drawn_places(&mut self) -> Result<(), NodeError> {
        while self.drawn.last().is_some_and(|d| d.year <= self.year) {
            let Some(d) = self.drawn.pop() else { break };
            if self.is_full() {
                break;
            }
            let mut t = self.town(d.pos, d.block, d.people);
            t.drawn = true;
            let mother = d.mother.and_then(|k| *self.town_of_knot.get(k)?);
            if let Some(m) = mother {
                t.mother = Some(m);
                let m = &mut self.towns[m as usize];
                if m.lives() && m.people >= 2.0 * d.people {
                    m.people -= d.people;
                    t.level = m.level;
                }
            }
            self.town_of_knot[d.knot] = Some(self.towns.len() as u32);
            self.found(t)?;
        }
        Ok(())
    }

    /// No more places: the limit, or the numbers of the owners have no more room.
    fn is_full(&mut self) -> bool {
        let living = self.towns.iter().filter(|t| t.lives()).count();
        let full = living >= self.s.max_places || self.towns.len() >= usize::from(u16::MAX);
        self.limit_reached |= full;
        full
    }

    fn first_places(&mut self, village: f64) -> Result<(), NodeError> {
        self.drawn_places()?;
        let auto = self.ground.land_km2 / (n::FIRST_PLACE_VILLAGES * n::VILLAGE_KM2 * village);
        let wanted = match self.s.first_places {
            0 => auto.round().clamp(1.0, n::FIRST_PLACES_MAX) as usize,
            given => given as usize,
        };
        if self.kept_until > 0.0 {
            return Ok(());
        }
        let level = self.s.start_level.min(self.s.highest_level);
        while self.towns.len() < wanted {
            if self.is_full() {
                break;
            }
            let free = FreeGround::of(self, level);
            let all = 0..self.ground.len() as u32;
            let mut sites = self.best_sites(all, level).into_iter();
            let Some((_, b)) = sites.find(|(_, b)| self.feeds(*b, &free).is_some()) else {
                break;
            };
            self.found(self.town(self.ground.spot[b], b, self.group))?;
        }
        Ok(())
    }

    /// The sites among `blocks` that no place is too near to, the best one first.
    fn best_sites(&self, blocks: impl Iterator<Item = u32>, level: u8) -> Vec<(f64, usize)> {
        let site = &self.site[usize::from(level >= LEVEL_IRON)];
        let mut sites: Vec<(f64, usize)> = blocks
            .map(|b| b as usize)
            .filter(|&b| site[b] > 0.0 && !self.too_near[b])
            .map(|b| (site[b], b))
            .collect();
        sites.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        sites
    }

    /// Full places send a group to a free site.
    fn new_places(&mut self) -> Result<(), NodeError> {
        self.drawn_places()?;
        if self.year <= self.kept_until {
            return Ok(());
        }
        let mut mothers: Vec<(f64, usize)> = self
            .towns
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.lives()
                    && t.limit > 0.0
                    && t.people >= n::SEND_AT_LIMIT * t.limit
                    && t.people >= n::SEND_GROUPS * self.group
            })
            .map(|(i, t)| (rounded(t.people / t.limit), i))
            .collect();
        mothers.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut free: Option<(u8, FreeGround)> = None;
        for (_, mother) in mothers {
            if self.is_full() {
                break;
            }
            (self.cancel)()?;
            let level = self.towns[mother].level;
            if self.towns[mother].sites.is_none() {
                self.towns[mother].sites = Some(self.sites_from(mother)?);
            }
            let near = self.towns[mother].sites.iter().flatten().copied();
            let sites = self.best_sites(near, level);
            if sites.is_empty() {
                continue;
            }
            let food = match &free {
                Some((l, f)) if *l == level => f,
                _ => &free.insert((level, FreeGround::of(self, level))).1,
            };
            let Some(block) = self.choose(&sites, food) else {
                continue;
            };
            let pos = self.spot_or_ruin(block);
            let mut t = self.town(pos.0, pos.1, self.group);
            t.mother = Some(mother as u32);
            t.level = level;
            self.towns[mother].people -= self.group;
            self.found(t)?;
            free = None;
        }
        Ok(())
    }

    /// The blocks where a group from this place can settle.
    fn sites_from(&self, mother: usize) -> Result<Vec<u32>, NodeError> {
        let limit = cost_of(n::SEARCH_REACHES * self.reach);
        let mut near = self
            .walks
            .within(self.towns[mother].block, limit, self.cancel)?;
        near.retain(|b| self.site.iter().any(|s| s[*b as usize] > 0.0));
        Ok(near)
    }

    /// The groups that the free food at a site feeds. `None` when one of the needs is too small
    /// for a group: it would end soon, and the next group would come to the same site.
    fn feeds(&self, block: usize, free: &FreeGround) -> Option<f64> {
        let g = &self.ground;
        let [food, wood_m3] = free.around(block, self.reach);
        let enough = n::FREE_FOOD_MIN * self.group;
        let material = n::BUILDING_PEOPLE * f64::from(g.building_value[block]) / n::BUILDING_ENOUGH;
        let lives = food >= enough
            && wood_m3 >= enough * self.wood_need(block)
            && f64::from(g.drink[block]) >= enough
            && material >= enough;
        lives.then_some(food / self.group)
    }

    /// The best of the first sites, when free food counts too.
    fn choose(&self, sites: &[(f64, usize)], free: &FreeGround) -> Option<usize> {
        let mut best: Option<(f64, usize)> = None;
        for &(value, b) in sites.iter().take(n::SITES_COMPARED) {
            let Some(groups) = self.feeds(b, free) else {
                continue;
            };
            let value = value * (groups / n::FREE_FOOD_PLENTY).min(1.0);
            if best.is_none_or(|(v, _)| value > v) {
                best = Some((value, b));
            }
        }
        best.map(|(_, b)| b)
    }

    /// The position of a new place in `block`: on a ruin when one is very near.
    fn spot_or_ruin(&self, block: usize) -> (DVec2, usize) {
        let spot = self.ground.spot[block];
        let near = n::RUIN_REACHES * self.reach;
        let ruin = self
            .towns
            .iter()
            .filter(|t| !t.lives() && t.pos.distance(spot) <= near && !self.is_too_near(t.pos))
            .min_by(|a, b| a.pos.distance(spot).total_cmp(&b.pos.distance(spot)));
        ruin.map_or((spot, block), |t| (t.pos, t.block))
    }

    fn is_too_near(&self, p: DVec2) -> bool {
        let mut living = self.towns.iter().filter(|t| t.lives());
        living.any(|t| t.pos.distance(p) < self.distance)
    }

    /// Numbers of the present year, for the curves.
    pub fn view(&self) -> YearView {
        let living = || self.towns.iter().filter(|t| t.lives());
        let mut scarce = [0; 5];
        // a place that has just begun does not know its needs yet
        for t in living().filter(|t| t.limit >= 0.0) {
            scarce[usize::from(t.scarce)] += 1;
        }
        YearView {
            year: self.year,
            people: living().map(|t| t.people).sum(),
            places: living().count(),
            ruins: self.towns.len() - living().count(),
            largest: living().map(|t| t.people / t.villages).fold(0.0, f64::max),
            scarce,
        }
    }
}

impl Town {
    fn take(&mut self, needs: &Needs) {
        (self.scarce, self.limit) = needs.scarcest();
        self.villages = needs.villages;
    }
}

impl Needs {
    /// The smallest need and its people; the first one of equal ones.
    fn scarcest(&self) -> (u8, f64) {
        let mut least = (NEED_WATER, self.each[0]);
        for (k, v) in self.each.iter().enumerate() {
            if *v < least.1 {
                least = (k as u8, *v);
            }
        }
        least
    }
}

/// People after `years` with the limit `limit`: exact solutions, so long steps are stable.
pub fn people_after(people: f64, limit: f64, rate: f64, years: f64) -> f64 {
    if people <= 0.0 {
        0.0
    } else if people > limit {
        let limit = limit.max(0.0);
        limit + (people - limit) * fmath::exp64(-n::SHRINK * years)
    } else {
        limit / (1.0 + (limit / people - 1.0) * fmath::exp64(-rate * years))
    }
}

/// Wood in a full forest of a block (m3 in each hectare).
fn full_wood(can_grow: f32, field_share: f32) -> f64 {
    n::WOOD_M3_HA * f64::from(can_grow) * (1.0 - n::FIELDS_CLEAR * f64::from(field_share))
}

/// Distance from each block to the nearest fresh water in metres, within 8 %: two passes with
/// the steps 1 and `sqrt(2)`.
fn distance_to_water(g: &WorkGround) -> Vec<f64> {
    let (w, h) = (g.grid.w as usize, g.grid.h as usize);
    let px = g.grid.region.px;
    let side = px * std::f64::consts::SQRT_2;
    let mut d: Vec<f64> = g
        .fresh
        .iter()
        .map(|f| if *f { 0.0 } else { f64::INFINITY })
        .collect();
    let mut pass = |order: &mut dyn Iterator<Item = usize>, back: isize| {
        for i in order {
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            for (dx, dy, m) in [(1, 0, px), (1, 1, side), (0, 1, px), (-1, 1, side)] {
                let (x, y) = (x - dx * back, y - dy * back);
                if (0..w as isize).contains(&x) && (0..h as isize).contains(&y) {
                    d[i] = d[i].min(d[y as usize * w + x as usize] + m);
                }
            }
        }
    };
    pass(&mut (0..w * h), 1);
    pass(&mut (0..w * h).rev(), -1);
    d
}

/// How good each block is for a new place, below Iron and at Iron; 0 = no place here.
fn site_values(g: &WorkGround, reach: f64, seed: u64) -> [Vec<f64>; 2] {
    let water = distance_to_water(g);
    let (w, h) = (g.grid.w as usize, g.grid.h as usize);
    let (near, far) = n::SITE_WATER_REACHES;
    // coal helps only people at Iron
    [&g.wood_value, &g.firewood_value].map(|wood| {
        (0..g.len())
            .map(|b| {
                let (x, y) = (b % w, b / w);
                let at_edge = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
                let can_build = rounded(f64::from(g.site_ground[b])) >= n::SITE_MIN
                    && rounded(f64::from(g.area[b])) >= n::SITE_MIN;
                if at_edge || !can_build || !g.land[b] {
                    return 0.0;
                }
                let least = [
                    g.water_value[b],
                    g.food_value[b],
                    wood[b],
                    g.building_value[b],
                    g.land_value[b],
                ]
                .into_iter()
                .fold(f32::INFINITY, f32::min);
                let value = f64::from(least)
                    * (1.0 + n::SITE_METALS * f64::from(g.metals[b]))
                    * (1.0 + n::SITE_WATER * down(water[b], near * reach, far * reach))
                    * (1.0 + n::SITE_WAYS * f64::from(g.ways[b]));
                let chance = f64::from(hash_unit(seed, SALT_SITE, x as i64, y as i64, 0));
                rounded(value) * (1.0 - n::SITE_CHANCE + 2.0 * n::SITE_CHANCE * chance)
            })
            .collect()
    })
}

/// The food and the wood of all ground that no place uses, as sums along the rows.
struct FreeGround {
    w: i64,
    h: i64,
    px: f64,
    /// Row by row, `w + 1` values: the food and the wood in a year (m3) of all blocks before.
    sums: Vec<[f64; 2]>,
}

impl FreeGround {
    fn of(sim: &Sim, level: u8) -> Self {
        let grid = &sim.ground.grid;
        let w = grid.w as usize;
        let reach = cost_of(sim.reach);
        let cut = Sim::most_cut() / n::STEP_YEARS;
        let mut sums = Vec::with_capacity((w + 1) * grid.h as usize);
        for y in 0..grid.h as usize {
            let mut sum = [0.0; 2];
            sums.push(sum);
            for b in y * w..(y + 1) * w {
                let used = sim.owners.on_foot(b).is_some_and(|o| o.cost <= reach);
                if sim.ground.land[b] && !used {
                    sum[0] += sim.food(b, level, 1.0);
                    sum[1] += sim.wood_m3(b) * cut;
                }
                sums.push(sum);
            }
        }
        Self {
            w: grid.w.into(),
            h: grid.h.into(),
            px: grid.region.px,
            sums,
        }
    }

    /// The free food (people) and wood (m3 in a year) in the circle of `radius` metres.
    fn around(&self, block: usize, radius: f64) -> [f64; 2] {
        let (x, y) = (block as i64 % self.w, block as i64 / self.w);
        let r = radius / self.px;
        let rows = r.floor() as i64;
        let mut found = [0.0; 2];
        for row in (y - rows).max(0)..=(y + rows).min(self.h - 1) {
            let dy = (row - y) as f64;
            let half = (r * r - dy * dy).max(0.0).sqrt().floor() as i64;
            let at = |x: i64| self.sums[(row * (self.w + 1) + x) as usize];
            let (last, first) = (at((x + half + 1).min(self.w)), at((x - half).max(0)));
            for k in 0..2 {
                found[k] += last[k] - first[k];
            }
        }
        found
    }
}
