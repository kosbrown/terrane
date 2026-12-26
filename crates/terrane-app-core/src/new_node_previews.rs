//! Card previews of new nodes (workspace layout, spec section 4): a node that the user adds gets
//! the preview of its card at once, in the same undo step as the add.
//!
//! The previews are the document setting [`SETTING`] (node id to mode id, owned by the graph
//! panel). The add step writes the entry of each new node: Hillshade for a height output, Grey
//! for other outputs. Nodes whose main output is paths or points get no entry: they have no
//! picture. Old documents keep their look, because only new nodes get an entry.
//!
//! A preview adds background work, so at more than [`LIMIT`] nodes new nodes start without a
//! preview, and the graph shows [`LIMIT_NOTICE`] in the status bar until the next edit.
//!
//! Pasted and duplicated nodes are copies, not new nodes: they get no entry.

use serde_json::{Map, Value};
use terrane_core::data::PortKind;
use terrane_core::graph::{GraphOp, NodeId};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;

use crate::edits::{Edit, Transaction};

/// The document setting of the card previews (`graph.card_previews`).
pub const SETTING: &str = "graph.card_previews";
/// Above this number of nodes, new nodes start without a card preview.
pub const LIMIT: usize = 40;
/// The status bar notice after an add above [`LIMIT`] nodes.
pub const LIMIT_NOTICE: &str =
    "New nodes have no card preview, because the graph has more than 40 nodes.";

/// What [`add_previews`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    /// The transaction adds no new node with a picture.
    Nothing,
    /// The previews of this many new nodes are on.
    On(usize),
    /// The graph would have more than [`LIMIT`] nodes: the previews stay off.
    Limited,
}

/// The preview mode id a new card starts in: `hillshade` for a height output, `grey` for other
/// outputs; `None` for paths and points (no picture), for a node without outputs, and for a
/// Convert node (tag `convert`: the graph puts it in a wire by itself, and it stays small).
pub fn start_mode(spec: &NodeSpec) -> Option<&'static str> {
    if spec.tags.contains(&"convert") {
        return None;
    }
    let port = spec
        .primary
        .map(|(_, o)| o)
        .or_else(|| spec.outputs.first().map(|o| o.id))?;
    match spec.output(port)?.kind {
        PortKind::Height => Some("hillshade"),
        PortKind::Path | PortKind::Points => None,
        _ => Some("grey"),
    }
}

/// The nodes that `tx` adds and that are not in the document yet, with their type ids.
fn new_nodes<'a>(project: &Project, tx: &'a Transaction) -> Vec<(NodeId, &'a str)> {
    let mut out = Vec::new();
    let mut push = |id: NodeId, type_id: &'a str| {
        if !project.graph.nodes.contains_key(&id) && !out.iter().any(|(o, _)| *o == id) {
            out.push((id, type_id));
        }
    };
    for e in &tx.edits {
        match e {
            Edit::AddNode { id, node } => push(*id, &node.type_id),
            Edit::Graph(patch) => {
                for op in &patch.ops {
                    if let GraphOp::AddNode { id, node } = op {
                        push(*id, &node.type_id);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Turn on the card preview of each new node of `tx`: append the setting edit to `tx`, so the
/// add and the preview are one undo step. A transaction that sets the previews itself is left
/// as it is.
pub fn add_previews(project: &Project, reg: &Registry, tx: &mut Transaction) -> Added {
    let sets_previews = tx
        .edits
        .iter()
        .any(|e| matches!(e, Edit::SetSetting { key, .. } if key == SETTING));
    let added = new_nodes(project, tx);
    if added.is_empty() || sets_previews {
        return Added::Nothing;
    }
    let modes: Vec<(NodeId, &str)> = added
        .iter()
        .filter_map(|(id, t)| Some((*id, start_mode(reg.spec(t)?)?)))
        .collect();
    if modes.is_empty() {
        return Added::Nothing;
    }
    if project.graph.nodes.len() + added.len() > LIMIT {
        return Added::Limited;
    }
    let mut map: Map<String, Value> = match project.settings.get(SETTING) {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    for (id, mode) in &modes {
        map.insert(id.0.to_string(), Value::String((*mode).to_string()));
    }
    tx.push(Edit::SetSetting {
        key: SETTING.to_string(),
        value: Some(Value::Object(map)),
    });
    Added::On(modes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use terrane_core::graph::{GraphPatch, NodeDoc};
    use terrane_core::spec::OutputSpec;

    static HEIGHT: NodeSpec = NodeSpec {
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.height", "Height node", "landform")
    };
    static MASK: NodeSpec = NodeSpec {
        outputs: &[
            OutputSpec::new("mask", "Mask", PortKind::Mask),
            OutputSpec::new("height", "Height", PortKind::Height),
        ],
        ..NodeSpec::new("t.mask", "Mask node", "mask")
    };
    static PATHS: NodeSpec = NodeSpec {
        outputs: &[OutputSpec::new("paths", "Paths", PortKind::Path)],
        ..NodeSpec::new("t.paths", "Path node", "route")
    };

    struct T(&'static NodeSpec);
    impl terrane_core::node::Node for T {
        fn spec(&self) -> &'static NodeSpec {
            self.0
        }
        fn eval(
            &self,
            _: &mut terrane_core::ctx::EvalCtx,
        ) -> Result<(), terrane_core::error::NodeError> {
            Ok(())
        }
    }

    fn registry() -> Registry {
        let mut r = Registry::new();
        for s in [&HEIGHT, &MASK, &PATHS] {
            r.add(T(s));
        }
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        r
    }

    fn add(id: u64, t: &str) -> Edit {
        Edit::AddNode {
            id: NodeId(id),
            node: NodeDoc::new(t),
        }
    }

    #[test]
    fn a_new_node_gets_its_preview_in_the_same_step() {
        let reg = registry();
        let p = Project::new("P");
        let mut tx = Transaction::new("Add").with(add(0, "t.height"));
        assert_eq!(add_previews(&p, &reg, &mut tx), Added::On(1));
        let Some(Edit::SetSetting { key, value }) = tx.edits.last() else {
            panic!("a setting edit at the end");
        };
        assert_eq!(key, SETTING);
        assert_eq!(value, &Some(json!({"0": "hillshade"})));
    }

    #[test]
    fn the_start_mode_follows_the_main_output() {
        assert_eq!(start_mode(&HEIGHT), Some("hillshade"));
        assert_eq!(start_mode(&MASK), Some("grey"));
        assert_eq!(start_mode(&PATHS), None, "paths have no picture");
        static CONVERT: NodeSpec = NodeSpec {
            tags: &["convert"],
            outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
            ..NodeSpec::new("t.convert", "Convert", "basic")
        };
        assert_eq!(start_mode(&CONVERT), None, "a Convert node stays small");
    }

    #[test]
    fn existing_entries_stay_and_copies_and_old_nodes_get_none() {
        let reg = registry();
        let mut p = Project::new("P");
        let old = p.graph.add_node(NodeDoc::new("t.height"));
        p.settings.insert(SETTING.into(), json!({"0": "grey"}));
        // a patch with a new mask node and the old node again (a replace keeps the id)
        let mut tx = Transaction::new("Add").with(Edit::Graph(GraphPatch {
            ops: vec![
                GraphOp::AddNode {
                    id: NodeId(7),
                    node: NodeDoc::new("t.mask"),
                },
                GraphOp::AddNode {
                    id: old,
                    node: NodeDoc::new("t.height"),
                },
            ],
        }));
        assert_eq!(add_previews(&p, &reg, &mut tx), Added::On(1));
        assert!(matches!(
            tx.edits.last(),
            Some(Edit::SetSetting { value: Some(v), .. }) if v == &json!({"0": "grey", "7": "grey"})
        ));
        // no new node, a path node, or a transaction that sets the previews itself: nothing
        let mut moved = Transaction::new("Move").with(Edit::MoveNodes(vec![(old, [1.0, 2.0])]));
        assert_eq!(add_previews(&p, &reg, &mut moved), Added::Nothing);
        let mut path = Transaction::new("Add").with(add(9, "t.paths"));
        assert_eq!(add_previews(&p, &reg, &mut path), Added::Nothing);
        assert_eq!(path.edits.len(), 1);
        let mut own = Transaction::new("Add")
            .with(add(9, "t.height"))
            .with(Edit::SetSetting {
                key: SETTING.into(),
                value: None,
            });
        assert_eq!(add_previews(&p, &reg, &mut own), Added::Nothing);
    }

    #[test]
    fn above_forty_nodes_new_nodes_start_without_a_preview() {
        let reg = registry();
        let mut p = Project::new("P");
        for _ in 0..LIMIT - 1 {
            p.graph.add_node(NodeDoc::new("t.height"));
        }
        let mut forty = Transaction::new("Add").with(add(100, "t.height"));
        assert_eq!(add_previews(&p, &reg, &mut forty), Added::On(1));
        p.graph.add_node(NodeDoc::new("t.height"));
        let mut more = Transaction::new("Add").with(add(100, "t.height"));
        assert_eq!(add_previews(&p, &reg, &mut more), Added::Limited);
        assert_eq!(more.edits.len(), 1, "no setting edit");
    }
}
