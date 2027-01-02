//! The evaluator in direct mode: planning and the sequential reference executor (plan 2.4, 2.5,
//! 2.9, 2.10).
//!
//! Owner: E1. The parallel executor of the same [`Plan`] is E1d (`exec.rs`); tiled requests are
//! E1c (`tiled.rs`).
//!
//! **Planning** ([`Engine::plan`]) is depth-first and pure: it reads the graph, the registry's
//! specs and the planning functions of the nodes (`input_regions`, `halo_m`, `align_px`), never
//! node data. It gives every step its cache key, its input regions and its backend. The steps
//! are in dependency order (inputs first). A step is one of:
//!
//! - `Eval`: `Node::eval` on a region (also each refine level of a Global node),
//! - `Prepare`: `Node::prepare` of a Global node at S on the world plus 5 %,
//! - `Bypass`: the primary input passed through, other outputs zero,
//! - `Resample`: the resample adapter (override world fields, Halo fallback, stable layout,
//!   supersampled `prepare` inputs),
//! - `Invalid`: a node that cannot run (unknown type, bad params, missing required input); it
//!   fails at execution so the node gets an `Error` status and its dependants `Blocked`.
//!
//! **Cache key** (blake3): kind, type_id, impl_version, canonical params, override, region,
//! quality, seed, world, level, backend tag, mask strength, the Output-adjust group (HL18, only
//! when set), resource revisions and the keys of every upstream step (with port names).
//!
//! **Execution** ([`Engine::execute`]) runs the steps in order on the calling thread: cache hit
//! or `eval` inside `catch_unwind`, output validation, Output-adjust group, mask blend, store.
//! Stored results of a request are pinned until their last consumer has run. A failed GPU
//! attempt switches the kernel off and [`Engine::evaluate_full`] plans the request again (now
//! CPU).

use crate::ctx::{CoarseOutputs, CtxBackend, EvalCtx, LevelInfo, PrepareCtx, Quality};
use crate::data::{Data, PortKind, Resource, ResourceId};
use crate::error::{NodeError, guarded_result};
use crate::eval::adjust::{self, Adjust};
use crate::eval::backend::{
    AttemptOutcome, BackendDecision, BackendSnapshot, BackendTag, JobSize, NodeQuery, Purpose,
    attempt, reserve_bytes,
};
use crate::eval::budget::{Budget, BudgetGuard};
use crate::eval::cache::{Cache, CacheKey, CacheValue, KeyHasher, Messages, Outputs};
use crate::eval::exec::{PlanNeed, plan_need};
use crate::eval::fuse::fuse;
use crate::eval::global::{prepare_region, sim_res, supersample};
use crate::eval::levels::{cover, level_chain, level_regions};
use crate::eval::mask_blend::{self, MASK_PORT};
use crate::eval::progress::{NodeProgress, is_node_work};
use crate::eval::request::{
    CancelToken, EvalError, EvalOpts, EvalReport, NodeStatus, OVERRIDE_RES_RANGE, ResourceTable,
    StepTiming,
};
use crate::eval::resample_adapter::{AdaptMode, adapt_field, adapt_outputs};
use crate::eval::threads::{EVAL_PREFIX, EvalPool};
use crate::field::{Field, FieldKind};
use crate::graph::{GraphSnapshot, NodeId, PortRef};
use crate::maskset::MaskSet;
use crate::node::{GlobalState, InputRequest, Node, halo_px, plan_inputs};
use crate::ops::resample::{delta_margin_region, upsample};
use crate::params::{ParamValue, Params};
use crate::paths::PathSet;
use crate::points::PointSet;
use crate::region::Region;
use crate::registry::Registry;
use crate::spec::{Locality, NodeSpec, Upsample};
use crate::world::WorldInfo;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

/// Index of a step in a [`Plan`].
pub type StepId = usize;

/// The largest side in pixels of a planned input region (a guard against infinite or absurd
/// halos; the 256K grid is 262,144 px across).
pub const MAX_INPUT_SIDE_PX: u32 = 1 << 22;

/// Times a request is planned again after GPU failures before it gives up.
pub const MAX_REPLANS: u32 = 4;

/// Bytes of one sample of a field channel (an `f32`).
const BYTES_PER_SAMPLE: u64 = std::mem::size_of::<f32>() as u64;

/// One output of an upstream step.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceRef {
    pub step: StepId,
    pub port: String,
}

/// The sources of one declared input region (one per wired variadic slot, in slot order).
#[derive(Clone, Debug, PartialEq)]
pub struct InputBinding {
    pub input: String,
    pub region: Region,
    pub sources: Vec<SourceRef>,
    /// The slot number of each source: an empty slot keeps its number.
    pub slots: Vec<u32>,
}

impl InputBinding {
    /// True when no slot below the last wired one is empty.
    fn is_dense(&self) -> bool {
        self.slots.iter().zip(0u32..).all(|(s, i)| *s == i)
    }
}

/// What a step does.
#[derive(Clone, Debug, PartialEq)]
pub enum StepKind {
    Eval,
    Prepare,
    Bypass,
    Resample {
        source: StepId,
        mode: AdaptMode,
        /// For outputs with a `DeltaOf` rule: the named input at this step's region.
        delta: Vec<(String, SourceRef)>,
    },
    Invalid(NodeError),
}

impl StepKind {
    /// Short name for timings and keys.
    pub fn name(&self) -> &'static str {
        match self {
            StepKind::Eval => "eval",
            StepKind::Prepare => "prepare",
            StepKind::Bypass => "bypass",
            StepKind::Resample { .. } => "resample",
            StepKind::Invalid(_) => "invalid",
        }
    }
}

/// One step of a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub key: CacheKey,
    pub node: NodeId,
    pub type_id: String,
    pub impl_version: u32,
    pub kind: StepKind,
    /// The region the step writes (for `Prepare`: the simulation region).
    pub region: Region,
    /// Normalised params.
    pub params: Params,
    pub inputs: Vec<InputBinding>,
    /// Whole-world inputs read with `ctx.coarse`.
    pub coarse: Vec<(String, SourceRef)>,
    /// The `Prepare` step of a Global node's tile phase.
    pub global: Option<StepId>,
    /// The level below (refine levels).
    pub parent: Option<StepId>,
    pub level: LevelInfo,
    /// Framework blend mask of a maskable node.
    pub mask: Option<SourceRef>,
    pub strength: f32,
    /// Output-adjust group of the node (HL18); `None` is the identity.
    pub adjust: Option<Adjust>,
    pub backend: BackendDecision,
    /// False for fused intermediates (and invalid steps): never written to the cache.
    pub store: bool,
}

impl Step {
    /// Every step this one reads, sorted, without repeats.
    pub fn deps(&self) -> Vec<StepId> {
        let mut v: BTreeSet<StepId> = BTreeSet::new();
        for b in &self.inputs {
            v.extend(b.sources.iter().map(|s| s.step));
        }
        v.extend(self.coarse.iter().map(|(_, s)| s.step));
        v.extend(self.global);
        v.extend(self.parent);
        v.extend(self.mask.iter().map(|s| s.step));
        if let StepKind::Resample { source, delta, .. } = &self.kind {
            v.insert(*source);
            v.extend(delta.iter().map(|(_, s)| s.step));
        }
        v.into_iter().collect()
    }
}

/// The plan of one request.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub target: StepId,
    pub port: String,
    pub region: Region,
    /// Messages for the user (Halo fallback ...).
    pub notices: Vec<String>,
    /// Fused chains, each from its first fused step to the stored step that ends it.
    pub fused: Vec<Vec<StepId>>,
    /// Further steps whose outputs the request returns next to the target's, with the output
    /// port (the companions of [`Engine::evaluate_with_companions`], for example the colour
    /// that the viewport drapes on the viewed height). Empty for a request of one output.
    pub roots: Vec<(StepId, String)>,
}

impl Plan {
    /// True for the target step and every companion root: their values are the result.
    pub fn is_root(&self, step: StepId) -> bool {
        step == self.target || self.roots.iter().any(|(r, _)| *r == step)
    }

    /// The steps that the target and the companions read, directly or through other steps. The
    /// others do not run (levels of a simulation that no companion takes).
    pub fn needed(&self) -> Vec<bool> {
        let mut needed = vec![false; self.steps.len()];
        let mut stack: Vec<StepId> = self.roots.iter().map(|(r, _)| *r).collect();
        stack.push(self.target);
        while let Some(i) = stack.pop() {
            if !std::mem::replace(&mut needed[i], true) {
                stack.extend(self.steps[i].deps());
            }
        }
        needed
    }

    /// The consumer steps of every step (sorted, without repeats).
    pub fn consumers(&self) -> Vec<Vec<StepId>> {
        let mut c = vec![Vec::new(); self.steps.len()];
        for (i, s) in self.steps.iter().enumerate() {
            for d in s.deps() {
                c[d].push(i);
            }
        }
        c
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Steps of one node.
    pub fn steps_of(&self, node: NodeId) -> impl Iterator<Item = (StepId, &Step)> {
        self.steps
            .iter()
            .enumerate()
            .filter(move |(_, s)| s.node == node)
    }
}

/// The result of a request with its report.
#[derive(Debug)]
pub struct EvalOutcome {
    pub result: Result<Data, EvalError>,
    pub report: EvalReport,
}

/// Every output of the target step and of each companion with the report
/// ([`Engine::evaluate_with_companions`]).
struct OutputsOutcome {
    result: RootOutputs,
    report: EvalReport,
}

/// The values of the root steps of one run: the target's outputs and, in the order the
/// companions were asked for, each companion's outputs.
struct RootOutputs {
    target: Result<Arc<Outputs>, EvalError>,
    companions: Vec<Result<Arc<Outputs>, EvalError>>,
}

impl RootOutputs {
    /// The whole request ended with `error` (cancel, strict GPU error, planning error).
    fn failed(error: EvalError, companions: usize) -> Self {
        Self {
            companions: vec![Err(error.clone()); companions],
            target: Err(error),
        }
    }
}

/// The outcome of [`Engine::evaluate_with_companions`]: the target's result with the report,
/// the `also` outputs of the target node, and each companion's own result.
pub type CompanionOutcome = (
    EvalOutcome,
    Vec<(String, Data)>,
    Vec<(PortRef, Result<Data, EvalError>)>,
);

// ---------------------------------------------------------------------------------------------
// Planner
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Flags {
    skip_override: bool,
    skip_fallback: bool,
    purpose: Purpose,
}

impl Flags {
    const NORMAL: Flags = Flags {
        skip_override: false,
        skip_fallback: false,
        purpose: Purpose::Eval,
    };
    /// Flags for the upstream of a node (internal skips do not propagate).
    fn upstream(self) -> Flags {
        Flags {
            skip_override: false,
            skip_fallback: false,
            purpose: self.purpose,
        }
    }
    fn context(self) -> Flags {
        Flags {
            purpose: Purpose::ContextPass,
            ..self.upstream()
        }
    }
}

/// What a tile-phase step of a Global node gets besides its inputs.
struct LevelCtx {
    prepare: StepId,
    level: LevelInfo,
    parent: Option<StepId>,
    /// Pixel size of the level below, also when the node does not read it.
    parent_px: Option<f64>,
    coarse: Vec<(String, SourceRef)>,
}

struct Planner<'a> {
    reg: &'a Registry,
    g: &'a GraphSnapshot,
    opts: &'a EvalOpts,
    snap: &'a BackendSnapshot,
    world_bytes: Vec<u8>,
    steps: Vec<Step>,
    by_key: HashMap<(CacheKey, NodeId), StepId>,
    visiting: Vec<NodeId>,
    notices: Vec<String>,
    /// The memory budget's limit when planning: a planned input region whose one-channel
    /// field alone is larger fails its step with `OutOfBudget` instead of aborting the process
    /// on allocation (M2 contract verifier).
    budget_limit: u64,
    /// The steps that `node_at` gave while it planned the target: (node, region, step).
    target_nodes: Vec<(NodeId, Region, StepId)>,
    /// True while the companions are planned ([`Planner::mirrored_target_step`]).
    planning_companions: bool,
    /// True when companions follow the target: they can take the inputs of a level that the
    /// target itself does not read, so the planner plans these levels too. They run only when a
    /// companion takes one.
    companions_follow: bool,
    /// The region of the request.
    view: Region,
    /// The steps that [`Planner::node_at`] has planned already.
    planned: HashMap<WalkKey, StepId>,
    /// How often `node_at` walked into a node.
    #[cfg(test)]
    walks: usize,
    /// Walk a node again for each wire that leads to it, to compare the plans.
    #[cfg(test)]
    forget: bool,
}

/// All that the step of a node depends on inside one plan. The graph, the options and the
/// backends are the same for the whole plan. The loop check needs no part here: a node from
/// which a loop can be reached always fails, and only a planned step is kept.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct WalkKey {
    node: NodeId,
    /// Origin and pixel size as bits.
    region: ([u64; 3], [u32; 2]),
    flags: Flags,
    companion: bool,
}

impl WalkKey {
    fn new(node: NodeId, r: &Region, flags: Flags, companion: bool) -> Self {
        let bits = [r.origin.x, r.origin.y, r.px].map(f64::to_bits);
        WalkKey {
            node,
            region: (bits, [r.w, r.h]),
            flags,
            companion,
        }
    }
}

const CPU: BackendDecision = BackendDecision {
    tag: BackendTag::Cpu,
    cpu_reason: None,
};

fn quality_tag(q: Quality) -> u64 {
    match q {
        Quality::Draft => 0,
        Quality::Preview => 1,
        Quality::Final => 2,
    }
}

/// The parameters that `prepare` gets: those that only `eval` uses have their default value, so
/// they cannot change the state or its key.
fn prepare_params(node: &dyn Node, params: &Params) -> Params {
    let mut p = params.clone();
    let of_eval = node.eval_only_params();
    for s in node
        .spec()
        .params
        .iter()
        .filter(|s| of_eval.contains(&s.id))
    {
        p.set(s.id, s.default_value());
    }
    p
}

fn hash_region(h: &mut KeyHasher, tag: &str, r: &Region) {
    h.str("region", tag)
        .f64("ox", r.origin.x)
        .f64("oy", r.origin.y)
        .f64("px", r.px)
        .u64("w", r.w as u64)
        .u64("h", r.h as u64);
}

impl<'a> Planner<'a> {
    fn world(&self) -> &WorldInfo {
        &self.opts.world
    }

    fn key_of(&self, st: &Step) -> CacheKey {
        let mut h = KeyHasher::new(st.kind.name());
        h.str("type", &st.type_id)
            .u64("ver", st.impl_version as u64)
            .bytes("params", &st.params.canonical_bytes());
        let ov = self
            .g
            .node(st.node)
            .and_then(|n| n.override_res)
            .unwrap_or(0);
        h.u64("override", ov as u64);
        hash_region(&mut h, "out", &st.region);
        h.u64("quality", quality_tag(self.opts.quality))
            .u64("seed", self.opts.world.seed)
            .bytes("world", &self.world_bytes)
            .u64("ratio", st.level.ratio_to_parent as u64)
            .u64("final", st.level.is_final as u64)
            .bytes("backend", &st.backend.tag.key_bytes())
            .f64("strength", st.strength as f64);
        // Only a set group enters the key, so the keys of all other steps stay as they were.
        if let Some(a) = &st.adjust {
            a.hash_into(&mut h);
        }
        for (k, v) in st.params.iter() {
            if let ParamValue::Paint(Some(id)) = v {
                let rev = self.opts.resources.revision(*id).unwrap_or(u64::MAX);
                h.str("res", k).u64("id", id.0).u64("rev", rev);
            }
        }
        let src = |h: &mut KeyHasher, s: &SourceRef| {
            h.key("src", &self.steps[s.step].key).str("port", &s.port);
        };
        for b in &st.inputs {
            h.str("input", &b.input);
            hash_region(&mut h, "in", &b.region);
            h.u64("slots", b.sources.len() as u64);
            // Only an input with an empty slot adds its numbers, so all other keys stay.
            if !b.is_dense() {
                for s in &b.slots {
                    h.u64("slot", u64::from(*s));
                }
            }
            for s in &b.sources {
                src(&mut h, s);
            }
        }
        for (id, s) in &st.coarse {
            h.str("coarse", id);
            src(&mut h, s);
        }
        if let Some(gs) = st.global {
            h.key("global", &self.steps[gs].key);
        }
        if let Some(p) = st.parent {
            h.key("parent", &self.steps[p].key);
        }
        if let Some(m) = &st.mask {
            h.str("mask", "");
            src(&mut h, m);
        }
        match &st.kind {
            StepKind::Resample {
                source,
                mode,
                delta,
            } => {
                h.key("rs-src", &self.steps[*source].key);
                match mode {
                    AdaptMode::ByRule => h.u64("mode", 0),
                    AdaptMode::BoxDown(k) => h.u64("mode", 1).u64("factor", *k as u64),
                    AdaptMode::MirrorExtend => h.u64("mode", 2),
                };
                for (o, s) in delta {
                    h.str("delta", o);
                    src(&mut h, s);
                }
            }
            StepKind::Invalid(e) => {
                h.str("error", &e.to_string()).u64("node", st.node.0);
            }
            _ => {}
        }
        h.finish()
    }

    fn push(&mut self, mut st: Step) -> StepId {
        st.key = self.key_of(&st);
        if let Some(i) = self.by_key.get(&(st.key, st.node)) {
            return *i;
        }
        let i = self.steps.len();
        self.by_key.insert((st.key, st.node), i);
        self.steps.push(st);
        i
    }

    fn base_step(&self, node: NodeId, type_id: &str, ver: u32, kind: StepKind, r: Region) -> Step {
        Step {
            key: CacheKey([0; 32]),
            node,
            type_id: type_id.to_string(),
            impl_version: ver,
            kind,
            region: r,
            params: Params::new(),
            inputs: Vec::new(),
            coarse: Vec::new(),
            global: None,
            parent: None,
            level: LevelInfo::FINAL,
            mask: None,
            strength: 1.0,
            adjust: None,
            backend: CPU,
            store: true,
        }
    }

    fn invalid(&mut self, node: NodeId, type_id: &str, r: Region, e: NodeError) -> StepId {
        let mut st = self.base_step(node, type_id, 0, StepKind::Invalid(e), r);
        st.store = false;
        self.push(st)
    }

    /// Plan node `id` on region `r` (cycle-checked entry).
    fn node_at(&mut self, id: NodeId, r: Region, f: Flags) -> Result<StepId, EvalError> {
        if self.planning_companions
            && let Some(step) = self.mirrored_target_step(id, r)
        {
            return Ok(step);
        }
        // A node that many wires leave is planned once: without this, the work doubles with each
        // place where two ways through the graph meet again.
        let key = WalkKey::new(id, &r, f, self.planning_companions);
        if let Some(step) = self.planned.get(&key) {
            return Ok(*step);
        }
        if self.visiting.contains(&id) {
            return Err(EvalError::Cycle);
        }
        #[cfg(test)]
        {
            self.walks += 1;
        }
        self.visiting.push(id);
        let out = self.node_inner(id, r, f);
        self.visiting.pop();
        if let Ok(step) = out {
            self.planned.insert(key, step);
        }
        #[cfg(test)]
        if self.forget {
            self.planned.clear();
        }
        if !self.planning_companions
            && let Ok(step) = out
        {
            self.target_nodes.push((id, r, step));
        }
        out
    }

    /// For a companion: node `id` on `r` from a step of the target plan, so a chain that the
    /// target and a companion share runs once per request and the target is planned exactly as
    /// without companions. A step on `r` itself is taken as it is; a step on a larger region
    /// is cropped (exact); else the largest step inside `r` is mirrored out to `r` (a Halo
    /// consumer of the companion, such as Palette Map, asks for its margin). Only the
    /// companion's border, within its halo of the edge, then reads mirrored values. `None`: no
    /// such step on the same grid, plan the node as usual.
    ///
    /// Of steps on regions of the same size, the one that covers more of the request's region is
    /// taken, then the one with the lower origin, then the older one: the choice must not depend
    /// on the order or the number of the walks through the graph.
    fn mirrored_target_step(&mut self, id: NodeId, r: Region) -> Option<StepId> {
        let view = self.view.rect();
        let seen = |r: &Region| {
            let size = r.rect().intersect(&view).map(|both| both.size());
            size.map_or(0.0, |s| s.x * s.y)
        };
        let tie = |a: &Region, s: StepId, b: &Region, t: StepId| {
            (seen(b).total_cmp(&seen(a)))
                .then(a.origin.y.total_cmp(&b.origin.y))
                .then(a.origin.x.total_cmp(&b.origin.x))
                .then(s.cmp(&t))
        };
        let of_node = || self.target_nodes.iter().filter(|(node, ..)| *node == id);
        let holding = of_node()
            .filter(|(_, region, _)| region.contains_region(&r))
            .min_by(|(_, a, s), (_, b, t)| {
                (a.pixel_count().cmp(&b.pixel_count())).then_with(|| tie(a, *s, b, *t))
            });
        let inside = || {
            of_node()
                .filter(|(_, region, _)| r.contains_region(region))
                .min_by(|(_, a, s), (_, b, t)| {
                    (b.pixel_count().cmp(&a.pixel_count())).then_with(|| tie(a, *s, b, *t))
                })
        };
        let (region, source) = holding
            .or_else(inside)
            .map(|(_, region, step)| (*region, *step))?;
        if region == r {
            return Some(source);
        }
        let src = &self.steps[source];
        let (type_id, version) = (src.type_id.clone(), src.impl_version);
        let kind = StepKind::Resample {
            source,
            mode: AdaptMode::MirrorExtend,
            delta: Vec::new(),
        };
        let st = self.base_step(id, &type_id, version, kind, r);
        Some(self.push(st))
    }

    /// The sources of input `port` of `id` (slot order) planned on `r`.
    fn sources(
        &mut self,
        id: NodeId,
        port: &str,
        r: Region,
        f: Flags,
    ) -> Result<Vec<SourceRef>, EvalError> {
        let refs: Vec<PortRef> = self.g.inputs(id, port).into_iter().cloned().collect();
        let mut v = Vec::with_capacity(refs.len());
        for p in refs {
            let step = self.node_at(p.node, r, f)?;
            v.push(SourceRef { step, port: p.port });
        }
        Ok(v)
    }

    /// The slot numbers of the sources of input `port` of `id`, in the order of
    /// [`Planner::sources`]. An input that takes one wire has slot 0 whatever the file says.
    fn slots(&self, id: NodeId, spec: &NodeSpec, port: &str) -> Vec<u32> {
        let wires = self.g.input_slots(id, port);
        if spec.input(port).is_some_and(|i| i.variadic) {
            wires.into_iter().map(|(slot, _)| slot).collect()
        } else {
            (0..).take(wires.len()).collect()
        }
    }

    /// The sources of `port` on `p`, box-filtered from a 2x supersample when `ss`.
    fn context_sources(
        &mut self,
        id: NodeId,
        port: &str,
        p: Region,
        ss: bool,
        f: Flags,
    ) -> Result<Vec<SourceRef>, EvalError> {
        if !ss {
            return self.sources(id, port, p, f);
        }
        let fine = self.sources(id, port, p.refine(2), f)?;
        let mut out = Vec::with_capacity(fine.len());
        for s in fine {
            let src = &self.steps[s.step];
            let (node, ty, ver) = (src.node, src.type_id.clone(), src.impl_version);
            let st = self.base_step(
                node,
                &ty,
                ver,
                StepKind::Resample {
                    source: s.step,
                    mode: AdaptMode::BoxDown(2),
                    delta: Vec::new(),
                },
                p,
            );
            let step = self.push(st);
            out.push(SourceRef { step, port: s.port });
        }
        Ok(out)
    }

    /// A resample step of node `id` from `src` onto `r` by the output rules, with the `DeltaOf`
    /// inputs planned on `r`.
    fn resample_to(
        &mut self,
        id: NodeId,
        spec: &'static NodeSpec,
        src: StepId,
        r: Region,
        f: Flags,
    ) -> Result<StepId, EvalError> {
        if self.steps[src].region == r {
            return Ok(src);
        }
        let mut delta = Vec::new();
        for o in spec.outputs {
            // The input with the margin the residual transfer reads, so tiles agree.
            let dr = delta_margin_region(&r, self.steps[src].region.px);
            if let Upsample::DeltaOf(input) = o.upsample
                && let Some(s) = self
                    .sources(id, input, dr, f.upstream())?
                    .into_iter()
                    .next()
            {
                delta.push((o.id.to_string(), s));
            }
        }
        let st = self.base_step(
            id,
            spec.type_id,
            spec.impl_version,
            StepKind::Resample {
                source: src,
                mode: AdaptMode::ByRule,
                delta,
            },
            r,
        );
        Ok(self.push(st))
    }

    fn node_inner(&mut self, id: NodeId, r: Region, f: Flags) -> Result<StepId, EvalError> {
        let doc = self.g.node(id).ok_or(EvalError::NoNode(id))?;
        let raw = doc.params.clone();
        let bypass = doc.bypass;
        let override_res = doc.override_res;
        let type_id = doc.type_id.clone();
        let Some(node) = self.reg.get(&type_id).cloned() else {
            return Ok(self.invalid(
                id,
                &type_id,
                r,
                NodeError::Contract(format!("unknown node type `{type_id}`")),
            ));
        };
        let spec = node.spec();
        let params = match Params::normalize(spec.params, &raw) {
            Ok(p) => p,
            Err(e) => return Ok(self.invalid(id, &type_id, r, e)),
        };
        if bypass {
            return self.plan_bypass(id, spec, r, f);
        }
        if let Some(res) = override_res
            && !f.skip_override
        {
            let mut res = res.clamp(OVERRIDE_RES_RANGE.0, OVERRIDE_RES_RANGE.1);
            if self.opts.is_preview() {
                res = self.world().preview_res(res);
            }
            let w = self.world().grid_region(res);
            if w != r {
                let src = self.node_inner(
                    id,
                    w,
                    Flags {
                        skip_override: true,
                        ..f
                    },
                )?;
                return self.resample_to(id, spec, src, r, f);
            }
        }
        for i in spec.inputs {
            if i.required && self.g.inputs(id, i.id).is_empty() {
                return Ok(self.invalid(id, &type_id, r, NodeError::MissingInput(i.id.into())));
            }
        }
        match spec.locality {
            Locality::Global { .. } => self.plan_global(id, node.as_ref(), &params, &raw, r, f),
            Locality::Halo if !f.skip_fallback => {
                let cap = self.opts.halo_cap_px.max(1);
                // `halo_m` is node code: a panic becomes the step's error, not the planner's.
                let halo = |px: f64| {
                    guarded(|| {
                        spec.inputs
                            .iter()
                            .map(|i| halo_px(node.halo_m(&params, px, i.id), px))
                            .max()
                            .unwrap_or(0)
                    })
                };
                match halo(r.px) {
                    Ok(h) if h <= cap => {
                        return self.plan_eval(id, node.as_ref(), &params, &raw, r, f, None);
                    }
                    Ok(_) => {}
                    Err(e) => return Ok(self.invalid(id, &type_id, r, e)),
                }
                let k = match halo_fallback_factor(r.px, cap, halo) {
                    Ok(k) => k,
                    Err(e) => return Ok(self.invalid(id, &type_id, r, e)),
                };
                // Margin for the Catmull-Rom taps of the upsample (found by conformance rule 3b, E7).
                let rc =
                    cover(&r, r.px * k as f64).expand_px(crate::eval::levels::PARENT_MARGIN_PX);
                self.notices.push(format!(
                    "{} ran at 1/{k} resolution: its halo is above {cap} px",
                    spec.label
                ));
                let src = self.node_inner(
                    id,
                    rc,
                    Flags {
                        skip_fallback: true,
                        ..f
                    },
                )?;
                self.resample_to(id, spec, src, r, f)
            }
            _ => self.plan_eval(id, node.as_ref(), &params, &raw, r, f, None),
        }
    }

    fn plan_bypass(
        &mut self,
        id: NodeId,
        spec: &'static NodeSpec,
        r: Region,
        f: Flags,
    ) -> Result<StepId, EvalError> {
        let mut st = self.base_step(id, spec.type_id, spec.impl_version, StepKind::Bypass, r);
        let masks = bypass_masks(spec).map(|(input, _)| input);
        for input in spec
            .primary
            .map(|(input, _)| input)
            .into_iter()
            .chain(masks)
        {
            let sources = self.sources(id, input, r, f.upstream())?;
            st.inputs.push(InputBinding {
                input: input.to_string(),
                region: r,
                slots: self.slots(id, spec, input),
                sources,
            });
        }
        Ok(self.push(st))
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_eval(
        &mut self,
        id: NodeId,
        node: &dyn Node,
        params: &Params,
        raw: &Params,
        r: Region,
        f: Flags,
        global: Option<LevelCtx>,
    ) -> Result<StepId, EvalError> {
        let spec = node.spec();
        let mut st = self.base_step(id, spec.type_id, spec.impl_version, StepKind::Eval, r);
        st.params = params.clone();
        let up = f.upstream();
        // A refine level reads its parent through the `DeltaOf` rules: those inputs also cover
        // the margin the residual transfer reads, so the levels of every tile agree. A node that
        // does not read its parent keeps the same input region, so its result is the same.
        let parent_px = global.as_ref().and_then(|l| l.parent_px);
        // `input_regions`, `halo_m` and `align_px` are node code: a panic or an absurd region
        // becomes the step's error instead of unwinding through the planner or allocating
        // without bound.
        let planned = guarded(|| {
            (
                plan_inputs(node, params, r, self.world()),
                node.align_px(params),
            )
        });
        let (requests, align) = match planned {
            Ok(v) => v,
            Err(e) => return Ok(self.invalid(id, spec.type_id, r, e)),
        };
        if let Some(q) = requests.iter().find(|q| {
            q.region.is_empty() || q.region.w > MAX_INPUT_SIDE_PX || q.region.h > MAX_INPUT_SIDE_PX
        }) {
            let e = NodeError::Contract(format!(
                "input `{}` planned on {} x {} px at {} m (above {MAX_INPUT_SIDE_PX} px a side)",
                q.input, q.region.w, q.region.h, q.region.px
            ));
            return Ok(self.invalid(id, spec.type_id, r, e));
        }
        // A region the whole budget cannot hold even as one channel (a read distance in metres
        // at a very fine pixel size) fails the step; allocating it would abort the process.
        let one_channel =
            |q: &InputRequest| u64::from(q.region.w) * u64::from(q.region.h) * BYTES_PER_SAMPLE;
        if let Some(q) = requests.iter().find(|q| one_channel(q) > self.budget_limit) {
            let e = NodeError::OutOfBudget {
                bytes: one_channel(q),
            };
            return Ok(self.invalid(id, spec.type_id, r, e));
        }
        for q in requests {
            let mut region = q.region;
            if let Some(ppx) = parent_px
                && spec
                    .outputs
                    .iter()
                    .any(|o| o.upsample == Upsample::DeltaOf(q.input))
            {
                region = region.union(&delta_margin_region(&r, ppx)).align_to(align);
            }
            let q = InputRequest { region, ..q };
            let sources = self.sources(id, q.input, q.region, up)?;
            st.inputs.push(InputBinding {
                input: q.input.to_string(),
                region: q.region,
                slots: self.slots(id, spec, q.input),
                sources,
            });
        }
        // A Global node's refine levels read their parent level: only the final level is adjusted.
        let final_level = global.as_ref().is_none_or(|l| l.level.is_final);
        match global {
            Some(l) => {
                st.global = Some(l.prepare);
                st.level = l.level;
                st.parent = l.parent;
                st.coarse = l.coarse;
            }
            None => {
                if !spec.context_inputs.is_empty() {
                    let cres = crate::eval::global::context_res(self.world(), self.opts, &r);
                    let p = prepare_region(self.world(), cres);
                    let ss = supersample(self.world(), cres, &r);
                    for c in spec.context_inputs {
                        if let Some(s) = self
                            .context_sources(id, c, p, ss, up.context())?
                            .into_iter()
                            .next()
                        {
                            st.coarse.push((c.to_string(), s));
                        }
                    }
                }
            }
        }
        if spec.maskable && spec.primary.is_some() {
            st.mask = self.sources(id, MASK_PORT, r, up)?.into_iter().next();
            st.strength = mask_blend::strength(raw);
        }
        if final_level && adjust::supports(spec) {
            match Adjust::from_raw(raw) {
                Ok(a) => st.adjust = a,
                Err(e) => return Ok(self.invalid(id, spec.type_id, r, e)),
            }
        }
        let wanted: Vec<&str> = spec.outputs.iter().map(|o| o.id).collect();
        st.backend = self.snap.plan(&NodeQuery {
            spec,
            params,
            quality: self.opts.quality,
            level: st.level,
            wanted: &wanted,
            purpose: f.purpose,
        });
        Ok(self.push(st))
    }

    fn plan_global(
        &mut self,
        id: NodeId,
        node: &dyn Node,
        params: &Params,
        raw: &Params,
        r: Region,
        f: Flags,
    ) -> Result<StepId, EvalError> {
        let spec = node.spec();
        let s = sim_res(spec, params, raw, self.opts).unwrap_or(self.opts.context_res.max(1));
        let p = prepare_region(self.world(), s);
        let ss = !spec.plain_prepare && supersample(self.world(), s, &r);
        let ctx = f.context();
        let mut prep = self.base_step(id, spec.type_id, spec.impl_version, StepKind::Prepare, p);
        prep.params = prepare_params(node, params);
        prep.level = LevelInfo {
            ratio_to_parent: 1,
            is_final: false,
        };
        for i in spec.inputs {
            let sources = self.context_sources(id, i.id, p, ss, ctx)?;
            prep.inputs.push(InputBinding {
                input: i.id.to_string(),
                region: p,
                slots: self.slots(id, spec, i.id),
                sources,
            });
        }
        let coarse: Vec<(String, SourceRef)> = spec
            .context_inputs
            .iter()
            .filter_map(|c| {
                prep.inputs
                    .iter()
                    .find(|b| b.input == *c)
                    .and_then(|b| b.sources.first())
                    .map(|s| (c.to_string(), s.clone()))
            })
            .collect();
        prep.coarse = coarse.clone();
        let wanted: Vec<&str> = spec.outputs.iter().map(|o| o.id).collect();
        prep.backend = self.snap.plan(&NodeQuery {
            spec,
            params: &prep.params,
            quality: self.opts.quality,
            level: prep.level,
            wanted: &wanted,
            purpose: Purpose::Prepare,
        });
        // The key of the prepare step includes S (through its region) and the supersample flag
        // (through the resample steps of its inputs).
        let prep_id = self.push(prep);
        let chain = level_chain(self.world().px_for_res(s), r.px);
        let regions = level_regions(&chain, r);
        // Only `ctx.parent` reads a level below the last one.
        let all_levels = self.companions_follow && !self.planning_companions;
        let mut prev = None;
        let mut parent_px = None;
        for (l, lr) in chain.iter().zip(regions.iter()) {
            let below = parent_px.replace(l.px);
            if !(l.is_final || spec.reads_parent || all_levels) {
                continue;
            }
            let level = LevelInfo {
                ratio_to_parent: l.ratio_to_parent,
                is_final: l.is_final,
            };
            let step = self.plan_eval(
                id,
                node,
                params,
                raw,
                *lr,
                f,
                Some(LevelCtx {
                    prepare: prep_id,
                    level,
                    parent: prev.filter(|_| spec.reads_parent),
                    parent_px: below,
                    coarse: coarse.clone(),
                }),
            )?;
            prev = Some(step);
        }
        let last = prev.ok_or(EvalError::BadRegion(r))?;
        self.resample_to(id, spec, last, r, f)
    }
}

// ---------------------------------------------------------------------------------------------
// The step backend
// ---------------------------------------------------------------------------------------------

/// An output of the level below. The layer on the region of the step has the full size of the
/// request, so it is made and counted when the node reads it first: most nodes read none.
struct ParentLayer {
    coarse: Arc<Field>,
    upsample: Upsample,
    delta: Option<Arc<Field>>,
    layer: OnceCell<Option<Arc<Field>>>,
}

/// The real [`CtxBackend`] of one step.
struct StepBackend<'a> {
    spec: &'static NodeSpec,
    region: Region,
    world: &'a WorldInfo,
    params: &'a Params,
    seed: u64,
    quality: Quality,
    level: LevelInfo,
    fields: BTreeMap<String, Vec<Arc<Field>>>,
    slots: BTreeMap<String, Vec<u32>>,
    paths: BTreeMap<String, Arc<PathSet>>,
    points: BTreeMap<String, Arc<PointSet>>,
    masks: BTreeMap<String, Arc<MaskSet>>,
    declared: Vec<(String, Region, Option<Arc<Field>>)>,
    coarse: BTreeMap<String, Arc<Field>>,
    parents: BTreeMap<String, ParentLayer>,
    /// The first parent layer that could not be made; it fails the step.
    parent_error: RefCell<Option<NodeError>>,
    global: Option<GlobalState>,
    resources: &'a ResourceTable,
    outputs: Outputs,
    stats: Vec<(&'static str, f64)>,
    warnings: Vec<String>,
    /// (largest pixels without the warning, text): see `EvalCtx::warn_unless_finer`.
    coarse_warnings: Vec<(f64, String)>,
    cancel: &'a CancelToken,
    cache: &'a Cache,
    charged: Cell<u64>,
    failed_alloc: Cell<u64>,
    thread: Option<ThreadId>,
    /// Who wants to know how far the step is, and its node.
    progress: Option<(&'a NodeProgress, NodeId)>,
    /// The step is the `prepare` of its node.
    prepares: bool,
}

static NO_FIELDS: [Arc<Field>; 0] = [];

impl CtxBackend for StepBackend<'_> {
    fn region(&self) -> Region {
        self.region
    }
    fn world(&self) -> &WorldInfo {
        self.world
    }
    fn params(&self) -> &Params {
        self.params
    }
    fn seed(&self) -> u64 {
        self.seed
    }
    fn quality(&self) -> Quality {
        self.quality
    }
    fn level(&self) -> LevelInfo {
        self.level
    }
    fn fields(&self, id: &str) -> &[Arc<Field>] {
        self.fields.get(id).map_or(&NO_FIELDS, |v| v.as_slice())
    }
    fn slots(&self, id: &str) -> &[u32] {
        self.slots.get(id).map_or(&[], |v| v.as_slice())
    }
    fn paths(&self, id: &str) -> Option<&PathSet> {
        self.paths.get(id).map(|p| p.as_ref())
    }
    fn points(&self, id: &str) -> Option<&PointSet> {
        self.points.get(id).map(|p| p.as_ref())
    }
    fn masks(&self, id: &str) -> Option<&MaskSet> {
        self.masks.get(id).map(|m| m.as_ref())
    }
    fn coarse(&self, id: &str) -> Option<&Field> {
        self.coarse.get(id).map(|f| f.as_ref())
    }
    fn global_state(&self) -> Option<&GlobalState> {
        self.global.as_ref()
    }
    fn parent(&self, output: &str) -> Option<&Field> {
        if matches!(self.spec.locality, Locality::Global { .. }) && !self.spec.reads_parent {
            self.parent_error.borrow_mut().get_or_insert_with(|| {
                NodeError::Contract(format!(
                    "{} reads ctx.parent, but its spec does not set reads_parent",
                    self.spec.type_id
                ))
            });
            return None;
        }
        let p = self.parents.get(output)?;
        let made = p.layer.get_or_init(|| {
            // counted, but never refused: the step has no result without it
            let bytes = self.region.pixel_count() * p.coarse.channels as u64 * BYTES_PER_SAMPLE;
            if !self.cache.charge_needed(bytes) {
                self.cache.budget().force_charge(bytes);
            }
            self.charged.set(self.charged.get() + bytes);
            let up = adapt_field(&p.coarse, self.region, p.upsample, p.delta.as_deref());
            up.map(Arc::new)
                .map_err(|e| self.parent_error.borrow_mut().get_or_insert(e).clone())
                .ok()
        });
        made.as_deref()
    }
    fn fetch(&self, id: &str, r: Region) -> Result<Arc<Field>, NodeError> {
        let hit = self
            .declared
            .iter()
            .find(|(i, d, _)| i == id && d.contains_region(&r));
        match hit {
            None => Err(NodeError::Contract(format!(
                "fetch of `{id}` at {r:?} was not declared in input_regions"
            ))),
            Some((_, _, None)) => Err(NodeError::MissingInput(id.to_string())),
            Some((_, d, Some(f))) => {
                if *d == r && f.region == r {
                    Ok(f.clone())
                } else {
                    f.crop(&r).map(Arc::new)
                }
            }
        }
    }
    fn resource(&self, id: ResourceId) -> Option<Arc<Resource>> {
        self.resources.get(id)
    }
    fn wants(&self, output: &str) -> bool {
        self.spec.output(output).is_some()
    }
    fn apply_coarse(&mut self, c: &CoarseOutputs) -> Result<(), NodeError> {
        for (id, f) in &c.outputs {
            let spec = self
                .spec
                .output(id)
                .ok_or_else(|| NodeError::Contract(format!("undeclared output `{id}`")))?;
            let delta_in = match spec.upsample {
                Upsample::DeltaOf(i) => self.fields(i).first().map(|f| f.as_ref()),
                _ => None,
            };
            let up = upsample(f, self.region, spec.upsample, delta_in)?;
            self.outputs.insert(id.clone(), Data::from(up));
        }
        Ok(())
    }
    fn set_output(&mut self, id: &str, d: Data) {
        self.outputs.insert(id.to_string(), d);
    }
    fn stat(&mut self, key: &'static str, v: f64) {
        self.stats.push((key, v));
    }
    fn warn(&mut self, msg: String) {
        self.warnings.push(msg);
    }
    fn warn_unless_finer(&mut self, limit_px: f64, msg: String) {
        self.coarse_warnings.push((limit_px, msg));
    }
    fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
    fn cancel_handle(&self) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        Some(self.cancel.flag())
    }
    fn progress(&self, f: f32) {
        if let Some((p, node)) = self.progress {
            p.told(node, self.prepares, f);
        }
    }
    fn discard_outputs(&mut self) {
        self.outputs.clear();
    }
    fn eval_thread(&self) -> Option<ThreadId> {
        self.thread
    }
    fn try_alloc(&self, kind: FieldKind, region: Region, channels: u8) -> Result<Field, NodeError> {
        let bytes = region.pixel_count() * channels as u64 * BYTES_PER_SAMPLE;
        if self.cache.charge_needed(bytes) {
            self.charged.set(self.charged.get() + bytes);
            Ok(Field::with_channels(kind, region, channels))
        } else {
            self.failed_alloc.set(self.failed_alloc.get().max(bytes));
            Err(NodeError::OutOfBudget { bytes })
        }
    }
}

impl<'a> StepBackend<'a> {
    /// The context of step `st` before its inputs are bound.
    fn new(spec: &'static NodeSpec, st: &'a Step, run: RunCtx<'a>, cache: &'a Cache) -> Self {
        let opts = run.opts;
        StepBackend {
            spec,
            region: st.region,
            world: &opts.world,
            params: &st.params,
            seed: opts.world.seed,
            quality: opts.quality,
            level: st.level,
            fields: BTreeMap::new(),
            slots: BTreeMap::new(),
            paths: BTreeMap::new(),
            points: BTreeMap::new(),
            masks: BTreeMap::new(),
            declared: Vec::new(),
            coarse: BTreeMap::new(),
            parents: BTreeMap::new(),
            parent_error: RefCell::new(None),
            global: None,
            resources: &opts.resources,
            outputs: Outputs::new(),
            stats: Vec::new(),
            warnings: Vec::new(),
            coarse_warnings: Vec::new(),
            cancel: run.cancel,
            cache,
            charged: Cell::new(0),
            failed_alloc: Cell::new(0),
            thread: None,
            progress: run.progress.map(|p| (p, st.node)),
            prepares: matches!(st.kind, StepKind::Prepare),
        }
    }

    /// The check after `eval`: no allocation was refused, then [`StepBackend::validate`].
    fn check_finished(&self) -> Result<(), NodeError> {
        if self.failed_alloc.get() > 0 {
            Err(NodeError::OutOfBudget {
                bytes: self.failed_alloc.get(),
            })
        } else if let Some(e) = self.parent_error.borrow().as_ref() {
            Err(e.clone())
        } else {
            self.validate()
        }
    }

    /// Check the outputs (plan 2.4 step 5): declared, of the declared kind, fields exactly on
    /// the region, every output set.
    fn validate(&self) -> Result<(), NodeError> {
        for (id, d) in &self.outputs {
            let o = self
                .spec
                .output(id)
                .ok_or_else(|| NodeError::Contract(format!("undeclared output `{id}`")))?;
            if d.kind() != o.kind {
                return Err(NodeError::Contract(format!(
                    "output `{id}` is {:?}, declared {:?}",
                    d.kind(),
                    o.kind
                )));
            }
            if let Data::Field(f) = d
                && f.region != self.region
            {
                return Err(NodeError::Contract(format!(
                    "output `{id}` covers {:?}, not the region {:?}",
                    f.region, self.region
                )));
            }
        }
        for o in self.spec.outputs {
            if !self.outputs.contains_key(o.id) {
                return Err(NodeError::Contract(format!(
                    "wanted output `{}` was not set",
                    o.id
                )));
            }
        }
        Ok(())
    }
}

/// The coarsest halo fallback: 1/2^20 resolution. A halo still above the cap there means
/// `halo_m` is not finite or far too large.
const MAX_HALO_FALLBACK_FACTOR: u32 = 1 << 20;

/// The resolution factor of a halo node's fallback: the smallest k = 2, 4, 8, ... at which the
/// halo (`halo` at the pixel size `px * k`) fits in `cap` pixels.
fn halo_fallback_factor(
    px: f64,
    cap: u32,
    halo: impl Fn(f64) -> Result<u32, NodeError>,
) -> Result<u32, NodeError> {
    let mut k: u32 = 2;
    loop {
        match halo(px * k as f64)? {
            h if h <= cap => return Ok(k),
            _ if k < MAX_HALO_FALLBACK_FACTOR => k *= 2,
            h => {
                return Err(NodeError::Contract(format!(
                    "halo of {h} px at 1/{k} resolution: halo_m is not finite or too large"
                )));
            }
        }
    }
}

/// Run planner-time node code (`halo_m`, `align_px`, `input_regions`); a panic becomes
/// [`NodeError::Panic`].
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, NodeError> {
    guarded_result(|| Ok(f()))
}

/// A zero value of an output kind on a region (bypass).
fn zero_of(kind: crate::data::PortKind, r: Region) -> Data {
    match kind.field_kind() {
        Some(k) => Data::from(Field::new(k, r)),
        None => match kind {
            crate::data::PortKind::Path => Data::from(PathSet::default()),
            crate::data::PortKind::Points => Data::from(PointSet::default()),
            _ => Data::from(MaskSet::default()),
        },
    }
}

// ---------------------------------------------------------------------------------------------
// Executor
// ---------------------------------------------------------------------------------------------

/// A finished step held during a request. Pinned cache entries are unpinned on drop.
pub(crate) struct Slot<'c> {
    pub(crate) value: CacheValue,
    pub(crate) pinned: Option<(&'c Cache, CacheKey)>,
    pub(crate) _guard: Option<BudgetGuard>,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        if let Some((c, k)) = self.pinned.take() {
            c.unpin(&k);
        }
    }
}

/// Cache entries pinned by the pull pass; unpinned on drop unless a slot took them over.
struct PrePins<'c> {
    cache: &'c Cache,
    keys: Vec<Option<CacheKey>>,
}

impl Drop for PrePins<'_> {
    fn drop(&mut self) {
        for k in self.keys.iter().flatten() {
            self.cache.unpin(k);
        }
    }
}

pub(crate) enum StepFail {
    Node(NodeError),
    Replan,
    Strict(crate::gpu::types::GpuError),
}

fn outputs_of<'s>(slots: &'s [Option<Slot>], s: &SourceRef) -> Option<&'s Data> {
    slot_outputs(slots, s.step)?.get(&s.port)
}

/// What every step of one request runs with: its options, cancel flag and backend snapshot.
#[derive(Clone, Copy)]
pub(crate) struct RunCtx<'a> {
    pub(crate) opts: &'a EvalOpts,
    pub(crate) cancel: &'a CancelToken,
    pub(crate) snap: &'a BackendSnapshot,
    pub(crate) progress: Option<&'a NodeProgress>,
}

impl RunCtx<'_> {
    /// False when the request bypasses the cache.
    pub(crate) fn use_cache(&self) -> bool {
        !self.opts.bypass_cache
    }

    /// Step `st` does not run: a node before it failed.
    pub(crate) fn blocked(&self, st: &Step) {
        if let Some(p) = self.progress.filter(|_| is_node_work(st)) {
            p.failed(st.node);
        }
    }
}

/// The per-step state of the reference executor during one request.
struct ReferenceState<'c> {
    /// The value of each finished step, until its last consumer has run.
    slots: Vec<Option<Slot<'c>>>,
    /// The node whose error a step carries: its own on failure, an upstream one when blocked.
    failed: Vec<Option<NodeId>>,
    /// The first error of each failed node.
    errors: BTreeMap<NodeId, NodeError>,
}

/// The pull pass of both executors. It walks the steps from the last to the first, starting at
/// `targets`. A needed step that is stored (`stored_key` gives its key) and found in the cache is
/// pinned now and needs none of its inputs; any other needed step needs every step in `deps`.
/// Returns which steps are needed and the keys this pass pinned; the caller gives every pin back.
pub(crate) fn pull_pass(
    count: usize,
    targets: impl IntoIterator<Item = usize>,
    stored_key: impl Fn(usize) -> Option<CacheKey>,
    deps: impl Fn(usize) -> Vec<usize>,
    cache: &Cache,
    use_cache: bool,
) -> (Vec<bool>, Vec<Option<CacheKey>>) {
    let mut needed = vec![false; count];
    for t in targets {
        needed[t] = true;
    }
    let mut pinned = vec![None; count];
    for i in (0..count).rev() {
        if !needed[i] {
            continue;
        }
        if let Some(key) = stored_key(i)
            && use_cache
            && cache.pin(&key)
        {
            pinned[i] = Some(key);
            continue;
        }
        for d in deps(i) {
            needed[d] = true;
        }
    }
    // The stored inputs of a stored step are results of this graph too: they are in use.
    if use_cache {
        cache.touch_all((0..count).filter(|i| !needed[*i]).filter_map(stored_key));
    }
    (needed, pinned)
}

/// The error of a request whose target node `target` carries the failure of node `origin`: the
/// node's own error when it failed itself, else [`EvalError::Blocked`].
pub(crate) fn target_error(
    target: NodeId,
    origin: NodeId,
    errors: &BTreeMap<NodeId, NodeError>,
) -> EvalError {
    match errors.get(&origin) {
        Some(e) if origin == target => EvalError::Node {
            node: origin,
            error: e.clone(),
        },
        _ => EvalError::Blocked {
            node: target,
            by: origin,
        },
    }
}

/// Mark step `i` and every step after it cancelled; returns the error that ends the request.
fn cancel_rest(plan: &Plan, i: StepId, report: &mut EvalReport) -> EvalError {
    for s in &plan.steps[i..] {
        report.set_status(s.node, NodeStatus::Cancelled);
    }
    EvalError::Cancelled
}

/// Count down the consumers of a finished step's inputs; drop the value of an input whose last
/// consumer has run (the values of the root steps, the result, are kept).
fn release_consumed_inputs(
    deps: &[StepId],
    remaining: &mut [usize],
    slots: &mut [Option<Slot>],
    plan: &Plan,
) {
    for &d in deps {
        remaining[d] = remaining[d].saturating_sub(1);
        if remaining[d] == 0 && !plan.is_root(d) {
            slots[d] = None;
        }
    }
}

/// The outputs held for `step`, if it has finished with outputs.
fn slot_outputs<'s>(slots: &'s [Option<Slot>], step: StepId) -> Option<&'s Arc<Outputs>> {
    slots.get(step)?.as_ref()?.value.as_outputs()
}

/// The result of root step `step` (output `port`) after a run: its outputs, or the error of
/// the node it failed with or was blocked by.
fn root_result(
    plan: &Plan,
    step: StepId,
    port: &str,
    state: &ReferenceState,
) -> Result<Arc<Outputs>, EvalError> {
    let node = plan.steps[step].node;
    if let Some(origin) = state.failed[step] {
        return Err(target_error(node, origin, &state.errors));
    }
    slot_outputs(&state.slots, step)
        .cloned()
        .ok_or_else(|| EvalError::NoOutput {
            node,
            port: port.to_string(),
        })
}

/// Output `port.port` of a finished step's outputs.
fn output_port(outputs: &Outputs, port: &PortRef) -> Result<Data, EvalError> {
    outputs
        .get(&port.port)
        .cloned()
        .ok_or_else(|| EvalError::NoOutput {
            node: port.node,
            port: port.port.clone(),
        })
}

fn unknown_type() -> StepFail {
    StepFail::Node(NodeError::Contract("unknown type".into()))
}

fn missing_input(s: &SourceRef) -> StepFail {
    StepFail::Node(NodeError::MissingInput(format!(
        "output `{}` of the upstream node",
        s.port
    )))
}

/// A resample step: adapt the outputs of step `source` to `region`. Outputs with a `DeltaOf`
/// rule read their named input from `delta`.
fn run_resample_step(
    spec: &NodeSpec,
    region: Region,
    source: StepId,
    mode: AdaptMode,
    delta: &[(String, SourceRef)],
    slots: &[Option<Slot>],
) -> Result<CacheValue, StepFail> {
    let src = slot_outputs(slots, source)
        .ok_or_else(|| StepFail::Node(NodeError::Failed("resample source".into())))?;
    let mut d = BTreeMap::new();
    for (o, s) in delta {
        if let Some(f) = outputs_of(slots, s).and_then(Data::as_field) {
            d.insert(o.clone(), f.clone());
        }
    }
    adapt_outputs(spec, src, region, mode, &d)
        .map(|o| CacheValue::Outputs(Arc::new(o)))
        .map_err(StepFail::Node)
}

/// The ports of a node that hands masks on: its masks input and its masks output. A bypassed node
/// passes them through too, or the nodes after it lose the masks of all nodes before it.
fn bypass_masks(spec: &NodeSpec) -> Option<(&'static str, &'static str)> {
    let input = spec.inputs.iter().find(|i| i.kind == PortKind::Masks)?.id;
    let output = spec.outputs.iter().find(|o| o.kind == PortKind::Masks)?.id;
    let pair = (input, output);
    (spec.primary != Some(pair)).then_some(pair)
}

/// A bypassed step: zero outputs, except the primary output, which passes the primary input
/// through (cropped to the step's region), and the masks ([`bypass_masks`]).
fn run_bypass_step(
    spec: &NodeSpec,
    st: &Step,
    slots: &[Option<Slot>],
) -> Result<CacheValue, StepFail> {
    let mut out = Outputs::new();
    for o in spec.outputs {
        out.insert(o.id.to_string(), zero_of(o.kind, st.region));
    }
    for (input, pout) in spec.primary.into_iter().chain(bypass_masks(spec)) {
        let bind = st.inputs.iter().find(|b| b.input == input);
        let Some(s) = bind.and_then(|b| b.sources.first()) else {
            continue;
        };
        let d = outputs_of(slots, s).ok_or_else(|| missing_input(s))?;
        let d = match d {
            Data::Field(f) if f.region != st.region => {
                Data::from(f.crop(&st.region).map_err(StepFail::Node)?)
            }
            other => other.clone(),
        };
        out.insert(pout.to_string(), d);
    }
    Ok(CacheValue::Outputs(Arc::new(out)))
}

/// Bind the inputs of a step from the values of their sources. The first request of an input
/// binds its data; every request is declared with its region and first field.
fn bind_inputs(b: &mut StepBackend, st: &Step, slots: &[Option<Slot>]) -> Result<(), StepFail> {
    for bind in &st.inputs {
        let first_req = !b.declared.iter().any(|(id, _, _)| *id == bind.input);
        let mut first_field = None;
        for (s, slot) in bind.sources.iter().zip(&bind.slots) {
            let d = outputs_of(slots, s).ok_or_else(|| missing_input(s))?;
            match d {
                Data::Field(f) => {
                    if first_field.is_none() {
                        first_field = Some(f.clone());
                    }
                    if first_req {
                        b.fields
                            .entry(bind.input.clone())
                            .or_default()
                            .push(f.clone());
                        b.slots.entry(bind.input.clone()).or_default().push(*slot);
                    }
                }
                Data::Paths(p) if first_req => {
                    b.paths
                        .entry(bind.input.clone())
                        .or_insert_with(|| p.clone());
                }
                Data::Points(p) if first_req => {
                    b.points
                        .entry(bind.input.clone())
                        .or_insert_with(|| p.clone());
                }
                Data::Masks(m) if first_req => {
                    b.masks
                        .entry(bind.input.clone())
                        .or_insert_with(|| m.clone());
                }
                _ => {}
            }
        }
        b.declared
            .push((bind.input.clone(), bind.region, first_field));
    }
    Ok(())
}

/// Bind the context of a step: its coarse inputs, the global state of an eval step, and the
/// outputs of its parent level ([`ParentLayer`]).
fn bind_context(
    b: &mut StepBackend,
    spec: &NodeSpec,
    st: &Step,
    slots: &[Option<Slot>],
) -> Result<(), StepFail> {
    for (id, s) in &st.coarse {
        if let Some(f) = outputs_of(slots, s).and_then(Data::as_field) {
            b.coarse.insert(id.clone(), f.clone());
        }
    }
    if let Some(gs) = st.global
        && matches!(st.kind, StepKind::Eval)
    {
        b.global = slots
            .get(gs)
            .and_then(|s| s.as_ref())
            .and_then(|s| s.value.as_state())
            .cloned();
    }
    let Some(parent_outputs) = st.parent.and_then(|p| slot_outputs(slots, p)).cloned() else {
        return Ok(());
    };
    for o in spec.outputs {
        if let Some(Data::Field(f)) = parent_outputs.get(o.id) {
            let delta = match o.upsample {
                Upsample::DeltaOf(inp) => b.fields(inp).first().cloned(),
                _ => None,
            };
            let parent = ParentLayer {
                coarse: f.clone(),
                upsample: o.upsample,
                delta,
                layer: OnceCell::new(),
            };
            b.parents.insert(o.id.to_string(), parent);
        }
    }
    Ok(())
}

/// The Output-adjust group of the step (HL18), on the node's adjusted height output. Runs
/// before the mask blend, so the mask limits the adjusted result.
fn apply_output_adjust(spec: &NodeSpec, st: &Step, b: &mut StepBackend) -> Result<(), StepFail> {
    let (Some(a), Some(port)) = (&st.adjust, adjust::adjusted_output(spec)) else {
        return Ok(());
    };
    let Some(Data::Field(out)) = b.outputs.get(port) else {
        return Ok(());
    };
    let input = adjust::mix_input(spec).and_then(|i| b.fields(i).first().cloned());
    let adjusted = a
        .apply(out, input.as_deref(), b.world.height_range)
        .map_err(StepFail::Node)?;
    b.outputs.insert(port.to_string(), Data::from(adjusted));
    Ok(())
}

/// The mask blend of a maskable node (plan 2.4 step 6): blend the primary output with the
/// primary input through the mask and strength of the step.
fn apply_mask_blend(
    spec: &NodeSpec,
    st: &Step,
    slots: &[Option<Slot>],
    b: &mut StepBackend,
) -> Result<(), StepFail> {
    let Some((pin, pout)) = spec.primary else {
        return Ok(());
    };
    if !spec.maskable {
        return Ok(());
    }
    let mask = st
        .mask
        .as_ref()
        .and_then(|s| outputs_of(slots, s))
        .and_then(Data::as_field)
        .cloned();
    let has_mask = st.mask.is_some();
    // Without a ground there is nothing to blend with: the mask changes nothing.
    let no_wire = |i: &InputBinding| i.input == pin && i.sources.is_empty();
    if has_mask && st.level.is_final && st.inputs.iter().any(no_wire) {
        let label = spec.input(pin).map_or(pin, |i| i.label);
        b.warnings
            .push(format!("Mask has no effect, because {label} has no wire."));
    }
    let prim = b.fields(pin).first().cloned();
    if !mask_blend::is_identity(has_mask, st.strength)
        && let (Some(a), Some(Data::Field(o))) = (prim, b.outputs.get(pout))
    {
        if has_mask && mask.is_none() {
            return Err(StepFail::Node(NodeError::MissingInput(MASK_PORT.into())));
        }
        let bl = mask_blend::blend(&a, o, mask.as_deref(), st.strength).map_err(StepFail::Node)?;
        b.outputs.insert(pout.to_string(), Data::from(bl));
    }
    Ok(())
}

/// The evaluator: registry, cache and budget, plus evaluation pools for `EvalOpts::threads`.
pub struct Engine {
    reg: Arc<Registry>,
    cache: Arc<Cache>,
    pools: Mutex<BTreeMap<u32, Arc<EvalPool>>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("nodes", &self.reg.len())
            .field("cache", &self.cache)
            .finish()
    }
}

impl Engine {
    /// An engine over `reg` whose cache charges `budget`.
    pub fn new(reg: Arc<Registry>, budget: Budget) -> Self {
        Self {
            reg,
            cache: Arc::new(Cache::new(budget)),
            pools: Mutex::new(BTreeMap::new()),
        }
    }

    /// Uses `pool` for requests of `pool.threads()` threads instead of creating a pool of its
    /// own, so a process (the CLI, the app) keeps one evaluation pool made from its thread plan
    /// (`EvalPool::for_plan`) and can hand the same pool to the GPU executor for kernels' CPU
    /// parts. Replaces an earlier pool of that size.
    pub fn with_pool(self, pool: Arc<EvalPool>) -> Self {
        self.pools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(pool.threads(), pool);
        self
    }

    /// The evaluation pool of `threads` threads (at least 1) this engine uses: the one given to
    /// [`Engine::with_pool`], or one it creates on first use (named `terrane-eval-N`) and keeps.
    pub fn pool_for(&self, threads: u32) -> Result<Arc<EvalPool>, EvalError> {
        self.pool(threads)
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.reg
    }

    pub fn cache(&self) -> &Arc<Cache> {
        &self.cache
    }

    pub fn budget(&self) -> &Budget {
        self.cache.budget()
    }

    /// The shrink call: evict unpinned cache entries until the cache holds at most `bytes`
    /// (the app calls it with 1 GB before it starts a build child). Returns the bytes freed.
    pub fn shrink(&self, bytes: u64) -> u64 {
        self.cache.shrink_to(bytes)
    }

    /// The backend snapshot of a request: the GPU setup of `opts` and `opts.largest_job`
    /// (the region when unset) as the largest job.
    pub fn snapshot(opts: &EvalOpts, region: Region) -> BackendSnapshot {
        let largest = opts.largest_job.unwrap_or(JobSize::new(region.w, region.h));
        BackendSnapshot::take(opts.compute.as_ref(), largest)
    }

    pub(crate) fn pool(&self, threads: u32) -> Result<Arc<EvalPool>, EvalError> {
        let threads = threads.max(1);
        let mut g = self.pools.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = g.get(&threads) {
            return Ok(p.clone());
        }
        let p = Arc::new(
            EvalPool::new(EVAL_PREFIX, threads.max(1), 0)
                .map_err(|e| EvalError::Threads(e.to_string()))?,
        );
        g.insert(threads, p.clone());
        Ok(p)
    }

    /// Run `f` in the pool of `opts.threads` (or on the caller's pool).
    fn in_pool<R: Send>(
        &self,
        opts: &EvalOpts,
        f: impl FnOnce() -> R + Send,
    ) -> Result<R, EvalError> {
        match opts.threads {
            None => Ok(f()),
            Some(n) => Ok(self.pool(n)?.install(f)),
        }
    }

    /// Plan a request with a fresh backend snapshot (pure; see the module documentation).
    pub fn plan(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        region: Region,
        opts: &EvalOpts,
    ) -> Result<Plan, EvalError> {
        let snap = Self::snapshot(opts, region);
        self.in_pool(opts, || self.plan_with(g, target, region, opts, &snap))?
    }

    /// The memory that a direct request of `target` and `companions` must have.
    pub fn need(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        companions: &[PortRef],
        region: Region,
        opts: &EvalOpts,
    ) -> Result<PlanNeed, EvalError> {
        let snap = Self::snapshot(opts, region);
        let plan = self.in_pool(opts, || {
            self.plan_with_companions(g, target, companions, region, opts, &snap)
        })??;
        Ok(plan_need(&self.reg, &plan.0, &[]))
    }

    /// Plan a request against a given backend snapshot.
    pub fn plan_with(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        region: Region,
        opts: &EvalOpts,
        snap: &BackendSnapshot,
    ) -> Result<Plan, EvalError> {
        self.plan_with_companions(g, target, &[], region, opts, snap)
            .map(|(plan, _)| plan)
    }

    /// Plan a request of `target` and of further outputs `companions` on the same region, as
    /// one plan with several roots: a step that both need is planned once ([`Plan::roots`]).
    /// The second value gives, per companion, its index in `Plan::roots`, or the error that
    /// kept it out of the plan (a companion never fails the target).
    pub fn plan_with_companions(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        companions: &[PortRef],
        region: Region,
        opts: &EvalOpts,
        snap: &BackendSnapshot,
    ) -> Result<(Plan, Vec<Result<usize, EvalError>>), EvalError> {
        let mut p = self.planner(g, opts, snap);
        self.plan_roots(&mut p, target, companions, region)
    }

    fn planner<'a>(
        &'a self,
        g: &'a GraphSnapshot,
        opts: &'a EvalOpts,
        snap: &'a BackendSnapshot,
    ) -> Planner<'a> {
        Planner {
            reg: &self.reg,
            g,
            opts,
            snap,
            world_bytes: serde_json::to_vec(&opts.world).unwrap_or_default(),
            steps: Vec::new(),
            by_key: HashMap::new(),
            visiting: Vec::new(),
            notices: Vec::new(),
            budget_limit: self.budget().set_limit_value(),
            target_nodes: Vec::new(),
            planning_companions: false,
            companions_follow: false,
            view: Region::on_grid(1.0, 0, 0, 0, 0),
            planned: HashMap::new(),
            #[cfg(test)]
            walks: 0,
            #[cfg(test)]
            forget: false,
        }
    }

    fn plan_roots(
        &self,
        p: &mut Planner<'_>,
        target: &PortRef,
        companions: &[PortRef],
        region: Region,
    ) -> Result<(Plan, Vec<Result<usize, EvalError>>), EvalError> {
        let (g, opts) = (p.g, p.opts);
        if region.is_empty() {
            return Err(EvalError::BadRegion(region));
        }
        self.check_output(g, target)?;
        p.companions_follow = !companions.is_empty();
        let t = p.node_at(target.node, region, Flags::NORMAL)?;
        p.planning_companions = true;
        p.view = region;
        let mut roots = Vec::new();
        let mut slots = Vec::with_capacity(companions.len());
        for c in companions {
            let planned = self
                .check_output(g, c)
                .and_then(|()| p.node_at(c.node, region, Flags::NORMAL));
            slots.push(planned.map(|step| {
                roots.push((step, c.port.clone()));
                roots.len() - 1
            }));
        }
        let mut plan = Plan {
            steps: std::mem::take(&mut p.steps),
            target: t,
            port: target.port.clone(),
            region,
            notices: std::mem::take(&mut p.notices),
            fused: Vec::new(),
            roots,
        };
        if opts.fuse {
            let reg = &self.reg;
            fuse(&mut plan, &|ty: &str| reg.spec(ty).map(|s| s.locality));
        }
        Ok((plan, slots))
    }

    /// `Ok` when node `port.node` exists and, for a known type, has the output `port.port`.
    fn check_output(&self, g: &GraphSnapshot, port: &PortRef) -> Result<(), EvalError> {
        let doc = g.node(port.node).ok_or(EvalError::NoNode(port.node))?;
        match self.reg.spec(&doc.type_id) {
            Some(spec) if spec.output(&port.port).is_none() => Err(EvalError::NoOutput {
                node: port.node,
                port: port.port.clone(),
            }),
            _ => Ok(()),
        }
    }

    /// Plan and execute, with a re-plan after a failed GPU attempt.
    pub fn evaluate(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        region: Region,
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> Result<Data, EvalError> {
        self.evaluate_full(g, target, region, opts, cancel).result
    }

    /// [`Engine::evaluate`] with the report (status per node, timings, notices).
    pub fn evaluate_full(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        region: Region,
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> EvalOutcome {
        self.evaluate_with_also(g, target, &[], region, opts, cancel)
            .0
    }

    /// [`Engine::evaluate_full`] that also returns the outputs `also` of the target node from the
    /// same run (the node runs once; HA1: the viewport's water depth next to the viewed
    /// height). An output in `also` that the node does not have, or that failed, is left out.
    pub fn evaluate_with_also(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        also: &[String],
        region: Region,
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> (EvalOutcome, Vec<(String, Data)>) {
        let (outcome, extra, _) =
            self.evaluate_with_companions(g, target, also, &[], region, opts, cancel);
        (outcome, extra)
    }

    /// [`Engine::evaluate_with_also`] that also evaluates the outputs `companions` of other
    /// nodes on the same region, in the same run: one plan with several roots, so a node that
    /// the target and a companion both need runs once, and one cancel token stops all of them
    /// (the viewport's colour next to the viewed height). The target's result does not depend
    /// on the companions: with none, this is [`Engine::evaluate_with_also`]. A companion that
    /// cannot be planned or that fails has its own error and never fails the target.
    #[allow(clippy::too_many_arguments)] // one request: graph, outputs, region, options, cancel
    pub fn evaluate_with_companions(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        also: &[String],
        companions: &[PortRef],
        region: Region,
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> CompanionOutcome {
        let out = self.evaluate_outputs(g, target, companions, region, opts, cancel);
        let mut extra = Vec::new();
        let result = out.result.target.and_then(|o| {
            for p in also {
                if *p != target.port
                    && let Some(d) = o.get(p)
                {
                    extra.push((p.clone(), d.clone()));
                }
            }
            output_port(&o, target)
        });
        let companions = companions
            .iter()
            .zip(out.result.companions)
            .map(|(c, r)| (c.clone(), r.and_then(|o| output_port(&o, c))))
            .collect();
        (
            EvalOutcome {
                result,
                report: out.report,
            },
            extra,
            companions,
        )
    }

    /// Plan and execute; the result is every output of the target step and of each companion.
    fn evaluate_outputs(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        companions: &[PortRef],
        region: Region,
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> OutputsOutcome {
        let _work = self.cache().work();
        let t0 = Instant::now();
        let snap = Self::snapshot(opts, region);
        let count = companions.len();
        let r = self.in_pool(opts, || {
            let mut report = EvalReport::default();
            for _ in 0..=MAX_REPLANS {
                let (plan, slots) =
                    match self.plan_with_companions(g, target, companions, region, opts, &snap) {
                        Ok(p) => p,
                        Err(e) => {
                            return OutputsOutcome {
                                result: RootOutputs::failed(e, count),
                                report,
                            };
                        }
                    };
                match self.run_outputs(&plan, opts, cancel, &snap, &mut report) {
                    Some(run) => {
                        let result = RootOutputs {
                            target: run.target,
                            companions: slots
                                .into_iter()
                                .map(|s| s.and_then(|i| run.companions[i].clone()))
                                .collect(),
                        };
                        return OutputsOutcome { result, report };
                    }
                    None => report.replans += 1,
                }
            }
            let error = EvalError::Node {
                node: target.node,
                error: NodeError::Failed("too many GPU re-plans".into()),
            };
            OutputsOutcome {
                result: RootOutputs::failed(error, count),
                report,
            }
        });
        let mut out = r.unwrap_or_else(|e| OutputsOutcome {
            result: RootOutputs::failed(e, count),
            report: EvalReport::default(),
        });
        out.report.total = t0.elapsed();
        out
    }

    /// Execute a plan once with the sequential reference executor. A failed GPU attempt ends
    /// the run with an error asking for a re-plan (use [`Engine::evaluate_full`] to re-plan).
    pub fn execute(&self, plan: &Plan, opts: &EvalOpts, cancel: &CancelToken) -> EvalOutcome {
        let t0 = Instant::now();
        let snap = Self::snapshot(opts, plan.region);
        let r = self.in_pool(opts, || {
            let mut report = EvalReport::default();
            let result = self
                .run(plan, opts, cancel, &snap, &mut report)
                .unwrap_or_else(|| {
                    Err(EvalError::Node {
                        node: plan.steps[plan.target].node,
                        error: NodeError::Failed("a GPU attempt failed; plan again".into()),
                    })
                });
            EvalOutcome { result, report }
        });
        let mut out = r.unwrap_or_else(|e| EvalOutcome {
            result: Err(e),
            report: EvalReport::default(),
        });
        out.report.total = t0.elapsed();
        out
    }

    /// The reference executor. `None` = a GPU attempt failed and the request must be planned
    /// again.
    fn run(
        &self,
        plan: &Plan,
        opts: &EvalOpts,
        cancel: &CancelToken,
        snap: &BackendSnapshot,
        report: &mut EvalReport,
    ) -> Option<Result<Data, EvalError>> {
        let target = PortRef::new(plan.steps[plan.target].node, &plan.port);
        self.run_outputs(plan, opts, cancel, snap, report)
            .map(|r| r.target.and_then(|o| output_port(&o, &target)))
    }

    /// [`Engine::run`] returning every output of the target step and of each root step
    /// ([`Plan::roots`], in order).
    fn run_outputs(
        &self,
        plan: &Plan,
        opts: &EvalOpts,
        cancel: &CancelToken,
        snap: &BackendSnapshot,
        report: &mut EvalReport,
    ) -> Option<RootOutputs> {
        report.notices.extend(plan.notices.iter().cloned());
        for st in &plan.steps {
            if matches!(st.kind, StepKind::Eval) {
                report.note_px(st.node, st.region.px);
            }
        }
        let n = plan.steps.len();
        let consumers = plan.consumers();
        let roots = plan.roots.iter().map(|(step, _)| *step);
        let (needed, keys) = pull_pass(
            n,
            std::iter::once(plan.target).chain(roots),
            |i| plan.steps[i].store.then_some(plan.steps[i].key),
            |i| plan.steps[i].deps(),
            &self.cache,
            !opts.bypass_cache,
        );
        // The pinned entries of the pull pass stay until they are used.
        let mut pre = PrePins {
            cache: &self.cache,
            keys,
        };
        let runs = |j: usize, pre: &PrePins| needed[j] && pre.keys[j].is_none();
        let progress = opts.progress.as_ref().map(|hook| {
            let steps = plan.steps.iter().enumerate();
            hook.begin(steps.filter(|(i, _)| runs(*i, &pre)).map(|(_, st)| st))
        });
        let run = RunCtx {
            opts,
            cancel,
            snap,
            progress: progress.as_deref(),
        };
        let mut remaining: Vec<usize> = consumers
            .iter()
            .map(|c| c.iter().filter(|j| runs(**j, &pre)).count())
            .collect();
        let mut state = ReferenceState {
            slots: (0..n).map(|_| None).collect(),
            failed: vec![None; n],
            errors: BTreeMap::new(),
        };
        for (i, st) in plan.steps.iter().enumerate() {
            if !needed[i] {
                report.set_status(st.node, NodeStatus::Cached);
                continue;
            }
            let mut prepinned = pre.keys[i].take();
            let was_pre = prepinned.is_some();
            if cancel.is_cancelled() {
                if let Some(k) = prepinned {
                    self.cache.unpin(&k);
                }
                let error = cancel_rest(plan, i, report);
                return Some(RootOutputs::failed(error, plan.roots.len()));
            }
            let deps = st.deps();
            if let Some(origin) = deps.iter().find_map(|d| state.failed[*d]) {
                state.failed[i] = Some(origin);
                report.set_status(st.node, NodeStatus::Blocked(origin));
                run.blocked(st);
            } else if let Err(end) =
                self.run_ready_step(plan, i, &mut prepinned, &mut state, run, report)
            {
                return end.map(|error| RootOutputs::failed(error, plan.roots.len()));
            }
            if let Some(k) = prepinned {
                // The entry vanished or the step failed: give the pin back.
                self.cache.unpin(&k);
            }
            if was_pre {
                continue; // a cache hit of the pull pass read none of its inputs
            }
            release_consumed_inputs(&deps, &mut remaining, &mut state.slots, plan);
        }
        Some(RootOutputs {
            target: root_result(plan, plan.target, &plan.port, &state),
            companions: plan
                .roots
                .iter()
                .map(|(step, port)| root_result(plan, *step, port, &state))
                .collect(),
        })
    }

    /// Take needed step `i`, whose inputs are all present, from the cache (when the pull pass
    /// pinned it) or run it, and keep its value in `state.slots[i]`. A node error marks the step
    /// failed. `Err` ends the request with the given error (`None`: plan again).
    fn run_ready_step<'c>(
        &'c self,
        plan: &Plan,
        i: StepId,
        prepinned: &mut Option<CacheKey>,
        state: &mut ReferenceState<'c>,
        run: RunCtx<'_>,
        report: &mut EvalReport,
    ) -> Result<(), Option<EvalError>> {
        let st = &plan.steps[i];
        let t = Instant::now();
        let hit = if prepinned.is_some() {
            self.cache.get(&st.key)
        } else {
            None
        };
        let cached = hit.is_some();
        if !cached && let Some(k) = prepinned.take() {
            self.cache.unpin(&k);
        }
        let value = match hit {
            Some(v) => Ok(v),
            None => self.run_step(plan, i, &state.slots, run, report),
        };
        match value {
            Ok(v) => {
                if cached {
                    if let CacheValue::State(_, messages) = &v {
                        report.repeat(st.node, messages);
                    }
                    report.cache_hits += 1;
                    if plan.steps[i].backend.is_gpu() {
                        report.gpu_cache_hits += 1;
                    }
                } else {
                    report.computed += 1;
                }
                let hit_pin = if cached { prepinned.take() } else { None };
                let slot = self.hold_value(st, v, cached, hit_pin, run.use_cache(), t.elapsed());
                report.set_status(
                    st.node,
                    if cached {
                        NodeStatus::Cached
                    } else {
                        NodeStatus::Done
                    },
                );
                report.timings.push(StepTiming {
                    step: i,
                    node: st.node,
                    what: st.kind.name(),
                    region: st.region,
                    cached,
                    time: t.elapsed(),
                });
                state.slots[i] = Some(slot);
                Ok(())
            }
            Err(StepFail::Replan) => Err(None),
            Err(StepFail::Strict(error)) => Err(Some(EvalError::Gpu {
                node: st.node,
                error,
            })),
            Err(StepFail::Node(e)) if e.is_cancelled() || run.cancel.is_cancelled() => {
                Err(Some(cancel_rest(plan, i, report)))
            }
            Err(StepFail::Node(e)) => {
                state.failed[i] = Some(st.node);
                report.set_failed(st.node, e.clone(), st.region);
                state.errors.entry(st.node).or_insert(e);
                Ok(())
            }
        }
    }

    /// Hold a finished step's value for the rest of the request. A cache hit keeps the pin of
    /// the pull pass (`hit_pin`); a computed stored step goes into the cache and is pinned; any
    /// other value is charged to the budget.
    fn hold_value(
        &self,
        st: &Step,
        value: CacheValue,
        cached: bool,
        hit_pin: Option<CacheKey>,
        use_cache: bool,
        cost: Duration,
    ) -> Slot<'_> {
        if cached {
            return Slot {
                value,
                pinned: hit_pin.map(|k| (self.cache.as_ref(), k)),
                _guard: None,
            };
        }
        if st.store && use_cache && self.cache.insert_pinned(st.key, value.clone()) {
            self.cache.set_cost(&st.key, cost);
            return Slot {
                value,
                pinned: Some((self.cache.as_ref(), st.key)),
                _guard: None,
            };
        }
        let guard = self.budget().force_guard(value.bytes());
        Slot {
            value,
            pinned: None,
            _guard: Some(guard),
        }
    }

    /// Run step `i` of `plan` from the values of its inputs in `slots` (the reference code that
    /// both executors use): the special kinds, then input binding, then `prepare` or the GPU
    /// attempt and `eval` under `catch_unwind`, validation and the mask blend. It tells the
    /// request's progress when the step starts and ends.
    pub(crate) fn run_step(
        &self,
        plan: &Plan,
        i: StepId,
        slots: &[Option<Slot>],
        run: RunCtx<'_>,
        report: &mut EvalReport,
    ) -> Result<CacheValue, StepFail> {
        let st = &plan.steps[i];
        let Some(progress) = run.progress.filter(|_| is_node_work(st)) else {
            return self.run_step_inner(st, slots, run, report);
        };
        progress.start(st.node, matches!(st.kind, StepKind::Prepare));
        let r = self.run_step_inner(st, slots, run, report);
        match &r {
            Ok(_) => progress.step_done(st.node),
            Err(StepFail::Node(e)) if e.is_cancelled() || run.cancel.is_cancelled() => {}
            Err(StepFail::Node(_) | StepFail::Strict(_)) => progress.failed(st.node),
            // the request is planned again
            Err(StepFail::Replan) => {}
        }
        progress.stop(st.node);
        r
    }

    fn run_step_inner(
        &self,
        st: &Step,
        slots: &[Option<Slot>],
        run: RunCtx<'_>,
        report: &mut EvalReport,
    ) -> Result<CacheValue, StepFail> {
        let spec = match &st.kind {
            StepKind::Invalid(e) => return Err(StepFail::Node(e.clone())),
            _ => self.reg.spec(&st.type_id).ok_or_else(unknown_type)?,
        };
        match &st.kind {
            StepKind::Resample {
                source,
                mode,
                delta,
            } => return run_resample_step(spec, st.region, *source, *mode, delta, slots),
            StepKind::Bypass => return run_bypass_step(spec, st, slots),
            _ => {}
        }
        let node = self
            .reg
            .get(&st.type_id)
            .cloned()
            .ok_or_else(unknown_type)?;
        let mut b = StepBackend::new(spec, st, run, &self.cache);
        bind_inputs(&mut b, st, slots)?;
        bind_context(&mut b, spec, st, slots)?;
        if st.kind == StepKind::Prepare {
            return self.run_prepare(&*node, st, &mut b, report);
        }
        // Eval: GPU attempt first when planned.
        b.thread = Some(std::thread::current().id());
        let done_on_gpu = self.try_gpu(spec, st, run.snap, &mut b, report)?;
        let r = if done_on_gpu {
            Ok(())
        } else {
            guarded_result(|| {
                let mut ctx = EvalCtx::new(&mut b);
                node.eval(&mut ctx)
            })
        };
        b.thread = None;
        self.release_charge(&b);
        if let Err(e) = r.and_then(|()| b.check_finished()) {
            b.discard_outputs();
            self.collect(st.node, &mut b, report);
            return Err(StepFail::Node(e));
        }
        apply_output_adjust(spec, st, &mut b)?;
        apply_mask_blend(spec, st, slots, &mut b)?;
        self.collect(st.node, &mut b, report);
        Ok(CacheValue::Outputs(Arc::new(std::mem::take(
            &mut b.outputs,
        ))))
    }

    /// Run a `prepare` step; its global state is the step's value.
    fn run_prepare(
        &self,
        node: &dyn Node,
        st: &Step,
        b: &mut StepBackend,
        report: &mut EvalReport,
    ) -> Result<CacheValue, StepFail> {
        b.thread = Some(std::thread::current().id());
        let r = guarded_result(|| {
            let mut ctx = PrepareCtx::new(&mut *b);
            node.prepare(&mut ctx)
        });
        self.release_charge(b);
        let messages = Messages {
            warnings: b.warnings.clone(),
            coarse_warnings: b.coarse_warnings.clone(),
            stats: b.stats.clone(),
        };
        self.collect(st.node, b, report);
        let s = r.map_err(StepFail::Node)?;
        if b.failed_alloc.get() > 0 {
            return Err(StepFail::Node(NodeError::OutOfBudget {
                bytes: b.failed_alloc.get(),
            }));
        }
        Ok(CacheValue::State(s, Arc::new(messages)))
    }

    /// The GPU attempt of a step planned on the GPU. `Ok(true)`: the kernel made the outputs;
    /// `Ok(false)`: run the CPU code. A failed attempt gives back the step's memory charge.
    fn try_gpu(
        &self,
        spec: &NodeSpec,
        st: &Step,
        snap: &BackendSnapshot,
        b: &mut StepBackend,
        report: &mut EvalReport,
    ) -> Result<bool, StepFail> {
        if !st.backend.is_gpu() {
            return Ok(false);
        }
        let (Some(setup), Some(kernel)) = (snap.setup(), snap.kernel(&st.type_id)) else {
            return Ok(false);
        };
        let reserve = reserve_bytes(spec, kernel.spec(), st.region, spec.outputs.len());
        let fail = match attempt(setup, kernel, spec, &mut *b, reserve) {
            AttemptOutcome::Done => return Ok(true),
            AttemptOutcome::Failed(n) => {
                self.release_charge(b);
                report.gpu_notices.push(n);
                return Err(StepFail::Replan);
            }
            AttemptOutcome::Strict(e) => StepFail::Strict(e),
            AttemptOutcome::Cancelled => StepFail::Node(NodeError::Cancelled),
        };
        self.release_charge(b);
        Err(fail)
    }

    /// Give back the budget a step's context charged for its allocations.
    fn release_charge(&self, b: &StepBackend) {
        self.budget().release(b.charged.get());
    }

    fn collect(&self, node: NodeId, b: &mut StepBackend, report: &mut EvalReport) {
        for w in b.warnings.drain(..) {
            report.warnings.push((node, w));
        }
        for (limit_px, w) in b.coarse_warnings.drain(..) {
            report.warn_unless_finer(node, limit_px, w);
        }
        for (k, v) in b.stats.drain(..) {
            report.stats.push((node, k, v));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::backend::MockExecutor;
    use crate::eval::mask_blend::STRENGTH_PARAM;
    use crate::gpu::cost::StaticCost;
    use crate::gpu::registry::GpuRegistry;
    use crate::gpu::types::{
        ComputePolicy, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuSetup, GpuTol,
        TolScale,
    };
    use crate::graph::{Edge, GraphDoc, NodeDoc};
    use crate::node::{InputPlan, SimState};
    use crate::params::{ParamKind, ParamSpec};
    use crate::spec::{InputSpec, OutputSpec};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    // ---- test nodes -------------------------------------------------------------------------

    static P_V: &[ParamSpec] = &[
        ParamSpec::float("v", "Value", -1e6, 1e6, 0.0),
        ParamSpec::float("slope", "Slope", -1e3, 1e3, 0.25),
    ];
    static CONST: NodeSpec = NodeSpec {
        params: P_V,
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.konst", "Const", "t")
    };
    /// Pointwise source: v + slope * (world x index) + 0.5 * slope * (world y index).
    struct Konst(Arc<AtomicUsize>);
    impl Node for Konst {
        fn spec(&self) -> &'static NodeSpec {
            &CONST
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let v = ctx.p().float32("v")?;
            let s = ctx.p().float32("slope")?;
            let [ox, oy] = ctx.world_px();
            let f = Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
                v + s * (ox + x as i64) as f32 + 0.5 * s * (oy + y as i64) as f32
            });
            ctx.set("height", f);
            Ok(())
        }
    }

    static P_K: &[ParamSpec] = &[ParamSpec::float("k", "Add", -1e6, 1e6, 1.0)];
    static ADD: NodeSpec = NodeSpec {
        params: P_K,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[
            OutputSpec::new("height", "Height", PortKind::Height),
            OutputSpec::new("aux", "Aux", PortKind::Mask),
        ],
        maskable: true,
        primary: Some(("a", "height")),
        ..NodeSpec::new("t.add", "Add", "t")
    };
    /// Pointwise: a + k; aux = 1.
    struct Add(Arc<AtomicUsize>);
    impl Node for Add {
        fn spec(&self) -> &'static NodeSpec {
            &ADD
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let k = ctx.p().float32("k")?;
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let mut o = a.crop(&ctx.region())?;
            for v in o.data_mut() {
                *v += k;
            }
            ctx.set("height", o);
            let aux = Field::filled(FieldKind::Mask, ctx.region(), 1.0);
            ctx.set("aux", aux);
            Ok(())
        }
    }

    static P_BLUR: &[ParamSpec] = &[
        ParamSpec::float("r", "Radius m", 0.0, 1e6, 2.0),
        ParamSpec::new(
            "align",
            "Align",
            ParamKind::Int {
                min: 1,
                max: 64,
                default: 8,
            },
        ),
    ];
    static BLUR: NodeSpec = NodeSpec {
        params: P_BLUR,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        locality: Locality::Halo,
        ..NodeSpec::new("t.blur", "Blur", "t")
    };
    /// Halo: box mean over a square of radius ceil(r/px); requires an aligned input region.
    struct Blur(Arc<AtomicUsize>);
    impl Node for Blur {
        fn spec(&self) -> &'static NodeSpec {
            &BLUR
        }
        fn halo_m(&self, p: &Params, _px: f64, _input: &str) -> f64 {
            p.float("r").unwrap_or(0.0)
        }
        fn align_px(&self, p: &Params) -> u32 {
            p.int("align").unwrap_or(1) as u32
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let al = self.align_px(ctx.p());
            if !a.region.is_aligned(al) {
                return Err(NodeError::Contract("input not aligned".into()));
            }
            let r = ctx.region();
            let rad = halo_px(ctx.p().float("r")?, r.px) as i64;
            let [ax, ay] = a
                .region
                .offset_of(&r)
                .ok_or(NodeError::Contract("no cover".into()))?;
            let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
                let mut s = 0.0f64;
                let mut n = 0.0f64;
                for dy in -rad..=rad {
                    for dx in -rad..=rad {
                        s += a.get_clamped(ax as i64 + x as i64 + dx, ay as i64 + y as i64 + dy, 0)
                            as f64;
                        n += 1.0;
                    }
                }
                (s / n) as f32
            });
            ctx.set("height", f);
            Ok(())
        }
    }

    static DBLUR: NodeSpec = NodeSpec {
        params: P_BLUR,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)
            .upsample(crate::spec::Upsample::DeltaOf("a"))],
        locality: Locality::Halo,
        ..NodeSpec::new("t.dblur", "Delta blur", "t")
    };
    /// [`Blur`] with a `DeltaOf("a")` output rule (for the Halo fallback's residual transfer).
    struct DBlur(Blur);
    impl Node for DBlur {
        fn spec(&self) -> &'static NodeSpec {
            &DBLUR
        }
        fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
            self.0.halo_m(p, px, input)
        }
        fn align_px(&self, p: &Params) -> u32 {
            self.0.align_px(p)
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            self.0.eval(ctx)
        }
    }

    static P_PULL: &[ParamSpec] = &[ParamSpec::new(
        "bad",
        "Bad",
        ParamKind::Bool { default: false },
    )];
    static PULL: NodeSpec = NodeSpec {
        params: P_PULL,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        locality: Locality::Pull,
        ..NodeSpec::new("t.pull", "Pull", "t")
    };
    /// Pull: the output pixel reads the input 3 px to the east.
    struct Pull;
    impl Node for Pull {
        fn spec(&self) -> &'static NodeSpec {
            &PULL
        }
        fn input_regions(&self, _p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
            let [x, y] = out.world_px();
            InputPlan::Explicit(vec![InputRequest {
                input: "a",
                region: Region::on_grid(out.px, x + 3, y, out.w, out.h),
                lod: 0,
            }])
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            let [x, y] = r.world_px();
            let shift = if ctx.p().bool("bad")? { 4 } else { 3 };
            let src = ctx.fetch("a", Region::on_grid(r.px, x + shift, y, r.w, r.h))?;
            let mut f = Field::new(FieldKind::Height, r);
            f.data_mut().copy_from_slice(src.data());
            ctx.set("height", f);
            Ok(())
        }
    }

    struct Mean(f64);
    impl SimState for Mean {
        fn bytes(&self) -> u64 {
            8
        }
    }
    type LevelLog = Arc<Mutex<Vec<(LevelInfo, bool, f64)>>>;
    static P_SIM: &[ParamSpec] = &[ParamSpec::float("gain", "Gain", 0.0, 10.0, 1.0)];
    static SIM: NodeSpec = NodeSpec {
        params: P_SIM,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        context_inputs: &["a"],
        locality: Locality::Global {
            base_res: 64,
            default_res: 256,
            max_res: 8192,
        },
        reads_parent: true,
        ..NodeSpec::new("t.sim", "Sim", "t")
    };
    /// Global: prepare = mean of the input; tile phase = input + mean (+ parent detail check).
    struct Sim {
        prepares: Arc<AtomicUsize>,
        evals: Arc<AtomicUsize>,
        levels: LevelLog,
    }
    impl Node for Sim {
        fn spec(&self) -> &'static NodeSpec {
            &SIM
        }
        fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
            self.prepares.fetch_add(1, Ordering::SeqCst);
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let m = a.data().iter().map(|v| *v as f64).sum::<f64>() / a.data().len() as f64;
            Ok(GlobalState::new(Mean(m)))
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            self.evals.fetch_add(1, Ordering::SeqCst);
            let m = ctx
                .global::<Mean>()
                .ok_or(NodeError::Contract("no state".into()))?
                .0;
            let has_parent = ctx.parent("height").is_some();
            let has_coarse = ctx.coarse("a").is_some();
            if !has_coarse {
                return Err(NodeError::Contract("no coarse input".into()));
            }
            self.levels
                .lock()
                .unwrap()
                .push((ctx.level(), has_parent, ctx.region().px));
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let mut o = a.crop(&ctx.region())?;
            let g = ctx.p().float("gain")?;
            for v in o.data_mut() {
                *v += (m * g) as f32;
            }
            ctx.set("height", o);
            Ok(())
        }
    }

    static DSIM: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)
            .upsample(crate::spec::Upsample::DeltaOf("a"))],
        locality: Locality::Global {
            base_res: 64,
            default_res: 256,
            max_res: 8192,
        },
        reads_parent: true,
        ..NodeSpec::new("t.dsim", "Delta sim", "t")
    };
    /// Global with a `DeltaOf("a")` output: the base level writes `sin`-like detail of the input,
    /// refine levels pass their parent through (the parent is the residual transfer).
    struct DSim;
    impl Node for DSim {
        fn spec(&self) -> &'static NodeSpec {
            &DSIM
        }
        fn prepare(&self, _ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
            Ok(GlobalState::new(Mean(0.0)))
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            if let Some(p) = ctx.parent("height") {
                let o = p.crop(&r)?;
                ctx.set("height", o);
                return Ok(());
            }
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let mut o = a.crop(&r)?;
            let [ox, oy] = r.world_px();
            for y in 0..r.h {
                for x in 0..r.w {
                    let k = ((ox + x as i64) * 7 + (oy + y as i64) * 13).rem_euclid(5) as f32;
                    let i = o.index(x, y);
                    o.data_mut()[i] += k;
                }
            }
            ctx.set("height", o);
            Ok(())
        }
    }

    static P_READS: &[ParamSpec] = &[ParamSpec::float("reads", "Reads", 0.0, 9.0, 0.0)];
    static PSIM: NodeSpec = NodeSpec {
        params: P_READS,
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        locality: Locality::Global {
            base_res: 64,
            default_res: 256,
            max_res: 8192,
        },
        reads_parent: true,
        ..NodeSpec::new("t.psim", "Parent sim", "t")
    };
    /// Global: reads its parent layer `reads` times and notes the address of each layer and the
    /// bytes that the budget counts before and after.
    struct ParentSim(Budget, ParentLog);
    type ParentLog = Arc<Mutex<Vec<(Vec<usize>, u64)>>>;
    impl Node for ParentSim {
        fn spec(&self) -> &'static NodeSpec {
            &PSIM
        }
        fn prepare(&self, _ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
            Ok(GlobalState::new(Mean(0.0)))
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            if ctx.level().is_final {
                let before = self.0.used();
                let reads = ctx.p().float("reads")? as usize;
                let at = |_| ctx.parent("height").map(|f| f.data().as_ptr() as usize);
                let layers: Vec<usize> = (0..reads).filter_map(at).collect();
                self.1
                    .lock()
                    .unwrap()
                    .push((layers, self.0.used() - before));
            }
            let f = Field::filled(FieldKind::Height, ctx.region(), 1.0);
            ctx.set("height", f);
            Ok(())
        }
    }

    static P_BAD: &[ParamSpec] = &[ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Int {
            min: 0,
            max: 3,
            default: 0,
        },
    )];
    static BADHALO: NodeSpec = NodeSpec {
        params: P_BAD,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        locality: Locality::Halo,
        ..NodeSpec::new("t.badhalo", "Bad halo", "t")
    };
    /// Planner-time node code that misbehaves: mode 1 panics in `halo_m`, mode 2 returns an
    /// infinite halo.
    struct BadHalo;
    impl Node for BadHalo {
        fn spec(&self) -> &'static NodeSpec {
            &BADHALO
        }
        fn halo_m(&self, p: &Params, _px: f64, _input: &str) -> f64 {
            match p.int("mode").unwrap_or(0) {
                1 => panic!("halo bug"),
                2 => f64::INFINITY,
                _ => 0.0,
            }
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let f = ctx.alloc(FieldKind::Height);
            ctx.set("height", f);
            Ok(())
        }
    }
    static BADPULL: NodeSpec = NodeSpec {
        params: P_BAD,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        locality: Locality::Pull,
        ..NodeSpec::new("t.badpull", "Bad pull", "t")
    };
    /// Mode 1 panics in `input_regions`, mode 2 asks for an absurd region, mode 3 for a region
    /// larger than any budget of the tests (80,000 px a side).
    struct BadPull;
    impl Node for BadPull {
        fn spec(&self) -> &'static NodeSpec {
            &BADPULL
        }
        fn input_regions(&self, p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
            match p.int("mode").unwrap_or(0) {
                1 => panic!("input_regions bug"),
                2 => InputPlan::Explicit(vec![InputRequest {
                    input: "a",
                    region: out.expand_px(u32::MAX / 2),
                    lod: 0,
                }]),
                3 => InputPlan::Explicit(vec![InputRequest {
                    input: "a",
                    region: out.expand_px(40_000),
                    lod: 0,
                }]),
                _ => InputPlan::FromHalo,
            }
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let f = ctx.alloc(FieldKind::Height);
            ctx.set("height", f);
            Ok(())
        }
    }

    static FAIL: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("a", "A", PortKind::Height).optional()],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.fail", "Fail", "t")
    };
    struct Fail;
    impl Node for Fail {
        fn spec(&self) -> &'static NodeSpec {
            &FAIL
        }
        fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
            Err(NodeError::Failed("broken on purpose".into()))
        }
    }
    static PANIC: NodeSpec = NodeSpec {
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.panic", "Panic", "t")
    };
    struct Panic;
    impl Node for Panic {
        fn spec(&self) -> &'static NodeSpec {
            &PANIC
        }
        fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
            panic!("node bug")
        }
    }
    static SLOW: NodeSpec = NodeSpec {
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.slow", "Slow", "t")
    };
    /// Runs for up to 20 s, checking cancel every millisecond.
    struct Slow;
    impl Node for Slow {
        fn spec(&self) -> &'static NodeSpec {
            &SLOW
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            for _ in 0..20_000 {
                ctx.cancelled()?;
                std::thread::sleep(Duration::from_millis(1));
            }
            let f = ctx.alloc(FieldKind::Height);
            ctx.set("height", f);
            Ok(())
        }
    }
    static P_BIG: &[ParamSpec] = &[ParamSpec::new(
        "mb",
        "MB",
        ParamKind::Int {
            min: 0,
            max: 1 << 20,
            default: 1,
        },
    )];
    static BIG: NodeSpec = NodeSpec {
        params: P_BIG,
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.big", "Big", "t")
    };
    /// Allocates `mb` MiB of scratch through the budget.
    struct Big;
    impl Node for Big {
        fn spec(&self) -> &'static NodeSpec {
            &BIG
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let mb = ctx.p().int("mb")? as u32;
            // A Scalar scratch field of `mb` MiB; a budget failure fails the step afterwards.
            let _scratch = ctx.scratch(512, 512 * mb, 1);
            let f = ctx.alloc(FieldKind::Height);
            ctx.set("height", f);
            Ok(())
        }
    }
    // ---- rig --------------------------------------------------------------------------------

    struct Rig {
        engine: Engine,
        konst: Arc<AtomicUsize>,
        add: Arc<AtomicUsize>,
        blur: Arc<AtomicUsize>,
        prepares: Arc<AtomicUsize>,
        sim_evals: Arc<AtomicUsize>,
        levels: LevelLog,
    }

    fn rig(budget: u64) -> Rig {
        let konst = Arc::new(AtomicUsize::new(0));
        let add = Arc::new(AtomicUsize::new(0));
        let blur = Arc::new(AtomicUsize::new(0));
        let prepares = Arc::new(AtomicUsize::new(0));
        let sim_evals = Arc::new(AtomicUsize::new(0));
        let levels: LevelLog = Arc::new(Mutex::new(Vec::new()));
        let mut reg = Registry::new();
        reg.add(Konst(konst.clone()));
        reg.add(Add(add.clone()));
        reg.add(Blur(blur.clone()));
        reg.add(Pull);
        reg.add(BadHalo);
        reg.add(BadPull);
        reg.add(DSim);
        reg.add(DBlur(Blur(Arc::new(AtomicUsize::new(0)))));
        reg.add(Sim {
            prepares: prepares.clone(),
            evals: sim_evals.clone(),
            levels: levels.clone(),
        });
        reg.add(Fail);
        reg.add(Panic);
        reg.add(Slow);
        reg.add(Big);
        assert!(reg.problems().is_empty(), "{:?}", reg.problems());
        Rig {
            engine: Engine::new(Arc::new(reg), Budget::new(budget)),
            konst,
            add,
            blur,
            prepares,
            sim_evals,
            levels,
        }
    }

    const GB: u64 = 1 << 30;

    fn wire(g: &mut GraphDoc, a: NodeId, ap: &str, b: NodeId, bp: &str) {
        g.connect(Edge {
            from: PortRef::new(a, ap),
            to: PortRef::new(b, bp),
            slot: 0,
        })
        .unwrap();
    }

    fn node(ty: &str, params: &[(&str, ParamValue)]) -> NodeDoc {
        let mut n = NodeDoc::new(ty);
        for (k, v) in params {
            n.params.set(*k, v.clone());
        }
        n
    }

    fn snap(g: &GraphDoc) -> GraphSnapshot {
        GraphSnapshot::new(g.clone(), 0)
    }

    fn field(d: Data) -> Arc<Field> {
        d.as_field().cloned().unwrap()
    }

    fn eval(r: &Rig, g: &GraphDoc, t: NodeId, region: Region, o: &EvalOpts) -> EvalOutcome {
        r.engine.evaluate_full(
            &snap(g),
            &PortRef::new(t, "height"),
            region,
            o,
            &CancelToken::new(),
        )
    }

    fn reg(px: f64, x: i64, y: i64, w: u32, h: u32) -> Region {
        Region::on_grid(px, x, y, w, h)
    }

    /// const -> add
    fn chain2(k: f64) -> (GraphDoc, NodeId, NodeId) {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("v", ParamValue::Float(5.0))]));
        let a = g.add_node(node("t.add", &[("k", ParamValue::Float(k))]));
        wire(&mut g, c, "height", a, "a");
        (g, c, a)
    }

    // ---- definition of done -----------------------------------------------------------------

    #[test]
    fn cache_hit_and_invalidation() {
        let r = rig(GB);
        let (mut g, c, a) = chain2(1.0);
        let region = reg(1.0, 3, 5, 16, 8);
        // Without fusion, so Konst's result is a cache entry of its own.
        let o = EvalOpts {
            fuse: false,
            ..EvalOpts::default()
        };
        let first = eval(&r, &g, a, region, &o);
        let f1 = field(first.result.unwrap());
        assert_eq!(f1.get(0, 0, 0), Some(5.0 + 0.25 * 3.0 + 0.125 * 5.0 + 1.0));
        assert_eq!(first.report.status_of(a), Some(&NodeStatus::Done));
        assert_eq!(
            (r.konst.load(Ordering::SeqCst), r.add.load(Ordering::SeqCst)),
            (1, 1)
        );
        // Same request: every step from the cache.
        let second = eval(&r, &g, a, region, &o);
        assert!(field(second.result.unwrap()).bits_eq(&f1));
        assert_eq!(second.report.status_of(a), Some(&NodeStatus::Cached));
        assert_eq!(second.report.computed, 0);
        assert_eq!(
            (r.konst.load(Ordering::SeqCst), r.add.load(Ordering::SeqCst)),
            (1, 1)
        );
        // Change the downstream param: only Add recomputes.
        g.nodes
            .get_mut(&a)
            .unwrap()
            .params
            .set("k", ParamValue::Float(2.0));
        let third = eval(&r, &g, a, region, &o);
        assert_eq!(
            field(third.result.unwrap()).get(0, 0, 0),
            Some(f1.get(0, 0, 0).unwrap() + 1.0)
        );
        assert_eq!(
            (r.konst.load(Ordering::SeqCst), r.add.load(Ordering::SeqCst)),
            (1, 2)
        );
        assert_eq!(third.report.status_of(c), Some(&NodeStatus::Cached));
        // Change the upstream param: both recompute.
        g.nodes
            .get_mut(&c)
            .unwrap()
            .params
            .set("v", ParamValue::Float(6.0));
        eval(&r, &g, a, region, &o).result.unwrap();
        assert_eq!(
            (r.konst.load(Ordering::SeqCst), r.add.load(Ordering::SeqCst)),
            (2, 3)
        );
        // Another region is another key.
        eval(&r, &g, a, reg(1.0, 4, 5, 16, 8), &o).result.unwrap();
        assert_eq!(r.konst.load(Ordering::SeqCst), 3);
        // bypass_cache computes again.
        let nc = EvalOpts {
            bypass_cache: true,
            ..o.clone()
        };
        eval(&r, &g, a, region, &nc).result.unwrap();
        assert_eq!(r.konst.load(Ordering::SeqCst), 4);
        // Nothing stays pinned after a request.
        assert_eq!(r.engine.cache().stats().pinned, 0);
    }

    #[test]
    fn bypass_passes_primary_and_zeroes_others() {
        let r = rig(GB);
        let (mut g, c, a) = chain2(100.0);
        g.nodes.get_mut(&a).unwrap().bypass = true;
        let region = reg(1.0, 0, 0, 8, 8);
        let o = EvalOpts::default();
        let out = field(eval(&r, &g, a, region, &o).result.unwrap());
        let src = field(eval(&r, &g, c, region, &o).result.unwrap());
        assert!(out.bits_eq(&src));
        assert_eq!(r.add.load(Ordering::SeqCst), 0);
        let aux = r
            .engine
            .evaluate(
                &snap(&g),
                &PortRef::new(a, "aux"),
                region,
                &o,
                &CancelToken::new(),
            )
            .unwrap();
        let aux = field(aux);
        assert_eq!(aux.kind, FieldKind::Mask);
        assert!(aux.data().iter().all(|v| *v == 0.0));
        // Unbypassed and bypassed have different keys.
        g.nodes.get_mut(&a).unwrap().bypass = false;
        let p1 = r
            .engine
            .plan(&snap(&g), &PortRef::new(a, "height"), region, &o)
            .unwrap();
        g.nodes.get_mut(&a).unwrap().bypass = true;
        let p2 = r
            .engine
            .plan(&snap(&g), &PortRef::new(a, "height"), region, &o)
            .unwrap();
        assert_ne!(p1.steps[p1.target].key, p2.steps[p2.target].key);
        assert_eq!(p2.steps[p2.target].kind, StepKind::Bypass);
    }

    static BAG: NodeSpec = NodeSpec {
        inputs: &[
            InputSpec::new("a", "A", PortKind::Height).optional(),
            InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
        ],
        outputs: &[
            OutputSpec::new("height", "Height", PortKind::Height),
            OutputSpec::new("masks", "Mask set", PortKind::Masks),
        ],
        primary: Some(("a", "height")),
        ..NodeSpec::new("t.bag", "Bag", "t")
    };
    /// Adds one mask to the masks of its input: `snow` without an input, else `sand`.
    struct Bag;
    impl Node for Bag {
        fn spec(&self) -> &'static NodeSpec {
            &BAG
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let mut set = ctx.masks("masks").cloned().unwrap_or_default();
            let key = if set.is_empty() { "snow" } else { "sand" };
            let f = |kind| Field::new(kind, ctx.region());
            set.insert(key, Arc::new(f(FieldKind::Mask)))?;
            ctx.set("height", f(FieldKind::Height));
            ctx.set("masks", set);
            Ok(())
        }
    }

    #[test]
    fn bypass_hands_the_masks_on() {
        let mut reg_ = Registry::new();
        reg_.add(Bag);
        let engine = Engine::new(Arc::new(reg_), Budget::new(GB));
        let mut g = GraphDoc::new();
        let ids: Vec<NodeId> = (0..3).map(|_| g.add_node(NodeDoc::new("t.bag"))).collect();
        for pair in ids.windows(2) {
            g.connect(Edge {
                from: PortRef::new(pair[0], "masks"),
                to: PortRef::new(pair[1], "masks"),
                slot: 0,
            })
            .unwrap();
        }
        let keys = |g: &GraphDoc, node: NodeId| {
            let port = PortRef::new(node, "masks");
            let r = reg(1.0, 0, 0, 8, 8);
            let data = engine.evaluate(
                &snap(g),
                &port,
                r,
                &EvalOpts::default(),
                &CancelToken::new(),
            );
            let Data::Masks(m) = data.unwrap() else {
                panic!("masks")
            };
            m.keys().map(str::to_string).collect::<Vec<_>>()
        };
        assert_eq!(keys(&g, ids[2]), ["sand", "snow"]);
        g.nodes.get_mut(&ids[1]).unwrap().bypass = true;
        assert_eq!(keys(&g, ids[1]), ["snow"]);
        assert_eq!(keys(&g, ids[2]), ["sand", "snow"]);
        // the first one of the line has nothing to hand on
        g.nodes.get_mut(&ids[0]).unwrap().bypass = true;
        assert_eq!(keys(&g, ids[1]), [""; 0]);
    }

    #[test]
    fn mask_blend_lerps_towards_the_primary_input() {
        let r = rig(GB);
        let (mut g, c, a) = chain2(10.0);
        let m = g.add_node(node(
            "t.konst",
            &[
                ("v", ParamValue::Float(0.5)),
                ("slope", ParamValue::Float(0.0)),
            ],
        ));
        wire(&mut g, m, "height", a, MASK_PORT);
        let region = reg(1.0, -4, 2, 8, 8);
        let o = EvalOpts::default();
        let src = field(eval(&r, &g, c, region, &o).result.unwrap());
        let out = field(eval(&r, &g, a, region, &o).result.unwrap());
        for (x, y) in out.data().iter().zip(src.data()) {
            assert!((x - (y + 5.0)).abs() < 1e-4);
        }
        // Strength 0: the primary input exactly.
        g.nodes
            .get_mut(&a)
            .unwrap()
            .params
            .set(STRENGTH_PARAM, ParamValue::Float(0.0));
        let out0 = field(eval(&r, &g, a, region, &o).result.unwrap());
        assert!(out0.bits_eq(&src));
        // No mask, strength 0.25: lerp by the strength alone.
        g.disconnect(&Edge {
            from: PortRef::new(m, "height"),
            to: PortRef::new(a, MASK_PORT),
            slot: 0,
        });
        g.nodes
            .get_mut(&a)
            .unwrap()
            .params
            .set(STRENGTH_PARAM, ParamValue::Float(0.25));
        let q = field(eval(&r, &g, a, region, &o).result.unwrap());
        assert!((q.data()[0] - (src.data()[0] + 2.5)).abs() < 1e-4);
    }

    #[test]
    fn override_is_one_world_field_reused_by_every_request() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let mut n = node(
            "t.konst",
            &[
                ("v", ParamValue::Float(3.0)),
                ("slope", ParamValue::Float(0.0)),
            ],
        );
        n.override_res = Some(256);
        let c = g.add_node(n);
        let a = g.add_node(node("t.add", &[("k", ParamValue::Float(1.0))]));
        wire(&mut g, c, "height", a, "a");
        let o = EvalOpts::default();
        // Two tiles of a 1024 grid (px 16).
        let t1 = field(eval(&r, &g, a, reg(16.0, 0, 0, 64, 64), &o).result.unwrap());
        let t2 = field(
            eval(&r, &g, a, reg(16.0, 64, 0, 64, 64), &o)
                .result
                .unwrap(),
        );
        assert_eq!(r.konst.load(Ordering::SeqCst), 1);
        assert_eq!(r.add.load(Ordering::SeqCst), 2);
        assert!(
            t1.data()
                .iter()
                .chain(t2.data())
                .all(|v| (*v - 4.0).abs() < 1e-5)
        );
        let p = r
            .engine
            .plan(
                &snap(&g),
                &PortRef::new(a, "height"),
                reg(16.0, 0, 0, 64, 64),
                &o,
            )
            .unwrap();
        let world = o.world.grid_region(256);
        assert!(
            p.steps
                .iter()
                .any(|s| s.node == c && s.kind == StepKind::Eval && s.region == world)
        );
        assert!(
            p.steps
                .iter()
                .any(|s| s.node == c && matches!(s.kind, StepKind::Resample { .. }))
        );
    }

    #[test]
    fn prepare_once_per_key_shared_by_rungs_at_or_below_s() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[]));
        let s = g.add_node(node("t.sim", &[]));
        wire(&mut g, c, "height", s, "a");
        let o = EvalOpts {
            context_res: 256,
            preview_sim_res: None,
            ..EvalOpts::default()
        };
        let w = o.world.clone();
        let mut results = Vec::new();
        for res in [64, 128, 256] {
            let out = eval(&r, &g, s, w.grid_region(res), &o);
            results.push(field(out.result.unwrap()));
        }
        assert_eq!(r.prepares.load(Ordering::SeqCst), 1);
        // Stable layout: the tile phase ran once at S, the lower rungs are its area average.
        assert_eq!(r.sim_evals.load(Ordering::SeqCst), 1);
        let at_s = &results[2];
        let down = crate::ops::pyramid::downsample(at_s, 4).unwrap();
        assert!(
            results[0].bits_eq(&down) || {
                results[0]
                    .data()
                    .iter()
                    .zip(down.data())
                    .all(|(a, b)| (a - b).abs() < 1e-3)
            }
        );
        // A request finer than S has supersampled prepare inputs: another key.
        eval(&r, &g, s, w.grid_region(512), &o).result.unwrap();
        assert_eq!(r.prepares.load(Ordering::SeqCst), 2);
        eval(&r, &g, s, w.grid_region(1024), &o).result.unwrap();
        assert_eq!(r.prepares.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn refine_level_chain_with_ratio_four() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[]));
        let s = g.add_node(node("t.sim", &[]));
        wire(&mut g, c, "height", s, "a");
        let o = EvalOpts {
            context_res: 64,
            preview_sim_res: None,
            ..EvalOpts::default()
        };
        // Request 1024 across: S = 64, levels 64 (base), 256, 1024.
        let region = reg(16.0, 100, 200, 48, 40);
        eval(&r, &g, s, region, &o).result.unwrap();
        let log = r.levels.lock().unwrap().clone();
        let got: Vec<(u32, bool, bool, f64)> = log
            .iter()
            .map(|(l, p, px)| (l.ratio_to_parent, l.is_final, *p, *px))
            .collect();
        assert_eq!(
            got,
            vec![
                (1, false, false, 256.0),
                (4, false, true, 64.0),
                (4, true, true, 16.0)
            ]
        );
        assert_eq!(r.prepares.load(Ordering::SeqCst), 1);
        let p = r
            .engine
            .plan(&snap(&g), &PortRef::new(s, "height"), region, &o)
            .unwrap();
        let evals: Vec<&Step> = p
            .steps
            .iter()
            .filter(|st| st.node == s && st.kind == StepKind::Eval)
            .collect();
        assert_eq!(evals.len(), 3);
        assert_eq!(evals[2].region, region);
        assert!(evals[1].parent.is_some() && evals[0].parent.is_none());
    }

    /// Refine levels with a `DeltaOf` rule: the input of every level carries the margin the
    /// residual transfer reads, so a tile equals the same pixels of a bigger request.
    #[test]
    fn refine_levels_delta_of_are_tile_invariant() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("slope", ParamValue::Float(0.75))]));
        let s = g.add_node(node("t.dsim", &[]));
        wire(&mut g, c, "height", s, "a");
        let o = EvalOpts {
            context_res: 64,
            preview_sim_res: None,
            ..EvalOpts::default()
        };
        let whole_r = reg(16.0, 96, 192, 96, 80);
        let whole = field(eval(&r, &g, s, whole_r, &o).result.unwrap());
        let mut worst = 0.0f32;
        for tile in [reg(16.0, 117, 213, 21, 17), reg(16.0, 150, 230, 30, 25)] {
            let t = field(eval(&r, &g, s, tile, &o).result.unwrap());
            for (a, b) in t.data().iter().zip(whole.crop(&tile).unwrap().data()) {
                worst = worst.max((a - b).abs());
            }
        }
        assert!(worst < 1e-3, "tile differs from the whole by {worst}");
    }

    #[test]
    fn aligned_input_regions_at_odd_offsets_and_tiles_equal_whole() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("slope", ParamValue::Float(1.0))]));
        let b = g.add_node(node(
            "t.blur",
            &[("r", ParamValue::Float(3.0)), ("align", ParamValue::Int(8))],
        ));
        wire(&mut g, c, "height", b, "a");
        let o = EvalOpts {
            fuse: false,
            ..EvalOpts::default()
        };
        let region = reg(1.0, 13, 7, 21, 17);
        let p = r
            .engine
            .plan(&snap(&g), &PortRef::new(b, "height"), region, &o)
            .unwrap();
        let st = &p.steps[p.target];
        let inr = st.inputs[0].region;
        assert!(inr.is_aligned(8));
        assert!(inr.contains_region(&region.expand_px(3)));
        assert_eq!(inr, region.expand_px(3).align_to(8));
        // Tiles at odd offsets equal the whole result (Halo node with aligned inputs).
        let whole = field(eval(&r, &g, b, region, &o).result.unwrap());
        for (x, y, w, h) in [
            (13, 7, 7, 17),
            (20, 7, 9, 5),
            (20, 12, 9, 12),
            (29, 7, 5, 17),
        ] {
            let t = field(eval(&r, &g, b, reg(1.0, x, y, w, h), &o).result.unwrap());
            assert!(t.bits_eq(&whole.crop(&t.region).unwrap()));
        }
    }

    #[test]
    fn halo_above_cap_runs_coarse_with_a_notice() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("slope", ParamValue::Float(0.0))]));
        let b = g.add_node(node(
            "t.blur",
            &[
                ("r", ParamValue::Float(100.0)),
                ("align", ParamValue::Int(1)),
            ],
        ));
        wire(&mut g, c, "height", b, "a");
        let o = EvalOpts {
            halo_cap_px: 32,
            ..EvalOpts::default()
        };
        let out = eval(&r, &g, b, reg(1.0, 0, 0, 16, 16), &o);
        assert!(
            out.report.notices.iter().any(|n| n.contains("1/4")),
            "{:?}",
            out.report.notices
        );
        let f = field(out.result.unwrap());
        assert_eq!(f.region, reg(1.0, 0, 0, 16, 16));
        assert!(f.data().iter().all(|v| v.abs() < 1e-4));
    }

    /// The Halo fallback with a `DeltaOf` rule: a tile equals the same pixels of a bigger request
    /// (the residual transfer must not read edge-clamped `down(in_hi)` cells).
    #[test]
    fn halo_fallback_delta_of_is_tile_invariant() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("slope", ParamValue::Float(0.5))]));
        let b = g.add_node(node(
            "t.dblur",
            &[
                ("r", ParamValue::Float(100.0)),
                ("align", ParamValue::Int(1)),
            ],
        ));
        wire(&mut g, c, "height", b, "a");
        let o = EvalOpts {
            halo_cap_px: 32,
            ..EvalOpts::default()
        };
        let whole = field(eval(&r, &g, b, reg(1.0, 0, 0, 64, 64), &o).result.unwrap());
        let tile_r = reg(1.0, 21, 13, 17, 19);
        let tile = field(eval(&r, &g, b, tile_r, &o).result.unwrap());
        let want = whole.crop(&tile_r).unwrap();
        let mut worst = 0.0f32;
        for (a, w) in tile.data().iter().zip(want.data()) {
            worst = worst.max((a - w).abs());
        }
        assert!(worst < 1e-3, "tile differs from the whole by {worst}");
    }

    /// A panic in `halo_m` or `input_regions` and an infinite or absurd halo fail the node's
    /// step with an error; nothing unwinds through the planner and nothing huge is allocated.
    #[test]
    fn planner_time_node_code_cannot_break_the_planner() {
        let r = rig(GB);
        for (ty, mode, want_panic) in [
            ("t.badhalo", 1, true),
            ("t.badhalo", 2, false),
            ("t.badpull", 1, true),
            ("t.badpull", 2, false),
        ] {
            let mut g = GraphDoc::new();
            let c = g.add_node(node("t.konst", &[]));
            let b = g.add_node(node(ty, &[("mode", ParamValue::Int(mode))]));
            wire(&mut g, c, "height", b, "a");
            let out = eval(&r, &g, b, reg(1.0, 0, 0, 16, 16), &EvalOpts::default());
            match out.result {
                Err(EvalError::Node { node, error }) => {
                    assert_eq!(node, b);
                    match error {
                        NodeError::Panic(_) => assert!(want_panic, "{ty} {mode}"),
                        NodeError::Contract(_) => assert!(!want_panic, "{ty} {mode}"),
                        e => panic!("{ty} {mode}: {e:?}"),
                    }
                }
                other => panic!("{ty} {mode}: {:?}", other.map(|_| ())),
            }
            // Mode 0 works.
            let mut g0 = g.clone();
            g0.nodes
                .get_mut(&b)
                .unwrap()
                .params
                .set("mode", ParamValue::Int(0));
            assert!(
                eval(&r, &g0, b, reg(1.0, 0, 0, 16, 16), &EvalOpts::default())
                    .result
                    .is_ok()
            );
        }
    }

    /// A planned input region larger than the whole budget fails the step with `OutOfBudget`
    /// before anything is allocated (25.6 GB here; it used to abort the process).
    #[test]
    fn an_input_region_beyond_the_budget_fails_the_step() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[]));
        let b = g.add_node(node("t.badpull", &[("mode", ParamValue::Int(3))]));
        wire(&mut g, c, "height", b, "a");
        let out = eval(&r, &g, b, reg(1.0, 0, 0, 16, 16), &EvalOpts::default());
        match out.result {
            Err(EvalError::Node {
                node,
                error: NodeError::OutOfBudget { bytes },
            }) => {
                assert_eq!(node, b);
                assert_eq!(bytes, 80_016u64 * 80_016 * 4);
            }
            other => panic!("{:?}", other.map(|_| ())),
        }
        assert_eq!(r.engine.budget().used(), 0);
    }

    #[test]
    fn pull_reads_declared_regions_and_undeclared_fetch_is_a_contract_error() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("slope", ParamValue::Float(1.0))]));
        let p = g.add_node(node("t.pull", &[]));
        wire(&mut g, c, "height", p, "a");
        let region = reg(1.0, 5, 9, 6, 4);
        let o = EvalOpts::default();
        let f = field(eval(&r, &g, p, region, &o).result.unwrap());
        let src = field(eval(&r, &g, c, reg(1.0, 8, 9, 6, 4), &o).result.unwrap());
        assert_eq!(f.data(), src.data());
        g.nodes
            .get_mut(&p)
            .unwrap()
            .params
            .set("bad", ParamValue::Bool(true));
        let out = eval(&r, &g, p, region, &o);
        match out.result {
            Err(EvalError::Node {
                node,
                error: NodeError::Contract(m),
            }) => {
                assert_eq!(node, p);
                assert!(m.contains("not declared"), "{m}");
            }
            other => panic!("expected a contract error, got {other:?}"),
        }
        assert!(matches!(
            out.report.status_of(p),
            Some(NodeStatus::Error(_))
        ));
    }

    /// konst -> fail -> add -> add: a chain with a failing node second.
    fn failing_chain() -> (GraphDoc, [NodeId; 4]) {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[]));
        let f = g.add_node(node("t.fail", &[]));
        let a = g.add_node(node("t.add", &[]));
        let a2 = g.add_node(node("t.add", &[]));
        wire(&mut g, c, "height", f, "a");
        wire(&mut g, f, "height", a, "a");
        wire(&mut g, a, "height", a2, "a");
        (g, [c, f, a, a2])
    }

    #[test]
    fn downstream_of_a_failing_node_is_blocked() {
        let r = rig(GB);
        let (g, [c, f, a, a2]) = failing_chain();
        let out = eval(&r, &g, a2, reg(1.0, 0, 0, 4, 4), &EvalOpts::default());
        assert_eq!(out.result, Err(EvalError::Blocked { node: a2, by: f }));
        assert_eq!(out.report.status_of(c), Some(&NodeStatus::Done));
        assert_eq!(
            out.report.status_of(f),
            Some(&NodeStatus::Error("broken on purpose".into()))
        );
        assert_eq!(out.report.status_of(a), Some(&NodeStatus::Blocked(f)));
        assert_eq!(out.report.status_of(a2), Some(&NodeStatus::Blocked(f)));
        // the typed failure is kept for the node that failed, not for the blocked ones
        assert_eq!(out.report.failures.keys().collect::<Vec<_>>(), vec![&f]);
        let failure = &out.report.failures[&f];
        assert_eq!(failure.error, NodeError::Failed("broken on purpose".into()));
        assert_eq!(failure.region, reg(1.0, 0, 0, 4, 4));
    }

    #[test]
    fn failing_target_gives_a_node_error() {
        let r = rig(GB);
        let (g, [_, f, _, _]) = failing_chain();
        let out = eval(&r, &g, f, reg(1.0, 0, 0, 4, 4), &EvalOpts::default());
        assert!(matches!(out.result, Err(EvalError::Node { node, .. }) if node == f));
    }

    #[test]
    fn node_panic_becomes_an_error_status() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let p = g.add_node(node("t.panic", &[]));
        let out = eval(&r, &g, p, reg(1.0, 0, 0, 4, 4), &EvalOpts::default());
        match out.report.status_of(p) {
            Some(NodeStatus::Error(m)) => assert!(m.contains("node bug")),
            s => panic!("{s:?}"),
        }
        assert!(matches!(out.report.failures[&p].error, NodeError::Panic(_)));
    }

    #[test]
    fn unknown_type_and_missing_input_are_errors_of_their_node() {
        let r = rig(GB);
        let o = EvalOpts::default();
        let mut g = GraphDoc::new();
        let u = g.add_node(node("t.nothing", &[]));
        let a = g.add_node(node("t.add", &[]));
        wire(&mut g, u, "height", a, "a");
        let out = eval(&r, &g, a, reg(1.0, 0, 0, 4, 4), &o);
        assert_eq!(out.result, Err(EvalError::Blocked { node: a, by: u }));
        let mut g = GraphDoc::new();
        let lone = g.add_node(node("t.add", &[]));
        let out = eval(&r, &g, lone, reg(1.0, 0, 0, 4, 4), &o);
        assert!(matches!(
            out.result,
            Err(EvalError::Node {
                error: NodeError::MissingInput(_),
                ..
            })
        ));
        assert_eq!(
            out.report.failures[&lone].error,
            NodeError::MissingInput("a".into())
        );
    }

    #[test]
    fn bad_requests_are_refused() {
        let r = rig(GB);
        let o = EvalOpts::default();
        let mut g = GraphDoc::new();
        let lone = g.add_node(node("t.add", &[]));
        let s = snap(&g);
        assert_eq!(
            r.engine.plan(
                &s,
                &PortRef::new(NodeId(99), "height"),
                reg(1.0, 0, 0, 4, 4),
                &o
            ),
            Err(EvalError::NoNode(NodeId(99)))
        );
        assert!(matches!(
            r.engine
                .plan(&s, &PortRef::new(lone, "nope"), reg(1.0, 0, 0, 4, 4), &o),
            Err(EvalError::NoOutput { .. })
        ));
        assert!(matches!(
            r.engine
                .plan(&s, &PortRef::new(lone, "height"), reg(1.0, 0, 0, 0, 4), &o),
            Err(EvalError::BadRegion(_))
        ));
    }

    #[test]
    fn hand_made_loop_is_refused() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let x = g.add_node(node("t.add", &[]));
        let y = g.add_node(node("t.add", &[]));
        g.edges.push(Edge {
            from: PortRef::new(x, "height"),
            to: PortRef::new(y, "a"),
            slot: 0,
        });
        g.edges.push(Edge {
            from: PortRef::new(y, "height"),
            to: PortRef::new(x, "a"),
            slot: 0,
        });
        assert_eq!(
            r.engine.plan(
                &snap(&g),
                &PortRef::new(y, "height"),
                reg(1.0, 0, 0, 4, 4),
                &EvalOpts::default()
            ),
            Err(EvalError::Cycle)
        );
    }

    #[test]
    fn cancel_within_100_ms() {
        let r = Arc::new(rig(GB));
        let mut g = GraphDoc::new();
        let s = g.add_node(node("t.slow", &[]));
        let a = g.add_node(node("t.add", &[]));
        wire(&mut g, s, "height", a, "a");
        let token = CancelToken::new();
        let t2 = token.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            t2.cancel();
            Instant::now()
        });
        let out = r.engine.evaluate_full(
            &snap(&g),
            &PortRef::new(a, "height"),
            reg(1.0, 0, 0, 8, 8),
            &EvalOpts::default(),
            &token,
        );
        let done = Instant::now();
        let at = canceller.join().unwrap();
        assert_eq!(out.result, Err(EvalError::Cancelled));
        assert!(
            done.duration_since(at) < Duration::from_millis(100),
            "{:?}",
            done.duration_since(at)
        );
        assert_eq!(out.report.status_of(a), Some(&NodeStatus::Cancelled));
        // A cancelled token stops before the first step.
        let out = r.engine.evaluate_full(
            &snap(&g),
            &PortRef::new(a, "height"),
            reg(1.0, 0, 0, 8, 8),
            &EvalOpts::default(),
            &token,
        );
        assert_eq!(out.result, Err(EvalError::Cancelled));
    }

    #[test]
    fn out_of_budget_after_eviction() {
        // 3 MiB budget; three 1 MiB cache entries (512 x 512 f32).
        let r = rig(3 << 20);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[]));
        let o = EvalOpts::default();
        for i in 0..3 {
            eval(&r, &g, c, reg(1.0, i * 512, 0, 512, 512), &o)
                .result
                .unwrap();
        }
        assert_eq!(r.engine.cache().len(), 3);
        assert_eq!(r.engine.budget().used(), 3 << 20);
        // 2 MiB of scratch fits once two entries are evicted.
        let b = g.add_node(node("t.big", &[("mb", ParamValue::Int(2))]));
        eval(&r, &g, b, reg(1.0, 0, 0, 4, 4), &o).result.unwrap();
        assert!(r.engine.cache().stats().evictions >= 2);
        // 4 MiB never fits: everything is evicted, then OutOfBudget.
        g.nodes
            .get_mut(&b)
            .unwrap()
            .params
            .set("mb", ParamValue::Int(4));
        let out = eval(&r, &g, b, reg(1.0, 0, 0, 4, 4), &o);
        assert!(matches!(
            out.result,
            Err(EvalError::Node {
                error: NodeError::OutOfBudget { .. },
                ..
            })
        ));
        assert!(r.engine.cache().is_empty());
        // The scratch charges were given back.
        assert_eq!(r.engine.budget().used(), 0);
        // The shrink call.
        eval(&r, &g, c, reg(1.0, 0, 0, 512, 512), &o)
            .result
            .unwrap();
        assert_eq!(r.engine.shrink(0), 1 << 20);
    }

    #[test]
    fn fused_chain_equals_unfused() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[]));
        let a1 = g.add_node(node("t.add", &[("k", ParamValue::Float(0.1))]));
        let a2 = g.add_node(node("t.add", &[("k", ParamValue::Float(0.2))]));
        let a3 = g.add_node(node("t.add", &[("k", ParamValue::Float(0.3))]));
        wire(&mut g, c, "height", a1, "a");
        wire(&mut g, a1, "height", a2, "a");
        wire(&mut g, a2, "height", a3, "a");
        let region = reg(1.0, 7, 3, 33, 9);
        let fused_o = EvalOpts::default();
        let p = r
            .engine
            .plan(&snap(&g), &PortRef::new(a3, "height"), region, &fused_o)
            .unwrap();
        assert_eq!(p.fused, vec![vec![0, 1, 2, 3]]);
        let stored: Vec<bool> = p.steps.iter().map(|s| s.store).collect();
        assert_eq!(stored, vec![false, false, false, true]);
        let fused = field(eval(&r, &g, a3, region, &fused_o).result.unwrap());
        for s in &p.steps[..3] {
            assert!(!r.engine.cache().contains(&s.key));
        }
        assert_eq!(r.engine.cache().len(), 1);
        let plain_o = EvalOpts {
            fuse: false,
            ..EvalOpts::default()
        };
        let r2 = rig(GB);
        let plain = field(eval(&r2, &g, a3, region, &plain_o).result.unwrap());
        assert!(fused.bits_eq(&plain));
        assert_eq!(r2.engine.cache().len(), 4);
        // A Halo consumer ends the chain; a second consumer stops fusion.
        let b = g.add_node(node("t.blur", &[]));
        wire(&mut g, a1, "height", b, "a");
        let p = r
            .engine
            .plan(&snap(&g), &PortRef::new(b, "height"), region, &fused_o)
            .unwrap();
        assert!(p.steps[p.target].store);
        let plan_a1: Vec<&Step> = p.steps.iter().filter(|s| s.node == a1).collect();
        assert!(plan_a1.iter().all(|s| s.store));
    }

    #[test]
    fn plan_is_equal_for_1_and_4_threads_and_touches_no_node_data() {
        let r = rig(GB);
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[]));
        let b = g.add_node(node("t.blur", &[]));
        let s = g.add_node(node("t.sim", &[]));
        let a = g.add_node(node("t.add", &[]));
        wire(&mut g, c, "height", b, "a");
        wire(&mut g, b, "height", s, "a");
        wire(&mut g, s, "height", a, "a");
        let region = reg(4.0, 101, 37, 300, 200);
        let mk = |t| EvalOpts {
            threads: Some(t),
            context_res: 256,
            ..EvalOpts::default()
        };
        let p1 = r
            .engine
            .plan(&snap(&g), &PortRef::new(a, "height"), region, &mk(1))
            .unwrap();
        let p4 = r
            .engine
            .plan(&snap(&g), &PortRef::new(a, "height"), region, &mk(4))
            .unwrap();
        assert_eq!(p1, p4);
        assert!(p1.len() > 6);
        // Planning read no node data and evaluated nothing.
        assert_eq!(r.konst.load(Ordering::SeqCst), 0);
        assert_eq!(r.blur.load(Ordering::SeqCst), 0);
        assert_eq!(r.prepares.load(Ordering::SeqCst), 0);
        assert_eq!(r.sim_evals.load(Ordering::SeqCst), 0);
        assert!(r.engine.cache().is_empty());
        assert_eq!(r.engine.budget().used(), 0);
        // Executing the plan at 1 and 4 threads gives the same bits.
        let e1 = field(
            r.engine
                .execute(&p1, &mk(1), &CancelToken::new())
                .result
                .unwrap(),
        );
        let r4 = rig(GB);
        let e4 = field(
            r4.engine
                .execute(&p4, &mk(4), &CancelToken::new())
                .result
                .unwrap(),
        );
        assert!(e1.bits_eq(&e4));
        // Every step is in dependency order and every key is distinct per node.
        for (i, st) in p1.steps.iter().enumerate() {
            assert!(st.deps().iter().all(|d| *d < i));
        }
        assert_eq!(
            p1.steps_of(s)
                .filter(|(_, st)| st.kind == StepKind::Prepare)
                .count(),
            1
        );
    }

    // ---- GPU path with the mock executor ----------------------------------------------------

    static KOUT: &[GpuOutput] = &[GpuOutput {
        id: "height",
        scale: TolScale::HeightRange,
        tol: GpuTol::SMOOTH,
    }];
    static KSPEC: GpuKernelSpec = GpuKernelSpec {
        outputs: KOUT,
        min_px: 1,
        ..GpuKernelSpec::new("t.konst", 1, 1)
    };
    /// A "kernel" for Konst that writes v + 1000 (so the test sees where it ran).
    struct KonstKernel;
    impl GpuKernel for KonstKernel {
        fn spec(&self) -> &'static GpuKernelSpec {
            &KSPEC
        }
        fn eval(&self, ctx: &mut EvalCtx, _gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
            let v = ctx
                .p()
                .float32("v")
                .map_err(|e| GpuError::Validation(e.to_string()))?;
            let f = Field::filled(FieldKind::Height, ctx.region(), v + 1000.0);
            ctx.set("height", f);
            Ok(())
        }
    }
    static KERNEL: KonstKernel = KonstKernel;

    fn gpu_opts(exec: Arc<MockExecutor>) -> EvalOpts {
        let mut kreg = GpuRegistry::with_specs([&CONST]);
        kreg.attach(&KERNEL);
        let setup = GpuSetup::new(
            exec,
            Arc::new(kreg),
            ComputePolicy::GpuPreferred,
            Arc::new(StaticCost),
        )
        .with_strict(false);
        EvalOpts {
            compute: Some(setup),
            ..EvalOpts::default()
        }
    }

    #[test]
    fn gpu_planned_node_runs_its_kernel_and_falls_back_on_failure() {
        let r = rig(GB);
        let (g, c, a) = chain2(1.0);
        let region = reg(1.0, 0, 0, 8, 8);
        let exec = Arc::new(MockExecutor::discrete());
        let o = gpu_opts(exec.clone());
        let p = r
            .engine
            .plan(&snap(&g), &PortRef::new(a, "height"), region, &o)
            .unwrap();
        let ks: Vec<&Step> = p.steps.iter().filter(|s| s.node == c).collect();
        assert!(ks[0].backend.is_gpu());
        assert!(ks[0].store, "a GPU step ends a fused chain");
        let out = field(eval(&r, &g, a, region, &o).result.unwrap());
        assert_eq!(out.data()[0], 5.0 + 1000.0 + 1.0);
        assert_eq!(r.konst.load(Ordering::SeqCst), 0);
        // A failed attempt: one notice, the kernel is off, the request is planned again on
        // the CPU and gives the CPU bits.
        let exec2 = Arc::new(MockExecutor::discrete());
        exec2.fail_next_run(GpuError::OutOfMemory);
        let o2 = gpu_opts(exec2);
        let r2 = rig(GB);
        let out = eval(&r2, &g, a, region, &o2);
        assert_eq!(out.report.replans, 1);
        assert_eq!(out.report.gpu_notices.len(), 1);
        let f = field(out.result.unwrap());
        let cpu = field(
            eval(&r2, &g, a, region, &EvalOpts::default())
                .result
                .unwrap(),
        );
        assert!(f.bits_eq(&cpu));
        // The second request found Add's CPU result in the cache: Konst ran once.
        assert_eq!(r2.konst.load(Ordering::SeqCst), 1);
        // compute = None: every step is CPU.
        let p = r
            .engine
            .plan(
                &snap(&g),
                &PortRef::new(a, "height"),
                region,
                &EvalOpts::default(),
            )
            .unwrap();
        assert!(p.steps.iter().all(|s| !s.backend.is_gpu()));
    }

    #[test]
    fn engine_accessors_and_debug() {
        let r = rig(1 << 20);
        assert_eq!(r.engine.budget().limit(), 1 << 20);
        assert!(r.engine.registry().get("t.add").is_some());
        assert!(format!("{:?}", r.engine).contains("Engine"));
        assert_eq!(StepKind::Prepare.name(), "prepare");
        let mut o = EvalOpts::default();
        assert_eq!(
            Engine::snapshot(&o, reg(1.0, 0, 0, 30, 20)).largest(),
            JobSize::new(30, 20)
        );
        o.largest_job = Some(JobSize::new(4096, 4096));
        assert_eq!(
            Engine::snapshot(&o, reg(1.0, 0, 0, 30, 20)).largest(),
            JobSize::new(4096, 4096)
        );
        let (g, _, a) = chain2(1.0);
        let p = r
            .engine
            .plan(
                &snap(&g),
                &PortRef::new(a, "height"),
                reg(1.0, 0, 0, 4, 4),
                &EvalOpts::default(),
            )
            .unwrap();
        assert!(!p.is_empty());
        assert_eq!(p.consumers()[0], vec![1]);
        // execute() runs a given plan.
        let out = r
            .engine
            .execute(&p, &EvalOpts::default(), &CancelToken::new());
        assert!(out.result.is_ok());
        assert!(out.report.total > Duration::ZERO);
    }

    #[test]
    fn with_pool_is_the_pool_of_its_size() {
        let pool = Arc::new(EvalPool::new("terrane-eval", 2, 0).unwrap());
        let e =
            Engine::new(Arc::new(Registry::new()), Budget::new(1 << 20)).with_pool(pool.clone());
        assert!(Arc::ptr_eq(&e.pool_for(2).unwrap(), &pool));
        // another size gets its own pool, kept for the next call; 0 counts as 1
        let one = e.pool_for(1).unwrap();
        assert_eq!(one.threads(), 1);
        assert!(!Arc::ptr_eq(&one, &pool));
        assert!(Arc::ptr_eq(&e.pool_for(0).unwrap(), &one));
        // requests of 2 threads run on the given pool's threads
        let name = e
            .in_pool(
                &EvalOpts {
                    threads: Some(2),
                    ..EvalOpts::default()
                },
                || std::thread::current().name().map(str::to_string),
            )
            .unwrap();
        assert!(name.is_some_and(|n| n.starts_with("terrane-eval-")));
    }

    // ---- a node that many wires leave is planned once ------------------------------------------

    /// `n` diamonds: each Add reads the height and, as its mask, the aux of the node before.
    fn diamonds(n: usize) -> (GraphDoc, Vec<NodeId>) {
        let mut g = GraphDoc::new();
        let first = g.add_node(node("t.konst", &[("v", ParamValue::Float(5.0))]));
        let mut ids = vec![g.add_node(node("t.add", &[]))];
        wire(&mut g, first, "height", ids[0], "a");
        for _ in 0..n {
            let (last, next) = (ids[ids.len() - 1], g.add_node(node("t.add", &[])));
            wire(&mut g, last, "height", next, "a");
            wire(&mut g, last, "aux", next, MASK_PORT);
            ids.push(next);
        }
        (g, ids)
    }

    /// The plan with its companions, and how many nodes the planner walked into. `forget`: walk
    /// into a node again for each wire that leads to it.
    #[allow(clippy::type_complexity)]
    fn plan_counted(
        r: &Rig,
        g: &GraphDoc,
        roots: &[PortRef],
        region: Region,
        forget: bool,
    ) -> (
        Result<(Plan, Vec<Result<usize, EvalError>>), EvalError>,
        usize,
    ) {
        let (g, opts) = (snap(g), EvalOpts::default());
        let backends = Engine::snapshot(&opts, region);
        let mut p = r.engine.planner(&g, &opts, &backends);
        p.forget = forget;
        let mut out = r.engine.plan_roots(&mut p, &roots[0], &roots[1..], region);
        if let Ok((plan, _)) = &mut out {
            // a node that is walked into twice says its notice twice; the report shows it once
            let mut seen = BTreeSet::new();
            plan.notices.retain(|n| seen.insert(n.clone()));
        }
        (out, p.walks)
    }

    #[test]
    fn the_walks_of_the_planner_grow_with_the_nodes_not_with_the_ways() {
        let r = rig(GB);
        let region = EvalOpts::default().world.grid_region(64);
        let walks = |n: usize, forget: bool| {
            let (g, ids) = diamonds(n);
            let target = PortRef::new(ids[n], "height");
            let (plan, walks) = plan_counted(&r, &g, &[target], region, forget);
            assert_eq!(plan.unwrap().0.len(), n + 2);
            walks
        };
        // the source and n + 1 Adds
        for n in [1, 10, 20, 60] {
            assert_eq!(walks(n, false), n + 2, "{n} diamonds");
        }
        // each diamond doubles the walks: w(0) = 2, w(n) = 2 w(n - 1) + 1
        assert_eq!(walks(10, true), 3 * (1 << 10) - 1);
    }

    #[test]
    fn the_plan_is_the_same_as_with_a_walk_for_each_wire() {
        let r = rig(GB);
        let (mut g, ids) = diamonds(6);
        // a Global node, a halo, a halo above the cap and a pull, each on the way of a diamond
        for (i, (ty, params)) in [
            ("t.sim", vec![]),
            ("t.blur", vec![("r", ParamValue::Float(40.0))]),
            ("t.blur", vec![("r", ParamValue::Float(9000.0))]),
            ("t.dsim", vec![]),
        ]
        .iter()
        .enumerate()
        {
            let between = g.add_node(node(ty, params));
            let next = PortRef::new(ids[i + 1], "a");
            g.edges.retain(|e| e.to != next);
            wire(&mut g, ids[i], "height", between, "a");
            wire(&mut g, between, "height", ids[i + 1], "a");
        }
        let port = |i: usize| PortRef::new(ids[i], "height");
        let mut graphs = vec![g.clone()];
        for i in [2, 4] {
            let mut o = g.clone();
            o.nodes.get_mut(&ids[i]).unwrap().override_res = Some(64);
            graphs.push(o.clone());
            o.nodes.get_mut(&ids[i - 1]).unwrap().bypass = true;
            graphs.push(o);
        }
        let mut ring = g.clone();
        ring.edges.retain(|e| e.to != PortRef::new(ids[0], "a"));
        ring.edges.push(Edge {
            from: port(3),
            to: PortRef::new(ids[0], "a"),
            slot: 0,
        });
        graphs.push(ring);
        let world = EvalOpts::default().world;
        let whole = world.grid_region(256);
        let tile = Region::on_grid(world.px_for_res(512), 96, 128, 200, 120);
        for (n, g) in graphs.iter().enumerate() {
            for region in [whole, tile] {
                let roots = [port(6), port(3), port(5)];
                let (new, walks) = plan_counted(&r, g, &roots, region, false);
                let (old, old_walks) = plan_counted(&r, g, &roots, region, true);
                assert_eq!(new, old, "graph {n}, {region:?}");
                assert_eq!(new.is_ok(), n != graphs.len() - 1, "only the ring fails");
                assert!(walks < old_walks || new.is_err(), "{walks} {old_walks}");
            }
        }
    }

    /// Two ways of the target read the same node on two regions of the same size, 3 and 6 pixels
    /// to the east. The blur of the companion asks for a region that holds both: it must take the
    /// same one whatever the order and the number of the walks, and the one that shows more.
    #[test]
    fn a_companion_takes_the_same_of_two_equal_regions() {
        let r = rig(GB);
        let region = reg(1.0, 0, 0, 32, 32);
        // the shifts of the ways in the order in which the target reads them
        for ways in [[1, 2, 1], [2, 1, 2], [2, 1, 1], [1, 2, 2]] {
            let mut g = GraphDoc::new();
            let source = g.add_node(node("t.konst", &[("v", ParamValue::Float(5.0))]));
            let mut last = None;
            for pulls in ways {
                let mut from = source;
                for _ in 0..pulls {
                    let p = g.add_node(node("t.pull", &[]));
                    wire(&mut g, from, "height", p, "a");
                    from = p;
                }
                last = Some(match last {
                    None => from,
                    Some(before) => {
                        let a = g.add_node(node("t.add", &[]));
                        wire(&mut g, before, "height", a, "a");
                        wire(&mut g, from, "height", a, MASK_PORT);
                        a
                    }
                });
            }
            let blur = g.add_node(node("t.blur", &[("r", ParamValue::Float(8.0))]));
            wire(&mut g, source, "height", blur, "a");
            let roots = [last.unwrap(), blur].map(|n| PortRef::new(n, "height"));
            let (new, _) = plan_counted(&r, &g, &roots, region, false);
            let (old, _) = plan_counted(&r, &g, &roots, region, true);
            assert_eq!(new, old, "{ways:?}");
            let plan = new.unwrap().0;
            let mirrored = plan.steps.iter().find_map(|s| match s.kind {
                StepKind::Resample { source, .. } if s.node == plan.steps[source].node => {
                    Some(plan.steps[source].region)
                }
                _ => None,
            });
            assert_eq!(mirrored, Some(reg(1.0, 3, 0, 32, 32)), "{ways:?}");
        }
    }

    // ---- companions: one plan with several roots ----------------------------------------------

    /// const -> blur -> add (the target) and const -> add (k = 2, the companion): both read the
    /// const (the blur on a larger region, for its halo).
    fn shared_source() -> (GraphDoc, NodeId, PortRef, PortRef) {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("v", ParamValue::Float(5.0))]));
        let b = g.add_node(node("t.blur", &[("r", ParamValue::Float(1.0))]));
        let a = g.add_node(node("t.add", &[("k", ParamValue::Float(1.0))]));
        let other = g.add_node(node("t.add", &[("k", ParamValue::Float(2.0))]));
        wire(&mut g, c, "height", b, "a");
        wire(&mut g, b, "height", a, "a");
        wire(&mut g, c, "height", other, "a");
        (
            g,
            c,
            PortRef::new(a, "height"),
            PortRef::new(other, "height"),
        )
    }

    fn with_companions(
        r: &Rig,
        g: &GraphDoc,
        target: &PortRef,
        companions: &[PortRef],
        o: &EvalOpts,
    ) -> CompanionOutcome {
        r.engine.evaluate_with_companions(
            &snap(g),
            target,
            &[],
            companions,
            reg(1.0, 0, 0, 32, 32),
            o,
            &CancelToken::new(),
        )
    }

    #[test]
    fn a_plan_with_a_companion_runs_every_shared_step_once() {
        let r = rig(GB);
        // const -> add (k = 1, the target) and const -> add (k = 2, the companion): the const
        // is needed on the same region by both.
        let (mut g, c, a) = chain2(1.0);
        let other = g.add_node(node("t.add", &[("k", ParamValue::Float(2.0))]));
        wire(&mut g, c, "height", other, "a");
        let (target, companion) = (PortRef::new(a, "height"), PortRef::new(other, "height"));
        let (out, _, comps) = with_companions(
            &r,
            &g,
            &target,
            std::slice::from_ref(&companion),
            &EvalOpts::default(),
        );
        assert!(out.result.is_ok());
        assert_eq!(
            r.konst.load(Ordering::SeqCst),
            1,
            "the shared source runs once"
        );
        assert_eq!(
            r.add.load(Ordering::SeqCst),
            2,
            "the target and the companion"
        );
        assert_eq!(comps.len(), 1);
        assert_eq!(comps[0].0, companion);
        let value = field(comps[0].1.clone().unwrap());
        assert_eq!(value.get(0, 0, 0), Some(5.0 + 2.0));
        assert_eq!(out.report.status_of(c), Some(&NodeStatus::Done));
        // The plan has both roots and plans the source once.
        let (plan, slots) = r
            .engine
            .plan_with_companions(
                &snap(&g),
                &target,
                &[companion],
                reg(1.0, 0, 0, 32, 32),
                &EvalOpts::default(),
                &Engine::snapshot(&EvalOpts::default(), reg(1.0, 0, 0, 32, 32)),
            )
            .unwrap();
        assert_eq!(slots, vec![Ok(0)]);
        assert_eq!(plan.roots.len(), 1);
        assert_eq!(plan.steps_of(c).count(), 1);
    }

    /// const (a ramp) -> add (the target) and const -> blur (the companion, a Halo node): the
    /// blur asks for the const on a larger region. It reads the target's const mirrored, so the
    /// const runs once; inside, the blur is the same as alone; the target keeps its bits.
    #[test]
    fn a_halo_companion_reads_the_target_chain_mirrored() {
        let mut g = GraphDoc::new();
        let ramp = [
            ("v", ParamValue::Float(5.0)),
            ("slope", ParamValue::Float(1.0)),
        ];
        let c = g.add_node(node("t.konst", &ramp));
        let a = g.add_node(node("t.add", &[("k", ParamValue::Float(1.0))]));
        let b = g.add_node(node("t.blur", &[("r", ParamValue::Float(2.0))]));
        wire(&mut g, c, "height", a, "a");
        wire(&mut g, c, "height", b, "a");
        let (target, companion) = (PortRef::new(a, "height"), PortRef::new(b, "height"));
        let o = EvalOpts::default();
        let r = rig(GB);
        let (out, _, comps) =
            with_companions(&r, &g, &target, std::slice::from_ref(&companion), &o);
        assert_eq!(
            r.konst.load(Ordering::SeqCst),
            1,
            "the shared const runs once"
        );
        assert_eq!(r.blur.load(Ordering::SeqCst), 1);
        let drape = field(comps[0].1.clone().unwrap());
        let (alone, _, _) = with_companions(&rig(GB), &g, &companion, &[], &o);
        let alone = field(alone.result.unwrap());
        let (target_alone, _, _) = with_companions(&rig(GB), &g, &target, &[], &o);
        assert!(field(target_alone.result.unwrap()).bits_eq(&field(out.result.unwrap())));
        let radius = 2;
        for y in radius..32 - radius {
            for x in radius..32 - radius {
                assert_eq!(drape.get(x, y, 0), alone.get(x, y, 0), "({x}, {y})");
            }
        }
        let corner = drape.get(0, 0, 0).unwrap();
        assert!(corner.is_finite() && corner != alone.get(0, 0, 0).unwrap());
    }

    #[test]
    fn fusion_never_fuses_a_root_away() {
        let r = rig(GB);
        // const -> add: the const alone would be fused into the add
        let (g, c, a) = chain2(1.0);
        let region = reg(1.0, 0, 0, 16, 16);
        let o = EvalOpts::default();
        let target = PortRef::new(a, "height");
        let companion = PortRef::new(c, "height");
        let s = Engine::snapshot(&o, region);
        let alone = r
            .engine
            .plan_with(&snap(&g), &target, region, &o, &s)
            .unwrap();
        assert_eq!(
            alone.fused.len(),
            1,
            "without the companion the const is fused"
        );
        let (plan, _) = r
            .engine
            .plan_with_companions(
                &snap(&g),
                &target,
                std::slice::from_ref(&companion),
                region,
                &o,
                &s,
            )
            .unwrap();
        assert!(plan.fused.is_empty());
        let (root, _) = plan.roots[0];
        assert!(plan.is_root(root) && plan.steps[root].store);
        let (out, _, comps) = r.engine.evaluate_with_companions(
            &snap(&g),
            &target,
            &[],
            &[companion],
            region,
            &o,
            &CancelToken::new(),
        );
        assert_eq!(field(out.result.unwrap()).get(0, 0, 0), Some(6.0));
        assert_eq!(field(comps[0].1.clone().unwrap()).get(0, 0, 0), Some(5.0));
    }

    #[test]
    fn a_failing_companion_leaves_the_target_ok() {
        let r = rig(GB);
        let (mut g, _, target, _) = shared_source();
        let fail = g.add_node(node("t.fail", &[]));
        let missing = PortRef::new(NodeId(999), "height");
        let no_port = PortRef::new(target.node, "nothing");
        let (out, _, comps) = with_companions(
            &r,
            &g,
            &target,
            &[PortRef::new(fail, "height"), missing, no_port],
            &EvalOpts::default(),
        );
        assert!(out.result.is_ok(), "{:?}", out.result);
        assert!(matches!(&comps[0].1, Err(EvalError::Node { node, .. }) if *node == fail));
        assert!(matches!(&comps[1].1, Err(EvalError::NoNode(NodeId(999)))));
        assert!(matches!(&comps[2].1, Err(EvalError::NoOutput { .. })));
    }

    #[test]
    fn the_target_bits_are_the_same_with_and_without_companions() {
        let (g, _, target, companion) = shared_source();
        for threads in [1, 4] {
            let o = EvalOpts {
                threads: Some(threads),
                ..EvalOpts::default()
            };
            // Separate engines, so neither run takes the other's results from the cache.
            let (alone, _, _) = with_companions(&rig(GB), &g, &target, &[], &o);
            let (both, _, _) =
                with_companions(&rig(GB), &g, &target, std::slice::from_ref(&companion), &o);
            let (alone, both) = (field(alone.result.unwrap()), field(both.result.unwrap()));
            assert!(alone.bits_eq(&both), "{threads} threads");
        }
    }

    #[test]
    fn cancel_stops_the_target_and_its_companions() {
        let r = rig(GB);
        let (mut g, _, target, _) = shared_source();
        let slow = g.add_node(node("t.slow", &[]));
        let cancel = CancelToken::new();
        let stopper = cancel.clone();
        let t0 = Instant::now();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            stopper.cancel();
        });
        let (out, _, comps) = r.engine.evaluate_with_companions(
            &snap(&g),
            &target,
            &[],
            &[PortRef::new(slow, "height")],
            reg(1.0, 0, 0, 32, 32),
            &EvalOpts::default(),
            &cancel,
        );
        handle.join().unwrap();
        assert!(
            t0.elapsed() < Duration::from_secs(5),
            "the slow companion stopped"
        );
        assert!(out.result.unwrap_err().is_cancelled());
        assert!(comps[0].1.as_ref().unwrap_err().is_cancelled());
    }

    /// A layer of the level below has the size of the request: it is made at the first read,
    /// once, and the budget counts it until the step ends.
    #[test]
    fn a_parent_layer_is_made_once_and_only_when_the_node_reads_it() {
        let budget = Budget::new(64 << 20);
        let log = ParentLog::default();
        let mut reg = Registry::new();
        reg.add(ParentSim(budget.clone(), log.clone()));
        let engine = Engine::new(Arc::new(reg), budget.clone());
        let world = WorldInfo::default();
        let region = world.grid_region(256);
        let layer = region.pixel_count() * BYTES_PER_SAMPLE;
        for reads in [0, 1, 3] {
            let mut g = GraphDoc::new();
            let n = g.add_node(node(
                "t.psim",
                &[("reads", ParamValue::Float(reads as f64))],
            ));
            let opts = EvalOpts {
                world: world.clone(),
                bypass_cache: true,
                ..EvalOpts::build(64)
            };
            let used = budget.used();
            engine
                .evaluate(
                    &GraphSnapshot::new(g, 0),
                    &PortRef::new(n, "height"),
                    region,
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap();
            assert_eq!(budget.used(), used, "{reads} reads: all bytes came back");
            let seen = log.lock().unwrap().pop().unwrap();
            assert_eq!(seen.0.len(), reads);
            assert!(seen.0.windows(2).all(|w| w[0] == w[1]), "made once");
            assert_eq!(seen.1, if reads == 0 { 0 } else { layer });
        }
    }
}
