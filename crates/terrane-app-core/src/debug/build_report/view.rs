//! The part of a report that the Build tab draws, and the rows of the memory over time.

use super::{Cause, Ending, Facts, Moment, Sample, worst};

/// The points of the graph at most.
const POINTS: usize = 120;
/// The slowest nodes that the tab shows.
const NODES: usize = 5;

/// The memory in one part of the time: the highest of each program, the lowest free memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// The start of the part.
    pub t: f64,
    pub memory: Sample,
    /// The nodes that ran when the build had the most memory.
    pub ran: Vec<(u64, u8)>,
}

/// At most `max` rows over the whole time of the build.
pub fn rows(f: &Facts, max: usize) -> Vec<Row> {
    let part = f.memory.len().div_ceil(max.max(1)).max(1);
    let row = |all: &[Moment]| {
        let memory = all.iter().map(|m| &m.memory);
        // the last of the same height: the nodes that began are in it
        let top = all.iter().max_by_key(|m| m.memory.build);
        Row {
            t: all[0].t,
            memory: memory.fold(Sample::default(), |a, b| worst(&a, b)),
            ran: top.map_or_else(Vec::new, |m| f.ran_at(m).to_vec()),
        }
    };
    f.memory.chunks(part).map(row).collect()
}

/// What the tab shows.
#[derive(Clone, Debug)]
pub struct View {
    pub ending: Ending,
    pub seconds: f64,
    pub now: Sample,
    pub peaks: Sample,
    pub points: Vec<Row>,
    /// Name, seconds, highest memory of the build.
    pub steps: Vec<(&'static str, f64, u64)>,
    /// The slowest nodes.
    pub nodes: Vec<NodeRow>,
    /// The nodes have only the time in which they worked ([`Facts::knows_work`]).
    pub knows_work: bool,
    /// After a stop: the step, and the nodes that worked then, each with its finished part in
    /// percent.
    pub stopped_at: Option<(&'static str, Vec<(u64, u8)>)>,
    /// The likely cause of a stop and what to do.
    pub cause: Option<Cause>,
}

/// A node in the tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeRow {
    pub id: u64,
    pub seconds: f64,
    pub runs: u32,
    /// It was not ready at the end.
    pub open: bool,
}

impl View {
    pub fn of(f: &Facts) -> Self {
        let step = |s: &super::Step| (s.name, f.step_seconds(s), s.build);
        let nodes = f.slowest().into_iter().take(NODES);
        let ending = f.ending();
        let at_work = || {
            let all = f.open_nodes().into_iter();
            all.filter_map(|(id, part)| Some((id, part?))).collect()
        };
        Self {
            ending,
            seconds: f.last,
            now: (f.memory.last()).map_or_else(Sample::default, |m| m.memory.clone()),
            peaks: f.peaks(),
            points: rows(f, POINTS),
            steps: f.steps.iter().map(step).collect(),
            nodes: nodes
                .map(|(id, n)| NodeRow {
                    id,
                    seconds: f.node_seconds(n),
                    runs: n.runs,
                    open: n.since.is_some() && ending != Ending::Running,
                })
                .collect(),
            knows_work: f.knows_work(),
            stopped_at: (f.step().filter(|_| ending.is_bad())).map(|s| (s.name, at_work())),
            cause: super::cause::of(f),
        }
    }
}
