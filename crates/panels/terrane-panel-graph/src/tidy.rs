//! Tidy layout (plan 4 "Graph", Ctrl+L): nodes in columns by their longest path from a source,
//! ordered inside a column by the mean row of the nodes that feed them, stacked with a fixed gap.
//! Deterministic: ties are broken by the current position, then by id.

use std::collections::{BTreeMap, BTreeSet};

use terrane_core::graph::{GraphDoc, NodeId};
use terrane_core::registry::Registry;

use crate::card_preview::PreviewModes;
use crate::model::{self, CARD_W};

/// Horizontal distance between columns.
pub const COLUMN_GAP: f32 = 64.0;
/// Vertical gap between cards of a column.
pub const ROW_GAP: f32 = 32.0;

/// New positions for the nodes of `only` (every node when `None`); nodes that already sit at
/// their place are left out. The layout starts at the top-left corner of the nodes laid out.
/// Cards with a preview (`previews`, HL19) take their extra height.
pub fn tidy(
    g: &GraphDoc,
    reg: &Registry,
    only: Option<&BTreeSet<NodeId>>,
    previews: &PreviewModes,
) -> Vec<(NodeId, [f32; 2])> {
    let ids: Vec<NodeId> = g
        .nodes
        .keys()
        .copied()
        .filter(|id| only.is_none_or(|o| o.contains(id)))
        .collect();
    if ids.is_empty() {
        return Vec::new();
    }
    let set: BTreeSet<NodeId> = ids.iter().copied().collect();
    let order = g
        .topo_order()
        .unwrap_or_else(|_| g.nodes.keys().copied().collect());
    // longest path from a source, inside the laid-out set
    let mut layer: BTreeMap<NodeId, usize> = BTreeMap::new();
    for id in order.iter().filter(|i| set.contains(i)) {
        let l = g
            .edges
            .iter()
            .filter(|e| e.to.node == *id && set.contains(&e.from.node) && e.from.node != *id)
            .filter_map(|e| layer.get(&e.from.node).map(|l| l + 1))
            .max()
            .unwrap_or(0);
        layer.insert(*id, l);
    }
    let columns = layer.values().copied().max().unwrap_or(0) + 1;
    let mut cols: Vec<Vec<NodeId>> = vec![Vec::new(); columns];
    for id in &ids {
        cols[layer.get(id).copied().unwrap_or(0)].push(*id);
    }
    let pos = |id: &NodeId| g.nodes.get(id).map_or([0.0, 0.0], |n| n.pos);
    // first order: current height on the canvas, then id
    for c in &mut cols {
        c.sort_by(|a, b| pos(a)[1].total_cmp(&pos(b)[1]).then(a.cmp(b)));
    }
    // two sweeps: order by the mean row index of the nodes feeding each node
    for _ in 0..2 {
        for ci in 1..cols.len() {
            let rank: BTreeMap<NodeId, usize> = cols[..ci]
                .iter()
                .flat_map(|c| c.iter().enumerate().map(|(i, id)| (*id, i)))
                .collect();
            let key = |id: &NodeId, fallback: usize| -> f32 {
                let r: Vec<usize> = g
                    .edges
                    .iter()
                    .filter(|e| e.to.node == *id)
                    .filter_map(|e| rank.get(&e.from.node).copied())
                    .collect();
                if r.is_empty() {
                    fallback as f32
                } else {
                    r.iter().sum::<usize>() as f32 / r.len() as f32
                }
            };
            let mut keyed: Vec<(f32, usize, NodeId)> = cols[ci]
                .iter()
                .enumerate()
                .map(|(i, id)| (key(id, i), i, *id))
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            cols[ci] = keyed.into_iter().map(|k| k.2).collect();
        }
    }
    let origin = ids.iter().fold([f32::MAX, f32::MAX], |o, id| {
        let p = pos(id);
        [o[0].min(p[0]), o[1].min(p[1])]
    });
    let origin = model::snap(origin);
    let mut out = Vec::new();
    for (ci, c) in cols.iter().enumerate() {
        let x = origin[0] + ci as f32 * (CARD_W + COLUMN_GAP);
        let mut y = origin[1];
        for id in c {
            let spec = g.nodes.get(id).and_then(|n| reg.spec(&n.type_id));
            let p = model::snap([x, y]);
            if pos(id) != p {
                out.push((*id, p));
            }
            y += model::card_size(spec)[1] + previews.extra_height(*id) + ROW_GAP;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_nodes::registry;
    use terrane_core::graph::{Edge, NodeDoc, PortRef};

    fn add(g: &mut GraphDoc, t: &str, pos: [f32; 2]) -> NodeId {
        let mut n = NodeDoc::new(t);
        n.pos = pos;
        g.add_node(n)
    }

    fn wire(g: &mut GraphDoc, a: NodeId, b: NodeId) {
        g.connect(Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, "height"),
            slot: 0,
        })
        .unwrap();
    }

    fn apply(g: &mut GraphDoc, moves: &[(NodeId, [f32; 2])]) {
        for (id, p) in moves {
            g.nodes.get_mut(id).unwrap().pos = *p;
        }
    }

    #[test]
    fn columns_follow_the_longest_path_and_cards_do_not_overlap() {
        let r = registry();
        let mut g = GraphDoc::new();
        let a = add(&mut g, "t.source", [500.0, 300.0]);
        let b = add(&mut g, "t.chain", [0.0, 0.0]);
        let c = add(&mut g, "t.chain", [40.0, 900.0]);
        let d = add(&mut g, "t.chain", [10.0, 10.0]);
        wire(&mut g, a, b);
        wire(&mut g, b, c);
        wire(&mut g, a, d);
        let m = tidy(&g, &r, None, &PreviewModes::default());
        apply(&mut g, &m);
        let x = |id| g.nodes[&id].pos[0];
        assert!(x(a) < x(b) && x(b) < x(c));
        assert_eq!(x(b), x(d));
        let rects: Vec<[f32; 4]> = g
            .nodes
            .values()
            .map(|n| model::card_rect(n, r.spec(&n.type_id)))
            .collect();
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                assert!(!model::overlaps(rects[i], rects[j]), "{i} {j}");
            }
        }
        // a second tidy changes nothing
        assert!(tidy(&g, &r, None, &PreviewModes::default()).is_empty());
    }

    #[test]
    fn tidy_is_deterministic_and_can_be_limited_to_a_selection() {
        let r = registry();
        let mut g = GraphDoc::new();
        let ids: Vec<NodeId> = (0..6)
            .map(|i| add(&mut g, "t.chain", [i as f32 * 7.0, 100.0 - i as f32 * 13.0]))
            .collect();
        wire(&mut g, ids[0], ids[1]);
        wire(&mut g, ids[0], ids[2]);
        wire(&mut g, ids[2], ids[3]);
        let a = tidy(&g, &r, None, &PreviewModes::default());
        let b = tidy(&g.clone(), &r, None, &PreviewModes::default());
        assert_eq!(a, b);
        let only = BTreeSet::from([ids[4], ids[5]]);
        let m = tidy(&g, &r, Some(&only), &PreviewModes::default());
        assert!(m.iter().all(|(id, _)| only.contains(id)));
        assert!(tidy(&GraphDoc::new(), &r, None, &PreviewModes::default()).is_empty());
    }
}
