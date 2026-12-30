//! Request types of the evaluator: options, cancel token, errors, node status and the report
//! (plan 2.4).
//!
//! Owner: E1.

use crate::ctx::Quality;
use crate::data::{Resource, ResourceId};
use crate::error::NodeError;
use crate::eval::backend::{GpuNotice, JobSize};
use crate::eval::cache::Messages;
use crate::eval::progress::ProgressHook;
use crate::eval::sched::CancelFlag;
use crate::gpu::types::{GpuError, GpuSetup};
use crate::graph::NodeId;
use crate::region::Region;
use crate::world::WorldInfo;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use thiserror::Error;

/// Default context resolution G (plan glossary 23: `profile.context_res`, default 4096).
pub const DEFAULT_CONTEXT_RES: u32 = 4096;
/// Largest context resolution.
pub const MAX_CONTEXT_RES: u32 = 8192;
/// Default halo cap in pixels (plan 2.3, Halo locality).
pub const DEFAULT_HALO_CAP_PX: u32 = 512;
/// Largest edge of a direct request (plan 2.4 "Two request modes").
pub const DIRECT_MAX_PX: u32 = 4096;
/// Smallest and largest per-node resolution override (plan 2.4).
pub const OVERRIDE_RES_RANGE: (u32, u32) = (256, 8192);

/// The resources of a document with their edit revisions (the revision goes into cache keys).
#[derive(Clone, Debug, Default)]
pub struct ResourceTable {
    map: BTreeMap<ResourceId, (u64, Arc<Resource>)>,
}

impl ResourceTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set a resource at a revision.
    pub fn insert(&mut self, id: ResourceId, revision: u64, r: Resource) {
        self.map.insert(id, (revision, Arc::new(r)));
    }

    pub fn get(&self, id: ResourceId) -> Option<Arc<Resource>> {
        self.map.get(&id).map(|(_, r)| r.clone())
    }

    /// The revision of a resource; `None` if absent.
    pub fn revision(&self, id: ResourceId) -> Option<u64> {
        self.map.get(&id).map(|(rev, _)| *rev)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Options of one request.
#[derive(Clone)]
pub struct EvalOpts {
    pub world: WorldInfo,
    pub quality: Quality,
    /// Build context resolution G: `S = min(context_res, node max_res, node sim_res param)`.
    pub context_res: u32,
    /// Preview cap on S (`preview_sim_res`); `None` = "Same as build". A Global node's own
    /// `fx.preview_sim_res` param overrides it.
    pub preview_sim_res: Option<u32>,
    /// Halo cap in pixels; larger halos run at a coarser power-of-two resolution.
    pub halo_cap_px: u32,
    /// Chain fusion of Pointwise runs (plan 2.4); off only to compare.
    pub fuse: bool,
    /// Evaluation threads: `None` runs in the caller's pool; `Some(n)` runs in an evaluation
    /// pool of `n` threads owned by the engine. Results never depend on it (plan 2.9).
    pub threads: Option<u32>,
    /// GPU compute (plan 2.10); `None` = CPU only.
    pub compute: Option<GpuSetup>,
    /// Resources with revisions.
    pub resources: Arc<ResourceTable>,
    /// Do not read or write the cache (results are still correct; for timing and tests).
    pub bypass_cache: bool,
    /// The largest job of the session's top rung or of the build, for the backend choice
    /// (plan 2.10: never the size of the single request). `None` = the request region.
    pub largest_job: Option<JobSize>,
    /// Who gets the progress of this one request (the preview's squares); `None` = nobody. Never
    /// part of a cache key.
    pub progress: Option<ProgressHook>,
}

impl Default for EvalOpts {
    fn default() -> Self {
        Self {
            world: WorldInfo::default(),
            quality: Quality::Preview,
            context_res: DEFAULT_CONTEXT_RES,
            preview_sim_res: Some(1024),
            halo_cap_px: DEFAULT_HALO_CAP_PX,
            fuse: true,
            threads: None,
            compute: None,
            resources: Arc::new(ResourceTable::new()),
            bypass_cache: false,
            largest_job: None,
            progress: None,
        }
    }
}

impl std::fmt::Debug for EvalOpts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EvalOpts")
            .field("world", &self.world)
            .field("quality", &self.quality)
            .field("context_res", &self.context_res)
            .field("preview_sim_res", &self.preview_sim_res)
            .field("halo_cap_px", &self.halo_cap_px)
            .field("fuse", &self.fuse)
            .field("threads", &self.threads)
            .field("compute", &self.compute.is_some())
            .field("resources", &self.resources.len())
            .field("bypass_cache", &self.bypass_cache)
            .field("largest_job", &self.largest_job)
            .field("progress", &self.progress.is_some())
            .finish()
    }
}

impl EvalOpts {
    /// Options for a build (`Quality::Final`, no preview cap on S).
    pub fn build(context_res: u32) -> Self {
        Self {
            quality: Quality::Final,
            context_res,
            preview_sim_res: None,
            ..Self::default()
        }
    }

    /// True when the request is a preview (the `preview_sim_res` cap applies).
    pub fn is_preview(&self) -> bool {
        self.quality != Quality::Final
    }
}

/// A shared cancel flag. Clones share the flag.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the flag (it stays set).
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    /// The flag itself (for backends that want an `Arc<AtomicBool>`).
    pub fn flag(&self) -> Arc<AtomicBool> {
        self.flag.clone()
    }
}

impl CancelFlag for CancelToken {
    fn is_cancelled(&self) -> bool {
        CancelToken::is_cancelled(self)
    }
}

/// Errors of a request.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum EvalError {
    #[error("no node {0:?}")]
    NoNode(NodeId),
    #[error("node {node:?} has no output `{port}`")]
    NoOutput { node: NodeId, port: String },
    #[error("the graph has a loop")]
    Cycle,
    #[error("bad request region {0:?}")]
    BadRegion(Region),
    /// The node failed.
    #[error("node {node:?} failed: {error}")]
    Node { node: NodeId, error: NodeError },
    /// An upstream node failed.
    #[error("node {node:?} is blocked by {by:?}")]
    Blocked { node: NodeId, by: NodeId },
    #[error("cancelled")]
    Cancelled,
    /// Strict GPU mode: a GPU error is a failure.
    #[error("GPU (strict mode) in node {node:?}: {error}")]
    Gpu { node: NodeId, error: GpuError },
    #[error("thread pool: {0}")]
    Threads(String),
}

impl EvalError {
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self,
            EvalError::Cancelled
                | EvalError::Node {
                    error: NodeError::Cancelled,
                    ..
                }
        )
    }
}

/// The state of a node after a request (the graph card header).
#[derive(Clone, Debug, PartialEq)]
pub enum NodeStatus {
    /// Computed in this request.
    Done,
    /// Every result came from the cache.
    Cached,
    /// The node failed with this message.
    Error(String),
    /// An upstream node failed.
    Blocked(NodeId),
    /// The request was cancelled before the node finished.
    Cancelled,
}

impl NodeStatus {
    /// Merge the status of two steps of one node (the worse wins).
    pub fn merge(self, o: NodeStatus) -> NodeStatus {
        fn rank(s: &NodeStatus) -> u8 {
            match s {
                NodeStatus::Cached => 0,
                NodeStatus::Done => 1,
                NodeStatus::Cancelled => 2,
                NodeStatus::Blocked(_) => 3,
                NodeStatus::Error(_) => 4,
            }
        }
        if rank(&o) > rank(&self) { o } else { self }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, NodeStatus::Done | NodeStatus::Cached)
    }
}

/// Time spent on one step of a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct StepTiming {
    pub step: usize,
    pub node: NodeId,
    pub what: &'static str,
    pub region: Region,
    pub cached: bool,
    pub time: Duration,
}

/// Why a node failed: the typed error, and the region of the step that failed first.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeFailure {
    pub error: NodeError,
    /// The region of the failed step (a tile in tiled mode).
    pub region: Region,
}

/// What a request did: status per node, timings, notices, warnings, stats.
#[derive(Clone, Debug, Default)]
pub struct EvalReport {
    pub status: BTreeMap<NodeId, NodeStatus>,
    /// The first failure of each node with [`NodeStatus::Error`].
    pub failures: BTreeMap<NodeId, NodeFailure>,
    pub timings: Vec<StepTiming>,
    /// Messages for the user (halo fallback, GPU fallback ...).
    pub notices: Vec<String>,
    pub gpu_notices: Vec<GpuNotice>,
    pub warnings: Vec<(NodeId, String)>,
    /// The entries of `warnings` that go away when the node also has pixels of this size (metres)
    /// or less ([`EvalReport::settle_warnings`]).
    coarse_warnings: Vec<(NodeId, f64, String)>,
    /// The warnings that come from the cache ([`EvalReport::repeat`]).
    repeated: BTreeSet<(NodeId, String)>,
    /// The smallest pixels of each node in the plans of the request, in metres.
    finest_px: BTreeMap<NodeId, f64>,
    pub stats: Vec<(NodeId, &'static str, f64)>,
    /// Steps computed / taken from the cache.
    pub computed: usize,
    pub cache_hits: usize,
    /// The cache hits of steps planned on the GPU: their value is a result a GPU kernel made
    /// earlier (the backend is part of the cache key). GPU work this request used without
    /// running a GPU job.
    pub gpu_cache_hits: usize,
    /// Times the request was planned again after a GPU failure.
    pub replans: u32,
    pub total: Duration,
}

impl EvalReport {
    /// Set or merge the status of a node.
    pub fn set_status(&mut self, node: NodeId, s: NodeStatus) {
        let merged = match self.status.remove(&node) {
            Some(old) => old.merge(s),
            None => s,
        };
        self.status.insert(node, merged);
    }

    /// Mark `node` failed. The first failure of a node is kept in [`EvalReport::failures`].
    pub fn set_failed(&mut self, node: NodeId, error: NodeError, region: Region) {
        self.set_status(node, NodeStatus::Error(error.to_string()));
        self.failures
            .entry(node)
            .or_insert(NodeFailure { error, region });
    }

    /// Add the failures of `from`; a failure that is here already stays.
    pub(crate) fn merge_failures(&mut self, from: BTreeMap<NodeId, NodeFailure>) {
        for (node, f) in from {
            self.failures.entry(node).or_insert(f);
        }
    }

    /// The request has `node` on pixels of `px` metres.
    pub(crate) fn note_px(&mut self, node: NodeId, px: f64) {
        let finest = self.finest_px.entry(node).or_insert(px);
        *finest = finest.min(px);
    }

    /// Add a warning that is only true when the request has the node on no pixels of `limit_px`
    /// or less.
    pub(crate) fn warn_unless_finer(&mut self, node: NodeId, limit_px: f64, msg: String) {
        self.warnings.push((node, msg.clone()));
        self.coarse_warnings.push((node, limit_px, msg));
        self.settle_warnings();
    }

    /// Add the warnings of `from`, a report of another part of the same request.
    pub(crate) fn merge_warnings(&mut self, from: &mut EvalReport) {
        for w in std::mem::take(&mut from.warnings) {
            if !(from.repeated.contains(&w) && self.warnings.contains(&w)) {
                self.warnings.push(w);
            }
        }
        self.repeated.append(&mut from.repeated);
        self.coarse_warnings.append(&mut from.coarse_warnings);
        for (node, px) in std::mem::take(&mut from.finest_px) {
            self.note_px(node, px);
        }
        self.settle_warnings();
    }

    /// Tell what the `prepare` of `node` told, when its state comes from the cache. A message that
    /// the report has already stays single.
    pub(crate) fn repeat(&mut self, node: NodeId, m: &Messages) {
        for w in &m.warnings {
            let entry = (node, w.clone());
            if !self.warnings.contains(&entry) {
                self.warnings.push(entry.clone());
            }
            self.repeated.insert(entry);
        }
        for (limit_px, w) in &m.coarse_warnings {
            let entry = (node, w.clone());
            if !self.warnings.contains(&entry) {
                self.warn_unless_finer(node, *limit_px, w.clone());
            }
            self.repeated.insert(entry);
        }
        for (key, v) in &m.stats {
            if !self.stats.iter().any(|(n, k, _)| *n == node && k == key) {
                self.stats.push((node, key, *v));
            }
        }
    }

    /// Take out the warnings about large pixels of nodes that have small pixels too.
    fn settle_warnings(&mut self) {
        let finest = &self.finest_px;
        let warnings = &mut self.warnings;
        self.coarse_warnings.retain(|(node, limit, msg)| {
            let stays = finest.get(node).is_none_or(|px| px > limit);
            if !stays {
                warnings.retain(|(n, m)| n != node || m != msg);
            }
            stays
        });
    }

    pub fn status_of(&self, node: NodeId) -> Option<&NodeStatus> {
        self.status.get(&node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_token_is_shared() {
        let a = CancelToken::new();
        let b = a.clone();
        assert!(!b.is_cancelled());
        a.cancel();
        assert!(b.is_cancelled());
        assert!(<CancelToken as CancelFlag>::is_cancelled(&b));
        assert!(b.flag().load(Ordering::Relaxed));
    }

    #[test]
    fn opts_defaults() {
        let o = EvalOpts::default();
        assert!(o.is_preview());
        assert_eq!(o.context_res, 4096);
        assert!(o.fuse && o.compute.is_none());
        let b = EvalOpts::build(2048);
        assert!(!b.is_preview());
        assert_eq!(b.preview_sim_res, None);
        assert!(format!("{b:?}").contains("context_res: 2048"));
    }

    #[test]
    fn resources() {
        let mut t = ResourceTable::new();
        assert!(t.is_empty());
        t.insert(ResourceId(3), 7, Resource::Text("x".into()));
        assert_eq!(t.revision(ResourceId(3)), Some(7));
        assert_eq!(t.revision(ResourceId(4)), None);
        assert!(t.get(ResourceId(3)).is_some());
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn status_merge_and_report() {
        use NodeStatus::*;
        assert_eq!(Cached.merge(Done), Done);
        assert_eq!(Done.merge(Cached), Done);
        assert_eq!(Done.merge(Error("x".into())), Error("x".into()));
        assert_eq!(
            Error("x".into()).merge(Blocked(NodeId(1))),
            Error("x".into())
        );
        assert_eq!(Cancelled.merge(Blocked(NodeId(1))), Blocked(NodeId(1)));
        assert!(Done.is_ok() && Cached.is_ok() && !Cancelled.is_ok());
        let mut r = EvalReport::default();
        r.set_status(NodeId(1), Cached);
        r.set_status(NodeId(1), Done);
        assert_eq!(r.status_of(NodeId(1)), Some(&Done));
        assert_eq!(r.status_of(NodeId(2)), None);
        // the first failure of a node stays, also in a merge
        let region = |x| Region::on_grid(1.0, x, 0, 4, 4);
        r.set_failed(NodeId(3), NodeError::Failed("one".into()), region(0));
        r.set_failed(NodeId(3), NodeError::Failed("two".into()), region(4));
        let mut later = EvalReport::default();
        later.set_failed(NodeId(3), NodeError::Failed("three".into()), region(8));
        r.merge_failures(later.failures);
        assert_eq!(r.status_of(NodeId(3)), Some(&Error("one".into())));
        assert_eq!(
            r.failures.get(&NodeId(3)),
            Some(&NodeFailure {
                error: NodeError::Failed("one".into()),
                region: region(0),
            })
        );
    }

    #[test]
    fn error_texts() {
        assert!(EvalError::Cancelled.is_cancelled());
        assert!(
            EvalError::Node {
                node: NodeId(1),
                error: NodeError::Cancelled
            }
            .is_cancelled()
        );
        assert!(!EvalError::Cycle.is_cancelled());
        assert_eq!(
            EvalError::Blocked {
                node: NodeId(2),
                by: NodeId(1)
            }
            .to_string(),
            "node NodeId(2) is blocked by NodeId(1)"
        );
    }
}
