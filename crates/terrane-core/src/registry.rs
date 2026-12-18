//! Registry: every node type by `type_id` (plan 2.3).
//!
//! Owner: E0b. Each pack has `pub fn register(r: &mut Registry)` and calls [`Registry::add`] per
//! node. Problems (invalid spec, duplicate `type_id`) are collected, not panicked on;
//! [`Registry::problems`] is checked by the conformance harness and CI.

use crate::node::Node;
use crate::spec::NodeSpec;
use std::collections::BTreeMap;
use std::sync::Arc;

/// All registered node types, ordered by `type_id`.
#[derive(Default, Clone)]
pub struct Registry {
    nodes: BTreeMap<&'static str, Arc<dyn Node>>,
    problems: Vec<String>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a node; an invalid spec or a duplicate `type_id` is recorded in
    /// [`Registry::problems`] and the node is not added.
    pub fn add<N: Node>(&mut self, node: N) {
        if let Err(e) = self.try_add(Arc::new(node)) {
            self.problems.extend(e);
        }
    }

    /// Register a shared node, returning the problems instead of recording them.
    pub fn try_add(&mut self, node: Arc<dyn Node>) -> Result<(), Vec<String>> {
        let spec = node.spec();
        if let Err(e) = spec.validate() {
            return Err(e
                .into_iter()
                .map(|m| format!("{}: {m}", spec.type_id))
                .collect());
        }
        if self.nodes.contains_key(spec.type_id) {
            return Err(vec![format!("{}: duplicate type_id", spec.type_id)]);
        }
        self.nodes.insert(spec.type_id, node);
        Ok(())
    }

    /// The node of a `type_id`.
    pub fn get(&self, type_id: &str) -> Option<&Arc<dyn Node>> {
        self.nodes.get(type_id)
    }

    /// The spec of a `type_id`.
    pub fn spec(&self, type_id: &str) -> Option<&'static NodeSpec> {
        self.nodes.get(type_id).map(|n| n.spec())
    }

    /// All nodes in `type_id` order.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Node>> {
        self.nodes.values()
    }

    /// Nodes with a tag, in `type_id` order (for example the `convert` nodes).
    pub fn by_tag<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Arc<dyn Node>> + 'a {
        self.nodes.values().filter(move |n| n.spec().has_tag(tag))
    }

    /// Nodes of a category, in `type_id` order.
    pub fn by_category<'a>(&'a self, cat: &'a str) -> impl Iterator<Item = &'a Arc<dyn Node>> + 'a {
        self.nodes
            .values()
            .filter(move |n| n.spec().category == cat)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Problems found while registering.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::EvalCtx;
    use crate::data::PortKind;
    use crate::error::NodeError;
    use crate::spec::OutputSpec;

    const OUTS: &[OutputSpec] = &[OutputSpec::new("height", "Height", PortKind::Height)];
    static A: NodeSpec = NodeSpec {
        outputs: OUTS,
        tags: &["convert"],
        ..NodeSpec::new("t.a", "A", "landform")
    };
    static B: NodeSpec = NodeSpec {
        outputs: OUTS,
        ..NodeSpec::new("t.b", "B", "water")
    };
    static BAD: NodeSpec = NodeSpec::new("Bad", "", "x");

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
    fn add_lookup_and_problems() {
        let mut r = Registry::new();
        assert!(r.is_empty());
        r.add(N(&B));
        r.add(N(&A));
        r.add(N(&A));
        r.add(N(&BAD));
        assert_eq!(r.len(), 2);
        assert_eq!(
            r.iter().map(|n| n.spec().type_id).collect::<Vec<_>>(),
            vec!["t.a", "t.b"]
        );
        assert!(r.get("t.a").is_some());
        assert_eq!(r.spec("t.b").map(|s| s.label), Some("B"));
        assert!(r.get("t.c").is_none());
        assert_eq!(r.by_tag("convert").count(), 1);
        assert_eq!(r.by_category("water").count(), 1);
        assert!(r.problems().iter().any(|p| p.contains("duplicate")));
        assert!(r.problems().iter().any(|p| p.starts_with("Bad:")));
        assert!(r.try_add(Arc::new(N(&A))).is_err());
    }
}
