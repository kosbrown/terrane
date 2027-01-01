//! Missing nodes: what a node still needs to give a result. [`Wiring::missing_plan`] says which
//! nodes to add and which wires to make, and [`place_missing`] says where the new cards go. The
//! caller puts all of it into one undo step.
//!
//! # The rules
//!
//! 1. The wires with one clear source come first ([`Wiring::extra_wires`]).
//! 2. A node **needs** each required input without a wire. A node of the list `needs_one` in the
//!    chains table needs one input when it has no wire at all: Output has no required input, but
//!    writes nothing alone.
//! 3. For each need, a node of the graph comes before a new node. The order is in [`Offer`].
//! 4. A new node comes from the entries of the table that end at the input, then from the usual
//!    sources of its kind ([`Chains::suppliers`]). Its own needs go into the same list.
//! 5. The plan with the fewest new nodes wins, then the order of the table (the source of
//!    the node itself first), then the lower cost for each pixel. At most [`MAX_NEW`] new nodes, and [`MAX_DEPTH`] in one line.
//! 6. The new nodes, and then the node itself, get their other clear wires as in rule 1.
//!
//! # What a plan never does
//!
//! It makes no loop, adds no Convert node, replaces no wire and changes no node of the graph.
//! An `only` input takes only an entry of the table or the same label. A second ground input
//! never takes another stage of the ground that the node reads already
//! ([`Wiring::same_ground`]). A mask that follows B comes from the node in B, or from a node
//! that is not behind A.
//!
//! When two nodes of the graph are equally good for an input, the user must choose: the input is
//! in [`MissingPlan::unclear`], and the plan has no wire for it. A new node that is between two
//! equal grounds takes the nearest one, because the user can see and change that wire.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::guide::chains::{Content, End};

/// At most this many new nodes in one plan.
const MAX_NEW: usize = 4;
/// At most this many new nodes in one line before the node.
const MAX_DEPTH: usize = 3;
/// The cost of a new node, more than every wire to a node of the graph.
const NEW_NODE: f64 = 100.0;
/// A second new node of the same type costs this much more: one node can feed two inputs.
const SAME_TYPE_AGAIN: f64 = 5.0;
/// The place in the table counts this much less for each step away from the node, so that the
/// source of the node itself decides first. Water Bodies is the first source of masks, also when
/// the ground before Snow Cover has a better place in its own list.
const NEXT_STEP: f64 = 1.0 / 32.0;
/// Of two equal sources, the one that feeds the node already is better by this much. This is
/// less than the step between two offers, so it does not make a source clear.
const OTHER_FEEDER: f64 = 0.5;

/// How good a node of the graph is for a need: the lower, the better. Two nodes with the same
/// best offer are not clear.
struct Offer;

impl Offer {
    /// The selected node, when its output has exactly the kind of the input.
    const SELECTED: f64 = -1.0;
    /// The only last ground, an entry of the table, or the same label on a last ground.
    const BEST: f64 = 0.0;
    /// The main output of the last node of a line, with exactly the kind of the input; or the
    /// same label.
    const SAME_KIND: f64 = 1.0;
    /// A usual source, or a last ground for a second number.
    const USUAL: f64 = 2.0;
    /// One of many last grounds.
    const A_GROUND: f64 = 3.0;
    /// A node with a later one of the same kind after it (Path before Path Roughen).
    const EARLIER: f64 = 4.0;
    /// A ground from the middle of a line.
    const EARLIER_GROUND: f64 = 6.0;
}

/// The nodes and wires that make a node complete.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MissingPlan {
    /// The nodes to add, with their start values. The positions are not set
    /// ([`place_missing`]).
    pub nodes: Vec<(NodeId, NodeDoc)>,
    /// All new wires, in the order to make them.
    pub wires: Vec<Edge>,
    /// The inputs of the node with two equal sources in the graph: the user must choose.
    pub unclear: Vec<&'static str>,
}

impl MissingPlan {
    /// True when there is nothing to add or to connect.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.wires.is_empty()
    }

    /// The names of the new nodes.
    pub fn labels(&self, registry: &Registry) -> Vec<&'static str> {
        let label = |(_, n): &(NodeId, NodeDoc)| registry.spec(&n.type_id).map(|s| s.label);
        self.nodes.iter().filter_map(label).collect()
    }
}

/// An open input: the node, the input, and the number of new nodes between it and the first node.
type Need = (NodeId, &'static InputSpec, usize);

/// One way to fill a need.
enum Way {
    Wire(PortRef),
    Node(&'static NodeSpec, &'static str),
}

/// The best plan so far: its cost, the new nodes and the new wires.
type Found = (f64, Vec<(NodeId, &'static str)>, Vec<Edge>);

/// The depth-first search over all ways. The graph is changed and put back at each step.
struct Search<'a> {
    graph: GraphDoc,
    /// The links of `graph`, changed with it. A new node is never a Send or a Receive.
    links: Links,
    registry: &'a Registry,
    chains: &'a Chains,
    node: NodeId,
    start: &'a [NodeId],
    /// Nodes and wires before the plan.
    base: BTreeSet<NodeId>,
    base_wires: usize,
    best: Option<Found>,
    /// The best offer of each node of the graph for each input of `node`.
    offers: BTreeMap<&'static str, BTreeMap<NodeId, f64>>,
    first: RefCell<Facts>,
}

/// What the inputs of the first node ask about the graph while the plan has no new node. The
/// search only makes wires into that node then, and these facts are about the nodes that are not
/// behind it: they stay the same for the whole search.
#[derive(Default)]
struct Facts {
    grounds: Option<Rc<BTreeSet<NodeId>>>,
    /// [`Wiring::has_later`] for the kind of each output.
    later: BTreeMap<(NodeId, &'static str), bool>,
}

/// True for a kind that says what the data is for. A height or a number can be anything.
fn is_exact(kind: PortKind) -> bool {
    !matches!(kind, PortKind::Height | PortKind::Scalar)
}

impl Search<'_> {
    fn wiring(&self) -> Wiring<'_> {
        Wiring {
            graph: &self.graph,
            registry: self.registry,
            chains: self.chains,
        }
    }

    fn run(&mut self, mut todo: Vec<Need>, cost: f64) {
        if self.best.as_ref().is_some_and(|b| cost >= b.0) {
            return;
        }
        // the last one of the list is the next one, so that needs can go in front
        let Some((node, input, depth)) = todo.pop() else {
            let type_of = |id| Some((id, self.wiring().spec(id)?.type_id));
            let new = self.new_nodes().filter_map(type_of).collect();
            self.best = Some((cost, new, self.graph.edges[self.base_wires..].to_vec()));
            return;
        };
        let to = PortRef::new(node, input.id);
        for (more, way) in self.ways(node, input, depth) {
            let mut todo = todo.clone();
            let next_id = self.graph.next_id;
            let from = match way {
                Way::Wire(from) => from,
                Way::Node(spec, port) => {
                    let mut doc = NodeDoc::fresh(spec);
                    doc.pos = self.graph.nodes[&node].pos;
                    let id = self.graph.add_node(doc);
                    let needs = self.wiring().needs(id);
                    todo.extend(needs.into_iter().rev().map(|i| (id, i, depth + 1)));
                    PortRef::new(id, port)
                }
            };
            let source = from.node;
            self.links.add(source, node);
            self.graph.edges.push(Edge {
                from,
                to: to.clone(),
                slot: 0,
            });
            self.run(todo, cost + more);
            self.graph.edges.pop();
            self.links.take_back(source, node);
            if self.graph.next_id != next_id {
                self.graph.nodes.remove(&NodeId(next_id));
                self.graph.next_id = next_id;
            }
        }
    }

    fn new_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        let all = self.graph.nodes.keys().copied();
        all.filter(|id| !self.base.contains(id))
    }

    /// Every way to fill `input` of `node`, best first.
    fn ways(&mut self, node: NodeId, input: &'static InputSpec, depth: usize) -> Vec<(f64, Way)> {
        let mut ways = Vec::new();
        for (cost, from) in self.sources(node, input) {
            if node == self.node && self.base.contains(&from.node) {
                let best = self.offers.entry(input.id).or_default();
                let best = best.entry(from.node).or_insert(cost);
                *best = best.min(cost);
            }
            ways.push((cost, Way::Wire(from)));
        }
        let new: Vec<NodeId> = self.new_nodes().collect();
        if new.len() < MAX_NEW && depth < MAX_DEPTH {
            let there: Vec<&str> = new
                .iter()
                .map(|n| self.graph.nodes[n].type_id.as_str())
                .collect();
            for (i, (spec, port)) in self.wiring().new_sources(node, input).enumerate() {
                let again = if there.contains(&spec.type_id) {
                    SAME_TYPE_AGAIN
                } else {
                    0.0
                };
                // the cost for each pixel is a part of one place in the table, so that it only
                // decides between equal places
                let ns = f64::from(spec.cost.ns_per_px);
                let work = ns / (ns + 1e4);
                let place = (i as f64 + work) * NEXT_STEP.powi(depth as i32);
                let cost = NEW_NODE + place + again;
                ways.push((cost, Way::Node(spec, port)));
            }
        }
        // stable: equal costs keep the order of the sources
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        ways
    }

    /// The outputs of the graph, and of the nodes planned so far, that are good enough for
    /// `input` of `node`, with their cost ([`Offer`]).
    fn sources(&self, node: NodeId, input: &'static InputSpec) -> Vec<(f64, PortRef)> {
        let w = self.wiring();
        let Some(spec) = w.spec(node) else {
            return Vec::new();
        };
        let start: &[NodeId] = if node == self.node { self.start } else { &[] };
        let only = self.chains.is_only(spec.type_id, input.id);
        let number = matches!(input.kind, PortKind::Height | PortKind::Scalar);
        let first = open_inputs(spec).find(|i| i.required);
        // the ground that the node works on
        let takes_ground = number && !only && first.is_none_or(|i| i.id == input.id);

        let to = PortRef::new(node, input.id);
        let links = &self.links;
        let reach = links.reach(node, start);
        let worst = if only { Match::Label } else { Match::Kind };
        let mut list = w.sources_within(&to, &reach, worst);
        if let Some(of) = self.chains.follows(spec.type_id, input.id) {
            self.keep_followed(&mut list, node, input.id, of, start);
        }
        let keep = node == self.node && self.new_nodes().next().is_none();
        let kept = self.first.borrow().grounds.clone().filter(|_| keep);
        let grounds = kept.unwrap_or_else(|| Rc::new(w.last_grounds(links, &reach)));
        if keep {
            self.first.borrow_mut().grounds = Some(grounds.clone());
        }
        let suppliers = self.chains.suppliers(spec.type_id, input.id, input.kind);
        let same = w.same_ground(links, node, input);
        let into = || self.graph.edges.iter().filter(|e| e.to.node == node);

        let mut found = Vec::new();
        for s in list {
            let id = s.from.node;
            let Some(from) = w.spec(id).filter(|f| f.type_id != OUTPUT_TYPE) else {
                continue;
            };
            let Some(out) = from.output(&s.from.port) else {
                continue;
            };
            let ground = w.is_ground(&s.from);
            let last = grounds.contains(&id);
            let there = self.base.contains(&id);
            if ground && same.contains(&id) {
                continue;
            }
            // a height from the middle of a line is no source for a second input
            if ground && there && number && !takes_ground && !last && s.rank != Match::Label {
                continue;
            }
            let exact = is_exact(input.kind) && out.kind == input.kind;
            let selected = node == self.node && start.contains(&id);
            let main = main_output(from).is_some_and(|o| o.id == out.id);
            let is_supplier = |e: &&End| e.type_id == from.type_id && e.port == out.id;
            // the walk to a later node only when an exact kind needs it
            let later = || {
                let find = || w.has_later(links, id, out.kind, &reach);
                let known = || {
                    let mut first = self.first.borrow_mut();
                    *first.later.entry((id, out.id)).or_insert_with(find)
                };
                is_exact(input.kind) && if keep { known() } else { find() }
            };
            let mut cost =
                if takes_ground && ground && from.outputs.first().is_some_and(|o| o.id == out.id) {
                    let base = match last {
                        true if grounds.len() == 1 => Offer::BEST,
                        true => Offer::A_GROUND,
                        false => Offer::EARLIER_GROUND,
                    };
                    // of the new nodes, the one that the table names
                    base + f64::from(u8::from(!there && s.rank != Match::Chain))
                } else if s.rank == Match::Chain && !later() {
                    Offer::BEST
                } else if s.rank == Match::Label
                    && (input.kind != PortKind::Height || ground || !takes_ground)
                {
                    if last { Offer::BEST } else { Offer::SAME_KIND }
                } else if exact && !takes_ground && !only && (main || input.kind == PortKind::Masks)
                {
                    if selected {
                        Offer::BEST
                    } else if later() {
                        Offer::EARLIER
                    } else {
                        Offer::SAME_KIND
                    }
                } else if !takes_ground
                    && (suppliers.iter().any(is_supplier)
                        || (input.kind == PortKind::Scalar && !only && there && ground && last))
                {
                    Offer::USUAL
                } else {
                    continue;
                };
            if selected && exact {
                cost = Offer::SELECTED;
            }
            if into().next().is_some() && !into().any(|e| e.from.node == id) {
                cost += OTHER_FEEDER;
            }
            found.push((cost, s.from));
        }
        found
    }

    /// For an input that follows input `of` ([`Chains::follows`]): keep the output that the table
    /// names of the node in `of`. When it has none, keep all nodes that are not behind another
    /// input of `node`; the selected node can stay, but not for an entry of the table, which is
    /// for the shape in `of`.
    fn keep_followed(
        &self,
        list: &mut Vec<Source>,
        node: NodeId,
        input: &str,
        of: &str,
        start: &[NodeId],
    ) {
        let into = |s: &Source, port: &dyn Fn(&str) -> bool| {
            let mut wires = self.graph.edges.iter();
            wires.any(|e| e.to.node == node && e.from.node == s.from.node && port(&e.to.port))
        };
        let of_leader = |s: &Source| s.rank == Match::Chain && into(s, &|p| p == of);
        if list.iter().any(of_leader) {
            list.retain(of_leader);
        } else {
            list.retain(|s| {
                !into(s, &|p| p != of && p != input)
                    || (start.contains(&s.from.node) && s.rank != Match::Chain)
            });
        }
    }

    /// The inputs of the node with two equal best sources in the graph.
    fn unclear(&self) -> Vec<&'static str> {
        let tie = |offers: &BTreeMap<NodeId, f64>| {
            // without the part for a second feeder, which is no reason to choose
            let mut v: Vec<i64> = offers.values().map(|c| *c as i64).collect();
            v.sort_unstable();
            v.len() > 1 && v[0] == v[1]
        };
        let all = self.offers.iter();
        all.filter(|(_, o)| tie(o)).map(|(id, _)| *id).collect()
    }
}

impl Wiring<'_> {
    /// The inputs that `node` still needs (rule 2 of the module text). The hidden input of
    /// Receive is no need: that node needs a Send.
    pub fn needs(&self, node: NodeId) -> Vec<&'static InputSpec> {
        let Some(spec) = self.spec(node) else {
            return Vec::new();
        };
        let open: Vec<_> = open_inputs(spec)
            .filter(|i| i.required && !has_wire(self.graph, node, i.id))
            .collect();
        if !open.is_empty() || self.graph.edges.iter().any(|e| e.to.node == node) {
            return open;
        }
        let mut one = self.chains.needs_one(spec.type_id);
        if spec.type_id == OUTPUT_TYPE
            && let Some(ParamValue::Enum(port)) = self.graph.nodes[&node].params.get("port")
        {
            // the input that this Output writes
            one = Some(port);
        }
        one.and_then(|p| open_inputs(spec).find(|i| i.id == p))
            .into_iter()
            .collect()
    }

    /// What only the user can give to `node` and that is not there: the file of an Import.
    /// `None` when nothing of this kind is missing.
    pub fn missing_content(&self, node: NodeId) -> Option<&Content> {
        let doc = self.graph.nodes.get(&node)?;
        let c = self.chains.content(&doc.type_id)?;
        if (c.input.as_deref()).is_some_and(|i| has_wire(self.graph, node, i)) {
            return None;
        }
        let empty = match doc.params.get(&c.param) {
            None | Some(ParamValue::Paint(None)) => true,
            Some(ParamValue::Text(t) | ParamValue::FilePath(t)) => t.trim().is_empty(),
            Some(ParamValue::Paths(p)) => p.paths.is_empty(),
            Some(_) => false,
        };
        empty.then_some(c)
    }

    /// What to add and to connect so that `node` gives a result, or `None` when it needs nothing.
    ///
    /// `start` as in [`Wiring::sources_for`]: the selected node for a node that was just added,
    /// empty for a node that is in the graph. A first path is made for `world`. The plan can be
    /// empty: then each open input is unclear, or nothing can supply it.
    pub fn missing_plan(
        &self,
        node: NodeId,
        start: &[NodeId],
        world: DRect,
    ) -> Option<MissingPlan> {
        if self.needs(node).is_empty() {
            return None;
        }
        let spec = self.spec(node)?;
        let mut g = self.graph.clone();
        g.edges.extend(self.extra_wires(node, start));
        let (found, mut unclear) = Wiring { graph: &g, ..*self }.search(node, start);
        let (new, wires) = found;
        for (id, type_id) in &new {
            g.nodes.insert(*id, NodeDoc::new(type_id));
            g.next_id = g.next_id.max(id.0 + 1);
        }
        g.edges.extend(wires);

        // the inputs that stay open: the user chooses, and a mask waits for its B
        let waits = |i: &InputSpec| {
            let of = self.chains.follows(spec.type_id, i.id);
            of.is_some_and(|of| unclear.contains(&of))
        };
        let waiting: Vec<&str> = open_inputs(spec)
            .filter(|i| waits(i))
            .map(|i| i.id)
            .collect();
        unclear.retain(|i| !waiting.contains(i));
        let stay_open: Vec<&str> = unclear.iter().copied().chain(waiting).collect();
        let first = self.graph.edges.len();
        let new = without_wires(&mut g, first, node, &stay_open, new);

        // rule 6: from the first node of a line to the last one
        for id in new.iter().copied().chain([node]) {
            let (start, skip): (_, &[&str]) = if id == node {
                (start, &stay_open)
            } else {
                (&[], &[])
            };
            let more = Wiring { graph: &g, ..*self }.extra_wires_but(id, start, skip);
            g.edges.extend(more);
        }
        for id in &new {
            self.set_start_values(&mut g, *id, world);
        }
        Some(MissingPlan {
            wires: g.edges.split_off(first),
            nodes: new
                .into_iter()
                .filter_map(|id| g.nodes.remove(&id).map(|n| (id, n)))
                .collect(),
            unclear,
        })
    }

    /// The best set of new nodes (id, type) and wires for the needs of `node`, and the inputs
    /// with two equal sources. Nothing when a need has no source at all.
    #[allow(clippy::type_complexity)] // two lists and the names of the inputs
    fn search(
        &self,
        node: NodeId,
        start: &[NodeId],
    ) -> ((Vec<(NodeId, &'static str)>, Vec<Edge>), Vec<&'static str>) {
        let needs = self.needs(node);
        let mut s = Search {
            graph: self.graph.clone(),
            links: Links::of(self.graph),
            registry: self.registry,
            chains: self.chains,
            node,
            start,
            base: self.graph.nodes.keys().copied().collect(),
            base_wires: self.graph.edges.len(),
            best: None,
            offers: BTreeMap::new(),
            first: RefCell::default(),
        };
        s.run(needs.into_iter().rev().map(|i| (node, i, 0)).collect(), 0.0);
        let unclear = s.unclear();
        let found = s.best.map(|(_, nodes, wires)| (nodes, wires));
        (found.unwrap_or_default(), unclear)
    }

    /// The types that can supply `input` of `node` as a new node, with the output to use.
    fn new_sources(
        &self,
        node: NodeId,
        input: &'static InputSpec,
    ) -> impl Iterator<Item = (&'static NodeSpec, &'static str)> {
        let type_id = self.spec(node).map_or("", |s| s.type_id);
        let ends = self.chains.suppliers(type_id, input.id, input.kind);
        ends.into_iter().filter_map(|End { type_id, port }| {
            let spec = self.registry.spec(type_id)?;
            let out = spec.output(port).filter(|o| fits(o.kind, input.kind))?;
            Some((spec, out.id))
        })
    }

    /// The last grounds of the graph that can feed the node of `reach`: nodes with the ground as
    /// their first output and no other ground after them.
    fn last_grounds(&self, links: &Links, reach: &Reach) -> BTreeSet<NodeId> {
        let makes_ground = |id: NodeId| {
            let Some(spec) = self.spec(id).filter(|s| s.type_id != OUTPUT_TYPE) else {
                return false;
            };
            let Some(out) = spec.outputs.first() else {
                return false;
            };
            self.is_ground(&PortRef::new(id, out.id))
                && !hands_on_nothing(self.graph, spec, id, out.id)
        };
        let nodes = self.graph.nodes.keys().copied();
        let all: BTreeSet<NodeId> = nodes
            .filter(|id| !reach.down.contains(id) && makes_ground(*id))
            .collect();
        // one walk from all grounds: what it reaches has a ground after it
        let direct = all.iter().filter_map(|n| links.before.get(n)).flatten();
        let earlier = walk(&links.before, direct.copied());
        all.difference(&earlier).copied().collect()
    }

    /// True when a node after `id`, which is not after the node of `reach`, has a main output of
    /// `kind`: the data of `id` is changed there, so `id` is not the last node of its line.
    fn has_later(&self, links: &Links, id: NodeId, kind: PortKind, reach: &Reach) -> bool {
        let after = links.all_after(id);
        after.difference(&reach.down).any(|n| {
            *n != id
                && self
                    .spec(*n)
                    .and_then(main_output)
                    .is_some_and(|o| o.kind == kind)
        })
    }

    /// Give the added node `id` its values from the table ([`Chains::start_values`]).
    fn set_start_values(&self, g: &mut GraphDoc, id: NodeId, world: DRect) {
        let Some(spec) = g
            .nodes
            .get(&id)
            .and_then(|n| self.registry.spec(&n.type_id))
        else {
            return;
        };
        let feeds: Vec<(&str, &str)> = g
            .edges
            .iter()
            .filter(|e| e.from.node == id)
            .filter_map(|e| {
                Some((
                    g.nodes.get(&e.to.node)?.type_id.as_str(),
                    e.to.port.as_str(),
                ))
            })
            .collect();
        let values = self.chains.start_values(spec.type_id, &feeds);
        let values = values.map_or_else(Vec::new, |v| v.params(spec, world));
        if let Some(node) = g.nodes.get_mut(&id) {
            for (param, value) in values {
                node.params.set(param, value);
            }
        }
    }
}

/// Take the wires into the inputs `open` of `node` out of `g`, which has `first` wires of the
/// user, and the nodes of `new` that do not feed `node` any more. Returns the other nodes of
/// `new`, the first one of a line first.
fn without_wires(
    g: &mut GraphDoc,
    first: usize,
    node: NodeId,
    open: &[&str],
    new: Vec<(NodeId, &str)>,
) -> Vec<NodeId> {
    let mut made = g.edges.split_off(first);
    made.retain(|e| e.to.node != node || !open.contains(&e.to.port.as_str()));
    g.edges.extend(made);
    let used = g.upstream(node);
    let mut keep = Vec::new();
    for (id, _) in new {
        if used.contains(&id) {
            keep.push(id);
        } else {
            g.remove_node(id);
        }
    }
    keep.sort_by_key(|id| g.upstream(*id).len());
    keep
}

/// Columns of new cards are this far apart, from left edge to left edge. A card is 168 wide.
const COLUMN: f32 = 240.0;
/// The free space between two cards in a column.
const ROW_GAP: f32 = 32.0;
/// The grid of the canvas.
const GRID: f32 = 16.0;

/// The most height a card of `spec` can have, with its preview and each port shown. The graph
/// panel draws the cards; a test there keeps this equal to its own bound.
pub fn card_height(spec: Option<&NodeSpec>) -> f32 {
    let rows = spec.map_or(1, |s| {
        let inputs = s.inputs.len() + usize::from(s.maskable);
        inputs.max(s.outputs.len()).max(1)
    });
    // header, preview, two margins, the ports with the row for folded ports, footer
    24.0 + 92.0 + 8.0 + 18.0 * (rows + 1) as f32 + 18.0
}

/// The place nearest to `beside` in the column at `x` where a card of the height `h` meets no
/// other card (position and height), below before above.
fn free_row(cards: &[([f32; 2], f32)], x: f32, beside: f32, h: f32) -> f32 {
    let free = |y: f32| {
        cards.iter().all(|(p, other)| {
            (p[0] - x).abs() >= COLUMN - 1.0
                || y + h + ROW_GAP <= p[1]
                || p[1] + other + ROW_GAP <= y
        })
    };
    let steps = (0..).map(|i| i as f32 * GRID);
    steps
        .flat_map(|d| [beside + d, beside - d])
        .find(|y| free(*y))
        .unwrap_or(beside)
}

/// The free place for one new card of `spec` left of the card at `at`.
pub(super) fn place_left_of(
    graph: &GraphDoc,
    registry: &Registry,
    at: [f32; 2],
    spec: &NodeSpec,
) -> [f32; 2] {
    let cards: Vec<_> = graph
        .nodes
        .values()
        .map(|n| (n.pos, card_height(registry.spec(&n.type_id))))
        .collect();
    let x = at[0] - COLUMN;
    [x, free_row(&cards, x, at[1], card_height(Some(spec)))]
}

/// Where the new cards of `plan` go: left of `node`, one column for each step away from it, and
/// each card as near as possible to the height of the card that it feeds, where no card is.
pub fn place_missing(
    graph: &GraphDoc,
    registry: &Registry,
    node: NodeId,
    plan: &MissingPlan,
) -> BTreeMap<NodeId, [f32; 2]> {
    let mut placed: BTreeMap<NodeId, [f32; 2]> = BTreeMap::new();
    let Some(at) = graph.nodes.get(&node).map(|n| n.pos) else {
        return placed;
    };
    let height = |type_id: &str| card_height(registry.spec(type_id));
    let mut cards: Vec<([f32; 2], f32)> = graph
        .nodes
        .values()
        .map(|n| (n.pos, height(&n.type_id)))
        .collect();
    // the plan has the first node of a line first, so walk it from the end
    let mut level: BTreeMap<NodeId, usize> = BTreeMap::from([(node, 0)]);
    for (id, doc) in plan.nodes.iter().rev() {
        let feeds: Vec<NodeId> = plan
            .wires
            .iter()
            .filter(|e| e.from.node == *id)
            .map(|e| e.to.node)
            .collect();
        let column = 1 + feeds
            .iter()
            .filter_map(|n| level.get(n))
            .max()
            .unwrap_or(&0);
        level.insert(*id, column);
        let beside = feeds.iter().find_map(|n| placed.get(n)).unwrap_or(&at)[1];
        let x = at[0] - COLUMN * column as f32;
        let h = height(&doc.type_id);
        let y = free_row(&cards, x, beside, h);
        cards.push(([x, y], h));
        placed.insert(*id, [x, y]);
    }
    placed
}

/// The new nodes of `plan` at the places of [`place_missing`].
pub fn placed_nodes(
    graph: &GraphDoc,
    registry: &Registry,
    node: NodeId,
    plan: &MissingPlan,
) -> Vec<(NodeId, NodeDoc)> {
    let places = place_missing(graph, registry, node, plan);
    let mut nodes = plan.nodes.clone();
    for (id, doc) in &mut nodes {
        doc.pos = places.get(id).copied().unwrap_or(doc.pos);
    }
    nodes
}

/// What the user reads after the plan was used: "Added: Landform, Slope.", and what is still
/// open (not with `line`, see [`message`]). `graph` is the graph with the plan in it.
pub fn missing_message(
    graph: &GraphDoc,
    registry: &Registry,
    node: NodeId,
    plan: &MissingPlan,
    line: bool,
) -> Option<String> {
    if plan.nodes.is_empty() {
        return message(graph, registry, node, line);
    }
    let mut text = format!("Added: {}.", plan.labels(registry).join(", "));
    let open = missing_inputs(graph, registry, node);
    let spec = (graph.nodes.get(&node)).and_then(|n| registry.spec(&n.type_id));
    if let Some(spec) = spec.filter(|_| !open.is_empty() && !line) {
        text.push(' ');
        text.push_str(&not_connected(registry, spec, &open));
    }
    Some(text)
}

#[cfg(test)]
mod tests;
