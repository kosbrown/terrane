//! Who trades with whom, what goes over the links, and the ore.
//!
//! All goods are counted in people. Every number of another place is the one at the start of the
//! step, and all lists have a fixed order, so the order of the places never changes a result.

use super::ground::WorkGround;
use super::numbers::{self as n, Mineral};
use super::walk::{NO_WAY, Neighbours, Owners, cost_of, metres_of};
use crate::geology::OrePlace;
use crate::land::Land;
use glam::DVec2;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};
use terrane_core::ops::fmath;

/// Food, wood and building material: the goods of [`exchange`].
pub const GOODS: usize = 3;
/// No link: the start of a way.
const START: u32 = u32::MAX;

/// Two places that trade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub a: u32,
    pub b: u32,
    pub cost: u32,
    pub by_boat: bool,
    pub first_year: f64,
    /// People that this link feeds or serves in this step.
    pub flow: f64,
}

/// A place near another one on the links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Near {
    pub place: u32,
    pub cost: u32,
    /// The last link of the way, and the place before this one in the same list.
    link: u32,
    before: u32,
}

/// A buyer and one of its sellers.
#[derive(Clone, Copy, Debug)]
pub struct Route {
    cost: u32,
    buyer: u32,
    seller: u32,
    /// Number in the list of the places near the buyer.
    near: u32,
    /// The share of each good that arrives.
    keep: [f64; GOODS],
}

/// The end of a link that a place sees.
#[derive(Clone, Copy, Debug)]
struct Way {
    to: u32,
    cost: u32,
    link: u32,
}

/// All links, and what follows from them.
#[derive(Default)]
pub struct Network {
    pub links: Vec<Edge>,
    ways: Vec<Vec<Way>>,
    /// The nearest places on the links for each place, the nearest first.
    pub near: Vec<Vec<Near>>,
    pub routes: Vec<Route>,
    /// Places that look farther, for a center and for sellers: no stronger place is near them.
    looks_far: Vec<bool>,
    /// Places that have begun to look farther since the last [`Network::renew`].
    new_far: Vec<usize>,
    /// Pairs with a good way over the other links.
    refused: BTreeSet<(u16, u16)>,
    changed: bool,
}

/// Work memory of the searches: the best cost of each place, [`NO_WAY`] = not seen.
struct Search {
    cost: Vec<u32>,
    seen: Vec<u32>,
    heap: BinaryHeap<Reverse<(u32, u32, u32, u32)>>,
}

impl Search {
    fn new(places: usize) -> Self {
        Self {
            cost: vec![NO_WAY; places],
            seen: Vec::new(),
            heap: BinaryHeap::new(),
        }
    }

    fn see(&mut self, place: u32, cost: u32, link: u32, before: u32) {
        let known = &mut self.cost[place as usize];
        if cost < *known {
            if *known == NO_WAY {
                self.seen.push(place);
            }
            *known = cost;
            self.heap.push(Reverse((cost, place, link, before)));
        }
    }

    fn clear(&mut self) {
        for place in self.seen.drain(..) {
            self.cost[place as usize] = NO_WAY;
        }
        self.heap.clear();
    }
}

impl Network {
    pub fn links_of(&self, place: usize) -> usize {
        self.ways.get(place).map_or(0, Vec::len)
    }

    /// The places at the other ends of the links of `place`.
    pub fn partners(&self, place: usize) -> impl Iterator<Item = (usize, u32)> {
        let ways = self.ways.get(place).into_iter().flatten();
        ways.map(|w| (w.to as usize, w.cost))
    }

    /// Room for new places.
    pub fn resize(&mut self, places: usize) {
        self.ways.resize(places, Vec::new());
        self.near.resize(places, Vec::new());
        self.looks_far.resize(places, false);
    }

    /// The strongest places look farther from the next step on.
    pub fn look_far(&mut self, place: usize) {
        if !self.looks_far[place] {
            self.looks_far[place] = true;
            self.new_far.push(place);
        }
    }

    /// The links of ended places end too.
    pub fn end(&mut self, lives: impl Fn(usize) -> bool) {
        let before = self.links.len();
        self.links
            .retain(|l| lives(l.a as usize) && lives(l.b as usize));
        if self.links.len() == before {
            return;
        }
        self.ways.iter_mut().for_each(Vec::clear);
        for i in 0..self.links.len() {
            self.join(i);
        }
        self.refused.clear();
        self.changed = true;
    }

    fn join(&mut self, link: usize) {
        let l = self.links[link];
        for (from, to) in [(l.a, l.b), (l.b, l.a)] {
            self.ways[from as usize].push(Way {
                to,
                cost: l.cost,
                link: link as u32,
            });
        }
    }

    /// Links begin between neighbours when no way over the present links is nearly as short.
    pub fn grow(
        &mut self,
        neighbours: &[Neighbours],
        people: &[f64],
        ready: &[bool],
        longest: u32,
        year: f64,
    ) {
        let ends = |c: &Neighbours| (usize::from(c.a), usize::from(c.b));
        let mut new: Vec<(f64, Neighbours)> = neighbours
            .iter()
            .filter(|c| {
                let (a, b) = ends(c);
                c.cost <= longest
                    && ready[a]
                    && ready[b]
                    && !self.refused.contains(&(c.a, c.b))
                    && !self.ways[a].iter().any(|w| w.to as usize == b)
            })
            .map(|c| {
                let (a, b) = ends(c);
                let cost = f64::from(c.cost.max(1));
                (people[a] * people[b] / (cost * cost), *c)
            })
            .collect();
        new.sort_unstable_by(|x, y| {
            let numbers = |c: &Neighbours| (c.a, c.b);
            y.0.total_cmp(&x.0).then(numbers(&x.1).cmp(&numbers(&y.1)))
        });
        let mut search = Search::new(self.ways.len());
        for (_, c) in new {
            let detour = f64::from(c.cost) * n::LINK_DETOUR;
            if self.has_way(&mut search, c.a.into(), c.b.into(), detour as u32) {
                self.refused.insert((c.a, c.b));
                continue;
            }
            self.links.push(Edge {
                a: c.a.into(),
                b: c.b.into(),
                cost: c.cost,
                by_boat: c.by_boat,
                first_year: year,
                flow: 0.0,
            });
            self.join(self.links.len() - 1);
            self.changed = true;
        }
    }

    fn has_way(&self, search: &mut Search, from: u32, to: u32, limit: u32) -> bool {
        search.see(from, 0, START, START);
        let mut found = false;
        while let Some(Reverse((cost, place, ..))) = search.heap.pop() {
            if place == to {
                found = true;
                break;
            }
            if cost > search.cost[place as usize] {
                continue;
            }
            for w in &self.ways[place as usize] {
                let next = cost.saturating_add(w.cost);
                if next <= limit {
                    search.see(w.to, next, w.link, START);
                }
            }
        }
        search.clear();
        found
    }

    /// Finds the nearest places and the sellers again after a link began or ended.
    pub fn renew(&mut self) {
        let far = std::mem::take(&mut self.new_far);
        let old: Vec<usize> = match std::mem::take(&mut self.changed) {
            true => (0..self.ways.len()).collect(),
            false if far.is_empty() => return,
            false => far,
        };
        let limit = cost_of(2.0 * n::GOODS_REACH_M.into_iter().fold(0.0, f64::max));
        let limit = limit.max(cost_of(n::CENTER_LONGEST_M));
        let mut search = Search::new(self.ways.len());
        for from in old {
            let mut near = std::mem::take(&mut self.near[from]);
            near.clear();
            if !self.ways[from].is_empty() {
                let most = match self.looks_far[from] {
                    true => n::SELLERS_FAR,
                    false => n::SELLERS,
                };
                self.nearest(&mut search, from as u32, (limit, most), &mut near);
            }
            self.near[from] = near;
        }
        self.routes.clear();
        for (buyer, near) in self.near.iter().enumerate() {
            for (k, s) in near.iter().enumerate() {
                let keep = n::GOODS_REACH_M.map(|reach| arrives(metres_of(s.cost), reach));
                if keep.iter().any(|k| *k > 0.0) {
                    self.routes.push(Route {
                        cost: s.cost,
                        buyer: buyer as u32,
                        seller: s.place,
                        near: k as u32,
                        keep,
                    });
                }
            }
        }
        self.routes
            .sort_unstable_by_key(|r| (r.cost, r.buyer, r.seller));
    }

    /// The nearest places up to a cost and a number.
    fn nearest(
        &self,
        search: &mut Search,
        from: u32,
        (limit, most): (u32, usize),
        out: &mut Vec<Near>,
    ) {
        search.see(from, 0, START, START);
        while let Some(Reverse((cost, place, link, before))) = search.heap.pop() {
            if cost > search.cost[place as usize] {
                continue;
            }
            let here = if place == from {
                START
            } else {
                out.push(Near {
                    place,
                    cost,
                    link,
                    before,
                });
                if out.len() == most {
                    break;
                }
                out.len() as u32 - 1
            };
            for w in &self.ways[place as usize] {
                let next = cost.saturating_add(w.cost);
                if next <= limit && w.to != from {
                    search.see(w.to, next, w.link, here);
                }
            }
        }
        search.clear();
    }

    /// The nearest one of `sellers` for each place, with the cost of the way.
    pub fn nearest_seller(&self, sellers: &[usize], reach_m: f64) -> Vec<Option<(usize, u32)>> {
        let limit = cost_of(2.0 * reach_m);
        let mut best: Vec<(u32, u32)> = vec![(NO_WAY, 0); self.ways.len()];
        let mut heap = BinaryHeap::new();
        for &s in sellers {
            best[s] = (0, s as u32);
            heap.push(Reverse((0u32, s as u32, s as u32)));
        }
        while let Some(Reverse((cost, seller, place))) = heap.pop() {
            if (cost, seller) != best[place as usize] {
                continue;
            }
            for w in &self.ways[place as usize] {
                let next = (cost.saturating_add(w.cost), seller);
                if next.0 <= limit && next < best[w.to as usize] {
                    best[w.to as usize] = next;
                    heap.push(Reverse((next.0, seller, w.to)));
                }
            }
        }
        best.into_iter()
            .map(|(cost, s)| (cost != NO_WAY).then_some((s as usize, cost)))
            .collect()
    }

    /// Adds `amount` to all links on the way from `place` to number `near` of its list.
    pub fn carry(&mut self, place: usize, near: u32, amount: f64) {
        let mut at = near;
        while at != START {
            let step = self.near[place][at as usize];
            self.links[step.link as usize].flow += amount;
            at = step.before;
        }
    }
}

/// The share of a good that arrives after `metres`; nothing goes farther than twice its reach.
pub fn arrives(metres: f64, reach_m: f64) -> f64 {
    if metres > 2.0 * reach_m {
        0.0
    } else {
        fmath::exp64(-metres / reach_m)
    }
}

/// The center of each place: a stronger place where its people go to the market. `None` = none.
/// `strength` is what draws people. The value is the number in the list `near`.
pub fn centers(net: &Network, strength: &[f64]) -> Vec<Option<u32>> {
    net.near
        .iter()
        .enumerate()
        .map(|(i, near)| {
            let mut best: Option<(f64, u32)> = None;
            for (k, other) in near.iter().enumerate() {
                let s = strength[other.place as usize];
                if s < n::CENTER_LARGER * strength[i] || s <= 0.0 {
                    continue;
                }
                let pull = s * fmath::exp64(-metres_of(other.cost) / n::CENTER_REACH_M);
                if best.is_none_or(|(p, _)| pull > p) {
                    best = Some((pull, k as u32));
                }
            }
            best.map(|(_, k)| k)
        })
        .collect()
}

/// People that each place serves: its children, the children of these, and so on.
pub fn served(net: &Network, center: &[Option<u32>], strength: &[f64], people: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..center.len()).filter(|&i| center[i].is_some()).collect();
    // a center is always stronger than its children, so these are done first
    order.sort_unstable_by(|a, b| strength[*a].total_cmp(&strength[*b]).then(a.cmp(b)));
    let mut served = vec![0.0; center.len()];
    for i in order {
        if let Some(k) = center[i] {
            let to = net.near[i][k as usize].place as usize;
            served[to] += people[i] + served[i];
        }
    }
    served
}

/// What a place wants to buy and can sell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stall {
    /// People that its own food, wood and building material are enough for.
    pub own: [f64; GOODS],
    /// It buys no more than for this many people.
    pub target: f64,
    pub offer: [f64; GOODS],
    /// People that others feed for its work.
    pub income: f64,
}

/// What came and went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Traded {
    pub bought: [f64; GOODS],
    pub sent: [f64; GOODS],
    pub paid: f64,
}

/// One delivery: buyer, number of the seller in the list `near`, people that it feeds.
pub type Delivery = (usize, u32, f64);

/// Everybody lifts the lowest good first, as far as the income goes.
fn wants(s: &Stall) -> [f64; GOODS] {
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| s.own[*a].total_cmp(&s.own[*b]).then(a.cmp(b)));
    let mut level = s.own[order[0]];
    let (mut left, mut price) = (s.income, 0.0);
    for k in 0..GOODS {
        price += n::GOODS_PRICE[order[k]];
        let next = order.get(k + 1).map_or(f64::INFINITY, |g| s.own[*g]);
        let next = next.min(s.target);
        if next <= level {
            continue;
        }
        let cost = (next - level) * price;
        if cost >= left {
            level += left / price;
            break;
        }
        left -= cost;
        level = next;
    }
    s.own.map(|own| (level - own).max(0.0))
}

/// Buyers and sellers in the order of `routes`, the shortest first.
pub fn exchange(routes: &[Route], stalls: &[Stall]) -> (Vec<Traded>, Vec<Delivery>) {
    let mut want: Vec<[f64; GOODS]> = stalls.iter().map(wants).collect();
    let mut offer: Vec<[f64; GOODS]> = stalls.iter().map(|s| s.offer).collect();
    let mut traded = vec![Traded::default(); stalls.len()];
    let mut deliveries = Vec::new();
    for r in routes {
        let (b, s) = (r.buyer as usize, r.seller as usize);
        let mut sum = 0.0;
        for g in 0..GOODS {
            let arrive = want[b][g].min(offer[s][g] * r.keep[g]);
            if arrive <= 0.0 {
                continue;
            }
            let sent = arrive / r.keep[g];
            want[b][g] -= arrive;
            offer[s][g] = (offer[s][g] - sent).max(0.0);
            traded[b].bought[g] += arrive;
            traded[b].paid += arrive * n::GOODS_PRICE[g];
            traded[s].sent[g] += sent;
            sum += arrive;
        }
        if sum > 0.0 {
            deliveries.push((b, r.near, sum));
        }
    }
    (traded, deliveries)
}

/// An ore place in the simulation.
#[derive(Clone, Debug)]
pub struct Lode {
    pub pos: DVec2,
    pub class: u16,
    /// Number in [`n::MINERALS`].
    pub kind: usize,
    block: usize,
    pub large: bool,
    first_kg: f64,
    pub left_kg: f64,
    /// The place that works it.
    pub owner: Option<usize>,
    pub known: bool,
    pub active: bool,
}

impl Lode {
    /// The ore places on the land.
    pub fn all(ore: &[OrePlace], land: &Land, g: &WorkGround) -> Vec<Self> {
        ore.iter()
            .filter_map(|o| {
                let kind = n::MINERALS.iter().position(|m| m.class == o.class)?;
                let block = g.block_at(land, o.pos).filter(|b| g.land[*b])?;
                let m = &n::MINERALS[kind];
                let tonnes = match o.tonnes {
                    known if known >= 0.0 => known,
                    _ if o.large => n::ENDLESS_TONNES,
                    _ => m.small_tonnes,
                };
                Some(Self {
                    pos: o.pos,
                    class: o.class,
                    kind,
                    block,
                    large: o.large,
                    first_kg: tonnes * 1000.0,
                    left_kg: tonnes * 1000.0,
                    owner: None,
                    known: false,
                    active: false,
                })
            })
            .collect()
    }

    /// The nearest place works it, when the walk is not too long.
    pub fn find_owner(&mut self, owners: &Owners, limit: u32) {
        let near = owners.on_foot(self.block).filter(|o| o.cost <= limit);
        self.owner = near.map(|o| usize::from(o.place));
    }

    pub fn mineral(&self) -> &'static Mineral {
        &n::MINERALS[self.kind]
    }

    pub fn is_empty(&self) -> bool {
        self.left_kg <= n::LAST_ORE * self.first_kg
    }

    /// How much a miner finds, 0 to 1: less when only poor ore is left.
    pub fn richness(&self) -> f64 {
        if self.first_kg <= 0.0 {
            return 0.0;
        }
        (self.left_kg / (n::RICH_ORE * self.first_kg)).min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(a: u16, b: u16, metres: f64) -> Neighbours {
        Neighbours {
            a,
            b,
            cost: cost_of(metres),
            by_boat: false,
        }
    }

    fn net(places: usize, pairs: &[Neighbours]) -> Network {
        let mut net = Network::default();
        net.resize(places);
        let (people, ready) = (vec![300.0; places], vec![true; places]);
        net.grow(pairs, &people, &ready, cost_of(25_000.0), 10.0);
        net.renew();
        net
    }

    /// The third side of a flat triangle is hardly shorter than the other two.
    #[test]
    fn no_link_beside_a_good_way() {
        let flat = net(
            3,
            &[pair(0, 1, 3000.0), pair(1, 2, 3000.0), pair(0, 2, 5500.0)],
        );
        assert_eq!(flat.links.len(), 2);
        let even = net(
            3,
            &[pair(0, 1, 3000.0), pair(1, 2, 3000.0), pair(0, 2, 3000.0)],
        );
        assert_eq!(even.links.len(), 3);
        assert_eq!(net(2, &[pair(0, 1, 30_000.0)]).links.len(), 0);
    }

    #[test]
    fn the_nearest_places_come_first_and_the_way_is_known() {
        let mut net = net(
            4,
            &[pair(0, 1, 2000.0), pair(1, 2, 3000.0), pair(2, 3, 4000.0)],
        );
        let near: Vec<_> = net.near[0].iter().map(|n| (n.place, n.cost)).collect();
        assert_eq!(near, [(1, 20_000), (2, 50_000), (3, 90_000)]);
        net.carry(0, 1, 7.0);
        let flow: Vec<f64> = net.links.iter().map(|l| l.flow).collect();
        assert_eq!(flow, [7.0, 7.0, 0.0]);
        net.end(|i| i != 3);
        net.renew();
        assert_eq!((net.links.len(), net.near[0].len()), (2, 2));
    }

    #[test]
    fn all_people_are_served_once() {
        let net = net(
            4,
            &[pair(0, 1, 2000.0), pair(1, 2, 3000.0), pair(2, 3, 4000.0)],
        );
        let people = [100.0, 200.0, 900.0, 300.0];
        let center = centers(&net, &people);
        assert_eq!(center[2], None);
        let served = served(&net, &center, &people, &people);
        assert_eq!(served[2], 600.0);
        assert!(served.iter().zip(&people).all(|(s, p)| *s <= 1500.0 - p));
    }

    #[test]
    fn an_exchange_keeps_the_sums() {
        let net = net(3, &[pair(0, 1, 2000.0), pair(1, 2, 9000.0)]);
        let seller = |food: f64, wood: f64| Stall {
            own: [900.0, 900.0, 2000.0],
            target: 500.0,
            offer: [food, wood, 0.0],
            income: 50.0,
        };
        let town = Stall {
            own: [500.0, 550.0, 2000.0],
            target: 1000.0,
            offer: [0.0; GOODS],
            income: 300.0,
        };
        let stalls = [seller(120.0, 500.0), town, seller(200.0, 30.0)];
        let (traded, deliveries) = exchange(&net.routes, &stalls);
        let t = traded[1];
        assert!(t.paid <= town.income + 1e-9);
        let paid = t.bought[0] * n::GOODS_PRICE[0] + t.bought[1] * n::GOODS_PRICE[1];
        assert!((t.paid - paid).abs() < 1e-9);
        for g in 0..GOODS {
            let arrive = traded[0].sent[g] * arrives(2000.0, n::GOODS_REACH_M[g])
                + traded[2].sent[g] * arrives(9000.0, n::GOODS_REACH_M[g]);
            assert!((arrive - t.bought[g]).abs() < 1e-9);
            assert!(traded[0].sent[g] <= stalls[0].offer[g] + 1e-9);
            assert!(traded[2].sent[g] <= stalls[2].offer[g] + 1e-9);
        }
        // the lowest good first, then both together
        assert!(500.0 + t.bought[0] <= 550.0 + t.bought[1] + 1e-9);
        assert!(!deliveries.is_empty());
    }

    #[test]
    fn a_place_wants_as_much_as_its_income_buys() {
        let s = Stall {
            own: [100.0, 200.0, 5000.0],
            target: 400.0,
            offer: [0.0; GOODS],
            income: 165.0,
        };
        // 100 for food alone, then 1.3 for each person
        let [food, wood, material] = wants(&s);
        assert!((food - 150.0).abs() < 1e-9 && (wood - 50.0).abs() < 1e-9);
        assert_eq!(material, 0.0);
        let rich = Stall { income: 1e9, ..s };
        assert_eq!(wants(&rich), [300.0, 200.0, 0.0]);
    }
}
