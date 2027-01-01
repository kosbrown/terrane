//! The report of debug mode: one plain text that the user copies or saves, reads, and gives to
//! somebody if they want to.
//!
//! It is a fixed list of facts, so nothing private comes in by accident: no document name, node
//! names, notes, values of settings, file names, environment, addresses or tokens. What is free
//! text (messages, log lines, names of adapters) goes through [`super::private::clean`].

use std::fmt::Write;
use std::time::{Duration, UNIX_EPOCH};

use terrane_core::graph::NodeId;

use super::log::RECENT;
use super::private::SharedPrivate;
use super::{crash, entry_text, issue_line, private, run_text};
use crate::ctx::{GpuHandles, HostInfo, policy_name};
use crate::engine_bridge::NodeState;
use crate::failure::utc;
use crate::state::AppState;

/// File name that Save report suggests.
pub const FILE_NAME: &str = "terrane-debug-report.txt";

/// The first line of the report. Nothing can know every private name, so the user must look.
pub const READ_FIRST: &str = "Read this report before you send it: Terrane removes the private \
                              names that it knows, but one can remain.";

/// The report goes nowhere by itself.
pub const STAYS_HERE: &str = "This report stays on this computer. Terrane does not send it.";

/// Facts about the window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Window {
    /// Size in points.
    pub size: [f32; 2],
    pub scale: f32,
    pub dark: bool,
    /// The 3D view, if it has a graphics device.
    pub view: Option<ViewData>,
}

/// The data of the 3D view on the graphics card. The viewport panel puts it into the extensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewData {
    /// Bytes sent since the start.
    pub sent_bytes: u64,
    /// Bytes of the textures that exist now.
    pub texture_bytes: u64,
}

impl ViewData {
    fn text(&self) -> String {
        let mb = |bytes: u64| format!("{:.1} MB", bytes as f64 / 1e6);
        format!(
            "3D view: sent to the GPU {}, textures {}",
            mb(self.sent_bytes),
            mb(self.texture_bytes)
        )
    }
}

/// The program and the computer.
pub(super) fn program_facts() -> Vec<String> {
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let cores = std::thread::available_parallelism().map_or(0, usize::from);
    vec![
        format!("Terrane {} ({build} build)", env!("CARGO_PKG_VERSION")),
        format!(
            "System: {} {}, {cores} cores",
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    ]
}

/// Both adapters.
pub(super) fn gpu_facts(gpu: &GpuHandles) -> Vec<String> {
    let r = &gpu.renderer;
    let mut v = vec![format!(
        "Display adapter: {} ({}{})",
        r.adapter,
        r.backend,
        if r.software { ", software" } else { "" }
    )];
    let Some(c) = &gpu.compute else {
        v.push("Compute adapter: none".into());
        return v;
    };
    let (caps, s) = (c.executor.caps(), c.executor.status());
    let used = if c.usable() { "" } else { " (not used)" };
    v.push(format!("Compute adapter: {}{used}", caps.adapter_name));
    v.push(format!("Driver: {} {}", caps.driver, caps.driver_info));
    v.push(format!(
        "GPU memory: {} of {}, jobs {}, device losses {}",
        mb(s.pool_bytes),
        mb(s.budget_bytes),
        s.jobs_run,
        s.device_losses
    ));
    v
}

pub(super) fn mb(bytes: u64) -> String {
    format!("{} MB", bytes >> 20)
}

/// The report of the app while debug mode is on; the text says so when it is off.
pub fn text(app: &mut AppState, gpu: &GpuHandles, host: &HostInfo, window: Window) -> String {
    // names that came since the last frame
    app.note_private();
    let memory = app.debug.as_mut().and_then(|d| d.memory());
    let clean = |t: &str| private::clean_with(&app.private, t);
    let mut out = String::new();
    let mut add = |line: &str| {
        out += line;
        out.push('\n');
    };
    add(READ_FIRST);
    add("");
    for fact in program_facts() {
        add(&fact);
    }
    add(&format!("Time: {}", utc(std::time::SystemTime::now())));
    add(&thread_fact(app));
    add(&format!(
        "Window: {:.0} x {:.0} points, scale {:.2}, {}, {}",
        window.size[0],
        window.size[1],
        window.scale,
        if window.dark { "dark" } else { "light" },
        host.kind.name()
    ));
    for fact in gpu_facts(gpu) {
        add(&clean(&fact));
    }
    if let Some(view) = window.view {
        add(&view.text());
    }
    if let Some(m) = memory {
        add(&format!(
            "Memory: {} now, {} highest, limit for nodes {}",
            mb(m.now),
            mb(m.highest),
            mb(app.bridge.memory_limit())
        ));
    }
    let c = app.bridge.engine().cache().stats();
    add(&format!(
        "Cache: {}, entries {}, hits {}, removed {}",
        mb(c.bytes),
        c.entries,
        c.hits,
        c.evictions
    ));
    if let Some(f) = app.debug.as_ref().map(|d| &d.frames) {
        let ms = |v: Option<f64>| v.map_or("-".into(), |v| format!("{v:.1} ms"));
        add(&format!(
            "Frame time: last {}, median {}, slowest 10 % {}",
            ms(f.last()),
            ms(f.median()),
            ms(f.p90())
        ));
    }
    add(&graph_fact(app));

    add("\nNodes");
    for id in app.doc.project.graph.nodes.keys() {
        add(&node_row(app, *id));
    }
    add("\nIssues");
    for i in &app.bridge.issues() {
        add(&issue_line(app, i));
    }
    let Some(debug) = &app.debug else {
        return out;
    };
    let checks = debug.check.results();
    if !checks.is_empty() {
        add("\nPerformance check");
    }
    for c in checks.iter() {
        add(&c.table());
    }
    drop(checks);
    add("\nLast errors");
    for e in debug.errors() {
        // cleaned when it came; a name can be known only since then
        add(&format!(
            "{} {}",
            utc(e.at),
            known(&app.private, &entry_text(e))
        ));
    }
    add("\nLast actions");
    for r in app.action_log.records() {
        add(&format!(
            "{} {}",
            r.id,
            if r.ok { "ok" } else { "not done" }
        ));
    }
    add(&format!("\nLog (last {RECENT} lines)"));
    for l in debug.guard.log().map(|l| l.recent()).unwrap_or_default() {
        let at = UNIX_EPOCH + Duration::from_secs_f64(l.at.max(0.0));
        let text = known(&app.private, &l.text).replace('\n', " ");
        add(&format!(
            "{} {} {}: {text}",
            utc(at),
            l.level.name(),
            l.target
        ));
    }
    if let Some(dir) = &app.log_dir
        && let Ok(crash) = std::fs::read_to_string(dir.join(crash::CRASH_FILE))
    {
        add("\nLast crash");
        add(&known(&app.private, &crash));
    }
    out
}

pub(super) fn thread_fact(app: &AppState) -> String {
    format!(
        "Threads: {}, compute: {}",
        app.bridge.effective_threads(),
        policy_name(app.prefs.perf.compute)
    )
}

pub(super) fn graph_fact(app: &AppState) -> String {
    let world = &app.doc.project.world;
    let size = world.rect.size();
    let g = &app.doc.project.graph;
    format!(
        "Graph: {} nodes, {} wires, world {:.0} x {:.0} m, preview up to {} px, last preview {:.0} ms",
        g.nodes.len(),
        g.edges.len(),
        size.x,
        size.y,
        world.preview_res(app.prefs.preview.res_cap),
        app.bridge.preview_ms().unwrap_or(0.0)
    )
}

/// Text that is clean already: only the names that are known. Its source files must stay.
pub(super) fn known(private: &SharedPrivate, text: &str) -> String {
    let list = private.read().unwrap_or_else(|e| e.into_inner());
    private::remove_known(text, &list).replace("/~", private::PATH)
}

fn node_row(app: &AppState, id: NodeId) -> String {
    let node = super::node_word(app, id);
    let Some(s) = app.bridge.node_status(id) else {
        return format!("{node}: {}", NodeState::Idle.word());
    };
    let mut row = format!("{node}: {}, {}", s.state.word(), run_text(s));
    let reasons = [("CPU because", &s.cpu_reason), ("fallback", &s.fallback)];
    for (what, reason) in reasons {
        if let Some(r) = reason {
            let r = private::clean_with(&app.private, r);
            // a String takes any text
            let _ = write!(row, ", {what}: {r}");
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_says_what_the_3d_view_sent() {
        let view = ViewData {
            sent_bytes: 17_640_000,
            texture_bytes: 12_780_000,
        };
        let line = "3D view: sent to the GPU 17.6 MB, textures 12.8 MB";
        assert_eq!(view.text(), line);
        let mut app = AppState::default();
        let (gpu, host) = (GpuHandles::none(), HostInfo::default());
        let mut report = |view| {
            let window = Window {
                view,
                ..Window::default()
            };
            text(&mut app, &gpu, &host, window)
        };
        assert!(report(Some(view)).lines().any(|l| l == line));
        assert!(!report(None).contains("3D view"));
    }
}
