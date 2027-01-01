//! What a build writes to the log of debug mode: its settings at the start, each phase, the
//! finished tiles, the time of each node, the memory at least every [`PERIOD_S`] seconds, and the
//! end. So a log of a stopped build tells what took the memory and the time.

use std::collections::BTreeMap;

use terrane_core::build::profile::BuildProfile;
use terrane_core::eval::memory::Memory;
use terrane_core::eval::progress::NodeRun;
use terrane_core::graph::NodeId;

use crate::progress::BuildProgress;

/// The target of the lines.
pub const TARGET: &str = "build";
/// A line with the memory comes at least this often.
pub const PERIOD_S: f64 = 10.0;
/// Shorter times of a node are not written.
const SHORT_S: f64 = 1.0;

/// The memory at one moment, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub app: u64,
    pub build: u64,
    /// The memory of both that the system moved out (swap).
    pub swapped: u64,
    pub system: Option<Memory>,
}

impl Sample {
    /// The most of every program, and the least free memory.
    fn worst(self, other: Self) -> Self {
        let less = |a: Memory, b: Memory| if a.available <= b.available { a } else { b };
        Self {
            app: self.app.max(other.app),
            build: self.build.max(other.build),
            swapped: self.swapped.max(other.swapped),
            system: match (self.system, other.system) {
                (Some(a), Some(b)) => Some(less(a, b)),
                (a, b) => a.or(b),
            },
        }
    }

    fn text(&self) -> String {
        let mut s = format!("build {}, app {}", mb(self.build), mb(self.app));
        if self.swapped > 0 {
            s += &format!(", moved to swap {}", mb(self.swapped));
        }
        if let Some(m) = self.system {
            s += &format!(", free {} of {}", mb(m.available), mb(m.total));
        }
        s
    }
}

fn mb(bytes: u64) -> String {
    format!("{} MB", bytes >> 20)
}

/// The line at the start: the settings that change the memory and the time.
pub fn start_line(p: &BuildProfile, threads: u32, flags: &[&str], now: &Sample) -> String {
    let budget = p.mem_budget.map_or_else(|| "automatic".into(), mb);
    let part = if p.region.is_some() { ", a region" } else { "" };
    let flags = if flags.is_empty() {
        String::new()
    } else {
        format!(", {}", flags.join(" "))
    };
    format!(
        "start: {} px{part}, context {} px, tile {} px, {threads} threads, compute {:?}, memory budget {budget}{flags}. Memory: {}",
        p.res,
        p.context_res,
        p.tile,
        p.compute,
        now.text()
    )
}

/// Follows one build and gives the lines for the log.
#[derive(Debug, Default)]
pub struct BuildLog {
    phase: String,
    tiles: u64,
    /// When each node that runs began.
    began: BTreeMap<NodeId, f64>,
    /// The seconds of each node, in all requests.
    spent: BTreeMap<NodeId, f64>,
    /// The worst memory since the last line with the memory, and of the whole build.
    since: Sample,
    all: Sample,
    told_at: f64,
}

impl BuildLog {
    /// The new lines at second `t`. `name` gives the kind of a node.
    pub fn follow(
        &mut self,
        t: f64,
        p: &BuildProgress,
        now: Sample,
        name: &dyn Fn(NodeId) -> String,
    ) -> Vec<String> {
        self.since = self.since.worst(now);
        self.all = self.all.worst(now);
        let mut lines = Vec::new();
        let runs = |id: &NodeId| {
            let found = p.nodes.iter().find(|(n, ..)| n == id);
            found.is_some_and(|(_, run, _)| *run == NodeRun::Running)
        };
        let ended: Vec<NodeId> = self.began.keys().copied().filter(|n| !runs(n)).collect();
        for id in ended {
            let s = t - self.began.remove(&id).unwrap_or(t);
            *self.spent.entry(id).or_default() += s;
            if s >= SHORT_S {
                lines.push(format!("{t:.0} s: {} ran for {s:.1} s", name(id)));
            }
        }
        for (id, ..) in p.nodes.iter().filter(|(_, r, _)| *r == NodeRun::Running) {
            self.began.entry(*id).or_insert(t);
        }
        let step = p.phase != self.phase || p.done != self.tiles;
        if step || t - self.told_at >= PERIOD_S {
            self.phase.clone_from(&p.phase);
            self.tiles = p.done;
            let running: Vec<String> = self.began.keys().map(|n| name(*n)).collect();
            let running = if running.is_empty() {
                String::new()
            } else {
                format!(" Running: {}.", running.join(", "))
            };
            lines.push(format!(
                "{t:.0} s: {}, {} of {} tiles. Memory: {}.{running}",
                self.phase,
                p.done,
                p.total,
                self.since.text()
            ));
            self.told_at = t;
            self.since = now;
        }
        lines
    }

    /// The lines at the end: the result, the most memory, and the nodes that took the most time.
    pub fn end(mut self, t: f64, outcome: &str, name: &dyn Fn(NodeId) -> String) -> Vec<String> {
        for (id, at) in std::mem::take(&mut self.began) {
            *self.spent.entry(id).or_default() += t - at;
        }
        let mut nodes: Vec<(NodeId, f64)> = self.spent.into_iter().collect();
        nodes.sort_by(|a, b| b.1.total_cmp(&a.1));
        nodes.retain(|n| n.1 >= SHORT_S);
        let mut lines = vec![format!(
            "end: {outcome} after {t:.0} s. The most memory: {}",
            self.all.text()
        )];
        if !nodes.is_empty() {
            // Nodes that run at the same time count both.
            let list = nodes.iter().map(|(n, s)| format!("{} {s:.0} s", name(*n)));
            lines.push(format!("time: {}", list.collect::<Vec<_>>().join(", ")));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    fn sample(app: u64, build: u64, free: u64) -> Sample {
        let (total, available) = (32_000 * MB, free * MB);
        Sample {
            app: app * MB,
            build: build * MB,
            swapped: 0,
            system: Some(Memory { total, available }),
        }
    }

    fn name(id: NodeId) -> String {
        format!("node {}", id.0)
    }

    #[test]
    fn the_start_tells_the_settings() {
        let p = BuildProfile {
            res: 8192,
            context_res: 1024,
            mem_budget: Some(7168 * MB),
            ..BuildProfile::default()
        };
        let s = start_line(&p, 4, &["--resume", "--force"], &sample(900, 0, 20_000));
        for part in [
            "8192 px",
            "context 1024 px",
            "4 threads",
            "budget 7168 MB, --resume --force",
            "app 900 MB, free 20000 MB of 32000 MB",
        ] {
            assert!(s.contains(part), "{part}: {s}");
        }
    }

    #[test]
    fn the_lines_tell_the_nodes_and_the_worst_memory() {
        let mut log = BuildLog::default();
        let mut p = BuildProgress {
            phase: "sweep".into(),
            total: 16,
            nodes: vec![(NodeId(3), NodeRun::Running, 10)],
            ..BuildProgress::default()
        };
        let first = log.follow(0.0, &p, sample(900, 100, 9_000), &name);
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            log.follow(4.0, &p, sample(800, 7_000, 2_000), &name)
                .is_empty()
        );
        let l = log.follow(10.0, &p, sample(800, 3_000, 6_000), &name);
        assert_eq!(
            l,
            [
                "10 s: sweep, 0 of 16 tiles. Memory: build 7000 MB, app 900 MB, free 2000 MB of 32000 MB. Running: node 3."
            ]
        );
        p.nodes[0].1 = NodeRun::Done;
        let l = log.follow(12.0, &p, sample(800, 3_000, 6_000), &name);
        assert_eq!(l, ["12 s: node 3 ran for 12.0 s"]);
        p.done = 1;
        let l = log.follow(13.0, &p, sample(800, 3_000, 6_000), &name);
        assert!(
            l[0].contains("1 of 16 tiles. Memory: build 3000 MB"),
            "{l:?}"
        );
        let end = log.end(14.0, "stopped", &name);
        assert!(end[0].starts_with("end: stopped after 14 s. The most memory: build 7000 MB"));
        assert_eq!(end[1], "time: node 3 12 s");
    }
}
