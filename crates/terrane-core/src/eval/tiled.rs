//! Tiled request mode (plan 2.4 "Two request modes", 2.5 "Build driver" points 2 and 3, 2.9
//! "Between tiles", 2.10 "Fallback").
//!
//! Owner: E1c.
//!
//! Every request above 4096 pixels (the preview included) is answered in aligned tiles of
//! [`TILE_PX`] pixels. Both request modes call the same `Node::eval` through E1's planner and
//! E1d's parallel executor; rule 3 of the node contract keeps them equal.
//!
//! - **Tiles.** Tiles are aligned on the world pixel grid of the request (tile `(tx, ty)` covers
//!   world pixels `tx*T .. (tx+1)*T`), cut to the region asked ([`tile_grid`]). Each tile of the
//!   target is planned with [`Engine::plan_with`] against **one** backend snapshot for the whole
//!   request, so a node uses one backend for all tiles.
//! - **Materialisation rule** (2.5 point 2). A node (not the target) is stored as aligned tiles
//!   in the request's tile cache when, on the request grid, it has a Halo, Pull or Global
//!   consumer or more than one consumer node. Its tiles are computed as units of their own
//!   (planned with the node's port as target on the aligned tile, cut to the area its consumers
//!   need). A consumer step that reads it on a padded region gets that region assembled from
//!   the tiles: the assembled outputs are put into the engine cache under the step's own key
//!   and pinned for the run (E1's pull pass then needs none of the step's inputs), and removed
//!   after the run. Every other node is fused or evaluated directly on the padded region by the
//!   planner: Pointwise upstream is never assembled from neighbour tiles.
//! - **Reference counts.** Each materialised tile counts the units that read it; it is dropped
//!   when the last one has run.
//! - **World-field fallback** (2.5 point 3). When one tile's declared input region of a Pull
//!   node spans more than [`MAX_FOOTPRINT_ROWS`] tile rows, the node feeding that input is
//!   evaluated once as a world field at `min(8192, request resolution)` and sampled from there
//!   (exact crop on the same grid, by the output's `Upsample` rule otherwise), with a notice.
//!   The world field is grown to every footprint that reaches past the world edge, so the
//!   tiles read there what the direct request reads.
//! - **Scheduling** (2.9). Units are ordered depth-first from the target tiles in row-major
//!   order (a materialised tile is made just before its first reader). They run in windows of
//!   at most `window` units (default: the request's thread count) through
//!   [`ParallelExecutor::execute_batch`], so tile jobs are jobs of the shared scheduler on the
//!   one evaluation pool; no thread is started here.
//! - **Tile-ready callback.** Each finished target tile is handed to [`TiledOpts::on_tile`] at
//!   once, in row-major order, so the viewport can show the rung tile by tile.
//! - **Colour storage.** Above 4096 colour tiles (the tile cache and the result) are stored as
//!   16-bit float RGBA; nodes and callbacks still see f32 ([`StoredField`]).
//! - **GPU faults** (2.10). A failed GPU attempt in any window ends the attempt: the request is
//!   planned again from the start with a fresh snapshot (the kernel is off now) and every tile
//!   made so far is discarded; E1d's executor removes the cache entries of the failed kernel.

use crate::data::{Data, PortKind};
use crate::error::NodeError;
use crate::eval::backend::{BackendSnapshot, BackendTag, JobSize};
use crate::eval::bank::{Bank, Charge, NewTile, assemble_fields};
use crate::eval::cache::{CacheKey, CacheValue, Outputs};
use crate::eval::context::{ContextPins, Demand, demands};
use crate::eval::engine::{Engine, MAX_REPLANS, Plan, StepId, StepKind};
use crate::eval::exec::{ExecOutcome, ParallelExecutor, context_closure};
use crate::eval::global::res_of;
use crate::eval::progress::{NodeProgress, is_node_work};
use crate::eval::request::{CancelToken, DIRECT_MAX_PX, EvalError, EvalOpts, EvalReport};
use crate::eval::resample_adapter::adapt_data;
use crate::eval::spill::SpillDir;
use crate::field::{Field, FieldKind, Unit};
use crate::graph::{GraphSnapshot, NodeId, PortRef};
use crate::maskset::MaskSet;
use crate::region::{PX_RATIO_EPS, Region};
use crate::spec::{Locality, Upsample};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

/// Tile size of tiled requests in pixels (plan 2.4).
pub const TILE_PX: u32 = 2048;
/// A Pull footprint that spans more tile rows than this reads its input from a world field.
pub const MAX_FOOTPRINT_ROWS: u32 = 4;
/// The largest resolution of a world field of the Pull fallback.
pub const WORLD_FIELD_MAX_RES: u32 = 8192;

/// True when a request on `r` is answered in tiles (wider or taller than 4096 pixels).
pub fn needs_tiled(r: &Region) -> bool {
    r.w > DIRECT_MAX_PX || r.h > DIRECT_MAX_PX
}

// ---------------------------------------------------------------------------------------------
// Tile geometry
// ---------------------------------------------------------------------------------------------

/// One tile of a tiled request.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileSpec {
    /// Index in row-major order (row 0 is the southern-most row).
    pub index: usize,
    /// Column and row inside the grid of the request.
    pub col: u32,
    pub row: u32,
    /// World tile indices: the tile lies in world pixels `tx*T .. (tx+1)*T` (and the same in y).
    pub tx: i64,
    pub ty: i64,
    /// The pixels of the tile: the aligned block cut to the region of the grid.
    pub region: Region,
}

/// The aligned tiles of `tile_px` pixels on `clip`'s world grid that overlap `clip`, each cut to
/// `clip`, in row-major order from the south. Empty for an empty region.
pub fn tile_grid(clip: &Region, tile_px: u32) -> Vec<TileSpec> {
    if clip.is_empty() {
        return Vec::new();
    }
    let t = i64::from(tile_px.max(1));
    let [x0, y0] = clip.world_px();
    let x1 = x0 + i64::from(clip.w) - 1;
    let y1 = y0 + i64::from(clip.h) - 1;
    let (tx0, tx1) = (x0.div_euclid(t), x1.div_euclid(t));
    let (ty0, ty1) = (y0.div_euclid(t), y1.div_euclid(t));
    let mut out = Vec::new();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let block = Region::on_grid(clip.px, tx * t, ty * t, tile_px.max(1), tile_px.max(1));
            if let Some(region) = block.intersect(clip) {
                out.push(TileSpec {
                    index: out.len(),
                    col: (tx - tx0) as u32,
                    row: (ty - ty0) as u32,
                    tx,
                    ty,
                    region,
                });
            }
        }
    }
    out
}

/// The number of aligned tile rows of `tile_px` pixels that `r` spans on its own grid.
pub fn footprint_rows(r: &Region, tile_px: u32) -> u32 {
    if r.is_empty() {
        return 0;
    }
    let t = i64::from(tile_px.max(1));
    let [_, y0] = r.world_px();
    let y1 = y0 + i64::from(r.h) - 1;
    (y1.div_euclid(t) - y0.div_euclid(t) + 1) as u32
}

/// The smallest region on the grid of the first region that contains every region (all on
/// that grid). `None` for an empty list or mixed grids.
pub fn bounding_region(regions: &[Region]) -> Option<Region> {
    let first = regions.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for r in regions {
        if !r.same_grid(first) || r.is_empty() {
            return None;
        }
        let [x, y] = r.world_px();
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x + i64::from(r.w));
        y1 = y1.max(y + i64::from(r.h));
    }
    let w = u32::try_from(x1 - x0).ok()?;
    let h = u32::try_from(y1 - y0).ok()?;
    Some(Region::on_grid(first.px, x0, y0, w, h))
}

// ---------------------------------------------------------------------------------------------
// Stored tiles (16-bit float colour)
// ---------------------------------------------------------------------------------------------

/// The value a 16-bit float store gives back for `v`.
pub fn half_roundtrip(v: f32) -> f32 {
    half::f16::from_f32(v).to_f32()
}

#[derive(Clone, Debug)]
enum Store {
    F32(Arc<Field>),
    F16 {
        kind: FieldKind,
        unit: Unit,
        region: Region,
        channels: u8,
        data: Arc<[half::f16]>,
    },
}

/// A field as the tile cache keeps it: colour fields as 16-bit floats when asked, every other
/// field as it is.
#[derive(Clone, Debug)]
pub struct StoredField(Store);

impl StoredField {
    /// Store `f`; a colour field becomes 16-bit float when `half` is true.
    pub fn new(f: Arc<Field>, half: bool) -> Self {
        if half && f.kind == FieldKind::Color {
            let data: Arc<[half::f16]> = f.data().iter().map(|v| half::f16::from_f32(*v)).collect();
            Self(Store::F16 {
                kind: f.kind,
                unit: f.unit,
                region: f.region,
                channels: f.channels,
                data,
            })
        } else {
            Self(Store::F32(f))
        }
    }

    /// True when the values are kept as 16-bit floats.
    pub fn is_half(&self) -> bool {
        matches!(self.0, Store::F16 { .. })
    }

    pub fn region(&self) -> Region {
        match &self.0 {
            Store::F32(f) => f.region,
            Store::F16 { region, .. } => *region,
        }
    }

    /// Bytes held.
    pub fn bytes(&self) -> u64 {
        match &self.0 {
            Store::F32(f) => f.bytes(),
            Store::F16 { data, .. } => data.len() as u64 * 2,
        }
    }

    /// The field as f32 (decoded from 16-bit floats when stored so).
    pub fn field(&self) -> Arc<Field> {
        match &self.0 {
            Store::F32(f) => f.clone(),
            Store::F16 {
                kind,
                unit,
                region,
                channels,
                data,
            } => {
                let mut f = Field::with_channels(*kind, *region, *channels).with_unit(*unit);
                for (o, v) in f.data_mut().iter_mut().zip(data.iter()) {
                    *o = v.to_f32();
                }
                Arc::new(f)
            }
        }
    }
}

/// Data of one tile as stored: a field or a mask set (per map).
#[derive(Clone, Debug)]
pub enum StoredData {
    Field(StoredField),
    Masks(Vec<(Cow<'static, str>, StoredField)>),
}

impl StoredData {
    /// Store `d` (colour as 16-bit float when `half`). `None` for paths and points: they are
    /// not tiled.
    pub fn new(d: &Data, half: bool) -> Option<Self> {
        match d {
            Data::Field(f) => Some(Self::Field(StoredField::new(f.clone(), half))),
            Data::Masks(m) => Some(Self::Masks(
                m.maps
                    .iter()
                    .map(|(k, f)| (k.clone(), StoredField::new(f.clone(), half)))
                    .collect(),
            )),
            Data::Paths(_) | Data::Points(_) => None,
        }
    }

    /// The data as nodes see it (f32).
    pub fn data(&self) -> Data {
        match self {
            Self::Field(f) => Data::Field(f.field()),
            Self::Masks(maps) => {
                let mut m = MaskSet::default();
                for (k, f) in maps {
                    m.maps.insert(k.clone(), f.field());
                }
                Data::from(m)
            }
        }
    }

    /// Bytes held.
    pub fn bytes(&self) -> u64 {
        match self {
            Self::Field(f) => f.bytes(),
            Self::Masks(maps) => maps.iter().map(|(_, f)| f.bytes()).sum(),
        }
    }
}

/// Assemble tiles (disjoint) of one output onto `region`.
pub fn assemble<'a>(
    tiles: impl IntoIterator<Item = &'a StoredData>,
    region: Region,
) -> Result<Data, NodeError> {
    let tiles: Vec<&StoredData> = tiles.into_iter().collect();
    match tiles.first() {
        None => Err(NodeError::Contract(format!("no tiles for {region:?}"))),
        Some(StoredData::Field(_)) => {
            let parts = tiles.iter().filter_map(|t| match t {
                StoredData::Field(f) => Some(f),
                StoredData::Masks(_) => None,
            });
            Ok(Data::Field(assemble_fields(parts, region)?))
        }
        Some(StoredData::Masks(first)) => {
            let mut m = MaskSet::default();
            for (k, _) in first {
                let parts = tiles.iter().filter_map(|t| match t {
                    StoredData::Masks(maps) => maps.iter().find(|(n, _)| n == k).map(|(_, f)| f),
                    StoredData::Field(_) => None,
                });
                m.maps.insert(k.clone(), assemble_fields(parts, region)?);
            }
            Ok(Data::from(m))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Options and results
// ---------------------------------------------------------------------------------------------

/// What the tile-ready callback receives.
#[derive(Clone, Debug)]
pub struct TileReady {
    pub tile: TileSpec,
    /// The output of the target ([`TiledOpts::more_ports`]).
    pub port: String,
    /// The tile's data as f32 (colour decoded from 16-bit floats when stored so).
    pub data: Data,
    /// Target tiles finished so far (this one included) and in all.
    pub done: usize,
    pub total: usize,
    /// Attempt of the request (0; higher after a GPU fault started the request again: the
    /// viewport replaces tiles of earlier attempts).
    pub attempt: u32,
}

/// Called on the coordinator thread for every finished target tile, in row-major order.
pub type TileCallback = Arc<dyn Fn(&TileReady) + Send + Sync>;

/// Options of a tiled request.
#[derive(Clone)]
pub struct TiledOpts {
    /// Tile size in pixels ([`TILE_PX`]; tests use smaller tiles).
    pub tile_px: u32,
    /// Tile units in flight at one time; `None` = the request's thread count.
    pub window: Option<u32>,
    /// Answer requests of 4096 pixels or less in tiles too (tests and builds).
    pub force: bool,
    pub on_tile: Option<TileCallback>,
    /// What the build made before: the simulations and their inputs. A tile reads them and plans
    /// nothing behind them.
    pub context: Option<Arc<ContextPins>>,
    /// Where the tiles that later tiles read go when the memory is full; `None`: all stay in
    /// memory.
    pub spill: Option<SpillDir>,
    /// The caller takes every tile in `on_tile`, so the result has none ([`TiledResult::tiles`]).
    pub hand_over: bool,
    /// Other outputs of the target node, made with the same tiles. Only with `hand_over`.
    pub more_ports: Vec<String>,
    /// A later request reads the same tiles of the target, so they stay in the cache while it has
    /// room. Only with `hand_over`; without it they always stay.
    pub read_again: bool,
}

impl Default for TiledOpts {
    fn default() -> Self {
        Self {
            tile_px: TILE_PX,
            window: None,
            force: false,
            on_tile: None,
            context: None,
            spill: None,
            hand_over: false,
            more_ports: Vec::new(),
            read_again: false,
        }
    }
}

impl std::fmt::Debug for TiledOpts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TiledOpts")
            .field("tile_px", &self.tile_px)
            .field("window", &self.window)
            .field("force", &self.force)
            .field("on_tile", &self.on_tile.is_some())
            .field("context", &self.context.as_ref().map(|c| c.len()))
            .field("spill", &self.spill)
            .field("hand_over", &self.hand_over)
            .field("more_ports", &self.more_ports)
            .field("read_again", &self.read_again)
            .finish()
    }
}

/// The answer of a tiled request: one stored tile per target tile, in row-major order (none with
/// [`TiledOpts::hand_over`]).
#[derive(Clone, Debug)]
pub struct TiledResult {
    pub region: Region,
    pub port: String,
    pub tiles: Vec<(TileSpec, StoredData)>,
}

impl TiledResult {
    /// The whole region as one value (f32).
    pub fn assemble(&self) -> Result<Data, NodeError> {
        assemble(self.tiles.iter().map(|(_, d)| d), self.region)
    }

    /// The data of tile `i` (f32).
    pub fn tile_data(&self, i: usize) -> Option<Data> {
        self.tiles.get(i).map(|(_, d)| d.data())
    }

    /// Bytes held by the stored tiles.
    pub fn bytes(&self) -> u64 {
        self.tiles.iter().map(|(_, d)| d.bytes()).sum()
    }
}

/// What a tiled request did.
#[derive(Clone, Debug, Default)]
pub struct TiledStats {
    /// Target tiles and tile size.
    pub tiles: usize,
    pub tile_px: u32,
    /// Units (target and materialised tiles) of the last attempt and the windows they ran in.
    pub units: usize,
    pub windows: usize,
    /// The most units in one window.
    pub max_window: usize,
    /// Materialised nodes and their tiles (last attempt).
    pub materialised: Vec<NodeId>,
    pub materialised_tiles: usize,
    /// Nodes read from a world field (Pull fallback).
    pub world_fields: Vec<NodeId>,
    /// Names of the threads that ran steps.
    pub threads: BTreeSet<String>,
    /// The most bytes the tile cache held at one time, and the most the memory gate reserved.
    pub peak_tile_cache: u64,
    pub peak_reserved: u64,
    /// Times the request started again after a failed GPU attempt.
    pub restarts: u32,
    /// Backend tags of every node's tile-phase steps over all tiles (last attempt).
    pub backends: BTreeMap<NodeId, BTreeSet<BackendTag>>,
    /// True when colour tiles were stored as 16-bit floats.
    pub half_colour: bool,
    /// True when the request was answered in direct mode.
    pub direct: bool,
}

/// The outcome of a tiled request.
#[derive(Debug)]
pub struct TiledOutcome {
    pub result: Result<TiledResult, EvalError>,
    pub report: EvalReport,
    pub stats: TiledStats,
}

/// The outcome of [`evaluate`]: one value, direct or assembled from tiles.
#[derive(Debug)]
pub struct RequestOutcome {
    pub result: Result<Data, EvalError>,
    pub report: EvalReport,
    pub stats: TiledStats,
}

// ---------------------------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------------------------

/// Answer a request in the mode its size asks for: direct up to 4096 pixels (unless
/// `topts.force`), tiled above, assembled into one value. Outputs that are not fields or mask
/// sets (paths, points) are always answered directly.
pub fn evaluate(
    exec: &ParallelExecutor,
    g: &GraphSnapshot,
    target: &PortRef,
    region: Region,
    opts: &EvalOpts,
    topts: &TiledOpts,
    cancel: &CancelToken,
) -> RequestOutcome {
    let tileable = target_tileable(exec.engine(), g, target);
    if !tileable || (!topts.force && !needs_tiled(&region)) {
        let ExecOutcome {
            result,
            report,
            exec: _,
        } = match &topts.context {
            Some(c) => exec.evaluate_after(c, g, target, region, opts, cancel),
            None => exec.evaluate(g, target, region, opts, cancel),
        };
        return RequestOutcome {
            result,
            report,
            stats: TiledStats {
                direct: true,
                ..TiledStats::default()
            },
        };
    }
    let out = evaluate_tiled(exec, g, target, region, opts, topts, cancel);
    let result = out.result.and_then(|t| {
        t.assemble().map_err(|error| EvalError::Node {
            node: target.node,
            error,
        })
    });
    RequestOutcome {
        result,
        report: out.report,
        stats: out.stats,
    }
}

/// True when the target port is a field or a mask set (or unknown: the planner reports it).
fn target_tileable(engine: &Engine, g: &GraphSnapshot, target: &PortRef) -> bool {
    let Some(doc) = g.node(target.node) else {
        return true;
    };
    let Some(spec) = engine.registry().spec(&doc.type_id) else {
        return true;
    };
    spec.output(&target.port)
        .is_none_or(|o| o.kind.field_kind().is_some() || o.kind == PortKind::Masks)
}

/// Answer a request in tiles of `topts.tile_px` (whatever its size).
pub fn evaluate_tiled(
    exec: &ParallelExecutor,
    g: &GraphSnapshot,
    target: &PortRef,
    region: Region,
    opts: &EvalOpts,
    topts: &TiledOpts,
    cancel: &CancelToken,
) -> TiledOutcome {
    let t0 = Instant::now();
    let mut report = EvalReport::default();
    let mut stats = TiledStats {
        tile_px: topts.tile_px.max(1),
        half_colour: needs_tiled(&region),
        ..TiledStats::default()
    };
    if region.is_empty() {
        return TiledOutcome {
            result: Err(EvalError::BadRegion(region)),
            report,
            stats,
        };
    }
    if !target_tileable(exec.engine(), g, target) {
        return TiledOutcome {
            result: Err(EvalError::Node {
                node: target.node,
                error: NodeError::Contract(format!(
                    "output `{}` is not a field or mask set; tiled mode cannot answer it",
                    target.port
                )),
            }),
            report,
            stats,
        };
    }
    let req = Request::new(exec, g, target, region, opts, topts, cancel);
    let mut result = Err(EvalError::Node {
        node: target.node,
        error: NodeError::Failed("too many GPU re-plans".into()),
    });
    for attempt in 0..=MAX_REPLANS {
        match req.attempt(attempt, &mut report, &mut stats) {
            Attempt::Done(r) => {
                result = r;
                break;
            }
            Attempt::Replan => {
                stats.restarts += 1;
                report.replans += 1;
            }
        }
    }
    report.total = t0.elapsed();
    TiledOutcome {
        result,
        report,
        stats,
    }
}

/// Removes the cache entries of `plans` that a failed GPU kernel made (steps of a kernel named
/// in `report.gpu_notices`) and of every step after them. Returns the number removed.
fn discard_failed_gpu<'a>(
    engine: &Engine,
    plans: impl Iterator<Item = &'a Plan>,
    report: &EvalReport,
) -> usize {
    let failed: BTreeSet<&str> = report
        .gpu_notices
        .iter()
        .map(|n| n.type_id.as_str())
        .collect();
    let mut removed = 0;
    for plan in plans {
        let mut tainted = vec![false; plan.steps.len()];
        for (i, st) in plan.steps.iter().enumerate() {
            tainted[i] = (st.backend.is_gpu() && failed.contains(st.type_id.as_str()))
                || st
                    .deps()
                    .iter()
                    .any(|d| tainted.get(*d).copied().unwrap_or(false));
            if tainted[i] && engine.cache().remove(&st.key).is_some() {
                removed += 1;
            }
        }
    }
    removed
}

// ---------------------------------------------------------------------------------------------
// The request
// ---------------------------------------------------------------------------------------------

struct Request<'a> {
    exec: &'a ParallelExecutor,
    g: &'a GraphSnapshot,
    target: &'a PortRef,
    region: Region,
    opts: &'a EvalOpts,
    topts: &'a TiledOpts,
    cancel: &'a CancelToken,
    tile_px: u32,
    half: bool,
    window: usize,
}

/// The units of one attempt and what they read, before anything runs (steps 1 to 5).
struct Layout {
    units: Vec<UnitPlan>,
    grid: Vec<TileSpec>,
    /// The world-field nodes with their ports.
    world: BTreeMap<NodeId, BTreeSet<String>>,
    /// The order in which the units run.
    seq: Vec<usize>,
}

enum Attempt {
    Done(Result<TiledResult, EvalError>),
    Replan,
}

/// A step of a plan whose outputs come from the tile cache or a world field.
#[derive(Clone, Debug)]
struct Sub {
    key: CacheKey,
    node: NodeId,
    region: Region,
    /// The outputs that the unit reads.
    ports: BTreeSet<String>,
    world: bool,
}

/// Materialised tile or target tile: one or more plans (one per port) on one tile.
struct UnitPlan {
    node: NodeId,
    tile: TileSpec,
    ports: Vec<String>,
    plans: Vec<Plan>,
    /// One for each plan.
    scans: Vec<Scan>,
    target: bool,
    subs: Vec<Sub>,
    deps: Vec<usize>,
}

/// True when step `i` of `plan` reads its outputs from the tile cache or a world field: a stored
/// tile-phase step on the request grid, of another node than the unit's, read by another node.
fn substitutable(
    plan: &Plan,
    i: StepId,
    ctx: &BTreeSet<StepId>,
    consumers: &[Vec<StepId>],
    px: f64,
    unit_node: NodeId,
) -> bool {
    let s = &plan.steps[i];
    s.store
        && s.region.px == px
        && s.node != unit_node
        && !ctx.contains(&i)
        && matches!(
            s.kind,
            StepKind::Eval | StepKind::Bypass | StepKind::Resample { .. }
        )
        && consumers[i].iter().any(|c| plan.steps[*c].node != s.node)
}

/// The ports of step `i` that step `c` reads.
pub(crate) fn ports_read(plan: &Plan, c: StepId, i: StepId, out: &mut BTreeSet<String>) {
    let st = &plan.steps[c];
    let mut add = |s: &crate::eval::engine::SourceRef| {
        if s.step == i {
            out.insert(s.port.clone());
        }
    };
    for b in &st.inputs {
        b.sources.iter().for_each(&mut add);
    }
    for (_, s) in &st.coarse {
        add(s);
    }
    if let Some(m) = &st.mask {
        add(m);
    }
    if let StepKind::Resample { delta, .. } = &st.kind {
        for (_, s) in delta {
            add(s);
        }
    }
}

/// What the tiles of a unit read, found one time for each plan.
struct Scan {
    unit_node: NodeId,
    ctx: BTreeSet<StepId>,
    /// The steps that run or are read when nothing is taken from tiles.
    live: Vec<bool>,
    /// The result of the step is there before the tiles ([`TiledOpts::context`]).
    ready: Vec<bool>,
    /// The live steps that read each step.
    consumers: Vec<Vec<StepId>>,
}

impl Scan {
    fn new(plan: &Plan, unit_node: NodeId, context: Option<&ContextPins>) -> Self {
        let mut ready = vec![false; plan.steps.len()];
        let live = match context {
            Some(c) => {
                let of = demands(plan, Demand::of([&plan.port]), |i, d| {
                    ready[i] = c.serves(&plan.steps[i], d);
                    ready[i]
                });
                of.iter().map(Option::is_some).collect()
            }
            None => reached(plan, |_| false),
        };
        let mut consumers = vec![Vec::new(); plan.steps.len()];
        for (i, s) in plan.steps.iter().enumerate() {
            if live[i] && !ready[i] {
                s.deps().into_iter().for_each(|d| consumers[d].push(i));
            }
        }
        Self {
            unit_node,
            ctx: context_closure(plan),
            live,
            ready,
            consumers,
        }
    }

    /// The ports of step `i` that the steps of other nodes read.
    fn ports_of(&self, plan: &Plan, i: StepId) -> BTreeSet<String> {
        let mut ports = BTreeSet::new();
        let own = plan.steps[i].node;
        for c in &self.consumers[i] {
            if plan.steps[*c].node != own {
                ports_read(plan, *c, i, &mut ports);
            }
        }
        ports
    }

    fn subst(&self, plan: &Plan, i: StepId, px: f64) -> bool {
        self.live[i]
            && !self.ready[i]
            && substitutable(plan, i, &self.ctx, &self.consumers, px, self.unit_node)
    }

    /// The steps of `plan` that are read when the substituted steps of `nodes` come from tiles:
    /// what only they need is not in it.
    fn reached(&self, plan: &Plan, px: f64, nodes: impl Fn(NodeId) -> bool) -> Vec<bool> {
        reached(plan, |i| {
            self.ready[i] || (nodes(plan.steps[i].node) && self.subst(plan, i, px))
        })
    }
}

/// The steps that the target of `plan` needs, when the steps of `stop` are there already.
pub(crate) fn reached(plan: &Plan, stop: impl Fn(StepId) -> bool) -> Vec<bool> {
    let mut seen = vec![false; plan.steps.len()];
    let mut open = vec![plan.target];
    while let Some(i) = open.pop() {
        if !std::mem::replace(&mut seen[i], true) && !stop(i) {
            open.extend(plan.steps[i].deps());
        }
    }
    seen
}

fn merge_report(into: &mut EvalReport, mut from: EvalReport) {
    into.merge_warnings(&mut from);
    for (n, s) in from.status {
        into.set_status(n, s);
    }
    into.merge_failures(from.failures);
    into.timings.extend(from.timings);
    for n in from.notices {
        if !into.notices.contains(&n) {
            into.notices.push(n);
        }
    }
    into.gpu_notices.extend(from.gpu_notices);
    into.stats.extend(from.stats);
    into.computed += from.computed;
    into.cache_hits += from.cache_hits;
    into.gpu_cache_hits += from.gpu_cache_hits;
}

/// The smallest region on the grid of `grid` that covers the area of `r` (any pixel size).
fn cover_on(grid: &Region, r: &Region) -> Region {
    // Float noise is ignored, as in `WorldInfo::grid_region`.
    const EPS: f64 = PX_RATIO_EPS;
    let rect = r.rect();
    let px = grid.px;
    let x0 = (rect.min.x / px + EPS).floor() as i64;
    let y0 = (rect.min.y / px + EPS).floor() as i64;
    let x1 = (rect.max.x / px - EPS).ceil() as i64;
    let y1 = (rect.max.y / px - EPS).ceil() as i64;
    Region::on_grid(px, x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
}

fn notice(report: &mut EvalReport, text: String) {
    if !report.notices.contains(&text) {
        report.notices.push(text);
    }
}

impl<'a> Request<'a> {
    fn new(
        exec: &'a ParallelExecutor,
        g: &'a GraphSnapshot,
        target: &'a PortRef,
        region: Region,
        opts: &'a EvalOpts,
        topts: &'a TiledOpts,
        cancel: &'a CancelToken,
    ) -> Self {
        Self {
            exec,
            g,
            target,
            region,
            opts,
            topts,
            cancel,
            tile_px: topts.tile_px.max(1),
            half: needs_tiled(&region),
            window: topts
                .window
                .unwrap_or_else(|| ParallelExecutor::threads_for(opts))
                .max(1) as usize,
        }
    }
}

impl Request<'_> {
    /// A unit that makes `ports` of `node` on `tile`.
    fn unit(
        &self,
        node: NodeId,
        tile: TileSpec,
        ports: Vec<String>,
        target: bool,
        snap: &BackendSnapshot,
    ) -> Result<UnitPlan, EvalError> {
        let context = self.topts.context.as_deref();
        let mut plans: Vec<Plan> = Vec::with_capacity(ports.len());
        for port in &ports {
            // The plan does not depend on the port.
            plans.push(match plans.first() {
                Some(p) => Plan {
                    port: port.clone(),
                    ..p.clone()
                },
                None => self.plan(&PortRef::new(node, port), tile.region, snap)?,
            });
        }
        let scans: Vec<Scan> = plans.iter().map(|p| Scan::new(p, node, context)).collect();
        for (p, s) in plans.iter_mut().zip(&scans) {
            if let Some(c) = context {
                c.redirect(p, |i| s.ready[i]);
            }
        }
        Ok(UnitPlan {
            node,
            tile,
            ports,
            plans,
            scans,
            target,
            subs: Vec::new(),
            deps: Vec::new(),
        })
    }

    fn engine(&self) -> &Engine {
        self.exec.engine()
    }

    fn label(&self, node: NodeId) -> String {
        self.g
            .node(node)
            .and_then(|d| self.engine().registry().spec(&d.type_id))
            .map_or_else(|| format!("node {}", node.0), |s| s.label.to_string())
    }

    fn locality(&self, plan: &Plan, i: StepId) -> Option<Locality> {
        self.engine()
            .registry()
            .spec(&plan.steps[i].type_id)
            .map(|s| s.locality)
    }

    /// True when every port in `ports` of `node` is a field or a mask set.
    fn ports_tileable(&self, node: NodeId, ports: &BTreeSet<String>) -> bool {
        let Some(spec) = self
            .g
            .node(node)
            .and_then(|d| self.engine().registry().spec(&d.type_id))
        else {
            return false;
        };
        ports.iter().all(|p| {
            spec.output(p)
                .is_some_and(|o| o.kind.field_kind().is_some() || o.kind == PortKind::Masks)
        })
    }

    fn upsample_rule(&self, node: NodeId, port: &str) -> Upsample {
        self.g
            .node(node)
            .and_then(|d| self.engine().registry().spec(&d.type_id))
            .and_then(|s| s.output(port))
            .map_or(Upsample::Smooth, |o| o.upsample)
    }

    fn snapshot(&self) -> BackendSnapshot {
        let mut o = self.opts.clone();
        if o.largest_job.is_none() {
            o.largest_job = Some(JobSize::new(
                self.tile_px.min(self.region.w),
                self.tile_px.min(self.region.h),
            ));
        }
        Engine::snapshot(&o, self.region)
    }

    fn plan(&self, port: &PortRef, r: Region, snap: &BackendSnapshot) -> Result<Plan, EvalError> {
        self.engine().plan_with(self.g, port, r, self.opts, snap)
    }

    /// One attempt of the whole request.
    fn attempt(&self, attempt: u32, report: &mut EvalReport, stats: &mut TiledStats) -> Attempt {
        match self.attempt_inner(attempt, report, stats) {
            Ok(a) => a,
            Err(e) => Attempt::Done(Err(e)),
        }
    }

    /// Steps 1 to 5: plan every tile and find what is materialised.
    fn lay_out(
        &self,
        report: &mut EvalReport,
        stats: &mut TiledStats,
    ) -> Result<Layout, EvalError> {
        let px = self.region.px;
        let snap = self.snapshot();
        let grid = tile_grid(&self.region, self.tile_px);
        stats.tiles = grid.len();
        // 1. The target tiles.
        let mut units = self.plan_target_tiles(&grid, &snap)?;
        // 2. Classification on the target plans.
        let Classification {
            materialised,
            world_fields,
            order,
        } = self.classify(&units, px);
        let use_cache = !self.opts.bypass_cache;
        let materialised = if use_cache {
            materialised
        } else {
            BTreeSet::new()
        };
        let world = if use_cache {
            world_fields
        } else {
            BTreeMap::new()
        };
        if !use_cache {
            notice(
                report,
                "tiled request without the cache: nothing is materialised".to_string(),
            );
        }
        // 3. Materialised tiles, from the most downstream node up.
        let (mut materialised, mat_units) =
            self.plan_materialised_tiles(&mut units, &materialised, &world, &order, &snap)?;
        materialised.sort();
        for &x in &materialised {
            notice(
                report,
                format!(
                    "{} is stored as {} px tiles in this tiled request",
                    self.label(x),
                    self.tile_px
                ),
            );
        }
        stats.materialised = materialised.clone();
        stats.materialised_tiles = units.len() - grid.len();
        let materialised: BTreeSet<NodeId> = materialised.into_iter().collect();
        // 4. Substitutions and dependencies of every unit.
        self.link_substitutions(&mut units, &materialised, &world, &mat_units)?;
        record_backends(&units, stats);
        // 5. Order: depth first from the target tiles in row-major order.
        let seq = unit_order(&units, grid.len());
        stats.units = seq.len();
        Ok(Layout {
            units,
            grid,
            world,
            seq,
        })
    }

    fn attempt_inner(
        &self,
        attempt: u32,
        report: &mut EvalReport,
        stats: &mut TiledStats,
    ) -> Result<Attempt, EvalError> {
        let layout = self.lay_out(report, stats)?;
        let mut progress = TiledProgress::begin(self, &layout);
        let Layout {
            units,
            grid,
            world,
            seq,
        } = layout;
        let refs = reference_counts(&units);
        let hooked = progress.as_ref().map(|p| p.opts.clone());
        let opts = hooked.as_ref().unwrap_or(self.opts);
        // 6. World fields.
        let fields = self.evaluate_world_fields(&world, &units, opts, report, stats)?;
        if let Some(p) = &mut progress {
            p.phase_done();
        }
        // 7. Windows.
        let mut out = WindowOutputs {
            cache: Bank::new(self.topts.spill.clone()),
            results: vec![None; grid.len()],
            result_charges: Vec::new(),
            done: 0,
        };
        let mut pos = 0usize;
        stats.windows = 0;
        while pos < seq.len() {
            if self.cancel.is_cancelled() {
                return Err(EvalError::Cancelled);
            }
            let win = next_window(&seq, &mut pos, &units, self.window);
            stats.windows += 1;
            stats.max_window = stats.max_window.max(win.len());
            let Some(outs) =
                self.run_window(&units, &win, &out.cache, &fields, opts, report, stats)?
            else {
                // A GPU failure in this window: drop what earlier windows of this attempt
                // stored for the failed kernels (GP1c fix; E1d drops only the failing
                // batch's entries, so GPU tiles of earlier windows stayed in the cache).
                let done_units = &seq[..pos - win.len()];
                discard_failed_gpu(
                    self.engine(),
                    done_units.iter().flat_map(|u| units[*u].plans.iter()),
                    report,
                );
                return Ok(Attempt::Replan);
            };
            if let Some(p) = &mut progress {
                p.phase_done();
            }
            self.store_window_outputs(&units, &win, outs, &refs, &mut out, attempt)?;
            for u in &win {
                for d in &units[*u].deps {
                    out.cache.release(*d);
                }
            }
            stats.peak_tile_cache = stats.peak_tile_cache.max(out.cache.peak());
        }
        let WindowOutputs {
            cache: _tile_cache,
            results,
            result_charges,
            ..
        } = out;
        drop(result_charges);
        let mut tiles = Vec::with_capacity(grid.len());
        for (t, r) in grid.iter().zip(results) {
            if self.topts.hand_over {
                break;
            }
            match r {
                Some(d) => tiles.push((*t, d)),
                None => return Err(EvalError::Cancelled),
            }
        }
        Ok(Attempt::Done(Ok(TiledResult {
            region: self.region,
            port: self.target.port.clone(),
            tiles,
        })))
    }

    /// Step 1: one unit with the target plan for each tile of the grid.
    fn plan_target_tiles(
        &self,
        grid: &[TileSpec],
        snap: &BackendSnapshot,
    ) -> Result<Vec<UnitPlan>, EvalError> {
        let mut units: Vec<UnitPlan> = Vec::with_capacity(grid.len());
        for t in grid {
            if self.cancel.is_cancelled() {
                return Err(EvalError::Cancelled);
            }
            let mut ports = vec![self.target.port.clone()];
            if self.topts.hand_over {
                ports.extend(self.topts.more_ports.iter().cloned());
            }
            units.push(self.unit(self.target.node, *t, ports, true, snap)?);
        }
        Ok(units)
    }

    /// Step 3: for each materialisation candidate, from the most downstream node up, add one
    /// unit for each of its tiles that a substituted step reads. A candidate whose read ports
    /// cannot be tiled is skipped. Returns the materialised nodes and the unit of each
    /// materialised tile by (node, tx, ty).
    fn plan_materialised_tiles(
        &self,
        units: &mut Vec<UnitPlan>,
        candidates: &BTreeSet<NodeId>,
        world: &BTreeMap<NodeId, BTreeSet<String>>,
        order: &[NodeId],
        snap: &BackendSnapshot,
    ) -> Result<(Vec<NodeId>, MaterialisedUnits), EvalError> {
        let px = self.region.px;
        let mut materialised = Vec::new();
        let mut stored: BTreeSet<NodeId> = world.keys().copied().collect();
        let mut mat_units = MaterialisedUnits::new();
        for &x in order.iter().rev().filter(|n| candidates.contains(n)) {
            let (needs, ports) = substituted_reads(units, x, px, &stored);
            let Some(bbox) = bounding_region(&needs) else {
                continue;
            };
            if ports.is_empty() || !self.ports_tileable(x, &ports) {
                continue;
            }
            materialised.push(x);
            stored.insert(x);
            let ports: Vec<String> = ports.into_iter().collect();
            for t in tile_grid(&bbox, self.tile_px) {
                if !needs.iter().any(|n| n.intersect(&t.region).is_some()) {
                    continue;
                }
                if self.cancel.is_cancelled() {
                    return Err(EvalError::Cancelled);
                }
                mat_units.insert((x, t.tx, t.ty), units.len());
                units.push(self.unit(x, t, ports.clone(), false, snap)?);
            }
        }
        Ok((materialised, mat_units))
    }

    /// Step 4: the substituted steps of every unit (once per cache key) and the materialised
    /// tiles each unit reads.
    fn link_substitutions(
        &self,
        units: &mut [UnitPlan],
        materialised: &BTreeSet<NodeId>,
        world: &BTreeMap<NodeId, BTreeSet<String>>,
        mat_units: &MaterialisedUnits,
    ) -> Result<(), EvalError> {
        let px = self.region.px;
        for u in units.iter_mut() {
            let mut seen: HashSet<CacheKey> = HashSet::new();
            let mut deps: BTreeSet<usize> = BTreeSet::new();
            let mut subs = Vec::new();
            // The plans of a unit differ only in the port, so one has all steps.
            for (p, sc) in u.plans.iter().zip(&u.scans) {
                let stored = |n| world.contains_key(&n) || materialised.contains(&n);
                let read = sc.reached(p, px, stored);
                for (i, st) in p.steps.iter().enumerate() {
                    if !read[i] || !stored(st.node) || !sc.subst(p, i, px) {
                        continue;
                    }
                    let is_world = world.contains_key(&st.node);
                    if !seen.insert(st.key) {
                        continue;
                    }
                    if !is_world {
                        for t in tile_grid(&st.region, self.tile_px) {
                            let d = mat_units.get(&(st.node, t.tx, t.ty)).ok_or_else(|| {
                                EvalError::Node {
                                    node: st.node,
                                    error: NodeError::Contract(format!(
                                        "tile ({}, {}) of a materialised node is missing",
                                        t.tx, t.ty
                                    )),
                                }
                            })?;
                            deps.insert(*d);
                        }
                    }
                    subs.push(Sub {
                        ports: sc.ports_of(p, i),
                        key: st.key,
                        node: st.node,
                        region: st.region,
                        world: is_world,
                    });
                }
            }
            u.subs = subs;
            u.deps = deps.into_iter().collect();
        }
        Ok(())
    }

    /// The resolution of the world fields.
    fn world_res(&self) -> u32 {
        (res_of(&self.opts.world, &self.region).round().max(1.0) as u32).min(WORLD_FIELD_MAX_RES)
    }

    /// How the world fields are evaluated.
    fn world_opts(&self) -> TiledOpts {
        TiledOpts {
            on_tile: None,
            force: false,
            hand_over: false,
            more_ports: Vec::new(),
            read_again: false,
            ..self.topts.clone()
        }
    }

    /// The requests of the world fields: each world-field node's ports on the world grid, grown
    /// to every region its substituted steps read (a footprint at the world edge reaches past
    /// the world, and the direct request evaluates the node there too).
    fn world_requests(
        &self,
        world: &BTreeMap<NodeId, BTreeSet<String>>,
        units: &[UnitPlan],
    ) -> Vec<(PortRef, Region)> {
        let wr = self.opts.world.grid_region(self.world_res());
        let mut out = Vec::new();
        for (n, ports) in world {
            let reach = units
                .iter()
                .flat_map(|u| &u.subs)
                .filter(|s| s.world && s.node == *n)
                .fold(wr, |acc, s| acc.union(&cover_on(&wr, &s.region)));
            out.extend(ports.iter().map(|p| (PortRef::new(*n, p), reach)));
        }
        out
    }

    /// Step 6: evaluate the world fields. Returns them by (node, port).
    fn evaluate_world_fields(
        &self,
        world: &BTreeMap<NodeId, BTreeSet<String>>,
        units: &[UnitPlan],
        opts: &EvalOpts,
        report: &mut EvalReport,
        stats: &mut TiledStats,
    ) -> Result<BTreeMap<(NodeId, String), Data>, EvalError> {
        let mut fields: BTreeMap<(NodeId, String), Data> = BTreeMap::new();
        if world.is_empty() {
            return Ok(fields);
        }
        let sub_opts = self.world_opts();
        let res = self.world_res();
        for n in world.keys() {
            notice(
                report,
                format!(
                    "{} is read from a world field at {res} px: a footprint on it spans more \
                     than {MAX_FOOTPRINT_ROWS} tile rows",
                    self.label(*n)
                ),
            );
        }
        for (port, reach) in self.world_requests(world, units) {
            let o = evaluate(
                self.exec,
                self.g,
                &port,
                reach,
                opts,
                &sub_opts,
                self.cancel,
            );
            report.replans += o.report.replans;
            merge_report(report, o.report);
            fields.insert((port.node, port.port), o.result?);
        }
        stats.world_fields = world.keys().copied().collect();
        Ok(fields)
    }

    /// Store the outputs of one window: a target tile goes to the results (and the `on_tile`
    /// callback), a materialised tile to the tile cache with its count of readers.
    fn store_window_outputs(
        &self,
        units: &[UnitPlan],
        win: &[usize],
        outs: WindowData,
        refs: &[u32],
        out: &mut WindowOutputs,
        attempt: u32,
    ) -> Result<(), EvalError> {
        for (u, data) in win.iter().zip(outs) {
            let unit = &units[*u];
            if unit.target {
                self.store_target_tile(unit, data, out, attempt)?;
            } else {
                let keys = unit.plans.iter().map(|p| p.steps[p.target].key).collect();
                let tile = NewTile {
                    unit: *u,
                    outputs: unit.ports.iter().cloned().zip(data).collect(),
                    keys,
                    readers: refs[*u],
                };
                out.cache.insert(self.engine(), tile, self.half);
            }
        }
        Ok(())
    }

    /// Keep the finished tile of a target unit and report each of its ports to the `on_tile`
    /// callback.
    fn store_target_tile(
        &self,
        unit: &UnitPlan,
        data: Vec<Data>,
        out: &mut WindowOutputs,
        attempt: u32,
    ) -> Result<(), EvalError> {
        out.done += 1;
        for (port, d) in unit.ports.iter().zip(data) {
            let Some(stored) = StoredData::new(&d, self.half) else {
                return Err(EvalError::Node {
                    node: unit.node,
                    error: NodeError::Contract("tiled output is not a field".into()),
                });
            };
            if !self.topts.hand_over {
                out.result_charges
                    .push(Charge::new(self.engine(), stored.bytes()));
            }
            if let Some(cb) = &self.topts.on_tile {
                cb(&TileReady {
                    tile: unit.tile,
                    port: port.clone(),
                    data: stored.data(),
                    done: out.done,
                    total: out.results.len(),
                    attempt,
                });
            }
            if !self.topts.hand_over {
                out.results[unit.tile.index] = Some(stored);
            }
        }
        if self.topts.hand_over && !self.topts.read_again {
            let keys = unit.plans.iter().map(|p| p.steps[p.target].key);
            keys.for_each(|k| self.engine().cache().remove_unpinned(&k));
        }
        Ok(())
    }

    /// Materialised nodes, world-field nodes with their ports, and all nodes of the target
    /// plans in dependency order.
    fn classify(&self, units: &[UnitPlan], px: f64) -> Classification {
        let mut halo_like: BTreeSet<NodeId> = BTreeSet::new();
        let mut consumers_of: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
        let mut world: BTreeMap<NodeId, BTreeSet<String>> = BTreeMap::new();
        let mut read: BTreeMap<NodeId, BTreeSet<String>> = BTreeMap::new();
        let mut edges: BTreeSet<(NodeId, NodeId)> = BTreeSet::new();
        let mut nodes: BTreeSet<NodeId> = BTreeSet::new();
        for u in units {
            for (p, sc) in u.plans.iter().zip(&u.scans) {
                for (i, st) in p.steps.iter().enumerate() {
                    nodes.insert(st.node);
                    for d in st.deps() {
                        let dn = p.steps[d].node;
                        if dn != st.node {
                            edges.insert((dn, st.node));
                        }
                    }
                    if sc.subst(p, i, px) {
                        for c in &sc.consumers[i] {
                            ports_read(p, *c, i, read.entry(st.node).or_default());
                            let cs = &p.steps[*c];
                            if cs.node == st.node {
                                continue;
                            }
                            consumers_of.entry(st.node).or_default().insert(cs.node);
                            if matches!(
                                self.locality(p, *c),
                                Some(Locality::Halo | Locality::Pull | Locality::Global { .. })
                            ) {
                                halo_like.insert(st.node);
                            }
                        }
                    }
                    // Wide Pull footprints.
                    if st.kind == StepKind::Eval
                        && st.region.px == px
                        && sc.live[i]
                        && !sc.ready[i]
                        && !sc.ctx.contains(&i)
                        && self.locality(p, i) == Some(Locality::Pull)
                    {
                        for b in &st.inputs {
                            if footprint_rows(&b.region, self.tile_px) <= MAX_FOOTPRINT_ROWS {
                                continue;
                            }
                            for s in &b.sources {
                                if sc.subst(p, s.step, px) {
                                    world
                                        .entry(p.steps[s.step].node)
                                        .or_default()
                                        .insert(s.port.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        // A world field stands in for the whole node, so it needs the ports of all readers, not
        // only the one with the wide footprint.
        for (n, ports) in &mut world {
            ports.extend(read.remove(n).unwrap_or_default());
        }
        let world: BTreeMap<NodeId, BTreeSet<String>> = world
            .into_iter()
            .filter(|(n, ports)| self.ports_tileable(*n, ports))
            .collect();
        let mat = consumers_of
            .iter()
            .filter(|(n, c)| halo_like.contains(n) || c.len() > 1)
            .map(|(n, _)| *n)
            .filter(|n| *n != self.target.node && !world.contains_key(n))
            .collect();
        Classification {
            materialised: mat,
            world_fields: world,
            order: topo_order(&nodes, &edges),
        }
    }

    /// Run one window: the outputs of each unit, one per port. `None` = a GPU attempt failed
    /// (plan again).
    #[allow(clippy::too_many_arguments)]
    fn run_window(
        &self,
        units: &[UnitPlan],
        win: &[usize],
        cache: &Bank,
        fields: &BTreeMap<(NodeId, String), Data>,
        opts: &EvalOpts,
        report: &mut EvalReport,
        stats: &mut TiledStats,
    ) -> Result<Option<WindowData>, EvalError> {
        let ecache = self.engine().cache().clone();
        // Inject the substituted steps.
        let mut injected: Vec<CacheKey> = Vec::new();
        let mut seen: HashSet<CacheKey> = HashSet::new();
        let unpin_all = |keys: &[CacheKey]| {
            for k in keys {
                ecache.unpin(k);
                ecache.remove(k);
            }
        };
        for u in win {
            for s in &units[*u].subs {
                if !seen.insert(s.key) {
                    continue;
                }
                // Another unit of the window can read other ports of the same step.
                let same = win.iter().flat_map(|v| &units[*v].subs);
                let same = same.filter(|o| o.key == s.key);
                let ports = same.flat_map(|o| o.ports.iter().cloned()).collect();
                let outputs = match self.sub_outputs(units, &units[*u], s, &ports, cache, fields) {
                    Ok(o) => o,
                    Err(error) => {
                        unpin_all(&injected);
                        return Err(EvalError::Node {
                            node: s.node,
                            error,
                        });
                    }
                };
                let bytes = outputs.values().map(Data::bytes).sum();
                if !ecache.insert_pinned(s.key, CacheValue::Outputs(Arc::new(outputs))) {
                    unpin_all(&injected);
                    return Err(EvalError::Node {
                        node: s.node,
                        error: NodeError::OutOfBudget { bytes },
                    });
                }
                injected.push(s.key);
            }
        }
        let plans: Vec<Plan> = win
            .iter()
            .flat_map(|u| units[*u].plans.iter().cloned())
            .collect();
        let out = self.exec.execute_batch(&plans, opts, self.cancel);
        unpin_all(&injected);
        let replan = out.report.replans > 0;
        merge_report(report, out.report);
        report.gpu_notices.dedup();
        for s in &out.exec.spans {
            stats.threads.insert(s.thread.clone());
        }
        stats.peak_reserved = stats.peak_reserved.max(out.exec.peak_reserved);
        if replan {
            return Ok(None);
        }
        let mut results = out.results.into_iter();
        let mut v = Vec::with_capacity(win.len());
        for u in win {
            let mut d = Vec::with_capacity(units[*u].plans.len());
            for _ in &units[*u].plans {
                match results.next() {
                    Some(Ok(x)) => d.push(x),
                    Some(Err(e)) => return Err(e),
                    None => return Err(EvalError::Cancelled),
                }
            }
            v.push(d);
        }
        Ok(Some(v))
    }

    /// The outputs of a substituted step: assembled from the tile cache or sampled from a
    /// world field.
    fn sub_outputs(
        &self,
        units: &[UnitPlan],
        unit: &UnitPlan,
        s: &Sub,
        ports: &BTreeSet<String>,
        cache: &Bank,
        fields: &BTreeMap<(NodeId, String), Data>,
    ) -> Result<Outputs, NodeError> {
        let mut out = Outputs::new();
        if s.world {
            for ((n, port), d) in fields.range((s.node, String::new())..) {
                if *n != s.node {
                    break;
                }
                let rule = self.upsample_rule(*n, port);
                out.insert(port.clone(), adapt_data(d, s.region, rule, None)?);
            }
            return Ok(out);
        }
        let tiles = (unit.deps.iter().copied())
            .filter(|d| units[*d].node == s.node)
            .filter(|d| units[*d].tile.region.intersect(&s.region).is_some());
        if let Some(out) = cache.assemble(tiles, Some(ports), s.region)? {
            return Ok(out);
        }
        Err(NodeError::Contract(format!(
            "no stored tiles of {} for {:?}",
            self.label(s.node),
            s.region
        )))
    }
}

/// The progress of one attempt of a tiled request: a node is finished with its last tile. The
/// evaluation is a list of phases that run one after the other: the world fields, then each
/// window.
struct TiledProgress {
    /// The request's options with the hook for its phases.
    opts: EvalOpts,
    progress: Arc<NodeProgress>,
    /// The nodes of the steps that each phase runs; the first one is the running phase.
    phases: VecDeque<Vec<NodeId>>,
}

impl TiledProgress {
    /// `None` when nobody listens.
    fn begin(req: &Request<'_>, layout: &Layout) -> Option<Self> {
        let hook = req.opts.progress.as_ref()?;
        let mut phases = VecDeque::new();
        let (hook, progress) = hook.begin_tiled(|| {
            phases = req.phases(layout, &mut Planned::default()).into();
            phases.iter().flatten().copied().collect()
        })?;
        if let Some(p) = phases.front() {
            progress.phase_start(p);
        }
        Some(Self {
            opts: EvalOpts {
                progress: Some(hook),
                ..req.opts.clone()
            },
            progress,
            phases,
        })
    }

    /// The running phase ended, the next one starts.
    fn phase_done(&mut self) {
        if let Some(p) = self.phases.pop_front() {
            self.progress.phase_done(&p);
        }
        if let Some(p) = self.phases.front() {
            self.progress.phase_start(p);
        }
    }
}

/// What the phases before a step leave behind, while the phases are listed.
#[derive(Default)]
struct Planned {
    /// The results that are in the cache by then.
    stored: HashSet<CacheKey>,
    /// The world fields that are ready by then.
    world: Vec<(PortRef, Region)>,
}

impl Request<'_> {
    /// The nodes of the steps that each phase of `layout` runs: the world fields, then each
    /// window. A step that has its result in the cache is not in the list, nor what only it
    /// needs.
    fn phases(&self, layout: &Layout, planned: &mut Planned) -> Vec<Vec<NodeId>> {
        let mut world = Vec::new();
        for (port, reach) in self.world_requests(&layout.world, &layout.units) {
            world.extend(self.world_work(port, reach, planned));
        }
        let mut phases = vec![world];
        let mut pos = 0;
        while pos < layout.seq.len() {
            let win = next_window(&layout.seq, &mut pos, &layout.units, self.window);
            let units = || win.iter().map(|u| &layout.units[*u]);
            let subs = units().flat_map(|u| &u.subs).map(|s| s.key).collect();
            phases.push(self.step_work(units().flat_map(|u| &u.plans), &subs, planned));
        }
        phases
    }

    /// The nodes of the steps that the world field of `port` on `reach` runs. It is a request of
    /// its own, planned here as [`evaluate`] plans it. A plan that fails is empty: the
    /// evaluation reports the error.
    fn world_work(&self, port: PortRef, reach: Region, planned: &mut Planned) -> Vec<NodeId> {
        let (cancelled, field) = (self.cancel.is_cancelled(), (port, reach));
        if cancelled || planned.world.contains(&field) {
            return Vec::new();
        }
        let port = &field.0;
        let sub_opts = self.world_opts();
        let work = if needs_tiled(&reach) && target_tileable(self.engine(), self.g, port) {
            let (exec, g) = (self.exec, self.g);
            let req = Request::new(exec, g, port, reach, self.opts, &sub_opts, self.cancel);
            req.lay_out(&mut EvalReport::default(), &mut TiledStats::default())
                .map(|l| req.phases(&l, planned).concat())
        } else {
            let snap = Engine::snapshot(self.opts, reach);
            let context = self.topts.context.as_deref();
            self.plan(port, reach, &snap)
                .map(|p| match context {
                    Some(c) => c.with_results(p),
                    None => p,
                })
                .map(|p| self.step_work([&p], &HashSet::new(), planned))
        };
        planned.world.push(field);
        work.unwrap_or_default()
    }

    /// The nodes of the steps that run when `plans` are one batch, in their order. `subs` are
    /// the steps whose outputs are put into the cache first.
    fn step_work<'p>(
        &self,
        plans: impl IntoIterator<Item = &'p Plan>,
        subs: &HashSet<CacheKey>,
        planned: &mut Planned,
    ) -> Vec<NodeId> {
        let cache = self.engine().cache();
        let mut nodes = Vec::new();
        let mut seen: HashSet<(CacheKey, NodeId)> = HashSet::new();
        for p in plans {
            let mut runs = vec![false; p.steps.len()];
            if let Some(r) = runs.get_mut(p.target) {
                *r = true;
            }
            for (i, st) in p.steps.iter().enumerate().rev() {
                if !runs[i] {
                    continue;
                }
                let stored = st.store && !self.opts.bypass_cache;
                let hit = stored
                    && (subs.contains(&st.key)
                        || planned.stored.contains(&st.key)
                        || cache.contains(&st.key));
                if hit || !seen.insert((st.key, st.node)) {
                    runs[i] = false;
                    continue;
                }
                if stored {
                    planned.stored.insert(st.key);
                }
                st.deps().iter().for_each(|d| runs[*d] = true);
            }
            let run = p.steps.iter().zip(runs).filter(|(_, r)| *r);
            nodes.extend(
                run.filter(|(st, _)| is_node_work(st))
                    .map(|(st, _)| st.node),
            );
        }
        nodes
    }
}

/// The result of [`Request::classify`].
struct Classification {
    /// Nodes whose tiles are materialised in the tile cache.
    materialised: BTreeSet<NodeId>,
    /// Nodes read from a world field, with the ports read.
    world_fields: BTreeMap<NodeId, BTreeSet<String>>,
    /// Every node of the target plans in dependency order.
    order: Vec<NodeId>,
}

/// The unit of each materialised tile by (node, tx, ty).
type MaterialisedUnits = BTreeMap<(NodeId, i64, i64), usize>;

/// The outputs of one window: for each unit, one value per port.
type WindowData = Vec<Vec<Data>>;

/// The outputs of the windows so far.
struct WindowOutputs {
    /// The materialised tiles still to be read.
    cache: Bank,
    /// The finished target tiles by tile index.
    results: Vec<Option<StoredData>>,
    /// The budget charges of the finished target tiles.
    result_charges: Vec<Charge>,
    /// The number of finished target tiles.
    done: usize,
}

/// The regions at which the units' plans read node `x` through a substituted step, and the
/// ports of `x` that other nodes read there. `stored` has the nodes after `x` whose results come
/// from tiles or world fields: what only they read is read by their own units.
fn substituted_reads(
    units: &[UnitPlan],
    x: NodeId,
    px: f64,
    stored: &BTreeSet<NodeId>,
) -> (Vec<Region>, BTreeSet<String>) {
    let mut needs: Vec<Region> = Vec::new();
    let mut ports: BTreeSet<String> = BTreeSet::new();
    for u in units {
        for (p, sc) in u.plans.iter().zip(&u.scans) {
            if !p.steps.iter().any(|s| s.node == x) {
                continue;
            }
            let read = sc.reached(p, px, |n| stored.contains(&n));
            for (i, st) in p.steps.iter().enumerate() {
                if st.node != x || !read[i] || !sc.subst(p, i, px) {
                    continue;
                }
                needs.push(st.region);
                ports.extend(sc.ports_of(p, i));
            }
        }
    }
    (needs, ports)
}

/// The number of units that read each unit.
fn reference_counts(units: &[UnitPlan]) -> Vec<u32> {
    let mut refs: Vec<u32> = vec![0; units.len()];
    for u in units {
        for d in &u.deps {
            refs[*d] += 1;
        }
    }
    refs
}

/// Record the backend of every tile-phase eval step in `stats.backends`.
fn record_backends(units: &[UnitPlan], stats: &mut TiledStats) {
    stats.backends.clear();
    for u in units {
        for p in &u.plans {
            let ctx = context_closure(p);
            for (i, s) in p.steps.iter().enumerate() {
                if s.kind == StepKind::Eval && !ctx.contains(&i) {
                    stats
                        .backends
                        .entry(s.node)
                        .or_default()
                        .insert(s.backend.tag);
                }
            }
        }
    }
}

/// The order in which the units run: depth first from the target tiles (the first `targets`
/// units) in row-major order.
fn unit_order(units: &[UnitPlan], targets: usize) -> Vec<usize> {
    let mut seq = Vec::with_capacity(units.len());
    let mut visited = vec![false; units.len()];
    for t in 0..targets {
        post_order(units, t, &mut visited, &mut seq);
    }
    seq
}

/// The next window from `seq[*pos..]`: at most `max` units, and no unit that reads another unit
/// of the same window. Advances `pos` past the window.
fn next_window(seq: &[usize], pos: &mut usize, units: &[UnitPlan], max: usize) -> Vec<usize> {
    let mut win: Vec<usize> = Vec::new();
    while *pos < seq.len() && win.len() < max {
        let u = seq[*pos];
        if units[u].deps.iter().any(|d| win.contains(d)) {
            break;
        }
        win.push(u);
        *pos += 1;
    }
    win
}

/// Post-order (dependencies first) from unit `u`.
fn post_order(units: &[UnitPlan], u: usize, visited: &mut [bool], seq: &mut Vec<usize>) {
    if visited[u] {
        return;
    }
    visited[u] = true;
    for d in &units[u].deps {
        post_order(units, *d, visited, seq);
    }
    seq.push(u);
}

/// Nodes in dependency order (Kahn; ties by node id).
fn topo_order(nodes: &BTreeSet<NodeId>, edges: &BTreeSet<(NodeId, NodeId)>) -> Vec<NodeId> {
    let mut indeg: BTreeMap<NodeId, usize> = nodes.iter().map(|n| (*n, 0)).collect();
    for (_, b) in edges {
        *indeg.entry(*b).or_default() += 1;
    }
    let mut ready: BTreeSet<NodeId> = indeg
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(n, _)| *n)
        .collect();
    let mut out = Vec::with_capacity(indeg.len());
    while let Some(n) = ready.pop_first() {
        out.push(n);
        for (_, b) in edges.range((n, NodeId(0))..=(n, NodeId(u64::MAX))) {
            if let Some(d) = indeg.get_mut(b) {
                *d -= 1;
                if *d == 0 {
                    ready.insert(*b);
                }
            }
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ctx::{EvalCtx, PrepareCtx};
    use crate::eval::backend::MockExecutor;
    use crate::eval::budget::Budget;
    use crate::eval::global::SIM_RES_PARAM;
    use crate::eval::progress::ProgressHook;
    use crate::eval::request::NodeStatus;
    use crate::gpu::cost::StaticCost;
    use crate::gpu::registry::GpuRegistry;
    use crate::gpu::types::{
        ComputePolicy, GpuBind, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuJob, GpuKernel,
        GpuKernelSpec, GpuOutput, GpuSetup, GpuStatus, GpuTol, SelfTest, TolScale,
    };
    use crate::graph::{Edge, GraphDoc, NodeDoc};
    use crate::node::{GlobalState, InputPlan, InputRequest, Node, SimState, halo_px};
    use crate::params::{ParamKind, ParamSpec, ParamValue, Params};
    use crate::registry::Registry;
    use crate::spec::{InputSpec, NodeSpec, OutputSpec};
    use crate::world::WorldInfo;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    // -----------------------------------------------------------------------------------------
    // Stub nodes (tile-invariant by construction)
    // -----------------------------------------------------------------------------------------

    static THREADS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

    fn note_thread() {
        let name = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
        THREADS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(name);
    }

    static P_V: &[ParamSpec] = &[ParamSpec::float("v", "Value", -1e6, 1e6, 0.0)];
    static KONST: NodeSpec = NodeSpec {
        params: P_V,
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.konst", "Const", "t")
    };
    /// Pointwise source: v + 0.25 x + 0.125 y + a small wave (world pixel indices).
    struct Konst;
    impl Node for Konst {
        fn spec(&self) -> &'static NodeSpec {
            &KONST
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let v = ctx.p().float32("v")?;
            let [ox, oy] = ctx.world_px();
            let f = Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
                let (gx, gy) = (ox + x as i64, oy + y as i64);
                v + 0.25 * gx as f32 + 0.125 * gy as f32 + ((gx * 7 + gy * 3) % 11) as f32
            });
            ctx.set("height", f);
            Ok(())
        }
    }

    static P_K: &[ParamSpec] = &[ParamSpec::float("k", "Add", -1e6, 1e6, 1.0)];
    static ADD: NodeSpec = NodeSpec {
        params: P_K,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.add", "Add", "t")
    };
    /// Pointwise: a * 1.0001 + k. Records the thread it runs on.
    struct Add;
    impl Node for Add {
        fn spec(&self) -> &'static NodeSpec {
            &ADD
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            note_thread();
            let k = ctx.p().float32("k")?;
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let mut o = a.crop(&ctx.region())?;
            for v in o.data_mut() {
                *v = *v * 1.0001 + k;
            }
            ctx.set("height", o);
            Ok(())
        }
    }

    static P_BLUR: &[ParamSpec] = &[ParamSpec::float("r", "Radius m", 0.0, 1e6, 8.0)];
    static BLUR: NodeSpec = NodeSpec {
        params: P_BLUR,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        locality: Locality::Halo,
        ..NodeSpec::new("t.blur", "Blur", "t")
    };
    /// Halo: separable box mean of radius ceil(r/px); input aligned to 8.
    struct Blur;
    impl Node for Blur {
        fn spec(&self) -> &'static NodeSpec {
            &BLUR
        }
        fn halo_m(&self, p: &Params, _px: f64, _input: &str) -> f64 {
            p.float("r").unwrap_or(0.0)
        }
        fn align_px(&self, _p: &Params) -> u32 {
            8
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            note_thread();
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            if !a.region.is_aligned(8) {
                return Err(NodeError::Contract("input not aligned".into()));
            }
            let r = ctx.region();
            let rad = halo_px(ctx.p().float("r")?, r.px) as i64;
            let [ax, ay] = a
                .region
                .offset_of(&r)
                .ok_or(NodeError::Contract("no cover".into()))?;
            let n = (2 * rad + 1) as f32;
            // Horizontal pass on the rows the output needs (exact integer-free order).
            let rows = r.h as i64 + 2 * rad;
            let mut hpass = vec![0f32; (rows * r.w as i64) as usize];
            for yy in 0..rows {
                let sy = ay as i64 - rad + yy;
                for x in 0..r.w as i64 {
                    let mut s = 0f32;
                    for dx in -rad..=rad {
                        s += a.get_clamped(ax as i64 + x + dx, sy, 0);
                    }
                    hpass[(yy * r.w as i64 + x) as usize] = s / n;
                }
            }
            let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
                let mut s = 0f32;
                for dy in 0..=2 * rad {
                    s += hpass[((y as i64 + dy) * r.w as i64 + x as i64) as usize];
                }
                s / n
            });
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
    static P_SIM: &[ParamSpec] = &[
        ParamSpec::float("gain", "Gain", 0.0, 10.0, 1.0),
        ParamSpec::new(
            SIM_RES_PARAM,
            "Simulation resolution",
            ParamKind::Int {
                min: 0,
                max: 65536,
                default: 0,
            },
        ),
    ];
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
    /// Global: prepare = mean of the input; tile phase = a + mean * gain + 1e-3 * parent.
    struct Sim;
    impl Node for Sim {
        fn spec(&self) -> &'static NodeSpec {
            &SIM
        }
        fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let m = a.data().iter().map(|v| *v as f64).sum::<f64>() / a.data().len() as f64;
            Ok(GlobalState::new(Mean(m)))
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let m = ctx
                .global::<Mean>()
                .ok_or(NodeError::Contract("no state".into()))?
                .0;
            let r = ctx.region();
            let parent = ctx.parent("height").map(|p| {
                let mut q = Field::new(FieldKind::Height, r);
                let _ = q.paste(p);
                q
            });
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let mut o = a.crop(&r)?;
            let g = ctx.p().float("gain")?;
            for (i, v) in o.data_mut().iter_mut().enumerate() {
                let d = parent.as_ref().map_or(0.0, |p| p.data()[i] * 1e-3);
                *v += (m * g) as f32 + d;
            }
            ctx.set("height", o);
            Ok(())
        }
    }

    static TWO: NodeSpec = NodeSpec {
        outputs: &[
            OutputSpec::new("height", "Height", PortKind::Height),
            OutputSpec::new("other", "Other", PortKind::Height),
        ],
        locality: Locality::Halo,
        ..NodeSpec::new("t.two", "Two outputs", "t")
    };
    /// Source with two outputs. Not pointwise, so it is stored and not fused with its readers.
    struct Two;
    impl Node for Two {
        fn spec(&self) -> &'static NodeSpec {
            &TWO
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let [ox, oy] = ctx.world_px();
            let of = |k: i64| {
                Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
                    ((ox + i64::from(x)) * k + (oy + i64::from(y)) * 3).rem_euclid(97) as f32
                })
            };
            let (height, other) = (of(5), of(11));
            ctx.set("height", height);
            ctx.set("other", other);
            Ok(())
        }
    }

    static SUM: NodeSpec = NodeSpec {
        inputs: &[
            InputSpec::new("a", "A", PortKind::Height),
            InputSpec::new("b", "B", PortKind::Height),
        ],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.sum", "Sum", "t")
    };
    /// Pointwise: a + b.
    struct Sum;
    impl Node for Sum {
        fn spec(&self) -> &'static NodeSpec {
            &SUM
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let get = |id: &str| {
                ctx.field(id)
                    .ok_or(NodeError::MissingInput(id.into()))?
                    .crop(&ctx.region())
            };
            let (mut a, b) = (get("a")?, get("b")?);
            for (v, w) in a.data_mut().iter_mut().zip(b.data()) {
                *v += w;
            }
            ctx.set("height", a);
            Ok(())
        }
    }

    static P_DROP: &[ParamSpec] = &[ParamSpec::new(
        "dy",
        "Rows north",
        ParamKind::Int {
            min: 0,
            max: 100_000,
            default: 1500,
        },
    )];
    static DROP: NodeSpec = NodeSpec {
        params: P_DROP,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        locality: Locality::Pull,
        ..NodeSpec::new("t.drop", "Drop", "t")
    };
    /// Pull: out(x, y) = a(x, y) - a(x, y + dy); declares the band from y to y + h + dy.
    struct Drop_;
    impl Node for Drop_ {
        fn spec(&self) -> &'static NodeSpec {
            &DROP
        }
        fn input_regions(&self, p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
            let dy = p.int("dy").unwrap_or(0).max(0) as u32;
            let [x, y] = out.world_px();
            InputPlan::Explicit(vec![InputRequest {
                input: "a",
                region: Region::on_grid(out.px, x, y, out.w, out.h + dy),
                lod: 0,
            }])
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let dy = ctx.p().int("dy")?.max(0) as u32;
            let r = ctx.region();
            let [x, y] = r.world_px();
            let src = ctx.fetch("a", Region::on_grid(r.px, x, y, r.w, r.h + dy))?;
            let f = Field::from_fn(FieldKind::Height, r, |i, j, _| {
                src.get(i, j, 0).unwrap_or(0.0) - src.get(i, j + dy, 0).unwrap_or(0.0)
            });
            ctx.set("height", f);
            Ok(())
        }
    }

    static CSRC: NodeSpec = NodeSpec {
        params: P_V,
        outputs: &[OutputSpec::new("color", "Colour", PortKind::Color)],
        ..NodeSpec::new("t.csrc", "Colour source", "t")
    };
    fn csrc_value(gx: i64, gy: i64, c: u8) -> f32 {
        (((gx * 3 + gy * 5 + c as i64 * 7) % 101) as f32) / 101.0
    }
    /// Pointwise colour source.
    struct CSrc;
    impl Node for CSrc {
        fn spec(&self) -> &'static NodeSpec {
            &CSRC
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let [ox, oy] = ctx.world_px();
            let f = Field::from_fn(FieldKind::Color, ctx.region(), |x, y, c| {
                csrc_value(ox + x as i64, oy + y as i64, c)
            });
            ctx.set("color", f);
            Ok(())
        }
    }

    static CSCALE: NodeSpec = NodeSpec {
        params: P_K,
        inputs: &[InputSpec::new("a", "A", PortKind::Color)],
        outputs: &[OutputSpec::new("color", "Colour", PortKind::Color)],
        ..NodeSpec::new("t.cscale", "Colour scale", "t")
    };
    /// Pointwise colour: a * 0.5 + 0.25.
    struct CScale;
    impl Node for CScale {
        fn spec(&self) -> &'static NodeSpec {
            &CSCALE
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let mut o = a.crop(&ctx.region())?;
            for v in o.data_mut() {
                *v = *v * 0.5 + 0.25;
            }
            ctx.set("color", o);
            Ok(())
        }
    }

    static CMIX: NodeSpec = NodeSpec {
        inputs: &[
            InputSpec::new("a", "A", PortKind::Color),
            InputSpec::new("b", "B", PortKind::Color),
        ],
        outputs: &[OutputSpec::new("color", "Colour", PortKind::Color)],
        ..NodeSpec::new("t.cmix", "Colour mix", "t")
    };
    /// Pointwise colour: (a + b) / 2.
    struct CMix;
    impl Node for CMix {
        fn spec(&self) -> &'static NodeSpec {
            &CMIX
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let b = ctx.field("b").ok_or(NodeError::MissingInput("b".into()))?;
            let mut o = a.crop(&r)?;
            let b = b.crop(&r)?;
            for (o, b) in o.data_mut().iter_mut().zip(b.data()) {
                *o = (*o + b) * 0.5;
            }
            ctx.set("color", o);
            Ok(())
        }
    }

    // -----------------------------------------------------------------------------------------
    // GPU kernel for Konst and an executor that fails its n-th run
    // -----------------------------------------------------------------------------------------

    static KOUT: &[GpuOutput] = &[GpuOutput {
        id: "height",
        scale: TolScale::HeightRange,
        tol: GpuTol::SMOOTH,
    }];
    static KSPEC: GpuKernelSpec = GpuKernelSpec {
        outputs: KOUT,
        min_px: 16,
        ..GpuKernelSpec::new("t.konst", 1, 1)
    };
    /// Writes v + 1000 everywhere, so tests see where a value came from.
    struct KonstKernel;
    impl GpuKernel for KonstKernel {
        fn spec(&self) -> &'static GpuKernelSpec {
            &KSPEC
        }
        fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
            let v = ctx
                .p()
                .float32("v")
                .map_err(|e| GpuError::Validation(e.to_string()))?;
            let r = ctx.region();
            let p = gx.program("t.konst", &["// mock"], "main")?;
            let out = gx.alloc(r.w, r.h, 1)?;
            gx.dispatch_rows(p, &[GpuBind::read_write(out)], &[], [r.w, r.h])?;
            ctx.set("height", Field::filled(FieldKind::Height, r, v + 1000.0));
            Ok(())
        }
    }
    static KERNEL: KonstKernel = KonstKernel;

    struct FailAt {
        inner: MockExecutor,
        at: u64,
        runs: AtomicU64,
    }
    impl GpuExecutor for FailAt {
        fn caps(&self) -> &GpuCaps {
            self.inner.caps()
        }
        fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest {
            self.inner.selftest(type_id, kernel_version)
        }
        fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
            let n = self.runs.fetch_add(1, Ordering::SeqCst) + 1;
            if n == self.at {
                return Err(GpuError::OutOfMemory);
            }
            self.inner.run(reserve_bytes, job)
        }
        fn shrink(&self, bytes: u64) {
            self.inner.shrink(bytes)
        }
        fn status(&self) -> GpuStatus {
            self.inner.status()
        }
    }

    static FAIL: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.fail", "Fail", "t")
    };
    /// Fails on every tile that holds the world column 40.
    struct Fail;
    impl Node for Fail {
        fn spec(&self) -> &'static NodeSpec {
            &FAIL
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let x = ctx.world_px()[0];
            if (x..x + i64::from(ctx.region().w)).contains(&40) {
                return Err(NodeError::Failed("column 40".into()));
            }
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let o = a.crop(&ctx.region())?;
            ctx.set("height", o);
            Ok(())
        }
    }

    // -----------------------------------------------------------------------------------------
    // Rig
    // -----------------------------------------------------------------------------------------

    const GB: u64 = 1 << 30;

    fn exec(budget: u64) -> ParallelExecutor {
        let mut reg = Registry::new();
        reg.add(Konst);
        reg.add(Add);
        reg.add(Blur);
        reg.add(Sim);
        reg.add(Drop_);
        reg.add(Two);
        reg.add(Sum);
        reg.add(CSrc);
        reg.add(CScale);
        reg.add(CMix);
        reg.add(Fail);
        assert!(reg.problems().is_empty(), "{:?}", reg.problems());
        ParallelExecutor::new(Arc::new(Engine::new(Arc::new(reg), Budget::new(budget))))
    }

    fn node(ty: &str, params: &[(&str, ParamValue)]) -> NodeDoc {
        let mut n = NodeDoc::new(ty);
        for (k, v) in params {
            n.params.set(*k, v.clone());
        }
        n
    }

    fn wire(g: &mut GraphDoc, a: NodeId, ap: &str, b: NodeId, bp: &str) {
        g.connect(Edge {
            from: PortRef::new(a, ap),
            to: PortRef::new(b, bp),
            slot: 0,
        })
        .unwrap();
    }

    fn unary(
        g: &mut GraphDoc,
        ty: &str,
        from: NodeId,
        port: &str,
        p: &[(&str, ParamValue)],
    ) -> NodeId {
        let n = g.add_node(node(ty, p));
        wire(g, from, port, n, "a");
        n
    }

    fn snap(g: &GraphDoc) -> GraphSnapshot {
        GraphSnapshot::new(g.clone(), 1)
    }

    fn field(d: &Data) -> Arc<Field> {
        d.as_field().unwrap().clone()
    }

    fn opts(threads: u32) -> EvalOpts {
        EvalOpts {
            threads: Some(threads),
            ..EvalOpts::default()
        }
    }

    fn forced(tile_px: u32) -> TiledOpts {
        TiledOpts {
            tile_px,
            force: true,
            ..TiledOpts::default()
        }
    }

    /// Largest difference relative to the value range of `want`.
    fn rel_diff(got: &Field, want: &Field) -> f64 {
        assert_eq!(got.region, want.region);
        let (lo, hi) = want.min_max(0).unwrap();
        let range = ((hi - lo) as f64).max(1e-12);
        got.data()
            .iter()
            .zip(want.data())
            .map(|(a, b)| (*a as f64 - *b as f64).abs())
            .fold(0.0, f64::max)
            / range
    }

    /// Graphs: Pointwise chain, Halo, Global with one refine level. Target port "height".
    fn pointwise_chain() -> (GraphDoc, PortRef) {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("v", ParamValue::Float(3.0))]));
        let a = unary(
            &mut g,
            "t.add",
            c,
            "height",
            &[("k", ParamValue::Float(1.0))],
        );
        let b = unary(
            &mut g,
            "t.add",
            a,
            "height",
            &[("k", ParamValue::Float(-2.0))],
        );
        let t = unary(
            &mut g,
            "t.add",
            b,
            "height",
            &[("k", ParamValue::Float(0.5))],
        );
        (g, PortRef::new(t, "height"))
    }

    fn halo_graph() -> (GraphDoc, PortRef, NodeId) {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("v", ParamValue::Float(1.0))]));
        let a = unary(
            &mut g,
            "t.add",
            c,
            "height",
            &[("k", ParamValue::Float(1.0))],
        );
        let b = unary(
            &mut g,
            "t.blur",
            a,
            "height",
            &[("r", ParamValue::Float(8.0))],
        );
        let t = unary(
            &mut g,
            "t.add",
            b,
            "height",
            &[("k", ParamValue::Float(2.0))],
        );
        (g, PortRef::new(t, "height"), a)
    }

    fn global_graph() -> (GraphDoc, PortRef) {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("v", ParamValue::Float(1.0))]));
        let a = unary(
            &mut g,
            "t.add",
            c,
            "height",
            &[("k", ParamValue::Float(1.0))],
        );
        let s = unary(
            &mut g,
            "t.sim",
            a,
            "height",
            &[
                ("gain", ParamValue::Float(0.5)),
                (SIM_RES_PARAM, ParamValue::Int(256)),
            ],
        );
        (g, PortRef::new(s, "height"))
    }

    // -----------------------------------------------------------------------------------------
    // Geometry and storage
    // -----------------------------------------------------------------------------------------

    #[test]
    fn needs_tiled_above_4096_only() {
        assert!(!needs_tiled(&Region::on_grid(1.0, 0, 0, 4096, 4096)));
        assert!(needs_tiled(&Region::on_grid(1.0, 0, 0, 4097, 16)));
        assert!(needs_tiled(&Region::on_grid(1.0, 0, 0, 16, 8192)));
    }

    #[test]
    fn tile_grid_is_aligned_row_major_and_covers_the_region() {
        let r = Region::on_grid(2.0, -5, 7, 300, 130);
        let tiles = tile_grid(&r, 128);
        // x: -5..295 spans world tiles -1..=2; y: 7..137 spans 0..=1.
        assert_eq!(tiles.len(), 4 * 2);
        let mut covered = 0;
        for (i, t) in tiles.iter().enumerate() {
            assert_eq!(t.index, i);
            assert_eq!(t.col as usize, i % 4);
            assert_eq!(t.row as usize, i / 4);
            assert!(r.contains_region(&t.region));
            let [x, y] = t.region.world_px();
            assert_eq!(x.div_euclid(128), t.tx);
            assert_eq!(y.div_euclid(128), t.ty);
            covered += t.region.pixel_count();
            for o in &tiles[i + 1..] {
                assert!(t.region.intersect(&o.region).is_none());
            }
        }
        assert_eq!(covered, r.pixel_count());
        assert_eq!(tiles[0].region, Region::on_grid(2.0, -5, 7, 5, 121));
        assert!(tile_grid(&Region::on_grid(1.0, 0, 0, 0, 5), 8).is_empty());
        // Exactly aligned: whole tiles.
        let a = tile_grid(&Region::on_grid(1.0, 256, 0, 512, 256), 256);
        assert_eq!(a.len(), 2);
        assert!(a.iter().all(|t| t.region.w == 256 && t.region.h == 256));
    }

    #[test]
    fn footprint_rows_and_bounding_region() {
        assert_eq!(footprint_rows(&Region::on_grid(1.0, 0, 0, 10, 256), 256), 1);
        assert_eq!(footprint_rows(&Region::on_grid(1.0, 0, 255, 10, 2), 256), 2);
        assert_eq!(
            footprint_rows(&Region::on_grid(1.0, 0, -1, 10, 1200), 256),
            6
        );
        assert_eq!(footprint_rows(&Region::on_grid(1.0, 0, 0, 0, 0), 256), 0);
        let b = bounding_region(&[
            Region::on_grid(1.0, 0, 0, 4, 4),
            Region::on_grid(1.0, -2, 10, 1, 1),
        ])
        .unwrap();
        assert_eq!(b, Region::on_grid(1.0, -2, 0, 6, 11));
        assert!(bounding_region(&[]).is_none());
        assert!(
            bounding_region(&[
                Region::on_grid(1.0, 0, 0, 4, 4),
                Region::on_grid(2.0, 0, 0, 4, 4)
            ])
            .is_none()
        );
    }

    #[test]
    fn colour_is_stored_as_half_floats_and_read_as_f32() {
        assert_eq!(half_roundtrip(0.5), 0.5);
        assert_eq!(
            half_roundtrip(1.0 / 3.0),
            half::f16::from_f32(1.0 / 3.0).to_f32()
        );
        let r = Region::on_grid(1.0, 3, 4, 5, 6);
        let c = Arc::new(Field::from_fn(FieldKind::Color, r, |x, y, ch| {
            (x + y * 5) as f32 / 31.0 + ch as f32
        }));
        let s = StoredField::new(c.clone(), true);
        assert!(s.is_half());
        assert_eq!(s.region(), r);
        assert_eq!(s.bytes(), c.bytes() / 2);
        let back = s.field();
        assert_eq!(back.channels, 4);
        for (a, b) in back.data().iter().zip(c.data()) {
            assert_eq!(*a, half_roundtrip(*b));
        }
        // Heights stay f32; colour without `half` too.
        let h = Arc::new(Field::filled(FieldKind::Height, r, 1.0 / 3.0));
        assert!(!StoredField::new(h.clone(), true).is_half());
        assert!(StoredField::new(h.clone(), true).field().bits_eq(&h));
        assert!(!StoredField::new(c.clone(), false).is_half());
        // StoredData: fields, masks, no paths.
        let d = StoredData::new(&Data::Field(c.clone()), true).unwrap();
        assert_eq!(d.bytes(), c.bytes() / 2);
        assert_eq!(field(&d.data()).data()[1], half_roundtrip(c.data()[1]));
        let mut m = MaskSet::default();
        m.maps.insert("rock".into(), h.clone());
        let md = StoredData::new(&Data::from(m), true).unwrap();
        assert_eq!(md.bytes(), h.bytes());
        assert!(md.data().as_masks().unwrap().maps["rock"].bits_eq(&h));
        let paths = Data::from(crate::paths::PathSet::default());
        assert!(StoredData::new(&paths, true).is_none());
    }

    #[test]
    fn assemble_pastes_tiles_and_refuses_gaps() {
        let r = Region::on_grid(1.0, 0, 0, 10, 7);
        let whole = Field::from_fn(FieldKind::Height, r, |x, y, _| (x * 100 + y) as f32);
        let tiles: Vec<StoredData> = tile_grid(&r, 4)
            .iter()
            .map(|t| {
                StoredData::Field(StoredField::new(
                    Arc::new(whole.crop(&t.region).unwrap()),
                    true,
                ))
            })
            .collect();
        let a = assemble(tiles.iter(), r).unwrap();
        assert!(field(&a).bits_eq(&whole));
        // A sub-region crosses tiles.
        let sub = Region::on_grid(1.0, 2, 3, 5, 4);
        assert!(field(&assemble(tiles.iter(), sub).unwrap()).bits_eq(&whole.crop(&sub).unwrap()));
        // Missing a tile: error, not a hole.
        assert!(assemble(tiles.iter().skip(1), r).is_err());
        assert!(assemble(std::iter::empty(), r).is_err());
        // Mask sets per map.
        let masks: Vec<StoredData> = tile_grid(&r, 4)
            .iter()
            .map(|t| {
                let mut m = MaskSet::default();
                m.maps
                    .insert("a".into(), Arc::new(whole.crop(&t.region).unwrap()));
                StoredData::new(&Data::from(m), false).unwrap()
            })
            .collect();
        let am = assemble(masks.iter(), r).unwrap();
        assert!(am.as_masks().unwrap().maps["a"].bits_eq(&whole));
        // TiledResult helpers.
        let tr = TiledResult {
            region: r,
            port: "height".into(),
            tiles: tile_grid(&r, 4).into_iter().zip(tiles.clone()).collect(),
        };
        assert!(field(&tr.assemble().unwrap()).bits_eq(&whole));
        assert_eq!(tr.bytes(), whole.bytes());
        let t0 = tr.tile_data(0).unwrap();
        assert_eq!(field(&t0).region, tr.tiles[0].0.region);
        assert!(tr.tile_data(99).is_none());
    }

    #[test]
    fn options_and_ordering_helpers() {
        let o = TiledOpts::default();
        assert_eq!(o.tile_px, TILE_PX);
        assert!(!o.force && o.window.is_none() && o.on_tile.is_none());
        assert!(format!("{o:?}").contains("tile_px"));
        let nodes: BTreeSet<NodeId> = [NodeId(1), NodeId(2), NodeId(3), NodeId(4)].into();
        let edges: BTreeSet<(NodeId, NodeId)> = [
            (NodeId(3), NodeId(1)),
            (NodeId(1), NodeId(2)),
            (NodeId(4), NodeId(2)),
        ]
        .into();
        assert_eq!(
            topo_order(&nodes, &edges),
            vec![NodeId(3), NodeId(1), NodeId(4), NodeId(2)]
        );
    }

    // -----------------------------------------------------------------------------------------
    // Definition of done
    // -----------------------------------------------------------------------------------------

    fn direct(
        ex: &ParallelExecutor,
        g: &GraphDoc,
        t: &PortRef,
        r: Region,
        o: &EvalOpts,
    ) -> Arc<Field> {
        field(
            &ex.evaluate(&snap(g), t, r, o, &CancelToken::new())
                .result
                .unwrap(),
        )
    }

    fn tiled(
        ex: &ParallelExecutor,
        g: &GraphDoc,
        t: &PortRef,
        r: Region,
        o: &EvalOpts,
        to: &TiledOpts,
    ) -> (Arc<Field>, TiledOutcome) {
        let out = evaluate_tiled(ex, &snap(g), t, r, o, to, &CancelToken::new());
        let f = field(&out.result.as_ref().unwrap().assemble().unwrap());
        (f, out)
    }

    #[test]
    fn tiled_equals_direct_at_4096_on_three_stub_graphs() {
        let o = opts(4);
        let r = o.world.grid_region(4096);
        // Pointwise chain: bit-exact, nothing materialised (fused chain on each tile).
        let ex = exec(4 * GB);
        let (g, t) = pointwise_chain();
        let want = direct(&ex, &g, &t, r, &o);
        let (got, out) = tiled(&exec(4 * GB), &g, &t, r, &o, &forced(TILE_PX));
        assert_eq!(out.stats.tiles, 4);
        assert!(out.stats.materialised.is_empty());
        assert!(!out.stats.half_colour);
        assert!(got.bits_eq(&want), "pointwise chain");
        // Halo: within 1e-5 of the range; the blur's input is materialised.
        let (g, t, a) = halo_graph();
        let want = direct(&ex, &g, &t, r, &o);
        let (got, out) = tiled(&exec(4 * GB), &g, &t, r, &o, &forced(TILE_PX));
        assert_eq!(out.stats.materialised, vec![a]);
        assert!(out.stats.materialised_tiles >= 4);
        // The materialised node ran once per stored tile; the blur read assembled tiles.
        let runs = out
            .report
            .timings
            .iter()
            .filter(|s| s.node == a && !s.cached)
            .count();
        assert_eq!(runs, out.stats.materialised_tiles);
        let d = rel_diff(&got, &want);
        assert!(d <= 1e-5, "halo: {d}");
        // Global with one refine level (S = 256: levels 256, 1024, 4096).
        let (g, t) = global_graph();
        let plan = ex.engine().plan(&snap(&g), &t, r, &o).unwrap();
        let levels = plan
            .steps_of(t.node)
            .filter(|(_, s)| s.kind == StepKind::Eval)
            .count();
        assert_eq!(levels, 3, "base, one refine level, final");
        let want = direct(&ex, &g, &t, r, &o);
        let (got, out) = tiled(&exec(4 * GB), &g, &t, r, &o, &forced(TILE_PX));
        assert!(!out.stats.materialised.is_empty());
        let d = rel_diff(&got, &want);
        assert!(d <= 1e-5, "global: {d}");
    }

    #[test]
    fn tiled_equals_direct_at_an_odd_offset_with_small_tiles() {
        let o = opts(3);
        let r = Region::on_grid(4.0, 333, 517, 1000, 900);
        let ex = exec(2 * GB);
        let (g, t) = pointwise_chain();
        let (got, _) = tiled(&ex, &g, &t, r, &o, &forced(256));
        assert!(got.bits_eq(&direct(&exec(2 * GB), &g, &t, r, &o)));
        let (g, t, _) = halo_graph();
        let (got, out) = tiled(&ex, &g, &t, r, &o, &forced(256));
        assert_eq!(out.stats.tiles, 5 * 4);
        assert!(rel_diff(&got, &direct(&exec(2 * GB), &g, &t, r, &o)) <= 1e-5);
        let (g, t) = global_graph();
        let (got, _) = tiled(&ex, &g, &t, r, &o, &forced(256));
        assert!(rel_diff(&got, &direct(&exec(2 * GB), &g, &t, r, &o)) <= 1e-5);
    }

    #[test]
    fn peak_memory_of_an_8k_tiled_colour_request_stays_under_4_gb() {
        // Six colour layers: source, scale, scale, mix (reads layer 1 twice: materialised),
        // scale, scale.
        let mut g = GraphDoc::new();
        let c0 = g.add_node(node("t.csrc", &[]));
        let c1 = unary(&mut g, "t.cscale", c0, "color", &[]);
        let c2 = unary(&mut g, "t.cscale", c1, "color", &[]);
        let c3 = g.add_node(node("t.cmix", &[]));
        wire(&mut g, c2, "color", c3, "a");
        wire(&mut g, c1, "color", c3, "b");
        let c4 = unary(&mut g, "t.cscale", c3, "color", &[]);
        let c5 = unary(&mut g, "t.cscale", c4, "color", &[]);
        let t = PortRef::new(c5, "color");
        let limit = 4 * GB;
        let ex = exec(limit);
        let o = opts(4);
        let r = o.world.grid_region(8192);
        let seen = Arc::new(Mutex::new(0usize));
        let s2 = seen.clone();
        let to = TiledOpts {
            on_tile: Some(Arc::new(move |_t: &TileReady| {
                *s2.lock().unwrap() += 1;
            })),
            ..TiledOpts::default()
        };
        let out = evaluate_tiled(&ex, &snap(&g), &t, r, &o, &to, &CancelToken::new());
        let res = out.result.unwrap();
        assert_eq!(*seen.lock().unwrap(), 16);
        assert_eq!(out.stats.tiles, 16);
        assert!(out.stats.half_colour);
        assert_eq!(out.stats.materialised, vec![c1]);
        let budget = ex.engine().budget();
        assert!(budget.peak() <= limit, "budget peak {}", budget.peak());
        assert!(out.stats.peak_reserved <= limit);
        // The result holds 8K colour as 16-bit floats: 512 MiB, not 1 GiB.
        assert_eq!(res.bytes(), 8192 * 8192 * 4 * 2);
        // Spot checks against the analytic value (within half-float rounding).
        let [ox, oy] = r.world_px();
        for (tile, d) in res.tiles.iter().step_by(5) {
            let f = field(&d.data());
            for (x, y) in [(0u32, 0u32), (17, 1999), (2047, 2047)] {
                let (gx, gy) = (
                    ox + (tile.region.world_px()[0] - ox) + x as i64,
                    oy + (tile.region.world_px()[1] - oy) + y as i64,
                );
                for c in 0..4u8 {
                    let s = |v: f32| v * 0.5 + 0.25;
                    let v1 = s(csrc_value(gx, gy, c));
                    let v1h = half_roundtrip(v1); // c1 is materialised as half floats
                    let v3 = (s(v1h) + v1h) * 0.5;
                    let want = s(s(v3));
                    let got = f.get(x, y, c).unwrap();
                    assert!((got - want).abs() <= 2e-3, "{got} vs {want}");
                }
            }
        }
        println!(
            "8K colour: budget peak {} MiB, gate peak {} MiB, tile cache peak {} MiB, windows {}",
            budget.peak() >> 20,
            out.stats.peak_reserved >> 20,
            out.stats.peak_tile_cache >> 20,
            out.stats.windows
        );
    }

    #[test]
    fn tile_callbacks_come_in_row_major_order_once_per_tile() {
        let (g, t, _) = halo_graph();
        let o = opts(4);
        let r = Region::on_grid(4.0, 100, 50, 1024, 768);
        let got: Arc<Mutex<Vec<(usize, usize, Region)>>> = Arc::new(Mutex::new(Vec::new()));
        let g2 = got.clone();
        let to = TiledOpts {
            tile_px: 256,
            force: true,
            window: Some(3),
            on_tile: Some(Arc::new(move |tr: &TileReady| {
                assert_eq!(field(&tr.data).region, tr.tile.region);
                assert_eq!(tr.total, 20);
                assert_eq!(tr.attempt, 0);
                g2.lock()
                    .unwrap()
                    .push((tr.tile.index, tr.done, tr.tile.region));
            })),
            ..TiledOpts::default()
        };
        let ex = exec(2 * GB);
        let out = evaluate_tiled(&ex, &snap(&g), &t, r, &o, &to, &CancelToken::new());
        let res = out.result.unwrap();
        let calls = got.lock().unwrap().clone();
        let grid = tile_grid(&r, 256);
        assert_eq!(grid.len(), 20);
        assert_eq!(calls.len(), grid.len());
        for (i, (idx, done, region)) in calls.iter().enumerate() {
            assert_eq!(*idx, i, "row-major order");
            assert_eq!(*done, i + 1);
            assert_eq!(*region, grid[i].region);
        }
        // Each callback came before the request returned and saw the final tile.
        assert_eq!(res.tiles.len(), 20);
        assert!(out.stats.max_window <= 3);
    }

    #[test]
    fn never_more_threads_than_the_setting_and_equal_bits_for_1_and_4() {
        let (g, t, _) = halo_graph();
        let r = Region::on_grid(4.0, 7, 9, 1100, 700);
        let mut results = Vec::new();
        for threads in [1u32, 4] {
            let ex = exec(2 * GB);
            THREADS.lock().unwrap().clear();
            let (f, out) = tiled(&ex, &g, &t, r, &opts(threads), &forced(256));
            let names = THREADS.lock().unwrap().clone();
            // Other tests may run nodes at the same time: count only this request's pool.
            assert!(
                out.stats.threads.len() <= threads as usize,
                "{:?}",
                out.stats.threads
            );
            assert!(!out.stats.threads.is_empty());
            for n in &out.stats.threads {
                assert!(names.contains(n), "{n} ran a step but no node saw it");
            }
            assert!(out.stats.max_window <= threads as usize);
            results.push(f);
        }
        assert!(results[0].bits_eq(&results[1]));
    }

    #[test]
    fn wide_pull_footprint_reads_a_world_field() {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("v", ParamValue::Float(2.0))]));
        let d = unary(
            &mut g,
            "t.drop",
            c,
            "height",
            &[("dy", ParamValue::Int(1500))],
        );
        let t = PortRef::new(d, "height");
        let o = opts(4);
        // World 16384 m at 4 m: 4096 px; the band read north of the region stays inside it.
        let r = Region::on_grid(4.0, 0, 0, 2048, 2048);
        let ex = exec(2 * GB);
        let (got, out) = tiled(&ex, &g, &t, r, &o, &forced(256));
        assert_eq!(out.stats.world_fields, vec![c]);
        assert!(out.stats.materialised.is_empty());
        assert!(
            out.report
                .notices
                .iter()
                .any(|n| n.contains("world field at 4096"))
        );
        assert!(got.bits_eq(&direct(&exec(2 * GB), &g, &t, r, &o)));
        // A narrow footprint (dy = 10) reads directly.
        let mut g2 = GraphDoc::new();
        let c2 = g2.add_node(node("t.konst", &[("v", ParamValue::Float(2.0))]));
        let d2 = unary(
            &mut g2,
            "t.drop",
            c2,
            "height",
            &[("dy", ParamValue::Int(10))],
        );
        let t2 = PortRef::new(d2, "height");
        let (got, out) = tiled(&ex, &g2, &t2, r, &o, &forced(256));
        assert!(out.stats.world_fields.is_empty());
        assert!(got.bits_eq(&direct(&exec(2 * GB), &g2, &t2, r, &o)));
    }

    /// The node of a world field has a second output that another node reads (before, only the
    /// port of the wide footprint was there, and the other reader got no input).
    #[test]
    fn a_world_field_has_the_ports_of_all_readers() {
        let o = opts(4);
        // 8 rows of tiles, as in a build of 16384 px
        let r = Region::on_grid(4.0, 0, 0, 2048, 2048);
        for (wide, near) in [("height", "other"), ("other", "height")] {
            for [first, second] in [["a", "b"], ["b", "a"]] {
                let mut g = GraphDoc::new();
                let two = g.add_node(node("t.two", &[]));
                let dy = [("dy", ParamValue::Int(1500))];
                let d = unary(&mut g, "t.drop", two, wide, &dy);
                let sum = g.add_node(node("t.sum", &[]));
                wire(&mut g, d, "height", sum, first);
                wire(&mut g, two, near, sum, second);
                let t = PortRef::new(sum, "height");
                let (got, out) = tiled(&exec(2 * GB), &g, &t, r, &o, &forced(256));
                assert_eq!(out.stats.world_fields, vec![two]);
                assert!(got.bits_eq(&direct(&exec(2 * GB), &g, &t, r, &o)));
            }
        }
    }

    /// A wide Pull footprint at the north edge of the world reaches past the world: the world
    /// field is grown to it, so the tiled result has the bits of the direct one (M5 verify:
    /// before, the world field held the world only and the band past the edge was clamped).
    #[test]
    fn wide_pull_footprint_past_the_world_edge_matches_direct() {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("v", ParamValue::Float(2.0))]));
        let d = unary(
            &mut g,
            "t.drop",
            c,
            "height",
            &[("dy", ParamValue::Int(1500))],
        );
        let t = PortRef::new(d, "height");
        let o = opts(4);
        // World 16384 m at 4 m: 4096 px; the band north of the region ends 1500 px past it.
        let r = Region::on_grid(4.0, 0, 4096 - 1024, 1024, 1024);
        let ex = exec(2 * GB);
        let (got, out) = tiled(&ex, &g, &t, r, &o, &forced(256));
        assert_eq!(out.stats.world_fields, vec![c]);
        assert!(got.bits_eq(&direct(&exec(2 * GB), &g, &t, r, &o)));
    }

    /// A Halo node that reads a context (Global) node gets the same values past the world edge
    /// in a tiled request as in one tile, so the results are bit-equal up to the world border.
    /// The Global node's tiles past the edge read a Pull input whose source is a world field
    /// (map styles verify: before the world field covered footprints past the world edge, a
    /// Grow on Water Bodies and a Slope on its height differed in a band at the world border).
    #[test]
    fn halo_node_after_a_context_node_matches_direct_at_the_world_border() {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[("v", ParamValue::Float(2.0))]));
        let d = unary(
            &mut g,
            "t.drop",
            c,
            "height",
            &[("dy", ParamValue::Int(1500))],
        );
        let s = unary(&mut g, "t.sim", d, "height", &[]);
        let b = unary(
            &mut g,
            "t.blur",
            s,
            "height",
            &[("r", ParamValue::Float(40.0))],
        );
        let t = PortRef::new(b, "height");
        let o = EvalOpts {
            context_res: 1024,
            ..opts(4)
        };
        // The whole world at 16 m: the blur reads 3 px past every world edge.
        let r = o.world.grid_region(1024);
        let (got, out) = tiled(&exec(2 * GB), &g, &t, r, &o, &forced(256));
        assert_eq!(out.stats.world_fields, vec![c]);
        assert!(out.stats.materialised.contains(&s));
        assert!(got.bits_eq(&direct(&exec(2 * GB), &g, &t, r, &o)));
    }

    #[test]
    fn evaluate_picks_direct_up_to_4096_and_tiles_when_forced() {
        let (g, t) = pointwise_chain();
        let o = opts(2);
        let r = Region::on_grid(4.0, 0, 0, 600, 500);
        let ex = exec(GB);
        let d = evaluate(
            &ex,
            &snap(&g),
            &t,
            r,
            &o,
            &TiledOpts::default(),
            &CancelToken::new(),
        );
        assert!(d.stats.direct);
        let f = evaluate(&ex, &snap(&g), &t, r, &o, &forced(256), &CancelToken::new());
        assert!(!f.stats.direct);
        assert_eq!(f.stats.tiles, 6);
        assert!(field(&f.result.unwrap()).bits_eq(&field(&d.result.unwrap())));
    }

    #[test]
    fn a_failed_tile_keeps_the_error_and_its_region() {
        let mut g = GraphDoc::new();
        let c = g.add_node(node("t.konst", &[]));
        let f = unary(&mut g, "t.fail", c, "height", &[]);
        let end = unary(&mut g, "t.add", f, "height", &[]);
        for threads in [1, 3] {
            let out = evaluate_tiled(
                &exec(GB),
                &snap(&g),
                &PortRef::new(end, "height"),
                Region::on_grid(1.0, 0, 0, 96, 32),
                &opts(threads),
                &forced(32),
                &CancelToken::new(),
            );
            assert_eq!(
                out.result.err(),
                Some(EvalError::Blocked { node: end, by: f })
            );
            assert_eq!(out.report.failures.keys().collect::<Vec<_>>(), vec![&f]);
            let failure = &out.report.failures[&f];
            assert_eq!(failure.error, NodeError::Failed("column 40".into()));
            assert_eq!(failure.region, Region::on_grid(1.0, 32, 0, 32, 32));
            assert_eq!(
                out.report.status_of(f),
                Some(&NodeStatus::Error("column 40".into()))
            );
        }
    }

    #[test]
    fn cancel_and_bad_requests() {
        let (g, t, _) = halo_graph();
        let o = opts(2);
        let ex = exec(GB);
        let c = CancelToken::new();
        c.cancel();
        let out = evaluate_tiled(
            &ex,
            &snap(&g),
            &t,
            Region::on_grid(4.0, 0, 0, 512, 512),
            &o,
            &forced(128),
            &c,
        );
        assert!(matches!(out.result, Err(EvalError::Cancelled)));
        let out = evaluate_tiled(
            &ex,
            &snap(&g),
            &t,
            Region::on_grid(4.0, 0, 0, 0, 512),
            &o,
            &forced(128),
            &CancelToken::new(),
        );
        assert!(matches!(out.result, Err(EvalError::BadRegion(_))));
        let out = evaluate_tiled(
            &ex,
            &snap(&g),
            &PortRef::new(NodeId(999), "height"),
            Region::on_grid(4.0, 0, 0, 64, 64),
            &o,
            &forced(32),
            &CancelToken::new(),
        );
        assert!(out.result.is_err());
    }

    #[test]
    fn gpu_fault_in_the_middle_restarts_the_request_on_the_cpu() {
        let (g, t) = pointwise_chain();
        let sg = snap(&g);
        let konst = (0..16)
            .map(NodeId)
            .find(|n| sg.node(*n).is_some_and(|d| d.type_id == "t.konst"))
            .unwrap();
        let r = Region::on_grid(4.0, 0, 0, 1024, 1024);
        let cpu = direct(&exec(GB), &g, &t, r, &opts(2));
        let fail = Arc::new(FailAt {
            inner: MockExecutor::discrete(),
            at: 5,
            runs: AtomicU64::new(0),
        });
        let mut kreg = GpuRegistry::with_specs([&KONST]);
        kreg.attach(&KERNEL);
        let setup = GpuSetup::new(
            fail.clone(),
            Arc::new(kreg),
            ComputePolicy::GpuPreferred,
            Arc::new(StaticCost),
        )
        .with_strict(false);
        let plans = Arc::new(Mutex::new(Vec::new()));
        let p2 = plans.clone();
        let hook = ProgressHook::new(move |p| p2.lock().unwrap().push(p));
        let o = EvalOpts {
            compute: Some(setup),
            progress: Some(hook),
            ..opts(2)
        };
        let ex = exec(GB);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let c2 = calls.clone();
        let to = TiledOpts {
            on_tile: Some(Arc::new(move |tr: &TileReady| {
                c2.lock().unwrap().push(tr.attempt);
            })),
            window: Some(2),
            ..forced(256)
        };
        let (got, out) = tiled(&ex, &g, &t, r, &o, &to);
        assert!(got.bits_eq(&cpu), "the CPU bits after the fault");
        assert_eq!(out.stats.restarts, 1);
        assert_eq!(out.report.gpu_notices.len(), 1);
        assert_eq!(fail.runs.load(Ordering::SeqCst), 5);
        // One backend per node over all tiles of the final attempt.
        for (n, tags) in &out.stats.backends {
            assert_eq!(tags.len(), 1, "node {n:?}: {tags:?}");
        }
        assert_eq!(
            out.stats.backends[&konst].iter().next(),
            Some(&BackendTag::Cpu)
        );
        // Tiles of the first attempt were sent, then all 16 again.
        let c = calls.lock().unwrap().clone();
        assert_eq!(c.iter().filter(|a| **a == 1).count(), 16);
        assert!(c.iter().filter(|a| **a == 0).count() < 16);
        // The progress starts again with the nodes in the same places, and ends full.
        let p = plans.lock().unwrap();
        assert_eq!(p.len(), 2);
        let nodes = |i: usize| p[i].states().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(nodes(0), nodes(1));
        assert_eq!((p[0].done(), p[1].done()), (0, p[1].len()));
    }
}
