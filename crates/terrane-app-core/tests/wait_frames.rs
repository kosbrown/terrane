//! The window is drawn while Terrane works, also when nothing moves and the 3D view is not
//! drawn, and it rests when the work ends.

#[path = "common/gate_nodes.rs"]
mod gate_nodes;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use egui::{Context, RawInput, Rect, ViewportId, pos2, vec2};
use gate_nodes::{OPEN, SERIAL};
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::registry::Registry;
use terrane_ui_kit::hit::HitRegistry;
use terrane_ui_kit::pace::WORK_FRAME;

const WAIT: Duration = Duration::from_secs(30);

/// One pass without input; the delay until the next pass that egui asks for.
fn pass(ctx: &Context, core: &mut AppCore) -> Duration {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
        ..RawInput::default()
    };
    let mut out = ctx.run_ui(input, |ui| core.ui(ui, &GpuHandles::none()));
    out.textures_delta.clear();
    out.viewport_output[&ViewportId::ROOT].repaint_delay
}

/// Passes until egui asks for no other one.
fn rest(ctx: &Context, core: &mut AppCore) {
    let end = Instant::now() + WAIT;
    while pass(ctx, core) != Duration::MAX {
        assert!(Instant::now() < end, "the window does not rest");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The shell with the gate nodes and the graph over the whole centre.
fn graph_only() -> (Context, AppCore) {
    let mut r = Registry::new();
    gate_nodes::register(&mut r);
    let host = HostInfo {
        no_animations: true,
        ..HostInfo::default()
    };
    let mut state = AppState::new(Arc::new(r));
    state.prefs.preview.res_cap = 256;
    let prefs = state.prefs.clone();
    state.bridge.set_prefs(&prefs.perf, &prefs.preview);
    let mut core = AppCore::shell(host).with_state(state);
    let ctx = Context::default();
    core.app_mut().queue_id("view.maximize_graph");
    rest(&ctx, &mut core);
    let panes = HitRegistry::frame(&ctx);
    assert!(panes.pane("viewport").is_none(), "the 3D view is not drawn");
    (ctx, core)
}

fn open_graph(core: &mut AppCore, nodes: usize) {
    let mut d = Document::new("t");
    d.project.graph = gate_nodes::graph(nodes).0;
    core.app_mut().replace_document(d);
}

#[test]
fn frames_come_while_a_preview_runs_and_end_with_it() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    OPEN.store(0, Ordering::SeqCst);
    let (ctx, mut core) = graph_only();
    open_graph(&mut core, 1);
    // the pass that sends the request, and each pass while the node is held
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        let delay = pass(&ctx, &mut core);
        assert!(delay <= WORK_FRAME, "{delay:?}");
        assert!(!core.app().bridge.is_idle());
        std::thread::sleep(Duration::from_millis(10));
    }
    // the mouse does not move, so without the preview's wake the next frame is 33 ms away
    let (tx, rx) = std::sync::mpsc::channel();
    ctx.set_request_repaint_callback(move |r| {
        let _ = tx.send(r.delay);
    });
    OPEN.store(1000, Ordering::SeqCst);
    assert!(rx.recv_timeout(WAIT).expect("a wake") < WORK_FRAME);
    let until = Instant::now() + WAIT;
    while !core.app().bridge.is_idle() {
        assert!(Instant::now() < until);
        assert!(pass(&ctx, &mut core) <= WORK_FRAME);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(core.app().bridge.latest().is_some());
    // the pass that took the end asked for another one; then the window rests
    let after: Vec<Duration> = (0..3).map(|_| pass(&ctx, &mut core)).collect();
    assert_eq!(after[2], Duration::MAX, "{after:?}");
}

#[test]
fn frames_come_while_a_file_is_saved() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    OPEN.store(1000, Ordering::SeqCst);
    let (ctx, mut core) = graph_only();
    let dir = tempfile::tempdir().expect("folder");
    let path = dir.path().join("a.terrane");
    core.app_mut().queue(Action::SaveTo(path.clone()));
    // nobody moves the mouse: only the delays that the app asks for give a pass
    let end = Instant::now() + WAIT;
    while core.app().doc.path.as_ref() != Some(&path) {
        assert!(Instant::now() < end);
        let delay = pass(&ctx, &mut core);
        assert_ne!(delay, Duration::MAX, "the answer would wait for the mouse");
        std::thread::sleep(delay);
    }
    assert!(path.exists());
}
