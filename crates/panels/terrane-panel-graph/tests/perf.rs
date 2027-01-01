//! Performance of the canvas (plan 4): a 300-node graph must take under 3 ms of UI time per frame
//! in a release build; in debug builds the number is reported, not gated.
//!
//! `cargo test --release -p terrane-panel-graph --test perf -- --nocapture`
//!
//! UI time = the panel's `canvas_ui` (layout, hit testing, culling, painting into egui shapes),
//! measured by the panel's own timer over 60 frames with the pointer moving over the canvas. The
//! whole egui pass and egui's tessellation of the canvas are reported beside it (they are egui's
//! cost, shared with every other panel, and not part of the gate).

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use egui::{Context, Event, RawInput, Rect, pos2, vec2};
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::engine_bridge::Backend;
use terrane_app_core::failure::{self, CardRun};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::error::NodeError;
use terrane_core::eval::request::EvalError;
use terrane_core::graph::{Edge, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_graph::GraphPanel;
use terrane_panel_graph::card_preview::PreviewModes;
use terrane_panel_graph::model::Geometry;
use terrane_panel_graph::perf::{BUDGET_MS, gated, percentile};
use terrane_panel_graph::tidy::tidy;
use terrane_panel_graph::view::View;
use terrane_ui_kit::theme::{Theme, ThemeSettings};
use terrane_ui_kit::tokens::GraphColors;

const TYPES: [&str; 4] = ["t.chain", "trial.blur", "trial.place", "t.chain"];

/// 300 nodes in 20 columns: chains along each row and a wire from every 3rd node to the next row.
fn graph() -> Project {
    let mut p = Project::new("Perf");
    let g = &mut p.graph;
    let mut ids = Vec::new();
    for i in 0..300 {
        let mut n = NodeDoc::new(TYPES[i % TYPES.len()]);
        n.pos = [(i % 20) as f32 * 224.0, (i / 20) as f32 * 144.0];
        ids.push(g.add_node(n));
    }
    let src = g.add_node(NodeDoc::new("t.source"));
    let link = |g: &mut terrane_core::graph::GraphDoc, a: NodeId, b: NodeId, port: &str| {
        let _ = g.connect(Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, port),
            slot: 0,
        });
    };
    for (i, id) in ids.iter().enumerate() {
        if i % 20 == 0 {
            link(g, src, *id, "height");
        } else {
            link(g, ids[i - 1], *id, "height");
        }
        if i % 3 == 0 && i + 21 < ids.len() {
            link(g, *id, ids[i + 21], "fx.mask");
        }
    }
    p
}

/// 300 nodes after Tidy layout: a chain along each of the 15 rows, and into every card from the
/// 3rd column on a wire that comes from another row and skips 1 to 12 columns.
fn skipping_graph(reg: &Registry) -> Project {
    let mut p = Project::new("Perf, long wires");
    let g = &mut p.graph;
    for i in 0..300 {
        let mut n = NodeDoc::new(TYPES[i % TYPES.len()]);
        n.pos = [(i % 20) as f32 * 224.0, (i / 20) as f32 * 144.0];
        g.add_node(n);
    }
    let mut link = |a: usize, b: usize, port: &str| {
        g.connect(Edge {
            from: PortRef::new(NodeId(a as u64), "height"),
            to: PortRef::new(NodeId(b as u64), port),
            slot: 0,
        })
        .expect("a wire");
    };
    for i in 0..300 {
        let (row, col) = (i / 20, i % 20);
        if col > 0 {
            link(i - 1, i, "height");
        }
        if col >= 2 {
            let back = 2 + (i * 7) % 12;
            let from = (row * 4 + 3 + col) % 15 * 20 + col.saturating_sub(back);
            link(from, i, "fx.mask");
        }
    }
    let previews = PreviewModes::default();
    for (id, pos) in tidy(&Geometry::new(g, reg, &previews), None) {
        g.nodes.get_mut(&id).expect("node").pos = pos;
    }
    p
}

/// The view of the nodes above the grid of cards.
const ABOVE: View = View {
    pan: vec2(0.0, -200.0),
    zoom: 1.0,
};

struct Run {
    name: &'static str,
    panel_ms: f64,
    panel_p90: f64,
    pass_ms: f64,
    tess_ms: f64,
    nodes: usize,
    wires: usize,
    text: bool,
}

/// `drag`: a card moves on every frame, so the paths of the wires are made again each time.
fn measure(name: &'static str, view: Option<View>, drag: bool, skips: bool) -> Run {
    measure_with(name, view, drag, skips, None, GraphColors::Standard)
}

/// With `selected`, a source without wires is selected that can connect to three other cards.
/// `Some(true)`: a value of it changes on every frame, as when the user drags its slider.
fn measure_with(
    name: &'static str,
    view: Option<View>,
    drag: bool,
    skips: bool,
    selected: Option<bool>,
    graph_colors: GraphColors,
) -> Run {
    let mut reg = common::registry(true);
    terrane_pack_trial::register(&mut reg);
    let mut app = AppState::new(Arc::new(reg));
    let project = if skips {
        skipping_graph(app.registry())
    } else {
        graph()
    };
    let mut project = project;
    let mut source = NodeId(0);
    if selected.is_some() {
        let mut add = |t: &str, x: f32, y: f32| {
            let mut n = NodeDoc::new(t);
            n.pos = [x, y];
            project.graph.add_node(n)
        };
        source = add("t.source", 32.0, -170.0);
        for i in 0..3 {
            add("t.chain", 480.0 + 224.0 * i as f32, -170.0);
        }
    }
    app.doc = Document::from_project(project, None);
    if selected.is_some() {
        app.selection.select(source);
    }
    assert!(app.doc.project.graph.nodes.len() >= 300);
    let ctx = Context::default();
    let settings = ThemeSettings {
        graph_colors,
        ..ThemeSettings::default()
    };
    Theme::resolve(settings, None).apply(&ctx);
    let mut panel = GraphPanel::new();
    // a large editor pane (the Main layout at 1920 x 1200 with the editor pulled up), so that the
    // framed view shows all 300 cards at 25 %
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 640.0));
    let mut pass = Vec::new();
    let mut tess = Vec::new();
    let mut panel_ms = Vec::new();
    for f in 0..90 {
        if f == 2
            && let Some(v) = view
        {
            panel.set_view(v);
        }
        let mut raw = RawInput {
            screen_rect: Some(screen),
            time: Some(f as f64 / 60.0),
            ..Default::default()
        };
        raw.events.push(Event::PointerMoved(pos2(
            100.0 + (f * 9 % 900) as f32,
            60.0 + (f * 7 % 300) as f32,
        )));
        if drag {
            let to = [
                448.0 + (f % 40) as f32 * 16.0,
                320.0 + (f % 7) as f32 * 16.0,
            ];
            let edit = Edit::MoveNodes(vec![(NodeId(42), to)]);
            app.commit(Transaction::new("Move nodes").with(edit))
                .expect("the card moves");
        }
        let changes = selected == Some(true);
        if changes {
            let edit = Edit::SetParam {
                node: source,
                param: "amount".into(),
                value: Some(ParamValue::Float(f as f64)),
            };
            app.commit(Transaction::new("Set").with(edit))
                .expect("the value changes");
        }
        let built = panel.routes().built();
        let t0 = Instant::now();
        let out = ctx.run_ui(raw, |ui| panel.canvas_ui(ui, &mut app));
        let t1 = Instant::now();
        assert_eq!(
            panel.routes().built() > built,
            drag || changes || f == 0,
            "frame {f}"
        );
        let mut out = out;
        let shapes = std::mem::take(&mut out.shapes);
        let _ = ctx.tessellate(shapes, out.pixels_per_point);
        let t2 = Instant::now();
        out.textures_delta.clear();
        if f >= 30 {
            pass.push((t1 - t0).as_secs_f64() * 1000.0);
            tess.push((t2 - t1).as_secs_f64() * 1000.0);
            if let Some(ms) = panel.timer().last() {
                panel_ms.push(ms);
            }
        }
    }
    if skips {
        let g = &app.doc.project.graph;
        let lanes = |r: &&terrane_panel_graph::route::Route| r.points().len() / 2 - 1;
        let around = panel.routes().wires_of(&g.edges).map(|(_, r)| r);
        let lanes: usize = around.filter(|r| r.has_lanes()).map(|r| lanes(&r)).sum();
        println!("{name}: {} wires, {lanes} lanes", g.edges.len());
        assert!(lanes > 800, "the wires need lanes: {lanes}");
    }
    if selected.is_some() {
        assert_eq!(panel.ghosts().len(), 3, "{:?}", panel.ghosts());
        // the pointer passes over ports, and each of these is asked for once
        println!(
            "{name}: {} times suggestions made",
            panel.suggestions_made()
        );
        assert!(panel.suggestions_made() < 30, "not on each frame");
    }
    let s = panel.stats();
    Run {
        name,
        panel_ms: percentile(&panel_ms, 0.5).unwrap_or(f64::NAN),
        panel_p90: percentile(&panel_ms, 0.9).unwrap_or(f64::NAN),
        pass_ms: percentile(&pass, 0.5).unwrap_or(f64::NAN),
        tess_ms: percentile(&tess, 0.5).unwrap_or(f64::NAN),
        nodes: s.nodes,
        wires: s.wires,
        text: s.text,
    }
}

#[test]
fn a_300_node_graph_stays_under_3_ms_of_ui_time_per_frame() {
    let runs = [
        // frame all stops at the title zoom (50 %) since HA2; the whole graph at 25 % is now a
        // manual zoom
        measure(
            "all at 25 %",
            Some(View {
                pan: vec2(-200.0, -200.0),
                zoom: 0.25,
            }),
            false,
            false,
        ),
        measure(
            "zoom 50 %",
            Some(View {
                pan: vec2(0.0, 0.0),
                zoom: 0.5,
            }),
            false,
            false,
        ),
        measure(
            "zoom 100 %",
            Some(View {
                pan: vec2(0.0, 0.0),
                zoom: 1.0,
            }),
            false,
            false,
        ),
        measure(
            "card moves, 50 %",
            Some(View {
                pan: vec2(0.0, 0.0),
                zoom: 0.5,
            }),
            true,
            false,
        ),
        measure(
            "long wires, still",
            Some(View {
                pan: vec2(0.0, 0.0),
                zoom: 0.5,
            }),
            false,
            true,
        ),
        // wires that go around cards: each one gets its lanes again on every frame
        measure(
            "long wires, moves",
            Some(View {
                pan: vec2(0.0, 0.0),
                zoom: 0.5,
            }),
            true,
            true,
        ),
        // the suggestions of the selected node with their ghost wires
        measure_with(
            "selected, still",
            Some(ABOVE),
            false,
            false,
            Some(false),
            GraphColors::Standard,
        ),
        measure_with(
            "selected, slider",
            Some(ABOVE),
            false,
            false,
            Some(true),
            GraphColors::Standard,
        ),
    ];
    let build = if gated() { "release" } else { "debug" };
    println!(
        "graph canvas, 301 nodes, {build} build (budget {BUDGET_MS} ms, gated in release only)"
    );
    println!(
        "view             drawn nodes  wires  text  canvas median  p90     egui pass  tessellate"
    );
    for r in &runs {
        println!(
            "{:<16} {:>11}  {:>5}  {:<5} {:>9.3} ms  {:>6.3}  {:>6.3} ms  {:>7.3} ms",
            r.name, r.nodes, r.wires, r.text, r.panel_ms, r.panel_p90, r.pass_ms, r.tess_ms
        );
    }
    assert!(runs[0].nodes >= 300, "the 25 % view draws every card");
    assert!(!runs[0].text, "text hidden at 25 %");
    assert!(runs[2].nodes < 80, "culling at 100 %");
    if gated() {
        for r in &runs {
            assert!(
                r.panel_ms < BUDGET_MS,
                "{}: {:.3} ms >= {BUDGET_MS} ms",
                r.name,
                r.panel_ms
            );
        }
    }
}

/// The two looks of the graph in turns, so that a busy computer slows both.
#[test]
fn the_neon_colors_cost_little_more_than_the_standard_colors() {
    for zoom in [0.25, 0.5, 1.0] {
        let pan = if zoom < 0.5 { -200.0 } else { 0.0 };
        let view = Some(View {
            pan: vec2(pan, pan),
            zoom,
        });
        let mut best = [(f64::MAX, f64::MAX); 2];
        for _ in 0..3 {
            for (colors, b) in GraphColors::ALL.into_iter().zip(&mut best) {
                let r = measure_with(colors.label(), view, false, false, None, colors);
                *b = (b.0.min(r.panel_ms), b.1.min(r.tess_ms));
            }
        }
        for (colors, (panel, tess)) in GraphColors::ALL.iter().zip(best) {
            println!("zoom {zoom}: {colors:?} canvas {panel:.3} ms, tessellate {tess:.3} ms");
            assert!(!gated() || panel < BUDGET_MS, "{colors:?}: {panel:.3} ms");
        }
    }
}

/// The user takes a wire: the frame in which the drag starts finds where the wire fits in the whole
/// graph, and the next frames only draw that. Both ends of the long chains, so that the walks over
/// the graph are as long as they can be, and a wire that is picked up from an input.
#[test]
fn a_held_wire_stays_in_the_budget() {
    let mut runs = Vec::new();
    for (name, node, port) in [
        ("first of a row", 0, "out:height"),
        ("end of a row", 19, "out:height"),
        ("picked up", 10, "in:height"),
    ] {
        let mut reg = common::registry(true);
        terrane_pack_trial::register(&mut reg);
        let mut app = AppState::new(Arc::new(reg));
        let project = skipping_graph(app.registry());
        let at = project.graph.nodes[&NodeId(node)].pos;
        app.doc = Document::from_project(project, None);
        let ctx = Context::default();
        terrane_ui_kit::theme::Theme::dark().apply(&ctx);
        let mut panel = GraphPanel::new();
        let mut frame = |panel: &mut GraphPanel, events: Vec<Event>| -> f64 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 640.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| panel.canvas_ui(ui, &mut app));
            out.textures_delta.clear();
            panel.timer().last().unwrap_or(f64::NAN)
        };
        frame(&mut panel, vec![]);
        panel.set_view(View {
            pan: vec2(at[0] - 600.0, at[1] - 300.0),
            zoom: 0.5,
        });
        frame(&mut panel, vec![]);
        frame(&mut panel, vec![]);
        let hits = terrane_ui_kit::hit::HitRegistry::frame(&ctx);
        let from = hits.port(node, port).expect("the port").rect.center();
        frame(&mut panel, vec![Event::PointerMoved(from)]);
        let press = Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut panel, vec![press]);
        let mut held = Vec::new();
        for f in 0..60 {
            let to = pos2(100.0 + (f * 19 % 900) as f32, 60.0 + (f * 7 % 300) as f32);
            held.push(frame(&mut panel, vec![Event::PointerMoved(to)]));
        }
        // the slowest of the first frames has the start of the drag
        let start = held[..3].iter().copied().fold(0.0, f64::max);
        let median = percentile(&held[3..], 0.5).unwrap_or(f64::NAN);
        println!("held wire, {name}: start {start:.3} ms, then {median:.3} ms");
        runs.push((name, start, median));
    }
    if gated() {
        for (name, start, median) in runs {
            assert!(median < BUDGET_MS, "{name}: {median:.3} ms");
            // one frame of 60 in a second
            assert!(start < 16.0, "{name}: the drag starts in {start:.3} ms");
        }
    }
}

/// Every card has failed or waits for a failed one: the reasons are made in each frame, so they
/// must be cheap.
#[test]
fn failed_cards_stay_in_the_budget() {
    let mut reg = common::registry(true);
    terrane_pack_trial::register(&mut reg);
    let mut app = AppState::new(Arc::new(reg));
    app.doc = Document::from_project(skipping_graph(app.registry()), None);
    let g = &app.doc.project.graph;
    let ids: Vec<NodeId> = g.nodes.keys().copied().collect();
    let run = CardRun {
        res: 256,
        backend: Backend::Cpu,
        at: SystemTime::now(),
        since: Instant::now(),
    };
    let mut failures = BTreeMap::new();
    for (i, id) in ids.iter().enumerate() {
        let error = NodeError::Failed("cannot open `a.png` (os error 2)".into());
        let node = if i % 2 == 0 { *id } else { ids[i - 1] };
        let error = EvalError::Node { node, error };
        failure::add_card_failure(&mut failures, g, app.registry(), *id, &error, run);
    }
    let ctx = Context::default();
    terrane_ui_kit::theme::Theme::dark().apply(&ctx);
    let mut panel = GraphPanel::new();
    let frame = |panel: &mut GraphPanel, app: &mut AppState| -> f64 {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 640.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| panel.canvas_ui(ui, app));
        out.textures_delta.clear();
        panel.timer().last().unwrap_or(f64::NAN)
    };
    // the first frame of a document writes the failures of its pictures: there are none
    frame(&mut panel, &mut app);
    app.ui.card_failures = failures;
    panel.set_view(View {
        pan: vec2(-20.0, -20.0),
        zoom: 0.5,
    });
    frame(&mut panel, &mut app);
    let times: Vec<f64> = (0..60).map(|_| frame(&mut panel, &mut app)).collect();
    let shown = terrane_ui_kit::hit::HitRegistry::frame(&ctx)
        .all_by_label(failure::TITLE)
        .len();
    assert!(shown > 50, "{shown} reasons");
    let median = percentile(&times, 0.5).unwrap_or(f64::NAN);
    println!("{shown} failed cards at 50 %: {median:.3} ms");
    if gated() {
        assert!(median < BUDGET_MS, "{median:.3} ms");
    }
}

/// The target of a menu that was closed asks for no suggestions while a card moves.
#[test]
fn a_closed_card_menu_makes_no_suggestions() {
    let mut reg = common::registry(true);
    terrane_pack_trial::register(&mut reg);
    let mut app = AppState::new(Arc::new(reg));
    app.doc = Document::from_project(graph(), None);
    let ctx = Context::default();
    let mut panel = GraphPanel::new();
    let frame = |app: &mut AppState, panel: &mut GraphPanel, events: Vec<Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 640.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| panel.canvas_ui(ui, app));
        out.textures_delta.clear();
    };
    frame(&mut app, &mut panel, vec![]);
    panel.set_view(View {
        pan: vec2(0.0, 0.0),
        zoom: 1.0,
    });
    let at = pos2(80.0, 10.0);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, &mut panel, vec![Event::PointerMoved(at)]);
    frame(&mut app, &mut panel, vec![button(true)]);
    frame(&mut app, &mut panel, vec![button(false)]);
    frame(&mut app, &mut panel, vec![]);
    assert!(app.selection.primary().is_some(), "the menu of a card");
    assert!(panel.suggestions_made() > 0);
    let escape = Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, &mut panel, vec![escape]);
    app.selection.clear();
    frame(&mut app, &mut panel, vec![Event::PointerGone]);
    let before = panel.suggestions_made();
    for i in 0..10 {
        let edit = Edit::MoveNodes(vec![(NodeId(42), [448.0 + 16.0 * i as f32, 320.0])]);
        app.commit(Transaction::new("Move nodes").with(edit))
            .expect("the card moves");
        frame(&mut app, &mut panel, vec![]);
    }
    assert_eq!(panel.suggestions_made(), before);
}
