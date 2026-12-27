//! The path of a wire (plan 4 "Graph"): a wire goes around the cards it is not attached to.
//!
//! A wire is a chain of pieces from its output port to its input port, in canvas units: curves
//! with level ends, and level lanes past the cards in the way. A card counts with its note line
//! ([`Geometry::block_of`]).
//!
//! 1. A wire with nothing in the box between its two ports is one curve.
//! 2. Otherwise the cards in the way are put in groups by their x range (after Tidy a group is a
//!    column). The wire passes each group on a **lane**: a level line in a free gap of the group,
//!    [`CLEAR`] from every card and [`LANE_GAP`] from the lanes of other output ports. The space
//!    above and below a group is always free, so there is always a lane. Wires from one output
//!    port share a lane.
//! 3. A curve joins the port, the lanes and the other port in the spaces between the groups.
//! 4. A card moved by hand can be so close beside a port, or so far over the next card, that a
//!    group has no such lane. Then a search over the edges of the cards finds the shortest way to
//!    the right, up and down between them; it finds one if there is one.
//!
//! **Why no piece touches a card**: the four control points of a curve stay in the box between
//! its ends, so the curve does too, and so do the straight segments it is drawn with, however few
//! they are. Each box is checked against every card; a card that a box touches joins the cards in
//! the way, and the path is made again.
//!
//! Two cases have no such path and get one plain curve, as a wire always had: a wire that goes
//! backward (its input is left of its output), and cards that leave no way to the right from the
//! output to the input, even at [`TIGHT`] from them (a card right in front of a port). They come
//! from cards moved by hand; Tidy makes neither.
//!
//! The routes depend only on the cards and the wires, not on the zoom and not on the order of the
//! wires in the document. [`Routes`] makes a route again only when something changed in the
//! places that were looked at for it; the result is the same as with every route made again.

use terrane_app_core::state::AppState;
use terrane_core::graph::{Edge, NodeId, PortRef, links};

use crate::card_preview::PreviewModes;
use crate::model::{self, Geometry, Layouts, Side};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

/// Space between a lane and the cards above and below it.
pub const CLEAR: f32 = 8.0;
/// Space between a wire and the cards above and below it when there is no way with [`CLEAR`].
pub const TIGHT: f32 = 2.0;
/// Space between the lanes of two output ports.
pub const LANE_GAP: f32 = 8.0;
/// Least distance of the control points of a curve from its ends (where there is room for it).
const MIN_REACH: f32 = 30.0;
/// The narrowest space a curve goes through; cards closer than this are passed together.
const MIN_CURVE_W: f32 = 8.0;
/// A lane stays level with the lane before it when that moves it by at most this.
const LEVEL: f32 = 24.0;
/// What one more curve costs in a search, as a length up or down.
const BEND: f32 = 32.0;
/// Tolerance of positions.
const EPS: f32 = 1e-3;

/// The path of one wire, canvas units.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    /// The ends of the pieces, from the output port to the input port.
    pts: Vec<[f32; 2]>,
}

impl Route {
    /// One curve from `a` to `b`, whatever is between them.
    pub fn direct(a: [f32; 2], b: [f32; 2]) -> Self {
        Self { pts: vec![a, b] }
    }

    /// The ends of the pieces, from the output port to the input port.
    pub fn points(&self) -> &[[f32; 2]] {
        &self.pts
    }

    /// Whether the wire goes around a card (else it is one curve).
    pub fn has_lanes(&self) -> bool {
        self.pts.len() > 2
    }

    /// The rectangle `[x0, y0, x1, y1]` that holds the whole wire.
    pub fn bounds(&self) -> [f32; 4] {
        model::bounds(self.pieces().map(|(a, b)| piece_bounds(a, b))).unwrap_or_default()
    }

    /// The two ends of each piece.
    fn pieces(&self) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
        self.pts.windows(2).map(|w| (w[0], w[1]))
    }

    /// The level pieces: the x range and the height. A level curve can pass whole columns, so it
    /// counts as well as a lane beside a card.
    fn levels(&self) -> impl Iterator<Item = ([f32; 2], f32)> + '_ {
        self.pieces()
            .filter(|(a, b)| a[1] == b[1])
            .map(|(a, b)| ([a[0], b[0]], a[1]))
    }

    /// The wire as straight segments, `n` for each curve.
    pub fn polyline(&self, n: usize) -> Vec<[f32; 2]> {
        let mut out: Vec<[f32; 2]> = self.pts.first().copied().into_iter().collect();
        for (a, b) in self.pieces() {
            piece_line(a, b, n, &mut out);
        }
        out
    }

    /// The parts of the wire that can be closer than `within` to the point `p`, each as
    /// straight segments.
    pub fn lines_near(&self, p: [f32; 2], within: f32) -> impl Iterator<Item = Vec<[f32; 2]>> {
        self.pieces()
            .filter(move |(a, b)| {
                let r = piece_bounds(*a, *b);
                (0..2).all(|i| p[i] >= r[i] - within && p[i] <= r[i + 2] + within)
            })
            .map(|(a, b)| {
                let mut line = vec![a];
                piece_line(a, b, 16, &mut line);
                line
            })
    }
}

/// The rectangle that holds the piece from `a` to `b`: that of its control points (a backward
/// curve goes past its ends).
fn piece_bounds(a: [f32; 2], b: [f32; 2]) -> [f32; 4] {
    let r = reach(b[0] - a[0]);
    [
        a[0].min(b[0] - r),
        a[1].min(b[1]),
        b[0].max(a[0] + r),
        a[1].max(b[1]),
    ]
}

/// Add the piece from `a` to `b` to the line `out` that ends at `a`: one segment when it is
/// level, else `n`.
fn piece_line(a: [f32; 2], b: [f32; 2], n: usize, out: &mut Vec<[f32; 2]>) {
    let dx = b[0] - a[0];
    if dx <= 0.0 || (b[1] - a[1]).abs() >= EPS {
        let r = reach(dx);
        let xs = [a[0], a[0] + r, b[0] - r, b[0]];
        let ys = [a[1], a[1], b[1], b[1]];
        for i in 1..n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let at = |v: [f32; 4]| v.iter().zip(k).map(|(v, k)| v * k).sum::<f32>();
            out.push([at(xs), at(ys)]);
        }
    }
    out.push(b);
}

/// Distance of the control points of a curve from its ends, for a curve `dx` wide. The control
/// points of a forward curve stay between its ends.
fn reach(dx: f32) -> f32 {
    let d = dx.abs();
    let least = if dx > 0.0 {
        MIN_REACH.min(d)
    } else {
        MIN_REACH
    };
    (d * 0.5).max(least)
}

/// A level part of a wire that has its route.
#[derive(Clone, Copy)]
struct Lane {
    /// The number of its output port.
    port: usize,
    x: [f32; 2],
    y: f32,
}

/// The level parts of the wires that have their routes.
#[derive(Default)]
struct Lanes {
    /// The lanes of each output port.
    of: Vec<Vec<Lane>>,
    /// Every lane, top to bottom.
    all: Vec<Lane>,
}

impl Lanes {
    fn add(&mut self, l: Lane) {
        if self.of.len() <= l.port {
            self.of.resize_with(l.port + 1, Vec::new);
        }
        self.of[l.port].push(l);
        let at = self.all.partition_point(|o| o.y <= l.y);
        self.all.insert(at, l);
    }

    /// The lanes of other ports than `port` that are in the way of a lane at `y` over `x`.
    fn at(&self, port: usize, x: [f32; 2], y: f32) -> impl Iterator<Item = &Lane> {
        let near = LANE_GAP - EPS;
        let first = self.all.partition_point(|l| l.y - y <= -near);
        self.all[first..]
            .iter()
            .take_while(move |l| l.y - y < near)
            .filter(move |l| l.port != port && l.x[0] < x[1] && x[0] < l.x[1])
    }

    /// The first height from `y` on, down or up, that is outside the ranges `taken` and clear of
    /// the lanes of other ports than `port` over `x`.
    fn free_from(
        &self,
        port: usize,
        x: [f32; 2],
        mut y: f32,
        taken: &[[f32; 2]],
        down: bool,
    ) -> f32 {
        let step = if down { LANE_GAP } else { -LANE_GAP };
        loop {
            if let Some(t) = taken.iter().find(|t| t[0] < y && y < t[1]) {
                y = t[usize::from(down)];
            } else if let Some(l) = self.at(port, x, y).next() {
                y = l.y + step;
            } else {
                return y;
            }
        }
    }
}

/// Cards in the way that are passed together.
struct Group {
    x: [f32; 2],
    /// The heights that the cards take, with the space around them; sorted and apart.
    taken: Vec<[f32; 2]>,
}

impl Group {
    fn is_free(&self, y: f32) -> bool {
        self.taken.iter().all(|t| y <= t[0] || y >= t[1])
    }
}

/// Finds routes one after another: a later wire keeps clear of the lanes of the earlier ones.
struct Router {
    /// Every card with its note line, left to right.
    cards: Vec<Card>,
    lanes: Lanes,
    /// What the last route depends on.
    seen: RefCell<Seen>,
}

/// The places that were looked at for a route. The lanes of its own output port count too, at
/// any place.
#[derive(Default)]
struct Seen {
    /// The rectangle that holds every card that was in the way or could have been.
    cards: [f32; 4],
    /// The places where a lane of another output port could have been in the way.
    lanes: Vec<[f32; 4]>,
    /// The rectangle that holds `lanes`.
    all_lanes: [f32; 4],
}

impl Seen {
    /// Whether one of these changed cards and lanes is at a place that was looked at.
    fn any(&self, cards: &[Card], lanes: &[[f32; 4]]) -> bool {
        cards.iter().any(|(_, c)| model::overlaps(self.cards, *c))
            || lanes.iter().any(|l| {
                model::overlaps(self.all_lanes, *l)
                    && self.lanes.iter().any(|s| model::overlaps(*s, *l))
            })
    }
}

/// A node and the place of its card.
type Card = (NodeId, [f32; 4]);

impl Router {
    /// A router for the cards of `geo`, without the card `ignored` (one that is being dragged
    /// onto a wire: the wire must not move away from it).
    fn new(geo: &Geometry<'_>, ignored: Option<NodeId>) -> Self {
        let nodes = &geo.graph().nodes;
        let mut cards: Vec<Card> = Vec::with_capacity(nodes.len());
        cards.extend(
            nodes
                .keys()
                .filter(|id| Some(**id) != ignored)
                .filter_map(|id| Some((*id, geo.block_of(*id)?))),
        );
        cards.sort_by(by_place);
        Self {
            cards,
            lanes: Lanes::default(),
            seen: RefCell::default(),
        }
    }

    /// The route of a wire from the output with the number `port` at `a` to an input at `b`.
    fn route(&mut self, port: usize, a: [f32; 2], b: [f32; 2]) -> Route {
        self.seen.replace(Seen {
            cards: piece_bounds(a, b),
            ..Seen::default()
        });
        let found = [CLEAR, TIGHT]
            .into_iter()
            .filter(|_| a[0] < b[0])
            .find_map(|clear| self.clear_path(port, a, b, clear));
        let route = found.map_or_else(|| Route::direct(a, b), |pts| Route { pts });
        self.add_lanes(port, &route);
        route
    }

    /// Later wires keep clear of the lanes of `route`, from the output port `port`.
    fn add_lanes(&mut self, port: usize, route: &Route) {
        if route.pts[0][0] < route.pts[route.pts.len() - 1][0] {
            for (x, y) in route.levels() {
                self.lanes.add(Lane { port, x, y });
            }
        }
    }

    /// The route depends on the cards in the rectangle `r`, and close above and below it.
    fn see_cards(&self, r: [f32; 4]) {
        let s = &mut self.seen.borrow_mut().cards;
        *s = [
            s[0].min(r[0]),
            s[1].min(r[1] - CLEAR - 1.0),
            s[2].max(r[2]),
            s[3].max(r[3] + CLEAR + 1.0),
        ];
    }

    /// The route depends on the lanes over `x` that are close to the heights from `y0` to `y1`.
    fn see_lanes(&self, x: [f32; 2], y0: f32, y1: f32) {
        let r = [x[0], y0 - LANE_GAP - 1.0, x[1], y1 + LANE_GAP + 1.0];
        let seen = &mut *self.seen.borrow_mut();
        let all = seen.lanes.first().map(|_| seen.all_lanes);
        seen.all_lanes = model::bounds(all.into_iter().chain([r])).unwrap_or(r);
        seen.lanes.push(r);
    }

    /// The path from `a` to `b` that keeps `clear` from each card, above and below; `None` when
    /// there is none.
    fn clear_path(
        &self,
        port: usize,
        a: [f32; 2],
        b: [f32; 2],
        clear: f32,
    ) -> Option<Vec<[f32; 2]>> {
        // only the cards that a piece touches are in the way; each turn adds at least one card
        let mut in_way: Vec<usize> = Vec::new();
        loop {
            let pts = self
                .path(port, a, b, &in_way, clear)
                .or_else(|| self.search(port, a, b, &in_way, clear))?;
            let before = in_way.len();
            for w in pts.windows(2) {
                // the box between the ends of a piece stands for the piece
                let (top, bottom) = (w[0][1].min(w[1][1]), w[0][1].max(w[1][1]));
                let piece = [w[0][0], top, w[1][0], bottom];
                self.see_cards(piece);
                for i in beside(&self.cards, piece[0], piece[2]) {
                    let c = self.cards[i].1;
                    let near = [c[0], c[1] - clear, c[2], c[3] + clear];
                    if model::overlaps(piece, near) {
                        in_way.push(i);
                    }
                }
            }
            // left to right, as the cards are
            in_way.sort_unstable();
            in_way.dedup();
            if in_way.len() == before {
                return Some(pts);
            }
        }
    }

    /// The path from `a` to `b` past the cards `in_way`, one lane for each group of them.
    fn path(
        &self,
        port: usize,
        a: [f32; 2],
        b: [f32; 2],
        in_way: &[usize],
        clear: f32,
    ) -> Option<Vec<[f32; 2]>> {
        let mut pts = vec![a];
        let mut at = a;
        for g in self.groups(in_way, clear) {
            // a group with no room for a curve beside a port is passed at the height of the port
            let at_start = g.x[0] < a[0] + MIN_CURVE_W;
            let at_end = g.x[1] > b[0] - MIN_CURVE_W;
            let x = [
                if at_start { a[0] } else { g.x[0] },
                if at_end { b[0] } else { g.x[1] },
            ];
            let y = match (at_start, at_end) {
                (false, false) => self.lane(port, &g, at, b),
                (true, false) => a[1],
                (false, true) => b[1],
                (true, true) if (a[1] - b[1]).abs() < EPS => a[1],
                (true, true) => return None,
            };
            if !g.is_free(y) {
                return None;
            }
            if x[0] > at[0] {
                pts.push([x[0], y]);
            }
            at = [x[1], y];
            pts.push(at);
        }
        if at[0] < b[0] {
            pts.push(b);
        }
        Some(pts)
    }

    /// The cards `in_way` in groups, left to right; the space between two groups is free of them
    /// and wide enough for a curve.
    fn groups(&self, in_way: &[usize], clear: f32) -> Vec<Group> {
        let mut out: Vec<Group> = Vec::new();
        for i in in_way {
            let c = self.cards[*i].1;
            let taken = [c[1] - clear, c[3] + clear];
            match out.last_mut() {
                Some(g) if c[0] < g.x[1] + MIN_CURVE_W => {
                    g.x[1] = g.x[1].max(c[2]);
                    g.taken.push(taken);
                }
                _ => {
                    let mut all = Vec::with_capacity(16);
                    all.push(taken);
                    out.push(Group {
                        x: [c[0], c[2]],
                        taken: all,
                    });
                }
            }
        }
        for g in &mut out {
            merge(&mut g.taken);
        }
        out
    }

    /// The shortest path from `a` to `b` past the cards `in_way`, where [`Self::path`] has none.
    ///
    /// The edges of the cards cut the space between the ports into strips. From left to right,
    /// the wire goes level through a strip, or goes up or down inside a gap that is free over
    /// the width of a curve. The heights it can take are those of the ports and of the edges of
    /// the cards. So every way past the cards has one of these paths beside it.
    fn search(
        &self,
        port: usize,
        a: [f32; 2],
        b: [f32; 2],
        in_way: &[usize],
        clear: f32,
    ) -> Option<Vec<[f32; 2]>> {
        let cards: Vec<[f32; 4]> = in_way
            .iter()
            .map(|i| self.cards[*i].1)
            .filter(|c| c[0] < b[0] && c[2] > a[0])
            .map(|c| [c[0], c[1] - clear, c[2], c[3] + clear])
            .collect();
        // a curve starts at a port or at the right edge of a card, or where another one ends
        let mut xs = vec![a[0], a[0] + MIN_CURVE_W, b[0]];
        xs.extend(cards.iter().flat_map(|c| [c[0], c[2], c[2] + MIN_CURVE_W]));
        xs.retain(|x| *x >= a[0] && *x <= b[0]);
        sort_out(&mut xs);
        let mut ys = vec![a[1], b[1]];
        for c in &cards {
            // at the edges of the card, and past the lanes that are there
            let past = |y, down| self.lanes.free_from(port, [c[0], c[2]], y, &[], down);
            ys.extend([c[1], past(c[1], false), c[3], past(c[3], true)]);
        }
        sort_out(&mut ys);
        // a card can reach past the ports
        let over = cards
            .iter()
            .fold([a[0], b[0]], |x, c| [x[0].min(c[0]), x[1].max(c[2])]);
        self.see_lanes(over, ys[0], ys[ys.len() - 1]);
        let index = |y: f32| ys.iter().position(|v| *v == y);
        let (start, end) = (index(a[1])?, index(b[1])?);
        // for each strip, the heights that the cards take
        let taken: Vec<Vec<[f32; 2]>> = xs
            .windows(2)
            .map(|x| {
                let there = cards.iter().filter(|c| c[0] < x[1] && c[2] > x[0]);
                let mut taken = there.map(|c| [c[1], c[3]]).collect();
                merge(&mut taken);
                taken
            })
            .collect();
        // the lanes of other ports at each height
        let lanes: Vec<Vec<[f32; 2]>> = ys
            .iter()
            .map(|y| {
                let there = self.lanes.at(port, [a[0], b[0]], *y);
                there.map(|l| l.x).collect()
            })
            .collect();
        // for each edge and height, the least cost to get there and the place before it
        let mut best = vec![vec![(f32::INFINITY, [0; 2]); ys.len()]; xs.len()];
        best[0][start].0 = 0.0;
        for i in 0..taken.len() {
            for j in 0..ys.len() {
                let cost = best[i][j].0;
                if !cost.is_finite() || gap_at(&taken[i], ys[j]).is_none() {
                    continue;
                }
                // level: a strip together with the lane of another port costs its width
                let shared = lanes[j].iter().any(|x| x[0] < xs[i + 1] && xs[i] < x[1]);
                let level = if shared { xs[i + 1] - xs[i] } else { 0.0 };
                if cost + level < best[i + 1][j].0 {
                    best[i + 1][j] = (cost + level, [i, j]);
                }
            }
            // a curve, up or down inside a gap that is free over the first strips with room for it
            let Some(k) = (i + 1..xs.len()).find(|k| xs[*k] - xs[i] >= MIN_CURVE_W - EPS) else {
                continue;
            };
            let mut shut: Vec<[f32; 2]> = taken[i..k].iter().flatten().copied().collect();
            merge(&mut shut);
            let gaps: Vec<Option<[f32; 2]>> = ys.iter().map(|y| gap_at(&shut, *y)).collect();
            // the best start for each height is above it (first sweep) or below it (second)
            for down in [true, false] {
                let mut from: Option<(f32, usize)> = None;
                for n in 0..ys.len() {
                    let j = if down { n } else { ys.len() - 1 - n };
                    if gaps[j].is_none() || from.is_some_and(|(_, f)| gaps[f] != gaps[j]) {
                        from = None;
                    }
                    let to = |f: usize| (ys[f] - ys[j]).abs();
                    if let Some((cost, f)) = from
                        && cost + to(f) + BEND < best[k][j].0
                    {
                        best[k][j] = (cost + to(f) + BEND, [i, f]);
                    }
                    let here = best[i][j].0;
                    let better = from.is_none_or(|(cost, f)| here < cost + to(f));
                    if gaps[j].is_some() && here.is_finite() && better {
                        from = Some((here, j));
                    }
                }
            }
        }
        let mut at = [xs.len() - 1, end];
        if !best[at[0]][at[1]].0.is_finite() {
            return None;
        }
        let mut pts = vec![b];
        while at[0] > 0 {
            at = best[at[0]][at[1]].1;
            let p = [xs[at[0]], ys[at[1]]];
            // one level piece for the strips one after another at the same height
            if let [.., before, last] = pts[..]
                && before[1] == last[1]
                && last[1] == p[1]
            {
                pts.pop();
            }
            pts.push(p);
        }
        pts.reverse();
        widen(&mut pts, &cards);
        Some(pts)
    }

    /// The height of the lane past `g` for a wire that is at `at` and goes to `b`.
    fn lane(&self, port: usize, g: &Group, at: [f32; 2], b: [f32; 2]) -> f32 {
        // where the straight line to the end passes the group
        let t = ((g.x[0] + g.x[1]) * 0.5 - at[0]) / (b[0] - at[0]);
        let line = at[1] + (b[1] - at[1]) * t;
        let want = if (line - at[1]).abs() <= LEVEL {
            at[1]
        } else {
            line
        };
        let nearest = |ys: &mut dyn Iterator<Item = f32>| {
            ys.min_by(|p, q| {
                let d = |y: &f32| (y - want).abs();
                d(p).total_cmp(&d(q)).then(p.total_cmp(q))
            })
        };
        let own = self.lanes.of.get(port).into_iter().flatten();
        let own = own
            .filter(|l| l.x[0] < g.x[1] && g.x[0] < l.x[1])
            .map(|l| l.y);
        if let Some(y) = nearest(&mut own.filter(|y| g.is_free(*y))) {
            return y;
        }
        let free = |down| self.lanes.free_from(port, g.x, want, &g.taken, down);
        let (up, down) = (free(false), free(true));
        self.see_lanes(g.x, up, down);
        nearest(&mut [up, down].into_iter()).unwrap_or(want)
    }
}

/// The places in `cards`, sorted by their left edges, of those that can be over the range from
/// `x0` to `x1` (every card has the same width).
fn beside(cards: &[Card], x0: f32, x1: f32) -> Range<usize> {
    let first = cards.partition_point(|(_, c)| c[0] <= x0 - model::CARD_W - 1.0);
    let over = cards[first..].iter().take_while(|(_, c)| c[0] < x1);
    first..first + over.count()
}

/// Sort `v` and take out the values that are there twice.
fn sort_out(v: &mut Vec<f32>) {
    v.sort_by(f32::total_cmp);
    v.dedup();
}

/// Sort the ranges `taken` and join those that overlap.
fn merge(taken: &mut Vec<[f32; 2]>) {
    taken.sort_by(|p, q| p[0].total_cmp(&q[0]));
    taken.dedup_by(|t, m| {
        let join = t[0] < m[1];
        if join {
            m[1] = m[1].max(t[1]);
        }
        join
    });
}

/// The free gap between the ranges `taken` (sorted and apart) that `y` is in. Where two ranges
/// meet at `y` the gap has no height.
fn gap_at(taken: &[[f32; 2]], y: f32) -> Option<[f32; 2]> {
    let above = taken.partition_point(|t| t[1] <= y);
    let below = taken.get(above);
    let within = below.is_some_and(|t| t[0] < y);
    (!within).then(|| {
        let top = above
            .checked_sub(1)
            .map_or(f32::NEG_INFINITY, |i| taken[i][1]);
        [top, below.map_or(f32::INFINITY, |t| t[0])]
    })
}

/// Make the curves of `pts` as wide as the level pieces beside them and the `cards` allow, first
/// to the right and then to the left. The cards have the space around them.
fn widen(pts: &mut Vec<[f32; 2]>, cards: &[[f32; 4]]) {
    for right in [true, false] {
        // to the left is to the right, seen in a mirror
        let turn = |pts: &mut Vec<[f32; 2]>| {
            pts.reverse();
            pts.iter_mut().for_each(|p| p[0] = -p[0]);
        };
        if !right {
            turn(pts);
        }
        let mut i = 0;
        while i + 2 < pts.len() {
            let (p, q, next) = (pts[i], pts[i + 1], pts[i + 2]);
            if p[1] != q[1] && q[1] == next[1] {
                let y = [p[1].min(q[1]), p[1].max(q[1])];
                let stop = cards
                    .iter()
                    .filter(|c| c[1] < y[1] && y[0] < c[3])
                    .map(|c| if right { c[0] } else { -c[2] })
                    .filter(|x| *x >= q[0])
                    .fold(next[0], f32::min);
                pts[i + 1][0] = stop;
                if stop == next[0] {
                    pts.remove(i + 2);
                }
            }
            i += 1;
        }
        if !right {
            turn(pts);
        }
    }
}

/// The two ends of a wire.
type Ends = ([f32; 2], [f32; 2]);

/// The two ends of wire `e`; `None` for a wire of a port or node that does not exist.
fn ends(geo: &Geometry<'_>, e: &Edge) -> Option<Ends> {
    Some((
        geo.port_pos(&e.from, Side::Out)?,
        geo.port_pos(&e.to, Side::In)?,
    ))
}

/// The two ends of the hidden link `e` of a Send and a Receive node: the input of the Receive
/// is not drawn, so the link ends at the middle of the left edge of its card.
fn link_ends(geo: &Geometry<'_>, e: &Edge) -> Option<Ends> {
    let r = geo.rect_of(e.to.node)?;
    Some((
        geo.port_pos(&e.from, Side::Out)?,
        [r[0], (r[1] + r[3]) * 0.5],
    ))
}

/// The order in which wires get their lanes.
fn order(e: &Edge) -> (NodeId, &str, NodeId, &str, u32) {
    (e.from.node, &e.from.port, e.to.node, &e.to.port, e.slot)
}

/// A route and what it depends on.
struct Made {
    ends: Ends,
    seen: Seen,
    route: Route,
}

/// The routes of all wires and links of a document.
#[derive(Default)]
struct AllMade {
    /// The cards that the routes go around, left to right.
    cards: Vec<Card>,
    /// The wires and after them the hidden links.
    edges: Vec<Edge>,
    /// The number of wires in `edges`.
    wires: usize,
    /// The order in which `edges` get their lanes: the wires first, then the links.
    turn: Vec<usize>,
    /// The number of the output port of each of `edges`.
    ports: Vec<usize>,
    /// The routes of `edges`.
    routes: Vec<Option<Made>>,
}

/// The old and new places of the cards that came, went or moved. Both lists are sorted as in
/// [`Router::cards`].
fn changed_cards(before: &[Card], now: &[Card]) -> Vec<Card> {
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < before.len() || j < now.len() {
        let (p, q) = (before.get(i), now.get(j));
        if p == q {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let old_first = match (p, q) {
            (Some(p), Some(q)) => by_place(p, q).is_lt(),
            (p, _) => p.is_some(),
        };
        if old_first {
            out.extend(p);
            i += 1;
        } else {
            out.extend(q);
            j += 1;
        }
    }
    out
}

/// The order of cards: left to right, then top to bottom.
fn by_place((a, p): &Card, (b, q): &Card) -> Ordering {
    let x = p[0].total_cmp(&q[0]);
    x.then(p[1].total_cmp(&q[1])).then(a.cmp(b))
}

impl AllMade {
    /// The routes of `wires` and `links` around the cards of `geo`. With the same wires and links
    /// as in `old`, a route that no change can reach is taken from there. `same_layouts`: a card
    /// at its old place has its ports at their old places.
    fn new(
        geo: &Geometry<'_>,
        ignored: Option<NodeId>,
        wires: &[Edge],
        links: &[Edge],
        mut old: Self,
        same_layouts: bool,
    ) -> Self {
        let mut router = Router::new(geo, ignored);
        let known = old.wires == wires.len()
            && old.edges.len() == wires.len() + links.len()
            && old.edges.iter().eq(wires.iter().chain(links));
        let moved = if known {
            changed_cards(&old.cards, &router.cards)
        } else {
            let edges: Vec<Edge> = wires.iter().chain(links).cloned().collect();
            let mut turn: Vec<usize> = (0..edges.len()).collect();
            turn.sort_by_key(|i| (*i >= wires.len(), order(&edges[*i])));
            let mut numbers: HashMap<&PortRef, usize> = HashMap::new();
            let ports = edges.iter().map(|e| {
                let next = numbers.len();
                *numbers.entry(&e.from).or_insert(next)
            });
            old = Self {
                ports: ports.collect(),
                cards: Vec::new(),
                wires: wires.len(),
                routes: edges.iter().map(|_| None).collect(),
                edges,
                turn,
            };
            Vec::new()
        };
        // where a lane came, went or moved
        let mut lanes: Vec<[f32; 4]> = Vec::new();
        let mut changed_ports = vec![false; old.edges.len()];
        for i in &old.turn {
            let e = &old.edges[*i];
            let port = old.ports[*i];
            let before = old.routes[*i].take();
            let stays = |n: NodeId| moved.iter().all(|(id, _)| *id != n);
            let ends = match &before {
                Some(m) if same_layouts && stays(e.from.node) && stays(e.to.node) => Some(m.ends),
                _ if *i < wires.len() => ends(geo, e),
                _ => link_ends(geo, e),
            };
            if let Some(m) = &before
                && Some(m.ends) == ends
                && !changed_ports[port]
                && !m.seen.any(&moved, &lanes)
            {
                router.add_lanes(port, &m.route);
                old.routes[*i] = before;
                continue;
            }
            let made = ends.map(|ends| {
                let route = router.route(port, ends.0, ends.1);
                Made {
                    ends,
                    seen: router.seen.take(),
                    route,
                }
            });
            let (was, is) = (
                before.as_ref().map(|m| &m.route),
                made.as_ref().map(|m| &m.route),
            );
            if known && was != is {
                changed_ports[port] = true;
                // a lane that both have is no change
                let levels = |r: Option<&Route>| -> Vec<_> {
                    r.into_iter().flat_map(Route::levels).collect()
                };
                let (was, is) = (levels(was), levels(is));
                let gone = was.iter().filter(|l| !is.contains(l));
                let new = is.iter().filter(|l| !was.contains(l));
                lanes.extend(gone.chain(new).map(|(x, y)| [x[0], *y, x[1], *y]));
            }
            old.routes[*i] = made;
        }
        old.cards = router.cards;
        old
    }

    fn routes(&self) -> impl DoubleEndedIterator<Item = Option<&Route>> + ExactSizeIterator {
        self.routes.iter().map(|m| m.as_ref().map(|m| &m.route))
    }
}

/// The routes of the wires `edges`, in the order of `edges`; `None` for a wire of a port that
/// does not exist.
pub fn routes(geo: &Geometry<'_>, edges: &[Edge]) -> Vec<Option<Route>> {
    let made = AllMade::new(geo, None, edges, &[], AllMade::default(), false);
    made.routes().map(Option::<&Route>::cloned).collect()
}

/// The route of one wire from the output `from` to the input `to`, whether or not the document
/// has that wire (a wire that is only offered).
pub fn route_one(geo: &Geometry<'_>, from: &PortRef, to: &PortRef) -> Option<Route> {
    let a = geo.port_pos(from, Side::Out)?;
    let b = geo.port_pos(to, Side::In)?;
    Some(Router::new(geo, None).route(0, a, b))
}

/// The number of times a wire goes under a card (or its note line) that it is not attached to.
pub fn under_cards<'a>(
    geo: &Geometry<'_>,
    wires: impl IntoIterator<Item = (&'a Edge, &'a Route)>,
) -> usize {
    let cards = Router::new(geo, None).cards;
    wires.into_iter().map(|(e, r)| under(&cards, e, r)).sum()
}

/// The number of `cards` that the wire `e` goes under and is not attached to.
fn under(cards: &[Card], e: &Edge, r: &Route) -> usize {
    let mut found: Vec<NodeId> = Vec::new();
    for (a, b) in r.pieces() {
        let piece = piece_bounds(a, b);
        let mut line = Vec::new();
        for (id, c) in &cards[beside(cards, piece[0], piece[2])] {
            let own = *id == e.from.node || *id == e.to.node;
            if own || !model::overlaps(piece, *c) || found.contains(id) {
                continue;
            }
            if line.is_empty() {
                line.push(a);
                piece_line(a, b, 16, &mut line);
            }
            if line.windows(2).any(|w| crosses(w[0], w[1], *c)) {
                found.push(*id);
            }
        }
    }
    found.len()
}

/// Whether the segment from `a` to `b` passes through the inside of `r`.
fn crosses(a: [f32; 2], b: [f32; 2], r: [f32; 4]) -> bool {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for i in 0..2 {
        let (lo, hi) = (r[i] + EPS, r[i + 2] - EPS);
        let d = b[i] - a[i];
        if d.abs() < f32::EPSILON {
            if a[i] <= lo || a[i] >= hi {
                return false;
            }
            continue;
        }
        let (p, q) = ((lo - a[i]) / d, (hi - a[i]) / d);
        t0 = t0.max(p.min(q));
        t1 = t1.min(p.max(q));
    }
    t0 < t1
}

/// What the routes of a document depend on.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    document: u64,
    revision: u64,
    open: BTreeSet<NodeId>,
    previews: PreviewModes,
    wanted: Vec<(NodeId, String)>,
    ignored: Option<NodeId>,
}

/// The routes of the open document. They are made again only when the document, the open cards
/// or the previews change, not when the view moves.
#[derive(Default)]
pub struct Routes {
    key: Option<Key>,
    made: AllMade,
    /// The layouts of the cards of `made`, and the types of their nodes.
    layouts: Layouts,
    types: BTreeMap<NodeId, String>,
    built: u64,
}

impl Routes {
    /// Whether the routes are those of the document as it is, with these cards open and these
    /// previews.
    fn shows(&self, app: &AppState, open: &BTreeSet<NodeId>, previews: &PreviewModes) -> bool {
        self.key.as_ref().is_some_and(|k| {
            k.document == app.document_generation()
                && k.revision == app.doc.revision()
                && k.open == *open
                && k.previews == *previews
                && k.wanted == app.ui.graph_ports
        })
    }

    /// The layouts of the cards that the routes were made with; `None` when something changed
    /// since then.
    pub fn layouts(
        &self,
        app: &AppState,
        open: &BTreeSet<NodeId>,
        previews: &PreviewModes,
    ) -> Option<&Layouts> {
        self.shows(app, open, previews).then_some(&self.layouts)
    }

    /// Make the routes again if something they depend on changed. `ignored` is a card without
    /// wires that is being dragged: wires do not go around it, so it can be dropped on one.
    pub fn update(
        &mut self,
        app: &AppState,
        open: &BTreeSet<NodeId>,
        previews: &PreviewModes,
        ignored: Option<NodeId>,
    ) {
        let (document, revision) = (app.document_generation(), app.doc.revision());
        let wanted = &app.ui.graph_ports;
        let same = self.shows(app, open, previews)
            && self.key.as_ref().is_some_and(|k| k.ignored == ignored);
        if same {
            return;
        }
        let g = &app.doc.project.graph;
        // the card that opens under a held wire is left folded here: no port moves when a card
        // opens, and the other wires do not jump while the wire is held
        let mut geo = Geometry::new(g, app.registry(), previews)
            .with_open(open, None)
            .with_wanted(wanted);
        // the layout of a card depends on its type, its wires and how it is shown, not on its
        // place: while a card moves, the layouts stay
        let shown_alike = self.key.as_ref().is_some_and(|k| {
            k.document == document
                && k.open == *open
                && k.previews == *previews
                && k.wanted == *wanted
        });
        let types = g.nodes.iter().map(|(id, n)| (id, &n.type_id));
        let same_types = types.clone().eq(self.types.iter());
        if !same_types {
            self.types = types.map(|(id, t)| (*id, t.clone())).collect();
        }
        let same_layouts =
            shown_alike && same_types && self.made.edges[..self.made.wires] == g.edges;
        if same_layouts {
            geo = geo.with_layouts(std::mem::take(&mut self.layouts));
        }
        let old = std::mem::take(&mut self.made);
        let hidden = links::hidden_edges(g);
        self.made = AllMade::new(&geo, ignored, &g.edges, &hidden, old, same_layouts);
        self.layouts = geo.into_layouts();
        self.built += 1;
        self.key = Some(Key {
            document,
            revision,
            open: open.clone(),
            previews: previews.clone(),
            wanted: wanted.clone(),
            ignored,
        });
    }

    /// The wires `edges` of the document with their routes.
    pub fn wires_of<'a>(
        &'a self,
        edges: &'a [Edge],
    ) -> impl DoubleEndedIterator<Item = (&'a Edge, &'a Route)> {
        edges
            .iter()
            .zip(self.made.routes().take(self.made.wires))
            .filter_map(|(e, r)| Some((e, r?)))
    }

    /// The hidden links of Send and Receive nodes with their routes.
    pub fn links(&self) -> impl Iterator<Item = (&Edge, &Route)> {
        let all = self.made.edges.iter().zip(self.made.routes());
        all.skip(self.made.wires).filter_map(|(e, r)| Some((e, r?)))
    }

    /// The bounds of the wires that go around a card.
    pub fn lane_bounds(&self) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.made
            .routes()
            .take(self.made.wires)
            .flatten()
            .filter(|r| r.has_lanes())
            .map(Route::bounds)
    }

    /// The number of times a wire or a hidden link goes under a card it is not attached to. A
    /// card that is being dragged and that the wires do not go around does not count.
    pub fn wires_under_cards(&self) -> usize {
        // only a script asks for this: it is not a cost of the frames
        let wires = self.made.edges.iter().zip(self.made.routes());
        wires
            .filter_map(|(e, r)| Some(under(&self.made.cards, e, r?)))
            .sum()
    }

    /// How many times the routes were made.
    pub fn built(&self) -> u64 {
        self.built
    }
}
