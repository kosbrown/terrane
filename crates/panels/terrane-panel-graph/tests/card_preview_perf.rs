//! Frame budget of the card previews (HL19): 60 cards with previews, all drawn with text at the
//! title zoom (50 %), must stay under the canvas budget of plan 4 ([`BUDGET_MS`], the frame
//! budget the HIG pass checks) in a release build; in debug builds the number is reported.
//!
//! `cargo test --release -p terrane-panel-graph --test card_preview_perf -- --nocapture`
//!
//! The pictures are made first (by the panel's own background job, with the trial pack); the
//! timed frames then only draw them. The test also checks that the UI thread never evaluated:
//! the timed frames run while no job is busy, and the slowest frame that waited for the job is
//! reported beside them.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Context, Event, RawInput, Rect, pos2, vec2};
use terrane_app_core::edits::Transaction;
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_panel_graph::GraphPanel;
use terrane_panel_graph::card_preview::{PreviewMode, PreviewModes};
use terrane_panel_graph::perf::{BUDGET_MS, gated, percentile};
use terrane_panel_graph::view::View;

/// Previewed cards (plan HL19).
const CARDS: usize = 60;
/// Cards per row on the canvas.
const COLUMNS: usize = 10;
/// Longest wait for the pictures, seconds.
const READY_TIMEOUT_S: u64 = 300;

/// 30 noise -> blur pairs in rows of ten, every card previewed in one of the five modes.
fn project() -> (Project, Vec<NodeId>) {
    let mut p = Project::new("Card previews");
    let mut ids = Vec::new();
    for i in 0..CARDS {
        let t = if i % 2 == 0 {
            "trial.noise"
        } else {
            "trial.blur"
        };
        let mut n = NodeDoc::new(t);
        n.pos = [(i % COLUMNS) as f32 * 224.0, (i / COLUMNS) as f32 * 240.0];
        if t == "trial.noise" {
            n.params
                .set("seed", terrane_core::params::ParamValue::Seed(i as u64));
        }
        ids.push(p.graph.add_node(n));
    }
    for pair in ids.chunks(2) {
        p.graph
            .connect(Edge {
                from: PortRef::new(pair[0], "height"),
                to: PortRef::new(pair[1], "height"),
                slot: 0,
            })
            .expect("wire");
    }
    (p, ids)
}

fn frame(ctx: &Context, panel: &mut GraphPanel, app: &mut AppState, f: usize, screen: Rect) {
    let mut raw = RawInput {
        screen_rect: Some(screen),
        time: Some(f as f64 / 60.0),
        ..Default::default()
    };
    raw.events.push(Event::PointerMoved(pos2(
        100.0 + (f * 9 % 900) as f32,
        60.0 + (f * 7 % 300) as f32,
    )));
    let mut out = ctx.run_ui(raw, |ui| panel.canvas_ui(ui, app));
    let shapes = std::mem::take(&mut out.shapes);
    let _ = ctx.tessellate(shapes, out.pixels_per_point);
    out.textures_delta.clear();
}

#[test]
fn sixty_cards_with_previews_stay_within_the_frame_budget() {
    let mut reg = common::registry(false);
    terrane_pack_trial::register(&mut reg);
    let mut app = AppState::new(Arc::new(reg));
    let (p, ids) = project();
    app.doc = Document::from_project(p, None);
    let mut modes = PreviewModes::default();
    for (i, id) in ids.iter().enumerate() {
        modes = modes.with(&[*id], Some(PreviewMode::ALL[i % PreviewMode::ALL.len()]));
    }
    app.commit(Transaction::new("Card preview").with(modes.store()))
        .expect("modes");
    let ctx = Context::default();
    terrane_ui_kit::theme::Theme::dark().apply(&ctx);
    let mut panel = GraphPanel::new();
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
    panel.set_view(View {
        pan: vec2(20.0, 20.0),
        zoom: 0.5,
    });

    // make the pictures: frames run while the background job works
    let end = Instant::now() + Duration::from_secs(READY_TIMEOUT_S);
    let mut waiting_ms: Vec<f64> = Vec::new();
    let mut f = 0;
    loop {
        frame(&ctx, &mut panel, &mut app, f, screen);
        waiting_ms.extend(panel.timer().last());
        f += 1;
        let probe = panel.card_previews().probe(&app);
        let ready = probe["nodes"]
            .as_object()
            .is_some_and(|m| m.len() == CARDS && m.values().all(|v| v["ready"] == true));
        if ready && !panel.card_previews().busy() {
            break;
        }
        assert!(Instant::now() < end, "pictures not ready: {probe}");
        std::thread::sleep(Duration::from_millis(10));
    }

    let mut drawn_ms = Vec::new();
    for g in 0..90 {
        frame(&ctx, &mut panel, &mut app, f + g, screen);
        if g >= 30 {
            drawn_ms.extend(panel.timer().last());
        }
    }
    assert!(!panel.card_previews().busy(), "no job ran while timing");
    let stats = panel.stats();
    let median = percentile(&drawn_ms, 0.5).unwrap_or(f64::NAN);
    let p90 = percentile(&drawn_ms, 0.9).unwrap_or(f64::NAN);
    let waiting = percentile(&waiting_ms, 1.0).unwrap_or(f64::NAN);
    let build = if gated() { "release" } else { "debug" };
    println!(
        "{CARDS} previewed cards, {build} build: drawn {} cards, text {}; canvas median \
         {median:.3} ms, p90 {p90:.3} ms (budget {BUDGET_MS} ms); slowest frame while the job \
         ran {waiting:.3} ms over {} frames",
        stats.nodes,
        stats.text,
        waiting_ms.len()
    );
    assert!(stats.nodes >= CARDS, "every previewed card is drawn");
    assert!(stats.text, "at the title zoom the previews are drawn");
    if gated() {
        assert!(median < BUDGET_MS, "{median:.3} ms >= {BUDGET_MS} ms");
    }
}
