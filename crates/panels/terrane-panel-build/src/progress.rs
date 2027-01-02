//! What the Build tab shows, read from the child's JSON lines.
//!
//! [`PlanSummary`] is the object of `terrane plan --json` (B4): tiles, bytes, disk preflight,
//! seconds, threads and the backend of every node. [`BuildProgress`] folds the progress lines
//! of `terrane build --progress json` (start, phase, notice, tile, done, error) into the tile
//! grid, the percentage, the notices and the outcome. Both are plain data; the tab draws them.

use serde_json::Value;
use terrane_core::eval::progress::NodeRun;
use terrane_core::graph::NodeId;

/// Prefix of the command's log lines about the compute choice (e.g. why "Auto after
/// benchmark" builds on the CPU); they are shown as notices.
pub const COMPUTE_LOG_PREFIX: &str = "terrane: compute:";
/// Prefix of every log line of the command.
pub const LOG_PREFIX: &str = "terrane: ";

/// The estimate of a planned build (`terrane plan --json`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanSummary {
    pub tiles: u64,
    pub tile_px: u64,
    pub region_px: [u64; 2],
    pub threads: u64,
    pub workers: u64,
    pub output_bytes: u64,
    pub scratch_bytes: u64,
    pub refine_bytes: u64,
    /// What the check of the free disk asks for, with the tiles that wait there.
    pub disk_bytes: u64,
    pub peak_bytes: u64,
    pub budget_bytes: u64,
    pub disk_needed: u64,
    pub disk_free: Option<u64>,
    pub disk_refused: bool,
    pub seconds: f64,
    pub gpu_estimate: bool,
    /// Largest halo of a node: extra pixels a tile computes, as a fraction of the tile.
    pub halo: f64,
    pub device: Option<String>,
    /// `(node label, backend)` in graph order.
    pub backends: Vec<(String, String)>,
    pub notices: Vec<String>,
    /// Set when the computer has too little free memory for the build.
    pub memory: Option<MemoryProblem>,
}

/// A build that needs more memory than is free.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryProblem {
    pub needed: u64,
    pub free: u64,
    /// The node that needs the most.
    pub node: String,
    pub smaller: Vec<SmallerSize>,
}

/// A setting with which the build fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmallerSize {
    /// The image width in pixels.
    Image(u32),
    Context(u32),
}

impl MemoryProblem {
    /// The `memory` object of the command; `None` when the memory is enough.
    pub fn from_json(v: &Value) -> Option<Self> {
        if v.get("refused").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        let smaller = |f: &Value| {
            let px = |k: &str| u32::try_from(f.get(k)?.as_u64()?).ok();
            match f.get("changes")?.as_str()? {
                "res" => px("res").map(SmallerSize::Image),
                _ => px("context_res").map(SmallerSize::Context),
            }
        };
        let forms = v.get("smaller").and_then(Value::as_array);
        Some(Self {
            needed: num("needed"),
            free: num("free"),
            node: text(v, "node"),
            smaller: forms.into_iter().flatten().filter_map(smaller).collect(),
        })
    }
}

impl PlanSummary {
    /// Read the plan object; `None` when it is not one.
    pub fn from_json(v: &Value) -> Option<Self> {
        let num = |p: &str| v.pointer(p).and_then(Value::as_u64).unwrap_or(0);
        let nodes = v.get("nodes")?.as_array()?;
        let halo = nodes
            .iter()
            .filter_map(|n| n.get("padding").and_then(Value::as_f64))
            .fold(1.0_f64, f64::max)
            - 1.0;
        Some(Self {
            tiles: num("/tiles"),
            tile_px: num("/tile"),
            region_px: [num("/region_px/0"), num("/region_px/1")],
            threads: num("/threads"),
            workers: num("/workers"),
            output_bytes: num("/bytes/output"),
            scratch_bytes: num("/bytes/scratch"),
            refine_bytes: num("/bytes/refine"),
            disk_bytes: num("/bytes/disk"),
            peak_bytes: num("/bytes/peak"),
            budget_bytes: num("/bytes/budget"),
            disk_needed: num("/preflight/needed"),
            disk_free: v.pointer("/preflight/free").and_then(Value::as_u64),
            disk_refused: v
                .pointer("/preflight/refused")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            seconds: v
                .pointer("/seconds/total")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            gpu_estimate: v
                .pointer("/seconds/gpu_estimate")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            halo: halo.max(0.0),
            device: v.get("device").and_then(Value::as_str).map(str::to_string),
            backends: nodes
                .iter()
                .map(|n| (text(n, "label"), backend_word(&text(n, "backend"))))
                .collect(),
            notices: strings(v.get("notices")),
            memory: v.get("memory").and_then(MemoryProblem::from_json),
        })
    }

    /// Bytes on disk: output, scratch and refine levels (plan 5 "estimate of disk"), or more when
    /// many tiles wait there.
    pub fn disk_bytes(&self) -> u64 {
        let parts = self.output_bytes + self.scratch_bytes + self.refine_bytes;
        parts.max(self.disk_bytes)
    }

    /// The nodes planned on the GPU.
    pub fn gpu_nodes(&self) -> usize {
        self.backends.iter().filter(|(_, b)| b == "GPU").count()
    }
}

/// "CPU" or "GPU" for a backend tag (`cpu` or `gpu/<kernel>/<device>`).
pub fn backend_word(tag: &str) -> String {
    if tag.starts_with("gpu") {
        "GPU".into()
    } else {
        "CPU".into()
    }
}

/// How a build ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Complete,
    Cancelled,
    /// A GPU failure stopped the build (resumable).
    Stopped(String),
    /// An error before or during the build, with the command's reason.
    Failed(String),
}

impl Outcome {
    /// The word for scripts and the probe.
    pub fn name(&self) -> &'static str {
        match self {
            Outcome::Complete => "complete",
            Outcome::Cancelled => "cancelled",
            Outcome::Stopped(_) => "stopped",
            Outcome::Failed(_) => "failed",
        }
    }
}

/// State of one tile in the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileState {
    Pending,
    /// Some layers are written.
    Partial,
    Done,
    /// Taken from the journal of an earlier run.
    Skipped,
}

/// The tiles of the build region (row 0 in the south, as the build store).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileGrid {
    pub cols: u32,
    pub rows: u32,
    layers: u32,
    finished_layers: Vec<u32>,
    skipped: Vec<bool>,
}

impl TileGrid {
    /// A grid of `ceil(w / tile) x ceil(h / tile)` tiles with `layers` layers each.
    pub fn new(region_px: [u64; 2], tile_px: u64, layers: u32) -> Self {
        let tile = tile_px.max(1);
        let cols = u32::try_from(region_px[0].div_ceil(tile))
            .unwrap_or(u32::MAX)
            .max(1);
        let rows = u32::try_from(region_px[1].div_ceil(tile))
            .unwrap_or(u32::MAX)
            .max(1);
        let n = cols as usize * rows as usize;
        Self {
            cols,
            rows,
            layers: layers.max(1),
            finished_layers: vec![0; n],
            skipped: vec![false; n],
        }
    }

    fn index(&self, tx: u32, ty: u32) -> Option<usize> {
        (tx < self.cols && ty < self.rows).then(|| ty as usize * self.cols as usize + tx as usize)
    }

    /// The number of tiles.
    pub fn cells(&self) -> u64 {
        u64::from(self.cols) * u64::from(self.rows)
    }

    /// One layer of a tile is finished (written or taken from the journal).
    pub fn finish(&mut self, tx: u32, ty: u32, skipped: bool) {
        if let Some(i) = self.index(tx, ty) {
            self.finished_layers[i] = (self.finished_layers[i] + 1).min(self.layers);
            self.skipped[i] |= skipped;
        }
    }

    /// The state of a tile.
    pub fn state(&self, tx: u32, ty: u32) -> TileState {
        let Some(i) = self.index(tx, ty) else {
            return TileState::Pending;
        };
        match self.finished_layers[i] {
            0 => TileState::Pending,
            n if n < self.layers => TileState::Partial,
            _ if self.skipped[i] => TileState::Skipped,
            _ => TileState::Done,
        }
    }

    /// Finished tiles taken from the journal of an earlier run (a resume).
    pub fn skipped_tiles(&self) -> usize {
        self.skipped.iter().filter(|&&s| s).count()
    }

    /// Tiles whose every layer is finished.
    pub fn finished_tiles(&self) -> usize {
        self.finished_layers
            .iter()
            .filter(|&&n| n >= self.layers)
            .count()
    }
}

/// What the running request does now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    pub node: String,
    pub nodes_done: u64,
    pub nodes: u64,
    /// The tiles that the request makes.
    pub tiles: u64,
}

/// The progress of one build, from its JSON lines and log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuildProgress {
    /// The last phase (load, plan, sweep, export, done).
    pub phase: String,
    /// Empty after a tile until the next node runs.
    pub work: Option<Work>,
    /// The nodes of the running request, for the squares; kept until the next request.
    pub nodes: Vec<(NodeId, NodeRun, u8)>,
    /// Why the build did not start, when the memory is the reason.
    pub memory: Option<MemoryProblem>,
    pub threads: Option<u64>,
    pub backend: Option<String>,
    pub out_dir: Option<String>,
    pub estimate_s: Option<f64>,
    pub grid: TileGrid,
    /// Finished tile layers and their total (from the tile events).
    pub done: u64,
    pub total: u64,
    pub notices: Vec<String>,
    pub fallbacks: u64,
    pub files: Vec<String>,
    pub outcome: Option<Outcome>,
    pub elapsed_s: Option<f64>,
}

impl BuildProgress {
    /// Fold one line of standard output; lines that are not progress objects are ignored.
    pub fn apply_line(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        match v.get("event").and_then(Value::as_str) {
            Some("phase") => self.phase = text(&v, "phase"),
            Some("start") => self.start(&v),
            Some("work") => {
                let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
                self.work = Some(Work {
                    node: text(&v, "node"),
                    nodes_done: num("nodes_done"),
                    nodes: num("nodes"),
                    tiles: num("tiles"),
                });
            }
            Some("nodes") => {
                let nodes = v.get("nodes").and_then(Value::as_array);
                let node = |n: &Value| {
                    let (id, run, percent) = serde_json::from_value(n.clone()).ok()?;
                    Some((NodeId(id), run, percent))
                };
                self.nodes = nodes.into_iter().flatten().filter_map(node).collect();
            }
            Some("memory") => {
                self.memory = v.get("memory").and_then(MemoryProblem::from_json);
            }
            Some("notice") => self.notice(text(&v, "message")),
            Some("tile") => self.tile(&v),
            Some("done") => self.finish(&v),
            // The command ends a stopped build with an error line too: the stop is the reason.
            Some("error") if matches!(self.outcome, Some(Outcome::Stopped(_))) => {}
            Some("error") => {
                let msg = text(&v, "message");
                let code = v.get("exit_code").and_then(Value::as_i64);
                self.outcome = Some(if code == Some(2) {
                    Outcome::Cancelled
                } else {
                    Outcome::Failed(msg)
                });
            }
            _ => {}
        }
    }

    /// Fold one log line: compute notes become notices.
    pub fn apply_log(&mut self, line: &str) {
        if line.starts_with(COMPUTE_LOG_PREFIX) {
            self.notice(line.trim_start_matches(LOG_PREFIX).to_string());
        }
    }

    /// The child ended with `code`; an outcome the lines did not give is taken from the code
    /// (plan 5: 0 done, 1 error, 2 cancelled, 3 preflight refused).
    pub fn exited(&mut self, code: Option<i32>, last_log: Option<&str>) {
        if self.outcome.is_some() {
            return;
        }
        let reason = last_log
            .unwrap_or("the build command ended without a result")
            .to_string();
        self.outcome = Some(match code {
            Some(0) => Outcome::Complete,
            Some(2) => Outcome::Cancelled,
            _ => Outcome::Failed(reason),
        });
    }

    /// Whether the tiles were started: then the output folder has a journal.
    pub fn sweeping(&self) -> bool {
        matches!(self.phase.as_str(), "sweep" | "export")
    }

    /// The present step in a word.
    pub fn step(&self) -> &'static str {
        match self.phase.as_str() {
            "plan" => "plan",
            "sweep" if self.done == 0 => "prepare",
            "sweep" => "tiles",
            "export" | "done" => "files",
            _ => "start",
        }
    }

    /// The finished part, 0 ... 1: the tile layers, and of the request that runs its nodes.
    pub fn fraction(&self) -> f32 {
        if self.outcome == Some(Outcome::Complete) && self.total == 0 {
            return 1.0;
        }
        let layers = u64::from(self.grid.layers) * self.grid.cells();
        let total = if self.total > 0 { self.total } else { layers };
        let part = |w: &Work| w.tiles as f64 * w.nodes_done as f64 / w.nodes.max(1) as f64;
        let done = self.done as f64 + self.work.as_ref().map_or(0.0, part);
        (done / total.max(1) as f64).clamp(0.0, 1.0) as f32
    }

    /// Seconds left: from the speed of the tiles so far, else the plan's estimate. `None` when
    /// nothing is known, also when the build takes longer than its plan.
    pub fn remaining_s(&self, elapsed_s: f64) -> Option<f64> {
        if self.done > 0 && self.total > 0 {
            let per = elapsed_s / self.done as f64;
            return Some(per * self.total.saturating_sub(self.done) as f64);
        }
        self.estimate_s.map(|e| e - elapsed_s).filter(|s| *s > 0.0)
    }

    fn start(&mut self, v: &Value) {
        let num = |k: &str| v.get(k).and_then(Value::as_u64);
        let region = [
            v.pointer("/region_px/0").and_then(Value::as_u64),
            v.pointer("/region_px/1").and_then(Value::as_u64),
        ];
        let tile = num("tile").unwrap_or(1);
        let region = match region {
            [Some(w), Some(h)] => [w, h],
            // an older command: a square grid of `tiles`
            _ => {
                let side = (num("tiles").unwrap_or(1) as f64).sqrt().ceil() as u64;
                [side * tile, side * tile]
            }
        };
        let layers = u32::try_from(num("layers").unwrap_or(1)).unwrap_or(1);
        self.grid = TileGrid::new(region, tile, layers);
        self.threads = num("threads");
        self.backend = v.get("backend").and_then(Value::as_str).map(str::to_string);
        self.out_dir = v.get("out_dir").and_then(Value::as_str).map(str::to_string);
        self.estimate_s = v.get("estimate_seconds").and_then(Value::as_f64);
    }

    fn notice(&mut self, message: String) {
        if !message.is_empty() && !self.notices.contains(&message) {
            self.notices.push(message);
        }
    }

    fn tile(&mut self, v: &Value) {
        let at = |k: &str| {
            v.get(k)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
        };
        if let (Some(tx), Some(ty)) = (at("tx"), at("ty")) {
            let skipped = v.get("state").and_then(Value::as_str) == Some("skipped");
            self.grid.finish(tx, ty, skipped);
        }
        self.work = None;
        self.done = v.get("done").and_then(Value::as_u64).unwrap_or(self.done);
        self.total = v.get("total").and_then(Value::as_u64).unwrap_or(self.total);
    }

    fn finish(&mut self, v: &Value) {
        self.files = strings(v.get("files"));
        self.fallbacks = v.get("fallbacks").and_then(Value::as_u64).unwrap_or(0);
        self.elapsed_s = v.get("elapsed_s").and_then(Value::as_f64);
        for n in strings(v.get("notices")) {
            self.notice(n);
        }
        let message = text(v, "message");
        self.outcome = Some(match v.get("outcome").and_then(Value::as_str) {
            Some("complete") => Outcome::Complete,
            Some("cancelled") => Outcome::Cancelled,
            Some("stopped") => Outcome::Stopped(message),
            _ => Outcome::Failed(message),
        });
    }
}

/// A string field, or empty.
fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// An array of strings, or empty.
fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn feed(p: &mut BuildProgress, v: Value) {
        p.apply_line(&v.to_string());
    }

    #[test]
    fn a_build_fills_its_tile_grid_and_completes() {
        let mut p = BuildProgress::default();
        feed(&mut p, json!({"event": "phase", "phase": "plan"}));
        feed(
            &mut p,
            json!({"event": "start", "tile": 512, "region_px": [1024, 512], "tiles": 2,
                "layers": 2, "threads": 3, "backend": "cpu", "out_dir": "/o",
                "estimate_seconds": 4.0}),
        );
        assert_eq!((p.grid.cols, p.grid.rows), (2, 1));
        assert_eq!(p.remaining_s(1.0), Some(3.0));
        feed(
            &mut p,
            json!({"event": "tile", "layer": "a", "tx": 1, "ty": 0, "state": "done",
                "done": 1, "total": 4}),
        );
        assert_eq!(p.grid.state(1, 0), TileState::Partial);
        assert_eq!(p.grid.state(0, 0), TileState::Pending);
        feed(
            &mut p,
            json!({"event": "tile", "layer": "b", "tx": 1, "ty": 0, "state": "done",
                "done": 2, "total": 4}),
        );
        assert_eq!(p.grid.state(1, 0), TileState::Done);
        assert_eq!(p.grid.finished_tiles(), 1);
        assert_eq!(p.fraction(), 0.5);
        assert_eq!(p.remaining_s(2.0), Some(2.0));
        feed(
            &mut p,
            json!({"event": "notice", "message": "Blur ran on the CPU"}),
        );
        feed(
            &mut p,
            json!({"event": "notice", "message": "Blur ran on the CPU"}),
        );
        feed(
            &mut p,
            json!({"event": "done", "outcome": "complete", "files": ["h.png"], "fallbacks": 1,
                "notices": ["n"], "elapsed_s": 1.5}),
        );
        assert_eq!(p.outcome, Some(Outcome::Complete));
        assert_eq!(p.files, ["h.png"]);
        assert_eq!(p.notices, ["Blur ran on the CPU", "n"]);
        assert_eq!(p.fallbacks, 1);
    }

    /// The time before the first tile can be long: the node that runs counts.
    #[test]
    fn the_nodes_that_run_before_the_first_tile_are_shown() {
        let mut p = BuildProgress::default();
        assert_eq!(p.step(), "start");
        feed(&mut p, json!({"event": "phase", "phase": "plan"}));
        assert_eq!(p.step(), "plan");
        feed(
            &mut p,
            json!({"event": "start", "tile": 512, "region_px": [1024, 1024], "tiles": 4,
                "layers": 1, "estimate_seconds": 10.0}),
        );
        feed(&mut p, json!({"event": "phase", "phase": "sweep"}));
        assert_eq!((p.step(), p.fraction()), ("prepare", 0.0));
        feed(
            &mut p,
            json!({"event": "work", "node": "Volcano", "nodes_done": 5, "nodes": 20, "tiles": 2}),
        );
        assert_eq!(p.work.as_ref().map(|w| w.node.as_str()), Some("Volcano"));
        assert_eq!(p.fraction(), 0.125, "a quarter of 2 of the 4 tiles");
        let nodes = json!([
            [7, "done", 100],
            [3, "running", 40],
            [1, "no such state", 0]
        ]);
        feed(&mut p, json!({"event": "nodes", "nodes": nodes}));
        let (a, b) = (NodeRun::Done, NodeRun::Running);
        assert_eq!(p.nodes, [(NodeId(7), a, 100), (NodeId(3), b, 40)]);
        assert_eq!(p.remaining_s(4.0), Some(6.0));
        assert_eq!(p.remaining_s(11.0), None, "longer than the plan");
        feed(
            &mut p,
            json!({"event": "tile", "tx": 0, "ty": 0, "state": "done", "done": 1, "total": 4}),
        );
        assert_eq!((p.step(), p.fraction()), ("tiles", 0.25));
        feed(&mut p, json!({"event": "phase", "phase": "export"}));
        assert_eq!(p.step(), "files");
    }

    #[test]
    fn a_build_without_enough_memory_names_the_sizes_that_fit() {
        let memory = json!({"refused": true, "needed": 12, "free": 9, "node": "Volcano",
        "smaller": [
            {"res": 4096, "context_res": 4096, "changes": "res"},
            {"res": 8192, "context_res": 2048, "changes": "context_res"}
        ]});
        let mut p = BuildProgress::default();
        feed(&mut p, json!({"event": "memory", "memory": memory.clone()}));
        let m = p.memory.expect("a problem");
        assert_eq!((m.needed, m.free, m.node.as_str()), (12, 9, "Volcano"));
        assert_eq!(
            m.smaller,
            [SmallerSize::Image(4096), SmallerSize::Context(2048)]
        );
        let plan = json!({"nodes": [], "memory": memory});
        assert!(PlanSummary::from_json(&plan).is_some_and(|s| s.memory.is_some()));
        let enough = json!({"nodes": [], "memory": {"refused": false, "needed": 1}});
        assert!(PlanSummary::from_json(&enough).is_some_and(|s| s.memory.is_none()));
    }

    #[test]
    fn skipped_tiles_show_as_skipped() {
        let mut g = TileGrid::new([100, 100], 50, 1);
        g.finish(0, 1, true);
        g.finish(9, 9, false);
        assert_eq!(g.state(0, 1), TileState::Skipped);
        assert_eq!(g.state(9, 9), TileState::Pending);
        assert_eq!(g.finished_tiles(), 1);
        g.finish(1, 1, false);
        assert_eq!((g.finished_tiles(), g.skipped_tiles()), (2, 1));
    }

    #[test]
    fn exit_codes_give_the_outcome_when_the_lines_do_not() {
        let mut p = BuildProgress::default();
        p.exited(Some(2), None);
        assert_eq!(p.outcome, Some(Outcome::Cancelled));
        let mut p = BuildProgress::default();
        p.exited(Some(3), Some("terrane: not enough disk"));
        assert!(matches!(&p.outcome, Some(Outcome::Failed(m)) if m.contains("disk")));
        let mut p = BuildProgress::default();
        feed(
            &mut p,
            json!({"event": "error", "message": "cancelled", "exit_code": 2}),
        );
        p.exited(Some(2), None);
        assert_eq!(p.outcome.as_ref().map(Outcome::name), Some("cancelled"));
    }

    #[test]
    fn the_error_line_after_a_stop_keeps_the_stop() {
        let mut p = BuildProgress::default();
        feed(
            &mut p,
            json!({"event": "done", "outcome": "stopped", "message": "little memory"}),
        );
        feed(
            &mut p,
            json!({"event": "error", "message": "the build stopped", "exit_code": 1}),
        );
        p.exited(Some(1), None);
        assert_eq!(p.outcome, Some(Outcome::Stopped("little memory".into())));
    }

    #[test]
    fn compute_log_lines_are_notices() {
        let mut p = BuildProgress::default();
        p.apply_log("terrane: compute: no `terrane gpu bench` report; CPU");
        p.apply_log("terrane: build: 1 of 4 tiles");
        assert_eq!(p.notices, ["compute: no `terrane gpu bench` report; CPU"]);
    }

    #[test]
    fn the_plan_summary_reads_bytes_seconds_and_backends() {
        let v = json!({
            "tiles": 4, "tile": 512, "region_px": [1024, 1024], "threads": 3, "workers": 3,
            "bytes": {"output": 10, "scratch": 20, "refine": 5, "peak": 100, "budget": 200},
            "preflight": {"needed": 39, "free": 1000, "refused": false},
            "seconds": {"total": 2.5, "gpu_estimate": true},
            "device": null,
            "nodes": [
                {"label": "Noise", "backend": "gpu/1/abc", "padding": 1.0},
                {"label": "Blur", "backend": "cpu", "padding": 1.25}
            ],
            "notices": ["Pull inputs are read at 8K"]
        });
        let s = PlanSummary::from_json(&v).expect("plan");
        assert_eq!(s.disk_bytes(), 35);
        assert_eq!(s.disk_free, Some(1000));
        assert_eq!(s.halo, 0.25);
        assert_eq!(s.gpu_nodes(), 1);
        assert_eq!(s.backends[1], ("Blur".to_string(), "CPU".to_string()));
        assert!(s.gpu_estimate);
        assert_eq!(s.notices.len(), 1);
        assert!(PlanSummary::from_json(&json!({"event": "x"})).is_none());
    }
}
