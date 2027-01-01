//! Which nodes of a running request calculate now, and which are finished (the squares of the
//! viewport).
//!
//! The evaluator makes one [`NodeProgress`] for each plan it runs and hands it to the listener
//! of [`EvalOpts::progress`](crate::eval::request::EvalOpts::progress) once. After that it only
//! changes atomic counters: a reader looks at them when it draws a frame, so there is no event
//! per node or tile and no lock while nodes run. Without a listener nothing is counted.
//! Progress never goes into cache keys and never changes a result.
//!
//! A node is in the list when the plan really runs it: a node whose results all come from the
//! cache, a bypassed node and a node the plan does not need are not. Resampling the result of a
//! node to another resolution is not work of the node.

use crate::eval::engine::{Step, StepKind};
use crate::eval::lock_unpoisoned;
use crate::graph::NodeId;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// What a node of a running request does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeRun {
    /// Not calculated yet. Also a node that has made a part of its result (a step at another
    /// resolution) and does not run now.
    Waiting,
    /// It runs now. In a tiled request: it began and is not finished, because its tiles take
    /// turns with those of the other nodes many times in a second.
    Running,
    /// Every step ran.
    Done,
    /// It failed, or a node before it failed.
    Failed,
}

#[derive(Debug)]
struct Entry {
    node: NodeId,
    /// Steps of the node that are not finished.
    left: AtomicU32,
    /// Tiled mode: the steps of the phases after the running one. `left` does not go below it,
    /// so a step that nobody planned does not finish the node too early.
    later: AtomicU32,
    running: AtomicU32,
    started: AtomicBool,
    failed: AtomicBool,
}

impl Entry {
    fn new(node: NodeId, left: u32, parts: bool) -> Self {
        Self {
            node,
            left: AtomicU32::new(left),
            later: AtomicU32::new(if parts { left } else { 0 }),
            running: AtomicU32::new(0),
            started: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        }
    }

    fn state(&self, parts: bool) -> NodeRun {
        if self.failed.load(Ordering::Relaxed) {
            NodeRun::Failed
        } else if self.left.load(Ordering::Relaxed) == 0 {
            NodeRun::Done
        } else if self.running.load(Ordering::Relaxed) > 0
            || (parts && self.started.load(Ordering::Relaxed))
        {
            NodeRun::Running
        } else {
            NodeRun::Waiting
        }
    }
}

/// The nodes that one plan runs, in the order in which they finish when they run one by one.
/// The order never changes. The evaluator writes it, any thread can read it.
#[derive(Debug)]
pub struct NodeProgress {
    entries: Vec<Entry>,
    index: HashMap<NodeId, usize>,
    /// Tiled mode: the steps come in phases ([`NodeProgress::phase_start`]), and a node runs
    /// from its first to its last tile.
    parts: bool,
}

impl NodeProgress {
    /// `work` has one item for each step of a node, in the order in which they run.
    /// `before` is the progress of an earlier attempt of the same request (a GPU fault starts it
    /// again): its nodes keep their places, and those that need no more work stay finished.
    fn new(
        work: impl IntoIterator<Item = NodeId>,
        parts: bool,
        before: Option<&NodeProgress>,
    ) -> Self {
        // the number of steps of each node, and the place of its last one
        let mut count: HashMap<NodeId, (u32, usize)> = HashMap::new();
        for (at, node) in work.into_iter().enumerate() {
            let c = count.entry(node).or_default();
            *c = (c.0 + 1, at);
        }
        let mut entries: Vec<Entry> = before
            .iter()
            .flat_map(|b| &b.entries)
            .map(|e| Entry::new(e.node, count.remove(&e.node).map_or(0, |(n, _)| n), parts))
            .collect();
        let mut new: Vec<(NodeId, (u32, usize))> = count.into_iter().collect();
        new.sort_by_key(|(_, (_, last))| *last);
        entries.extend(
            new.into_iter()
                .map(|(node, (n, _))| Entry::new(node, n, parts)),
        );
        let index = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.node, i))
            .collect();
        Self {
            entries,
            index,
            parts,
        }
    }

    /// The progress of a plan that runs each of `nodes` once.
    pub fn of_nodes(nodes: impl IntoIterator<Item = NodeId>) -> Self {
        Self::new(nodes, false, None)
    }

    /// The number of nodes.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The number of nodes that are [`NodeRun::Done`].
    pub fn done(&self) -> usize {
        self.states().filter(|(_, s)| *s == NodeRun::Done).count()
    }

    /// Every node with its state now, in the fixed order.
    pub fn states(&self) -> impl Iterator<Item = (NodeId, NodeRun)> {
        self.entries.iter().map(|e| (e.node, e.state(self.parts)))
    }

    /// The nodes of which a step runs at this moment, in the fixed order.
    pub fn busy(&self) -> impl Iterator<Item = NodeId> {
        let runs = |e: &&Entry| e.running.load(Ordering::Relaxed) > 0;
        self.entries.iter().filter(runs).map(|e| e.node)
    }

    fn entry(&self, node: NodeId) -> Option<&Entry> {
        self.index.get(&node).and_then(|i| self.entries.get(*i))
    }

    /// A step of `node` starts.
    pub(crate) fn start(&self, node: NodeId) {
        if let Some(e) = self.entry(node) {
            e.started.store(true, Ordering::Relaxed);
            e.running.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The step of `node` that started has ended, with or without a result.
    pub(crate) fn stop(&self, node: NodeId) {
        if let Some(e) = self.entry(node) {
            e.running.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// A step of `node` has its result.
    pub(crate) fn step_done(&self, node: NodeId) {
        if let Some(e) = self.entry(node) {
            // a step that was planned as a cache hit and ran all the same is not counted
            let later = e.later.load(Ordering::Relaxed);
            let _ = e
                .left
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n > later).then(|| n - 1)
                });
        }
    }

    /// Tiled mode: the phase that runs the steps of `nodes` (one item for each step) starts.
    pub(crate) fn phase_start(&self, nodes: &[NodeId]) {
        for e in nodes.iter().filter_map(|n| self.entry(*n)) {
            let (set, get) = (Ordering::Relaxed, Ordering::Relaxed);
            let _ = e.later.fetch_update(set, get, |n| n.checked_sub(1));
        }
    }

    /// Tiled mode: the phase of `nodes` ended. Its steps are finished, also one that was planned
    /// and was in the cache in the end.
    pub(crate) fn phase_done(&self, nodes: &[NodeId]) {
        for e in nodes.iter().filter_map(|n| self.entry(*n)) {
            e.left
                .store(e.later.load(Ordering::Relaxed), Ordering::Relaxed);
        }
    }

    /// `node` failed, or it waits for a node that failed.
    pub(crate) fn failed(&self, node: NodeId) {
        if let Some(e) = self.entry(node) {
            e.failed.store(true, Ordering::Relaxed);
        }
    }
}

/// True for a step that is work of its node (see the module documentation).
pub(crate) fn is_node_work(st: &Step) -> bool {
    matches!(
        st.kind,
        StepKind::Eval | StepKind::Prepare | StepKind::Invalid(_)
    )
}

struct Listener {
    /// The last plan's progress: a plan made again after a GPU fault goes on from it.
    last: Mutex<Option<Arc<NodeProgress>>>,
    on_plan: Box<dyn Fn(Arc<NodeProgress>) + Send + Sync>,
}

#[derive(Clone)]
enum Mode {
    /// The executor that gets the options makes the progress of its plan.
    Listen(Arc<Listener>),
    /// The options of a part of a tiled request: its executor marks what runs in this one.
    Part(Arc<NodeProgress>),
}

/// Who gets the progress of one request. Use a new one for each request.
#[derive(Clone)]
pub struct ProgressHook(Mode);

impl ProgressHook {
    /// `on_plan` gets the progress of the plan just before its first step runs, and again when
    /// the request is planned again after a GPU fault. It is not called for a plan that runs no
    /// node. It runs on an evaluation thread and must not wait.
    pub fn new(on_plan: impl Fn(Arc<NodeProgress>) + Send + Sync + 'static) -> Self {
        Self(Mode::Listen(Arc::new(Listener {
            last: Mutex::new(None),
            on_plan: Box::new(on_plan),
        })))
    }

    /// The progress of a plan that runs `steps` (in the order in which they run).
    pub(crate) fn begin<'a>(&self, steps: impl IntoIterator<Item = &'a Step>) -> Arc<NodeProgress> {
        let work = steps.into_iter().filter(|s| is_node_work(s));
        self.publish(work.map(|s| s.node), false)
    }

    /// The options hook for the phases of a tiled request, and its progress. `work` has the node
    /// of each step that will run, in the order of the phases. `None` for a tiled request inside
    /// another one: its steps are a part of a phase of the outer one.
    pub(crate) fn begin_tiled(
        &self,
        work: impl FnOnce() -> Vec<NodeId>,
    ) -> Option<(ProgressHook, Arc<NodeProgress>)> {
        if matches!(self.0, Mode::Part(_)) {
            return None;
        }
        let progress = self.publish(work(), true);
        Some((Self(Mode::Part(progress.clone())), progress))
    }

    fn publish(&self, work: impl IntoIterator<Item = NodeId>, parts: bool) -> Arc<NodeProgress> {
        let l = match &self.0 {
            Mode::Part(p) => return p.clone(),
            Mode::Listen(l) => l,
        };
        let mut last = lock_unpoisoned(&l.last);
        let progress = Arc::new(NodeProgress::new(work, parts, last.as_deref()));
        *last = Some(progress.clone());
        drop(last);
        if !progress.is_empty() {
            (l.on_plan)(progress.clone());
        }
        progress
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: NodeId = NodeId(1);
    const B: NodeId = NodeId(2);
    const C: NodeId = NodeId(3);

    fn states(p: &NodeProgress) -> Vec<(NodeId, NodeRun)> {
        p.states().collect()
    }

    #[test]
    fn a_node_is_finished_with_its_last_step() {
        // A has a second step after B: B is finished first, so it is first in the order
        let p = NodeProgress::new([A, B, A], false, None);
        assert_eq!(p.len(), 2);
        assert_eq!(
            states(&p),
            vec![(B, NodeRun::Waiting), (A, NodeRun::Waiting)]
        );
        p.start(A);
        assert_eq!(states(&p)[1], (A, NodeRun::Running));
        assert_eq!(p.busy().collect::<Vec<_>>(), [A]);
        p.step_done(A);
        p.stop(A);
        assert_eq!(p.busy().count(), 0);
        assert_eq!(states(&p)[1], (A, NodeRun::Waiting), "one step is left");
        p.step_done(A);
        p.step_done(A); // more than planned
        assert_eq!(states(&p)[1], (A, NodeRun::Done));
        assert_eq!(p.done(), 1);
        p.failed(B);
        assert_eq!(states(&p)[0], (B, NodeRun::Failed));
        // a node that is not in the plan is ignored
        p.start(C);
        p.stop(C);
        p.step_done(C);
        p.failed(C);
        assert_eq!(p.done(), 1);
    }

    #[test]
    fn a_plan_made_again_keeps_the_places_and_the_finished_nodes() {
        let p = NodeProgress::new([A, B], false, None);
        p.step_done(A);
        let q = NodeProgress::new([C, B], false, Some(&p));
        assert_eq!(
            states(&q),
            vec![
                (A, NodeRun::Done),
                (B, NodeRun::Waiting),
                (C, NodeRun::Waiting)
            ]
        );
        // a node that must run again waits again
        let r = NodeProgress::new([A], false, Some(&q));
        assert_eq!(states(&r)[0], (A, NodeRun::Waiting));
    }

    #[test]
    fn a_tiled_node_is_finished_with_its_last_tile() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        let hook = ProgressHook::new(move |p| lock_unpoisoned(&g).push(p));
        let (part, p) = hook.begin_tiled(|| vec![A, B, A]).unwrap();
        assert_eq!(lock_unpoisoned(&got).len(), 1);
        // the windows use the same progress and tell nobody
        assert!(Arc::ptr_eq(&part.begin(std::iter::empty()), &p));
        assert_eq!(lock_unpoisoned(&got).len(), 1);
        assert!(part.begin_tiled(Vec::new).is_none());
        // the first phase runs one step of A and the one of B
        p.phase_start(&[A, B]);
        p.start(A);
        p.step_done(A);
        p.stop(A);
        p.step_done(A); // a step that nobody planned
        assert_eq!(
            states(&p),
            vec![(B, NodeRun::Waiting), (A, NodeRun::Running)]
        );
        // B is finished before its phase ends
        p.start(B);
        p.step_done(B);
        p.stop(B);
        assert_eq!(states(&p)[0], (B, NodeRun::Done));
        p.phase_done(&[A, B]);
        assert_eq!(states(&p)[1], (A, NodeRun::Running));
        // the last step comes from the cache after all: the end of the phase counts it
        p.phase_start(&[A]);
        assert_eq!(p.done(), 1);
        p.phase_done(&[A]);
        assert_eq!(p.done(), 2);
        // a plan that runs no node is not told
        let quiet = ProgressHook::new(|_| panic!("nothing runs"));
        assert!(quiet.begin(std::iter::empty()).is_empty());
    }
}
