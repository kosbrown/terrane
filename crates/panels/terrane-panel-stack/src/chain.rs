//! Stack detection (plan 4 "Stack view", decision 12): a stack is a maximal chain of nodes joined
//! primary output to primary input, where every joining output has a single consumer.
//!
//! The rules, for an edge `a.p -> b.q`:
//! - `q` is `b`'s primary input and that input has exactly this one wire;
//! - `p` has exactly one consumer (this wire): a fan-out ends the stack below it;
//! - `p` is `a`'s primary output, or `a` has no primary pair at all (a source such as a noise or a
//!   table can be the base of a stack); a node without a primary pair that would continue into
//!   two stacks continues into none.
//!
//! Every node of the document is in exactly one stack (a node on its own is a stack of one).
//! Stacks are listed bottom first (base at index 0, the last step at the end), in the order of
//! their base in the graph's topological order, ties by node id, so the result never depends on
//! the order of the edges in the file.

use std::collections::{BTreeMap, BTreeSet};

use terrane_core::graph::{Edge, GraphDoc, NodeId};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;

/// One stack: node ids from the base (index 0) to the last step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    pub nodes: Vec<NodeId>,
}

impl Stack {
    /// The base (first step).
    pub fn base(&self) -> NodeId {
        self.nodes[0]
    }

    /// The last step (shown on top).
    pub fn tail(&self) -> NodeId {
        self.nodes[self.nodes.len() - 1]
    }

    /// Number of nodes.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Never true: a stack has at least one node.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Position of `id` in the stack.
    pub fn index_of(&self, id: NodeId) -> Option<usize> {
        self.nodes.iter().position(|n| *n == id)
    }
}

/// The spec of a node of the document (`None` for a node whose pack is not installed).
pub fn spec_of(g: &GraphDoc, reg: &Registry, id: NodeId) -> Option<&'static NodeSpec> {
    g.nodes.get(&id).and_then(|n| reg.spec(&n.type_id))
}

/// The primary input of a node, if it has a primary pair.
pub fn primary_in(g: &GraphDoc, reg: &Registry, id: NodeId) -> Option<&'static str> {
    spec_of(g, reg, id).and_then(|s| s.primary).map(|p| p.0)
}

/// The primary output of a node, if it has a primary pair.
pub fn primary_out(g: &GraphDoc, reg: &Registry, id: NodeId) -> Option<&'static str> {
    spec_of(g, reg, id).and_then(|s| s.primary).map(|p| p.1)
}

/// The wire that joins `b` to the node below it in its stack, if there is one (see the module
/// rules). Only the wire into `b`'s primary input is considered.
pub fn link_below<'a>(g: &'a GraphDoc, reg: &Registry, b: NodeId) -> Option<&'a Edge> {
    let pin = primary_in(g, reg, b)?;
    let mut into = g
        .edges
        .iter()
        .filter(|e| e.to.node == b && e.to.port == pin);
    let e = into.next()?;
    if into.next().is_some() || e.from.node == b {
        return None;
    }
    let a = e.from.node;
    let a_spec = spec_of(g, reg, a)?;
    match a_spec.primary {
        Some((_, pout)) if pout != e.from.port => return None,
        Some(_) => {}
        None => {
            // a source continues into at most one stack
            if candidates_above(g, reg, a) != 1 {
                return None;
            }
        }
    }
    let consumers = g.edges.iter().filter(|x| x.from == e.from).count();
    (consumers == 1).then_some(e)
}

/// Number of wires out of `a` that go alone into a primary input, from an output with a single
/// consumer (used for nodes without a primary pair).
fn candidates_above(g: &GraphDoc, reg: &Registry, a: NodeId) -> usize {
    g.edges
        .iter()
        .filter(|e| e.from.node == a)
        .filter(|e| g.edges.iter().filter(|x| x.from == e.from).count() == 1)
        .filter(|e| primary_in(g, reg, e.to.node) == Some(e.to.port.as_str()))
        .filter(|e| {
            g.edges
                .iter()
                .filter(|x| x.to.node == e.to.node && x.to.port == e.to.port)
                .count()
                == 1
        })
        .count()
}

/// Every stack of the document (see the module rules).
pub fn detect(g: &GraphDoc, reg: &Registry) -> Vec<Stack> {
    let mut below: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    let mut above: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    for &b in g.nodes.keys() {
        if let Some(e) = link_below(g, reg, b) {
            let a = e.from.node;
            if g.nodes.contains_key(&a) && !above.contains_key(&a) {
                below.insert(b, a);
                above.insert(a, b);
            }
        }
    }
    let order: Vec<NodeId> = g
        .topo_order()
        .unwrap_or_else(|_| g.nodes.keys().copied().collect());
    let rank: BTreeMap<NodeId, usize> = order.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let mut bases: Vec<NodeId> = g
        .nodes
        .keys()
        .copied()
        .filter(|n| !below.contains_key(n))
        .collect();
    bases.sort_by_key(|n| (rank.get(n).copied().unwrap_or(usize::MAX), *n));
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for base in bases {
        let mut nodes = vec![base];
        seen.insert(base);
        let mut cur = base;
        while let Some(&next) = above.get(&cur) {
            if !seen.insert(next) {
                break;
            }
            nodes.push(next);
            cur = next;
        }
        out.push(Stack { nodes });
    }
    out
}

/// The stack that holds `id`, with its index in the list.
pub fn find(stacks: &[Stack], id: NodeId) -> Option<(usize, &Stack)> {
    stacks
        .iter()
        .enumerate()
        .find(|(_, s)| s.nodes.contains(&id))
}

/// The wires into `id` other than the one that joins it to the node below: the side inputs shown
/// as chips on its row. Ordered by the node's input order, then slot.
pub fn side_inputs<'a>(g: &'a GraphDoc, reg: &Registry, id: NodeId) -> Vec<&'a Edge> {
    let chain = link_below(g, reg, id).cloned();
    let order: Vec<&str> = spec_of(g, reg, id)
        .map(|s| s.inputs.iter().map(|i| i.id).collect())
        .unwrap_or_default();
    let mut v: Vec<&Edge> = g
        .edges
        .iter()
        .filter(|e| e.to.node == id && Some(*e) != chain.as_ref())
        .collect();
    v.sort_by_key(|e| {
        (
            order
                .iter()
                .position(|p| *p == e.to.port)
                .unwrap_or(usize::MAX),
            e.to.port.clone(),
            e.slot,
        )
    });
    v
}

#[cfg(test)]
mod tests;
