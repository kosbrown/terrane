//! Tidy with frames: the nodes of a frame stay together, the frame follows them, and frames do
//! not lie over each other or over other nodes.
//!
//! The columns are those of the plain layout, so every wire still goes to the right. A frame is a
//! **box**: it takes whole columns, from its first to its last node, and a height of its own.
//! The boxes and the nodes outside them are stacked; the height at which the plain layout puts
//! them gives their order. The gap between two columns grows for the margins of the frames there.
//!
//! - A node of a frame that could stand further right does so, up to the last column of its
//!   frame. That keeps frames narrow.
//! - A frame inside another frame is a box in a box.
//! - Two frames that share only a part of their nodes stay together: first the nodes of one
//!   frame, then the shared nodes, then those of the other. So both can be rectangles. This works
//!   for a row of frames too. Three frames that share nodes in a ring have no such order, and one
//!   of them can cover a node that is not its own.
//! - Only the list of a frame counts, as when a frame is moved: a node that only lies in the
//!   rectangle goes outside.
//! - A frame without nodes stays where it is, and goes under the graph if it is in the way.
//!
//! The order depends on the positions, so one pass can change what the next one finds. The layout
//! is made again until it stays the same, and then a second Tidy changes nothing.

use std::collections::{BTreeMap, BTreeSet};

use terrane_app_core::edits::FrameDoc;
use terrane_core::graph::{NodeId, links};

use super::{COLUMN_GAP, Flow, Item, Port, ROW_GAP, below, lanes, origin, tidy};
use crate::frames::{MARGIN, TITLE_H};
use crate::model::{self, CARD_W, Geometry, SNAP};

/// The layout is made again at most this many times (two or three are usual).
const MAX_PASSES: usize = 64;

/// What Tidy changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Framed {
    /// The nodes that move, with their new positions.
    pub moves: Vec<(NodeId, [f32; 2])>,
    /// All frames of the document, when one of them changes.
    pub frames: Option<Vec<FrameDoc>>,
}

type Positions = BTreeMap<NodeId, [f32; 2]>;
/// The place of a frame in the document and its nodes that are laid out.
type NodeSet = (usize, BTreeSet<NodeId>);

/// [`tidy`] for a document with `frames`. Without frames it is the same layout.
pub fn tidy_framed(
    geo: &Geometry<'_>,
    only: Option<&BTreeSet<NodeId>>,
    frames: &[FrameDoc],
) -> Framed {
    let g = geo.graph();
    let of = |f: &FrameDoc| -> BTreeSet<NodeId> {
        let laid_out = |n: &&NodeId| only.is_none_or(|o| o.contains(n));
        let nodes = f.nodes.iter().filter(|n| g.nodes.contains_key(n));
        nodes.filter(laid_out).copied().collect()
    };
    // the frames with nodes, the larger ones first; of two equal ones the later one is inside
    let mut sets: Vec<NodeSet> = frames.iter().map(of).enumerate().collect();
    sets.retain(|(_, s)| !s.is_empty());
    sets.sort_by_key(|(i, s)| (std::cmp::Reverse(s.len()), *i));
    let moves = if sets.is_empty() {
        tidy(geo, only)
    } else {
        let at = layout(geo, only, &sets);
        let moved = |(id, p): &(NodeId, [f32; 2])| g.nodes.get(id).is_some_and(|n| n.pos != *p);
        at.into_iter().filter(moved).collect()
    };
    let new = fitted(geo, only.is_none(), frames, &sets, &moves);
    Framed {
        moves,
        frames: (new != frames).then_some(new),
    }
}

/// The frames around their nodes after `moves`.
fn fitted(
    geo: &Geometry<'_>,
    all: bool,
    frames: &[FrameDoc],
    sets: &[NodeSet],
    moves: &[(NodeId, [f32; 2])],
) -> Vec<FrameDoc> {
    let g = geo.graph();
    let moved: Positions = moves.iter().copied().collect();
    let card = |id: &NodeId| -> Option<[f32; 4]> {
        let at = moved.get(id).copied().or(Some(g.nodes.get(id)?.pos))?;
        Some(geo.layout_of(*id)?.rect(at))
    };
    let mut out = frames.to_vec();
    // the small ones first: a frame also holds the frames inside it
    for (k, (i, set)) in sets.iter().enumerate().rev() {
        let inner = sets[k + 1..].iter().filter(|(_, s)| s.is_subset(set));
        let inner: Vec<[f32; 4]> = inner.map(|(j, _)| out[*j].rect).collect();
        // also the nodes that were not laid out
        let cards = frames[*i].nodes.iter().filter_map(card);
        if let Some(b) = model::bounds(cards.chain(inner)) {
            out[*i].rect = [
                b[0] - MARGIN,
                b[1] - MARGIN - TITLE_H,
                b[2] + MARGIN,
                b[3] + MARGIN,
            ];
        }
    }
    if all {
        // a frame without nodes that is in the way now goes under the graph
        let is_empty = |i: &usize| sets.iter().all(|(j, _)| j != i);
        let (empty, full): (Vec<usize>, Vec<usize>) = (0..out.len()).partition(is_empty);
        let mut taken: Vec<[f32; 4]> = g.nodes.keys().filter_map(card).collect();
        taken.extend(full.iter().map(|i| out[*i].rect));
        for i in empty {
            let r = out[i].rect;
            if taken.iter().any(|t| model::overlaps(r, *t))
                && let Some(b) = model::bounds(taken.iter().copied())
            {
                let y = up(b[3] + ROW_GAP);
                out[i].rect = [b[0], y, b[0] + r[2] - r[0], y + r[3] - r[1]];
            }
            taken.push(out[i].rect);
        }
    }
    out
}

/// The next step of the snap grid that is not below `y`.
fn up(y: f32) -> f32 {
    (y / SNAP).ceil() * SNAP
}

/// Something that takes room in the layout.
enum Unit<'a> {
    Node(NodeId),
    /// The wires of a port that pass a column.
    Slot(Port<'a>, usize),
    Group(Group<'a>),
}

/// Units that stay together.
#[derive(Default)]
struct Group<'a> {
    units: Vec<Unit<'a>>,
    nodes: BTreeSet<NodeId>,
    /// The frames around it, one in the other: each has a margin and room for a title.
    framed: usize,
    /// For a part of frames that share nodes: its place among the parts, and its frames.
    part: Option<(usize, Vec<usize>)>,
}

/// A part of frames that share nodes: the frames, and the nodes that are in just these.
type Part = (Vec<usize>, BTreeSet<NodeId>);

/// A group with the positions of its cards; `top` and `bottom` have the margins in them.
#[derive(Default)]
struct Block {
    cards: Vec<(NodeId, f32)>,
    top: f32,
    bottom: f32,
}

/// The positions of the laid-out nodes.
fn layout(geo: &Geometry<'_>, only: Option<&BTreeSet<NodeId>>, sets: &[NodeSet]) -> Positions {
    let g = geo.graph();
    let hidden = links::hidden_edges(g);
    let Some(mut flow) = Flow::new(g, &hidden, only) else {
        return Positions::new();
    };
    flow.narrow(g.topo_order().unwrap_or_default(), sets);
    flow.feed();
    let sets: Vec<&NodeSet> = sets.iter().collect();
    let mut root = group(flow.ids.iter().copied().collect(), &sets);
    root.add_slots(&flow);
    let heights: BTreeMap<NodeId, [f32; 2]> = flow
        .ids
        .iter()
        .filter_map(|id| {
            let h = geo.layout_of(*id)?.size[1];
            let note = g.nodes.get(id)?.note.is_some();
            let line = if note { crate::note::LINE_H } else { 0.0 };
            Some((*id, [h, h + line]))
        })
        .collect();
    let stack = Stack {
        flow: &flow,
        heights,
        x: columns(&flow, &root),
    };
    let start = flow
        .ids
        .iter()
        .filter_map(|id| Some((*id, g.nodes.get(id)?.pos)));
    let mut seen: Vec<Positions> = Vec::new();
    let mut at = stack.pass(&root, &start.collect());
    for _ in 0..MAX_PASSES {
        if let Some(k) = seen.iter().position(|p| *p == at) {
            // usually one layout; of several that lead to each other always the same one
            let least = |a: &Positions, b: &Positions| a.partial_cmp(b);
            let turn = seen.drain(k..);
            return turn
                .min_by(|a, b| least(a, b).unwrap_or(std::cmp::Ordering::Equal))
                .unwrap_or(at);
        }
        let next = stack.pass(&root, &at);
        seen.push(std::mem::replace(&mut at, next));
    }
    at
}

impl Flow<'_> {
    /// Move the nodes of each frame to the right, up to its last column, and take out the columns
    /// that are empty then. `order` has each node after what feeds it.
    fn narrow(&mut self, order: Vec<NodeId>, sets: &[NodeSet]) {
        let first = self.layer.clone();
        let last = |s: &BTreeSet<NodeId>| s.iter().filter_map(|n| first.get(n)).max().copied();
        for id in order.iter().rev().filter(|id| first.contains_key(id)) {
            // the smallest frame with the node
            let Some((_, set)) = sets.iter().rev().find(|(_, s)| s.contains(id)) else {
                continue;
            };
            let outgoing = self.wires.iter().filter(|(e, _)| e.from.node == *id);
            let before = outgoing.map(|(e, _)| self.column(&e.to.node).saturating_sub(1));
            let to = before.chain(last(set)).min().unwrap_or(0);
            if to > self.column(id) {
                self.layer.insert(*id, to);
            }
        }
        let used: BTreeSet<usize> = self.layer.values().copied().collect();
        let place: BTreeMap<usize, usize> = used.iter().enumerate().map(|(i, l)| (*l, i)).collect();
        for l in self.layer.values_mut() {
            *l = place[l];
        }
        self.columns = used.len();
    }
}

/// The group of `nodes` with the frames `sets` inside it, the larger ones first.
fn group<'a>(nodes: BTreeSet<NodeId>, sets: &[&NodeSet]) -> Group<'a> {
    let mut left = nodes.clone();
    let mut units = Vec::new();
    for part in connected(sets) {
        let all: BTreeSet<NodeId> = part.iter().flat_map(|(_, s)| s.iter().copied()).collect();
        left.retain(|n| !all.contains(n));
        let unit = match part.split_first() {
            // the first frame holds all others
            Some((f, inner)) if f.1 == all => Group {
                framed: 1,
                ..group(all, inner)
            },
            _ => shared(all, &part),
        };
        units.push(Unit::Group(unit));
    }
    units.extend(left.into_iter().map(Unit::Node));
    Group {
        units,
        nodes,
        ..Group::default()
    }
}

/// The frames in parts that have no node in common. The order stays.
fn connected<'s>(sets: &[&'s NodeSet]) -> Vec<Vec<&'s NodeSet>> {
    let mut parts: Vec<(BTreeSet<NodeId>, Vec<&NodeSet>)> = Vec::new();
    for s in sets {
        let (mut nodes, mut members) = (s.1.clone(), Vec::new());
        parts.retain_mut(|(n, m)| {
            let apart = n.is_disjoint(&nodes);
            if !apart {
                nodes.append(n);
                members.append(m);
            }
            apart
        });
        members.push(*s);
        members.sort_by_key(|(i, s)| (std::cmp::Reverse(s.len()), *i));
        parts.push((nodes, members));
    }
    parts.into_iter().map(|p| p.1).collect()
}

/// The group of frames that share some nodes: a part for the nodes of each set of frames, from
/// the first frame to the last one.
fn shared<'a>(all: BTreeSet<NodeId>, sets: &[&NodeSet]) -> Group<'a> {
    // the frames that are not inside another one make the parts
    let outside = |(k, s): &(usize, &&NodeSet)| !sets[..*k].iter().any(|o| s.1.is_subset(&o.1));
    let mut cut: Vec<&NodeSet> = sets
        .iter()
        .enumerate()
        .filter(outside)
        .map(|(_, s)| *s)
        .collect();
    let parts = loop {
        let mut parts: BTreeMap<Vec<usize>, BTreeSet<NodeId>> = BTreeMap::new();
        for n in &all {
            let of = cut.iter().filter(|(_, s)| s.contains(n)).map(|(i, _)| *i);
            parts.entry(of.collect()).or_default().insert(*n);
        }
        // a smaller frame must be in one part, else it makes parts too
        let whole = |s: &BTreeSet<NodeId>| parts.values().any(|p| s.is_subset(p));
        let known = |i: usize| cut.iter().any(|c| c.0 == i);
        match sets.iter().find(|(i, s)| !known(*i) && !whole(s)) {
            Some(s) => cut.push(s),
            None => break parts,
        }
    };
    // how many of the frames `of` lie one in the other
    let levels = |of: &[usize]| {
        let mut depth: Vec<(&BTreeSet<NodeId>, usize)> = Vec::new();
        for (_, s) in sets.iter().filter(|(i, _)| of.contains(i)) {
            let around = depth.iter().filter(|(o, _)| s.is_subset(o)).map(|d| d.1);
            let d = around.max().unwrap_or(0) + 1;
            depth.push((s, d));
        }
        depth.iter().map(|d| d.1).max().unwrap_or(1)
    };
    let units = in_line(parts).into_iter().enumerate();
    let units = units.map(|(place, (of, nodes))| {
        let inner = sets
            .iter()
            .filter(|(i, s)| !cut.iter().any(|c| c.0 == *i) && s.is_subset(&nodes));
        let inner: Vec<&NodeSet> = inner.copied().collect();
        Unit::Group(Group {
            framed: levels(&of),
            part: Some((place, of)),
            ..group(nodes, &inner)
        })
    });
    Group {
        units: units.collect(),
        nodes: all,
        ..Group::default()
    }
}

/// The parts in an order in which those of each frame follow each other, if the frames allow it.
/// Each part goes to the place where it cuts the fewest frames; of several such places, to the one
/// where it has the most frames in common with the parts beside it.
fn in_line(parts: BTreeMap<Vec<usize>, BTreeSet<NodeId>>) -> Vec<Part> {
    let mut left: Vec<Part> = parts.into_iter().collect();
    let mut out: Vec<Part> = Vec::new();
    while !left.is_empty() {
        let key = |(k, p): &(usize, &Part)| {
            let near = out.iter().any(|o| o.0.iter().any(|f| p.0.contains(f)));
            (near, p.0.len(), std::cmp::Reverse(*k))
        };
        let next = left.iter().enumerate().max_by_key(key);
        let part = left.remove(next.map_or(0, |n| n.0));
        let place = |at: &usize| {
            let mut line: Vec<&[usize]> = out.iter().map(|o| o.0.as_slice()).collect();
            line.insert(*at, &part.0);
            let beside = out[at.saturating_sub(1)..out.len().min(at + 1)].iter();
            let in_common = |o: &Part| o.0.iter().filter(|f| part.0.contains(f)).count();
            let common: usize = beside.map(in_common).sum();
            (cut_frames(&line), std::cmp::Reverse(common))
        };
        let at = (0..=out.len()).min_by_key(place).unwrap_or(0);
        out.insert(at, part);
    }
    // the first frame of the document at the top
    if out.first().map(|p| &p.0) > out.last().map(|p| &p.0) {
        out.reverse();
    }
    out
}

/// How many parts lie between two parts of a frame that they do not belong to.
fn cut_frames(line: &[&[usize]]) -> usize {
    let frames: BTreeSet<usize> = line.iter().flat_map(|p| p.iter().copied()).collect();
    let foreign = |f: &usize| {
        let first = line.iter().position(|p| p.contains(f))?;
        let last = line.iter().rposition(|p| p.contains(f))?;
        let between = &line[first..=last];
        Some(between.iter().filter(|p| !p.contains(f)).count())
    };
    frames.iter().filter_map(foreign).sum()
}

/// The place of a part: its frames, its first and last column, and its top and bottom.
type PartBox<'g> = (&'g [usize], [usize; 2], [f32; 2]);

/// Whether the rectangle around the parts of a frame covers a part that is not of this frame.
fn covers_foreign(boxes: &[PartBox<'_>]) -> bool {
    let frames: BTreeSet<usize> = boxes.iter().flat_map(|b| b.0.iter().copied()).collect();
    frames.iter().any(|f| {
        let own = boxes.iter().filter(|b| b.0.contains(f));
        let (mut cols, mut rows) = ([usize::MAX, 0], [f32::MAX, f32::MIN]);
        for (_, c, r) in own {
            cols = [cols[0].min(c[0]), cols[1].max(c[1])];
            rows = [rows[0].min(r[0]), rows[1].max(r[1])];
        }
        boxes.iter().any(|(of, c, r)| {
            let meets = c[0] <= cols[1] && cols[0] <= c[1] && r[0] < rows[1] && rows[0] < r[1];
            meets && !of.contains(f)
        })
    })
}

impl<'a> Group<'a> {
    fn groups(&self) -> impl Iterator<Item = &Group<'a>> {
        self.units.iter().filter_map(|u| match u {
            Unit::Group(g) => Some(g),
            _ => None,
        })
    }

    /// Put the slot of each port that passes a column in the smallest group with both its ends.
    fn add_slots(&mut self, flow: &Flow<'a>) {
        for (port, last) in &flow.last_drawn {
            let ends = flow
                .wires
                .iter()
                .filter(|(e, _)| (e.from.node, e.from.port.as_str()) == *port);
            let ends: Vec<NodeId> = ends.map(|(e, _)| e.to.node).chain([port.0]).collect();
            let slots = (flow.column(&port.0) + 1..*last).map(|ci| Unit::Slot(*port, ci));
            self.home(&ends).units.extend(slots);
        }
    }

    fn home(&mut self, ends: &[NodeId]) -> &mut Self {
        let holds = |u: &Unit<'_>| match u {
            Unit::Group(g) => ends.iter().all(|n| g.nodes.contains(n)),
            _ => false,
        };
        match self.units.iter().position(holds) {
            Some(i) => match &mut self.units[i] {
                Unit::Group(g) => g.home(ends),
                _ => unreachable!("only a group holds nodes"),
            },
            None => self,
        }
    }

    /// The first and the last column.
    fn span(&self, flow: &Flow<'_>) -> [usize; 2] {
        let cols = || self.nodes.iter().map(|n| flow.column(n));
        [cols().min().unwrap_or(0), cols().max().unwrap_or(0)]
    }

    /// Note the margins left of the first column and right of the last column of each frame;
    /// returns those of this group.
    fn margins(&self, flow: &Flow<'_>, left: &mut [f32], right: &mut [f32]) -> [f32; 2] {
        let [first, last] = self.span(flow);
        let mut own = [0.0f32; 2];
        for g in self.groups() {
            let m = g.margins(flow, left, right);
            let [a, b] = g.span(flow);
            if a == first {
                own[0] = own[0].max(m[0]);
            }
            if b == last {
                own[1] = own[1].max(m[1]);
            }
        }
        own = own.map(|m| m + MARGIN * self.framed as f32);
        left[first] = left[first].max(own[0]);
        right[last] = right[last].max(own[1]);
        own
    }
}

/// The left edge of each column, from 0.
fn columns(flow: &Flow<'_>, root: &Group<'_>) -> Vec<f32> {
    let mut left = vec![0.0; flow.columns];
    let mut right = vec![0.0; flow.columns];
    root.margins(flow, &mut left, &mut right);
    let mut x = vec![0.0];
    for i in 1..flow.columns {
        let frames = right[i - 1] + left[i];
        // space between two frames
        let between = if right[i - 1].min(left[i]) > 0.0 {
            SNAP
        } else {
            0.0
        };
        let more = up((frames + between - COLUMN_GAP).max(0.0));
        x.push(x[i - 1] + CARD_W + COLUMN_GAP + more);
    }
    x
}

/// What every pass of the layout needs.
struct Stack<'f, 'a> {
    flow: &'f Flow<'a>,
    /// The height of each card, and with its note line.
    heights: BTreeMap<NodeId, [f32; 2]>,
    x: Vec<f32>,
}

impl<'a> Stack<'_, 'a> {
    /// The layout of `root` for nodes that are at `pos`.
    fn pass(&self, root: &Group<'a>, pos: &Positions) -> Positions {
        let at = |id: &NodeId| pos.get(id).copied().unwrap_or_default();
        let origin = origin(&self.flow.ids, at);
        // the heights of the plain layout give the order
        let mut rows: BTreeMap<Item<'a>, Vec<f32>> = BTreeMap::new();
        for c in self.flow.order(at) {
            let mut y = 0.0;
            for item in c {
                let h = match item {
                    Item::Node(id) => self.height(id)[1] + ROW_GAP,
                    Item::Slot(_) => super::SLOT_H,
                };
                rows.entry(item).or_default().push(y + h / 2.0);
                y += h;
            }
        }
        let block = self.place(root, &rows);
        let top = block.cards.iter().map(|c| c.1).fold(f32::MAX, f32::min);
        let on_canvas = |(id, y): (NodeId, f32)| {
            let x = self.x[self.flow.column(&id)];
            (id, [origin[0] + x, origin[1] + y - top])
        };
        block.cards.into_iter().map(on_canvas).collect()
    }

    fn height(&self, id: NodeId) -> [f32; 2] {
        let none = [model::INFO_H; 2];
        self.heights.get(&id).copied().unwrap_or(none)
    }

    /// The height of `unit` in the plain layout.
    fn row(&self, unit: &Unit<'a>, rows: &BTreeMap<Item<'a>, Vec<f32>>) -> f32 {
        let node = |id: &NodeId| rows.get(&Item::Node(*id)).and_then(|r| r.first()).copied();
        match unit {
            Unit::Node(id) => node(id).unwrap_or(0.0),
            // one row for each column that the port passes
            Unit::Slot(p, ci) => {
                let nth = ci - self.flow.column(&p.0) - 1;
                let r = rows.get(&Item::Slot(*p)).and_then(|r| r.get(nth));
                r.copied().unwrap_or(0.0)
            }
            Unit::Group(g) => match &g.part {
                Some((place, _)) => *place as f32,
                None => {
                    let sum: f32 = g.nodes.iter().filter_map(node).sum();
                    sum / g.nodes.len().max(1) as f32
                }
            },
        }
    }

    /// Stack the units of `group`. The first card of each column is at 0.
    fn place(&self, group: &Group<'a>, rows: &BTreeMap<Item<'a>, Vec<f32>>) -> Block {
        // parts of frames can stand side by side, but not where a frame would cover another part
        let side_by_side = self.stack(group, rows, false);
        side_by_side
            .or_else(|| self.stack(group, rows, true))
            .unwrap_or_default()
    }

    /// [`Self::place`], with each part under the one before it if `below_all`. `None` when a
    /// frame covers a part that is not of this frame.
    fn stack(
        &self,
        group: &Group<'a>,
        rows: &BTreeMap<Item<'a>, Vec<f32>>,
        below_all: bool,
    ) -> Option<Block> {
        let least = |u: &Unit<'a>| match u {
            Unit::Group(g) => (0, g.nodes.first().copied(), 0),
            Unit::Node(id) => (1, Some(*id), 0),
            Unit::Slot(p, ci) => (2, Some(p.0), *ci),
        };
        let mut units: Vec<(f32, &Unit<'a>)> =
            group.units.iter().map(|u| (self.row(u, rows), u)).collect();
        units.sort_by(|(a, u), (b, v)| a.total_cmp(b).then(least(u).cmp(&least(v))));
        let mut above: Vec<Option<[f32; 2]>> = vec![None; self.flow.columns];
        let mut slots = vec![0usize; self.flow.columns];
        let mut boxes: Vec<PartBox<'_>> = Vec::new();
        let mut out = Block {
            cards: Vec::new(),
            top: f32::MAX,
            bottom: f32::MIN,
        };
        for (_, unit) in units {
            match unit {
                Unit::Slot(_, ci) => slots[*ci] += 1,
                Unit::Node(id) => {
                    let ci = self.flow.column(id);
                    let y = above[ci].map_or(0.0, |a| below(a, slots[ci]));
                    let [card, block] = self.height(*id).map(|h| y + h);
                    out.cards.push((*id, y));
                    out.top = out.top.min(y);
                    out.bottom = out.bottom.max(card);
                    above[ci] = Some([card, block]);
                    slots[ci] = 0;
                }
                Unit::Group(g) => {
                    let inner = self.place(g, rows);
                    let span = g.span(self.flow);
                    let [first, last] = if below_all {
                        group.span(self.flow)
                    } else {
                        span
                    };
                    let free = (first..=last).filter_map(|ci| {
                        let [card, block] = above[ci]?;
                        let (room, least) = lanes(slots[ci]);
                        Some((card + ROW_GAP + room).max(block + least))
                    });
                    let free = free.reduce(f32::max);
                    let y = free.map_or(0.0, |free| up(free - inner.top));
                    out.cards
                        .extend(inner.cards.iter().map(|(id, c)| (*id, c + y)));
                    out.top = out.top.min(inner.top + y);
                    out.bottom = out.bottom.max(inner.bottom + y);
                    if let Some((_, of)) = &g.part {
                        boxes.push((of, span, [inner.top + y, inner.bottom + y]));
                    }
                    above[first..=last].fill(Some([inner.bottom + y; 2]));
                    slots[first..=last].fill(0);
                }
            }
        }
        if !below_all && covers_foreign(&boxes) {
            return None;
        }
        out.top -= (MARGIN + TITLE_H) * group.framed as f32;
        out.bottom += MARGIN * group.framed as f32;
        Some(out)
    }
}
