//! The inspector in the real app core, headless: every trial node, every parameter kind, the
//! action result kinds, multi-selection, the Paint button, copy and paste, the pop-ups and the
//! document properties.

mod common;

use std::collections::BTreeSet;

use common::*;
use egui::Context;
use serde_json::Value;
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::state::document::Document;
use terrane_core::data::ResourceId;
use terrane_core::graph::{NodeId, PortRef};
use terrane_core::paint::PaintLayer;
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_ui_kit::hit::HitRole;
use terrane_ui_kit::tokens::Status;

fn open_fixture(core: &mut AppCore, name: &str) {
    let path = repo_tests().join("fixtures").join(name);
    let loaded = Project::load(&path).expect("fixture loads");
    core.app_mut()
        .replace_document(Document::from_project(loaded.project, Some(path)));
}

fn select(ctx: &Context, core: &mut AppCore, ids: &[u64]) {
    core.app_mut()
        .queue(Action::Select(ids.iter().map(|i| NodeId(*i)).collect()));
    settle(ctx, core);
}

fn insert(ctx: &Context, core: &mut AppCore, type_id: &str) -> u64 {
    let id = core.app().doc.project.graph.next_id;
    core.app_mut().queue(Action::InsertNode {
        type_id: type_id.into(),
        pos: None,
    });
    settle(ctx, core);
    assert!(
        core.app().doc.project.graph.nodes.contains_key(&NodeId(id)),
        "{type_id} inserted"
    );
    id
}

fn no_error_toasts(core: &AppCore, what: &str) {
    for (st, t) in core.app().pending_toasts() {
        assert!(*st != Status::Error, "{what}: {t}");
    }
}

/// Every visible row of the probe has a widget and something on screen labelled with it.
fn rows_have_widgets(ctx: &Context, p: &Value, what: &str) {
    let labels: Vec<String> = inspector_entries(ctx)
        .iter()
        .map(|e| e.label.clone())
        .collect();
    for r in p["rows"].as_array().expect("rows") {
        if r["visible"] != Value::Bool(true) || r["widget"].is_null() {
            continue;
        }
        let label = r["label"].as_str().expect("label");
        assert!(
            labels.iter().any(|l| l.starts_with(label)),
            "{what}: row `{label}` is on screen ({labels:?})"
        );
    }
}

#[test]
fn every_registered_trial_node_builds_without_panic() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let reg = registry();
    let mut types: Vec<&str> = reg.iter().map(|n| n.spec().type_id).collect();
    types.sort_unstable();
    assert!(
        types.len() >= 30,
        "the trial pack has {} nodes",
        types.len()
    );
    let mut c = core(d.path(), reg);
    settle(&ctx, &mut c);
    assert_eq!(probe(&mut c)["mode"], "document");
    let mut ids = Vec::new();
    for t in &types {
        let id = insert(&ctx, &mut c, t);
        ids.push(id);
        let p = probe(&mut c);
        assert_eq!(p["mode"], "node", "{t}");
        assert_eq!(p["type"], *t);
        assert_eq!(p["node"], id);
        let spec = c.app().registry().spec(t).expect("spec");
        let hidden = spec
            .params
            .iter()
            .filter(|s| s.ui == terrane_core::params::UiHint::Hidden)
            .count();
        let rows = p["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), spec.params.len(), "{t}");
        assert_eq!(
            rows.iter().filter(|r| r["widget"].is_null()).count(),
            hidden,
            "{t}: only hidden parameters have no widget"
        );
        rows_have_widgets(&ctx, &p, t);
        assert_eq!(
            p["outputs"].as_array().map(Vec::len).unwrap_or(0),
            spec.outputs.len(),
            "{t}"
        );
        // the other tabs show their empty state without a hook
        for tab in ["build", "view", "node"] {
            c.app_mut().ui.inspector_tab = tab;
            frame(&ctx, &mut c, window());
            assert_eq!(probe(&mut c)["tab"], tab);
        }
    }
    // all of them at once, then none
    select(&ctx, &mut c, &ids);
    let p = probe(&mut c);
    assert_eq!(p["mode"], "multi");
    assert_eq!(p["nodes"].as_array().map(Vec::len), Some(ids.len()));
    select(&ctx, &mut c, &[]);
    assert_eq!(probe(&mut c)["mode"], "document");
}

#[test]
fn every_param_kind_of_the_fixture_has_a_widget_on_screen() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    open_fixture(&mut c, "trial-params.terrane");
    settle(&ctx, &mut c);
    let mut kinds = BTreeSet::new();
    let mut widgets = BTreeSet::new();
    for id in 1..=21u64 {
        select(&ctx, &mut c, &[id]);
        let p = probe(&mut c);
        assert_eq!(p["mode"], "node");
        let row = &p["rows"][0];
        let kind = row["kind"].as_str().expect("kind").to_string();
        let widget = row["widget"]
            .as_str()
            .unwrap_or_else(|| panic!("{kind} has a widget"));
        kinds.insert(kind.clone());
        widgets.insert(widget.to_string());
        rows_have_widgets(&ctx, &p, &kind);
        // something interactive between the row's label and the outputs
        let e = inspector_entries(&ctx);
        let label = row["label"].as_str().expect("label");
        let start = e
            .iter()
            .position(|x| x.label == label)
            .unwrap_or_else(|| panic!("{kind}: label on screen"));
        let end = e
            .iter()
            .position(|x| x.label.starts_with("View "))
            .expect("outputs")
            .saturating_sub(1);
        let between = &e[start..end];
        assert!(
            between.iter().any(|x| x.role != HitRole::Label),
            "{kind}: an editing widget ({between:?})"
        );
    }
    assert_eq!(kinds.len(), 21, "{kinds:?}");
    assert!(widgets.len() >= 18, "{widgets:?}");
    // the computed noise node tells which backend ran it, and why not the GPU
    select(&ctx, &mut c, &[0]);
    let p = probe(&mut c);
    assert_eq!(p["backend"], "CPU", "{p}");
    let tip = p["backend_tooltip"].as_str().expect("tooltip");
    // trial.noise has a kernel; headless there is no GPU compute, so the engine says why
    assert_eq!(tip, "Computed on the CPU: GPU compute is not set up.");
    assert!(entry(&ctx, "Backend").is_some());
    // the paint fixture shows its stroke layer and offers the viewport
    select(&ctx, &mut c, &[18]);
    assert!(entry(&ctx, "Edit in viewport").is_some());
}

/// A noise node into a Trial Actions node with a paint layer; the document is saved in `dir`.
fn actions_doc(ctx: &Context, c: &mut AppCore, dir: &std::path::Path) -> (NodeId, NodeId) {
    let mut doc = Document::new("Actions");
    doc.path = Some(dir.join("actions.terrane"));
    c.app_mut().replace_document(doc);
    let src = NodeId(insert(ctx, c, "trial.noise"));
    let a = NodeId(insert(ctx, c, "trial.actions"));
    let rid = ResourceId(1);
    let layer = PaintLayer::new().to_resource().expect("layer");
    let tx = Transaction::new("Set up")
        .with(Edit::Connect(terrane_core::graph::Edge {
            from: PortRef::new(src, "height"),
            to: PortRef::new(a, "height"),
            slot: 0,
        }))
        .with(Edit::SetResource {
            id: rid,
            value: Some(("strokes".into(), layer)),
        })
        .with(Edit::SetParam {
            node: a,
            param: "strokes".into(),
            value: Some(ParamValue::Paint(Some(rid))),
        });
    c.app_mut().queue(Action::Apply(tx));
    select(ctx, c, &[a.0]);
    (src, a)
}

#[test]
fn an_action_button_of_each_result_kind_works() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    let (_, a) = actions_doc(&ctx, &mut c, d.path());
    let p = probe(&mut c);
    assert_eq!(p["type"], "trial.actions");
    assert_eq!(
        p["actions"],
        serde_json::json!([
            "measure",
            "add_source",
            "export_stats",
            "trace",
            "palette",
            "stamp",
            "shade"
        ])
    );
    let nodes = |c: &AppCore| c.app().doc.project.graph.nodes.len();
    let undo = |c: &AppCore| c.app().history.undo_label().map(str::to_string);

    // ParamEdits
    let before = c.app().doc.project.graph.nodes[&a]
        .params
        .get("level")
        .cloned();
    click(&ctx, &mut c, "Measure level");
    settle(&ctx, &mut c);
    no_error_toasts(&c, "measure");
    let after = c.app().doc.project.graph.nodes[&a]
        .params
        .get("level")
        .cloned();
    assert_ne!(after, before, "the level was measured");
    assert_eq!(undo(&c).as_deref(), Some("Measure level"));

    // GraphEdits
    let n = nodes(&c);
    click(&ctx, &mut c, "Add a source");
    settle(&ctx, &mut c);
    no_error_toasts(&c, "add_source");
    assert_eq!(nodes(&c), n + 1);
    select(&ctx, &mut c, &[a.0]);

    // Paths: Trial Actions has no Paths parameter, so a new path node
    let n = nodes(&c);
    click(&ctx, &mut c, "Trace level");
    settle(&ctx, &mut c);
    no_error_toasts(&c, "trace");
    assert_eq!(nodes(&c), n + 1);
    select(&ctx, &mut c, &[a.0]);

    // Palette
    let pals = c.app().doc.palettes.len();
    click(&ctx, &mut c, "Make palette");
    settle(&ctx, &mut c);
    no_error_toasts(&c, "palette");
    assert_eq!(c.app().doc.palettes.len(), pals + 1);

    // ResourceEdit
    let hash = |c: &AppCore| {
        c.app()
            .doc
            .project
            .resources
            .meta(ResourceId(1))
            .map(|m| m.hash.clone())
    };
    let h0 = hash(&c);
    click(&ctx, &mut c, "Stamp");
    settle(&ctx, &mut c);
    no_error_toasts(&c, "stamp");
    assert_ne!(hash(&c), h0, "the stroke layer changed");

    // FileWritten: through the folder browser, which starts in the document's folder
    let fp = c.app().doc.fingerprint();
    click(&ctx, &mut c, "Export statistics");
    settle(&ctx, &mut c);
    click(&ctx, &mut c, "Choose");
    settle(&ctx, &mut c);
    no_error_toasts(&c, "export_stats");
    let written = c.app().last_written.clone().expect("a file was written");
    assert!(written.is_file());
    assert_eq!(written.parent(), Some(d.path()));
    assert_eq!(c.app().doc.fingerprint(), fp, "a file is not an edit");
    assert_eq!(probe(&mut c)["last_written"], written.display().to_string());

    // Image: shown as an output thumbnail of the node
    click(&ctx, &mut c, "Shaded image");
    settle(&ctx, &mut c);
    no_error_toasts(&c, "shade");
    assert_eq!(c.app().action_image.as_ref().map(|(n, _)| *n), Some(a));
    let outs = probe(&mut c)["outputs"].clone();
    assert!(
        outs.as_array()
            .expect("outputs")
            .iter()
            .any(|o| o["id"] == "action_image" && o["thumbnail"] == true),
        "{outs}"
    );
}

#[test]
fn multi_selection_edits_every_node_in_one_step() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    settle(&ctx, &mut c);
    let a = insert(&ctx, &mut c, "trial.noise");
    let b = insert(&ctx, &mut c, "trial.noise");
    c.app_mut().queue(Action::SetParam {
        node: NodeId(b),
        param: "amplitude".into(),
        value: Some(ParamValue::Float(10.0)),
        drag: None,
    });
    select(&ctx, &mut c, &[a, b]);
    let p = probe(&mut c);
    assert_eq!(p["mode"], "multi");
    assert_eq!(p["type"], "trial.noise");
    assert!(
        p["mixed"]
            .as_array()
            .expect("mixed")
            .contains(&"amplitude".into())
    );
    let steps = c.app().history.len();
    click(&ctx, &mut c, "Reset parameters");
    settle(&ctx, &mut c);
    assert_eq!(c.app().history.len(), steps + 1, "one undo step");
    assert_eq!(probe(&mut c)["mixed"], serde_json::json!([]));
    // mixed types: a list of the nodes
    let t = insert(&ctx, &mut c, "trial.blur");
    select(&ctx, &mut c, &[a, t]);
    let p = probe(&mut c);
    assert_eq!(p["mode"], "multi");
    assert!(p["type"].is_null());
}

#[test]
fn the_paint_button_adds_a_paint_mask_node() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    settle(&ctx, &mut c);
    let blur = insert(&ctx, &mut c, "trial.blur");
    let p = probe(&mut c);
    assert_eq!(p["mask_inputs"][0]["connected"], false);
    click(&ctx, &mut c, "Paint Mask");
    settle(&ctx, &mut c);
    let g = &c.app().doc.project.graph;
    let new = *c.app().selection.primary().as_ref().expect("selected");
    assert_ne!(new.0, blur);
    assert_eq!(g.nodes[&new].type_id, "trial.param_paint");
    assert!(
        g.edges
            .iter()
            .any(|e| e.from.node == new && e.to.node == NodeId(blur)),
        "wired into the mask"
    );
    assert_eq!(c.app().history.undo_label(), Some("Paint mask"));
    select(&ctx, &mut c, &[blur]);
    assert_eq!(probe(&mut c)["mask_inputs"][0]["connected"], true);
}

#[test]
fn copy_and_paste_a_value_between_nodes() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    settle(&ctx, &mut c);
    let a = insert(&ctx, &mut c, "trial.noise");
    let b = insert(&ctx, &mut c, "trial.noise");
    c.app_mut().queue(Action::SetParam {
        node: NodeId(a),
        param: "period".into(),
        value: Some(ParamValue::Float(777.0)),
        drag: None,
    });
    select(&ctx, &mut c, &[a]);
    right_click(&ctx, &mut c, "Period", HitRole::Label);
    click(&ctx, &mut c, "Copy value");
    settle(&ctx, &mut c);
    assert_eq!(probe(&mut c)["clipboard"], true);
    select(&ctx, &mut c, &[b]);
    right_click(&ctx, &mut c, "Period", HitRole::Label);
    click(&ctx, &mut c, "Paste value");
    settle(&ctx, &mut c);
    assert_eq!(
        c.app().doc.project.graph.nodes[&NodeId(b)]
            .params
            .get("period"),
        Some(&ParamValue::Float(777.0))
    );
    // and reset from the same menu
    right_click(&ctx, &mut c, "Period", HitRole::Label);
    click(&ctx, &mut c, "Reset");
    settle(&ctx, &mut c);
    assert_ne!(
        c.app().doc.project.graph.nodes[&NodeId(b)]
            .params
            .get("period"),
        Some(&ParamValue::Float(777.0))
    );
}

#[test]
fn resolution_and_preview_simulation_pop_ups() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    settle(&ctx, &mut c);
    let n = insert(&ctx, &mut c, "trial.thermal");
    assert_eq!(probe(&mut c)["resolution"], "No override");
    assert_eq!(probe(&mut c)["sim"], "Preview default");
    click(&ctx, &mut c, "Resolution");
    click(&ctx, &mut c, "1024");
    settle(&ctx, &mut c);
    assert_eq!(
        c.app().doc.project.graph.nodes[&NodeId(n)].override_res,
        Some(1024)
    );
    assert_eq!(probe(&mut c)["resolution"], "1024");
    click(&ctx, &mut c, "Preview simulation");
    click(&ctx, &mut c, "128");
    settle(&ctx, &mut c);
    assert_eq!(probe(&mut c)["sim"], "128");
    // a node that is not Global has no simulation pop-up
    insert(&ctx, &mut c, "trial.noise");
    assert!(probe(&mut c)["sim"].is_null());
}

#[test]
fn document_properties_rename_and_roll_the_seed() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    settle(&ctx, &mut c);
    let p = probe(&mut c);
    assert_eq!(p["mode"], "document");
    let seed = p["seed"].clone();
    click(&ctx, &mut c, "Dice");
    settle(&ctx, &mut c);
    assert_ne!(probe(&mut c)["seed"], seed);
    let name = probe(&mut c)["name"].as_str().expect("name").to_string();
    click(&ctx, &mut c, "Document name");
    type_text(&ctx, &mut c, " two");
    settle(&ctx, &mut c);
    assert_eq!(probe(&mut c)["name"], format!("{name} two"));
}

/// The labels of the open menu's items.
fn menu_items(ctx: &Context) -> Vec<String> {
    terrane_ui_kit::hit::HitRegistry::frame(ctx)
        .by_role(HitRole::MenuItem)
        .iter()
        .map(|e| e.label.clone())
        .collect()
}

/// One frame with `events` and the window's modifiers set to `modifiers`.
fn keys(ctx: &Context, core: &mut AppCore, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
    let mut raw = window();
    raw.events = std::iter::once(egui::Event::ModifiersChanged(modifiers))
        .chain(events)
        .collect();
    frame(ctx, core, raw);
}

fn key_event(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

#[test]
fn an_output_thumbnail_has_a_context_menu_by_mouse_and_keyboard() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    settle(&ctx, &mut c);
    let n = insert(&ctx, &mut c, "trial.thermal");
    select(&ctx, &mut c, &[n]);
    let deposit = PortRef::new(NodeId(n), "deposit");
    // right click: View shows that output in the viewport
    right_click(&ctx, &mut c, "Deposit", HitRole::Thumbnail);
    assert_eq!(menu_items(&ctx), ["View", "Pin preview"]);
    click(&ctx, &mut c, "View");
    settle(&ctx, &mut c);
    assert_eq!(c.app().viewed, Some(deposit.clone()));
    assert!(menu_items(&ctx).is_empty(), "the menu closed");
    // Pin preview pins this output, not the node's first one; again unpins it
    right_click(&ctx, &mut c, "Height", HitRole::Thumbnail);
    click(&ctx, &mut c, "Pin preview");
    settle(&ctx, &mut c);
    assert_eq!(c.app().pinned, Some(PortRef::new(NodeId(n), "height")));
    right_click(&ctx, &mut c, "Height", HitRole::Thumbnail);
    let checked = entry(&ctx, "Pin preview").expect("item");
    assert_eq!(checked.selected, Some(true), "checked while pinned");
    click(&ctx, &mut c, "Pin preview");
    settle(&ctx, &mut c);
    assert_eq!(c.app().pinned, None);
    // keyboard: focus the thumbnail, Shift+F10 opens the menu on its first item, Enter runs it
    let id = entry(&ctx, "Height").expect("thumbnail").id;
    ctx.memory_mut(|m| m.request_focus(id));
    settle(&ctx, &mut c);
    let shift = egui::Modifiers::SHIFT;
    let f10 = |p| key_event(egui::Key::F10, p, shift);
    keys(&ctx, &mut c, vec![f10(true), f10(false)], shift);
    settle(&ctx, &mut c);
    let focused = terrane_ui_kit::hit::HitRegistry::frame(&ctx)
        .focused()
        .map(|e| e.label.clone());
    assert_eq!(focused.as_deref(), Some("View"), "{:?}", menu_items(&ctx));
    let none = egui::Modifiers::NONE;
    let enter = |p| key_event(egui::Key::Enter, p, none);
    keys(&ctx, &mut c, vec![enter(true), enter(false)], none);
    settle(&ctx, &mut c);
    assert_eq!(c.app().viewed, Some(PortRef::new(NodeId(n), "height")));
}
