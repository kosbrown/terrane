//! Graph edits of the canvas as pure functions of the document (plan 4 "Graph"): connect with a
//! refused loop and automatic Convert insertion, delete with auto-bridge, insert a node on a wire,
//! add a node from quick-add (wired to the port the wire came from). Each returns a [`Plan`]: one
//! atomic [`GraphPatch`], so the canvas commits it as one undo step.

use std::collections::{BTreeMap, BTreeSet};

use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::guide::chains::Chains;
use terrane_app_core::wiring::{self, AddRules};
use terrane_core::data::{Connect, PortKind};
use terrane_core::graph::{Edge, GraphDoc, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;

use crate::model::{self, CARD_W, Side};

/// The message of a refused loop (plan 4).
pub const LOOP_MESSAGE: &str = "This would create a loop";
/// The tag of the node inserted between ports of different kinds.
pub const CONVERT_TAG: &str = "convert";

/// A planned change: one undo step.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Undo label ("Connect", "Connect through Convert", "Delete" ...).
    pub label: String,
    /// The graph operations, applied atomically.
    pub ops: Vec<GraphOp>,
    /// Nodes to select afterwards (empty: keep the selection).
    pub select: Vec<NodeId>,
    /// A Convert node was inserted (the adapter mark is shown on it).
    pub converted: Option<NodeId>,
}

impl Plan {
    pub(crate) fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ops: Vec::new(),
            select: Vec::new(),
            converted: None,
        }
    }

    /// The plan as a transaction (one `Edit::Graph`).
    pub fn into_tx(self) -> Transaction {
        Transaction::new(self.label).with(Edit::Graph(GraphPatch { ops: self.ops }))
    }

    /// True if the plan changes nothing.
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

/// The Convert node chosen for a pair of kinds: its type and the ports used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConvertPick {
    pub type_id: &'static str,
    pub label: &'static str,
    pub input: &'static str,
    pub output: &'static str,
}

/// How an output kind reaches an input kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Same kind.
    Direct,
    /// Mask or height into a scalar.
    Implicit,
    /// Through a node tagged `convert`.
    Convert(ConvertPick),
    /// No node converts this pair.
    Impossible,
}

/// The node tagged `convert` that takes `from` and gives `to`, found by tag (plan 2.2). A node
/// whose ports match exactly wins over one that needs an implicit conversion; ties go to the
/// smallest type id. Nodes with another required input are not used.
pub fn find_convert(reg: &Registry, from: PortKind, to: PortKind) -> Option<ConvertPick> {
    let mut best: Option<(u8, ConvertPick)> = None;
    let mut specs: Vec<&'static NodeSpec> = reg.by_tag(CONVERT_TAG).map(|n| n.spec()).collect();
    specs.sort_by_key(|s| s.type_id);
    for s in specs {
        for i in s.inputs {
            let ci = from.connect_to(i.kind);
            if ci == Connect::NeedsConvert {
                continue;
            }
            if s.inputs.iter().any(|o| o.required && o.id != i.id) {
                continue;
            }
            for o in s.outputs {
                let co = o.kind.connect_to(to);
                if co == Connect::NeedsConvert {
                    continue;
                }
                let score = u8::from(ci == Connect::Direct) + u8::from(co == Connect::Direct);
                let pick = ConvertPick {
                    type_id: s.type_id,
                    label: s.label,
                    input: i.id,
                    output: o.id,
                };
                if best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, pick));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// How `from` reaches `to` with the installed nodes.
pub fn link(reg: &Registry, from: PortKind, to: PortKind) -> Link {
    match from.connect_to(to) {
        Connect::Direct => Link::Direct,
        Connect::Implicit => Link::Implicit,
        Connect::NeedsConvert => match find_convert(reg, from, to) {
            Some(p) => Link::Convert(p),
            None => Link::Impossible,
        },
    }
}

/// The spec of a node of the document.
pub fn spec_of(g: &GraphDoc, reg: &Registry, id: NodeId) -> Option<&'static NodeSpec> {
    g.nodes.get(&id).and_then(|n| reg.spec(&n.type_id))
}

/// The kind of a port of a node in the document.
pub fn port_kind(g: &GraphDoc, reg: &Registry, p: &PortRef, side: Side) -> Option<PortKind> {
    let s = spec_of(g, reg, p.node)?;
    model::port(s, side, &p.port).map(|(_, i)| i.kind)
}

/// The next free slot of a variadic input.
fn next_slot(g: &GraphDoc, to: &PortRef) -> u32 {
    g.edges
        .iter()
        .filter(|e| &e.to == to)
        .map(|e| e.slot + 1)
        .max()
        .unwrap_or(0)
}

/// A wire from `from` (an output) to `to` (an input), with checks: a loop is refused with
/// [`LOOP_MESSAGE`]; a single input that is already wired gets the new wire instead of the old
/// one; ports of kinds that need a Convert node get one inserted between them (the node tagged
/// `convert`, placed half-way); a variadic input gets a new slot.
pub fn plan_connect(
    g: &GraphDoc,
    reg: &Registry,
    from: &PortRef,
    to: &PortRef,
) -> Result<Plan, String> {
    let fs = spec_of(g, reg, from.node).ok_or("The source node is not installed.")?;
    let ts = spec_of(g, reg, to.node).ok_or("The target node is not installed.")?;
    let (_, fo) = model::port(fs, Side::Out, &from.port).ok_or("Connect an output to an input.")?;
    let (_, ti) = model::port(ts, Side::In, &to.port).ok_or("Connect an output to an input.")?;
    if g.would_create_cycle(from.node, to.node) {
        return Err(LOOP_MESSAGE.into());
    }
    if g.edges.iter().any(|e| &e.from == from && &e.to == to) {
        return Err("These ports are already connected.".into());
    }
    let mut plan = Plan::new("Connect");
    let slot = if ti.variadic {
        next_slot(g, to)
    } else {
        for old in g.edges.iter().filter(|e| &e.to == to) {
            plan.ops.push(GraphOp::Disconnect(old.clone()));
        }
        0
    };
    match link(reg, fo.kind, ti.kind) {
        Link::Direct | Link::Implicit => plan.ops.push(GraphOp::Connect(Edge {
            from: from.clone(),
            to: to.clone(),
            slot,
        })),
        Link::Convert(c) => {
            let id = NodeId(g.next_id);
            let mut node = NodeDoc::new(c.type_id);
            node.pos = convert_pos(g, reg, from, to);
            plan.label = format!("Connect through {}", c.label);
            plan.ops.push(GraphOp::AddNode { id, node });
            plan.ops.push(GraphOp::Connect(Edge {
                from: from.clone(),
                to: PortRef::new(id, c.input),
                slot: 0,
            }));
            plan.ops.push(GraphOp::Connect(Edge {
                from: PortRef::new(id, c.output),
                to: to.clone(),
                slot,
            }));
            plan.converted = Some(id);
        }
        Link::Impossible => {
            return Err(format!(
                "{} cannot be wired to {}: no Convert node for this pair is installed.",
                model::kind_word(fo.kind),
                model::kind_word(ti.kind)
            ));
        }
    }
    Ok(plan)
}

/// Half-way between two ports, as the top-left corner of a card (its first port row there).
fn convert_pos(g: &GraphDoc, reg: &Registry, from: &PortRef, to: &PortRef) -> [f32; 2] {
    let none = crate::card_preview::PreviewModes::default();
    let geo = model::Geometry::new(g, reg, &none);
    let a = geo.port_pos(from, Side::Out).unwrap_or([0.0, 0.0]);
    let b = geo.port_pos(to, Side::In).unwrap_or(a);
    model::snap([
        (a[0] + b[0]) / 2.0 - CARD_W / 2.0,
        (a[1] + b[1]) / 2.0 - model::HEADER_H - model::PAD - model::ROW_H / 2.0,
    ])
}

/// Delete nodes and bridge the gap: the source of a deleted node's primary input is wired to every
/// consumer of its primary output that stays (through chains of deleted nodes), when the kinds fit
/// without a Convert node. One undo step.
pub fn plan_delete(g: &GraphDoc, reg: &Registry, ids: &BTreeSet<NodeId>) -> Plan {
    let mut plan = Plan::new("Delete");
    let ids: BTreeSet<NodeId> = ids
        .iter()
        .copied()
        .filter(|i| g.nodes.contains_key(i))
        .collect();
    for id in &ids {
        plan.ops.push(GraphOp::RemoveNode { id: *id });
    }
    let mut bridges: Vec<Edge> = Vec::new();
    for id in &ids {
        let Some(spec) = spec_of(g, reg, *id) else {
            continue;
        };
        let Some((_, pout)) = spec.primary else {
            continue;
        };
        let Some(src) = primary_source(g, reg, *id, &ids) else {
            continue;
        };
        let Some(src_kind) = port_kind(g, reg, &src, Side::Out) else {
            continue;
        };
        for e in g
            .edges
            .iter()
            .filter(|e| e.from.node == *id && e.from.port == pout && !ids.contains(&e.to.node))
        {
            let fits =
                port_kind(g, reg, &e.to, Side::In).is_some_and(|k| model::direct(src_kind, k));
            let taken = bridges.iter().any(|b| b.to == e.to && b.slot == e.slot);
            if fits && !taken {
                bridges.push(Edge {
                    from: src.clone(),
                    to: e.to.clone(),
                    slot: e.slot,
                });
            }
        }
    }
    plan.ops.extend(bridges.into_iter().map(GraphOp::Connect));
    plan
}

/// The output feeding the primary input of `id`, followed upstream through deleted nodes.
fn primary_source(
    g: &GraphDoc,
    reg: &Registry,
    id: NodeId,
    deleted: &BTreeSet<NodeId>,
) -> Option<PortRef> {
    let mut cur = id;
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(cur) {
            return None;
        }
        let (pin, _) = spec_of(g, reg, cur)?.primary?;
        let e = g
            .edges
            .iter()
            .filter(|e| e.to.node == cur && e.to.port == pin)
            .min_by_key(|e| e.slot)?;
        if !deleted.contains(&e.from.node) {
            return Some(e.from.clone());
        }
        // a deleted node in between: continue only through its primary output
        let ps = spec_of(g, reg, e.from.node)?;
        if ps.primary.map(|p| p.1) != Some(e.from.port.as_str()) {
            return None;
        }
        cur = e.from.node;
    }
}

/// The input of `spec` that takes `kind` without a Convert node: the primary input first, then
/// an exact match, then the first that fits. This looks at the kind only; a new wire uses
/// [`input_from`], which also knows the output.
pub fn input_for(spec: &NodeSpec, kind: PortKind) -> Option<&'static str> {
    let ins = model::inputs(spec);
    if let Some((p, _)) = spec.primary
        && ins.iter().any(|i| i.id == p && model::direct(kind, i.kind))
    {
        return Some(p);
    }
    ins.iter()
        .find(|i| i.kind == kind)
        .or_else(|| ins.iter().find(|i| model::direct(kind, i.kind)))
        .map(|i| i.id)
}

/// The input of `spec` that takes a new wire from output `from`: the rule of
/// [`wiring::first_input`].
fn input_from(
    g: &GraphDoc,
    reg: &Registry,
    from: &PortRef,
    spec: &NodeSpec,
) -> Option<&'static str> {
    let source = spec_of(g, reg, from.node)?;
    wiring::first_input(Chains::builtin(), source, source.output(&from.port)?, spec)
}

/// The output of `spec` that feeds `kind` without a Convert node: the primary output first.
pub fn output_for(spec: &NodeSpec, kind: PortKind) -> Option<&'static str> {
    if let Some((_, p)) = spec.primary
        && spec.output(p).is_some_and(|o| model::direct(o.kind, kind))
    {
        return Some(p);
    }
    spec.outputs
        .iter()
        .find(|o| o.kind == kind)
        .or_else(|| spec.outputs.iter().find(|o| model::direct(o.kind, kind)))
        .map(|o| o.id)
}

/// Insert `node` into `wire`: the wire's source feeds the node, the node feeds the wire's target.
/// The node's input on that port must be free.
pub fn plan_insert_on_wire(
    g: &GraphDoc,
    reg: &Registry,
    node: NodeId,
    wire: &Edge,
) -> Result<Plan, String> {
    if wire.from.node == node || wire.to.node == node {
        return Err("The node is already on this wire.".into());
    }
    if !g.edges.contains(wire) {
        return Err("The wire is gone.".into());
    }
    let spec = spec_of(g, reg, node).ok_or("The node is not installed.")?;
    port_kind(g, reg, &wire.from, Side::Out).ok_or("The wire's source is not installed.")?;
    let tk = port_kind(g, reg, &wire.to, Side::In).ok_or("The wire's target is not installed.")?;
    let fits = "The node does not fit on this wire.";
    let pin = input_from(g, reg, &wire.from, spec).ok_or(fits)?;
    let pout = output_for(spec, tk).ok_or(fits)?;
    if g.edges
        .iter()
        .any(|e| e.to.node == node && e.to.port == pin)
    {
        return Err("The node's input is already wired.".into());
    }
    if g.would_create_cycle(wire.from.node, node) || g.would_create_cycle(node, wire.to.node) {
        return Err(LOOP_MESSAGE.into());
    }
    let mut plan = Plan::new(format!("Insert {}", spec.label));
    plan.ops.push(GraphOp::Disconnect(wire.clone()));
    plan.ops.push(GraphOp::Connect(Edge {
        from: wire.from.clone(),
        to: PortRef::new(node, pin),
        slot: 0,
    }));
    plan.ops.push(GraphOp::Connect(Edge {
        from: PortRef::new(node, pout),
        to: wire.to.clone(),
        slot: wire.slot,
    }));
    Ok(plan)
}

/// Where a new node is wired from quick-add.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    /// Nothing: just add the node.
    None,
    /// Connect the node after this one, the selected node, when an input fits its main output.
    Node(NodeId),
    /// A wire dragged from an output and dropped on the canvas.
    FromOutput(PortRef),
    /// A wire dragged from an input and dropped on the canvas.
    FromInput(PortRef),
    /// Insert the node into this wire.
    Wire(Edge),
    /// Replace this node with the picked type (HL13, `replace::plan_replace`).
    Replace(NodeId),
}

/// Add a node of `type_id` at `pos` (snapped) and wire it as `pending` says. One undo step; the
/// new node is selected.
pub fn plan_add(
    g: &GraphDoc,
    reg: &Registry,
    type_id: &str,
    pos: [f32; 2],
    pending: &Pending,
) -> Result<Plan, String> {
    let spec = reg
        .spec(type_id)
        .ok_or_else(|| format!("The node type `{type_id}` is not installed."))?;
    let id = NodeId(g.next_id);
    let mut node = NodeDoc::new(spec.type_id);
    node.pos = model::snap(pos);
    let mut after = g.clone();
    after
        .insert_node(id, node.clone())
        .map_err(|e| e.to_string())?;
    let mut plan = Plan::new(format!("Add {}", spec.label));
    plan.ops.push(GraphOp::AddNode { id, node });
    plan.select = vec![id];
    let wired = match pending {
        Pending::None => None,
        Pending::Node(n) => {
            match spec_of(g, reg, *n).and_then(|s| wiring::first_link(Chains::builtin(), s, spec)) {
                Some((pout, pin)) => Some(plan_connect(
                    &after,
                    reg,
                    &PortRef::new(*n, pout),
                    &PortRef::new(id, pin),
                )?),
                None => None,
            }
        }
        Pending::FromOutput(from) => {
            port_kind(g, reg, from, Side::Out).ok_or("The source node is not installed.")?;
            let pin =
                input_from(g, reg, from, spec).ok_or("The new node has no input for this wire.")?;
            Some(plan_connect(&after, reg, from, &PortRef::new(id, pin))?)
        }
        Pending::FromInput(to) => {
            let k = port_kind(g, reg, to, Side::In).ok_or("The target node is not installed.")?;
            let pout = output_for(spec, k).ok_or("The new node has no output for this wire.")?;
            Some(plan_connect(&after, reg, &PortRef::new(id, pout), to)?)
        }
        Pending::Wire(w) => Some(plan_insert_on_wire(&after, reg, id, w)?),
        Pending::Replace(_) => return Err("Pick the type to replace the node with.".into()),
    };
    if let Some(w) = wired {
        plan.ops.extend(w.ops);
        plan.converted = w.converted;
    }
    start_values(&mut plan, id);
    Ok(plan)
}

/// Give the node `id` that `plan` adds the values for its first wire
/// ([`wiring::start_values`]).
fn start_values(plan: &mut Plan, id: NodeId) {
    let first = plan.ops.iter().find_map(|op| match op {
        GraphOp::Connect(e) if e.to.node == id => Some(e.clone()),
        _ => None,
    });
    let added = plan.ops.iter_mut().find_map(|op| match op {
        GraphOp::AddNode { id: n, node } if *n == id => Some(node),
        _ => None,
    });
    if let (Some(wire), Some(node)) = (first, added) {
        wiring::start_values(node, &wire);
    }
}

/// The nodes that the other inputs of a new node start to look from ([`connect_inputs`]): the
/// node before it, or the nodes above the input that it feeds. `None` for a loose node.
pub fn start_nodes(g: &GraphDoc, pending: &Pending) -> Option<Vec<NodeId>> {
    match pending {
        Pending::None | Pending::Replace(_) => None,
        Pending::Node(n) => Some(vec![*n]),
        Pending::FromOutput(p) => Some(vec![p.node]),
        Pending::FromInput(p) => Some(wiring::feeders(g, p.node)),
        Pending::Wire(w) => Some(vec![w.from.node]),
    }
}

/// Connect the other inputs of the node that `plan` adds (the first node it selects), by the
/// rules of [`wiring`], in the same undo step. With "Always" the nodes that it needs are in that
/// step too. Returns the ids of these nodes and the message for the user.
pub fn connect_inputs(
    g: &GraphDoc,
    reg: &Registry,
    plan: &mut Plan,
    start: &[NodeId],
    rules: &AddRules,
) -> (Vec<NodeId>, Option<String>) {
    let Some(&id) = plan.select.first() else {
        return (Vec::new(), None);
    };
    let patch = GraphPatch {
        ops: plan.ops.clone(),
    };
    let more = wiring::complete(g, reg, &patch, id, start, rules);
    plan.ops.extend(more.ops());
    let added = more.added();
    if !added.is_empty() {
        plan.label = format!("{} and missing nodes", plan.label);
    }
    (added, more.message)
}

/// Add a node of `type_id` at `pos` (snapped) and wire `from` (an output) to its input
/// `to_port`, as a common chain says (the "Add next" chips of the graph hints). One undo step;
/// the new node is selected.
pub fn plan_add_to(
    g: &GraphDoc,
    reg: &Registry,
    type_id: &str,
    pos: [f32; 2],
    from: &PortRef,
    to_port: &str,
) -> Result<Plan, String> {
    plan_add_wired(g, reg, type_id, pos, |id| {
        (from.clone(), PortRef::new(id, to_port))
    })
}

/// Add a node of `type_id` at `pos` (snapped) and wire its output `from_port` to the input `to`:
/// [`plan_add_to`] the other way round, for a source that the graph does not have.
pub fn plan_add_before(
    g: &GraphDoc,
    reg: &Registry,
    type_id: &str,
    pos: [f32; 2],
    from_port: &str,
    to: &PortRef,
) -> Result<Plan, String> {
    plan_add_wired(g, reg, type_id, pos, |id| {
        (PortRef::new(id, from_port), to.clone())
    })
}

/// Add a node and the wire (output, input) that `wire` gives for its id.
fn plan_add_wired(
    g: &GraphDoc,
    reg: &Registry,
    type_id: &str,
    pos: [f32; 2],
    wire: impl FnOnce(NodeId) -> (PortRef, PortRef),
) -> Result<Plan, String> {
    let mut plan = plan_add(g, reg, type_id, pos, &Pending::None)?;
    let id = plan.select[0];
    let mut after = g.clone();
    for op in &plan.ops {
        if let GraphOp::AddNode { id, node } = op {
            after
                .insert_node(*id, node.clone())
                .map_err(|e| e.to_string())?;
        }
    }
    let (from, to) = wire(id);
    let wire = plan_connect(&after, reg, &from, &to)?;
    plan.ops.extend(wire.ops);
    plan.converted = wire.converted;
    start_values(&mut plan, id);
    Ok(plan)
}

/// The node types quick-add offers for `pending`: every installed node for [`Pending::None`]
/// and [`Pending::Node`] (a node that does not fit the selected one is added without a wire),
/// every other type for [`Pending::Replace`], else those with a port that fits the wire without
/// a Convert node. Sorted by label.
pub fn addable(reg: &Registry, g: &GraphDoc, pending: &Pending) -> Vec<&'static NodeSpec> {
    let need: Option<(Side, PortKind, Option<PortKind>)> = match pending {
        Pending::None | Pending::Node(_) => None,
        Pending::Replace(id) => {
            let current = g.nodes.get(id).map(|n| n.type_id.as_str());
            let mut v: Vec<&'static NodeSpec> = reg
                .iter()
                .map(|n| n.spec())
                .filter(|s| Some(s.type_id) != current)
                .collect();
            v.sort_by(|a, b| a.label.cmp(b.label).then(a.type_id.cmp(b.type_id)));
            return v;
        }
        Pending::FromOutput(p) => port_kind(g, reg, p, Side::Out).map(|k| (Side::In, k, None)),
        Pending::FromInput(p) => port_kind(g, reg, p, Side::In).map(|k| (Side::Out, k, None)),
        Pending::Wire(w) => match (
            port_kind(g, reg, &w.from, Side::Out),
            port_kind(g, reg, &w.to, Side::In),
        ) {
            (Some(a), Some(b)) => Some((Side::In, a, Some(b))),
            _ => None,
        },
    };
    let mut v: Vec<&'static NodeSpec> = reg
        .iter()
        .map(|n| n.spec())
        .filter(|s| match need {
            None => true,
            Some((Side::In, k, None)) => input_for(s, k).is_some(),
            Some((Side::Out, k, _)) => output_for(s, k).is_some(),
            Some((Side::In, a, Some(b))) => input_for(s, a).is_some() && output_for(s, b).is_some(),
        })
        .collect();
    v.sort_by(|a, b| a.label.cmp(b.label).then(a.type_id.cmp(b.type_id)));
    v
}

/// Nodes tagged `convert` in the document: they carry the adapter mark.
pub fn adapters(g: &GraphDoc, reg: &Registry) -> BTreeSet<NodeId> {
    g.nodes
        .iter()
        .filter(|(_, n)| reg.spec(&n.type_id).is_some_and(|s| s.has_tag(CONVERT_TAG)))
        .map(|(id, _)| *id)
        .collect()
}

/// Positions of nodes moved by `delta` (canvas units), snapped to the grid.
pub fn moved(
    g: &GraphDoc,
    start: &BTreeMap<NodeId, [f32; 2]>,
    delta: [f32; 2],
    snap: bool,
) -> Vec<(NodeId, [f32; 2])> {
    start
        .iter()
        .filter(|(id, _)| g.nodes.contains_key(id))
        .map(|(id, p)| {
            let q = [p[0] + delta[0], p[1] + delta[1]];
            (*id, if snap { model::snap(q) } else { q })
        })
        .collect()
}

#[cfg(test)]
mod tests;
