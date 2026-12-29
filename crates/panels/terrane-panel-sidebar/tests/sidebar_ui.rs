//! Tier-A tests of the sidebar crate on the real `AppCore` (headless egui, no wgpu): the UI
//! scripts `tests/ui/{open_fixture,keyboard_only}.jsonl`, the toolbar at 1100 px, file drop and
//! the window title, and an import read while another document opens.

mod common;

use common::*;
use terrane_panel_sidebar::about_start::AboutStart;

fn run_script(name: &str, size: (f32, f32)) -> HostLog {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = egui::Context::default();
    let mut c = core(d.path(), registry());
    let script = repo_tests().join("ui").join(name);
    let mut r = runner_file(&script, d.path());
    let (code, h) = drive_at(&ctx, &mut c, &mut r, 20_000, size);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    assert!(
        h.log.iter().any(|l| l.contains("steps passed")),
        "{:?}",
        h.log
    );
    h
}

#[test]
fn the_keyboard_only_script_builds_a_chain() {
    let h = run_script("keyboard_only.jsonl", (1600.0, 1000.0));
    assert_eq!(h.captures, 1);
}

#[test]
fn the_open_fixture_script_passes_on_the_landscape_fixture() {
    let h = run_script("open_fixture.jsonl", (1600.0, 1000.0));
    let (_, dump) = &h.dumps[0];
    let hit = dump["hit"].as_array().expect("hit entries");
    for (label, role) in [
        ("Nodes", "tab"),
        ("Find a node", "search"),
        ("Compute", "button"),
        ("Build", "button"),
        ("Navigate", "toggle"),
    ] {
        assert!(
            hit.iter().any(|e| e["label"] == label && e["role"] == role),
            "{label} {role}"
        );
    }
}

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Context, RawInput};
use terrane_app_core::state::document::Document;
use terrane_core::project::format::Project;
use terrane_panel_sidebar::toolbar::BuildProfileChoice;
use terrane_ui_kit::hit::{HitRegistry, HitRole};

/// A core showing the landscape fixture with node 1 selected, after a few frames at `size`.
fn landscape(dir: &Path, ctx: &Context, size: (f32, f32)) -> terrane_app_core::core::AppCore {
    let mut c = core(dir, registry());
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture loads");
    c.app_mut()
        .replace_document(Document::from_project(loaded.project, Some(path)));
    c.app_mut().selection.select(terrane_core::graph::NodeId(1));
    for _ in 0..4 {
        frame(ctx, &mut c, window_of(size.0, size.1));
    }
    c
}

#[test]
fn the_toolbar_overflows_at_1100_points_and_every_item_stays_reachable() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = landscape(d.path(), &ctx, (1100.0, 700.0));
    let reg = HitRegistry::frame(&ctx);
    let bar = reg.pane("toolbar").expect("toolbar pane").rect;
    assert!(bar.width() <= 1100.0);
    // the items of the bar: inside it, not overlapping, at least 24 x 24
    let items: Vec<_> = reg
        .entries()
        .iter()
        .filter(|e| e.role.is_interactive() && bar.contains(e.rect.center()))
        .collect();
    let labels: Vec<&str> = items.iter().map(|e| e.label.as_str()).collect();
    for want in [
        "Sidebar",
        "Node",
        "Navigate",
        "Move",
        "Path",
        "Paint",
        "Region",
        "Build",
        "Inspector",
        "More toolbar items",
    ] {
        assert!(labels.contains(&want), "{want} in {labels:?}");
    }
    for gone in ["Preview resolution", "Pin preview", "Profile"] {
        assert!(!labels.contains(&gone), "{gone} moved to the overflow menu");
    }
    for (i, a) in items.iter().enumerate() {
        assert!(
            a.rect.left() >= bar.left() - 0.5 && a.rect.right() <= bar.right() + 0.5,
            "{} inside the bar",
            a.label
        );
        assert!(
            a.rect.width() >= 24.0 && a.rect.height() >= 24.0,
            "{}",
            a.label
        );
        for b in &items[i + 1..] {
            if a.rect != b.rect {
                assert!(
                    !a.rect.shrink(0.5).intersects(b.rect.shrink(0.5)),
                    "{} overlaps {}",
                    a.label,
                    b.label
                );
            }
        }
    }
    // the overflow menu works
    let text = r#"
{"assert": {"all": [{"state": "/panels/toolbar/labels", "eq": false}, {"state": "/panels/toolbar/overflow", "eq": ["Preview resolution", "Pin preview", "Profile"]}]}}
{"click": {"label": "More toolbar items"}}
{"wait": {"until": {"label": "Pin preview", "role": "menu_item"}}, "timeout": 5}
{"click": {"label": "Pin preview", "role": "menu_item"}}
{"click": {"label": "More toolbar items"}}
{"wait": {"until": {"label": "2048 px", "role": "menu_item"}}, "timeout": 5}
{"click": {"label": "2048 px", "role": "menu_item"}}
{"click": {"label": "More toolbar items"}}
{"wait": {"until": {"label": "Final 8K", "role": "menu_item"}}, "timeout": 5}
{"click": {"label": "Final 8K", "role": "menu_item"}}
{"wait": {"until": {"state": "/panels/toolbar/profile", "eq": "Final 8K"}}, "timeout": 5}
"#;
    let mut r = runner(text, d.path());
    let (code, h) = drive_at(&ctx, &mut c, &mut r, 2000, (1100.0, 700.0));
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    assert!(
        c.app().pinned.is_some(),
        "Pin preview from the overflow menu"
    );
    assert_eq!(c.app().prefs.preview.res_cap, 2048);
    assert_eq!(
        c.extensions().get::<BuildProfileChoice>().map(|p| p.name()),
        Some("Final 8K")
    );
    // between 1150 and 1300 the labels hide but nothing overflows
    for _ in 0..3 {
        frame(&ctx, &mut c, window_of(1250.0, 800.0));
    }
    let reg = HitRegistry::frame(&ctx);
    assert!(reg.by_label("More toolbar items").is_none());
    assert!(reg.by_label("Preview resolution").is_some());
    assert!(
        reg.undersized_targets().is_empty(),
        "{:?}",
        reg.undersized_targets()
    );
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn a_dropped_document_opens_and_the_title_marks_unsaved_changes() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    frame(&ctx, &mut c, window());
    assert_eq!(c.window_title(), "Untitled - Terrane");
    // files over the window: the overlay says what a drop does
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let mut raw = window();
    raw.hovered_files.push(egui::HoveredFile {
        path: Some(path.clone()),
        mime: String::new(),
    });
    frame(&ctx, &mut c, raw);
    let mut raw: RawInput = window();
    raw.dropped_files.push(Arc::new(Dropped(path)));
    frame(&ctx, &mut c, raw);
    let t0 = std::time::Instant::now();
    while c.app().doc.project.graph.nodes.len() != 10 {
        assert!(t0.elapsed().as_secs() < 30, "the dropped document opens");
        std::thread::sleep(std::time::Duration::from_millis(5));
        frame(&ctx, &mut c, window());
    }
    assert_eq!(c.window_title(), "Trial landscape - Terrane");
    c.app_mut().doc.mark_dirty();
    assert_eq!(c.window_title(), "\u{2022} Trial landscape - Terrane");
    // the About window that was open at start has closed by itself
    frame(&ctx, &mut c, window());
    let start = c.extensions().get::<AboutStart>().copied();
    assert!(!start.expect("the start").is_open());
    let reg = HitRegistry::frame(&ctx);
    assert!(reg.by_role(HitRole::Tab).len() >= 4);
}

/// Plan 4: "The app opens with a plain splash screen (name, load steps, progress line)",
/// then the About window. The app puts a `Splash` into the extensions; the overlay host draws it
/// and holds the About window back until it closes.
#[test]
fn the_splash_comes_before_the_about_window() {
    use terrane_panel_sidebar::splash::Splash;
    use terrane_ui_kit::hit::HitRegistry;
    let welcome = |c: &mut terrane_app_core::core::AppCore| {
        c.extensions()
            .get::<terrane_app_core::automation::probes::ScriptProbes>()
            .and_then(|p| p.get("welcome").cloned())
            .expect("welcome probe")
    };
    for (splash, want_about) in [
        (Splash::new(0.8), true),
        (Splash::new(0.8).without_about(), false),
    ] {
        let d = tempfile::tempdir().expect("temp dir");
        let ctx = egui::Context::default();
        let mut c = core(d.path(), registry());
        c.extensions().insert(splash);
        let mut t = 0.0;
        let mut step = |c: &mut terrane_app_core::core::AppCore, dt: f64| {
            t += dt;
            c.set_virtual_clock(Some(t));
            frame(&ctx, c, window());
        };
        step(&mut c, 0.0);
        step(&mut c, 0.1);
        let p = welcome(&mut c);
        assert_eq!(p["splash"], true, "{p}");
        assert_eq!(p["about"], false, "{p}");
        let reg = HitRegistry::frame(&ctx);
        assert!(reg.by_label("Splash").is_some());
        for _ in 0..10 {
            step(&mut c, 0.1);
        }
        let p = welcome(&mut c);
        assert_eq!(p["splash"], false, "{p}");
        assert_eq!(p["about"], want_about, "{p}");
        assert_eq!(p["open"], false, "the Welcome sheet: {p}");
        assert!(HitRegistry::frame(&ctx).by_label("Splash").is_none());
        let s = c.extensions().get::<Splash>().cloned().expect("splash");
        assert!(s.is_done());
        assert_eq!(
            s.steps()[1].detail,
            format!("{} node types", registry().len())
        );
    }
}

#[test]
fn the_library_list_keeps_its_height_over_many_frames() {
    // The list leaves room for the help card below it. That room was measured from the
    // panel's whole height (a side panel fills its height), so the list lost a few points every
    // frame until it showed about one row.
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = landscape(d.path(), &ctx, (1600.0, 1000.0));
    let rows = |ctx: &Context| {
        HitRegistry::frame(ctx)
            .entries()
            .iter()
            .filter(|e| {
                e.role == HitRole::Row
                    && e.value.as_deref().is_some_and(|v| v.starts_with("trial."))
            })
            .count()
    };
    let early = rows(&ctx);
    for _ in 0..300 {
        frame(&ctx, &mut c, window_of(1600.0, 1000.0));
    }
    let late = rows(&ctx);
    assert!(early >= 12, "rows at the start: {early}");
    assert_eq!(late, early, "rows after 300 frames");
}

/// Node presets (plan 3.7 rock presets) installed by the host are listed under "Presets",
/// found by the search and inserted with Enter as one undo step.
#[test]
fn a_node_preset_is_found_and_inserted_from_the_keyboard() {
    use terrane_core::graph::{Edge, GraphDoc, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef};
    use terrane_panel_sidebar::library::{NodePreset, NodePresets};
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = landscape(d.path(), &ctx, (1600.0, 1000.0));
    let preset = NodePreset {
        id: "smooth_twice",
        label: "Smooth twice",
        help: "Two blurs in a row.",
        category: "trial",
        nodes: vec!["trial.blur", "trial.blur"],
        build: Arc::new(|g: &GraphDoc| {
            let (a, b) = (NodeId(g.next_id), NodeId(g.next_id + 1));
            let mut nb = NodeDoc::new("trial.blur");
            nb.pos = [240.0, 0.0];
            Ok(GraphPatch {
                ops: vec![
                    GraphOp::AddNode {
                        id: a,
                        node: NodeDoc::new("trial.blur"),
                    },
                    GraphOp::AddNode { id: b, node: nb },
                    GraphOp::Connect(Edge {
                        from: PortRef::new(a, "height"),
                        to: PortRef::new(b, "height"),
                        slot: 0,
                    }),
                ],
            })
        }),
    };
    c.extensions().insert(NodePresets(vec![preset]));
    for _ in 0..3 {
        frame(&ctx, &mut c, window_of(1600.0, 1000.0));
    }
    let nodes = c.app().doc.project.graph.nodes.len();
    let undo = c.app().history.len();
    let text = r#"
{"scroll": {"at": {"pane": "editor"}, "delta": [0, -3000]}, "comment": "the cards leave the view"}
{"key": "Ctrl+F"}
{"wait": {"until": {"target": {"label": "Find a node", "role": "search"}, "focused": true}}, "timeout": 5}
{"type": "smooth twice"}
{"wait": {"until": {"label": "Smooth twice"}}, "timeout": 5}
{"wait": {"until": {"state": "/panels/sidebar/nodes/current", "eq": "preset:smooth_twice"}}, "timeout": 5}
{"key": "Enter"}
{"wait": {"until": {"state": "/panels/sidebar/nodes/query", "eq": ""}}, "timeout": 5}
"#;
    let mut r = runner(text, d.path());
    let (code, h) = drive_at(&ctx, &mut c, &mut r, 2000, (1600.0, 1000.0));
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    for _ in 0..2 {
        frame(&ctx, &mut c, window_of(1600.0, 1000.0));
    }
    // the new card came into the view of the graph
    let last = c.app().selection.primary().expect("the last node");
    let reg = HitRegistry::frame(&ctx);
    let pane = reg.pane("editor").expect("graph pane").rect;
    let card = reg.node(last.0).expect("the new card is drawn").rect;
    assert!(pane.expand(0.5).contains_rect(card), "{card:?} in {pane:?}");
    let g = &c.app().doc.project.graph;
    assert_eq!(g.nodes.len(), nodes + 2);
    assert_eq!(c.app().history.len(), undo + 1, "one undo step");
    assert_eq!(c.app().history.undo_label(), Some("Add Smooth twice"));
    let last = c
        .app()
        .selection
        .primary()
        .expect("the chain's last node is selected");
    assert_eq!(g.nodes[&last].type_id, "trial.blur");
    // the selected node 1 feeds the chain's first node
    let first = NodeId(last.0 - 1);
    assert!(
        g.edges
            .iter()
            .any(|e| e.from.node == NodeId(1) && e.to.node == first)
    );
    assert!(
        g.edges
            .iter()
            .any(|e| e.from.node == first && e.to.node == last)
    );
}

/// M2.5 HA2: after frame all on a graph larger than the graph pane at the title zoom, the status
/// bar (not the graph pane) says so and how to zoom out; zooming in clears it.
#[test]
fn the_status_bar_says_when_the_graph_is_larger_than_the_view() {
    use terrane_app_core::automation::state_json;
    use terrane_core::graph::{Edge, NodeDoc, NodeId, PortRef};
    use terrane_panel_graph::canvas::LARGER_NOTICE;
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    let mut p = Project::new("Wide");
    let mut prev = p.graph.add_node(NodeDoc::new("trial.noise"));
    for i in 1..60usize {
        let mut n = NodeDoc::new("trial.blur");
        n.pos = [(i / 4) as f32 * 260.0, (i % 4) as f32 * 170.0];
        let id = p.graph.add_node(n);
        p.graph
            .connect(Edge {
                from: PortRef::new(prev, "height"),
                to: PortRef::new(id, "height"),
                slot: 0,
            })
            .expect("test wire");
        prev = id;
    }
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    c.app_mut().viewed = Some(PortRef::new(NodeId(30), "height"));
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let notices = |c: &mut terrane_app_core::core::AppCore| {
        state_json(c, false)["panels"]["statusbar"]["notices"].clone()
    };
    let in_status = |ctx: &Context| {
        let hit = HitRegistry::frame(ctx);
        let bar = hit.pane("statusbar").expect("status bar").rect;
        hit.by_label(LARGER_NOTICE)
            .map(|e| bar.contains_rect(e.rect))
    };
    // frame all with the pointer over the graph
    let editor = HitRegistry::frame(&ctx).pane("editor").expect("graph").rect;
    let mut raw = window();
    raw.events.push(egui::Event::PointerMoved(editor.center()));
    frame(&ctx, &mut c, raw);
    let script = r#"{"key": "F"}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/panels/graph/framed", "eq": "larger"}, {"state": "/panels/graph/zoom", "eq": 50}]}}
"#;
    let mut r = runner(script, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 200);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    assert_eq!(notices(&mut c), serde_json::json!([LARGER_NOTICE]));
    assert_eq!(
        in_status(&ctx),
        Some(true),
        "the notice is in the status bar"
    );
    // Ctrl + over the graph changes the view: the notice goes
    let mut r = runner(
        r#"{"key": "Ctrl+="}
{"wait": {"frames": 3}}
{"assert": {"state": "/panels/graph/notice", "eq": null}}
"#,
        d.path(),
    );
    let (code, h) = drive(&ctx, &mut c, &mut r, 200);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    assert_eq!(notices(&mut c), serde_json::json!([]));
    assert_eq!(in_status(&ctx), None);
}

/// Spec 6: a toolbar button takes a click on the full 44 pt height of the bar, also in the
/// band above and below its drawn frame. The band is not a HitRegistry target or a focus stop.
#[test]
fn a_toolbar_button_takes_a_click_on_the_full_height_of_the_bar() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = landscape(d.path(), &ctx, (1600.0, 1000.0));
    let reg = HitRegistry::frame(&ctx);
    let bar = reg.pane("toolbar").expect("toolbar pane").rect;
    assert!((bar.height() - 44.0).abs() < 1.0, "bar {bar:?}");
    let in_bar = |reg: &HitRegistry| {
        reg.entries()
            .iter()
            .find(|e| e.label == "Inspector" && bar.contains(e.rect.center()))
            .expect("Inspector button of the toolbar")
            .rect
    };
    let button = in_bar(&reg);
    assert!(button.height() < 40.0, "the frame is smaller than the bar");
    for y in [button.center().y, bar.top() + 1.5, bar.bottom() - 1.5] {
        let before = c.app().ui.inspector_visible;
        let at = egui::pos2(button.center().x, y);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
            vec![],
            vec![],
        ] {
            let mut raw = window_of(1600.0, 1000.0);
            raw.events = events;
            frame(&ctx, &mut c, raw);
        }
        assert_ne!(
            c.app().ui.inspector_visible,
            before,
            "a click at y {y} toggles"
        );
    }
    // the bands are no HitRegistry targets: the button keeps its own rect
    let reg = HitRegistry::frame(&ctx);
    assert_eq!(in_bar(&reg), button);
}

/// The `import` probe of the last frame.
fn import_probe(c: &mut terrane_app_core::core::AppCore) -> serde_json::Value {
    c.extensions()
        .get::<terrane_app_core::automation::probes::ScriptProbes>()
        .and_then(|p| p.get("import").cloned())
        .unwrap_or(serde_json::Value::Null)
}

/// "Add to this document" is for the document that was open when the import started: when
/// another document opens while the file is read, the import is not added to it; the sheet asks.
#[test]
fn an_import_read_while_another_document_opens_asks_instead_of_adding() {
    use terrane_app_core::action::Action;
    use terrane_app_core::import::ImportInto;
    use terrane_app_core::state::document::Document;
    let png = repo_tests().join("fixtures/m4/import/terraces8.png");
    // The read must still run after the frame that starts it: try again if it was too fast.
    for _ in 0..20 {
        let d = tempfile::tempdir().expect("temp dir");
        let ctx = egui::Context::default();
        let mut c = core(d.path(), registry());
        frame(&ctx, &mut c, window());
        c.app_mut().queue(Action::ImportPath {
            path: png.clone(),
            into: ImportInto::Add,
        });
        // the action is run at the end of a frame, the panel takes it in the next one
        for _ in 0..3 {
            if import_probe(&mut c)["busy"] == serde_json::json!(true) {
                break;
            }
            frame(&ctx, &mut c, window());
        }
        if import_probe(&mut c)["busy"] != serde_json::json!(true) {
            continue;
        }
        c.app_mut().replace_document(Document::new("Opened"));
        c.app_mut().doc.mark_dirty();
        let t0 = std::time::Instant::now();
        while import_probe(&mut c)["busy"] == serde_json::json!(true) {
            assert!(t0.elapsed().as_secs() < 30, "the read finishes");
            std::thread::sleep(std::time::Duration::from_millis(5));
            frame(&ctx, &mut c, window());
        }
        for _ in 0..10 {
            frame(&ctx, &mut c, window());
        }
        assert_eq!(import_probe(&mut c)["asking"], serde_json::json!(true));
        assert_eq!(c.app().doc.project.name, "Opened");
        assert!(c.app().doc.project.graph.nodes.is_empty(), "nothing added");
        return;
    }
    panic!("the read always finished in the frame that started it");
}
