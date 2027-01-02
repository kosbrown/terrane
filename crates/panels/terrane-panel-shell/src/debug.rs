//! The Debug window (Help > Debug mode): frame time, slowest nodes, cache, memory, GPU and the
//! last errors, with the buttons that make the report.
//!
//! It stays open while the user works in the graph, so Escape does not close it. Close only
//! hides it: debug mode stays on, and the button "Debug" in the status bar opens it again. It
//! never asks for a frame of its own, because that would change what it measures; only while a
//! performance check runs it does, to show how far it is.
//!
//! The panel also tells the user about a report that Terrane wrote by itself: the last run or a
//! build ended without a clean end. The first one comes also with debug mode off.

use std::path::PathBuf;
use std::time::Duration;

use egui::{Align, Context, Layout, Ui};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::debug::build_report::store;
use terrane_app_core::debug::{ErrorEntry, last_run, local_clock, report, show_folder, slowest};
use terrane_app_core::engine_bridge::short_time;
use terrane_app_core::failure::node_name;
use terrane_app_core::file_browser::{FileBrowser, FileFilter, home_dir};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot, ToastEvents};
use terrane_app_core::state::AppState;
use terrane_core::eval::threads::IoTicket;
use terrane_core::graph::NodeId;
use terrane_core::perf_check::{CHECKS, CheckResult, End, time_text};
use terrane_panel_sidebar::statusbar::format_bytes;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitExt, HitRole};
use terrane_ui_kit::theme::controls::{Button, section_header};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::toast::ToastEvent;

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
/// The buttons of the performance check; each check has one with its name too.
pub const RUN_ALL: &str = "Run all";
pub const CANCEL: &str = "Cancel";
const CHECK_NOTE: &str = "Fixed projects show how fast this computer is. Your project stays as it is. \
     Do not work in Terrane until the check ends.";
const CHECK_WAITS: &str = "Wait until the build ends.";
/// The messages about a report that is there already.
pub const LAST_RUN: &str = "Terrane did not end correctly the last time. A report is in the log \
                            folder. It stays on this computer.";
pub const BUILD_LOST: &str = "The build ended without a result. For a problem, send the report in \
                              the log folder: it has all facts. Terrane does not send it.";
pub const BUILD_STOPPED: &str = "Terrane stopped during the last build. There is a report about \
                                 it. Terrane does not send it.";
/// The button of that message.
pub const REPORT_FOLDER: &str = "Open report folder";
const SAVE_TAG: &str = "debug.report";
const WIDTH: f32 = 360.0;
/// All sections and two errors; a small main window gets less, and the rest scrolls.
const MAX_HEIGHT: f32 = 680.0;
const FACT_HEIGHT: f32 = 16.0;

type Saving = (String, IoTicket<std::io::Result<()>>);

/// The panel that draws the window.
pub struct DebugPanel {
    saving: Option<Saving>,
    /// A report about a build goes to the log folder.
    writing: Option<IoTicket<std::io::Result<PathBuf>>>,
    /// The messages with a button that shows a folder.
    notices: Vec<(u64, PathBuf)>,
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
    /// Run one check, or all.
    Check(Option<usize>),
    CancelCheck,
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
        self.reports(ctx, cx);
        probe(cx);
    }
}

impl DebugPanel {
    /// A panel that shows folders with `opener` (tests).
    pub fn with_opener(opener: impl Into<PathBuf>) -> Self {
        Self {
            saving: None,
            writing: None,
            notices: Vec::new(),
            opener: opener.into(),
        }
    }

    /// Tell about the reports that Terrane writes by itself.
    fn reports(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        let soon = Duration::from_millis(100);
        if let Some(search) = &cx.app.last_run {
            match search.poll() {
                None => ctx.request_repaint_after(soon),
                Some(found) => {
                    cx.app.last_run = None;
                    let logs = cx.app.log_dir.clone();
                    if found.runs > 0 {
                        self.notice(cx, LAST_RUN, FOLDER, logs.clone());
                    }
                    if found.builds > 0 {
                        let dir = logs.as_deref().and_then(store::dir_of);
                        self.notice(cx, BUILD_STOPPED, REPORT_FOLDER, dir);
                    }
                }
            }
        }
        let head = cx.app.debug.as_mut().and_then(|d| d.take_build_report());
        if let Some(head) = head
            && let Some(dir) = cx.app.log_dir.clone()
        {
            let text = format!("{head}{}", report_text(ctx, cx));
            let write = move || last_run::write_report(&dir, &text, std::process::id());
            self.writing = cx.app.io().map(|io| io.submit(write));
        }
        if let Some(ticket) = &self.writing {
            match ticket.try_take() {
                None => ctx.request_repaint_after(soon),
                Some(done) => {
                    self.writing = None;
                    // without a report the message of the build is enough
                    if matches!(done, Ok(Ok(_))) {
                        let logs = cx.app.log_dir.clone();
                        self.notice(cx, BUILD_LOST, FOLDER, logs);
                    }
                }
            }
        }
        let events = cx.ext.get::<ToastEvents>().map(|e| e.0.clone());
        for e in events.unwrap_or_default() {
            let (ToastEvent::Action(id, _) | ToastEvent::Closed(id) | ToastEvent::Expired(id)) = e;
            let mine = self.notices.iter().position(|n| n.0 == id);
            if let Some(i) = mine {
                let (_, dir) = self.notices.remove(i);
                if matches!(e, ToastEvent::Action(..)) {
                    show_folder(&self.opener, &dir);
                }
            }
        }
    }

    /// A message with a button that shows `dir`.
    fn notice(&mut self, cx: &mut AppCtx<'_>, text: &str, button: &str, dir: Option<PathBuf>) {
        let Some(dir) = dir else { return };
        let button = vec![button.to_string()];
        let id = cx.toasts.push_actions(Status::Info, text, button, None);
        self.notices.push((id, dir));
    }

    fn run(&mut self, ask: Ask, ctx: &Context, cx: &mut AppCtx<'_>) {
        match ask {
            Ask::Select(id) => cx.app.queue(Action::Select(vec![id])),
            Ask::Copy => {
                ctx.copy_text(report_text(ctx, cx));
                cx.app.toast(Status::Ok, "Report copied.");
            }
            Ask::Check(one) => {
                let checks = match one.and_then(|i| CHECKS.get(i)) {
                    Some(c) => vec![c],
                    None => CHECKS.iter().collect(),
                };
                if let Some(d) = &cx.app.debug {
                    d.start_check(checks, cx.app, cx.gpu);
                }
            }
            Ask::CancelCheck => {
                if let Some(d) = &cx.app.debug {
                    d.check.cancel();
                }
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
                    show_folder(&self.opener, &dir);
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
        "check_running": d.is_some_and(|d| d.check.is_running()),
        "check_results": d.map_or(0, |d| d.check.results().len()),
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
        |ui| ask = body(ui, cx.app, cx.gpu),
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

/// The sections; returns what the user clicked.
fn body(ui: &mut Ui, app: &mut AppState, gpu: &GpuHandles) -> Option<Ask> {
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
    gpu_facts(ui, gpu, app.bridge.build_running());

    section_header(ui, "Last errors");
    if debug.errors().len() == 0 {
        note(ui, "No errors.");
    }
    for e in debug.errors() {
        error_row(ui, e);
    }

    section_header(ui, "Performance check");
    let check = checks(ui, app);
    select.map(Ask::Select).or(check)
}

/// The performance check: its buttons or how far it is, and the results.
fn checks(ui: &mut Ui, app: &AppState) -> Option<Ask> {
    let board = &app.debug.as_ref()?.check;
    let mut ask = None;
    if board.is_running() {
        // the only part of the window that changes without the user
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        if let Some(now) = board.now() {
            let (done, of) = now.count();
            fact(
                ui,
                &format!("{}, {} px", now.name, now.res),
                &format!("{done} of {of} nodes"),
            );
        }
        if ui.add(Button::new(CANCEL)).clicked() {
            ask = Some(Ask::CancelCheck);
        }
    } else {
        let waits = app.bridge.build_running();
        note(ui, if waits { CHECK_WAITS } else { CHECK_NOTE });
        ui.horizontal_wrapped(|ui| {
            let all = CHECKS.iter().enumerate().map(|(i, c)| (c.name, Some(i)));
            for (label, which) in all.chain([(RUN_ALL, None)]) {
                if ui.add_enabled(!waits, Button::new(label)).clicked() {
                    ask = Some(Ask::Check(which));
                }
            }
        });
    }
    for c in board.results().iter() {
        check_table(ui, c);
    }
    ask
}

/// A row for each node, a column for each size that ran.
fn check_table(ui: &mut Ui, c: &CheckResult) {
    let t = tokens(ui.ctx());
    let ran: Vec<_> = c.runs.iter().filter(|r| r.total_ms > 0.0).collect();
    ui.add_space(4.0);
    ui.label(TextRole::Body.rich(c.name).strong().color(t.text));
    if !ran.is_empty() {
        egui::Grid::new(("terrane-check", c.name))
            .num_columns(ran.len() + 2)
            .spacing([12.0, 2.0])
            .min_row_height(FACT_HEIGHT)
            .show(ui, |ui| {
                let mut row = |name: &str, cells: Vec<String>, last: &str| {
                    ui.label(TextRole::Label.rich(name).color(t.text_secondary));
                    for cell in cells {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(TextRole::Body.rich(&cell).color(t.text));
                        });
                    }
                    ui.label(TextRole::Label.rich(last).color(t.text_secondary));
                    ui.end_row();
                };
                let sizes = ran.iter().map(|r| format!("{} px", r.res));
                row("Node", sizes.collect(), "");
                for (name, ms, gpu) in c.rows() {
                    let cells = ms.iter().take(ran.len());
                    let cells = cells.map(|ms| ms.map_or("-".into(), time_text));
                    row(&name, cells.collect(), if gpu { "GPU" } else { "CPU" });
                }
                let total = ran.iter().map(|r| time_text(r.total_ms));
                row("Total", total.collect(), "");
                let memory = ran.iter().map(|r| format_bytes(r.highest));
                row("Highest memory", memory.collect(), "");
            });
    }
    for r in c.runs.iter().filter(|r| r.end != End::Done) {
        note(ui, &format!("{} px: {}.", r.res, r.end.text()));
    }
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

fn gpu_facts(ui: &mut Ui, gpu: &GpuHandles, build_running: bool) {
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
    // a budget without a limit has no size to show; the small one of the window during a build is
    // not the one that the user set
    let memory = match s.budget_bytes {
        _ if build_running => used,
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
