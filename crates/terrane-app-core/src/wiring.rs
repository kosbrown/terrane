//! Which output goes to which input: the one set of rules for every part of the app that makes
//! or suggests a wire. Pure functions of the graph document, without any UI type.
//!
//! # The ranking
//!
//! [`rank`] says how well an output fits an input ([`Match`], best first):
//!
//! 1. [`Match::Chain`]: the chains table (`assets/guide/chains.json`) has this pair of ports;
//! 2. [`Match::Label`]: both ports have the same label and the kinds fit;
//! 3. [`Match::Required`]: the input is required;
//! 4. [`Match::Primary`]: the input is the primary input of its node;
//! 5. [`Match::Kind`]: only the kinds fit.
//!
//! A pair that needs a Convert node never matches. Equal matches are in this order: fewest wires
//! away, then the distance on the canvas, then the node id.
//!
//! # The functions
//!
//! - [`first_input`]: the input that takes a wire which the user pulls or picks.
//! - [`first_link`]: the wire from a selected node to a new one. The user named no input, so it
//!   never goes to a control or to the framework mask input.
//! - [`Wiring::sources_for`]: every output that can feed an input, best first. This is the list
//!   for a suggestion ("connect from ...").
//! - [`Wiring::extra_wires`]: the wires for the other inputs of a new node. Only inputs with one
//!   clear source get a wire. [`complete`] does the same from a graph and a planned patch, and
//!   adds the missing nodes when the user's setting says so ([`AddRules`]).
//! - [`start_values`]: what an added Output writes, from its first wire.
//! - [`missing_inputs`] and [`message`]: what is still open, and the text for the user.
//! - [`Wiring::suggestions`]: what the user can do next with a selected node, and
//!   [`Wiring::connect_to`] and [`Wiring::connect_from`] for one port (see `suggest.rs`).
//! - [`Wiring::missing_plan`]: the nodes and wires that a node still needs to give a result (see
//!   `missing.rs`).
//! - [`Wiring::auto_connect`]: the wires to add and to change in a graph, each with a reason (see
//!   `check.rs`).
//! - [`combine_plan`]: what a second wire on an input that takes one wire does, and [`clean_up`]
//!   when one of the two goes again (see `combine.rs`).
//! - [`port_fits`]: what a held wire would do on every port of the graph (see `combine/fit.rs`).
//!
//! # What gets no wire by itself
//!
//! - A **control** ([`is_control`]): an optional input that changes the shape a node makes, such
//!   as Hardness, Rain and Area. A wire there would change the terrain without a request.
//!   A control in the list `only` of the chains table is not in this rule: it takes a wire from
//!   an entry of the table, such as the Crater of Volcano for the Vents of Lava Flow, and the
//!   Lava of Lava Flow for the Lava of Water Bodies. The mask must fit the ground that the node
//!   works on: its node makes that ground, no node after it puts the ground in another place
//!   (`moves` in the table), and it is not muted. A Path input in the list `only` skips this
//!   test: a line of links has no ground.
//! - An output of the list `no_label` of the table: it goes only where an entry of the table
//!   says, never to an input with the same label. The Water of Resource Map is a score, not a lake.
//! - The framework mask input, the Masks input of a node that works on no ground, and inputs
//!   that take many wires.
//!   A selected node may connect to one of the last two: a bundle goes to Mask Set Split. The masks of
//!   the other nodes go along the ground (see `masks.rs`).
//! - An input with two equal sources: the same match, as many wires away, and neither of them
//!   upstream of the other (else the later one is the clear source).
//! - A second ground input, from the ground that the node reads already: Mask Blend of a
//!   terrain with an earlier stage of the same terrain shows almost nothing.
//! - An input that has a wire. Only [`Wiring::auto_connect`] replaces a wire, and only one that is
//!   known to be wrong. No function here makes a loop.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use terrane_core::data::{Connect, PortKind};
use terrane_core::graph::{Edge, GraphDoc, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef, links};
use terrane_core::params::ParamValue;
use terrane_core::region::DRect;
use terrane_core::registry::Registry;
use terrane_core::spec::framework::FX_MASK;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

use crate::guide::chains::{ChainLink, Chains};
use crate::import::OUTPUT_TYPE;
use crate::state::AppState;
use crate::state::prefs::MissingNodes;

mod check;
mod combine;
mod convert;
mod masks;
mod missing;
mod slots;
mod suggest;

pub use check::{AUTO_CONNECT, AutoConnect, WireChange, usual_text};
pub use combine::{
    Choice, CombineInput, CombinePlan, Fit, Fits, Outcome, clean_up, combine_inputs, combine_plan,
    combine_text, full_layer, is_step_before, move_plan, open_mask_slot, port_fits,
};
pub use convert::{CONVERT_TAG, ConvertPick, Link, find_convert, kind_word, link};
pub use masks::connect_masks;
pub use missing::{MissingPlan, card_height, missing_message, place_missing, placed_nodes};
pub use slots::{ListOp, remap_slots};
pub use suggest::{Group, GroupKind, MAX_SUGGESTIONS, Step, Suggestion};

/// The message of a refused loop (plan 4).
pub const LOOP_MESSAGE: &str = "This would create a loop";

/// How well an output fits an input, best first (see the module text).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Match {
    /// The chains table has this pair of ports.
    Chain,
    /// The same label.
    Label,
    /// The input is required.
    Required,
    /// The input is the primary input of its node.
    Primary,
    /// Only the kinds fit.
    Kind,
}

/// An output that can feed an input.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub from: PortRef,
    pub rank: Match,
    /// Wires between the source and the input: 1 is a direct neighbour. For a source that is not
    /// upstream, wires in any direction; `usize::MAX` when no wires join the two nodes.
    pub wires: usize,
    /// The input's node gets data from this node, or will get it from a start node.
    pub upstream: bool,
    /// Distance between the two nodes on the canvas.
    pub distance: f32,
}

/// True when an output of kind `from` can go to an input of kind `to` without a Convert node.
pub fn fits(from: PortKind, to: PortKind) -> bool {
    from.connect_to(to) != Connect::NeedsConvert
}

/// Same words, without regard to case or to the spelling of "color". The label "Mask" says only
/// the kind of a port, not what it is for, so two ports with it are not the same.
fn same_label(a: &str, b: &str) -> bool {
    // most pairs differ in the first letter; this is called for each output of the graph
    let first = |s: &str| s.bytes().next().map(|b| b.to_ascii_lowercase());
    if first(a) != first(b) {
        return false;
    }
    if a.eq_ignore_ascii_case(b) {
        return !a.eq_ignore_ascii_case("mask");
    }
    let plain = |s: &str| s.to_lowercase().replace("colour", "color");
    let a = plain(a);
    a == plain(b) && a != "mask"
}

/// How well output `out` of a `from` node fits input `input` of a `to` node; `None` when the pair
/// needs a Convert node, or when the table says that it is wrong.
pub fn rank(
    chains: &Chains,
    from: &NodeSpec,
    out: &OutputSpec,
    to: &NodeSpec,
    input: &InputSpec,
) -> Option<Match> {
    if chains.is_wrong(from.type_id, out.id, to.type_id, input.id) {
        return None;
    }
    let ends: Vec<&ChainLink> = chains.to(to.type_id, input.id).collect();
    let label = chains.by_label(from.type_id, out.id, to.type_id, input.id);
    rank_in(&ends, label, from, out, to, input)
}

/// [`rank`] with the entries of the table that end at `input` of `to`. A search looks at every
/// output of the graph for one input, so it reads the table only one time. With `label` false
/// the same label says nothing ([`Chains::by_label`]).
fn rank_in(
    ends: &[&ChainLink],
    label: bool,
    from: &NodeSpec,
    out: &OutputSpec,
    to: &NodeSpec,
    input: &InputSpec,
) -> Option<Match> {
    if !fits(out.kind, input.kind) {
        return None;
    }
    let in_table = ends
        .iter()
        .any(|c| c.from.type_id == from.type_id && c.from.port == out.id);
    Some(if in_table {
        Match::Chain
    } else if label && same_label(out.label, input.label) {
        Match::Label
    } else if input.required {
        Match::Required
    } else if to.primary.is_some_and(|(p, _)| p == input.id) {
        Match::Primary
    } else {
        Match::Kind
    })
}

/// The output a node is known for: its primary output, else its first one.
pub fn main_output(spec: &NodeSpec) -> Option<&OutputSpec> {
    spec.primary
        .and_then(|(_, o)| spec.output(o))
        .or_else(|| spec.outputs.first())
}

/// The inputs of a type that a wire can go to (without the hidden input of Receive).
fn open_inputs(spec: &NodeSpec) -> impl Iterator<Item = &'static InputSpec> {
    let type_id = spec.type_id;
    spec.inputs
        .iter()
        .filter(move |i| !links::is_hidden_input(type_id, i.id))
}

/// The framework mask input, which is not in the list of a spec.
static FRAME_MASK: InputSpec = InputSpec::new(FX_MASK, "Mask", PortKind::Mask).optional();

/// [`open_inputs`] and, for a node that has it, the framework mask input after them.
fn all_inputs(spec: &NodeSpec) -> impl Iterator<Item = &'static InputSpec> {
    open_inputs(spec).chain(spec.maskable.then_some(&FRAME_MASK))
}

/// The input of a new `to` node that takes the wire from output `out` of a `from` node.
///
/// The primary input wins when it fits: it is the input the node works on, and Noise dropped on
/// Field Math must not leave input A empty. After it come the chains table and the same label
/// (the order of [`rank`]), then the first input of exactly the wire's kind, then the first that
/// fits. The framework mask input is the last one of the node. `None` when no input fits. For a
/// known mistake the table can name the input that the user meant ([`crate::guide::chains::Wrong::instead`]).
pub fn first_input(
    chains: &Chains,
    from: &NodeSpec,
    out: &OutputSpec,
    to: &NodeSpec,
) -> Option<&'static str> {
    let frame = to
        .maskable
        .then_some((FX_MASK, PortKind::Mask, Match::Kind));
    // the user chose this output, so its label counts here also when it is in `no_label`
    let how = |i: &InputSpec| {
        let ends: Vec<&ChainLink> = chains.to(to.type_id, i.id).collect();
        rank_in(&ends, true, from, out, to, i)
    };
    let best = best_input(out, to, how, frame)?;
    let wrong = chains.wrong(from.type_id, out.id, to.type_id, best);
    let meant = wrong.and_then(|w| to.input(w.instead.as_ref()?));
    Some(meant.map_or(best, |i| i.id))
}

/// The best input of `to` in the order of `how` (`None`: this input takes no wire), or `frame`,
/// the framework mask input.
fn best_input(
    out: &OutputSpec,
    to: &NodeSpec,
    how: impl Fn(&InputSpec) -> Option<Match>,
    frame: Option<(&'static str, PortKind, Match)>,
) -> Option<&'static str> {
    open_inputs(to)
        .filter_map(|i| how(i).map(|r| (i.id, i.kind, r)))
        .chain(frame.filter(|(_, k, _)| fits(out.kind, *k)))
        // the first of equal keys wins, so ties go to the order on the card
        .min_by_key(|(id, kind, r)| {
            let primary = to.primary.is_some_and(|(p, _)| p == *id);
            (!primary, (*r).min(Match::Required), *kind != out.kind)
        })
        .map(|(id, _, _)| id)
}

/// The wire from the selected node to a new one after it: the main output of `from` and the best
/// input of `to` in the order of [`first_input`]. The user picked no input here, so a control
/// ([`is_control`]) and the framework mask get no wire: Hydraulic Erosion added after Slope must
/// not take the mask as its Hardness. The primary input always counts, and so does an input that
/// the node only hands on (Color of Output). An `only` input of the table takes only an entry of
/// the table or the same label: Water Tint must not read a height as the depth of the water.
pub fn first_link(
    chains: &Chains,
    from: &NodeSpec,
    to: &NodeSpec,
) -> Option<(&'static str, &'static str)> {
    let out = main_output(from)?;
    let how = |i: &InputSpec| {
        let rank = rank(chains, from, out, to, i)?;
        let primary = to.primary.is_some_and(|(p, _)| p == i.id);
        let clear = !chains.is_only(to.type_id, i.id) || rank <= Match::Label;
        (clear && (primary || !is_control(to, i) || hands_on(to))).then_some(rank)
    };
    best_input(out, to, how, None).map(|i| (out.id, i))
}

/// True for an optional input that changes the shape a node makes: an optional input of a node
/// that makes ground (its main output is a height), and the path input of a node that draws a
/// path. A node of the category `render` only shows its inputs, so it has no controls.
pub fn is_control(spec: &NodeSpec, input: &InputSpec) -> bool {
    if input.required || spec.category == "render" {
        return false;
    }
    match main_output(spec).map(|o| o.kind) {
        Some(PortKind::Height) => true,
        Some(PortKind::Path) => input.kind == PortKind::Path,
        _ => false,
    }
}

/// True for a node with an optional input behind each of its outputs (Output, Convert, Placement,
/// Seamless Tile): it hands its inputs on.
fn hands_on(spec: &NodeSpec) -> bool {
    let mirrored = |o: &OutputSpec| {
        spec.input(o.id)
            .is_some_and(|i| !i.required && i.kind == o.kind)
    };
    spec.outputs.len() > 1 && spec.outputs.iter().all(mirrored)
}

/// True when output `port` of node `id` only hands on an input that has no wire, so the output
/// has no data.
fn hands_on_nothing(g: &GraphDoc, spec: &NodeSpec, id: NodeId, port: &str) -> bool {
    hands_on(spec) && !g.edges.iter().any(|e| e.to.node == id && e.to.port == port)
}

/// The graph, the installed nodes and the chains table that the choices are made from.
#[derive(Clone, Copy)]
pub struct Wiring<'a> {
    pub graph: &'a GraphDoc,
    pub registry: &'a Registry,
    pub chains: &'a Chains,
}

/// How far each node is from the input's node.
struct Reach {
    /// Wires against the direction of the data.
    up: BTreeMap<NodeId, usize>,
    /// Wires in any direction.
    any: BTreeMap<NodeId, usize>,
    /// Nodes that get data from the input's node: a wire from one of them makes a loop.
    down: BTreeSet<NodeId>,
}

/// The nodes before and after each node, with the hidden links of Send and Receive.
struct Links {
    before: BTreeMap<NodeId, Vec<NodeId>>,
    after: BTreeMap<NodeId, Vec<NodeId>>,
}

impl Links {
    fn of(graph: &GraphDoc) -> Self {
        let mut all = Self {
            before: BTreeMap::new(),
            after: BTreeMap::new(),
        };
        for e in graph.edges.iter().chain(&links::hidden_edges(graph)) {
            let (from, to) = (e.from.node, e.to.node);
            all.add(from, to);
        }
        all
    }

    fn add(&mut self, from: NodeId, to: NodeId) {
        self.before.entry(to).or_default().push(from);
        self.after.entry(from).or_default().push(to);
    }

    /// Takes back the last [`Links::add`] of the same two nodes.
    fn take_back(&mut self, from: NodeId, to: NodeId) {
        self.before.entry(to).or_default().pop();
        self.after.entry(from).or_default().pop();
    }

    /// How far each node is from `node`; `start` as in [`Wiring::sources_for`].
    fn reach(&self, node: NodeId, start: &[NodeId]) -> Reach {
        let before = |n| self.before.get(&n).into_iter().flatten().copied();
        let after = |n| self.after.get(&n).into_iter().flatten().copied();
        let seeds = || {
            let near = start.iter().filter(|s| **s != node).map(|s| (*s, 1));
            std::iter::once((node, 0)).chain(near)
        };
        Reach {
            up: distances(seeds(), before),
            any: distances(seeds(), |n| before(n).chain(after(n))),
            down: self.all_after(node),
        }
    }

    /// `node` and all nodes before it.
    fn all_before(&self, node: NodeId) -> BTreeSet<NodeId> {
        walk(&self.before, [node])
    }

    /// `node` and all nodes after it.
    fn all_after(&self, node: NodeId) -> BTreeSet<NodeId> {
        walk(&self.after, [node])
    }
}

/// `from` and every node that `next` leads to from there.
fn walk(
    next: &BTreeMap<NodeId, Vec<NodeId>>,
    from: impl IntoIterator<Item = NodeId>,
) -> BTreeSet<NodeId> {
    let mut seen = BTreeSet::new();
    let mut todo: Vec<NodeId> = from.into_iter().collect();
    while let Some(n) = todo.pop() {
        if seen.insert(n) {
            todo.extend(next.get(&n).into_iter().flatten());
        }
    }
    seen
}

/// Breadth-first distances from `seeds` along `next`.
fn distances<I: Iterator<Item = NodeId>>(
    seeds: impl IntoIterator<Item = (NodeId, usize)>,
    next: impl Fn(NodeId) -> I,
) -> BTreeMap<NodeId, usize> {
    let mut seen: BTreeMap<NodeId, usize> = BTreeMap::new();
    let mut queue: VecDeque<(NodeId, usize)> = seeds.into_iter().collect();
    while let Some((n, d)) = queue.pop_front() {
        if seen.contains_key(&n) {
            continue;
        }
        seen.insert(n, d);
        queue.extend(next(n).map(|m| (m, d + 1)));
    }
    seen
}

impl<'a> Wiring<'a> {
    /// The rules with the built-in chains table.
    pub fn new(graph: &'a GraphDoc, registry: &'a Registry) -> Self {
        Self {
            graph,
            registry,
            chains: Chains::builtin(),
        }
    }

    fn spec(&self, id: NodeId) -> Option<&'static NodeSpec> {
        self.graph
            .nodes
            .get(&id)
            .and_then(|n| self.registry.spec(&n.type_id))
    }

    fn reach(&self, node: NodeId, start: &[NodeId]) -> Reach {
        Links::of(self.graph).reach(node, start)
    }

    /// Every output of the graph that can feed input `to`, best first (see the module text).
    ///
    /// `start` are nodes to treat as direct neighbours above the input's node, for a node that
    /// has no wire yet: the selected node, or the nodes above the port that a wire was pulled
    /// from. Give an empty list for a node that is already in the graph.
    ///
    /// Left out: an output that would make a loop, one that already feeds an input of the same
    /// kind on this node (the same shape for A and B does nothing), and an output without data
    /// (a node that only hands on an input without a wire). A wire that is in the input now does
    /// not matter here: the caller decides if it can be replaced.
    pub fn sources_for(&self, to: &PortRef, start: &[NodeId]) -> Vec<Source> {
        self.sources_within(to, &self.reach(to.node, start), Match::Kind)
    }

    /// [`Wiring::sources_for`] with a known reach, for a caller that asks for many inputs of one
    /// node, and without the matches that are worse than `worst`.
    fn sources_within(&self, to: &PortRef, reach: &Reach, worst: Match) -> Vec<Source> {
        let Some(spec) = self.spec(to.node) else {
            return Vec::new();
        };
        let Some(input) = all_inputs(spec).find(|i| i.id == to.port) else {
            return Vec::new();
        };
        let at = self.graph.nodes[&to.node].pos;
        let used: Vec<&PortRef> = self
            .graph
            .edges
            .iter()
            .filter(|e| e.to.node == to.node)
            .filter(|e| spec.input(&e.to.port).is_some_and(|i| i.kind == input.kind))
            .map(|e| &e.from)
            .collect();
        // (source, not the main output): the main output of a node goes before its other ones
        let mut found: Vec<(Source, bool)> = Vec::new();
        let ends: Vec<&ChainLink> = self.chains.to(spec.type_id, input.id).collect();
        for (&id, node) in &self.graph.nodes {
            let Some(from) = self.spec(id).filter(|_| !reach.down.contains(&id)) else {
                continue;
            };
            let main = main_output(from).map(|o| o.id);
            for out in from.outputs {
                let label = self
                    .chains
                    .by_label(from.type_id, out.id, spec.type_id, input.id);
                let rank = rank_in(&ends, label, from, out, spec, input);
                let Some(rank) = rank.filter(|r| *r <= worst) else {
                    continue;
                };
                let (t, i) = (spec.type_id, input.id);
                if self.chains.is_wrong(from.type_id, out.id, t, i) {
                    continue;
                }
                let port = PortRef::new(id, out.id);
                if used.contains(&&port) || hands_on_nothing(self.graph, from, id, out.id) {
                    continue;
                }
                let up = reach.up.get(&id);
                let source = Source {
                    from: port,
                    rank,
                    wires: *up.or_else(|| reach.any.get(&id)).unwrap_or(&usize::MAX),
                    upstream: up.is_some(),
                    distance: (node.pos[0] - at[0]).hypot(node.pos[1] - at[1]),
                };
                found.push((source, main != Some(out.id)));
            }
        }
        found.sort_by(|(a, side_a), (b, side_b)| {
            (a.rank, a.wires)
                .cmp(&(b.rank, b.wires))
                .then(a.distance.total_cmp(&b.distance))
                .then(a.from.node.cmp(&b.from.node))
                .then(side_a.cmp(side_b))
        });
        found.into_iter().map(|(s, _)| s).collect()
    }

    /// The one clear source among equal ones: the only one, or the one that all the others are
    /// upstream of. Palette Map reads Water Bodies and the Hydraulic Erosion before it, so both
    /// are as near to a node after it, but only Water Bodies has the ground as it is there.
    fn latest(&self, equal: &[&Source]) -> Option<PortRef> {
        let earlier = |s: &Source| {
            equal.iter().any(|o| {
                o.from.node != s.from.node
                    && self.graph.upstream(o.from.node).contains(&s.from.node)
            })
        };
        let mut last = equal.iter().filter(|s| !earlier(s));
        let first = last.next()?;
        last.next().is_none().then(|| first.from.clone())
    }

    /// True for an output with the ground itself, not a height of something else (Debris).
    fn is_ground(&self, p: &PortRef) -> bool {
        self.spec(p.node)
            .and_then(|s| s.output(&p.port))
            .is_some_and(|o| o.kind == PortKind::Height && same_label(o.label, "Height"))
    }

    /// The nodes of the terrain that another input of `node` reads already, at each of its
    /// stages: the source of that wire and all nodes before and after it. Empty when `input`
    /// reads no height or number.
    fn same_ground(&self, links: &Links, node: NodeId, input: &InputSpec) -> BTreeSet<NodeId> {
        let mut line = BTreeSet::new();
        if !matches!(input.kind, PortKind::Height | PortKind::Scalar) {
            return line;
        }
        for e in &self.graph.edges {
            if e.to.node == node && e.to.port != input.id && self.is_ground(&e.from) {
                line.extend(links.all_before(e.from.node));
                line.extend(links.all_after(e.from.node));
            }
        }
        line
    }

    /// True for an output that a muted node leaves empty: a muted node hands on only the ground
    /// of its primary input.
    fn is_muted(&self, p: &PortRef) -> bool {
        let handed_on = self.spec(p.node).and_then(|s| s.primary);
        self.graph.nodes.get(&p.node).is_some_and(|n| n.bypass)
            && handed_on.is_none_or(|(_, out)| out != p.port)
    }

    /// The nodes that make the ground which the primary input of `node` reads, as far as that
    /// ground is still in its place: a mask from one of them fits it. The search stops at an
    /// input that moves the ground ([`Chains::moves`]), and it does not go through masks.
    fn ground_makers(&self, node: NodeId) -> BTreeSet<NodeId> {
        self.ground_before(node, true)
    }

    /// [`Wiring::ground_makers`]; with `main_only` false also through the other ground inputs of
    /// `node` itself, such as B of Mask Blend.
    fn ground_before(&self, node: NodeId, main_only: bool) -> BTreeSet<NodeId> {
        let is_height = |k: PortKind| matches!(k, PortKind::Height | PortKind::Scalar);
        let edges = links::resolved_edges(self.graph);
        let mut makers = BTreeSet::new();
        let mut todo = vec![node];
        while let Some(at) = todo.pop() {
            let (Some(doc), Some(spec)) = (self.graph.nodes.get(&at), self.spec(at)) else {
                continue;
            };
            let first_only = (main_only && at == node) || doc.bypass;
            for e in edges.iter().filter(|e| e.to.node == at) {
                let primary = spec.primary.is_some_and(|(i, _)| i == e.to.port);
                let good = match first_only {
                    true => primary,
                    false => !self.chains.moves(doc, &e.to.port),
                };
                let out = self.spec(e.from.node).and_then(|s| s.output(&e.from.port));
                let kinds = spec.input(&e.to.port).is_some_and(|i| is_height(i.kind))
                    && out.is_some_and(|o| is_height(o.kind));
                if good && kinds && makers.insert(e.from.node) {
                    todo.push(e.from.node);
                }
            }
        }
        makers
    }

    /// The one clear source of `input` of `node`, or `None`.
    ///
    /// The best source upstream wins, when it is from the chains table or has the same label. The
    /// first required input is what the node works on: when it reads a height or a number, it
    /// takes the nearest Height upstream, because one further up is the ground before a later
    /// change. Of equal sources (same match, same number of wires) the later one wins; two that
    /// are not upstream of each other are not clear ([`Wiring::latest`]). A required
    /// input with nothing upstream takes the only node beside it that matches.
    ///
    /// Two keys of the table make this stricter for an input: `only` ([`Chains::is_only`]), and
    /// `follow` ([`Chains::follows`]), which leaves the mask of a blend open until B has a wire.
    ///
    /// An empty output of a muted node gives way to one with data. A control ([`is_control`])
    /// takes only a mask of the ground that the node works on ([`Wiring::ground_makers`]).
    fn clear_source(&self, node: NodeId, input: &InputSpec, start: &[NodeId]) -> Option<PortRef> {
        let spec = self.spec(node)?;
        let takes_ground = matches!(input.kind, PortKind::Height | PortKind::Scalar)
            && open_inputs(spec)
                .find(|i| i.required)
                .is_some_and(|i| i.id == input.id);
        let is_ground = |p: &PortRef| self.is_ground(p);
        let mut list = self.sources_for(&PortRef::new(node, input.id), start);
        let same = self.same_ground(&Links::of(self.graph), node, input);
        list.retain(|s| !(same.contains(&s.from.node) && is_ground(&s.from)));
        if let Some(of) = self.chains.follows(spec.type_id, input.id) {
            // the mask belongs to the shape in the other input, so no other node can give it
            let leader = self
                .graph
                .edges
                .iter()
                .find(|e| e.to.node == node && e.to.port == of)?
                .from
                .node;
            list.retain(|s| s.from.node == leader && s.rank == Match::Chain);
        }
        if self.chains.is_only(spec.type_id, input.id) {
            list.retain(|s| s.rank <= Match::Label);
        }
        let named = |s: &&Source| s.rank <= Match::Label;
        // a line of places or links has no ground that it must fit
        let is_line = input.kind == PortKind::Path && self.chains.is_only(spec.type_id, input.id);
        if is_control(spec, input) && !is_line {
            let makers = self.ground_makers(node);
            list.retain(|s| makers.contains(&s.from.node) && !self.is_muted(&s.from));
        } else if list
            .iter()
            .any(|s| s.upstream && named(&s) && !self.is_muted(&s.from))
        {
            list.retain(|s| !self.is_muted(&s.from));
        }
        let above = || list.iter().filter(|s| s.upstream);
        if takes_ground {
            let ground: Vec<&Source> = above().filter(|s| is_ground(&s.from)).collect();
            if let Some(near) = ground.iter().map(|s| s.wires).min() {
                let nearest: Vec<&Source> =
                    ground.into_iter().filter(|s| s.wires == near).collect();
                return self.latest(&nearest);
            }
        }
        if let Some(best) = above().find(named) {
            let equal: Vec<&Source> = above()
                .filter(|s| (s.rank, s.wires) == (best.rank, best.wires))
                .collect();
            return self.latest(&equal);
        }
        if !input.required {
            return None;
        }
        let beside: Vec<&Source> = list
            .iter()
            .filter(|s| !s.upstream && s.wires < usize::MAX)
            .filter(named)
            .collect();
        match beside[..] {
            [only] => Some(only.from.clone()),
            _ => None,
        }
    }

    /// The wires for the inputs of `node` that are still open and have one clear source, in the
    /// order of the inputs. A node that feeds one input is a neighbour for the inputs after it.
    /// `start` as in [`Wiring::sources_for`]. The wires fit together: none
    /// replaces a wire, needs a Convert node or makes a loop.
    pub fn extra_wires(&self, node: NodeId, start: &[NodeId]) -> Vec<Edge> {
        self.extra_wires_but(node, start, &[])
    }

    /// [`Wiring::extra_wires`] without the inputs `skip`.
    fn extra_wires_but(&self, node: NodeId, start: &[NodeId], skip: &[&str]) -> Vec<Edge> {
        let Some(spec) = self.spec(node) else {
            return Vec::new();
        };
        let mut g = self.graph.clone();
        let mut wires = Vec::new();
        for input in open_inputs(spec) {
            // the table names the one kind of source of an `only` input, so the user means it
            let only = self.chains.is_only(spec.type_id, input.id);
            let bag = self.bag_input(node).is_some_and(|i| i.id == input.id);
            let closed = input.kind == PortKind::Masks || is_control(spec, input);
            if input.variadic || (closed && !only && !bag) {
                continue;
            }
            if skip.contains(&input.id) {
                continue;
            }
            let to = PortRef::new(node, input.id);
            if g.edges.iter().any(|e| e.to == to) {
                continue;
            }
            let now = Wiring { graph: &g, ..*self };
            let from = match only || !bag {
                true => now.clear_source(node, input, start),
                false => None,
            };
            let from = if bag {
                now.bag_source(node, from)
            } else {
                from
            };
            let Some(from) = from else {
                continue;
            };
            let mut wire = Edge { from, to, slot: 0 };
            // a node beside this one can have more masks: Plant Cover for Mineral Deposits
            if bag && let Some((Some(from), _)) = now.fix_mask_set(spec, (&wire, input), None) {
                wire.from = from;
            }
            if g.connect(wire.clone()).is_ok() {
                wires.push(wire);
            }
        }
        wires
    }
}

/// What an add does about the other inputs of the new node ([`complete`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AddRules {
    /// Settings > Appearance > Add missing nodes.
    pub mode: MissingNodes,
    /// The line under the card of the new node will say which inputs are open, so the message
    /// does not say it again.
    pub line: bool,
    /// The world, for the first path of an added node.
    pub world: DRect,
}

impl AddRules {
    /// Only the wires with one clear source, and a message with each open input.
    pub fn wires_only(world: DRect) -> Self {
        Self {
            mode: MissingNodes::Never,
            line: false,
            world,
        }
    }

    /// The rules of the user's settings, for a node that is added in `state`.
    pub fn of(state: &AppState) -> Self {
        let mode = state.prefs.ui.add_missing;
        Self {
            mode,
            line: mode != MissingNodes::Never && state.ui.canvas_drawn("editor"),
            world: state.doc.project.world.rect,
        }
    }

    /// Where the inputs of a new node start to look from: `start`, or nothing for a loose node
    /// (`None`), which stays as it is. With Always the first node of an empty graph gets its
    /// missing nodes too: there is nothing else that it could be meant for.
    pub fn start(&self, graph: &GraphDoc, start: Option<Vec<NodeId>>) -> Option<Vec<NodeId>> {
        let first = self.mode == MissingNodes::Always && graph.nodes.is_empty();
        start.or_else(|| first.then(Vec::new))
    }
}

/// What [`complete`] adds to the step that adds a node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Completion {
    /// The missing nodes at their places (only with [`MissingNodes::Always`]).
    pub nodes: Vec<(NodeId, NodeDoc)>,
    /// The wires, in the order to make them, after the nodes are there.
    pub wires: Vec<Edge>,
    /// The Masks wires of other nodes that go through the new node now: (before, after).
    pub moved: Vec<(Edge, Edge)>,
    /// What to tell the user; `None` when there is nothing to say.
    pub message: Option<String>,
}

impl Completion {
    /// The operations for the undo step of the add.
    pub fn ops(&self) -> impl Iterator<Item = GraphOp> + '_ {
        let nodes = self.nodes.iter().map(|(id, node)| GraphOp::AddNode {
            id: *id,
            node: node.clone(),
        });
        let moved = self.moved.iter().cloned();
        nodes
            .chain(self.wires.iter().cloned().map(GraphOp::Connect))
            .chain(moved.flat_map(|(old, new)| [GraphOp::Disconnect(old), GraphOp::Connect(new)]))
    }

    /// The ids of [`Completion::nodes`].
    pub fn added(&self) -> Vec<NodeId> {
        self.nodes.iter().map(|(id, _)| *id).collect()
    }
}

/// The name of the undo step that adds a node of this label together with `more` missing nodes.
pub fn add_label(label: &str, more: &[NodeId]) -> String {
    if more.is_empty() {
        format!("Add {label}")
    } else {
        format!("Add {label} and missing nodes")
    }
}

/// The other wires for a node that `patch` adds to `graph`, and with [`MissingNodes::Always`]
/// the nodes that it needs. Call it with the patch that adds the node and its first wire, and
/// put the result into the same undo step.
pub fn complete(
    graph: &GraphDoc,
    registry: &Registry,
    patch: &GraphPatch,
    node: NodeId,
    start: &[NodeId],
    rules: &AddRules,
) -> Completion {
    let mut after = graph.clone();
    if patch.apply(&mut after).is_err() {
        return Completion::default();
    }
    let wiring = Wiring::new(&after, registry);
    let plan = match rules.mode {
        MissingNodes::Always => wiring.missing_plan(node, start, rules.world),
        MissingNodes::Ask | MissingNodes::Never => None,
    };
    // the plan has the wires with one clear source too
    let plan = plan.unwrap_or_else(|| MissingPlan {
        wires: wiring.extra_wires(node, start),
        ..MissingPlan::default()
    });
    let nodes = placed_nodes(&after, registry, node, &plan);
    after.nodes.extend(nodes.iter().cloned());
    after.edges.extend(plan.wires.iter().cloned());
    let moved = Wiring::new(&after, registry).handed_on(node);
    let message = missing_message(&after, registry, node, &plan, rules.line);
    let handed_on = Wiring::new(&after, registry).handed_on_text(node, &moved);
    let message: Vec<String> = message.into_iter().chain(handed_on).collect();
    Completion {
        message: (!message.is_empty()).then(|| message.join(" ")),
        nodes,
        wires: plan.wires,
        moved,
    }
}

/// The patch that adds `node` with its first wire, for [`complete`].
pub fn add_patch(id: NodeId, node: NodeDoc, first: Option<&Edge>) -> GraphPatch {
    let mut ops = vec![GraphOp::AddNode { id, node }];
    ops.extend(first.cloned().map(GraphOp::Connect));
    GraphPatch { ops }
}

/// Set what an added Output writes to the input that `wire` goes to. Without this an Output
/// added after a color, a mask or points still writes Height, which has no wire, and the build
/// stops. A color file is 8-bit and points are a table, as Output has no other good start for
/// them. Another node type, and an Output with Write already set, stays as it is.
pub fn start_values(node: &mut NodeDoc, wire: &Edge) {
    if node.type_id != OUTPUT_TYPE || node.params.get("port").is_some() {
        return;
    }
    let more = match wire.to.port.as_str() {
        "color" => Some(("depth", "u8")),
        "points" => Some(("format", "csv")),
        "mask" => None,
        _ => return,
    };
    for (id, option) in [("port", wire.to.port.as_str())].into_iter().chain(more) {
        node.params.set(id, ParamValue::Enum(option.into()));
    }
}

/// The nodes that feed `node` directly: the start nodes for a new node that is put before it.
pub fn feeders(graph: &GraphDoc, node: NodeId) -> Vec<NodeId> {
    graph.incoming(node).iter().map(|e| e.from.node).collect()
}

/// The labels of the required inputs of `node` that have no wire, in the order on the card.
pub fn missing_inputs(graph: &GraphDoc, registry: &Registry, node: NodeId) -> Vec<&'static str> {
    let Some(spec) = graph
        .nodes
        .get(&node)
        .and_then(|n| registry.spec(&n.type_id))
    else {
        return Vec::new();
    };
    open_inputs(spec)
        .filter(|i| i.required && !has_wire(graph, node, i.id))
        .map(|i| i.label)
        .collect()
}

fn has_wire(graph: &GraphDoc, node: NodeId, port: &str) -> bool {
    graph
        .edges
        .iter()
        .any(|e| e.to.node == node && e.to.port == port)
}

/// What the user reads after an add: "Connected: Value, Flow.", and "Not connected: Color. Connect
/// Color of Palette Map to Color." when a required input has no source. `None` when one input at
/// most has a wire and no required input is open: the user sees that wire. With `line` the line
/// under the card names the open inputs, so the message leaves them out.
pub fn message(graph: &GraphDoc, registry: &Registry, node: NodeId, line: bool) -> Option<String> {
    let spec = graph
        .nodes
        .get(&node)
        .and_then(|n| registry.spec(&n.type_id))?;
    let mut wired: Vec<&str> = open_inputs(spec)
        .filter(|i| has_wire(graph, node, i.id))
        .map(|i| i.label)
        .collect();
    if spec.maskable && has_wire(graph, node, FX_MASK) {
        wired.push("Mask");
    }
    let missing = match line {
        true => Vec::new(),
        false => missing_inputs(graph, registry, node),
    };
    if wired.len() < 2 && missing.is_empty() {
        return None;
    }
    let mut text = Vec::new();
    if !wired.is_empty() {
        text.push(format!("Connected: {}.", wired.join(", ")));
    }
    if !missing.is_empty() {
        text.push(not_connected(registry, spec, &missing));
    }
    Some(text.join(" "))
}

/// "Not connected: Color, Water Depth.", and what usually goes to the first of these inputs.
fn not_connected(registry: &Registry, spec: &NodeSpec, missing: &[&str]) -> String {
    let first = open_inputs(spec).find(|i| missing.first() == Some(&i.label));
    let usual = first.and_then(|i| usual_text(registry, Chains::builtin(), spec, i));
    let text = format!("Not connected: {}.", missing.join(", "));
    match usual {
        Some(usual) => format!("{text} {usual}"),
        None => text,
    }
}

#[cfg(test)]
mod tests;
