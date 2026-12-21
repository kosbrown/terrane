//! Tests of the chain detection of the stack view (`chain.rs`).

use super::*;
use crate::test_nodes;
use proptest::prelude::*;
use terrane_core::graph::{NodeDoc, PortRef};

fn add(g: &mut GraphDoc, t: &str) -> NodeId {
    g.add_node(NodeDoc::new(t))
}

fn wire(g: &mut GraphDoc, a: NodeId, ap: &str, b: NodeId, bp: &str) {
    g.connect(Edge {
        from: PortRef::new(a, ap),
        to: PortRef::new(b, bp),
        slot: 0,
    })
    .expect("test wire");
}

fn ids(stacks: &[Stack]) -> Vec<Vec<u64>> {
    stacks
        .iter()
        .map(|s| s.nodes.iter().map(|n| n.0).collect())
        .collect()
}

#[test]
fn a_linear_chain_is_one_stack_base_first() {
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let a = add(&mut g, "t.chain");
    let b = add(&mut g, "t.chain");
    wire(&mut g, s, "height", a, "height");
    wire(&mut g, a, "height", b, "height");
    let st = detect(&g, &reg);
    assert_eq!(ids(&st), vec![vec![0, 1, 2]]);
    assert_eq!(st[0].base(), s);
    assert_eq!(st[0].tail(), b);
    assert_eq!(st[0].len(), 3);
    assert!(!st[0].is_empty());
    assert_eq!(st[0].index_of(a), Some(1));
    assert_eq!(st[0].index_of(NodeId(99)), None);
}

#[test]
fn fan_out_ends_the_stack_below_it() {
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let a = add(&mut g, "t.chain");
    let b = add(&mut g, "t.chain");
    let c = add(&mut g, "t.chain");
    let d = add(&mut g, "t.chain");
    wire(&mut g, s, "height", a, "height");
    // a fans out to b and c; c continues to d
    wire(&mut g, a, "height", b, "height");
    wire(&mut g, a, "height", c, "height");
    wire(&mut g, c, "height", d, "height");
    let st = detect(&g, &reg);
    assert_eq!(ids(&st), vec![vec![0, 1], vec![2], vec![3, 4]]);
    // every node in exactly one stack
    let all: BTreeSet<u64> = ids(&st).into_iter().flatten().collect();
    assert_eq!(all.len(), g.nodes.len());
    assert_eq!(find(&st, d).map(|(i, _)| i), Some(2));
    assert!(find(&st, NodeId(77)).is_none());
}

#[test]
fn fan_out_of_a_source_makes_every_consumer_a_base() {
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let a = add(&mut g, "t.chain");
    let b = add(&mut g, "t.chain");
    wire(&mut g, s, "height", a, "height");
    wire(&mut g, s, "height", b, "height");
    assert_eq!(ids(&detect(&g, &reg)), vec![vec![0], vec![1], vec![2]]);
}

#[test]
fn a_side_input_does_not_join_a_stack() {
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let m = add(&mut g, "t.mask");
    let a = add(&mut g, "t.chain");
    wire(&mut g, s, "height", a, "height");
    wire(&mut g, m, "mask", a, "mask");
    let st = detect(&g, &reg);
    assert_eq!(ids(&st), vec![vec![0, 2], vec![1]]);
    let side = side_inputs(&g, &reg, a);
    assert_eq!(side.len(), 1);
    assert_eq!(side[0].from.node, m);
    assert!(side_inputs(&g, &reg, s).is_empty());
}

#[test]
fn a_non_primary_output_does_not_join() {
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let sp = add(&mut g, "t.split");
    let a = add(&mut g, "t.chain");
    let b = add(&mut g, "t.chain");
    wire(&mut g, s, "height", sp, "height");
    // a split without a primary pair feeding two stacks continues into neither
    wire(&mut g, sp, "a", a, "height");
    wire(&mut g, sp, "b", b, "height");
    let st = detect(&g, &reg);
    assert_eq!(ids(&st), vec![vec![0], vec![1], vec![2], vec![3]]);
    // with one of them gone, the split is the base of the other's stack
    g.disconnect(&Edge {
        from: PortRef::new(sp, "b"),
        to: PortRef::new(b, "height"),
        slot: 0,
    });
    let st = detect(&g, &reg);
    assert_eq!(ids(&st), vec![vec![0], vec![1, 2], vec![3]]);
    // the split's input is a source with a single consumer, but the split has no primary
    // input, so the source stays a stack of its own
    assert!(link_below(&g, &reg, sp).is_none());
}

#[test]
fn unknown_nodes_and_unwired_inputs_are_stacks_of_one() {
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let u = add(&mut g, "x.unknown");
    let a = add(&mut g, "t.chain");
    let st = detect(&g, &reg);
    assert_eq!(ids(&st), vec![vec![0], vec![1]]);
    assert!(spec_of(&g, &reg, u).is_none());
    assert_eq!(primary_in(&g, &reg, a), Some("height"));
    assert_eq!(primary_out(&g, &reg, a), Some("height"));
    assert_eq!(primary_in(&g, &reg, u), None);
    assert!(detect(&GraphDoc::new(), &reg).is_empty());
}

#[test]
fn the_landscape_fixture_has_the_expected_stacks() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/trial-landscape.terrane");
    let p = terrane_core::project::format::Project::load(&path).expect("fixture loads");
    let mut reg = Registry::new();
    terrane_pack_trial::register(&mut reg);
    let st = detect(&p.project.graph, &reg);
    // Noise fans out; Blur feeds the Stack's base alone; Table (no primary pair) is the base of
    // Masks; the Stack fans out to Table and Actions.
    assert_eq!(
        ids(&st),
        vec![
            vec![0],
            vec![1, 5],
            vec![2],
            vec![3],
            vec![4],
            vec![6, 7],
            vec![8],
            vec![9]
        ]
    );
}

proptest! {
    /// On random graphs of chain nodes: every node is in exactly one stack, every join of a
    /// stack is a wire from the primary output into the primary input, and every such output
    /// has one consumer; the result does not depend on the order of the edges.
    #[test]
    fn stacks_partition_the_nodes_and_follow_the_rules(
        n in 1usize..12,
        wires in proptest::collection::vec((0usize..12, 0usize..12), 0..20),
        seed in 0u64..1000,
    ) {
        let reg = test_nodes::registry();
        let mut g = GraphDoc::new();
        for i in 0..n {
            add(&mut g, if i % 4 == 0 { "t.source" } else { "t.chain" });
        }
        for (a, b) in wires {
            let (a, b) = (a % n, b % n);
            if a >= b || b % 4 == 0 {
                continue;
            }
            let _ = g.connect(Edge {
                from: PortRef::new(NodeId(a as u64), "height"),
                to: PortRef::new(NodeId(b as u64), "height"),
                slot: 0,
            });
        }
        let st = detect(&g, &reg);
        let mut seen = BTreeSet::new();
        for s in &st {
            prop_assert!(!s.is_empty());
            for w in s.nodes.windows(2) {
                let e = link_below(&g, &reg, w[1]).expect("a join");
                prop_assert_eq!(e.from.node, w[0]);
                prop_assert_eq!(g.edges.iter().filter(|x| x.from == e.from).count(), 1);
            }
            for id in &s.nodes {
                prop_assert!(seen.insert(*id));
            }
        }
        prop_assert_eq!(seen.len(), g.nodes.len());
        // shuffled edges give the same stacks
        let mut h = g.clone();
        let k = h.edges.len();
        if k > 1 {
            h.edges.rotate_left((seed as usize) % k);
            h.edges.reverse();
        }
        prop_assert_eq!(detect(&h, &reg), st);
    }
}
