//! Check connections and connect by itself: [`Wiring::auto_connect`] looks at the wires of some
//! nodes, or of the whole graph, and says what to change, with a reason for each change.
//!
//! # The rules
//!
//! The rules run again until nothing changes, so a second call finds nothing to do.
//!
//! 1. **Wrong pairs** (`wrong` in the chains table): an output that this input must not get, also
//!    when it comes through Mask Combine. The right source takes its place. When the graph has no
//!    right source, the wire goes: the node works better without it. An entry with `better` is
//!    only wrong while the graph has the better source.
//! 2. **Tints** (`tints`): a color that goes past Water Tint or Lava Tint while the result of that
//!    node goes nowhere. The picture then misses the water or the lava.
//! 3. **Old ground**: a mask from before a new shape (Volcano) for a node that works on the ground
//!    after it, when a later node gives an output with the same name. Without such a node, the wire
//!    goes when the input only replaces an estimate from the ground (`estimates`).
//! 4. **Mask sets**: masks go from node to node along the ground (see `masks.rs`), and of the nodes
//!    that the table names, the last one of the line has the masks of all nodes before it. Masks
//!    from before a new ground get no wire, only a notice.
//! 5. **Open inputs**: a required input, and each other input with one clear source
//!    ([`Wiring::extra_wires`]).
//!
//! # What it never does
//!
//! It adds and deletes no node and makes no loop. An open input of `estimates` stays open. A
//! wire that none of these rules knows stays as it is: a painted mask for Soil, or a depth that
//! goes through Field Math, can be just what the user wants. A result that nothing uses gets only
//! a notice.

use super::*;
use crate::guide::chains::Wrong;

/// The name of the command, of its undo step and of its card menu item.
pub const AUTO_CONNECT: &str = "Auto connect";

const COMBINE_MASKS: &str = "basic.combine_masks";
/// Gives a picture, with its depth as a height.
const CAMERA_VIEW: &str = "render.camera_view";
const COLLECTOR: &str = "life.mask_collector";
const COLOR_LAYERS: &str = "color.color_layers";
/// A graph is stable after a few rounds. The limit is only for a table with a mistake.
const MAX_ROUNDS: usize = 12;

/// One change of [`AutoConnect`]: a new wire, a wire with another source, or a wire that goes.
#[derive(Clone, Debug, PartialEq)]
pub struct WireChange {
    pub old: Option<Edge>,
    pub new: Option<Edge>,
    /// One or two sentences for the user.
    pub why: String,
}

/// What [`Wiring::auto_connect`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoConnect {
    pub changes: Vec<WireChange>,
    /// What only the user can decide, one or two sentences each.
    pub notices: Vec<String>,
}

impl AutoConnect {
    /// The operations for one undo step: first all wires that go, then all new ones.
    pub fn patch(&self) -> GraphPatch {
        let gone = self.changes.iter().filter_map(|c| c.old.clone());
        let new = self.changes.iter().filter_map(|c| c.new.clone());
        GraphPatch {
            ops: gone
                .map(GraphOp::Disconnect)
                .chain(new.map(GraphOp::Connect))
                .collect(),
        }
    }

    /// "Connected 4 wires, changed 2." in numbers of wires, or that nothing changed.
    pub fn summary(&self) -> String {
        let count = |old: bool, new: bool| {
            let is = |c: &&WireChange| c.old.is_some() == old && c.new.is_some() == new;
            self.changes.iter().filter(is).count()
        };
        let parts: Vec<String> = [
            ("connected", count(false, true)),
            ("changed", count(true, true)),
            ("removed", count(true, false)),
        ]
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .enumerate()
        .map(|(i, (word, n))| match (i, n) {
            (0, 1) => format!("{word} 1 wire"),
            (0, n) => format!("{word} {n} wires"),
            (_, n) => format!("{word} {n}"),
        })
        .collect();
        if parts.is_empty() {
            return "No wires changed.".into();
        }
        let mut text = parts.join(", ");
        text[..1].make_ascii_uppercase();
        text + "."
    }
}

/// A wire and the input that it goes to.
type Input<'e> = (&'e Edge, &'static InputSpec);

/// A new source for a wire (`None`: no wire) and the reason.
type Fix = (Option<PortRef>, String);

impl<'a> Wiring<'a> {
    /// What to change at the inputs of `nodes` (empty: of all nodes), see the module text.
    /// `graph` stays as it is: the caller applies [`AutoConnect::patch`].
    pub fn auto_connect(&self, nodes: &BTreeSet<NodeId>) -> AutoConnect {
        let mut order: Vec<NodeId> = match nodes.is_empty() {
            true => self.graph.nodes.keys().copied().collect(),
            false => nodes.iter().copied().collect(),
        };
        // from left to right: a node that gets its ground is a source for the nodes after it
        let x = |id: &NodeId| self.graph.nodes.get(id).map_or(0.0, |n| n.pos[0]);
        order.sort_by(|a, b| x(a).total_cmp(&x(b)).then(a.cmp(b)));

        let mut g = self.graph.clone();
        let mut why: BTreeMap<(PortRef, u32), String> = BTreeMap::new();
        for _ in 0..MAX_ROUNDS {
            let mut changed = false;
            for &id in &order {
                // first the open inputs: a wrong wire can be the only way to the right source
                changed |= self.fill(&mut g, id, &mut why);
                changed |= self.repair(&mut g, id, &mut why);
            }
            if !changed {
                break;
            }
        }
        AutoConnect {
            changes: self.changes(&g, &why),
            notices: Wiring { graph: &g, ..*self }.notices(&order),
        }
    }

    /// Rules 1 to 4 for the wired inputs of `node`. True when a wire changed.
    fn repair(
        &self,
        g: &mut GraphDoc,
        node: NodeId,
        why: &mut BTreeMap<(PortRef, u32), String>,
    ) -> bool {
        let into: Vec<Edge> = g.incoming(node).into_iter().cloned().collect();
        let mut changed = false;
        for e in into {
            let Some((new, reason)) = (Wiring { graph: g, ..*self }).fix(&e) else {
                continue;
            };
            g.disconnect(&e);
            let new = new.map(|from| Edge { from, ..e.clone() });
            if let Some(Err(_)) = new.map(|n| g.connect(n)) {
                g.edges.push(e);
                continue;
            }
            why.insert((e.to, e.slot), reason);
            changed = true;
        }
        changed
    }

    /// Rule 5 for the open inputs of `node`. True when it has a new wire.
    fn fill(
        &self,
        g: &mut GraphDoc,
        node: NodeId,
        why: &mut BTreeMap<(PortRef, u32), String>,
    ) -> bool {
        let now = Wiring { graph: g, ..*self };
        if g.nodes.get(&node).is_none_or(|n| n.bypass) {
            return false;
        }
        // a plan without new nodes has a source in the graph for each need, also for a loose node
        // (the world is only for the path of a new node)
        let world = DRect::new(glam::DVec2::ZERO, glam::DVec2::ONE);
        let plan = now.missing_plan(node, &[], world);
        let wires = plan
            .filter(|p| p.nodes.is_empty())
            .map_or_else(|| now.extra_wires(node, &[]), |p| p.wires);
        let wires: Vec<(Edge, String)> = wires
            .into_iter()
            .filter(|e| now.is_wanted(e) && now.new_shape_after(e).is_none())
            .map(|e| {
                let reason = now.reason(&e);
                (e, reason)
            })
            .collect();
        let mut changed = false;
        for (e, reason) in wires {
            let key = (e.to.clone(), e.slot);
            if g.connect(e).is_ok() {
                why.insert(key, reason);
                changed = true;
            }
        }
        changed
    }

    /// False for a clear wire that can still be wrong. Water Tint and the like color the ground:
    /// not each color fits them. And an optional input can be open for a reason: a color for one
    /// layer shows one thing, such as the roads, water colors under Water Tint are not seen, and a
    /// map in place of an estimate changes much.
    fn is_wanted(&self, e: &Edge) -> bool {
        let Some((spec, input)) = self.end(&e.to) else {
            return false;
        };
        if input.kind == PortKind::Color && self.chains.is_tint(spec.type_id) {
            return self.why_of(&e.from, &e.to).is_some();
        }
        let bag = input.kind == PortKind::Masks;
        if input.required || bag || self.chains.is_only(spec.type_id, input.id) {
            return true;
        }
        if self.chains.is_estimate(spec.type_id, input.id) {
            return false;
        }
        if main_output(spec).is_none_or(|o| o.kind != PortKind::Color) {
            return true;
        }
        let out = || self.graph.edges.iter().filter(|o| o.from.node == e.to.node);
        let layer = out()
            .any(|o| self.graph.nodes[&o.to.node].type_id == COLOR_LAYERS && o.to.port != "base");
        !(layer || (input.id != "flow" && self.before_tint(e.to.node)))
    }

    /// True when a node of the list `tints` comes after `node`.
    fn before_tint(&self, node: NodeId) -> bool {
        let after = Links::of(self.graph).all_after(node);
        let mut after = after.iter().filter(|n| **n != node);
        after.any(|n| self.chains.is_tint(self.type_of(*n)))
    }

    pub(super) fn end(&self, p: &PortRef) -> Option<(&'static NodeSpec, &'static InputSpec)> {
        let spec = self.spec(p.node)?;
        Some((spec, all_inputs(spec).find(|i| i.id == p.port)?))
    }

    /// What is wrong with the wire `e`, from the first rule that knows it.
    fn fix(&self, e: &Edge) -> Option<Fix> {
        let (spec, input) = self.end(&e.to)?;
        if input.variadic || !self.graph.nodes.contains_key(&e.from.node) {
            return None;
        }
        let wire: Input<'_> = (e, input);
        self.fix_wrong(spec, wire)
            .or_else(|| self.fix_tint(wire))
            .or_else(|| self.fix_old_ground(wire))
            .or_else(|| self.fix_mask_set(spec, wire, None))
            .filter(|(new, _)| new.as_ref() != Some(&e.from) && (new.is_some() || !input.required))
    }

    /// The graph without the wire `e`, for a search of another source.
    fn without(&self, e: &Edge) -> GraphDoc {
        let mut g = self.graph.clone();
        g.disconnect(e);
        g
    }

    pub(super) fn type_of(&self, node: NodeId) -> &str {
        self.graph
            .nodes
            .get(&node)
            .map_or("", |n| n.type_id.as_str())
    }

    fn wrong(&self, from: &PortRef, to: &PortRef) -> Option<&'a Wrong> {
        let (a, b) = (self.type_of(from.node), self.type_of(to.node));
        self.chains.wrong(a, &from.port, b, &to.port)
    }

    /// Rule 1.
    fn fix_wrong(&self, spec: &NodeSpec, (e, input): Input<'_>) -> Option<Fix> {
        if let Some(wrong) = self.wrong(&e.from, &e.to) {
            let g = self.without(e);
            let now = Wiring { graph: &g, ..*self };
            let Some(better) = &wrong.better else {
                let new = now.clear_source(e.to.node, input, &[]);
                let new = new.filter(|p| self.is_named(p, spec, input));
                return Some((new, wrong.why.clone()));
            };
            let all = now.sources_for(&e.to, &[]);
            let is_better =
                |p: &PortRef| self.type_of(p.node) == better.type_id && p.port == better.port;
            let mut good = all.iter().filter(|s| is_better(&s.from));
            let (one, more) = (good.next()?, good.next());
            let used = more.is_some()
                || self.is_muted(&one.from)
                || self.mask_makers(e.from.node).contains(&one.from.node);
            return (!used).then(|| (Some(one.from.clone()), wrong.why.clone()));
        }
        // through a node that joins masks: one good mask and one that does not belong there
        let join = self.graph.nodes.get(&e.from.node)?;
        let union = |v: &ParamValue| matches!(v, ParamValue::Enum(o) if o == "union");
        if join.type_id != COMBINE_MASKS || !join.params.get("operation").is_none_or(union) {
            return None;
        }
        let joined = self.graph.incoming(e.from.node);
        let wrong = joined.iter().find_map(|j| self.wrong(&j.from, &e.to))?;
        let mut good = joined
            .iter()
            .filter(|j| self.is_named(&j.from, spec, input));
        match (good.next(), good.next()) {
            (Some(one), None) if wrong.better.is_none() => {
                Some((Some(one.from.clone()), wrong.why.clone()))
            }
            _ => None,
        }
    }

    /// True for an output that the table names for `input`, or one with the same label.
    fn is_named(&self, from: &PortRef, spec: &NodeSpec, input: &InputSpec) -> bool {
        let Some(source) = self.spec(from.node) else {
            return false;
        };
        let out = source.output(&from.port);
        out.and_then(|o| rank(self.chains, source, o, spec, input))
            .is_some_and(|r| r <= Match::Label)
    }

    /// Rule 2. Only for a graph with an Output: the rule needs to know what the build uses.
    fn fix_tint(&self, (e, input): Input<'_>) -> Option<Fix> {
        if input.kind != PortKind::Color || self.chains.is_tint(self.type_of(e.to.node)) {
            return None;
        }
        let links = Links::of(self.graph);
        let built = |n: NodeId| {
            let after = links.all_after(n);
            after.iter().any(|n| self.type_of(*n) == OUTPUT_TYPE)
        };
        if !built(e.to.node) {
            return None;
        }
        let mut idle = self.graph.edges.iter().filter(|t| {
            let to = t.to.node;
            t.from == e.from
                && t.to.port == "color"
                && self.chains.is_tint(self.type_of(to))
                && self.graph.nodes.get(&to).is_some_and(|n| !n.bypass)
                && self.needs(to).is_empty()
                && !built(to)
        });
        let (tint, None) = (idle.next()?, idle.next()) else {
            return None;
        };
        let what = self.why_of(&tint.from, &tint.to).unwrap_or_default();
        let why = format!(
            "{what} Before, nothing used the result of {}.",
            self.name(tint.to.node)
        );
        let out = main_output(self.spec(tint.to.node)?)?.id;
        Some((Some(PortRef::new(tint.to.node, out)), why.trim().into()))
    }

    /// The nodes that make the ground which `node` works on, the last one too.
    pub(super) fn ground_line(&self, node: NodeId) -> BTreeSet<NodeId> {
        let Some(spec) = self.spec(node) else {
            return BTreeSet::new();
        };
        let number = |i: &&InputSpec| matches!(i.kind, PortKind::Height | PortKind::Scalar);
        let primary = spec.primary.and_then(|(i, _)| spec.input(i));
        let input = primary
            .filter(number)
            .or_else(|| open_inputs(spec).find(|i| i.required && number(i)));
        let wire = input.and_then(|i| {
            let mut all = self.graph.edges.iter();
            all.find(|e| e.to.node == node && e.to.port == i.id)
        });
        let Some(last) = wire
            .filter(|e| self.is_ground(&e.from))
            .map(|e| e.from.node)
        else {
            return BTreeSet::new();
        };
        let mut line = self.ground_makers(last);
        line.insert(last);
        line
    }

    /// The first node with a new shape between the source of `e` and the ground that the node of
    /// `e` works on, and the nodes of that ground. The source must be a part of this ground, but
    /// not a shape itself: the mask of a volcano stays right when another shape comes after it.
    fn new_shape_after(&self, e: &Edge) -> Option<(NodeId, BTreeSet<NodeId>)> {
        let is_shape = |n: NodeId| {
            let heights = &self.chains.combine.new_shape;
            heights.iter().any(|h| h.type_id == self.type_of(n))
        };
        if is_shape(e.from.node) {
            return None;
        }
        let line = self.ground_line(e.to.node);
        if !line.contains(&e.from.node) || self.is_ground(&e.from) {
            return None;
        }
        let shape = |n: &NodeId| {
            is_shape(*n)
                && !self.graph.nodes[n].bypass
                && self.graph.upstream(*n).contains(&e.from.node)
        };
        let node = line.iter().copied().find(shape)?;
        Some((node, line))
    }

    /// Rule 3.
    fn fix_old_ground(&self, (e, input): Input<'_>) -> Option<Fix> {
        if input.kind == PortKind::Masks {
            return None;
        }
        let (shape, line) = self.new_shape_after(e)?;
        let from = self.spec(e.from.node)?.output(&e.from.port)?;
        let g = self.without(e);
        let now = Wiring { graph: &g, ..*self };
        let all = now.sources_within(&e.to, &now.reach(e.to.node, &[]), Match::Label);
        let later: Vec<&Source> = all
            .iter()
            .filter(|s| {
                let out = self.spec(s.from.node).and_then(|f| f.output(&s.from.port));
                out.is_some_and(|o| same_label(o.label, from.label) && o.kind == from.kind)
                    && line.contains(&s.from.node)
                    && !self.is_muted(&s.from)
                    && self.graph.upstream(s.from.node).contains(&shape)
            })
            .collect();
        let mut why = format!(
            "{} is from before {} changed the ground.",
            self.output_name(&e.from),
            self.name(shape)
        );
        let new = self.latest(&later);
        if new.is_none() {
            if !self.chains.is_estimate(self.type_of(e.to.node), input.id) {
                return None;
            }
            why += &format!(
                " Without this wire, {} looks at the new ground.",
                self.name(e.to.node)
            );
        }
        Some((new, why))
    }

    /// The nodes whose masks come out of the Masks output of `node`.
    pub(super) fn mask_makers(&self, node: NodeId) -> BTreeSet<NodeId> {
        let mut makers = BTreeSet::new();
        let mut todo = vec![node];
        while let Some(at) = todo.pop() {
            let type_id = self.type_of(at);
            // a muted node only hands masks on
            if !self.graph.nodes.get(&at).is_some_and(|n| n.bypass) {
                if type_id != COLLECTOR && !makers.insert(at) {
                    continue;
                }
                let some_stop = self.chains.drop_masks.iter().any(|t| t == type_id);
                if some_stop || self.chains.replaces_masks(type_id) {
                    continue;
                }
            }
            let into = self.graph.edges.iter().filter(|e| e.to.node == at);
            let sets =
                into.filter(|e| self.end(&e.to).is_some_and(|i| i.1.kind == PortKind::Masks));
            todo.extend(sets.map(|e| e.from.node));
        }
        makers
    }

    /// Rule 4. `new`: only this node is a source, for a node that was just added.
    pub(super) fn fix_mask_set(
        &self,
        spec: &NodeSpec,
        (e, input): Input<'_>,
        new: Option<NodeId>,
    ) -> Option<Fix> {
        if self.bag_input(e.to.node).is_none_or(|i| i.id != input.id) {
            return None;
        }
        let ground = self.mask_ground(e.to.node);
        let givers = self.mask_givers(&ground);
        let only = self.chains.is_only(spec.type_id, input.id);
        let have = self.mask_makers(e.from.node);
        let links = Links::of(self.graph);
        let after = links.all_after(e.to.node);
        // only a node after the source can have its masks too
        let has_source = (have.contains(&e.from.node)).then(|| links.all_after(e.from.node));
        let mut better: Vec<(NodeId, BTreeSet<NodeId>)> = Vec::new();
        for (&id, doc) in &self.graph.nodes {
            let from = PortRef::new(id, "masks");
            let named = only
                && self
                    .chains
                    .to(spec.type_id, input.id)
                    .any(|c| c.from.type_id == doc.type_id && c.from.port == from.port);
            if id == e.from.node
                || new.is_some_and(|n| n != id)
                || after.contains(&id)
                || has_source.as_ref().is_some_and(|a| !a.contains(&id))
                || !(givers.contains(&id) || named && self.can_give_named(id, &ground))
            {
                continue;
            }
            let all = self.mask_makers(id);
            let more = all.len() > have.len() || self.type_of(e.from.node) == COLLECTOR;
            if more && all.is_superset(&have) {
                better.push((id, all));
            }
        }
        let best = better.iter().max_by_key(|(_, all)| all.len())?;
        let clear = |(id, all): &(NodeId, BTreeSet<NodeId>)| {
            *id == best.0 || (all.len() < best.1.len() && best.1.is_superset(all))
        };
        if !better.iter().all(clear) {
            return None;
        }
        let new = PortRef::new(best.0, "masks");
        let why = format!(
            "{} has all masks of {} too.",
            self.output_name(&new),
            self.name(e.from.node)
        );
        Some((Some(new), why))
    }

    /// The sentence of the table for a pair of ports.
    fn why_of(&self, from: &PortRef, to: &PortRef) -> Option<&'a str> {
        let (a, b) = (self.type_of(from.node), self.type_of(to.node));
        let mut all = self.chains.chains.iter();
        all.find(|c| {
            (c.from.type_id.as_str(), c.from.port.as_str()) == (a, from.port.as_str())
                && (c.to.type_id.as_str(), c.to.port.as_str()) == (b, to.port.as_str())
        })
        .map(|c| c.why.as_str())
    }

    /// Why rule 5 makes the wire `e`.
    fn reason(&self, e: &Edge) -> String {
        if let Some(why) = self.why_of(&e.from, &e.to) {
            return why.into();
        }
        if self.is_ground(&e.from) {
            return "This is the last ground before the node.".into();
        }
        "The output and the input belong together.".into()
    }

    /// The name of a node on its card.
    fn name(&self, node: NodeId) -> String {
        let own = self.graph.nodes.get(&node).and_then(|n| n.label.clone());
        own.unwrap_or_else(|| self.spec(node).map_or("?", |s| s.label).into())
    }

    /// "Flow of Water Bodies".
    fn output_name(&self, p: &PortRef) -> String {
        let out = self.spec(p.node).and_then(|s| s.output(&p.port));
        let label = out.map_or(p.port.as_str(), |o| o.label);
        format!("{label} of {}", self.name(p.node))
    }

    /// "Mask set of Mineral Deposits, Natural Ways: now from Plant Cover."
    pub(super) fn handed_on_text(&self, node: NodeId, moved: &[(Edge, Edge)]) -> Option<String> {
        let names: Vec<String> = moved.iter().map(|(_, e)| self.name(e.to.node)).collect();
        let text = || {
            format!(
                "Mask set of {}: now from {}.",
                names.join(", "),
                self.name(node)
            )
        };
        (!names.is_empty()).then(text)
    }

    /// Why `node` has no masks: a node after the masks makes a new ground.
    fn old_masks_text(&self, node: NodeId) -> Option<String> {
        let input = self.bag_input(node)?;
        if has_wire(self.graph, node, input.id) {
            return None;
        }
        let old = self.mask_ground(node).old;
        let gives = |n: &&NodeId| self.gives_masks(**n);
        // the last one, which has the masks of the others too
        let last = self.last_ones(old.keys().filter(gives).copied());
        let last = last.first()?;
        let (from, shape) = (self.name(*last), self.name(old[last]));
        Some(format!(
            "{} gets no masks from {from}. {shape} makes a new ground, and the old masks do not \
             fit it.",
            self.name(node)
        ))
    }

    fn input_name(&self, p: &PortRef) -> String {
        let label = self.end(p).map_or(p.port.as_str(), |(_, i)| i.label);
        format!("{label} of {}", self.name(p.node))
    }

    /// One change for the user: what, and why.
    pub fn change_text(&self, c: &WireChange) -> String {
        let what = match (&c.old, &c.new) {
            (Some(old), Some(new)) => format!(
                "Changed {}: now {}, before {}.",
                self.input_name(&new.to),
                self.output_name(&new.from),
                self.output_name(&old.from)
            ),
            (Some(old), None) => format!(
                "Disconnected {} from {}.",
                self.output_name(&old.from),
                self.input_name(&old.to)
            ),
            (None, Some(new)) => format!(
                "Connected {} to {}.",
                self.output_name(&new.from),
                self.input_name(&new.to)
            ),
            (None, None) => String::new(),
        };
        format!("{what} {}", c.why)
    }

    /// The differences between the graph and `g`, in the order of the nodes.
    fn changes(&self, g: &GraphDoc, why: &BTreeMap<(PortRef, u32), String>) -> Vec<WireChange> {
        let at = |g: &GraphDoc, to: &PortRef, slot: u32| {
            let mut all = g.edges.iter();
            all.find(|e| e.to == *to && e.slot == slot).cloned()
        };
        why.iter()
            .map(|((to, slot), why)| WireChange {
                old: at(self.graph, to, *slot),
                new: at(g, to, *slot),
                why: why.clone(),
            })
            .filter(|c| c.old != c.new)
            .collect()
    }

    /// True for a node whose result is only good for other nodes: it gives a ground, joins masks
    /// or joins colors. Maps and pictures are also good to look at.
    fn is_step(&self, node: NodeId) -> bool {
        let t = self.type_of(node);
        let main = self.spec(node).and_then(main_output);
        main.is_some_and(|o| o.kind == PortKind::Height) && t != CAMERA_VIEW
            || [COMBINE_MASKS, COLLECTOR, COLOR_LAYERS].contains(&t)
            || self.chains.is_tint(t)
    }

    /// What stays open for the user at `nodes`.
    fn notices(&self, nodes: &[NodeId]) -> Vec<String> {
        let mut text = Vec::new();
        for &id in nodes {
            for input in self.needs(id) {
                let Some(spec) = self.spec(id) else { continue };
                let name = self.input_name(&PortRef::new(id, input.id));
                let usual = usual_text(self.registry, self.chains, spec, input);
                text.push(match usual {
                    Some(usual) => format!("{name} is not connected. {usual}"),
                    None => format!("{name} is not connected."),
                });
            }
            text.extend(self.old_masks_text(id));
            let into = self.graph.incoming(id).into_iter();
            let old = |e: &Edge| Some((e.from.node, self.new_shape_after(e)?.0));
            // one sentence for all wires from the same node
            let old: BTreeSet<(NodeId, NodeId)> = into.filter_map(old).collect();
            for (from, shape) in old {
                let (name, from, shape) = (self.name(id), self.name(from), self.name(shape));
                text.push(format!(
                    "{name} uses {from}, which is before {shape}. So {name} does not show the new \
                     ground. Put {shape} before {from}."
                ));
            }
        }
        let is_output = |id: &NodeId| self.type_of(*id) == OUTPUT_TYPE;
        if self.graph.nodes.keys().any(is_output) {
            let edges = self.graph.edges_with_links();
            for &id in nodes {
                let used = is_output(&id) || edges.iter().any(|e| e.from.node == id);
                let wired = edges.iter().any(|e| e.to.node == id);
                if !used && wired && self.is_step(id) {
                    let name = self.name(id);
                    text.push(format!(
                        "Nothing uses the result of {name}. Connect it, or delete the node."
                    ));
                }
            }
        }
        text
    }
}

/// "Connect Color of Palette Map to Color.": what usually goes to `input`. `None` when the table has
/// nothing for it.
pub fn usual_text(
    registry: &Registry,
    chains: &Chains,
    spec: &NodeSpec,
    input: &InputSpec,
) -> Option<String> {
    let ends = chains.suppliers(spec.type_id, input.id, input.kind);
    let names: Vec<String> = ends
        .iter()
        .filter_map(|e| {
            let s = registry.spec(&e.type_id)?;
            Some(format!("{} of {}", s.output(&e.port)?.label, s.label))
        })
        .take(2)
        .collect();
    (!names.is_empty()).then(|| format!("Connect {} to {}.", names.join(" or "), input.label))
}

#[cfg(test)]
mod tests;
