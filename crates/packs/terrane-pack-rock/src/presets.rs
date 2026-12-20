//! Rock presets (plan 3.7): parameter sets for Rock Layers and Rock Joints of the surface pack,
//! addressed by `type_id` string (no crate dependency: packs never depend on each other).
//!
//! A preset is a short chain of stages; each stage names a node type, a label and its
//! parameter values as JSON in the project format (`{"id": {"t": "Float", "v": 30.0}, ...}`).
//! Values not listed keep the node's defaults. [`RockPreset::patch`] gives the chain as a
//! [`GraphPatch`] (nodes with local ids `0..n`, the `height` output of each stage wired into the
//! `height` input of the next), which `GraphPatch::with_fresh_ids` places into a document.
//!
//! Approved names (docs/names.md): Sandstone-like, Limestone-like, Layered rock.

use terrane_core::error::NodeError;
use terrane_core::graph::{Edge, GraphDoc, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef};
use terrane_core::params::Params;

/// Type id of Rock Layers (surface pack).
pub const ROCK_LAYERS: &str = "surface.rock_layers";
/// Type id of Rock Joints (surface pack).
pub const ROCK_JOINTS: &str = "surface.rock_joints";

/// One stage of a preset: a node type and its parameter values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetStage {
    pub type_id: &'static str,
    pub label: &'static str,
    /// Parameter values as JSON in the project format.
    pub params: &'static str,
}

impl PresetStage {
    /// The parameter values (unchecked: the node's specs normalise them).
    pub fn params(&self) -> Result<Params, NodeError> {
        Params::from_json(self.params)
    }
}

/// A rock preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RockPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub stages: &'static [PresetStage],
}

impl RockPreset {
    /// The preset as a graph patch: one node per stage (local ids `0..n`, labelled), each
    /// stage's `height` output wired into the next stage's `height` input.
    pub fn patch(&self) -> Result<GraphPatch, NodeError> {
        self.patch_from(0)
    }

    /// [`RockPreset::patch`] with the node ids `doc.next_id ..`, ready to apply to `doc` (use
    /// this rather than `GraphPatch::with_fresh_ids`, which keeps a local id that is free in
    /// the document and can then give two nodes the same id).
    pub fn patch_for(&self, doc: &GraphDoc) -> Result<GraphPatch, NodeError> {
        self.patch_from(doc.next_id)
    }

    fn patch_from(&self, base: u64) -> Result<GraphPatch, NodeError> {
        let mut ops = Vec::new();
        for (k, s) in self.stages.iter().enumerate() {
            let mut n = NodeDoc::new(s.type_id);
            n.params = s.params()?;
            n.label = Some(s.label.to_string());
            n.pos = [240.0 * k as f32, 0.0];
            ops.push(GraphOp::AddNode {
                id: NodeId(base + k as u64),
                node: n,
            });
        }
        for k in 1..self.stages.len() as u64 {
            ops.push(GraphOp::Connect(Edge {
                from: PortRef::new(NodeId(base + k - 1), "height"),
                to: PortRef::new(NodeId(base + k), "height"),
                slot: 0,
            }));
        }
        Ok(GraphPatch { ops })
    }

    /// The parameter values of the stage of type `type_id`, if the preset has one.
    pub fn params_for(&self, type_id: &str) -> Option<Result<Params, NodeError>> {
        self.stages
            .iter()
            .find(|s| s.type_id == type_id)
            .map(PresetStage::params)
    }
}

/// The three rock presets.
pub static PRESETS: &[RockPreset] = &[
    RockPreset {
        id: "sandstone_like",
        label: "Sandstone-like",
        help: "Thick, slightly uneven beds with wide, deep vertical joints that cut the rock into large blocks.",
        stages: &[
            PresetStage {
                type_id: ROCK_LAYERS,
                label: "Sandstone Layers",
                params: r#"{"thickness":{"t":"Float","v":25.0},"variation":{"t":"Float","v":0.6},"hard_ratio":{"t":"Float","v":0.6},"riser":{"t":"Float","v":0.55},"tilt":{"t":"Float","v":2.0},"fold_amount":{"t":"Float","v":10.0},"distortion":{"t":"Float","v":8.0}}"#,
            },
            PresetStage {
                type_id: ROCK_JOINTS,
                label: "Sandstone Joints",
                params: r#"{"sets":{"t":"Int","v":2},"set_angle":{"t":"Float","v":85.0},"spacing":{"t":"Float","v":80.0},"stretch":{"t":"Float","v":2.0},"jitter":{"t":"Float","v":0.6},"crack_width":{"t":"Float","v":4.0},"crack_depth":{"t":"Float","v":8.0},"block_offset":{"t":"Float","v":2.0},"block_tilt":{"t":"Float","v":2.0}}"#,
            },
        ],
    },
    RockPreset {
        id: "limestone_like",
        label: "Limestone-like",
        help: "Thin, even, mostly hard beds with sharp steps, and close joints at right angles that form narrow cracks.",
        stages: &[
            PresetStage {
                type_id: ROCK_LAYERS,
                label: "Limestone Layers",
                params: r#"{"thickness":{"t":"Float","v":8.0},"variation":{"t":"Float","v":0.3},"hard_ratio":{"t":"Float","v":0.7},"riser":{"t":"Float","v":0.9},"tilt":{"t":"Float","v":1.0},"fold_amount":{"t":"Float","v":5.0},"distortion":{"t":"Float","v":2.0}}"#,
            },
            PresetStage {
                type_id: ROCK_JOINTS,
                label: "Limestone Joints",
                params: r#"{"sets":{"t":"Int","v":2},"set_angle":{"t":"Float","v":90.0},"spacing":{"t":"Float","v":25.0},"stretch":{"t":"Float","v":1.5},"jitter":{"t":"Float","v":0.3},"crack_width":{"t":"Float","v":1.5},"crack_depth":{"t":"Float","v":6.0},"block_offset":{"t":"Float","v":1.0},"block_tilt":{"t":"Float","v":1.0}}"#,
            },
        ],
    },
    RockPreset {
        id: "layered_rock",
        label: "Layered rock",
        help: "Tilted, folded beds of hard and soft rock in turn, with three joint sets that break the hard beds.",
        stages: &[
            PresetStage {
                type_id: ROCK_LAYERS,
                label: "Tilted Layers",
                params: r#"{"thickness":{"t":"Float","v":15.0},"variation":{"t":"Float","v":0.5},"hard_ratio":{"t":"Float","v":0.5},"riser":{"t":"Float","v":0.8},"tilt":{"t":"Float","v":12.0},"fold_amount":{"t":"Float","v":60.0},"distortion":{"t":"Float","v":6.0}}"#,
            },
            PresetStage {
                type_id: ROCK_JOINTS,
                label: "Layer Joints",
                params: r#"{"sets":{"t":"Int","v":3},"set_angle":{"t":"Float","v":60.0},"spacing":{"t":"Float","v":40.0},"stretch":{"t":"Float","v":3.0},"jitter":{"t":"Float","v":0.8},"crack_width":{"t":"Float","v":2.0},"crack_depth":{"t":"Float","v":3.0},"block_offset":{"t":"Float","v":3.0},"block_tilt":{"t":"Float","v":4.0}}"#,
            },
        ],
    },
];

/// The preset with id `id`.
pub fn preset(id: &str) -> Option<&'static RockPreset> {
    PRESETS.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    #[test]
    fn every_preset_parses() {
        assert_eq!(PRESETS.len(), 3);
        for p in PRESETS {
            assert!(!p.help.is_empty());
            for s in p.stages {
                let q = s.params().unwrap();
                assert!(!q.is_empty(), "{} {}", p.id, s.type_id);
                for (_, v) in q.iter() {
                    assert!(v.as_number().is_some_and(f64::is_finite), "{v:?}");
                }
            }
            assert!(p.params_for(ROCK_LAYERS).is_some());
            assert!(p.params_for(ROCK_JOINTS).is_some());
            assert!(p.params_for("rock.rock_masses").is_none());
        }
        let l = preset("limestone_like").unwrap();
        let q = l.params_for(ROCK_LAYERS).unwrap().unwrap();
        assert_eq!(q.get("thickness"), Some(&ParamValue::Float(8.0)));
        assert!(preset("granite").is_none());
    }

    #[test]
    fn labels_are_the_approved_names() {
        let labels: Vec<&str> = PRESETS.iter().map(|p| p.label).collect();
        assert_eq!(labels, ["Sandstone-like", "Limestone-like", "Layered rock"]);
    }

    #[test]
    fn patch_applies_and_chains_the_stages() {
        for p in PRESETS {
            let mut doc = GraphDoc::new();
            let patch = p.patch().unwrap().with_fresh_ids(&doc);
            patch.apply(&mut doc).unwrap();
            assert_eq!(doc.nodes.len(), 2);
            assert_eq!(doc.edges.len(), 1);
            // into a document that already has a node
            let mut doc = GraphDoc::new();
            doc.add_node(NodeDoc::new("basic.noise"));
            p.patch_for(&doc).unwrap().apply(&mut doc).unwrap();
            assert_eq!(doc.nodes.len(), 3);
            assert_eq!(doc.edges.len(), 1);
            let types: Vec<&str> = doc.nodes.values().map(|n| n.type_id.as_str()).collect();
            assert!(types.contains(&ROCK_LAYERS) && types.contains(&ROCK_JOINTS));
        }
    }
}
