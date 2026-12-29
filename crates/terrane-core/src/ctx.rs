//! Node contexts: EvalCtx, PrepareCtx, ActionCtx over a `dyn CtxBackend`, and the in-memory
//! MemBackend for tests (plan 2.3, 2.9).
//!
//! Owner: E0b. E1 supplies the real backend; this file ships [`MemBackend`].
//!
//! Thread rules: a [`CtxBackend`] is `Send`, so the engine can move a context to another thread
//! (for example the GPU lane). `fetch`, `coarse` and `parent` must be called on the thread that
//! entered `eval` (debug assertion when the backend reports that thread). After a failed attempt
//! the engine calls [`CtxBackend::discard_outputs`].

use crate::data::{Data, Resource, ResourceId};
use crate::error::{NodeError, guarded_result};
use crate::field::{Field, FieldKind};
use crate::graph::{GraphDoc, NodeId};
use crate::maskset::MaskSet;
use crate::node::{ActionResult, GlobalState, Node, SimState, plan_inputs};
use crate::ops::resample::upsample;
use crate::params::Params;
use crate::paths::PathSet;
use crate::points::PointSet;
use crate::region::Region;
use crate::spec::NodeSpec;
use crate::world::WorldInfo;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::ThreadId;

/// Quality level of a request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Quality {
    /// Fast preview during drags.
    Draft,
    /// The normal preview.
    #[default]
    Preview,
    /// Builds and final renders.
    Final,
}

/// Where a Global node's tile phase runs in the refine chain (plan 2.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelInfo {
    /// Pixel size ratio to the parent level (1 at the base level, 4 for a refine level).
    pub ratio_to_parent: u32,
    /// True for the level of the request itself.
    pub is_final: bool,
}

impl LevelInfo {
    /// A direct request with no refine chain.
    pub const FINAL: LevelInfo = LevelInfo {
        ratio_to_parent: 1,
        is_final: true,
    };
}

/// Outputs a node computed at a coarse resolution (Halo fallback, Global nodes); the backend
/// brings each onto the region by the output's `Upsample` rule.
#[derive(Clone, Debug, Default)]
pub struct CoarseOutputs {
    pub outputs: Vec<(String, Arc<Field>)>,
}

/// Viewport state handed to actions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewInfo {
    /// Degrees clockwise from north.
    pub sun_azimuth_deg: f32,
    /// Degrees above the horizon.
    pub sun_elevation_deg: f32,
    /// Camera position and target in world metres.
    pub camera_pos: Option<[f64; 3]>,
    pub camera_target: Option<[f64; 3]>,
}

/// The notice of a coast node on ground that is all above the sea level.
pub const NO_SEA_NOTICE: &str = "No ground is below the sea level. This node changes nothing.";

/// What an evaluator supplies to a node. Object safe; `Send` so a context can move between
/// threads. Generic conveniences live on [`EvalCtx`].
pub trait CtxBackend: Send {
    fn region(&self) -> Region;
    fn world(&self) -> &WorldInfo;
    fn params(&self) -> &Params;
    fn seed(&self) -> u64;
    fn quality(&self) -> Quality;
    fn level(&self) -> LevelInfo;
    /// All fields connected to an input (one for a single input), on that input's own padded,
    /// aligned region.
    fn fields(&self, id: &str) -> &[Arc<Field>];
    /// The slot number of each field of [`CtxBackend::fields`], in the same order. An empty slot
    /// keeps its number, so the numbers can have gaps.
    fn slots(&self, id: &str) -> &[u32];
    fn paths(&self, id: &str) -> Option<&PathSet>;
    fn points(&self, id: &str) -> Option<&PointSet>;
    fn masks(&self, id: &str) -> Option<&MaskSet>;
    /// Whole-world input at the simulation resolution.
    fn coarse(&self, id: &str) -> Option<&Field>;
    /// The `prepare` result of a Global node.
    fn global_state(&self) -> Option<&GlobalState>;
    /// This node's output one refine level below, upsampled onto the region.
    fn parent(&self, output: &str) -> Option<&Field>;
    /// Lookup of a region declared in `input_regions`.
    fn fetch(&self, id: &str, r: Region) -> Result<Arc<Field>, NodeError>;
    fn resource(&self, id: ResourceId) -> Option<Arc<Resource>>;
    /// True if the request wants this output.
    fn wants(&self, output: &str) -> bool;
    fn apply_coarse(&mut self, c: &CoarseOutputs) -> Result<(), NodeError>;
    fn set_output(&mut self, id: &str, d: Data);
    fn stat(&mut self, key: &'static str, v: f64);
    fn warn(&mut self, msg: String);
    /// [`EvalBackend::warn`] for a problem of large pixels: the report leaves it out when the
    /// request also has this node on pixels of `limit_px` metres or less.
    fn warn_unless_finer(&mut self, _limit_px: f64, msg: String) {
        self.warn(msg);
    }
    fn is_cancelled(&self) -> bool;
    fn progress(&self, f: f32);
    /// Drop every output set so far (used after a failed GPU attempt or a failed eval).
    fn discard_outputs(&mut self);
    /// A shared handle of the request's cancel flag, if the backend has one. The GPU attempt
    /// passes it to `GpuExecutor::run_cancellable` while the context itself is lent to the
    /// kernel. Added at the freeze (E1b).
    fn cancel_handle(&self) -> Option<Arc<AtomicBool>> {
        None
    }
    /// The thread that entered `eval`, if the backend tracks it.
    fn eval_thread(&self) -> Option<ThreadId> {
        None
    }
    /// Allocate a field; real backends charge the memory budget.
    fn try_alloc(&self, kind: FieldKind, region: Region, channels: u8) -> Result<Field, NodeError> {
        Ok(Field::with_channels(kind, region, channels))
    }
}

macro_rules! read_api {
    () => {
        /// The region to write (Eval) or the simulation region (Prepare).
        pub fn region(&self) -> Region {
            self.backend.region()
        }
        pub fn world(&self) -> &WorldInfo {
            self.backend.world()
        }
        /// The region's pixel (0, 0) in world pixel indices.
        pub fn world_px(&self) -> [i64; 2] {
            self.backend.region().world_px()
        }
        /// Normalised parameters.
        pub fn p(&self) -> &Params {
            self.backend.params()
        }
        pub fn seed(&self) -> u64 {
            self.backend.seed()
        }
        pub fn quality(&self) -> Quality {
            self.backend.quality()
        }
        /// The first (or only) field of an input.
        pub fn field(&self, id: &str) -> Option<&Field> {
            self.backend.fields(id).first().map(|f| f.as_ref())
        }
        /// All fields of a variadic input, in slot order, without the empty slots. A node that
        /// pairs two such inputs, or that counts the slots, uses [`Self::slot_fields`].
        pub fn fields(&self, id: &str) -> &[Arc<Field>] {
            self.backend.fields(id)
        }
        /// The slot number of each field of [`Self::fields`] (change log row 18).
        pub fn slots(&self, id: &str) -> &[u32] {
            self.backend.slots(id)
        }
        /// The fields of a variadic input by slot number: an empty slot is not in the map, and
        /// the other slots keep their numbers (change log row 18).
        pub fn slot_fields(&self, id: &str) -> BTreeMap<usize, Arc<Field>> {
            self.slots(id)
                .iter()
                .map(|s| *s as usize)
                .zip(self.fields(id).iter().cloned())
                .collect()
        }
        pub fn paths(&self, id: &str) -> Option<&PathSet> {
            self.backend.paths(id)
        }
        pub fn points(&self, id: &str) -> Option<&PointSet> {
            self.backend.points(id)
        }
        pub fn masks(&self, id: &str) -> Option<&MaskSet> {
            self.backend.masks(id)
        }
        pub fn resource(&self, id: ResourceId) -> Option<Arc<Resource>> {
            self.backend.resource(id)
        }
        /// A zero field of `kind` on the region.
        pub fn alloc(&self, kind: FieldKind) -> Field {
            let r = self.backend.region();
            self.backend
                .try_alloc(kind, r, kind.channels())
                .unwrap_or_else(|_| Field::new(kind, r))
        }
        /// Like [`Self::alloc`] but reports a budget failure.
        pub fn try_alloc(&self, kind: FieldKind) -> Result<Field, NodeError> {
            let r = self.backend.region();
            self.backend.try_alloc(kind, r, kind.channels())
        }
        /// A zero scratch field of `w x h x c` on the region's grid at its origin.
        pub fn scratch(&self, w: u32, h: u32, c: u8) -> Field {
            let [x, y] = self.backend.region().world_px();
            let r = Region::on_grid(self.backend.region().px, x, y, w, h);
            self.backend
                .try_alloc(FieldKind::Scalar, r, c)
                .unwrap_or_else(|_| Field::with_channels(FieldKind::Scalar, r, c))
        }
        pub fn stat(&mut self, key: &'static str, v: f64) {
            self.backend.stat(key, v)
        }
        pub fn warn(&mut self, msg: String) {
            self.backend.warn(msg)
        }
        /// A warning that the pixels are too large, for a node that needs `limit_px` metres or
        /// less. A node can run on large pixels only as the source of another node (the ground
        /// that a landform or an erosion reads as a whole), while the result has fine pixels:
        /// the report then leaves the warning out.
        pub fn warn_unless_finer(&mut self, limit_px: f64, msg: String) {
            self.backend.warn_unless_finer(limit_px, msg)
        }
        /// `Err(Cancelled)` once the request is cancelled; check at least once per band, chunk or
        /// iteration.
        pub fn cancelled(&self) -> Result<(), NodeError> {
            if self.backend.is_cancelled() {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        }
        /// Report progress 0..1.
        pub fn progress(&self, f: f32) {
            self.backend.progress(f)
        }
        /// The request's cancel flag ([`CtxBackend::cancel_handle`]; `None` when the backend
        /// has none), for kernels that take an `Option<&AtomicBool>` and check it inside their
        /// parallel loops. Added by N16 (change log row 11).
        pub fn cancel_handle(&self) -> Option<Arc<AtomicBool>> {
            self.backend.cancel_handle()
        }
    };
}

/// The context of [`Node::eval`].
pub struct EvalCtx<'a> {
    backend: &'a mut dyn CtxBackend,
}

impl<'a> EvalCtx<'a> {
    pub fn new(backend: &'a mut dyn CtxBackend) -> Self {
        Self { backend }
    }

    read_api!();

    fn check_thread(&self, what: &str) {
        if let Some(t) = self.backend.eval_thread() {
            debug_assert_eq!(
                t,
                std::thread::current().id(),
                "ctx.{what} called off the thread that entered eval"
            );
        }
    }

    /// True when the request is for the whole world in one piece. A notice about the map ("no
    /// ground is below the sea level") is only right then: one tile can be dry in a wet world.
    pub fn is_whole_world(&self) -> bool {
        let (r, world) = (self.region().rect(), self.world().rect);
        // the pixels at the edge can end a part of a pixel before the edge of the world
        let slack = self.region().px;
        r.min.x <= world.min.x + slack
            && r.min.y <= world.min.y + slack
            && r.max.x >= world.max.x - slack
            && r.max.y >= world.max.y - slack
    }

    /// True when no height of `ground` is below the sea level, for [`NO_SEA_NOTICE`] of a node
    /// that changes only the coast. Never for a tile ([`EvalCtx::is_whole_world`]).
    pub fn has_no_sea(&self, ground: &[f32]) -> bool {
        let level = self.world().sea_level;
        self.is_whole_world() && !ground.iter().any(|h| *h < level)
    }

    /// Whole-world input at the simulation resolution.
    pub fn coarse(&self, id: &str) -> Option<&Field> {
        self.check_thread("coarse");
        self.backend.coarse(id)
    }

    /// The `prepare` result as `T`.
    pub fn global<T: SimState>(&self) -> Option<&T> {
        self.backend.global_state().and_then(|g| g.get::<T>())
    }

    /// A named field of the `prepare` result ([`SimState::field`]), for code that cannot name
    /// its type (the node's GPU kernel).
    pub fn global_field(&self, id: &str) -> Option<&Field> {
        self.backend.global_state().and_then(|g| g.field(id))
    }

    /// The `prepare` result itself (a shared handle), for code that cannot name its type and
    /// calls the state while it uses the context ([`SimState::tile_phase`], GP7). Additive
    /// (node contract change log, row 17).
    pub fn global_state(&self) -> Option<GlobalState> {
        self.backend.global_state().cloned()
    }

    /// Global nodes: this node's output one refine level below, upsampled onto the region (at most
    /// 4x).
    pub fn parent(&self, output: &str) -> Option<&Field> {
        self.check_thread("parent");
        self.backend.parent(output)
    }

    pub fn level(&self) -> LevelInfo {
        self.backend.level()
    }

    /// Lookup of a region declared in `input_regions`; anything else is a Contract error.
    pub fn fetch(&self, id: &str, r: Region) -> Result<Arc<Field>, NodeError> {
        self.check_thread("fetch");
        self.backend.fetch(id, r)
    }

    pub fn wants(&self, output: &str) -> bool {
        self.backend.wants(output)
    }

    pub fn apply_coarse(&mut self, c: &CoarseOutputs) -> Result<(), NodeError> {
        self.backend.apply_coarse(c)
    }

    /// Set an output. Fields must cover exactly `region()`.
    pub fn set(&mut self, id: &str, d: impl Into<Data>) {
        self.backend.set_output(id, d.into())
    }
}

/// The context of [`Node::prepare`]: the inputs at the simulation resolution S on the world plus
/// a 5 % margin.
pub struct PrepareCtx<'a> {
    backend: &'a mut dyn CtxBackend,
}

impl<'a> PrepareCtx<'a> {
    pub fn new(backend: &'a mut dyn CtxBackend) -> Self {
        Self { backend }
    }

    read_api!();
}

/// The context of [`Node::run_action`]: params, evaluated inputs at a chosen resolution, the
/// viewport sun and camera, an output folder, progress and cancel.
pub struct ActionCtx<'a> {
    backend: &'a mut dyn CtxBackend,
    pub view: ViewInfo,
    pub out_dir: Option<PathBuf>,
    /// The node the action runs on and the graph it lives in, when the caller knows them (the
    /// app does). Lets an action return a patch that edits its own node (change log row 13).
    pub target: Option<ActionTarget>,
}

/// The node an action runs on and a read-only copy of its graph (see [`ActionCtx::target`]).
#[derive(Clone, Debug)]
pub struct ActionTarget {
    pub node: NodeId,
    pub graph: Arc<GraphDoc>,
}

impl<'a> ActionCtx<'a> {
    pub fn new(backend: &'a mut dyn CtxBackend) -> Self {
        Self {
            backend,
            view: ViewInfo::default(),
            out_dir: None,
            target: None,
        }
    }

    /// The id of the node the action runs on, if the caller gave it.
    pub fn node(&self) -> Option<NodeId> {
        self.target.as_ref().map(|t| t.node)
    }

    /// The graph the node lives in, if the caller gave it.
    pub fn graph(&self) -> Option<&GraphDoc> {
        self.target.as_ref().map(|t| t.graph.as_ref())
    }

    read_api!();
}

/// In-memory backend for tests and tools: inputs are given up front, outputs are kept in a map.
pub struct MemBackend {
    spec: &'static NodeSpec,
    region: Region,
    world: WorldInfo,
    params: Params,
    seed: u64,
    quality: Quality,
    level: LevelInfo,
    fields: BTreeMap<String, Vec<Arc<Field>>>,
    slots: BTreeMap<String, Vec<u32>>,
    paths: BTreeMap<String, Arc<PathSet>>,
    points: BTreeMap<String, Arc<PointSet>>,
    masks: BTreeMap<String, Arc<MaskSet>>,
    coarse: BTreeMap<String, Arc<Field>>,
    parents: BTreeMap<String, Arc<Field>>,
    global: Option<GlobalState>,
    fetch_sources: BTreeMap<String, Arc<Field>>,
    declared: Vec<(String, Region)>,
    resources: BTreeMap<ResourceId, Arc<Resource>>,
    wanted: Option<BTreeSet<String>>,
    outputs: BTreeMap<String, Data>,
    stats: Vec<(&'static str, f64)>,
    warnings: Vec<String>,
    cancel: Arc<AtomicBool>,
    progress: AtomicU32,
    eval_thread: Option<ThreadId>,
    action_target: Option<ActionTarget>,
}

impl MemBackend {
    /// A backend for `spec` on `region`: default params, default world, seed = world seed.
    pub fn new(spec: &'static NodeSpec, region: Region) -> Self {
        let world = WorldInfo::default();
        Self {
            spec,
            region,
            seed: world.seed,
            world,
            params: Params::defaults(spec.params),
            quality: Quality::default(),
            level: LevelInfo::FINAL,
            fields: BTreeMap::new(),
            slots: BTreeMap::new(),
            paths: BTreeMap::new(),
            points: BTreeMap::new(),
            masks: BTreeMap::new(),
            coarse: BTreeMap::new(),
            parents: BTreeMap::new(),
            global: None,
            fetch_sources: BTreeMap::new(),
            declared: Vec::new(),
            resources: BTreeMap::new(),
            wanted: None,
            outputs: BTreeMap::new(),
            stats: Vec::new(),
            warnings: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            progress: AtomicU32::new(0),
            eval_thread: None,
            action_target: None,
        }
    }

    pub fn spec(&self) -> &'static NodeSpec {
        self.spec
    }

    /// Change the region (for example to evaluate the next tile with the same inputs).
    pub fn set_region(&mut self, r: Region) {
        self.region = r;
    }

    pub fn with_world(mut self, w: WorldInfo) -> Self {
        self.world = w;
        self
    }

    /// Set params, normalised against the spec.
    pub fn with_params(mut self, raw: &Params) -> Result<Self, NodeError> {
        self.params = Params::normalize(self.spec.params, raw)?;
        Ok(self)
    }

    pub fn with_seed(mut self, s: u64) -> Self {
        self.seed = s;
        self
    }

    /// The node and graph [`MemBackend::run_action`] hands to the action as
    /// [`ActionCtx::target`].
    pub fn with_action_target(mut self, node: NodeId, graph: Arc<GraphDoc>) -> Self {
        self.action_target = Some(ActionTarget { node, graph });
        self
    }

    pub fn with_quality(mut self, q: Quality) -> Self {
        self.quality = q;
        self
    }

    pub fn with_level(mut self, l: LevelInfo) -> Self {
        self.level = l;
        self
    }

    /// Connect a value to an input; a field goes into the slot after the last one.
    pub fn input(self, id: &str, d: impl Into<Data>) -> Self {
        let next = self.slots(id).last().map_or(0, |s| s + 1);
        self.input_at(id, next, d)
    }

    /// Connect a value to slot `slot` of an input. The slots of one input are given in
    /// increasing order; a slot that is left out stays empty.
    pub fn input_at(mut self, id: &str, slot: u32, d: impl Into<Data>) -> Self {
        match d.into() {
            Data::Field(f) => {
                debug_assert!(self.slots(id).last().is_none_or(|s| *s < slot));
                self.fields.entry(id.to_string()).or_default().push(f);
                self.slots.entry(id.to_string()).or_default().push(slot);
            }
            Data::Paths(p) => {
                self.paths.insert(id.to_string(), p);
            }
            Data::Points(p) => {
                self.points.insert(id.to_string(), p);
            }
            Data::Masks(m) => {
                self.masks.insert(id.to_string(), m);
            }
        }
        self
    }

    pub fn coarse_input(mut self, id: &str, f: impl Into<Arc<Field>>) -> Self {
        self.coarse.insert(id.to_string(), f.into());
        self
    }

    pub fn parent_output(mut self, id: &str, f: impl Into<Arc<Field>>) -> Self {
        self.parents.insert(id.to_string(), f.into());
        self
    }

    pub fn global(mut self, g: GlobalState) -> Self {
        self.global = Some(g);
        self
    }

    /// The field that `fetch(id, r)` crops from (it must cover every declared region).
    pub fn fetch_source(mut self, id: &str, f: impl Into<Arc<Field>>) -> Self {
        self.fetch_sources.insert(id.to_string(), f.into());
        self
    }

    /// Declare a region `fetch` may read.
    pub fn declare(mut self, id: &str, r: Region) -> Self {
        self.declared.push((id.to_string(), r));
        self
    }

    /// Declare every region of `node`'s input plan for the current region and params.
    pub fn declare_plan(mut self, node: &dyn Node) -> Self {
        for q in plan_inputs(node, &self.params, self.region, &self.world) {
            self.declared.push((q.input.to_string(), q.region));
        }
        self
    }

    pub fn resource(mut self, id: ResourceId, r: Resource) -> Self {
        self.resources.insert(id, Arc::new(r));
        self
    }

    /// Restrict the wanted outputs (default: all).
    pub fn want(mut self, outputs: &[&str]) -> Self {
        self.wanted = Some(outputs.iter().map(|s| s.to_string()).collect());
        self
    }

    /// The cancel flag; set it to cancel.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub fn outputs(&self) -> &BTreeMap<String, Data> {
        &self.outputs
    }

    pub fn output(&self, id: &str) -> Option<&Data> {
        self.outputs.get(id)
    }

    /// The output as a field, if it is one.
    pub fn output_field(&self, id: &str) -> Option<&Arc<Field>> {
        self.outputs.get(id).and_then(Data::as_field)
    }

    pub fn take_outputs(&mut self) -> BTreeMap<String, Data> {
        std::mem::take(&mut self.outputs)
    }

    pub fn stats(&self) -> &[(&'static str, f64)] {
        &self.stats
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Last reported progress.
    pub fn last_progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }

    /// Check the outputs against the spec (plan 2.4 step 5, conformance rule 1): every output is
    /// declared, has the declared kind, and fields cover exactly the region; every wanted output
    /// is present.
    pub fn validate_outputs(&self) -> Result<(), NodeError> {
        for (id, d) in &self.outputs {
            let spec = self
                .spec
                .output(id)
                .ok_or_else(|| NodeError::Contract(format!("undeclared output `{id}`")))?;
            if d.kind() != spec.kind {
                return Err(NodeError::Contract(format!(
                    "output `{id}` is {:?}, declared {:?}",
                    d.kind(),
                    spec.kind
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
            if self.wants(o.id) && !self.outputs.contains_key(o.id) {
                return Err(NodeError::Contract(format!(
                    "wanted output `{}` was not set",
                    o.id
                )));
            }
        }
        Ok(())
    }

    /// Run `node.eval` on this thread inside `catch_unwind`, then validate the outputs. On any
    /// error the outputs are discarded.
    pub fn run(&mut self, node: &dyn Node) -> Result<(), NodeError> {
        self.eval_thread = Some(std::thread::current().id());
        let r = guarded_result(|| {
            let mut ctx = EvalCtx::new(self);
            node.eval(&mut ctx)
        })
        .and_then(|()| self.validate_outputs());
        self.eval_thread = None;
        if r.is_err() {
            self.discard_outputs();
        }
        r
    }

    /// Run `node.prepare` inside `catch_unwind`.
    pub fn run_prepare(&mut self, node: &dyn Node) -> Result<GlobalState, NodeError> {
        guarded_result(|| {
            let mut ctx = PrepareCtx::new(self);
            node.prepare(&mut ctx)
        })
    }

    /// Run an action inside `catch_unwind`; errors if the spec does not list it.
    pub fn run_action(
        &mut self,
        node: &dyn Node,
        id: &str,
        view: ViewInfo,
        out_dir: Option<PathBuf>,
    ) -> Result<ActionResult, NodeError> {
        if self.spec.action(id).is_none() {
            return Err(NodeError::Contract(format!("unknown action `{id}`")));
        }
        let target = self.action_target.clone();
        guarded_result(|| {
            let mut ctx = ActionCtx::new(self);
            ctx.view = view;
            ctx.out_dir = out_dir;
            ctx.target = target;
            node.run_action(id, &mut ctx)
        })
    }
}

static NO_FIELDS: [Arc<Field>; 0] = [];

impl CtxBackend for MemBackend {
    fn region(&self) -> Region {
        self.region
    }
    fn world(&self) -> &WorldInfo {
        &self.world
    }
    fn params(&self) -> &Params {
        &self.params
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
        self.fields
            .get(id)
            .map(|v| v.as_slice())
            .unwrap_or(&NO_FIELDS)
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
        self.parents.get(output).map(|f| f.as_ref())
    }
    fn fetch(&self, id: &str, r: Region) -> Result<Arc<Field>, NodeError> {
        let declared = self
            .declared
            .iter()
            .any(|(i, d)| i == id && d.contains_region(&r));
        if !declared {
            return Err(NodeError::Contract(format!(
                "fetch of `{id}` at {r:?} was not declared in input_regions"
            )));
        }
        let src = self
            .fetch_sources
            .get(id)
            .ok_or_else(|| NodeError::MissingInput(id.to_string()))?;
        if src.region == r {
            return Ok(src.clone());
        }
        src.crop(&r).map(Arc::new)
    }
    fn resource(&self, id: ResourceId) -> Option<Arc<Resource>> {
        self.resources.get(&id).cloned()
    }
    fn wants(&self, output: &str) -> bool {
        self.wanted.as_ref().is_none_or(|w| w.contains(output))
    }
    fn apply_coarse(&mut self, c: &CoarseOutputs) -> Result<(), NodeError> {
        for (id, f) in &c.outputs {
            let spec = self
                .spec
                .output(id)
                .ok_or_else(|| NodeError::Contract(format!("undeclared output `{id}`")))?;
            let delta_in = match spec.upsample {
                crate::spec::Upsample::DeltaOf(i) => self
                    .fields
                    .get(i)
                    .and_then(|v| v.first())
                    .map(|f| f.as_ref()),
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
    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn cancel_handle(&self) -> Option<Arc<AtomicBool>> {
        Some(self.cancel.clone())
    }
    fn progress(&self, f: f32) {
        self.progress
            .store(f.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    fn discard_outputs(&mut self) {
        self.outputs.clear();
    }
    fn eval_thread(&self) -> Option<ThreadId> {
        self.eval_thread
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::PortKind;
    use crate::node::{ConformanceCfg, ParamEdit};
    use crate::ops::hash;
    use crate::params::{ParamSpec, ParamValue};
    use crate::spec::{ActionNeeds, ActionSpec, InputSpec, Locality, OutputSpec, Upsample};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    // ---- A hand-written Pointwise node: out = height + amp * (hash noise per world cell) ----
    struct Jitter;
    const J_INS: &[InputSpec] = &[InputSpec::new("height", "Height", PortKind::Height)];
    const J_OUTS: &[OutputSpec] = &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("noise", "Noise", PortKind::Mask),
    ];
    const J_PARAMS: &[ParamSpec] = &[
        ParamSpec::float("amp", "Amplitude", 0.0, 100.0, 1.0).mutation(0.3),
        ParamSpec::new("seed", "Seed", crate::params::ParamKind::Seed),
    ];
    const J_ACTIONS: &[ActionSpec] = &[ActionSpec {
        id: "double",
        label: "Double",
        help: "Double the amplitude",
        needs: ActionNeeds::NOTHING,
    }];
    static J_SPEC: NodeSpec = NodeSpec {
        inputs: J_INS,
        outputs: J_OUTS,
        params: J_PARAMS,
        actions: J_ACTIONS,
        primary: Some(("height", "height")),
        maskable: true,
        ..NodeSpec::new("test.jitter", "Jitter", "test")
    };

    impl Node for Jitter {
        fn spec(&self) -> &'static NodeSpec {
            &J_SPEC
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let amp = ctx.p().float32("amp")?;
            let seed = hash::combine_seeds(ctx.seed(), ctx.p().seed("seed")?);
            let r = ctx.region();
            let [ox, oy] = ctx.world_px();
            let input = ctx
                .field("height")
                .ok_or_else(|| NodeError::MissingInput("height".into()))?;
            let src = if input.region == r {
                input.clone()
            } else {
                input.crop(&r)?
            };
            let mut out = ctx.alloc(FieldKind::Height);
            let mut noise = ctx.alloc(FieldKind::Mask);
            for y in 0..r.h {
                ctx.cancelled()?;
                for x in 0..r.w {
                    let n = hash::hash_unit(seed, 1, ox + x as i64, oy + y as i64, 0);
                    let i = out.index(x, y);
                    out.data_mut()[i] = src.data()[i] + amp * n;
                    noise.data_mut()[i] = n;
                }
            }
            ctx.progress(1.0);
            ctx.stat("pixels", r.pixel_count() as f64);
            if ctx.wants("noise") {
                ctx.set("noise", noise);
            }
            ctx.set("height", out);
            Ok(())
        }
        fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
            match id {
                "double" => Ok(ActionResult::ParamEdits(vec![ParamEdit {
                    param: "amp".into(),
                    value: ParamValue::Float(ctx.p().float("amp")? * 2.0),
                }])),
                _ => Err(NodeError::Contract(format!("no action {id}"))),
            }
        }
    }

    fn base(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            (x as f32) * 0.5 + (y as f32) * 0.25
        })
    }

    fn run_on(r: Region, input: &Field) -> Arc<Field> {
        let mut b = MemBackend::new(&J_SPEC, r)
            .with_seed(7)
            .with_params(&Params::new().with("amp", ParamValue::Float(3.0)))
            .unwrap()
            .input("height", input.clone());
        b.run(&Jitter).unwrap();
        b.output_field("height").unwrap().clone()
    }

    #[test]
    fn pointwise_node_runs_on_mem_backend() {
        let r = Region::on_grid(2.0, -7, 5, 33, 31);
        let input = base(r);
        let mut b = MemBackend::new(&J_SPEC, r)
            .with_seed(7)
            .input("height", input.clone());
        b.run(&Jitter).unwrap();
        let out = b.output_field("height").unwrap();
        assert_eq!(out.region, r);
        assert!(out.all_finite());
        let noise = b.output_field("noise").unwrap();
        for (o, (i, n)) in out.data().iter().zip(input.data().iter().zip(noise.data())) {
            assert_eq!(*o, i + n); // amp = 1 by default
            assert!((0.0..1.0).contains(n));
        }
        assert_eq!(b.stats(), &[("pixels", (33 * 31) as f64)]);
        assert_eq!(b.last_progress(), 1.0);
        assert!(b.warnings().is_empty());
        assert_eq!(
            Jitter.conformance(),
            ConformanceCfg::for_locality(Locality::Pointwise)
        );
    }

    #[test]
    fn pointwise_tiled_equals_whole_bit_exact() {
        // 3 x 3 tiles at an odd, non-zero world offset (conformance rule 3a).
        let whole_r = Region::on_grid(1.0, 13, -9, 30, 27);
        let input = base(whole_r);
        let whole = run_on(whole_r, &input);
        let [ox, oy] = whole_r.world_px();
        for ty in 0..3 {
            for tx in 0..3 {
                let t = Region::on_grid(1.0, ox + tx * 10, oy + ty * 9, 10, 9);
                let tile = run_on(t, &input.crop(&t).unwrap());
                assert!(tile.bits_eq(&whole.crop(&t).unwrap()));
            }
        }
    }

    #[test]
    fn wants_and_validation() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let mut b = MemBackend::new(&J_SPEC, r)
            .input("height", base(r))
            .want(&["height"]);
        b.run(&Jitter).unwrap();
        assert!(b.output("noise").is_none());
        assert_eq!(b.outputs().len(), 1);
        // Missing input -> error, outputs discarded.
        let mut b = MemBackend::new(&J_SPEC, r);
        assert_eq!(
            b.run(&Jitter),
            Err(NodeError::MissingInput("height".into()))
        );
        assert!(b.outputs().is_empty());
        // Wrong region / kind / undeclared output are Contract errors.
        let mut b = MemBackend::new(&J_SPEC, r).want(&[]);
        b.set_output("height", Data::from(base(Region::on_grid(1.0, 0, 0, 3, 3))));
        assert!(b.validate_outputs().is_err());
        b.set_output("height", Data::from(Field::new(FieldKind::Mask, r)));
        assert!(b.validate_outputs().is_err());
        b.discard_outputs();
        b.set_output("other", Data::from(Field::new(FieldKind::Height, r)));
        assert!(b.validate_outputs().is_err());
        b.discard_outputs();
        assert!(b.validate_outputs().is_ok());
        let wanted_missing = MemBackend::new(&J_SPEC, r);
        assert!(wanted_missing.validate_outputs().is_err());
    }

    #[test]
    fn cancel_is_reported() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let mut b = MemBackend::new(&J_SPEC, r).input("height", base(r));
        b.cancel_flag().store(true, Ordering::Relaxed);
        assert_eq!(b.run(&Jitter), Err(NodeError::Cancelled));
        assert!(b.outputs().is_empty());
    }

    #[test]
    fn panic_becomes_error() {
        struct Boom;
        impl Node for Boom {
            fn spec(&self) -> &'static NodeSpec {
                &J_SPEC
            }
            fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
                panic!("kaboom")
            }
        }
        let mut b = MemBackend::new(&J_SPEC, Region::on_grid(1.0, 0, 0, 1, 1));
        assert_eq!(b.run(&Boom), Err(NodeError::Panic("kaboom".into())));
    }

    fn assert_send<T: Send>(_: &T) {}

    #[test]
    #[allow(clippy::disallowed_methods)] // the test itself moves a context to another thread
    fn ctx_moves_to_another_thread_and_outputs_can_be_discarded() {
        let r = Region::on_grid(1.0, 0, 0, 16, 16);
        let mut b = MemBackend::new(&J_SPEC, r)
            .with_seed(3)
            .input("height", base(r));
        {
            let ctx = EvalCtx::new(&mut b);
            assert_send(&ctx);
            std::thread::scope(|s| {
                s.spawn(move || {
                    let mut ctx = ctx;
                    Jitter.eval(&mut ctx).unwrap();
                })
                .join()
                .unwrap();
            });
        }
        assert!(b.output_field("height").is_some());
        assert!(b.validate_outputs().is_ok());
        // The engine discards the outputs of a failed attempt.
        let be: &mut dyn CtxBackend = &mut b;
        be.discard_outputs();
        assert!(b.outputs().is_empty());
        // And the backend itself can move to another thread and run there.
        let out = std::thread::scope(|s| {
            s.spawn(move || {
                b.run(&Jitter).unwrap();
                b.take_outputs()
            })
            .join()
            .unwrap()
        });
        assert_eq!(out.len(), 2);
    }

    #[test]
    #[allow(clippy::disallowed_methods)]
    fn fetch_off_eval_thread_is_caught_in_debug() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let mut b = MemBackend::new(&J_SPEC, r)
            .declare("height", r)
            .fetch_source("height", base(r));
        b.eval_thread = Some(std::thread::current().id());
        let ctx = EvalCtx::new(&mut b);
        assert!(ctx.fetch("height", r).is_ok());
        let res = std::thread::scope(|s| {
            s.spawn(move || catch_unwind(AssertUnwindSafe(|| ctx.fetch("height", r).is_ok())))
                .join()
        });
        if cfg!(debug_assertions) {
            assert!(res.unwrap().is_err());
        }
    }

    #[test]
    fn fetch_coarse_parent_global_resources() {
        struct St(u32);
        impl SimState for St {
            fn bytes(&self) -> u64 {
                4
            }
        }
        let r = Region::on_grid(1.0, 4, 4, 4, 4);
        let big = base(Region::on_grid(1.0, 0, 0, 16, 16));
        let b = MemBackend::new(&J_SPEC, r)
            .declare("height", Region::on_grid(1.0, 2, 2, 8, 8))
            .fetch_source("height", big.clone())
            .coarse_input("height", big.clone())
            .parent_output("height", big.crop(&r).unwrap())
            .global(GlobalState::new(St(9)))
            .resource(ResourceId(1), Resource::Text("hi".into()))
            .with_level(LevelInfo {
                ratio_to_parent: 4,
                is_final: false,
            })
            .with_quality(Quality::Final)
            .with_world(WorldInfo {
                seed: 5,
                ..Default::default()
            })
            .input("pts", PointSet::default())
            .input("paths", PathSet::default())
            .input("masks", MaskSet::default());
        let mut b = b;
        let mut ctx = EvalCtx::new(&mut b);
        let f = ctx
            .fetch("height", Region::on_grid(1.0, 3, 3, 6, 6))
            .unwrap();
        assert_eq!(f.get(0, 0, 0), big.get(3, 3, 0));
        assert!(matches!(
            ctx.fetch("height", Region::on_grid(1.0, 0, 0, 6, 6)),
            Err(NodeError::Contract(_))
        ));
        assert!(matches!(ctx.fetch("other", r), Err(NodeError::Contract(_))));
        assert_eq!(ctx.coarse("height").map(|f| f.w()), Some(16));
        assert!(ctx.parent("height").is_some());
        assert_eq!(ctx.global::<St>().map(|s| s.0), Some(9));
        assert!(ctx.global_field("delta").is_none());
        let g = ctx.global_state().unwrap();
        assert_eq!(g.get::<St>().map(|s| s.0), Some(9));
        assert!(ctx.resource(ResourceId(1)).is_some());
        assert!(ctx.resource(ResourceId(2)).is_none());
        assert_eq!(ctx.level().ratio_to_parent, 4);
        assert_eq!(ctx.quality(), Quality::Final);
        assert_eq!(ctx.world().seed, 5);
        assert_eq!(ctx.world_px(), [4, 4]);
        assert!(
            ctx.points("pts").is_some()
                && ctx.paths("paths").is_some()
                && ctx.masks("masks").is_some()
        );
        assert!(ctx.fields("nope").is_empty());
        assert_eq!(ctx.scratch(3, 2, 2).data().len(), 12);
        assert!(ctx.try_alloc(FieldKind::Color).is_ok());
        ctx.warn("careful".into());
        ctx.stat("k", 1.0);
        assert_eq!(b.warnings(), &["careful".to_string()]);
    }

    #[test]
    fn apply_coarse_uses_upsample_rules() {
        const OUTS: &[OutputSpec] = &[
            OutputSpec::new("height", "Height", PortKind::Height)
                .upsample(Upsample::DeltaOf("height")),
            OutputSpec::new("ids", "Ids", PortKind::Scalar).upsample(Upsample::Nearest),
        ];
        static SPEC: NodeSpec = NodeSpec {
            inputs: J_INS,
            outputs: OUTS,
            ..NodeSpec::new("test.coarse", "C", "t")
        };
        let r = Region::on_grid(1.0, 0, 0, 16, 16);
        let hi = base(r);
        let mut lo = crate::ops::pyramid::downsample(&hi, 4).unwrap();
        lo.data_mut().iter_mut().for_each(|v| *v += 1.0);
        let ids = Field::from_fn(FieldKind::Scalar, r.coarsen(4), |x, y, _| {
            (x + 4 * y) as f32
        });
        let mut b = MemBackend::new(&SPEC, r).input("height", hi.clone());
        let mut ctx = EvalCtx::new(&mut b);
        ctx.apply_coarse(&CoarseOutputs {
            outputs: vec![
                ("height".into(), Arc::new(lo)),
                ("ids".into(), Arc::new(ids)),
            ],
        })
        .unwrap();
        assert!(
            ctx.apply_coarse(&CoarseOutputs {
                outputs: vec![("zzz".into(), Arc::new(hi.clone()))]
            })
            .is_err()
        );
        let h = b.output_field("height").unwrap();
        for (o, i) in h.data().iter().zip(hi.data()) {
            assert!((o - (i + 1.0)).abs() < 1e-4);
        }
        let idf = b.output_field("ids").unwrap();
        assert_eq!(idf.get(5, 9, 0), Some((1 + 4 * 2) as f32));
        assert!(b.validate_outputs().is_ok());
    }

    #[test]
    fn action_target_reaches_the_action() {
        struct Who;
        impl Node for Who {
            fn spec(&self) -> &'static NodeSpec {
                &J_SPEC
            }
            fn eval(&self, _: &mut EvalCtx) -> Result<(), NodeError> {
                Ok(())
            }
            fn run_action(&self, _: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
                let n = ctx.node().map_or(-1.0, |n| n.0 as f64);
                let g = ctx.graph().map_or(-1.0, |g| g.nodes.len() as f64);
                Ok(ActionResult::ParamEdits(vec![
                    ParamEdit {
                        param: "node".into(),
                        value: ParamValue::Float(n),
                    },
                    ParamEdit {
                        param: "graph".into(),
                        value: ParamValue::Float(g),
                    },
                ]))
            }
        }
        let vals = |res: ActionResult| match res {
            ActionResult::ParamEdits(e) => e.into_iter().map(|e| e.value).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let mut b = MemBackend::new(&J_SPEC, r);
        let res = b.run_action(&Who, "double", ViewInfo::default(), None);
        assert_eq!(
            vals(res.unwrap()),
            vec![ParamValue::Float(-1.0), ParamValue::Float(-1.0)]
        );
        let mut g = GraphDoc::new();
        let a = g.add_node(crate::graph::NodeDoc::new("x.a"));
        let me = g.add_node(crate::graph::NodeDoc::new("x.b"));
        assert_ne!(a, me);
        let mut b = MemBackend::new(&J_SPEC, r).with_action_target(me, Arc::new(g));
        let res = b.run_action(&Who, "double", ViewInfo::default(), None);
        assert_eq!(
            vals(res.unwrap()),
            vec![ParamValue::Float(me.0 as f64), ParamValue::Float(2.0)]
        );
    }

    #[test]
    fn actions_and_prepare_run() {
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let mut b = MemBackend::new(&J_SPEC, r);
        match b
            .run_action(&Jitter, "double", ViewInfo::default(), None)
            .unwrap()
        {
            ActionResult::ParamEdits(e) => assert_eq!(e[0].value, ParamValue::Float(2.0)),
            other => panic!("{other:?}"),
        }
        assert!(
            b.run_action(&Jitter, "nope", ViewInfo::default(), None)
                .is_err()
        );
        assert!(matches!(
            b.run_prepare(&Jitter),
            Err(NodeError::Contract(_))
        ));
        let mut a = ActionCtx::new(&mut b);
        a.out_dir = Some(PathBuf::from("/tmp"));
        assert_eq!(a.region(), r);
        let p = PrepareCtx::new(&mut b);
        p.progress(2.0);
        assert!(p.cancelled().is_ok());
        assert_eq!(b.last_progress(), 1.0);
        assert!(std::ptr::eq(b.spec(), &J_SPEC));
        b.set_region(Region::on_grid(1.0, 1, 1, 1, 1));
        assert_eq!(b.region().w, 1);
    }

    #[test]
    fn declare_plan_and_bad_params() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let b = MemBackend::new(&J_SPEC, r).declare_plan(&Jitter);
        assert_eq!(b.declared.len(), 1);
        assert!(
            MemBackend::new(&J_SPEC, r)
                .with_params(&Params::new().with("amp", ParamValue::Bool(true)))
                .is_err()
        );
    }
}
