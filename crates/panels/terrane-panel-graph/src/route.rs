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
//!
//! **Why no piece touches a card**: the four control points of a curve stay in the box between
//! its ends, so the curve does too, and so do the straight segments it is drawn with, however few
//! they are. Each box is checked against every card; a card that a box touches joins the cards in
//! the way, and the path is made again.
//!
//! Two cases have no such path and get one plain curve, as a wire always had: a wire that goes
//! backward (its input is left of its output), and a card so close beside a port that no curve
//! fits between them. They come from cards moved by hand; Tidy makes neither.
//!
//! The routes depend only on the cards and the wires, not on the zoom and not on the order of the
//! wires in the document.

use terrane_app_core::state::AppState;
use terrane_core::graph::{Edge, NodeId, PortRef, links};

use crate::card_preview::PreviewModes;
use crate::model::{self, Geometry, Side};
use std::collections::BTreeSet;

/// Space between a lane and the cards above and below it.
pub const CLEAR: f32 = 8.0;
/// Space between the lanes of two output ports.
pub const LANE_GAP: f32 = 8.0;
/// Least distance of the control points of a curve from its ends (where there is room for it).
const MIN_REACH: f32 = 30.0;
/// The narrowest space a curve goes through; cards closer than this are passed together.
const MIN_CURVE_W: f32 = 8.0;
/// A lane stays level with the lane before it when that moves it by at most this.
const LEVEL: f32 = 24.0;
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
        let points = self.pts.windows(2).flat_map(|w| {
            // the control points: a backward curve goes past its ends
            let r = reach(w[1][0] - w[0][0]);
            [w[0], [w[0][0] + r, w[0][1]], [w[1][0] - r, w[1][1]], w[1]]
        });
        model::bounds(points.map(|p| [p[0], p[1], p[0], p[1]])).unwrap_or_default()
    }

    /// The wire as straight segments, `n` for each curve.
    pub fn polyline(&self, n: usize) -> Vec<[f32; 2]> {
        let n = n.max(1);
        let mut out: Vec<[f32; 2]> = self.pts.first().copied().into_iter().collect();
        for w in self.pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            let dx = b[0] - a[0];
            if dx > 0.0 && (b[1] - a[1]).abs() < EPS {
                out.push(b);
                continue;
            }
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
            out.push(b);
        }
        out
    }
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

/// A level part of a wire that has its route: its output port and where it is.
struct Lane {
    port: PortRef,
    x: [f32; 2],
    y: f32,
}

/// Cards in the way that are passed together.
struct Group {
    x: [f32; 2],
    /// The heights that the cards take, with [`CLEAR`] around them; sorted and apart.
    taken: Vec<[f32; 2]>,
}

impl Group {
    fn is_free(&self, y: f32) -> bool {
        self.taken.iter().all(|t| y <= t[0] || y >= t[1])
    }

    /// The free gaps, top to bottom; the first and the last have no end.
    fn gaps(&self) -> Vec<[f32; 2]> {
        let mut lo = f32::NEG_INFINITY;
        let mut out = Vec::with_capacity(self.taken.len() + 1);
        for t in &self.taken {
            out.push([lo, t[0]]);
            lo = t[1];
        }
        out.push([lo, f32::INFINITY]);
        out
    }
}

/// Finds routes one after another: a later wire keeps clear of the lanes of the earlier ones.
pub struct Router {
    /// Every card with its note line, left to right.
    cards: Vec<[f32; 4]>,
    lanes: Vec<Lane>,
}

impl Router {
    /// A router for the cards of `geo`, without the card `ignored` (one that is being dragged
    /// onto a wire: the wire must not move away from it).
    pub fn new(geo: &Geometry<'_>, ignored: Option<NodeId>) -> Self {
        let nodes = &geo.graph().nodes;
        let mut cards: Vec<[f32; 4]> = nodes
            .keys()
            .filter(|id| Some(**id) != ignored)
            .filter_map(|id| geo.block_of(*id))
            .collect();
        cards.sort_by(|p, q| p[0].total_cmp(&q[0]));
        Self {
            cards,
            lanes: Vec::new(),
        }
    }

    /// The route of a wire from the output `port` at `a` to an input at `b`.
    pub fn route(&mut self, port: &PortRef, a: [f32; 2], b: [f32; 2]) -> Route {
        if b[0] <= a[0] {
            return Route::direct(a, b);
        }
        // the cards between the two ports (every card has the same width)
        let first = self
            .cards
            .partition_point(|c| c[0] <= a[0] - model::CARD_W - 1.0);
        let end = self.cards.partition_point(|c| c[0] < b[0]);
        // only the cards that a piece touches are in the way; each turn adds at least one card
        let mut in_way: Vec<usize> = Vec::new();
        loop {
            let Some(pts) = self.path(port, a, b, &in_way) else {
                return Route::direct(a, b);
            };
            let touched: Vec<usize> = (first..end)
                .filter(|i| !in_way.contains(i) && touches(&pts, self.cards[*i]))
                .collect();
            if touched.is_empty() {
                // a level curve can pass other columns: later wires keep clear of it too
                let level = pts.windows(2).filter(|w| w[0][1] == w[1][1]);
                self.lanes.extend(level.map(|w| Lane {
                    port: port.clone(),
                    x: [w[0][0], w[1][0]],
                    y: w[0][1],
                }));
                return Route { pts };
            }
            in_way.extend(touched);
        }
    }

    /// The path from `a` to `b` past the cards `in_way`.
    fn path(
        &self,
        port: &PortRef,
        a: [f32; 2],
        b: [f32; 2],
        in_way: &[usize],
    ) -> Option<Vec<[f32; 2]>> {
        let mut pts = vec![a];
        let mut at = a;
        for g in self.groups(in_way) {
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
    fn groups(&self, in_way: &[usize]) -> Vec<Group> {
        let mut cards: Vec<[f32; 4]> = in_way.iter().map(|i| self.cards[*i]).collect();
        cards.sort_by(|p, q| p[0].total_cmp(&q[0]).then(p[1].total_cmp(&q[1])));
        let mut out: Vec<Group> = Vec::new();
        for c in cards {
            let taken = [c[1] - CLEAR, c[3] + CLEAR];
            match out.last_mut() {
                Some(g) if c[0] < g.x[1] + MIN_CURVE_W => {
                    g.x[1] = g.x[1].max(c[2]);
                    g.taken.push(taken);
                }
                _ => out.push(Group {
                    x: [c[0], c[2]],
                    taken: vec![taken],
                }),
            }
        }
        for g in &mut out {
            g.taken.sort_by(|p, q| p[0].total_cmp(&q[0]));
            let mut merged: Vec<[f32; 2]> = Vec::with_capacity(g.taken.len());
            for t in &g.taken {
                match merged.last_mut() {
                    Some(m) if t[0] < m[1] => m[1] = m[1].max(t[1]),
                    _ => merged.push(*t),
                }
            }
            g.taken = merged;
        }
        out
    }

    /// The height of the lane past `g` for a wire that is at `at` and goes to `b`.
    fn lane(&self, port: &PortRef, g: &Group, at: [f32; 2], b: [f32; 2]) -> f32 {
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
        let beside = |l: &&Lane| l.x[0] < g.x[1] && g.x[0] < l.x[1];
        let (own, others): (Vec<&Lane>, Vec<&Lane>) = self
            .lanes
            .iter()
            .filter(beside)
            .partition(|l| l.port == *port);
        if let Some(y) = nearest(&mut own.iter().map(|l| l.y).filter(|y| g.is_free(*y))) {
            return y;
        }
        let clear = |y: &f32| others.iter().all(|l| (l.y - y).abs() >= LANE_GAP - EPS);
        let gaps = g.gaps();
        let mut free = gaps.iter().flat_map(|gap| {
            let next_to = others.iter().flat_map(|l| [l.y - LANE_GAP, l.y + LANE_GAP]);
            next_to
                .filter(|y| *y >= gap[0] && *y <= gap[1])
                .chain([want.clamp(gap[0], gap[1])])
                .filter(clear)
        });
        // above the group and above every lane beside it there is always a free height
        nearest(&mut free).unwrap_or(want)
    }
}

/// Whether a piece of the path `pts` comes closer than [`CLEAR`] to `card`, above, below or on
/// it. The box between the ends of a piece stands for the piece.
fn touches(pts: &[[f32; 2]], card: [f32; 4]) -> bool {
    let near = [card[0], card[1] - CLEAR, card[2], card[3] + CLEAR];
    pts.windows(2).any(|w| {
        let piece = [w[0][0], w[0][1].min(w[1][1]), w[1][0], w[0][1].max(w[1][1])];
        model::overlaps(piece, near)
    })
}

/// The two ends of wire `e`; `None` for a wire of a port or node that does not exist.
fn ends(geo: &Geometry<'_>, e: &Edge) -> Option<([f32; 2], [f32; 2])> {
    Some((
        geo.port_pos(&e.from, Side::Out)?,
        geo.port_pos(&e.to, Side::In)?,
    ))
}

/// The two ends of the hidden link `e` of a Send and a Receive node: the input of the Receive
/// is not drawn, so the link ends at the middle of the left edge of its card.
fn link_ends(geo: &Geometry<'_>, e: &Edge) -> Option<([f32; 2], [f32; 2])> {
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

type Ends = Option<([f32; 2], [f32; 2])>;

fn route_all(
    router: &mut Router,
    edges: &[Edge],
    ends: impl Fn(&Edge) -> Ends,
) -> Vec<Option<Route>> {
    let mut turn: Vec<usize> = (0..edges.len()).collect();
    turn.sort_by(|i, j| order(&edges[*i]).cmp(&order(&edges[*j])));
    let mut out = vec![None; edges.len()];
    for i in turn {
        let e = &edges[i];
        out[i] = ends(e).map(|(a, b)| router.route(&e.from, a, b));
    }
    out
}

/// The routes of the wires `edges`, in the order of `edges`; `None` for a wire of a port that
/// does not exist.
pub fn routes(geo: &Geometry<'_>, edges: &[Edge]) -> Vec<Option<Route>> {
    route_all(&mut Router::new(geo, None), edges, |e| ends(geo, e))
}

/// The route of one wire from the output `from` to the input `to`, whether or not the document
/// has that wire (a wire that is only offered).
pub fn route_one(geo: &Geometry<'_>, from: &PortRef, to: &PortRef) -> Option<Route> {
    let a = geo.port_pos(from, Side::Out)?;
    let b = geo.port_pos(to, Side::In)?;
    Some(Router::new(geo, None).route(from, a, b))
}

/// The number of times a wire goes under a card (or its note line) that it is not attached to.
pub fn under_cards<'a>(
    geo: &Geometry<'_>,
    wires: impl IntoIterator<Item = (&'a Edge, &'a Route)>,
) -> usize {
    let mut cards: Vec<(NodeId, [f32; 4])> = geo
        .graph()
        .nodes
        .keys()
        .filter_map(|id| Some((*id, geo.block_of(*id)?)))
        .collect();
    cards.sort_by(|p, q| p.1[0].total_cmp(&q.1[0]));
    let mut n = 0;
    for (e, r) in wires {
        let bounds = r.bounds();
        let first = cards.partition_point(|(_, c)| c[0] <= bounds[0] - model::CARD_W - 1.0);
        let end = cards.partition_point(|(_, c)| c[0] < bounds[2]).max(first);
        let mut line = None;
        n += cards[first..end]
            .iter()
            .filter(|(id, _)| *id != e.from.node && *id != e.to.node)
            .filter(|(_, c)| {
                // a level wire has no height
                bounds[0] < c[2] && c[0] < bounds[2] && bounds[1] < c[3] && c[1] < bounds[3]
            })
            .filter(|(_, c)| {
                line.get_or_insert_with(|| r.polyline(16))
                    .windows(2)
                    .any(|w| crosses(w[0], w[1], *c))
            })
            .count();
    }
    n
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
    wires: Vec<Option<Route>>,
    links: Vec<(Edge, Route)>,
    under_cards: usize,
    built: u64,
}

impl Routes {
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
        let same = self.key.as_ref().is_some_and(|k| {
            k.document == document
                && k.revision == revision
                && k.ignored == ignored
                && k.open == *open
                && k.previews == *previews
                && k.wanted == *wanted
        });
        if same {
            return;
        }
        let g = &app.doc.project.graph;
        // the card that opens under a held wire is left folded here: no port moves when a card
        // opens, and the other wires do not jump while the wire is held
        let geo = Geometry::new(g, app.registry(), previews)
            .with_open(open, None)
            .with_wanted(wanted);
        let mut router = Router::new(&geo, ignored);
        self.wires = route_all(&mut router, &g.edges, |e| ends(&geo, e));
        let hidden = links::hidden_edges(g);
        let routes = route_all(&mut router, &hidden, |e| link_ends(&geo, e));
        self.links = hidden
            .into_iter()
            .zip(routes)
            .filter_map(|(e, r)| Some((e, r?)))
            .collect();
        self.under_cards = under_cards(&geo, self.wires_of(&g.edges));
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
            .zip(&self.wires)
            .filter_map(|(e, r)| Some((e, r.as_ref()?)))
    }

    /// The hidden links of Send and Receive nodes with their routes.
    pub fn links(&self) -> &[(Edge, Route)] {
        &self.links
    }

    /// The bounds of the wires that go around a card.
    pub fn lane_bounds(&self) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.wires
            .iter()
            .flatten()
            .filter(|r| r.has_lanes())
            .map(Route::bounds)
    }

    /// The number of times a wire goes under a card it is not attached to.
    pub fn wires_under_cards(&self) -> usize {
        self.under_cards
    }

    /// How many times the routes were made.
    pub fn built(&self) -> u64 {
        self.built
    }
}
