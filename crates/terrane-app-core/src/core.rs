//! AppCore::ui (plan 2.8). Owner: A0.
//!
//! [`AppCore`] is the whole app as egui sees it, without eframe or wgpu types. A host (the eframe
//! window or the kittest host in `terrane-app`) creates it with the registered panels, calls
//! [`AppCore::ui`] once per frame with the root `Ui` and the frame's [`GpuHandles`], then takes
//! the [`HostRequests`] (viewport size, screenshot, close).
//!
//! The layout is the Main screen of the mockup: menu bar and toolbar on top, sidebar left
//! (240, 200-360), inspector right (300, 260-420), the centre split into the viewport (top) and
//! the Graph / Stack editor (bottom, tabs), status bar at the bottom. Slots whose panel has not
//! landed show a [`PlaceholderPanel`]. Each slot registers its rectangle as a `Pane` in the
//! `HitRegistry` (pane names from [`Slot::pane`]).
//!
//! Device loss (plan 2.10): when [`GpuHandles::device_lost`] is set, the core autosaves once
//! through its [`Autosave`] and shows a banner that asks for a restart.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use egui::{
    Align, Color32, CornerRadius, Event, Frame, FullOutput, Layout, Margin, Rect, Sense, Stroke, Ui,
};
use serde_json::{Value, json};
use terrane_core::project::format::{Project, autosave_dir, autosave_path};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::pace;
use terrane_ui_kit::press::click_pending;
use terrane_ui_kit::theme::controls::{self, Button, IconButton, key_cap};
use terrane_ui_kit::theme::{Theme, ThemeSettings, tokens};
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::banner::Banner;
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::popup_menu::PopupMenu;
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::toast::Toasts;
use terrane_ui_kit::widgets::toolbar_overflow::{ToolItem, toolbar};

use crate::action::Action;
use crate::ctx::{DEVICE_LOST_MESSAGE, GpuHandles, HostInfo, HostRequests};
use crate::file_browser::{BrowserOutcome, FileBrowser, FileChoice};
use crate::keymap::{KeyContext, Keymap};
use crate::layout::{self, LibraryShown};
use crate::native_dialog::{self, DialogStage, NativeAnswer};
use crate::panel::{
    AppCtx, Extensions, FileDialogs, Panel, PanelId, PlaceholderPanel, Slot, ToastEvents,
};
use crate::squares::{self, FrameSquares};
use crate::state::prefs::UiPrefs;
use crate::state::{AppState, FileRequest};

/// Product name in the window title.
pub const APP_NAME: &str = "Terrane";

/// The answer shown for a control whose behaviour has not landed yet.
pub const NOT_AVAILABLE: &str = "Not available yet.";
/// Height of the graph header (the Graph / Stack tab strip with the graph's own items).
pub const EDITOR_HEADER_H: f32 = 36.0;

/// Writes an emergency copy of the open document (used after a device loss; A1 plugs in the
/// real document and the 60 s timer).
pub trait Autosave {
    /// Write the copy; returns the file written.
    fn autosave(&mut self, reason: &str) -> Result<PathBuf, String>;
}

/// Autosave of a [`Project`] into the autosave folder (`$XDG_STATE_HOME/terrane/autosave`, or
/// `dir` when given).
pub struct ProjectAutosave {
    pub project: Project,
    pub dir: Option<PathBuf>,
}

impl ProjectAutosave {
    /// An empty "Untitled" project into the default folder.
    pub fn untitled() -> Self {
        Self {
            project: Project::default(),
            dir: None,
        }
    }
}

impl Autosave for ProjectAutosave {
    fn autosave(&mut self, _reason: &str) -> Result<PathBuf, String> {
        let dir = self.dir.clone().or_else(autosave_dir).ok_or_else(|| {
            "no autosave folder: neither XDG_STATE_HOME nor HOME is set".to_string()
        })?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let path = autosave_path(&dir, &self.project.name);
        self.project
            .save(&path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(path)
    }
}

/// What happened after a device loss.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceLostState {
    /// The loss message (driver or simulation).
    pub message: Option<String>,
    /// The autosave result: the file written or the error.
    pub autosave: Option<Result<PathBuf, String>>,
}

/// One AccessKit node of the last frame, for `--dump-ui`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessNode {
    pub role: String,
    pub label: String,
}

/// Collects the AccessKit labels of each frame (installed by [`AppCore::enable_accesskit`]).
struct AccessKitCapture {
    out: Arc<Mutex<Vec<AccessNode>>>,
}

impl egui::plugin::Plugin for AccessKitCapture {
    fn debug_name(&self) -> &'static str {
        "terrane-accesskit-capture"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut FullOutput) {
        let Some(update) = &output.platform_output.accesskit_update else {
            return;
        };
        let mut nodes: Vec<AccessNode> = update
            .nodes
            .iter()
            .filter_map(|(_, n)| {
                n.label().map(|l| AccessNode {
                    role: format!("{:?}", n.role()),
                    label: l.to_string(),
                })
            })
            .collect();
        nodes.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.role.cmp(&b.role)));
        if let Ok(mut o) = self.out.lock() {
            *o = nodes;
        }
    }
}

/// The app without its host.
pub struct AppCore {
    panels: Vec<Box<dyn Panel>>,
    host: HostInfo,
    theme: ThemeSettings,
    theme_applied: Option<(ThemeSettings, Option<egui::Theme>)>,
    requests: HostRequests,
    toasts: Toasts,
    ext: Extensions,
    files: FileDialogs,
    tabs: BTreeMap<Slot, PanelId>,
    lost: DeviceLostState,
    autosave: Box<dyn Autosave>,
    access: Option<Arc<Mutex<Vec<AccessNode>>>>,
    document: String,
    frames: u64,
    /// A1: document, undo, selection, prefs, engine bridge, action queue.
    app: AppState,
    keymap: Keymap,
    custom_autosave: bool,
    /// The editor tab of the state last selected (`None` before the first frame).
    synced_tab: Option<&'static str>,
    /// The appearance prefs last copied into `theme` (`None`: copy them at the next frame).
    synced_look: Option<UiPrefs>,
    /// A2: the automation's virtual clock (seconds) for the next frame, instead of the wall
    /// clock.
    virtual_clock: Option<f64>,
    /// Whether egui wanted the keyboard at the end of the last frame (a widget had focus).
    /// egui drops focus on Escape before the panels run, so the key belongs to that widget.
    typing_last_frame: bool,
    /// Whether a text field had focus at the end of the last frame (see `typing_last_frame`).
    text_field_last_frame: bool,
    /// What the properties panel showed when its extra width was measured (selection, tab).
    grow_key: Option<(Option<terrane_core::graph::NodeId>, &'static str)>,
    /// Work ran at the end of the last frame ([`AppCore::keep_frames_coming`]).
    waited: bool,
}

impl AppCore {
    /// A core with `panels` (in registration order) for `host`. Slots without a panel get a
    /// [`PlaceholderPanel`].
    pub fn new(mut panels: Vec<Box<dyn Panel>>, host: HostInfo) -> Self {
        for (slot, id, title, key) in PLACEHOLDERS {
            if !panels.iter().any(|p| p.slot() == slot) {
                let mut p = PlaceholderPanel::new(id, title, slot);
                if let Some(k) = key {
                    p = p.with_shortcut(k);
                }
                panels.push(Box::new(p));
            }
        }
        let mut tabs = BTreeMap::new();
        for p in &panels {
            tabs.entry(p.slot()).or_insert(p.id());
        }
        Self {
            panels,
            host,
            theme: ThemeSettings::default(),
            theme_applied: None,
            requests: HostRequests::default(),
            toasts: Toasts::new(),
            ext: Extensions::new(),
            files: FileDialogs::default(),
            tabs,
            lost: DeviceLostState::default(),
            autosave: Box::new(ProjectAutosave::untitled()),
            access: None,
            document: "Untitled".into(),
            frames: 0,
            app: AppState::default(),
            keymap: Keymap::new(),
            custom_autosave: false,
            synced_tab: None,
            synced_look: None,
            virtual_clock: None,
            typing_last_frame: false,
            text_field_last_frame: false,
            grow_key: None,
            waited: false,
        }
        .with_panel_list()
    }

    /// The A0 shell: every slot with its placeholder, the viewport slot showing the host's
    /// offscreen image, and the status bar.
    pub fn shell(host: HostInfo) -> Self {
        Self::new(shell_panels(), host)
    }

    /// Replace the autosave target.
    pub fn with_autosave(mut self, autosave: Box<dyn Autosave>) -> Self {
        self.custom_autosave = true;
        self.autosave = autosave;
        self
    }

    /// Theme settings (applied at the start of the next frame). They stay until the appearance
    /// prefs change or [`AppCore::with_state`] brings new prefs.
    pub fn set_theme(&mut self, settings: ThemeSettings) {
        self.theme = settings;
        self.synced_look = Some(self.app.prefs.ui.appearance());
    }

    pub fn theme(&self) -> ThemeSettings {
        self.theme
    }

    pub fn host(&self) -> &HostInfo {
        &self.host
    }

    /// Shared panel state.
    pub fn extensions(&mut self) -> &mut Extensions {
        &mut self.ext
    }

    /// Toasts (background events).
    pub fn toasts(&mut self) -> &mut Toasts {
        &mut self.toasts
    }

    /// Frames drawn so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// The ids of the panels in registration order.
    pub fn panel_ids(&self) -> Vec<PanelId> {
        self.panels.iter().map(|p| p.id()).collect()
    }

    /// The selected tab of a slot.
    pub fn selected_tab(&self, slot: Slot) -> Option<PanelId> {
        self.tabs.get(&slot).copied()
    }

    /// Select the tab `id` (ignored if no panel has that id).
    pub fn select_tab(&mut self, id: PanelId) {
        if let Some(p) = self.panels.iter().find(|p| p.id() == id) {
            self.tabs.insert(p.slot(), id);
        }
    }

    /// The document name shown in the window title.
    pub fn set_document_name(&mut self, name: impl Into<String>) {
        self.document = name.into();
        self.app.doc.project.name = self.document.clone();
    }

    /// `<document name> - Terrane` (plan 4).
    pub fn window_title(&self) -> String {
        self.app.doc.window_title()
    }

    /// What happened after a device loss.
    pub fn device_lost(&self) -> &DeviceLostState {
        &self.lost
    }

    /// Ask the host for a screenshot of the next frame.
    pub fn request_screenshot(&mut self, path: impl Into<PathBuf>) {
        self.requests.screenshot = Some(path.into());
    }

    /// Ask the host to close.
    pub fn request_close(&mut self) {
        self.requests.close = true;
    }

    /// Take the requests of the frames since the last call.
    pub fn take_requests(&mut self) -> HostRequests {
        std::mem::take(&mut self.requests)
    }

    /// Turn on the AccessKit tree (eframe builds it only on request, plan 2.8) and capture its
    /// labels for [`AppCore::dump_ui`]. Call once, before the first frame.
    pub fn enable_accesskit(&mut self, ctx: &egui::Context) {
        ctx.enable_accesskit();
        if self.access.is_none() {
            let out = Arc::new(Mutex::new(Vec::new()));
            ctx.add_plugin(AccessKitCapture { out: out.clone() });
            self.access = Some(out);
        }
        self.host.accesskit = true;
    }

    /// The AccessKit labels of the last finished frame (empty unless enabled).
    pub fn accesskit_nodes(&self) -> Vec<AccessNode> {
        self.access
            .as_ref()
            .and_then(|a| a.lock().ok().map(|v| v.clone()))
            .unwrap_or_default()
    }

    /// The UI dump: host facts, panels, the `HitRegistry` of the last frame and the AccessKit
    /// labels (`--dump-ui`).
    pub fn dump_ui(&self, ctx: &egui::Context, gpu: &GpuHandles) -> Value {
        let access: Vec<Value> = self
            .accesskit_nodes()
            .into_iter()
            .map(|n| json!({"role": n.role, "label": n.label}))
            .collect();
        json!({
            "title": self.window_title(),
            "frames": self.frames,
            "host": self.host,
            "renderer": gpu.renderer,
            "compute": gpu.compute_label(),
            "device_lost": self.lost.message,
            "autosave": self.lost.autosave.as_ref().map(|r| match r {
                Ok(p) => json!({"ok": p.display().to_string()}),
                Err(e) => json!({"error": e}),
            }),
            "panels": self.panels.iter().map(|p| json!({
                "id": p.id().as_str(),
                "title": p.title(),
                "slot": p.slot().pane(),
            })).collect::<Vec<_>>(),
            "hit": HitRegistry::frame(ctx).to_json(),
            "accesskit": access,
        })
    }

    /// One frame of the whole app into the root `ui`.
    pub fn ui(&mut self, ui: &mut Ui, gpu: &GpuHandles) {
        let start = self.app.debug.is_some().then(std::time::Instant::now);
        let ctx = ui.ctx().clone();
        if !self.app.bridge.has_wake() {
            self.app.bridge.set_wake(pace::waker(&ctx));
        }
        HitRegistry::begin_pass(&ctx);
        self.begin_frame_a1(&ctx, gpu);
        self.apply_theme(&ctx);
        self.handle_device_loss(gpu);
        self.tick_panels(&ctx, gpu);
        self.frames += 1;
        let t = tokens(&ctx);
        ui.painter().rect_filled(ui.max_rect(), 0.0, t.window);

        let bar = |fill: Color32| {
            Frame::new()
                .fill(fill)
                .inner_margin(Margin::symmetric(8, 4))
        };

        let r = egui::Panel::top("terrane-menubar")
            .exact_size(layout::MENU_BAR_H)
            .resizable(false)
            .frame(bar(chrome_fill(Slot::MenuBar, &t)).inner_margin(Margin::symmetric(8, 0)))
            .show_separator_line(false)
            .show(ui, |ui| self.slot_ui(ui, Slot::MenuBar, gpu, false));
        register_pane(&ctx, Slot::MenuBar, r.response.rect);
        let r = egui::Panel::top("terrane-toolbar")
            .exact_size(layout::TOOLBAR_H)
            .resizable(false)
            .frame(
                bar(chrome_fill(Slot::Toolbar, &t))
                    .stroke(Stroke::new(metrics::BORDER, t.separator)),
            )
            .show(ui, |ui| self.slot_ui(ui, Slot::Toolbar, gpu, false));
        register_pane(&ctx, Slot::Toolbar, r.response.rect);
        if self.lost.message.is_some() {
            egui::Panel::top("terrane-device-lost")
                .frame(bar(t.window).inner_margin(Margin::symmetric(12, 8)))
                .show_separator_line(false)
                .show(ui, |ui| {
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        self.device_lost_banner(ui)
                    })
                });
        }
        self.frame_squares(&ctx);
        let r = egui::Panel::bottom("terrane-statusbar")
            .exact_size(layout::STATUS_BAR_H)
            .resizable(false)
            .frame(
                bar(chrome_fill(Slot::StatusBar, &t))
                    .inner_margin(Margin::symmetric(8, 2))
                    .stroke(Stroke::new(metrics::BORDER, t.separator)),
            )
            .show(ui, |ui| self.slot_ui(ui, Slot::StatusBar, gpu, false));
        register_pane(&ctx, Slot::StatusBar, r.response.rect);
        self.panels_ui(ui, gpu);

        self.file_dialog(&ctx);
        self.end_frame_a1(&ctx);
        let events = self.toasts.show(&ctx, 34.0);
        if !events.is_empty() {
            // the panels see them in the next pass
            ctx.request_repaint();
        }
        self.ext.insert(ToastEvents(events));
        terrane_ui_kit::escape::end_pass(&ctx);
        self.typing_last_frame = ctx.egui_wants_keyboard_input();
        self.text_field_last_frame = ctx.text_edit_focused();
        if let Some(start) = start {
            let ms = start.elapsed().as_secs_f64() * 1e3;
            self.app.debug_frame(self.toasts.items(), gpu, ms);
        }
    }

    /// The squares of a running preview or build for this frame, before the first bar that can show them.
    fn frame_squares(&mut self, ctx: &egui::Context) {
        // a script and a dump see the state as it is
        let linger = !self.host.no_animations && !self.host.accesskit;
        let squares = self
            .app
            .bridge
            .node_squares(std::time::Instant::now(), linger);
        if squares.is_some() {
            // the squares move, and they can stay a moment after the preview; in a build the
            // processor is for the build
            let ms = if self.app.bridge.build_running() {
                100
            } else {
                33
            };
            ctx.request_repaint_after(std::time::Duration::from_millis(ms));
        }
        self.ext
            .insert(FrameSquares(squares, self.app.prefs.ui.progress_place));
    }

    /// The library (or its rail), the properties panel and the centre (viewport above the
    /// graph) by the plan of [`PanelLayout::plan`], with the edges the user drags.
    fn panels_ui(&mut self, ui: &mut Ui, gpu: &GpuHandles) {
        let ctx = ui.ctx().clone();
        let t = tokens(&ctx);
        let side = |m: i8| {
            Frame::new()
                .fill(t.panel)
                .inner_margin(Margin::same(m))
                .stroke(Stroke::new(metrics::BORDER, t.separator))
        };
        let area = ui.available_rect_before_wrap();
        // the properties panel grows for content that does not fit until the content changes
        let key = (self.app.selection.primary(), self.app.ui.inspector_tab);
        if self.grow_key != Some(key) {
            self.grow_key = Some(key);
            self.app.ui.layout.properties_grow = 0.0;
        }
        let ui_state = &self.app.ui;
        // a library action (Ctrl+F, Add node) while the library cannot show opens it
        if ui_state.layout.fit.library_forced
            && !ui_state.pane_shown("sidebar")
            && self.app.has_panel_actions(PanelId("sidebar"))
        {
            self.app.ui.layout.library_sheet = true;
        }
        // a pointer in use takes the menu keys back from the pane that F6 chose
        if ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_pressed()) {
            self.app.ui.pane_chosen = false;
        }
        let ui_state = &self.app.ui;
        let plan = ui_state.layout.plan(
            ui_state.sidebar_visible,
            ui_state.inspector_visible,
            area.width(),
            area.height(),
        );
        if !plan.library_forced {
            self.app.ui.layout.library_sheet = false;
        }
        self.app.ui.layout.fit = plan;
        let mut edges = Vec::new();
        match plan.library {
            LibraryShown::Open(w) => {
                let r = egui::Panel::left("terrane-sidebar")
                    .resizable(false)
                    .exact_size(w)
                    .frame(side(10))
                    .show(ui, |ui| self.slot_ui(ui, Slot::Sidebar, gpu, true));
                register_pane(&ctx, Slot::Sidebar, r.response.rect);
                edges.push(Edge::Library(r.response.rect));
            }
            LibraryShown::Rail => {
                let r = egui::Panel::left("terrane-library-rail")
                    .resizable(false)
                    .exact_size(layout::RAIL_W)
                    .frame(side(0).inner_margin(Margin::symmetric(0, 4)))
                    .show(ui, |ui| self.rail_ui(ui));
                register_pane(&ctx, Slot::Sidebar, r.response.rect);
            }
            LibraryShown::Hidden => {}
        }
        if let Some(w) = plan.properties {
            let r = egui::Panel::right("terrane-inspector")
                .resizable(false)
                .exact_size(w)
                .frame(side(12))
                .show(ui, |ui| {
                    let room = ui.max_rect().width();
                    self.slot_ui(ui, Slot::Inspector, gpu, true);
                    ui.min_rect().width() - room
                });
            if self.app.ui.layout.grow_properties(r.inner, w, area.width()) {
                ctx.request_repaint();
            }
            let rect = Rect::from_min_size(
                egui::pos2(area.right() - w, r.response.rect.top()),
                egui::vec2(w, r.response.rect.height()),
            );
            register_pane(&ctx, Slot::Inspector, rect);
            edges.push(Edge::Properties(rect));
        }
        let editor_frame = Frame::new()
            .fill(t.canvas)
            .stroke(Stroke::new(metrics::BORDER, t.separator));
        let centre = egui::CentralPanel::default()
            .frame(Frame::new().fill(t.canvas))
            .show(ui, |ui| match (plan.graph, plan.viewport) {
                (Some(h), true) => {
                    let r = egui::Panel::bottom("terrane-editor")
                        .resizable(false)
                        .exact_size(h)
                        .frame(editor_frame)
                        .show(ui, |ui| self.slot_ui(ui, Slot::Editor, gpu, true));
                    register_pane(&ctx, Slot::Editor, r.response.rect);
                    edges.push(Edge::Splitter(r.response.rect));
                    let r = egui::CentralPanel::default()
                        .frame(Frame::new().fill(t.canvas))
                        .show(ui, |ui| self.slot_ui(ui, Slot::Viewport, gpu, false));
                    register_pane(&ctx, Slot::Viewport, r.response.rect);
                }
                (Some(_), false) => {
                    let r = egui::CentralPanel::default()
                        .frame(editor_frame)
                        .show(ui, |ui| self.slot_ui(ui, Slot::Editor, gpu, true));
                    register_pane(&ctx, Slot::Editor, r.response.rect);
                    let moving = !self.host.no_animations && ui.style().animation_time > 0.0;
                    let now = moving.then(|| self.app.clock());
                    let frame = self.ext.get_or_default::<FrameSquares>();
                    squares::draw_over_graph(ui, frame, r.response.rect, now);
                }
                (None, _) => {
                    let r = egui::CentralPanel::default()
                        .frame(Frame::new().fill(t.canvas))
                        .show(ui, |ui| self.slot_ui(ui, Slot::Viewport, gpu, false));
                    register_pane(&ctx, Slot::Viewport, r.response.rect);
                }
            });
        let centre = centre.response.rect;
        if let Some(w) = plan.sheet {
            self.library_sheet_ui(&ctx, centre, w, gpu);
        }
        for e in edges {
            self.edge_ui(ui, e, area, centre);
        }
    }

    /// The collapsed library: one 44 x 44 pt button for each tab; a click opens the library on
    /// that tab.
    fn rail_ui(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (id, icon) in RAIL_TABS {
                let Some(info) = crate::action::info(id) else {
                    continue;
                };
                if ui
                    .add(IconButton::new(icon, info.label).size(RAIL_BUTTON))
                    .clicked()
                    && let Ok(a) = Action::from_id(id, &Value::Null)
                {
                    self.app.queue(a);
                }
            }
        });
    }

    /// The library as a sheet over the left of the centre, with a shadow (the window is too
    /// narrow for it as a panel).
    fn library_sheet_ui(&mut self, ctx: &egui::Context, centre: Rect, w: f32, gpu: &GpuHandles) {
        let t = tokens(ctx);
        let rect = Rect::from_min_size(centre.min, egui::vec2(w, centre.height()));
        let frame = Frame::new()
            .fill(t.panel)
            .inner_margin(Margin::same(10))
            .stroke(Stroke::new(metrics::BORDER, t.separator))
            .shadow(egui::Shadow {
                offset: [0, metrics::SHADOW_Y],
                blur: metrics::SHADOW_BLUR,
                spread: 0,
                color: Color32::from_black_alpha(metrics::SHADOW_ALPHA),
            });
        egui::Area::new(egui::Id::unique("terrane-library-sheet"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    let inner = rect.shrink(10.0);
                    ui.set_min_size(inner.size());
                    ui.set_max_size(inner.size());
                    self.slot_ui(ui, Slot::Sidebar, gpu, true);
                });
            });
        register_pane(ctx, Slot::Sidebar, rect);
    }

    /// One edge the user drags: the library's right edge, the properties panel's left edge or
    /// the splitter above the graph. A 12 pt band; a double click on the splitter gives the
    /// graph its default height. The new size is saved when the drag ends. Edges are not
    /// HitRegistry targets; the View menu and Ctrl+Alt keys are their keyboard path.
    fn edge_ui(&mut self, ui: &mut Ui, edge: Edge, area: Rect, centre: Rect) {
        let half = layout::EDGE_BAND * 0.5;
        let (band, id, cursor) = match edge {
            Edge::Library(r) => (
                Rect::from_x_y_ranges(r.right() - half..=r.right() + half, r.y_range()),
                "terrane-edge-library",
                egui::CursorIcon::ResizeHorizontal,
            ),
            Edge::Properties(r) => (
                Rect::from_x_y_ranges(r.left() - half..=r.left() + half, r.y_range()),
                "terrane-edge-properties",
                egui::CursorIcon::ResizeHorizontal,
            ),
            Edge::Splitter(r) => (
                Rect::from_x_y_ranges(r.x_range(), r.top() - half..=r.top() + half),
                "terrane-splitter",
                egui::CursorIcon::ResizeVertical,
            ),
        };
        let resp = ui.interact(band, egui::Id::unique(id), Sense::click_and_drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(cursor);
        }
        let layout = &mut self.app.ui.layout;
        if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            match edge {
                Edge::Library(_) => layout.set_library_w(p.x - area.left()),
                Edge::Properties(_) => {
                    layout.properties_grow = 0.0;
                    layout.set_properties_w(area.right() - p.x)
                }
                Edge::Splitter(_) => layout.set_graph_h(centre.bottom() - p.y, centre.height()),
            }
        }
        if let Edge::Splitter(r) = edge {
            if resp.double_clicked() {
                layout.graph_frac = None;
            }
            let t = tokens(ui.ctx());
            let (w, h) = layout::SPLITTER_HANDLE;
            let handle =
                Rect::from_center_size(egui::pos2(r.center().x, r.top()), egui::vec2(w, h));
            let fill = if resp.hovered() || resp.dragged() {
                t.accent
            } else {
                t.control_border
            };
            ui.painter()
                .rect_filled(handle, CornerRadius::same(3), fill);
        }
        if resp.drag_stopped() || resp.double_clicked() {
            crate::dispatch::save_prefs(&mut self.app);
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let mut settings = self.theme;
        if self.host.no_animations {
            settings.reduce_motion = true;
        }
        let key = (settings, ctx.system_theme());
        if self.theme_applied != Some(key) {
            Theme::resolve(settings, key.1).apply(ctx);
            if self.host.no_animations {
                ctx.global_style_mut(|s| s.animation_time = 0.0);
            }
            self.theme_applied = Some(key);
        }
    }

    fn handle_device_loss(&mut self, gpu: &GpuHandles) {
        if self.lost.message.is_none()
            && let Some(m) = &gpu.device_lost
        {
            let _ = self.save_after_loss(m);
        }
    }

    /// The app ends normally. The autosave goes away when the user agreed to that, or when the
    /// document has no changes; a window that the desktop closed asked nothing, so its work is
    /// saved for the next start. `discard`: a program drove this run.
    pub fn end_work(&mut self, discard: bool) {
        let app = &mut self.app;
        if discard || app.ui.quit || !app.doc.is_dirty() {
            app.autosave.discard();
        } else if let Err(e) = app.autosave.save_now(&app.doc) {
            crate::debug::log::line(crate::debug::log::Level::Warn, "autosave", || e);
        }
    }

    /// Autosave the document because the display device is lost; the same result at each call.
    pub fn save_after_loss(&mut self, message: &str) -> Result<PathBuf, String> {
        self.lost.message.get_or_insert_with(|| message.into());
        let saved = self.lost.autosave.get_or_insert_with(|| {
            if self.custom_autosave {
                self.autosave.autosave("graphics device lost")
            } else {
                let doc = &self.app.doc;
                let saved = self.app.autosave.save_now(doc);
                saved.or_else(|e| crate::state::autosave::save_elsewhere(doc).map_err(|_| e))
            }
        });
        saved.clone()
    }

    fn device_lost_banner(&mut self, ui: &mut Ui) {
        let saved = match &self.lost.autosave {
            Some(Ok(p)) => format!(" Your work was saved to {}.", p.display()),
            Some(Err(e)) => format!(" The autosave failed: {e}."),
            None => String::new(),
        };
        let r = Banner::new(Status::Error, format!("{DEVICE_LOST_MESSAGE}{saved}"))
            .action("Quit", controls::ButtonKind::Secondary)
            .show(ui);
        if r.action {
            self.requests.close = true;
        }
    }

    /// [`Panel::tick`] of every panel, drawn or not.
    fn tick_panels(&mut self, ctx: &egui::Context, gpu: &GpuHandles) {
        for panel in &mut self.panels {
            let mut cx = AppCtx {
                gpu,
                host: &self.host,
                requests: &mut self.requests,
                toasts: &mut self.toasts,
                ext: &mut self.ext,
                files: &mut self.files,
                app: &mut self.app,
            };
            panel.tick(ctx, &mut cx);
        }
    }

    /// Draw the panels of one slot; `tabs` shows a tab strip when the slot has several.
    fn slot_ui(&mut self, ui: &mut Ui, slot: Slot, gpu: &GpuHandles, tabs: bool) {
        let ids: Vec<usize> = (0..self.panels.len())
            .filter(|&i| self.panels[i].slot() == slot)
            .collect();
        if ids.is_empty() {
            return;
        }
        let mut current = self.tabs.get(&slot).copied();
        if tabs && ids.len() > 1 {
            let t = tokens(ui.ctx());
            let editor = slot == Slot::Editor;
            let header = Frame::new()
                .fill(if editor {
                    t.panel
                } else {
                    Color32::TRANSPARENT
                })
                .inner_margin(if editor {
                    Margin::symmetric(8, 4)
                } else {
                    Margin::ZERO
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // one row: the editor header is 36 pt with its margin
                    let row_h = if editor {
                        EDITOR_HEADER_H - 8.0
                    } else {
                        ui.spacing().interact_size.y
                    };
                    let row = egui::vec2(ui.available_width(), row_h);
                    let centred = egui::Layout::left_to_right(egui::Align::Center);
                    ui.allocate_ui_with_layout(row, centred, |ui| {
                        if editor {
                            ui.set_min_height(row_h);
                        }
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for &i in &ids {
                            let p = &self.panels[i];
                            let mut b = Button::new(p.title())
                                .dense(true)
                                .kind(controls::ButtonKind::Plain)
                                .selected(current == Some(p.id()));
                            if let Some(k) = p.shortcut() {
                                b = b.shortcut(k);
                            }
                            if ui.add(b).clicked() {
                                current = Some(p.id());
                            }
                        }
                        // the selected panel's own header items, at the right end
                        let shown = ids
                            .iter()
                            .copied()
                            .find(|&i| Some(self.panels[i].id()) == current)
                            .or_else(|| ids.first().copied());
                        if let Some(i) = shown {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let mut cx = AppCtx {
                                        gpu,
                                        host: &self.host,
                                        requests: &mut self.requests,
                                        toasts: &mut self.toasts,
                                        ext: &mut self.ext,
                                        files: &mut self.files,
                                        app: &mut self.app,
                                    };
                                    self.panels[i].header_ui(ui, &mut cx);
                                    // the space that is left between the tabs and the items
                                    let free = ui.available_rect_before_wrap();
                                    let moving =
                                        !self.host.no_animations && ui.style().animation_time > 0.0;
                                    let now = moving.then(|| self.app.clock());
                                    if editor {
                                        squares::draw_in_bar(
                                            ui,
                                            self.ext.get_or_default::<FrameSquares>(),
                                            free,
                                            self.app.ui.layout.fit.viewport,
                                            now,
                                        );
                                    }
                                },
                            );
                        }
                    });
                });
            if editor {
                // the line under the graph header
                let r = header.response.rect;
                ui.painter().hline(
                    r.x_range(),
                    r.bottom(),
                    Stroke::new(metrics::BORDER, t.separator),
                );
            }
            if let Some(c) = current {
                self.tabs.insert(slot, c);
            }
        }
        let pick = ids
            .iter()
            .copied()
            .find(|&i| Some(self.panels[i].id()) == current)
            .or_else(|| ids.first().copied());
        let Some(i) = pick else { return };
        let mut cx = AppCtx {
            gpu,
            host: &self.host,
            requests: &mut self.requests,
            toasts: &mut self.toasts,
            ext: &mut self.ext,
            files: &mut self.files,
            app: &mut self.app,
        };
        self.panels[i].ui(ui, &mut cx);
    }

    fn file_dialog(&mut self, ctx: &egui::Context) {
        let Some((tag, mut browser)) = self.files.open.take() else {
            return;
        };
        let outcome = match self.files.stage {
            DialogStage::New if self.host.native_dialogs && !self.files.native_failed => {
                self.files.last_request += 1;
                let id = self.files.last_request;
                self.requests.file_dialog = Some(native_dialog::request_for(id, &browser));
                self.files.stage = DialogStage::Waiting { id, opened: false };
                ctx.request_repaint();
                BrowserOutcome::Open
            }
            DialogStage::New | DialogStage::BuiltIn => {
                self.files.stage = DialogStage::BuiltIn;
                browser.show(ctx)
            }
            DialogStage::Waiting { opened, .. } => {
                match native_dialog::waiting_sheet(ctx, browser.title(), opened) {
                    true => BrowserOutcome::Cancelled,
                    false => BrowserOutcome::Open,
                }
            }
            DialogStage::AskReplace => self.ask_replace(ctx, &mut browser),
        };
        match outcome {
            BrowserOutcome::Open => self.files.open = Some((tag, browser)),
            BrowserOutcome::Chosen(c) => {
                self.files.results.insert(tag, Some(c));
            }
            BrowserOutcome::Cancelled => {
                self.files.results.insert(tag, None::<FileChoice>);
            }
            BrowserOutcome::Alternative => {
                self.files.results.insert(tag.clone(), None::<FileChoice>);
                self.files.alternatives.insert(tag);
            }
        }
    }

    /// The Replace sheet after the desktop's dialog. Cancel opens the dialog again with the
    /// same folder and name.
    fn ask_replace(&mut self, ctx: &egui::Context, browser: &mut FileBrowser) -> BrowserOutcome {
        let outcome = browser.replace_sheet(ctx);
        if outcome == BrowserOutcome::Open && browser.pending_replace().is_none() {
            self.files.stage = DialogStage::New;
            ctx.request_repaint();
        }
        outcome
    }

    /// The request that waits for the desktop's answer. The host closes every other dialog.
    pub fn waiting_file_dialog(&self) -> Option<u64> {
        match self.files.stage {
            DialogStage::Waiting { id, .. } if self.files.is_open() => Some(id),
            _ => None,
        }
    }

    /// The desktop's dialog for request `id` is on its way to the screen.
    pub fn file_dialog_opened(&mut self, id: u64) {
        if self.waiting_file_dialog() == Some(id) {
            self.files.stage = DialogStage::Waiting { id, opened: true };
        }
    }

    /// The answer of the desktop's file dialog to request `id`. A choice for a question that is
    /// no longer open (cancelled in the app) is ignored; that the desktop has no dialog counts
    /// for the next question too.
    pub fn file_dialog_answer(&mut self, id: u64, answer: NativeAnswer) {
        if answer == NativeAnswer::Unavailable {
            self.files.native_failed = true;
        }
        if self.waiting_file_dialog() != Some(id) {
            return;
        }
        let Some((tag, mut browser)) = self.files.open.take() else {
            return;
        };
        match answer {
            NativeAnswer::Chosen(path) => match browser.accept(path) {
                Some(path) => {
                    self.files.results.insert(tag, Some(FileChoice { path }));
                }
                None => {
                    self.files.stage = DialogStage::AskReplace;
                    self.files.open = Some((tag, browser));
                }
            },
            NativeAnswer::Cancelled => {
                self.files.results.insert(tag, None);
            }
            NativeAnswer::Unavailable => {
                self.files.stage = DialogStage::BuiltIn;
                self.files.open = Some((tag, browser));
            }
        }
    }
}

/// File-browser tags of the File menu (A1).
const TAG_OPEN: &str = "a1.open";
const TAG_SAVE_AS: &str = "a1.save_as";

/// A1: the app state in the frame (state sync, keymap, actions, overlays).
impl AppCore {
    fn with_panel_list(mut self) -> Self {
        let ids = self.panel_ids();
        self.app.set_panels(ids);
        self
    }

    /// Replace the app state (document, prefs, registry and bridge), keeping the panel list.
    /// Its appearance prefs (theme, UI scale, Reduce motion, Increase contrast) apply at the next
    /// frame, over earlier [`AppCore::set_theme`] settings; the hosts put the command line's
    /// `--theme` and `--ui-scale` into these prefs.
    pub fn with_state(mut self, app: AppState) -> Self {
        self.app = app;
        self.synced_look = None;
        self.with_panel_list()
    }

    /// The app state.
    pub fn app(&self) -> &AppState {
        &self.app
    }

    /// The app state, mutable (hosts and tests queue actions here).
    pub fn app_mut(&mut self) -> &mut AppState {
        &mut self.app
    }

    /// The keymap.
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// A2: run the app on a virtual clock (`Some(seconds)`, set before every frame by the
    /// automation) or on the wall clock (`None`).
    pub fn set_virtual_clock(&mut self, now: Option<f64>) {
        self.virtual_clock = now;
    }

    /// Before the panels: compute runtime, preview events and jobs, prefs that the UI shows
    /// (theme, scale, editor tab), keyboard shortcuts.
    fn begin_frame_a1(&mut self, ctx: &egui::Context, gpu: &GpuHandles) {
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        self.app.bridge.set_compute(gpu.compute.as_ref());
        let now = self.virtual_clock;
        let now = now.unwrap_or_else(|| self.app.wall_clock());
        self.app.frame_with(now, !click_pending(ctx));
        // the appearance prefs (loaded at start-up, with the command line's `--theme` and
        // `--ui-scale` put in by the host, then changed by the keys and Settings) drive the theme
        // (the saved layout in the same prefs does not count)
        let look = self.app.prefs.ui.appearance();
        if self.synced_look.as_ref() != Some(&look) {
            self.theme = look.apply_to(self.theme);
            self.synced_look = Some(look);
        }
        let tab = self.app.ui.editor_tab;
        if self.synced_tab.is_some_and(|old| old != tab) {
            self.select_tab(PanelId(tab));
        }
        self.synced_tab = Some(tab);
        // keyboard shortcuts (not while a modal of A1 is open: it handles its own keys)
        if self.app.ui.palette_open || self.app.ui.confirm.is_some() || self.files.is_open() {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        if events.is_empty() {
            return;
        }
        let hover = ctx.pointer_hover_pos();
        let pane = hover.and_then(|p| {
            HitRegistry::frame(ctx)
                .by_role(HitRole::Pane)
                .into_iter()
                .find(|e| e.rect.contains(p))
                .and_then(|e| e.pane.clone())
        });
        let pane = pane.unwrap_or_else(|| self.app.ui.pane_name().to_string());
        // A plain key belongs to any focused widget (Space on a button, arrows on a slider). A
        // chord with Ctrl or Alt belongs only to a focused text field, where it can type a
        // character (AltGr); after a click on a button it still reaches the app (Alt+2 after a
        // click on a layer switch). A key that ended editing this frame (Escape, Tab) still
        // belongs to the widget.
        let focused = ctx.egui_wants_keyboard_input() || self.typing_last_frame;
        let text_field = ctx.text_edit_focused() || self.text_field_last_frame;
        let (plain, chords): (Vec<Event>, Vec<Event>) = events.into_iter().partition(is_plain_key);
        let context = |typing| KeyContext {
            typing,
            pane: Some(pane.as_str()),
        };
        let mut ids = self.keymap.actions_for(&plain, context(focused));
        ids.extend(self.keymap.actions_for(&chords, context(text_field)));
        // Escape closes an open menu or popover, and does not also clear the selection
        if egui::Popup::is_any_open(ctx) {
            ids.retain(|id| *id != "edit.escape");
        }
        // a shortcut of a disabled action does nothing, as its greyed-out menu item
        for id in ids {
            if crate::dispatch::is_enabled(&self.app, id) {
                self.app.queue_id(id);
            }
        }
    }

    /// After the panels: overlays, file dialogs, the action queue, the preview request, toasts
    /// and host requests.
    fn end_frame_a1(&mut self, ctx: &egui::Context) {
        crate::menus::overlays_ui(ctx, &mut self.app, &self.keymap);
        if let Some(req) = self.app.ui.file_request.take() {
            let dir = self
                .app
                .doc
                .path
                .as_ref()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_else(|| {
                    crate::file_browser::home_dir().unwrap_or_else(|| PathBuf::from("/"))
                });
            let filter = crate::file_browser::FileFilter::new("Terrane documents", &["terrane"]);
            let browser = match req {
                FileRequest::Open => FileBrowser::open_file(dir).with_filter(filter),
                FileRequest::SaveAs => {
                    FileBrowser::save_file(dir, format!("{}.terrane", self.app.doc.name()))
                        .with_filter(filter)
                }
            };
            let tag = match req {
                FileRequest::Open => TAG_OPEN,
                FileRequest::SaveAs => TAG_SAVE_AS,
            };
            self.files.show(tag.to_string(), browser);
        }
        if let Some(Some(c)) = self.files.results.remove(TAG_OPEN) {
            self.app.queue(Action::Open(c.path));
        }
        if let Some(Some(c)) = self.files.results.remove(TAG_SAVE_AS) {
            let mut path = c.path;
            if path.extension().is_none() {
                path.set_extension("terrane");
            }
            self.app.queue(Action::SaveTo(path));
        }
        // the Escape that closed a window has had its use
        if terrane_ui_kit::escape::was_used(ctx) {
            for a in self.app.take_queue() {
                if !matches!(a, Action::Escape) {
                    self.app.queue(a);
                }
            }
        }
        let before = self.app.clipboard.clone();
        self.app.end_frame();
        // an autosave needs a frame, also when the user does nothing after the last edit
        if let Some(wait) = self.app.next_autosave_look() {
            ctx.request_repaint_after(wait);
        }
        if self.app.clipboard != before
            && let Some(t) = &self.app.clipboard
        {
            ctx.copy_text(t.clone());
        }
        if self.app.ui.quit {
            self.requests.close = true;
        }
        self.document = self.app.doc.name().to_string();
        self.app.drain_toasts_into(&mut self.toasts);
        self.keep_frames_coming(ctx);
    }

    /// Results are taken in a frame, so frames must come while work runs. The core asks for them,
    /// not the 3D view: that is not drawn while the graph fills the window.
    fn keep_frames_coming(&mut self, ctx: &egui::Context) {
        let waits = self.app.waits_for_work();
        if self.app.queued() > 0 {
            ctx.request_repaint();
        }
        if waits {
            pace::wait_frame(ctx);
        } else if self.waited {
            pace::settle(ctx);
        }
        self.waited = waits;
    }
}

/// An edge of the layout that the user drags (the rectangle of its panel).
#[derive(Clone, Copy, Debug)]
enum Edge {
    Library(Rect),
    Properties(Rect),
    Splitter(Rect),
}

/// The fill of a fixed bar (spec section 3): the menu bar and the status bar take the
/// `window` colour, the toolbar takes the `panel` colour of the side panels.
fn chrome_fill(slot: Slot, t: &Tokens) -> Color32 {
    match slot {
        Slot::MenuBar | Slot::StatusBar => t.window,
        _ => t.panel,
    }
}

/// The buttons of the library rail: the sidebar tabs.
const RAIL_TABS: [(&str, Icon); 4] = [
    ("window.nodes", Icon::Box),
    ("window.templates", Icon::Grid),
    ("window.colors", Icon::Palette),
    ("window.outline", Icon::Tree),
];

/// Edge length of a rail button (the HIG target).
const RAIL_BUTTON: f32 = 44.0;

/// Register a slot's rectangle as a pane.
fn register_pane(ctx: &egui::Context, slot: Slot, rect: Rect) {
    HitRegistry::register(
        ctx,
        HitEntry::new(slot.pane(), HitRole::Pane, rect).with_pane(slot.pane()),
    );
}

/// Placeholders the core adds for empty slots: (slot, id, title, tab shortcut).
const PLACEHOLDERS: [(Slot, &str, &str, Option<&str>); 7] = [
    (Slot::MenuBar, "menubar", "Menu bar", None),
    (Slot::Toolbar, "toolbar", "Toolbar", None),
    (Slot::Sidebar, "sidebar", "Library", None),
    (Slot::Viewport, "viewport", "Viewport", None),
    (Slot::Editor, "graph", "Graph", Some("Ctrl 1")),
    (Slot::Inspector, "inspector", "Inspector", None),
    (Slot::StatusBar, "statusbar", "Status", None),
];

/// The A0 shell panels: the look of the Main mockup with every control answering
/// [`NOT_AVAILABLE`] until its package lands.
pub fn shell_panels() -> Vec<Box<dyn Panel>> {
    vec![
        Box::new(crate::menus::MenuBarPanel::new()),
        Box::new(ShellToolbar::default()),
        Box::new(ShellSidebar::default()),
        Box::new(ViewportImagePanel),
        Box::new(PlaceholderPanel::new("graph", "Graph", Slot::Editor).with_shortcut("Ctrl 1")),
        Box::new(PlaceholderPanel::new("stack", "Stack", Slot::Editor).with_shortcut("Ctrl 2")),
        Box::new(ShellInspector::default()),
        Box::new(ShellStatusBar),
    ]
}

/// Body of a placeholder: a centred empty state filling the rest of `ui`.
pub fn placeholder_body(ui: &mut Ui, title: &str) {
    let rect = ui.available_rect_before_wrap();
    if title == "Graph" || title == "Stack" {
        paint_dot_grid(ui, rect);
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    placeholder_message(&mut child, Icon::Workflow, title, NOT_AVAILABLE);
    ui.allocate_rect(rect, Sense::hover());
}

/// The 16 px dot grid of the graph canvas.
pub fn paint_dot_grid(ui: &Ui, rect: Rect) {
    let t = tokens(ui.ctx());
    let step = metrics::DOT_GRID;
    let p = ui.painter_at(rect);
    let mut y = rect.top() + step / 2.0;
    while y < rect.bottom() {
        let mut x = rect.left() + step / 2.0;
        while x < rect.right() {
            p.circle_filled(egui::pos2(x, y), 1.0, t.dot_grid);
            x += step;
        }
        y += step;
    }
}

fn not_available(cx: &mut AppCtx<'_>, what: &str) {
    cx.toasts
        .push(Status::Info, format!("{what}: {NOT_AVAILABLE}"));
}

/// Menu titles of the in-window menu bar (plan 4); A1's menus (`menus::MENU_LAYOUT`) use them.
pub const MENUS: [&str; 8] = [
    "File", "Edit", "View", "Graph", "Terrain", "Build", "Window", "Help",
];

/// Toolbar of the shell (A6 builds the real one).
#[derive(Default)]
struct ShellToolbar {
    tool: usize,
    preview: usize,
    profile: usize,
}

const TOOLS: [(&str, Icon, &str); 5] = [
    ("Navigate", Icon::Pointer, "V"),
    ("Move", Icon::Move, "W"),
    ("Path", Icon::Path, "P"),
    ("Paint", Icon::Brush, "B"),
    ("Region", Icon::Region, "G"),
];

impl Panel for ShellToolbar {
    fn id(&self) -> PanelId {
        PanelId("toolbar")
    }
    fn title(&self) -> &str {
        "Toolbar"
    }
    fn slot(&self) -> Slot {
        Slot::Toolbar
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t = tokens(ui.ctx());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui
                .add(
                    Button::new("Node")
                        .icon(Icon::Plus)
                        .shortcut("Tab")
                        .dense(true),
                )
                .clicked()
            {
                not_available(cx, "Node");
            }
            controls::separator(ui);
            let items: Vec<ToolItem> = TOOLS
                .iter()
                .enumerate()
                .map(|(i, (l, ic, k))| {
                    ToolItem::new(*l)
                        .icon(*ic)
                        .shortcut(*k)
                        .selected(i == self.tool)
                })
                .collect();
            let tb = toolbar(ui, "Tools", &items, Some(520.0));
            if let Some(i) = tb.clicked {
                self.tool = i;
            }
            controls::separator(ui);
            ui.label(TextRole::Label.rich("Preview").color(t.text_secondary));
            let opts = ["512", "1024", "2048", "4096"];
            ui.add(PopupMenu::new(
                "Preview resolution",
                &mut self.preview,
                &opts,
            ));
            if ui.add(IconButton::new(Icon::Pin, "Pin preview")).clicked() {
                not_available(cx, "Pin preview");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::primary("Build").dense(true)).clicked() {
                    not_available(cx, "Build");
                }
                let profiles = ["Draft 1K", "Preview 4K", "Final 8K"];
                ui.add(PopupMenu::new("Profile", &mut self.profile, &profiles));
                ui.label(TextRole::Label.rich("Profile").color(t.text_secondary));
            });
        });
    }
}

/// Sidebar of the shell (A6 builds the real one).
#[derive(Default)]
struct ShellSidebar {
    tab: usize,
}

impl Panel for ShellSidebar {
    fn id(&self) -> PanelId {
        PanelId("sidebar")
    }
    fn title(&self) -> &str {
        "Library"
    }
    fn slot(&self) -> Slot {
        Slot::Sidebar
    }
    fn ui(&mut self, ui: &mut Ui, _cx: &mut AppCtx<'_>) {
        let tabs = ["Nodes", "Templates", "Colors"];
        ui.add(Segmented::new("Sidebar", &mut self.tab, &tabs));
        ui.add_space(8.0);
        let title = tabs.get(self.tab).copied().unwrap_or("Nodes");
        placeholder_body(ui, title);
    }
}

/// Inspector of the shell (A5 builds the real one).
#[derive(Default)]
struct ShellInspector {
    tab: usize,
}

impl Panel for ShellInspector {
    fn id(&self) -> PanelId {
        PanelId("inspector")
    }
    fn title(&self) -> &str {
        "Inspector"
    }
    fn slot(&self) -> Slot {
        Slot::Inspector
    }
    fn ui(&mut self, ui: &mut Ui, _cx: &mut AppCtx<'_>) {
        let tabs = ["Node", "Build", "View"];
        ui.add(Segmented::new("Inspector", &mut self.tab, &tabs));
        ui.add_space(8.0);
        let rect = ui.available_rect_before_wrap();
        ui.vertical_centered(|ui| {
            ui.add_space((rect.height() / 2.0 - 60.0).max(0.0));
            let _ = EmptyState::new(
                Icon::Sliders,
                "No node selected",
                "Select a node in the graph to see its parameters.",
            )
            .show(ui);
        });
    }
}

/// The viewport slot of the shell: the host's offscreen image (A7 replaces it with the
/// viewport panel and its render bridge).
pub struct ViewportImagePanel;

impl Panel for ViewportImagePanel {
    fn id(&self) -> PanelId {
        PanelId("viewport")
    }
    fn title(&self) -> &str {
        "Viewport"
    }
    fn slot(&self) -> Slot {
        Slot::Viewport
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t = tokens(ui.ctx());
        let rect = ui.available_rect_before_wrap();
        let ppp = ui.ctx().pixels_per_point();
        let want = [
            (rect.width() * ppp).round().max(1.0) as u32,
            (rect.height() * ppp).round().max(1.0) as u32,
        ];
        cx.requests.viewport_size = Some(want);
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Viewport"));
        match (&cx.gpu.viewport, &cx.gpu.device_lost) {
            (Some(tex), None) => {
                ui.painter().image(
                    tex.id,
                    rect,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                let r = &cx.gpu.renderer;
                let mut caption = format!(
                    "Test scene \u{b7} {} \u{d7} {} px \u{b7} {} ({})",
                    tex.size[0], tex.size[1], r.adapter, r.backend
                );
                if let Some(ms) = r.frame_ms {
                    caption.push_str(&format!(" \u{b7} {ms:.1} ms"));
                }
                ui.painter().text(
                    rect.left_bottom() + egui::vec2(12.0, -10.0),
                    egui::Align2::LEFT_BOTTOM,
                    caption,
                    TextRole::Caption.font(),
                    t.text_secondary,
                );
            }
            (_, Some(_)) => {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                placeholder_message(
                    &mut child,
                    Icon::Warning,
                    "Viewport stopped",
                    DEVICE_LOST_MESSAGE,
                );
            }
            (None, None) => {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                placeholder_message(
                    &mut child,
                    Icon::Monitor,
                    "No viewport image",
                    "The viewport has no graphics device.",
                );
            }
        }
    }
}

fn placeholder_message(ui: &mut Ui, icon: Icon, title: &str, text: &str) {
    let h = ui.available_height();
    ui.vertical_centered(|ui| {
        ui.add_space((h / 2.0 - 40.0).max(0.0));
        let _ = EmptyState::new(icon, title, text).show(ui);
    });
}

/// Status bar of the shell (A6 builds the real one).
struct ShellStatusBar;

impl Panel for ShellStatusBar {
    fn id(&self) -> PanelId {
        PanelId("statusbar")
    }
    fn title(&self) -> &str {
        "Status"
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t = tokens(ui.ctx());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let state = if cx.gpu.device_lost.is_some() {
                "Graphics device lost"
            } else {
                "Ready"
            };
            let compute = format!(
                "Compute: {} \u{b7} {} threads",
                cx.gpu.compute_label(),
                cx.host.threads
            );
            let r = ui.label(TextRole::Caption.rich(state).color(t.text_secondary));
            r.hit(ui, state, HitRole::Label);
            let r = ui.label(TextRole::Caption.rich(&compute).color(t.text_secondary));
            r.hit(ui, &compute, HitRole::Label);
            ui.add_space(8.0);
            key_cap(ui, "V");
            ui.label(TextRole::Caption.rich("navigate").color(t.text_secondary));
            key_cap(ui, "Ctrl");
            key_cap(ui, "B");
            ui.label(TextRole::Caption.rich("build").color(t.text_secondary));
        });
    }
}

/// The corner radius of surfaces (cards, panels).
pub const fn surface_radius() -> CornerRadius {
    CornerRadius::same(metrics::RADIUS_SURFACE)
}

/// True for an input event that is not a chord with Ctrl or Alt (copy, cut and paste are the
/// chords Ctrl+C, X and V).
fn is_plain_key(e: &Event) -> bool {
    match e {
        Event::Key { modifiers, .. } => !(modifiers.ctrl || modifiers.command || modifiers.alt),
        Event::Copy | Event::Cut | Event::Paste(_) => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_browser::FileBrowser;
    use crate::native_dialog::NativeFileRequest;
    use std::path::Path;

    fn input(w: f32, h: f32) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
            ..Default::default()
        }
    }

    fn step(
        ctx: &egui::Context,
        i: egui::RawInput,
        core: &mut AppCore,
        gpu: &GpuHandles,
    ) -> FullOutput {
        let mut out = ctx.run_ui(i, |ui| core.ui(ui, gpu));
        out.textures_delta.clear();
        out
    }

    fn frame(ctx: &egui::Context, core: &mut AppCore, gpu: &GpuHandles) -> FullOutput {
        step(ctx, input(1600.0, 1000.0), core, gpu)
    }

    struct CountingAutosave(Arc<Mutex<u32>>);
    impl Autosave for CountingAutosave {
        fn autosave(&mut self, reason: &str) -> Result<PathBuf, String> {
            assert_eq!(reason, "graphics device lost");
            *self.0.lock().unwrap() += 1;
            Ok(PathBuf::from("/tmp/autosave/Untitled.terrane"))
        }
    }

    #[test]
    fn shell_lays_out_every_slot_like_the_main_screen() {
        let ctx = egui::Context::default();
        let mut core = AppCore::shell(HostInfo::default());
        let gpu = GpuHandles::none();
        for _ in 0..3 {
            let _ = frame(&ctx, &mut core, &gpu);
        }
        assert_eq!(core.frames(), 3);
        let reg = HitRegistry::frame(&ctx);
        let pane = |s: Slot| reg.pane(s.pane()).map(|e| e.rect).unwrap();
        let (menu, tool, side, view, edit, insp, status) = (
            pane(Slot::MenuBar),
            pane(Slot::Toolbar),
            pane(Slot::Sidebar),
            pane(Slot::Viewport),
            pane(Slot::Editor),
            pane(Slot::Inspector),
            pane(Slot::StatusBar),
        );
        assert!(menu.bottom() <= tool.top() + 1.0);
        assert!((menu.height() - 28.0).abs() < 1.0, "{menu:?}");
        assert!((tool.height() - 44.0).abs() < 1.0, "{tool:?}");
        assert!(tool.bottom() <= side.top() + 1.0);
        assert!(side.right() <= view.left() + 1.0 && view.right() <= insp.left() + 1.0);
        assert!(view.bottom() <= edit.top() + 1.0);
        assert!(edit.bottom() <= status.top() + 1.0);
        assert!((side.width() - 256.0).abs() < 2.0, "{side:?}");
        assert!((insp.width() - 320.0).abs() < 2.0, "{insp:?}");
        assert!((status.height() - 24.0).abs() < 0.5, "{status:?}");
        assert!((status.bottom() - 1000.0).abs() < 0.5, "{status:?}");
        for label in [
            "File", "Help", "Node", "Navigate", "Build", "Graph", "Stack", "Nodes", "Node",
        ] {
            assert!(reg.by_label(label).is_some(), "missing {label}");
        }
        assert!(
            reg.undersized_targets().is_empty(),
            "{:?}",
            reg.undersized_targets()
        );
        assert_eq!(
            core.panel_ids()
                .iter()
                .map(|p| p.as_str())
                .collect::<Vec<_>>(),
            [
                "menubar",
                "toolbar",
                "sidebar",
                "viewport",
                "graph",
                "stack",
                "inspector",
                "statusbar"
            ]
        );
        assert_eq!(core.window_title(), "Untitled - Terrane");
        core.set_document_name("island-01.terrane");
        assert_eq!(core.window_title(), "island-01.terrane - Terrane");
    }

    /// Spec section 3: the menu bar and the status bar take the `window` colour, the toolbar
    /// the `panel` colour, in both themes.
    #[test]
    fn the_bars_take_the_colours_of_the_work_theme() {
        for t in [Tokens::dark(), Tokens::light()] {
            assert_eq!(chrome_fill(Slot::MenuBar, &t), t.window);
            assert_eq!(chrome_fill(Slot::StatusBar, &t), t.window);
            assert_eq!(chrome_fill(Slot::Toolbar, &t), t.panel);
        }
        assert_eq!(Tokens::dark().window, Color32::from_rgb(0x0D, 0x0F, 0x12));
    }

    /// The pane rects of the last frame: (sidebar, viewport, editor, inspector), each `None`
    /// when the pane does not show.
    fn panes(ctx: &egui::Context) -> [Option<Rect>; 4] {
        let reg = HitRegistry::frame(ctx);
        let pane = |s: Slot| reg.pane(s.pane()).map(|e| e.rect);
        [
            pane(Slot::Sidebar),
            pane(Slot::Viewport),
            pane(Slot::Editor),
            pane(Slot::Inspector),
        ]
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.5
    }

    /// Spec 2.1: the default sizes at 1920 x 1080, 1600 x 1000 (the script window) and
    /// 1280 x 800; every target at least 24 pt.
    #[test]
    fn default_layout_sizes_at_three_window_sizes() {
        // (window, library, properties, graph, viewport w x h)
        for (w, h, lib, props, graph, vw, vh) in [
            (1920.0, 1080.0, 256.0, 320.0, 392.0, 1344.0, 592.0),
            (1600.0, 1000.0, 256.0, 320.0, 360.0, 1024.0, 544.0),
            (1280.0, 800.0, 240.0, 280.0, 280.0, 760.0, 424.0),
        ] {
            let ctx = egui::Context::default();
            let mut core = AppCore::shell(HostInfo::default());
            let gpu = GpuHandles::none();
            for _ in 0..3 {
                let _ = step(&ctx, input(w, h), &mut core, &gpu);
            }
            let [side, view, edit, insp] = panes(&ctx).map(Option::unwrap);
            assert!(near(side.width(), lib), "{w}: {side:?}");
            assert!(near(insp.width(), props), "{w}: {insp:?}");
            assert!(near(edit.height(), graph), "{w}: {edit:?}");
            assert!(
                near(view.width(), vw) && near(view.height(), vh),
                "{w}: {view:?}"
            );
            assert!(near(view.top(), 72.0), "{w}: {view:?}");
            let reg = HitRegistry::frame(&ctx);
            assert!(
                reg.undersized_targets().is_empty(),
                "{w}: {:?}",
                reg.undersized_targets()
            );
            assert!(!core.app().ui.layout.fit.library_forced);
        }
    }

    /// The panel keys: the library rail (48 pt, a button per tab), hidden properties and graph,
    /// maximize and restore, Reset layout; F6 skips the panes that do not show.
    #[test]
    fn panel_keys_collapse_hide_maximize_and_reset() {
        let ctx = egui::Context::default();
        let mut core = AppCore::shell(HostInfo::default());
        let gpu = GpuHandles::none();
        let run = |core: &mut AppCore, id: &str| {
            core.app_mut().queue_id(id);
            for _ in 0..2 {
                let _ = frame(&ctx, core, &gpu);
            }
        };
        let _ = frame(&ctx, &mut core, &gpu);
        run(&mut core, "view.sidebar");
        let [side, view, ..] = panes(&ctx);
        let side = side.expect("rail");
        assert!(near(side.width(), 48.0), "{side:?}");
        let reg = HitRegistry::frame(&ctx);
        for label in ["Nodes", "Templates", "Colors", "Outline"] {
            let e = reg.by_label(label).expect(label);
            assert_eq!(e.role, HitRole::Button, "{label}");
            assert!(e.rect.width() >= 44.0 && e.rect.height() >= 44.0, "{label}");
        }
        assert!(near(view.unwrap().left(), 48.0), "{view:?} {side:?}");
        // a rail button opens the library on its tab
        core.app_mut()
            .queue(Action::from_id("window.colors", &Value::Null).unwrap());
        for _ in 0..2 {
            let _ = frame(&ctx, &mut core, &gpu);
        }
        assert!(core.app().ui.sidebar_visible);
        assert_eq!(core.app().ui.sidebar_tab, "colors");
        run(&mut core, "view.inspector");
        run(&mut core, "view.graph_panel");
        let [_, view, edit, insp] = panes(&ctx);
        assert_eq!((edit, insp), (None, None));
        let view = view.unwrap();
        assert!(
            near(view.right(), 1600.0) && near(view.height(), 904.0),
            "{view:?}"
        );
        // F6 skips the hidden graph and properties: sidebar, viewport, sidebar
        core.app_mut().ui.pane = 0;
        run(&mut core, "view.next_pane");
        assert_eq!(core.app().ui.pane_name(), "viewport");
        run(&mut core, "view.next_pane");
        assert_eq!(core.app().ui.pane_name(), "sidebar");
        run(&mut core, "view.graph_panel");
        run(&mut core, "view.maximize_graph");
        let [_, view, edit, _] = panes(&ctx);
        assert_eq!(view, None);
        assert!(near(edit.unwrap().height(), 904.0));
        run(&mut core, "view.maximize_graph");
        let [_, _, edit, _] = panes(&ctx);
        assert!(near(edit.unwrap().height(), 360.0));
        run(&mut core, "view.maximize_viewport");
        assert_eq!(panes(&ctx)[2], None);
        run(&mut core, "view.reset_layout");
        let [side, view, edit, insp] = panes(&ctx).map(Option::unwrap);
        assert!(near(side.width(), 256.0) && near(insp.width(), 320.0));
        assert!(near(edit.height(), 360.0) && near(view.height(), 544.0));
        let k = core.keymap();
        for (id, key) in [
            ("view.graph_panel", "Ctrl+Alt+G"),
            ("view.maximize_viewport", "Ctrl+Alt+V"),
            ("view.maximize_graph", "Ctrl+Alt+E"),
            ("view.minimap", "Ctrl+Alt+M"),
            ("view.reset_layout", "Ctrl+Alt+0"),
        ] {
            assert_eq!(k.shortcut_text(id).as_deref(), Some(key), "{id}");
        }
    }

    /// A narrow window (UI scale 2 makes 1100 px 550 pt): the library goes to the rail, then
    /// hides; opening it again shows it as a sheet over the viewport; F6 reaches it.
    #[test]
    fn narrow_window_rules_and_the_library_sheet() {
        let ctx = egui::Context::default();
        let mut core = AppCore::shell(HostInfo::default());
        let gpu = GpuHandles::none();
        let go = |core: &mut AppCore, w: f32| {
            for _ in 0..2 {
                let _ = step(&ctx, input(w, 700.0), core, &gpu);
            }
        };
        go(&mut core, 900.0);
        let [side, view, _, insp] = panes(&ctx);
        assert!(near(side.unwrap().width(), 48.0));
        assert!(near(insp.unwrap().width(), 280.0));
        assert!(view.unwrap().width() >= 480.0);
        go(&mut core, 760.0);
        assert_eq!(panes(&ctx)[0], None);
        assert!(core.app().ui.sidebar_visible, "the user's choice stays");
        core.app_mut().queue_id("view.sidebar");
        go(&mut core, 760.0);
        let [side, view, ..] = panes(&ctx);
        let side = side.expect("sheet");
        assert!(
            near(side.width(), 240.0) && near(side.left(), 0.0),
            "{side:?}"
        );
        assert!(
            near(view.unwrap().left(), 0.0),
            "the sheet lies over the viewport"
        );
        assert!(core.app().ui.pane_shown("sidebar"));
        // a wide window: the library is a panel again and the sheet ends
        go(&mut core, 1600.0);
        assert!(near(panes(&ctx)[0].unwrap().width(), 256.0));
        assert!(!core.app().ui.layout.library_sheet);
    }

    /// Dragging the library edge and the splitter changes the sizes in range; a double click
    /// on the splitter gives the graph its default height again.
    #[test]
    fn edges_resize_and_the_splitter_resets() {
        let ctx = egui::Context::default();
        let mut core = AppCore::shell(HostInfo::default());
        let gpu = GpuHandles::none();
        let _ = frame(&ctx, &mut core, &gpu);
        let _ = frame(&ctx, &mut core, &gpu);
        let drag = |core: &mut AppCore, from: egui::Pos2, to: egui::Pos2| {
            let press = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let mut evs = vec![
                vec![egui::Event::PointerMoved(from)],
                vec![press(from, true)],
            ];
            for i in 1..=6 {
                evs.push(vec![egui::Event::PointerMoved(
                    from + (to - from) * (i as f32 / 6.0),
                )]);
            }
            evs.push(vec![press(to, false)]);
            evs.push(vec![]);
            for e in evs {
                let mut i = input(1600.0, 1000.0);
                i.events = e;
                let _ = step(&ctx, i, core, &gpu);
            }
        };
        let [side, _, edit, _] = panes(&ctx).map(Option::unwrap);
        let at = egui::pos2(side.right(), 500.0);
        drag(&mut core, at, egui::pos2(330.0, 500.0));
        assert!(near(panes(&ctx)[0].unwrap().width(), 330.0));
        drag(
            &mut core,
            egui::pos2(330.0, 500.0),
            egui::pos2(900.0, 500.0),
        );
        assert!(near(panes(&ctx)[0].unwrap().width(), 360.0), "max 360");
        let top = egui::pos2(edit.center().x + 100.0, edit.top());
        drag(&mut core, top, top - egui::vec2(0.0, 100.0));
        assert!(near(panes(&ctx)[2].unwrap().height(), 460.0));
        drag(
            &mut core,
            top - egui::vec2(0.0, 100.0),
            egui::pos2(top.x, 90.0),
        );
        assert!(
            near(panes(&ctx)[2].unwrap().height(), 904.0 - 240.0),
            "viewport keeps 240"
        );
        assert!(core.app().ui.layout.graph_frac.is_some());
        let split = egui::pos2(top.x, panes(&ctx)[2].unwrap().top());
        for _ in 0..2 {
            for pressed in [true, false] {
                let mut i = input(1600.0, 1000.0);
                i.events = vec![
                    egui::Event::PointerMoved(split),
                    egui::Event::PointerButton {
                        pos: split,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ];
                let _ = step(&ctx, i, &mut core, &gpu);
            }
        }
        let _ = frame(&ctx, &mut core, &gpu);
        assert_eq!(core.app().ui.layout.graph_frac, None);
        assert!(near(panes(&ctx)[2].unwrap().height(), 360.0));
    }

    /// The layout is saved in prefs.json and comes back at the next start.
    #[test]
    fn the_layout_is_saved_and_comes_back() {
        let dir = tempfile::tempdir().expect("tmp");
        let ctx = egui::Context::default();
        let gpu = GpuHandles::none();
        let app = AppState::default().with_config_dir(Some(dir.path().to_path_buf()));
        let mut core = AppCore::shell(HostInfo::default()).with_state(app);
        let _ = frame(&ctx, &mut core, &gpu);
        core.app_mut().ui.layout.set_library_w(300.0);
        core.app_mut().queue_id("view.inspector");
        core.app_mut().queue_id("view.maximize_graph");
        for _ in 0..200 {
            let _ = frame(&ctx, &mut core, &gpu);
            if core.app().io_jobs.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let text = std::fs::read_to_string(dir.path().join("prefs.json")).expect("saved");
        let v: Value = serde_json::from_str(&text).expect("json");
        assert_eq!(v["ui"]["layout"]["library"]["width"], 300.0);
        assert_eq!(v["ui"]["layout"]["properties"]["visible"], false);
        assert_eq!(v["ui"]["layout"]["maximized"], "graph");
        let ctx = egui::Context::default();
        let app = AppState::default().with_config_dir(Some(dir.path().to_path_buf()));
        let mut core = AppCore::shell(HostInfo::default()).with_state(app);
        let _ = frame(&ctx, &mut core, &gpu);
        let _ = frame(&ctx, &mut core, &gpu);
        let [side, view, edit, insp] = panes(&ctx);
        assert!(near(side.unwrap().width(), 300.0));
        assert_eq!((view, insp), (None, None));
        assert!(near(edit.unwrap().height(), 904.0));
    }

    #[test]
    fn viewport_asks_for_its_pixel_size_and_shows_the_texture() {
        let ctx = egui::Context::default();
        let mut core = AppCore::shell(HostInfo::default());
        let mut gpu = GpuHandles::none();
        let _ = frame(&ctx, &mut core, &gpu);
        let _ = frame(&ctx, &mut core, &gpu);
        let req = core.take_requests();
        let [w, h] = req.viewport_size.unwrap();
        assert!(w > 800 && h > 400, "{w} x {h}");
        gpu.viewport = Some(crate::ctx::ViewportTexture {
            id: egui::TextureId::User(7),
            size: [w, h],
        });
        let out = frame(&ctx, &mut core, &gpu);
        let prims = ctx.tessellate(out.shapes, 1.0);
        assert!(prims.iter().any(|p| matches!(&p.primitive, egui::epaint::Primitive::Mesh(m) if m.texture_id == egui::TextureId::User(7))));
        assert_eq!(core.take_requests().viewport_size, Some([w, h]));
        assert_eq!(core.take_requests(), HostRequests::default());
    }

    #[test]
    fn device_loss_autosaves_once_and_shows_the_banner() {
        let ctx = egui::Context::default();
        let count = Arc::new(Mutex::new(0));
        let mut core = AppCore::shell(HostInfo::default())
            .with_autosave(Box::new(CountingAutosave(count.clone())));
        let mut gpu = GpuHandles::none();
        let _ = frame(&ctx, &mut core, &gpu);
        assert!(core.device_lost().message.is_none());
        gpu.device_lost = Some("simulated".into());
        for _ in 0..3 {
            let _ = frame(&ctx, &mut core, &gpu);
        }
        assert_eq!(*count.lock().unwrap(), 1);
        assert_eq!(core.device_lost().message.as_deref(), Some("simulated"));
        assert!(matches!(core.device_lost().autosave, Some(Ok(_))));
        let reg = HitRegistry::frame(&ctx);
        let banner = reg.by_role(HitRole::Banner);
        assert_eq!(banner.len(), 1);
        assert!(
            banner[0].label.starts_with(DEVICE_LOST_MESSAGE),
            "{}",
            banner[0].label
        );
        assert!(banner[0].label.contains("/tmp/autosave/Untitled.terrane"));
        assert!(reg.by_label("Graphics device lost").is_some());
        let dump = core.dump_ui(&ctx, &gpu);
        assert_eq!(dump["device_lost"], "simulated");
    }

    #[test]
    fn project_autosave_writes_into_the_given_folder() {
        let d = tempfile::tempdir().unwrap();
        let mut a = ProjectAutosave {
            project: Project::default(),
            dir: Some(d.path().join("autosave")),
        };
        let p = a.autosave("test").unwrap();
        assert!(p.starts_with(d.path()));
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("Untitled"));
        let mut bad = ProjectAutosave {
            project: Project::default(),
            dir: Some(PathBuf::from("/proc/terrane-no-such/autosave")),
        };
        assert!(bad.autosave("test").is_err());
    }

    #[test]
    fn accesskit_labels_are_captured_for_the_dump() {
        let ctx = egui::Context::default();
        let mut core = AppCore::shell(HostInfo::default());
        core.enable_accesskit(&ctx);
        assert!(core.host().accesskit);
        let gpu = GpuHandles::none();
        for _ in 0..2 {
            let _ = frame(&ctx, &mut core, &gpu);
        }
        let nodes = core.accesskit_nodes();
        assert!(nodes.iter().any(|n| n.label == "Build"), "{nodes:?}");
        let dump = core.dump_ui(&ctx, &gpu);
        assert!(dump["accesskit"].as_array().unwrap().len() > 10);
        assert!(dump["hit"].as_array().is_some_and(|a| !a.is_empty()) || dump["hit"].is_object());
        assert_eq!(dump["title"], "Untitled - Terrane");
        assert_eq!(dump["panels"].as_array().unwrap().len(), 8);
        // the document name in the menu bar, with its unsaved changes
        assert!(nodes.iter().any(|n| n.label == "Untitled"), "{nodes:?}");
        core.app_mut()
            .commit(crate::edits::Transaction::single(
                crate::edits::Edit::Rename("alpine-valley".into()),
            ))
            .expect("rename");
        for _ in 0..2 {
            let _ = frame(&ctx, &mut core, &gpu);
        }
        let nodes = core.accesskit_nodes();
        assert!(
            nodes
                .iter()
                .any(|n| n.label == "alpine-valley, unsaved changes"),
            "{nodes:?}"
        );
    }

    #[test]
    fn tabs_switch_by_click_and_by_api() {
        let ctx = egui::Context::default();
        let mut core = AppCore::shell(HostInfo::default());
        let gpu = GpuHandles::none();
        assert_eq!(core.selected_tab(Slot::Editor), Some(PanelId("graph")));
        core.select_tab(PanelId("stack"));
        assert_eq!(core.selected_tab(Slot::Editor), Some(PanelId("stack")));
        core.select_tab(PanelId("nothing"));
        assert_eq!(core.selected_tab(Slot::Editor), Some(PanelId("stack")));
        let _ = frame(&ctx, &mut core, &gpu);
        let reg = HitRegistry::frame(&ctx);
        assert!(reg.by_label("Graph").is_some());
        let rect = reg.by_label("Graph").unwrap().rect;
        let mut i = input(1600.0, 1000.0);
        i.events = vec![
            egui::Event::PointerMoved(rect.center()),
            egui::Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ];
        let _ = step(&ctx, i, &mut core, &gpu);
        let mut i = input(1600.0, 1000.0);
        i.events = vec![egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }];
        let _ = step(&ctx, i, &mut core, &gpu);
        assert_eq!(core.selected_tab(Slot::Editor), Some(PanelId("graph")));
    }

    /// M1 gaps r2 b2: the saved appearance prefs apply at start-up (theme, UI scale, Reduce
    /// motion, Increase contrast), and Ctrl+= / Ctrl+Shift+D step from what is shown.
    #[test]
    fn saved_appearance_prefs_apply_at_start_up() {
        use terrane_ui_kit::theme::{ThemeMode, current};
        let ctx = egui::Context::default();
        let mut app = AppState::default();
        app.prefs.ui = UiPrefs {
            theme: "light".into(),
            scale: 1.1,
            reduce_motion: true,
            increase_contrast: true,
            accent: None,
            ..UiPrefs::default()
        };
        // as the hosts: the command line's settings (none given), then the state with the prefs
        let mut core = AppCore::new(Vec::new(), HostInfo::default());
        core.set_theme(ThemeSettings::default());
        let mut core = core.with_state(app);
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        let t = core.theme();
        assert_eq!(t.mode, ThemeMode::Light);
        assert_eq!(t.ui_scale, 1.1);
        assert!(t.reduce_motion && t.increase_contrast);
        let shown = current(&ctx);
        assert_eq!(shown.settings, t);
        assert!(!ctx.global_style().visuals.dark_mode);
        assert_eq!(ctx.global_style().animation_time, 0.0);
        // egui takes a new zoom factor at the start of the next frame
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert!((ctx.zoom_factor() - 1.1).abs() < 1e-4);
        // Ctrl+= steps from the saved 1.1, Ctrl+Shift+D leaves the shown Light
        core.app_mut().queue_id("view.zoom_in");
        core.app_mut().queue_id("view.theme");
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(core.app().prefs.ui.scale, 1.2);
        assert_eq!(core.theme().ui_scale, 1.2);
        assert_eq!(core.theme().mode, ThemeMode::Dark);
        assert!(ctx.global_style().visuals.dark_mode);
        // turning the accessibility prefs off applies too
        let mut p = core.app().prefs.clone();
        p.ui.reduce_motion = false;
        p.ui.increase_contrast = false;
        core.app_mut().prefs = p;
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert!(!core.theme().reduce_motion && !core.theme().increase_contrast);
        assert!(ctx.global_style().animation_time > 0.0);
        // set_theme after the state wins until the prefs change
        core.set_theme(ThemeSettings {
            mode: ThemeMode::Light,
            ..ThemeSettings::default()
        });
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(core.theme().mode, ThemeMode::Light);
        // a state without saved prefs shows the defaults
        let mut core =
            AppCore::new(Vec::new(), HostInfo::default()).with_state(AppState::default());
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(core.theme(), ThemeSettings::default());
    }

    #[test]
    fn empty_panel_list_gets_placeholders_and_requests_work() {
        let ctx = egui::Context::default();
        let mut core = AppCore::new(Vec::new(), HostInfo::default());
        assert_eq!(core.panel_ids().len(), 7);
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        core.request_screenshot("/tmp/x.png");
        core.request_close();
        let r = core.take_requests();
        assert!(r.close);
        assert_eq!(r.screenshot, Some(PathBuf::from("/tmp/x.png")));
        core.set_theme(ThemeSettings::default());
        assert_eq!(core.theme(), ThemeSettings::default());
        core.extensions().insert(5u8);
        assert_eq!(core.extensions().get::<u8>(), Some(&5));
        core.toasts().push(Status::Info, "hello");
        assert_eq!(surface_radius(), CornerRadius::same(6));
    }

    struct Opener {
        opened: bool,
        dir: PathBuf,
    }
    struct Got(Option<PathBuf>);
    impl Panel for Opener {
        fn id(&self) -> PanelId {
            PanelId("opener")
        }
        fn title(&self) -> &str {
            "Opener"
        }
        fn slot(&self) -> Slot {
            Slot::Inspector
        }
        fn ui(&mut self, _ui: &mut Ui, cx: &mut AppCtx<'_>) {
            if !self.opened {
                cx.open_file_browser("opener", FileBrowser::open_file(&self.dir));
                self.opened = true;
            }
            if let Some(c) = cx.take_file_choice("opener") {
                cx.ext.insert(Got(c.map(|c| c.path)));
            }
        }
    }

    #[test]
    fn a_panel_opens_the_file_browser_and_gets_the_answer() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.terrane"), "{}").unwrap();
        let ctx = egui::Context::default();
        let mut core = AppCore::new(
            vec![Box::new(Opener {
                opened: false,
                dir: d.path().to_path_buf(),
            })],
            HostInfo::default(),
        );
        let gpu = GpuHandles::none();
        for _ in 0..2 {
            let _ = frame(&ctx, &mut core, &gpu);
        }
        assert!(HitRegistry::frame(&ctx).by_label("a.terrane").is_some());
        let key = |k| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let mut i = input(1600.0, 1000.0);
        i.events = vec![key(egui::Key::ArrowDown)];
        let _ = step(&ctx, i, &mut core, &gpu);
        let mut i = input(1600.0, 1000.0);
        i.events = vec![key(egui::Key::Enter)];
        let _ = step(&ctx, i, &mut core, &gpu);
        let _ = frame(&ctx, &mut core, &gpu);
        assert!(!core.files.is_open());
        // The panel took the answer; nothing is left.
        assert!(core.files.results.is_empty());
        let got = core.extensions().get::<Got>().map(|g| g.0.clone());
        assert_eq!(got, Some(Some(d.path().join("a.terrane"))));
    }

    /// A core on a host with a desktop dialog, after the frame in which the panel asks to save
    /// `terrain.png` in `dir`, and the request of that frame.
    fn native_core(ctx: &egui::Context, dir: &Path) -> (AppCore, NativeFileRequest) {
        let host = HostInfo {
            native_dialogs: true,
            ..HostInfo::default()
        };
        let mut core = AppCore::new(vec![Box::new(Saver::new(dir))], host);
        let _ = frame(ctx, &mut core, &GpuHandles::none());
        let request = core.take_requests().file_dialog.unwrap();
        let _ = frame(ctx, &mut core, &GpuHandles::none());
        assert_eq!(core.take_requests().file_dialog, None, "asked once");
        assert!(core.files.is_open());
        (core, request)
    }

    /// A panel that asks for a file name whenever `ask` is set.
    struct Saver {
        ask: bool,
        dir: PathBuf,
    }
    impl Saver {
        fn new(dir: &Path) -> Self {
            Self {
                ask: true,
                dir: dir.to_path_buf(),
            }
        }
    }
    impl Panel for Saver {
        fn id(&self) -> PanelId {
            PanelId("saver")
        }
        fn title(&self) -> &str {
            "Saver"
        }
        fn slot(&self) -> Slot {
            Slot::Inspector
        }
        fn ui(&mut self, _ui: &mut Ui, cx: &mut AppCtx<'_>) {
            self.ask |= cx.ext.remove::<AskAgain>().is_some();
            if std::mem::take(&mut self.ask) {
                let png = crate::file_browser::FileFilter::new("PNG images", &["png"]);
                let browser = FileBrowser::save_file(&self.dir, "terrain.png")
                    .with_title("Save map")
                    .with_filter(png);
                cx.open_file_browser("saver", browser);
            }
            if let Some(c) = cx.take_file_choice("saver") {
                cx.ext.insert(Got(c.map(|c| c.path)));
            }
        }
    }
    struct AskAgain;

    fn press(ctx: &egui::Context, core: &mut AppCore, key: egui::Key) {
        let mut i = input(1600.0, 1000.0);
        i.events = vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }];
        let _ = step(ctx, i, core, &GpuHandles::none());
        let _ = frame(ctx, core, &GpuHandles::none());
    }

    fn got(core: &mut AppCore) -> Option<Option<PathBuf>> {
        core.extensions().remove::<Got>().map(|g| g.0)
    }

    #[test]
    fn the_desktop_dialog_gets_the_question_and_its_answer_reaches_the_panel() {
        let d = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (mut core, request) = native_core(&ctx, d.path());
        assert_eq!(request.mode, crate::file_browser::BrowserMode::Save);
        assert_eq!(request.title, "Save map");
        assert_eq!(request.dir, d.path());
        assert_eq!(request.name, "terrain.png");
        let filters: Vec<_> = request.filters.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(filters, ["PNG images", "All files"]);
        // the sheet is on screen, the browser of the app is not
        let hits = HitRegistry::frame(&ctx);
        assert!(hits.by_label("Save map").is_some());
        assert!(hits.by_label("Cancel").is_some());
        assert!(hits.by_label("Show hidden files").is_none());
        assert_eq!(core.waiting_file_dialog(), Some(request.id));
        core.file_dialog_answer(request.id, NativeAnswer::Chosen(d.path().join("map")));
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(got(&mut core), Some(Some(d.path().join("map.png"))));
        assert!(!core.files.is_open());
        // closed in the desktop's dialog
        let (mut core, request) = native_core(&ctx, d.path());
        core.file_dialog_answer(request.id, NativeAnswer::Cancelled);
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(got(&mut core), Some(None));
    }

    #[test]
    fn escape_on_the_waiting_sheet_cancels_and_a_late_answer_is_ignored() {
        let ctx = egui::Context::default();
        let (mut core, first) = native_core(&ctx, Path::new("/"));
        press(&ctx, &mut core, egui::Key::Escape);
        assert_eq!(got(&mut core), Some(None));
        core.extensions().insert(AskAgain);
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        let second = core.take_requests().file_dialog.unwrap();
        assert_ne!(first.id, second.id);
        core.file_dialog_answer(first.id, NativeAnswer::Chosen("/late.png".into()));
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(got(&mut core), None);
        assert!(core.files.is_open());
        core.file_dialog_answer(second.id, NativeAnswer::Chosen("/b.png".into()));
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(got(&mut core), Some(Some("/b.png".into())));
        // Enter on the focused Cancel button cancels too
        core.extensions().insert(AskAgain);
        for _ in 0..4 {
            let _ = frame(&ctx, &mut core, &GpuHandles::none());
        }
        press(&ctx, &mut core, egui::Key::Enter);
        assert_eq!(got(&mut core), Some(None));
    }

    #[test]
    fn a_dialog_that_fails_after_a_cancel_is_not_asked_again() {
        let ctx = egui::Context::default();
        let (mut core, request) = native_core(&ctx, Path::new("/"));
        press(&ctx, &mut core, egui::Key::Escape);
        assert_eq!(got(&mut core), Some(None));
        // the host closes the dialog of a question that no longer waits
        assert_eq!(core.waiting_file_dialog(), None);
        core.file_dialog_answer(request.id, NativeAnswer::Unavailable);
        assert!(!core.files.is_open());
        core.extensions().insert(AskAgain);
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(core.take_requests().file_dialog, None);
        let hits = HitRegistry::frame(&ctx);
        assert!(hits.by_label("Show hidden files").is_some());
    }

    #[test]
    fn the_waiting_sheet_says_open_only_when_the_dialog_is_open() {
        /// Whether the line of the sheet is on screen.
        fn says_open(ctx: &egui::Context, core: &mut AppCore) -> bool {
            fn has(shape: &egui::Shape) -> bool {
                match shape {
                    egui::Shape::Text(t) => t.galley.text() == "The file dialog is open.",
                    egui::Shape::Vec(v) => v.iter().any(has),
                    _ => false,
                }
            }
            let _ = frame(ctx, core, &GpuHandles::none());
            let out = step(ctx, input(1600.0, 1000.0), core, &GpuHandles::none());
            out.shapes.iter().any(|s| has(&s.shape))
        }
        let ctx = egui::Context::default();
        let (mut core, request) = native_core(&ctx, Path::new("/"));
        assert!(!says_open(&ctx, &mut core));
        core.file_dialog_opened(request.id + 1);
        assert!(!says_open(&ctx, &mut core));
        core.file_dialog_opened(request.id);
        assert!(says_open(&ctx, &mut core));
        assert_eq!(core.waiting_file_dialog(), Some(request.id));
    }

    #[test]
    fn without_a_desktop_dialog_the_browser_of_the_app_takes_over() {
        let ctx = egui::Context::default();
        let (mut core, request) = native_core(&ctx, Path::new("/"));
        core.file_dialog_answer(request.id, NativeAnswer::Unavailable);
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert!(
            HitRegistry::frame(&ctx)
                .by_label("Show hidden files")
                .is_some()
        );
        assert!(HitRegistry::frame(&ctx).by_label("Save map").is_some());
        press(&ctx, &mut core, egui::Key::Escape);
        assert_eq!(got(&mut core), Some(None));
        // the next question goes to the browser at once
        core.extensions().insert(AskAgain);
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(core.take_requests().file_dialog, None);
        assert!(
            HitRegistry::frame(&ctx)
                .by_label("Show hidden files")
                .is_some()
        );
    }

    #[test]
    fn a_name_that_got_an_extension_asks_before_it_replaces_a_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("map.png"), "x").unwrap();
        let ctx = egui::Context::default();
        let (mut core, request) = native_core(&ctx, d.path());
        core.file_dialog_answer(request.id, NativeAnswer::Chosen(d.path().join("map")));
        let _ = frame(&ctx, &mut core, &GpuHandles::none());
        assert_eq!(got(&mut core), None);
        assert!(HitRegistry::frame(&ctx).by_label("Replace").is_some());
        // Cancel opens the desktop's dialog again with the name
        press(&ctx, &mut core, egui::Key::Escape);
        let again = core.take_requests().file_dialog.unwrap();
        assert_eq!(again.name, "map.png");
        assert_eq!(again.dir, d.path());
        assert_eq!(got(&mut core), None);
    }

    /// A panel with one text field that takes the focus on its first frame.
    struct Typer {
        text: String,
        focused: bool,
    }
    impl Panel for Typer {
        fn id(&self) -> PanelId {
            PanelId("typer")
        }
        fn title(&self) -> &str {
            "Typer"
        }
        fn slot(&self) -> Slot {
            Slot::Inspector
        }
        fn ui(&mut self, ui: &mut Ui, _cx: &mut AppCtx<'_>) {
            let r = ui.text_edit_singleline(&mut self.text);
            if !self.focused {
                r.request_focus();
                self.focused = true;
            }
        }
    }

    #[test]
    fn escape_that_ends_text_editing_keeps_the_selection() {
        let ctx = egui::Context::default();
        let mut core = AppCore::new(
            vec![Box::new(Typer {
                text: String::new(),
                focused: false,
            })],
            HostInfo::default(),
        );
        let gpu = GpuHandles::none();
        for _ in 0..2 {
            let _ = frame(&ctx, &mut core, &gpu);
        }
        assert!(ctx.egui_wants_keyboard_input());
        core.app_mut()
            .selection
            .select(terrane_core::graph::NodeId(7));
        let escape = || {
            let key = |pressed| egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            };
            let mut i = input(1600.0, 1000.0);
            i.events = vec![key(true), key(false)];
            i
        };
        // the first Escape only ends editing in the field
        let _ = step(&ctx, escape(), &mut core, &gpu);
        let _ = frame(&ctx, &mut core, &gpu);
        assert!(!ctx.egui_wants_keyboard_input());
        assert!(!core.app().selection.is_empty());
        // the next one reaches the app and clears the selection
        let _ = step(&ctx, escape(), &mut core, &gpu);
        let _ = frame(&ctx, &mut core, &gpu);
        assert!(core.app().selection.is_empty());
    }

    /// A window that closes on Escape, or a menu of egui.
    struct Opened {
        window: bool,
        menu: bool,
    }

    impl Panel for Opened {
        fn id(&self) -> PanelId {
            PanelId("opened")
        }
        fn title(&self) -> &str {
            "Opened"
        }
        fn slot(&self) -> Slot {
            Slot::Inspector
        }
        fn ui(&mut self, ui: &mut Ui, _cx: &mut AppCtx<'_>) {
            if self.window && terrane_ui_kit::escape::closes(ui.ctx()) {
                self.window = false;
            }
            let r = ui.button("Menu");
            let menu = egui::Popup::menu(&r);
            let menu = match std::mem::take(&mut self.menu) {
                true => menu.open_memory(Some(egui::SetOpenCommand::Bool(true))),
                false => menu,
            };
            menu.show(|ui| ui.label("Row"));
        }
    }

    #[test]
    fn one_escape_closes_a_window_or_a_menu_and_the_next_clears_the_selection() {
        for (window, menu) in [(true, false), (false, true)] {
            let ctx = egui::Context::default();
            let mut core =
                AppCore::new(vec![Box::new(Opened { window, menu })], HostInfo::default());
            for _ in 0..3 {
                let _ = frame(&ctx, &mut core, &GpuHandles::none());
            }
            assert_eq!(egui::Popup::is_any_open(&ctx), menu);
            core.app_mut()
                .selection
                .select(terrane_core::graph::NodeId(7));
            press(&ctx, &mut core, egui::Key::Escape);
            assert!(!core.app().selection.is_empty(), "window {window}");
            assert!(!egui::Popup::is_any_open(&ctx));
            // the key goes up, or the next press counts as a held key
            let mut up = input(1600.0, 1000.0);
            up.events = vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: Default::default(),
            }];
            let _ = step(&ctx, up, &mut core, &GpuHandles::none());
            press(&ctx, &mut core, egui::Key::Escape);
            assert!(core.app().selection.is_empty(), "window {window}");
        }
    }

    #[test]
    fn a_shortcut_of_a_disabled_action_does_nothing() {
        let ctx = egui::Context::default();
        let mut core = AppCore::shell(HostInfo::default());
        let gpu = GpuHandles::none();
        for _ in 0..2 {
            let _ = frame(&ctx, &mut core, &gpu);
        }
        let press = |key, modifiers| {
            let mut i = input(1600.0, 1000.0);
            i.events = vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }];
            i
        };
        let toasts = |core: &mut AppCore| -> Vec<String> {
            core.toasts()
                .items()
                .iter()
                .map(|t| t.text.clone())
                .collect()
        };
        // Ctrl+. with no build running: Cancel build is greyed out, so the key does nothing.
        assert!(!crate::dispatch::is_enabled(core.app(), "build.cancel"));
        let _ = step(
            &ctx,
            press(egui::Key::Period, egui::Modifiers::COMMAND),
            &mut core,
            &gpu,
        );
        let _ = frame(&ctx, &mut core, &gpu);
        assert!(
            toasts(&mut core)
                .iter()
                .all(|t| !t.contains("Cancel build")),
            "{:?}",
            toasts(&mut core)
        );
        assert_eq!(core.app().queued(), 0);
        // Ctrl+Z with nothing to undo: nothing happens either.
        let _ = step(
            &ctx,
            press(egui::Key::Z, egui::Modifiers::COMMAND),
            &mut core,
            &gpu,
        );
        let _ = frame(&ctx, &mut core, &gpu);
        assert!(toasts(&mut core).is_empty(), "{:?}", toasts(&mut core));
        // An enabled shortcut still runs: Ctrl+Alt+S hides the sidebar.
        assert!(core.app().ui.sidebar_visible);
        let ctrl_alt = egui::Modifiers::COMMAND | egui::Modifiers::ALT;
        let _ = step(&ctx, press(egui::Key::S, ctrl_alt), &mut core, &gpu);
        let _ = frame(&ctx, &mut core, &gpu);
        assert!(!core.app().ui.sidebar_visible);
    }

    /// Quit without saving leaves no work; a window that the desktop closes keeps it.
    #[test]
    fn the_end_of_a_run_keeps_only_work_that_nobody_gave_up() {
        use crate::state::autosave::{Autosaver, record::left_over};
        let dir = tempfile::tempdir().expect("tmp");
        let offered = |quit: bool, dirty: bool, program: bool| {
            let mut core = AppCore::new(Vec::new(), HostInfo::default());
            let app = core.app_mut();
            app.autosave = Autosaver::new(Some(dir.path().into()), 60);
            app.doc.mark_dirty();
            app.autosave.save_now(&app.doc).expect("save");
            if !dirty {
                app.doc.mark_saved(None);
            }
            app.ui.quit = quit;
            core.end_work(program);
            drop(core);
            let found = left_over(dir.path());
            if let Some(r) = &found {
                crate::state::autosave::record::stop_offering(dir.path(), &r.autosave);
            }
            found.is_some()
        };
        assert!(!offered(true, true, false), "Quit without saving");
        assert!(!offered(false, false, false), "saved");
        assert!(!offered(false, true, true), "a script");
        assert!(offered(false, true, false), "closed by the desktop");
    }
}
