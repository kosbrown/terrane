//! Selection of nodes and wires. Owner: A1. Not part of undo.

use std::collections::BTreeSet;

use terrane_core::graph::{Edge, GraphDoc, NodeId};

/// The selected nodes and wires. `primary` is the node the inspector shows (the last one
/// clicked).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    nodes: BTreeSet<NodeId>,
    primary: Option<NodeId>,
    edges: Vec<Edge>,
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    /// Select only `id`.
    pub fn select(&mut self, id: NodeId) {
        self.nodes.clear();
        self.edges.clear();
        self.nodes.insert(id);
        self.primary = Some(id);
    }

    /// Add `id` (Shift-click).
    pub fn add(&mut self, id: NodeId) {
        self.nodes.insert(id);
        self.primary = Some(id);
    }

    /// Add or remove `id` (Ctrl-click).
    pub fn toggle(&mut self, id: NodeId) {
        if self.nodes.remove(&id) {
            if self.primary == Some(id) {
                self.primary = self.nodes.iter().next_back().copied();
            }
        } else {
            self.add(id);
        }
    }

    /// Select exactly these nodes (box select); the last becomes primary.
    pub fn set(&mut self, ids: impl IntoIterator<Item = NodeId>) {
        self.nodes.clear();
        self.edges.clear();
        self.primary = None;
        for id in ids {
            self.add(id);
        }
    }

    /// Select one wire.
    pub fn select_edge(&mut self, e: Edge) {
        self.nodes.clear();
        self.primary = None;
        self.edges = vec![e];
    }

    /// Every node of the graph.
    pub fn select_all(&mut self, g: &GraphDoc) {
        let keep = self.primary;
        self.set(g.nodes.keys().copied());
        if let Some(k) = keep.filter(|k| self.nodes.contains(k)) {
            self.primary = Some(k);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Drop nodes and wires that no longer exist (after an undo or a delete).
    pub fn retain_existing(&mut self, g: &GraphDoc) {
        self.nodes.retain(|n| g.nodes.contains_key(n));
        self.edges.retain(|e| g.edges.contains(e));
        if self.primary.is_some_and(|p| !self.nodes.contains(&p)) {
            self.primary = self.nodes.iter().next_back().copied();
        }
    }

    pub fn nodes(&self) -> &BTreeSet<NodeId> {
        &self.nodes
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    pub fn primary(&self) -> Option<NodeId> {
        self.primary
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.nodes.contains(&id)
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.edges.is_empty()
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::{NodeDoc, PortRef};

    #[test]
    fn select_add_toggle_and_retain() {
        let mut g = GraphDoc::new();
        let a = g.add_node(NodeDoc::new("x"));
        let b = g.add_node(NodeDoc::new("x"));
        let c = g.add_node(NodeDoc::new("x"));
        let mut s = Selection::new();
        assert!(s.is_empty());
        s.select(a);
        assert_eq!(s.primary(), Some(a));
        s.add(b);
        assert_eq!((s.len(), s.primary()), (2, Some(b)));
        s.toggle(b);
        assert!(!s.contains(b) && s.primary() == Some(a));
        s.toggle(c);
        assert!(s.contains(c));
        s.select_all(&g);
        assert_eq!(s.len(), 3);
        assert_eq!(s.primary(), Some(c));
        g.remove_node(c);
        s.retain_existing(&g);
        assert_eq!(s.nodes().iter().copied().collect::<Vec<_>>(), vec![a, b]);
        assert_eq!(s.primary(), Some(b));
        s.set([a]);
        assert_eq!(s.primary(), Some(a));
        let e = Edge {
            from: PortRef::new(a, "o"),
            to: PortRef::new(b, "i"),
            slot: 0,
        };
        s.select_edge(e.clone());
        assert_eq!(s.edges(), &[e]);
        s.retain_existing(&g);
        assert!(s.edges().is_empty());
        s.select(a);
        s.clear();
        assert!(s.is_empty() && s.primary().is_none());
    }
}
