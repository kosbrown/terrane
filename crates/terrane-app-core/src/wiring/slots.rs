//! The slots of an input that takes many wires, and the list of settings with one item for each.

use terrane_core::graph::{Edge, GraphDoc, GraphOp, NodeId};

/// A change of the order of layer items; also maps the slots of their variadic inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListOp {
    /// A new item at this index.
    Insert(usize),
    /// The item at this index is removed.
    Remove(usize),
    /// The item at `from` moves to `to` (remove, then insert).
    Move { from: usize, to: usize },
}

impl ListOp {
    /// Apply to a list; `new` makes the inserted item.
    pub fn apply<T: Clone>(&self, items: &mut Vec<T>, new: impl FnOnce() -> T) {
        match *self {
            ListOp::Insert(i) => items.insert(i.min(items.len()), new()),
            ListOp::Remove(i) => {
                if i < items.len() {
                    items.remove(i);
                }
            }
            ListOp::Move { from, to } => {
                if from < items.len() {
                    let x = items.remove(from);
                    items.insert(to.min(items.len()), x);
                }
            }
        }
    }

    /// Where the connection in slot `s` goes (`None`: it is removed with its item).
    pub fn map_slot(&self, s: u32) -> Option<u32> {
        let s = s as usize;
        let r = match *self {
            ListOp::Insert(i) => Some(if s >= i { s + 1 } else { s }),
            ListOp::Remove(i) => match s.cmp(&i) {
                std::cmp::Ordering::Less => Some(s),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(s - 1),
            },
            ListOp::Move { from, to } => Some(if s == from {
                to
            } else if from < to && s > from && s <= to {
                s - 1
            } else if from > to && s >= to && s < from {
                s + 1
            } else {
                s
            }),
        };
        r.and_then(|x| u32::try_from(x).ok())
    }
}

/// Edits that move the connections of `inputs` of `node` as `op` moves the items: every moved
/// wire is disconnected first, then connected in its new slot (wires of a removed item stay
/// disconnected).
pub fn remap_slots(g: &GraphDoc, node: NodeId, inputs: &[&str], op: ListOp) -> Vec<GraphOp> {
    let moved: Vec<(Edge, Option<u32>)> = g
        .edges
        .iter()
        .filter(|e| e.to.node == node && inputs.contains(&e.to.port.as_str()))
        .map(|e| (e.clone(), op.map_slot(e.slot)))
        .filter(|(e, s)| *s != Some(e.slot))
        .collect();
    let mut v: Vec<GraphOp> = moved
        .iter()
        .map(|(e, _)| GraphOp::Disconnect(e.clone()))
        .collect();
    for (e, s) in moved {
        if let Some(slot) = s {
            v.push(GraphOp::Connect(Edge { slot, ..e }));
        }
    }
    v
}
