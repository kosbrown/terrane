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
use terrane_ui_kit::theme::controls::{self, Button, IconButton, key_cap};
use terrane_ui_kit::theme::{Theme, ThemeSettings, tokens};
use terrane_ui_kit::tokens::{Status, metrics};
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
use crate::panel::{AppCtx, Extensions, FileDialogs, Panel, PanelId, PlaceholderPanel, Slot};
use crate::state::prefs::UiPrefs;
use crate::state::{AppState, FileRequest};

/// Product name in the window title.
pub const APP_NAME: &str = "Terrane";

/// The answer shown for a control whose behaviour has not landed yet.
pub const NOT_AVAILABLE: &str = "Not available yet.";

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
        self.synced_look = Some(self.app.prefs.ui.clone());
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
        let ctx = ui.ctx().clone();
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
        let side = |m: i8| {
            Frame::new()
                .fill(t.panel)
                .inner_margin(Margin::same(m))
                .stroke(Stroke::new(metrics::BORDER, t.separator))
        };

        let r = egui::Panel::top("terrane-menubar")
            .frame(bar(t.panel).inner_margin(Margin::symmetric(8, 2)))
            .show_separator_line(false)
            .show(ui, |ui| self.slot_ui(ui, Slot::MenuBar, gpu, false));
        register_pane(&ctx, Slot::MenuBar, r.response.rect);
        let r = egui::Panel::top("terrane-toolbar")
            .exact_size(44.0)
            .frame(bar(t.panel).stroke(Stroke::new(metrics::BORDER, t.separator)))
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
        let r = egui::Panel::bottom("terrane-statusbar")
            .exact_size(26.0)
            .frame(bar(t.window).stroke(Stroke::new(metrics::BORDER, t.separator)))
            .show(ui, |ui| self.slot_ui(ui, Slot::StatusBar, gpu, false));
        register_pane(&ctx, Slot::StatusBar, r.response.rect);
        if self.app.ui.sidebar_visible {
            let r = egui::Panel::left("terrane-sidebar")
                .default_size(240.0)
                .size_range(200.0..=360.0)
                .frame(side(10))
                .show(ui, |ui| self.slot_ui(ui, Slot::Sidebar, gpu, true));
            register_pane(&ctx, Slot::Sidebar, r.response.rect);
        }
        if self.app.ui.inspector_visible {
            let r = egui::Panel::right("terrane-inspector")
                .default_size(300.0)
                .size_range(260.0..=420.0)
                .frame(side(12))
                .show(ui, |ui| self.slot_ui(ui, Slot::Inspector, gpu, true));
            register_pane(&ctx, Slot::Inspector, r.response.rect);
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(t.canvas))
            .show(ui, |ui| {
                let h = ui.available_height();
                let r = egui::Panel::bottom("terrane-editor")
                    .default_size((h * 0.42).max(160.0))
                    .size_range(120.0..=(h - 120.0).max(121.0))
                    .frame(
                        Frame::new()
                            .fill(t.canvas)
                            .stroke(Stroke::new(metrics::BORDER, t.separator)),
                    )
                    .show(ui, |ui| self.slot_ui(ui, Slot::Editor, gpu, true));
                register_pane(&ctx, Slot::Editor, r.response.rect);
                let r = egui::CentralPanel::default()
                    .frame(Frame::new().fill(t.canvas))
                    .show(ui, |ui| self.slot_ui(ui, Slot::Viewport, gpu, false));
                register_pane(&ctx, Slot::Viewport, r.response.rect);
            });

        self.file_dialog(&ctx);
        self.end_frame_a1(&ctx);
        let _ = self.toasts.show(&ctx, 34.0);
        self.typing_last_frame = ctx.egui_wants_keyboard_input();
        self.text_field_last_frame = ctx.text_edit_focused();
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
            self.lost.message = Some(m.clone());
            self.lost.autosave = Some(if self.custom_autosave {
                self.autosave.autosave("graphics device lost")
            } else {
                self.app.autosave.save_now(&self.app.doc)
            });
        }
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
            Frame::new()
                .fill(if slot == Slot::Editor {
                    t.panel
                } else {
                    Color32::TRANSPARENT
                })
                .inner_margin(if slot == Slot::Editor {
                    Margin::symmetric(8, 4)
                } else {
                    Margin::ZERO
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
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
                    });
                });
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
        match browser.show(ctx) {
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
        match self.virtual_clock {
            Some(t) => self.app.frame_at(t),
            None => self.app.frame(),
        }
        // the appearance prefs (loaded at start-up, with the command line's `--theme` and
        // `--ui-scale` put in by the host, then changed by the keys and Settings) drive the theme
        if self.synced_look.as_ref() != Some(&self.app.prefs.ui) {
            self.theme = self.app.prefs.ui.apply_to(self.theme);
            self.synced_look = Some(self.app.prefs.ui.clone());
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
            self.files.open = Some((tag.to_string(), browser));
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
        let before = self.app.clipboard.clone();
        self.app.end_frame();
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
        if !self.app.bridge.is_idle() || self.app.queued() > 0 {
            self.requests.repaint = true;
        }
    }
}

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
        assert!((tool.height() - 44.0).abs() < 1.0, "{tool:?}");
        assert!(tool.bottom() <= side.top() + 1.0);
        assert!(side.right() <= view.left() + 1.0 && view.right() <= insp.left() + 1.0);
        assert!(view.bottom() <= edit.top() + 1.0);
        assert!(edit.bottom() <= status.top() + 1.0);
        assert!((side.width() - 240.0).abs() < 2.0, "{side:?}");
        assert!((insp.width() - 300.0).abs() < 2.0, "{insp:?}");
        assert!(status.bottom() >= 999.0);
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
}
