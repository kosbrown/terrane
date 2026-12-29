//! Edit enum and transactions (plan 2.8, section 4). Owner: A1.
//!
//! Every change of the document is an [`Edit`]. [`Edit::apply`] changes a [`Document`] and
//! returns the inverse edit, so undo is "apply the inverses in reverse order". Edits are grouped
//! in a [`Transaction`], which applies atomically: if one edit fails, the ones before it are
//! undone and the document is left as it was. The undo stack (`state::history`) stores
//! transactions; one transaction is one undo step.
//!
//! The enum lists every document edit of plan section 4 from the start. Variants whose data model
//! has not landed (graph frames) answer [`EditError::NotAvailable`]. Panels add their own edits
//! with [`Edit::Custom`] and a type that implements [`CustomEdit`].
//!
//! Counters are not part of what an undo restores: `GraphDoc::next_id` only grows (ids are never
//! reused) and a resource revision goes up on every change of content, also on undo (the engine
//! bridge maps content to cache revisions, so an undo still finds cached results).

use std::any::Any;
use std::fmt;

use serde_json::Value;
use terrane_color::Palette;
use terrane_core::data::{Resource, ResourceId};
use terrane_core::graph::{Edge, GraphError, GraphPatch, NodeDoc, NodeId};
use terrane_core::params::ParamValue;
use terrane_core::world::WorldInfo;
use thiserror::Error;

use crate::state::document::Document;

/// Smallest and largest per-node resolution override (plan 2.4).
pub const OVERRIDE_RES_RANGE: (u32, u32) = terrane_core::eval::request::OVERRIDE_RES_RANGE;

/// Why an edit could not be applied. The document is unchanged after an error.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum EditError {
    /// The edit exists in the enum but its feature has not landed yet.
    #[error("{0}: Not available yet.")]
    NotAvailable(&'static str),
    /// A graph rule refused it (missing node, a loop, an occupied input ...).
    #[error("{0}")]
    Graph(#[from] GraphError),
    #[error("no node {0:?}")]
    NoNode(NodeId),
    #[error("no resource {0:?}")]
    NoResource(ResourceId),
    #[error("no palette `{0}`")]
    NoPalette(String),
    #[error("resolution {0} is outside 256 ... 8192")]
    BadResolution(u32),
    /// Any other refusal, with a message for the user.
    #[error("{0}")]
    Refused(String),
}

/// An edit a panel defines (plan 2.8: `Edit::Custom(Box<dyn CustomEdit>)`).
pub trait CustomEdit: fmt::Debug + Send + Sync {
    /// Short name for messages and the undo menu ("Move knot").
    fn label(&self) -> String;
    /// Apply to the document; returns the inverse.
    fn apply(&self, doc: &mut Document) -> Result<Box<dyn CustomEdit>, EditError>;
    /// A copy in a box (edits are cloned for redo).
    fn box_clone(&self) -> Box<dyn CustomEdit>;
    /// Coalescing key: two edits with the same key write the same state, so during a drag only
    /// the latest is kept (see [`Edit::slot_key`]). `None`: never merged.
    fn slot_key(&self) -> Option<String> {
        None
    }
    /// For downcasts by the panel that made it.
    fn as_any(&self) -> &dyn Any;
}

impl Clone for Box<dyn CustomEdit> {
    fn clone(&self) -> Self {
        self.box_clone()
    }
}

/// One frame of the graph canvas (plan 4 "frames"). The frame data model is A3's; the edits
/// exist so the enum is complete.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FrameDoc {
    pub id: u64,
    pub title: String,
    pub rect: [f32; 4],
    pub nodes: Vec<NodeId>,
}

/// Every change of the document (plan section 4).
#[derive(Clone, Debug)]
pub enum Edit {
    /// Add a node under a given id (`GraphDoc::next_id` gives a fresh one).
    AddNode {
        id: NodeId,
        node: NodeDoc,
    },
    /// Remove a node and its wires (the inverse restores both).
    RemoveNode {
        id: NodeId,
    },
    /// Connect an output to an input slot (a loop is refused: "This would create a loop").
    Connect(Edge),
    Disconnect(Edge),
    /// Set (`Some`) or remove (`None`, back to the default) one parameter.
    SetParam {
        node: NodeId,
        param: String,
        value: Option<ParamValue>,
    },
    SetBypass {
        node: NodeId,
        bypass: bool,
    },
    /// Move nodes on the canvas to absolute positions.
    MoveNodes(Vec<(NodeId, [f32; 2])>),
    /// The user's name for a node (`None` shows the type label).
    SetLabel {
        node: NodeId,
        label: Option<String>,
    },
    /// The user's short note on a node (HL13); `None` or blank text removes it.
    SetNote {
        node: NodeId,
        note: Option<String>,
    },
    /// Per-node resolution override (256 ... 8192), `None` = inherit.
    SetOverrideRes {
        node: NodeId,
        res: Option<u32>,
    },
    /// A list of graph operations, applied atomically (`ActionResult::GraphEdits`, paste,
    /// Convert insertion, auto-bridge).
    Graph(GraphPatch),
    /// World rectangle, height range, sea level and seed.
    SetWorld(WorldInfo),
    /// The document name.
    Rename(String),
    /// A document setting (build profiles, camera, view, reference overlay ...): `None` removes it.
    SetSetting {
        key: String,
        value: Option<Value>,
    },
    /// Set (`Some`) or remove (`None`) a resource: paint strokes, imported files
    /// (`ActionResult::ResourceEdit`).
    SetResource {
        id: ResourceId,
        value: Option<(String, Resource)>,
    },
    /// Add or replace a user palette (`ActionResult::Palette`).
    PutPalette(Palette),
    /// Remove a user palette by id.
    RemovePalette(String),
    /// Graph frames (A3): not available until the frame model lands.
    AddFrame(FrameDoc),
    RemoveFrame {
        id: u64,
    },
    SetFrame(FrameDoc),
    /// An edit defined by a panel.
    Custom(Box<dyn CustomEdit>),
}

impl Edit {
    /// Short text for the undo menu ("Undo Set parameter").
    pub fn label(&self) -> String {
        match self {
            Edit::AddNode { .. } => "Add node".into(),
            Edit::RemoveNode { .. } => "Delete node".into(),
            Edit::Connect(_) => "Connect".into(),
            Edit::Disconnect(_) => "Disconnect".into(),
            Edit::SetParam { .. } => "Set parameter".into(),
            Edit::SetBypass { .. } => "Bypass".into(),
            Edit::MoveNodes(_) => "Move nodes".into(),
            Edit::SetLabel { .. } => "Rename node".into(),
            Edit::SetNote { .. } => "Edit note".into(),
            Edit::SetOverrideRes { .. } => "Set resolution".into(),
            Edit::Graph(_) => "Edit graph".into(),
            Edit::SetWorld(_) => "Set world".into(),
            Edit::Rename(_) => "Rename document".into(),
            Edit::SetSetting { .. } => "Change setting".into(),
            Edit::SetResource { .. } => "Edit resource".into(),
            Edit::PutPalette(_) => "Add palette".into(),
            Edit::RemovePalette(_) => "Delete palette".into(),
            Edit::AddFrame(_) => "Add frame".into(),
            Edit::RemoveFrame { .. } => "Delete frame".into(),
            Edit::SetFrame(_) => "Edit frame".into(),
            Edit::Custom(c) => c.label(),
        }
    }

    /// The state slot this edit overwrites, if it overwrites one completely: a later edit with
    /// the same key makes this one redundant. During a drag the history keeps only the latest
    /// edit per key (one drag is one undo step with two edits, not hundreds).
    pub fn slot_key(&self) -> Option<String> {
        match self {
            Edit::SetParam { node, param, .. } => Some(format!("param/{}/{param}", node.0)),
            Edit::SetBypass { node, .. } => Some(format!("bypass/{}", node.0)),
            Edit::MoveNodes(m) => {
                let ids: Vec<String> = m.iter().map(|(n, _)| n.0.to_string()).collect();
                Some(format!("move/{}", ids.join(",")))
            }
            Edit::SetLabel { node, .. } => Some(format!("label/{}", node.0)),
            Edit::SetNote { node, .. } => Some(format!("note/{}", node.0)),
            Edit::SetOverrideRes { node, .. } => Some(format!("res/{}", node.0)),
            Edit::SetWorld(_) => Some("world".into()),
            Edit::Rename(_) => Some("name".into()),
            Edit::SetSetting { key, .. } => Some(format!("setting/{key}")),
            Edit::SetResource { id, .. } => Some(format!("resource/{}", id.0)),
            Edit::Custom(c) => c.slot_key().map(|k| format!("custom/{k}")),
            _ => None,
        }
    }

    /// True if the edit changes the graph or anything a preview depends on (world, resources).
    pub fn affects_preview(&self) -> bool {
        !matches!(
            self,
            Edit::MoveNodes(_)
                | Edit::SetLabel { .. }
                | Edit::SetNote { .. }
                | Edit::Rename(_)
                | Edit::PutPalette(_)
                | Edit::RemovePalette(_)
                | Edit::AddFrame(_)
                | Edit::RemoveFrame { .. }
                | Edit::SetFrame(_)
                | Edit::SetSetting { .. }
        )
    }

    /// Apply to `doc`; returns the inverse edit. On error `doc` is unchanged.
    pub fn apply(&self, doc: &mut Document) -> Result<Edit, EditError> {
        let p = &mut doc.project;
        let inv = match self {
            Edit::AddNode { id, node } => {
                p.graph.insert_node(*id, node.clone())?;
                Edit::Graph(GraphPatch {
                    ops: vec![terrane_core::graph::GraphOp::RemoveNode { id: *id }],
                })
            }
            Edit::RemoveNode { id } => {
                let patch = GraphPatch {
                    ops: vec![terrane_core::graph::GraphOp::RemoveNode { id: *id }],
                };
                Edit::Graph(patch.apply(&mut p.graph)?)
            }
            Edit::Connect(e) => {
                p.graph.connect(e.clone())?;
                Edit::Disconnect(e.clone())
            }
            Edit::Disconnect(e) => {
                if !p.graph.disconnect(e) {
                    return Err(GraphError::NoEdge.into());
                }
                Edit::Connect(e.clone())
            }
            Edit::SetParam { node, param, value } => {
                if !p.graph.nodes.contains_key(node) {
                    return Err(EditError::NoNode(*node));
                }
                // a new channel of a Send or Receive node must not close a hidden loop (HL14)
                let old = p.graph.set_param(*node, param, value.clone())?;
                Edit::SetParam {
                    node: *node,
                    param: param.clone(),
                    value: old,
                }
            }
            Edit::SetBypass { node, bypass } => {
                let n = p
                    .graph
                    .nodes
                    .get_mut(node)
                    .ok_or(EditError::NoNode(*node))?;
                let old = std::mem::replace(&mut n.bypass, *bypass);
                Edit::SetBypass {
                    node: *node,
                    bypass: old,
                }
            }
            Edit::MoveNodes(moves) => {
                if let Some((missing, _)) =
                    moves.iter().find(|(n, _)| !p.graph.nodes.contains_key(n))
                {
                    return Err(EditError::NoNode(*missing));
                }
                let mut old = Vec::with_capacity(moves.len());
                for (id, pos) in moves {
                    if let Some(n) = p.graph.nodes.get_mut(id) {
                        old.push((*id, std::mem::replace(&mut n.pos, *pos)));
                    }
                }
                Edit::MoveNodes(old)
            }
            Edit::SetLabel { node, label } => {
                let n = p
                    .graph
                    .nodes
                    .get_mut(node)
                    .ok_or(EditError::NoNode(*node))?;
                let old = std::mem::replace(&mut n.label, label.clone());
                Edit::SetLabel {
                    node: *node,
                    label: old,
                }
            }
            Edit::SetNote { node, note } => {
                let n = p
                    .graph
                    .nodes
                    .get_mut(node)
                    .ok_or(EditError::NoNode(*node))?;
                let old = std::mem::replace(&mut n.note, clean_note(note.as_deref())?);
                Edit::SetNote {
                    node: *node,
                    note: old,
                }
            }
            Edit::SetOverrideRes { node, res } => {
                if let Some(r) = res
                    && !(OVERRIDE_RES_RANGE.0..=OVERRIDE_RES_RANGE.1).contains(r)
                {
                    return Err(EditError::BadResolution(*r));
                }
                let n = p
                    .graph
                    .nodes
                    .get_mut(node)
                    .ok_or(EditError::NoNode(*node))?;
                let old = std::mem::replace(&mut n.override_res, *res);
                Edit::SetOverrideRes {
                    node: *node,
                    res: old,
                }
            }
            Edit::Graph(patch) => Edit::Graph(patch.apply(&mut p.graph)?),
            Edit::SetWorld(w) => {
                // A file with a world past the limits does not open again.
                w.validate().map_err(EditError::Refused)?;
                Edit::SetWorld(std::mem::replace(&mut p.world, w.clone()))
            }
            Edit::Rename(name) => {
                if name.trim().is_empty() {
                    return Err(EditError::Refused("A document needs a name.".into()));
                }
                Edit::Rename(std::mem::replace(&mut p.name, name.clone()))
            }
            Edit::SetSetting { key, value } => {
                let old = match value {
                    Some(v) => p.settings.insert(key.clone(), v.clone()),
                    None => p.settings.remove(key),
                };
                Edit::SetSetting {
                    key: key.clone(),
                    value: old,
                }
            }
            Edit::SetResource { id, value } => {
                let old = p.resources.get(*id).map(|r| {
                    let name = p
                        .resources
                        .meta(*id)
                        .map(|m| m.name.clone())
                        .unwrap_or_default();
                    (name, (*r).clone())
                });
                match value {
                    Some((name, r)) => {
                        if p.resources.contains(*id) {
                            p.resources
                                .set(*id, r.clone())
                                .map_err(|e| EditError::Refused(e.to_string()))?;
                            p.resources
                                .rename(*id, name)
                                .map_err(|e| EditError::Refused(e.to_string()))?;
                        } else {
                            p.resources
                                .insert_with_id(*id, name, r.clone())
                                .map_err(|e| EditError::Refused(e.to_string()))?;
                        }
                    }
                    None => {
                        if p.resources.remove(*id).is_none() {
                            return Err(EditError::NoResource(*id));
                        }
                    }
                }
                Edit::SetResource {
                    id: *id,
                    value: old,
                }
            }
            Edit::PutPalette(pal) => {
                let old = doc.palettes.get(&pal.id).cloned();
                doc.palettes
                    .upsert(pal.clone())
                    .map_err(|e| EditError::Refused(e.to_string()))?;
                match old {
                    Some(o) => Edit::PutPalette(o),
                    None => Edit::RemovePalette(pal.id.clone()),
                }
            }
            Edit::RemovePalette(id) => {
                let old = doc
                    .palettes
                    .remove(id)
                    .ok_or_else(|| EditError::NoPalette(id.clone()))?;
                Edit::PutPalette(old)
            }
            Edit::AddFrame(_) | Edit::RemoveFrame { .. } | Edit::SetFrame(_) => {
                return Err(EditError::NotAvailable("Frames"));
            }
            Edit::Custom(c) => Edit::Custom(c.apply(doc)?),
        };
        doc.touch();
        Ok(inv)
    }
}

/// Longest node note, in characters (HL13: a note is a short reminder, one line on the card).
pub const NOTE_MAX_CHARS: usize = 200;

/// The note as stored: trimmed, `None` when blank; refused when longer than [`NOTE_MAX_CHARS`].
fn clean_note(note: Option<&str>) -> Result<Option<String>, EditError> {
    let Some(text) = note.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > NOTE_MAX_CHARS {
        return Err(EditError::Refused(format!(
            "A note can have at most {NOTE_MAX_CHARS} characters."
        )));
    }
    Ok(Some(text.to_string()))
}

/// A group of edits that is one undo step.
#[derive(Clone, Debug, Default)]
pub struct Transaction {
    /// Shown in the Edit menu ("Undo Move nodes").
    pub label: String,
    pub edits: Vec<Edit>,
    /// Transactions with the same key that follow each other without [`crate::state::history::History::seal`]
    /// in between merge into one undo step (a drag: `"drag/<widget id>"`).
    pub coalesce: Option<String>,
}

impl Transaction {
    /// A transaction with a label and no edits.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            edits: Vec::new(),
            coalesce: None,
        }
    }

    /// One edit, labelled by the edit.
    pub fn single(edit: Edit) -> Self {
        Self {
            label: edit.label(),
            edits: vec![edit],
            coalesce: None,
        }
    }

    /// Add an edit.
    pub fn with(mut self, edit: Edit) -> Self {
        self.edits.push(edit);
        self
    }

    /// Add an edit in place.
    pub fn push(&mut self, edit: Edit) {
        self.edits.push(edit);
    }

    /// Mark as part of a drag (or another gesture) with this key.
    pub fn coalescing(mut self, key: impl Into<String>) -> Self {
        self.coalesce = Some(key.into());
        self
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// True if any edit changes what the preview shows.
    pub fn affects_preview(&self) -> bool {
        self.edits.iter().any(Edit::affects_preview)
    }

    /// Apply every edit in order; returns the inverse edits in the order they must be applied.
    /// Atomic: on error the edits already applied are undone and the error is returned.
    pub fn apply(&self, doc: &mut Document) -> Result<Vec<Edit>, EditError> {
        apply_all(&self.edits, doc)
    }
}

/// Apply `edits` in order, atomically; returns the inverses in application order.
pub fn apply_all(edits: &[Edit], doc: &mut Document) -> Result<Vec<Edit>, EditError> {
    let mut inv: Vec<Edit> = Vec::with_capacity(edits.len());
    for e in edits {
        match e.apply(doc) {
            Ok(i) => inv.push(i),
            Err(err) => {
                for u in inv.iter().rev() {
                    let _ = u.apply(doc);
                }
                return Err(err);
            }
        }
    }
    inv.reverse();
    Ok(inv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::{GraphOp, PortRef};

    fn doc_with_two() -> (Document, NodeId, NodeId) {
        let mut d = Document::new("T");
        let a = d.project.graph.add_node(NodeDoc::new("x.a"));
        let b = d.project.graph.add_node(NodeDoc::new("x.b"));
        (d, a, b)
    }

    fn edge(a: NodeId, b: NodeId) -> Edge {
        Edge {
            from: PortRef::new(a, "out"),
            to: PortRef::new(b, "in"),
            slot: 0,
        }
    }

    #[test]
    fn every_implemented_edit_round_trips() {
        let (mut d, a, b) = doc_with_two();
        let before = d.fingerprint();
        let edits = vec![
            Edit::AddNode {
                id: NodeId(10),
                node: NodeDoc::new("x.c"),
            },
            Edit::Connect(edge(a, b)),
            Edit::SetParam {
                node: a,
                param: "v".into(),
                value: Some(ParamValue::Float(2.0)),
            },
            Edit::SetBypass {
                node: b,
                bypass: true,
            },
            Edit::MoveNodes(vec![(a, [5.0, 6.0])]),
            Edit::SetLabel {
                node: a,
                label: Some("Hill".into()),
            },
            Edit::SetNote {
                node: a,
                note: Some("Check the ridge".into()),
            },
            Edit::SetOverrideRes {
                node: b,
                res: Some(512),
            },
            Edit::SetWorld(WorldInfo {
                seed: 9,
                ..WorldInfo::default()
            }),
            Edit::Rename("Other".into()),
            Edit::SetSetting {
                key: "view.camera".into(),
                value: Some(serde_json::json!({"az": 45})),
            },
            Edit::SetResource {
                id: ResourceId(3),
                value: Some(("notes".into(), Resource::Text("hello".into()))),
            },
            Edit::PutPalette(Palette::new(
                "user.p",
                "P",
                terrane_color::Gradient::two(
                    terrane_color::Rgba::from_srgb8([0, 0, 0, 255]),
                    terrane_color::Rgba::from_srgb8([255, 255, 255, 255]),
                ),
            )),
            Edit::Graph(GraphPatch {
                ops: vec![GraphOp::SetBypass {
                    node: a,
                    bypass: true,
                }],
            }),
            Edit::RemoveNode { id: b },
        ];
        let inv = apply_all(&edits, &mut d).expect("apply");
        assert_ne!(d.fingerprint(), before);
        apply_all(&inv, &mut d).expect("undo");
        assert_eq!(d.fingerprint(), before);
    }

    #[test]
    fn a_failed_transaction_leaves_the_document_unchanged() {
        let (mut d, a, b) = doc_with_two();
        let before = d.fingerprint();
        let t = Transaction::new("x")
            .with(Edit::Connect(edge(a, b)))
            .with(Edit::Connect(edge(b, a)));
        let err = t.apply(&mut d).expect_err("loop");
        assert_eq!(err.to_string(), "This would create a loop");
        assert_eq!(d.fingerprint(), before);
    }

    #[test]
    fn frames_are_not_available_and_bad_values_are_refused() {
        let (mut d, a, _) = doc_with_two();
        let f = FrameDoc {
            id: 1,
            title: "F".into(),
            rect: [0.0; 4],
            nodes: vec![],
        };
        assert_eq!(
            Edit::AddFrame(f)
                .apply(&mut d)
                .expect_err("frames")
                .to_string(),
            "Frames: Not available yet."
        );
        assert!(matches!(
            Edit::SetOverrideRes {
                node: a,
                res: Some(100)
            }
            .apply(&mut d),
            Err(EditError::BadResolution(100))
        ));
        assert!(matches!(
            Edit::SetBypass {
                node: NodeId(99),
                bypass: true
            }
            .apply(&mut d),
            Err(EditError::NoNode(_))
        ));
        assert!(Edit::Rename(" ".into()).apply(&mut d).is_err());
        assert!(Edit::RemovePalette("none".into()).apply(&mut d).is_err());
    }

    #[test]
    fn slot_keys_and_preview_flags() {
        let a = NodeId(1);
        let s = Edit::SetParam {
            node: a,
            param: "v".into(),
            value: None,
        };
        assert_eq!(s.slot_key().as_deref(), Some("param/1/v"));
        assert!(s.affects_preview());
        assert!(!Edit::MoveNodes(vec![(a, [0.0; 2])]).affects_preview());
        assert_eq!(Edit::Connect(edge(a, NodeId(2))).slot_key(), None);
        assert_eq!(Edit::Rename("x".into()).label(), "Rename document");
        let t = Transaction::single(s).coalescing("drag/1");
        assert_eq!(t.label, "Set parameter");
        assert!(t.affects_preview() && !t.is_empty());
    }

    #[test]
    fn notes_are_trimmed_blank_removes_and_long_is_refused() {
        let (mut d, a, _) = doc_with_two();
        let set = |note: &str| Edit::SetNote {
            node: a,
            note: Some(note.into()),
        };
        let inv = set("  low ridge ").apply(&mut d).expect("note");
        assert_eq!(d.project.graph.nodes[&a].note.as_deref(), Some("low ridge"));
        assert!(matches!(inv, Edit::SetNote { note: None, .. }));
        set("   ").apply(&mut d).expect("blank");
        assert_eq!(d.project.graph.nodes[&a].note, None);
        let long = "x".repeat(NOTE_MAX_CHARS + 1);
        let err = set(&long).apply(&mut d).expect_err("too long");
        assert!(err.to_string().contains("200 characters"));
        assert!(!set("x").affects_preview());
        assert_eq!(set("x").slot_key(), Some(format!("note/{}", a.0)));
        assert_eq!(set("x").label(), "Edit note");
    }

    #[derive(Clone, Debug)]
    struct Toggle(String);
    impl CustomEdit for Toggle {
        fn label(&self) -> String {
            "Toggle".into()
        }
        fn apply(&self, doc: &mut Document) -> Result<Box<dyn CustomEdit>, EditError> {
            let old = doc.project.settings.remove(&self.0);
            if old.is_none() {
                doc.project
                    .settings
                    .insert(self.0.clone(), Value::Bool(true));
            }
            Ok(Box::new(self.clone()))
        }
        fn box_clone(&self) -> Box<dyn CustomEdit> {
            Box::new(self.clone())
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    #[test]
    fn custom_edits_apply_and_undo() {
        let (mut d, _, _) = doc_with_two();
        let before = d.fingerprint();
        let e = Edit::Custom(Box::new(Toggle("k".into())));
        let inv = e.apply(&mut d).expect("custom");
        assert!(d.project.settings.contains_key("k"));
        assert_eq!(e.clone().label(), "Toggle");
        inv.apply(&mut d).expect("undo");
        assert_eq!(d.fingerprint(), before);
        if let Edit::Custom(c) = &e {
            assert!(c.as_any().downcast_ref::<Toggle>().is_some());
            assert_eq!(c.slot_key(), None);
        }
    }
}
