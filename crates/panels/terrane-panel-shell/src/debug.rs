//! The Debug window (Help > Debug mode): frame time, slowest nodes, cache, memory, GPU and the
//! last errors, with the buttons that make the report.
//!
//! It stays open while the user works in the graph, so Escape does not close it. Close only
//! hides it: debug mode stays on, and the button "Debug" in the status bar opens it again. It
//! never asks for a frame of its own, because that would change what it measures.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use egui::{Align, Context, Layout, Ui};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::debug::{ErrorEntry, local_clock, report, slowest};
use terrane_app_core::engine_bridge::short_time;
use terrane_app_core::failure::node_name;
use terrane_app_core::file_browser::{FileBrowser, FileFilter, home_dir};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_core::eval::threads::IoTicket;
use terrane_core::graph::NodeId;
use terrane_panel_sidebar::statusbar::format_bytes;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitExt, HitRole};
use terrane_ui_kit::theme::controls::{Button, section_header};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;

use crate::frame::DialogWindow;
use crate::issues::status_word;
use crate::settings::appearance::note;

/// Title of the window.
pub const TITLE: &str = "Debug";
/// Panel id, pane and probe.
pub const PANE: &str = "debug";
pub const COPY: &str = "Copy report";
pub const SAVE: &str = "Save report...";
pub const FOLDER: &str = "Show log folder";
const CAPTION: &str = "Private names are removed. Read the report before you send it.";
const SAVE_TAG: &str = "debug.report";
const WIDTH: f32 = 360.0;
/// All sections and two errors; a small main window gets less, and the rest scrolls.
const MAX_HEIGHT: f32 = 680.0;
const FACT_HEIGHT: f32 = 16.0;

type Saving = (String, IoTicket<std::io::Result<()>>);

/// The panel that draws the window.
pub struct DebugPanel {
    saving: Option<Saving>,
    /// The program that shows a folder.
    opener: PathBuf,
}

impl Default for DebugPanel {
    fn default() -> Self {
        Self::with_opener("xdg-open")
    }
}

/// What the user asked for in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    Select(NodeId),
    Copy,
    Save,
    Folder,
}

impl Panel for DebugPanel {
    fn id(&self) -> PanelId {
        PanelId(PANE)
    }
    fn title(&self) -> &str {
        TITLE
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    /// Drawn from [`Panel::tick`]: the window floats.
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        if cx.app.debug.as_ref().is_some_and(|d| d.window_open)
            && let Some(ask) = window(ctx, cx)
        {
            self.run(ask, ctx, cx);
        }
        if let Some(Some(choice)) = cx.take_file_choice(SAVE_TAG) {
            self.save(ctx, cx, choice.path);
        }
        self.poll_save(ctx, cx.app);
        probe(cx);
    }
}

impl DebugPanel {
    /// A panel that shows folders with `opener` (tests).
    pub fn with_opener(opener: impl Into<PathBuf>) -> Self {
        Self {
            saving: None,
            opener: opener.into(),
        }
    }

    /// Show the log folder. A thread of its own waits for the opener: it can run as long as the
    /// file manager, and on an IO thread of the app that would hold up saving.
    fn show_folder(&self, dir: PathBuf) {
        let mut command = Command::new(&self.opener);
        command
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = std::thread::Builder::new()
            .name("terrane-open-folder".into())
            .spawn(move || command.status());
    }

    fn run(&mut self, ask: Ask, ctx: &Context, cx: &mut AppCtx<'_>) {
        match ask {
            Ask::Select(id) => cx.app.queue(Action::Select(vec![id])),
            Ask::Copy => {
                ctx.copy_text(report_text(ctx, cx));
                cx.app.toast(Status::Ok, "Report copied.");
            }
            Ask::Save => {
                let dir = home_dir().unwrap_or_else(|| "/".into());
                let browser = FileBrowser::save_file(dir, report::FILE_NAME)
                    .with_title("Save report")
                    .with_confirm("Save")
                    .with_filter(FileFilter::new("Text files", &["txt"]));
                cx.open_file_browser(SAVE_TAG, browser);
            }
            Ask::Folder => {
                if let Some(dir) = cx.app.log_dir.clone() {
                    self.show_folder(dir);
                }
            }
        }
    }

    fn save(&mut self, ctx: &Context, cx: &mut AppCtx<'_>, path: PathBuf) {
        let text = report_text(ctx, cx);
        let name = path.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        if let Some(io) = cx.app.io() {
            self.saving = Some((name, io.submit(move || std::fs::write(path, text))));
        }
    }

    fn poll_save(&mut self, ctx: &Context, app: &mut AppState) {
        let Some((name, ticket)) = &self.saving else {
            return;
        };
        let Some(result) = ticket.try_take() else {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        };
        let error = match result {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e.to_string()),
            Err(e) => Some(e.to_string()),
        };
        match error {
            None => app.toast(Status::Ok, format!("Saved {name}.")),
            Some(e) => {
                let reason = e.split(" (os error").next().unwrap_or(&e);
                app.toast(Status::Error, format!("Cannot save the report: {reason}"));
            }
        }
        self.saving = None;
    }
}

fn report_text(ctx: &Context, cx: &mut AppCtx<'_>) -> String {
    let size = ctx.content_rect().size();
    let window = report::Window {
        size: [size.x, size.y],
        scale: ctx.pixels_per_point(),
        dark: ctx.theme() == egui::Theme::Dark,
        view: cx.ext.get::<report::ViewData>().copied(),
    };
    report::text(cx.app, cx.gpu, cx.host, window)
}

fn probe(cx: &mut AppCtx<'_>) {
    let slowest = slowest(cx.app);
    let types = &cx.app.doc.project.graph.nodes;
    let slowest = slowest.first().and_then(|(id, _)| types.get(id));
    let d = cx.app.debug.as_ref();
    let value = json!({
        "on": d.is_some(),
        "open": d.is_some_and(|d| d.window_open),
        "log_path_set": d.is_some_and(|d| d.has_log_file()),
        "errors": d.map_or(0, |d| d.errors().len()),
        "slowest_node_type": slowest.filter(|_| d.is_some()).map(|n| &n.type_id),
    });
    cx.ext.get_or_default::<ScriptProbes>().set(PANE, value);
}

fn window(ctx: &Context, cx: &mut AppCtx<'_>) -> Option<Ask> {
    let mut ask = None;
    let mut button = None;
    let window = DialogWindow {
        title: TITLE,
        pane: PANE,
        width: WIDTH,
        max_height: MAX_HEIGHT,
        close_on_escape: false,
        centred: false,
    };
    let has_log = cx.app.debug.as_ref().is_some_and(|d| d.has_log_file());
    let r = window.show_with_footer(
        ctx,
        |ui| ask = body(ui, cx.app, cx.gpu).map(Ask::Select),
        |ui| button = footer(ui, has_log),
    );
    if r.closed
        && let Some(d) = &mut cx.app.debug
    {
        d.window_open = false;
    }
    button.or(ask)
}

fn footer(ui: &mut Ui, has_log: bool) -> Option<Ask> {
    note(ui, CAPTION);
    let mut ask = None;
    ui.horizontal_wrapped(|ui| {
        for (label, what) in [(COPY, Ask::Copy), (SAVE, Ask::Save), (FOLDER, Ask::Folder)] {
            let enabled = what != Ask::Folder || has_log;
            if ui.add_enabled(enabled, Button::new(label)).clicked() {
                ask = Some(what);
            }
        }
    });
    ask
}

/// The sections; returns the node that the user clicked.
fn body(ui: &mut Ui, app: &mut AppState, gpu: &GpuHandles) -> Option<NodeId> {
    let memory = app.debug.as_mut().and_then(|d| d.memory());
    let debug = app.debug.as_ref()?;
    ui.spacing_mut().item_spacing.y = 6.0;
    let ms = |v: Option<f64>| v.map_or_else(|| "-".into(), |v| format!("{v:.1} ms"));

    section_header(ui, "Frame time");
    fact(ui, "Last", &ms(debug.frames.last()));
    fact(ui, "Median", &ms(debug.frames.median()));
    fact(ui, "Slowest 10 %", &ms(debug.frames.p90()));

    section_header(ui, "Slowest nodes");
    let select = slow_nodes(ui, app);

    let c = app.bridge.engine().cache().stats();
    section_header(ui, "Cache");
    fact(ui, "Size", &format_bytes(c.bytes));
    fact(ui, "Entries", &c.entries.to_string());
    fact(ui, "Hits", &c.hits.to_string());
    fact(ui, "Removed", &c.evictions.to_string());

    section_header(ui, "Memory");
    if let Some(m) = memory {
        fact(ui, "Now", &format_bytes(m.now));
        fact(ui, "Highest", &format_bytes(m.highest));
    }
    let limit = app.bridge.memory_limit();
    fact(ui, "Limit for nodes", &format_bytes(limit));

    section_header(ui, "GPU");
    gpu_facts(ui, gpu);

    section_header(ui, "Last errors");
    if debug.errors().len() == 0 {
        note(ui, "No errors.");
    }
    for e in debug.errors() {
        error_row(ui, e);
    }
    select
}

fn slow_nodes(ui: &mut Ui, app: &AppState) -> Option<NodeId> {
    if let Some(ms) = app.bridge.preview_ms() {
        fact(ui, "Last preview", &short_time(ms));
    }
    let nodes = slowest(app);
    if nodes.is_empty() {
        note(ui, "No node has run yet.");
    }
    let mut select = None;
    for (id, s) in nodes {
        let name = node_name(&app.doc.project.graph, app.registry(), id);
        let time = short_time(s.time_ms.unwrap_or(0.0));
        let res = s.time_res.unwrap_or(0);
        let value = format!("{time} \u{b7} {res} px \u{b7} {}", s.backend.label());
        ui.push_id(id, |ui| {
            pair(ui, &value, |ui| {
                if ui.add(Button::new(&name)).clicked() {
                    select = Some(id);
                }
            });
        });
    }
    select
}

fn gpu_facts(ui: &mut Ui, gpu: &GpuHandles) {
    fact(ui, "Display adapter", &gpu.renderer.adapter);
    let Some(c) = &gpu.compute else {
        fact(ui, "Compute adapter", "-");
        return;
    };
    let (caps, s) = (c.executor.caps(), c.executor.status());
    fact(ui, "Compute adapter", &caps.adapter_name);
    let driver = format!("{} {}", caps.driver, caps.driver_info);
    fact(ui, "Driver", driver.trim());
    let used = format_bytes(s.pool_bytes);
    // a budget without a limit has no size to show
    let memory = match s.budget_bytes {
        u64::MAX => used,
        budget => format!("{used} / {}", format_bytes(budget)),
    };
    fact(ui, "GPU memory", &memory);
    fact(ui, "Jobs", &s.jobs_run.to_string());
    fact(ui, "Device losses", &s.device_losses.to_string());
}

fn error_row(ui: &mut Ui, e: &ErrorEntry) {
    let t = tokens(ui.ctx());
    // not "12 s ago": the window does not draw itself again when nothing else changes
    let clock = local_clock(e.at);
    let color = match e.status {
        Status::Error => t.error,
        _ => t.warn,
    };
    // the word is there too: colour is never the only signal
    let head = format!("{} \u{b7} {}", status_word(e.status), clock);
    ui.label(TextRole::Caption.rich(&head).color(color));
    let text = TextRole::Body.rich(&e.shown).color(t.text);
    ui.add(egui::Label::new(text).wrap());
}

/// A label and its value. The value is one line; the pointer shows all of a long one.
fn fact(ui: &mut Ui, label: &str, value: &str) {
    let color = tokens(ui.ctx()).text_secondary;
    ui.scope(|ui| {
        // nothing to press here, so a row needs no height for the pointer
        ui.spacing_mut().interact_size.y = FACT_HEIGHT;
        pair(ui, value, |ui| {
            ui.label(TextRole::Label.rich(label).color(color))
                .hit(ui, label, HitRole::Label);
        });
    });
}

fn pair(ui: &mut Ui, value: &str, label: impl FnOnce(&mut Ui)) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.set_max_height(ui.spacing().interact_size.y);
        label(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let text = TextRole::Body.rich(value).color(t.text);
            ui.add(egui::Label::new(text).truncate());
        });
    });
}
