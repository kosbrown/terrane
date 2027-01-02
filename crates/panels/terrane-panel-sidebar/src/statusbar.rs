//! The status bar (plan 4): state, preview time, cache use, the compute chip (thread count, GPU
//! adapter name or CPU, a warning mark after a GPU fallback; a click opens Settings >
//! Performance), issues, the build state, the tool, the messages panels post as
//! [`StatusNotices`] (the graph's "larger than the view" after frame all, M2.5 HA2), and the
//! single-letter keys of the focused pane. Between them are the squares of a running preview when
//! Settings > Appearance > Calculation progress says so. It also hosts the window overlays (Welcome sheet, coach marks, file drop), because the
//! status bar is drawn in every layout (see [`crate::overlays`]).

use egui::{Align, Color32, CornerRadius, Layout, Rect, Sense, Stroke, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::panel::{AppCtx, MouseHelp, Panel, PanelId, Slot, StatusNotices};
use terrane_app_core::squares::{self, FrameSquares};
use terrane_app_core::state::AppState;
use terrane_app_core::state::prefs::ProgressPlace;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::focus_ring;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::tooltip::tooltip;

use crate::overlays::Overlays;
use crate::util::{key_hint, key_hint_width};

/// Panel id of the status bar.
pub const PANEL_ID: PanelId = PanelId("statusbar");
/// HitRegistry label of the compute chip.
pub const COMPUTE_LABEL: &str = "Compute";

/// The page Settings should open on (read by the settings panel, A11).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsPage(pub Option<String>);

/// HitRegistry label of the "Issues N" button (its value is N).
pub const ISSUES_LABEL: &str = "Issues";

/// The button that opens the Debug window again; it also shows that debug mode is on.
pub const DEBUG_LABEL: &str = "Debug";
const DEBUG_TIP: &str = "Open the Debug window.";

/// A click on "Issues N" asked for the Issues popover (drawn by the shell panel, A11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IssuesRequested;

/// The compute chip's text: "CPU · 4 threads", "GPU <adapter> · 4 threads", with " !" after a
/// GPU fallback in this session.
pub fn compute_chip(gpu: &GpuHandles, threads: u32, fallback: bool) -> String {
    let dev = match &gpu.compute {
        Some(c) if c.usable() => format!("GPU {}", c.adapter()),
        _ => "CPU".to_string(),
    };
    let t = if threads == 1 { "thread" } else { "threads" };
    let mark = if fallback { " \u{26a0}" } else { "" };
    format!("{dev} \u{b7} {threads} {t}{mark}")
}

/// The handles the compute chip describes: without the compute executor while the preview
/// cannot use it (setting CPU only, or GPU compute switched off for the session after device
/// losses), so the chip says "CPU" then (M1 verify threads-gpu).
pub fn shown_compute(app: &AppState, gpu: &GpuHandles) -> GpuHandles {
    let mut g = gpu.clone();
    if !app.bridge.gpu_in_use() {
        g.compute = None;
    }
    g
}

/// A GPU fallback happened in this session (a node's last plan fell back to the CPU).
pub fn had_fallback(app: &AppState) -> bool {
    app.bridge.statuses().values().any(|s| s.fallback.is_some())
}

/// The state word.
pub fn state_word(app: &AppState, gpu: &GpuHandles) -> &'static str {
    if gpu.device_lost.is_some() {
        "Graphics device lost"
    } else if app.bridge.build_running() {
        "Building"
    } else if !app.bridge.is_idle() {
        "Computing"
    } else {
        "Ready"
    }
}

/// "3.3 s" / "120 ms".
pub fn format_ms(ms: f64) -> String {
    if ms >= 1000.0 {
        format!("{:.1} s", ms / 1000.0)
    } else {
        format!("{ms:.0} ms")
    }
}

/// "512 MB" / "2.1 GB".
pub fn format_bytes(b: u64) -> String {
    let mb = b as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

/// The single-letter keys (and a few chords) of a pane, as `(keys, meaning)`.
pub fn pane_keys(pane: &str) -> &'static [(&'static str, &'static str)] {
    match pane {
        "viewport" => &[
            ("V", "navigate"),
            ("W", "move"),
            ("P", "path"),
            ("B", "paint"),
            ("G", "region"),
            ("F", "frame"),
        ],
        "editor" => &[
            ("Tab", "add node"),
            ("F", "frame"),
            ("Delete", "delete"),
            ("Ctrl+L", "tidy"),
            ("Ctrl+E", "bypass"),
        ],
        "sidebar" => &[
            ("Ctrl+F", "search"),
            ("Enter", "insert"),
            ("V", "navigate"),
            ("F", "frame"),
        ],
        "inspector" => &[("V", "navigate"), ("F1", "node help"), ("Ctrl+Z", "undo")],
        _ => &[("V", "navigate"), ("F", "frame"), ("Ctrl+B", "build")],
    }
}

/// The panes of [`pane_keys`]; the last stands for all others.
const KEY_PANES: [&str; 5] = ["viewport", "editor", "sidebar", "inspector", ""];
/// Before each hint, between two hints and between the pieces of one.
const HINT_SPACE: f32 = 6.0;
const HINT_GAP: f32 = 4.0;
const HINT_PIECE_GAP: f32 = 3.0;
/// The least space between the mouse help and the key hints.
const HELP_SPACE: f32 = 16.0;

/// The key hints of `pane` in a right-to-left row: only the first ones that fit beside the texts
/// at the left, so a long message never runs into them.
fn key_hints(ui: &mut Ui, pane: &str) {
    let all = pane_keys(pane);
    let mut room = ui.available_width() - HELP_SPACE;
    let fits = all.iter().take_while(|hint| {
        room -= hint_width(ui, hint);
        room >= 0.0
    });
    let fits = fits.count();
    // right to left: draw the hints reversed so they read left to right
    for (k, what) in all[..fits].iter().rev() {
        ui.add_space(HINT_SPACE);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = HINT_PIECE_GAP;
            key_hint(ui, k, what);
        });
    }
}

fn hint_width(ui: &Ui, (k, what): &(&str, &str)) -> f32 {
    HINT_SPACE + key_hint_width(ui, k, what, HINT_PIECE_GAP) + HINT_GAP
}

/// The width that the key hints of `pane` take at the right end of the bar.
fn hints_width(ui: &Ui, pane: &str) -> f32 {
    pane_keys(pane)
        .iter()
        .map(|hint| hint_width(ui, hint))
        .sum()
}

/// How the mouse moves the camera, if the bar has the space for it before the key hints, which
/// are `keys` wide.
fn mouse_help(ui: &mut Ui, help: &str, keys: f32) {
    let font = TextRole::Caption.font();
    let color = tokens(ui.ctx()).text_secondary;
    let text = ui.painter().layout_no_wrap(help.into(), font, color);
    let gap = ui.spacing().item_spacing.x;
    if text.size().x + gap + HELP_SPACE + keys <= ui.available_width() {
        ui.label(text).hit(ui, help, HitRole::Label);
    }
}

/// The focused pane: the pane under the pointer, else the pane chosen with F6.
pub fn focused_pane(ctx: &egui::Context, app: &AppState) -> String {
    let hover = ctx.pointer_hover_pos();
    hover
        .and_then(|p| {
            HitRegistry::frame(ctx)
                .by_role(HitRole::Pane)
                .into_iter()
                .find(|e| e.rect.contains(p))
                .and_then(|e| e.pane.clone())
        })
        .unwrap_or_else(|| app.ui.pane_name().to_string())
}

/// The texts of the panel messages live in this pass (posted in it or the previous one).
pub fn live_notices(n: &StatusNotices, ctx: &egui::Context) -> Vec<String> {
    n.live(ctx.cumulative_pass_nr())
        .into_iter()
        .map(|(_, m)| m.to_string())
        .collect()
}

/// The status bar panel.
#[derive(Default)]
pub struct StatusBarPanel {
    overlays: Overlays,
}

impl StatusBarPanel {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Panel for StatusBarPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        "Status"
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t = tokens(ui.ctx());
        let ctx = ui.ctx().clone();
        let state = state_word(cx.app, cx.gpu);
        let fallback = had_fallback(cx.app);
        let shown = shown_compute(cx.app, cx.gpu);
        let chip = compute_chip(&shown, cx.app.bridge.effective_threads(), fallback);
        let issues = cx.app.bridge.issues().len();
        let pane = focused_pane(&ctx, cx.app);
        let notices = live_notices(cx.ext.get_or_default::<StatusNotices>(), &ctx);
        let help = cx
            .ext
            .get_or_default::<MouseHelp>()
            .live(ctx.cumulative_pass_nr());
        let mut parts = vec![state.to_string()];
        if let Some(ms) = cx.app.bridge.preview_ms() {
            parts.push(format!("Preview {}", format_ms(ms)));
        }
        parts.push(format!(
            "Cache {}",
            format_bytes(cx.app.bridge.cache_bytes())
        ));
        // rows here are 18 px; egui's horizontal rows would otherwise take the control height
        ui.spacing_mut().interact_size.y = 16.0;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let text = parts.join(" \u{b7} ");
            let r = ui.label(TextRole::Caption.rich(&text).color(t.text_secondary));
            r.hit(ui, state, HitRole::Label);
            let r = chip_button(ui, &chip, fallback);
            let why = if fallback {
                "A node fell back to the CPU; open Settings > Performance"
            } else {
                "Threads and compute: open Settings > Performance"
            };
            let r = tooltip(r, why, Some("Ctrl ,"));
            HitRegistry::register(
                ui.ctx(),
                terrane_ui_kit::hit::HitEntry::from_response(COMPUTE_LABEL, HitRole::Button, &r)
                    .with_value(chip.clone()),
            );
            if r.clicked() {
                cx.ext.insert(SettingsPage(Some("performance".into())));
                cx.app.queue(Action::Settings);
            }
            let issue_text = format!("Issues {issues}");
            if issues_button(ui, &issue_text, issues).clicked() {
                cx.ext.insert(IssuesRequested);
            }
            if let Some(debug) = &mut cx.app.debug
                && text_button(ui, "debug", DEBUG_LABEL, t.text_secondary, DEBUG_TIP)
                    .hit(ui, DEBUG_LABEL, HitRole::Button)
                    .clicked()
            {
                debug.window_open = true;
            }
            let tool = format!("Tool: {}", cx.app.ui.tool.label());
            let r = ui.label(TextRole::Caption.rich(&tool).color(t.text_secondary));
            // the tooltip has the help also while the bar is too narrow for it
            if let Some(help) = help {
                tooltip(r, help, None);
            }
            for n in &notices {
                ui.add_space(6.0);
                ui.label(TextRole::Caption.rich(n).color(t.warn))
                    .hit(ui, n, HitRole::Label);
            }
            let squares = cx.ext.get_or_default::<FrameSquares>();
            let taken = squares.0.is_some() && squares.1 == ProgressPlace::StatusBar;
            if let Some(help) = help.filter(|_| pane == "viewport" && !taken) {
                mouse_help(ui, help, hints_width(ui, &pane));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = HINT_GAP;
                let right = ui.max_rect().right();
                key_hints(ui, &pane);
                // the space between the texts and the widest keys of all panes, so the squares
                // do not move when the pointer goes to another pane
                let widest = KEY_PANES.map(|p| hints_width(ui, p)).into_iter();
                let mut free = ui.available_rect_before_wrap();
                free.max.x = free.max.x.min(right - widest.fold(0.0, f32::max));
                let moving = !cx.host.no_animations && ui.style().animation_time > 0.0;
                let now = moving.then(|| cx.app.clock());
                squares::draw_in_status(ui, cx.ext.get_or_default::<FrameSquares>(), free, now);
            });
        });
        cx.ext.get_or_default::<ScriptProbes>().set(
            "statusbar",
            serde_json::json!({
                "state": state,
                "compute": chip,
                "fallback": fallback,
                "issues": issues,
                "pane": pane,
                "keys": pane_keys(&pane).iter().map(|(k, _)| *k).collect::<Vec<_>>(),
                "notices": notices,
            }),
        );
        self.overlays.ui(&ctx, cx);
    }
}

/// The panel that receives Help > Welcome (A1 forwards `Action::Welcome` to the panel id
/// `welcome`). It draws nothing; the status bar's overlay host shows the sheet.
pub struct WelcomeInbox;

/// Panel id of the Welcome inbox.
pub const WELCOME_ID: PanelId = PanelId("welcome");

impl Panel for WelcomeInbox {
    fn id(&self) -> PanelId {
        WELCOME_ID
    }
    fn title(&self) -> &str {
        "Welcome"
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}
}

/// The panel that receives Help > Tutorials... and the tutorial actions (`help.start_lesson`,
/// `tutorial.next` and the others; A1 forwards them to the panel id `tutorial`). It draws
/// nothing; the status bar's overlay host shows the card and the Tutorials window.
pub struct TutorialInbox;

/// Panel id of the tutorial inbox.
pub const TUTORIAL_ID: PanelId = PanelId("tutorial");

impl Panel for TutorialInbox {
    fn id(&self) -> PanelId {
        TUTORIAL_ID
    }
    fn title(&self) -> &str {
        "Tutorial"
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}
}

/// "Issues N" as a button (A11); opens the Issues popover.
fn issues_button(ui: &mut Ui, text: &str, count: usize) -> egui::Response {
    let t = tokens(ui.ctx());
    let color = if count > 0 { t.warn } else { t.text_secondary };
    let tip = "Show the issues of the preview";
    let r = text_button(ui, "issues", text, color, tip);
    HitRegistry::register(
        ui.ctx(),
        terrane_ui_kit::hit::HitEntry::from_response(ISSUES_LABEL, HitRole::Button, &r)
            .with_value(count.to_string()),
    );
    r
}

/// A button of text in the 18 px row, with a click target the bar's full height so it stays at
/// least the minimum target.
fn text_button(ui: &mut Ui, id: &str, text: &str, color: Color32, tip: &str) -> egui::Response {
    let t = tokens(ui.ctx());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), TextRole::Caption.font(), color);
    let size = egui::vec2(galley.size().x + 8.0, ui.available_height());
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let target = Rect::from_center_size(
        rect.center(),
        egui::vec2(size.x.max(metrics::MIN_TARGET), metrics::MIN_TARGET),
    );
    let r = ui.interact(target, ui.scope_id().with(id), Sense::click());
    if r.hovered() {
        let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
        ui.painter().rect_filled(rect, radius, t.row_hover);
    }
    focus_ring(ui, rect, &r);
    let at = egui::pos2(rect.left() + 4.0, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(at, galley, color);
    tooltip(r, tip, None).accessible_name(text)
}

/// The compute chip: icon and text in the 18 px row of the status bar. Its click target spans
/// the bar's full height (26 px) so it stays at least the minimum target.
fn chip_button(ui: &mut Ui, text: &str, warn: bool) -> egui::Response {
    let t = tokens(ui.ctx());
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        TextRole::Caption.font(),
        if warn { t.warn } else { t.text_secondary },
    );
    let icon = 14.0;
    let w = 6.0 + icon + 4.0 + galley.size().x + 6.0;
    let h = ui.available_height().max(galley.size().y);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    let target = Rect::from_center_size(rect.center(), egui::vec2(w, h.max(metrics::MIN_TARGET)));
    let r = ui.interact(target, ui.scope_id().with("compute-chip"), Sense::click());
    let back = rect.expand2(egui::vec2(0.0, 2.0));
    if r.hovered() || warn {
        let fill = if r.hovered() { t.row_hover } else { t.panel };
        let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
        ui.painter().rect_filled(back, radius, fill);
        if warn {
            let stroke = Stroke::new(metrics::BORDER, t.warn);
            ui.painter()
                .rect_stroke(back, radius, stroke, egui::StrokeKind::Inside);
        }
    }
    focus_ring(ui, back, &r);
    let ir = Rect::from_center_size(
        egui::pos2(rect.left() + 6.0 + icon * 0.5, rect.center().y),
        egui::vec2(icon, icon),
    );
    terrane_ui_kit::icons::paint(ui, ir, Icon::Cpu, icon, t.text_secondary);
    let tp = egui::pos2(ir.right() + 4.0, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(tp, galley, t.text_secondary);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_of_the_hints_is_the_width_they_take() {
        let ctx = egui::Context::default();
        let mut seen = 0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for pane in KEY_PANES {
                let layout = Layout::right_to_left(Align::Center);
                ui.allocate_ui_with_layout(egui::vec2(1500.0, 20.0), layout, |ui| {
                    ui.spacing_mut().item_spacing.x = HINT_GAP;
                    let right = ui.max_rect().right();
                    key_hints(ui, pane);
                    let took = right - ui.available_rect_before_wrap().right();
                    let width = hints_width(ui, pane);
                    assert!((took - width).abs() < 1.0, "{pane}: {took} {width}");
                    seen += 1;
                });
            }
        });
        out.textures_delta.clear();
        assert!(seen >= KEY_PANES.len());
    }

    /// The help shows only when it does not come near the key hints, and only while the
    /// viewport still posts it.
    #[test]
    fn the_mouse_help_needs_its_space() {
        const HELP: &str = "Drag to orbit";
        let ctx = egui::Context::default();
        let mut shown = Vec::new();
        for width in [1200.0, 340.0] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                HitRegistry::begin_pass(ui.ctx());
                ui.set_width(width);
                ui.horizontal(|ui| mouse_help(ui, HELP, 300.0));
            });
            out.textures_delta.clear();
            shown.push(HitRegistry::frame(&ctx).by_label(HELP).is_some());
        }
        assert_eq!(shown, [true, false]);
        let help = MouseHelp(Some((HELP, 7)));
        assert_eq!((help.live(8), help.live(9)), (Some(HELP), None));
        assert_eq!(MouseHelp::default().live(0), None);
    }

    #[test]
    fn texts_and_keys() {
        let gpu = GpuHandles::none();
        assert_eq!(compute_chip(&gpu, 4, false), "CPU \u{b7} 4 threads");
        assert_eq!(compute_chip(&gpu, 1, true), "CPU \u{b7} 1 thread \u{26a0}");
        assert_eq!(format_ms(3300.0), "3.3 s");
        assert_eq!(format_ms(120.4), "120 ms");
        assert_eq!(format_bytes(512 * 1024 * 1024), "512 MB");
        assert_eq!(format_bytes(2254857830), "2.1 GB");
        assert_eq!(pane_keys("viewport")[0], ("V", "navigate"));
        assert!(pane_keys("editor").iter().any(|(k, _)| *k == "Tab"));
        assert_eq!(pane_keys("other").len(), 3);
        let app = AppState::default();
        assert_eq!(state_word(&app, &gpu), "Ready");
        let mut lost = GpuHandles::none();
        lost.device_lost = Some("x".into());
        assert_eq!(state_word(&app, &lost), "Graphics device lost");
        assert!(!had_fallback(&app));
        let ctx = egui::Context::default();
        assert_eq!(focused_pane(&ctx, &app), "viewport");
        let s = StatusBarPanel::new();
        assert_eq!(
            (s.id(), s.slot(), s.title()),
            (PANEL_ID, Slot::StatusBar, "Status")
        );
        let w = WelcomeInbox;
        assert_eq!(
            (w.id(), w.slot(), w.title()),
            (WELCOME_ID, Slot::StatusBar, "Welcome")
        );
        assert_eq!(SettingsPage::default().0, None);
        let t = TutorialInbox;
        assert_eq!(
            (t.id(), t.slot(), t.title()),
            (TUTORIAL_ID, Slot::StatusBar, "Tutorial")
        );
    }

    /// M1 verify threads-gpu: the chip says CPU when the setting is CPU only or the session
    /// switched GPU compute off, even though a usable adapter exists.
    #[test]
    fn the_compute_chip_follows_the_setting_and_the_session() {
        use std::sync::Arc;
        use terrane_app_core::ctx::ComputeHandles;
        use terrane_core::eval::backend::MockExecutor;
        use terrane_core::gpu::registry::GpuRegistry;
        use terrane_core::gpu::types::ComputePolicy;
        let mut gpu = GpuHandles::none();
        gpu.compute = Some(ComputeHandles::new(
            Arc::new(MockExecutor::discrete()),
            Arc::new(GpuRegistry::new()),
        ));
        let mut app = AppState::default();
        app.bridge.set_compute(gpu.compute.as_ref());
        let chip = |app: &AppState| compute_chip(&shown_compute(app, &gpu), 3, false);
        assert_eq!(chip(&app), "GPU mock discrete \u{b7} 3 threads");
        let mut perf = app.prefs.perf.clone();
        perf.compute = ComputePolicy::CpuOnly;
        app.bridge.set_prefs(&perf, &app.prefs.preview);
        assert_eq!(chip(&app), "CPU \u{b7} 3 threads");
        perf.compute = ComputePolicy::Auto;
        app.bridge.set_prefs(&perf, &app.prefs.preview);
        let doc = app.doc.clone();
        let setup = app.bridge.opts(&doc).compute.expect("setup");
        setup.session.switch_off_session();
        assert_eq!(chip(&app), "CPU \u{b7} 3 threads");
    }

    #[test]
    fn key_hints_without_room_are_left_out() {
        let ctx = egui::Context::default();
        let mut free = Vec::new();
        for width in [80.0, 200.0, 300.0, 900.0_f32] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let row = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, 20.0));
                let layout = Layout::right_to_left(Align::Center);
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(row).layout(layout));
                ui.spacing_mut().item_spacing.x = HINT_GAP;
                key_hints(ui, "viewport");
                free.push((ui.available_width(), width - hints_width(ui, "viewport")));
            });
            out.textures_delta.clear();
        }
        assert!(free.iter().all(|f| f.0 >= HELP_SPACE), "{free:?}");
        let (left, all) = *free.last().expect("the wide bar");
        assert!(
            (left - all).abs() < 1.0,
            "the wide bar has all hints: {free:?}"
        );
    }
}
