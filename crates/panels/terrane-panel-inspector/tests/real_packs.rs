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

#[test]
fn add_row_in_the_habitat_table_starts_from_the_column_defaults() {
    use terrane_core::params::ParamValue;
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    c.app_mut().queue(Action::InsertNode {
        type_id: "life.habitat_layers".into(),
        pos: Some([0.0, 0.0]),
    });
    for _ in 0..2 {
        frame(&ctx, &mut c, window());
    }
    c.app_mut().queue(Action::Select(vec![NodeId(0)]));
    // Rows such as the node time (HL11) appear when the preview has run and move the table
    // down; wait for the app to be idle so "Add row" is clicked where it is drawn.
    settle(&ctx, &mut c);
    click(&ctx, &mut c, "Add row");
    let node = &c.app().doc.project.graph.nodes[&NodeId(0)];
    let Some(ParamValue::List(rows)) = node.params.get("species") else {
        panic!("species is a list: {:?}", node.params.get("species"));
    };
    assert_eq!(rows.len(), 1);
    // the column defaults of the life pack: best temperature 10 °C, range 6 °C, weight 1
    assert_eq!(rows[0].get("temp_opt"), Some(&ParamValue::Float(10.0)));
    assert_eq!(rows[0].get("temp_tol"), Some(&ParamValue::Float(6.0)));
    assert_eq!(rows[0].get("weight"), Some(&ParamValue::Float(1.0)));
}

/// The image size of the project in the probe of the inspector.
fn image_size(c: &mut terrane_app_core::core::AppCore) -> serde_json::Value {
    probe(c)["image_size"].clone()
}

#[test]
fn the_image_size_is_one_value_in_landform_noise_and_the_world_section() {
    use serde_json::json;
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    settle(&ctx, &mut c);
    for (id, t) in ["landform.landform", "basic.noise", "basic.blur"]
        .iter()
        .enumerate()
    {
        c.app_mut().queue(Action::InsertNode {
            type_id: (*t).into(),
            pos: Some([300.0 * id as f32, 0.0]),
        });
        settle(&ctx, &mut c);
        assert_eq!(probe(&mut c)["type"], *t);
    }
    // the World section, before a change: the width of the build profile
    c.app_mut().queue(Action::Select(vec![]));
    settle(&ctx, &mut c);
    assert_eq!(image_size(&mut c), json!([1024, 1024]));
    let old = c.app().doc.project.world.clone();
    let undo = c.app().history.len();

    // Landform: the size is the first row, above the resolution of the node
    c.app_mut().queue(Action::Select(vec![NodeId(0)]));
    settle(&ctx, &mut c);
    let y = |label: &str| entry(&ctx, label).expect(label).rect.min.y;
    assert!(y("Width, px") < y("Resolution"));
    assert_eq!(y("Width, px"), y("Height, px"), "one row");
    click(&ctx, &mut c, "Height, px");
    type_text(&ctx, &mut c, "600");
    settle(&ctx, &mut c);
    assert_eq!(image_size(&mut c), json!([1024, 600]));
    assert_eq!(c.app().history.len(), undo + 1, "one undo step");
    let world = c.app().doc.project.world.clone();
    assert_eq!(world.rect.size().x, old.rect.size().x);
    assert_eq!(world.rect.size().y, 9600.0);

    // Noise and the World section show the same size; Blur has no such row
    c.app_mut().queue(Action::Select(vec![NodeId(1)]));
    settle(&ctx, &mut c);
    assert_eq!(image_size(&mut c), json!([1024, 600]));
    click(&ctx, &mut c, "Width, px");
    type_text(&ctx, &mut c, "800");
    settle(&ctx, &mut c);
    c.app_mut().queue(Action::Select(vec![]));
    settle(&ctx, &mut c);
    assert_eq!(image_size(&mut c), json!([800, 600]));
    assert_eq!(c.app().doc.project.world.rect.size().y, 12_288.0);
    c.app_mut().queue(Action::Select(vec![NodeId(2)]));
    settle(&ctx, &mut c);
    assert_eq!(image_size(&mut c), serde_json::Value::Null);

    // a number outside the limits becomes the limit
    c.app_mut().queue(Action::Select(vec![]));
    settle(&ctx, &mut c);
    click(&ctx, &mut c, "Height, px");
    type_text(&ctx, &mut c, "3");
    settle(&ctx, &mut c);
    assert_eq!(image_size(&mut c), json!([800, 16]));

    for _ in 0..3 {
        c.app_mut().queue(Action::Undo);
        settle(&ctx, &mut c);
    }
    assert_eq!(image_size(&mut c), json!([1024, 1024]));
    // whatever the user types or pastes is a size inside the limits, or no change
    for (typed, height) in [
        ("0", 16),
        ("-5", 16),
        ("800.4", 800),
        ("99999999999999999999", 262_144),
        ("", 262_144),
        ("abc", 262_144),
        ("800 x 600", 262_144),
        ("NaN", 262_144),
        ("100000", 100_000),
        ("1024", 1024),
    ] {
        click(&ctx, &mut c, "Height, px");
        type_text(&ctx, &mut c, typed);
        settle(&ctx, &mut c);
        assert_eq!(image_size(&mut c), json!([1024, height]), "{typed:?}");
    }
    assert_eq!(c.app().doc.project.world, old);
    while c.app().history.len() > undo {
        c.app_mut().queue(Action::Undo);
        settle(&ctx, &mut c);
    }
    assert_eq!(c.app().doc.project.world, old);
    assert_eq!(image_size(&mut c), json!([1024, 1024]));
}
