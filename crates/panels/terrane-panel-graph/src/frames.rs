//! Frames of the graph canvas (plan 4 "frames"): titled rectangles that group nodes. They are
//! stored as a document setting (`graph.frames`, a JSON list of [`FrameDoc`]) and changed with
//! `Edit::SetSetting`, so they save with the document and undo like any other edit, and the
//! preview does not run again for them.

use std::collections::BTreeSet;

use serde_json::Value;
use terrane_app_core::edits::{Edit, FrameDoc, Transaction};
use terrane_core::graph::NodeId;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

use crate::card_preview::PreviewModes;
use crate::model;

/// The document setting holding the frames.
pub const SETTING: &str = "graph.frames";
/// Space between a frame and the cards inside it.
pub const MARGIN: f32 = 24.0;
/// Height of a frame's title bar.
pub const TITLE_H: f32 = 28.0;

/// The frames of a document; a damaged setting reads as no frames.
pub fn load(p: &Project) -> Vec<FrameDoc> {
    p.settings
        .get(SETTING)
        .and_then(|v| serde_json::from_value::<Vec<FrameDoc>>(v.clone()).ok())
        .unwrap_or_default()
}

/// The edit that stores `frames` (an empty list removes the setting).
pub fn store(frames: &[FrameDoc]) -> Edit {
    Edit::SetSetting {
        key: SETTING.to_string(),
        value: if frames.is_empty() {
            None
        } else {
            serde_json::to_value(frames).ok().or(Some(Value::Null))
        },
    }
}

/// The rectangle around the cards of `nodes` (with their previews, HL19), with margin and
/// title bar.
pub fn rect_around(p: &Project, reg: &Registry, nodes: &BTreeSet<NodeId>) -> Option<[f32; 4]> {
    let previews = PreviewModes::load(p);
    let b = model::bounds(nodes.iter().filter_map(|id| {
        let n = p.graph.nodes.get(id)?;
        Some(previews.card_rect(*id, n, reg.spec(&n.type_id)))
    }))?;
    Some([
        b[0] - MARGIN,
        b[1] - MARGIN - TITLE_H,
        b[2] + MARGIN,
        b[3] + MARGIN,
    ])
}

/// A new frame around `nodes`: "Frame N" with the next free id; `None` without nodes.
pub fn add_frame(
    p: &Project,
    reg: &Registry,
    nodes: &BTreeSet<NodeId>,
) -> Option<(Transaction, u64)> {
    let rect = rect_around(p, reg, nodes)?;
    let mut frames = load(p);
    let id = frames.iter().map(|f| f.id + 1).max().unwrap_or(1);
    frames.push(FrameDoc {
        id,
        title: format!("Frame {id}"),
        rect,
        nodes: nodes.iter().copied().collect(),
    });
    Some((Transaction::new("Add frame").with(store(&frames)), id))
}

/// Remove a frame (its nodes stay).
pub fn remove_frame(p: &Project, id: u64) -> Option<Transaction> {
    let mut frames = load(p);
    let n = frames.len();
    frames.retain(|f| f.id != id);
    (frames.len() != n).then(|| Transaction::new("Delete frame").with(store(&frames)))
}

/// Rename a frame.
pub fn rename_frame(p: &Project, id: u64, title: &str) -> Option<Transaction> {
    let mut frames = load(p);
    let f = frames.iter_mut().find(|f| f.id == id)?;
    f.title = title.trim().to_string();
    Some(Transaction::new("Rename frame").with(store(&frames)))
}

/// Move a frame and its nodes from their start positions by `delta` (one gesture: the caller
/// coalesces the drag). Node positions snap; the frame moves by the snapped delta.
pub fn move_frame(
    p: &Project,
    id: u64,
    start_rect: [f32; 4],
    start_nodes: &[(NodeId, [f32; 2])],
    delta: [f32; 2],
) -> Option<Transaction> {
    let mut frames = load(p);
    let f = frames.iter_mut().find(|f| f.id == id)?;
    let d = model::snap(delta);
    f.rect = [
        start_rect[0] + d[0],
        start_rect[1] + d[1],
        start_rect[2] + d[0],
        start_rect[3] + d[1],
    ];
    let moves: Vec<(NodeId, [f32; 2])> = start_nodes
        .iter()
        .filter(|(n, _)| p.graph.nodes.contains_key(n))
        .map(|(n, s)| (*n, [s[0] + d[0], s[1] + d[1]]))
        .collect();
    let mut tx = Transaction::new("Move frame").with(store(&frames));
    if !moves.is_empty() {
        tx.push(Edit::MoveNodes(moves));
    }
    Some(tx)
}

/// Fit a frame around its (remaining) nodes; `None` if it is already fitted or has no nodes.
pub fn fit(p: &Project, reg: &Registry, f: &FrameDoc) -> Option<[f32; 4]> {
    let nodes: BTreeSet<NodeId> = f.nodes.iter().copied().collect();
    let r = rect_around(p, reg, &nodes)?;
    (r != f.rect).then_some(r)
}

/// The frame whose title bar contains a canvas point (topmost first).
pub fn title_hit(frames: &[FrameDoc], p: [f32; 2]) -> Option<&FrameDoc> {
    frames.iter().rev().find(|f| {
        p[0] >= f.rect[0] && p[0] <= f.rect[2] && p[1] >= f.rect[1] && p[1] <= f.rect[1] + TITLE_H
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_nodes::registry;
    use terrane_app_core::state::document::Document;
    use terrane_core::graph::NodeDoc;

    fn doc() -> (Document, Vec<NodeId>) {
        let mut d = Document::new("t");
        let ids = (0..3)
            .map(|i| {
                let mut n = NodeDoc::new("t.chain");
                n.pos = [i as f32 * 240.0, 0.0];
                d.project.graph.add_node(n)
            })
            .collect();
        (d, ids)
    }

    #[test]
    fn a_frame_is_a_document_setting_that_undoes() {
        let r = registry();
        let (mut d, ids) = doc();
        assert!(load(&d.project).is_empty());
        let sel = BTreeSet::from([ids[0], ids[1]]);
        let (tx, id) = add_frame(&d.project, &r, &sel).unwrap();
        assert_eq!(id, 1);
        let inv = tx.apply(&mut d).unwrap();
        let f = load(&d.project);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].title, "Frame 1");
        assert_eq!(f[0].nodes, vec![ids[0], ids[1]]);
        assert_eq!(f[0].rect[0], -MARGIN);
        assert_eq!(f[0].rect[1], -MARGIN - TITLE_H);
        assert!(f[0].rect[2] > 240.0 + model::CARD_W);
        // undo removes it again
        terrane_app_core::edits::apply_all(&inv, &mut d).unwrap();
        assert!(load(&d.project).is_empty());
        assert!(add_frame(&d.project, &r, &BTreeSet::new()).is_none());
    }

    #[test]
    fn frames_rename_move_fit_and_delete() {
        let r = registry();
        let (mut d, ids) = doc();
        let (tx, id) = add_frame(&d.project, &r, &BTreeSet::from([ids[2]])).unwrap();
        tx.apply(&mut d).unwrap();
        rename_frame(&d.project, id, "  Rivers ")
            .unwrap()
            .apply(&mut d)
            .unwrap();
        let f = load(&d.project)[0].clone();
        assert_eq!(f.title, "Rivers");
        assert!(title_hit(std::slice::from_ref(&f), [f.rect[0] + 5.0, f.rect[1] + 5.0]).is_some());
        assert!(title_hit(std::slice::from_ref(&f), [f.rect[0] + 5.0, f.rect[3] - 1.0]).is_none());
        let start = vec![(ids[2], [480.0, 0.0])];
        move_frame(&d.project, id, f.rect, &start, [17.0, 30.0])
            .unwrap()
            .apply(&mut d)
            .unwrap();
        assert_eq!(d.project.graph.nodes[&ids[2]].pos, [496.0, 32.0]);
        let g = load(&d.project)[0].clone();
        assert_eq!(g.rect[0], f.rect[0] + 16.0);
        assert!(fit(&d.project, &r, &g).is_none(), "moved with its nodes");
        d.project.graph.nodes.get_mut(&ids[2]).unwrap().pos = [0.0, 500.0];
        assert!(fit(&d.project, &r, &g).is_some());
        remove_frame(&d.project, id).unwrap().apply(&mut d).unwrap();
        assert!(load(&d.project).is_empty());
        assert!(remove_frame(&d.project, id).is_none());
        assert!(rename_frame(&d.project, id, "x").is_none());
    }

    #[test]
    fn a_damaged_setting_reads_as_no_frames() {
        let (mut d, _) = doc();
        d.project
            .settings
            .insert(SETTING.into(), serde_json::json!({"not": "a list"}));
        assert!(load(&d.project).is_empty());
        assert!(matches!(store(&[]), Edit::SetSetting { value: None, .. }));
    }
}
