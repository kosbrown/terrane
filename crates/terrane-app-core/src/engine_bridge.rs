//! The only file that talks to the evaluator (plan 2.8). Owner: A1.
//!
//! [`EngineBridge`] owns the [`Engine`] (registry, cache, budget, evaluation pools) and the
//! [`PreviewSession`] with its coordinator thread. The UI thread calls
//! [`EngineBridge::request_preview`] after a graph edit and [`EngineBridge::poll`] once per
//! frame; neither evaluates nor waits (plan 2.9). The bridge:
//!
//! - builds [`EvalOpts`] from the prefs (`perf.threads`, `perf.compute`, preview simulation
//!   resolution) and the document (world, resources);
//! - applies a changed thread or compute setting at the next request without a restart: a new
//!   thread count builds a new engine with a pool of that size and retires the old engine and
//!   session on a background thread, which drops the old pool once its work has stopped (the
//!   cache starts empty again; results are the same for every thread count); a new compute
//!   policy only changes `EvalOpts::compute`;
//! - while a build child runs ([`EngineBridge::set_build_running`]): stops the preview and the
//!   cards, keeps the cache at 1 GiB and shrinks the GPU pool to 256 MiB (plan 2.9, 2.10); the
//!   build waits for the end of that work with [`AppWork`];
//! - keeps a [`NodeStatusInfo`] per node: state, the backend (CPU or GPU) and, for the CPU, the
//!   reason (plan 2.10 "Backend choice"), and the last GPU fallback;
//! - keeps per node the compute time of the last preview rung that ran it, that rung's
//!   resolution and the counts of runs and errors in this session (HL11), summed from the
//!   rung's [`EvalReport::timings`] when the event arrives; the panels only read them;
//! - turns GPU fallback notices into toasts and Issues entries;
//! - with View > Water on ([`EngineBridge::set_water_wanted`], HA1): asks for the water depth
//!   of the viewed height's node, else of the node behind the height Output
//!   ([`view_pair::water_of`]), in the same request (one evaluation per rung); the rung carries
//!   it in [`PreviewResult::also`]. This works with the Color layer on or off;
//! - with the Color layer on ([`EngineBridge::set_color_wanted`], M4 viewport layers): pairs
//!   the viewed output with a shape and a colour ([`view_pair::pair_for`]), asks for the shape
//!   as the target and for the colour (and a water depth of another node) as companions of the
//!   same evaluation (one plan per rung, shared nodes run once, one cancel); the rung carries
//!   them in [`PreviewResult::companions`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};

use terrane_core::data::{Data, PortKind, ResourceId};
use terrane_core::error::NodeError;
use terrane_core::eval::backend::{BackendSnapshot, GpuNotice, JobSize, NodeQuery};
use terrane_core::eval::budget::{Budget, default_limit};
use terrane_core::eval::engine::Engine;
use terrane_core::eval::memory::MemoryWatch;
use terrane_core::eval::preview::{
    DEBOUNCE, PreviewConfig, PreviewEvent, PreviewRequest, PreviewSession, Wake, keep_bytes,
};
use terrane_core::eval::progress::{NodeProgress, NodeRun};
use terrane_core::eval::request::{
    CancelToken, DIRECT_MAX_PX, EvalError, EvalOpts, EvalReport, NodeStatus, ResourceTable,
};
use terrane_core::eval::threads::{
    APP_EVAL_NICE, EVAL_PREFIX, EvalPool, Role, SOLO_PREFIX, ThreadPlan, ThreadRequest,
    ThreadSetting, available_cores,
};
use terrane_core::gpu::types::{ComputePolicy, GpuSetup};
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeId, PortRef};
use terrane_core::params::Params;
use terrane_core::project::resources::ResourceStore;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_ui_kit::tokens::Status;

use crate::ctx::ComputeHandles;
use crate::failure::{self, FailureInfo};
use crate::squares::{NodeSquare, PreviewSquares};
use crate::state::document::Document;
use crate::state::prefs::{PerfPrefs, PreviewPrefs};
use crate::view_pair::{self, ViewPair};

/// The app's cache while a build child runs (plan 2.9: the build gets the rest of the budget).
pub const BUILD_CACHE_BYTES: u64 = 1 << 30;
/// The app's GPU pool while a build child runs (plan 2.10).
pub const BUILD_GPU_BYTES: u64 = 256 << 20;
/// [`AppWork::shrink_cache`] gives back so much at a time.
const SHRINK_STEP: u64 = 64 << 20;
/// Name of the thread that stops a retired preview session and engine.
pub const RETIRE_THREAD: &str = "terrane-retire";

/// The state of a node card (plan 4 "header states").
#[derive(Clone, Debug, Default, PartialEq)]
pub enum NodeState {
    /// Not evaluated yet.
    #[default]
    Idle,
    /// Changed since the last result.
    Stale,
    /// Part of the running request.
    Computing,
    Done,
    Cached,
    Error(String),
    /// An upstream node failed.
    Blocked(NodeId),
    Cancelled,
}

impl NodeState {
    /// The word shown with the colour (colour is never the only signal).
    pub fn word(&self) -> &'static str {
        match self {
            NodeState::Idle => "idle",
            NodeState::Stale => "stale",
            NodeState::Computing => "computing",
            NodeState::Done => "done",
            NodeState::Cached => "cached",
            NodeState::Error(_) => "error",
            NodeState::Blocked(_) => "blocked",
            NodeState::Cancelled => "cancelled",
        }
    }
}

/// Which backend computes a node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    #[default]
    Cpu,
    Gpu,
}

impl Backend {
    pub const fn label(self) -> &'static str {
        match self {
            Backend::Cpu => "CPU",
            Backend::Gpu => "GPU",
        }
    }
}

/// Status of one node for the graph card and the inspector (A3, A5).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeStatusInfo {
    pub state: NodeState,
    /// The backend of the last plan (CPU after a fallback in this request).
    pub backend: Backend,
    /// Why the CPU (for the inspector's tooltip), e.g. "only a software adapter is present".
    pub cpu_reason: Option<String>,
    /// The last GPU fallback of this node's type in this session.
    pub fallback: Option<String>,
    /// Compute time of the node's steps in the last preview rung that ran them, milliseconds
    /// (HL11). A rung that only took the node from the cache keeps the earlier time: the shown
    /// result is the one that time made.
    pub time_ms: Option<f64>,
    /// Resolution of the preview rung `time_ms` is from, pixels (HL11: times are of a preview
    /// rung, not of a build, and the UI says which).
    pub time_res: Option<u32>,
    /// Preview rungs that computed this node in this session (cache hits do not count).
    pub runs: u32,
    /// Preview rungs in which this node failed in this session.
    pub errors: u32,
    /// The last failure while it is true: set when the node fails, kept while the same node
    /// computes again, gone when it has a result or changes ([`crate::failure::explain`]).
    pub failure: Option<FailureInfo>,
}

/// A node time in a few characters for cards and lists (HL11): "<1 ms", "42 ms", "1.5 s".
pub fn short_time(ms: f64) -> String {
    if !ms.is_finite() || ms < 0.0 {
        "-".into()
    } else if ms < 1.0 {
        "<1 ms".into()
    } else if ms < 1000.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{:.1} s", ms / 1000.0)
    }
}

impl NodeStatusInfo {
    /// Take one finished or failed preview rung of `res` px (HL11). `computed_ms` is the time of
    /// the node's steps that ran, `None` when every step came from the cache.
    pub fn record_rung(&mut self, computed_ms: Option<f64>, res: u32, failed: bool) {
        if let Some(ms) = computed_ms {
            self.time_ms = Some(ms);
            self.time_res = Some(res);
            self.runs = self.runs.saturating_add(1);
        }
        if failed {
            self.errors = self.errors.saturating_add(1);
        }
    }
}

/// An entry of the Issues popover.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub node: Option<NodeId>,
    pub status: Status,
    /// The message as it came; [`crate::failure::issue_text`] is the text to show.
    pub text: String,
    /// The error of the node, when the issue is one (or will be one when the node runs).
    pub cause: Option<NodeError>,
}

/// The latest preview image data.
#[derive(Clone, Debug)]
pub struct PreviewResult {
    pub generation: u64,
    pub res: u32,
    pub target: PortRef,
    pub data: Data,
    /// Edit counter of the document the request was made from.
    pub revision: u64,
    /// Further outputs of the target node from the same evaluation (HA1: the water depth next
    /// to the viewed height, see [`water_outputs`]), also the water depth of the node behind the
    /// shown height ([`ViewPair::water`]). A tiled rung (above
    /// 4096) keeps those of the rung before it.
    pub also: Vec<(String, Data)>,
    /// The output the user viewed (pinned, viewed or default). It differs from `target` when the
    /// Color layer pairs a viewed colour with the height it is draped on.
    pub viewed: PortRef,
    /// The pair of the request, `None` with the Color layer off.
    pub pair: Option<ViewPair>,
    /// Outputs of other nodes from the same evaluation: the paired colour. A tiled rung (above
    /// 4096) keeps those of the last direct rung.
    pub companions: Vec<(PortRef, Data)>,
}

impl PreviewResult {
    /// The colour to drape on `data` (the pair's colour), when this rung has it.
    pub fn color(&self) -> Option<&Data> {
        let want = self.pair.as_ref()?.color.as_ref()?;
        self.companions
            .iter()
            .find(|(p, _)| p == want)
            .map(|(_, d)| d)
    }

    /// The result of `output`, when it came with this preview.
    pub fn output(&self, output: &PortRef) -> Option<&Data> {
        if self.target == *output {
            return Some(&self.data);
        }
        let also = (self.target.node == output.node)
            .then(|| self.also.iter().find(|(p, _)| *p == output.port))
            .flatten();
        also.map(|(_, d)| d).or_else(|| {
            let other = self.companions.iter().find(|(p, _)| p == output);
            other.map(|(_, d)| d)
        })
    }
}

/// A finished tile of a tiled rung (above 4096), for the viewport's pages (A7).
#[derive(Clone, Debug)]
pub struct PreviewTile {
    pub generation: u64,
    pub res: u32,
    pub target: PortRef,
    pub region: terrane_core::region::Region,
    pub data: Data,
    pub done: usize,
    pub total: usize,
    pub attempt: u32,
}

/// Thread overrides from the command line and the environment (they win over the setting).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadOverrides {
    /// `--threads`.
    pub cli: Option<ThreadSetting>,
    /// `TERRANE_THREADS` (raw).
    pub env: Option<String>,
}

impl ThreadOverrides {
    /// The overrides of this process (`TERRANE_THREADS`) plus a `--threads` value.
    pub fn from_process(cli: Option<ThreadSetting>) -> Self {
        Self {
            cli,
            env: std::env::var(terrane_core::eval::threads::ENV_THREADS).ok(),
        }
    }
}

/// Cache revisions of resources by content: the same content always gets the same revision, so
/// an undo of a stroke finds the cached result, and a removed and re-added resource can never
/// meet a stale cache entry.
#[derive(Clone, Debug, Default)]
pub struct ResourceRevisions {
    next: u64,
    map: HashMap<(ResourceId, String), u64>,
}

impl ResourceRevisions {
    /// The table for `EvalOpts::resources`.
    pub fn table(&mut self, store: &ResourceStore) -> ResourceTable {
        let mut t = ResourceTable::new();
        for m in store.metas() {
            let Some(r) = store.get(m.id) else { continue };
            let next = &mut self.next;
            let rev = *self.map.entry((m.id, m.hash.clone())).or_insert_with(|| {
                *next += 1;
                *next
            });
            t.insert(m.id, rev, (*r).clone());
        }
        t
    }
}

/// The node and output to preview when nothing is viewed or pinned: the last sink (a node whose
/// outputs feed nothing) in dependency order, preferring nodes tagged `output` whose shown
/// output has its input wired (an Output that writes the colour passes no height, so a
/// document with a height and a colour Output opens on the height one) and, among those, one
/// whose height has a colour that belongs to it ([`view_pair::has_colour`]: Planet / Material
/// Tile opens on its coloured sphere, not on its tile), then any node tagged `output`, then
/// sinks that show a height field (so a document opens on terrain, not on a path or a points
/// set).
pub fn default_target(g: &GraphDoc, reg: &Registry) -> Option<PortRef> {
    let order = g.topo_order().ok()?;
    let sinks: Vec<NodeId> = order
        .iter()
        .copied()
        .filter(|n| g.outgoing(*n).is_empty())
        .filter(|n| output_of(g, reg, *n).is_some())
        .collect();
    let is_tagged = |n: &NodeId| {
        g.nodes
            .get(n)
            .and_then(|d| reg.spec(&d.type_id))
            .is_some_and(|s| s.has_tag("output"))
    };
    let wired: Vec<NodeId> = sinks
        .iter()
        .rev()
        .copied()
        .filter(|n| is_tagged(n) && shown_input_is_wired(g, reg, *n))
        .collect();
    let coloured = |n: &&NodeId| {
        output_of(g, reg, **n).is_some_and(|p| view_pair::has_colour(g, reg, &PortRef::new(**n, p)))
    };
    let tagged = wired
        .iter()
        .find(coloured)
        .or(wired.first())
        .copied()
        .or_else(|| sinks.iter().rev().copied().find(is_tagged));
    let height = || {
        sinks.iter().rev().copied().find(|n| {
            let kind = g
                .nodes
                .get(n)
                .and_then(|d| reg.spec(&d.type_id))
                .and_then(|s| {
                    let o = output_of(g, reg, *n)?;
                    s.outputs.iter().find(|p| p.id == o).map(|p| p.kind)
                });
            kind == Some(terrane_core::data::PortKind::Height)
        })
    };
    let n = tagged.or_else(height).or_else(|| sinks.last().copied())?;
    output_of(g, reg, n).map(|p| PortRef::new(n, p))
}

/// Whether the output shown for `n` ([`output_of`]) gets data from a wire: false when that
/// output is the pass-through of the node's primary input (its `primary` pair) and no wire
/// ends at that input, as the height of an Output node that writes the colour, and for an
/// unknown node type.
fn shown_input_is_wired(g: &GraphDoc, reg: &Registry, n: NodeId) -> bool {
    let Some(spec) = g.nodes.get(&n).and_then(|d| reg.spec(&d.type_id)) else {
        return false;
    };
    match spec.primary {
        Some((input, output)) if output_of(g, reg, n) == Some(output) => {
            g.edges.iter().any(|e| e.to.node == n && e.to.port == input)
        }
        _ => true,
    }
}

/// What `id` computes: a hash of its type, parameters, bypass and resolution override and those
/// of every upstream node, and of the wires between them (not canvas positions or labels).
/// Equal signatures give the same result, so a cached result has the warnings of the run that
/// made it.
pub fn node_signature(g: &GraphDoc, id: NodeId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut set = g.upstream(id);
    set.insert(id);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for n in &set {
        n.0.hash(&mut h);
        if let Some(d) = g.nodes.get(n) {
            d.type_id.hash(&mut h);
            serde_json::to_string(&d.params)
                .unwrap_or_default()
                .hash(&mut h);
            d.bypass.hash(&mut h);
            d.override_res.hash(&mut h);
        }
    }
    for e in g.edges.iter().filter(|e| set.contains(&e.to.node)) {
        e.from.node.0.hash(&mut h);
        e.from.port.hash(&mut h);
        e.to.node.0.hash(&mut h);
        e.to.port.hash(&mut h);
        e.slot.hash(&mut h);
    }
    h.finish()
}

/// Most runs of a node whose warnings are kept.
const WARNING_RUNS: usize = 32;

/// What the warnings of a run belong to: the [`node_signature`] and the world, because a node
/// can warn about the world (an image that the world stretches).
fn warning_key(signature: u64, world: &WorldInfo) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    signature.hash(&mut h);
    serde_json::to_string(world)
        .unwrap_or_default()
        .hash(&mut h);
    h.finish()
}

/// The warnings of each run of a node ([`warning_key`], texts), oldest first.
type WarningRuns = BTreeMap<NodeId, Vec<(u64, Vec<String>)>>;

/// Remember the warnings of the nodes that ran in `r`, a report of a request with these
/// signatures and this world.
fn keep_warnings(
    kept: &mut WarningRuns,
    r: &EvalReport,
    signatures: &BTreeMap<NodeId, u64>,
    world: &WorldInfo,
) {
    for (id, st) in &r.status {
        let (NodeStatus::Done, Some(sig)) = (st, signatures.get(id)) else {
            continue;
        };
        let key = warning_key(*sig, world);
        let of_node = r.warnings.iter().filter(|(n, _)| n == id);
        let ws: Vec<String> = of_node.map(|(_, w)| w.clone()).collect();
        let runs = kept.entry(*id).or_default();
        runs.retain(|(k, _)| *k != key);
        if !ws.is_empty() {
            runs.push((key, ws));
            let old = runs.len().saturating_sub(WARNING_RUNS);
            runs.drain(..old);
        }
    }
}

/// A request of the present drag, for a picture that comes when a newer request waits.
struct DragRequest {
    /// In the session's own count.
    generation: u64,
    revision: u64,
    signatures: BTreeMap<NodeId, u64>,
    world: WorldInfo,
}

/// Port id of a water depth output (plan 2.2, standard output names).
pub const WATER_DEPTH_PORT: &str = "water_depth";
/// Port id of a water type output: 0 dry, 1 river, 2 fresh lake, 3 sea, 4 salt lake.
pub const WATER_TYPE_PORT: &str = "water_type";

/// The outputs of the viewed node to ask for next to `target` when View > Water is on (HA1):
/// when `target` is a height output, the node's `water_depth` output (a height), else its first
/// mask set output (it may hold a `water_depth` map). Empty for any other target, for the water
/// depth itself and for a node without water.
pub fn water_outputs(g: &GraphDoc, reg: &Registry, target: &PortRef) -> Vec<String> {
    let Some(spec) = g.nodes.get(&target.node).and_then(|n| reg.spec(&n.type_id)) else {
        return Vec::new();
    };
    let is_height = spec
        .outputs
        .iter()
        .any(|o| o.id == target.port && o.kind == PortKind::Height);
    if !is_height || target.port == WATER_DEPTH_PORT {
        return Vec::new();
    }
    spec.outputs
        .iter()
        .find(|o| o.id == WATER_DEPTH_PORT && o.kind == PortKind::Height)
        .or_else(|| spec.outputs.iter().find(|o| o.kind == PortKind::Masks))
        .map(|o| vec![o.id.to_string()])
        .unwrap_or_default()
}

/// Whether `d` (output `port`) holds a water depth: the `water_depth` height, or a mask set with
/// a `water_depth` map.
pub fn holds_water(port: &str, d: &Data) -> bool {
    match d {
        Data::Field(_) => port == WATER_DEPTH_PORT,
        Data::Masks(m) => m.maps.contains_key(WATER_DEPTH_PORT),
        _ => false,
    }
}

/// The water type output next to the water depth `water` ([`water_outputs`]): the 3D view shows
/// salt and fresh water apart with it.
pub fn water_type_of(g: &GraphDoc, reg: &Registry, water: &PortRef) -> Option<PortRef> {
    let spec = reg.spec(&g.nodes.get(&water.node)?.type_id)?;
    (water.port == WATER_DEPTH_PORT
        && spec
            .outputs
            .iter()
            .any(|o| o.id == WATER_TYPE_PORT && o.kind == PortKind::Scalar))
    .then(|| PortRef::new(water.node, WATER_TYPE_PORT))
}

/// The output shown for a node: its primary output, else its first output.
pub fn output_of(g: &GraphDoc, reg: &Registry, n: NodeId) -> Option<&'static str> {
    let spec = reg.spec(&g.nodes.get(&n)?.type_id)?;
    spec.primary
        .map(|(_, o)| o)
        .or_else(|| spec.outputs.first().map(|o| o.id))
}

/// The background work that a build stops and waits for, and the cache that it makes smaller.
/// For another thread than the window's: both take time.
pub struct AppWork {
    engine: Arc<Engine>,
    running: Vec<Weak<()>>,
}

impl AppWork {
    /// Whether a preview or a card job still runs (a stopped one runs until its next cancel
    /// check).
    pub fn busy(&self) -> bool {
        self.running.iter().any(|w| w.strong_count() > 0)
    }

    /// Shrink the cache to [`BUILD_CACHE_BYTES`]. In steps: the window reads the cache too, and it
    /// must not wait until gigabytes are free.
    pub fn shrink_cache(&self) {
        self.shrink_cache_to(BUILD_CACHE_BYTES);
    }

    fn shrink_cache_to(&self, goal: u64) {
        let cache = self.engine.cache();
        loop {
            let bytes = cache.bytes();
            let next = bytes.saturating_sub(SHRINK_STEP).max(goal);
            if bytes <= next || cache.shrink_to(next) == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// The bridge between the UI thread and the evaluator.
pub struct EngineBridge {
    registry: Arc<Registry>,
    budget: Budget,
    engine: Arc<Engine>,
    /// Keeps the budget under what the computer has free ([`EngineBridge::watch_memory`]).
    memory: Option<MemoryWatch>,
    engine_threads: u32,
    session: Option<PreviewSession>,
    session_cap: u32,
    /// Draws the window when a preview has a result ([`EngineBridge::set_wake`]). The session
    /// reads it at each result, so it can come after the session.
    wake: Arc<Mutex<Option<Wake>>>,
    perf: PerfPrefs,
    preview: PreviewPrefs,
    overrides: ThreadOverrides,
    cores: u32,
    compute: Option<ComputeHandles>,
    setup: Option<GpuSetup>,
    setup_policy: Option<ComputePolicy>,
    build_running: bool,
    /// The background work of this process, each with its cancel ([`EngineBridge::lease_work`]).
    work: Vec<(CancelToken, Weak<()>)>,
    /// A preview was stopped or asked for while a build runs: it starts when the build ends.
    preview_waits: bool,
    /// The done part of the running build (0 to 1), when the build tab knows it.
    build_fraction: Option<f32>,
    /// The nodes of the running build, for the squares; empty when none runs.
    build_nodes: Vec<(NodeId, NodeRun, u8)>,
    /// The running request's generation in the session's own count.
    in_flight: Option<u64>,
    /// Added to the session's generations: a new session (another resolution cap, new
    /// threads) counts from 1 again, but the generations the bridge hands out
    /// ([`PreviewResult::generation`], [`PreviewTile::generation`]) only grow.
    gen_base: u64,
    /// The highest generation handed out.
    gen_issued: u64,
    started: Option<Instant>,
    last_target: Option<PortRef>,
    request_revision: u64,
    /// The graph and the world of the current request.
    request_graph: GraphSnapshot,
    request_world: WorldInfo,
    status: BTreeMap<NodeId, NodeStatusInfo>,
    types: BTreeMap<NodeId, String>,
    /// What each node of the current request computes: [`node_signature`].
    signatures: BTreeMap<NodeId, u64>,
    /// The run-time warnings (`ctx.warn`) of the last runs of each node, with the
    /// [`warning_key`] they belong to: a cached result does not run the node again, so its
    /// warnings come from here. Undo can bring back an older result, so there is more than one
    /// run (at most [`WARNING_RUNS`]); runs without a warning are not kept.
    node_warnings: WarningRuns,
    latest: Option<PreviewResult>,
    /// View > Water is on (HA1).
    water_wanted: bool,
    /// [`PreviewRequest::also`] of the current request.
    request_also: Vec<String>,
    /// The Color layer is on (M4 viewport layers).
    color_wanted: bool,
    /// See [`EngineBridge::set_output_wanted`].
    output_wanted: Option<PortRef>,
    /// The user's choice of colour when several belong to the viewed height (a node id).
    color_from: Option<NodeId>,
    /// What the current request was asked for: the viewed output and its pair.
    request_view: Option<(PortRef, Option<ViewPair>)>,
    /// The requests of the present drag that show the same outputs, oldest first. The session can
    /// still send the first rung of one of them; it is a picture and says nothing about the
    /// nodes as they are now.
    drag: Vec<DragRequest>,
    tiles: Vec<PreviewTile>,
    toasts: Vec<(Status, String)>,
    /// [`node_signature`] of each blocked node when it was blocked (a node that failed itself
    /// has it in its [`FailureInfo`]).
    blocked: BTreeMap<NodeId, u64>,
    /// Problems the graph check finds before a run.
    graph_issues: Vec<Issue>,
    /// Errors and warnings of the current request's nodes.
    issues: Vec<Issue>,
    gpu_issues: Vec<Issue>,
    revisions: ResourceRevisions,
    engine_builds: u32,
    preview_ms: Option<f64>,
    squares: PreviewSquares,
}

impl std::fmt::Debug for EngineBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineBridge")
            .field("threads", &self.effective_threads())
            .field("engine_threads", &self.engine_threads)
            .field("compute", &self.perf.compute)
            .field("build_running", &self.build_running)
            .field("in_flight", &self.in_flight)
            .finish()
    }
}

impl EngineBridge {
    /// A bridge for `registry` with the default budget (50 % of RAM) and default prefs. No
    /// thread starts until the first preview request.
    pub fn new(registry: Arc<Registry>) -> Self {
        Self::with_budget(registry, Budget::new(default_limit()))
    }

    /// A bridge with a given memory budget.
    pub fn with_budget(registry: Arc<Registry>, budget: Budget) -> Self {
        Self {
            engine: Arc::new(Engine::new(registry.clone(), budget.clone())),
            registry,
            budget,
            memory: None,
            engine_threads: 0,
            session: None,
            session_cap: 0,
            wake: Arc::default(),
            perf: PerfPrefs::default(),
            preview: PreviewPrefs::default(),
            overrides: ThreadOverrides::default(),
            cores: available_cores(),
            compute: None,
            setup: None,
            setup_policy: None,
            build_running: false,
            work: Vec::new(),
            preview_waits: false,
            build_fraction: None,
            build_nodes: Vec::new(),
            in_flight: None,
            drag: Vec::new(),
            gen_base: 0,
            gen_issued: 0,
            started: None,
            last_target: None,
            request_revision: 0,
            request_graph: GraphSnapshot::new(GraphDoc::default(), 0),
            request_world: WorldInfo::default(),
            status: BTreeMap::new(),
            types: BTreeMap::new(),
            signatures: BTreeMap::new(),
            node_warnings: BTreeMap::new(),
            latest: None,
            water_wanted: false,
            request_also: Vec::new(),
            color_wanted: false,
            output_wanted: None,
            color_from: None,
            request_view: None,
            tiles: Vec::new(),
            toasts: Vec::new(),
            blocked: BTreeMap::new(),
            graph_issues: Vec::new(),
            issues: Vec::new(),
            gpu_issues: Vec::new(),
            revisions: ResourceRevisions::default(),
            engine_builds: 0,
            preview_ms: None,
            squares: PreviewSquares::default(),
        }
    }

    /// Use these thread overrides (`--threads`, `TERRANE_THREADS`).
    pub fn set_overrides(&mut self, o: ThreadOverrides) {
        self.overrides = o;
    }

    /// Pretend the machine has `cores` cores (tests).
    pub fn set_cores(&mut self, cores: u32) {
        self.cores = cores.max(1);
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    /// The engine (node actions evaluate their inputs with it, on a worker).
    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    /// New prefs. They take effect at the next request (`perf.*`) or session start (the cap).
    pub fn set_prefs(&mut self, perf: &PerfPrefs, preview: &PreviewPrefs) {
        self.perf = perf.clone();
        self.preview = preview.clone();
    }

    /// The prefs in use.
    pub fn perf(&self) -> &PerfPrefs {
        &self.perf
    }

    /// The compute runtime of the host (`GpuHandles::compute`); cheap to call every frame.
    pub fn set_compute(&mut self, c: Option<&ComputeHandles>) {
        let same = match (&self.compute, c) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(&a.executor, &b.executor),
            _ => false,
        };
        if !same {
            self.compute = c.cloned();
            self.setup = None;
            self.setup_policy = None;
        }
    }

    /// The thread count of the setting (`--threads` > `TERRANE_THREADS` > setting), 1 ... C.
    pub fn configured_threads(&self) -> u32 {
        let req = ThreadRequest {
            role: Role::AppPreview,
            setting: self.perf.threads,
            cli: self.overrides.cli,
            env: self.overrides.env.clone(),
            low_priority: Some(false),
        };
        match ThreadPlan::resolve(&req, self.cores) {
            Ok(p) => p.threads,
            Err(_) => {
                let r = ThreadRequest { env: None, ..req };
                ThreadPlan::resolve(&r, self.cores).map_or(1, |p| p.threads)
            }
        }
    }

    /// The thread count of the next preview request: 1 while a build child runs.
    pub fn effective_threads(&self) -> u32 {
        if self.build_running {
            1
        } else {
            self.configured_threads()
        }
    }

    /// Threads of the engine's main pool (0 before the first request).
    pub fn engine_threads(&self) -> u32 {
        self.engine_threads
    }

    /// The evaluation pool that other preview work (the viewport's jobs) should run on: the
    /// engine's own pool, or its 1-thread solo pool while a build child runs. Builds the engine
    /// the first time (so no extra pool is ever created); after a thread change it keeps the
    /// current engine's pool until the next preview request rebuilds the engine. Call it every
    /// frame and drop older pools, so the process never holds more than the planned threads.
    pub fn eval_pool(&mut self) -> Option<Arc<EvalPool>> {
        if self.engine_threads == 0 {
            self.ensure_engine();
        }
        let t = if self.build_running {
            1
        } else {
            self.engine_threads.max(1)
        };
        self.engine.pool_for(t).ok()
    }

    /// Whether the preview may use the GPU now: a usable compute executor, a compute setting
    /// other than CPU only, and GPU compute not switched off for the session (two device losses).
    /// The status bar shows "GPU <adapter>" only while this holds (M1 verify threads-gpu).
    pub fn gpu_in_use(&self) -> bool {
        let Some(c) = &self.compute else {
            return false;
        };
        c.usable()
            && self.perf.compute != ComputePolicy::CpuOnly
            && !self
                .setup
                .as_ref()
                .is_some_and(|s| s.session.is_session_off())
    }

    /// How many engines were built (1 after the first request; +1 per thread change).
    pub fn engine_builds(&self) -> u32 {
        self.engine_builds
    }

    /// The GPU setup for the compute setting, kept across requests (its session holds the
    /// switch-off state).
    fn gpu_setup(&mut self) -> Option<GpuSetup> {
        let handles = self.compute.as_ref()?;
        if self.setup_policy != Some(self.perf.compute) {
            self.setup = Some(handles.setup(self.perf.compute));
            self.setup_policy = Some(self.perf.compute);
        }
        self.setup.clone()
    }

    /// The options of a preview request for `doc` (plan 2.9: threads from the setting, 1 while a
    /// build child runs; compute from the setting; resources by content revision).
    pub fn opts(&mut self, doc: &Document) -> EvalOpts {
        let resources = Arc::new(self.revisions.table(&doc.project.resources));
        EvalOpts {
            world: doc.project.world.clone(),
            preview_sim_res: self.preview.sim_res,
            threads: Some(self.effective_threads()),
            compute: self.gpu_setup(),
            resources,
            ..EvalOpts::default()
        }
    }

    /// Rebuild the engine when the thread setting changed (or build it the first time). The old
    /// session and engine stop on a background thread.
    fn ensure_engine(&mut self) {
        let t = self.configured_threads();
        if self.engine_threads == t {
            return;
        }
        let mut e = Engine::new(self.registry.clone(), self.budget.clone());
        match EvalPool::new(EVAL_PREFIX, t, APP_EVAL_NICE) {
            Ok(p) => e = e.with_pool(Arc::new(p)),
            Err(err) => self
                .toasts
                .push((Status::Warning, format!("Evaluation threads: {err}"))),
        }
        if t > 1
            && let Ok(p) = EvalPool::new(SOLO_PREFIX, 1, APP_EVAL_NICE)
        {
            e = e.with_pool(Arc::new(p));
        }
        let old_session = self.session.take();
        let old_engine = std::mem::replace(&mut self.engine, Arc::new(e));
        if self.memory.is_some() {
            self.watch_memory();
        }
        self.retire(old_session, Some(old_engine));
        self.engine_threads = t;
        self.engine_builds += 1;
        self.in_flight = None;
        self.drag.clear();
        self.squares.cancel();
    }

    /// From now on leave room for the other programs of the computer: the cache drops old
    /// results when the free memory runs out. The window host calls this; a test does not, so
    /// its cache does not depend on the computer.
    pub fn watch_memory(&mut self) {
        // The old watch ends first: two watches of one budget would disagree.
        self.memory = None;
        self.memory = MemoryWatch::start(self.engine.cache());
        if let Some(m) = &self.memory {
            m.set_idle(keep_bytes(self.engine.budget().set_limit_value()));
        }
        self.keep_cache_small();
    }

    /// Call `wake` from the preview's thread after each result, so that the window is drawn and
    /// [`EngineBridge::poll`] takes it.
    pub fn set_wake(&mut self, wake: Wake) {
        *self.wake.lock().unwrap_or_else(|p| p.into_inner()) = Some(wake);
    }

    /// [`EngineBridge::set_wake`] was called.
    pub fn has_wake(&self) -> bool {
        let wake = self.wake.lock().unwrap_or_else(|p| p.into_inner());
        wake.is_some()
    }

    fn ensure_session(&mut self) -> bool {
        let cap = self.preview.res_cap;
        if self.session.is_some() && self.session_cap == cap {
            return true;
        }
        let old = self.session.take();
        self.retire(old, None);
        self.drag.clear();
        let config = PreviewConfig {
            cap,
            debounce: DEBOUNCE,
            keep: None,
        };
        let slot = self.wake.clone();
        let wake: Wake = Arc::new(move || {
            let wake = slot.lock().unwrap_or_else(|p| p.into_inner()).clone();
            if let Some(wake) = wake {
                wake();
            }
        });
        match PreviewSession::start_with_wake(self.engine.clone(), config, Some(wake)) {
            Ok(s) => {
                self.session = Some(s);
                self.session_cap = cap;
                self.gen_base = self.gen_issued;
                true
            }
            Err(e) => {
                self.toasts
                    .push((Status::Error, format!("The preview could not start: {e}")));
                false
            }
        }
    }

    /// Ask for a preview of `target` (or [`default_target`]); returns the generation, or `None`
    /// when there is nothing to show. Never waits: the old request is cancelled. Generations
    /// only grow, also across a new session (another resolution cap or thread count), so the
    /// viewport can tell an edit's rungs from an older request's.
    pub fn request_preview(
        &mut self,
        doc: &Document,
        target: Option<PortRef>,
        dragging: bool,
    ) -> Option<u64> {
        let g = &doc.project.graph;
        self.refresh_issues(g);
        // first, so that an old failure goes also when there is nothing to show
        self.status.retain(|id, _| g.nodes.contains_key(id));
        self.drop_old_failures(g);
        let viewed = target
            .filter(|t| g.nodes.contains_key(&t.node))
            .or_else(|| default_target(g, &self.registry))?;
        self.ensure_engine();
        if !self.ensure_session() {
            return None;
        }
        let opts = self.opts(doc);
        self.plan_backends(doc, &opts);
        let pair = self.pair_of(g, &viewed);
        let target = pair
            .as_ref()
            .and_then(|p| p.shape.clone())
            .unwrap_or_else(|| viewed.clone());
        let (also, companions) = self.wanted_outputs(g, &target, pair.as_ref());
        let mut up = g.upstream(target.node);
        up.insert(target.node);
        for c in &companions {
            up.extend(g.upstream(c.node));
            up.insert(c.node);
        }
        self.signatures = up.iter().map(|n| (*n, node_signature(g, *n))).collect();
        for (id, s) in self.status.iter_mut() {
            if up.contains(id) {
                s.state = NodeState::Computing;
            } else if matches!(
                s.state,
                NodeState::Done | NodeState::Cached | NodeState::Computing
            ) {
                // Computing: a node of the request this one cancels (its results never come).
                s.state = NodeState::Stale;
            }
        }
        for id in up {
            self.status.entry(id).or_default().state = NodeState::Computing;
        }
        let session = self.session.as_ref()?;
        let view = Some((viewed, pair));
        let same_picture = dragging
            && self.request_view == view
            && self.request_also == also
            && self.request_world.rect == opts.world.rect;
        if !same_picture {
            self.drag.clear();
        }
        self.request_graph = doc.snapshot();
        self.request_world = opts.world.clone();
        let generation = session.request(PreviewRequest {
            graph: self.request_graph.clone(),
            target: target.clone(),
            opts,
            dragging,
            also: also.clone(),
            companions,
        });
        self.request_also = also;
        self.request_view = view;
        self.in_flight = Some(generation);
        if dragging {
            self.drag.push(DragRequest {
                generation,
                revision: doc.revision(),
                signatures: self.signatures.clone(),
                world: self.request_world.clone(),
            });
        }
        let generation = self.gen_base + generation;
        self.gen_issued = self.gen_issued.max(generation);
        let now = Instant::now();
        self.started = Some(now);
        self.squares.request(now);
        self.last_target = Some(target);
        self.request_revision = doc.revision();
        Some(generation)
    }

    /// The pair of the viewed output. With the Color layer on: shape, colour and water
    /// ([`view_pair::pair_for`]). With only View > Water on: the viewed output stays the target
    /// and only its water is paired (rule 4: of its node, else of the node behind the height
    /// Output), so the Water layer works without the Color layer. `None` with both off.
    fn pair_of(&self, g: &GraphDoc, viewed: &PortRef) -> Option<ViewPair> {
        if self.color_wanted {
            return Some(view_pair::pair_for(
                g,
                &self.registry,
                viewed,
                self.color_from,
            ));
        }
        self.water_wanted.then(|| {
            let water = view_pair::water_of(g, &self.registry, viewed);
            ViewPair {
                water_type: water
                    .as_ref()
                    .and_then(|w| water_type_of(g, &self.registry, w)),
                water,
                ..ViewPair::default()
            }
        })
    }

    /// The outputs to ask for next to `target`: further outputs of its node (`also`) and outputs
    /// of other nodes (companions): the pair's colour, and its water with View > Water on (an
    /// output of the target's node, else a companion), and the output that a tool of the viewport
    /// wants ([`EngineBridge::set_output_wanted`]).
    fn wanted_outputs(
        &self,
        g: &GraphDoc,
        target: &PortRef,
        pair: Option<&ViewPair>,
    ) -> (Vec<String>, Vec<PortRef>) {
        let mut also = Vec::new();
        let mut companions: Vec<PortRef> = pair
            .and_then(|p| p.color.as_ref())
            .filter(|c| *c != target)
            .cloned()
            .into_iter()
            .collect();
        let water = pair
            .filter(|_| self.water_wanted)
            .into_iter()
            .flat_map(|p| p.water.iter().chain(&p.water_type));
        let tool = self
            .output_wanted
            .as_ref()
            .filter(|w| *w != target && g.nodes.contains_key(&w.node));
        for w in water.chain(tool) {
            if w.node != target.node {
                if !companions.contains(w) {
                    companions.push(w.clone());
                }
            } else if !also.contains(&w.port) {
                also.push(w.port.clone());
            }
        }
        (also, companions)
    }

    /// The planned backend and the CPU reason of every node (pure: no node code runs except a
    /// kernel's parameter check).
    fn plan_backends(&mut self, doc: &Document, opts: &EvalOpts) {
        let res = opts.world.preview_res(self.preview.res_cap);
        let region = opts.world.preview_region(res);
        let snap = BackendSnapshot::take(opts.compute.as_ref(), JobSize::new(region.w, region.h));
        let g = &doc.project.graph;
        self.status.retain(|id, _| g.nodes.contains_key(id));
        self.blocked.retain(|id, _| g.nodes.contains_key(id));
        self.types = g
            .nodes
            .iter()
            .map(|(id, n)| (*id, n.type_id.clone()))
            .collect();
        for (id, n) in &g.nodes {
            let Some(spec) = self.registry.spec(&n.type_id) else {
                let s = self.status.entry(*id).or_default();
                s.backend = Backend::Cpu;
                s.cpu_reason = Some("unknown node type".into());
                continue;
            };
            let params =
                Params::normalize(spec.params, &n.params).unwrap_or_else(|_| n.params.clone());
            let wanted: Vec<&str> = spec.outputs.iter().map(|o| o.id).collect();
            let d = snap.plan(&NodeQuery::eval(spec, &params, &wanted));
            let s = self.status.entry(*id).or_default();
            s.backend = if d.is_gpu() {
                Backend::Gpu
            } else {
                Backend::Cpu
            };
            s.cpu_reason = d.cpu_reason.map(|r| r.to_string());
        }
    }

    /// Forget the failure of a node that changed since (its own settings, its wires or a node
    /// before it), and that it waits for a failed node: what it says is not true any more.
    fn drop_old_failures(&mut self, g: &GraphDoc) {
        for (id, s) in self.status.iter_mut() {
            let old = |f: &FailureInfo| node_signature(g, *id) != f.signature;
            if s.failure.as_ref().is_some_and(old) {
                s.failure = None;
                s.state = NodeState::Stale;
            }
            if matches!(s.state, NodeState::Blocked(_))
                && self.blocked.get(id) != Some(&node_signature(g, *id))
            {
                s.state = NodeState::Stale;
            }
        }
    }

    fn refresh_issues(&mut self, g: &GraphDoc) {
        self.issues.clear();
        self.graph_issues = g
            .check(&self.registry)
            .into_iter()
            .map(|i| Issue {
                node: g.nodes.contains_key(&i.node).then_some(i.node),
                status: Status::Warning,
                text: i.msg,
                cause: i.cause,
            })
            .collect();
    }

    /// Handle every event that arrived; never waits. Returns how many events of the current
    /// request, and pictures of the present drag, were handled.
    pub fn poll(&mut self) -> usize {
        let Some(session) = &self.session else {
            return 0;
        };
        let events: Vec<PreviewEvent> = session.events().try_iter().collect();
        let mut n = 0;
        for ev in events {
            n += usize::from(self.take_event(ev));
        }
        n
    }

    /// Handle an event of the current request, or show a picture of an earlier request of the
    /// same drag. False for any other event.
    fn take_event(&mut self, ev: PreviewEvent) -> bool {
        if Some(ev.generation()) == self.in_flight {
            self.handle(ev);
            return true;
        }
        let of_event = |d: &DragRequest| d.generation == ev.generation();
        let Some(at) = self.drag.iter().position(of_event) else {
            return false;
        };
        let PreviewEvent::Rung {
            generation,
            res,
            target,
            data,
            report,
            also,
            companions,
        } = ev
        else {
            return false;
        };
        let Some(asked) = self.drag.drain(..=at).next_back() else {
            return false;
        };
        // What is true for the value of the picture, whenever that value comes back, and for the
        // graphics card.
        keep_warnings(
            &mut self.node_warnings,
            &report,
            &asked.signatures,
            &asked.world,
        );
        self.take_gpu_notices(&report.gpu_notices);
        let of = (self.gen_base + generation, asked.revision);
        self.take_rung(of, res, target, data, also, companions);
        true
    }

    /// Wait until the current request finished or failed, or `timeout` passed (tests, the
    /// automation's `wait idle` outside the UI thread). Returns true when idle.
    pub fn wait_idle(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while self.in_flight.is_some() {
            let now = Instant::now();
            if now >= end {
                return false;
            }
            let Some(session) = &self.session else {
                self.in_flight = None;
                break;
            };
            if let Some(ev) = session.recv_timeout((end - now).min(Duration::from_millis(50))) {
                self.take_event(ev);
            }
        }
        true
    }

    fn handle(&mut self, ev: PreviewEvent) {
        let base = self.gen_base;
        match ev {
            PreviewEvent::Rung {
                generation,
                res,
                target,
                data,
                report,
                also,
                companions,
            } => {
                self.apply_report(&report, res);
                self.preview_ms = self.started.map(|s| s.elapsed().as_secs_f64() * 1e3);
                let of = (base + generation, self.request_revision);
                self.take_rung(of, res, target, data, also, companions);
            }
            PreviewEvent::Tile {
                generation,
                res,
                target,
                region,
                data,
                done,
                total,
                attempt,
            } => {
                // A7: kept until the viewport takes them (only the current request's).
                let generation = base + generation;
                self.tiles.retain(|t| t.generation == generation);
                self.tiles.push(PreviewTile {
                    generation,
                    res,
                    target,
                    region,
                    data,
                    done,
                    total,
                    attempt,
                });
            }
            PreviewEvent::Failed {
                error, report, res, ..
            } => {
                self.apply_report(&report, res);
                self.apply_request_error(&error, res);
                self.settle();
            }
            PreviewEvent::Progress { res, progress, .. } => {
                self.squares.rung(Instant::now(), res, progress);
            }
            PreviewEvent::Notice { text, .. } => self.toasts.push((Status::Info, text)),
            PreviewEvent::Finished { .. } => {
                self.settle();
            }
        }
    }

    /// The request ended, with or without a failure: no node computes any more.
    fn settle(&mut self) {
        self.in_flight = None;
        self.drag.clear();
        self.squares.end(Instant::now());
        // Upstream nodes the plan did not need (a skipped Wire Point, Send or Receive, an
        // input a Switch does not pick; HL14) never report, and a request that failed as a
        // whole reports no node.
        for st in self.status.values_mut() {
            if st.state == NodeState::Computing {
                st.state = NodeState::Idle;
                st.failure = None;
            }
        }
        // A node of an earlier request can wait for a node that has a result now.
        let failed: BTreeSet<NodeId> = self
            .status
            .iter()
            .filter(|(_, s)| matches!(s.state, NodeState::Error(_)))
            .map(|(id, _)| *id)
            .collect();
        for st in self.status.values_mut() {
            if matches!(&st.state, NodeState::Blocked(first) if !failed.contains(first)) {
                st.state = NodeState::Stale;
            }
        }
    }

    /// The error that ended a request, where the report does not hold it: it goes to the node it
    /// names, else into a toast.
    fn apply_request_error(&mut self, e: &EvalError, res: u32) {
        let failed = |b: &Self, id: &NodeId| {
            b.status
                .get(id)
                .is_some_and(|s| matches!(s.state, NodeState::Error(_)))
        };
        let (node, error) = match e {
            _ if e.is_cancelled() => return,
            EvalError::Blocked { by, .. } if failed(self, by) => return,
            EvalError::Node { node, error } => (*node, error.clone()),
            EvalError::Gpu { node, error } => (*node, NodeError::Failed(error.to_string())),
            _ => return self.toast_request_error(e),
        };
        if failed(self, &node) {
            return;
        }
        if !self.request_graph.node(node).is_some() {
            return self.toast_request_error(e);
        }
        self.set_failure(node, &error, None, res);
        self.status
            .entry(node)
            .or_default()
            .record_rung(None, res, true);
    }

    fn toast_request_error(&mut self, e: &EvalError) {
        let reason = failure::request_reason(self.request_graph.doc(), &self.registry, e);
        self.toasts.push((
            Status::Warning,
            format!("The preview could not run: {reason}."),
        ));
    }

    /// Node `id` failed in the rung of `res` px: its state, what the UI can explain, and one
    /// Issues entry (the error of a lower rung can differ: it can hold sizes in pixels or bytes).
    fn set_failure(&mut self, id: NodeId, error: &NodeError, region: Option<Region>, res: u32) {
        let tile = region.and_then(|r| self.tile_start(&r, res));
        let signature = self.request_signature(id);
        let s = self.status.entry(id).or_default();
        s.state = NodeState::Error(error.to_string());
        s.failure = Some(FailureInfo {
            error: error.clone(),
            res,
            tile,
            backend: s.backend,
            at: SystemTime::now(),
            since: Instant::now(),
            signature,
        });
        let issue = Issue {
            node: Some(id),
            status: Status::Error,
            text: error.to_string(),
            cause: Some(error.clone()),
        };
        self.drop_error_issue(id);
        self.issues.push(issue);
    }

    fn drop_error_issue(&mut self, id: NodeId) {
        self.issues
            .retain(|i| i.status != Status::Error || i.node != Some(id));
    }

    /// The [`node_signature`] of `id` in the graph of the current request.
    fn request_signature(&self, id: NodeId) -> u64 {
        let known = self.signatures.get(&id).copied();
        known.unwrap_or_else(|| node_signature(self.request_graph.doc(), id))
    }

    /// Where the failed tile `r` of a tiled rung starts, in pixels of the preview. `None` for a
    /// direct rung and for a step on the whole terrain.
    fn tile_start(&self, r: &Region, res: u32) -> Option<[i64; 2]> {
        let whole = self.request_world.preview_region(res);
        if res <= DIRECT_MAX_PX || whole.px <= 0.0 || r.rect().size().x >= whole.rect().size().x {
            return None;
        }
        // The margin of a step can reach past the terrain.
        let start = (r.origin - whole.origin) / whole.px;
        Some([start.x, start.y].map(|v| v.round().max(0.0) as i64))
    }

    /// Keep a finished rung as the latest result. A water depth that came as a companion goes
    /// with the target's further outputs. A tiled rung (above 4096) carries no further outputs
    /// and no companions: it keeps the lower rung's (the viewport caps the water and the colour
    /// at 4096 anyway).
    fn take_rung(
        &mut self,
        (generation, revision): (u64, u64),
        res: u32,
        target: PortRef,
        data: Data,
        mut also: Vec<(String, Data)>,
        companions: Vec<(PortRef, Data)>,
    ) {
        let (viewed, pair) = self
            .request_view
            .clone()
            .unwrap_or_else(|| (target.clone(), None));
        let water = pair
            .as_ref()
            .map(|p| [p.water.as_ref(), p.water_type.as_ref()]);
        let (water, mut companions): (Vec<_>, Vec<_>) = companions
            .into_iter()
            .partition(|(p, _)| water.is_some_and(|w| w.contains(&Some(p))));
        also.extend(water.into_iter().map(|(p, d)| (p.port, d)));
        if let Some(l) = &self.latest
            && res > DIRECT_MAX_PX
            && l.generation == generation
            && l.target == target
        {
            also = l.also.clone();
            companions = l.companions.clone();
        }
        self.latest = Some(PreviewResult {
            generation,
            res,
            target,
            data,
            revision,
            also,
            viewed,
            pair,
            companions,
        });
    }

    fn apply_report(&mut self, r: &EvalReport, res: u32) {
        for (id, st) in &r.status {
            // The error of a lower rung; a node that failed again gets its entry back below.
            self.drop_error_issue(*id);
            if matches!(st, NodeStatus::Blocked(_)) {
                self.blocked.insert(*id, self.request_signature(*id));
            }
            let s = self.status.entry(*id).or_default();
            s.state = match st {
                NodeStatus::Done => NodeState::Done,
                NodeStatus::Cached => NodeState::Cached,
                NodeStatus::Error(m) => NodeState::Error(m.clone()),
                NodeStatus::Blocked(b) => NodeState::Blocked(*b),
                NodeStatus::Cancelled => NodeState::Cancelled,
            };
            s.failure = None;
        }
        self.apply_timings(r, res);
        for (id, w) in &r.warnings {
            self.push_issue(Some(*id), Status::Warning, w.clone(), false);
        }
        // A node that ran keeps its warnings for later cache hits; a cached node shows the
        // warnings of the run that made its result (an Output with nothing connected keeps
        // its warning when it is viewed again or the document is reopened in this session).
        keep_warnings(
            &mut self.node_warnings,
            r,
            &self.signatures,
            &self.request_world,
        );
        for (id, st) in &r.status {
            let (NodeStatus::Cached, Some(sig)) = (st, self.signatures.get(id)) else {
                continue;
            };
            let key = warning_key(*sig, &self.request_world);
            let runs = self.node_warnings.get(id);
            let run = runs.and_then(|r| r.iter().find(|(k, _)| *k == key));
            for w in run.map(|(_, ws)| ws.clone()).unwrap_or_default() {
                self.push_issue(Some(*id), Status::Warning, w, false);
            }
        }
        self.take_gpu_notices(&r.gpu_notices);
        // Last: the failure keeps the backend after a GPU fallback.
        for (id, f) in &r.failures {
            self.set_failure(*id, &f.error, Some(f.region), res);
        }
    }

    fn take_gpu_notices(&mut self, notices: &[GpuNotice]) {
        for notice in notices {
            let ids: Vec<NodeId> = self
                .status
                .keys()
                .copied()
                .filter(|id| {
                    self.last_type(*id)
                        .is_some_and(|t| t == notice.type_id.as_str())
                })
                .collect();
            for id in &ids {
                if let Some(s) = self.status.get_mut(id) {
                    s.fallback = Some(notice.text.clone());
                    s.backend = Backend::Cpu;
                }
            }
            let text = format!("{}: {}", notice.label, notice.text);
            if !self.gpu_issues.iter().any(|i| i.text == text) {
                self.toasts.push((Status::Warning, text.clone()));
                self.push_issue(ids.first().copied(), Status::Warning, text, true);
            }
        }
    }

    /// The per-node times, run and error counts of one rung of `res` px (HL11). Only sums the
    /// report's step times: the UI thread does no other work for them.
    fn apply_timings(&mut self, r: &EvalReport, res: u32) {
        let mut computed: BTreeMap<NodeId, f64> = BTreeMap::new();
        for t in r.timings.iter().filter(|t| !t.cached) {
            *computed.entry(t.node).or_default() += t.time.as_secs_f64() * 1e3;
        }
        let nodes: BTreeSet<NodeId> = r.status.keys().chain(computed.keys()).copied().collect();
        for id in nodes {
            let failed = matches!(r.status.get(&id), Some(NodeStatus::Error(_)));
            self.status
                .entry(id)
                .or_default()
                .record_rung(computed.get(&id).copied(), res, failed);
        }
    }

    fn last_type(&self, id: NodeId) -> Option<&str> {
        self.types.get(&id).map(String::as_str)
    }

    fn push_issue(&mut self, node: Option<NodeId>, status: Status, text: String, sticky: bool) {
        let list = if sticky {
            &mut self.gpu_issues
        } else {
            &mut self.issues
        };
        if !list.iter().any(|i| i.node == node && i.text == text) {
            list.push(Issue {
                node,
                status,
                text,
                cause: None,
            });
        }
    }

    /// Work on another thread that a build must stop: a build start cancels `token`, and waits
    /// until the returned value is dropped ([`EngineBridge::app_work`]).
    pub fn lease_work(&mut self, token: &CancelToken) -> Arc<()> {
        self.work.retain(|(_, w)| w.strong_count() > 0);
        let held = Arc::new(());
        self.work.push((token.clone(), Arc::downgrade(&held)));
        held
    }

    /// What a build waits for and makes smaller, after [`EngineBridge::set_build_running`].
    pub fn app_work(&self) -> AppWork {
        AppWork {
            engine: self.engine.clone(),
            running: self.work.iter().map(|(_, w)| w.clone()).collect(),
        }
    }

    /// [`retire`], as work that a build waits for.
    fn retire(&mut self, session: Option<PreviewSession>, engine: Option<Arc<Engine>>) {
        let held = self.lease_work(&CancelToken::new());
        retire(session, engine, held);
    }

    /// The build got its room: the cache stays at [`BUILD_CACHE_BYTES`] until the build ends. It
    /// is the cap and not the limit: a node that needs more still runs.
    pub fn keep_cache_small(&mut self) {
        if self.build_running {
            self.cap_cache(BUILD_CACHE_BYTES);
        }
    }

    fn cap_cache(&self, most: u64) {
        if let Some(w) = &self.memory {
            w.set_most(most);
        }
        // The watch sets its own cap at its next look.
        self.budget.set_cap(most);
    }

    /// A build starts (`true`) or has ended (`false`). While it runs: no preview and no card job
    /// (both stop now, see [`EngineBridge::app_work`]), one thread for other work, GPU pool to
    /// 256 MiB. The last preview result stays. Afterwards the executor has its own limit again
    /// (a limit that was changed in Settings is for the next start).
    pub fn set_build_running(&mut self, running: bool) {
        if running == self.build_running {
            return;
        }
        self.build_fraction = None;
        self.build_nodes.clear();
        self.build_running = running;
        if running {
            self.preview_waits |= !self.is_idle();
            self.cancel();
            let session = self.session.take();
            self.retire(session, None);
            for (token, _) in &self.work {
                token.cancel();
            }
        } else {
            self.cap_cache(u64::MAX);
        }
        if let Some(c) = &self.compute {
            let bytes = if running { BUILD_GPU_BYTES } else { u64::MAX };
            c.executor.shrink(bytes);
        }
    }

    pub fn build_running(&self) -> bool {
        self.build_running
    }

    /// A preview was wanted while a build runs: it starts when the build ends.
    pub(crate) fn hold_preview(&mut self) {
        self.preview_waits = true;
    }

    /// A preview waits for the end of a build.
    pub fn preview_waits(&self) -> bool {
        self.preview_waits
    }

    /// [`EngineBridge::preview_waits`], taken once: the caller asks for the preview.
    pub(crate) fn take_waiting_preview(&mut self) -> bool {
        std::mem::take(&mut self.preview_waits)
    }

    /// Set the done part of the running build (0 to 1; the viewport's progress line). Ignored
    /// while no build runs.
    pub fn set_build_fraction(&mut self, fraction: f32) {
        if self.build_running {
            self.build_fraction = Some(fraction.clamp(0.0, 1.0));
        }
    }

    /// Set the nodes of the running build: state and finished part in percent. Ignored while no
    /// build runs.
    pub fn set_build_nodes(&mut self, nodes: &[(NodeId, NodeRun, u8)]) {
        if self.build_running && self.build_nodes != nodes {
            self.build_nodes = nodes.to_vec();
        }
    }

    /// The done part of the running build, when known.
    pub fn build_fraction(&self) -> Option<f32> {
        self.build_fraction.filter(|_| self.build_running)
    }

    /// The status of a node, if known.
    pub fn node_status(&self, id: NodeId) -> Option<&NodeStatusInfo> {
        self.status.get(&id)
    }

    /// Every node status.
    pub fn statuses(&self) -> &BTreeMap<NodeId, NodeStatusInfo> {
        &self.status
    }

    /// The highest generation handed out: every result of a later request has a higher one.
    pub fn generation_issued(&self) -> u64 {
        self.gen_issued
    }

    /// The latest preview result.
    pub fn latest(&self) -> Option<&PreviewResult> {
        self.latest.as_ref()
    }

    /// Takes the tiles of tiled rungs that arrived since the last call (A7: the viewport's
    /// render bridge uploads them page by page).
    pub fn take_tiles(&mut self) -> Vec<PreviewTile> {
        std::mem::take(&mut self.tiles)
    }

    /// Switch the water depth next to the viewed height on or off (View > Water, HA1). Returns
    /// true when the preview should be asked for again: Water was switched on and the last
    /// request's output has water to add ([`view_pair::water_of`]). Switching it off asks for nothing
    /// (the viewport drops the water it has).
    pub fn set_water_wanted(&mut self, on: bool, doc: &Document) -> bool {
        if self.water_wanted == on {
            return false;
        }
        self.water_wanted = on;
        let g = &doc.project.graph;
        on && self.last_viewed().is_some_and(|viewed| {
            self.pair_of(g, viewed)
                .is_some_and(|pair| pair.water.is_some())
        })
    }

    /// Switch the Color layer on or off (M4 viewport layers): with it on, the preview pairs
    /// the viewed output with a shape and a colour ([`view_pair::pair_for`]). Returns true when
    /// the preview should be asked for again: the layer was switched on and the last viewed
    /// output has a colour to add, or it was switched off while the last request had one (a
    /// viewed colour then shows flat again). The height comes from the cache.
    pub fn set_color_wanted(&mut self, on: bool, doc: &Document) -> bool {
        if self.color_wanted == on {
            return false;
        }
        self.color_wanted = on;
        if !on {
            // Ask again when the last request drew a colour or another shape than the viewed
            // output; a water-only pair stays the same.
            return self.request_view.as_ref().is_some_and(|(viewed, pair)| {
                pair.as_ref().is_some_and(|p| {
                    p.color.is_some() || p.shape.as_ref().is_some_and(|s| s != viewed)
                })
            });
        }
        let g = &doc.project.graph;
        self.last_viewed().is_some_and(|v| {
            view_pair::pair_for(g, &self.registry, v, self.color_from)
                .color
                .is_some()
        })
    }

    /// An output that a tool of the viewport needs next to the preview, for example the places of
    /// Settlements. Returns true when the preview should be asked for again: another output is
    /// wanted now. [`PreviewResult::output`] gives the result.
    pub fn set_output_wanted(&mut self, output: Option<PortRef>) -> bool {
        let changed = self.output_wanted != output;
        self.output_wanted = output;
        changed && self.output_wanted.is_some()
    }

    /// Whether the Color layer is on (see [`EngineBridge::set_color_wanted`]).
    pub fn color_wanted(&self) -> bool {
        self.color_wanted
    }

    /// Choose the colour among several that belong to the viewed height ("Color from"; `None`
    /// is Automatic, the first). Returns true when the preview should be asked for again: the
    /// Color layer is on and the chosen colour of the last viewed output changed.
    pub fn set_color_from(&mut self, from: Option<NodeId>, doc: &Document) -> bool {
        if self.color_from == from {
            return false;
        }
        let g = &doc.project.graph;
        let colour = |b: &Self| {
            b.last_viewed()
                .and_then(|v| view_pair::pair_for(g, &b.registry, v, b.color_from).color)
        };
        let before = colour(self);
        self.color_from = from;
        self.color_wanted && colour(self) != before
    }

    /// The user's "Color from" choice (`None`: Automatic).
    pub fn color_from(&self) -> Option<NodeId> {
        self.color_from
    }

    /// The pair of the last request (`None` with the Color layer and View > Water off, or before
    /// a request; with only View > Water on, it holds only the water).
    pub fn view_pair(&self) -> Option<&ViewPair> {
        self.request_view.as_ref().and_then(|(_, p)| p.as_ref())
    }

    /// The output the user viewed in the last request (pinned, viewed or default). With the
    /// Color layer on it can differ from [`EngineBridge::last_target`], the shape.
    pub fn last_viewed(&self) -> Option<&PortRef> {
        self.request_view
            .as_ref()
            .map(|(v, _)| v)
            .or(self.last_target.as_ref())
    }

    /// Whether View > Water is on (see [`EngineBridge::set_water_wanted`]).
    pub fn water_wanted(&self) -> bool {
        self.water_wanted
    }

    /// The node whose water the latest rung brought next to its height (HA1), if any.
    pub fn water_source(&self) -> Option<NodeId> {
        let l = self.latest.as_ref()?;
        let node = match l.pair.as_ref().and_then(|p| p.water.as_ref()) {
            Some(w) => w.node,
            None => l.target.node,
        };
        l.also
            .iter()
            .any(|(p, d)| holds_water(p, d))
            .then_some(node)
    }

    /// The View tab's note on the water (HA1): "Water from <node>" while the latest rung brought
    /// a water depth next to the viewed height.
    pub fn water_note(&self, doc: &Document) -> Option<String> {
        let id = self.water_source()?;
        let n = doc.project.graph.nodes.get(&id)?;
        let name = n
            .label
            .clone()
            .or_else(|| self.registry.spec(&n.type_id).map(|s| s.label.to_string()))
            .unwrap_or_else(|| n.type_id.clone());
        Some(format!("Water from {name}"))
    }

    /// The output the last request showed.
    pub fn last_target(&self) -> Option<&PortRef> {
        self.last_target.as_ref()
    }

    /// No request is running.
    pub fn is_idle(&self) -> bool {
        self.in_flight.is_none()
    }

    /// The step of the preview that runs now: its size and its nodes.
    pub fn running_step(&self) -> Option<(u32, &Arc<NodeProgress>)> {
        self.in_flight.and_then(|_| self.squares.running())
    }

    /// The nodes that the running preview or the running build calculates, for the squares:
    /// `None` when there is nothing to show (see [`crate::squares`]). The line at the edge of the
    /// 3D view shows the tiles of the build. `linger`: see [`PreviewSquares::at`].
    pub fn node_squares(&mut self, now: Instant, linger: bool) -> Option<Vec<NodeSquare>> {
        let (registry, types) = (&self.registry, &self.types);
        let category = |id: &NodeId| {
            let spec = registry.spec(types.get(id)?)?;
            Some(spec.category)
        };
        let square = |(id, run, percent)| (run, category(&id).unwrap_or_default(), percent);
        if self.build_running {
            let nodes = self.build_nodes.iter().copied().map(square);
            return (!self.build_nodes.is_empty()).then(|| nodes.collect());
        }
        Some(self.squares.at(now, linger)?.parts().map(square).collect())
    }

    /// Whether results wait that [`EngineBridge::poll`] did not take yet.
    pub fn has_waiting_results(&self) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|s| !s.events().is_empty())
    }

    /// Milliseconds from the request to its latest rung (the status bar's preview time).
    pub fn preview_ms(&self) -> Option<f64> {
        self.preview_ms
    }

    /// Bytes held by the cache (status bar).
    pub fn cache_bytes(&self) -> u64 {
        self.engine.cache().bytes()
    }

    /// Toasts to show, taken once.
    pub fn take_toasts(&mut self) -> Vec<(Status, String)> {
        std::mem::take(&mut self.toasts)
    }

    /// The memory budget of the cache and the nodes; the clone shares its count and its limit.
    pub fn budget(&self) -> Budget {
        self.budget.clone()
    }

    /// The most memory that nodes and the cache may use, bytes.
    pub fn memory_limit(&self) -> u64 {
        self.budget.limit()
    }

    /// The Issues entries: graph problems, node errors and warnings of the last request, and
    /// every GPU fallback of the session. One cause gives one entry: the graph check of a node
    /// that failed is left out, unless it found another error than the one the node gave.
    pub fn issues(&self) -> Vec<Issue> {
        let error_of = |n: Option<NodeId>| {
            let mut errors = self.issues.iter().filter(|i| i.status == Status::Error);
            errors.find(|i| i.node == n)?.cause.as_ref()
        };
        let mut v: Vec<Issue> = self
            .graph_issues
            .iter()
            .filter(|i| match (error_of(i.node), &i.cause) {
                (Some(error), Some(other)) => error != other,
                (Some(_), None) => false,
                (None, _) => true,
            })
            .cloned()
            .collect();
        v.extend(self.issues.iter().cloned());
        v.extend(self.gpu_issues.iter().cloned());
        v
    }

    /// Cancel the running request.
    pub fn cancel(&mut self) {
        if let Some(s) = &self.session {
            s.cancel();
        }
        self.in_flight = None;
        self.drag.clear();
        self.squares.cancel();
        // The cancelled request's nodes will not report: they are no longer computing.
        for s in self.status.values_mut() {
            if s.state == NodeState::Computing {
                s.state = NodeState::Stale;
            }
        }
    }
}

impl Drop for EngineBridge {
    fn drop(&mut self) {
        let session = self.session.take();
        self.retire(session, None);
    }
}

/// Stop a session and drop an engine on a background thread (never on the UI thread: stopping
/// waits for the coordinator, up to the cancel latency). `held` goes when both are gone.
fn retire(session: Option<PreviewSession>, engine: Option<Arc<Engine>>, held: Arc<()>) {
    if session.is_none() && engine.is_none() {
        return;
    }
    if let Some(s) = &session {
        s.cancel();
    }
    let job = move || {
        drop(session);
        drop(engine);
        drop(held);
    };
    // If no thread can be made, the closure (and with it the session) is dropped right here,
    // which waits for at most the cancel latency.
    let _ = std::thread::Builder::new()
        .name(RETIRE_THREAD.into())
        .spawn(job);
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::eval::backend::MockExecutor;
    use terrane_core::eval::threads::ThreadSetting;
    use terrane_core::gpu::registry::GpuRegistry;
    use terrane_core::gpu::types::{GpuError, GpuExecutor};
    use terrane_core::graph::{Edge, NodeDoc};
    use terrane_core::paint::PaintLayer;

    const WAIT: Duration = Duration::from_secs(120);

    fn registry() -> Arc<Registry> {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        Arc::new(r)
    }

    fn bridge() -> EngineBridge {
        let mut b = EngineBridge::new(registry());
        b.set_overrides(ThreadOverrides::default());
        b.set_cores(4);
        let preview = PreviewPrefs {
            res_cap: 64,
            sim_res: Some(64),
        };
        b.set_prefs(&PerfPrefs::default(), &preview);
        b
    }

    fn noise_doc() -> (Document, NodeId) {
        let mut d = Document::new("t");
        let id = NodeId(d.project.graph.next_id);
        d.project.graph.next_id += 1;
        d.project
            .graph
            .nodes
            .insert(id, NodeDoc::new("trial.noise"));
        (d, id)
    }

    fn mock() -> (Arc<MockExecutor>, ComputeHandles) {
        let exec = Arc::new(MockExecutor::discrete());
        let mut k = GpuRegistry::new();
        terrane_pack_trial::gpu::attach_gpu(&mut k);
        let h = ComputeHandles::new(exec.clone(), Arc::new(k));
        (exec, h)
    }

    /// HA1: a node with a height and a water depth, counting its evaluations.
    mod lake {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use terrane_core::ctx::EvalCtx;
        use terrane_core::data::PortKind;
        use terrane_core::error::NodeError;
        use terrane_core::field::{Field, FieldKind};
        use terrane_core::node::Node;
        use terrane_core::params::ParamSpec;
        use terrane_core::spec::{NodeSpec, OutputSpec};

        pub static RUNS: AtomicUsize = AtomicUsize::new(0);
        /// Held by every test that runs a Lake, so `RUNS` counts one test's runs.
        pub static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
        static P: &[ParamSpec] = &[ParamSpec::float("v", "Value", -1e6, 1e6, 0.0)];
        pub static SPEC: NodeSpec = NodeSpec {
            params: P,
            outputs: &[
                OutputSpec::new("height", "Height", PortKind::Height),
                OutputSpec::new("water_depth", "Water depth", PortKind::Height),
                OutputSpec::new("lakes", "Lakes", PortKind::Mask),
                OutputSpec::new("water_type", "Water type", PortKind::Scalar),
            ],
            ..NodeSpec::new("t.lake", "Lake", "t")
        };
        pub struct Lake;
        impl Node for Lake {
            fn spec(&self) -> &'static NodeSpec {
                &SPEC
            }
            fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
                RUNS.fetch_add(1, Ordering::SeqCst);
                let v = ctx.p().float32("v")?;
                let r = ctx.region();
                ctx.set("height", Field::filled(FieldKind::Height, r, v));
                ctx.set("water_depth", Field::filled(FieldKind::Height, r, 2.0));
                ctx.set("lakes", Field::filled(FieldKind::Mask, r, 1.0));
                ctx.set("water_type", Field::filled(FieldKind::Scalar, r, 2.0));
                Ok(())
            }
        }
    }

    /// An Output-like node: tagged `output`, its height and colour inputs passed through, the
    /// height as its primary pair (as `basic.output`).
    mod sink {
        use terrane_core::ctx::EvalCtx;
        use terrane_core::data::PortKind;
        use terrane_core::error::NodeError;
        use terrane_core::field::{Field, FieldKind};
        use terrane_core::node::Node;
        use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

        pub static SPEC: NodeSpec = NodeSpec {
            tags: &["output"],
            inputs: &[
                InputSpec::new("height", "Height", PortKind::Height).optional(),
                InputSpec::new("color", "Color", PortKind::Color).optional(),
            ],
            outputs: &[
                OutputSpec::new("height", "Height", PortKind::Height),
                OutputSpec::new("color", "Color", PortKind::Color),
            ],
            primary: Some(("height", "height")),
            ..NodeSpec::new("t.output", "Output", "t")
        };
        pub struct Sink;
        impl Node for Sink {
            fn spec(&self) -> &'static NodeSpec {
                &SPEC
            }
            fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
                let r = ctx.region();
                for (id, kind) in [("height", FieldKind::Height), ("color", FieldKind::Color)] {
                    let f = ctx
                        .field(id)
                        .cloned()
                        .unwrap_or_else(|| Field::new(kind, r));
                    ctx.set(id, f);
                }
                Ok(())
            }
        }
    }

    /// Dune Field and Canyon opened flat ("Height 0 to 1 m"): the preview showed the height of
    /// their colour Output, the last sink, whose Height input has no wire.
    #[test]
    fn a_document_opens_on_the_output_that_passes_a_height() {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        r.add(sink::Sink);
        let (mut d, noise) = noise_doc();
        let add = |d: &mut Document| {
            let id = NodeId(d.project.graph.next_id);
            d.project.graph.next_id += 1;
            d.project.graph.nodes.insert(id, NodeDoc::new("t.output"));
            id
        };
        let height_out = add(&mut d);
        d.project.graph.edges.push(Edge {
            from: PortRef::new(noise, "height"),
            to: PortRef::new(height_out, "height"),
            slot: 0,
        });
        let colour_out = add(&mut d);
        let g = &d.project.graph;
        assert_eq!(
            g.topo_order().ok().and_then(|o| o.last().copied()),
            Some(colour_out)
        );
        assert_eq!(
            default_target(g, &r),
            Some(PortRef::new(height_out, "height")),
            "the colour Output is the last sink but passes no height"
        );
        d.project.graph.edges.clear();
        assert_eq!(
            default_target(&d.project.graph, &r),
            Some(PortRef::new(colour_out, "height")),
            "with no Output wired, the last one is still the target"
        );
    }

    fn lake_bridge() -> (EngineBridge, Document, NodeId, NodeId) {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        r.add(lake::Lake);
        let mut b = EngineBridge::new(Arc::new(r));
        b.set_overrides(ThreadOverrides::default());
        b.set_cores(4);
        let preview = PreviewPrefs {
            res_cap: 512,
            sim_res: Some(64),
        };
        b.set_prefs(&PerfPrefs::default(), &preview);
        let mut d = Document::new("t");
        let lake = NodeId(d.project.graph.next_id);
        d.project.graph.next_id += 1;
        d.project.graph.nodes.insert(lake, NodeDoc::new("t.lake"));
        let dry = NodeId(d.project.graph.next_id);
        d.project.graph.next_id += 1;
        d.project
            .graph
            .nodes
            .insert(dry, NodeDoc::new("trial.noise"));
        (b, d, lake, dry)
    }

    #[test]
    fn water_outputs_follow_the_viewed_port() {
        let (b, d, lake, dry) = lake_bridge();
        let (g, reg) = (&d.project.graph, b.registry());
        let w = |n, p| water_outputs(g, reg, &PortRef::new(n, p));
        assert_eq!(w(lake, "height"), vec![WATER_DEPTH_PORT.to_string()]);
        // the water depth itself, a mask and a node without water: nothing more
        assert!(w(lake, WATER_DEPTH_PORT).is_empty());
        assert!(w(lake, "lakes").is_empty());
        assert!(w(dry, "height").is_empty());
        assert!(w(NodeId(999), "height").is_empty());
        let f = Arc::new(terrane_core::field::Field::new(
            terrane_core::field::FieldKind::Height,
            terrane_core::region::Region::on_grid(1.0, 0, 0, 2, 2),
        ));
        let of = |n, p: &str| water_type_of(g, reg, &PortRef::new(n, p));
        assert_eq!(
            of(lake, WATER_DEPTH_PORT),
            Some(PortRef::new(lake, WATER_TYPE_PORT))
        );
        assert_eq!(of(lake, "lakes"), None);
        assert_eq!(of(dry, WATER_DEPTH_PORT), None);
        assert!(holds_water(WATER_DEPTH_PORT, &Data::Field(f.clone())));
        assert!(!holds_water("height", &Data::Field(f)));
    }

    #[test]
    fn water_comes_with_the_height_from_one_evaluation_per_rung() {
        use std::sync::atomic::Ordering;
        use terrane_core::params::ParamValue;
        let _serial = lake::SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (mut b, mut d, lake, dry) = lake_bridge();
        let height = Some(PortRef::new(lake, "height"));
        let set_v = |d: &mut Document, v: f64| {
            if let Some(n) = d.project.graph.nodes.get_mut(&lake) {
                n.params.set("v", ParamValue::Float(v));
            }
        };
        // Water off: no further output, two rungs (256, 512), two evaluations
        lake::RUNS.store(0, Ordering::SeqCst);
        b.request_preview(&d, height.clone(), false);
        assert!(b.wait_idle(WAIT));
        let l = b.latest().expect("a rung");
        assert_eq!(l.res, 512);
        assert!(l.also.is_empty());
        assert_eq!(b.water_source(), None);
        assert_eq!(b.water_note(&d), None);
        assert_eq!(lake::RUNS.load(Ordering::SeqCst), 2);
        // Water on: the viewed node has water, so the preview is asked for again
        assert!(b.set_water_wanted(true, &d));
        assert!(!b.set_water_wanted(true, &d), "no change, no request");
        set_v(&mut d, 1.0); // a new result: nothing cached
        lake::RUNS.store(0, Ordering::SeqCst);
        b.request_preview(&d, height.clone(), false);
        assert!(b.wait_idle(WAIT));
        let l = b.latest().expect("a rung");
        assert_eq!(l.target.port, "height");
        assert_eq!(l.also.len(), 2);
        assert_eq!(l.also[0].0, WATER_DEPTH_PORT);
        assert_eq!(l.also[1].0, WATER_TYPE_PORT);
        assert!(matches!(&l.also[0].1, Data::Field(f) if f.get(0, 0, 0) == Some(2.0)));
        assert_eq!(
            lake::RUNS.load(Ordering::SeqCst),
            2,
            "one evaluation per rung for both outputs"
        );
        assert_eq!(b.water_source(), Some(lake));
        assert_eq!(b.water_note(&d).as_deref(), Some("Water from Lake"));
        // a node without water: no water and no error
        b.request_preview(&d, Some(PortRef::new(dry, "height")), false);
        assert!(b.wait_idle(WAIT));
        let l = b.latest().expect("a rung");
        assert!(l.also.is_empty());
        assert_eq!(b.water_source(), None);
        assert!(b.issues().is_empty(), "{:?}", b.issues());
        // switched on while a dry node is viewed: nothing to ask again
        assert!(!b.set_water_wanted(false, &d));
        assert!(!b.set_water_wanted(true, &d));
        // Water off again: no further output (and no new request needed)
        assert!(!b.set_water_wanted(false, &d));
        assert!(!b.water_wanted());
        set_v(&mut d, 2.0);
        b.request_preview(&d, height, false);
        assert!(b.wait_idle(WAIT));
        assert!(b.latest().expect("a rung").also.is_empty());
    }

    /// M4 viewport layers: a height source and a colour made from it, each counting its runs.
    mod paint {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use terrane_core::ctx::EvalCtx;
        use terrane_core::data::PortKind;
        use terrane_core::error::NodeError;
        use terrane_core::field::{Field, FieldKind};
        use terrane_core::node::Node;
        use terrane_core::params::{ParamSpec, Params};
        use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};

        pub static SOURCE_RUNS: AtomicUsize = AtomicUsize::new(0);
        pub static COLOUR_RUNS: AtomicUsize = AtomicUsize::new(0);
        /// Held by every test that runs these nodes, so the counts are one test's runs.
        pub static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
        static P: &[ParamSpec] = &[ParamSpec::float("v", "Value", -1e6, 1e6, 0.0)];
        pub static SOURCE: NodeSpec = NodeSpec {
            params: P,
            outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
            ..NodeSpec::new("t.source", "Source", "t")
        };
        pub static COLORIZE: NodeSpec = NodeSpec {
            inputs: &[InputSpec::new("value", "Value", PortKind::Scalar)],
            outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
            ..NodeSpec::new("t.colorize", "Colorize", "t")
        };
        pub static HALO_COLORIZE: NodeSpec = NodeSpec {
            inputs: &[InputSpec::new("value", "Value", PortKind::Scalar)],
            outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
            locality: Locality::Halo,
            ..NodeSpec::new("t.halo_colorize", "Halo colorize", "t")
        };
        /// A constant height `v`.
        pub struct Source;
        impl Node for Source {
            fn spec(&self) -> &'static NodeSpec {
                &SOURCE
            }
            fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
                SOURCE_RUNS.fetch_add(1, Ordering::SeqCst);
                let v = ctx.p().float32("v")?;
                ctx.set("height", Field::filled(FieldKind::Height, ctx.region(), v));
                Ok(())
            }
        }
        /// The value for which [`Colorize`] fails with the region in its message, so the message
        /// differs from rung to rung.
        pub const FAIL_WITH_REGION: f32 = -2.0;
        /// The value for which [`Colorize`] fails in the first preview rung only.
        pub const FAIL_FIRST_RUNG: f32 = -3.0;
        /// A grey whose every channel is the value at the first cell; fails on a negative value.
        pub struct Colorize;
        impl Node for Colorize {
            fn spec(&self) -> &'static NodeSpec {
                &COLORIZE
            }
            fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
                COLOUR_RUNS.fetch_add(1, Ordering::SeqCst);
                let v = ctx
                    .field("value")
                    .and_then(|f| f.get(0, 0, 0))
                    .ok_or_else(|| NodeError::MissingInput("value".into()))?;
                let r = ctx.region();
                if v == FAIL_WITH_REGION {
                    let msg = format!("crop: {r:?} is not inside {r:?}");
                    return Err(NodeError::Contract(msg));
                }
                if v < 0.0 && (v != FAIL_FIRST_RUNG || r.w <= 256) {
                    return Err(NodeError::Failed("negative on purpose".into()));
                }
                ctx.set("color", Field::filled(FieldKind::Color, ctx.region(), v));
                Ok(())
            }
        }
        /// [`Colorize`] that reads its value with a margin of 4 px (as Palette Map does for its
        /// slope), so its input region is larger than the request.
        pub struct HaloColorize;
        impl Node for HaloColorize {
            fn spec(&self) -> &'static NodeSpec {
                &HALO_COLORIZE
            }
            fn halo_m(&self, _p: &Params, px: f64, _input: &str) -> f64 {
                4.0 * px
            }
            fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
                Colorize.eval(ctx)
            }
        }
    }

    /// Source -> Output (height); Source -> Colorize -> Output (colour).
    struct Painted {
        bridge: EngineBridge,
        doc: Document,
        source: NodeId,
        colorize: NodeId,
        height_out: NodeId,
        colour_out: NodeId,
        _serial: std::sync::MutexGuard<'static, ()>,
    }

    fn painted() -> Painted {
        let serial = paint::SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut r = Registry::new();
        r.add(paint::Source);
        r.add(paint::Colorize);
        r.add(paint::HaloColorize);
        r.add(sink::Sink);
        let mut b = EngineBridge::new(Arc::new(r));
        b.set_overrides(ThreadOverrides::default());
        b.set_cores(4);
        let preview = PreviewPrefs {
            res_cap: 512,
            sim_res: Some(64),
        };
        b.set_prefs(&PerfPrefs::default(), &preview);
        let mut doc = Document::new("t");
        let g = &mut doc.project.graph;
        let source = g.add_node(NodeDoc::new("t.source"));
        let colorize = g.add_node(NodeDoc::new("t.colorize"));
        let height_out = g.add_node(NodeDoc::new("t.output"));
        let colour_out = g.add_node(NodeDoc::new("t.output"));
        let mut wire = |from: NodeId, fp: &str, to: NodeId, tp: &str| {
            g.edges.push(Edge {
                from: PortRef::new(from, fp),
                to: PortRef::new(to, tp),
                slot: 0,
            });
        };
        wire(source, "height", colorize, "value");
        wire(source, "height", height_out, "height");
        wire(colorize, "color", colour_out, "color");
        Painted {
            bridge: b,
            doc,
            source,
            colorize,
            height_out,
            colour_out,
            _serial: serial,
        }
    }

    impl Painted {
        fn set_v(&mut self, v: f64) {
            if let Some(n) = self.doc.project.graph.nodes.get_mut(&self.source) {
                n.params
                    .set("v", terrane_core::params::ParamValue::Float(v));
            }
        }

        /// Preview `viewed` (the default target for `None`) and wait for the last rung.
        fn preview(&mut self, viewed: Option<PortRef>) -> PreviewResult {
            self.bridge.request_preview(&self.doc, viewed, false);
            assert!(self.bridge.wait_idle(WAIT));
            self.bridge.latest().cloned().expect("a rung")
        }
    }

    fn first_value(d: &Data) -> Option<f32> {
        d.as_field().and_then(|f| f.get(0, 0, 0))
    }

    #[test]
    fn color_comes_with_the_height_from_one_evaluation_per_rung() {
        use std::sync::atomic::Ordering;
        let mut p = painted();
        let height = PortRef::new(p.height_out, "height");
        let colour = PortRef::new(p.colour_out, "color");
        // Color off: the height alone, as before
        let l = p.preview(None);
        assert_eq!(l.target, height);
        assert!(l.companions.is_empty() && l.pair.is_none() && l.color().is_none());
        // Color on: asked for again once
        assert!(p.bridge.set_color_wanted(true, &p.doc));
        assert!(
            !p.bridge.set_color_wanted(true, &p.doc),
            "no change, no request"
        );
        p.set_v(3.0); // a new result: nothing cached
        paint::SOURCE_RUNS.store(0, Ordering::SeqCst);
        paint::COLOUR_RUNS.store(0, Ordering::SeqCst);
        let l = p.preview(None);
        assert_eq!((l.res, &l.target, &l.viewed), (512, &height, &height));
        assert_eq!(
            l.pair.as_ref().and_then(|p| p.color.clone()),
            Some(colour.clone())
        );
        assert_eq!(l.color().and_then(first_value), Some(3.0));
        assert_eq!(first_value(&l.data), Some(3.0));
        assert_eq!(
            (
                paint::SOURCE_RUNS.load(Ordering::SeqCst),
                paint::COLOUR_RUNS.load(Ordering::SeqCst)
            ),
            (2, 2),
            "two rungs (256, 512), each node once per rung"
        );
        assert_eq!(p.bridge.node_status(p.colorize).map(|s| s.runs), Some(2));
        // Viewing the colour node drapes it on the height Output of its shape
        let colorize = PortRef::new(p.colorize, "color");
        let l = p.preview(Some(colorize.clone()));
        assert_eq!((&l.target, &l.viewed), (&height, &colorize));
        assert_eq!(l.color().and_then(first_value), Some(3.0));
        // ... and so does the colour Output, viewed by its unwired height
        let l = p.preview(Some(PortRef::new(p.colour_out, "height")));
        assert_eq!(l.target, height);
        assert!(l.color().is_some());
        // Color off again: asked for again, the viewed colour shows flat
        assert!(p.bridge.set_color_wanted(false, &p.doc));
        let l = p.preview(Some(colorize.clone()));
        assert_eq!(l.target, colorize);
        assert!(l.companions.is_empty() && l.color().is_none());
        assert!(!p.bridge.set_color_wanted(false, &p.doc));
    }

    /// A colour node with a halo (Palette Map) reads the height with a margin: the height
    /// chain still runs once per rung (the core reads it mirrored out to the margin).
    #[test]
    fn a_colour_with_a_halo_shares_the_height_chain() {
        use std::sync::atomic::Ordering;
        let mut p = painted();
        if let Some(n) = p.doc.project.graph.nodes.get_mut(&p.colorize) {
            n.type_id = "t.halo_colorize".into();
        }
        p.bridge.set_color_wanted(true, &p.doc);
        p.set_v(2.0);
        paint::SOURCE_RUNS.store(0, Ordering::SeqCst);
        paint::COLOUR_RUNS.store(0, Ordering::SeqCst);
        let l = p.preview(None);
        assert_eq!(l.color().and_then(first_value), Some(2.0));
        assert_eq!(
            (
                paint::SOURCE_RUNS.load(Ordering::SeqCst),
                paint::COLOUR_RUNS.load(Ordering::SeqCst)
            ),
            (2, 2),
            "two rungs (256, 512), each node once per rung"
        );
    }

    #[test]
    fn no_companion_of_an_older_request_arrives() {
        let mut p = painted();
        p.bridge.set_color_wanted(true, &p.doc);
        p.set_v(5.0);
        p.bridge.request_preview(&p.doc, None, false);
        p.set_v(6.0);
        let l = p.preview(None);
        assert_eq!(first_value(&l.data), Some(6.0));
        assert_eq!(l.color().and_then(first_value), Some(6.0));
    }

    #[test]
    fn a_height_without_colour_and_a_failed_colour_still_show_the_height() {
        let mut p = painted();
        p.bridge.set_color_wanted(true, &p.doc);
        let height = PortRef::new(p.height_out, "height");
        // The colour chain fails: the height still arrives, without a colour
        p.set_v(-1.0);
        let l = p.preview(None);
        assert_eq!(l.target, height);
        assert_eq!(first_value(&l.data), Some(-1.0));
        assert!(l.color().is_none());
        assert!(matches!(
            p.bridge.node_status(p.colorize).map(|s| &s.state),
            Some(NodeState::Error(_))
        ));
        // Nothing made from the height is a colour: no colour belongs to it
        p.doc
            .project
            .graph
            .edges
            .retain(|e| e.to.node != p.colorize);
        let l = p.preview(None);
        assert_eq!(l.target, height);
        assert!(l.color().is_none());
        assert!(l.pair.as_ref().is_some_and(|pair| pair.color.is_none()));
    }

    /// A tool of the viewport gets the output of another node with the preview.
    #[test]
    fn a_wanted_output_comes_with_the_preview() {
        let mut p = painted();
        let height = PortRef::new(p.height_out, "height");
        let color = PortRef::new(p.colorize, "color");
        assert!(p.preview(Some(height.clone())).output(&color).is_none());
        assert!(p.bridge.set_output_wanted(Some(color.clone())));
        assert!(!p.bridge.set_output_wanted(Some(color.clone())), "the same");
        let l = p.preview(Some(height.clone()));
        assert_eq!(l.target, height);
        assert!(l.output(&color).is_some() && l.output(&height).is_some());
        assert!(l.color().is_none(), "the Color layer is off");
        // also next to the pair of the Color layer, and only once
        p.bridge.set_color_wanted(true, &p.doc);
        let l = p.preview(Some(height.clone()));
        let count = l.companions.iter().filter(|(c, _)| *c == color).count();
        assert!(count == 1 && l.output(&color).is_some());
        p.bridge.set_color_wanted(false, &p.doc);
        // a node that is gone, or no tool: nothing more is asked for
        p.bridge
            .set_output_wanted(Some(PortRef::new(NodeId(999), "color")));
        assert!(p.preview(Some(height.clone())).companions.is_empty());
        assert!(!p.bridge.set_output_wanted(None));
        assert!(p.preview(Some(height)).companions.is_empty());
    }

    #[test]
    fn color_from_chooses_among_several_colour_outputs() {
        let mut p = painted();
        let g = &mut p.doc.project.graph;
        let second = g.add_node(NodeDoc::new("t.output"));
        g.edges.push(Edge {
            from: PortRef::new(p.colorize, "color"),
            to: PortRef::new(second, "color"),
            slot: 0,
        });
        p.bridge.set_color_wanted(true, &p.doc);
        let l = p.preview(None);
        let pair = l.pair.clone().expect("a pair");
        assert_eq!(pair.color, Some(PortRef::new(p.colour_out, "color")));
        assert_eq!(pair.color_choices.len(), 2);
        assert!(p.bridge.set_color_from(Some(second), &p.doc));
        assert!(!p.bridge.set_color_from(Some(second), &p.doc));
        let l = p.preview(None);
        assert_eq!(
            l.pair.as_ref().and_then(|p| p.color.clone()),
            Some(PortRef::new(second, "color"))
        );
        assert!(l.color().is_some());
        assert_eq!(p.bridge.color_from(), Some(second));
    }

    /// The Water layer is independent of the Color layer: with Color on or off, the water of
    /// a height Output comes from the node behind it, with no extra run.
    #[test]
    fn the_water_comes_from_the_node_behind_the_output_with_color_on_or_off() {
        let _serial = lake::SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for color in [true, false] {
            let mut r = Registry::new();
            r.add(lake::Lake);
            r.add(sink::Sink);
            let mut b = EngineBridge::new(Arc::new(r));
            b.set_cores(4);
            let preview = PreviewPrefs {
                res_cap: 256,
                sim_res: Some(64),
            };
            b.set_prefs(&PerfPrefs::default(), &preview);
            let mut d = Document::new("t");
            let g = &mut d.project.graph;
            let lake = g.add_node(NodeDoc::new("t.lake"));
            let out = g.add_node(NodeDoc::new("t.output"));
            g.edges.push(Edge {
                from: PortRef::new(lake, "height"),
                to: PortRef::new(out, "height"),
                slot: 0,
            });
            b.set_color_wanted(color, &d);
            b.set_water_wanted(true, &d);
            if let Some(n) = d.project.graph.nodes.get_mut(&lake) {
                n.params
                    .set("v", terrane_core::params::ParamValue::Float(7.0));
            }
            b.request_preview(&d, None, false);
            assert!(b.wait_idle(WAIT));
            let l = b.latest().expect("a rung");
            assert_eq!(l.target, PortRef::new(out, "height"), "color {color}");
            assert!(
                l.also.iter().any(|(p, d)| holds_water(p, d)),
                "color {color}"
            );
            assert!(
                l.also.iter().any(|(p, _)| p == WATER_TYPE_PORT),
                "the type comes with the depth, color {color}"
            );
            assert!(l.companions.is_empty(), "color {color}");
            assert_eq!(b.water_source(), Some(lake), "color {color}");
            let runs = b.node_status(lake).map(|s| s.runs);
            assert_eq!(runs, Some(1), "one rung, no extra run for the water");
        }
    }

    /// Source -> Colorize in `painted()`: the colour fails while the source gives -1.
    fn failing() -> Painted {
        let mut p = painted();
        set_source(&mut p, -1.0);
        p
    }

    fn set_source(p: &mut Painted, v: f64) {
        if let Some(n) = p.doc.project.graph.nodes.get_mut(&p.source) {
            n.params
                .set("v", terrane_core::params::ParamValue::Float(v));
        }
    }

    fn view(p: &mut Painted, node: NodeId, port: &str) {
        let target = Some(PortRef::new(node, port));
        p.bridge.request_preview(&p.doc, target, false);
    }

    fn state(b: &EngineBridge, n: NodeId) -> NodeState {
        b.node_status(n)
            .map(|s| s.state.clone())
            .unwrap_or_default()
    }

    fn failure(b: &EngineBridge, n: NodeId) -> Option<FailureInfo> {
        b.node_status(n)?.failure.clone()
    }

    #[test]
    fn a_failure_goes_when_there_is_nothing_to_show() {
        let mut p = failing();
        let out = p.colour_out;
        view(&mut p, out, "color");
        assert!(p.bridge.wait_idle(WAIT));
        assert!(failure(&p.bridge, p.colorize).is_some());
        let mut empty = p.doc.clone();
        empty.project.graph = GraphDoc::new();
        assert_eq!(p.bridge.request_preview(&empty, None, false), None);
        assert_eq!(p.bridge.node_status(p.colorize), None);
    }

    #[test]
    fn a_failure_is_kept_while_true_and_gone_after_the_repair() {
        let mut p = failing();
        let (colorize, out) = (p.colorize, p.colour_out);
        view(&mut p, out, "color");
        assert!(p.bridge.wait_idle(WAIT));
        let f = failure(&p.bridge, colorize).expect("the node failed");
        assert_eq!(f.error, NodeError::Failed("negative on purpose".into()));
        assert_eq!((f.res, f.tile), (256, None));
        assert_eq!(state(&p.bridge, out), NodeState::Blocked(colorize));
        assert_eq!(failure(&p.bridge, out), None);
        // one entry, for the node that failed
        let issues = p.bridge.issues();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!(issues[0].node, Some(colorize));
        assert_eq!(issues[0].cause, Some(f.error.clone()));
        // the same node again: the failure stays while it computes, then its time is new
        view(&mut p, out, "color");
        assert_eq!(state(&p.bridge, colorize), NodeState::Computing);
        assert_eq!(failure(&p.bridge, colorize), Some(f.clone()));
        assert!(p.bridge.wait_idle(WAIT));
        let again = failure(&p.bridge, colorize).expect("it fails again");
        assert!(again.since > f.since);
        // a repair before it: gone at once, and the node has a result
        set_source(&mut p, 1.0);
        view(&mut p, out, "color");
        assert_eq!(failure(&p.bridge, colorize), None);
        assert!(p.bridge.wait_idle(WAIT));
        assert_eq!(state(&p.bridge, colorize), NodeState::Done);
        assert_eq!(state(&p.bridge, out), NodeState::Done);
        assert!(p.bridge.issues().is_empty(), "{:?}", p.bridge.issues());
    }

    #[test]
    fn a_node_blocked_by_a_repaired_node_is_not_blocked_any_more() {
        let mut p = failing();
        let (colorize, out) = (p.colorize, p.colour_out);
        view(&mut p, out, "color");
        assert!(p.bridge.wait_idle(WAIT));
        set_source(&mut p, 1.0);
        // only the repaired node is viewed, not the one behind it
        view(&mut p, colorize, "color");
        assert!(p.bridge.wait_idle(WAIT));
        assert_eq!(state(&p.bridge, out), NodeState::Stale);
        // a failed node that changes outside the viewed part is stale, not failed
        set_source(&mut p, -1.0);
        view(&mut p, colorize, "color");
        assert!(p.bridge.wait_idle(WAIT));
        assert!(matches!(state(&p.bridge, colorize), NodeState::Error(_)));
        p.doc.project.graph.edges.clear();
        let height_out = p.height_out;
        view(&mut p, height_out, "height");
        assert!(p.bridge.wait_idle(WAIT));
        assert_eq!(state(&p.bridge, colorize), NodeState::Stale);
        assert_eq!(failure(&p.bridge, colorize), None);
    }

    #[test]
    fn a_node_that_lost_its_failed_input_is_not_blocked_any_more() {
        let blocked = || {
            let mut p = failing();
            let out = p.colour_out;
            view(&mut p, out, "color");
            assert!(p.bridge.wait_idle(WAIT));
            assert_eq!(state(&p.bridge, out), NodeState::Blocked(p.colorize));
            p
        };
        let view_other = |p: &mut Painted| {
            let height_out = p.height_out;
            view(p, height_out, "height");
            assert!(p.bridge.wait_idle(WAIT));
            // the first node did not change: it still failed
            assert!(matches!(state(&p.bridge, p.colorize), NodeState::Error(_)));
        };
        let text = |p: &Painted| {
            let g = &p.doc.project.graph;
            failure::explain(g, &p.bridge.registry, p.bridge.statuses(), p.colour_out)
        };
        // nothing changed: another view keeps the reason
        let mut p = blocked();
        view_other(&mut p);
        assert_eq!(
            state(&p.bridge, p.colour_out),
            NodeState::Blocked(p.colorize)
        );
        assert!(text(&p).is_some());
        // the wire is deleted
        let out = p.colour_out;
        p.doc.project.graph.edges.retain(|e| e.to.node != out);
        view_other(&mut p);
        assert_eq!(state(&p.bridge, out), NodeState::Stale);
        assert_eq!(text(&p), None);
        drop(p);
        // the wire comes from another node
        let mut p = blocked();
        let (source, out) = (p.source, p.colour_out);
        for e in &mut p.doc.project.graph.edges {
            if e.to.node == out {
                *e = Edge {
                    from: PortRef::new(source, "height"),
                    to: PortRef::new(out, "height"),
                    slot: 0,
                };
            }
        }
        view_other(&mut p);
        assert_eq!(state(&p.bridge, out), NodeState::Stale);
        assert_eq!(text(&p), None);
    }

    /// The colour fails next to a height that has a result, so the preview goes on to 512 px.
    fn preview_with_failed_colour(v: f32) -> Painted {
        let mut p = painted();
        p.bridge.set_color_wanted(true, &p.doc);
        p.set_v(f64::from(v));
        assert_eq!(p.preview(None).res, 512);
        p
    }

    #[test]
    fn a_node_that_fails_in_two_rungs_gives_one_issue() {
        let p = preview_with_failed_colour(paint::FAIL_WITH_REGION);
        assert_eq!(p.bridge.node_status(p.colorize).map(|s| s.errors), Some(2));
        let issues = p.bridge.issues();
        assert_eq!(issues.len(), 1, "{issues:?}");
        // the entry and the inspector tell of the same rung
        let f = failure(&p.bridge, p.colorize).expect("the node failed");
        assert_eq!(f.res, 512);
        assert_eq!(issues[0].node, Some(p.colorize));
        assert_eq!(issues[0].cause, Some(f.error));
    }

    #[test]
    fn a_node_with_a_result_in_a_later_rung_gives_no_issue() {
        let p = preview_with_failed_colour(paint::FAIL_FIRST_RUNG);
        assert_eq!(p.bridge.node_status(p.colorize).map(|s| s.errors), Some(1));
        assert_eq!(state(&p.bridge, p.colorize), NodeState::Done);
        assert!(p.bridge.issues().is_empty(), "{:?}", p.bridge.issues());
    }

    #[test]
    fn a_missing_input_gives_one_issue() {
        let mut p = painted();
        p.doc.project.graph.edges.clear();
        let colorize = p.colorize;
        view(&mut p, colorize, "color");
        assert!(p.bridge.wait_idle(WAIT));
        let issues = p.bridge.issues();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!(issues[0].status, Status::Error);
        assert_eq!(
            issues[0].cause,
            Some(NodeError::MissingInput("value".into()))
        );
        // not viewed: the graph check still warns, with the same cause
        let source = p.source;
        view(&mut p, source, "height");
        assert!(p.bridge.wait_idle(WAIT));
        let issues = p.bridge.issues();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!(issues[0].status, Status::Warning);
        assert_eq!(
            issues[0].cause,
            Some(NodeError::MissingInput("value".into()))
        );
    }

    #[test]
    fn a_request_error_leaves_no_node_computing() {
        let mut p = painted();
        let (source, colorize, out) = (p.source, p.colorize, p.colour_out);
        let computing = |b: &EngineBridge| {
            b.statuses()
                .values()
                .any(|s| s.state == NodeState::Computing)
        };
        // an error that names a node the report does not have: it goes to the node
        view(&mut p, out, "color");
        assert!(computing(&p.bridge));
        p.bridge.handle(PreviewEvent::Failed {
            generation: 1,
            res: 8192,
            error: EvalError::Node {
                node: colorize,
                error: NodeError::OutOfBudget { bytes: 1 << 33 },
            },
            report: EvalReport::default(),
        });
        assert!(p.bridge.is_idle() && !computing(&p.bridge));
        assert!(p.bridge.take_toasts().is_empty());
        assert_eq!(failure(&p.bridge, colorize).map(|f| f.res), Some(8192));
        assert_eq!(p.bridge.issues().len(), 1);
        assert_eq!(state(&p.bridge, source), NodeState::Idle);
        // an error of the whole request: a toast in plain words
        for (error, reason) in [
            (EvalError::Cycle, "the graph has a loop"),
            (
                EvalError::NoOutput {
                    node: colorize,
                    port: "x".into(),
                },
                "Colorize has no result",
            ),
            (EvalError::Threads("no thread".into()), "no thread"),
        ] {
            view(&mut p, out, "color");
            p.bridge.handle(PreviewEvent::Failed {
                generation: 1,
                res: 256,
                error,
                report: EvalReport::default(),
            });
            assert!(p.bridge.is_idle() && !computing(&p.bridge));
            assert_eq!(
                p.bridge.take_toasts(),
                vec![(
                    Status::Warning,
                    format!("The preview could not run: {reason}.")
                )]
            );
        }
        // a cancelled request is no failure
        view(&mut p, out, "color");
        p.bridge.handle(PreviewEvent::Failed {
            generation: 1,
            res: 256,
            error: EvalError::Cancelled,
            report: EvalReport::default(),
        });
        assert!(p.bridge.take_toasts().is_empty() && !computing(&p.bridge));
    }

    #[test]
    fn a_failed_tile_says_where_it_starts() {
        let mut p = painted();
        let source = p.source;
        view(&mut p, source, "height");
        assert!(p.bridge.wait_idle(WAIT));
        let whole = p.bridge.request_world.grid_region(8192);
        let [x0, y0] = whole.world_px();
        let tile = |x: i64, y: i64, w: u32| Region::on_grid(whole.px, x0 + x, y0 + y, w, 1024);
        assert_eq!(
            p.bridge.tile_start(&tile(2048, 1024, 1024), 8192),
            Some([2048, 1024])
        );
        // a margin past the terrain, the whole terrain, a direct rung
        assert_eq!(p.bridge.tile_start(&tile(-8, -8, 1040), 8192), Some([0, 0]));
        assert_eq!(p.bridge.tile_start(&whole, 8192), None);
        assert_eq!(p.bridge.tile_start(&tile(0, 0, 1024), 4096), None);
    }

    #[test]
    fn words_labels_and_targets() {
        assert_eq!(NodeState::Done.word(), "done");
        assert_eq!(Backend::Gpu.label(), "GPU");
        let reg = registry();
        let (mut d, n) = noise_doc();
        assert_eq!(
            default_target(&d.project.graph, &reg),
            Some(PortRef::new(n, "height"))
        );
        assert_eq!(output_of(&d.project.graph, &reg, n), Some("height"));
        let b = d.project.graph.next_id;
        d.project.graph.next_id += 1;
        d.project
            .graph
            .nodes
            .insert(NodeId(b), NodeDoc::new("trial.blur"));
        d.project.graph.edges.push(Edge {
            from: PortRef::new(n, "height"),
            to: PortRef::new(NodeId(b), "height"),
            slot: 0,
        });
        assert_eq!(
            default_target(&d.project.graph, &reg),
            Some(PortRef::new(NodeId(b), "height")),
            "the sink is the target"
        );
        assert_eq!(default_target(&GraphDoc::default(), &reg), None);
        // a later sink that is not a height field (a path) does not win over a height sink
        let p = d.project.graph.next_id;
        d.project.graph.next_id += 1;
        d.project
            .graph
            .nodes
            .insert(NodeId(p), NodeDoc::new("trial.path"));
        assert_eq!(
            default_target(&d.project.graph, &reg),
            Some(PortRef::new(NodeId(b), "height")),
            "a height sink is preferred to a path sink"
        );
        let o = ThreadOverrides::from_process(Some(ThreadSetting::Count(2)));
        assert_eq!(o.cli, Some(ThreadSetting::Count(2)));
    }

    /// M2 verify app: a node's run-time warning (Output: "nothing is connected there") stays
    /// when the same result comes from the cache, and goes when the node changes.
    #[test]
    fn warnings_of_a_cached_result_are_kept() {
        use terrane_core::data::ResourceId;
        use terrane_core::params::ParamValue;
        let mut b = bridge();
        let mut d = Document::new("t");
        let n = NodeId(d.project.graph.next_id);
        d.project.graph.next_id += 1;
        let mut node = NodeDoc::new("trial.param_paint");
        // a paint layer that is not in the store: the fixture warns and paints nothing
        node.params
            .set("value", ParamValue::Paint(Some(ResourceId(4242))));
        d.project.graph.nodes.insert(n, node);
        let target = Some(PortRef::new(n, "mask"));
        let warned = |b: &EngineBridge| {
            b.issues()
                .iter()
                .any(|i| i.node == Some(n) && i.text.contains("is missing"))
        };
        b.request_preview(&d, target.clone(), false);
        assert!(b.wait_idle(WAIT));
        assert_eq!(
            b.node_status(n).map(|s| s.state.clone()),
            Some(NodeState::Done)
        );
        assert!(warned(&b), "the run warns: {:?}", b.issues());
        b.request_preview(&d, target.clone(), false);
        assert!(b.wait_idle(WAIT));
        assert_eq!(
            b.node_status(n).map(|s| s.state.clone()),
            Some(NodeState::Cached)
        );
        assert!(warned(&b), "the cached result keeps it: {:?}", b.issues());
        // a changed node is a new result: the old warning does not carry over
        assert_ne!(node_signature(&d.project.graph, n), {
            let mut e = d.clone();
            if let Some(x) = e.project.graph.nodes.get_mut(&n) {
                x.params.set("value", ParamValue::Paint(None));
            }
            node_signature(&e.project.graph, n)
        });
        let mut moved = d.clone();
        if let Some(x) = moved.project.graph.nodes.get_mut(&n) {
            x.pos = [500.0, 20.0];
        }
        assert_eq!(
            node_signature(&d.project.graph, n),
            node_signature(&moved.project.graph, n),
            "moving a card is not a change"
        );
    }

    /// A notice about the world goes and comes back with the world, also when Undo brings back
    /// a result from the cache.
    #[test]
    fn a_notice_about_the_world_follows_the_world() {
        use terrane_core::params::ParamValue;
        let dir = tempfile::tempdir().expect("tmp");
        let png = dir.path().join("square.png");
        let file = std::fs::File::create(&png).expect("file");
        terrane_core::io::image_out::write_png_gray8(file, 4, 4, &[128; 16]).expect("png");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut b = EngineBridge::new(Arc::new(r));
        let mut d = Document::new("t");
        let mut node = NodeDoc::new("import.import");
        let path = png.display().to_string();
        node.params.set("file", ParamValue::FilePath(path));
        let n = d.project.graph.add_node(node);
        let target = Some(PortRef::new(n, "height"));
        let square = d.project.world.clone();
        let mut wide = square.clone();
        wide.rect.max.y = wide.rect.min.y + wide.rect.size().y / 2.0;
        let mut seen = Vec::new();
        for world in [&square, &wide, &square, &wide] {
            d.project.world = world.clone();
            b.request_preview(&d, target.clone(), false);
            assert!(b.wait_idle(WAIT));
            let issues = b.issues();
            let stretched = issues
                .iter()
                .any(|i| i.text == crate::import::STRETCHED_NOTICE);
            seen.push((b.node_status(n).map(|s| s.state.clone()), stretched));
        }
        let (done, cached) = (Some(NodeState::Done), Some(NodeState::Cached));
        let want = [
            (done.clone(), false),
            (done, true),
            (cached.clone(), false),
            (cached, true),
        ];
        assert_eq!(seen, want);
    }

    #[test]
    fn resource_revisions_follow_the_content() {
        let mut store = ResourceStore::default();
        let id = store
            .insert("strokes", PaintLayer::new().to_resource().expect("layer"))
            .expect("insert");
        let mut rv = ResourceRevisions::default();
        let r1 = rv.table(&store).revision(id);
        assert_eq!(
            rv.table(&store).revision(id),
            r1,
            "same content, same revision"
        );
        let mut l = PaintLayer::new();
        l.push(terrane_core::paint::Stroke::dab(
            terrane_core::paint::PaintOp::Paint,
            [0.0, 0.0],
            10.0,
        ))
        .expect("dab");
        store.set(id, l.to_resource().expect("res")).expect("set");
        let r2 = rv.table(&store).revision(id);
        assert_ne!(r1, r2);
    }

    #[test]
    fn tiles_of_the_current_request_wait_for_the_viewport() {
        use terrane_core::field::{Field, FieldKind};
        use terrane_core::region::Region;
        let mut b = bridge();
        let tile = |generation, done| {
            let region = Region::on_grid(1.0, 0, 0, 4, 4);
            PreviewEvent::Tile {
                generation,
                res: 8192,
                target: PortRef::new(NodeId(1), "height"),
                region,
                data: Data::Field(Arc::new(Field::new(FieldKind::Height, region))),
                done,
                total: 16,
                attempt: 0,
            }
        };
        b.handle(tile(1, 1));
        b.handle(tile(1, 2));
        b.handle(tile(2, 1)); // a newer request drops the older tiles
        let t = b.take_tiles();
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].generation, t[0].done, t[0].total), (2, 1, 16));
        assert!(b.take_tiles().is_empty());
    }

    #[test]
    fn generations_keep_growing_across_sessions() {
        // A new resolution cap starts a new session, whose own count starts at 1 again; the
        // viewport compares (generation, res) to drop older rungs, so the bridge's generations
        // must keep growing (M1 gaps r2: an edit after a lower cap was taken as older than the
        // 8K fill it cancelled, and the viewport stayed busy).
        let mut b = bridge();
        let (d, _) = noise_doc();
        let cap = |b: &mut EngineBridge, res_cap| {
            let p = PreviewPrefs {
                res_cap,
                sim_res: Some(64),
            };
            b.set_prefs(&PerfPrefs::default(), &p);
        };
        cap(&mut b, 512);
        let g1 = b.request_preview(&d, None, false).expect("g1");
        let g2 = b.request_preview(&d, None, false).expect("g2");
        assert!(b.wait_idle(WAIT));
        assert_eq!(b.latest().expect("rung").generation, g2);
        cap(&mut b, 256);
        let g3 = b.request_preview(&d, None, false).expect("g3");
        assert!(g1 < g2 && g2 < g3, "{g1} {g2} {g3}");
        assert!(b.wait_idle(WAIT));
        let r = b.latest().expect("rung");
        assert_eq!((r.generation, r.res), (g3, 256));
        cap(&mut b, 512);
        let g4 = b.request_preview(&d, None, false).expect("g4");
        assert!(g4 > g3);
        assert!(b.wait_idle(WAIT));
        assert_eq!(b.latest().expect("rung").generation, g4);
    }

    #[test]
    fn preview_status_and_thread_rebuild_when_idle() {
        let mut b = bridge();
        let (d, n) = noise_doc();
        assert_eq!(
            b.engine_builds(),
            0,
            "no engine work before the first request"
        );
        assert!(b.request_preview(&d, None, false).is_some());
        assert!(!b.is_idle());
        assert!(b.wait_idle(WAIT));
        assert!(b.is_idle());
        let r = b.latest().expect("result");
        assert_eq!(r.target, PortRef::new(n, "height"));
        assert_eq!(b.last_target(), Some(&PortRef::new(n, "height")));
        assert!(b.preview_ms().is_some());
        assert!(b.cache_bytes() > 0);
        assert_eq!(b.engine_threads(), b.configured_threads());
        let st = b.node_status(n).expect("status");
        assert!(st.time_ms.is_some());
        assert_eq!(b.statuses().len(), 1);
        // a changed thread setting rebuilds at the next request, not before
        let builds = b.engine_builds();
        let perf = PerfPrefs {
            threads: ThreadSetting::Count(2),
            ..PerfPrefs::default()
        };
        let preview = PreviewPrefs {
            res_cap: 64,
            sim_res: Some(64),
        };
        b.set_prefs(&perf, &preview);
        assert_eq!(b.configured_threads(), 2);
        assert_eq!(b.engine_builds(), builds);
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        assert_eq!(b.engine_threads(), 2);
        assert_eq!(b.engine_builds(), builds + 1);
        assert_eq!(b.opts(&d).threads, Some(2));
        // the command line wins over the setting
        b.set_overrides(ThreadOverrides {
            cli: Some(ThreadSetting::Count(1)),
            env: None,
        });
        assert_eq!(b.configured_threads(), 1);
        b.cancel();
        assert!(b.issues().is_empty());
        assert!(b.take_toasts().is_empty());
    }

    /// M1 verify viewport: a request that replaces (cancels) another, and `cancel`, leave no
    /// node of the old request "Computing" (its results are dropped, so it never reports).
    #[test]
    fn a_cancelled_request_leaves_no_node_computing() {
        let mut b = bridge();
        let (mut d, a) = noise_doc();
        let c = NodeId(d.project.graph.next_id);
        d.project.graph.next_id += 1;
        d.project.graph.nodes.insert(c, NodeDoc::new("trial.noise"));
        b.request_preview(&d, Some(PortRef::new(a, "height")), false);
        assert_eq!(
            b.node_status(a).map(|s| s.state.clone()),
            Some(NodeState::Computing)
        );
        b.request_preview(&d, Some(PortRef::new(c, "height")), false);
        assert!(b.wait_idle(WAIT));
        assert_eq!(
            b.node_status(a).map(|s| s.state.clone()),
            Some(NodeState::Stale)
        );
        assert_ne!(
            b.node_status(c).map(|s| s.state.clone()),
            Some(NodeState::Computing)
        );
        b.request_preview(&d, Some(PortRef::new(a, "height")), false);
        b.cancel();
        assert!(
            b.statuses()
                .values()
                .all(|s| s.state != NodeState::Computing),
            "{:?}",
            b.statuses()
        );
    }

    /// M1 verify threads-gpu: the viewport's jobs share the engine's pool. Before the fix the
    /// render bridge asked the bare engine for a pool before the first request, which made a
    /// second `terrane-eval` pool (nice 0) that lived for the whole run next to the engine's.
    #[test]
    fn the_eval_pool_is_the_engines_own_pool() {
        let mut b = bridge();
        let (d, _) = noise_doc();
        let p = b.eval_pool().expect("pool");
        assert_eq!(
            b.engine_builds(),
            1,
            "the first call builds the engine once"
        );
        assert_eq!(p.threads(), b.configured_threads());
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        assert_eq!(b.engine_builds(), 1, "the request keeps that engine");
        let q = b.eval_pool().expect("pool");
        assert!(Arc::ptr_eq(&p, &q));
        assert!(Arc::ptr_eq(
            &q,
            &b.engine().pool_for(b.engine_threads()).expect("pool")
        ));
        // a build child: the 1-thread solo pool of the same engine
        b.set_build_running(true);
        let solo = b.eval_pool().expect("solo");
        assert_eq!(solo.threads(), 1);
        assert!(!Arc::ptr_eq(&solo, &q));
        assert!(Arc::ptr_eq(&solo, &b.eval_pool().expect("solo")));
        b.set_build_running(false);
        // a thread change: the old engine's pool until the next request rebuilds the engine
        let perf = PerfPrefs {
            threads: ThreadSetting::Count(2),
            ..PerfPrefs::default()
        };
        b.set_prefs(
            &perf,
            &PreviewPrefs {
                res_cap: 64,
                sim_res: Some(64),
            },
        );
        assert!(Arc::ptr_eq(&q, &b.eval_pool().expect("pool")));
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        let r = b.eval_pool().expect("pool");
        assert_eq!(r.threads(), 2);
        assert!(Arc::ptr_eq(&r, &b.engine().pool_for(2).expect("pool")));
    }

    /// M1 verify threads-gpu: "GPU in use" follows the compute setting and the session's
    /// switch-off after device losses, not only the adapter's caps.
    #[test]
    fn gpu_in_use_follows_the_setting_and_the_session() {
        let mut b = bridge();
        let (d, _) = noise_doc();
        assert!(!b.gpu_in_use(), "no executor");
        let (_exec, h) = mock();
        b.set_compute(Some(&h));
        assert!(b.gpu_in_use());
        let preview = PreviewPrefs {
            res_cap: 64,
            sim_res: Some(64),
        };
        let cpu = PerfPrefs {
            compute: ComputePolicy::CpuOnly,
            ..PerfPrefs::default()
        };
        b.set_prefs(&cpu, &preview);
        assert!(!b.gpu_in_use(), "CPU only");
        b.set_prefs(&PerfPrefs::default(), &preview);
        assert!(b.gpu_in_use());
        let setup = b.opts(&d).compute.expect("setup");
        setup.session.switch_off_session();
        assert!(!b.gpu_in_use(), "switched off for the session");
    }

    #[test]
    fn the_build_fraction_lives_only_while_a_build_runs() {
        let mut b = bridge();
        b.set_build_fraction(0.5);
        assert_eq!(b.build_fraction(), None, "no build runs");
        b.set_build_running(true);
        assert_eq!(b.build_fraction(), None, "not known yet");
        b.set_build_fraction(0.25);
        assert_eq!(b.build_fraction(), Some(0.25));
        b.set_build_fraction(3.0);
        assert_eq!(b.build_fraction(), Some(1.0));
        b.set_build_running(false);
        assert_eq!(b.build_fraction(), None);
        b.set_build_running(true);
        assert_eq!(
            b.build_fraction(),
            None,
            "a new build starts at nothing known"
        );
    }

    #[test]
    fn a_build_child_shrinks_the_cache_threads_and_gpu_pool() {
        let mut b = bridge();
        let (exec, h) = mock();
        b.set_compute(Some(&h));
        b.set_compute(Some(&h)); // the same handles keep the setup
        let (d, _) = noise_doc();
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        assert!(b.configured_threads() > 1);
        b.set_build_running(true);
        assert!(b.build_running());
        assert_eq!(b.effective_threads(), 1);
        assert_eq!(b.opts(&d).threads, Some(1));
        b.app_work().shrink_cache();
        b.keep_cache_small();
        assert!(b.cache_bytes() <= BUILD_CACHE_BYTES);
        assert_eq!(b.budget().cap(), BUILD_CACHE_BYTES);
        assert_eq!(exec.status().budget_bytes, BUILD_GPU_BYTES);
        b.set_build_running(false);
        assert_eq!(
            exec.status().budget_bytes,
            u64::MAX,
            "the executor has its own limit"
        );
        assert_eq!(b.budget().cap(), u64::MAX);
        assert_eq!(b.effective_threads(), b.configured_threads());
        let perf = PerfPrefs {
            gpu_mem_budget: Some(512),
            ..PerfPrefs::default()
        };
        b.set_prefs(&perf, &PreviewPrefs::default());
        b.set_build_running(true);
        b.set_build_running(false);
        assert_eq!(
            exec.status().budget_bytes,
            u64::MAX,
            "a changed limit is for the next start"
        );
    }

    #[test]
    fn a_build_stops_the_preview_and_other_work_and_the_picture_stays() {
        let mut b = bridge();
        let (d, _) = noise_doc();
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        assert!(!b.preview_waits());
        let token = CancelToken::new();
        let held = b.lease_work(&token);
        let issued = b.request_preview(&d, None, false);
        b.set_build_running(true);
        assert!(b.is_idle() && b.preview_waits() && b.latest().is_some());
        assert!(token.is_cancelled());
        let work = b.app_work();
        assert!(work.busy(), "it still holds its lease");
        drop(held);
        let end = Instant::now() + WAIT;
        while work.busy() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!work.busy(), "the preview session is gone");
        let before = b.cache_bytes();
        assert!(before > 0);
        work.shrink_cache_to(before / 2);
        assert!(b.cache_bytes() <= before / 2);
        b.set_build_running(false);
        assert!(b.take_waiting_preview() && !b.preview_waits());
        assert!(b.request_preview(&d, None, false) > issued);
        assert!(b.wait_idle(WAIT));
    }

    #[test]
    fn the_compute_setting_and_gpu_fallbacks_show_per_node() {
        let mut b = bridge();
        let (exec, h) = mock();
        b.set_compute(Some(&h));
        let (d, n) = noise_doc();
        // CPU only: every node is planned on the CPU, with the reason
        let cpu = PerfPrefs {
            compute: ComputePolicy::CpuOnly,
            ..PerfPrefs::default()
        };
        b.set_prefs(
            &cpu,
            &PreviewPrefs {
                res_cap: 64,
                sim_res: Some(64),
            },
        );
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        let st = b.node_status(n).expect("status").clone();
        assert_eq!(st.backend, Backend::Cpu);
        assert!(st.cpu_reason.is_some());
        assert_eq!(exec.runs(), 0);
        // GPU preferred: the setting takes effect at the next request; a failing job falls back
        // to the CPU with a toast and an Issues entry
        let gpu = PerfPrefs {
            compute: ComputePolicy::GpuPreferred,
            ..PerfPrefs::default()
        };
        b.set_prefs(
            &gpu,
            &PreviewPrefs {
                res_cap: 64,
                sim_res: Some(64),
            },
        );
        exec.fail_next_run(GpuError::Validation("injected".into()));
        b.request_preview(&d, None, false);
        assert_eq!(b.node_status(n).expect("planned").backend, Backend::Gpu);
        assert!(b.wait_idle(WAIT));
        assert!(exec.runs() > 0, "the GPU was tried");
        assert!(b.latest().is_some(), "the CPU result is shown");
        let st = b.node_status(n).expect("status");
        assert_eq!(st.backend, Backend::Cpu);
        assert!(st.fallback.is_some(), "{st:?}");
        let toasts = b.take_toasts();
        assert!(
            toasts.iter().any(|(s, _)| *s == Status::Warning),
            "{toasts:?}"
        );
        assert!(b.issues().iter().any(|i| i.node == Some(n)));
        // dropping the compute runtime clears the setup
        b.set_compute(None);
        assert!(b.opts(&d).compute.is_none());
    }

    #[test]
    fn short_times_round_to_what_a_card_can_show() {
        assert_eq!(short_time(0.3), "<1 ms");
        assert_eq!(short_time(42.4), "42 ms");
        assert_eq!(short_time(1500.0), "1.5 s");
        assert_eq!(short_time(f64::NAN), "-");
    }

    #[test]
    fn record_rung_counts_runs_and_keeps_the_time_through_cache_hits() {
        let mut s = NodeStatusInfo::default();
        s.record_rung(Some(12.0), 256, false);
        s.record_rung(Some(40.0), 1024, false);
        assert_eq!(
            (s.time_ms, s.time_res, s.runs, s.errors),
            (Some(40.0), Some(1024), 2, 0)
        );
        s.record_rung(None, 2048, false);
        assert_eq!((s.time_ms, s.time_res, s.runs), (Some(40.0), Some(1024), 2));
        s.record_rung(None, 512, true);
        assert_eq!((s.runs, s.errors), (2, 1));
    }

    #[test]
    fn a_preview_records_the_rung_time_and_a_cached_request_keeps_it() {
        let mut b = bridge();
        let (d, n) = noise_doc();
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        let first = b.node_status(n).expect("status").clone();
        assert!(first.time_ms.is_some_and(|ms| ms >= 0.0));
        let last_rung = b.latest().expect("result").res;
        assert_eq!(
            first.time_res,
            Some(last_rung),
            "the time is of the last rung"
        );
        assert!(first.runs >= 1);
        assert_eq!(first.errors, 0);
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        let again = b.node_status(n).expect("status");
        assert_eq!(again.state, NodeState::Cached);
        assert_eq!(again.runs, first.runs, "cache hits are not runs");
        assert_eq!(again.time_ms, first.time_ms);
    }

    #[test]
    fn a_failing_node_counts_its_errors() {
        let mut b = bridge();
        use terrane_core::params::ParamValue;
        let (mut d, n) = noise_doc();
        let node = d.project.graph.nodes.get_mut(&n).expect("node");
        node.params.set("period", ParamValue::Text("x".into()));
        b.request_preview(&d, None, false);
        assert!(b.wait_idle(WAIT));
        let st = b.node_status(n).expect("status");
        assert!(matches!(st.state, NodeState::Error(_)), "{:?}", st.state);
        assert!(st.errors >= 1);
        assert_eq!(st.runs, 0);
    }
}
