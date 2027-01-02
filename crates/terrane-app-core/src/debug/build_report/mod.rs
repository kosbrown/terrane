//! The report of a build: what it did, how much memory it took, and how long each step ran.
//!
//! Every build has one, also with debug mode off.
//!
//! - [`Recorder`] collects the facts while the build runs. Each fact is one JSON line in a file,
//!   written at once, so the facts are there also when the system stops the build or the app.
//! - [`Facts`] puts the lines together again. The app, the search at the next start and the tests
//!   use the same code.
//! - [`text`] makes the report from them, and [`View`] the part that the Build tab draws.
//! - [`store`] has the folder: the file that is written now, the search for a file without an end,
//!   the list of the earlier builds, and the removal of old ones.
//!
//! No fact has private data: nodes have their type and number, and free text goes through
//! [`super::private`] before it is written. Nothing is sent anywhere.

mod cause;
mod recorder;
pub mod store;
pub mod text;
mod view;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{private::SharedPrivate, report};

pub use cause::Cause;
pub use recorder::Recorder;
pub use view::{Row, View, rows};

/// Lines of the build process that the report shows.
const LOG_LINES: usize = 40;
/// Events that the report shows: the first ones, and the newest.
const FIRST_EVENTS: usize = 50;
const EVENTS: usize = 200;

/// The step from the first simulation to the first new tile. The build process does not tell
/// when the work on that tile begins.
pub const PREPARE: &str = "Prepare, first tile";

/// What is known before the build process starts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Start {
    pub version: String,
    /// Changes when the computer starts again.
    pub boot: String,
    /// The process of the app.
    pub app: u32,
    /// Unix seconds.
    pub at: f64,
    /// The image, pixels.
    pub size: [u32; 2],
    /// It continues an earlier build.
    pub resume: bool,
    /// The program and the computer, one fact in a line.
    pub system: Vec<String>,
    /// Name and value.
    pub settings: Vec<(String, String)>,
    /// The number, the type and the name of the type of each node.
    pub nodes: Vec<(u64, String, String)>,
}

impl Start {
    /// "Volcano (node 1, landform.volcano)".
    fn node(&self, id: u64) -> String {
        match self.nodes.iter().find(|n| n.0 == id) {
            Some((_, kind, name)) => format!("{name} (node {id}, {kind})"),
            None => format!("node {id}"),
        }
    }

    /// "Volcano 1".
    fn short_node(&self, id: u64) -> String {
        let name = self.nodes.iter().find(|n| n.0 == id);
        format!("{} {id}", name.map_or("Node", |n| &n.2))
    }
}

/// What the build process tells before its first step; an older one tells less.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub tiles: u64,
    pub layers: u64,
    pub tile: u64,
    pub region_px: [u64; 2],
    pub nodes: u64,
    pub threads: u64,
    pub workers: u64,
    pub backend: String,
    #[serde(alias = "estimate_seconds")]
    pub seconds: Option<f64>,
    /// The memory that it must have, and the most that it will take; bytes.
    pub memory_needed: Option<u64>,
    pub memory_peak: Option<u64>,
    pub memory_budget: Option<u64>,
    pub disk_needed: Option<u64>,
    pub disk_free: Option<u64>,
}

/// The memory at one moment, bytes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sample {
    /// The build process: the highest since the sample before.
    pub build: u64,
    pub app: u64,
    /// The memory of both that the system moved to the disk.
    #[serde(skip_serializing_if = "is_zero")]
    pub swap: u64,
    pub free: Option<u64>,
    pub total: Option<u64>,
    /// How much of the time all programs waited for memory in the last 10 s, percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<f32>,
    /// The temporary files of the build on the disk.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk: Option<u64>,
    /// The nodes that worked since the sample before and how much of each is ready, percent.
    /// `None`: as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<Vec<(u64, u8)>>,
    /// How many programs the system stopped since the start of the build to get memory. It is
    /// here when it changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kills: Option<u64>,
}

#[expect(clippy::trivially_copy_pass_by_ref)] // serde asks for a reference
fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// The result that the build process tells.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Done {
    /// "complete", "cancelled", "stopped" or "failed".
    pub outcome: String,
    pub message: String,
    pub fallbacks: u64,
    pub tiles_written: u64,
    pub tiles_skipped: u64,
    pub peak_scratch_bytes: u64,
}

/// How the build process ended.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct End {
    pub signal: Option<i32>,
    pub code: Option<i32>,
    /// The type and the size of each file.
    pub files: Vec<(String, u64)>,
    /// The user closed Terrane.
    pub closed: bool,
    /// Terrane or the computer stopped; the next start of Terrane wrote this.
    pub lost: bool,
    /// The computer started again since then.
    pub new_boot: bool,
    /// How many programs the system stopped after the last sample to get memory.
    pub kills: Option<u64>,
    /// Unix seconds.
    pub at: Option<f64>,
}

/// One kind of line in the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "fact", rename_all = "snake_case")]
pub enum What {
    Start(Box<Start>),
    /// The build process runs.
    Process {
        pid: u32,
    },
    Plan(Plan),
    /// The next of some variants begins: each has a plan and tiles of its own.
    Variant {
        index: u64,
        count: u64,
    },
    Phase {
        phase: String,
    },
    /// A node begins.
    Begin {
        node: u64,
    },
    /// It ended, `s` seconds after it began. Its tiles take turns with those of other nodes, so
    /// this is not only work.
    Ran {
        node: u64,
        s: f64,
    },
    /// Short runs since the last line: node, runs, seconds.
    Short {
        runs: Vec<(u64, u32, f64)>,
    },
    /// The seconds in which each node worked since the last line.
    Work {
        nodes: Vec<(u64, f64)>,
    },
    /// The memory of the build was so high between two samples.
    Peak {
        build: u64,
    },
    /// Finished parts of tiles; `skipped` were ready before.
    Tiles {
        done: u64,
        total: u64,
        skipped: u64,
    },
    Memory(Sample),
    /// A notice, a warning or another event.
    Note {
        text: String,
    },
    /// A line of the build process.
    Log {
        text: String,
    },
    Cancel,
    Done(Done),
    End(End),
}

/// One line of the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    /// Seconds since the start of the build.
    pub t: f64,
    #[serde(flatten)]
    pub what: What,
}

/// A step of the build, in the words of the Build tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub name: &'static str,
    /// Its first start.
    pub at: f64,
    pub seconds: f64,
    /// The highest memory of the build process, and the lowest free memory.
    pub build: u64,
    pub free: Option<u64>,
}

/// The time of one node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeTime {
    pub runs: u32,
    /// From its begin to its end.
    pub seconds: f64,
    /// The part of it in which the node worked.
    pub work: f64,
    /// The highest memory of the build process while it worked.
    pub build: u64,
    /// It began then and is not ready.
    pub since: Option<f64>,
}

/// A sample with its time, and the place of its nodes in [`Facts::ran`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moment {
    pub t: f64,
    pub memory: Sample,
    ran: usize,
}

/// How a build ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    Running,
    Complete,
    Cancelled,
    /// The user closed Terrane during the build.
    Closed,
    /// A check before the start said no.
    Refused,
    /// It stopped itself, and Resume continues it.
    Stopped,
    Failed,
    /// A signal from outside ended it, or asked it to end.
    Killed,
    /// Terrane or the computer stopped during the build.
    Lost,
}

impl Ending {
    /// A word for a list.
    pub const fn word(self) -> &'static str {
        match self {
            Ending::Running => "Running",
            Ending::Complete => "Complete",
            Ending::Cancelled | Ending::Closed => "Cancelled",
            Ending::Refused => "Did not start",
            Ending::Stopped => "Stopped",
            Ending::Failed => "Failed",
            Ending::Killed => "Stopped from outside",
            Ending::Lost => "Terrane stopped",
        }
    }

    /// It ended, and not as the user wanted.
    pub const fn is_bad(self) -> bool {
        !matches!(
            self,
            Ending::Running | Ending::Complete | Ending::Cancelled | Ending::Closed
        )
    }
}

/// Everything that the lines of one build tell.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub start: Start,
    pub pid: Option<u32>,
    pub plan: Option<Plan>,
    /// The number of the variant that runs, and of all.
    pub variant: Option<(u64, u64)>,
    pub steps: Vec<Step>,
    pub nodes: BTreeMap<u64, NodeTime>,
    /// Done, in all, ready before.
    pub tiles: (u64, u64, u64),
    /// When the last tile was ready.
    pub last_tile: Option<f64>,
    pub memory: Vec<Moment>,
    /// The sets of nodes that ran, in the order of time.
    ran: Vec<Vec<(u64, u8)>>,
    pub events: Vec<(f64, String)>,
    /// Events that are not in `events`.
    pub lost_events: usize,
    pub log: VecDeque<String>,
    pub cancel: bool,
    pub done: Option<Done>,
    pub end: Option<End>,
    /// The time of the last line.
    pub last: f64,
    /// Lines that could not be read.
    pub damaged: usize,
    step: Option<(usize, f64)>,
    /// The build process tells which nodes work.
    works: bool,
    /// The nodes that did something since the last sample.
    touched: BTreeSet<u64>,
    /// The highest memory since the last sample.
    peak: u64,
}

impl Facts {
    /// Read the text of a file. A line that is not whole is left out.
    pub fn read(text: &str) -> Self {
        let mut facts = Self::default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str(line) {
                Ok(fact) => facts.add(fact),
                Err(_) => facts.damaged += 1,
            }
        }
        facts
    }

    /// A copy without the names that are known only since a line was written. Not done on the
    /// whole report: a user's frame "Outputs" must not take a word of Terrane out of it.
    fn without_names(&self, private: &SharedPrivate) -> Self {
        let mut f = self.clone();
        let texts = (f.start.system.iter_mut())
            .chain(f.start.settings.iter_mut().map(|(_, v)| v))
            .chain(f.events.iter_mut().map(|(_, t)| t))
            .chain(&mut f.log)
            .chain(f.done.as_mut().map(|d| &mut d.message));
        for t in texts {
            *t = report::known(private, t);
        }
        f
    }

    /// Add one fact.
    pub fn add(&mut self, fact: Fact) {
        let t = fact.t;
        // what the next start adds says nothing about the time of the build
        let lost = matches!(&fact.what, What::End(e) if e.lost);
        if !lost {
            self.last = self.last.max(t);
        }
        match fact.what {
            What::Start(s) => self.start = *s,
            What::Process { pid } => self.pid = Some(pid),
            What::Plan(p) => self.plan = Some(p),
            What::Variant { index, count } => {
                self.variant = Some((index, count));
                self.tiles = (0, 0, 0);
            }
            What::Phase { phase } => {
                let name = match phase.as_str() {
                    "load" => "Start",
                    "plan" => "Plan",
                    "sweep" => PREPARE,
                    "export" => "Files",
                    _ => return,
                };
                self.begin_step(t, name);
            }
            What::Begin { node } => {
                // its first work has a line of its own when the process tells which nodes work
                if !self.works {
                    self.touched.insert(node);
                }
                let n = self.nodes.entry(node).or_default();
                n.runs += 1;
                n.since = Some(t);
            }
            What::Ran { node, s } => {
                // its last tile can be long ago when the process tells which nodes work
                if !self.works {
                    self.touched.insert(node);
                }
                let n = self.nodes.entry(node).or_default();
                n.seconds += s;
                n.since = None;
            }
            What::Short { runs } => {
                for (node, count, s) in runs {
                    self.touched.insert(node);
                    let n = self.nodes.entry(node).or_default();
                    n.runs += count;
                    n.seconds += s;
                }
            }
            What::Work { nodes } => {
                self.works = true;
                for (node, s) in nodes {
                    self.touched.insert(node);
                    self.nodes.entry(node).or_default().work += s;
                }
            }
            What::Peak { build } => {
                self.credit(build, None);
                self.touched.clear();
                self.peak = self.peak.max(build);
            }
            What::Tiles {
                done,
                total,
                skipped,
            } => {
                if done > skipped {
                    self.last_tile = Some(t);
                    self.begin_step(t, "Tiles");
                }
                self.tiles = (done, total, skipped);
            }
            What::Memory(m) => self.sample(t, m),
            What::Note { text } => self.event(t, text),
            What::Log { text } => {
                if self.log.len() == LOG_LINES {
                    self.log.pop_front();
                }
                self.log.push_back(text);
            }
            What::Cancel => {
                self.cancel = true;
                self.event(t, "The user cancelled the build.".into());
            }
            What::Done(d) => {
                // the error line after a result says less than the result
                let known = self.done.as_ref().is_some_and(|d| d.outcome != "failed");
                if !known {
                    self.done = Some(d);
                }
            }
            What::End(e) => {
                self.end_step(self.last);
                for n in self.nodes.values_mut() {
                    if let Some(since) = n.since {
                        n.seconds += (self.last - since).max(0.0);
                    }
                }
                self.end = Some(e);
            }
        }
    }

    fn event(&mut self, t: f64, text: String) {
        if self.events.iter().any(|(_, e)| *e == text) {
            return;
        }
        if self.events.len() == EVENTS {
            self.events.remove(FIRST_EVENTS);
            self.lost_events += 1;
        }
        self.events.push((t, text));
    }

    fn end_step(&mut self, t: f64) {
        if let Some((i, at)) = self.step.take() {
            self.steps[i].seconds += (t - at).max(0.0);
        }
    }

    /// A build of variants comes to the same steps again: each has one row.
    fn begin_step(&mut self, t: f64, name: &'static str) {
        if self.step.is_some_and(|(i, _)| self.steps[i].name == name) {
            return;
        }
        self.end_step(t);
        let i = self.steps.iter().position(|s| s.name == name);
        let i = i.unwrap_or_else(|| {
            self.steps.push(Step {
                name,
                at: t,
                ..Step::default()
            });
            self.steps.len() - 1
        });
        self.step = Some((i, t));
    }

    fn sample(&mut self, t: f64, mut m: Sample) {
        if let Some(run) = m.run.take() {
            self.ran.push(run);
        }
        self.credit(m.build, m.free);
        self.touched.clear();
        m.build = m.build.max(std::mem::take(&mut self.peak));
        self.memory.push(Moment {
            t,
            memory: m,
            ran: self.ran.len(),
        });
    }

    /// The step that runs and the nodes that worked since the last sample had this memory.
    fn credit(&mut self, build: u64, free: Option<u64>) {
        if let Some((i, _)) = self.step {
            let s = &mut self.steps[i];
            s.build = s.build.max(build);
            s.free = least(s.free, free);
        }
        for (id, n) in &mut self.nodes {
            if self.touched.contains(id) || (!self.works && n.since.is_some()) {
                n.build = n.build.max(build);
            }
        }
    }

    /// The nodes that worked at a moment.
    pub fn ran_at(&self, m: &Moment) -> &[(u64, u8)] {
        let i = m.ran.checked_sub(1);
        i.and_then(|i| self.ran.get(i)).map_or(&[], Vec::as_slice)
    }

    /// The step that runs now, or that ran when the last line came.
    pub fn step(&self) -> Option<&Step> {
        match self.step {
            Some((i, _)) => self.steps.get(i),
            // after the end: the step that began last
            None => self.steps.last(),
        }
    }

    /// The seconds of a step until the last line.
    pub fn step_seconds(&self, s: &Step) -> f64 {
        let open = (self.step).filter(|(i, _)| self.steps[*i].name == s.name);
        s.seconds + open.map_or(0.0, |(_, at)| (self.last - at).max(0.0))
    }

    /// True when [`Self::node_seconds`] is only the work of a node. Else its time goes from its
    /// first to its last tile.
    pub fn knows_work(&self) -> bool {
        self.works
    }

    /// The seconds of a node until the last line.
    pub fn node_seconds(&self, n: &NodeTime) -> f64 {
        if self.works {
            return n.work;
        }
        let open = n.since.filter(|_| self.end.is_none());
        n.seconds + open.map_or(0.0, |at| (self.last - at).max(0.0))
    }

    /// The nodes by their time, the slowest first.
    pub fn slowest(&self) -> Vec<(u64, &NodeTime)> {
        let mut all: Vec<_> = self.nodes.iter().map(|(id, n)| (*id, n)).collect();
        all.sort_by(|a, b| self.node_seconds(b.1).total_cmp(&self.node_seconds(a.1)));
        all
    }

    /// The type and the number of a node.
    pub fn node(&self, id: u64) -> String {
        self.start.node(id)
    }

    /// The same in a short form.
    pub fn short_node(&self, id: u64) -> String {
        self.start.short_node(id)
    }

    /// The nodes that are not ready, those that worked last first. With each: how much is ready,
    /// percent, when it worked last.
    pub fn open_nodes(&self) -> Vec<(u64, Option<u8>)> {
        let last = self.memory.last().map_or(&[][..], |m| self.ran_at(m));
        let open = self.nodes.iter().filter(|(_, n)| n.since.is_some());
        let part = |id: u64| last.iter().find(|n| n.0 == id).map(|n| n.1);
        let mut all: Vec<_> = open.map(|(id, _)| (*id, part(*id))).collect();
        all.sort_by_key(|n| n.1.is_none());
        all
    }

    /// Finished tiles, tiles in all, and the tiles that were ready before.
    pub fn tile_count(&self) -> Option<(u64, u64, u64)> {
        let layers = self.plan.as_ref().map_or(1, |p| p.layers.max(1));
        let (done, total, skipped) = self.tiles;
        match &self.plan {
            _ if total > 0 => Some((done / layers, total / layers, skipped / layers)),
            Some(p) if p.tiles > 0 => Some((0, p.tiles, 0)),
            _ => None,
        }
    }

    /// The highest memory of the build process, of the app, and the lowest free memory.
    pub fn peaks(&self) -> Sample {
        let all = self.memory.iter().map(|m| &m.memory);
        // a build can end before the next sample
        let peak = Sample {
            build: self.peak,
            ..Sample::default()
        };
        all.fold(peak, |a, b| worst(&a, b))
    }

    pub fn ending(&self) -> Ending {
        let Some(end) = &self.end else {
            return Ending::Running;
        };
        let told = self.done.as_ref().map(|d| d.outcome.as_str());
        match told {
            _ if end.lost => Ending::Lost,
            _ if end.closed => Ending::Closed,
            Some("complete") => Ending::Complete,
            Some("cancelled") if self.cancel => Ending::Cancelled,
            // the build process ends in the same way when another program asks it to
            Some("cancelled") => Ending::Killed,
            Some("stopped") => Ending::Stopped,
            _ if end.code == Some(3) => Ending::Refused,
            _ if end.signal.is_some() && !self.cancel => Ending::Killed,
            None if self.cancel => Ending::Cancelled,
            None if end.code == Some(0) => Ending::Complete,
            _ => Ending::Failed,
        }
    }
}

fn least(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The most of each program and the least free memory.
fn worst(a: &Sample, b: &Sample) -> Sample {
    Sample {
        build: a.build.max(b.build),
        app: a.app.max(b.app),
        swap: a.swap.max(b.swap),
        free: least(a.free, b.free),
        total: b.total.or(a.total),
        wait: match (a.wait, b.wait) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        },
        disk: a.disk.max(b.disk),
        run: None,
        kills: a.kills.max(b.kills),
    }
}

/// The facts in one progress line of the build process. Lines about nodes and tiles come often:
/// the [`Recorder`] counts them.
fn facts_of(v: &Value) -> Vec<What> {
    let word = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    match v["event"].as_str().unwrap_or_default() {
        "phase" => vec![What::Phase {
            phase: word("phase"),
        }],
        "start" => match serde_json::from_value::<Plan>(v.clone()) {
            Ok(p) => vec![What::Plan(p)],
            Err(_) => Vec::new(),
        },
        "notice" => vec![What::Note {
            text: word("message"),
        }],
        "memory" => {
            let size = |k: &str| v["memory"][k].as_u64().map_or("?".into(), text::size);
            let (needed, free) = (size("needed"), size("free"));
            vec![What::Note {
                text: format!("The check before the start: needs {needed}, {free} is free."),
            }]
        }
        "variant" => vec![What::Variant {
            index: v["index"].as_u64().unwrap_or(0),
            count: v["count"].as_u64().unwrap_or(0),
        }],
        "done" => {
            let mut all: Vec<What> = (v["notices"].as_array().into_iter().flatten())
                .filter_map(|n| n.as_str())
                .map(|n| What::Note { text: n.into() })
                .collect();
            // a null message is no text
            let mut v = v.clone();
            if v["message"].is_null() {
                v["message"] = "".into();
            }
            all.extend(serde_json::from_value(v).map(What::Done));
            all
        }
        "error" => {
            let cancelled = v["exit_code"].as_i64() == Some(2);
            vec![What::Done(Done {
                outcome: if cancelled { "cancelled" } else { "failed" }.into(),
                message: word("message"),
                ..Done::default()
            })]
        }
        // only for the squares and the progress bar
        "work" | "nodes" | "busy" | "tile" | "" => Vec::new(),
        // an event of a newer build process: better in the report than lost
        other => vec![What::Note {
            text: format!("{other}: {}", rest(v)),
        }],
    }
}

/// The values of an event that this version does not know.
fn rest(v: &Value) -> String {
    let all = v.as_object().into_iter().flatten();
    let all = all.filter(|(k, _)| *k != "event").map(|(k, v)| match v {
        Value::String(s) => format!("{k} {s}"),
        v => format!("{k} {v}"),
    });
    all.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
