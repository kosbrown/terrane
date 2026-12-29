//! Graph document, immutable snapshots for evaluation, and patches (plan 2.3, 2.4).
//!
//! Owner: E0b.
//!
//! [`GraphDoc`] is the serialisable document part of a graph (E6 embeds it in the project file).
//! [`GraphSnapshot`] is a cheap, shared, read-only copy the evaluator plans against.
//! [`GraphPatch`] is a list of edits that applies atomically and returns its inverse; actions
//! return one (`ActionResult::GraphEdits`).
//!
//! Send and Receive nodes link by a channel name without a drawn wire; [`links`] makes that
//! link a real edge for the loop checks and resolves it (and Wire Points) for evaluation (HL14).

pub mod links;

use crate::data::Connect;
use crate::error::NodeError;
use crate::params::{ParamValue, Params};
use crate::registry::Registry;
use crate::spec::NodeSpec;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use thiserror::Error;

/// Id of a node in one document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u64);

/// One node of the document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeDoc {
    pub type_id: String,
    #[serde(default)]
    pub params: Params,
    #[serde(default)]
    pub bypass: bool,
    /// Per-node resolution override (256 ... 8192), `None` = inherit.
    #[serde(default)]
    pub override_res: Option<u32>,
    #[serde(default)]
    pub label: Option<String>,
    /// Position on the graph canvas.
    #[serde(default)]
    pub pos: [f32; 2],
    /// The user's short note on the node (HL13); `None` when it has none. Not part of what the
    /// node computes. Left out of the file when `None`, so files without notes save unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl NodeDoc {
    /// A node of `type_id` with empty params (filled with defaults when normalised).
    pub fn new(type_id: &str) -> Self {
        Self {
            type_id: type_id.to_string(),
            params: Params::new(),
            bypass: false,
            override_res: None,
            label: None,
            pos: [0.0; 2],
            note: None,
        }
    }

    /// A node that the user adds now: it holds the start values of its type
    /// ([`crate::params::ParamSpec::start`]). A node of a file or of a paste is [`Self::new`].
    pub fn fresh(spec: &NodeSpec) -> Self {
        let mut node = Self::new(spec.type_id);
        node.params = fresh_params(spec);
        node
    }
}

/// The parameters of a new node of `spec`: only those whose start value is not the default.
pub fn fresh_params(spec: &NodeSpec) -> Params {
    let mut params = Params::new();
    for p in spec.params {
        if let Some(v) = p.start {
            params.set(p.id, v.into());
        }
    }
    params
}

/// A port of a node.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PortRef {
    pub node: NodeId,
    pub port: String,
}

impl PortRef {
    pub fn new(node: NodeId, port: &str) -> Self {
        Self {
            node,
            port: port.to_string(),
        }
    }
}

/// A wire from an output to an input slot (slot orders the connections of a variadic input).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Edge {
    pub from: PortRef,
    pub to: PortRef,
    #[serde(default)]
    pub slot: u32,
}

/// Graph errors.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum GraphError {
    #[error("no node {0:?}")]
    NoNode(NodeId),
    #[error("node {0:?} already exists")]
    NodeExists(NodeId),
    #[error("This would create a loop")]
    Cycle,
    #[error("input {0:?} slot {1} is already connected")]
    Occupied(PortRef, u32),
    #[error("no such edge")]
    NoEdge,
}

/// A problem found by [`GraphDoc::check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphIssue {
    pub node: NodeId,
    pub msg: String,
    /// The error the node gives when it runs with this problem, where there is one: a required
    /// input without a wire, a parameter that is not valid.
    pub cause: Option<NodeError>,
}

/// The graph document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GraphDoc {
    pub nodes: BTreeMap<NodeId, NodeDoc>,
    pub edges: Vec<Edge>,
    /// Next free id.
    pub next_id: u64,
}

impl GraphDoc {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a node with a fresh id.
    pub fn add_node(&mut self, n: NodeDoc) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id += 1;
        self.nodes.insert(id, n);
        id
    }

    /// Add a node with a given id (patches, loading).
    pub fn insert_node(&mut self, id: NodeId, n: NodeDoc) -> Result<(), GraphError> {
        if self.nodes.contains_key(&id) {
            return Err(GraphError::NodeExists(id));
        }
        self.nodes.insert(id, n);
        self.next_id = self.next_id.max(id.0 + 1);
        Ok(())
    }

    /// Remove a node and its edges; returns them.
    pub fn remove_node(&mut self, id: NodeId) -> Option<(NodeDoc, Vec<Edge>)> {
        let n = self.nodes.remove(&id)?;
        let (gone, keep): (Vec<_>, Vec<_>) = self
            .edges
            .drain(..)
            .partition(|e| e.from.node == id || e.to.node == id);
        self.edges = keep;
        Some((n, gone))
    }

    /// True if a wire from `from` to `to` would close a loop.
    pub fn would_create_cycle(&self, from: NodeId, to: NodeId) -> bool {
        from == to || self.upstream(from).contains(&to)
    }

    /// Connect; errors on missing nodes, loops and occupied slots. Port names and kinds are
    /// checked by [`GraphDoc::check`] against a registry.
    pub fn connect(&mut self, e: Edge) -> Result<(), GraphError> {
        for n in [e.from.node, e.to.node] {
            if !self.nodes.contains_key(&n) {
                return Err(GraphError::NoNode(n));
            }
        }
        if self.would_create_cycle(e.from.node, e.to.node) {
            return Err(GraphError::Cycle);
        }
        if self.edges.iter().any(|x| x.to == e.to && x.slot == e.slot) {
            return Err(GraphError::Occupied(e.to.clone(), e.slot));
        }
        self.edges.push(e);
        Ok(())
    }

    /// Remove an edge; false if it was not there.
    pub fn disconnect(&mut self, e: &Edge) -> bool {
        let n = self.edges.len();
        self.edges.retain(|x| x != e);
        self.edges.len() != n
    }

    /// Edges into a node, ordered by port then slot.
    pub fn incoming(&self, id: NodeId) -> Vec<&Edge> {
        let mut v: Vec<_> = self.edges.iter().filter(|e| e.to.node == id).collect();
        v.sort_by(|a, b| (&a.to.port, a.slot).cmp(&(&b.to.port, b.slot)));
        v
    }

    /// Edges out of a node, in document order.
    pub fn outgoing(&self, id: NodeId) -> Vec<&Edge> {
        self.edges.iter().filter(|e| e.from.node == id).collect()
    }

    /// Every node `id` depends on (transitively), not including `id`. Hidden links count.
    pub fn upstream(&self, id: NodeId) -> BTreeSet<NodeId> {
        let edges = self.edges_with_links();
        let mut seen = BTreeSet::new();
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            for e in edges.iter().filter(|e| e.to.node == n) {
                if seen.insert(e.from.node) {
                    stack.push(e.from.node);
                }
            }
        }
        seen.remove(&id);
        seen
    }

    /// The drawn wires and the hidden links of Send and Receive nodes.
    pub fn edges_with_links(&self) -> Vec<Edge> {
        let mut v = self.edges.clone();
        v.extend(links::hidden_edges(self));
        v
    }

    /// Nodes in dependency order; ties by id (deterministic). Errors on a loop (hidden links
    /// count).
    pub fn topo_order(&self) -> Result<Vec<NodeId>, GraphError> {
        let edges = self.edges_with_links();
        let mut indeg: BTreeMap<NodeId, usize> = self.nodes.keys().map(|k| (*k, 0)).collect();
        // An edge from a node that does not exist (a damaged document) is ignored here: it is
        // not a loop (`check` reports the missing source).
        for e in edges
            .iter()
            .filter(|e| self.nodes.contains_key(&e.from.node))
        {
            if let Some(d) = indeg.get_mut(&e.to.node) {
                *d += 1;
            }
        }
        let mut ready: BTreeSet<NodeId> = indeg
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(k, _)| *k)
            .collect();
        let mut out = Vec::with_capacity(self.nodes.len());
        while let Some(n) = ready.pop_first() {
            out.push(n);
            for e in edges.iter().filter(|e| e.from.node == n) {
                if let Some(d) = indeg.get_mut(&e.to.node) {
                    *d -= 1;
                    if *d == 0 {
                        ready.insert(e.to.node);
                    }
                }
            }
        }
        if out.len() == self.nodes.len() {
            Ok(out)
        } else {
            Err(GraphError::Cycle)
        }
    }

    /// Check the document against a registry: unknown types, unknown ports, kinds that need a
    /// Convert node, missing required inputs, several wires into a single input, invalid params
    /// and loops.
    pub fn check(&self, reg: &Registry) -> Vec<GraphIssue> {
        let mut out = Vec::new();
        let mut push = |node: NodeId, msg: String, cause: Option<NodeError>| {
            out.push(GraphIssue { node, msg, cause });
        };
        if self.topo_order().is_err() {
            push(NodeId(u64::MAX), "the graph has a loop".into(), None);
        }
        let senders = links::senders(self);
        for (node, msg) in self.link_issues(&senders) {
            let unlinked = self
                .nodes
                .get(&node)
                .is_some_and(|n| links::unlinked(n, &senders).is_some());
            let cause = (unlinked && self.incoming(node).is_empty())
                .then(|| NodeError::MissingInput(links::PASS_PORT.into()));
            push(node, msg, cause);
        }
        let hidden = links::hidden_edges(self);
        for (id, n) in &self.nodes {
            let Some(spec) = reg.spec(&n.type_id) else {
                push(*id, format!("unknown node type `{}`", n.type_id), None);
                continue;
            };
            if let Err(e) = Params::normalize(spec.params, &n.params) {
                push(*id, e.to_string(), Some(e));
            }
            let inc = self.incoming(*id);
            for i in spec.inputs {
                let linked = hidden
                    .iter()
                    .filter(|e| e.to.node == *id && e.to.port == i.id);
                let count = inc.iter().filter(|e| e.to.port == i.id).count() + linked.count();
                // The hidden input of a Receive takes no wire: the link issue names its channel.
                let hidden_input = links::is_hidden_input(&n.type_id, i.id);
                if i.required && count == 0 && !hidden_input {
                    let msg = format!("required input `{}` is not connected", i.id);
                    push(*id, msg, Some(NodeError::MissingInput(i.id.into())));
                }
                if !i.variadic && count > 1 {
                    push(*id, format!("input `{}` has {count} wires", i.id), None);
                }
            }
            let fx = crate::spec::framework::FX_MASK;
            let fx_count = inc.iter().filter(|e| e.to.port == fx).count();
            if spec.framework_input(fx).is_some() && fx_count > 1 {
                push(*id, format!("input `{fx}` has {fx_count} wires"), None);
            }
            for e in inc {
                let ins_kind = match spec.input(&e.to.port) {
                    Some(i) => i.kind,
                    None => match spec.framework_input(&e.to.port) {
                        Some(k) => k,
                        None => {
                            push(*id, format!("no input `{}`", e.to.port), None);
                            continue;
                        }
                    },
                };
                let from = self
                    .nodes
                    .get(&e.from.node)
                    .and_then(|f| reg.spec(&f.type_id));
                match from.and_then(|s| s.output(&e.from.port)) {
                    None => push(
                        *id,
                        format!("source of `{}` has no output `{}`", e.to.port, e.from.port),
                        None,
                    ),
                    Some(o) if o.kind.connect_to(ins_kind) == Connect::NeedsConvert => push(
                        *id,
                        format!(
                            "`{}` needs a Convert node ({:?} to {:?})",
                            e.to.port, o.kind, ins_kind
                        ),
                        None,
                    ),
                    Some(_) => {}
                }
            }
        }
        out
    }
}

impl GraphDoc {
    /// Set (`Some`) or remove (`None`) a parameter; returns the old value. A change of the
    /// channel of a Send or Receive node that would close a loop through the hidden link is
    /// refused with [`GraphError::Cycle`] and changes nothing.
    pub fn set_param(
        &mut self,
        node: NodeId,
        param: &str,
        value: Option<ParamValue>,
    ) -> Result<Option<ParamValue>, GraphError> {
        let n = self.nodes.get(&node).ok_or(GraphError::NoNode(node))?;
        let relinks = param == links::CHANNEL_PARAM && links::is_link_end(&n.type_id);
        let had_loop = relinks && self.topo_order().is_err();
        let old = self.write_param(node, param, value)?;
        if relinks && !had_loop && self.topo_order().is_err() {
            self.write_param(node, param, old)?;
            return Err(GraphError::Cycle);
        }
        Ok(old)
    }

    /// Remove a node and its wires like [`GraphDoc::remove_node`], but refuse with
    /// [`GraphError::Cycle`] when removing a Send node would hand its channel to another Send
    /// whose link closes a loop.
    fn remove_node_checked(&mut self, id: NodeId) -> Result<(NodeDoc, Vec<Edge>), GraphError> {
        let relinks = self
            .nodes
            .get(&id)
            .is_some_and(|n| links::channel(n).is_some() && n.type_id == links::SEND_TYPE);
        let had_loop = relinks && self.topo_order().is_err();
        let (node, edges) = self.remove_node(id).ok_or(GraphError::NoNode(id))?;
        if relinks && !had_loop && self.topo_order().is_err() {
            self.nodes.insert(id, node);
            self.edges.extend(edges);
            return Err(GraphError::Cycle);
        }
        Ok((node, edges))
    }

    fn write_param(
        &mut self,
        node: NodeId,
        param: &str,
        value: Option<ParamValue>,
    ) -> Result<Option<ParamValue>, GraphError> {
        let n = self.nodes.get_mut(&node).ok_or(GraphError::NoNode(node))?;
        Ok(match value {
            Some(v) => {
                let old = n.params.get(param).cloned();
                n.params.set(param, v);
                old
            }
            None => n.params.remove(param),
        })
    }

    /// Problems of the hidden links: a drawn wire into a Receive, a Receive whose channel has no
    /// Send (or no channel), and a channel with more than one Send.
    fn link_issues(&self, senders: &BTreeMap<&str, Vec<NodeId>>) -> Vec<(NodeId, String)> {
        let mut out = Vec::new();
        for e in self
            .edges
            .iter()
            .filter(|e| links::is_wire_into_receive(self, e))
        {
            out.push((
                e.to.node,
                "a Receive node gets its input from the Send node of its channel; remove the wire"
                    .to_string(),
            ));
        }
        for (id, n) in &self.nodes {
            out.extend(links::unlinked(n, senders).map(|msg| (*id, msg)));
        }
        for (c, ids) in senders.iter().filter(|(_, ids)| ids.len() > 1) {
            for id in &ids[1..] {
                out.push((
                    *id,
                    format!(
                        "the channel `{c}` has {} Send nodes; only the first one is used",
                        ids.len()
                    ),
                ));
            }
        }
        out
    }
}

/// One edit of a [`GraphPatch`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum GraphOp {
    AddNode {
        id: NodeId,
        node: NodeDoc,
    },
    RemoveNode {
        id: NodeId,
    },
    Connect(Edge),
    Disconnect(Edge),
    /// Set (`Some`) or remove (`None`) a parameter value.
    SetParam {
        node: NodeId,
        param: String,
        value: Option<ParamValue>,
    },
    SetBypass {
        node: NodeId,
        bypass: bool,
    },
}

/// A list of edits applied atomically.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GraphPatch {
    pub ops: Vec<GraphOp>,
}

impl GraphPatch {
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Apply every op in order. On success returns the inverse patch; on failure the document is
    /// left unchanged.
    pub fn apply(&self, doc: &mut GraphDoc) -> Result<GraphPatch, GraphError> {
        // Inverse of each applied op, in the order its own ops must be applied.
        let mut done: Vec<Vec<GraphOp>> = Vec::new();
        for op in &self.ops {
            match apply_op(doc, op) {
                Ok(inv) => done.push(inv),
                Err(e) => {
                    for u in done.iter().rev().flatten() {
                        let _ = apply_op(doc, u);
                    }
                    return Err(e);
                }
            }
        }
        Ok(GraphPatch {
            ops: done.into_iter().rev().flatten().collect(),
        })
    }

    /// The same patch with every `AddNode` id that already exists in `doc` (and its uses) moved to
    /// a fresh id, so an action can build a patch with local ids 0, 1, 2 ...
    pub fn with_fresh_ids(&self, doc: &GraphDoc) -> GraphPatch {
        let mut next = doc.next_id;
        let mut map = BTreeMap::new();
        for op in &self.ops {
            if let GraphOp::AddNode { id, .. } = op
                && doc.nodes.contains_key(id)
                && !map.contains_key(id)
            {
                while doc.nodes.contains_key(&NodeId(next)) {
                    next += 1;
                }
                map.insert(*id, NodeId(next));
                next += 1;
            }
        }
        let m = |id: &NodeId| *map.get(id).unwrap_or(id);
        let me = |e: &Edge| Edge {
            from: PortRef {
                node: m(&e.from.node),
                port: e.from.port.clone(),
            },
            to: PortRef {
                node: m(&e.to.node),
                port: e.to.port.clone(),
            },
            slot: e.slot,
        };
        let ops = self
            .ops
            .iter()
            .map(|op| match op {
                GraphOp::AddNode { id, node } => GraphOp::AddNode {
                    id: m(id),
                    node: node.clone(),
                },
                GraphOp::RemoveNode { id } => GraphOp::RemoveNode { id: m(id) },
                GraphOp::Connect(e) => GraphOp::Connect(me(e)),
                GraphOp::Disconnect(e) => GraphOp::Disconnect(me(e)),
                GraphOp::SetParam { node, param, value } => GraphOp::SetParam {
                    node: m(node),
                    param: param.clone(),
                    value: value.clone(),
                },
                GraphOp::SetBypass { node, bypass } => GraphOp::SetBypass {
                    node: m(node),
                    bypass: *bypass,
                },
            })
            .collect();
        GraphPatch { ops }
    }
}

/// Apply one op; returns its inverse ops in the order they must be applied (AddNode before the
/// Connects that restore its edges).
fn apply_op(doc: &mut GraphDoc, op: &GraphOp) -> Result<Vec<GraphOp>, GraphError> {
    Ok(match op {
        GraphOp::AddNode { id, node } => {
            doc.insert_node(*id, node.clone())?;
            vec![GraphOp::RemoveNode { id: *id }]
        }
        GraphOp::RemoveNode { id } => {
            let (node, edges) = doc.remove_node_checked(*id)?;
            let mut inv = vec![GraphOp::AddNode { id: *id, node }];
            inv.extend(edges.into_iter().map(GraphOp::Connect));
            inv
        }
        GraphOp::Connect(e) => {
            doc.connect(e.clone())?;
            vec![GraphOp::Disconnect(e.clone())]
        }
        GraphOp::Disconnect(e) => {
            if !doc.disconnect(e) {
                return Err(GraphError::NoEdge);
            }
            vec![GraphOp::Connect(e.clone())]
        }
        GraphOp::SetParam { node, param, value } => {
            let old = doc.set_param(*node, param, value.clone())?;
            vec![GraphOp::SetParam {
                node: *node,
                param: param.clone(),
                value: old,
            }]
        }
        GraphOp::SetBypass { node, bypass } => {
            let n = doc.nodes.get_mut(node).ok_or(GraphError::NoNode(*node))?;
            let old = n.bypass;
            n.bypass = *bypass;
            vec![GraphOp::SetBypass {
                node: *node,
                bypass: old,
            }]
        }
    })
}

/// A read-only, shared copy of a graph for one evaluation (cheap to clone).
#[derive(Clone, Debug)]
pub struct GraphSnapshot {
    doc: Arc<GraphDoc>,
    revision: u64,
    /// The edges evaluation uses (hidden links added, pass-through nodes skipped).
    resolved: Arc<Vec<Edge>>,
}

impl GraphSnapshot {
    pub fn new(doc: GraphDoc, revision: u64) -> Self {
        Self {
            resolved: Arc::new(links::resolved_edges(&doc)),
            doc: Arc::new(doc),
            revision,
        }
    }

    pub fn doc(&self) -> &GraphDoc {
        &self.doc
    }

    /// Edit counter of the document this snapshot was taken from.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn node(&self, id: NodeId) -> Option<&NodeDoc> {
        self.doc.nodes.get(&id)
    }

    /// The sources connected to an input, in slot order. A Receive input is fed by the Send of
    /// its channel, and every source is followed through pass-through nodes (Send, Receive, Wire
    /// Point) to the node that computes it (see [`links`]).
    pub fn inputs(&self, id: NodeId, port: &str) -> Vec<&PortRef> {
        let mut v: Vec<_> = self
            .resolved
            .iter()
            .filter(|e| e.to.node == id && e.to.port == port)
            .collect();
        v.sort_by_key(|e| e.slot);
        v.into_iter().map(|e| &e.from).collect()
    }

    /// [`GraphSnapshot::inputs`] with the slot number of each source. An empty slot of an input
    /// that takes many wires keeps its number: the mask in slot 2 belongs to layer 2, also when
    /// slot 1 has no wire. The numbers always increase; two wires with the same slot number
    /// (a file that was written without slots) take one slot after the other.
    pub fn input_slots(&self, id: NodeId, port: &str) -> Vec<(u32, &PortRef)> {
        let mut wires: Vec<_> = self
            .resolved
            .iter()
            .filter(|e| e.to.node == id && e.to.port == port)
            .collect();
        wires.sort_by_key(|e| e.slot);
        let mut next = 0u32;
        wires
            .into_iter()
            .map(|e| {
                let slot = e.slot.max(next);
                next = slot.saturating_add(1);
                (slot, &e.from)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::EvalCtx;
    use crate::data::PortKind;
    use crate::error::NodeError;
    use crate::node::Node;
    use crate::params::ParamSpec;
    use crate::spec::{InputSpec, NodeSpec, OutputSpec};

    fn e(a: u64, ap: &str, b: u64, bp: &str, slot: u32) -> Edge {
        Edge {
            from: PortRef::new(NodeId(a), ap),
            to: PortRef::new(NodeId(b), bp),
            slot,
        }
    }

    fn chain() -> GraphDoc {
        let mut g = GraphDoc::new();
        for _ in 0..3 {
            g.add_node(NodeDoc::new("t.n"));
        }
        g.connect(e(0, "out", 1, "in", 0)).unwrap();
        g.connect(e(1, "out", 2, "in", 0)).unwrap();
        g
    }

    #[test]
    fn connect_rules_and_order() {
        let mut g = chain();
        assert_eq!(g.connect(e(2, "out", 0, "in", 0)), Err(GraphError::Cycle));
        assert_eq!(g.connect(e(1, "out", 1, "in", 1)), Err(GraphError::Cycle));
        assert!(matches!(
            g.connect(e(0, "out", 2, "in", 0)),
            Err(GraphError::Occupied(..))
        ));
        assert_eq!(
            g.connect(e(9, "out", 2, "in", 1)),
            Err(GraphError::NoNode(NodeId(9)))
        );
        g.connect(e(0, "out", 2, "in", 1)).unwrap();
        assert_eq!(
            g.topo_order().unwrap(),
            vec![NodeId(0), NodeId(1), NodeId(2)]
        );
        assert_eq!(
            g.upstream(NodeId(2)),
            [NodeId(0), NodeId(1)].into_iter().collect()
        );
        assert_eq!(g.incoming(NodeId(2)).len(), 2);
        assert_eq!(g.outgoing(NodeId(0)).len(), 2);
        assert!(g.disconnect(&e(0, "out", 2, "in", 1)));
        assert!(!g.disconnect(&e(0, "out", 2, "in", 1)));
        let (_, gone) = g.remove_node(NodeId(1)).unwrap();
        assert_eq!(gone.len(), 2);
        assert!(g.edges.is_empty());
        assert!(g.remove_node(NodeId(1)).is_none());
        assert_eq!(
            g.insert_node(NodeId(0), NodeDoc::new("x")),
            Err(GraphError::NodeExists(NodeId(0)))
        );
        g.insert_node(NodeId(10), NodeDoc::new("x")).unwrap();
        assert_eq!(g.next_id, 11);
        // A cyclic edge list (built by hand) is reported.
        g.edges.push(e(0, "o", 2, "i", 0));
        g.edges.push(e(2, "o", 0, "i", 0));
        assert_eq!(g.topo_order(), Err(GraphError::Cycle));
        // An edge from a node that does not exist is not a loop.
        let mut d = chain();
        d.edges.push(e(42, "out", 2, "in", 1));
        assert_eq!(
            d.topo_order().unwrap(),
            vec![NodeId(0), NodeId(1), NodeId(2)]
        );
    }

    #[test]
    fn patch_apply_inverse_and_rollback() {
        let mut g = chain();
        let before = g.clone();
        let p = GraphPatch {
            ops: vec![
                GraphOp::SetParam {
                    node: NodeId(1),
                    param: "a".into(),
                    value: Some(ParamValue::Int(3)),
                },
                GraphOp::SetBypass {
                    node: NodeId(2),
                    bypass: true,
                },
                GraphOp::RemoveNode { id: NodeId(1) },
                GraphOp::AddNode {
                    id: NodeId(7),
                    node: NodeDoc::new("t.m"),
                },
                GraphOp::Connect(e(0, "out", 7, "in", 0)),
                GraphOp::Disconnect(e(0, "out", 7, "in", 0)),
            ],
        };
        let inv = p.apply(&mut g).unwrap();
        assert!(g.nodes.contains_key(&NodeId(7)));
        assert!(!g.nodes.contains_key(&NodeId(1)));
        assert!(g.nodes[&NodeId(2)].bypass);
        inv.apply(&mut g).unwrap();
        assert_eq!(g.nodes, before.nodes);
        let mut a = g.edges.clone();
        let mut b = before.edges.clone();
        a.sort();
        b.sort();
        assert_eq!(a, b);
        // A failing op rolls everything back.
        let bad = GraphPatch {
            ops: vec![
                GraphOp::SetBypass {
                    node: NodeId(0),
                    bypass: true,
                },
                GraphOp::RemoveNode { id: NodeId(99) },
            ],
        };
        let snapshot = g.clone();
        assert_eq!(bad.apply(&mut g), Err(GraphError::NoNode(NodeId(99))));
        assert_eq!(g, snapshot);
        assert!(GraphPatch::default().is_empty());
        assert_eq!(
            GraphPatch::default().apply(&mut g).unwrap(),
            GraphPatch::default()
        );
        let dis = GraphPatch {
            ops: vec![GraphOp::Disconnect(e(5, "a", 6, "b", 0))],
        };
        assert_eq!(dis.apply(&mut g), Err(GraphError::NoEdge));
        let sp = GraphPatch {
            ops: vec![GraphOp::SetParam {
                node: NodeId(0),
                param: "x".into(),
                value: None,
            }],
        };
        sp.apply(&mut g).unwrap();
        assert!(
            GraphPatch {
                ops: vec![GraphOp::SetBypass {
                    node: NodeId(42),
                    bypass: true
                }]
            }
            .apply(&mut g)
            .is_err()
        );
        assert!(
            GraphPatch {
                ops: vec![GraphOp::SetParam {
                    node: NodeId(42),
                    param: "x".into(),
                    value: None
                }]
            }
            .apply(&mut g)
            .is_err()
        );
    }

    #[test]
    fn fresh_ids() {
        let g = chain();
        let p = GraphPatch {
            ops: vec![
                GraphOp::AddNode {
                    id: NodeId(0),
                    node: NodeDoc::new("t.a"),
                },
                GraphOp::AddNode {
                    id: NodeId(1),
                    node: NodeDoc::new("t.b"),
                },
                GraphOp::Connect(e(0, "out", 1, "in", 0)),
                GraphOp::SetParam {
                    node: NodeId(1),
                    param: "p".into(),
                    value: None,
                },
                GraphOp::SetBypass {
                    node: NodeId(0),
                    bypass: false,
                },
                GraphOp::Disconnect(e(0, "out", 1, "in", 0)),
                GraphOp::RemoveNode { id: NodeId(1) },
            ],
        };
        let q = p.with_fresh_ids(&g);
        assert_eq!(
            q.ops[0],
            GraphOp::AddNode {
                id: NodeId(3),
                node: NodeDoc::new("t.a")
            }
        );
        assert_eq!(q.ops[2], GraphOp::Connect(e(3, "out", 4, "in", 0)));
        let mut g2 = g.clone();
        q.apply(&mut g2).unwrap();
        assert_eq!(g2.nodes.len(), 4);
    }

    #[test]
    fn json_round_trip_and_snapshot() {
        let mut g = chain();
        g.nodes
            .get_mut(&NodeId(1))
            .unwrap()
            .params
            .set("k", ParamValue::Float(0.1));
        let s = serde_json::to_string(&g).unwrap();
        let back: GraphDoc = serde_json::from_str(&s).unwrap();
        assert_eq!(back, g);
        g.connect(e(0, "out", 2, "in", 3)).unwrap();
        let snap = GraphSnapshot::new(g, 5);
        assert_eq!(snap.revision(), 5);
        assert_eq!(
            snap.inputs(NodeId(2), "in")
                .iter()
                .map(|p| p.node)
                .collect::<Vec<_>>(),
            vec![NodeId(1), NodeId(0)]
        );
        assert!(snap.node(NodeId(0)).is_some());
        assert_eq!(snap.clone().doc().nodes.len(), 3);
    }

    struct N(&'static NodeSpec);
    impl Node for N {
        fn spec(&self) -> &'static NodeSpec {
            self.0
        }
        fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
            Ok(())
        }
    }

    #[test]
    fn check_against_registry() {
        const H_OUT: &[OutputSpec] = &[OutputSpec::new("out", "Out", PortKind::Height)];
        const C_OUT: &[OutputSpec] = &[OutputSpec::new("out", "Out", PortKind::Color)];
        const INS: &[InputSpec] = &[InputSpec::new("in", "In", PortKind::Scalar)];
        const P: &[ParamSpec] = &[ParamSpec::float("x", "X", 0.0, 1.0, 0.5)];
        static SRC: NodeSpec = NodeSpec {
            outputs: H_OUT,
            ..NodeSpec::new("t.src", "Src", "t")
        };
        static COL: NodeSpec = NodeSpec {
            outputs: C_OUT,
            ..NodeSpec::new("t.col", "Col", "t")
        };
        static DST: NodeSpec = NodeSpec {
            inputs: INS,
            outputs: H_OUT,
            params: P,
            ..NodeSpec::new("t.dst", "Dst", "t")
        };
        let mut r = Registry::new();
        r.add(N(&SRC));
        r.add(N(&COL));
        r.add(N(&DST));
        let mut g = GraphDoc::new();
        let s = g.add_node(NodeDoc::new("t.src"));
        let d = g.add_node(NodeDoc::new("t.dst"));
        g.connect(Edge {
            from: PortRef::new(s, "out"),
            to: PortRef::new(d, "in"),
            slot: 0,
        })
        .unwrap();
        assert!(g.check(&r).is_empty(), "{:?}", g.check(&r)); // Height -> Scalar is implicit
        let c = g.add_node(NodeDoc::new("t.col"));
        let d2 = g.add_node(NodeDoc::new("t.dst"));
        g.connect(Edge {
            from: PortRef::new(c, "out"),
            to: PortRef::new(d2, "in"),
            slot: 0,
        })
        .unwrap();
        g.connect(Edge {
            from: PortRef::new(s, "out"),
            to: PortRef::new(d2, "in"),
            slot: 1,
        })
        .unwrap();
        g.connect(Edge {
            from: PortRef::new(s, "nope"),
            to: PortRef::new(d2, "zzz"),
            slot: 0,
        })
        .unwrap();
        let u = g.add_node(NodeDoc::new("t.unknown"));
        let d3 = g.add_node(NodeDoc::new("t.dst"));
        g.nodes
            .get_mut(&d3)
            .unwrap()
            .params
            .set("x", ParamValue::Bool(true));
        let issues = g.check(&r);
        let msgs: Vec<_> = issues.iter().map(|i| (i.node, i.msg.clone())).collect();
        assert!(msgs.iter().any(|(n, m)| *n == d2 && m.contains("Convert")));
        assert!(msgs.iter().any(|(n, m)| *n == d2 && m.contains("wires")));
        assert!(
            msgs.iter()
                .any(|(n, m)| *n == d2 && m.contains("no input `zzz`"))
        );
        assert!(msgs.iter().any(|(n, m)| *n == u && m.contains("unknown")));
        assert!(msgs.iter().any(|(n, m)| *n == d3 && m.contains("required")));
        assert!(
            msgs.iter()
                .any(|(n, m)| *n == d3 && m.contains("parameter"))
        );
        g.edges.push(Edge {
            from: PortRef::new(d, "out"),
            to: PortRef::new(s, "x"),
            slot: 0,
        });
        g.edges.push(Edge {
            from: PortRef::new(s, "out"),
            to: PortRef::new(d, "y"),
            slot: 0,
        });
        assert!(g.check(&r).iter().any(|i| i.msg.contains("loop")));
        let mut g4 = GraphDoc::new();
        let a = g4.add_node(NodeDoc::new("t.dst"));
        let b = g4.add_node(NodeDoc::new("t.dst"));
        g4.connect(Edge {
            from: PortRef::new(a, "missing"),
            to: PortRef::new(b, "in"),
            slot: 0,
        })
        .unwrap();
        assert!(g4.check(&r).iter().any(|i| i.msg.contains("has no output")));
    }

    #[test]
    fn check_accepts_fx_mask_on_maskable_nodes_only() {
        const H_IN: &[InputSpec] = &[InputSpec::new("in", "In", PortKind::Height)];
        const H_OUT: &[OutputSpec] = &[OutputSpec::new("out", "Out", PortKind::Height)];
        const M_OUT: &[OutputSpec] = &[OutputSpec::new("out", "Out", PortKind::Mask)];
        const C_OUT: &[OutputSpec] = &[OutputSpec::new("out", "Out", PortKind::Color)];
        static SRC: NodeSpec = NodeSpec {
            outputs: H_OUT,
            ..NodeSpec::new("t.src", "Src", "t")
        };
        static MASK: NodeSpec = NodeSpec {
            outputs: M_OUT,
            ..NodeSpec::new("t.mask", "Mask", "t")
        };
        static COL: NodeSpec = NodeSpec {
            outputs: C_OUT,
            ..NodeSpec::new("t.col", "Col", "t")
        };
        static FX: NodeSpec = NodeSpec {
            inputs: H_IN,
            outputs: H_OUT,
            maskable: true,
            primary: Some(("in", "out")),
            ..NodeSpec::new("t.fx", "Fx", "t")
        };
        static PLAIN: NodeSpec = NodeSpec {
            maskable: false,
            ..FX
        };
        let mut r = Registry::new();
        for s in [&SRC, &MASK, &COL] {
            r.add(N(s));
        }
        r.add(N(&FX));
        let mut r2 = Registry::new();
        for s in [&SRC, &MASK, &COL] {
            r2.add(N(s));
        }
        r2.add(N(&PLAIN));
        let wire = |g: &mut GraphDoc, a: NodeId, b: NodeId, port: &str, slot: u32| {
            g.connect(Edge {
                from: PortRef::new(a, "out"),
                to: PortRef::new(b, port),
                slot,
            })
            .unwrap();
        };
        let mut g = GraphDoc::new();
        let s = g.add_node(NodeDoc::new("t.src"));
        let m = g.add_node(NodeDoc::new("t.mask"));
        let f = g.add_node(NodeDoc::new("t.fx"));
        wire(&mut g, s, f, "in", 0);
        wire(&mut g, m, f, "fx.mask", 0);
        assert!(g.check(&r).is_empty(), "{:?}", g.check(&r));
        // the same graph with a node that is not maskable
        g.nodes.get_mut(&f).unwrap().type_id = "t.fx".into();
        let issues = g.check(&r2);
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].msg.contains("no input `fx.mask`"));
        // a colour into fx.mask needs a convert node; two wires are refused
        let c = g.add_node(NodeDoc::new("t.col"));
        wire(&mut g, c, f, "fx.mask", 1);
        let msgs: Vec<String> = g.check(&r).into_iter().map(|i| i.msg).collect();
        assert!(msgs.iter().any(|m| m.contains("has 2 wires")), "{msgs:?}");
        assert!(
            msgs.iter().any(|m| m.contains("needs a Convert node")),
            "{msgs:?}"
        );
    }
}
