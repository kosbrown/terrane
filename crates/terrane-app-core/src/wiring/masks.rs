//! Masks: one bag of named maps that goes from node to node along the ground.
//!
//! A node with the input Masks gets the masks of the nearest node before it on its ground that
//! gives masks. A node that is put between two nodes of the line takes the masks of the first one
//! and hands them on to the second one ([`Wiring::handed_on`]). Auto connect does the same for a
//! graph that is there already (see `check.rs`).
//!
//! # When there is no wire
//!
//! - **New ground** ([`OldGround`]): a node that makes another shape (Volcano, Landform on a
//!   base, Placement) is between the masks and the node. Masks of the old ground do not fit.
//! - **Not clear**: two nodes give masks on two branches, and no one of them is after the other.
//! - **No way through**: River Channel puts its own water in the place of all water before it
//!   (`replace_masks` in the chains table), so masks go past it. Resource Map and Settlements hand
//!   on only some of the masks (`drop_masks`).
//!
//! When two nodes have a mask with the same name, the later node wins. The plant and rock nodes
//! join the two: the larger value, and the sum for depths.

use super::*;

/// The ground before a node that makes a new one, and that node, for each node of it.
pub(super) type OldGround = BTreeMap<NodeId, NodeId>;

/// The ground that a node works on, for the masks.
pub(super) struct MaskGround {
    /// The nodes of the ground as it is now.
    now: BTreeSet<NodeId>,
    /// The nodes of this ground before a new shape.
    pub(super) old: OldGround,
}

impl Wiring<'_> {
    /// The Masks input of a node that hands masks on.
    pub(super) fn bag_input(&self, node: NodeId) -> Option<&'static InputSpec> {
        let spec = self.spec(node)?;
        let out = spec.output("masks")?;
        let input = spec.input("masks")?;
        let both = out.kind == PortKind::Masks && input.kind == PortKind::Masks;
        // Mask Collector works on masks, not on ground
        let ground = open_inputs(spec).any(|i| i.kind == PortKind::Height);
        (both && ground && !input.variadic).then_some(input)
    }

    pub(super) fn gives_masks(&self, node: NodeId) -> bool {
        let out = self.spec(node).and_then(|s| s.output("masks"));
        out.is_some_and(|o| o.kind == PortKind::Masks)
            && self.graph.nodes.get(&node).is_some_and(|n| !n.bypass)
    }

    pub(super) fn mask_ground(&self, node: NodeId) -> MaskGround {
        let mut now = self.ground_line(node);
        // the last ground can come from two branches
        let into = self.graph.edges.iter().filter(|e| e.to.node == node);
        let last: Vec<NodeId> = (into.map(|e| e.from.node))
            .filter(|n| now.contains(n))
            .collect();
        for n in last {
            now.extend(self.ground_before(n, false));
        }
        let mut old = OldGround::new();
        for &shape in &now {
            let doc = &self.graph.nodes[&shape];
            let new_shape = &self.chains.combine.new_shape;
            let is_new = new_shape.iter().any(|h| h.type_id == doc.type_id);
            if doc.bypass {
                continue;
            }
            for e in self.graph.edges.iter().filter(|e| e.to.node == shape) {
                let height = self.end(&e.to).is_some_and(|(_, i)| {
                    i.kind == PortKind::Height || (i.kind == PortKind::Scalar && !is_new)
                });
                if height && (is_new || self.chains.moves(doc, &e.to.port)) {
                    let before = self.ground_before(e.from.node, false);
                    for n in before.into_iter().chain([e.from.node]) {
                        old.entry(n).or_insert(shape);
                    }
                }
            }
        }
        now.retain(|n| !old.contains_key(n));
        MaskGround { now, old }
    }

    /// The new shape between the masks of `from` and the ground `at`. Plant Cover makes no
    /// ground, so the ground that it reads counts for it.
    fn new_shape_for_masks(&self, from: NodeId, at: &MaskGround) -> Option<NodeId> {
        let reads = || {
            let line = self.ground_line(from);
            let last = line.iter().filter(|n| at.old.contains_key(n));
            // a ground before the new shape only, such as Water Bodies and not the noise below
            line.is_disjoint(&at.now).then(|| last.copied().next())?
        };
        let old = (at.old.contains_key(&from).then_some(from)).or_else(reads)?;
        at.old.get(&old).copied()
    }

    /// The nodes of the ground that give masks, without a node that no masks go through when
    /// there are masks before it.
    pub(super) fn mask_givers(&self, at: &MaskGround) -> Vec<NodeId> {
        let all: Vec<NodeId> = (at.now.iter().copied())
            .filter(|n| self.gives_masks(*n))
            .collect();
        let replaces = |n: NodeId| self.chains.replaces_masks(self.type_of(n));
        let behind = |n: NodeId| {
            let before = self.graph.upstream(n);
            all.iter().any(|m| *m != n && before.contains(m))
        };
        (all.iter().copied())
            .filter(|n| !(replaces(*n) && behind(*n)))
            .collect()
    }

    /// The nearest node before `node` on its ground that gives masks. `named` is the source that
    /// the other rules found: it stays when the nearest node does not have all masks of it.
    pub(super) fn bag_source(&self, node: NodeId, named: Option<PortRef>) -> Option<PortRef> {
        let at = self.mask_ground(node);
        let named = named.filter(|p| self.new_shape_for_masks(p.node, &at).is_none());
        let all = self.mask_givers(&at);
        let last = self.last_ones(all.iter().copied());
        let near = (last.len() == 1).then(|| last[0]);
        let near = near.filter(|n| {
            let old = named.as_ref().map(|p| self.mask_makers(p.node));
            old.is_none_or(|old| self.mask_makers(*n).is_superset(&old))
        });
        near.map(|n| PortRef::new(n, "masks")).or(named)
    }

    /// The nodes of `all` that no other one of them comes after, in the order of their ids.
    pub(super) fn last_ones(&self, all: impl Iterator<Item = NodeId>) -> Vec<NodeId> {
        let mut last: BTreeSet<NodeId> = all.collect();
        // the highest id first: it is often the last of the line, and one look is enough then
        let mut next = last.last().copied();
        while let Some(n) = next {
            for before in self.graph.upstream(n) {
                last.remove(&before);
            }
            next = last.range(..n).next_back().copied();
        }
        last.into_iter().collect()
    }

    /// True when the masks of `from`, which is not in [`Wiring::mask_givers`], can go to a node on
    /// the ground `at` that the table puts after it.
    pub(super) fn can_give_named(&self, from: NodeId, at: &MaskGround) -> bool {
        self.gives_masks(from) && self.new_shape_for_masks(from, at).is_none()
    }

    /// The Masks wires that go through the new node `node` now: each one came from a node whose
    /// masks `node` has too, and goes to a node after it in the line. (the old wire, the new one)
    pub(super) fn handed_on(&self, node: NodeId) -> Vec<(Edge, Edge)> {
        if self.bag_input(node).is_none() {
            return Vec::new();
        }
        let ground = self.ground_line(node);
        let makes_ground = (self.spec(node).and_then(main_output))
            .is_some_and(|o| self.is_ground(&PortRef::new(node, o.id)));
        let beside = !ground.is_empty() && !makes_ground;
        // a node before this one cannot read its masks
        let before = self.graph.upstream(node);
        let mut moved = Vec::new();
        let mut g = self.graph.clone();
        for e in &self.graph.edges {
            if before.contains(&e.to.node) {
                continue;
            }
            let now = Wiring { graph: &g, ..*self };
            let Some(input) = now.bag_input(e.to.node).filter(|i| i.id == e.to.port) else {
                continue;
            };
            if e.to.node == node || e.from.node == node {
                continue;
            }
            // beside the node, such as Plant Cover and Mineral Deposits: on the same ground
            let at = now.mask_ground(e.to.node);
            let same = at.now.contains(&node) || (beside && ground.is_subset(&at.now));
            let Some(spec) = self.spec(e.to.node).filter(|_| same) else {
                continue;
            };
            let Some((Some(new), _)) = now.fix_mask_set(spec, (e, input), Some(node)) else {
                continue;
            };
            let new = Edge {
                from: new,
                ..e.clone()
            };
            g.disconnect(e);
            if g.connect(new.clone()).is_ok() {
                moved.push((e.clone(), new));
            } else {
                g.edges.push(e.clone());
            }
        }
        moved
    }
}

/// Only the masks of `node`, which is in `graph` already, for an edit that puts it into a line:
/// its Masks wire and the wires that go through it now.
pub fn connect_masks(
    graph: &GraphDoc,
    registry: &Registry,
    patch: &GraphPatch,
    node: NodeId,
) -> Vec<GraphOp> {
    let mut after = graph.clone();
    if patch.apply(&mut after).is_err() {
        return Vec::new();
    }
    let wires = Wiring::new(&after, registry).extra_wires(node, &[]);
    let mut all = Completion {
        wires: wires.into_iter().filter(|e| e.to.port == "masks").collect(),
        ..Completion::default()
    };
    after.edges.extend(all.wires.iter().cloned());
    all.moved = Wiring::new(&after, registry).handed_on(node);
    all.ops().collect()
}

#[cfg(test)]
mod tests;
