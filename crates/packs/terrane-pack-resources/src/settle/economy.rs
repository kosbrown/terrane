//! The trade of all places in one step: links, centers, income, ore, goods; and what people learn.

use super::model::{
    LEVEL_BRONZE, LEVEL_FIRST_FARMERS, LEVEL_IRON, LEVEL_MACHINES, NEED_BUILDING, NEED_FOOD,
};
use super::model::{NEED_LAND, NEED_WATER, NEED_WOOD};
use super::numbers as n;
use super::step::{Needs, Sim, Town};
use super::trade::{self, GOODS, Stall, arrives};
use super::walk::{NO_WAY, cost_of, metres_of};
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;

/// The needs that can be bought, in the order of the goods.
const BOUGHT: [u8; GOODS] = [NEED_FOOD, NEED_WOOD, NEED_BUILDING];
const KINDS: usize = n::MINERALS.len();
/// People outside the map buy these minerals.
const SOLD_OUTSIDE: [bool; KINDS] = [true, true, true, false, true];

/// What trade and work did for one place in this step, in people if no unit is named.
#[derive(Clone, Copy, Debug, Default)]
pub struct Work {
    /// People that the work for others feeds: the income that was spent, without the barter.
    pub jobs: f64,
    pub food_bought: f64,
    pub food_sent: f64,
    pub wood_bought: f64,
    pub wood_sent: f64,
    /// Wood for the ore in a year.
    pub charcoal_m3: f64,
    /// The share of the need of each mineral that the place gets.
    pub supply: [f64; KINDS],
}

/// The way (m) after which 1/e of a mineral is left on its way to `t`.
fn goes(t: &Town, kind: usize) -> f64 {
    match kind == n::COAL && t.lives() && t.level == LEVEL_MACHINES {
        true => n::COAL_REACH_MACHINES_M,
        false => n::MINERALS[kind].reach_m,
    }
}

/// What one miner of `t` makes of a mineral in a year (kg).
fn miner_kg(t: &Town, kind: usize) -> f64 {
    match kind == n::COAL && t.level == LEVEL_MACHINES {
        true => n::COAL_MINER_MACHINES_KG,
        false => n::MINERALS[kind].miner_kg,
    }
}

impl Sim<'_> {
    /// How strongly the map outside trades with each place, 0 to 1.
    fn doors(&self) -> Vec<f64> {
        let door = |block: usize| {
            let cost = self.edge[block];
            if !self.s.trade || cost == NO_WAY {
                return 0.0;
            }
            let way = fmath::exp64(-metres_of(cost) / n::DOOR_REACH_M);
            let gate = if self.has_gate(block) {
                n::DOOR_GATE
            } else {
                1.0
            };
            (self.s.outside * way * gate).min(1.0)
        };
        self.towns
            .iter()
            .map(|t| if t.trades() { door(t.block) } else { 0.0 })
            .collect()
    }

    fn has_gate(&self, block: usize) -> bool {
        f64::from(self.ground.gate[block]) > n::GATE_MIN
    }

    /// New links from the state at the start of the step.
    fn link(&mut self) -> Result<(), NodeError> {
        let village = fmath::powi64(self.reach / n::VILLAGE_REACH_M, 2).min(1.0);
        let usual = (n::LINK_PEOPLE * village).max(n::LINK_PEOPLE_MIN);
        let mut has_ore = vec![false; self.towns.len()];
        for l in self.lodes.iter().filter(|l| !l.is_empty()) {
            if let Some(o) = l.owner {
                has_ore[o] |= self.towns[o].knowledge >= l.mineral().knowledge;
            }
        }
        let ready: Vec<bool> = (self.towns.iter().zip(&has_ore))
            .map(|(t, ore)| {
                let least = match *ore || self.has_gate(t.block) {
                    true => n::LINK_PEOPLE_MIN,
                    false => usual,
                };
                t.trades() && t.people >= least
            })
            .collect();
        let people: Vec<f64> = self.towns.iter().map(|t| t.people).collect();
        let longest = n::LINK_LONGEST_M.max(n::LINK_LONGEST_DISTANCES * self.distance);
        let year = self.year + n::STEP_YEARS;
        self.net
            .grow(&self.neighbours, &people, &ready, cost_of(longest), year);
        (self.cancel)()?;
        self.net.renew();
        (self.cancel)()
    }

    /// The links of a map without a history: all places that a walk or a boat joins, the large and
    /// near ones first. The trade between two places grows with their people and falls with the
    /// square of the way, and it goes over all links between them.
    pub(super) fn link_my_places(&mut self) -> Result<(), NodeError> {
        let people: Vec<f64> = self.towns.iter().map(|t| t.people).collect();
        let ready: Vec<bool> = self.towns.iter().map(|t| t.trades()).collect();
        // a road goes only along a link on land, so these come first; a boat helps where the way on
        // land is long, or where there is none
        let on_land = self.walks.without_boats();
        let owners = on_land.owners(self.living_blocks(), self.cancel)?;
        for neighbours in [&on_land.neighbours(&owners), &self.neighbours] {
            self.net.grow(neighbours, &people, &ready, NO_WAY - 1, 0.0);
        }
        for i in (0..self.towns.len()).filter(|i| ready[*i]) {
            self.net.look_far(i);
        }
        (self.cancel)()?;
        self.net.renew();
        let pull = |a: usize, b: usize, cost: u32| {
            let metres = metres_of(cost).max(1.0);
            people[a] * people[b] / (metres * metres)
        };
        for l in &mut self.net.links {
            l.flow = pull(l.a as usize, l.b as usize, l.cost);
        }
        for i in 0..self.towns.len() {
            for k in 0..self.net.near[i].len() {
                let near = self.net.near[i][k];
                let flow = pull(i, near.place as usize, near.cost);
                self.net.carry(i, k as u32, flow);
            }
        }
        (self.cancel)()
    }

    /// Links, income, ore and goods. The bought goods are added to `needs`.
    pub(super) fn trade(&mut self, needs: &mut [Needs]) -> Result<Vec<Work>, NodeError> {
        let count = self.towns.len();
        let mut work = vec![Work::default(); count];
        if self.s.trade {
            self.link()?;
        }
        let people: Vec<f64> = self.towns.iter().map(|t| t.people).collect();
        let door = self.doors();
        let miners_income = self.mine(&people, needs, &door, &mut work);
        self.net.links.iter_mut().for_each(|l| l.flow = 0.0);

        // income
        let strength: Vec<f64> = (self.towns.iter().zip(&people))
            .map(|(t, p)| p * (1.0 + n::CENTER_PULL * self.sites.pull[t.block]))
            .collect();
        let center = trade::centers(&self.net, &strength);
        let served = trade::served(&self.net, &center, &strength, &people);
        for (i, c) in center.iter().enumerate() {
            if c.is_none() && self.net.links_of(i) > 0 {
                self.net.look_far(i);
            }
            if let Some(k) = c {
                let customers = people[i] + served[i];
                self.net.carry(i, *k, n::MARKET_INCOME * customers);
            }
        }
        let mut stalls = vec![Stall::default(); count];
        for (i, t) in self.towns.iter().enumerate().filter(|(_, t)| t.lives()) {
            let p = people[i];
            let mut income = n::MARKET_INCOME * served[i] + miners_income[i];
            if self.s.trade && self.has_gate(t.block) {
                income += n::WAY_INCOME * p * f64::from(self.ground.ways[t.block]);
            }
            let linked = self.net.links_of(i) > 0;
            if linked {
                income += n::BARTER * p;
            }
            income -= self.buy_outside(i, p, door[i], income, &mut work[i]);
            let salt = self.sea_salt[t.block] || work[i].supply[n::SALT] >= n::METAL_ENOUGH;
            let each = &mut needs[i].each;
            if salt && t.trades() {
                each[usize::from(NEED_FOOD)] *= n::SALT_FOOD;
            }
            let own = BOUGHT.map(|need| each[usize::from(need)]);
            let fixed = each[usize::from(NEED_WATER)].min(each[usize::from(NEED_LAND)]);
            let need = self.wood_need(t.block);
            let charcoal = if need > 0.0 {
                work[i].charcoal_m3 / need
            } else {
                0.0
            };
            // no end of wood when nobody needs any
            let spare_wood = if own[1].is_finite() {
                own[1] - p - charcoal
            } else {
                0.0
            };
            let offer = match linked {
                true => [
                    (own[0] - p).max(0.0) + n::EXTRA_HARVEST * own[0],
                    spare_wood.max(0.0),
                    (own[2] - p).max(0.0),
                ],
                false => [0.0; GOODS],
            };
            stalls[i] = Stall {
                own,
                target: (n::WANTS * p).min(fixed),
                offer,
                income,
            };
        }

        // goods
        let (traded, deliveries) = trade::exchange(&self.net.routes, &stalls);
        for (buyer, seller, amount) in deliveries {
            self.net.carry(buyer, seller, amount);
        }
        for (i, t) in traded.iter().enumerate() {
            for (g, need) in BOUGHT.into_iter().enumerate() {
                needs[i].each[usize::from(need)] += t.bought[g];
            }
            let w = &mut work[i];
            let barter = if self.net.links_of(i) > 0 {
                n::BARTER * people[i]
            } else {
                0.0
            };
            w.jobs = (t.paid - barter).max(0.0);
            w.food_bought = t.bought[0];
            w.food_sent = t.sent[0];
            w.wood_bought += t.bought[1];
            w.wood_sent = t.sent[1];
        }
        Ok(work)
    }

    /// Metals and salt from outside; gives the income that they cost.
    fn buy_outside(&self, i: usize, people: f64, door: f64, income: f64, w: &mut Work) -> f64 {
        if door <= 0.0 || people <= 0.0 {
            return 0.0;
        }
        let knowledge = self.towns[i].knowledge;
        let has = |w: &Work, k: usize| w.supply[k] >= n::METAL_ENOUGH;
        let mut paid = 0.0;
        let iron = knowledge >= n::KNOWLEDGE_IRON && self.s.highest_level >= LEVEL_IRON;
        let bronze = knowledge >= n::KNOWLEDGE_BRONZE && self.s.highest_level >= LEVEL_BRONZE;
        let mut buy = |kinds: &[usize], w: &mut Work| {
            let brings = |k: usize| door.min(1.0 - w.supply[k]);
            let missing: Vec<(usize, f64)> = (kinds.iter())
                .filter(|k| !has(w, **k))
                .map(|&k| (k, brings(k)))
                .collect();
            let price: f64 = missing
                .iter()
                .map(|(_, b)| n::OUTSIDE_PRICE * people * b)
                .sum();
            let useful = |(k, b): &(usize, f64)| w.supply[*k] + b >= n::METAL_ENOUGH;
            if missing.iter().all(useful) && paid + price <= income {
                paid += price;
                for (k, b) in missing {
                    w.supply[k] += b;
                }
            }
        };
        if iron {
            buy(&[n::IRON], w);
        }
        if bronze && !(iron && has(w, n::IRON)) {
            buy(&[n::COPPER, n::TIN], w);
        }
        if !self.sea_salt[self.towns[i].block] {
            buy(&[n::SALT], w);
        }
        paid
    }

    /// What place `i` needs of a mineral in a year (kg).
    fn demand_kg(&self, i: usize, kind: usize, people: f64) -> f64 {
        let t = &self.towns[i];
        match kind {
            _ if !t.trades() => 0.0,
            n::COAL if t.level < LEVEL_IRON => 0.0,
            n::COAL => people * self.wood_need(t.block) / n::COAL_M3_KG,
            n::SALT if self.sea_salt[t.block] => 0.0,
            _ => people * n::MINERALS[kind].need_kg,
        }
    }

    /// The miners of all places; gives the people that their work feeds. They make what can be sold: to each place from the nearest
    /// seller, and to people outside the map.
    fn mine(
        &mut self,
        people: &[f64],
        needs: &mut [Needs],
        door: &[f64],
        work: &mut [Work],
    ) -> Vec<f64> {
        let count = self.towns.len();
        for (i, w) in work.iter_mut().enumerate() {
            if self.bog.get(i).copied().unwrap_or(false) {
                w.supply[n::IRON] = n::BOG_IRON;
            }
        }
        let mut income = vec![0.0; count];
        for l in &mut self.lodes {
            l.active = false;
            let knows = |o: usize| self.towns[o].knowledge >= l.mineral().knowledge;
            l.known |= l.owner.is_some_and(knows);
        }
        // the most that each place can make of each kind in a year (kg)
        let mut most = vec![[0.0f64; KINDS]; count];
        for l in &self.lodes {
            let works = |o: &usize| self.towns[*o].trades() && l.known && !l.is_empty();
            let Some(o) = l.owner.filter(works) else {
                continue;
            };
            let size = if l.large {
                n::MINERS_LARGE
            } else {
                n::MINERS_SMALL
            };
            let miners = (n::MINERS_SHARE * people[o]).min(size);
            let one = miner_kg(&self.towns[o], l.kind);
            let kg = miners * one * l.richness();
            let kg = kg.min(l.left_kg / n::STEP_YEARS);
            let all = n::MINERS_SHARE * people[o] * one;
            most[o][l.kind] = (most[o][l.kind] + kg).min(all);
        }
        // who buys from whom
        let mut sold = vec![[0.0f64; KINDS]; count];
        let mut to_others = vec![[0.0f64; KINDS]; count];
        let mut buyers: Vec<Vec<Option<(usize, u32)>>> = Vec::with_capacity(KINDS);
        let mut asked = vec![[0.0f64; KINDS]; count];
        for kind in 0..KINDS {
            let sellers: Vec<usize> = (0..count).filter(|&i| most[i][kind] > 0.0).collect();
            if sellers.is_empty() {
                buyers.push(vec![None; count]);
                continue;
            }
            let any = self.towns.iter().map(|t| goes(t, kind)).fold(0.0, f64::max);
            let mut from = self.net.nearest_seller(&sellers, any);
            for (seller, t) in from.iter_mut().zip(&self.towns) {
                let far = |(_, cost): &(usize, u32)| arrives(metres_of(*cost), goes(t, kind)) > 0.0;
                *seller = seller.filter(far);
            }
            for (i, seller) in from.iter().enumerate() {
                if let Some((s, _)) = seller {
                    asked[*s][kind] += self.demand_kg(i, kind, people[i]);
                }
            }
            for s in sellers {
                let own = self.demand_kg(s, kind, people[s]);
                if SOLD_OUTSIDE[kind] {
                    let abroad = n::OUTSIDE_PEOPLE * door[s] * n::MINERALS[kind].need_kg;
                    asked[s][kind] += abroad;
                }
                sold[s][kind] = asked[s][kind].min(most[s][kind]);
                if asked[s][kind] > 0.0 {
                    to_others[s][kind] = 1.0 - own / asked[s][kind];
                }
            }
            buyers.push(from);
        }
        // one place has only so many miners and so much wood
        for i in 0..count {
            let miners = |sold: &[f64; KINDS]| -> f64 {
                (0..KINDS)
                    .map(|k| sold[k] / miner_kg(&self.towns[i], k))
                    .sum()
            };
            let wanted = miners(&sold[i]);
            if wanted <= 0.0 {
                continue;
            }
            let few = (n::MINERS_SHARE * people[i] / wanted).min(1.0);
            sold[i].iter_mut().for_each(|kg| *kg *= few);
            let wood_m3 = |k: usize, kg: f64| kg * n::MINERALS[k].wood_m3;
            let charcoal: f64 = (0..KINDS).map(|k| wood_m3(k, sold[i][k])).sum();
            let need = self.wood_need(self.towns[i].block);
            let spare = (needs[i].each[usize::from(NEED_WOOD)] - people[i]) * need;
            if charcoal > 0.0 && need > 0.0 {
                // the own tools come first; what is sold needs spare wood
                let own: f64 = (0..KINDS)
                    .map(|k| wood_m3(k, sold[i][k] * (1.0 - to_others[i][k])))
                    .sum();
                let share = (spare.max(own) / charcoal).min(1.0);
                for (kg, m) in sold[i].iter_mut().zip(&n::MINERALS) {
                    if m.wood_m3 > 0.0 {
                        *kg *= share;
                    }
                }
                work[i].charcoal_m3 = charcoal * share;
            }
            income[i] = (0..KINDS)
                .map(|k| {
                    let m = &n::MINERALS[k];
                    sold[i][k] / miner_kg(&self.towns[i], k) * m.feeds * to_others[i][k]
                })
                .sum();
        }
        for (kind, from) in buyers.iter().enumerate() {
            for (i, seller) in from.iter().enumerate() {
                let Some((s, cost)) = *seller else { continue };
                if asked[s][kind] > 0.0 {
                    let share = sold[s][kind] / asked[s][kind];
                    let way = arrives(metres_of(cost), goes(&self.towns[i], kind));
                    let supply = &mut work[i].supply[kind];
                    *supply = (*supply + share * way).min(1.0);
                }
            }
        }
        // coal is wood that nobody has to cut
        for (i, w) in work.iter_mut().enumerate() {
            if self.towns[i].lives() && self.towns[i].level >= LEVEL_IRON {
                let coal = w.supply[n::COAL] * people[i];
                needs[i].each[usize::from(NEED_WOOD)] += n::COAL_ROOM * coal;
                w.wood_bought += coal;
            }
        }
        self.empty_the_ground(&most, &sold);
        income
    }

    /// Takes the sold ore out of the ore places.
    fn empty_the_ground(&mut self, most: &[[f64; KINDS]], sold: &[[f64; KINDS]]) {
        let mut left: Vec<[f64; KINDS]> = sold.to_vec();
        for l in &mut self.lodes {
            let Some(o) = l.owner.filter(|_| l.known && !l.is_empty()) else {
                continue;
            };
            debug_assert!(sold[o][l.kind] <= most[o][l.kind] + 1e-6);
            let kg = (left[o][l.kind] * n::STEP_YEARS).min(l.left_kg);
            if kg > 0.0 {
                l.active = true;
                left[o][l.kind] -= kg / n::STEP_YEARS;
                l.left_kg -= kg;
            }
        }
    }

    /// Knowledge and level. Every place reads the knowledge at the start of the step.
    pub(super) fn learn(&mut self, people: &[f64], work: &[Work]) {
        let known: Vec<f64> = self.towns.iter().map(|t| t.knowledge).collect();
        let lasts = fmath::exp64(-n::STEP_YEARS / n::METAL_YEARS);
        for (i, t) in self
            .towns
            .iter_mut()
            .enumerate()
            .filter(|(_, t)| t.trades())
        {
            let links = self.net.links_of(i) as f64;
            let large = (people[i] / t.villages / n::LEARN_LARGE_PEOPLE).min(1.0);
            let linked = (links / n::LEARN_LINKS_FULL).min(1.0);
            let speed = n::LEARN_ALONE + n::LEARN_LARGE * large + n::LEARN_LINKS * linked;
            let best = self
                .net
                .partners(i)
                .map(|(p, _)| known[p])
                .fold(known[i], f64::max);
            let taught = n::LEARN_FROM_OTHERS * (best - known[i]);
            t.knowledge = known[i] + n::STEP_YEARS * (speed + taught);

            // enough new metal, or old metal that is melted again
            let supply = &work[i].supply;
            // machines need coal, many hands, and a way for their goods
            let easy = links > 0.0 || self.ground.ways[t.block] >= n::MACHINES_WAYS;
            let coal = match easy && people[i] >= n::MACHINES_PEOPLE {
                true => supply[n::COAL],
                false => 0.0,
            };
            let new = [supply[n::COPPER].min(supply[n::TIN]), supply[n::IRON], coal];
            for (tools, new) in t.tools.iter_mut().zip(new) {
                *tools *= lasts;
                if new >= n::METAL_ENOUGH {
                    *tools = new.max(*tools);
                }
            }
            // the level that feeds the most people
            let mut best = (
                LEVEL_FIRST_FARMERS,
                n::field_people_km2(LEVEL_FIRST_FARMERS),
            );
            for (level, least, tools) in [
                (LEVEL_BRONZE, n::KNOWLEDGE_BRONZE, t.tools[0]),
                (LEVEL_IRON, n::KNOWLEDGE_IRON, t.tools[1]),
                (
                    LEVEL_MACHINES,
                    n::KNOWLEDGE_MACHINES,
                    t.tools[1].min(t.tools[2]),
                ),
            ] {
                let enough = match t.level == level {
                    true => n::METAL_LEAST,
                    false => n::METAL_ENOUGH,
                };
                if level > self.s.highest_level || t.knowledge < least || tools < enough {
                    continue;
                }
                let farmers = n::field_people_km2(LEVEL_FIRST_FARMERS);
                let part = (tools / n::METAL_ENOUGH).min(1.0);
                let feeds = farmers + part * (n::field_people_km2(level) - farmers);
                if feeds > best.1 {
                    best = (level, feeds);
                }
            }
            (t.level, t.field_people) = best;
        }
    }
}
