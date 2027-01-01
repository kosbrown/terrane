//! Tidy layout (plan 4 "Graph", Ctrl+L): nodes in columns by their longest path from a source,
//! ordered inside a column by the mean row of the nodes that feed them, stacked with a fixed gap.
//! Deterministic: ties are broken by the current position, then by id.
//!
//! A wire that skips a column has a **slot** in it: a place in the order of the column, and room
//! between two cards. The slots are not stored: [`crate::route`] finds the lanes of the wires
//! from the positions of the cards alone. The hidden links of Send and Receive nodes count for
//! the columns and the order, but take no room (they are drawn only while an end is selected).
//!
//! With frames ([`tidy_framed`]) the nodes of a frame stay together, and frames stay apart.

use std::collections::{BTreeMap, BTreeSet};

use terrane_core::graph::{Edge, GraphDoc, NodeId, links};

use crate::model::{self, CARD_W, Geometry};
use crate::route;

mod framed;
pub use framed::{Framed, tidy_framed};

/// Horizontal gap between columns (room for the wires): a card and the gap are 14 steps of the
/// 16 pt snap grid, so the columns do not move when tidy snaps them.
pub const COLUMN_GAP: f32 = 56.0;
/// Vertical gap between cards of a column (room for a note line under a card).
pub const ROW_GAP: f32 = 24.0;
/// Room of one slot between two cards of a column.
pub const SLOT_H: f32 = 16.0;

/// An output port.
type Port<'a> = (NodeId, &'a str);

/// A place in a column: a node, or the wires of an output port that pass the column. At the same
/// mean row a slot comes after the nodes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Item<'a> {
    Node(NodeId),
    Slot(Port<'a>),
}

/// The wires of the laid-out nodes, and the column of each node.
struct Flow<'a> {
    ids: Vec<NodeId>,
    /// The wires inside the laid-out set; true for a drawn wire, false for a hidden link.
    wires: Vec<(&'a Edge, bool)>,
    layer: BTreeMap<NodeId, usize>,
    columns: usize,
    /// What feeds each node from the column before it: a node there, or the slot there of a port
    /// further left.
    feeds: BTreeMap<NodeId, Vec<Item<'a>>>,
    /// A port has a slot in every column up to its furthest node.
    last: BTreeMap<Port<'a>, usize>,
    last_drawn: BTreeMap<Port<'a>, usize>,
}

/// New positions for the nodes of `only` (every node when `None`); nodes that already sit at
/// their place are left out. The layout starts at the top-left corner of the nodes laid out.
/// Cards take the height they have in `geo`, with their previews, open rows and note lines.
/// Frames are not looked at: see [`tidy_framed`].
pub fn tidy(geo: &Geometry<'_>, only: Option<&BTreeSet<NodeId>>) -> Vec<(NodeId, [f32; 2])> {
    let g = geo.graph();
    let hidden = links::hidden_edges(g);
    let Some(mut flow) = Flow::new(g, &hidden, only) else {
        return Vec::new();
    };
    flow.feed();
    let pos = |id: &NodeId| g.nodes.get(id).map_or([0.0, 0.0], |n| n.pos);
    let cols = flow.order(pos);
    let origin = origin(&flow.ids, pos);
    let mut out = Vec::new();
    for (ci, c) in cols.iter().enumerate() {
        let x = origin[0] + ci as f32 * (CARD_W + COLUMN_GAP);
        // the card above: its bottom edge, and the bottom of its note line
        let mut above: Option<[f32; 2]> = None;
        let mut slots = 0;
        for item in c {
            let id = match item {
                Item::Node(id) => id,
                Item::Slot(p) => {
                    slots += usize::from(flow.passes(p, ci));
                    continue;
                }
            };
            // above the first card there is always room for lanes
            let y = above.map_or(origin[1], |a| below(a, slots));
            let p = [x, y];
            if pos(id) != p {
                out.push((*id, p));
            }
            let at = pos(id);
            let bottom = |r: Option<[f32; 4]>| p[1] + r.map_or(model::INFO_H, |r| r[3] - at[1]);
            above = Some([bottom(geo.rect_of(*id)), bottom(geo.block_of(*id))]);
            slots = 0;
        }
    }
    out
}

/// The top-left corner of the nodes `ids`, on the snap grid.
fn origin(ids: &[NodeId], pos: impl Fn(&NodeId) -> [f32; 2]) -> [f32; 2] {
    model::snap(ids.iter().fold([f32::MAX, f32::MAX], |o, id| {
        let p = pos(id);
        [o[0].min(p[0]), o[1].min(p[1])]
    }))
}

/// The room that `slots` lanes take between two cards, and the least space they need.
fn lanes(slots: usize) -> (f32, f32) {
    match slots as f32 {
        0.0 => (0.0, 0.0),
        n => (
            n * SLOT_H + route::CLEAR,
            (n - 1.0) * route::LANE_GAP + 2.0 * route::CLEAR,
        ),
    }
}

/// The top of a card under a card with the bottom edge `card` and the bottom of its note line
/// `block`, with room for `slots` lanes between them.
fn below([card, block]: [f32; 2], slots: usize) -> f32 {
    let (room, least) = lanes(slots);
    let y = model::snap([0.0, card + ROW_GAP + room])[1];
    // the snap must not take the room of the note line and the lanes
    if y < block + least {
        y + model::SNAP
    } else {
        y
    }
}

impl<'a> Flow<'a> {
    /// The columns of the nodes of `only`: the longest path from a source, inside the laid-out
    /// set. `None` without nodes.
    fn new(g: &'a GraphDoc, hidden: &'a [Edge], only: Option<&BTreeSet<NodeId>>) -> Option<Self> {
        let ids: Vec<NodeId> = g
            .nodes
            .keys()
            .copied()
            .filter(|id| only.is_none_or(|o| o.contains(id)))
            .collect();
        if ids.is_empty() {
            return None;
        }
        let set: BTreeSet<NodeId> = ids.iter().copied().collect();
        let order = g
            .topo_order()
            .unwrap_or_else(|_| g.nodes.keys().copied().collect());
        let wires: Vec<(&Edge, bool)> = g
            .edges
            .iter()
            .map(|e| (e, true))
            .chain(hidden.iter().map(|e| (e, false)))
            .filter(|(e, _)| set.contains(&e.from.node) && set.contains(&e.to.node))
            .collect();
        let mut layer: BTreeMap<NodeId, usize> = BTreeMap::new();
        for id in order.iter().filter(|i| set.contains(i)) {
            let l = wires
                .iter()
                .filter(|(e, _)| e.to.node == *id && e.from.node != *id)
                .filter_map(|(e, _)| layer.get(&e.from.node).map(|l| l + 1))
                .max()
                .unwrap_or(0);
            layer.insert(*id, l);
        }
        let columns = layer.values().copied().max().unwrap_or(0) + 1;
        Some(Self {
            ids,
            wires,
            layer,
            columns,
            feeds: BTreeMap::new(),
            last: BTreeMap::new(),
            last_drawn: BTreeMap::new(),
        })
    }

    fn column(&self, id: &NodeId) -> usize {
        self.layer.get(id).copied().unwrap_or(0)
    }

    /// Whether a drawn wire of port `p` passes column `ci`.
    fn passes(&self, p: &Port<'_>, ci: usize) -> bool {
        self.last_drawn.get(p).is_some_and(|l| ci < *l)
    }

    /// Find what feeds each node, from the columns.
    fn feed(&mut self) {
        for (e, drawn) in &self.wires {
            let (from, to) = (self.column(&e.from.node), self.column(&e.to.node));
            // only the loop of a damaged document has a wire that does not go to the right
            if to <= from {
                continue;
            }
            let port: Port = (e.from.node, &e.from.port);
            let feeds = self.feeds.entry(e.to.node).or_default();
            feeds.push(if to == from + 1 {
                Item::Node(e.from.node)
            } else {
                Item::Slot(port)
            });
            for (furthest, counts) in [(&mut self.last, true), (&mut self.last_drawn, *drawn)] {
                if counts {
                    let l = furthest.entry(port).or_insert(to);
                    *l = to.max(*l);
                }
            }
        }
    }

    /// The order of each column: the first one by the height on the canvas, each other one by
    /// the mean row of what feeds each place.
    fn order(&self, pos: impl Fn(&NodeId) -> [f32; 2]) -> Vec<Vec<Item<'a>>> {
        let (feeds, last) = (&self.feeds, &self.last);
        let column = |id: &NodeId| self.column(id);
        // first order: current height on the canvas, then id; the slots after the nodes
        let mut nodes: Vec<Vec<NodeId>> = vec![Vec::new(); self.columns];
        for id in &self.ids {
            nodes[column(id)].push(*id);
        }
        let mut cols: Vec<Vec<Item>> = Vec::with_capacity(self.columns);
        for (ci, mut c) in nodes.into_iter().enumerate() {
            c.sort_by(|a, b| pos(a)[1].total_cmp(&pos(b)[1]).then(a.cmp(b)));
            let slots = last
                .iter()
                .filter(|(p, l)| column(&p.0) < ci && ci < **l)
                .map(|(p, _)| Item::Slot(*p));
            cols.push(c.into_iter().map(Item::Node).chain(slots).collect());
        }
        // order each column by the mean row of what feeds each place. The first column keeps its
        // order and a column depends only on the one before it, so one sweep is enough.
        for ci in 1..cols.len() {
            let rank: BTreeMap<Item, usize> = cols[ci - 1]
                .iter()
                .enumerate()
                .map(|(i, item)| (*item, i))
                .collect();
            let key = |item: &Item, fallback: usize| -> f32 {
                let mean = |of: &[Item]| {
                    let r: Vec<usize> = of.iter().filter_map(|i| rank.get(i).copied()).collect();
                    (!r.is_empty()).then(|| r.iter().sum::<usize>() as f32 / r.len() as f32)
                };
                let row = match item {
                    Item::Node(id) => feeds.get(id).and_then(|f| mean(f)),
                    Item::Slot(p) if column(&p.0) + 1 == ci => mean(&[Item::Node(p.0)]),
                    Item::Slot(_) => mean(&[*item]),
                };
                row.unwrap_or(fallback as f32)
            };
            let mut keyed: Vec<(f32, usize, Item)> = cols[ci]
                .iter()
                .enumerate()
                .map(|(i, item)| (key(item, i), i, *item))
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            cols[ci] = keyed.into_iter().map(|k| k.2).collect();
        }
        cols
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card_preview::PreviewModes;
    use crate::test_nodes::registry;
    use terrane_core::graph::{NodeDoc, PortRef};
    use terrane_core::registry::Registry;

    fn tidy_all(g: &GraphDoc, r: &Registry) -> Vec<(NodeId, [f32; 2])> {
        tidy(&Geometry::new(g, r, &PreviewModes::default()), None)
    }

    fn add(g: &mut GraphDoc, t: &str, pos: [f32; 2]) -> NodeId {
        let mut n = NodeDoc::new(t);
        n.pos = pos;
        g.add_node(n)
    }

    fn wire(g: &mut GraphDoc, a: NodeId, b: NodeId) {
        g.connect(Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, "height"),
            slot: 0,
        })
        .unwrap();
    }

    fn apply(g: &mut GraphDoc, moves: &[(NodeId, [f32; 2])]) {
        for (id, p) in moves {
            g.nodes.get_mut(id).unwrap().pos = *p;
        }
    }

    #[test]
    fn columns_follow_the_longest_path_and_cards_do_not_overlap() {
        let r = registry();
        let mut g = GraphDoc::new();
        let a = add(&mut g, "t.source", [500.0, 300.0]);
        let b = add(&mut g, "t.chain", [0.0, 0.0]);
        let c = add(&mut g, "t.chain", [40.0, 900.0]);
        let d = add(&mut g, "t.chain", [10.0, 10.0]);
        wire(&mut g, a, b);
        wire(&mut g, b, c);
        wire(&mut g, a, d);
        let m = tidy_all(&g, &r);
        apply(&mut g, &m);
        let x = |id| g.nodes[&id].pos[0];
        assert!(x(a) < x(b) && x(b) < x(c));
        assert_eq!(x(b), x(d));
        let none = PreviewModes::default();
        let geo = Geometry::new(&g, &r, &none);
        let rects: Vec<[f32; 4]> = g
            .nodes
            .iter()
            .map(|(id, n)| geo.card_rect(*id, n))
            .collect();
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                assert!(!model::overlaps(rects[i], rects[j]), "{i} {j}");
            }
        }
        // the columns are a card and the gap apart (a step of the 16 pt grid)
        assert_eq!(x(b) - x(a), CARD_W + COLUMN_GAP);
        assert_eq!((CARD_W + COLUMN_GAP) % model::SNAP, 0.0);
        // a second tidy changes nothing
        assert!(tidy_all(&g, &r).is_empty());
        // cards with previews are taller: tidy makes room for them
        let modes = none.with(&[b, d], Some(crate::card_preview::PreviewMode::Grey));
        let m = tidy(&Geometry::new(&g, &r, &modes), None);
        apply(&mut g, &m);
        let geo = Geometry::new(&g, &r, &modes);
        let (rb, rd) = (geo.rect_of(b).unwrap(), geo.rect_of(d).unwrap());
        assert!(!model::overlaps(rb, rd));
        assert!(
            rb[3] + ROW_GAP <= rd[1] + model::SNAP / 2.0
                || rd[3] + ROW_GAP <= rb[1] + model::SNAP / 2.0
        );
    }

    #[test]
    fn tidy_is_deterministic_and_can_be_limited_to_a_selection() {
        let r = registry();
        let mut g = GraphDoc::new();
        let ids: Vec<NodeId> = (0..6)
            .map(|i| add(&mut g, "t.chain", [i as f32 * 7.0, 100.0 - i as f32 * 13.0]))
            .collect();
        wire(&mut g, ids[0], ids[1]);
        wire(&mut g, ids[0], ids[2]);
        wire(&mut g, ids[2], ids[3]);
        let a = tidy_all(&g, &r);
        let b = tidy_all(&g.clone(), &r);
        assert_eq!(a, b);
        let none = PreviewModes::default();
        let only = BTreeSet::from([ids[4], ids[5]]);
        let m = tidy(&Geometry::new(&g, &r, &none), Some(&only));
        assert!(m.iter().all(|(id, _)| only.contains(id)));
        assert!(tidy_all(&GraphDoc::new(), &r).is_empty());
    }

    #[test]
    fn an_open_card_and_a_note_line_get_their_real_height() {
        let r = registry();
        let mut g = GraphDoc::new();
        let a = add(&mut g, "t.source", [0.0, 0.0]);
        let kids: Vec<NodeId> = (0..3)
            .map(|i| add(&mut g, "t.chain", [300.0, i as f32 * 10.0]))
            .collect();
        for k in &kids {
            wire(&mut g, a, *k);
            g.nodes.get_mut(k).unwrap().note = Some("A short note".into());
        }
        let none = PreviewModes::default();
        let open = BTreeSet::from([kids[0], kids[1]]);
        let m = tidy(&Geometry::new(&g, &r, &none).with_open(&open, None), None);
        apply(&mut g, &m);
        let geo = Geometry::new(&g, &r, &none).with_open(&open, None);
        let blocks: Vec<[f32; 4]> = kids.iter().filter_map(|k| geo.block_of(*k)).collect();
        assert!(blocks[0][3] <= blocks[1][1], "{blocks:?}");
        assert!(blocks[1][3] <= blocks[2][1], "{blocks:?}");
    }

    #[test]
    fn a_wire_that_skips_a_column_gets_room_between_two_cards() {
        let r = registry();
        let mut g = GraphDoc::new();
        // a -> top -> end, a -> low -> end, and a -> end past the two cards of the middle column
        let a = add(&mut g, "t.source", [0.0, 0.0]);
        let up = add(&mut g, "t.source", [0.0, -50.0]);
        let top = add(&mut g, "t.chain", [300.0, 0.0]);
        let low = add(&mut g, "t.chain", [300.0, 200.0]);
        let end = add(&mut g, "t.var", [600.0, 0.0]);
        let b = add(&mut g, "t.source", [0.0, 100.0]);
        wire(&mut g, up, top);
        wire(&mut g, b, low);
        for (slot, from) in [top, a, low].into_iter().enumerate() {
            g.connect(Edge {
                from: PortRef::new(from, "height"),
                to: PortRef::new(end, "items"),
                slot: slot as u32,
            })
            .unwrap();
        }
        let gap = |g: &GraphDoc| {
            let none = PreviewModes::default();
            let geo = Geometry::new(g, &r, &none);
            geo.rect_of(low).unwrap()[1] - geo.rect_of(top).unwrap()[3]
        };
        let m = tidy_all(&g, &r);
        apply(&mut g, &m);
        assert!(gap(&g) >= 2.0 * route::CLEAR + SLOT_H, "{}", gap(&g));
        assert!(tidy_all(&g, &r).is_empty());
        // without that wire the cards are at the plain gap
        g.edges.retain(|e| e.from.node != a);
        let m = tidy_all(&g, &r);
        apply(&mut g, &m);
        assert!(gap(&g) <= ROW_GAP + model::SNAP / 2.0, "{}", gap(&g));
    }
}
