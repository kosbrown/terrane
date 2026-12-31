//! Ten years of the settlements: needs, trade, people, wood, levels, the end of weak places and new
//! places. The parts of the trade are in [`super::trade`] and [`super::economy`].
//!
//! In a step every place reads the state at the start of the step, so the order of the places
//! never changes a result. Sums run in the order of the blocks.

use super::economy::Work;
use super::ground::{WorkGround, rounded};
use super::model::{
    Ground, LEVEL_BRONZE, LEVEL_FIRST_FARMERS, LEVEL_GATHERERS, LEVEL_IRON, LEVEL_MACHINES,
    NEED_BUILDING, NEED_FOOD, NEED_LAND, NEED_WATER, NEED_WOOD, SettleSettings, YearView,
};
use super::numbers as n;
use super::site::{Sites, can_build, fade};
use super::trade::{Lode, Network};
use super::walk::{Neighbours, Owner, Owners, Walks, cost_of, metres_of};
use crate::geology::rocks::wpos;
use crate::land::{Cancel, reach_m, up};
use glam::DVec2;
use std::collections::{BTreeMap, BTreeSet};
use terrane_core::error::NodeError;
use terrane_core::noise::simplex::simplex2_h;
use terrane_core::noise::value::{Freq, KeyHash, NoiseKey, lattice2};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;

/// Salt of the random numbers.
const SALT_TASTE: u32 = 0x5e77_1e07;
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
    /// The row in My places.
    pub row: Option<u32>,
    /// The place always has this many people.
    pub fixed: Option<f64>,
    /// All people: in the place and in the country around it.
    pub people: f64,
    pub level: u8,
    /// The most people that can live here; less than 0 = not known yet.
    pub limit: f64,
    /// The same for the outputs, known from the first year on.
    pub can_feed: f64,
    pub scarce: u8,
    /// Villages that the place stands for.
    pub villages: f64,
    /// Years of learning.
    pub knowledge: f64,
    /// People that the best fields feed on a km2: less than its level gives when tools are few.
    pub field_people: f64,
    /// The share of the tools that it needs: of bronze, of iron, and of machines.
    pub tools: [f64; 3],
    /// The most people that it ever had, and the years with less than half of them.
    best: f64,
    weak_years: f64,
    /// People that others feed for the work of the place itself.
    pub fed_by_jobs: f64,
    /// People that live from its own fields, also those who buy from it.
    pub farmed: f64,
    /// The blocks where a group from here can settle; filled at the first use.
    sites: Option<Vec<u32>>,
}

impl Town {
    pub fn gathers(&self) -> bool {
        self.level == LEVEL_GATHERERS
    }

    /// Camps of gatherers have no links, no mines and no market.
    pub fn trades(&self) -> bool {
        self.lives() && !self.gathers()
    }

    pub fn lives(&self) -> bool {
        self.ended.is_none()
    }

    /// People in the place itself: those who live from its work, and one village of the country
    /// around it.
    pub fn central(&self) -> f64 {
        if let Some(people) = self.fixed {
            return people;
        }
        let work = self.fed_by_jobs.min(self.people);
        work + (self.people - work) / self.villages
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
pub(super) struct Needs {
    pub each: [f64; 5],
    villages: f64,
}

/// A row of My places that has not begun.
struct Drawn {
    pos: DVec2,
    block: usize,
    fixed: Option<f64>,
    year: f64,
    /// The kept place that the first people come from, by its own number.
    mother: Option<usize>,
    /// The own number of a kept place.
    number: Option<usize>,
    row: usize,
}

/// The state of the simulation in one year.
pub struct Sim<'a> {
    pub ground: WorkGround,
    pub(super) s: &'a SettleSettings,
    pub(super) seed: u64,
    pub(super) cancel: Cancel<'a>,
    pub(super) walks: Walks,
    /// How far people walk for food (m).
    pub reach: f64,
    /// How far gatherers walk for food (m), and the usual distance between two camps (m).
    camp_reach: f64,
    camp_distance: f64,
    /// The usual distance between two places (m); `sites` changes it with the land.
    pub(super) distance: f64,
    /// Villages that a full place stands for.
    villages: f64,
    /// People who found a place, and a camp.
    group: f64,
    camp_group: f64,
    pub year: f64,
    pub towns: Vec<Town>,
    owners: Owners,
    /// The blocks of each place up to the walk for wood, the nearest first.
    own: Vec<Vec<Own>>,
    /// For each place its blocks with fields, best first.
    best_first: Vec<Vec<u32>>,
    own_is_old: bool,
    /// Wood in each block (m3 in each hectare).
    wood: Vec<f64>,
    /// Peat of each block in years of full use.
    peat_years: Vec<f64>,
    /// Ground that is sown in this year.
    pub field_share: Vec<f32>,
    /// The share of the forest that fields and fallow land leave.
    open_to_wood: Vec<f32>,
    pub sites: Sites,
    /// Blocks that are too near to a living place.
    too_near: Vec<bool>,
    /// The same for a new camp, from the other camps; empty when the history has none.
    camp_near: Vec<bool>,
    /// The share of the food in the circle around a site that people can walk to.
    on_foot: BTreeMap<(bool, usize), f64>,
    drawn: Vec<Drawn>,
    /// Deleted places: no place begins near them by itself.
    deleted: Vec<(DVec2, usize)>,
    /// The place of each kept row, by its own number.
    town_of_kept: BTreeMap<usize, u32>,
    /// Up to this year only places of the user begin.
    pub(super) kept_until: Option<f64>,
    /// My places that are not on land.
    pub drawn_in_water: usize,
    pub limit_reached: bool,
    pub net: Network,
    pub(super) neighbours: Vec<Neighbours>,
    pub lodes: Vec<Lode>,
    /// The way from each block to the edge of the map.
    pub(super) edge: Vec<u32>,
    /// Blocks with salt from the sea.
    pub(super) sea_salt: Vec<bool>,
    /// Places with iron from bogs.
    pub(super) bog: Vec<bool>,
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
        // the distance of the user is the smallest one; the usual one lies between the best land
        // and the poorest
        let distance = if s.distance > 0.0 {
            s.distance / n::DISTANCE_BEST
        } else {
            n::DISTANCE_REACHES * reach
        };
        let gatherers = s.start_level == LEVEL_GATHERERS;
        let camp_reach = (n::CAMP_REACHES * reach).min(n::CAMP_REACH_M).max(reach);
        let camp_ground = fmath::powi64(camp_reach / n::CAMP_REACH_M, 2);
        let walks = Walks::new(&ground);
        cancel()?;
        let edge = walks.to_the_edge(cancel)?;
        let wood = ground.wood.iter().map(|w| full_wood(*w)).collect();
        let blocks = ground.len();
        let mut sim = Self {
            owners: walks.owners([], cancel)?,
            sites: Sites::new(&ground, reach, seed, gatherers),
            s,
            seed,
            cancel,
            walks,
            reach,
            distance,
            camp_reach,
            camp_distance: match s.distance > 0.0 {
                true => distance,
                false => n::DISTANCE_REACHES * camp_reach,
            },
            villages: village.max(1.0),
            camp_group: (n::CAMP_GROUP * camp_ground).max(n::GROUP_MIN),
            group: (n::GROUP * village).max(n::GROUP_MIN),
            year: 0.0,
            towns: Vec::new(),
            own: Vec::new(),
            best_first: Vec::new(),
            own_is_old: false,
            wood,
            peat_years: vec![n::PEAT_YEARS; blocks],
            field_share: vec![0.0; blocks],
            open_to_wood: vec![1.0; blocks],
            too_near: vec![false; blocks],
            camp_near: vec![false; if gatherers { blocks } else { 0 }],
            on_foot: BTreeMap::new(),
            drawn: Vec::new(),
            deleted: Vec::new(),
            town_of_kept: BTreeMap::new(),
            kept_until: None,
            drawn_in_water: 0,
            limit_reached: false,
            net: Network::default(),
            neighbours: Vec::new(),
            lodes: Lode::all(g.ore, g.land, &ground),
            edge,
            sea_salt: near_the_sea(&ground, n::SEA_SALT_REACHES * reach),
            bog: Vec::new(),
            ground,
        };
        sim.count_food_of_sites();
        sim.read_drawn(g);
        if s.only_my_places {
            sim.only_my_places()?;
        } else {
            sim.renew_too_near();
            sim.first_places(village)?;
        }
        sim.refresh()?;
        Ok(sim)
    }

    /// Lets ten years pass.
    pub fn step(&mut self) -> Result<(), NodeError> {
        (self.cancel)()?;
        self.renew_own()?;
        let harvest = self.harvest();
        let mut needs: Vec<Needs> = (0..self.towns.len())
            .map(|i| match self.towns[i].lives() {
                true => self.needs(i, harvest),
                false => Needs::NONE,
            })
            .collect();
        let work = self.trade(&mut needs)?;
        let (rate, years) = (n::GROWTH * self.s.growth, n::STEP_YEARS);
        let before: Vec<f64> = self.towns.iter().map(|t| t.people).collect();
        for (i, t) in self.towns.iter_mut().enumerate().filter(|(_, t)| t.lives()) {
            t.take(&needs[i]);
            t.people = t
                .fixed
                .unwrap_or_else(|| people_after(t.people, t.limit, rate, years));
            t.fed_by_jobs = work[i].jobs;
            t.farmed = match t.gathers() {
                true => 0.0,
                false => (t.people - work[i].food_bought).max(0.0) + work[i].food_sent,
            };
        }
        self.use_fields();
        self.use_wood(&before, &work);
        self.learn(&before, &work);
        self.learn_to_farm()?;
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
                (t.scarce, t.can_feed) = needs.scarcest();
                t.villages = needs.villages;
            }
        }
        self.use_fields();
        Ok(())
    }

    // ---- Gatherers ---------------------------------------------------------------------------

    fn reach_at(&self, level: u8) -> f64 {
        match level {
            LEVEL_GATHERERS => self.camp_reach,
            _ => self.reach,
        }
    }

    /// People who found a place at a level.
    fn group_at(&self, level: u8) -> f64 {
        match level {
            LEVEL_GATHERERS => self.camp_group,
            _ => self.group,
        }
    }

    /// Gatherers do not work the ground, so all of it is wild for them.
    fn gathered(&self, block: usize) -> f64 {
        let g = &self.ground;
        g.block_km2 * (n::GATHER_PEOPLE_KM2 * f64::from(g.wild[block]) + f64::from(g.fish[block]))
    }

    /// The food of a block for the people of place `t`.
    fn food_for(&self, t: &Town, block: usize, harvest: f64) -> f64 {
        match t.gathers() {
            true => self.gathered(block),
            false => self.food(block, t.field_people, harvest),
        }
    }

    /// Camps become villages of First farmers after some time, where the ground allows it.
    fn learn_to_farm(&mut self) -> Result<(), NodeError> {
        let mut learned = false;
        let near = cost_of(self.reach);
        for i in 0..self.towns.len() {
            if !self.towns[i].lives() || !self.towns[i].gathers() {
                continue;
            }
            let field = |o: &&Own| self.ground.fields[o.block as usize] >= n::FIRST_FIELD;
            let mut own = self.own[i].iter().take_while(|o| o.cost <= near);
            let can_farm = self.s.highest_level > LEVEL_GATHERERS && own.any(|o| field(&o));
            let t = &mut self.towns[i];
            t.knowledge += n::STEP_YEARS;
            if t.knowledge < 0.0 {
                continue;
            }
            if !can_farm {
                // it looks again in the next step
                t.knowledge = -n::STEP_YEARS;
                continue;
            }
            t.knowledge = 0.0;
            t.level = LEVEL_FIRST_FARMERS;
            t.field_people = n::field_people_km2(LEVEL_FIRST_FARMERS);
            t.farmed = t.people;
            // its needs and its sites are other ones now
            t.limit = -1.0;
            t.sites = None;
            learned = true;
        }
        if learned {
            self.own_is_old = true;
            self.renew_too_near();
        }
        Ok(())
    }

    // ---- Owners ------------------------------------------------------------------------------

    /// The blocks of each place, after a place began or ended.
    fn renew_own(&mut self) -> Result<(), NodeError> {
        if !self.own_is_old {
            return Ok(());
        }
        (self.cancel)()?;
        let limits = [LEVEL_GATHERERS, LEVEL_FIRST_FARMERS]
            .map(|l| cost_of(n::WOOD_REACHES * self.reach_at(l)));
        self.own = vec![Vec::new(); self.towns.len()];
        for block in 0..self.ground.len() {
            let limit =
                |o: &Owner| limits[usize::from(!self.towns[usize::from(o.place)].gathers())];
            if let Some(o) = self.owners.on_foot(block).filter(|o| o.cost <= limit(o)) {
                self.own[usize::from(o.place)].push(Own {
                    cost: o.cost,
                    block: block as u32,
                });
            }
        }
        for own in &mut self.own {
            own.sort_unstable_by_key(|o| (o.cost, o.block));
        }
        self.best_first = (0..self.towns.len()).map(|i| self.best_first(i)).collect();
        self.net.resize(self.towns.len());
        if self.s.trade {
            self.neighbours = self.walks.neighbours(&self.owners);
        }
        let limit = cost_of(n::MINE_REACHES * self.reach);
        for lode in &mut self.lodes {
            lode.find_owner(&self.owners, limit);
        }
        self.bog = (0..self.towns.len())
            .map(|i| {
                let mut near = self.own_within(i, 1.0).iter();
                near.any(|o| self.ground.peat[o.block as usize] >= n::BOG_PEAT)
            })
            .collect();
        self.own_is_old = false;
        Ok(())
    }

    /// The blocks of place `i` up to `reaches` times the reach.
    fn own_within(&self, i: usize, reaches: f64) -> &[Own] {
        let limit = cost_of(reaches * self.reach_at(self.towns[i].level));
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

    /// People that a block feeds, when the best fields feed `field_people` on a km2.
    fn food(&self, block: usize, field_people: f64, harvest: f64) -> f64 {
        let g = &self.ground;
        let fields = f64::from(g.fields[block]);
        g.block_km2
            * (field_people * fields * harvest
                + n::WILD_PEOPLE_KM2 * f64::from(g.wild[block]) * (1.0 - fields)
                + f64::from(g.fish[block]))
    }

    /// Wood for one person in a year (m3).
    pub(super) fn wood_need(&self, block: usize) -> f64 {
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
        let one_km2 = match t.gathers() {
            true => n::VILLAGE_KM2 * fmath::powi64(n::CAMP_REACH_M / n::VILLAGE_REACH_M, 2),
            false => n::VILLAGE_KM2,
        };
        let villages = (near.len() as f64 * g.block_km2 / one_km2).max(1.0);
        let food = near
            .iter()
            .map(|o| self.food_for(t, o.block as usize, harvest))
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
        if t.gathers() {
            // tents need no stone and little room
            each[usize::from(NEED_BUILDING)] = f64::INFINITY;
            each[usize::from(NEED_LAND)] = f64::INFINITY;
        }
        Needs { each, villages }
    }

    // ---- Use of the ground -------------------------------------------------------------------

    /// Each place works its best ground until all its people have food. The very best part is
    /// sown, close together. The rest is fallow, and more of it is forest again farther out.
    fn use_fields(&mut self) {
        self.field_share.fill(0.0);
        self.open_to_wood.fill(1.0);
        for i in 0..self.towns.len() {
            let t = &self.towns[i];
            if !t.lives() {
                continue;
            }
            let (mut hungry, field_people) = (t.farmed, t.field_people);
            // (block, its fields that are worked)
            let mut worked: Vec<(usize, f64)> = Vec::new();
            for &b in &self.best_first[i] {
                if hungry <= 0.0 {
                    break;
                }
                let b = b as usize;
                let food = self.food(b, field_people, 1.0);
                let share = (hungry / food).min(1.0);
                worked.push((b, f64::from(self.ground.fields[b]) * share));
                hungry -= food;
            }
            let all: f64 = worked.iter().map(|w| w.1).sum();
            let mut to_sow = all * n::sown_share(field_people);
            let mut done = 0.0;
            for (b, fields) in worked {
                let sown = to_sow.min(n::SOWN_DENSE * fields);
                to_sow -= sown;
                let near = 1.0 - done / all;
                done += fields;
                let cleared = n::FIELDS_CLEAR * sown + n::FALLOW_CLEARS * near * (fields - sown);
                self.field_share[b] = sown as f32;
                self.open_to_wood[b] = (1.0 - cleared) as f32;
            }
        }
    }

    /// The own ground with fields, best first: good soil near the place. A little noise makes the
    /// edge uneven, because no two farmers think the same of a piece of ground.
    fn best_first(&self, i: usize) -> Vec<u32> {
        let taste = KeyHash::new(NoiseKey::new(self.seed, SALT_TASTE));
        let wave = (n::TASTE_REACHES * self.reach) as f32;
        let wave = Freq::from_period_m(wave).unwrap_or(Freq(1));
        let score = |o: &Own| {
            let at = lattice2(wpos(self.ground.center(o.block as usize)), wave);
            let good = f64::from(self.ground.fields[o.block as usize]);
            let walk = metres_of(o.cost) / self.reach;
            let taste = f64::from(simplex2_h(&taste, &at).v);
            rounded(good + n::TASTE * taste - n::FIELD_WALK * walk)
        };
        let own = self.own_within(i, 1.0).iter();
        let mut best: Vec<(f64, u32, u32)> = own
            .filter(|o| self.ground.fields[o.block as usize] > 0.0)
            .map(|o| (score(o), o.cost, o.block))
            .collect();
        best.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        best.into_iter().map(|b| b.2).collect()
    }

    /// People cut wood and burn peat; the forest grows. `people` is the number at the start of the
    /// step.
    fn use_wood(&mut self, people: &[f64], work: &[Work]) {
        self.grow_wood(n::STEP_YEARS / 2.0);
        for i in 0..self.towns.len() {
            if self.towns[i].lives() {
                self.cut_wood(i, people[i], &work[i]);
            }
        }
        self.grow_wood(n::STEP_YEARS / 2.0);
    }

    fn cut_wood(&mut self, i: usize, people: f64, work: &Work) {
        let need = self.wood_need(self.towns[i].block);
        let (wood_m3, peat) = self.fuel(i);
        let most = wood_m3 + peat * need;
        let burnt = (people - work.wood_bought).max(0.0) + work.wood_sent;
        let wanted = burnt * need + work.charcoal_m3;
        if most <= 0.0 || wanted <= 0.0 {
            return;
        }
        // wood and peat are used in the same proportion
        let used = (wanted / most).min(1.0);
        let own: Vec<Own> = self.own_within(i, n::WOOD_REACHES).to_vec();
        for o in &own {
            let left = &mut self.peat_years[o.block as usize];
            *left = (*left - used * n::STEP_YEARS).max(0.0);
        }
        self.take_wood(
            &own,
            self.reach_at(self.towns[i].level),
            used * wood_m3 * n::STEP_YEARS,
        );
    }

    /// Takes `m3` from the blocks `own`: more from full and near ones, never more than
    /// [`Self::most_cut`] of a block.
    fn take_wood(&mut self, own: &[Own], reach: f64, m3: f64) {
        let most = Self::most_cut();
        let mut open: Vec<(usize, f64)> = own
            .iter()
            .map(|o| {
                let near = fmath::exp64(-metres_of(o.cost) / (n::WOOD_WALK * reach));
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
            let full = full_wood(self.ground.wood[b]) * f64::from(self.open_to_wood[b]);
            if full <= 0.0 {
                *wood = 0.0;
                continue;
            }
            let v = (*wood / full).clamp(n::REGROWTH_FROM, 1.0);
            *wood = full * v * grow / (1.0 + v * (grow - 1.0));
        }
    }

    /// The share of the forest that is still there; 1 where no wood was cut, also where no
    /// forest can grow.
    pub fn forest_left(&self) -> Vec<f32> {
        self.wood
            .iter()
            .zip(&self.ground.wood)
            .zip(&self.open_to_wood)
            .map(|((wood, can), open)| {
                let full = full_wood(*can);
                if full > 0.0 {
                    (wood.min(full * f64::from(*open)) / full) as f32
                } else {
                    1.0
                }
            })
            .collect()
    }

    /// People for each km2: farmers live where their food grows, the others in the place itself.
    pub fn density(&self) -> Vec<f32> {
        let mut density = vec![0.0f64; self.ground.len()];
        for (i, t) in self.towns.iter().enumerate().filter(|(_, t)| t.lives()) {
            let own = self.own_within(i, 1.0);
            let food = |o: &Own| self.food_for(t, o.block as usize, 1.0);
            let sum: f64 = own.iter().map(food).sum();
            let town = match sum > 0.0 {
                true => t.fed_by_jobs.min(t.people),
                false => t.people,
            };
            for o in own.iter().filter(|_| sum > 0.0) {
                density[o.block as usize] += (t.people - town) * food(o) / sum;
            }
            let near = self.own_within(i, n::TOWN_REACHES);
            for o in near {
                density[o.block as usize] += town / near.len() as f64;
            }
        }
        let km2 = self.ground.block_km2;
        density.into_iter().map(|p| (p / km2) as f32).collect()
    }

    // ---- The end of a place ------------------------------------------------------------------

    /// A place ends when too few people are left, or when they leave for a much larger one.
    fn end_weak_places(&mut self) -> Result<(), NodeError> {
        let people: Vec<f64> = self.towns.iter().map(|t| t.people).collect();
        let mut leave = Vec::new();
        // a camp is small, also when it has just become a village
        let group = self.group_at(self.s.start_level).min(self.group);
        for (i, t) in self.towns.iter_mut().enumerate().filter(|(_, t)| t.lives()) {
            t.best = t.best.max(t.people);
            let mut partners = self.net.partners(i);
            let weak = t.people < n::LEAVE_BELOW * t.best
                && partners.any(|(p, _)| people[p] >= n::LEAVE_PARTNER * t.people);
            t.weak_years = if weak {
                t.weak_years + n::STEP_YEARS
            } else {
                0.0
            };
            let ends = t.people < n::END_GROUPS * group || t.weak_years >= n::LEAVE_YEARS;
            if ends && t.fixed.is_none() {
                leave.push(i);
            }
        }
        if leave.is_empty() {
            return Ok(());
        }
        for &i in &leave {
            let t = &mut self.towns[i];
            t.people = 0.0;
            t.ended = Some(self.year);
            t.sites = None;
        }
        for &i in &leave {
            // the last people go to the nearest partner
            let near = self.net.partners(i).filter(|(p, _)| self.towns[*p].lives());
            if let Some((p, _)) = near.min_by_key(|(p, cost)| (*cost, *p))
                && self.towns[p].fixed.is_none()
            {
                self.towns[p].people += people[i];
            }
        }
        self.net.end(|i| self.towns[i].lives());
        let living = self.living_blocks();
        self.owners = self.walks.owners(living, self.cancel)?;
        self.own_is_old = true;
        self.renew_too_near();
        Ok(())
    }

    pub(super) fn living_blocks(&self) -> Vec<(u16, usize)> {
        let all = self.towns.iter().enumerate();
        all.filter(|(_, t)| t.lives())
            .map(|(i, t)| (i as u16, t.block))
            .collect()
    }

    fn renew_too_near(&mut self) {
        self.too_near.fill(false);
        self.camp_near.fill(false);
        for i in 0..self.towns.len() {
            if self.towns[i].lives() {
                let t = &self.towns[i];
                self.keep_away_from(t.pos, t.block, t.gathers());
            }
        }
        let radius = self.deleted_radius();
        for (pos, block) in std::mem::take(&mut self.deleted) {
            self.too_near[block] = true;
            self.mark_near(false, pos, radius, |_, _| radius);
            self.deleted.push((pos, block));
        }
    }

    /// The smallest distance between places in two blocks (m).
    fn apart(&self, a: usize, b: usize) -> f64 {
        self.distance * (self.sites.spacing[a] + self.sites.spacing[b]) / 2.0
    }

    /// Around a deleted place this far (m) no place begins by itself.
    fn deleted_radius(&self) -> f64 {
        self.distance * n::DISTANCE_BEST * n::DELETED_DISTANCES
    }

    /// No new place too near to `p`, a place in `block`.
    fn keep_away_from(&mut self, p: DVec2, block: usize, is_camp: bool) {
        self.mark_near(false, p, self.distance * n::DISTANCE_POOR, |sim, b| {
            sim.apart(block, b)
        });
        if is_camp {
            let far = self.camp_distance * n::DISTANCE_POOR;
            self.mark_near(true, p, far, |sim, b| {
                sim.apart(block, b) * sim.camp_distance / sim.distance
            });
        }
    }

    /// No new place, or no new camp, in the blocks that are nearer to `p` than `least`, which is
    /// `far` at most.
    fn mark_near(&mut self, camps: bool, p: DVec2, far: f64, least: impl Fn(&Self, usize) -> f64) {
        let grid = &self.ground.grid;
        let (w, h) = (i64::from(grid.w), i64::from(grid.h));
        let r = grid.region;
        let first = ((p - far - r.origin) / r.px).floor();
        let last = ((p + far - r.origin) / r.px).ceil();
        for y in (first.y as i64).max(0)..=(last.y as i64).min(h - 1) {
            for x in (first.x as i64).max(0)..=(last.x as i64).min(w - 1) {
                let b = (y * w + x) as usize;
                if self.ground.spot[b].distance(p) < least(self, b) {
                    match camps {
                        true => self.camp_near[b] = true,
                        false => self.too_near[b] = true,
                    }
                }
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
        self.keep_away_from(t.pos, t.block, t.gathers());
        self.towns.push(t);
        self.own_is_old = true;
        Ok(())
    }

    fn town(&self, pos: DVec2, block: usize, people: f64) -> Town {
        let level = self.s.start_level.min(self.s.highest_level);
        Town {
            pos,
            block,
            founded: self.year,
            ended: None,
            mother: None,
            row: None,
            fixed: None,
            people,
            level,
            limit: -1.0,
            can_feed: 0.0,
            scarce: NEED_WATER,
            villages: 1.0,
            knowledge: match level {
                LEVEL_GATHERERS => -n::GATHER_YEARS,
                LEVEL_MACHINES => n::KNOWLEDGE_MACHINES,
                LEVEL_IRON => n::KNOWLEDGE_IRON,
                LEVEL_BRONZE => n::KNOWLEDGE_BRONZE,
                _ => 0.0,
            },
            field_people: n::field_people_km2(level),
            tools: [LEVEL_BRONZE, LEVEL_IRON, LEVEL_MACHINES]
                .map(|l| f64::from(u8::from(level >= l))),
            best: people,
            weak_years: 0.0,
            fed_by_jobs: 0.0,
            farmed: if level == LEVEL_GATHERERS {
                0.0
            } else {
                people
            },
            sites: None,
        }
    }

    /// Reads My places. Two rows with the same own number: the second one is a new place.
    fn read_drawn(&mut self, g: &Ground) {
        let mut numbers = BTreeSet::new();
        for (row, p) in self.s.my_places.iter().enumerate() {
            let number = (p.number > 0).then_some(p.number as usize);
            let is_copy = !p.is_deleted() && number.is_some_and(|n| !numbers.insert(n));
            let [founded, kept, mother] = if is_copy {
                [0; 3]
            } else {
                [p.founded, p.kept, p.mother]
            };
            if p.is_kept() && !is_copy {
                self.kept_until = Some(self.kept_until.unwrap_or(0.0).max(kept.into()));
            }
            let on_land = g.land.cell_of(p.pos).filter(|&c| g.land.land[c]);
            if p.is_deleted() {
                self.deleted
                    .extend(on_land.map(|c| (p.pos, self.ground.grid.block_of(c))));
                continue;
            }
            let Some(cell) = on_land else {
                self.drawn_in_water += 1;
                continue;
            };
            let fixed = p.fixed_people();
            self.drawn.push(Drawn {
                pos: p.pos,
                block: self.ground.grid.block_of(cell),
                fixed,
                year: founded.into(),
                mother: (mother > 0).then_some(mother as usize),
                number: number.filter(|_| !is_copy),
                row,
            });
        }
        // the first one stays the first one
        self.drawn
            .sort_by(|a, b| b.year.total_cmp(&a.year).then(b.row.cmp(&a.row)));
    }

    /// The drawn places whose year has come.
    fn drawn_places(&mut self) -> Result<(), NodeError> {
        while self.drawn.last().is_some_and(|d| d.year <= self.year) {
            let Some(d) = self.drawn.pop() else { break };
            if self.is_full() {
                break;
            }
            let mother = d.mother.and_then(|m| self.town_of_kept.get(&m).copied());
            let start = self.s.start_level.min(self.s.highest_level);
            let level = mother.map_or(start, |m| self.towns[m as usize].level);
            let people = d.fixed.unwrap_or(self.group_at(level));
            let mut t = self.town(d.pos, d.block, people);
            t.row = Some(d.row as u32);
            t.fixed = d.fixed;
            if let Some(m) = mother {
                t.mother = Some(m);
                let m = &mut self.towns[m as usize];
                if m.lives() && m.people >= 2.0 * people {
                    if m.fixed.is_none() {
                        m.people -= people;
                    }
                    t.learn_from(m);
                }
            }
            if let Some(number) = d.number {
                self.town_of_kept.insert(number, self.towns.len() as u32);
            }
            self.found(t)?;
        }
        Ok(())
    }

    /// The map without a history: all rows of My places, as they were in the kept year.
    fn only_my_places(&mut self) -> Result<(), NodeError> {
        self.year = (self.s.years / n::STEP_YEARS).floor() * n::STEP_YEARS;
        self.drawn.sort_by_key(|d| std::cmp::Reverse(d.row));
        while let Some(d) = self.drawn.pop() {
            if self.is_full() {
                break;
            }
            let row = &self.s.my_places[d.row];
            let kept = row.is_kept().then_some(row.kept_people);
            let people = d.fixed.or(kept).unwrap_or(n::OWN_PLACE_PEOPLE);
            // Keep places wrote these people, and nobody changed them
            let is_same = kept.is_some_and(|k| (k - people).abs() < 0.5);
            let mut t = self.town(d.pos, d.block, people);
            t.founded = d.year;
            t.row = Some(d.row as u32);
            t.fixed = Some(people);
            if row.is_kept() && row.level > 0 {
                t.level = (row.level as u8).clamp(LEVEL_GATHERERS, LEVEL_MACHINES);
                t.field_people = match row.field_people > 0.0 {
                    true => row.field_people,
                    false => n::field_people_km2(t.level),
                };
                if is_same {
                    t.people = people + row.around;
                    t.farmed = row.farmed;
                    t.fed_by_jobs = match t.gathers() {
                        true => 0.0,
                        false => (t.people - t.farmed).max(0.0),
                    };
                }
            }
            t.mother = d.mother.and_then(|m| self.town_of_kept.get(&m).copied());
            if people <= 0.0 {
                t.ended = Some(row.kept.into());
            }
            if let Some(number) = d.number {
                self.town_of_kept.insert(number, self.towns.len() as u32);
            }
            self.towns.push(t);
        }
        let living = self.living_blocks();
        self.owners = self.walks.owners(living, self.cancel)?;
        self.own_is_old = true;
        self.renew_own()?;
        if self.s.trade {
            self.link_my_places()?;
        }
        self.cut_forest_of_my_places()
    }

    /// The forest after the years of the setting, when each place always had its present people.
    fn cut_forest_of_my_places(&mut self) -> Result<(), NodeError> {
        self.use_fields();
        let people: Vec<f64> = self.towns.iter().map(|t| t.people).collect();
        let mut year = 0.0;
        while year < self.year {
            (self.cancel)()?;
            self.grow_wood(n::STEP_YEARS / 2.0);
            for (i, people) in people.iter().enumerate() {
                if self.towns[i].lives() && self.towns[i].founded <= year {
                    self.cut_wood(i, *people, &Work::default());
                }
            }
            self.grow_wood(n::STEP_YEARS / 2.0);
            year += n::STEP_YEARS;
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

    /// A site at the edge of good land is worth less than one in the middle of it.
    fn count_food_of_sites(&mut self) {
        let free = FreeGround::of(self, false);
        let plenty = n::FREE_FOOD_PLENTY * self.group;
        let farmers = n::field_people_km2(LEVEL_FIRST_FARMERS);
        for b in 0..self.ground.len() {
            if self.sites.value.iter().any(|v| v[b] > 0.0) {
                let share = (free.around(b, self.reach, farmers)[0] / plenty).min(1.0);
                for v in &mut self.sites.value {
                    v[b] *= share;
                }
            }
        }
        if !self.sites.camps.is_empty() {
            let free = FreeGround::of(self, true);
            let plenty = n::FREE_FOOD_PLENTY * self.camp_group;
            let mut needs = vec![NEED_WATER; self.ground.len()];
            for (b, need) in needs.iter_mut().enumerate() {
                let [food, wood_m3] = free.around(b, self.camp_reach, 0.0);
                self.sites.camps[b] *= rounded((food / plenty).min(1.0));
                *need = self.site_need(b, LEVEL_GATHERERS, food / plenty, [food, wood_m3]);
            }
            self.sites.camp_needs = needs;
        }
    }

    /// The needs of the first group, on a map that nobody could settle.
    pub(super) fn needs_of_nobody(&self) -> Option<Vec<u8>> {
        let level = self.s.start_level.min(self.s.highest_level);
        if !self.towns.is_empty() || level == LEVEL_GATHERERS {
            return None;
        }
        let free = FreeGround::of(self, false);
        let need = |b: usize| {
            let found = free.around(b, self.reach, n::field_people_km2(level));
            self.site_need(b, level, self.ground.food_value[b].into(), found)
        };
        Some((0..self.ground.len()).map(need).collect())
    }

    /// The least food for a group that founds a place, in people.
    fn enough_at(&self, level: u8) -> f64 {
        self.group_at(level)
            * match level {
                LEVEL_GATHERERS => n::CAMP_FOOD_MIN,
                _ => n::FREE_FOOD_MIN,
            }
    }

    /// The people whose houses the ground of a block can give material for.
    fn material(&self, block: usize) -> f64 {
        let value = f64::from(self.ground.building_value[block]);
        n::BUILDING_PEOPLE * value / n::BUILDING_ENOUGH * self.villages
    }

    /// The scarcest need of a new place in `block`. One that keeps a group away is below 0.
    fn site_need(&self, block: usize, level: u8, food_value: f64, found: [f64; 2]) -> u8 {
        let g = &self.ground;
        let camp = level == LEVEL_GATHERERS;
        let [food, wood_m3] = found;
        let enough = self.enough_at(level);
        let value = |value: f64, has: f64, least: f64| match has >= least && value > 0.0 {
            true => value.min(1.0),
            false => (has / least).min(1.0) * 0.5 - 1.0,
        };
        let drink = f64::from(g.drink[block]) * self.villages;
        let needs = [
            (
                NEED_WATER,
                value(g.water_value[block].into(), drink, enough),
            ),
            (NEED_FOOD, value(food_value, food, enough)),
            (
                NEED_WOOD,
                value(
                    g.wood_value[block].into(),
                    wood_m3,
                    enough * self.wood_need(block),
                ),
            ),
            // a camp needs no stone, and only ground where people can build
            (
                NEED_BUILDING,
                match camp {
                    true => 1.0,
                    false => value(g.building_value[block].into(), self.material(block), enough),
                },
            ),
            (
                NEED_LAND,
                match (can_build(g, block), camp) {
                    (false, _) => -1.0,
                    (true, true) => 1.0,
                    (true, false) => value(g.land_value[block].into(), 1.0, 1.0),
                },
            ),
        ];
        // of equal ones the first
        let least = |a: (u8, f64), b: (u8, f64)| if b.1 < a.1 { b } else { a };
        needs.into_iter().reduce(least).map_or(NEED_WATER, |n| n.0)
    }

    /// The map has only camps, or nobody and a start with camps.
    pub(super) fn has_only_camps(&self) -> bool {
        !self.sites.camp_needs.is_empty()
            && self.towns.iter().filter(|t| t.lives()).all(Town::gathers)
    }

    fn first_places(&mut self, village: f64) -> Result<(), NodeError> {
        self.drawn_places()?;
        let auto = self.ground.land_km2 / (n::FIRST_PLACE_VILLAGES * n::VILLAGE_KM2 * village);
        let level = self.s.start_level.min(self.s.highest_level);
        let camps = level == LEVEL_GATHERERS;
        let wanted = match self.s.first_places {
            // gatherers live everywhere, where there is enough food
            0 if camps => self.s.max_places,
            0 => auto.round().clamp(1.0, n::FIRST_PLACES_MAX) as usize,
            given => given as usize,
        };
        if self.kept_until.is_some() {
            return Ok(());
        }
        // the free ground only gets less, so a site that failed once stays out
        let sites = self.best_sites(0..self.ground.len() as u32, level);
        let mut free = FreeGround::of(self, camps);
        for (_, b) in sites {
            if self.towns.len() >= wanted || self.is_full() {
                break;
            }
            if self.is_taken(b, level)
                || (self.feeds(b, &free, level, n::field_people_km2(level))?).is_none()
            {
                continue;
            }
            self.found(self.town(self.ground.spot[b], b, self.group_at(level)))?;
            free = FreeGround::of(self, camps);
        }
        Ok(())
    }

    /// Another place is too near to `block`.
    fn is_taken(&self, block: usize, level: u8) -> bool {
        self.too_near[block] || (level == LEVEL_GATHERERS && self.camp_near[block])
    }

    fn site_values(&self, level: u8) -> &[f64] {
        match level {
            LEVEL_GATHERERS => &self.sites.camps,
            _ => &self.sites.value[usize::from(level >= LEVEL_IRON)],
        }
    }

    /// The sites among `blocks` that no place is too near to, the best one first.
    fn best_sites(&self, blocks: impl Iterator<Item = u32>, level: u8) -> Vec<(f64, usize)> {
        let site = self.site_values(level);
        let mut sites: Vec<(f64, usize)> = blocks
            .map(|b| b as usize)
            .filter(|&b| site[b] > 0.0 && !self.is_taken(b, level))
            .map(|b| (site[b], b))
            .collect();
        sites.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        sites
    }

    /// Full places send a group to a free site.
    fn new_places(&mut self) -> Result<(), NodeError> {
        self.drawn_places()?;
        if self.kept_until.is_some_and(|y| self.year <= y) {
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
                    && t.people >= n::SEND_GROUPS * self.group_at(t.level)
            })
            .map(|(i, t)| (rounded(t.people / t.limit), i))
            .collect();
        mothers.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut free: [Option<FreeGround>; 2] = [None, None];
        for (_, mother) in mothers {
            if self.is_full() {
                break;
            }
            (self.cancel)()?;
            let level = self.towns[mother].level;
            let feeds = self.towns[mother].field_people;
            if self.towns[mother].sites.is_none() {
                self.towns[mother].sites = Some(self.sites_from(mother)?);
            }
            let near = self.towns[mother].sites.iter().flatten().copied();
            let sites = self.best_sites(near, level);
            if sites.is_empty() {
                continue;
            }
            let camps = level == LEVEL_GATHERERS;
            let food = free[usize::from(camps)].get_or_insert_with(|| FreeGround::of(self, camps));
            let Some(block) = self.choose(&sites, food, level, feeds)? else {
                continue;
            };
            let pos = self.spot_or_ruin(block);
            let group = self.group_at(level);
            let mut t = self.town(pos.0, pos.1, group);
            t.mother = Some(mother as u32);
            t.learn_from(&self.towns[mother]);
            if self.towns[mother].fixed.is_none() {
                self.towns[mother].people -= group;
            }
            self.found(t)?;
            free = [None, None];
        }
        Ok(())
    }

    /// The blocks where a group from this place can settle.
    fn sites_from(&self, mother: usize) -> Result<Vec<u32>, NodeError> {
        let limit = cost_of(n::SEARCH_REACHES * self.reach_at(self.towns[mother].level));
        let mut near = self
            .walks
            .within(self.towns[mother].block, limit, self.cancel)?;
        match self.towns[mother].gathers() {
            true => near.retain(|b| self.sites.camps[*b as usize] > 0.0),
            false => near.retain(|b| self.sites.value.iter().any(|s| s[*b as usize] > 0.0)),
        }
        Ok(near)
    }

    /// The groups that the free food at a site feeds. `None` when one of the needs is too small
    /// for a group: it would end soon, and the next group would come to the same site.
    fn feeds(
        &mut self,
        block: usize,
        free: &FreeGround,
        level: u8,
        field_people: f64,
    ) -> Result<Option<f64>, NodeError> {
        let g = &self.ground;
        let camp = level == LEVEL_GATHERERS;
        let [food, wood_m3] = free.around(block, self.reach_at(level), field_people);
        let group = self.group_at(level);
        let enough = self.enough_at(level);
        let lives = food >= enough
            && wood_m3 >= enough * self.wood_need(block)
            && f64::from(g.drink[block]) * self.villages >= enough
            && (camp || self.material(block) >= enough);
        if !lives {
            return Ok(None);
        }
        let (few, usual) = n::FOOD_ON_FOOT;
        let food = food * up(rounded(self.share_on_foot(block, camp)?), few, usual);
        Ok((food >= enough).then_some(food / group))
    }

    /// In steep mountains people cannot walk to all the food in the circle around a site.
    fn share_on_foot(&mut self, block: usize, camp: bool) -> Result<f64, NodeError> {
        if let Some(share) = self.on_foot.get(&(camp, block)) {
            return Ok(*share);
        }
        let food = |b: usize| match camp {
            true => self.gathered(b),
            false => self.food(b, n::field_people_km2(LEVEL_FIRST_FARMERS), 1.0),
        };
        let reach = if camp { self.camp_reach } else { self.reach };
        let grid = &self.ground.grid;
        let (w, h) = (i64::from(grid.w), i64::from(grid.h));
        let (x, y) = (block as i64 % w, block as i64 / w);
        let r = reach / grid.region.px;
        let cells = r.floor() as i64;
        let mut all = 0.0;
        for row in (y - cells).max(0)..=(y + cells).min(h - 1) {
            for col in (x - cells).max(0)..=(x + cells).min(w - 1) {
                let b = (row * w + col) as usize;
                let far = ((row - y).pow(2) + (col - x).pow(2)) as f64;
                if far <= r * r && self.ground.land[b] {
                    all += food(b);
                }
            }
        }
        let near = self.walks.within(block, cost_of(reach), self.cancel)?;
        let walked: f64 = near.iter().map(|b| food(*b as usize)).sum();
        let share = if all > 0.0 {
            (walked / all).min(1.0)
        } else {
            1.0
        };
        self.on_foot.insert((camp, block), share);
        Ok(share)
    }

    /// The best of the first sites, when free food counts too.
    fn choose(
        &mut self,
        sites: &[(f64, usize)],
        free: &FreeGround,
        level: u8,
        field_people: f64,
    ) -> Result<Option<usize>, NodeError> {
        let mut best: Option<(f64, usize)> = None;
        for &(value, b) in sites.iter().take(n::SITES_COMPARED) {
            // the best site is the first one, and free food only makes a site worse
            if best.is_some_and(|(v, _)| value <= v) {
                break;
            }
            let Some(groups) = self.feeds(b, free, level, field_people)? else {
                continue;
            };
            let value = value * (groups / n::FREE_FOOD_PLENTY).min(1.0);
            if best.is_none_or(|(v, _)| value > v) {
                best = Some((value, b));
            }
        }
        Ok(best.map(|(_, b)| b))
    }

    /// The position of a new place in `block`: on a ruin when one is very near.
    fn spot_or_ruin(&self, block: usize) -> (DVec2, usize) {
        let spot = self.ground.spot[block];
        let near = n::RUIN_REACHES * self.reach;
        let ruin = self
            .towns
            .iter()
            .filter(|t| !t.lives() && t.pos.distance(spot) <= near && !self.is_too_near(t))
            .min_by(|a, b| a.pos.distance(spot).total_cmp(&b.pos.distance(spot)));
        ruin.map_or((spot, block), |t| (t.pos, t.block))
    }

    fn is_too_near(&self, ruin: &Town) -> bool {
        let radius = self.deleted_radius();
        if (self.deleted.iter()).any(|(p, _)| p.distance(ruin.pos) < radius) {
            return true;
        }
        let mut living = self.towns.iter().filter(|t| t.lives());
        living.any(|t| t.pos.distance(ruin.pos) < self.apart(t.block, ruin.block))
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
            largest: living().map(Town::central).fold(0.0, f64::max),
            scarce,
        }
    }
}

impl Town {
    /// The first people bring what their mother knows.
    fn learn_from(&mut self, mother: &Self) {
        self.level = mother.level;
        self.field_people = mother.field_people;
        self.knowledge = mother.knowledge;
        self.tools = mother.tools;
    }

    fn take(&mut self, needs: &Needs) {
        (self.scarce, self.limit) = needs.scarcest();
        self.can_feed = self.limit;
        self.villages = needs.villages;
    }
}

impl Needs {
    const NONE: Self = Self {
        each: [0.0; 5],
        villages: 1.0,
    };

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

/// Wood in a full forest without fields (m3 in each hectare).
fn full_wood(can_grow: f32) -> f64 {
    n::WOOD_M3_HA * f64::from(can_grow)
}

/// The food and the wood of all ground that no place uses, as sums along the rows.
struct FreeGround {
    w: i64,
    h: i64,
    px: f64,
    /// Row by row, `w + 1` values: the fields (km2), the people that all other
    /// food feeds, and the wood in a year (m3) of all blocks before.
    sums: Vec<[f64; 3]>,
}

impl FreeGround {
    /// `camps`: the food that gatherers find, and no fields.
    fn of(sim: &Sim, camps: bool) -> Self {
        let grid = &sim.ground.grid;
        let w = grid.w as usize;
        let reach = |place: u16| cost_of(sim.reach_at(sim.towns[usize::from(place)].level));
        let cut = Sim::most_cut() / n::STEP_YEARS;
        let mut sums = Vec::with_capacity((w + 1) * grid.h as usize);
        for y in 0..grid.h as usize {
            let mut sum = [0.0; 3];
            sums.push(sum);
            for b in y * w..(y + 1) * w {
                let used = sim
                    .owners
                    .on_foot(b)
                    .is_some_and(|o| o.cost <= reach(o.place));
                if sim.ground.land[b] && !used {
                    if camps {
                        sum[1] += sim.gathered(b);
                    } else {
                        sum[0] += sim.ground.block_km2 * f64::from(sim.ground.fields[b]);
                        sum[1] += sim.food(b, 0.0, 1.0);
                    }
                    sum[2] += sim.wood_m3(b) * cut;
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
    fn around(&self, block: usize, radius: f64, field_people: f64) -> [f64; 2] {
        let (x, y) = (block as i64 % self.w, block as i64 / self.w);
        let r = radius / self.px;
        let rows = r.floor() as i64;
        let mut found = [0.0; 3];
        for row in (y - rows).max(0)..=(y + rows).min(self.h - 1) {
            let dy = (row - y) as f64;
            let half = (r * r - dy * dy).max(0.0).sqrt().floor() as i64;
            let at = |x: i64| self.sums[(row * (self.w + 1) + x) as usize];
            let (last, first) = (at((x + half + 1).min(self.w)), at((x - half).max(0)));
            for k in 0..3 {
                found[k] += last[k] - first[k];
            }
        }
        [field_people * found[0] + found[1], found[2]]
    }
}

/// The blocks within `far` metres of the sea.
fn near_the_sea(g: &WorkGround, far: f64) -> Vec<bool> {
    let mut near: Vec<f64> = g.sea.iter().map(|s| f64::from(u8::from(*s))).collect();
    fade(g, &mut near, far);
    near.into_iter().map(|v| v > 0.0).collect()
}
