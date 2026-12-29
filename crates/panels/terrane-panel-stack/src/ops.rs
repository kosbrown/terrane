//! Stack edits as pure functions of the document (plan 4 "Stack view"): reorder, add, delete and
//! bypass. Each returns the graph panel's [`Plan`] (one atomic `GraphPatch`, one undo step), so
//! the stack and the graph make the same `Edit`s. Delete is the graph's delete with auto-bridge.
//!
//! A reorder rewires the chain: the wire that fed the base feeds the new base, each step feeds the
//! next through its primary pair, and the consumers of the old last step are fed by the new last
//! step (same ports, same slots). Side inputs keep their wires. A reorder is refused, and the
//! document left as it was, when a new wire would join kinds that do not connect without a
//! Convert node, when a node without a primary input would sit above another, or when the new
//! wires would close a loop.

use std::collections::BTreeSet;

use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::wiring::AddRules;
use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_panel_graph::frames;
use terrane_panel_graph::model::{self, Side};
use terrane_panel_graph::ops::{self as gops, LOOP_MESSAGE, Plan};

use crate::chain::{self, Stack, spec_of};

/// Horizontal distance between a new step and its neighbour on the canvas.
const STEP_X: f32 = 240.0;

/// The name of a node as shown on its row: its label, else its type's label, else its type id.
pub fn title(g: &GraphDoc, reg: &Registry, id: NodeId) -> String {
    let Some(n) = g.nodes.get(&id) else {
        return format!("Node {}", id.0);
    };
    n.label
        .clone()
        .or_else(|| reg.spec(&n.type_id).map(|s| s.label.to_string()))
        .unwrap_or_else(|| n.type_id.clone())
}

fn plan(label: impl Into<String>) -> Plan {
    Plan {
        label: label.into(),
        ops: Vec::new(),
        select: Vec::new(),
        converted: None,
    }
}

fn kind_out(g: &GraphDoc, reg: &Registry, node: NodeId, port: &str) -> Option<PortKind> {
    gops::port_kind(g, reg, &PortRef::new(node, port), Side::Out)
}

fn kind_in(g: &GraphDoc, reg: &Registry, node: NodeId, port: &str) -> Option<PortKind> {
    gops::port_kind(g, reg, &PortRef::new(node, port), Side::In)
}

/// The refusal when an output of kind `from` would feed the input `port` of `to`.
fn kind_message(g: &GraphDoc, reg: &Registry, from: PortKind, to: NodeId, k: PortKind) -> String {
    format!(
        "This order would wire {} into the {} input of {}. The order was not changed.",
        model::kind_word(from),
        model::kind_word(k),
        title(g, reg, to)
    )
}

/// Check that `from` (an output) may feed `to` (an input) without a Convert node.
fn check_link(g: &GraphDoc, reg: &Registry, from: &PortRef, to: &PortRef) -> Result<(), String> {
    let fk =
        kind_out(g, reg, from.node, &from.port).ok_or("A node of the stack is not installed.")?;
    let tk = kind_in(g, reg, to.node, &to.port).ok_or("A node of the stack is not installed.")?;
    if model::direct(fk, tk) {
        Ok(())
    } else {
        Err(kind_message(g, reg, fk, to.node, tk))
    }
}

/// The wires of a stack: the one into the base (if the base has a primary input and it is
/// wired), the joins between steps (bottom first), and the consumers of the last step.
#[derive(Clone, Debug, PartialEq)]
pub struct ChainWires {
    pub upstream: Option<Edge>,
    pub joins: Vec<Edge>,
    pub downstream: Vec<Edge>,
}

/// The wires of `stack` in `g`; `None` if the stack is not a chain of `g` any more.
pub fn chain_wires(g: &GraphDoc, reg: &Registry, stack: &Stack) -> Option<ChainWires> {
    let base = stack.base();
    let upstream = chain::primary_in(g, reg, base).and_then(|pin| {
        g.edges
            .iter()
            .find(|e| e.to.node == base && e.to.port == pin)
            .cloned()
    });
    let mut joins = Vec::new();
    for w in stack.nodes.windows(2) {
        let e = chain::link_below(g, reg, w[1])?;
        if e.from.node != w[0] {
            return None;
        }
        joins.push(e.clone());
    }
    let tail = stack.tail();
    let downstream = match chain::primary_out(g, reg, tail) {
        Some(pout) => g
            .edges
            .iter()
            .filter(|e| e.from.node == tail && e.from.port == pout)
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    Some(ChainWires {
        upstream,
        joins,
        downstream,
    })
}

/// The output a node of a stack feeds the next step from: its primary output; for a base without
/// a primary pair, the output of its current join.
fn chain_out(g: &GraphDoc, reg: &Registry, wires: &ChainWires, id: NodeId) -> Option<String> {
    chain::primary_out(g, reg, id)
        .map(str::to_owned)
        .or_else(|| {
            wires
                .joins
                .iter()
                .find(|e| e.from.node == id)
                .map(|e| e.from.port.clone())
        })
}

/// Rewire `stack` into the order `order` (bottom first, the same nodes). See the module doc.
fn plan_order(
    g: &GraphDoc,
    reg: &Registry,
    stack: &Stack,
    order: &[NodeId],
    label: String,
) -> Result<Plan, String> {
    let wires = chain_wires(g, reg, stack).ok_or("The stack changed. Try again.")?;
    let mut p = plan(label);
    // a node without a primary input can only be the base
    for &n in &order[1..] {
        if chain::primary_in(g, reg, n).is_none() {
            return Err(format!(
                "{} has no primary input, so it stays at the bottom of its stack.",
                title(g, reg, n)
            ));
        }
    }
    let outs: Vec<String> = order
        .iter()
        .map(|&n| chain_out(g, reg, &wires, n).ok_or("A node of the stack has no output."))
        .collect::<Result<_, _>>()?;
    let mut new_edges = Vec::new();
    if let Some(u) = &wires.upstream {
        let pin = chain::primary_in(g, reg, order[0]).ok_or_else(|| {
            format!(
                "{} has no primary input, so it cannot take the stack's input.",
                title(g, reg, order[0])
            )
        })?;
        new_edges.push(Edge {
            from: u.from.clone(),
            to: PortRef::new(order[0], pin),
            slot: u.slot,
        });
    }
    for i in 1..order.len() {
        let pin = chain::primary_in(g, reg, order[i]).ok_or("A step has no primary input.")?;
        new_edges.push(Edge {
            from: PortRef::new(order[i - 1], &outs[i - 1]),
            to: PortRef::new(order[i], pin),
            slot: 0,
        });
    }
    let last = order.len() - 1;
    for d in &wires.downstream {
        new_edges.push(Edge {
            from: PortRef::new(order[last], &outs[last]),
            to: d.to.clone(),
            slot: d.slot,
        });
    }
    for e in &new_edges {
        check_link(g, reg, &e.from, &e.to)?;
    }
    let old: Vec<Edge> = wires
        .upstream
        .iter()
        .chain(&wires.joins)
        .chain(&wires.downstream)
        .cloned()
        .collect();
    p.ops.extend(old.into_iter().map(GraphOp::Disconnect));
    p.ops.extend(new_edges.into_iter().map(GraphOp::Connect));
    validate(g, &p)?;
    Ok(p)
}

/// Apply the plan to a copy: a loop or an occupied input refuses it.
fn validate(g: &GraphDoc, p: &Plan) -> Result<(), String> {
    let mut copy = g.clone();
    GraphPatch { ops: p.ops.clone() }
        .apply(&mut copy)
        .map(|_| ())
        .map_err(|e| match e {
            terrane_core::graph::GraphError::Cycle => LOOP_MESSAGE.to_string(),
            other => other.to_string(),
        })
}

/// Move the step at `from` to position `to` (indices bottom first). One undo step labelled
/// "Move <name> up/down"; the moved node is selected. `Ok` with an empty plan when nothing moves.
pub fn plan_reorder(
    g: &GraphDoc,
    reg: &Registry,
    stack: &Stack,
    from: usize,
    to: usize,
) -> Result<Plan, String> {
    let n = stack.len();
    if from >= n || to >= n {
        return Err("That position is not in the stack.".into());
    }
    if from == to {
        return Ok(plan("Move"));
    }
    let mut order = stack.nodes.clone();
    let id = order.remove(from);
    order.insert(to, id);
    let dir = if to > from { "up" } else { "down" };
    let mut p = plan_order(
        g,
        reg,
        stack,
        &order,
        format!("Move {} {dir}", title(g, reg, id)),
    )?;
    p.select = vec![id];
    Ok(p)
}

/// Where a new step goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Below `stack.nodes[i]` (new index `i`).
    Below(usize),
    /// Above `stack.nodes[i]` (new index `i + 1`); above the last step adds a new last step.
    Above(usize),
}

impl Place {
    /// The index the new node gets.
    pub fn index(self) -> usize {
        match self {
            Place::Below(i) => i,
            Place::Above(i) => i + 1,
        }
    }
}

/// The wires around position `at` of a stack: the output that will feed a new step there, the
/// inputs (with slots) the new step will feed, and the old wires it replaces.
struct Slot {
    feed: Option<PortRef>,
    takes: Vec<(PortRef, u32)>,
    remove: Vec<Edge>,
}

fn slot_at(g: &GraphDoc, reg: &Registry, stack: &Stack, at: usize) -> Result<Slot, String> {
    let wires = chain_wires(g, reg, stack).ok_or("The stack changed. Try again.")?;
    let n = stack.len();
    if at > n {
        return Err("That position is not in the stack.".into());
    }
    if at == 0 {
        let base = stack.base();
        let pin = chain::primary_in(g, reg, base).ok_or_else(|| {
            format!(
                "{} has no primary input, so nothing can go below it.",
                title(g, reg, base)
            )
        })?;
        return Ok(Slot {
            feed: wires.upstream.as_ref().map(|u| u.from.clone()),
            takes: vec![(PortRef::new(base, pin), 0)],
            remove: wires.upstream.iter().cloned().collect(),
        });
    }
    if at == n {
        let tail = stack.tail();
        let out = chain_out(g, reg, &wires, tail)
            .or_else(|| single_output(g, reg, tail))
            .ok_or_else(|| format!("{} has no output to build on.", title(g, reg, tail)))?;
        return Ok(Slot {
            feed: Some(PortRef::new(tail, &out)),
            takes: wires
                .downstream
                .iter()
                .map(|d| (d.to.clone(), d.slot))
                .collect(),
            remove: wires.downstream.clone(),
        });
    }
    let j = wires.joins[at - 1].clone();
    Ok(Slot {
        feed: Some(j.from.clone()),
        takes: vec![(j.to.clone(), 0)],
        remove: vec![j],
    })
}

/// The only output of a node, for a stack of one without a primary pair.
fn single_output(g: &GraphDoc, reg: &Registry, id: NodeId) -> Option<String> {
    let s = spec_of(g, reg, id)?;
    match s.outputs {
        [o] => Some(o.id.to_string()),
        _ => None,
    }
}

/// True if a node of `spec` fits the slot (its primary pair takes the kinds of the wires there
/// without a Convert node).
fn fits(g: &GraphDoc, reg: &Registry, slot: &Slot, spec: &NodeSpec) -> bool {
    let Some((pin, pout)) = spec.primary else {
        return false;
    };
    let (Some(i), Some(o)) = (spec.input(pin), spec.output(pout)) else {
        return false;
    };
    let in_ok = slot.feed.as_ref().is_none_or(|f| {
        kind_out(g, reg, f.node, &f.port).is_some_and(|k| model::direct(k, i.kind))
    });
    let out_ok = slot
        .takes
        .iter()
        .all(|(t, _)| kind_in(g, reg, t.node, &t.port).is_some_and(|k| model::direct(o.kind, k)));
    in_ok && out_ok
}

/// The node types that can be added at `place` of `stack`: those with a primary pair whose kinds
/// fit the wires there. Sorted by label, then type id.
pub fn addable(
    g: &GraphDoc,
    reg: &Registry,
    stack: &Stack,
    place: Place,
) -> Vec<&'static NodeSpec> {
    let Ok(slot) = slot_at(g, reg, stack, place.index()) else {
        return Vec::new();
    };
    let mut v: Vec<&'static NodeSpec> = reg
        .iter()
        .map(|n| n.spec())
        .filter(|s| fits(g, reg, &slot, s))
        .collect();
    v.sort_by(|a, b| a.label.cmp(b.label).then(a.type_id.cmp(b.type_id)));
    v
}

/// Add a node of `type_id` into `stack` at `place`, wired through its primary pair. One undo
/// step "Add <label>"; the new node is selected.
pub fn plan_add(
    g: &GraphDoc,
    reg: &Registry,
    stack: &Stack,
    place: Place,
    type_id: &str,
) -> Result<Plan, String> {
    let spec = reg
        .spec(type_id)
        .ok_or_else(|| format!("The node type `{type_id}` is not installed."))?;
    let (pin, pout) = spec
        .primary
        .ok_or_else(|| format!("{} has no primary input and output.", spec.label))?;
    let at = place.index();
    let slot = slot_at(g, reg, stack, at)?;
    if !fits(g, reg, &slot, spec) {
        return Err(format!(
            "{} does not fit here: its kinds do not match.",
            spec.label
        ));
    }
    let id = NodeId(g.next_id);
    let mut node = NodeDoc::new(spec.type_id);
    node.pos = new_pos(g, stack, at);
    let mut p = plan(format!("Add {}", spec.label));
    p.ops.push(GraphOp::AddNode { id, node });
    p.ops
        .extend(slot.remove.iter().cloned().map(GraphOp::Disconnect));
    if let Some(f) = &slot.feed {
        p.ops.push(GraphOp::Connect(Edge {
            from: f.clone(),
            to: PortRef::new(id, pin),
            slot: 0,
        }));
    }
    for (t, s) in &slot.takes {
        p.ops.push(GraphOp::Connect(Edge {
            from: PortRef::new(id, pout),
            to: t.clone(),
            slot: *s,
        }));
    }
    p.select = vec![id];
    validate(g, &p)?;
    Ok(p)
}

/// Connect the side inputs of the step that `plan` adds, by the rules of
/// [`terrane_app_core::wiring`], in the same undo step. They look from the step below the new
/// one. Returns the message for the user.
pub fn connect_inputs(
    g: &GraphDoc,
    reg: &Registry,
    plan: &mut Plan,
    rules: &AddRules,
) -> Option<String> {
    let id = *plan.select.first()?;
    let start: Vec<NodeId> = plan
        .ops
        .iter()
        .filter_map(|op| match op {
            GraphOp::Connect(e) if e.to.node == id => Some(e.from.node),
            _ => None,
        })
        .collect();
    gops::connect_inputs(g, reg, plan, &start, rules).1
}

/// A canvas position for a new step: right of the node below it, or left of the base.
fn new_pos(g: &GraphDoc, stack: &Stack, at: usize) -> [f32; 2] {
    let pos = |id: NodeId| g.nodes.get(&id).map_or([0.0, 0.0], |n| n.pos);
    let p = if at == 0 {
        let b = pos(stack.base());
        [b[0] - STEP_X, b[1]]
    } else {
        let b = pos(stack.nodes[at - 1]);
        [b[0] + STEP_X / 2.0, b[1] + 96.0]
    };
    model::snap(p)
}

/// Delete steps: the graph's delete with auto-bridge (the step below feeds the step above).
pub fn plan_delete(g: &GraphDoc, reg: &Registry, ids: &BTreeSet<NodeId>) -> Plan {
    gops::plan_delete(g, reg, ids)
}

/// The graph panel's delete as one transaction: [`plan_delete`], and graph frames lose the deleted
/// nodes in the same step. `None` when nothing is deleted.
pub fn delete_tx(project: &Project, reg: &Registry, ids: &BTreeSet<NodeId>) -> Option<Transaction> {
    let plan = plan_delete(&project.graph, reg, ids);
    if plan.is_empty() {
        return None;
    }
    let mut tx = plan.into_tx();
    let mut fr = frames::load(project);
    let n: usize = fr.iter().map(|f| f.nodes.len()).sum();
    for f in &mut fr {
        f.nodes.retain(|id| !ids.contains(id));
    }
    if fr.iter().map(|f| f.nodes.len()).sum::<usize>() != n {
        tx.push(frames::store(&fr));
    }
    Some(tx)
}

/// Toggle bypass of one node: the same edit as the graph's Ctrl+E.
pub fn bypass_tx(g: &GraphDoc, id: NodeId) -> Option<Transaction> {
    let n = g.nodes.get(&id)?;
    Some(Transaction::new("Bypass").with(Edit::SetBypass {
        node: id,
        bypass: !n.bypass,
    }))
}

#[cfg(test)]
mod tests;
