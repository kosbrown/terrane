//! The inspector with the real node packs (M2 app verifier): every installed node's inspector
//! fits inside the window. Nodes with many outputs (Layer Stack, Plant Cover) or wide tables
//! (Habitat Layers' species table) once pushed the inspector past the window's right edge.

mod common;

use common::*;
use egui::Context;
use terrane_app_core::action::Action;
use terrane_core::graph::NodeId;
use terrane_core::registry::Registry;

fn real_registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

#[test]
fn every_real_node_inspector_fits_in_the_window() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let reg = real_registry();
    let types: Vec<&'static str> = reg.iter().map(|n| n.spec().type_id).collect();
    assert!(types.len() >= 70, "{} real nodes", types.len());
    let mut c = core(d.path(), reg);
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let mut bad = Vec::new();
    for t in &types {
        let id = c.app().doc.project.graph.next_id;
        // unconnected: no evaluation chain, only the layout is checked
        c.app_mut().queue(Action::Select(vec![]));
        c.app_mut().queue(Action::InsertNode {
            type_id: (*t).into(),
            pos: Some([0.0, 0.0]),
        });
        for _ in 0..2 {
            frame(&ctx, &mut c, window());
        }
        c.app_mut().queue(Action::Select(vec![NodeId(id)]));
        // a few frames: panels settle their widths over frames
        for _ in 0..6 {
            frame(&ctx, &mut c, window());
        }
        assert_eq!(probe(&mut c)["type"], *t);
        let reg = terrane_ui_kit::hit::HitRegistry::frame(&ctx);
        let pane = reg
            .pane("inspector")
            .map(|p| p.rect)
            .expect("inspector pane");
        if pane.max.x > 1600.5 {
            bad.push(format!("{t}: inspector pane ends at x {}", pane.max.x));
        }
        for e in inspector_entries(&ctx) {
            if e.rect.max.x > pane.max.x + 0.5 || e.rect.max.x > 1600.5 {
                bad.push(format!(
                    "{t}: `{}` ends at x {} (pane {}..{})",
                    e.label, e.rect.max.x, pane.min.x, pane.max.x
                ));
            }
        }
        c.app_mut().queue(Action::DeleteNodes(vec![NodeId(id)]));
        frame(&ctx, &mut c, window());
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
