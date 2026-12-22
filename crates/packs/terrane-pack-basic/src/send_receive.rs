//! `basic.send` and `basic.receive`: a link by channel name without a drawn wire (HL14).
//! Pointwise pass-through.
//!
//! A Send node takes a height; every Receive node with the same channel gives it out again. The
//! graph treats the link as a real edge (`terrane_core::graph::links`): a loop through it is
//! refused like any loop, and the evaluation snapshot skips both nodes, so a graph with Send and
//! Receive gives the same cache keys and results as the graph with a direct wire. Channels are
//! compared without surrounding spaces; an empty channel links nothing. When several Send nodes
//! use one channel, the first one added feeds the Receive nodes and the graph check reports the
//! others.
//!
//! The Receive node's input is the hidden end of the link: the graph panel does not draw it. A
//! wire into it (from a script or an older file) is reported by the graph check and used only
//! while no Send has the channel.

use crate::wire_point::{PASS_THROUGH_COST, pass_on};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::graph::links::{CHANNEL_PARAM, PASS_PORT, RECEIVE_TYPE, SEND_TYPE};
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

static SEND_PARAMS: &[ParamSpec] = &[ParamSpec::new(CHANNEL_PARAM, "Channel", ParamKind::Text)
    .help("The name of the link. Every Receive node with this channel gives out this height. Leave it empty to link nothing.")];

static RECEIVE_PARAMS: &[ParamSpec] = &[ParamSpec::new(CHANNEL_PARAM, "Channel", ParamKind::Text)
    .help("The channel of the Send node to read from. A link that would make a loop is refused.")];

pub static SEND_SPEC: NodeSpec = NodeSpec {
    help: "Sends a height to every Receive node with the same channel, without a wire across the graph. The height also passes on through the output.",
    params: SEND_PARAMS,
    inputs: &[InputSpec::new(PASS_PORT, "Height", PortKind::Height)],
    outputs: &[OutputSpec::new(PASS_PORT, "Height", PortKind::Height)],
    primary: Some((PASS_PORT, PASS_PORT)),
    cost: PASS_THROUGH_COST,
    // Skipped by evaluation like Wire Point: no Output-adjust group (see `wire_point::SPEC`).
    output_adjust: false,
    ..NodeSpec::new(SEND_TYPE, "Send", "basic")
};

pub static RECEIVE_SPEC: NodeSpec = NodeSpec {
    help: "Gives out the height of the Send node with the same channel, as if a wire joined them.",
    params: RECEIVE_PARAMS,
    inputs: &[InputSpec::new(PASS_PORT, "Height", PortKind::Height)],
    outputs: &[OutputSpec::new(PASS_PORT, "Height", PortKind::Height)],
    primary: Some((PASS_PORT, PASS_PORT)),
    cost: PASS_THROUGH_COST,
    // Skipped by evaluation like Wire Point: no Output-adjust group (see `wire_point::SPEC`).
    output_adjust: false,
    ..NodeSpec::new(RECEIVE_TYPE, "Receive", "basic")
};

/// The Send node.
pub struct Send;

impl Node for Send {
    fn spec(&self) -> &'static NodeSpec {
        &SEND_SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        pass_on(ctx, PASS_PORT, PASS_PORT)
    }
}

/// The Receive node.
pub struct Receive;

impl Node for Receive {
    fn spec(&self) -> &'static NodeSpec {
        &RECEIVE_SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        pass_on(ctx, PASS_PORT, PASS_PORT)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::sync::Arc;
    use terrane_core::eval::budget::Budget;
    use terrane_core::eval::cache::CacheKey;
    use terrane_core::eval::engine::Engine;
    use terrane_core::eval::request::{CancelToken, EvalOpts};
    use terrane_core::graph::{
        Edge, GraphDoc, GraphError, GraphSnapshot, NodeDoc, NodeId, PortRef,
    };
    use terrane_core::params::ParamValue;
    use terrane_core::project::format::Project;
    use terrane_core::registry::Registry;

    fn registry() -> Arc<Registry> {
        let mut r = Registry::new();
        crate::register(&mut r);
        Arc::new(r)
    }

    fn node(type_id: &str) -> NodeDoc {
        NodeDoc::new(type_id)
    }

    fn link(type_id: &str, channel: &str) -> NodeDoc {
        let mut n = NodeDoc::new(type_id);
        n.params
            .set(CHANNEL_PARAM, ParamValue::Text(channel.to_string()));
        n
    }

    fn wire(g: &mut GraphDoc, from: NodeId, to: NodeId, to_port: &str) {
        g.connect(Edge {
            from: PortRef::new(from, "height"),
            to: PortRef::new(to, to_port),
            slot: 0,
        })
        .unwrap();
    }

    /// Noise -> Blur, directly (`linked = false`) or through Send "terrain" and Receive
    /// "terrain" with a Wire Point after the Receive. The Noise and Blur ids are equal in both.
    fn noise_to_blur(linked: bool) -> (GraphDoc, NodeId) {
        let mut g = GraphDoc::new();
        let noise = g.add_node(node("basic.noise"));
        let blur = g.add_node(node("basic.blur"));
        if linked {
            let send = g.add_node(link(SEND_TYPE, "terrain"));
            let receive = g.add_node(link(RECEIVE_TYPE, "terrain"));
            let dot = g.add_node(node("basic.wire_point"));
            wire(&mut g, noise, send, PASS_PORT);
            wire(&mut g, receive, dot, PASS_PORT);
            wire(&mut g, dot, blur, "height");
        } else {
            wire(&mut g, noise, blur, "height");
        }
        (g, blur)
    }

    fn target_key(g: &GraphDoc, target: NodeId) -> CacheKey {
        let engine = Engine::new(registry(), Budget::new(1 << 28));
        let snap = GraphSnapshot::new(g.clone(), 0);
        let opts = EvalOpts::build(64);
        let region = opts.world.grid_region(64);
        let plan = engine
            .plan(&snap, &PortRef::new(target, "height"), region, &opts)
            .unwrap();
        plan.steps[plan.target].key
    }

    #[test]
    fn a_hidden_link_hashes_like_a_direct_wire() {
        let (direct, blur) = noise_to_blur(false);
        let (linked, blur2) = noise_to_blur(true);
        assert_eq!(blur, blur2);
        assert!(direct.check(&registry()).is_empty());
        assert!(
            linked.check(&registry()).is_empty(),
            "{:?}",
            linked.check(&registry())
        );
        assert_eq!(target_key(&direct, blur), target_key(&linked, blur));
    }

    #[test]
    fn a_hidden_link_evaluates_like_a_direct_wire() {
        let engine = Engine::new(registry(), Budget::new(1 << 28));
        let opts = EvalOpts::build(64);
        let region = opts.world.grid_region(64);
        let eval = |g: &GraphDoc, id: NodeId| {
            let snap = GraphSnapshot::new(g.clone(), 0);
            let d = engine
                .evaluate(
                    &snap,
                    &PortRef::new(id, "height"),
                    region,
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap();
            d.as_field().unwrap().data().to_vec()
        };
        let (direct, blur) = noise_to_blur(false);
        let (linked, _) = noise_to_blur(true);
        assert_eq!(eval(&direct, blur), eval(&linked, blur));
        // the Receive node itself, viewed, gives the Noise
        assert_eq!(eval(&linked, NodeId(3)), eval(&direct, NodeId(0)));
    }

    #[test]
    fn a_loop_through_send_and_receive_is_refused() {
        let (mut g, blur) = noise_to_blur(true);
        let send = NodeId(2);
        // Blur -> a second input of the chain before the Send closes the loop
        let mix = g.add_node(node("basic.field_math"));
        g.disconnect(&Edge {
            from: PortRef::new(NodeId(0), "height"),
            to: PortRef::new(send, PASS_PORT),
            slot: 0,
        });
        wire(&mut g, NodeId(0), mix, "a");
        wire(&mut g, mix, send, PASS_PORT);
        let closing = Edge {
            from: PortRef::new(blur, "height"),
            to: PortRef::new(mix, "b"),
            slot: 0,
        };
        assert_eq!(g.connect(closing), Err(GraphError::Cycle));
    }

    #[test]
    fn the_project_file_keeps_the_links() {
        let (g, blur) = noise_to_blur(true);
        let mut p = Project::new("links");
        p.graph = g.clone();
        let back = Project::from_json_str(&p.to_json_string().unwrap())
            .unwrap()
            .project
            .graph;
        assert_eq!(back, g);
        assert_eq!(target_key(&back, blur), target_key(&g, blur));
    }
}
