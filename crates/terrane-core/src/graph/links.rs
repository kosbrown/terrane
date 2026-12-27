//! Hidden links (Send and Receive) and pass-through nodes (Wire Point) of a graph (HL14).
//!
//! A Send node and every Receive node with the same channel name are linked without a drawn
//! wire. The graph treats that link as a real edge `Send.height -> Receive.height`:
//! [`GraphDoc::upstream`], [`GraphDoc::topo_order`] and the cycle checks see it, so a loop through
//! a hidden link is refused like any other loop. When several Send nodes use one channel, the one
//! with the lowest id feeds its Receive nodes and [`GraphDoc::check`] reports the others.
//!
//! The evaluation snapshot ([`super::GraphSnapshot`]) resolves every input through the
//! pass-through nodes (Send, Receive and Wire Point) to the real source. A graph with a Send and
//! a Receive therefore plans the same cache keys as the graph with a direct wire, and a pass-
//! through node costs neither time nor memory. A pass-through node with a resolution override is
//! not skipped: it evaluates (and resamples) like any node.
//!
//! The core names the three node types here, by type id, because the graph needs the links
//! without a registry (connect, undo and redo of a patch). The nodes themselves live in the basic
//! pack (`terrane-pack-basic`: `send_receive.rs`, `wire_point.rs`).

use super::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use crate::params::ParamValue;
use std::collections::{BTreeMap, BTreeSet};

/// Type id of the Send node.
pub const SEND_TYPE: &str = "basic.send";
/// Type id of the Receive node.
pub const RECEIVE_TYPE: &str = "basic.receive";
/// Type id of the Wire Point node.
pub const WIRE_POINT_TYPE: &str = "basic.wire_point";
/// The text parameter that names the channel of a Send or Receive node.
pub const CHANNEL_PARAM: &str = "channel";
/// The input and the output of every pass-through node.
pub const PASS_PORT: &str = "height";

/// True for the node types that hand their one input on unchanged.
pub fn is_pass_through(type_id: &str) -> bool {
    matches!(type_id, SEND_TYPE | RECEIVE_TYPE | WIRE_POINT_TYPE)
}

/// True for a pass-through node that evaluation skips (one without a resolution override); it
/// never computes, so it reports no status of its own.
pub fn is_skipped(n: &NodeDoc) -> bool {
    is_pass_through(&n.type_id) && n.override_res.is_none()
}

/// True for Send and Receive, whose channel parameter makes or breaks a hidden link.
pub fn is_link_end(type_id: &str) -> bool {
    matches!(type_id, SEND_TYPE | RECEIVE_TYPE)
}

/// The channel of a Send or Receive node: its channel text without surrounding spaces, `None`
/// for other nodes and for an empty channel (an empty channel links nothing).
pub fn channel(n: &NodeDoc) -> Option<&str> {
    if !is_link_end(&n.type_id) {
        return None;
    }
    match n.params.get(CHANNEL_PARAM) {
        Some(ParamValue::Text(s)) if !s.trim().is_empty() => Some(s.trim()),
        _ => None,
    }
}

/// The Send nodes of each channel, lowest id first.
pub fn senders(doc: &GraphDoc) -> BTreeMap<&str, Vec<NodeId>> {
    let mut out: BTreeMap<&str, Vec<NodeId>> = BTreeMap::new();
    for (id, n) in &doc.nodes {
        if n.type_id == SEND_TYPE
            && let Some(c) = channel(n)
        {
            out.entry(c).or_default().push(*id);
        }
    }
    out
}

/// Why the Receive node `n` gets no height from a Send: it has no channel, or no Send has it.
/// `None` for a linked Receive and for every other node.
pub fn unlinked(n: &NodeDoc, senders: &BTreeMap<&str, Vec<NodeId>>) -> Option<String> {
    if n.type_id != RECEIVE_TYPE {
        return None;
    }
    match channel(n) {
        None => Some("the Receive node has no channel; name one".into()),
        Some(c) if !senders.contains_key(c) => Some(format!("no Send node has the channel `{c}`")),
        Some(_) => None,
    }
}

/// The hidden edges of the document: `Send.height -> Receive.height` for every Receive whose
/// channel has a Send (the Send with the lowest id).
pub fn hidden_edges(doc: &GraphDoc) -> Vec<Edge> {
    let senders = senders(doc);
    doc.nodes
        .iter()
        .filter(|(_, n)| n.type_id == RECEIVE_TYPE)
        .filter_map(|(id, n)| {
            let send = senders.get(channel(n)?)?.first()?;
            Some(Edge {
                from: PortRef::new(*send, PASS_PORT),
                to: PortRef::new(*id, PASS_PORT),
                slot: 0,
            })
        })
        .collect()
}

/// True for the input that only the hidden link feeds (the input of a Receive node); the graph
/// panel does not draw it.
pub fn is_hidden_input(type_id: &str, port: &str) -> bool {
    type_id == RECEIVE_TYPE && port == PASS_PORT
}

/// True for a drawn wire into the input of a Receive node; the hidden link replaces it.
pub fn is_wire_into_receive(doc: &GraphDoc, e: &Edge) -> bool {
    doc.nodes
        .get(&e.to.node)
        .is_some_and(|n| is_hidden_input(&n.type_id, &e.to.port))
}

/// The edges evaluation uses: the drawn wires and the hidden links, each with its source resolved
/// through pass-through nodes. A linked Receive ignores a drawn wire into its input.
pub fn resolved_edges(doc: &GraphDoc) -> Vec<Edge> {
    let hidden = hidden_edges(doc);
    let feeds = pass_through_feeds(doc, &hidden);
    effective_edges(doc, &hidden)
        .map(|e| Edge {
            from: resolve_source(&feeds, &e.from),
            to: e.to.clone(),
            slot: e.slot,
        })
        .collect()
}

/// The drawn wires, without wires into a Receive that a hidden link feeds, and the hidden links.
fn effective_edges<'a>(doc: &'a GraphDoc, hidden: &'a [Edge]) -> impl Iterator<Item = &'a Edge> {
    let linked: BTreeSet<NodeId> = hidden.iter().map(|e| e.to.node).collect();
    doc.edges
        .iter()
        .filter(move |e| !(linked.contains(&e.to.node) && is_wire_into_receive(doc, e)))
        .chain(hidden.iter())
}

/// The source of each skippable pass-through node (one without a resolution override): the drawn
/// wire into a Send or Wire Point (lowest slot), the hidden link (else a drawn wire) into a
/// Receive.
fn pass_through_feeds(doc: &GraphDoc, hidden: &[Edge]) -> BTreeMap<NodeId, PortRef> {
    let skippable = |id: &NodeId| doc.nodes.get(id).is_some_and(is_skipped);
    let mut feeds: BTreeMap<NodeId, (u32, PortRef)> = BTreeMap::new();
    for e in effective_edges(doc, hidden) {
        if e.to.port != PASS_PORT || !skippable(&e.to.node) {
            continue;
        }
        let lower = feeds.get(&e.to.node).is_none_or(|(s, _)| e.slot < *s);
        if lower {
            feeds.insert(e.to.node, (e.slot, e.from.clone()));
        }
    }
    feeds.into_iter().map(|(k, (_, p))| (k, p)).collect()
}

/// `from` followed through skippable pass-through nodes to the first other source. A pass-through
/// node without a source stays (its evaluation reports the missing input); on a loop the
/// original source stays, so the planner reports the loop.
fn resolve_source(feeds: &BTreeMap<NodeId, PortRef>, from: &PortRef) -> PortRef {
    let mut seen = BTreeSet::new();
    let mut at = from.clone();
    while at.port == PASS_PORT
        && let Some(next) = feeds.get(&at.node)
    {
        if !seen.insert(at.node) {
            return from.clone();
        }
        at = next.clone();
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::EvalCtx;
    use crate::data::PortKind;
    use crate::error::NodeError;
    use crate::graph::{GraphError, GraphOp, GraphPatch, GraphSnapshot};
    use crate::node::Node;
    use crate::registry::Registry;
    use crate::spec::{InputSpec, NodeSpec, OutputSpec};

    static RECEIVE: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new(PASS_PORT, "Height", PortKind::Height)],
        outputs: &[OutputSpec::new(PASS_PORT, "Height", PortKind::Height)],
        ..NodeSpec::new(RECEIVE_TYPE, "Receive", "basic")
    };
    struct Receive;
    impl Node for Receive {
        fn spec(&self) -> &'static NodeSpec {
            &RECEIVE
        }
        fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
            Ok(())
        }
    }

    fn link_node(type_id: &str, ch: &str) -> NodeDoc {
        let mut n = NodeDoc::new(type_id);
        n.params.set(CHANNEL_PARAM, ParamValue::Text(ch.into()));
        n
    }

    fn wire(a: u64, b: u64) -> Edge {
        Edge {
            from: PortRef::new(NodeId(a), PASS_PORT),
            to: PortRef::new(NodeId(b), PASS_PORT),
            slot: 0,
        }
    }

    /// 0 source -> 1 Send "a"; 2 Receive "a" -> 3 Wire Point -> 4 user.
    fn linked() -> GraphDoc {
        let mut g = GraphDoc::new();
        g.add_node(NodeDoc::new("t.src"));
        g.add_node(link_node(SEND_TYPE, "a"));
        g.add_node(link_node(RECEIVE_TYPE, " a "));
        g.add_node(NodeDoc::new(WIRE_POINT_TYPE));
        g.add_node(NodeDoc::new("t.use"));
        g.edges = vec![wire(0, 1), wire(2, 3), wire(3, 4)];
        g
    }

    #[test]
    fn channels_ignore_spaces_and_empty_channels_link_nothing() {
        assert_eq!(channel(&link_node(SEND_TYPE, " x ")), Some("x"));
        assert_eq!(channel(&link_node(SEND_TYPE, "  ")), None);
        assert_eq!(channel(&link_node("t.other", "x")), None);
        assert_eq!(channel(&NodeDoc::new(RECEIVE_TYPE)), None);
    }

    #[test]
    fn a_receive_is_fed_by_the_lowest_send_of_its_channel() {
        let mut g = linked();
        let late = g.add_node(link_node(SEND_TYPE, "a"));
        assert_eq!(hidden_edges(&g), vec![wire(1, 2)]);
        assert_eq!(senders(&g)["a"], vec![NodeId(1), late]);
    }

    #[test]
    fn resolved_edges_skip_every_pass_through_node() {
        let g = linked();
        let r = resolved_edges(&g);
        let into_user = r.iter().find(|e| e.to.node == NodeId(4)).cloned();
        assert_eq!(into_user, Some(wire(0, 4)));
    }

    #[test]
    fn a_pass_through_node_with_an_override_is_kept() {
        let mut g = linked();
        if let Some(n) = g.nodes.get_mut(&NodeId(3)) {
            n.override_res = Some(512);
        }
        let r = resolved_edges(&g);
        assert!(r.contains(&wire(3, 4)));
        assert!(r.contains(&wire(0, 3)));
    }

    #[test]
    fn a_drawn_wire_into_a_linked_receive_is_ignored() {
        let mut g = linked();
        g.add_node(NodeDoc::new("t.other"));
        g.edges.push(wire(5, 2));
        let into_receive = |g: &GraphDoc| -> Vec<Edge> {
            resolved_edges(g)
                .into_iter()
                .filter(|e| e.to.node == NodeId(2))
                .collect()
        };
        assert_eq!(into_receive(&g), vec![wire(0, 2)]);
        assert!(is_wire_into_receive(&g, &wire(5, 2)));
        // without a Send on its channel the drawn wire feeds it
        g.nodes.remove(&NodeId(1));
        assert_eq!(into_receive(&g), vec![wire(5, 2)]);
    }

    #[test]
    fn a_loop_of_pass_through_nodes_keeps_its_sources() {
        // 1 Send "a" <- 2 Receive "a": a loop through the hidden link.
        let mut g = linked();
        g.edges = vec![wire(2, 1)];
        let r = resolved_edges(&g);
        assert!(r.contains(&wire(2, 1)));
        assert!(r.contains(&wire(1, 2)));
    }

    /// 0 user -> 1 Send "a"; 2 Receive `ch` (no wire out yet).
    fn send_and_receive(ch: &str) -> GraphDoc {
        let mut g = GraphDoc::new();
        g.add_node(NodeDoc::new("t.use"));
        g.add_node(link_node(SEND_TYPE, "a"));
        g.add_node(link_node(RECEIVE_TYPE, ch));
        g.edges = vec![wire(0, 1)];
        g
    }

    #[test]
    fn a_wire_that_closes_a_loop_through_a_hidden_link_is_refused() {
        let mut g = send_and_receive("a");
        assert!(g.upstream(NodeId(2)).contains(&NodeId(0)));
        assert_eq!(g.connect(wire(2, 0)), Err(GraphError::Cycle));
        assert!(g.topo_order().is_ok());
    }

    #[test]
    fn a_channel_change_that_closes_a_loop_is_refused() {
        let mut g = send_and_receive("b");
        g.connect(wire(2, 0)).expect("no link yet, no loop");
        let to_a = Some(ParamValue::Text("a".into()));
        assert_eq!(
            g.set_param(NodeId(2), CHANNEL_PARAM, to_a.clone()),
            Err(GraphError::Cycle)
        );
        assert_eq!(channel(&g.nodes[&NodeId(2)]), Some("b"));
        let patch = GraphPatch {
            ops: vec![GraphOp::SetParam {
                node: NodeId(2),
                param: CHANNEL_PARAM.into(),
                value: to_a,
            }],
        };
        assert_eq!(patch.apply(&mut g), Err(GraphError::Cycle));
        assert!(g.topo_order().is_ok());
        // other parameters of a link node are not checked
        let other = Some(ParamValue::Text("x".into()));
        assert_eq!(g.set_param(NodeId(2), "note", other), Ok(None));
    }

    #[test]
    fn removing_a_send_that_hands_its_channel_on_into_a_loop_is_refused() {
        // 3 source -> 1 Send "a" (first); 2 Receive "a" -> 0 user -> 4 Send "a" (second)
        let mut g = send_and_receive("a");
        g.add_node(NodeDoc::new("t.src"));
        g.add_node(link_node(SEND_TYPE, "a"));
        g.edges = vec![wire(3, 1), wire(2, 0), wire(0, 4)];
        assert!(g.topo_order().is_ok());
        let patch = GraphPatch {
            ops: vec![GraphOp::RemoveNode { id: NodeId(1) }],
        };
        assert_eq!(patch.apply(&mut g), Err(GraphError::Cycle));
        assert!(g.nodes.contains_key(&NodeId(1)));
        assert_eq!(g.edges.len(), 3);
    }

    #[test]
    fn a_loaded_loop_through_a_hidden_link_is_found() {
        let mut g = send_and_receive("a");
        g.edges.push(wire(2, 0));
        assert_eq!(g.topo_order(), Err(GraphError::Cycle));
    }

    #[test]
    fn link_problems_are_reported() {
        let mut g = send_and_receive("none");
        g.add_node(link_node(SEND_TYPE, "a"));
        g.add_node(NodeDoc::new(RECEIVE_TYPE));
        g.edges.push(wire(0, 2));
        let msgs: Vec<(NodeId, String)> = g.link_issues(&senders(&g));
        let has = |id: u64, part: &str| msgs.iter().any(|(n, m)| n.0 == id && m.contains(part));
        assert!(has(2, "remove the wire"), "{msgs:?}");
        assert!(has(2, "no Send node has the channel `none`"), "{msgs:?}");
        assert!(has(4, "has no channel"), "{msgs:?}");
        assert!(has(3, "2 Send nodes"), "{msgs:?}");
        assert_eq!(msgs.len(), 4, "{msgs:?}");
        // a Receive that runs with no input has one issue, with the error it gives
        let mut r = Registry::new();
        r.add(Receive);
        let issues = g.check(&r);
        let of_4: Vec<_> = issues.iter().filter(|i| i.node.0 == 4).collect();
        assert_eq!(of_4.len(), 1, "{of_4:?}");
        assert_eq!(
            of_4[0].cause,
            Some(NodeError::MissingInput(PASS_PORT.into()))
        );
    }

    #[test]
    fn the_snapshot_reads_a_receive_input_from_its_send_source() {
        let snap = GraphSnapshot::new(linked(), 0);
        let src = snap.inputs(NodeId(2), PASS_PORT);
        assert_eq!(src, vec![&PortRef::new(NodeId(0), PASS_PORT)]);
        assert_eq!(
            snap.inputs(NodeId(4), PASS_PORT),
            vec![&PortRef::new(NodeId(0), PASS_PORT)]
        );
    }
}
