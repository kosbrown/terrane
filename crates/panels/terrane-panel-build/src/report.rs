//! The part "Build report" of the Build tab: time, memory, the steps and the slowest nodes of the
//! running or last build, and the earlier builds.
//!
//! The facts come from [`Recorder`], which reads the memory on a thread of its own. The tab only
//! draws its [`View`], so a frame reads no file and waits for nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use egui::{
    Align, Color32, CornerRadius, Layout, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use serde_json::{Value, json};
use terrane_app_core::debug::build_report::store::{self, Earlier};
use terrane_app_core::debug::build_report::text::size;
use terrane_app_core::debug::build_report::{Ending, Recorder, Row, Start, View};
use terrane_app_core::debug::{local_day, node_types, show_folder, system_facts};
use terrane_app_core::failure::node_name;
use terrane_app_core::file_browser::{FileBrowser, FileFilter, home_dir};
use terrane_app_core::image_size::{self, ProfileWidth};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_core::build::profile::{
    BuildProfile, DEFAULT_RECOMPUTE_MAX_TILES, OnGpuFailure, ProfileCompute,
};
use terrane_core::eval::threads::IoTicket;
use terrane_core::gpu::types::ComputePolicy;
use terrane_core::graph::NodeId;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::Button;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, metrics};
use terrane_ui_kit::widgets::disclosure::Disclosure;

use crate::launch::ChildSettings;
use crate::tab::{caption, duration};

/// The part of the tab.
pub const LABEL: &str = "Build report";
/// The list of the builds before.
pub const EARLIER: &str = "Earlier builds";
pub const COPY: &str = "Copy report";
pub const SAVE: &str = "Save report...";
pub const FOLDER: &str = "Open report folder";
/// Label of the graph.
pub const GRAPH_LABEL: &str = "Memory over time";
const FILE_NAME: &str = "terrane-build-report.txt";
const SAVE_TAG: &str = "build.report";
/// Height of the graph in points.
const GRAPH_HEIGHT: f32 = 120.0;
/// Earlier builds in the list.
const EARLIER_ROWS: usize = 8;

/// The state of the part.
#[derive(Default)]
pub(crate) struct ReportPart {
    earlier: List,
    saving: Option<IoTicket<std::io::Result<()>>>,
}

/// The earlier builds: read from the folder when somebody looks.
#[derive(Default)]
enum List {
    #[default]
    Unknown,
    Reading(Receiver<Vec<Earlier>>),
    Ready(Vec<Earlier>),
}

/// The report of a build that starts now.
pub(crate) fn recorder(
    cx: &mut AppCtx<'_>,
    p: &BuildProfile,
    s: &ChildSettings,
    how: &str,
    variants: u32,
    out_dir: &Path,
) -> Arc<Recorder> {
    // names since the last frame
    cx.app.note_private();
    let image = image_size::shown(&cx.app.doc.project, ProfileWidth(p.res));
    let start = Start {
        size: [image.width, image.height],
        resume: how != "Build",
        system: system_facts(cx.gpu),
        settings: settings(cx.app, p, s, how, variants),
        nodes: node_types(cx.app),
        ..Start::default()
    };
    let dir = cx.app.log_dir.as_deref().and_then(store::dir_of);
    Recorder::new(dir, out_dir, cx.app.private.clone(), start)
}

fn settings(
    app: &AppState,
    p: &BuildProfile,
    s: &ChildSettings,
    how: &str,
    variants: u32,
) -> Vec<(String, String)> {
    let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
    let mut all: Vec<(&str, String)> = vec![("Started with", how.into())];
    let built_in = BuildProfile::built_in_named(&p.name).is_some();
    all.push((
        "Profile",
        if built_in {
            p.name.clone()
        } else {
            "own".into()
        },
    ));
    let area = match &p.region {
        None => "whole world".into(),
        Some(r) => format!(
            "a region of {:.0} x {:.0} m",
            r.max.x - r.min.x,
            r.max.y - r.min.y
        ),
    };
    all.push(("Area", area));
    all.push(("Tile", format!("{} px", p.tile)));
    all.push(("Context resolution", format!("{} px", p.context_res)));
    all.push(("Threads", s.threads.to_string()));
    // the words of the Settings window and of the tab
    let compute = match p.compute {
        ProfileCompute::Inherit => match s.compute.unwrap_or(app.prefs.perf.compute) {
            ComputePolicy::Auto => "Auto (from Settings)",
            ComputePolicy::CpuOnly => "CPU only (from Settings)",
            ComputePolicy::GpuPreferred => "GPU preferred (from Settings)",
        },
        ProfileCompute::AutoAfterBenchmark => "Auto after benchmark",
        ProfileCompute::Auto => "Auto",
        ProfileCompute::CpuOnly => "CPU only",
        ProfileCompute::GpuPreferred => "GPU preferred",
    };
    all.push(("Compute", compute.into()));
    let gpu = match &s.gpu_adapter {
        Some(a) => a.clone(),
        None => "none for the build".into(),
    };
    all.push(("Compute adapter", gpu));
    if let Some(m) = s.gpu_mem_mib {
        all.push(("GPU memory budget", format!("{m} MiB")));
    }
    let rule = match p.on_gpu_failure {
        None => format!(
            "calculate up to {DEFAULT_RECOMPUTE_MAX_TILES} tiles again on the CPU, stop for more"
        ),
        Some(OnGpuFailure::Recompute) => "calculate the tiles again on the CPU".into(),
        Some(OnGpuFailure::Stop) => "stop".into(),
    };
    all.push(("On GPU failure", rule));
    let asked = p.mem_budget.map_or("automatic".into(), size);
    all.push((
        "Memory budget",
        format!("{asked}, the build got {}", size(s.mem_budget)),
    ));
    all.push(("Own seed", yes(p.seed.is_some())));
    all.push(("Bypass cache", yes(p.bypass_cache)));
    all.push(("Low priority", yes(p.low_priority)));
    all.push(("Variants", variants.max(1).to_string()));
    let outputs = match p.outputs.len() {
        0 => "all".into(),
        n => n.to_string(),
    };
    all.push(("Outputs", outputs));
    all.into_iter().map(|(k, v)| (k.into(), v)).collect()
}

/// What scripts see of the report.
pub(crate) fn probe(r: &Recorder) -> Value {
    let v = r.view();
    json!({
        "result": v.as_ref().map(|v| v.ending.word()),
        "samples": v.as_ref().map_or(0, |v| v.points.len()),
        "steps": v.as_ref().map_or(0, |v| v.steps.len()),
        "highest_bytes": v.as_ref().map_or(0, |v| v.peaks.build),
        "cause": v.and_then(|v| v.cause.as_ref().map(|c| c.why.clone())),
    })
}

impl ReportPart {
    /// A build ended: the list is old.
    pub fn forget(&mut self) {
        self.earlier = List::Unknown;
    }

    /// Save the report to the chosen file.
    pub fn tick(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        if let Some(path) = cx.take_file_path(SAVE_TAG) {
            let st = cx.ext.get::<Saved>().map(|s| s.0.clone());
            if let (Some(text), Some(io)) = (st, cx.app.io()) {
                self.saving = Some(io.submit(move || std::fs::write(path, text)));
            }
        }
        let Some(ticket) = &self.saving else { return };
        let Some(done) = ticket.try_take() else {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        };
        self.saving = None;
        let error = match done {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e.to_string()),
            Err(e) => Some(e.to_string()),
        };
        match error {
            None => cx.app.toast(Status::Ok, "Report saved."),
            Some(e) => {
                let reason = e.split(" (os error").next().unwrap_or(&e);
                let text = format!("Cannot save the report: {reason}");
                cx.app.toast(Status::Error, text);
            }
        }
    }

    /// The part: closed while all is well, open when the build stopped.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>, r: &Arc<Recorder>) {
        let Some(v) = r.view() else { return };
        let bad = v.ending.is_bad();
        let mut part = Disclosure::new(LABEL)
            // a stop opens the part also when the user closed it during the build
            .id_salt(("build-report", Arc::as_ptr(r) as usize, bad))
            .default_open(bad);
        // an open part has these values in its rows
        if !part.is_open(ui) {
            part = part.trailing(format!("{}, {}", duration(v.seconds), size(v.peaks.build)));
        }
        let _ = part.show(ui, |ui| {
            // after a stop the report is the next thing to send
            if bad {
                stop(ui, cx.app, &v);
                buttons(ui, cx, r);
            }
            facts(ui, cx.app, &v);
            if !bad {
                buttons(ui, cx, r);
            }
            if let Some(dir) = r.dir() {
                self.earlier(ui, dir);
            }
            ui.add_space(4.0);
        });
    }

    fn earlier(&mut self, ui: &mut Ui, dir: &Path) {
        let _ = Disclosure::new(EARLIER)
            .id_salt("build-report-earlier")
            .default_open(false)
            .show(ui, |ui| {
                self.read(ui, dir);
                let List::Ready(all) = &self.earlier else {
                    return caption(ui, "Reading...");
                };
                if all.is_empty() {
                    caption(ui, "No earlier builds.");
                }
                for e in all.iter().take(EARLIER_ROWS) {
                    row(
                        ui,
                        &format!("{} x {} px", e.size[0], e.size[1]),
                        &format!("{}, {}", duration(e.seconds), size(e.memory)),
                    );
                    caption(ui, format!("{}, {}", e.ending.word(), local_day(e.at)));
                }
            });
    }

    /// Read the list on a thread of its own.
    fn read(&mut self, ui: &Ui, dir: &Path) {
        if let List::Reading(rx) = &self.earlier {
            match rx.try_recv() {
                Ok(all) => self.earlier = List::Ready(all),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => self.earlier = List::Ready(Vec::new()),
            }
        }
        if matches!(self.earlier, List::Unknown) {
            let (tx, rx) = channel();
            let (dir, ctx): (PathBuf, _) = (dir.into(), ui.ctx().clone());
            let read = move || {
                let _ = tx.send(store::earlier(&dir));
                ctx.request_repaint();
            };
            let thread = std::thread::Builder::new().name("terrane-builds".into());
            self.earlier = match thread.spawn(read) {
                Ok(_) => List::Reading(rx),
                Err(_) => List::Ready(Vec::new()),
            };
        }
    }
}

/// The report that waits for its file.
struct Saved(String);

fn buttons(ui: &mut Ui, cx: &mut AppCtx<'_>, r: &Recorder) {
    ui.add_space(4.0);
    caption(
        ui,
        "Private names are removed. Read the report before you send it.",
    );
    ui.horizontal_wrapped(|ui| {
        if ui.add(Button::new(COPY).dense(true)).clicked() {
            ui.ctx().copy_text(r.report());
            cx.app.toast(Status::Ok, "Report copied.");
        }
        if ui.add(Button::new(SAVE).dense(true)).clicked() {
            cx.ext.insert(Saved(r.report()));
            let dir = home_dir().unwrap_or_else(|| "/".into());
            let browser = FileBrowser::save_file(dir, FILE_NAME)
                .with_title("Save report")
                .with_confirm("Save")
                .with_filter(FileFilter::new("Text files", &["txt"]));
            cx.open_file_browser(SAVE_TAG, browser);
        }
        if let Some(dir) = r.dir()
            && ui.add(Button::new(FOLDER).dense(true)).clicked()
        {
            show_folder(Path::new("xdg-open"), dir);
        }
    });
}

/// After a stop: why, what to do, and where it was.
fn stop(ui: &mut Ui, app: &AppState, v: &View) {
    if let Some(c) = &v.cause {
        // the message above says it already
        if !c.told {
            text(ui, &format!("Likely cause: {}", c.why));
        }
        text(ui, c.todo_tab.unwrap_or(&c.todo));
        ui.add_space(4.0);
    }
    if let Some((step, nodes)) = &v.stopped_at {
        let mut all = vec![(*step).to_string()];
        all.extend(nodes.iter().take(2).map(|(id, part)| {
            let name = node_name(&app.doc.project.graph, app.registry(), NodeId(*id));
            format!("{name} {part} %")
        }));
        text(ui, &format!("Stopped at: {}", all.join("; ")));
    }
}

fn facts(ui: &mut Ui, app: &AppState, v: &View) {
    row(ui, "Time", &duration(v.seconds));
    if v.ending == Ending::Running {
        row(ui, "Memory now", &size(v.now.build));
    }
    row(ui, "Most memory, build", &size(v.peaks.build));
    row(ui, "Most memory, app", &size(v.peaks.app));
    if let Some(free) = v.peaks.free {
        row(ui, "Lowest free memory", &size(free));
    }
    graph(ui, v);
    // the file has the short steps too
    let steps = || v.steps.iter().filter(|s| s.1 >= 1.0);
    if steps().next().is_some() {
        title(ui, "Steps");
    }
    for (name, s, memory) in steps() {
        // a step shorter than a look at the memory has none
        let memory = match memory {
            0 => String::new(),
            m => format!(", {}", size(*m)),
        };
        row(ui, name, &format!("{}{memory}", duration(*s)));
    }
    if !v.nodes.is_empty() {
        title(
            ui,
            if v.knows_work {
                "Slowest nodes"
            } else {
                "Nodes, first to last tile"
            },
        );
    }
    let graph = &app.doc.project.graph;
    for n in &v.nodes {
        let name = node_name(graph, app.registry(), NodeId(n.id));
        let more = match n.runs {
            _ if n.open => ", not ready".into(),
            0 | 1 => String::new(),
            runs => format!(" in {runs} runs"),
        };
        row(ui, &name, &format!("{}{more}", duration(n.seconds)));
    }
}

fn text(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Body.rich(text).color(t.text)).wrap());
}

fn title(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Label.rich(text).color(t.text)));
}

/// A name and its value at the right; a long name is cut.
fn row(ui: &mut Ui, name: &str, value: &str) {
    let t = tokens(ui.ctx());
    let room = vec2(ui.available_width(), metrics::ICON);
    ui.allocate_ui_with_layout(room, Layout::right_to_left(Align::Center), |ui| {
        ui.add(egui::Label::new(TextRole::Body.rich(value).color(t.text)));
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let name = TextRole::Body.rich(name).color(t.text_secondary);
            ui.add(egui::Label::new(name).truncate());
        });
    });
}

/// The memory over time: the build with its area, the app, and the free memory as a dashed line.
/// The lines differ also without color.
///
/// The top is the whole memory of the computer, so the picture shows how near the end was.
fn graph(ui: &mut Ui, v: &View) {
    let points = &v.points[..];
    if points.len() < 2 {
        return;
    }
    let t = tokens(ui.ctx());
    title(ui, GRAPH_LABEL);
    let room = vec2(ui.available_width(), GRAPH_HEIGHT);
    let (rect, resp) = ui.allocate_exact_size(room, Sense::hover());
    let peak = points.iter().map(|p| {
        let m = &p.memory;
        m.build.max(m.app).max(m.free.unwrap_or(0))
    });
    let top = peak.max().unwrap_or(1).max(v.peaks.total.unwrap_or(1));
    let top_text = match v.peaks.total {
        Some(_) => format!("Top: {}, all memory", size(top)),
        None => format!("Top: {}", size(top)),
    };
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(GRAPH_LABEL, HitRole::Pane, &resp).with_value(size(top)),
    );
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CornerRadius::same(metrics::RADIUS_CONTROL), t.field);
    let plot = rect.shrink(4.0);
    let (first, last) = (points[0].t, points[points.len() - 1].t);
    let at = |time: f64, value: u64| -> Pos2 {
        let x = (time - first) / (last - first).max(0.001);
        let y = value as f64 / top as f64;
        pos2(
            plot.left() + plot.width() * x as f32,
            plot.bottom() - plot.height() * y as f32,
        )
    };
    let line = |get: fn(&Row) -> Option<u64>| -> Vec<Pos2> {
        let all = points.iter();
        all.filter_map(|r| Some(at(r.t, get(r)?))).collect()
    };
    let build = line(|r| Some(r.memory.build));
    let wash = Color32::from_rgba_unmultiplied(t.accent.r(), t.accent.g(), t.accent.b(), 30);
    for pair in build.windows(2) {
        let floor = |x: f32| pos2(x, plot.bottom());
        let area = vec![pair[0], pair[1], floor(pair[1].x), floor(pair[0].x)];
        p.add(Shape::convex_polygon(area, wash, Stroke::NONE));
    }
    let free = line(|r| r.memory.free);
    p.extend(Shape::dashed_line(
        &free,
        Stroke::new(1.5, t.text),
        5.0,
        4.0,
    ));
    let app = line(|r| Some(r.memory.app));
    p.line(app, Stroke::new(1.5, t.text_secondary));
    p.line(build, Stroke::new(2.0, t.accent));
    if let Some(pos) = resp.hover_pos() {
        let near = points.iter().min_by(|a, b| {
            let far = |r: &Row| (at(r.t, 0).x - pos.x).abs();
            far(a).total_cmp(&far(b))
        });
        if let Some(r) = near {
            let x = at(r.t, 0).x;
            p.vline(x, plot.y_range(), Stroke::new(1.0, t.control_border_hover));
            let m = &r.memory;
            let free = m.free.map_or("-".into(), size);
            resp.on_hover_text(format!(
                "{}\nBuild {}\nApp {}\nFree {free}",
                duration(r.t),
                size(m.build),
                size(m.app)
            ));
        }
    }
    row(ui, &top_text, &duration(v.seconds));
    ui.horizontal_wrapped(|ui| {
        key(ui, "Build", Stroke::new(2.0, t.accent), false);
        key(ui, "App", Stroke::new(1.5, t.text_secondary), false);
        key(ui, "Still free", Stroke::new(1.5, t.text), true);
    });
}

/// A short line and its name.
fn key(ui: &mut Ui, name: &str, stroke: Stroke, dashed: bool) {
    let (r, _): (Rect, _) = ui.allocate_exact_size(vec2(16.0, metrics::ICON), Sense::hover());
    let ends = [r.left_center(), r.right_center()];
    if dashed {
        ui.painter()
            .extend(Shape::dashed_line(&ends, stroke, 5.0, 4.0));
    } else {
        ui.painter().line_segment(ends, stroke);
    }
    caption(ui, name);
    ui.add_space(4.0);
}
