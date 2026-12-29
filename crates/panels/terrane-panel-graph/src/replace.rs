//! Node tools of the card menu (HL13, own design): **Replace with...** changes a node's type and
//! keeps every link that still fits, **Copy parameters** / **Paste parameters** move all
//! parameter values between nodes of one type. Each change is one [`Transaction`], so one undo
//! step.
//!
//! Replace keeps the node's id, position, name, note, bypass and resolution override, so the
//! viewed node, frames and the selection still point at it. Parameters with the same id whose
//! value the new type accepts are kept too. A link is kept when the new type has a port that
//! takes it without a Convert node. Inputs are chosen by these rules, each run over all links
//! before the next (so a link that keeps its port id never loses it to another link):
//!
//! 1. the port with the same id;
//! 2. for the old primary port, the new type's port for that kind (primary first, see
//!    [`ops::input_for`] and [`ops::output_for`]);
//! 3. for any other input, a free input of exactly the old port's kind.
//!
//! A single input takes one link; a variadic input keeps every link in order, and in its slot when
//! the port id stays. Links with no
//! such port are dropped and counted, and the message says how many.

use std::collections::BTreeSet;

use terrane_app_core::edits::{Edit, Transaction};
use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, GraphOp, NodeDoc, NodeId, PortRef};
use terrane_core::params::Params;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;

use crate::model::{self, PortInfo, Side};
use crate::ops::{self, Plan};

/// Undo label and menu word of a paste.
pub const PASTE_LABEL: &str = "Paste parameters";

/// A planned replacement and what it keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Replacement {
    /// One undo step: remove the node, add it again with the new type, connect the kept links.
    pub plan: Plan,
    /// Links that the new type keeps.
    pub kept: usize,
    /// Links that no port of the new type takes.
    pub dropped: usize,
    /// Label of the old and of the new type.
    pub from: String,
    pub to: &'static str,
}

impl Replacement {
    /// The sentence shown after the replacement ("Replaced Blur with Thermal: 2 links kept.").
    pub fn message(&self) -> String {
        let head = format!("Replaced {} with {}", self.from, self.to);
        match (self.kept, self.dropped) {
            (0, 0) => format!("{head}."),
            (k, 0) => format!("{head}: {} kept.", links_word(k)),
            (k, d) => format!(
                "{head}: {} kept, {d} could not be connected.",
                links_word(k)
            ),
        }
    }
}

fn links_word(n: usize) -> String {
    if n == 1 {
        "1 link".into()
    } else {
        format!("{n} links")
    }
}

/// Replace node `id` with a node of `type_id` (see the module docs for what is kept).
pub fn plan_replace(
    g: &GraphDoc,
    reg: &Registry,
    id: NodeId,
    type_id: &str,
) -> Result<Replacement, String> {
    let old = g.nodes.get(&id).ok_or("The node is gone.")?;
    let new_spec = reg
        .spec(type_id)
        .ok_or_else(|| format!("The node type `{type_id}` is not installed."))?;
    let old_spec = reg.spec(&old.type_id);
    let from = old_spec.map_or_else(|| old.type_id.clone(), |s| s.label.to_string());
    if old.type_id == new_spec.type_id {
        return Err(format!("The node is already a {from} node."));
    }
    let node = replaced_node(old, new_spec);
    let (mut kept_edges, mut dropped) = keep_inputs(g, reg, id, old_spec, new_spec);
    for e in g.edges.iter().filter(|e| e.from.node == id) {
        let kind = ops::port_kind(g, reg, &e.to, Side::In);
        match pick_output(old_spec, new_spec, &e.from.port, kind) {
            Some(port) => kept_edges.push(Edge {
                from: PortRef::new(id, port),
                to: e.to.clone(),
                slot: e.slot,
            }),
            None => dropped += 1,
        }
    }
    let mut plan = Plan::new(format!("Replace {from} with {}", new_spec.label));
    plan.ops.push(GraphOp::RemoveNode { id });
    plan.ops.push(GraphOp::AddNode { id, node });
    let kept = kept_edges.len();
    plan.ops
        .extend(kept_edges.into_iter().map(GraphOp::Connect));
    plan.select = vec![id];
    // the patch must apply as a whole (a check, not the commit)
    terrane_core::graph::GraphPatch {
        ops: plan.ops.clone(),
    }
    .apply(&mut g.clone())
    .map_err(|e| e.to_string())?;
    Ok(Replacement {
        plan,
        kept,
        dropped,
        from,
        to: new_spec.label,
    })
}

/// The new node: the old one's place, name, note and switches; the parameters the new type
/// accepts unchanged.
fn replaced_node(old: &NodeDoc, spec: &NodeSpec) -> NodeDoc {
    let mut node = NodeDoc::new(spec.type_id);
    node.pos = old.pos;
    node.label = old.label.clone();
    node.note = old.note.clone();
    node.bypass = old.bypass;
    node.override_res = old.override_res;
    for (k, v) in old.params.iter() {
        if let Some(Ok(checked)) = spec.param(k).map(|p| p.check(v)) {
            node.params.set(k, checked);
        }
    }
    node
}

/// The rules that move a link into the old node to an input of the new type, in the order they
/// are tried: every link gets the first rule that fits it before a later rule runs, so a link
/// that keeps its port id never loses that port to another link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputRule {
    /// The input with the same id.
    SameId,
    /// For the old primary input: the new type's input for the source kind.
    Primary,
    /// A free input of exactly the old port's kind.
    SameKind,
}

/// The links into `id` that the new type keeps (moved to its inputs) and how many it drops.
fn keep_inputs(
    g: &GraphDoc,
    reg: &Registry,
    id: NodeId,
    old_spec: Option<&NodeSpec>,
    new_spec: &NodeSpec,
) -> (Vec<Edge>, usize) {
    let mut open: Vec<&Edge> = g.edges.iter().filter(|e| e.to.node == id).collect();
    open.sort_by(|a, b| (&a.to.port, a.slot).cmp(&(&b.to.port, b.slot)));
    let mut kept: Vec<Edge> = Vec::new();
    let mut taken: BTreeSet<&'static str> = BTreeSet::new();
    for rule in [InputRule::SameId, InputRule::Primary, InputRule::SameKind] {
        let mut rest = Vec::with_capacity(open.len());
        for e in open {
            let kind = ops::port_kind(g, reg, &e.from, Side::Out);
            match pick_input(rule, old_spec, new_spec, &e.to.port, kind, &taken) {
                Some(port) => {
                    if !port.variadic {
                        taken.insert(port.id);
                    }
                    let same_port = rule == InputRule::SameId;
                    let slot = kept_slot(&kept, id, port, same_port.then_some(e.slot));
                    kept.push(Edge {
                        from: e.from.clone(),
                        to: PortRef::new(id, port.id),
                        slot,
                    });
                }
                None => rest.push(e),
            }
        }
        open = rest;
    }
    (kept, open.len())
}

/// The new input that `rule` gives a link into the old input `old_port` from an output of
/// `kind` (`None`: the source is not installed, then only the same port id is used).
fn pick_input(
    rule: InputRule,
    old_spec: Option<&NodeSpec>,
    new_spec: &NodeSpec,
    old_port: &str,
    kind: Option<PortKind>,
    taken: &BTreeSet<&'static str>,
) -> Option<PortInfo> {
    let ins = model::inputs(new_spec);
    let fits =
        |p: &PortInfo| !taken.contains(p.id) && kind.is_none_or(|k| model::direct(k, p.kind));
    match rule {
        InputRule::SameId => ins.iter().find(|p| p.id == old_port && fits(p)).copied(),
        InputRule::Primary => {
            let (pin, _) = old_spec?.primary?;
            if pin != old_port {
                return None;
            }
            let id = ops::input_for(new_spec, kind?)?;
            ins.iter().find(|p| p.id == id && fits(p)).copied()
        }
        InputRule::SameKind => {
            kind?;
            let old_kind = model::port(old_spec?, Side::In, old_port).map(|(_, p)| p.kind)?;
            ins.iter()
                .find(|p| p.kind == old_kind && !p.framework && fits(p))
                .copied()
        }
    }
}

/// The new output that feeds a link from the old output `old_port` into an input of `kind`.
fn pick_output(
    old_spec: Option<&NodeSpec>,
    new_spec: &NodeSpec,
    old_port: &str,
    kind: Option<PortKind>,
) -> Option<&'static str> {
    let same = new_spec
        .outputs
        .iter()
        .find(|o| o.id == old_port && kind.is_none_or(|k| model::direct(o.kind, k)));
    if let Some(o) = same {
        return Some(o.id);
    }
    let kind = kind?;
    let old_spec = old_spec?;
    let old_kind = old_spec.output(old_port)?.kind;
    if old_spec.primary.is_some_and(|(_, pout)| pout == old_port) {
        return ops::output_for(new_spec, kind);
    }
    new_spec
        .outputs
        .iter()
        .find(|o| o.kind == old_kind && model::direct(o.kind, kind))
        .map(|o| o.id)
}

/// Slot of a kept link into `port`: 0 for a single input, `old` when that slot is free, else the
/// one after the last. `old` is for a link that keeps its port id: an empty slot has a meaning
/// (a layer without a mask), so the links behind it must not move into it.
fn kept_slot(kept: &[Edge], id: NodeId, port: PortInfo, old: Option<u32>) -> u32 {
    if !port.variadic {
        return 0;
    }
    let used = || {
        kept.iter()
            .filter(|e| e.to.node == id && e.to.port == port.id)
            .map(|e| e.slot)
    };
    old.filter(|s| !used().any(|u| u == *s))
        .unwrap_or_else(|| used().max().map_or(0, |last| last.saturating_add(1)))
}

/// All parameter values of one node, ready to paste on nodes of the same type.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamClipboard {
    pub type_id: String,
    /// Label of the type, for messages.
    pub type_label: String,
    /// The values the node had set (a parameter that is not here is at its default).
    pub params: Params,
}

/// Copy every parameter of node `id`.
pub fn copy_params(g: &GraphDoc, reg: &Registry, id: NodeId) -> Result<ParamClipboard, String> {
    let n = g.nodes.get(&id).ok_or("The node is gone.")?;
    Ok(ParamClipboard {
        type_id: n.type_id.clone(),
        type_label: reg
            .spec(&n.type_id)
            .map_or_else(|| n.type_id.clone(), |s| s.label.to_string()),
        params: n.params.clone(),
    })
}

/// Paste `clip` on every node of `targets`: each parameter takes the copied value, and one the
/// copied node did not set goes back to its default. Refused (with the message for the user)
/// when a target has another type, or when nothing would change. One undo step.
pub fn plan_paste_params(
    g: &GraphDoc,
    reg: &Registry,
    clip: &ParamClipboard,
    targets: &[NodeId],
) -> Result<Transaction, String> {
    let mut tx = Transaction::new(PASTE_LABEL);
    for id in targets {
        let n = g.nodes.get(id).ok_or("The node is gone.")?;
        if n.type_id != clip.type_id {
            let other = reg
                .spec(&n.type_id)
                .map_or_else(|| n.type_id.clone(), |s| s.label.to_string());
            return Err(format!(
                "Parameters of a {} node cannot be pasted on a {other} node: the types differ.",
                clip.type_label
            ));
        }
        for (k, v) in clip.params.iter() {
            if n.params.get(k) != Some(v) {
                tx.push(Edit::SetParam {
                    node: *id,
                    param: k.to_string(),
                    value: Some(v.clone()),
                });
            }
        }
        for (k, _) in n.params.iter() {
            if clip.params.get(k).is_none() {
                tx.push(Edit::SetParam {
                    node: *id,
                    param: k.to_string(),
                    value: None,
                });
            }
        }
    }
    if tx.is_empty() {
        return Err("The parameters are already the same.".into());
    }
    Ok(tx)
}

#[cfg(test)]
mod tests;
